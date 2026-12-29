//! GL の device の、バッファの 0 クリアの記録と実行（TASK-2680 のポインタ）。
//!
//! 記録の関数は公開の `MemoryOps` が呼び、GL を呼ばない。実行の関数は投入が、context の順番を持ったまま記録の順に呼ぶ。
//! このモジュールが CPU 側のメモリを読み書きするのは実行の関数だけで、その順は GL の命令と投入の順に一致する。
//! 記録の関数と実行の関数は、それぞれ範囲を表の長さと照らす。

#![forbid(unsafe_code)]
#![cfg_attr(not(test), expect(dead_code, reason = "called only from tests"))]

use std::ops::Range;

use fandhe_silicon_core::memory::validate_buffer_range;

use super::super::buffer::target_of;
use super::super::encoder::Command;
use super::*;

/// `clear_buffer` の offset と長さの単位。
const TRANSFER_ALIGN: u64 = 4;

/// 記録の時点の、ハンドル 1 本の事実。表の中身は写しで持ち、錠は残さない。
#[derive(Clone, Copy)]
struct Operand {
    /// ハンドルの払い出し元がこの device か。
    same_device: bool,
    /// ハンドルの世代が今の世代と同じか。
    generation_current: bool,
    /// 表に項目があれば、その事実。
    entry: Option<Entry>,
}

/// 表の項目の事実。
#[derive(Clone, Copy)]
struct Entry {
    id: u64,
    /// 発行した世代がハンドルの世代と同じか。
    issued_matches: bool,
    /// ハンドルの大きさが表の長さと同じか。
    size_matches: bool,
    usage: BufferUsage,
    byte_len: u64,
}

/// device・世代・表・大きさを、この順に照らして表の事実を返す。
fn check_operand(operand: Operand) -> Result<Entry, ContractError> {
    if !operand.same_device {
        return Err(ContractError::DeviceMismatch);
    }
    let invalid = |text: &str| Err(ContractError::InvalidArgument(text.to_owned()));
    if !operand.generation_current {
        return invalid("buffer handle generation does not match the device");
    }
    let Some(entry) = operand.entry.filter(|entry| entry.issued_matches) else {
        return invalid("unknown buffer handle");
    };
    if !entry.size_matches {
        return invalid("buffer handle size does not match the buffer length");
    }
    Ok(entry)
}

/// `offsets` と `size` がどれも `TRANSFER_ALIGN` の倍数かを照らす。
fn check_alignment(op: &str, offsets: &[u64], size: u64) -> Result<(), ContractError> {
    let mut values = offsets.iter().chain(std::iter::once(&size));
    if values.any(|value| value % TRANSFER_ALIGN != 0) {
        return Err(ContractError::InvalidArgument(format!(
            "{op}: offset and size must be multiples of {TRANSFER_ALIGN}"
        )));
    }
    Ok(())
}

/// `byte_len` のバッファの `offset` から `size` バイトの範囲。収まらなければ `None`。
fn range_within(offset: u64, size: u64, byte_len: u64) -> Option<Range<usize>> {
    let end = offset.checked_add(size).filter(|end| *end <= byte_len)?;
    Some(usize::try_from(offset).ok()?..usize::try_from(end).ok()?)
}

/// 範囲の先頭と長さを、GL に渡す型にする。`i32` に収まらなければ `None`。
fn gl_span(range: &Range<usize>) -> Option<(i32, i32)> {
    let offset = i32::try_from(range.start).ok()?;
    let size = i32::try_from(range.len()).ok()?;
    offset.checked_add(size)?;
    Some((offset, size))
}

impl GlDevice {
    fn operand(&self, buffers: &Buffers, handle: &BufferHandle) -> Operand {
        let generation = handle.__backend_generation();
        let id = handle.__backend_id();
        let entry = buffers.live.get(&id).map(|buffer| Entry {
            id,
            issued_matches: buffer.generation == generation,
            size_matches: handle.size() == buffer.byte_len,
            usage: buffer.usage,
            byte_len: buffer.byte_len,
        });
        Operand {
            same_device: handle.__backend_device_id() == self.id,
            generation_current: generation == self.generation(),
            entry,
        }
    }

    /// `encoder` の記録に、`buffer` の範囲を 0 で埋める命令を足す。長さ 0 は、全部の照らしを通した後に何も足さない。
    ///
    /// 照らす順は、ロスト（`DeviceLost`）、記録先、device（`DeviceMismatch`）、世代と表と大きさ、用途（`UPLOAD`）、範囲、整列
    /// （後ろはどれも `InvalidArgument`）。
    pub(super) fn record_clear(
        &self,
        encoder: &mut CommandEncoder,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
    ) -> Result<(), ContractError> {
        self.check_not_lost()?;
        self.encoders.check_open(encoder.__backend_id())?;
        let operand = self.operand(&self.lock_buffers(), buffer);
        let entry = check_operand(operand)?;
        if !entry.usage.contains(BufferUsage::UPLOAD) {
            return Err(ContractError::InvalidArgument(
                "clear_buffer: buffer usage lacks UPLOAD".to_owned(),
            ));
        }
        validate_buffer_range(offset, size, entry.byte_len)?;
        check_alignment("clear_buffer", &[offset], size)?;
        if size == 0 {
            return Ok(());
        }
        let command = Command::ClearBuffer {
            buffer: entry.id,
            offset,
            size,
        };
        self.encoders.record(encoder.__backend_id(), command)?;
        encoder.__backend_record();
        Ok(())
    }

    /// `ClearBuffer` の実行。GL の buffer には 0 で埋めたバッファから写し、持たないバッファは CPU 側のメモリを 0 にする。
    ///
    /// `Err` は、範囲が表の長さに収まらず、何も書かなかったときの操作の名前。
    pub(super) fn run_clear(
        &self,
        gl: &Current<'_>,
        id: u64,
        offset: u64,
        size: u64,
    ) -> Result<(), &'static str> {
        const OP: &str = "clear_buffer";
        // 表の錠は、表の名前とメモリを借りて写し終えるまで持つ。その間、ほかのスレッドの `free` などは錠を待つ。
        // 順番を持つ側が表の錠を取る向きで、表の錠を持ったまま順番を待つ経路は無いので、行き止まりにならない。
        let mut buffers = self.lock_buffers();
        let buffer = buffers.held_mut(id);
        let range = range_within(offset, size, buffer.byte_len).ok_or(OP)?;
        let Some(name) = &buffer.name else {
            let memory = buffer.memory.as_mut();
            memory
                .and_then(|memory| memory.get_mut(range))
                .ok_or(OP)?
                .fill(0);
            return Ok(());
        };
        let (offset, size) = gl_span(&range).ok_or(OP)?;
        let target = target_of(buffer.usage);
        let zero_buffer = self.objects.zero_buffer.as_ref();
        let zero_buffer = zero_buffer.expect("an open device has its objects");
        // `ELEMENT_ARRAY_BUFFER` の束縛は束縛中の vertex array object に入る。`restore_state` が device の物を束縛している前提。
        gl.bind_buffer(target, Some(name));
        self.copy_zeros(gl, zero_buffer, target, offset, size);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use fandhe_silicon_core::instance_flags::InstanceFlags;

    use super::super::super::checks::{Row, assert_calls};
    use super::super::super::context::MarkSource;
    use super::super::super::debug::DebugChoice;
    use super::super::super::simulation::{
        Call, EglCall, GlCall, Logged, SimulatedMarks, Simulation,
    };
    use super::super::super::values::{GlValues, SAMPLE};
    use super::*;

    const GET_ERROR: Call = Call::Gl(GlCall::GetError);
    const MARK: Row<'_> = Row::passes(Call::Egl(EglCall::MakeCurrent), "");
    const RESTORE: Row<'_> = Row::passes(Call::Gl(GlCall::BindVertexArray), "11");
    const SYNC: Row<'_> = Row::passes(Call::Gl(GlCall::FenceSync), "");
    const FLUSH: Row<'_> = Row::passes(Call::Gl(GlCall::Flush), "");
    const READ_ERROR: Row<'_> = Row::passes(GET_ERROR, "");
    const BIND_ZEROS: Row<'_> = Row::passes(Call::Gl(GlCall::BindBuffer), "0x8F36 22");

    const UPLOAD: BufferUsage = BufferUsage::UPLOAD;
    const WRITE: BufferUsage = BufferUsage::MAP_WRITE;

    struct Fixture {
        source: Arc<SimulatedMarks>,
        part: Arc<GlPart>,
    }

    impl Fixture {
        /// `glBufferStorage` を使えない GLES 3.0 の device を開く。バッファの名前は 61 から。
        fn open(simulation: Simulation) -> (Self, GlDevice) {
            let simulation = simulation
                .answering(Call::Gl(GlCall::GenVertexArrays), &[11])
                .answering(Call::Gl(GlCall::GenBuffers), &[22, 61, 62])
                .answering(Call::Gl(GlCall::GenFramebuffers), &[33, 44])
                .answering(Call::Gl(GlCall::FenceSync), &[81, 82, 83, 84])
                .answering(GET_ERROR, &[0; 32])
                // 待ちは `GL_CONDITION_SATISFIED`、状態は `GL_SIGNALED`。
                .answering(Call::Gl(GlCall::ClientWaitSync), &[0x911C; 8])
                .answering(Call::Gl(GlCall::GetSynciv), &[0x9119; 16]);
            let values: GlValues = SAMPLE.gl;
            let source = Arc::new(SimulatedMarks { simulation, values });
            let marks = SharedContext::new(Arc::clone(&source) as Arc<dyn MarkSource>);
            let part = Arc::new(GlPart {
                context: marks.with_limit(Duration::from_millis(20)),
            });
            let fixture = Self { source, part };
            let request = DeviceRequest {
                backend: BACKEND,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::ProductIndependent,
            };
            let labels = Labels::new(DebugChoice::Skip, InstanceFlags::empty());
            let part = Arc::clone(&fixture.part);
            let context = ContextVersion::Es((3, 0));
            let device =
                GlDevice::open(part, String::new(), None, labels, context, request).unwrap();
            (fixture, device)
        }

        fn during<T>(&self, operation: impl FnOnce() -> T) -> (T, Vec<Logged>) {
            self.source.simulation.during(operation)
        }
    }

    /// 1 つの記録先に `record` で積んで投入する。
    fn submit(
        device: &GlDevice,
        record: impl FnOnce(&mut CommandEncoder),
    ) -> Result<SubmitToken, ContractError> {
        let mut encoder = device.create_encoder();
        record(&mut encoder);
        device.submit_recorded(vec![encoder], &[], &[])
    }

    fn memory_of(device: &GlDevice, handle: &BufferHandle) -> Vec<u8> {
        let buffers = device.lock_buffers();
        let memory = buffers.held(handle.__backend_id()).memory.clone();
        memory.expect("the buffer has a CPU side")
    }

    fn fill_memory(device: &GlDevice, handle: &BufferHandle, byte: u8) {
        let mut buffers = device.lock_buffers();
        let buffer = buffers.held_mut(handle.__backend_id());
        buffer
            .memory
            .as_mut()
            .expect("the buffer has a CPU side")
            .fill(byte);
    }

    fn invalid(text: &str) -> Result<(), ContractError> {
        Err(ContractError::InvalidArgument(text.to_owned()))
    }

    // GL-268
    #[test]
    fn a_clear_of_a_gl_buffer_copies_the_zero_buffer_in_chunks_to_its_target() {
        const CHUNK: u64 = ZERO_BUFFER_SIZE as u64;
        // map の read のバッファは CPU 側のメモリも持つが、GL の buffer があるので GL へ書く。
        for (usage, target) in [
            (UPLOAD, "0x8892"),
            (UPLOAD | BufferUsage::INDEX, "0x8893"),
            (UPLOAD | BufferUsage::MAP_READ, "0x8892"),
        ] {
            let (fixture, device) = Fixture::open(Simulation::new());
            let buffer = device.allocate(2 * CHUNK + 16, usage).unwrap();
            let (result, calls) = fixture.during(|| {
                submit(&device, |encoder| {
                    device.clear_buffer(encoder, &buffer, 8, CHUNK + 4).unwrap();
                })
            });
            result.unwrap();
            let [bind, unbind] = [61, 0].map(|name| format!("{target} {name}"));
            let [first, second] = [
                format!("0x8F36 -> {target} offset=8 size={CHUNK}"),
                format!("0x8F36 -> {target} offset={} size=4", 8 + CHUNK),
            ];
            let bind_call = Call::Gl(GlCall::BindBuffer);
            let copy = Call::Gl(GlCall::CopyBufferSubData);
            assert_calls(
                &calls,
                &[
                    MARK,
                    RESTORE,
                    Row::passes(bind_call, &bind),
                    BIND_ZEROS,
                    Row::passes(copy, &first),
                    Row::passes(copy, &second),
                    Row::passes(bind_call, &unbind),
                    SYNC,
                    FLUSH,
                    READ_ERROR,
                ],
            );
        }
    }

    // GL-268
    #[test]
    fn a_clear_of_a_cpu_buffer_happens_at_the_submission_without_gl() {
        let (fixture, device) = Fixture::open(Simulation::new());
        let buffer = device.allocate(16, WRITE | UPLOAD).unwrap();
        fill_memory(&device, &buffer, 7);
        let mut encoder = device.create_encoder();
        let ((), calls) = fixture.during(|| {
            device.clear_buffer(&mut encoder, &buffer, 4, 8).unwrap();
        });
        assert_calls(&calls, &[]);
        // 記録の時点には書かない。
        assert_eq!(memory_of(&device, &buffer), [7; 16]);
        let (result, calls) = fixture.during(|| device.submit_recorded(vec![encoder], &[], &[]));
        result.unwrap();
        assert_calls(&calls, &[MARK, RESTORE, SYNC, FLUSH, READ_ERROR]);
        let expected = [[7; 4], [0; 4], [0; 4], [7; 4]].concat();
        assert_eq!(memory_of(&device, &buffer), expected);
    }

    // GL-268
    #[test]
    fn a_clear_is_checked_when_it_is_recorded() {
        let (fixture, device) = Fixture::open(Simulation::new());
        let buffer = device.allocate(16, UPLOAD).unwrap();
        let plain = device.allocate(16, BufferUsage::STORAGE).unwrap();
        let mut encoder = device.create_encoder();
        let mut clear = |handle: &BufferHandle, offset, size| {
            device.clear_buffer(&mut encoder, handle, offset, size)
        };
        let ((), calls) = fixture.during(|| {
            assert_eq!(
                clear(&plain, 0, 4),
                invalid("clear_buffer: buffer usage lacks UPLOAD")
            );
            for (offset, size) in [(16, 4), (0, 20), (u64::MAX, 4)] {
                assert!(matches!(
                    clear(&buffer, offset, size),
                    Err(ContractError::InvalidArgument(_))
                ));
            }
            for (offset, size) in [(2, 4), (0, 6)] {
                assert_eq!(
                    clear(&buffer, offset, size),
                    invalid("clear_buffer: offset and size must be multiples of 4")
                );
            }
            let generation = buffer.__backend_generation();
            let id = buffer.__backend_id();
            let other = BufferHandle::__backend_new(generation, id, device.id + 1, 16, UPLOAD);
            assert_eq!(clear(&other, 0, 4), Err(ContractError::DeviceMismatch));
            let longer = BufferHandle::__backend_new(generation, id, device.id, 32, UPLOAD);
            assert_eq!(
                clear(&longer, 0, 4),
                invalid("buffer handle size does not match the buffer length")
            );
            let unknown = BufferHandle::__backend_new(generation, 0, device.id, 16, UPLOAD);
            assert_eq!(clear(&unknown, 0, 4), invalid("unknown buffer handle"));
            let next = generation + 1;
            let stale = BufferHandle::__backend_new(next, id, device.id, 16, UPLOAD);
            let old_generation = "buffer handle generation does not match the device";
            assert_eq!(clear(&stale, 0, 4), invalid(old_generation));
            // 違反が 2 つ重なれば、先に照らす方を返す。
            let other_stale = BufferHandle::__backend_new(next, id, device.id + 1, 16, UPLOAD);
            assert_eq!(
                clear(&other_stale, 0, 4),
                Err(ContractError::DeviceMismatch)
            );
            let stale_unknown = BufferHandle::__backend_new(next, 0, device.id, 16, UPLOAD);
            assert_eq!(clear(&stale_unknown, 0, 4), invalid(old_generation));
            let short_plain = BufferHandle::__backend_new(
                generation,
                plain.__backend_id(),
                device.id,
                32,
                UPLOAD,
            );
            assert_eq!(
                clear(&short_plain, 0, 4),
                invalid("buffer handle size does not match the buffer length")
            );
            assert_eq!(
                clear(&plain, 0, 20),
                invalid("clear_buffer: buffer usage lacks UPLOAD")
            );
            let outside = validate_buffer_range(2, 20, 16);
            assert!(outside.is_err());
            assert_eq!(clear(&buffer, 2, 20), outside);
            assert_eq!(
                clear(&buffer, 2, 0),
                invalid("clear_buffer: offset and size must be multiples of 4")
            );
            // 長さ 0 は、照らしを通れば何も足さない。
            assert_eq!(clear(&buffer, 16, 0), Ok(()));
        });
        assert_calls(&calls, &[]);
        let recorded = device.encoders.finish(&[encoder.__backend_id()]);
        assert_eq!(recorded, Ok(vec![vec![]]));
        let elsewhere = BufferHandle::__backend_new(1, 0, device.id + 1, 16, UPLOAD);
        for handle in [&buffer, &elsewhere] {
            assert_eq!(
                device.clear_buffer(&mut encoder, handle, 0, 4),
                invalid("encoder is not open on this device")
            );
        }
        device.lose();
        assert!(matches!(
            device.clear_buffer(&mut encoder, &buffer, 0, 4),
            Err(ContractError::DeviceLost { .. })
        ));
    }

    // GL-268
    #[test]
    fn a_range_that_does_not_fit_fails_only_its_submission_and_writes_nothing() {
        let (fixture, device) = Fixture::open(Simulation::new());
        let gl_buffer = device.allocate(16, UPLOAD).unwrap();
        let cpu_buffer = device.allocate(16, WRITE | UPLOAD).unwrap();
        fill_memory(&device, &cpu_buffer, 7);
        for handle in [&gl_buffer, &cpu_buffer] {
            for (offset, size) in [(12, 8), (u64::MAX, 4)] {
                // 記録の照らしは通さない値なので、命令を直接積む。
                let (token, calls) = fixture.during(|| {
                    submit(&device, |encoder| {
                        let command = Command::ClearBuffer {
                            buffer: handle.__backend_id(),
                            offset,
                            size,
                        };
                        let id = encoder.__backend_id();
                        device.encoders.record(id, command).unwrap();
                    })
                });
                assert_calls(&calls, &[MARK, RESTORE, SYNC, FLUSH, READ_ERROR]);
                let token = token.unwrap();
                let failure = device.wait_submission(token, None);
                assert!(
                    matches!(
                        failure,
                        Err(ContractError::BackendFailure {
                            op: "clear_buffer",
                            ..
                        })
                    ),
                    "{failure:?}"
                );
            }
        }
        assert_eq!(memory_of(&device, &cpu_buffer), [7; 16]);
    }

    // GL-268・GL-181
    #[test]
    fn a_buffer_released_while_its_submission_runs_keeps_its_contents() {
        let (_fixture, device) = Fixture::open(Simulation::new());
        let buffer = device.allocate(8, WRITE | UPLOAD).unwrap();
        let id = buffer.__backend_id();
        fill_memory(&device, &buffer, 7);
        let command = Command::ClearBuffer {
            buffer: id,
            offset: 0,
            size: 4,
        };
        let recordings = vec![vec![command]];
        let gl = device.enter().unwrap();
        device.start_submission(&gl, &recordings).unwrap();
        // 順番は持たれたままなので、解放は受け付けるだけになる。
        device.free(buffer);
        assert_eq!(device.pending_release_count(), Some(1));
        assert_eq!(device.run(&gl, &recordings[0][0]), Ok(()));
        let memory = device.lock_buffers().held(id).memory.clone();
        assert_eq!(memory, Some([[0; 4], [7; 4]].concat()));
    }

    // GL-268・GL-181
    #[test]
    fn a_released_gl_buffer_is_kept_until_its_submission_is_confirmed() {
        // 解放のときの確かめには、sync が終わっていない（`GL_UNSIGNALED`）と答える。
        let simulation = Simulation::new().answering(Call::Gl(GlCall::GetSynciv), &[0x9118]);
        let (fixture, device) = Fixture::open(simulation);
        let usage = UPLOAD | BufferUsage::MAP_READ;
        let buffer = device.allocate(16, usage).unwrap();
        let id = buffer.__backend_id();
        let token = submit(&device, |encoder| {
            device.clear_buffer(encoder, &buffer, 0, 4).unwrap();
        })
        .unwrap();
        let delete = Call::Gl(GlCall::DeleteBuffers);
        let ((), calls) = fixture.during(|| device.free(buffer));
        assert!(
            calls.iter().all(|logged| logged.call != delete),
            "{calls:?}"
        );
        {
            let buffers = device.lock_buffers();
            let held = buffers.held(id);
            assert!(held.name.is_some());
            assert!(held.memory.is_some());
        }
        assert_eq!(device.pending_release_count(), Some(1));
        let (result, calls) = fixture.during(|| device.wait_submission(token, None));
        result.unwrap();
        let deleted = calls.iter().filter(|logged| logged.call == delete).count();
        assert_eq!(deleted, 1, "{calls:?}");
        assert_eq!(device.pending_release_count(), Some(0));
    }

    // GL-268・GL-181
    #[test]
    fn a_submission_with_a_released_buffer_is_refused() {
        for usage in [UPLOAD, WRITE | UPLOAD] {
            let (fixture, device) = Fixture::open(Simulation::new());
            let buffer = device.allocate(16, usage).unwrap();
            let mut encoder = device.create_encoder();
            device.clear_buffer(&mut encoder, &buffer, 0, 4).unwrap();
            device.free(buffer);
            let (result, calls) =
                fixture.during(|| device.submit_recorded(vec![encoder], &[], &[]));
            assert_eq!(
                result.err(),
                Some(ContractError::InvalidArgument(
                    "a recorded buffer was released before the submission".to_owned()
                ))
            );
            assert_calls(&calls, &[MARK]);
        }
    }
}
