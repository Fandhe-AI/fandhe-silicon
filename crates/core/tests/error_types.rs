//! エラー・完了状態・理由の型を、別の crate から構築できることだけを確かめる最小の試験（TASK-269 の 2/8）。
//!
//! 拡張性・フィールドの読み戻し・`Debug` の書式は後の段で確かめる。

use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, CapabilityQuery, FeatureId};
use fandhe_silicon_core::error::{
    CompletionState, CompletionStateEx, ContractError, DeviceLostReason, IdentityMismatchReason,
    RetryPolicy, UnsupportedReason,
};
use fandhe_silicon_core::pipeline_cache::PipelineCacheRejectReason;
use fandhe_silicon_core::value_key::ValueKey;

#[test]
fn contract_error_variants_construct_and_clone() {
    let values = vec![
        ContractError::InvalidCombination("a".into()),
        ContractError::DeviceUnavailable("a".into()),
        ContractError::DeviceLost { generation: 1 },
        ContractError::DeviceMismatch,
        ContractError::InvalidArgument("a".into()),
        ContractError::AllocationFailed { requested_bytes: 8 },
        ContractError::ArtifactRejected {
            kind: "k",
            reason: "r".into(),
        },
        ContractError::ValidationFailed("a".into()),
        ContractError::Timeout,
        ContractError::Unsupported {
            op: "o",
            backend: BackendKind::Metal,
        },
        ContractError::CapabilityInsufficient {
            feature: FeatureId("f"),
            required: CapabilityLevel::S3,
            actual: CapabilityLevel::S0,
        },
        ContractError::DeviceIdentityMismatch {
            reason: IdentityMismatchReason::Mismatch,
        },
        ContractError::UnsupportedExtensionDefault { op: "o" },
        ContractError::BackendFailure {
            op: "o",
            backend: BackendKind::Vulkan,
            detail: "d".into(),
        },
        ContractError::CapacityExceeded {
            op: "o",
            backend: BackendKind::Cuda,
            capacity: 4,
        },
        ContractError::PropagatedFailure { op: "o" },
        ContractError::LimitInsufficient {
            limit: ValueKey("limit:test"),
            required: 8,
            actual: Some(4),
        },
        ContractError::PipelineCacheRejected {
            reason: PipelineCacheRejectReason::OtherDevice,
        },
    ];
    assert_eq!(values.len(), 18);
    for v in &values {
        assert_eq!(&v.clone(), v);
    }
}

#[test]
fn other_types_construct_and_clone() {
    let lost = [
        DeviceLostReason::Destroyed,
        DeviceLostReason::Unknown,
        DeviceLostReason::ValidationError("v".into()),
        DeviceLostReason::Unrecoverable("u".into()),
    ];
    for v in &lost {
        assert_eq!(&v.clone(), v);
    }
    for v in [
        CompletionState::Pending,
        CompletionState::Complete,
        CompletionState::Lost,
    ] {
        assert_eq!(v, v.clone());
    }
    for v in [
        CompletionStateEx::Pending,
        CompletionStateEx::Complete,
        CompletionStateEx::RuntimeError,
        CompletionStateEx::Lost,
        CompletionStateEx::Unknown,
    ] {
        assert_eq!(v, v.clone());
    }
    for v in [RetryPolicy::IdempotentSafe, RetryPolicy::NotIdempotent] {
        assert_eq!(v, v.clone());
    }
    for v in [
        IdentityMismatchReason::Mismatch,
        IdentityMismatchReason::Undeterminable,
    ] {
        assert_eq!(v, v.clone());
    }
    for v in [
        UnsupportedReason::NoApi,
        UnsupportedReason::NotSupported,
        UnsupportedReason::UnknownFeature,
        UnsupportedReason::ProvidedBySameGpu {
            backend: BackendKind::Vulkan,
        },
        UnsupportedReason::RequiresBackend {
            backend: BackendKind::Vulkan,
        },
        UnsupportedReason::ProvidedByAlternative {
            feature: FeatureId("cap:ALTERNATIVE"),
        },
        UnsupportedReason::Undocumented,
    ] {
        assert_eq!(v, v.clone());
    }
    for v in [
        BackendKind::Metal,
        BackendKind::Vulkan,
        BackendKind::Cuda,
        BackendKind::Dx12Compute,
        BackendKind::Gl,
    ] {
        assert_eq!(v, v.clone());
    }
    assert_ne!(CapabilityLevel::S0, CapabilityLevel::Unsupported);
}

/// `backend` だけが違う `ProvidedBySameGpu` と `RequiresBackend`、`feature` だけが違う `ProvidedByAlternative` を含めて、理由の値はどの 2 つも等しくない（TASK-1227 のポインタ）。
#[test]
fn unsupported_reasons_are_distinct() {
    let provided = |backend| UnsupportedReason::ProvidedBySameGpu { backend };
    let requires = |backend| UnsupportedReason::RequiresBackend { backend };
    let all = [
        UnsupportedReason::NoApi,
        UnsupportedReason::NotSupported,
        UnsupportedReason::UnknownFeature,
        provided(BackendKind::Metal),
        provided(BackendKind::Vulkan),
        provided(BackendKind::Cuda),
        provided(BackendKind::Dx12Compute),
        provided(BackendKind::Gl),
        requires(BackendKind::Vulkan),
        requires(BackendKind::Gl),
        UnsupportedReason::ProvidedByAlternative {
            feature: FeatureId("cap:ALTERNATIVE"),
        },
        UnsupportedReason::ProvidedByAlternative {
            feature: FeatureId("cap:OTHER"),
        },
        UnsupportedReason::Undocumented,
    ];
    for (i, a) in all.iter().enumerate() {
        for (j, b) in all.iter().enumerate() {
            assert_eq!(i == j, a == b, "{a:?} {b:?}");
        }
    }
}

/// 能力の問合せの値に入れて写しても、`ProvidedBySameGpu` の `backend` をそのまま読める（TASK-1227 のポインタ）。
#[test]
fn provided_by_same_gpu_backend_is_readable_from_a_copied_query() {
    for backend in [
        BackendKind::Metal,
        BackendKind::Vulkan,
        BackendKind::Cuda,
        BackendKind::Dx12Compute,
        BackendKind::Gl,
    ] {
        let query = CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::ProvidedBySameGpu { backend }),
            evidence: None,
        };
        let copied = query;
        assert_eq!(copied, query);
        let Some(UnsupportedReason::ProvidedBySameGpu { backend: read }) =
            copied.unsupported_reason
        else {
            panic!("unexpected reason: {copied:?}");
        };
        assert_eq!(read, backend);
    }
}
