//! 番号を持たずに終わった投入が stream に残した仕事の印（TASK-2070 のポインタ）。
//!
//! 命令を積んだ後に失敗した投入は、番号を払い出さず、バッファの使いにも入らない。積んだカーネルは走るが、その完了を待つ相手が
//! 無い。device の stream の上では順が決まるが、別の stream に積む転送はカーネルを待たない。`issue_event` が印を残し、
//! `enqueue_transfer` が転送の前に読む。device に触らない部品だけを置く。

use std::sync::atomic::{AtomicBool, Ordering};

/// 投入 1 つの見張り。`numbered` を呼ばずに落ちると、印を立てる。
///
/// 命令を積み始める前に作る。失敗が何も積まないうちのものでも、積んだかが分からなくても、panic の巻き戻しでも立てる。
/// 印は下ろさない。立った後は、別の stream の転送が device の stream の仕事を余分に待つだけで、順は崩れない。
pub(super) struct UnnumberedWork<'a> {
    mark: &'a AtomicBool,
    numbered: bool,
}

impl<'a> UnnumberedWork<'a> {
    /// 命令を積む前に呼ぶ。呼ぶ側がバッファの表の錠を持ち、落とすまで放さない。
    pub(super) fn watch(mark: &'a AtomicBool) -> Self {
        Self {
            mark,
            numbered: false,
        }
    }

    /// 番号を払い出し、触るバッファの使いに足した後に呼ぶ。印は変えない。
    pub(super) fn numbered(mut self) {
        self.numbered = true;
    }
}

impl Drop for UnnumberedWork<'_> {
    fn drop(&mut self) {
        if !self.numbered {
            self.mark.store(true, Ordering::Release);
        }
    }
}

/// 印が立っていれば `join` を呼び、その結果を返す。立っていなければ何もしない。別の stream に転送を積む前に呼ぶ。
pub(super) fn follow<E>(mark: &AtomicBool, join: impl FnOnce() -> Result<(), E>) -> Result<(), E> {
    if mark.load(Ordering::Acquire) {
        join()
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{SubmissionSpan, Submissions, bracket_launch};
    use super::*;
    use fandhe_silicon_core::error::ContractError;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    /// 投入のどこで終わらせるか。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Stop {
        Start,
        Launch,
        End,
        /// 番号を払い出した後・使いに足す前。
        Recorded,
        Nowhere,
    }

    /// `issue_event` と同じ順で、見張りを作り、開始・積み込み・終了を通し、番号を払い出す。`panics` なら止める所で panic する。
    fn submit(mark: &AtomicBool, stop: Stop, panics: bool) -> Result<u64, ContractError> {
        let mut subs = Submissions::<SubmissionSpan<()>>::new();
        let step = |at: Stop| {
            if at != stop {
                return Ok(());
            }
            assert!(!panics, "the step panics");
            Err(ContractError::InvalidArgument("the step fails".into()))
        };
        let work = UnnumberedWork::watch(mark);
        let sequence = subs.issue(|| {
            bracket_launch(
                || step(Stop::Start),
                || step(Stop::Launch),
                || step(Stop::End),
            )
        })?;
        step(Stop::Recorded)?;
        work.numbered();
        Ok(sequence)
    }

    #[test]
    fn every_way_a_submission_ends_without_a_number_leaves_the_mark() {
        for stop in [Stop::Start, Stop::Launch, Stop::End, Stop::Recorded] {
            let mark = AtomicBool::new(false);
            assert!(submit(&mark, stop, false).is_err(), "{stop:?}");
            assert!(mark.load(Ordering::Acquire), "{stop:?}");
            let mark = AtomicBool::new(false);
            let ended = catch_unwind(AssertUnwindSafe(|| submit(&mark, stop, true)));
            assert!(ended.is_err(), "{stop:?}");
            assert!(mark.load(Ordering::Acquire), "{stop:?} panics");
        }
    }

    #[test]
    fn a_numbered_submission_neither_leaves_nor_clears_the_mark() {
        for marked in [false, true] {
            let mark = AtomicBool::new(marked);
            assert_eq!(submit(&mark, Stop::Nowhere, false), Ok(1));
            assert_eq!(mark.load(Ordering::Acquire), marked);
        }
    }

    #[test]
    fn a_transfer_follows_only_when_marked_and_stops_if_it_cannot() {
        let mark = AtomicBool::new(false);
        assert_eq!(follow(&mark, || Err("joined")), Ok(()));
        mark.store(true, Ordering::Release);
        for result in [Ok(()), Err("joined")] {
            let mut calls = 0;
            let followed = follow(&mark, || {
                calls += 1;
                result
            });
            assert_eq!((followed, calls), (result, 1));
            // 続けた後も印は残る。
            assert!(mark.load(Ordering::Acquire));
        }
    }
}
