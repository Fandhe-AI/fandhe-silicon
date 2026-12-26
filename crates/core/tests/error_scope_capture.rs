//! エラーの範囲が自分の種類の値だけを捕捉することを、公開のパスだけで確かめる（TASK-1450 のポインタ）。

use std::collections::HashSet;
use std::mem::discriminant;
use std::sync::{Arc, Mutex};

use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, FeatureId};
use fandhe_silicon_core::error::{ContractError, DeviceLostReason, IdentityMismatchReason};
use fandhe_silicon_core::error_scope::{
    ErrorFilter, ErrorRouter, ErrorScopes, UncapturedErrorNotify,
};
use fandhe_silicon_core::fault::FaultHooks;
use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};
use fandhe_silicon_core::fault::stub::FaultStub;
use fandhe_silicon_core::pipeline_cache::PipelineCacheRejectReason;
use fandhe_silicon_core::validation::ValidationIntake;
use fandhe_silicon_core::value_key::ValueKey;

const FEATURE: FeatureId = FeatureId("feature:capture");
const KINDS: [ErrorFilter; 3] = [
    ErrorFilter::Validation,
    ErrorFilter::OutOfMemory,
    ErrorFilter::Internal,
];

fn vf(detail: &str) -> ContractError {
    ContractError::ValidationFailed(detail.to_string())
}

/// `Err(e)` を種類つきで受け皿へ渡し、`r` はそのまま返す。
fn record<T>(router: &ErrorRouter, r: Result<T, ContractError>) -> Result<T, ContractError> {
    if let Err(e) = &r {
        router.record_returned(ErrorFilter::of(e), e);
    }
    r
}

fn oom(n: u64) -> ContractError {
    let d = FaultInjecting::new((), FaultScript::AllocationFails);
    d.allocate_with::<(), _>(n, |_, _| Ok(())).unwrap_err()
}

fn backend_failure(detail: &str) -> ContractError {
    let d = FaultInjecting::new(
        (),
        FaultScript::RuntimeError {
            backend: BackendKind::Vulkan,
            detail: detail.to_string(),
        },
    );
    d.wait_blocking_with(|_| Ok(())).unwrap_err()
}

fn timeout() -> ContractError {
    let d = FaultInjecting::new((), FaultScript::CompletionUnknown);
    d.wait_blocking_with(|_| Ok(())).unwrap_err()
}

fn insufficient() -> ContractError {
    let d = FaultInjecting::new(
        (),
        FaultScript::CapabilityInsufficient {
            feature: FEATURE,
            required: CapabilityLevel::S2,
        },
    );
    d.create_pipeline_with::<(), _>(|_| Ok(())).unwrap_err()
}

/// 試験の側に持つ、18 値と期待の種類の表。
fn cases() -> Vec<(ContractError, Option<ErrorFilter>)> {
    use ErrorFilter::{Internal, OutOfMemory, Validation};
    vec![
        (
            ContractError::InvalidCombination("c".into()),
            Some(Validation),
        ),
        (ContractError::DeviceUnavailable("u".into()), None),
        (ContractError::DeviceLost { generation: 1 }, None),
        (ContractError::DeviceMismatch, Some(Validation)),
        (ContractError::InvalidArgument("a".into()), Some(Validation)),
        (
            ContractError::AllocationFailed { requested_bytes: 8 },
            Some(OutOfMemory),
        ),
        (
            ContractError::ArtifactRejected {
                kind: "k",
                reason: "r".into(),
            },
            Some(Validation),
        ),
        (vf("v"), Some(Validation)),
        (ContractError::Timeout, None),
        (
            ContractError::Unsupported {
                op: "o",
                backend: BackendKind::Metal,
            },
            Some(Validation),
        ),
        (
            ContractError::CapabilityInsufficient {
                feature: FEATURE,
                required: CapabilityLevel::S2,
                actual: CapabilityLevel::Unsupported,
            },
            Some(Validation),
        ),
        (
            ContractError::DeviceIdentityMismatch {
                reason: IdentityMismatchReason::Mismatch,
            },
            Some(Validation),
        ),
        (
            ContractError::UnsupportedExtensionDefault { op: "o" },
            Some(Validation),
        ),
        (
            ContractError::BackendFailure {
                op: "o",
                backend: BackendKind::Cuda,
                detail: "d".into(),
            },
            Some(Internal),
        ),
        (
            ContractError::CapacityExceeded {
                op: "o",
                backend: BackendKind::Vulkan,
                capacity: 4,
            },
            Some(Internal),
        ),
        (ContractError::PropagatedFailure { op: "o" }, Some(Internal)),
        (
            ContractError::LimitInsufficient {
                limit: ValueKey("limit:test"),
                required: 8,
                actual: Some(4),
            },
            Some(Validation),
        ),
        (
            ContractError::PipelineCacheRejected {
                reason: PipelineCacheRejectReason::OtherDevice,
            },
            Some(Validation),
        ),
    ]
}

// DEV-303
#[test]
fn validation_scope_captures_report_and_returned_error() {
    let stub = FaultStub::new();
    let scope = stub.push_error_scope(ErrorFilter::Validation);
    assert_eq!(stub.simulate_validation_report("r".to_string()), Ok(()));
    assert_eq!(scope.pop(), Ok(Some(vf("r"))));

    let router = ErrorRouter::new();
    let scope = router.push_error_scope(ErrorFilter::Validation);
    let d = FaultInjecting::new(
        (),
        FaultScript::CapabilityInsufficient {
            feature: FEATURE,
            required: CapabilityLevel::S2,
        },
    );
    let r = record(&router, d.create_pipeline_with::<(), _>(|_| Ok(())));
    assert_eq!(r, Err(insufficient()));
    assert_eq!(scope.pop(), Ok(Some(insufficient())));
}

// DEV-304
#[test]
fn out_of_memory_scope_captures_allocation_failure() {
    let router = ErrorRouter::new();
    let scope = router.push_error_scope(ErrorFilter::OutOfMemory);
    let d = FaultInjecting::new((), FaultScript::AllocationFails);
    let r = record(&router, d.allocate_with::<(), _>(16, |_, _| Ok(())));
    let expected = ContractError::AllocationFailed {
        requested_bytes: 16,
    };
    assert_eq!(r, Err(expected.clone()));
    assert_eq!(scope.pop(), Ok(Some(expected)));
}

// DEV-305
#[test]
fn internal_scope_captures_backend_failure() {
    let router = ErrorRouter::new();
    let scope = router.push_error_scope(ErrorFilter::Internal);
    let d = FaultInjecting::new(
        (),
        FaultScript::RuntimeError {
            backend: BackendKind::Vulkan,
            detail: "boom".to_string(),
        },
    );
    let r = record(&router, d.wait_blocking_with(|_| Ok(())));
    let expected = ContractError::BackendFailure {
        op: "wait_blocking",
        backend: BackendKind::Vulkan,
        detail: "boom".to_string(),
    };
    assert_eq!(r, Err(expected.clone()));
    assert_eq!(scope.pop(), Ok(Some(expected)));
}

/// 別の種類 → a → 別の種類 → b の順に渡し、`pop` が a で件数が 1 になることを確かめる。
fn first_match_kept(kind: ErrorFilter, other: &ContractError, a: ContractError, b: ContractError) {
    let router = ErrorRouter::new();
    let scope = router.push_error_scope(kind);
    for e in [other, &a, other, &b] {
        router.record_returned(ErrorFilter::of(e), e);
    }
    assert_eq!(scope.suppressed_count(), 1);
    assert_eq!(scope.pop(), Ok(Some(a)));
}

// DEV-303
#[test]
fn validation_scope_keeps_the_first_matching_error() {
    first_match_kept(ErrorFilter::Validation, &oom(1), vf("a"), vf("b"));
}

// DEV-304
#[test]
fn out_of_memory_scope_keeps_the_first_matching_error() {
    first_match_kept(ErrorFilter::OutOfMemory, &vf("x"), oom(16), oom(32));
}

// DEV-305
#[test]
fn internal_scope_keeps_the_first_matching_error() {
    first_match_kept(
        ErrorFilter::Internal,
        &vf("x"),
        backend_failure("a"),
        backend_failure("b"),
    );
}

// DEV-307
#[test]
fn every_error_enters_only_the_scope_of_its_kind() {
    let table = cases();
    assert_eq!(table.len(), 18);
    let kinds: HashSet<_> = table.iter().map(|(e, _)| discriminant(e)).collect();
    assert_eq!(kinds.len(), 18);

    let mut runs = 0;
    for (e, expected) in &table {
        assert_eq!(ErrorFilter::of(e), *expected, "of({e:?})");
        for scope_kind in KINDS {
            for via in ["record_returned", "capture_unreturned"] {
                let router = ErrorRouter::new();
                let scope = router.push_error_scope(scope_kind);
                if via == "record_returned" {
                    router.record_returned(ErrorFilter::of(e), e);
                } else {
                    let _ = router.capture_unreturned(ErrorFilter::of(e), e.clone());
                }
                let enters =
                    *expected == Some(scope_kind) && !matches!(e, ContractError::DeviceLost { .. });
                let want = enters.then(|| e.clone());
                assert_eq!(
                    scope.pop(),
                    Ok(want),
                    "value {e:?} scope {scope_kind:?} via {via}"
                );
                runs += 1;
            }
        }
    }
    assert_eq!(runs, 108);
}

#[test]
fn capture_unreturned_returns_only_what_no_scope_took() {
    let router = ErrorRouter::new();
    let scope = router.push_error_scope(ErrorFilter::Validation);
    assert_eq!(
        router.capture_unreturned(Some(ErrorFilter::Validation), vf("in")),
        None
    );
    let e = oom(8);
    assert_eq!(
        router.capture_unreturned(ErrorFilter::of(&e), e.clone()),
        Some(e)
    );
    assert_eq!(
        router.capture_unreturned(None, ContractError::Timeout),
        Some(ContractError::Timeout)
    );
    let u = ContractError::DeviceUnavailable("u".into());
    assert_eq!(router.capture_unreturned(None, u.clone()), Some(u));
    assert_eq!(scope.pop(), Ok(Some(vf("in"))));

    let scope = router.push_error_scope(ErrorFilter::Validation);
    let lost = ContractError::DeviceLost { generation: 3 };
    assert_eq!(router.capture_unreturned(None, lost.clone()), None);
    assert_eq!(
        router.capture_unreturned(Some(ErrorFilter::Validation), lost),
        None
    );
    assert_eq!(scope.suppressed_count(), 0);
    assert_eq!(scope.pop(), Ok(None));
}

// DEV-305
#[test]
fn timeout_and_device_lost_enter_no_scope() {
    let router = ErrorRouter::new();
    let s1 = router.push_error_scope(ErrorFilter::Validation);
    let s2 = router.push_error_scope(ErrorFilter::OutOfMemory);
    let s3 = router.push_error_scope(ErrorFilter::Internal);
    let r = record(&router, Err::<(), _>(timeout()));
    assert_eq!(r, Err(ContractError::Timeout));
    assert_eq!(s3.pop(), Ok(None));
    assert_eq!(s2.pop(), Ok(None));
    assert_eq!(s1.pop(), Ok(None));

    let stub = FaultStub::new();
    let s1 = stub.push_error_scope(ErrorFilter::Validation);
    let s2 = stub.push_error_scope(ErrorFilter::OutOfMemory);
    let s3 = stub.push_error_scope(ErrorFilter::Internal);
    assert_eq!(stub.simulate_device_lost(DeviceLostReason::Unknown), Ok(()));
    assert_eq!(s3.pop(), Ok(None));
    assert_eq!(s2.pop(), Ok(None));
    assert_eq!(s1.pop(), Ok(None));
}

// DEV-303
#[test]
fn captured_reports_reach_no_callback() {
    let stub = FaultStub::new();
    let validation = Arc::new(Mutex::new(0u32));
    let uncaptured = Arc::new(Mutex::new(0u32));
    let v = Arc::clone(&validation);
    stub.set_validation_callback(Box::new(move |_| *v.lock().unwrap() += 1));
    let u = Arc::clone(&uncaptured);
    stub.set_uncaptured_error_callback(Box::new(move |_| *u.lock().unwrap() += 1));

    let scope = stub.push_error_scope(ErrorFilter::Validation);
    for d in ["1", "2", "3"] {
        assert_eq!(stub.simulate_validation_report(d.to_string()), Ok(()));
    }
    assert_eq!(scope.suppressed_count(), 2);
    assert_eq!(scope.pop(), Ok(Some(vf("1"))));
    assert_eq!(stub.take_uncaptured_errors(), (vec![], 0));
    assert_eq!(*validation.lock().unwrap(), 0);
    assert_eq!(*uncaptured.lock().unwrap(), 0);
    let _ = stub.arm_gate();
    assert_eq!(*validation.lock().unwrap(), 0);
    assert_eq!(*uncaptured.lock().unwrap(), 0);
}

// DEV-307
#[test]
fn captured_value_keeps_its_kind_and_message() {
    for (kind, e) in [
        (ErrorFilter::Validation, vf("m")),
        (ErrorFilter::OutOfMemory, oom(16)),
        (ErrorFilter::Internal, backend_failure("m")),
    ] {
        let router = ErrorRouter::new();
        let scope = router.push_error_scope(kind);
        router.record_returned(ErrorFilter::of(&e), &e);
        let got = scope.pop().unwrap().expect("captured");
        assert_eq!(ErrorFilter::of(&got), Some(kind));
        assert_eq!(got.to_string(), e.to_string());
        assert!(!got.to_string().is_empty());
    }
}
