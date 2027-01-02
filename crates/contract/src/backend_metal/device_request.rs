//! Metal の device の作成で、記述子の指定を照らして包む部品（TASK-1423 のポインタ）。
//!
//! Objective-C の型を持たないので、macOS 以外でも組まれて試験が流れる。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::device_descriptor::{DeviceDescriptor, MemoryHints};
use fandhe_silicon_core::device_trace::__backend_begin_trace;
use fandhe_silicon_core::error::ContractError;

/// device が、使い終えたバッファと空の一時資源の領域を再利用に残すか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReleasedMemory {
    /// 再利用の一覧と、空の領域 1 つを残す。
    Keep,
    /// `let_go` は `Pool` を `Native` と読み替え、`finish_transient` は空の領域を全部手放す。
    Return,
}

/// ヒントを device の動きに写す。扱えないヒントは、device を作らずに断る。
///
/// # Errors
///
/// `Performance`・`MemoryUsage` 以外は `ContractError::Unsupported`。
pub(super) fn check_memory_hints(hints: MemoryHints) -> Result<ReleasedMemory, ContractError> {
    match hints {
        MemoryHints::Performance => Ok(ReleasedMemory::Keep),
        MemoryHints::MemoryUsage => Ok(ReleasedMemory::Return),
        _ => Err(ContractError::Unsupported {
            op: "request(memory hints)",
            backend: BackendKind::Metal,
        }),
    }
}

/// 作った device を申告に当て、記録を始めて包む。値の誤りは呼ぶ側が照らしておく。
///
/// 失敗したら `device` を落としてから返す（共有の device は参照を 1 つ手放すだけ）。
///
/// # Errors
///
/// 申告が満たされなければ `CapabilityInsufficient`・`LimitInsufficient`（値の形の誤りは `InvalidArgument`）、
/// 記録を始められなければ `DeviceUnavailable`。
pub(super) fn finish_request(
    device: Box<dyn Device>,
    descriptor: &DeviceDescriptor,
) -> Result<Box<dyn Device>, ContractError> {
    descriptor.check_requirements(&*device)?;
    let trace = __backend_begin_trace(&descriptor.trace)?;
    Ok(fandhe_silicon_core::scoped_device::__backend_scoped_with_trace(device, trace))
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use fandhe_silicon_core::capability::{CapabilityLevel, FeatureId};
    use fandhe_silicon_core::capability_requirement::Requirement;
    use fandhe_silicon_core::device::{
        DeviceOwnership, DeviceRequest, NativeDeviceHandle, Profile, TraceStatus,
    };
    use fandhe_silicon_core::device_descriptor::{RequiredLimitValue, Trace};
    use fandhe_silicon_core::feature_key::FEATURE_MAPPABLE_PRIMARY_BUFFERS;
    use fandhe_silicon_core::memory::{BufferUsage, PAGEABLE_DEVICE_MEMORY};
    use fandhe_silicon_core::stub_device::StubDevice;
    use fandhe_silicon_core::value_key::LIMIT_MAX_BIND_GROUPS;

    use super::*;

    const MISSING: FeatureId = FeatureId("feature:TEST_MISSING");

    /// `StubDevice` と、device が落ちると持ち主が 1 つに戻る印。
    fn stub() -> (Box<dyn Device>, Arc<()>) {
        let token = Arc::new(());
        let device = StubDevice::new(DeviceRequest {
            backend: BackendKind::Metal,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::Imported {
                native: NativeDeviceHandle::new(Arc::clone(&token)),
            },
        });
        (Box::new(device), token)
    }

    /// 断られることと、device が落ちたことを確かめて、エラーを返す。
    fn refused(descriptor: &DeviceDescriptor) -> ContractError {
        let (device, token) = stub();
        let Err(e) = finish_request(device, descriptor) else {
            panic!("finish_request must refuse");
        };
        assert_eq!(Arc::strong_count(&token), 1);
        e
    }

    fn require(feature: FeatureId) -> Requirement {
        Requirement {
            feature,
            required: CapabilityLevel::S2,
        }
    }

    /// cargo の出力先の中の、この試験だけのディレクトリ。
    fn trace_dir(name: &str) -> PathBuf {
        let exe = std::env::current_exe().expect("current_exe");
        let dir = exe.parent().expect("parent").join(format!(
            "metal-device-request-{name}-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create_dir_all");
        dir
    }

    fn files(dir: &Path) -> BTreeSet<PathBuf> {
        std::fs::read_dir(dir)
            .expect("read_dir")
            .map(|entry| entry.expect("entry").path())
            .collect()
    }

    fn lines(path: &Path) -> usize {
        std::fs::read_to_string(path).expect("read").lines().count()
    }

    #[test]
    fn performance_keeps_memory_usage_returns_and_manual_is_refused() {
        assert_eq!(
            check_memory_hints(MemoryHints::Performance),
            Ok(ReleasedMemory::Keep)
        );
        assert_eq!(
            check_memory_hints(MemoryHints::MemoryUsage),
            Ok(ReleasedMemory::Return)
        );
        assert_eq!(
            check_memory_hints(MemoryHints::Manual {
                min_block_bytes: 1,
                max_block_bytes: 2,
            }),
            Err(ContractError::Unsupported {
                op: "request(memory hints)",
                backend: BackendKind::Metal,
            })
        );
    }

    #[test]
    fn no_claim_wraps_without_a_recording() {
        let (device, _token) = stub();
        let device = finish_request(device, &DeviceDescriptor::default()).expect("no claim");
        assert_eq!(device.trace_status(), TraceStatus::NotRecording);
    }

    #[test]
    fn a_met_claim_changes_neither_the_query_nor_the_limits() {
        let mut descriptor = DeviceDescriptor::default();
        descriptor
            .required_features
            .push(require(FEATURE_MAPPABLE_PRIMARY_BUFFERS));
        let (device, _token) = stub();
        let claimed = finish_request(device, &descriptor).expect("met claim");
        let (device, _token) = stub();
        let plain = finish_request(device, &DeviceDescriptor::default()).expect("no claim");
        assert_eq!(
            claimed.query(FEATURE_MAPPABLE_PRIMARY_BUFFERS),
            plain.query(FEATURE_MAPPABLE_PRIMARY_BUFFERS)
        );
        assert_eq!(claimed.limits(), plain.limits());
    }

    #[test]
    fn claims_are_checked_before_the_recording_and_refusals_drop_the_device() {
        let dir = trace_dir("order");
        let mut descriptor = DeviceDescriptor::default();
        descriptor.required_features.push(require(MISSING));
        descriptor
            .required_limits
            .push((LIMIT_MAX_BIND_GROUPS, RequiredLimitValue::Integer(1)));
        descriptor.pageable_device_memory = true;
        descriptor.trace = Trace::Directory(dir.join("missing"));

        assert!(matches!(
            refused(&descriptor),
            ContractError::CapabilityInsufficient { feature, .. } if feature == MISSING
        ));
        descriptor.required_features.clear();
        assert_eq!(
            refused(&descriptor),
            ContractError::LimitInsufficient {
                limit: LIMIT_MAX_BIND_GROUPS,
                required: 1,
                actual: None,
            }
        );
        descriptor.required_limits.clear();
        assert!(matches!(
            refused(&descriptor),
            ContractError::CapabilityInsufficient { feature, .. } if feature == PAGEABLE_DEVICE_MEMORY
        ));
        descriptor.pageable_device_memory = false;
        assert!(matches!(
            refused(&descriptor),
            ContractError::DeviceUnavailable(_)
        ));
        assert!(!dir.join("missing").exists());
    }

    #[test]
    fn a_recording_is_made_only_for_an_accepted_device_that_asks_for_it() {
        let dir = trace_dir("record");
        let before = files(&dir);

        let mut short = DeviceDescriptor::default();
        short.trace = Trace::Directory(dir.clone());
        short.required_features.push(require(MISSING));
        refused(&short);
        let (device, _token) = stub();
        drop(finish_request(device, &DeviceDescriptor::default()).expect("off"));
        assert_eq!(files(&dir), before);

        let mut descriptor = DeviceDescriptor::default();
        descriptor.trace = Trace::Directory(dir.clone());
        let (device, _token) = stub();
        let device = finish_request(device, &descriptor).expect("recording");
        assert_eq!(device.trace_status(), TraceStatus::Recording);
        let after = files(&dir);
        let new: Vec<&PathBuf> = after.difference(&before).collect();
        assert_eq!(new.len(), 1);
        let count = lines(new[0]);
        device
            .memory()
            .allocate(4, BufferUsage::STORAGE)
            .expect("allocate");
        assert!(lines(new[0]) > count);
    }
}
