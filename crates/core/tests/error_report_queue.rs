//! 報告の配送の順と、上限つきの列の公開テスト（TASK-140 のポインタのみ）。
//!
//! `ErrorRouter::deliver_report`・`ReportQueue`・`deliver_reports` と、包んだ device が操作から戻る前に列を配ることを確かめる。機材には触れない。

mod scoped_device;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::error_scope::{
    ErrorFilter, ErrorRouter, ErrorScopes, UNCAPTURED_RETENTION_LIMIT, UncapturedErrorNotify,
};
use fandhe_silicon_core::execution::SubmitToken;
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::scoped_device::__backend_scoped;
use fandhe_silicon_core::validation::ValidationReporter;

use scoped_device::Counted;

type Seen = Arc<Mutex<Vec<ContractError>>>;

fn validation(detail: &str) -> ContractError {
    ContractError::ValidationFailed(detail.to_string())
}

fn backend(op: &'static str) -> ContractError {
    ContractError::BackendFailure {
        op,
        backend: BackendKind::Vulkan,
        detail: String::new(),
    }
}

/// 受けた値を記録する関数と、その記録。
fn recorder() -> (Seen, Box<dyn FnMut(ContractError) + Send>) {
    let seen = Seen::default();
    let sink = Arc::clone(&seen);
    (seen, Box::new(move |e| sink.lock().expect("lock").push(e)))
}

fn count(seen: &Seen) -> usize {
    seen.lock().expect("lock").len()
}

fn token() -> SubmitToken {
    SubmitToken::__backend_new(1, 101, 1)
}

// DEV-173
#[test]
fn reports_follow_the_delivery_order() {
    // 範囲あり。
    let router = ErrorRouter::new();
    let reporter = ValidationReporter::new();
    let (vseen, vcb) = recorder();
    let (useen, ucb) = recorder();
    reporter.set_callback(vcb);
    router.set_uncaptured_error_callback(ucb);
    let scope = router.push_error_scope(ErrorFilter::Validation);
    router.deliver_report(Some(&reporter), validation("a"));
    assert_eq!(scope.pop().expect("pop"), Some(validation("a")));
    assert_eq!((count(&vseen), count(&useen)), (0, 0));

    // 範囲なし・検証の口あり。
    router.deliver_report(Some(&reporter), validation("b"));
    assert_eq!((count(&vseen), count(&useen)), (1, 0));

    // 検証の口なし・口あり。
    router.deliver_report(None, validation("c"));
    assert_eq!((count(&vseen), count(&useen)), (1, 1));

    // 全部なし。
    let bare = ErrorRouter::new();
    bare.deliver_report(None, validation("d"));
    assert_eq!(bare.take_uncaptured_errors(), (vec![validation("d")], 0));
}

// DEV-173
#[test]
fn with_validation_routes_queued_reports() {
    let reporter = Arc::new(ValidationReporter::new());
    let (vseen, vcb) = recorder();
    reporter.set_callback(vcb);
    let router = ErrorRouter::with_validation(Arc::clone(&reporter));
    let (useen, ucb) = recorder();
    router.set_uncaptured_error_callback(ucb);
    router.report_queue().push(validation("a"));
    router.deliver_reports();
    assert_eq!((count(&vseen), count(&useen)), (1, 0));

    let plain = ErrorRouter::new();
    let (pseen, pcb) = recorder();
    plain.set_uncaptured_error_callback(pcb);
    plain.report_queue().push(validation("a"));
    plain.deliver_reports();
    assert_eq!(count(&pseen), 1);
}

// DEV-173
#[test]
fn non_validation_reports_skip_the_validation_callback() {
    let reporter = Arc::new(ValidationReporter::new());
    let (vseen, vcb) = recorder();
    reporter.set_callback(vcb);
    let router = ErrorRouter::with_validation(reporter);
    let (useen, ucb) = recorder();
    router.set_uncaptured_error_callback(ucb);
    router.report_queue().push(backend("x"));
    router.deliver_reports();
    assert_eq!((count(&vseen), count(&useen)), (0, 1));
}

// DEV-173
#[test]
fn lost_reports_go_nowhere() {
    let lost = || ContractError::DeviceLost { generation: 1 };
    let router = ErrorRouter::new();
    let (useen, ucb) = recorder();
    let scope = router.push_error_scope(ErrorFilter::Internal);
    router.deliver_report(None, lost());
    assert_eq!(scope.pop().expect("pop"), None);
    router.set_uncaptured_error_callback(ucb);
    router.deliver_report(None, lost());
    let queue = router.report_queue();
    for _ in 0..=UNCAPTURED_RETENTION_LIMIT {
        queue.push(lost());
    }
    router.deliver_reports();
    assert_eq!(count(&useen), 0);
    assert_eq!(router.take_uncaptured_errors(), (vec![], 0));
}

// DEV-174
#[test]
fn a_report_pushed_during_a_call_reaches_the_open_scope() {
    for which in 0..3 {
        let (inner, _, _) = Counted::new(None);
        inner.reports.borrow_mut().push(backend("r"));
        let device = __backend_scoped(Box::new(inner));
        let scope = device.errors().push_error_scope(ErrorFilter::Internal);
        match which {
            0 => assert!(device.memory().allocate(1, BufferUsage::STORAGE).is_ok()),
            1 => {
                let _ = device.queue().poll(token());
            }
            _ => {
                let _ = device.queue().poll_ex(token());
            }
        }
        assert_eq!(scope.pop().expect("pop"), Some(backend("r")), "op {which}");
        assert_eq!(device.errors().take_uncaptured_errors(), (vec![], 0));
    }
}

// DEV-174
#[test]
fn a_report_after_the_scope_closed_goes_to_the_callback() {
    let (inner, _, _) = Counted::new(None);
    let device = __backend_scoped(Box::new(inner));
    let (seen, cb) = recorder();
    device.errors().set_uncaptured_error_callback(cb);
    let scope = device.errors().push_error_scope(ErrorFilter::Internal);
    assert_eq!(scope.pop().expect("pop"), None);
    device.errors().report_queue().push(backend("late"));
    assert_eq!(count(&seen), 0);
    assert!(device.memory().allocate(1, BufferUsage::STORAGE).is_ok());
    assert_eq!(*seen.lock().expect("lock"), vec![backend("late")]);
}

// DEV-174
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn push_from_another_thread_calls_nothing() {
    let (inner, _, _) = Counted::new(None);
    let device = __backend_scoped(Box::new(inner));
    let (seen, cb) = recorder();
    device.errors().set_uncaptured_error_callback(cb);
    let queue = device.errors().report_queue();
    std::thread::spawn(move || queue.push(backend("t")))
        .join()
        .expect("join");
    assert_eq!(count(&seen), 0, "no callback on the pushing thread");
    let scope = device.errors().push_error_scope(ErrorFilter::Internal);
    assert!(device.memory().allocate(1, BufferUsage::STORAGE).is_ok());
    assert_eq!(scope.pop().expect("pop"), Some(backend("t")));
    assert_eq!(count(&seen), 0);
}

// DEV-174
#[test]
fn the_queue_is_bounded() {
    for registered in [false, true] {
        let router = ErrorRouter::new();
        let (seen, cb) = recorder();
        if registered {
            router.set_uncaptured_error_callback(cb);
        }
        let queue = router.report_queue();
        for _ in 0..=UNCAPTURED_RETENTION_LIMIT {
            queue.push(backend("x"));
        }
        router.deliver_reports();
        let (values, overflow) = router.take_uncaptured_errors();
        assert_eq!(overflow, 1, "registered: {registered}");
        if registered {
            assert_eq!(values.len(), 0);
            assert_eq!(count(&seen), UNCAPTURED_RETENTION_LIMIT);
        } else {
            assert_eq!(values.len(), UNCAPTURED_RETENTION_LIMIT);
        }
    }
}

// DEV-174
#[test]
fn a_panicking_callback_keeps_the_rest() {
    let router = ErrorRouter::new();
    let seen = Seen::default();
    let sink = Arc::clone(&seen);
    let first = Arc::new(AtomicUsize::new(0));
    let flag = Arc::clone(&first);
    router.set_uncaptured_error_callback(Box::new(move |e| {
        if flag.fetch_add(1, Ordering::SeqCst) == 0 {
            panic!("callback panic");
        }
        sink.lock().expect("lock").push(e);
    }));
    let queue = router.report_queue();
    for name in ["a", "b", "c"] {
        queue.push(backend(name));
    }
    let result = catch_unwind(AssertUnwindSafe(|| router.deliver_reports()));
    assert!(result.is_err());
    router.deliver_reports();
    assert_eq!(
        *seen.lock().expect("lock"),
        vec![backend("b"), backend("c")]
    );
}

// DEV-174
#[test]
fn the_returned_error_is_copied_before_the_reports() {
    let (inner, _, _) = Counted::new(Some(backend("a")));
    inner.reports.borrow_mut().push(backend("b"));
    let device = __backend_scoped(Box::new(inner));
    let scope = device.errors().push_error_scope(ErrorFilter::Internal);
    assert_eq!(
        device.memory().allocate(1, BufferUsage::STORAGE).err(),
        Some(backend("a"))
    );
    assert_eq!(scope.suppressed_count(), 1);
    assert_eq!(scope.pop().expect("pop"), Some(backend("a")));
}

// DEV-174
#[test]
fn a_reentrant_delivery_does_not_pull_later_reports_into_the_outer_one() {
    let router = Arc::new(ErrorRouter::new());
    let seen = Seen::default();
    let sink = Arc::clone(&seen);
    let inner = Arc::clone(&router);
    let first = Arc::new(AtomicUsize::new(0));
    let flag = Arc::clone(&first);
    router.set_uncaptured_error_callback(Box::new(move |e| {
        sink.lock().expect("lock").push(e);
        if flag.fetch_add(1, Ordering::SeqCst) == 0 {
            // 再入で残りの古い値を配り、その後に新しい値を積む。
            inner.deliver_reports();
            inner.report_queue().push(backend("late"));
        }
    }));
    let queue = router.report_queue();
    queue.push(backend("a"));
    queue.push(backend("b"));
    router.deliver_reports();
    let delivered = seen.lock().expect("lock").clone();
    assert!(
        !delivered.contains(&backend("late")),
        "a report pushed during delivery waits for the next call: {delivered:?}"
    );
    router.deliver_reports();
    assert!(seen.lock().expect("lock").contains(&backend("late")));
}
