//! 上の層の `UpperDevice::push_error_scope`・`UpperDevice::on_uncaptured_error` が、
//! 契約の `errors()` の部品へ委譲することの統合テスト（TASK-2397）。
//!
//! 試験用の device の `errors()` へ直接エラーを流し、範囲の捕捉と口への通知を確かめる。

mod common;

use std::sync::{Arc, Mutex};

use common::{Overrides, Recorder};
use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::error_scope::ErrorFilter;
use fandhe_silicon_upper::UpperDevice;

#[test]
fn push_error_scope_captures_matching_error_and_pop_returns_it() {
    let dev = Recorder::new(Overrides::default());
    let upper = UpperDevice::new(&dev);
    let scope = upper.push_error_scope(ErrorFilter::Validation);
    let err = ContractError::InvalidArgument("injected".to_string());
    dev.errors()
        .record_returned(Some(ErrorFilter::Validation), &err);
    assert_eq!(scope.pop(), Ok(Some(err)));
    // 範囲の操作は契約の queue の操作を呼ばない。
    assert!(dev.calls().is_empty());
}

#[test]
fn push_error_scope_ignores_non_matching_kind() {
    let dev = Recorder::new(Overrides::default());
    let upper = UpperDevice::new(&dev);
    let scope = upper.push_error_scope(ErrorFilter::Validation);
    let oom = ContractError::AllocationFailed {
        requested_bytes: 16,
    };
    dev.errors()
        .record_returned(Some(ErrorFilter::OutOfMemory), &oom);
    assert_eq!(scope.pop(), Ok(None));
}

#[test]
fn on_uncaptured_error_registers_handler_that_is_notified() {
    let dev = Recorder::new(Overrides::default());
    let upper = UpperDevice::new(&dev);
    let log: Arc<Mutex<Vec<ContractError>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&log);
    upper.on_uncaptured_error(Box::new(move |e| sink.lock().unwrap().push(e)));
    let err = ContractError::InvalidArgument("uncaptured".to_string());
    dev.errors().deliver_uncaptured(err.clone());
    assert_eq!(*log.lock().unwrap(), vec![err]);
}

/// 包んだ試験用の device。包みは操作が返した `Err` を `errors()` の範囲へ写す。
fn scoped_stub() -> Box<dyn Device> {
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::scoped_device::__backend_scoped;
    use fandhe_silicon_core::stub_device::StubDevice;

    __backend_scoped(Box::new(StubDevice::new(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    })))
}

/// `other` の queue へ 1 件投入した印を返す。別の device の `wait_blocking` が `Err` を返す元になる。
#[cfg(any(feature = "native-blocking-wait", target_arch = "wasm32"))]
fn foreign_submit(other: &dyn Device) -> fandhe_silicon_upper::SubmitId {
    let queue = UpperDevice::new(other).queue();
    queue
        .submit(queue.create_command_encoder().finish())
        .expect("submit")
}

// UPPER-72
#[cfg(feature = "native-blocking-wait")]
#[test]
fn scope_captures_returned_error_as_is() {
    let a = scoped_stub();
    let b = scoped_stub();
    let id_b = foreign_submit(&*b);
    let upper = UpperDevice::new(&*a);
    let scope = upper.push_error_scope(ErrorFilter::Validation);
    let returned = upper.queue().wait_blocking(id_b, None);
    assert_eq!(returned, Err(ContractError::DeviceMismatch));
    assert_eq!(scope.pop(), Ok(returned.err()));
}

// UPPER-72
#[test]
fn scope_without_error_pops_none() {
    let dev = scoped_stub();
    let scope = UpperDevice::new(&*dev).push_error_scope(ErrorFilter::Validation);
    assert_eq!(scope.pop(), Ok(None));
}

// UPPER-72
#[cfg(feature = "native-blocking-wait")]
#[test]
fn scope_kind_mismatch_is_skipped() {
    let a = scoped_stub();
    let b = scoped_stub();
    let id_b = foreign_submit(&*b);
    let upper = UpperDevice::new(&*a);
    let scope = upper.push_error_scope(ErrorFilter::OutOfMemory);
    assert_eq!(
        upper.queue().wait_blocking(id_b, None),
        Err(ContractError::DeviceMismatch)
    );
    assert_eq!(scope.pop(), Ok(None));
}

// UPPER-72
#[test]
fn non_innermost_pop_is_rejected() {
    let dev = scoped_stub();
    let upper = UpperDevice::new(&*dev);
    let outer = upper.push_error_scope(ErrorFilter::Validation);
    let inner = upper.push_error_scope(ErrorFilter::Validation);
    assert!(matches!(
        outer.pop(),
        Err(ContractError::InvalidArgument(_))
    ));
    // 続けて内側を閉じても panic せず値が返る。
    let _ = inner.pop();
}

// UPPER-73
#[test]
fn uncaptured_error_reaches_handler_as_is() {
    let dev = scoped_stub();
    let upper = UpperDevice::new(&*dev);
    let log: Arc<Mutex<Vec<ContractError>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&log);
    upper.on_uncaptured_error(Box::new(move |e| sink.lock().unwrap().push(e)));
    let err = ContractError::InvalidArgument("uncaptured".to_string());
    dev.errors().deliver_uncaptured(err.clone());
    assert_eq!(*log.lock().unwrap(), vec![err]);
}

// UPPER-73
#[test]
fn uncaptured_without_handler_is_retained() {
    use fandhe_silicon_core::error_scope::UncapturedErrorNotify;

    let dev = scoped_stub();
    let err = ContractError::InvalidArgument("retained".to_string());
    dev.errors().deliver_uncaptured(err.clone());
    assert_eq!(dev.errors().take_uncaptured_errors(), (vec![err], 0));
}

// UPPER-76
#[cfg(target_arch = "wasm32")]
#[test]
fn wasm_callbacks_accept_non_send() {
    use std::rc::Rc;

    let dev = scoped_stub();
    let upper = UpperDevice::new(&*dev);
    let queue = upper.queue();
    let id = foreign_submit(&*dev);
    let local = Rc::new(0u8);
    let captured = Rc::clone(&local);
    queue.on_submitted_work_done(
        id,
        Box::new(move |_| {
            let _ = &captured;
        }),
    );
    let captured = Rc::clone(&local);
    upper.on_uncaptured_error(Box::new(move |_| {
        let _ = &captured;
    }));
}
