//! CUDA の背後実装の device で、能力の取得の失敗（`S0`）と確認済みの非対応（`Unsupported`）が戻り値だけで
//! 区別できることと、2 段の手順が取得の失敗を `S0` にすることを、公開の口から照らす試験（TASK-560 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付ける。どの試験も本体を別のスレッドで流し、上限の時間を過ぎたら失敗とする。
//! `Unsupported` の側には、能力の表で compute capability によらず `Unsupported`・`NoApi` を返す外部メモリの行を使う。
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_cuda::{CudaDeviceProvider, CudaDriverMissingProvider};
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::capability_rule::query_after_acquire;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};
use fandhe_silicon_core::feature_key::{FEATURE_SHADER_F16, FEATURE_VULKAN_EXTERNAL_MEMORY_FD};
use std::cell::Cell;
use std::sync::mpsc;
use std::time::Duration;

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// 確認済みの非対応で、理由が `NoApi`・根拠が無い値。
const NO_API: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::NoApi),
    evidence: None,
};

/// 取得の失敗の値。段階は `S0`、理由も根拠も無い。
const FAILED: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S0,
    unsupported_reason: None,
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

fn compute_only() -> DeviceRequest {
    DeviceRequest {
        backend: BackendKind::Cuda,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }
}

fn new_device() -> Box<dyn Device> {
    match CudaDeviceProvider::request(compute_only()) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

/// 公開の `Device` を借り、能力の問合せをそのまま渡す。
struct Real<'a>(&'a dyn Device);

impl Capabilities for Real<'_> {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.0.query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.0.limits()
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        self.0.query_ex(feature)
    }
}

/// 取得した device を持ち、能力の問合せをそのまま渡す。
struct Owned(Box<dyn Device>);

impl Capabilities for Owned {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.0.query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.0.limits()
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        self.0.query_ex(feature)
    }
}

// ERR-50
/// 実機の device に取得の失敗の差し込みを被せると、`query`・`query_ex` は `Unsupported` を返す機能でも `S0`（理由・根拠なし）になる。
/// 差し込みの無い同じ device と、何も差し込まない筋書きでは `Unsupported`（`NoApi`）のままで、2 つは戻り値だけで区別できる。
/// 診断の `adapter_name` は、GPU の名前の部分が空でなく、` (cuda compute_capability=` が続く。
#[test]
#[ignore = "requires a CUDA device"]
fn a_failed_query_is_s0_and_stays_distinct_from_unsupported_over_the_cuda_device() {
    within(|| {
        let device = new_device();
        let device = device.as_ref();

        let (gpu_name, tail) = device
            .diagnostics()
            .adapter_name
            .split_once(" (cuda compute_capability=")
            .map(|(n, t)| (n.to_owned(), t.to_owned()))
            .expect("adapter_name carries the compute capability");
        assert!(!gpu_name.trim().is_empty(), "empty GPU name: {gpu_name:?}");
        assert!(tail.ends_with(')'), "{tail:?}");

        assert_eq!(
            device.query(FEATURE_VULKAN_EXTERNAL_MEMORY_FD),
            CapabilityLevel::Unsupported
        );
        assert_eq!(device.query_ex(FEATURE_VULKAN_EXTERNAL_MEMORY_FD), NO_API);

        let pass = FaultInjecting::new(Real(device), FaultScript::PassThrough);
        assert_eq!(
            pass.query(FEATURE_VULKAN_EXTERNAL_MEMORY_FD),
            CapabilityLevel::Unsupported
        );
        assert_eq!(pass.query_ex(FEATURE_VULKAN_EXTERNAL_MEMORY_FD), NO_API);

        let failing = FaultInjecting::new(Real(device), FaultScript::CapabilityQueryFails);
        for feature in [FEATURE_VULKAN_EXTERNAL_MEMORY_FD, FEATURE_SHADER_F16] {
            assert_eq!(failing.query(feature), CapabilityLevel::S0, "{feature:?}");
            assert_eq!(failing.query_ex(feature), FAILED, "{feature:?}");
        }
        assert_ne!(
            failing.query(FEATURE_VULKAN_EXTERNAL_MEMORY_FD),
            device.query(FEATURE_VULKAN_EXTERNAL_MEMORY_FD)
        );
        assert_ne!(
            failing.query_ex(FEATURE_VULKAN_EXTERNAL_MEMORY_FD),
            device.query_ex(FEATURE_VULKAN_EXTERNAL_MEMORY_FD)
        );

        // 差し込みを被せても内側の device の答えは変わらない。
        assert_eq!(device.query_ex(FEATURE_VULKAN_EXTERNAL_MEMORY_FD), NO_API);
    });
}

// ERR-62
/// 2 段の手順に、取得できた実機の device を通すと device の答えそのもの（`Unsupported` を含む）が返り、
/// `CudaDriverMissingProvider` で取得に失敗した場合は `S0` が返る。列挙が失敗した場合は、取得を呼ばずに `S0` が返る。
#[test]
#[ignore = "requires a CUDA device"]
fn the_two_step_rule_reads_the_device_or_reports_s0_over_the_cuda_device() {
    within(|| {
        let device = new_device();
        let device = device.as_ref();

        for feature in [FEATURE_VULKAN_EXTERNAL_MEMORY_FD, FEATURE_SHADER_F16] {
            let acquired = query_after_acquire(|| Ok(()), || Ok(Real(device)), feature);
            assert_eq!(acquired, device.query(feature), "{feature:?}");

            let missing = query_after_acquire(
                || Ok(()),
                || CudaDriverMissingProvider::request(compute_only()).map(Owned),
                feature,
            );
            assert_eq!(missing, CapabilityLevel::S0, "{feature:?}");
        }
        assert_eq!(
            query_after_acquire(
                || Ok(()),
                || Ok(Real(device)),
                FEATURE_VULKAN_EXTERNAL_MEMORY_FD
            ),
            CapabilityLevel::Unsupported
        );

        let acquire_called = Cell::new(false);
        let enumerate_failed = query_after_acquire(
            || {
                Err(ContractError::InvalidCombination(
                    "enumeration failed".into(),
                ))
            },
            || {
                acquire_called.set(true);
                Ok(Real(device))
            },
            FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
        );
        assert_eq!(enumerate_failed, CapabilityLevel::S0);
        assert!(!acquire_called.get());
    });
}
