//! Vulkan の device から問い合わせた compute の拡張の鍵の値と、鍵を要求に挙げた作成の返しの確認（TASK-2061 のポインタ）。
//!
//! device に触らない試験は `src/backend_vulkan/compute_extension.rs` の module `tests` にある。
//! どの試験も device に触るので `#[ignore]` を付け、`--ignored` を付けたときだけ走る。
//! どの試験も本体を別のスレッドで流し、上限の時間を過ぎたら失敗とする。
//! 説明は `docs/vulkan-compute-extension-capability.md`。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, CapabilityQuery, FeatureId};
use fandhe_silicon_core::capability_requirement::Requirement;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::execution::{BindingLayout, PipelineInput};
use std::sync::mpsc;
use std::time::Duration;

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// 提供しない 9 つの鍵。
const NO_API_KEYS: [FeatureId; 9] = [
    FeatureId("cap:DYNAMIC_SHARED_MEMORY_OPT_IN"),
    FeatureId("cap:WORKGROUP_CLUSTER"),
    FeatureId("cap:CLUSTER_LAUNCH_CONTROL"),
    FeatureId("cap:ASYNC_MEMORY_COPY"),
    FeatureId("cap:ASYNC_MEMORY_BULK_COPY"),
    FeatureId("cap:ASYNC_MEMORY_CLUSTER_STORE"),
    FeatureId("cap:ASYNC_MEMORY_MULTICAST"),
    FeatureId("cap:DEPENDENT_LAUNCH"),
    FeatureId("cap:COOPERATIVE_LAUNCH"),
];

/// 拡張を有効にしていない 3 つの鍵。
const NOT_ENABLED_KEYS: [FeatureId; 3] = [
    FeatureId("cap:ASYNC_MEMORY_BARRIER"),
    FeatureId("cap:WORK_GRAPHS"),
    FeatureId("cap:DEVICE_SIDE_LAUNCH"),
];

/// 行の無い鍵の 1 つ。
const NO_ROW_KEY: FeatureId = FeatureId("cap:COMMAND_CAPTURE_REPLAY");

const NO_API: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::NoApi),
    evidence: None,
};

const NOT_SUPPORTED: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::NotSupported),
    evidence: None,
};

const UNKNOWN_FEATURE: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::UnknownFeature),
    evidence: None,
};

/// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
fn within(body: impl FnOnce() + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        body();
        let _ = sender.send(());
    });
    match receiver.recv_timeout(LIMIT) {
        Ok(()) => {
            let _ = handle.join();
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            if let Err(payload) = handle.join() {
                std::panic::resume_unwind(payload);
            }
            panic!("the test body ended without reporting");
        }
        Err(mpsc::RecvTimeoutError::Timeout) => {
            panic!("the test body did not end within {LIMIT:?}")
        }
    }
}

/// `ComputeOnly` の device を作る。`Box<dyn Device>` は `Debug` を持たないので `match` で取り出す。
fn new_device() -> Box<dyn Device> {
    match VulkanDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

#[test]
#[ignore = "requires a Vulkan device"]
fn the_thirteen_keys_return_the_expected_values() {
    within(|| {
        let device = new_device();
        let rows = NO_API_KEYS
            .map(|key| (key, NO_API))
            .into_iter()
            .chain(NOT_ENABLED_KEYS.map(|key| (key, NOT_SUPPORTED)))
            .chain([(NO_ROW_KEY, UNKNOWN_FEATURE)]);
        let rows: Vec<_> = rows.collect();
        assert_eq!(rows.len(), 13);
        // 同じ問合せを繰り返しても同じ値を返すこと。期待の値はどれも `S0` ではない。
        for _ in 0..2 {
            for &(key, expected) in &rows {
                assert_eq!(device.query_ex(key), expected, "{key:?}");
                assert_eq!(device.query(key), expected.level, "{key:?}");
            }
        }
    });
}

#[test]
#[ignore = "requires a Vulkan device"]
fn a_requirement_on_each_key_makes_no_pipeline() {
    within(|| {
        let device = new_device();
        let compute = device.compute().expect("compute ops");
        for feature in NO_API_KEYS.into_iter().chain(NOT_ENABLED_KEYS) {
            // 作成の口を呼べば `UnsupportedExtensionDefault` とは別の値になる入力。
            let made = compute.create_pipeline_with_requirements(
                PipelineInput::SpirV {
                    words: &[],
                    entry_point: "",
                },
                &BindingLayout::new(Vec::new()),
                &[Requirement {
                    feature,
                    required: CapabilityLevel::S1,
                }],
            );
            assert_eq!(
                made.err(),
                Some(ContractError::UnsupportedExtensionDefault {
                    op: "create_pipeline_with_requirements",
                }),
                "{feature:?}"
            );
        }
    });
}
