//! 作成済みのパイプラインの中身の差し替えと、古い中身の回収（TASK-1774 のポインタ）。feature `hot-reload` の下だけで組む。
//!
//! 中身は作成と同じ `build_pipeline_entry` で作る。`unsafe` は持たない。モジュールを外すのは cudarc の `CudaModule` の drop で、
//! ここでは、それを呼んでよい時を決める。

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::MutexGuard;

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    OperandSpec, PipelineHandle, PipelineInput, validate_declared_operands,
};

use super::context::Taken;
use super::pipeline_table::{PipelineTable, UnloadCalls};
use super::{
    BACKEND, C2_OP_REPLACE_CHECKED, CudaDevice, DeviceEvent, DriverFailure, PipelineEntry,
    PipelineOrigin, SubmissionSpan, Submissions, backend_failure, discard_panic,
    guard_memory_panic, sticky_lost_reason,
};

/// モジュールを外した時の失敗に付ける操作の名前。
const UNLOAD: &str = "cuModuleUnload";

/// 差し替えてよい出どころか。`Caller` だけを通し、`Bundled` は `InvalidArgument`。
fn check_replaceable(current: PipelineOrigin) -> Result<(), ContractError> {
    match current {
        PipelineOrigin::Caller => Ok(()),
        PipelineOrigin::Bundled => Err(ContractError::InvalidArgument(
            "a bundled pipeline cannot be replaced".into(),
        )),
    }
}

/// 取り出した前の記録のうち、context に戻す物。sticky error は戻さない。取り出した側が device をロストへ移している。
fn record_to_keep(taken: Taken) -> Option<Taken> {
    let keep = |failure: DriverFailure| sticky_lost_reason(failure).is_none();
    let kept = Taken {
        own: taken.own.filter(|failure| keep(*failure)),
        given: taken
            .given
            .filter(|error| keep(DriverFailure::from(*error))),
    };
    (!kept.is_empty()).then_some(kept)
}

/// 失敗は `ErrorRouter` の報告の列に積む。列は積むだけで、利用者の関数を呼ばない。provider が返す device が、操作から戻る前に配る。
impl UnloadCalls for CudaDevice {
    type Record = Taken;
    type Failure = ContractError;

    fn is_lost(&self) -> bool {
        Self::is_lost(self)
    }

    fn take_earlier(&self) -> Option<Taken> {
        record_to_keep(self.take_records(UNLOAD))
    }

    fn put_back(&self, earlier: Taken) {
        self.context.put_back(earlier);
    }

    fn bind(&self) -> Result<(), ContractError> {
        const OP: &str = "bind_to_thread";
        guard_memory_panic(OP, || {
            self.driver_result(OP, self.context.bind_current_thread(), |e| {
                backend_failure(OP, e)
            })
        })
    }

    fn take_failure(&self) -> Option<ContractError> {
        self.driver_result(UNLOAD, self.context.take_given(), |e| {
            backend_failure(UNLOAD, e)
        })
        .err()
    }

    /// `DeviceLost` は列が受けない。ロストは、今ある通知が伝える。
    fn report(&self, failure: ContractError) {
        self.errors.report_queue().push(failure);
    }
}

impl CudaDevice {
    /// `replace_pipeline`・`replace_pipeline_checked` の本体。宣言を照らすのは `declared` が `Some` のときだけ。
    ///
    /// 照らす順は、ロスト、handle の device と表、出どころ、宣言、作成と同じ入力の照らしと作成（handle の能力の要求を含む）、
    /// もう一度のロスト、台帳の番号の残り。配置と共有メモリの上限の宣言は、いまの中身の物を使う。作る間は、どの表の錠も持たない。
    /// 置く前に断ったときは、作った中身を落とし、表も handle も変えない。ロストで断ったときも落とす。作った中身を使う命令は 1 つも積んでいない。
    /// 戻る前に、終端になった登録済みの callback を錠の外で呼ぶ。置いた後の回収か callback の間にロストしたときも `DeviceLost` を返し、
    /// このときは中身が替わっている。
    pub(super) fn replace_pipeline_with(
        &self,
        op: &'static str,
        pipeline: &PipelineHandle,
        input: PipelineInput<'_>,
        declared: Option<&[OperandSpec<'_>]>,
    ) -> Result<(), ContractError> {
        let _deliver = self.lost_delivery();
        self.check_not_lost()?;
        let generation = self.current_generation();
        let (origin, layout, group_memory) = self.with_pipeline_entry(op, pipeline, |entry| {
            (entry.origin, entry.layout.clone(), entry.group_memory)
        })?;
        check_replaceable(origin)?;
        if let Some(declared) = declared {
            validate_declared_operands(declared, &layout)?;
        }
        let entry = self.build_pipeline_entry(
            input,
            &layout,
            pipeline.__backend_requirements(),
            declared.map(|declared| (C2_OP_REPLACE_CHECKED, declared)),
            PipelineOrigin::Caller,
            group_memory,
        )?;
        let (unplaced, replaced) = {
            let (_buffers, subs) = self.lock_observed();
            let mut pipelines = self.lock_pipelines();
            if self.is_lost() || self.current_generation() != generation {
                let lost = ContractError::DeviceLost {
                    generation: self.current_generation(),
                };
                (Some(entry), Err(lost))
            } else {
                let unplaced = pipelines.replace(pipeline.__backend_id(), entry).err();
                self.release_artifacts(&mut pipelines, &subs);
                let replaced = match &unplaced {
                    None => Ok(()),
                    Some(_) => Err(ContractError::BackendFailure {
                        op,
                        backend: BACKEND,
                        detail: "the pipeline artifact cannot be stored".into(),
                    }),
                };
                (unplaced, replaced)
            }
        };
        drop(unplaced);
        self.drive_callbacks();
        self.check_not_lost().and(replaced)
    }

    /// 投入の完了を観測し、差し替えた後の古い中身を回収する。錠を持たずに呼ぶ。
    ///
    /// 差し替えが無くても呼ぶ。呼ばないと、記録先と投入の控えが増え続ける。panic は外へ出さない。投入が成功した後にも呼ばれ、
    /// 巻き戻すと呼び出し側が印を受け取れないため。
    pub(super) fn release_replaced(&self) {
        let released = catch_unwind(AssertUnwindSafe(|| {
            let (_buffers, subs) = self.lock_observed();
            self.release_artifacts(&mut self.lock_pipelines(), &subs);
        }));
        if let Err(payload) = released {
            discard_panic(payload);
        }
    }

    /// 使う記録先と投入の無くなった古い中身を表から外し、モジュールを外す。投入済みの表を回収した後に、その錠を持ったまま呼ぶ。
    ///
    /// context を結べなかった失敗と、モジュールを外した時の失敗は、呼んだ操作の結果を変えずに報告の列へ積む。
    ///
    /// device の `Drop` からは呼ばない（`Submissions::artifact_state`）。
    fn release_artifacts(
        &self,
        pipelines: &mut MutexGuard<'_, PipelineTable<PipelineEntry>>,
        subs: &Submissions<SubmissionSpan<DeviceEvent>>,
    ) {
        pipelines.collect(self.open.closed.take(), |sequence| {
            subs.artifact_state(sequence)
        });
        pipelines.unload_idle(self);
    }

    /// 置き換えられ、まだ外していない中身の数。回収はしない。
    pub(super) fn pending_pipelines(&self) -> u64 {
        self.lock_pipelines().pending()
    }
}

#[cfg(test)]
mod tests {
    use fandhe_silicon_core::error::CompletionStateEx::{Complete, Lost, Pending, Unknown};
    use fandhe_silicon_core::execution::__BackendSharedEncoderCloser;

    use super::super::{GroupState, OpenEncoders, WriteStep, settle_host_writes};
    use super::*;

    #[test]
    fn only_the_callers_pipelines_are_replaceable() {
        assert_eq!(check_replaceable(PipelineOrigin::Caller), Ok(()));
        assert!(matches!(
            check_replaceable(PipelineOrigin::Bundled),
            Err(ContractError::InvalidArgument(_))
        ));
        assert_eq!(C2_OP_REPLACE_CHECKED, "replace_pipeline_checked(C2)");
    }

    /// sticky error でない記録だけを戻す。
    #[test]
    fn only_a_record_that_does_not_lose_the_device_is_kept() {
        use cudarc::driver::DriverError;
        use cudarc::driver::sys::CUresult as R;

        // `DriverError` の `Debug` は driver を呼ぶので、値だけを比べる。
        for (code, kept) in [
            (R::CUDA_ERROR_INVALID_VALUE, true),
            (R::CUDA_ERROR_INVALID_HANDLE, true),
            (R::CUDA_ERROR_ILLEGAL_ADDRESS, false),
            (R::CUDA_ERROR_LAUNCH_FAILED, false),
        ] {
            let failure = DriverFailure::from(code);
            let own = record_to_keep(Taken {
                own: Some(failure),
                given: None,
            });
            assert!(own.map(|taken| taken.own) == kept.then_some(Some(failure)));
            let given = record_to_keep(Taken {
                own: None,
                given: Some(DriverError(code)),
            });
            assert!(given.map(|taken| taken.given) == kept.then_some(Some(DriverError(code))));
        }
        assert!(record_to_keep(Taken::default()).is_none());
    }

    /// 払い出していない番号は `Unknown`、表に残る番号は `Pending`、失敗として回収した番号は `Lost`。
    /// 失敗した投入は番号を進めない。
    #[test]
    fn a_submission_is_complete_only_after_its_end_was_observed() {
        let failure = || ContractError::DeviceLost { generation: 1 };
        let mut subs = Submissions::<GroupState>::new();
        assert_eq!(subs.issue(|| Err(failure())), Err(failure()));
        assert_eq!([0, 1].map(|n| subs.artifact_state(n)), [Unknown, Unknown]);
        for state in [
            GroupState::Failed,
            GroupState::Completed,
            GroupState::Pending,
            GroupState::Completed,
        ] {
            let _ = subs.issue(|| Ok(state));
        }
        assert_eq!([1, 2, 3, 4].map(|n| subs.artifact_state(n)), [Pending; 4]);
        subs.reclaim(|state| *state);
        // 4 番は完了しているが、3 番が先頭を止めるので、まだ観測していない。
        assert_eq!(
            [1, 2, 3, 4, 5].map(|n| subs.artifact_state(n)),
            [Lost, Complete, Pending, Pending, Unknown]
        );
        subs.reclaim(|_| GroupState::Completed);
        assert_eq!(
            [1, 3, 4].map(|n| subs.artifact_state(n)),
            [Lost, Complete, Complete]
        );
    }

    /// 待ちの失敗の印は終わりを決めない。印の付いた番号も、終了の event の完了を観測するまで `Pending`、した後は `Complete`。
    #[test]
    fn a_failed_wait_ends_with_its_own_event() {
        let mut subs = Submissions::<GroupState>::new();
        let _ = subs.issue(|| Ok(GroupState::Pending));
        subs.mark_wait_failure(1, ContractError::Timeout);
        subs.reclaim(|state| *state);
        assert_eq!(subs.artifact_state(1), Pending);
        subs.reclaim(|_| GroupState::Completed);
        assert!(subs.is_unfinished(1));
        assert_eq!(subs.artifact_state(1), Complete);
    }

    /// 解決の書き込みが残る番号は `Pending`、書けなかった番号は `Lost`。
    #[test]
    fn a_submission_with_a_resolve_to_write_is_not_complete() {
        for (step, after) in [
            (WriteStep::Done, Complete),
            (WriteStep::Keep, Pending),
            (WriteStep::Failed, Lost),
        ] {
            let mut subs = Submissions::<GroupState>::new();
            let _ = subs.issue(|| Ok(GroupState::Completed));
            subs.host_writes_due.insert(1);
            subs.reclaim(|state| *state);
            assert_eq!(subs.artifact_state(1), Pending, "{step:?}");
            settle_host_writes(&mut subs, false, |state| *state, |_, _| step);
            assert_eq!(subs.artifact_state(1), after, "{step:?}");
        }
    }

    /// 投入せずに落ちた記録先だけを控える。投入の口が取り出した記録先と、知らない識別子は控えない。
    #[test]
    fn only_an_encoder_dropped_while_open_is_noted_by_the_closer() {
        let open = OpenEncoders::default();
        for id in [1, 2] {
            open.open(id);
        }
        assert!(open.claim(&[1]).is_ok());
        for id in [1, 2, 2, 3, 0] {
            __BackendSharedEncoderCloser::close(&open, id);
        }
        assert_eq!(open.closed.take(), [2]);
    }
}
