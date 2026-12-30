//! GL の device の、CPU 側のメモリと読み戻し（TASK-2647 のポインタ）。
//!
//! `zeroed` は `MemoryOps::allocate` が呼ぶ。`require_gl_buffer`・`read_back`・`lookup` は、公開の操作からは呼ばない。
//! 対応付けは `read_in_turn` で読み戻す。CPU 側のメモリには `HostMemory` の口からだけ触れ、読み戻しに失敗したときは中身を渡さない。

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "buffer readback and the GL buffer requirement have no caller in product code"
    )
)]

use super::super::gl::{ReadFailure, ReadPath};
use super::*;

const OP: &str = "read_back";

/// 大きさ分の 0 を持つ CPU 側のメモリ。取れなければ `AllocationFailed`。
pub(super) fn zeroed(byte_len: u64) -> Result<Vec<u8>, ContractError> {
    let failed = || ContractError::AllocationFailed {
        requested_bytes: byte_len,
    };
    let len = usize::try_from(byte_len).map_err(|_| failed())?;
    let mut memory = Vec::new();
    memory.try_reserve_exact(len).map_err(|_| failed())?;
    memory.resize(len, 0);
    Ok(memory)
}

impl GlDevice {
    /// `handle` のバッファを index・vertex・間接引数・束縛の buffer に使えるか。
    ///
    /// - GL の buffer を持たないバッファは `Unsupported`。`op` は呼び手の操作の名前。
    /// - この device の表に無いハンドルは `InvalidArgument`。
    pub(super) fn require_gl_buffer(
        &self,
        handle: &BufferHandle,
        op: &'static str,
    ) -> Result<(), ContractError> {
        self.check_not_lost()?;
        let buffers = self.lock_buffers();
        match self.lookup(&buffers, handle)?.name {
            Some(_) => Ok(()),
            None => Err(unsupported(op)),
        }
    }

    /// `handle` の中身を CPU 側のメモリにそろえ、そろったときだけ `read` に全体を渡す。
    ///
    /// - GL の buffer を持つバッファは、使う投入の完了を待ってから（上限は `wait_submission` のとおり）、全体を読み戻す。
    ///   持たないバッファは GL を呼ばない。
    /// - `read` は表の錠を持ったまま呼ぶ。device の操作を呼ばないこと。呼ぶスレッドは、順番を持たないこと。
    /// - エラー: CPU 側のメモリを持たないバッファは `Unsupported`。表に無いハンドルは `InvalidArgument`。
    ///   投入の失敗は `wait_submission` の値。見るのは、呼んだ時点で完了を確かめていなかったこのバッファを使う投入の
    ///   全部と、最後に使った投入（完了を確かめた後でも見る）。後の投入の成功は、先の投入の成功を意味しない。
    ///   待つ間にほかのスレッドが同じバッファを投入したら `Timeout`。
    ///   読み戻しの GL のエラーは、続けられないものは `DeviceLost`、ほかは `BackendFailure`。
    ///   対応付けの null と `glUnmapBuffer` の偽は `DeviceLost`。
    pub(super) fn read_back<T>(
        &self,
        handle: &BufferHandle,
        read: impl FnOnce(&[u8]) -> T,
    ) -> Result<T, ContractError> {
        self.check_not_lost()?;
        // 投入の表の錠は、バッファの表の錠の外で取る。
        let confirmed = self.confirmed_submission();
        let (last_use, earlier) = {
            let buffers = self.lock_buffers();
            let buffer = self.lookup(&buffers, handle)?;
            // 解決先は、呼び出し側が完了を確かめるまで読ませない。GL は呼ばない。
            buffers.resolves.check_host_access(handle.__backend_id())?;
            let Some(memory) = &buffer.memory else {
                return Err(unsupported(OP));
            };
            if buffer.name.is_none() {
                return Ok(read(memory.bytes()?));
            }
            let earlier = buffer
                .uses
                .iter()
                .copied()
                .filter(|&number| number > confirmed && number != buffer.last_use);
            (buffer.last_use, earlier.collect::<Vec<u64>>())
        };

        // 順番を持つ前に、区切って待つ。`glGetBufferSubData` と対応付けは、GPU の終わりを中で待つため。
        // `uses` は番号の昇順（`LiveBuffer::note_use` が保つ）で、`last_use` は最後に待つ。古い投入から順に待つので、
        // 複数の投入が失敗していれば、一番古い失敗を返す。
        for number in earlier
            .into_iter()
            .chain((last_use > 0).then_some(last_use))
        {
            let token = SubmitToken::__backend_new(self.generation(), number, self.id);
            self.wait_submission(token, None)?;
        }
        self.read_waited(handle, last_use, read)
    }

    /// `last_use` の番号の投入の完了を確かめた後に、順番を取って読み戻す。
    ///
    /// 表の番号が `last_use` と違えば、GL を読まず `Timeout`。
    fn read_waited<T>(
        &self,
        handle: &BufferHandle,
        last_use: u64,
        read: impl FnOnce(&[u8]) -> T,
    ) -> Result<T, ContractError> {
        let gl = self.enter()?;
        self.delete_doomed(&gl)?;
        {
            let buffers = self.lock_buffers();
            self.lookup(&buffers, handle)?;
        }
        self.read_in_turn(&gl, OP, handle.__backend_id(), last_use, read)
    }

    /// 順番を取っている側が、`id` のバッファの GL の中身の全体を CPU 側のメモリに読み、そろったときだけ `read` に渡す。
    ///
    /// 表の番号が `last_use` と違えば GL を読まず `Timeout`、ビューを貸していれば `InvalidArgument`。`op` は失敗に載せる名前。
    pub(super) fn read_in_turn<T>(
        &self,
        gl: &Current<'_>,
        op: &'static str,
        id: u64,
        last_use: u64,
        read: impl FnOnce(&[u8]) -> T,
    ) -> Result<T, ContractError> {
        self.keep_earlier_errors(op, gl)?;

        let mut buffers = self.lock_buffers();
        let Some(buffer) = buffers.live.get_mut(&id) else {
            return Err(ContractError::InvalidArgument(
                "the buffer is not held by this device".to_owned(),
            ));
        };
        // 投入は順番を取って番号を付けるので、ここから先は増えない。
        if buffer.last_use != last_use {
            return Err(ContractError::Timeout);
        }
        let (Some(name), Some(memory)) = (&buffer.name, &mut buffer.memory) else {
            return Err(unsupported(op));
        };
        let memory = memory.bytes_mut()?;
        let path = match self.context {
            ContextVersion::Desktop(..) => ReadPath::GetSubData,
            ContextVersion::Es(_) => ReadPath::Map,
        };
        gl.bind_buffer(Target::CopyRead, Some(name));
        let result = gl.read_buffer(0, memory, path);
        gl.bind_buffer(Target::CopyRead, None);
        self.settle_transfer(op, result, &read_errors(gl))?;
        Ok(read(memory))
    }

    /// バッファの読み書きの結果と、その後に読んだ GL のエラーから、返す値を決める。
    pub(super) fn settle_transfer(
        &self,
        op: &'static str,
        result: Result<(), ReadFailure>,
        errors: &[u32],
    ) -> Result<(), ContractError> {
        match result {
            Ok(()) if errors.is_empty() => Ok(()),
            Err(ReadFailure::MissingFunction) if errors.is_empty() => Err(unsupported(op)),
            // 対応付けの失敗と、壊れた中身は、バッファの中身を当てにできない。
            Err(ReadFailure::NullMap | ReadFailure::Corrupted) => {
                if errors.contains(&GL_OUT_OF_MEMORY) {
                    self.part.context.set_out_of_memory();
                }
                Err(self.lose())
            }
            Ok(()) | Err(ReadFailure::MissingFunction) => Err(self.allocation_failure(op, errors)),
        }
    }

    /// この device が発行し、解放していないバッファ。
    pub(super) fn lookup<'a>(
        &self,
        buffers: &'a Buffers,
        handle: &BufferHandle,
    ) -> Result<&'a LiveBuffer, ContractError> {
        let found = buffers.live.get(&handle.__backend_id()).filter(|buffer| {
            handle.__backend_device_id() == self.id
                && handle.__backend_generation() == buffer.generation
        });
        found.ok_or_else(|| {
            ContractError::InvalidArgument("the buffer is not held by this device".to_owned())
        })
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::time::Duration;

    use fandhe_silicon_core::instance_flags::InstanceFlags;

    use super::super::super::checks::{Row, assert_calls};
    use super::super::super::context::MarkSource;
    use super::super::super::debug::DebugChoice;
    use super::super::super::encoder::Command;
    use super::super::super::simulation::{
        Call, EglCall, GlCall, Logged, SimulatedMarks, Simulation, When,
    };
    use super::super::super::values::{GlValues, SAMPLE};
    use super::super::super::version::ContextProfile::Core;
    use super::*;

    pub(in super::super) const ES30: ContextVersion = ContextVersion::Es((3, 0));
    pub(in super::super) const GL33: ContextVersion = ContextVersion::Desktop((3, 3), Core);

    const GET_ERROR: Call = Call::Gl(GlCall::GetError);
    const GET_SUB_DATA: Call = Call::Gl(GlCall::GetBufferSubData);
    pub(in super::super) const MAP: Call = Call::Gl(GlCall::MapBufferRange);
    pub(in super::super) const UNMAP: Call = Call::Gl(GlCall::UnmapBuffer);
    pub(in super::super) const GET_SYNC: Call = Call::Gl(GlCall::GetSynciv);
    const WAIT: Call = Call::Gl(GlCall::ClientWaitSync);
    pub(in super::super) const MARK: Row<'_> = Row::passes(Call::Egl(EglCall::MakeCurrent), "");
    pub(in super::super) const READ_ERROR: Row<'_> = Row::passes(GET_ERROR, "");
    pub(in super::super) const BIND_61: Row<'_> =
        Row::passes(Call::Gl(GlCall::BindBuffer), "0x8F36 61");
    pub(in super::super) const UNBIND: Row<'_> =
        Row::passes(Call::Gl(GlCall::BindBuffer), "0x8F36 0");

    /// `glGetSynciv`・`glClientWaitSync` が返す値。
    pub(in super::super) const SIGNALED: u64 = 0x9119;
    pub(in super::super) const PENDING: u64 = 0x9118;
    const SATISFIED: u64 = 0x911C;
    const EXPIRED: u64 = 0x911B;
    const CONTEXT_LOST: u64 = 0x0507;

    const READ: BufferUsage = BufferUsage::MAP_READ;
    const WRITE: BufferUsage = BufferUsage::MAP_WRITE;

    pub(in super::super) struct Fixture {
        source: Arc<SimulatedMarks>,
        part: Arc<GlPart>,
        context: ContextVersion,
    }

    impl Fixture {
        /// `glBufferStorage` を使えない context に device を開く。`errors` は開いた後に読む値で、バッファの名前は 61 から。
        pub(in super::super) fn open(
            context: ContextVersion,
            simulation: Simulation,
            errors: &[u64],
        ) -> (Self, GlDevice) {
            Self::open_valued(SAMPLE.gl, context, simulation, errors)
        }

        pub(in super::super) fn open_valued(
            values: GlValues,
            context: ContextVersion,
            simulation: Simulation,
            errors: &[u64],
        ) -> (Self, GlDevice) {
            let simulation = simulation
                .answering(Call::Gl(GlCall::GenVertexArrays), &[11])
                .answering(Call::Gl(GlCall::GenFramebuffers), &[33, 44])
                .answering(GET_ERROR, &[&[0], errors].concat());
            let source = Arc::new(SimulatedMarks { simulation, values });
            let marks = SharedContext::new(Arc::clone(&source) as Arc<dyn MarkSource>);
            let part = Arc::new(GlPart {
                context: marks.with_limit(Duration::from_millis(20)),
            });
            let fixture = Self {
                source,
                part,
                context,
            };
            let request = DeviceRequest {
                backend: BACKEND,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::ProductIndependent,
            };
            let labels = Labels::new(DebugChoice::Skip, InstanceFlags::empty());
            let part = Arc::clone(&fixture.part);
            let device =
                GlDevice::open(part, String::new(), None, labels, fixture.context, request)
                    .unwrap();
            (fixture, device)
        }

        /// 別の操作が順番を持っている状態を作る。
        pub(in super::super) fn hold_turn(&self) -> Entered<'_> {
            self.part.context.enter().unwrap()
        }

        pub(in super::super) fn during<T>(
            &self,
            operation: impl FnOnce() -> T,
        ) -> (T, Vec<Logged>) {
            self.source.simulation.during(operation)
        }

        #[track_caller]
        pub(in super::super) fn assert_all_used(&self) {
            assert_eq!(self.source.simulation.unused_answers(), []);
            assert_eq!(self.source.simulation.unused_failures(), []);
        }
    }

    /// device が開くときに作るバッファの名前 22 だけを答える模擬。
    pub(in super::super) fn no_buffer() -> Simulation {
        Simulation::new().answering(Call::Gl(GlCall::GenBuffers), &[22])
    }

    /// 確保する 1 つ目のバッファの名前 61 も答える模擬。
    pub(in super::super) fn one_buffer() -> Simulation {
        no_buffer().answering(Call::Gl(GlCall::GenBuffers), &[61])
    }

    pub(in super::super) fn lost(device: &GlDevice) -> ContractError {
        ContractError::DeviceLost {
            generation: device.generation(),
        }
    }

    /// 読み戻しを呼び、渡ったバイト列を返す。渡らなければ `None` のまま。
    fn bytes_of(
        device: &GlDevice,
        handle: &BufferHandle,
    ) -> (Result<(), ContractError>, Option<Vec<u8>>) {
        let mut seen = None;
        let result = device.read_back(handle, |bytes| seen = Some(bytes.to_vec()));
        (result, seen)
    }

    /// `handle` を使う命令を 1 つ投入する。
    pub(in super::super) fn submit_using(device: &GlDevice, handle: &BufferHandle) -> SubmitToken {
        let encoder = device.create_encoder();
        let command = Command::BindBuffer(handle.__backend_id());
        device
            .encoders
            .record(encoder.__backend_id(), command)
            .unwrap();
        device.submit_recorded(vec![encoder], &[], &[]).unwrap()
    }

    // GL-176・GL-179・GL-180
    #[test]
    fn the_extensions_and_the_usage_decide_where_the_contents_live() {
        const OFFERED: GlValues = GlValues {
            extensions: &["GL_ARB_buffer_storage"],
            ..SAMPLE.gl
        };
        // (拡張があるか, 用途, GL の buffer を作るか, CPU 側のメモリを持つか)
        for (storage, usage, gl_buffer, memory) in [
            (false, BufferUsage::STORAGE, true, false),
            (false, READ, true, true),
            (false, WRITE, false, true),
            (false, READ | WRITE, false, true),
            (true, READ, true, false),
            (true, WRITE, true, false),
            (true, READ | WRITE, true, false),
        ] {
            let values = if storage { OFFERED } else { SAMPLE.gl };
            let (simulation, errors): (_, &[u64]) = if gl_buffer {
                (one_buffer(), &[0, 0, 0])
            } else {
                (no_buffer(), &[])
            };
            let (fixture, device) = Fixture::open_valued(values, ES30, simulation, errors);
            let (handle, calls) = fixture.during(|| device.allocate(5, usage).unwrap());
            let generated = calls
                .iter()
                .any(|call| call.call == Call::Gl(GlCall::GenBuffers));
            assert_eq!(generated, gl_buffer, "{storage} {usage:?}");
            let buffers = device.lock_buffers();
            let live = &buffers.live[&handle.__backend_id()];
            assert_eq!(live.name.is_some(), gl_buffer, "{storage} {usage:?}");
            let expected = memory.then(|| vec![0; 5]);
            let held = live.memory.as_ref().map(|memory| {
                let bytes = memory.bytes();
                bytes.unwrap().to_vec()
            });
            assert_eq!(held, expected, "{storage} {usage:?}");
            drop(buffers);
            assert_eq!(device.memory_report().held().in_use_bytes(), 5);
            fixture.assert_all_used();
        }
    }

    // GL-179・GL-181
    #[test]
    fn a_buffer_without_a_gl_name_reaches_no_gl_function_but_the_mark() {
        let simulation = no_buffer()
            .answering(Call::Gl(GlCall::FenceSync), &[81])
            .answering(GET_SYNC, &[PENDING, PENDING]);
        let (fixture, device) = Fixture::open(ES30, simulation, &[0]);
        let first = device.allocate(4, WRITE).unwrap();
        let ((), calls) = fixture.during(|| {
            let (result, seen) = bytes_of(&device, &first);
            assert_eq!(result, Ok(()));
            assert_eq!(seen, Some(vec![0; 4]));
        });
        assert_calls(&calls, &[]);
        let (_, calls) = fixture.during(|| submit_using(&device, &first));
        // 持たない名前は束縛せず、0 を束縛するだけ。
        let bound =
            |call: &Logged| call.call == Call::Gl(GlCall::BindBuffer) && call.args != "0x8F36 0";
        assert!(!calls.iter().any(bound), "{calls:?}");
        let ((), calls) = fixture.during(|| device.free(first));
        let deleted = |call: &Logged| call.call == Call::Gl(GlCall::DeleteBuffers);
        assert!(!calls.iter().any(deleted));
        let second = device.allocate(4, WRITE).unwrap();
        let ((), calls) = fixture.during(|| drop(device));
        assert_eq!(
            calls.iter().filter(|call| deleted(call)).count(),
            1,
            "{second:?}"
        );
    }

    // GL-179
    #[test]
    fn freeing_a_buffer_without_a_gl_name_returns_its_block() {
        let (fixture, device) = Fixture::open(ES30, no_buffer(), &[]);
        let buffer = device.allocate(4, WRITE).unwrap();
        assert_eq!(device.memory_report().held().in_use_bytes(), 4);
        let ((), calls) = fixture.during(|| device.free(buffer));
        let deleted = |call: &Logged| call.call == Call::Gl(GlCall::DeleteBuffers);
        assert!(!calls.iter().any(deleted), "{calls:?}");
        assert_eq!(device.memory_report().held().in_use_bytes(), 0);
        assert_eq!(device.pending_release_count(), Some(0));
        fixture.assert_all_used();
    }

    // GL-180・GL-187
    #[test]
    fn each_context_reads_the_whole_buffer_its_own_way() {
        for (context, read, answers) in [
            (
                GL33,
                vec![Row::passes(GET_SUB_DATA, "0 4")],
                &[(GET_SUB_DATA, 5)][..],
            ),
            (
                ES30,
                vec![Row::passes(MAP, "0 4"), Row::passes(UNMAP, "")],
                &[(MAP, 5), (UNMAP, 1)],
            ),
        ] {
            let simulation = answers
                .iter()
                .fold(one_buffer(), |simulation, (call, value)| {
                    simulation.answering(*call, &[*value])
                });
            let (fixture, device) = Fixture::open(context, simulation, &[0, 0, 0, 0, 0]);
            let handle = device.allocate(4, READ).unwrap();
            let ((), calls) = fixture.during(|| {
                let (result, seen) = bytes_of(&device, &handle);
                assert_eq!(result, Ok(()));
                assert_eq!(seen, Some(vec![5; 4]));
            });
            let mut expected = vec![MARK, READ_ERROR, BIND_61];
            expected.extend(read);
            expected.extend([UNBIND, READ_ERROR]);
            assert_calls(&calls, &expected);
            fixture.assert_all_used();
        }
    }

    // GL-180・GL-354
    #[test]
    fn a_lost_context_hands_out_neither_old_nor_unfilled_bytes() {
        let simulation =
            one_buffer()
                .answering(GET_SUB_DATA, &[5])
                .failing(GET_SUB_DATA, When::Nth(2), 0x0507);
        let errors = [0, 0, 0, 0, 0, 0, CONTEXT_LOST, 0];
        let (fixture, device) = Fixture::open(GL33, simulation, &errors);
        let handle = device.allocate(4, READ).unwrap();
        assert_eq!(bytes_of(&device, &handle).1, Some(vec![5; 4]));
        let (result, seen) = bytes_of(&device, &handle);
        assert_eq!((result, seen), (Err(lost(&device)), None));
        let ((), calls) = fixture.during(|| {
            let (result, seen) = bytes_of(&device, &handle);
            assert_eq!((result, seen), (Err(lost(&device)), None));
        });
        assert_calls(&calls, &[]);
        fixture.assert_all_used();
    }

    // GL-180・GL-329
    #[test]
    fn a_failed_read_hands_out_nothing_and_the_next_one_reads_again() {
        let simulation = one_buffer().answering(GET_SUB_DATA, &[5, 6]);
        let errors = [0, 0, 0, 0, 0x0502, 0, 0, 0];
        let (fixture, device) = Fixture::open(GL33, simulation, &errors);
        let handle = device.allocate(4, READ).unwrap();
        let (result, seen) = bytes_of(&device, &handle);
        let expected = ContractError::BackendFailure {
            op: "read_back",
            backend: BACKEND,
            detail: "GL_INVALID_OPERATION".to_owned(),
        };
        assert_eq!((result, seen), (Err(expected), None));
        assert_eq!(bytes_of(&device, &handle).1, Some(vec![6; 4]));
        fixture.assert_all_used();
    }

    // GL-180
    #[test]
    fn without_the_read_function_the_errors_decide_the_result() {
        const NO_FUNCTION: GlValues = GlValues {
            version: Some("OpenGL ES 3.2"),
            ..SAMPLE.gl
        };
        let named = ContractError::BackendFailure {
            op: "read_back",
            backend: BACKEND,
            detail: "GL_INVALID_OPERATION".to_owned(),
        };
        // (読みの後に読むエラー, 失敗。無ければ `DeviceLost`)
        for (errors, expected) in [
            (&[0][..], Some(unsupported("read_back"))),
            (&[0x0502, 0], Some(named)),
            (&[CONTEXT_LOST, 0], None),
        ] {
            let errors = [&[0, 0, 0, 0], errors].concat();
            let (fixture, device) = Fixture::open_valued(NO_FUNCTION, GL33, one_buffer(), &errors);
            let handle = device.allocate(4, READ).unwrap();
            let (result, calls) = fixture.during(|| bytes_of(&device, &handle));
            let expected = expected.unwrap_or_else(|| lost(&device));
            assert_eq!(result, (Err(expected), None));
            assert!(!calls.iter().any(|logged| logged.call == GET_SUB_DATA));
            fixture.assert_all_used();
        }
    }

    // GL-183・GL-354
    #[test]
    fn a_null_map_or_a_corrupted_unmap_loses_the_device() {
        for answers in [&[(MAP, 0)][..], &[(MAP, 5), (UNMAP, 0)]] {
            let simulation = answers
                .iter()
                .fold(one_buffer(), |simulation, (call, value)| {
                    simulation.answering(*call, &[*value])
                });
            let (fixture, device) = Fixture::open(ES30, simulation, &[0, 0, 0, 0, 0]);
            let handle = device.allocate(4, READ).unwrap();
            let (result, seen) = bytes_of(&device, &handle);
            assert_eq!((result, seen), (Err(lost(&device)), None), "{answers:?}");
            fixture.assert_all_used();
        }
    }

    // GL-180・GL-305
    #[test]
    fn a_read_waits_for_the_submission_that_uses_the_buffer() {
        let simulation = one_buffer()
            .answering(Call::Gl(GlCall::FenceSync), &[81])
            .answering(WAIT, &[EXPIRED; 1])
            .answering(GET_SUB_DATA, &[5]);
        // 確保 3 回・投入 1 回・完了の確かめ 1 回・読み戻しの前後。
        let simulation = simulation
            .answering(WAIT, &[SATISFIED])
            .answering(GET_SYNC, &[SIGNALED]);
        let errors = [0, 0, 0, 0, 0, 0, 0];
        let (fixture, device) = Fixture::open(GL33, simulation, &errors);
        let handle = device.allocate(4, READ).unwrap();
        submit_using(&device, &handle);
        let (result, calls) = fixture.during(|| bytes_of(&device, &handle));
        assert_eq!(result, (Ok(()), Some(vec![5; 4])));
        // 読み戻しは、待ちが終わった後。
        let at = |call: Call| {
            calls
                .iter()
                .rposition(|logged| logged.call == call)
                .unwrap()
        };
        assert!(at(WAIT) < at(GET_SUB_DATA), "{calls:?}");
        assert!(at(GET_SYNC) < at(GET_SUB_DATA), "{calls:?}");
        fixture.assert_all_used();
    }

    // GL-305
    #[test]
    fn a_read_of_an_unfinished_submission_times_out_without_reading() {
        let answers = [EXPIRED; 300];
        let simulation = one_buffer()
            .answering(Call::Gl(GlCall::FenceSync), &[81])
            .answering(WAIT, &answers);
        // 確保の前後・投入・時間切れの後の 1 回ずつ。
        let (fixture, device) = Fixture::open(GL33, simulation, &[0, 0, 0, 0, 0]);
        let handle = device.allocate(4, READ).unwrap();
        submit_using(&device, &handle);
        let (result, calls) = fixture.during(|| bytes_of(&device, &handle));
        assert_eq!(result, (Err(ContractError::Timeout), None));
        assert!(!calls.iter().any(|logged| logged.call == GET_SUB_DATA));
    }

    // GL-305
    #[test]
    fn a_submission_made_after_the_wait_stops_the_read() {
        let simulation = one_buffer()
            .answering(Call::Gl(GlCall::FenceSync), &[81])
            .answering(GET_SYNC, &[PENDING]);
        let (fixture, device) = Fixture::open(GL33, simulation, &[0, 0, 0, 0, 0]);
        let handle = device.allocate(4, READ).unwrap();
        // 待った番号は 0（使う投入が無かった）。その後に投入が入る。
        submit_using(&device, &handle);
        let mut seen = false;
        let (result, calls) = fixture.during(|| device.read_waited(&handle, 0, |_| seen = true));
        assert_eq!((result, seen), (Err(ContractError::Timeout), false));
        let read = |logged: &Logged| {
            logged.call == GET_SUB_DATA || logged.call == Call::Gl(GlCall::BindBuffer)
        };
        assert!(!calls.iter().any(read), "{calls:?}");
        fixture.assert_all_used();
    }

    // GL-329
    #[test]
    fn a_buffer_written_by_a_failed_submission_is_not_read() {
        let simulation = one_buffer()
            .answering(Call::Gl(GlCall::FenceSync), &[81])
            .answering(WAIT, &[SATISFIED])
            .answering(GET_SYNC, &[SIGNALED]);
        let errors = [0, 0, 0, 0x0502, 0, 0];
        let (fixture, device) = Fixture::open(GL33, simulation, &errors);
        let handle = device.allocate(4, READ).unwrap();
        submit_using(&device, &handle);
        let (result, seen) = bytes_of(&device, &handle);
        assert!(matches!(
            result,
            Err(ContractError::BackendFailure { op: "submit", .. })
        ));
        assert_eq!(seen, None);
        fixture.assert_all_used();
    }

    // GL-329
    #[test]
    fn a_failure_of_an_earlier_unfinished_submission_stops_the_read() {
        let simulation = one_buffer()
            .answering(Call::Gl(GlCall::FenceSync), &[81, 82])
            .answering(WAIT, &[SATISFIED, SATISFIED])
            // 2 つ目の投入の中の確かめでは、1 つ目はまだ終わっていない。
            .answering(GET_SYNC, &[PENDING, SIGNALED, SIGNALED]);
        // 確保 3 回の後の、1 つ目の投入の後に読むエラーで、1 つ目だけを失敗にする。
        let errors = [0, 0, 0, 0x0502, 0, 0, 0, 0, 0];
        let (_fixture, device) = Fixture::open(GL33, simulation, &errors);
        let handle = device.allocate(4, READ).unwrap();
        submit_using(&device, &handle);
        submit_using(&device, &handle);
        assert_eq!(device.confirmed_submission(), 0);
        let (result, seen) = bytes_of(&device, &handle);
        assert!(matches!(
            result,
            Err(ContractError::BackendFailure { op: "submit", .. })
        ));
        assert_eq!(seen, None);
    }

    // GL-329
    #[test]
    fn a_failed_submission_confirmed_before_the_read_is_not_seen_if_a_later_one_uses_the_buffer() {
        let simulation = one_buffer()
            .answering(Call::Gl(GlCall::FenceSync), &[81, 82])
            .answering(GET_SYNC, &[PENDING, SIGNALED, SIGNALED])
            .answering(GET_SUB_DATA, &[5]);
        let errors = [0, 0, 0, 0x0502, 0, 0, 0, 0, 0, 0];
        let (_fixture, device) = Fixture::open(GL33, simulation, &errors);
        let handle = device.allocate(4, READ).unwrap();
        let first = submit_using(&device, &handle);
        let second = submit_using(&device, &handle);
        device.poll(second);
        device.poll(second);
        assert_eq!(
            device.submission_state(first),
            CompletionStateEx::RuntimeError
        );
        assert_eq!(device.submission_state(second), CompletionStateEx::Complete);
        assert_eq!(bytes_of(&device, &handle), (Ok(()), Some(vec![5; 4])));
    }

    // GL-336
    #[test]
    fn only_a_buffer_with_a_gl_name_is_a_binding_or_draw_buffer() {
        let (fixture, device) = Fixture::open(ES30, one_buffer(), &[0, 0, 0, 0]);
        let without = device.allocate(4, WRITE).unwrap();
        let with = device.allocate(4, BufferUsage::VERTEX).unwrap();
        let ((), calls) = fixture.during(|| {
            assert_eq!(
                device.require_gl_buffer(&without, "set_vertex_buffer"),
                Err(unsupported("set_vertex_buffer"))
            );
            assert_eq!(device.require_gl_buffer(&with, "set_vertex_buffer"), Ok(()));
        });
        assert_calls(&calls, &[]);
    }

    #[test]
    fn a_handle_without_cpu_memory_or_not_held_reads_nothing() {
        let (fixture, device) = Fixture::open(ES30, one_buffer(), &[0, 0, 0, 0]);
        let plain = device.allocate(4, BufferUsage::STORAGE).unwrap();
        let released = device.allocate(4, WRITE).unwrap();
        let gone = BufferHandle::__backend_new(
            device.generation(),
            released.__backend_id(),
            device.id,
            4,
            WRITE,
        );
        device.free(released);
        let foreign = BufferHandle::__backend_new(
            device.generation(),
            plain.__backend_id(),
            device.id + 1,
            4,
            WRITE,
        );
        let ((), calls) = fixture.during(|| {
            assert_eq!(bytes_of(&device, &plain).0, Err(unsupported("read_back")));
            for handle in [&gone, &foreign] {
                let (result, seen) = bytes_of(&device, handle);
                assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
                assert_eq!(seen, None);
            }
        });
        assert_calls(&calls, &[]);
    }

    #[test]
    fn a_length_the_host_cannot_hold_is_an_allocation_failure() {
        let expected = ContractError::AllocationFailed {
            requested_bytes: u64::MAX,
        };
        assert_eq!(zeroed(u64::MAX).err(), Some(expected));
        assert_eq!(zeroed(3), Ok(vec![0; 3]));
    }
}
