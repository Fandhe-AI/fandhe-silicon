//! パイプラインの成果物を、記録から破棄まで数える部品（TASK-1772・TASK-1773 のポインタ）。feature `hot-reload` の下だけで組む。
//!
//! 共通の台帳（`PipelineArtifactLedger`）を、背後実装の投入の答えと、記録先の後始末につなぐ。守る事は台帳の rustdoc のとおり。
//! 下位の API の型を持たず、device に触らない。[`ArtifactUses`] は、背後実装のパイプラインの表の錠の中に置く。
//! 使い終えた成果物は呼び手へ返し、ここでは破棄しない。

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::{CompletionStateEx, ContractError};
use fandhe_silicon_core::execution::{ArtifactNumber, PipelineArtifactLedger};

/// 成果物の台帳と、台帳に渡した投入の番号の控え。
///
/// 台帳に渡す番号はここで振り、失敗した投入の分も使い回さない。背後実装の通し番号とは別の数で、
/// [`Self::issued`] が 2 つを結ぶ。
pub(crate) struct ArtifactUses<A> {
    ledger: PipelineArtifactLedger<A>,
    /// 最後に振った番号。
    last: u64,
    /// 振った番号と、結んだ通し番号。`settle` が `Pending` でない答えを受けた分は外れる。
    handed: BTreeMap<u64, Option<u64>>,
    /// `settle` が `Pending` でも `Complete` でもない答えを受けた投入の数。
    failed: u64,
}

impl<A> Default for ArtifactUses<A> {
    fn default() -> Self {
        Self::new()
    }
}

/// [`ArtifactUses::hand_over`] が振った番号。[`ArtifactUses::issued`] に 1 回だけ渡せる。
///
/// 渡さずに捨てると、その投入が使う成果物は `release_all` まで残る。投入が失敗したときは、そのまま捨てる。
#[must_use = "pass it to `issued` once the submission cannot fail any more"]
#[derive(Debug)]
pub(crate) struct HandedOver(u64);

impl<A> ArtifactUses<A> {
    pub(crate) const fn new() -> Self {
        Self {
            ledger: PipelineArtifactLedger::new(),
            last: 0,
            handed: BTreeMap::new(),
            failed: 0,
        }
    }

    /// `pipeline` の最初の成果物を登録する。登録済みか、番号が尽きていれば `artifact` をそのまま返す。
    pub(crate) fn insert(&mut self, pipeline: u64, artifact: A) -> Result<ArtifactNumber, A> {
        self.ledger.insert(pipeline, artifact)
    }

    /// `pipeline` の中身を置き換える。登録が無いか、番号が尽きていれば `artifact` をそのまま返す。
    pub(crate) fn replace(&mut self, pipeline: u64, artifact: A) -> Result<ArtifactNumber, A> {
        self.ledger.replace(pipeline, artifact)
    }

    /// 置き換えられ、まだ破棄していない成果物の数。
    pub(crate) fn pending(&self) -> u64 {
        self.ledger.pending()
    }

    /// 台帳の `record` と `get` を続けて呼ぶ。登録が無ければ `None`。
    pub(crate) fn record(&mut self, encoder: u64, pipeline: u64) -> Option<(ArtifactNumber, &A)> {
        let number = self.ledger.record(encoder, pipeline)?;
        Some((number, self.ledger.get(number)?))
    }

    /// 台帳の `current` と `get` を続けて呼ぶ。使う側には数えない。
    pub(crate) fn current(&self, pipeline: u64) -> Option<(ArtifactNumber, &A)> {
        let number = self.ledger.current(pipeline)?;
        Some((number, self.ledger.get(number)?))
    }

    /// 番号の成果物。台帳の `get` と同じ。
    pub(crate) fn get(&self, number: ArtifactNumber) -> Option<&A> {
        self.ledger.get(number)
    }

    /// 台帳の `get_mut` と同じ。
    pub(crate) fn get_mut(&mut self, number: ArtifactNumber) -> Option<&mut A> {
        self.ledger.get_mut(number)
    }

    /// 新しい番号で台帳の `submit` を呼ぶ。下位の API に 1 つ目の命令を渡す前に呼ぶ。
    ///
    /// 番号が尽きていれば `BackendFailure` で、台帳は変えない。呼び手は投入せずに返す。
    pub(crate) fn hand_over(
        &mut self,
        backend: BackendKind,
        encoders: &[u64],
    ) -> Result<HandedOver, ContractError> {
        let number = self
            .last
            .checked_add(1)
            .ok_or_else(|| ContractError::BackendFailure {
                op: "submit",
                backend,
                detail: "pipeline artifact submission numbers are exhausted".into(),
            })?;
        self.last = number;
        self.ledger.submit(encoders, number);
        self.handed.insert(number, None);
        Ok(HandedOver(number))
    }

    /// 番号を、背後実装の通し番号 `sequence` と結ぶ。次の `settle` から、`sequence` の状態を尋ねる。
    ///
    /// 投入が成り立った後か、この後に失敗する処理が無いと分かる所で呼ぶ。失敗した投入では呼ばない。
    pub(crate) fn issued(&mut self, number: HandedOver, sequence: u64) {
        if let Some(bound) = self.handed.get_mut(&number.0) {
            *bound = Some(sequence);
        }
    }

    /// `hand_over` を通し、`finish` を呼んでいない投入の数。結んでいない分と、失敗の答えを受けた分も数える。
    pub(crate) fn unconfirmed(&self) -> u64 {
        self.handed.len() as u64 + self.failed
    }

    /// `closed` に台帳の `close`、`state_of` が `Complete` と答えた投入に `finish` を呼ぶ。成果物は取り出さない（`take_released`）。
    ///
    /// `state_of` には結んだ通し番号を渡す。結んでいない投入は尋ねず、終わったとも扱わない。
    /// `Pending` の投入は次も尋ねる。ほかの答えの投入は、`finish` を呼ばずに、以後は尋ねない。
    pub(crate) fn settle(
        &mut self,
        closed: impl IntoIterator<Item = u64>,
        state_of: impl Fn(u64) -> CompletionStateEx,
    ) {
        for encoder in closed {
            self.ledger.close(encoder);
        }
        let (ledger, failed) = (&mut self.ledger, &mut self.failed);
        self.handed.retain(|number, sequence| {
            let Some(sequence) = *sequence else {
                return true;
            };
            match state_of(sequence) {
                CompletionStateEx::Pending => true,
                CompletionStateEx::Complete => {
                    ledger.finish(*number);
                    false
                }
                _ => {
                    *failed += 1;
                    false
                }
            }
        });
    }

    /// 台帳の `take_released`。呼び手は、台帳を守る錠を持ったまま、返った物の全部を破棄する。
    #[must_use = "destroy every returned artifact, or the objects it names leak"]
    pub(crate) fn take_released(&mut self) -> Vec<A> {
        self.ledger.take_released()
    }

    /// 台帳を空にする。`all_finished` が真なら、持っている成果物の全部を返す。偽なら `forget` して、空の列を返す。
    ///
    /// device の破棄で呼ぶ。返った物の扱いは [`Self::take_released`] と同じ。
    #[must_use = "destroy every returned artifact, or the objects it names leak"]
    pub(crate) fn release_all(&mut self, all_finished: bool) -> Vec<A> {
        self.handed.clear();
        self.failed = 0;
        if all_finished {
            self.ledger.drain()
        } else {
            std::mem::forget(std::mem::take(&mut self.ledger));
            Vec::new()
        }
    }
}

#[cfg(test)]
impl<A> ArtifactUses<A> {
    /// 台帳が持つ成果物の数。台帳が振る番号を 1 から順に引いて数えるので、どのパイプラインからも引けない物も数える。
    ///
    /// 引くのは 1024 番まで。そこまで使う試験は、数え落とす前にここで落ちる。
    pub(crate) fn held(&self) -> usize {
        let numbers = artifact_numbers::<1024>();
        assert!(self.get(numbers[1023]).is_none(), "too many artifacts");
        numbers.iter().filter(|n| self.get(**n).is_some()).count()
    }
}

/// もう投入されない記録先の識別子の控え。錠は葉で、持つ間にほかの錠を取らない。
///
/// 投入せずに落ちた記録先の後始末と [`ClaimedEncoders`] が足し、取り出した側が [`ArtifactUses::settle`] へ渡す。
#[derive(Default)]
pub(crate) struct ClosedEncoders {
    ids: Mutex<Vec<u64>>,
}

impl ClosedEncoders {
    pub(crate) const fn new() -> Self {
        Self {
            ids: Mutex::new(Vec::new()),
        }
    }

    pub(crate) fn note(&self, ids: &[u64]) {
        self.ids
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(ids);
    }

    /// 控えた識別子を取り出し、控えを空にする。
    pub(crate) fn take(&self) -> Vec<u64> {
        std::mem::take(&mut *self.ids.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// 投入の口が、開いている表から取り出した記録先の番人。落ちるときに、`ids` の全部を `closed` へ控える。
///
/// 投入の口が、表から取り出した直後から、投入の本体が戻るまで持つ。
pub(crate) struct ClaimedEncoders<'a> {
    closed: &'a ClosedEncoders,
    ids: &'a [u64],
}

impl<'a> ClaimedEncoders<'a> {
    pub(crate) const fn new(closed: &'a ClosedEncoders, ids: &'a [u64]) -> Self {
        Self { closed, ids }
    }
}

impl Drop for ClaimedEncoders<'_> {
    fn drop(&mut self) {
        self.closed.note(self.ids);
    }
}

/// 互いに違う成果物の番号を `N` 個作る。記録を直に組む試験が使う。
#[cfg(test)]
pub(crate) fn artifact_numbers<const N: usize>() -> [ArtifactNumber; N] {
    let mut ledger = PipelineArtifactLedger::new();
    std::array::from_fn(|pipeline| {
        ledger
            .insert(pipeline as u64, ())
            .expect("a new pipeline is accepted")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use CompletionStateEx::{Complete, Lost, Pending, RuntimeError, Unknown};
    use std::cell::RefCell;
    use std::rc::Rc;

    const BACKEND: BackendKind = BackendKind::Metal;

    /// 破棄された順に名前を控える成果物。
    struct Tracked(&'static str, Rc<RefCell<Vec<&'static str>>>);

    impl Drop for Tracked {
        fn drop(&mut self) {
            self.1.borrow_mut().push(self.0);
        }
    }

    /// パイプライン 1 に `a` を置いた控え。
    struct Bench {
        uses: ArtifactUses<Tracked>,
        dropped: Rc<RefCell<Vec<&'static str>>>,
    }

    impl Bench {
        fn new() -> Self {
            let dropped = Rc::default();
            let mut uses = ArtifactUses::new();
            assert!(uses.insert(1, Tracked("a", Rc::clone(&dropped))).is_ok());
            Self { uses, dropped }
        }

        fn replace(&mut self, name: &'static str) {
            let artifact = Tracked(name, Rc::clone(&self.dropped));
            assert!(self.uses.replace(1, artifact).is_ok());
        }

        /// 記録し、そのときに引けた成果物の名前を返す。
        fn record(&mut self, encoder: u64) -> &'static str {
            self.uses.record(encoder, 1).expect("registered").1.0
        }

        /// 投入の失敗しない背後実装の形で、付け替えと結び付けを続けて呼ぶ。
        fn submit(&mut self, encoders: &[u64], sequence: u64) {
            let number = self.uses.hand_over(BACKEND, encoders).expect("a number");
            self.uses.issued(number, sequence);
        }

        /// 1 回の回収。返った物を破棄し、これまでに破棄した全部の名前を返す。
        fn collect(
            &mut self,
            closed: &[u64],
            state_of: impl Fn(u64) -> CompletionStateEx,
        ) -> Vec<&'static str> {
            self.uses.settle(closed.iter().copied(), state_of);
            drop(self.uses.take_released());
            self.dropped.borrow().clone()
        }
    }

    #[test]
    fn a_record_keeps_the_artifact_of_its_time() {
        let mut b = Bench::new();
        let (old, _) = b.uses.record(5, 1).expect("registered");
        b.replace("b");
        let (new, _) = b.uses.record(5, 1).expect("registered");
        assert_ne!(old, new);
        assert_eq!(b.collect(&[], |_| Complete), [""; 0]);
        let name = |b: &Bench, number| b.uses.get(number).map(|a| a.0);
        assert_eq!((name(&b, old), name(&b, new)), (Some("a"), Some("b")));
        assert!(b.uses.record(5, 2).is_none());
        assert_eq!(b.collect(&[5], |_| Complete), ["a"]);
        assert_eq!((name(&b, old), name(&b, new)), (None, Some("b")));
        assert_eq!(b.uses.pending(), 0);
    }

    #[test]
    fn a_handed_over_record_outlives_the_closing_of_its_encoder() {
        let mut b = Bench::new();
        assert_eq!(b.record(5), "a");
        b.replace("b");
        b.submit(&[5], 1);
        assert_eq!(b.collect(&[5], |_| Pending), [""; 0]);
        assert_eq!(b.collect(&[5], |_| Complete), ["a"]);
    }

    /// 6 件のうち `Complete` の 2 件だけが外れ、`Pending` の 1 件だけを次も尋ねる。
    #[test]
    fn only_completed_submissions_are_finished() {
        let names = ["a", "b", "c", "d", "e", "f"];
        let states = [Complete, Pending, RuntimeError, Lost, Unknown, Complete];
        let mut b = Bench::new();
        for (sequence, name) in (1..).zip(names) {
            assert_eq!(b.record(sequence), name);
            b.submit(&[sequence], sequence);
            b.replace(names.get(sequence as usize).copied().unwrap_or("last"));
        }
        let state_of = |sequence: u64| states[sequence as usize - 1];
        assert_eq!(b.collect(&[], state_of), ["a", "f"]);
        let asked = RefCell::new(Vec::new());
        let again = |sequence| {
            asked.borrow_mut().push(sequence);
            Complete
        };
        assert_eq!(b.collect(&[], again), ["a", "f", "b"]);
        assert_eq!(*asked.borrow(), [2]);
        assert_eq!((b.uses.pending(), b.uses.unconfirmed()), (3, 3));
        drop(b.uses.release_all(true));
        assert_eq!(b.dropped.borrow().len(), names.len() + 1);
    }

    #[test]
    fn the_artifacts_of_an_unfinished_device_are_never_dropped() {
        let mut b = Bench::new();
        b.record(5);
        b.submit(&[5], 1);
        b.replace("b");
        assert!(b.uses.release_all(false).is_empty());
        drop(b.uses);
        assert_eq!(*b.dropped.borrow(), [""; 0]);
    }

    /// 結ばずに捨てた番号の投入は、どの通し番号が `Complete` でも残り、次の投入は別の番号を受ける。
    #[test]
    fn a_submission_that_was_never_issued_is_kept_and_its_number_is_not_reused() {
        let mut b = Bench::new();
        b.record(5);
        let lost = b.uses.hand_over(BACKEND, &[5]).expect("a number");
        assert_eq!(lost.0, 1);
        drop(lost);
        b.replace("b");
        // 背後実装の通し番号は失敗で進まないので、次の投入が 1 を受ける。
        b.record(6);
        let next = b.uses.hand_over(BACKEND, &[6]).expect("a number");
        assert_eq!(next.0, 2);
        b.uses.issued(next, 1);
        b.replace("c");
        assert_eq!(b.uses.unconfirmed(), 2);
        // 尋ねるのは結んだ通し番号の 1 だけで、部品の番号の 2 ではない。
        let asked = RefCell::new(Vec::new());
        let complete = |sequence| {
            asked.borrow_mut().push(sequence);
            Complete
        };
        assert_eq!(b.collect(&[5, 6], complete), ["b"]);
        assert_eq!(*asked.borrow(), [1]);
        assert_eq!((b.uses.pending(), b.uses.unconfirmed()), (1, 1));
        assert_eq!(b.collect(&[], |_| panic!("no submission to ask")), ["b"]);
        drop(b.uses.release_all(true));
        assert_eq!(*b.dropped.borrow(), ["b", "a", "c"]);
        assert_eq!(b.uses.unconfirmed(), 0);
    }

    /// 尽きた後の呼び出しは、何度でも `Err` で、記録先の分を付け替えない。
    #[test]
    fn exhausted_numbers_refuse_the_submission_and_hand_nothing_over() {
        let mut b = Bench::new();
        b.uses.last = u64::MAX - 1;
        b.record(5);
        let last = b.uses.hand_over(BACKEND, &[5]).expect("the last number");
        assert_eq!(last.0, u64::MAX);
        b.uses.issued(last, 1);
        b.record(6);
        b.replace("b");
        for _ in 0..2 {
            assert!(matches!(
                b.uses.hand_over(BACKEND, &[6]),
                Err(ContractError::BackendFailure {
                    op: "submit",
                    backend: BACKEND,
                    ..
                })
            ));
            assert_eq!(b.uses.unconfirmed(), 1);
        }
        assert_eq!(b.collect(&[], |_| Complete), [""; 0]);
        // 付け替わっていないので、記録先を閉じれば外れる。
        assert_eq!(b.collect(&[6], |_| Complete), ["a"]);
    }

    /// `Drop` を持たない成果物で、渡した物の全部が、2 つの口から 1 回ずつ返る。
    #[test]
    fn every_artifact_is_returned_exactly_once() {
        let mut uses = ArtifactUses::new();
        assert!(uses.insert(1, 0).is_ok());
        let mut returned = Vec::new();
        for round in 1..=20_u64 {
            assert!(uses.record(round, 1).is_some());
            let number = uses.hand_over(BACKEND, &[round]).expect("a number");
            // 5 回に 1 回は、投入が失敗したとして結ばない。
            if round % 5 != 0 {
                uses.issued(number, round);
            }
            assert!(uses.replace(1, round).is_ok());
            // 3 の倍数の投入は走り続け、7 の倍数の投入は失敗する。
            uses.settle([round], |sequence| match sequence {
                s if s % 3 == 0 => Pending,
                s if s % 7 == 0 => Lost,
                _ => Complete,
            });
            returned.extend(uses.take_released());
            assert!(uses.take_released().is_empty());
        }
        assert_eq!(returned, [0, 1, 3, 7, 10, 12, 15, 16, 18]);
        assert_eq!(uses.pending(), 11);
        returned.extend(uses.release_all(true));
        assert!(uses.release_all(true).is_empty());
        returned.sort_unstable();
        assert_eq!(returned, Vec::from_iter(0..=20));
    }

    /// 投入の途中の panic でも、取り出した記録先を控える。
    #[test]
    fn a_panic_inside_a_submission_still_notes_its_encoders() {
        let closed = ClosedEncoders::new();
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _claimed = ClaimedEncoders::new(&closed, &[7, 8]);
            std::panic::resume_unwind(Box::new(()));
        }));
        assert!(caught.is_err());
        assert_eq!(closed.take(), [7, 8]);
        assert_eq!(closed.take(), [0; 0]);
    }
}
