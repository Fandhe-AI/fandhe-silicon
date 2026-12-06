//! Metal の背後実装の device で、能力の取得の失敗（`S0`）と確認済みの非対応（`Unsupported`）が戻り値だけで
//! 区別できること、2 段の手順、理由と根拠の共通の規則、能力不足が Metal のコンパイルより先に返ること、
//! 診断の戻りの形を、公開の口から照らす試験（TASK-556 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付ける。macOS 以外では 0 件になる。
//! どの試験も本体を別のスレッドで流し、上限の時間を過ぎたら失敗とする。
#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::{MetalDefaultDeviceNoneProvider, MetalDeviceProvider};
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::capability_requirement::Requirement;
use fandhe_silicon_core::capability_rule::{
    check_query_ex, level_requires_evidence, query_after_acquire,
};
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::execution::{BindingLayout, PipelineInput};
use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};
use fandhe_silicon_core::feature_key::{
    FEATURE_QUERY_KEYS, FEATURE_SHADER_F16, FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF,
    FEATURE_VULKAN_EXTERNAL_MEMORY_FD, FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32,
    FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING,
};
use std::cell::Cell;
use std::sync::mpsc;
use std::time::Duration;

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// コンパイルに失敗する MSL のソース。
const BROKEN_MSL: &str = "this is not valid metal source\n";

/// `src` から `dst` へ 1 語ずつ写す MSL。
const COPY_KERNEL: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void copy_u32(device const uint* src [[buffer(0)]],\n\
                            device uint* dst [[buffer(1)]],\n\
                            uint gid [[thread_position_in_grid]]) {\n\
        dst[gid] = src[gid];\n\
    }\n";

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

/// Vulkan 専用の 4 機能。
const VULKAN_ONLY: [FeatureId; 4] = [
    FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
    FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32,
    FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF,
    FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING,
];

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
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }
}

fn new_device() -> Box<dyn Device> {
    match MetalDeviceProvider::request(compute_only()) {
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

/// 公開の `compute()` から、`source` のパイプラインを宣言つきで作る。
fn create_requiring(
    device: &dyn Device,
    source: &'static str,
    requirements: &[Requirement],
) -> Result<(), ContractError> {
    device
        .compute()
        .expect("a Metal device must expose compute()")
        .create_pipeline_with_requirements(
            PipelineInput::Msl {
                source,
                entry_point: "copy_u32",
            },
            &BindingLayout::new(vec![0, 1]),
            requirements,
        )
        .map(|_| ())
}

fn fd_requirement() -> Requirement {
    Requirement {
        feature: FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
        required: CapabilityLevel::S1,
    }
}

fn fd_shortage() -> ContractError {
    ContractError::CapabilityInsufficient {
        feature: FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
        required: CapabilityLevel::S1,
        actual: CapabilityLevel::Unsupported,
    }
}

// ERR-50
/// device に取得の失敗の差し込みを被せると、`query`・`query_ex` は `Unsupported` を返す機能でも `S0`（理由・根拠なし）になる。
/// 差し込みの無い同じ device と、何も差し込まない筋書きでは `Unsupported`（`NoApi`）のままで、2 つは戻り値だけで区別できる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_failed_query_is_s0_and_stays_distinct_from_unsupported_over_the_metal_device() {
    within(|| {
        let device = new_device();
        let device = device.as_ref();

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
/// 2 段の手順に、取得できた device を通すと device の答えそのもの（`Unsupported` を含む）が返り、
/// `MetalDefaultDeviceNoneProvider` で取得に失敗した場合は `S0` が返る。列挙が失敗した場合は、取得を呼ばずに `S0` が返る。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_two_step_rule_reads_the_device_or_reports_s0_over_the_metal_device() {
    within(|| {
        let device = new_device();
        let device = device.as_ref();

        for feature in [FEATURE_VULKAN_EXTERNAL_MEMORY_FD, FEATURE_SHADER_F16] {
            let acquired = query_after_acquire(|| Ok(()), || Ok(Real(device)), feature);
            assert_eq!(acquired, device.query(feature), "{feature:?}");

            let missing = query_after_acquire(
                || Ok(()),
                || MetalDefaultDeviceNoneProvider::request(compute_only()).map(Owned),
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

// ERR-51, ERR-52
/// 鍵の一覧の全部が理由と根拠の共通の規則を通る。`Unsupported` のときだけ理由が付き、
/// 根拠が要る段階では根拠が付く。Vulkan 専用の 4 機能は `Unsupported`・`NoApi`・根拠なしを返す。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn unsupported_reasons_and_evidence_follow_the_common_rules_over_the_metal_device() {
    within(|| {
        let device = new_device();
        let device = device.as_ref();

        for &key in FEATURE_QUERY_KEYS {
            let q = check_query_ex(device, key).expect("common rules");
            println!(
                "query: {} level={:?} reason={:?} evidence={:?}",
                key.0, q.level, q.unsupported_reason, q.evidence
            );
            assert_eq!(device.query(key), q.level, "{key:?}");
            assert_ne!(q.level, CapabilityLevel::S0, "{key:?}");
            assert_eq!(
                q.unsupported_reason.is_some(),
                q.level == CapabilityLevel::Unsupported,
                "{key:?}"
            );
            if level_requires_evidence(q.level) {
                assert!(q.evidence.is_some(), "{key:?}");
            }
        }

        for feature in VULKAN_ONLY {
            assert_eq!(
                device.query(feature),
                CapabilityLevel::Unsupported,
                "{feature:?}"
            );
            assert_eq!(device.query_ex(feature), NO_API, "{feature:?}");
        }
    });
}

// ERR-15
/// コンパイルに失敗する MSL と不足の宣言を同時に渡すと、Metal のコンパイルより先に `CapabilityInsufficient` が返る。
/// 空の宣言で同じ MSL を渡すとコンパイルまで進んで `ArtifactRejected` になる。不足の呼び出しの後も device は使える。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_real_shortage_is_returned_before_the_metal_api_is_reached() {
    within(|| {
        let device = new_device();
        let device = device.as_ref();

        let shortage = create_requiring(device, BROKEN_MSL, &[fd_requirement()]);
        assert_eq!(
            shortage.expect_err("the shortage must be returned"),
            fd_shortage()
        );

        let compiled = create_requiring(device, BROKEN_MSL, &[]);
        assert!(
            matches!(
                compiled,
                Err(ContractError::ArtifactRejected { kind: "msl", .. })
            ),
            "{compiled:?}"
        );

        assert!(create_requiring(device, COPY_KERNEL, &[]).is_ok());
        let again = create_requiring(device, COPY_KERNEL, &[fd_requirement()]);
        assert_eq!(
            again.expect_err("the shortage must be returned"),
            fd_shortage()
        );
        assert!(create_requiring(device, COPY_KERNEL, &[]).is_ok());
    });
}

// ERR-49
/// 診断は 2 欄（アダプタの名前・背後実装の名前）で、背後実装の名前は `metal`、アダプタの名前は空でない。
/// 同じ device の 2 回目と、別に作った device でも同じ値を返す。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn diagnostics_report_the_adapter_and_backend_names_over_the_metal_device() {
    within(|| {
        let device = new_device();
        let DeviceDiagnostics {
            adapter_name,
            backend_name,
        } = device.diagnostics();
        println!("diagnostics: adapter_name={adapter_name} backend_name={backend_name}");
        assert_eq!(backend_name, "metal");
        assert!(!adapter_name.trim().is_empty(), "{adapter_name:?}");

        let again = device.diagnostics();
        assert_eq!(again.adapter_name, adapter_name);
        assert_eq!(again.backend_name, backend_name);
        assert_eq!(new_device().diagnostics(), device.diagnostics());
    });
}
