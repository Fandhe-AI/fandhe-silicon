//! Metal の device から問い合わせた、compute の拡張の 21 の鍵の値・拡張の値の口の値・同期の組の問合せの確認（TASK-2051 のポインタ）。
//!
//! device に触らない試験は `src/backend_metal.rs` の module `compute_extension_tests` にある。
//! ここの 3 本は device に触るので `#[ignore]` を付け、専用の device の回でだけ流す。
//! いずれも本体を別のスレッドで流し、上限の時間を過ぎたら失敗とする。
//! macOS 以外ではこのファイルは 0 件になる。説明は `docs/metal-compute-extension-capability.md`。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::{
    BackendKind, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
};
use fandhe_silicon_core::compute_extension::{
    COMPUTE_EXTENSION_KEYS, ComputeExtensionValues, DEVICE_GENERATED_DISPATCH, MemoryOrder,
    MemoryScope, SPLIT_BARRIER, SyncCombination, SyncOperation,
};
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::execution::{BindingLayout, PipelineInput};
use std::sync::mpsc;
use std::time::Duration;

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// 受け付ける compute の MSL。
const KERNEL: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void k(device float* out [[buffer(0)]], uint tid [[thread_position_in_grid]]) { out[tid] = 1.0; }\n";

/// 行の有る 16 の鍵。
const NO_API_KEYS: [FeatureId; 16] = [
    FeatureId("cap:SUBGROUP_SIZE_CONTROL"),
    FeatureId("cap:DYNAMIC_SHARED_MEMORY_OPT_IN"),
    FeatureId("cap:WORKGROUP_CLUSTER"),
    FeatureId("cap:CLUSTER_LAUNCH_CONTROL"),
    FeatureId("cap:ASYNC_MEMORY_BARRIER"),
    FeatureId("cap:ASYNC_MEMORY_BULK_COPY"),
    FeatureId("cap:ASYNC_MEMORY_CLUSTER_STORE"),
    FeatureId("cap:ASYNC_MEMORY_MULTICAST"),
    FeatureId("cap:DEPENDENT_LAUNCH"),
    FeatureId("cap:COMPUTE_DERIVATIVES"),
    FeatureId("cap:SHADER_CLOCK_SUBGROUP"),
    FeatureId("cap:SHADER_CLOCK_DEVICE"),
    FeatureId("cap:WORK_GRAPHS"),
    FeatureId("cap:DEVICE_SIDE_LAUNCH"),
    FeatureId("cap:EXECUTION_CONTEXT_PARTITION"),
    FeatureId("cap:EXECUTION_CONTEXT_PRIORITY"),
];

/// 行の無い 5 つの鍵。
const NO_ROW_KEYS: [FeatureId; 5] = [
    FeatureId("cap:SHARED_MEMORY_LAYOUT_EXPLICIT"),
    FeatureId("cap:SHARED_MEMORY_LAYOUT_VARIABLE_SIZE"),
    FeatureId("cap:ASYNC_MEMORY_COPY"),
    FeatureId("cap:COOPERATIVE_LAUNCH"),
    FeatureId("cap:COMMAND_CAPTURE_REPLAY"),
];

const NO_API: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::NoApi),
    evidence: None,
};

const UNKNOWN_FEATURE: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::UnknownFeature),
    evidence: None,
};

/// 行の有る組の値（`Unsupported`・`NotSupported`・`RuntimeApi`）。
const NOT_SUPPORTED_RUNTIME: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::NotSupported),
    evidence: Some(CapabilityEvidence::RuntimeApi),
};

/// 2 × 4 × 4 の 32 組を並べる。
fn all_sync_combinations() -> Vec<SyncCombination> {
    let operations = [SyncOperation::AtomicAccess, SyncOperation::Barrier];
    let scopes = [
        MemoryScope::Thread,
        MemoryScope::Subgroup,
        MemoryScope::Workgroup,
        MemoryScope::Device,
    ];
    let orders = [
        MemoryOrder::Relaxed,
        MemoryOrder::Acquire,
        MemoryOrder::Release,
        MemoryOrder::AcqRel,
    ];
    let mut all = Vec::new();
    for operation in operations {
        for scope in scopes {
            for order in orders {
                all.push(SyncCombination {
                    operation,
                    scope,
                    order,
                });
            }
        }
    }
    all
}

/// 表に行の有る 2 組（atomic の読み書き・device・acquire か release）。
fn has_row(c: SyncCombination) -> bool {
    c.operation == SyncOperation::AtomicAccess
        && c.scope == MemoryScope::Device
        && matches!(c.order, MemoryOrder::Acquire | MemoryOrder::Release)
}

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
    match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

/// 鍵の問合せが `expected` と等しいこと（`query` の段階も含む）。
fn assert_value(device: &dyn Device, key: FeatureId, expected: CapabilityQuery) {
    let q = device.query_ex(key);
    assert_eq!(q, expected, "{key:?}");
    assert_eq!(device.query(key), expected.level, "{key:?}");
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_twenty_one_keys_return_the_expected_values() {
    within(|| {
        // 21 件で互いに異なり、どれも `COMPUTE_EXTENSION_KEYS` に含まれ、残りは 2 つだけ。
        let keys: Vec<FeatureId> = NO_API_KEYS
            .iter()
            .chain(NO_ROW_KEYS.iter())
            .copied()
            .collect();
        assert_eq!(keys.len(), 21);
        for (i, key) in keys.iter().enumerate() {
            assert!(!keys[..i].contains(key), "{key:?}");
            assert!(COMPUTE_EXTENSION_KEYS.contains(key), "{key:?}");
        }
        let rest: Vec<FeatureId> = COMPUTE_EXTENSION_KEYS
            .iter()
            .copied()
            .filter(|key| !keys.contains(key))
            .collect();
        assert_eq!(rest, [SPLIT_BARRIER, DEVICE_GENERATED_DISPATCH]);

        let device = new_device();
        // 同じ問合せを繰り返しても同じ値を返すこと。
        for _ in 0..2 {
            for key in NO_API_KEYS {
                assert_value(device.as_ref(), key, NO_API);
            }
            for key in NO_ROW_KEYS {
                assert_value(device.as_ref(), key, UNKNOWN_FEATURE);
            }
        }
    });
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_extension_value_ports_return_the_current_values() {
    within(|| {
        let device = new_device();
        let compute = device.compute().expect("compute ops");
        // 起動の属性の集合が空で、全欄が値なし。
        let values = compute.compute_extension_values();
        assert_eq!(values, ComputeExtensionValues::new());
        assert!(values.launch_attribute_kinds().is_empty());

        let pipeline = compute
            .create_pipeline(
                PipelineInput::Msl {
                    source: KERNEL,
                    entry_point: "k",
                },
                &BindingLayout::new(vec![0]),
            )
            .expect("create_pipeline");
        match compute.compute_pipeline_extension_values(&pipeline, [1, 1, 1], &[]) {
            Err(ContractError::Unsupported { op, backend }) => {
                assert_eq!(op, "compute_pipeline_extension_values");
                assert_eq!(backend, BackendKind::Metal);
            }
            other => panic!("expected Unsupported, got {other:?}"),
        }
    });
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn sync_combinations_from_the_device_match_the_table() {
    within(|| {
        // 32 件で互いに異なる。
        let combinations = all_sync_combinations();
        assert_eq!(combinations.len(), 32);
        for (i, c) in combinations.iter().enumerate() {
            assert!(!combinations[..i].contains(c), "{c:?}");
        }

        let device = new_device();
        // 同じ問合せを繰り返しても同じ値を返すこと。
        for &c in &combinations {
            let q = device.query_sync_combination(c);
            assert_eq!(q.level, CapabilityLevel::Unsupported, "{c:?}");
            if has_row(c) {
                assert!(q == UNKNOWN_FEATURE || q == NOT_SUPPORTED_RUNTIME, "{c:?}");
            } else {
                assert_eq!(q, UNKNOWN_FEATURE, "{c:?}");
            }
            // 2 回目の問合せが 1 回目と同じ値を返すこと。
            assert_eq!(device.query_sync_combination(c), q, "{c:?}");
        }
    });
}
