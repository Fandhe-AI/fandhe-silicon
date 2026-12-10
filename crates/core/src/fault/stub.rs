//! 背後実装を持たない試験用のスタブ。模擬のロスト（TASK-271 の (1)）と門の状態の記録だけを持つ。
//!
//! `FaultHooks` を実装する側の見本であり、`inject` から呼ばれる。実際の device や投入は持たないため、
//! 門は状態の記録だけで、本物の投入を未完了にする働きは背後実装が持つ。
//! ロストは模擬であって、実際の故障ではない。名前は仮。

use std::sync::{Mutex, MutexGuard};

use super::FaultHooks;
use crate::device_lost::DeviceLostNotify;
use crate::error::{ContractError, DeviceLostReason};
use crate::validation::{ValidationCallback, ValidationIntake, ValidationReporter};

/// ロストのコールバック。最初のロストで 1 回だけ呼ばれる。型は `device_lost::LostCallback` と同じ。
pub use crate::device_lost::LostCallback;

#[derive(Default)]
struct State {
    lost_reason: Option<DeviceLostReason>,
    callback: Option<LostCallback>,
    callback_count: u64,
    gate_armed: bool,
}

/// 模擬のロストと門の状態を持つスタブ。エラーの範囲と捕捉されなかったエラーの口も持つ。`Send + Sync`。
#[derive(Default)]
pub struct FaultStub {
    state: Mutex<State>,
    validation: ValidationReporter,
    errors: crate::error_scope::ErrorRouter,
}

/// 検証の報告の受け口。登録した関数へ `simulate_validation_report` の報告が届く。
impl ValidationIntake for FaultStub {
    fn set_validation_callback(&self, callback: ValidationCallback) {
        self.validation.set_callback(callback);
    }
}

/// 捕捉されなかったエラーの口。部品 `ErrorRouter` へ委ねる。
impl crate::error_scope::UncapturedErrorNotify for FaultStub {
    fn set_uncaptured_error_callback(&self, callback: crate::error_scope::UncapturedErrorCallback) {
        crate::error_scope::UncapturedErrorNotify::set_uncaptured_error_callback(
            &self.errors,
            callback,
        );
    }

    fn take_uncaptured_errors(&self) -> (Vec<ContractError>, u64) {
        crate::error_scope::UncapturedErrorNotify::take_uncaptured_errors(&self.errors)
    }
}

/// エラーの範囲の口。部品 `ErrorRouter` へ委ねる。
impl crate::error_scope::ErrorScopes for FaultStub {
    fn push_error_scope(
        &self,
        filter: crate::error_scope::ErrorFilter,
    ) -> crate::error_scope::ErrorScope<'_> {
        crate::error_scope::ErrorScopes::push_error_scope(&self.errors, filter)
    }
}

/// ロストの通知先の口。`FaultStub::set_lost_callback` と同じ働き。
impl DeviceLostNotify for FaultStub {
    fn set_lost_callback(&self, callback: LostCallback) {
        // 固有メソッドを明示して呼ぶ（同名のこの trait メソッドへ戻る再帰にしない）。
        FaultStub::set_lost_callback(self, callback);
    }
}

impl FaultStub {
    /// ロストしていない、門が仕込まれていない、コールバックが無い状態で作る。
    pub fn new() -> Self {
        Self::default()
    }

    /// 毒化していても中身を取り出す。panic しない。
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// ロストのコールバックを登録する。登録済みなら上書きする。
    /// すでにロスト済みのときは呼ばれず、保持するだけになる。
    pub fn set_lost_callback(&self, cb: LostCallback) {
        self.lock().callback = Some(cb);
    }

    /// 模擬のロストが起きたか。
    pub fn is_lost(&self) -> bool {
        self.lock().lost_reason.is_some()
    }

    /// 最初のロストの理由。ロストしていなければ `None`。
    pub fn lost_reason(&self) -> Option<DeviceLostReason> {
        self.lock().lost_reason.clone()
    }

    /// ロストのコールバックを呼んだ回数。未登録のまま起きたロストは数えない。
    pub fn lost_callback_count(&self) -> u64 {
        self.lock().callback_count
    }

    /// 受け口へ届けた検証の報告の数。
    pub fn validation_delivered_count(&self) -> u64 {
        self.validation.delivered_count()
    }

    /// 門が仕込まれているか。
    pub fn gate_armed(&self) -> bool {
        self.lock().gate_armed
    }
}

/// 各 method は入口で、次の呼び出しで渡す列を捕捉されなかったエラーの口の関数へ渡す。
/// 模擬のロストは範囲・捕捉されなかったエラーの口へ流さない。
impl FaultHooks for FaultStub {
    /// 1 回目は理由を記録し、コールバックを lock の外で 1 回呼ぶ。2 回目以降は何もせず `Ok`。
    fn simulate_device_lost(&self, reason: DeviceLostReason) -> Result<(), ContractError> {
        self.errors.deliver_pending();
        let cb = {
            let mut st = self.lock();
            if st.lost_reason.is_some() {
                return Ok(());
            }
            st.lost_reason = Some(reason.clone());
            let cb = st.callback.take();
            if cb.is_some() {
                st.callback_count += 1;
            }
            cb
        };
        // コールバックの中から同じスタブを呼んでもデッドロックしないよう、lock を手放してから呼ぶ。
        if let Some(cb) = cb {
            cb(reason);
        }
        Ok(())
    }

    /// `ValidationFailed(detail)` を、呼んだスレッドの `Validation` の範囲、登録済みの検証の口、
    /// 捕捉されなかったエラーの口（未登録なら保持）の順で最初に受けるところへ配る。
    /// ロストには移さない（`is_lost` は変わらない）。
    fn simulate_validation_report(&self, detail: String) -> Result<(), ContractError> {
        self.errors.deliver_pending();
        let Some(err) = self.errors.capture_unreturned(
            Some(crate::error_scope::ErrorFilter::Validation),
            ContractError::ValidationFailed(detail),
        ) else {
            return Ok(());
        };
        let undelivered = match err {
            ContractError::ValidationFailed(detail) => match self.validation.try_report(detail) {
                Ok(()) => return Ok(()),
                Err(e) => e,
            },
            other => other,
        };
        self.errors.deliver_uncaptured(undelivered);
        Ok(())
    }

    fn arm_gate(&self) -> Result<(), ContractError> {
        self.errors.deliver_pending();
        self.lock().gate_armed = true;
        Ok(())
    }

    fn open_gate(&self) -> Result<(), ContractError> {
        self.errors.deliver_pending();
        self.lock().gate_armed = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::error_scope::{ErrorFilter, ErrorScopes, UncapturedErrorNotify};

    type Log = Arc<Mutex<Vec<ContractError>>>;

    fn recorder() -> (Log, ValidationCallback) {
        let log: Log = Arc::default();
        let l = Arc::clone(&log);
        (log, Box::new(move |e| l.lock().unwrap().push(e)))
    }

    fn report(stub: &FaultStub, s: &str) {
        stub.simulate_validation_report(s.to_string()).unwrap();
    }

    fn is_validation(e: &ContractError, s: &str) -> bool {
        matches!(e, ContractError::ValidationFailed(d) if d == s)
    }

    #[test]
    fn open_validation_scope_captures_before_both_callbacks() {
        let stub = FaultStub::new();
        let (vlog, vcb) = recorder();
        let (ulog, ucb) = recorder();
        stub.set_validation_callback(vcb);
        stub.set_uncaptured_error_callback(ucb);
        let scope = ErrorScopes::push_error_scope(&stub, ErrorFilter::Validation);
        report(&stub, "a");
        let got = scope.pop().unwrap().unwrap();
        assert!(is_validation(&got, "a"));
        assert!(vlog.lock().unwrap().is_empty());
        assert!(ulog.lock().unwrap().is_empty());
        assert_eq!(stub.validation_delivered_count(), 0);
        assert_eq!(stub.take_uncaptured_errors(), (vec![], 0));
    }

    #[test]
    fn mismatched_scopes_fall_through_to_validation_callback() {
        let stub = FaultStub::new();
        let (vlog, vcb) = recorder();
        stub.set_validation_callback(vcb);
        let s1 = ErrorScopes::push_error_scope(&stub, ErrorFilter::OutOfMemory);
        let s2 = ErrorScopes::push_error_scope(&stub, ErrorFilter::Internal);
        report(&stub, "b");
        assert!(matches!(s2.pop(), Ok(None)));
        assert!(matches!(s1.pop(), Ok(None)));
        assert_eq!(vlog.lock().unwrap().len(), 1);
        assert_eq!(stub.validation_delivered_count(), 1);
    }

    #[test]
    fn validation_callback_takes_precedence_over_uncaptured() {
        let stub = FaultStub::new();
        let (vlog, vcb) = recorder();
        let (ulog, ucb) = recorder();
        stub.set_validation_callback(vcb);
        stub.set_uncaptured_error_callback(ucb);
        report(&stub, "c");
        assert!(is_validation(&vlog.lock().unwrap()[0], "c"));
        assert!(ulog.lock().unwrap().is_empty());
        assert_eq!(stub.validation_delivered_count(), 1);
    }

    #[test]
    fn without_validation_callback_goes_to_uncaptured_callback() {
        let stub = FaultStub::new();
        let (ulog, ucb) = recorder();
        stub.set_uncaptured_error_callback(ucb);
        report(&stub, "d");
        let log = ulog.lock().unwrap();
        assert_eq!(log.len(), 1);
        assert!(is_validation(&log[0], "d"));
    }

    #[test]
    fn without_any_callback_is_retained_oldest_first() {
        let stub = FaultStub::new();
        report(&stub, "e1");
        report(&stub, "e2");
        let (list, over) = stub.take_uncaptured_errors();
        assert_eq!(over, 0);
        assert!(is_validation(&list[0], "e1"));
        assert!(is_validation(&list[1], "e2"));
    }

    #[test]
    fn report_inside_validation_callback_does_not_reenter() {
        let stub = Arc::new(FaultStub::new());
        let (ulog, ucb) = recorder();
        stub.set_uncaptured_error_callback(ucb);
        let inner = Arc::clone(&stub);
        stub.set_validation_callback(Box::new(move |_| {
            inner
                .simulate_validation_report("inner".to_string())
                .unwrap();
        }));
        report(&stub, "outer");
        assert_eq!(stub.validation_delivered_count(), 1);
        let log = ulog.lock().unwrap();
        assert_eq!(log.len(), 1);
        assert!(is_validation(&log[0], "inner"));
    }

    #[test]
    fn try_report_delivers_when_registered_and_returns_err_otherwise() {
        let reporter = ValidationReporter::default();
        let err = reporter.try_report("x").unwrap_err();
        assert!(is_validation(&err, "x"));
        assert_eq!(
            (reporter.delivered_count(), reporter.undelivered_count()),
            (0, 0)
        );
        let (log, cb) = recorder();
        reporter.set_callback(cb);
        assert!(reporter.try_report("y").is_ok());
        assert_eq!(
            (reporter.delivered_count(), reporter.undelivered_count()),
            (1, 0)
        );
        assert!(is_validation(&log.lock().unwrap()[0], "y"));
    }

    fn pending_stub() -> (FaultStub, Log) {
        let stub = FaultStub::new();
        let (ulog, ucb) = recorder();
        stub.set_uncaptured_error_callback(ucb);
        let scope = ErrorScopes::push_error_scope(&stub, ErrorFilter::Validation);
        report(&stub, "p");
        drop(scope);
        assert!(ulog.lock().unwrap().is_empty());
        (stub, ulog)
    }

    #[test]
    fn every_hook_entry_delivers_pending() {
        let calls: [fn(&FaultStub); 4] = [
            |s| s.arm_gate().unwrap(),
            |s| s.open_gate().unwrap(),
            |s| s.simulate_device_lost(DeviceLostReason::Unknown).unwrap(),
            |s| s.simulate_validation_report("q".to_string()).unwrap(),
        ];
        for call in calls {
            let (stub, ulog) = pending_stub();
            call(&stub);
            let log = ulog.lock().unwrap();
            assert!(is_validation(&log[0], "p"));
        }
    }

    #[test]
    fn device_lost_does_not_reach_uncaptured_paths() {
        let stub = FaultStub::new();
        let (ulog, ucb) = recorder();
        stub.set_uncaptured_error_callback(ucb);
        let count: Arc<Mutex<u32>> = Arc::default();
        let c2 = Arc::clone(&count);
        stub.set_lost_callback(Box::new(move |_| *c2.lock().unwrap() += 1));
        stub.simulate_device_lost(DeviceLostReason::Unknown)
            .unwrap();
        assert_eq!(*count.lock().unwrap(), 1);
        assert!(ulog.lock().unwrap().is_empty());
        assert_eq!(stub.take_uncaptured_errors(), (vec![], 0));
    }
}
