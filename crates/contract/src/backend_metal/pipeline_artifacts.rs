//! パイプラインの成果物を、記録から破棄まで数える部品（TASK-1772 のポインタ）。feature `hot-reload` の下だけで組む。
//!
//! 共通の台帳（`PipelineArtifactLedger`）を、`Submissions` の答えと `OpenEncoders` の後始末につなぐ。守る事は台帳の rustdoc のとおり。
//! Objective-C の型を持たず、device に触らない。[`ArtifactUses`] は `MetalDevice` のパイプラインの表の錠の中に置く。

use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

use fandhe_silicon_core::error::CompletionStateEx;
use fandhe_silicon_core::execution::{ArtifactNumber, PipelineArtifactLedger};

/// 成果物の台帳と、`settle` がまだ終わりの答えを受けていない投入の番号。
pub(super) struct ArtifactUses<A> {
    ledger: PipelineArtifactLedger<A>,
    unfinished: BTreeSet<u64>,
}

impl<A> ArtifactUses<A> {
    pub(super) const fn new() -> Self {
        Self {
            ledger: PipelineArtifactLedger::new(),
            unfinished: BTreeSet::new(),
        }
    }

    /// `pipeline` の最初の成果物を登録する。登録済みか、番号が尽きていれば `artifact` をそのまま返す。
    pub(super) fn insert(&mut self, pipeline: u64, artifact: A) -> Result<ArtifactNumber, A> {
        self.ledger.insert(pipeline, artifact)
    }

    /// `pipeline` の中身を置き換える。登録が無いか、番号が尽きていれば `artifact` をそのまま返す。
    pub(super) fn replace(&mut self, pipeline: u64, artifact: A) -> Result<ArtifactNumber, A> {
        self.ledger.replace(pipeline, artifact)
    }

    /// 置き換えられ、まだ破棄していない成果物の数。
    pub(super) fn pending(&self) -> u64 {
        self.ledger.pending()
    }

    /// 台帳の `record` と `get` を続けて呼ぶ。登録が無ければ `None`。
    pub(super) fn record(&mut self, encoder: u64, pipeline: u64) -> Option<(ArtifactNumber, &A)> {
        let number = self.ledger.record(encoder, pipeline)?;
        Some((number, self.ledger.get(number)?))
    }

    /// 台帳の `current` と `get` を続けて呼ぶ。使う側には数えない。
    pub(super) fn current(&self, pipeline: u64) -> Option<&A> {
        self.ledger.get(self.ledger.current(pipeline)?)
    }

    /// 番号の成果物。台帳の `get` と同じ。
    pub(super) fn get(&self, number: ArtifactNumber) -> Option<&A> {
        self.ledger.get(number)
    }

    /// 台帳の `submit`。`sequence` は、次の `settle` から状態を尋ねる番号に入る。
    pub(super) fn hand_over(&mut self, encoders: &[u64], sequence: u64) {
        self.ledger.submit(encoders, sequence);
        self.unfinished.insert(sequence);
    }

    /// `closed` に台帳の `close`、`state_of` が `Complete` と答えた投入に `finish` を呼ぶ。成果物は破棄しない（`release`）。
    ///
    /// `Pending` の投入は次も尋ねる。ほかの答えの投入は、`finish` を呼ばずに、以後は尋ねない。
    pub(super) fn settle(
        &mut self,
        closed: impl IntoIterator<Item = u64>,
        state_of: impl Fn(u64) -> CompletionStateEx,
    ) {
        for encoder in closed {
            self.ledger.close(encoder);
        }
        let ledger = &mut self.ledger;
        self.unfinished
            .retain(|sequence| match state_of(*sequence) {
                CompletionStateEx::Pending => true,
                CompletionStateEx::Complete => {
                    ledger.finish(*sequence);
                    false
                }
                _ => false,
            });
    }

    /// 台帳の `take_released` が返す物を破棄する。
    pub(super) fn release(&mut self) {
        drop(self.ledger.take_released());
    }

    /// 台帳を空にする。`all_finished` が真なら成果物を破棄し、偽なら `forget` する。`MetalDevice` の `Drop` が呼ぶ。
    pub(super) fn release_all(&mut self, all_finished: bool) {
        self.unfinished.clear();
        if all_finished {
            drop(self.ledger.drain());
        } else {
            std::mem::forget(std::mem::take(&mut self.ledger));
        }
    }
}

/// もう投入されない記録先の識別子の控え。錠は葉で、持つ間にほかの錠を取らない。
///
/// `OpenEncoders::close` と [`ClaimedEncoders`] が足し、取り出した側が [`ArtifactUses::settle`] へ渡す。
pub(super) struct ClosedEncoders {
    ids: Mutex<Vec<u64>>,
}

impl ClosedEncoders {
    pub(super) const fn new() -> Self {
        Self {
            ids: Mutex::new(Vec::new()),
        }
    }

    pub(super) fn note(&self, ids: &[u64]) {
        self.ids
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(ids);
    }

    /// 控えた識別子を取り出し、控えを空にする。
    pub(super) fn take(&self) -> Vec<u64> {
        std::mem::take(&mut *self.ids.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// `OpenEncoders::claim` が取り出した記録先の番人。落ちるときに、`ids` の全部を `closed` へ控える。
///
/// `submit_one`・`submit_records` が、`claim` から `commit_records` が戻るまで持つ。
pub(super) struct ClaimedEncoders<'a> {
    closed: &'a ClosedEncoders,
    ids: &'a [u64],
}

impl<'a> ClaimedEncoders<'a> {
    pub(super) const fn new(closed: &'a ClosedEncoders, ids: &'a [u64]) -> Self {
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
pub(super) fn artifact_numbers<const N: usize>() -> [ArtifactNumber; N] {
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

        /// 1 回の回収。破棄した全部の名前を返す。
        fn collect(
            &mut self,
            closed: &[u64],
            state_of: impl Fn(u64) -> CompletionStateEx,
        ) -> Vec<&'static str> {
            self.uses.settle(closed.iter().copied(), state_of);
            self.uses.release();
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
        b.uses.hand_over(&[5], 1);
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
            b.uses.hand_over(&[sequence], sequence);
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
        assert_eq!(b.uses.pending(), 3);
        b.uses.release_all(true);
        assert_eq!(b.dropped.borrow().len(), names.len() + 1);
    }

    #[test]
    fn the_artifacts_of_an_unfinished_device_are_never_dropped() {
        let mut b = Bench::new();
        b.record(5);
        b.uses.hand_over(&[5], 1);
        b.replace("b");
        b.uses.release_all(false);
        drop(b.uses);
        assert_eq!(*b.dropped.borrow(), [""; 0]);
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
