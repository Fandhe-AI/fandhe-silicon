//! エラーの範囲の入れ子と件数の動きを、公開のパスだけで確かめる（TASK-1450 のポインタ）。

use std::collections::HashSet;
use std::mem::discriminant;
use std::sync::{Arc, Mutex};

use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, FeatureId};
use fandhe_silicon_core::error::{ContractError, IdentityMismatchReason};
use fandhe_silicon_core::error_scope::{
    ErrorFilter, ErrorRouter, ErrorScopes, UncapturedErrorNotify,
};
use fandhe_silicon_core::pipeline_cache::PipelineCacheRejectReason;
use fandhe_silicon_core::value_key::ValueKey;

const KINDS: [ErrorFilter; 3] = [
    ErrorFilter::Validation,
    ErrorFilter::OutOfMemory,
    ErrorFilter::Internal,
];

fn vf(detail: &str) -> ContractError {
    ContractError::ValidationFailed(detail.to_string())
}

/// 検証の種類の値を、渡した順に受け皿へ渡す。
fn record_vf(router: &ErrorRouter, details: &[&str]) {
    for d in details {
        let e = vf(d);
        router.record_returned(ErrorFilter::of(&e), &e);
    }
}

/// 試験の側に持つ、18 値と期待の種類の表。
fn cases() -> Vec<(ContractError, Option<ErrorFilter>)> {
    use ContractError as E;
    let v = Some(ErrorFilter::Validation);
    let o = Some(ErrorFilter::OutOfMemory);
    let i = Some(ErrorFilter::Internal);
    let (op, backend) = ("o", BackendKind::Vulkan);
    let feature = FeatureId("feature:nesting");
    let required = CapabilityLevel::S2;
    let actual = CapabilityLevel::Unsupported;
    let reason = IdentityMismatchReason::Mismatch;
    let (kind, detail) = ("k", "d".to_string());
    let capacity = 4;
    vec![
        (E::InvalidCombination("c".into()), v),
        (E::DeviceUnavailable("u".into()), None),
        (E::DeviceLost { generation: 1 }, None),
        (E::DeviceMismatch, v),
        (E::InvalidArgument("a".into()), v),
        (E::AllocationFailed { requested_bytes: 8 }, o),
        (
            E::ArtifactRejected {
                kind,
                reason: "r".into(),
            },
            v,
        ),
        (vf("v"), v),
        (E::Timeout, None),
        (E::Unsupported { op, backend }, v),
        (
            E::CapabilityInsufficient {
                feature,
                required,
                actual,
            },
            v,
        ),
        (E::DeviceIdentityMismatch { reason }, v),
        (E::UnsupportedExtensionDefault { op }, v),
        (
            E::BackendFailure {
                op,
                backend,
                detail,
            },
            i,
        ),
        (
            E::CapacityExceeded {
                op,
                backend,
                capacity,
            },
            i,
        ),
        (E::PropagatedFailure { op }, i),
        (
            E::LimitInsufficient {
                limit: ValueKey("limit:test"),
                required: 8,
                actual: Some(4),
            },
            v,
        ),
        (
            E::PipelineCacheRejected {
                reason: PipelineCacheRejectReason::OtherDevice,
            },
            v,
        ),
    ]
}

// DEV-306
#[test]
fn empty_scopes_pop_none_with_zero_count() {
    for kind in KINDS {
        let router = ErrorRouter::new();
        let scope = router.push_error_scope(kind);
        assert_eq!(scope.suppressed_count(), 0, "{kind:?}");
        assert_eq!(scope.pop(), Ok(None), "{kind:?}");
    }
}

// DEV-306
#[test]
fn nested_kinds_route_to_the_innermost_match() {
    let table = cases();
    assert_eq!(table.len(), 18);
    let distinct: HashSet<_> = table.iter().map(|(e, _)| discriminant(e)).collect();
    assert_eq!(distinct.len(), 18);

    // 内側が受けた・外側が受けた・どちらも受けない、の組の数。
    let (mut inner_hits, mut outer_hits, mut misses) = (0, 0, 0);
    for outer_kind in KINDS {
        for inner_kind in KINDS {
            for (e, expected) in &table {
                let router = ErrorRouter::new();
                let outer = router.push_error_scope(outer_kind);
                let inner = router.push_error_scope(inner_kind);
                router.record_returned(ErrorFilter::of(e), e);

                let (want_inner, want_outer) = if *expected == Some(inner_kind) {
                    inner_hits += 1;
                    (Some(e.clone()), None)
                } else if *expected == Some(outer_kind) {
                    outer_hits += 1;
                    (None, Some(e.clone()))
                } else {
                    misses += 1;
                    (None, None)
                };
                let at = format!("outer {outer_kind:?} inner {inner_kind:?} value {e:?}");
                assert_eq!(inner.suppressed_count(), 0, "{at}");
                assert_eq!(outer.suppressed_count(), 0, "{at}");
                assert_eq!(inner.pop(), Ok(want_inner), "{at}");
                assert_eq!(outer.pop(), Ok(want_outer), "{at}");
            }
        }
    }
    assert_eq!((inner_hits, outer_hits, misses), (45, 30, 87));
}

// DEV-306
#[test]
fn popped_inner_scope_leaves_the_outer_empty() {
    let router = ErrorRouter::new();
    let outer = router.push_error_scope(ErrorFilter::Validation);
    let inner = router.push_error_scope(ErrorFilter::Validation);
    record_vf(&router, &["a", "b", "c"]);
    assert_eq!(inner.suppressed_count(), 2);
    assert_eq!(inner.pop(), Ok(Some(vf("a"))));
    assert_eq!(outer.suppressed_count(), 0);
    assert_eq!(outer.pop(), Ok(None));
}

// DEV-306
#[test]
fn outer_scope_captures_after_the_inner_is_popped() {
    let router = ErrorRouter::new();
    let outer = router.push_error_scope(ErrorFilter::Validation);
    let inner = router.push_error_scope(ErrorFilter::Validation);
    record_vf(&router, &["a"]);
    assert_eq!(inner.pop(), Ok(Some(vf("a"))));
    record_vf(&router, &["b"]);
    assert_eq!(outer.suppressed_count(), 0);
    assert_eq!(outer.pop(), Ok(Some(vf("b"))));
}

// DEV-306
#[test]
fn dropped_scope_moves_value_and_count_to_an_empty_outer() {
    let router = ErrorRouter::new();
    let outer = router.push_error_scope(ErrorFilter::Validation);
    let inner = router.push_error_scope(ErrorFilter::Validation);
    record_vf(&router, &["a", "b", "c"]);
    drop(inner);
    assert_eq!(outer.suppressed_count(), 2);
    assert_eq!(outer.pop(), Ok(Some(vf("a"))));
    assert_eq!(router.take_uncaptured_errors(), (vec![], 0));
}

// DEV-306
#[test]
fn dropped_scope_adds_to_the_count_of_an_outer_with_a_value() {
    let router = ErrorRouter::new();
    let outer = router.push_error_scope(ErrorFilter::Validation);
    record_vf(&router, &["o"]);
    let inner = router.push_error_scope(ErrorFilter::Validation);
    record_vf(&router, &["a", "b", "c"]);
    drop(inner);
    assert_eq!(outer.suppressed_count(), 3);
    assert_eq!(outer.pop(), Ok(Some(vf("o"))));
    assert_eq!(router.take_uncaptured_errors(), (vec![], 0));
}

// DEV-306
#[test]
fn dropped_outermost_scope_is_retained_without_callback() {
    let router = ErrorRouter::new();
    let scope = router.push_error_scope(ErrorFilter::Validation);
    record_vf(&router, &["a", "b", "c"]);
    drop(scope);
    assert_eq!(router.take_uncaptured_errors(), (vec![vf("a")], 2));
}

// DEV-306
#[test]
fn dropped_outermost_scope_waits_for_the_next_delivery_with_callback() {
    let router = ErrorRouter::new();
    let log = Arc::new(Mutex::new(Vec::new()));
    let l = Arc::clone(&log);
    router.set_uncaptured_error_callback(Box::new(move |e| l.lock().unwrap().push(e)));

    let scope = router.push_error_scope(ErrorFilter::Validation);
    record_vf(&router, &["a", "b", "c"]);
    drop(scope);
    assert_eq!(*log.lock().unwrap(), vec![]);
    assert_eq!(router.take_uncaptured_errors(), (vec![], 2));
    router.deliver_pending();
    assert_eq!(*log.lock().unwrap(), vec![vf("a")]);
    router.deliver_pending();
    assert_eq!(*log.lock().unwrap(), vec![vf("a")]);
}

// DEV-306
#[test]
fn popping_a_non_innermost_scope_moves_its_value_and_count_outward() {
    let router = ErrorRouter::new();
    let outer = router.push_error_scope(ErrorFilter::Validation);
    let middle = router.push_error_scope(ErrorFilter::Validation);
    record_vf(&router, &["a", "b"]);
    let inner = router.push_error_scope(ErrorFilter::Validation);
    assert!(matches!(
        middle.pop(),
        Err(ContractError::InvalidArgument(_))
    ));
    assert_eq!(inner.suppressed_count(), 0);
    assert_eq!(inner.pop(), Ok(None));
    assert_eq!(outer.suppressed_count(), 1);
    assert_eq!(outer.pop(), Ok(Some(vf("a"))));
}

// DEV-306
#[test]
fn reading_the_count_changes_nothing() {
    let router = ErrorRouter::new();
    let scope = router.push_error_scope(ErrorFilter::Validation);
    record_vf(&router, &["a", "b", "c"]);
    assert_eq!(scope.suppressed_count(), 2);
    assert_eq!(scope.suppressed_count(), 2);
    assert_eq!(scope.pop(), Ok(Some(vf("a"))));
}

// DEV-306
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn count_and_value_are_per_thread() {
    use std::sync::Barrier;

    let router = ErrorRouter::new();
    // 積みがスレッドで分かれていなければ、後から開く別のスレッドの範囲が最も内側になる。
    let own = router.push_error_scope(ErrorFilter::Validation);
    let opened = Barrier::new(2);
    let recorded = Barrier::new(2);
    // 待ち合わせの途中で panic すると相手が待ち続けるので、照らしは待ち合わせの後に置く。
    let (before, after, other) = std::thread::scope(|s| {
        let h = s.spawn(|| {
            let scope = router.push_error_scope(ErrorFilter::Validation);
            record_vf(&router, &["w1", "w2"]);
            let before = scope.suppressed_count();
            opened.wait();
            recorded.wait();
            (before, scope.suppressed_count(), scope.pop())
        });
        opened.wait();
        record_vf(&router, &["m1", "m2", "m3"]);
        recorded.wait();
        h.join().unwrap()
    });
    assert_eq!((before, after), (1, 1));
    assert_eq!(other, Ok(Some(vf("w1"))));
    assert_eq!(own.suppressed_count(), 2);
    assert_eq!(own.pop(), Ok(Some(vf("m1"))));
}
