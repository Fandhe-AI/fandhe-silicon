//! 追加の queue を持つ device の、queue をまたぐ順序の判定（TASK-326 のポインタ）。Metal の物に触れない部分だけを置く。
//!
//! 投入の本体が、投入済みの表の錠の中でここの関数を呼び、何を断り、何を GPU で待たせ、いつ合図を補うかを決める。
//! 投入の通し番号は device で 1 本なので、待つ相手はいつも自分より小さい番号になり、待ちは循環しない。

use std::collections::BTreeSet;

use fandhe_silicon_core::error::ContractError;

use super::GroupState;

/// queue の番号。0 は `Device::queue()` の queue、1 以降は `create_queue` で作った queue。
pub(super) type QueueId = u32;

/// `newCommandQueue` で作る queue が、完了していない command buffer を同時に持てる数。
pub(super) const QUEUE_SLOTS: usize = 64;

/// 別の queue を待つ投入のある queue が、使っている枠がこの数以上なら、次の command buffer を作る前に錠の外で待つ。
///
/// 開ける描画の記録先の数（32）より大きくする。小さいと、確定していない記録先だけで届き、待っても減らない。
pub(super) const WAIT_AT_SLOTS: usize = 48;
const _: () = assert!(WAIT_AT_SLOTS > 32 && WAIT_AT_SLOTS < QUEUE_SLOTS);

/// queue の枠の使われ方。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct SlotUse {
    /// 確定して、完了を確かめていない command buffer の数。
    pub(super) committed: usize,
    /// 開いている描画の記録先の数（確定するまで終わらない）。
    pub(super) open: usize,
    /// 完了を確かめていない投入の中に、別の queue を待つものがあるか。
    pub(super) has_waiter: bool,
}

/// command buffer を作る前に、錠の外で古い投入の終わりを待つ必要があるか。
///
/// 待つ投入の無い queue は、背後が空きを返すまで止まっても自分で進むので、待たない。
/// `adds_waiter` は、いま積む投入が別の queue を待つか。確定した投入が無ければ、待っても減らないので偽。
pub(super) fn must_wait_for_slot(slots: SlotUse, adds_waiter: bool) -> bool {
    (slots.has_waiter || adds_waiter)
        && slots.committed > 0
        && slots.committed.saturating_add(slots.open) >= WAIT_AT_SLOTS
}

/// 記録先を、作った queue と違う queue へ渡す投入を断る。
pub(super) fn check_encoder_queue(made_on: QueueId, target: QueueId) -> Result<(), ContractError> {
    if made_on == target {
        Ok(())
    } else {
        Err(ContractError::InvalidArgument(
            "encoder belongs to another queue".into(),
        ))
    }
}

/// 投入 1 つが、GPU で待つ相手。
///
/// `unfinished_uses` は、この投入が触れる資源を使った、完了を確かめていない投入の番号（重なってよい）。
/// `after` は呼び出し側が渡した印の番号。device と世代の照らしは、呼び出し側が先に済ませる。
///
/// 別の queue の使用は、その queue の、番号がそれ以上の印を渡されていなければ `InvalidArgument`。
/// 返すのは、別の queue の、覆われた使用と、まだ終わっていない `after` の番号。昇順で重なりは無い。
/// 同じ queue の相手は、queue の中の順に任せるので含めない。
pub(super) fn gpu_waits(
    target: QueueId,
    unfinished_uses: impl IntoIterator<Item = u64>,
    after: &[u64],
    queue_of: impl Fn(u64) -> QueueId,
    is_finished: impl Fn(u64) -> bool,
) -> Result<Vec<u64>, ContractError> {
    let mut waits = BTreeSet::new();
    for used in unfinished_uses {
        let queue = queue_of(used);
        if queue == target {
            continue;
        }
        let covered = after
            .iter()
            .any(|&token| token >= used && queue_of(token) == queue);
        if !covered {
            return Err(ContractError::InvalidArgument(
                "a resource is in use on another queue and no token of that queue covers it".into(),
            ));
        }
        waits.insert(used);
    }
    waits.extend(
        after
            .iter()
            .copied()
            .filter(|&token| queue_of(token) != target && !is_finished(token)),
    );
    Ok(waits.into_iter().collect())
}

/// 投入の答え。自分の GPU の仕事と、待った投入の全部の状態から決める。
///
/// どれかが未完了なら未完了（待った投入の失敗が先に分かっても、自分の仕事が終わるまで失敗と答えない）。
/// 全部が終わって、どれかが失敗なら失敗。
pub(super) fn state_with_dependencies(
    own: GroupState,
    dependencies: impl IntoIterator<Item = GroupState>,
) -> GroupState {
    let mut failed = own == GroupState::Failed;
    let mut pending = own == GroupState::Pending;
    for state in dependencies {
        failed |= state == GroupState::Failed;
        pending |= state == GroupState::Pending;
    }
    match (pending, failed) {
        (true, _) => GroupState::Pending,
        (false, true) => GroupState::Failed,
        (false, false) => GroupState::Completed,
    }
}

/// CPU から合図を補ってよい番号。小さい順に見て、完了（失敗を含む）を確かめた所までを返す。
///
/// `unsignaled` はまだ補っていない番号。最初の未完了で止め、それより後は、終わっていても次の回に回す。
/// 完了を確かめる前の合図は、待つ投入を書きかけのメモリへ進めるので、返さない。
pub(super) fn ready_to_signal(
    unsignaled: &BTreeSet<u64>,
    is_finished: impl Fn(u64) -> bool,
) -> Vec<u64> {
    unsignaled
        .iter()
        .copied()
        .take_while(|&sequence| is_finished(sequence))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 番号 100 の位が queue の番号。
    fn queue_of(sequence: u64) -> QueueId {
        u32::try_from(sequence / 100).unwrap()
    }

    fn rejected(result: Result<Vec<u64>, ContractError>) -> bool {
        matches!(result, Err(ContractError::InvalidArgument(_)))
    }

    #[test]
    fn a_use_on_another_queue_needs_a_token_of_that_queue_that_covers_it() {
        let waits = |after: &[u64]| gpu_waits(0, [101, 103], after, queue_of, |_| false);
        assert!(rejected(waits(&[])));
        // 前の番号の印は、後の使用を覆わない。
        assert!(rejected(waits(&[102])));
        // 別の queue の大きい番号の印は、覆わない。
        assert!(rejected(waits(&[205])));
        assert_eq!(waits(&[103]).unwrap(), [101, 103]);
        // 後の印でもよい。覆った使用は全部、印そのものと一緒に待つ。
        assert_eq!(waits(&[104]).unwrap(), [101, 103, 104]);
    }

    #[test]
    fn a_later_token_waits_only_for_what_shares_a_resource_and_for_itself() {
        let waits = gpu_waits(0, [101], &[109], queue_of, |_| false).unwrap();
        assert_eq!(waits, [101, 109]);
    }

    #[test]
    fn the_target_queue_and_finished_tokens_add_no_wait() {
        assert_eq!(
            gpu_waits(1, [101, 102], &[102, 3], queue_of, |s| s == 3).unwrap(),
            Vec::<u64>::new()
        );
    }

    #[test]
    fn an_encoder_is_accepted_only_by_the_queue_that_made_it() {
        assert!(check_encoder_queue(1, 1).is_ok());
        assert!(matches!(
            check_encoder_queue(1, 0),
            Err(ContractError::InvalidArgument(_))
        ));
    }

    #[test]
    fn a_failed_dependency_fails_the_waiter_only_after_everything_finished() {
        use GroupState::{Completed, Failed, Pending};
        assert_eq!(state_with_dependencies(Completed, []), Completed);
        assert_eq!(state_with_dependencies(Completed, [Failed]), Failed);
        assert_eq!(state_with_dependencies(Failed, [Completed]), Failed);
        assert_eq!(state_with_dependencies(Pending, [Failed]), Pending);
        assert_eq!(
            state_with_dependencies(Completed, [Failed, Pending]),
            Pending
        );
    }

    #[test]
    fn signals_stop_at_the_first_unfinished_submission() {
        let unsignaled = BTreeSet::from([2, 4, 6]);
        assert_eq!(ready_to_signal(&unsignaled, |s| s != 4), [2]);
        assert_eq!(ready_to_signal(&unsignaled, |_| true), [2, 4, 6]);
        assert!(ready_to_signal(&unsignaled, |s| s != 2).is_empty());
    }

    #[test]
    fn a_slot_wait_needs_a_waiter_something_committed_and_the_threshold() {
        let full = |committed, open, has_waiter| SlotUse {
            committed,
            open,
            has_waiter,
        };
        assert!(!must_wait_for_slot(full(47, 0, true), false));
        assert!(must_wait_for_slot(full(48, 0, true), false));
        // 開いている記録先も数える。
        assert!(must_wait_for_slot(full(16, 32, true), false));
        assert!(!must_wait_for_slot(full(15, 32, true), false));
        // 待つ投入が無ければ待たない。いま積むのが待つ投入なら待つ。
        assert!(!must_wait_for_slot(full(63, 0, false), false));
        assert!(must_wait_for_slot(full(48, 0, false), true));
        // 確定した投入が無ければ、待っても減らない。
        assert!(!must_wait_for_slot(full(0, 48, true), false));
    }
}
