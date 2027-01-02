//! 作成済みの compute パイプラインの中身の差し替え（TASK-1773 のポインタ）。feature `hot-reload` の下だけで組む。
//!
//! 作成と同じ `admit_pipeline`・`create_objects` を通す。下位の API を直に呼ばず、`unsafe` も持たない。
//! 置き換えた中身は表の台帳が持ち、使う記録先と投入が無くなった後に `release_artifacts` が破棄する。

use std::sync::atomic::Ordering;
use std::sync::{MutexGuard, PoisonError};

use fandhe_silicon_core::capability::{CUSTOM_PORT_AVAILABLE, CapabilityLevel, CapabilityQuery};
use fandhe_silicon_core::capability_requirement::check_requirements;
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::execution::{
    BindingLayout, OperandSpec, PipelineHandle, PipelineInput, validate_declared_operands,
};

use super::compute::{
    PIPELINE_CREATION_ENABLED, PipelineCalls, PipelineObjects, PipelineOrigin, PipelineTable,
    VulkanPipelineCalls, create_objects, destroy_objects, not_stored, pipeline_failure,
};
use super::{Submissions, VulkanDevice};

/// 差し替えの鍵の答え。`enabled` は生成の門で、閉じていれば差し替えも断るので `Unsupported`。
pub(super) fn replace_query(enabled: bool) -> CapabilityQuery {
    if enabled {
        return CUSTOM_PORT_AVAILABLE;
    }
    CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(UnsupportedReason::NotSupported),
        evidence: None,
    }
}

/// 作ったが、まだ表に入れていない中身。表へ渡さずに落ちれば、どの戻り道でも（panic でも）破棄する。
pub(super) struct Unplaced<'a, C: PipelineCalls> {
    calls: &'a C,
    objects: Option<PipelineObjects>,
}

impl<'a, C: PipelineCalls> Unplaced<'a, C> {
    pub(super) const fn new(calls: &'a C, objects: PipelineObjects) -> Self {
        Self {
            calls,
            objects: Some(objects),
        }
    }

    /// `id` の中身と置き換える。表が受け取らなければ、物は手元に残り、落ちるときに破棄する。
    pub(super) fn place(
        &mut self,
        table: &mut PipelineTable,
        op: &'static str,
        id: u64,
    ) -> Result<(), ContractError> {
        let Some(objects) = self.objects.take() else {
            return Err(not_stored(op));
        };
        table.replace(id, objects).map_err(|objects| {
            self.objects = Some(objects);
            not_stored(op)
        })
    }
}

impl<C: PipelineCalls> Drop for Unplaced<'_, C> {
    fn drop(&mut self) {
        if let Some(objects) = self.objects.take() {
            destroy_objects(self.calls, objects);
        }
    }
}

impl VulkanDevice {
    /// パイプラインの表の錠を取る。錠の順は、バッファの表、投入済みの表、この表、開いている記録先。
    pub(super) fn lock_pipelines(&self) -> MutexGuard<'_, PipelineTable> {
        self.pipelines
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// `replace_pipeline`・`replace_pipeline_checked` の本体。宣言を照らすのは `declared` が `Some` のときだけ。
    ///
    /// 照らす順は、ロスト、生成の門（閉じたビルドは `Unsupported`）、handle の device と表、宣言、handle の能力の要求、
    /// 作成と同じ入力の照らしと門、作成、もう一度のロスト、台帳の番号の残り。配置は、いまの中身の `slots` を使う。
    /// 作る間は、どの表の錠も持たない。失敗のときは、作った物を破棄し、表も handle も変えない。
    pub(super) fn replace_pipeline_with(
        &self,
        op: &'static str,
        pipeline: &PipelineHandle,
        input: PipelineInput<'_>,
        declared: Option<&[OperandSpec<'_>]>,
    ) -> Result<(), ContractError> {
        self.check_not_lost()?;
        if !PIPELINE_CREATION_ENABLED {
            return Err(super::unsupported(op));
        }
        let generation = self.current_generation();
        if pipeline.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        let id = pipeline.__backend_id();
        let Some((_, slots, _)) = self.lock_pipelines().dispatch_info(id) else {
            return Err(ContractError::InvalidArgument(format!(
                "{op}: unknown pipeline"
            )));
        };
        let layout = BindingLayout::new(slots);
        if let Some(declared) = declared {
            validate_declared_operands(declared, &layout)?;
        }
        check_requirements(self, pipeline.__backend_requirements())?;
        let (plan, facts) = self.admit_pipeline(&input, &layout)?;
        let Some(device) = self.native.device.as_ref() else {
            return Err(ContractError::DeviceUnavailable(format!(
                "{op}: device is not open"
            )));
        };
        let calls = VulkanPipelineCalls { device };
        let objects = match create_objects(&calls, &plan, facts, PipelineOrigin::Caller) {
            Ok(objects) => objects,
            Err((call, result)) => {
                self.note_loss(result);
                let error = pipeline_failure(call, result, generation);
                if matches!(error, ContractError::DeviceLost { .. }) {
                    self.settle_observed_loss()?;
                }
                return Err(error);
            }
        };
        let mut made = Unplaced::new(&calls, objects);
        // 利用者の callback を呼びうるので、錠を取る前に照らす。
        self.check_not_lost()?;
        let lost = {
            let mut state = self.lock_submit();
            self.reclaim_submitted(&mut state);
            let mut table = self.lock_pipelines();
            let lost = self.loss_seen.load(Ordering::Acquire)
                || self.lost.is_lost()
                || self.current_generation() != generation;
            if !lost {
                made.place(&mut table, op, id)?;
                self.release_artifacts(&mut table, &state.submissions);
            }
            lost
        };
        if lost {
            self.check_not_lost()?;
            return super::lost_result(true, self.current_generation());
        }
        Ok(())
    }

    /// 使う記録先と投入の無くなった、置き換え済みの中身を破棄する。投入済みの表とパイプラインの表の錠を握って呼ぶ。
    ///
    /// 呼ぶのは、投入済みの表を回収した後。device の `Drop` からは呼ばない。投入の表を手放した後は、
    /// 終わっていない投入にも誤って `Complete` と答えるので、使用中の中身を破棄してしまう。
    pub(super) fn release_artifacts(
        &self,
        table: &mut PipelineTable,
        submissions: &Submissions<super::Submitted>,
    ) {
        let Some(device) = self.native.device.as_ref() else {
            return;
        };
        table.release_finished(
            &VulkanPipelineCalls { device },
            self.open.closed.take(),
            |sequence| submissions.artifact_state(sequence),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use CompletionStateEx::{Complete, Lost, Pending, Unknown};
    use fandhe_silicon_core::error::{CompletionState, CompletionStateEx};
    use fandhe_silicon_core::execution::__BackendSharedEncoderCloser;

    use super::super::{GroupState, OpenEncoders};
    use super::*;

    #[test]
    fn the_key_follows_the_creation_gate() {
        assert_eq!(replace_query(true), CUSTOM_PORT_AVAILABLE);
        assert_eq!(
            replace_query(false),
            CapabilityQuery {
                level: CapabilityLevel::Unsupported,
                unsupported_reason: Some(UnsupportedReason::NotSupported),
                evidence: None,
            }
        );
    }

    fn lost(generation: u64) -> ContractError {
        ContractError::DeviceLost { generation }
    }

    /// 待避した番号は、後の番号が回収されても `Pending` で、自分の fence の完了の後にだけ `Complete`。
    #[test]
    fn a_held_submission_is_pending_until_its_own_fence_completes() {
        let done = AtomicBool::new(false);
        let classify = |group: &u64| match group {
            1 if !done.load(Ordering::SeqCst) => GroupState::Pending,
            _ => GroupState::Completed,
        };
        // 投入の失敗で待避する道と、待ちの失敗で待避する道。
        for refused in [true, false] {
            done.store(false, Ordering::SeqCst);
            let mut subs = Submissions::<u64>::new();
            assert_eq!(subs.issue(|| Ok(1)), Ok(1));
            assert_eq!(subs.artifact_state(1), Pending);
            if refused {
                assert_eq!(subs.confirm_queued(1, |_| Some(lost(1))), Err(lost(1)));
            } else {
                subs.mark_wait_failure(1, lost(1));
            }
            assert_eq!(subs.issue(|| Ok(2)), Ok(2));
            subs.reclaim(classify, |_| {}, || false);
            assert_eq!(subs.watermark, 2);
            assert_eq!(
                (subs.artifact_state(1), subs.artifact_state(2)),
                (Pending, Complete)
            );
            done.store(true, Ordering::SeqCst);
            // ロストを知っていれば、完了していても外さない。
            subs.reclaim(classify, |_| {}, || true);
            assert_eq!(subs.artifact_state(1), Pending);
            subs.reclaim(classify, |_| {}, || false);
            assert_eq!(subs.artifact_state(1), Complete);
            // 利用者への答えは `Lost` のまま。
            assert_eq!(subs.state_of(1, classify), CompletionState::Lost);
        }
    }

    /// 失敗として回収した番号は `Lost`、払い出していない番号は `Unknown`。失敗した投入は番号を進めない。
    #[test]
    fn a_failed_or_unissued_submission_is_never_complete() {
        let mut subs = Submissions::<GroupState>::new();
        assert_eq!(subs.issue(|| Err(lost(1))), Err(lost(1)));
        assert_eq!(
            (subs.artifact_state(0), subs.artifact_state(1)),
            (Unknown, Unknown)
        );
        for (sequence, state) in (1..).zip([GroupState::Failed, GroupState::Completed]) {
            assert_eq!(subs.issue(|| Ok(state)), Ok(sequence));
        }
        assert_eq!(
            (subs.artifact_state(1), subs.artifact_state(2)),
            (Pending, Pending)
        );
        subs.reclaim(|state| *state, |_| {}, || false);
        let states = [1, 2, 3].map(|sequence| subs.artifact_state(sequence));
        assert_eq!(states, [Lost, Complete, Unknown]);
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

/// 実際の投入と差し替えを重ねる試験（TASK-1773 のポインタ）。`--ignored` を付けたときだけ走る。
#[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]
mod device_tests {
    use ash::vk;
    use fandhe_silicon_core::device::Device;
    use fandhe_silicon_core::error::DeviceLostReason;
    use fandhe_silicon_core::execution::{CommandEncoder, CommandQueue, ComputeOps, DType};
    use fandhe_silicon_core::fault::{HookFault, inject};
    use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};

    use super::super::compute::RunKey;
    use super::super::compute::dispatch_device_tests::{
        buffer_of, increment, increment_input, no_op_input, open, ramp, read, record,
        record_increment, scale_add_input, scaled, wait,
    };
    use super::super::compute::tests::replacement::refused_inputs;
    use super::*;

    const LEN: u32 = 8;

    /// 束縛 0 を読んで束縛 1 へ書く 2 つのカーネル。配置はどちらも `[0, 1, 2, 3]` で、差し替え合える。
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Writer {
        /// 番号 2 の定数を掛け、番号 3 の定数を足す。
        ScaleAdd,
        /// 1 を足す。定数は読まない。
        Increment,
    }

    impl Writer {
        /// 差し替えの 2 つの向き。
        const BOTH_WAYS: [[Self; 2]; 2] = [
            [Self::ScaleAdd, Self::Increment],
            [Self::Increment, Self::ScaleAdd],
        ];

        fn input(self) -> PipelineInput<'static> {
            match self {
                Self::ScaleAdd => scale_add_input(),
                Self::Increment => increment_input(),
            }
        }

        /// CPU で求めた出力。
        fn output(self, input: &[u32], [mul, add]: [u32; 2]) -> Vec<u32> {
            match self {
                Self::ScaleAdd => scaled(input, mul, add),
                Self::Increment => scaled(input, 1, 1),
            }
        }

        /// `LEN` 要素ぶんの dispatch を積む。`LocalSize` が違うので、いまの中身が `self` でなければ断られる。
        fn record(
            self,
            b: &Bench,
            encoder: &mut CommandEncoder,
            [src, dst]: [&BufferHandle; 2],
            [mul, add]: [u32; 2],
        ) {
            let width = match self {
                Self::ScaleAdd => 4,
                Self::Increment => 1,
            };
            assert_eq!(
                record(
                    &b.d,
                    encoder,
                    &b.pipeline,
                    &[(0, src, 0), (1, dst, 0)],
                    &[(2, mul), (3, add)],
                    LEN / width,
                    [width, 1, 1],
                ),
                Ok(()),
                "{self:?}"
            );
        }
    }

    /// `increment` か `Writer` のパイプラインと、元・2 つの先のバッファ。
    struct Bench {
        d: VulkanDevice,
        pipeline: PipelineHandle,
        src: BufferHandle,
        dst: [BufferHandle; 2],
    }

    impl Bench {
        fn new() -> Self {
            let d = open();
            let pipeline = increment(&d);
            Self::with(d, pipeline)
        }

        fn writing(writer: Writer) -> Self {
            let d = open();
            let layout = BindingLayout::new(vec![0, 1, 2, 3]);
            let pipeline = d.create_pipeline(writer.input(), &layout).expect("created");
            Self::with(d, pipeline)
        }

        fn with(d: VulkanDevice, pipeline: PipelineHandle) -> Self {
            let src = buffer_of(&d, &ramp(10, LEN as usize));
            let dst = [(); 2].map(|()| buffer_of(&d, &[0; LEN as usize]));
            Self {
                d,
                pipeline,
                src,
                dst,
            }
        }

        fn record(&self, encoder: &mut CommandEncoder, to: usize) {
            let buffers = [&self.src, &self.dst[to]];
            assert_eq!(
                record_increment(&self.d, encoder, &self.pipeline, buffers, LEN),
                Ok(())
            );
        }

        /// 何も書かないカーネルに差し替える。
        fn replace(&mut self) {
            assert_eq!(
                self.d.replace_pipeline(&mut self.pipeline, no_op_input()),
                Ok(())
            );
        }

        fn replace_with(&mut self, writer: Writer) {
            assert_eq!(
                self.d.replace_pipeline(&mut self.pipeline, writer.input()),
                Ok(())
            );
        }

        /// `writer` の dispatch を元から `dst[to]` へ積む。
        fn write(
            &self,
            writer: Writer,
            encoder: &mut CommandEncoder,
            to: usize,
            constants: [u32; 2],
        ) {
            writer.record(self, encoder, [&self.src, &self.dst[to]], constants);
        }

        /// `dst[to]` が、`writer` の出力と全要素で一致する。
        fn assert_written(&self, writer: Writer, to: usize, constants: [u32; 2]) {
            let expected = writer.output(&ramp(10, LEN as usize), constants);
            assert_eq!(read(&self.d, &self.dst[to]), expected, "{writer:?} {to}");
        }

        /// いまの中身が `writer` で、元の値と定数を変えても、その出力だけを書く。
        fn assert_runs(&self, writer: Writer) {
            for (first, constants) in [(10, [3, 7]), (u32::MAX - 3, [5, 2]), (70_000, [2, 9])] {
                let input = ramp(first, LEN as usize);
                let [scaled, incremented] =
                    [Writer::ScaleAdd, Writer::Increment].map(|w| w.output(&input, constants));
                assert!(scaled.iter().zip(&incremented).all(|(a, b)| a != b));
                let src = buffer_of(&self.d, &input);
                let dst = buffer_of(&self.d, &ramp(9000, LEN as usize));
                let mut encoder = self.d.create_encoder();
                writer.record(self, &mut encoder, [&src, &dst], constants);
                wait(&self.d, self.d.submit(encoder, &[]).expect("submit"));
                let expected = writer.output(&input, constants);
                assert_eq!(read(&self.d, &dst), expected, "{writer:?} {first}");
                assert_eq!(read(&self.d, &src), input);
            }
        }

        /// 鍵の中身を、表がまだ持っているか。
        fn kept<const N: usize>(&self, keys: [RunKey; N]) -> [bool; N] {
            let table = self.d.lock_pipelines();
            keys.map(|key| table.origin_of(key).is_some())
        }

        /// 回収の入口を 1 回通した後の、置き換えられて残る中身の数。
        fn pending(&self) -> Option<u64> {
            self.d.release_finished();
            self.d.pending_pipeline_release_count()
        }

        /// 投入の口と同じ回収を 1 回通す。
        ///
        /// `pending` の入口は、残る中身が無ければ何も回収せずに戻る。その時も、終わった投入の控えを外す。
        fn collect(&self) {
            let mut buffers = self.d.lock();
            let mut state = self.d.lock_submit();
            self.d.reclaim_submitted(&mut state);
            self.d.retire_finished(&mut buffers, &state);
        }

        fn key(&self) -> RunKey {
            let id = self.pipeline.__backend_id();
            let table = self.d.lock_pipelines();
            table.dispatch_info(id).expect("registered").0
        }

        fn gate(&self, fault: HookFault) {
            assert_eq!(inject(self.d.fault_hooks(), fault), Ok(()));
        }

        /// 次の投入から、下位の呼び出し `call` の結果を `code` にする。
        fn inject_result(&self, call: &'static str, code: vk::Result) {
            self.d.injected_results.lock().unwrap().insert(call, code);
        }

        fn clear_injected(&self) {
            self.d.injected_results.lock().unwrap().clear();
        }

        /// 1 件を投入し、完了まで待つ。
        fn run(&self, to: usize) {
            let mut encoder = self.d.create_encoder();
            self.record(&mut encoder, to);
            let token = self.d.submit(encoder, &[]).expect("submit");
            wait(&self.d, token);
        }
    }

    /// 門が先に開いた回をやり直す上限。
    const GATE_ATTEMPTS: usize = 5;

    /// 門は期限が来ると自分で開く。`attempt` は、門で止めている間の数を確かめたら真、先に開いていたら偽を返す。
    /// 上限まで 1 度も確かめられなければ失敗とする。
    fn check_while_gated(attempt: impl FnMut() -> bool) {
        assert!(
            std::iter::repeat_with(attempt)
                .take(GATE_ATTEMPTS)
                .any(|checked| checked),
            "the gate opened too early in every attempt"
        );
    }

    /// 門で止めた投入の間は古い中身を持ち、完了の後に破棄する。差し替えの前後の記録は、それぞれの中身で走る。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn the_old_contents_stays_until_the_running_submission_completes() {
        check_while_gated(run_while_gated);
    }

    fn run_while_gated() -> bool {
        let mut b = Bench::new();
        let mut encoder = b.d.create_encoder();
        b.record(&mut encoder, 0);
        b.replace();
        b.record(&mut encoder, 1);
        assert_eq!(b.pending(), Some(1));
        b.gate(HookFault::ArmGate);
        let token = b.d.submit(encoder, &[]).expect("submit");
        let pending = b.pending();
        // 数を読んだ後もまだ終わっていなければ、読んだ時も走っていた。
        let sequence = token.sequence;
        let gated = b.d.lock_submit().submissions.is_unfinished(sequence);
        if gated {
            assert_eq!(pending, Some(1));
        }
        b.gate(HookFault::OpenGate);
        wait(&b.d, token);
        assert_eq!(b.pending(), Some(0));
        assert_eq!(read(&b.d, &b.dst[0]), ramp(11, LEN as usize));
        assert_eq!(read(&b.d, &b.dst[1]), [0; LEN as usize]);
        gated
    }

    /// 差し替えた後の dispatch は、どちらの向きでも、新しいカーネルの出力を書く。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_dispatch_after_the_replacement_writes_the_new_output() {
        for [old, new] in Writer::BOTH_WAYS {
            let mut b = Bench::writing(old);
            b.assert_runs(old);
            b.replace_with(new);
            b.assert_runs(new);
            b.replace_with(old);
            b.assert_runs(old);
            assert_eq!(b.pending(), Some(0));
        }
    }

    /// 差し替えをまたいで同じ記録先に積んだ dispatch は、記録した時の中身の出力を書く。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn one_encoder_writes_the_output_of_both_contents() {
        for [old, new] in Writer::BOTH_WAYS {
            let mut b = Bench::writing(old);
            let mut encoder = b.d.create_encoder();
            b.write(old, &mut encoder, 0, [3, 7]);
            b.replace_with(new);
            b.write(new, &mut encoder, 1, [5, 2]);
            assert_eq!(b.pending(), Some(1));
            wait(&b.d, b.d.submit(encoder, &[]).expect("submit"));
            b.assert_written(old, 0, [3, 7]);
            b.assert_written(new, 1, [5, 2]);
            assert_eq!(b.pending(), Some(0));
        }
    }

    /// 3 世代を重ね、先の投入だけが完了した間は、その世代の中身だけが外れている。出力は、それぞれの世代の物。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_completed_submission_releases_only_its_own_generation() {
        check_while_gated(complete_first_while_second_is_gated);
    }

    fn complete_first_while_second_is_gated() -> bool {
        let (mut b, [first, second], keys) = three_generations();
        let first = b.d.submit(first, &[]).expect("submit");
        b.gate(HookFault::ArmGate);
        let second = b.d.submit(second, &[]).expect("submit");
        wait(&b.d, first);
        let (pending, kept) = (b.pending(), b.kept(keys));
        // 数を読んだ後もまだ終わっていなければ、読んだ時も走っていた。
        let gated = b.d.lock_submit().submissions.is_unfinished(second.sequence);
        if gated {
            assert_eq!((pending, kept), (Some(1), [false, true, true]));
        }
        b.gate(HookFault::OpenGate);
        wait(&b.d, second);
        assert_eq!(b.pending(), Some(0));
        assert_eq!(b.kept(keys), [false, false, true]);
        assert_three_outputs(&mut b);
        gated
    }

    /// 後の世代の投入が先に完了しても、投入していない古い世代の中身は残り、後から古い出力を書く。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_later_generation_completing_first_keeps_the_older_one() {
        let (mut b, [first, second], keys) = three_generations();
        wait(&b.d, b.d.submit(second, &[]).expect("submit"));
        assert_eq!(b.pending(), Some(1));
        assert_eq!(b.kept(keys), [true, false, true]);
        wait(&b.d, b.d.submit(first, &[]).expect("submit"));
        assert_eq!(b.pending(), Some(0));
        assert_eq!(b.kept(keys), [false, false, true]);
        assert_three_outputs(&mut b);
    }

    /// 2 回差し替え、置き換えた 2 世代をそれぞれ 1 つの記録先が使っている台と、3 世代の鍵。
    fn three_generations() -> (Bench, [CommandEncoder; 2], [RunKey; 3]) {
        let mut b = Bench::writing(Writer::ScaleAdd);
        let [mut first, mut second] = [(); 2].map(|()| b.d.create_encoder());
        let oldest = b.key();
        b.write(Writer::ScaleAdd, &mut first, 0, [3, 7]);
        b.replace_with(Writer::Increment);
        let middle = b.key();
        b.write(Writer::Increment, &mut second, 1, [5, 2]);
        b.replace_with(Writer::ScaleAdd);
        let keys = [oldest, middle, b.key()];
        assert_eq!(b.pending(), Some(2));
        assert_eq!(b.kept(keys), [true; 3]);
        (b, [first, second], keys)
    }

    fn assert_three_outputs(b: &mut Bench) {
        b.assert_written(Writer::ScaleAdd, 0, [3, 7]);
        b.assert_written(Writer::Increment, 1, [5, 2]);
        b.assert_runs(Writer::ScaleAdd);
    }

    /// 付け替えの後に失敗した投入の中身は、後の投入が完了しても device の破棄まで残る。番号は進まない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_submission_that_fails_after_the_hand_over_keeps_the_contents() {
        for code in [
            vk::Result::ERROR_UNKNOWN,
            vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
        ] {
            let mut b = Bench::new();
            let mut encoder = b.d.create_encoder();
            b.record(&mut encoder, 0);
            b.replace();
            b.inject_result("queue_submit", code);
            assert!(b.d.submit(encoder, &[]).is_err(), "{code:?}");
            b.clear_injected();
            assert_eq!(b.d.lock_submit().submissions.next_sequence, 1);
            assert_eq!(b.pending(), Some(1));
            b.run(1);
            assert_eq!(b.pending(), Some(1), "{code:?}");
            assert!(b.d.lock_pipelines().has_unconfirmed());
        }
    }

    /// 付け替えより前に断った投入は、何も下位へ渡していないので、次の回収で中身を手放す。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_submission_refused_before_the_hand_over_lets_the_contents_go() {
        let mut b = Bench::new();
        let mut encoder = b.d.create_encoder();
        b.record(&mut encoder, 0);
        b.replace();
        let src = std::mem::replace(&mut b.src, buffer_of(&b.d, &[0; LEN as usize]));
        b.d.free(src);
        assert!(matches!(
            b.d.submit(encoder, &[]),
            Err(ContractError::InvalidArgument(_))
        ));
        assert_eq!(b.pending(), Some(0));
        assert!(!b.d.lock_pipelines().has_unconfirmed());
    }

    /// 積まれていないと言えない失敗の投入の中身は、その投入の fence の完了まで残り、完了の後に破棄する。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_held_submission_keeps_the_contents_until_its_fence_completes() {
        check_while_gated(hold_while_gated);
    }

    fn hold_while_gated() -> bool {
        let mut b = Bench::new();
        let mut encoder = b.d.create_encoder();
        b.record(&mut encoder, 0);
        b.replace();
        b.gate(HookFault::ArmGate);
        b.inject_result("queue_submit_result", vk::Result::ERROR_UNKNOWN);
        assert!(b.d.submit(encoder, &[]).is_err());
        b.clear_injected();
        let held = |b: &Bench| !b.d.lock_submit().submissions.held.is_empty();
        let pending = b.pending();
        let gated = held(&b);
        if gated {
            assert_eq!(pending, Some(1));
        }
        b.gate(HookFault::OpenGate);
        // 同じ queue の後の投入が完了すれば、待避した投入も終わっている。
        b.run(1);
        assert_eq!(b.pending(), Some(0));
        b.collect();
        assert!(!held(&b));
        assert!(!b.d.lock_pipelines().has_unconfirmed());
        gated
    }

    /// 使う側の無い中身は差し替えの中で破棄し、捨てた記録先の分は次の差し替えで破棄する。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_discarded_encoder_lets_the_contents_go() {
        let mut b = Bench::new();
        for _ in 0..3 {
            b.replace();
            assert_eq!(b.d.pending_pipeline_release_count(), Some(0));
        }
        let mut encoder = b.d.create_encoder();
        b.record(&mut encoder, 0);
        for _ in 0..3 {
            b.replace();
            assert_eq!(b.d.pending_pipeline_release_count(), Some(1));
        }
        drop(encoder);
        b.replace();
        assert_eq!(b.d.pending_pipeline_release_count(), Some(0));
    }

    /// 断った差し替えは、作成と同じ値を返し、中身も handle も変えない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_refused_replacement_changes_nothing() {
        let mut b = Bench::new();
        let (key, id) = (b.key(), b.pipeline.__backend_id());
        // `refused_inputs` は、正しくない SPIR-V を生成の門が止めることを先に確かめる。
        let inputs = || {
            refused_inputs().into_iter().chain([PipelineInput::Msl {
                source: "",
                entry_point: "main",
            }])
        };
        let layout = BindingLayout::new(vec![0, 1]);
        for (index, (input, again)) in inputs().zip(inputs()).enumerate() {
            let spirv = matches!(input, PipelineInput::SpirV { .. });
            let created = b.d.create_pipeline(input, &layout).map(|_| ());
            if spirv {
                assert_eq!(created, Err(super::super::unsupported("create_pipeline")));
            }
            assert!(created.is_err());
            assert_eq!(b.d.replace_pipeline(&mut b.pipeline, again), created);
            assert_eq!((b.key(), b.pipeline.__backend_id()), (key, id));
            assert_eq!(b.pending(), Some(0));
            // 断った後も、古い中身の出力を書く。
            b.dst[0] = buffer_of(&b.d, &ramp(9000, LEN as usize));
            b.run(0);
            assert_eq!(read(&b.d, &b.dst[0]), ramp(11, LEN as usize), "{index}");
        }
        let mut unknown = PipelineHandle::__backend_new(id + 1, b.pipeline.__backend_device_id());
        assert_eq!(
            b.d.replace_pipeline(&mut unknown, no_op_input()),
            Err(ContractError::InvalidArgument(
                "replace_pipeline: unknown pipeline".into()
            ))
        );
        let other = open();
        assert_eq!(
            other.replace_pipeline(&mut b.pipeline, no_op_input()),
            Err(ContractError::DeviceMismatch)
        );
        let spec = |slot| OperandSpec {
            slot,
            dtype: DType::U32,
            shape: &[4],
            stride: &[1],
            alignment: 4,
        };
        match b
            .d
            .replace_pipeline_checked(&mut b.pipeline, no_op_input(), &[spec(0)])
        {
            Err(ContractError::InvalidArgument(message)) => assert!(message.starts_with("C1:")),
            other => panic!("expected InvalidArgument, got {other:?}"),
        }
        assert_eq!((b.key(), b.pipeline.__backend_id()), (key, id));
        b.run(0);
        assert_eq!(read(&b.d, &b.dst[0]), ramp(11, LEN as usize));
        assert_eq!(
            b.d.replace_pipeline_checked(&mut b.pipeline, increment_input(), &[spec(0), spec(1)]),
            Ok(())
        );
        assert_ne!(b.key(), key);
        assert_eq!(b.pipeline.__backend_id(), id);
    }

    /// ロストの後は差し替えず、いまの中身を変えない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_lost_device_refuses_the_replacement() {
        let mut b = Bench::new();
        let key = b.key();
        let mut encoder = b.d.create_encoder();
        b.record(&mut encoder, 0);
        b.d.submit(encoder, &[]).expect("submit");
        b.gate(HookFault::DeviceLost(DeviceLostReason::Unknown));
        let generation = b.d.current_generation();
        assert_eq!(
            b.d.replace_pipeline(&mut b.pipeline, no_op_input()),
            Err(ContractError::DeviceLost { generation })
        );
        assert_eq!(b.key(), key);
    }
}
