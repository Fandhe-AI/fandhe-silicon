//! 確かめた解決先の台帳の遷移と照らしを別の crate から固定する公開テスト（TASK-609）。
//!
//! 純粋な部品だけを使い、機材にも device にも触れない。

use fandhe_silicon_core::error::{CompletionState, CompletionStateEx, ContractError};
use fandhe_silicon_core::query_set::{RecordedUse, ResolveDestinationState, ResolveLedger};

fn unconfirmed(sequence: u64) -> Option<ResolveDestinationState> {
    Some(ResolveDestinationState::Unconfirmed { sequence })
}

fn is_invalid(r: Result<(), ContractError>) -> bool {
    matches!(r, Err(ContractError::InvalidArgument(_)))
}

#[test]
fn register_makes_destination_unconfirmed() {
    let mut l = ResolveLedger::new();
    assert_eq!(l.state(1), None);
    l.register_resolve(1, 4);
    assert_eq!(l.state(1), unconfirmed(4));
}

#[test]
fn poll_confirms_only_on_complete_for_the_same_sequence() {
    let mut l = ResolveLedger::new();
    l.register_resolve(1, 4);
    l.observe_poll(4, CompletionState::Pending);
    l.observe_poll(4, CompletionState::Lost);
    l.observe_poll(5, CompletionState::Complete);
    assert_eq!(l.state(1), unconfirmed(4));
    l.observe_poll(4, CompletionState::Complete);
    assert_eq!(l.state(1), Some(ResolveDestinationState::Confirmed));
}

#[test]
fn poll_ex_confirms_only_on_complete_for_the_same_sequence() {
    let mut l = ResolveLedger::new();
    l.register_resolve(1, 4);
    for s in [
        CompletionStateEx::Pending,
        CompletionStateEx::RuntimeError,
        CompletionStateEx::Unknown,
        CompletionStateEx::Lost,
    ] {
        l.observe_poll_ex(4, s);
    }
    l.observe_poll_ex(9, CompletionStateEx::Complete);
    assert_eq!(l.state(1), unconfirmed(4));
    l.observe_poll_ex(4, CompletionStateEx::Complete);
    assert_eq!(l.state(1), Some(ResolveDestinationState::Confirmed));
}

#[test]
fn completion_result_confirms_only_on_ok_for_the_same_sequence() {
    let mut l = ResolveLedger::new();
    l.register_resolve(1, 4);
    l.observe_completion_result(4, &Err(ContractError::DeviceLost { generation: 1 }));
    l.observe_completion_result(4, &Err(ContractError::InvalidArgument("x".to_string())));
    l.observe_completion_result(5, &Ok(()));
    assert_eq!(l.state(1), unconfirmed(4));
    l.observe_completion_result(4, &Ok(()));
    assert_eq!(l.state(1), Some(ResolveDestinationState::Confirmed));
}

#[test]
fn release_removes_and_register_after_confirm_unconfirms_again() {
    let mut l = ResolveLedger::new();
    l.register_resolve(1, 1);
    l.observe_poll(1, CompletionState::Complete);
    l.register_resolve(1, 2);
    assert_eq!(l.state(1), unconfirmed(2));
    l.release(1);
    assert_eq!(l.state(1), None);
}

#[test]
fn submission_rejects_unconfirmed_destinations_without_changing_the_ledger() {
    let mut l = ResolveLedger::new();
    l.register_resolve(1, 1);
    let before = l.clone();
    assert!(is_invalid(
        l.check_submission(&[RecordedUse::Buffers(&[2, 1])])
    ));
    assert!(is_invalid(
        l.check_submission(&[RecordedUse::Resolve { destination: 1 }])
    ));
    assert_eq!(l, before);
}

#[test]
fn submission_rejects_use_after_resolve_in_the_same_submission() {
    let l = ResolveLedger::new();
    let before = l.clone();
    let r = l.check_submission(&[
        RecordedUse::Resolve { destination: 3 },
        RecordedUse::Buffers(&[5, 3]),
    ]);
    assert!(is_invalid(r));
    assert_eq!(l, before);
}

#[test]
fn submission_allows_use_before_resolve_repeated_resolve_and_confirmed() {
    let mut l = ResolveLedger::new();
    assert!(
        l.check_submission(&[
            RecordedUse::Buffers(&[3]),
            RecordedUse::Resolve { destination: 3 },
        ])
        .is_ok()
    );
    assert!(
        l.check_submission(&[
            RecordedUse::Resolve { destination: 3 },
            RecordedUse::Resolve { destination: 3 },
        ])
        .is_ok()
    );
    l.register_resolve(3, 1);
    l.observe_poll(1, CompletionState::Complete);
    assert!(
        l.check_submission(&[
            RecordedUse::Resolve { destination: 3 },
            RecordedUse::Buffers(&[7]),
        ])
        .is_ok()
    );
    assert!(l.check_submission(&[]).is_ok());
}

#[test]
fn host_access_is_rejected_only_while_unconfirmed() {
    let mut l = ResolveLedger::new();
    assert!(l.check_host_access(1).is_ok());
    l.register_resolve(1, 1);
    let before = l.clone();
    assert!(is_invalid(l.check_host_access(1)));
    assert_eq!(l, before);
    l.observe_poll(1, CompletionState::Complete);
    assert!(l.check_host_access(1).is_ok());
}
