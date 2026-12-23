//! 契約の crate の feature `fault-injection` の転送で、捕捉されなかったエラーの口とエラーの範囲を
//! 同じ公開のパスから確かめる（TASK-140 のポインタ）。

use std::sync::{Arc, Mutex};

#[cfg(any(feature = "sync-request", feature = "test-support"))]
use fandhe_silicon_core::capability::BackendKind;
#[cfg(any(feature = "sync-request", feature = "test-support"))]
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::error_scope::{ErrorFilter, ErrorScopes, UncapturedErrorNotify};
use fandhe_silicon_core::fault::FaultHooks;
use fandhe_silicon_core::fault::stub::FaultStub;
use fandhe_silicon_core::validation::ValidationIntake;

fn vf(detail: &str) -> ContractError {
    ContractError::ValidationFailed(detail.to_string())
}

// DEV-173
#[test]
fn uncaptured_report_reaches_the_callback() {
    let stub = FaultStub::new();
    let log = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&log);
    stub.set_uncaptured_error_callback(Box::new(move |e| sink.lock().unwrap().push(e)));
    assert_eq!(stub.simulate_validation_report("a".to_string()), Ok(()));
    assert_eq!(*log.lock().unwrap(), vec![vf("a")]);
}

// DEV-174
#[test]
fn open_scope_captures_before_both_callbacks() {
    let stub = FaultStub::new();
    let validation = Arc::new(Mutex::new(Vec::new()));
    let uncaptured = Arc::new(Mutex::new(Vec::new()));
    let v = Arc::clone(&validation);
    let u = Arc::clone(&uncaptured);
    stub.set_validation_callback(Box::new(move |e| v.lock().unwrap().push(e)));
    stub.set_uncaptured_error_callback(Box::new(move |e| u.lock().unwrap().push(e)));
    let scope = stub.push_error_scope(ErrorFilter::Validation);
    assert_eq!(stub.simulate_validation_report("s".to_string()), Ok(()));
    assert_eq!(scope.pop(), Ok(Some(vf("s"))));
    assert!(validation.lock().unwrap().is_empty());
    assert!(uncaptured.lock().unwrap().is_empty());
}

// DEV-175
#[test]
fn pop_out_of_order_is_rejected() {
    let stub = FaultStub::new();
    let outer = stub.push_error_scope(ErrorFilter::Validation);
    let inner = stub.push_error_scope(ErrorFilter::Validation);
    assert!(matches!(
        outer.pop(),
        Err(ContractError::InvalidArgument(_))
    ));
    assert_eq!(stub.simulate_validation_report("i".to_string()), Ok(()));
    assert_eq!(inner.pop(), Ok(Some(vf("i"))));
}

#[cfg(any(feature = "sync-request", feature = "test-support"))]
struct UnavailableProvider;

#[cfg(any(feature = "sync-request", feature = "test-support"))]
impl DeviceProvider for UnavailableProvider {
    fn request(_req: DeviceRequest) -> Result<Box<dyn Device>, ContractError> {
        Err(ContractError::DeviceUnavailable("synthetic".to_string()))
    }
}

// DEV-176
#[cfg(any(feature = "sync-request", feature = "test-support"))]
#[test]
fn user_provider_reports_failure_as_device_unavailable() {
    let req = DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    };
    let r = UnavailableProvider::request(req);
    assert!(matches!(r, Err(ContractError::DeviceUnavailable(_))));
}
