//! 捕捉されなかったエラーの口・エラーの範囲・見本の配送の順を、公開のパスだけで項目ごとに確かめる
//! （TASK-140 のポインタ）。

use std::sync::{Arc, Mutex};

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, DeviceLostReason};
use fandhe_silicon_core::error_scope::{
    ErrorFilter, ErrorRouter, ErrorScopes, UNCAPTURED_RETENTION_LIMIT, UncapturedErrorNotify,
};
use fandhe_silicon_core::fault::FaultHooks;
use fandhe_silicon_core::fault::stub::FaultStub;
use fandhe_silicon_core::validation::ValidationIntake;

type Log = Arc<Mutex<Vec<ContractError>>>;

fn new_log() -> Log {
    Arc::new(Mutex::new(Vec::new()))
}

fn log_len(log: &Log) -> usize {
    log.lock().unwrap().len()
}

fn uncaptured_into(stub: &FaultStub) -> Log {
    let log = new_log();
    let sink = Arc::clone(&log);
    stub.set_uncaptured_error_callback(Box::new(move |e| sink.lock().unwrap().push(e)));
    log
}

fn validation_into(stub: &FaultStub) -> Log {
    let log = new_log();
    let sink = Arc::clone(&log);
    stub.set_validation_callback(Box::new(move |e| sink.lock().unwrap().push(e)));
    log
}

fn report(stub: &FaultStub, detail: &str) {
    assert_eq!(stub.simulate_validation_report(detail.to_string()), Ok(()));
}

fn vf(detail: &str) -> ContractError {
    ContractError::ValidationFailed(detail.to_string())
}

// DEV-173
#[test]
fn uncaptured_report_reaches_the_callback() {
    let stub = FaultStub::new();
    let log = uncaptured_into(&stub);
    report(&stub, "a");
    assert_eq!(*log.lock().unwrap(), vec![vf("a")]);
    assert_eq!(stub.take_uncaptured_errors(), (vec![], 0));
}

// DEV-173
#[test]
fn uncaptured_report_is_retained_without_callback() {
    let stub = FaultStub::new();
    assert_eq!(UNCAPTURED_RETENTION_LIMIT, 64);
    let total = UNCAPTURED_RETENTION_LIMIT + 3;
    for i in 1..=total {
        report(&stub, &i.to_string());
    }
    let (kept, over) = stub.take_uncaptured_errors();
    assert_eq!(kept.len(), UNCAPTURED_RETENTION_LIMIT);
    assert_eq!(kept.first(), Some(&vf("1")));
    assert_eq!(
        kept.last(),
        Some(&vf(&UNCAPTURED_RETENTION_LIMIT.to_string()))
    );
    assert_eq!(over, 3);
    assert_eq!(stub.take_uncaptured_errors(), (vec![], 0));
}

// DEV-173
#[test]
fn validation_callback_takes_precedence_over_uncaptured() {
    let stub = FaultStub::new();
    let validation = validation_into(&stub);
    let uncaptured = uncaptured_into(&stub);
    report(&stub, "v");
    assert_eq!(*validation.lock().unwrap(), vec![vf("v")]);
    assert_eq!(log_len(&uncaptured), 0);
    assert_eq!(stub.take_uncaptured_errors(), (vec![], 0));
}

// DEV-174
#[test]
fn open_scope_captures_before_both_callbacks() {
    let stub = FaultStub::new();
    let validation = validation_into(&stub);
    let uncaptured = uncaptured_into(&stub);
    let scope = stub.push_error_scope(ErrorFilter::Validation);
    report(&stub, "s");
    assert_eq!(scope.pop(), Ok(Some(vf("s"))));
    assert_eq!(log_len(&validation), 0);
    assert_eq!(log_len(&uncaptured), 0);
    assert_eq!(stub.take_uncaptured_errors(), (vec![], 0));
}

// DEV-174
#[test]
fn mismatched_scope_is_skipped() {
    let stub = FaultStub::new();
    let uncaptured = uncaptured_into(&stub);
    let oom = stub.push_error_scope(ErrorFilter::OutOfMemory);
    let internal = stub.push_error_scope(ErrorFilter::Internal);
    report(&stub, "m");
    assert_eq!(internal.pop(), Ok(None));
    assert_eq!(oom.pop(), Ok(None));
    assert_eq!(*uncaptured.lock().unwrap(), vec![vf("m")]);
}

// DEV-174
#[test]
fn returned_error_is_copied_into_matching_scope() {
    let router = ErrorRouter::new();
    let uncaptured = new_log();
    let sink = Arc::clone(&uncaptured);
    router.set_uncaptured_error_callback(Box::new(move |e| sink.lock().unwrap().push(e)));
    let scope = router.push_error_scope(ErrorFilter::Validation);
    let e = vf("r");
    router.record_returned(Some(ErrorFilter::Validation), &e);
    assert_eq!(scope.pop(), Ok(Some(e)));
    router.deliver_pending();
    assert_eq!(log_len(&uncaptured), 0);
    assert_eq!(router.take_uncaptured_errors(), (vec![], 0));
}

// DEV-175
#[test]
fn pop_is_synchronous_and_returns_none_when_empty() {
    let stub = FaultStub::new();
    let scope = stub.push_error_scope(ErrorFilter::Validation);
    let r: Result<Option<ContractError>, ContractError> = scope.pop();
    assert_eq!(r, Ok(None));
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
    report(&stub, "i");
    assert_eq!(inner.pop(), Ok(Some(vf("i"))));
}

// DEV-175
#[test]
fn pop_out_of_order_leaves_stack_and_values_untouched() {
    let stub = FaultStub::new();
    let log = uncaptured_into(&stub);
    let outer = stub.push_error_scope(ErrorFilter::Validation);
    report(&stub, "o");
    let inner = stub.push_error_scope(ErrorFilter::Validation);
    assert!(matches!(
        outer.pop(),
        Err(ContractError::InvalidArgument(_))
    ));
    // 値は口にも保持にも移らず、内側の範囲も空のまま。
    assert_eq!(log_len(&log), 0);
    assert_eq!(stub.take_uncaptured_errors(), (vec![], 0));
    assert_eq!(stub.arm_gate(), Ok(()));
    assert_eq!(log_len(&log), 0);
    assert_eq!(inner.pop(), Ok(None));
}

// DEV-175
#[test]
fn dropped_scope_moves_value_outward() {
    // 外側に同じ種類の範囲がある。
    let stub = FaultStub::new();
    let outer = stub.push_error_scope(ErrorFilter::Validation);
    let inner = stub.push_error_scope(ErrorFilter::Validation);
    report(&stub, "o");
    drop(inner);
    assert_eq!(outer.pop(), Ok(Some(vf("o"))));

    // 外側が無く、関数が未登録なら持っておく列へ入る。
    let stub = FaultStub::new();
    let scope = stub.push_error_scope(ErrorFilter::Validation);
    report(&stub, "k");
    drop(scope);
    assert_eq!(stub.take_uncaptured_errors(), (vec![vf("k")], 0));

    // 外側が無く、関数が登録済みなら次の呼び出しで届く。
    let stub = FaultStub::new();
    let log = uncaptured_into(&stub);
    let scope = stub.push_error_scope(ErrorFilter::Validation);
    report(&stub, "p");
    drop(scope);
    assert_eq!(log_len(&log), 0);
    assert_eq!(stub.take_uncaptured_errors(), (vec![], 0));
    assert_eq!(stub.arm_gate(), Ok(()));
    assert_eq!(*log.lock().unwrap(), vec![vf("p")]);
}

// DEV-176
#[test]
fn scope_values_are_contract_errors() {
    let stub = FaultStub::new();
    let scope = stub.push_error_scope(ErrorFilter::Validation);
    report(&stub, "c");
    let got: Option<ContractError> = scope.pop().unwrap();
    assert_eq!(got, Some(ContractError::ValidationFailed("c".to_string())));
}

struct UnavailableProvider;

impl DeviceProvider for UnavailableProvider {
    fn request(_req: DeviceRequest) -> Result<Box<dyn Device>, ContractError> {
        Err(ContractError::DeviceUnavailable("synthetic".to_string()))
    }
}

// DEV-176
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

// DEV-174
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn scopes_are_per_thread() {
    use std::sync::Barrier;

    let stub = FaultStub::new();
    let opened = Barrier::new(2);
    let reported = Barrier::new(2);
    std::thread::scope(|s| {
        let h = s.spawn(|| {
            let scope = stub.push_error_scope(ErrorFilter::Validation);
            opened.wait();
            reported.wait();
            scope.pop()
        });
        opened.wait();
        report(&stub, "t");
        reported.wait();
        assert_eq!(h.join().unwrap(), Ok(None));
    });
    assert_eq!(stub.take_uncaptured_errors(), (vec![vf("t")], 0));
}

// DEV-173
#[test]
fn device_lost_is_not_routed() {
    let stub = FaultStub::new();
    let uncaptured = uncaptured_into(&stub);
    let scope = stub.push_error_scope(ErrorFilter::Validation);
    assert_eq!(
        stub.simulate_device_lost(DeviceLostReason::Destroyed),
        Ok(())
    );
    assert_eq!(scope.pop(), Ok(None));
    assert_eq!(log_len(&uncaptured), 0);
    assert_eq!(stub.take_uncaptured_errors(), (vec![], 0));

    let bare = FaultStub::new();
    assert_eq!(
        bare.simulate_device_lost(DeviceLostReason::Destroyed),
        Ok(())
    );
    assert_eq!(bare.take_uncaptured_errors(), (vec![], 0));
}
