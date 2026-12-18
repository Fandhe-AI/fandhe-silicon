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
