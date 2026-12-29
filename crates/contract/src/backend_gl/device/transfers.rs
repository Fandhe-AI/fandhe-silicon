//! GL の device の、バッファの 0 クリアとバッファ間のコピーの記録と実行（TASK-2680 のポインタ）。
//!
//! 記録の関数は公開の `MemoryOps` が呼び、GL を呼ばない。実行の関数は投入が、context の順番を持ったまま記録の順に呼ぶ。
//! このモジュールが CPU 側のメモリを読み書きするのは実行の関数だけで、その順は GL の命令と投入の順に一致する。
//! 記録の関数と実行の関数は、それぞれ範囲を表の長さと照らす。

#![forbid(unsafe_code)]
#![cfg_attr(not(test), expect(dead_code, reason = "called only from tests"))]

use std::ops::Range;

use fandhe_silicon_core::memory::{
    COPY_BUFFER_ALIGNMENT, UsageRole, validate_buffer_range, validate_usage_for_role,
};

use super::super::buffer::target_of;
use super::super::encoder::Command;
use super::*;

/// 記録の時点の、ハンドル 1 本の事実。表の中身は写しで持ち、錠は残さない。
#[derive(Clone, Copy)]
pub(super) struct Operand {
    /// ハンドルの払い出し元がこの device か。
    same_device: bool,
    /// ハンドルの世代が今の世代と同じか。
    generation_current: bool,
    /// 表に項目があれば、その事実。
    entry: Option<Entry>,
}

/// 表の項目の事実。
#[derive(Clone, Copy)]
pub(super) struct Entry {
    pub(super) id: u64,
    /// 発行した世代がハンドルの世代と同じか。
    issued_matches: bool,
    /// ハンドルの大きさが表の長さと同じか。
    size_matches: bool,
    pub(super) usage: BufferUsage,
    pub(super) byte_len: u64,
    /// GL の buffer を持つか。確保の後は変わらない。
    gl_buffer: bool,
}

/// device・世代・表・大きさを、この順に照らして表の事実を返す。
pub(super) fn check_operand(operand: Operand) -> Result<Entry, ContractError> {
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

/// 記録した用途が役割を満たすかを照らす。拒否は操作の名前を前に付けた `InvalidArgument`。
fn check_copy_usage(usage: BufferUsage, role: UsageRole) -> Result<(), ContractError> {
    validate_usage_for_role(usage, role).map_err(|error| match error {
        ContractError::InvalidArgument(message) => {
            ContractError::InvalidArgument(format!("copy_buffer_to_buffer: {message}"))
        }
        other => other,
    })
}

/// 写しの元と先を束縛する target。引数は、元と先の用途の target。
///
/// 同じ target は、2 つを同時に束縛できないので、写し専用の 2 つにする。元が `ELEMENT_ARRAY_BUFFER` のときは、先をそれにして、
/// 元は写し専用にする。ほかは、それぞれの target を使う。
fn copy_targets(src: Target, dst: Target) -> (Target, Target) {
    match (src, dst) {
        _ if src == dst => (Target::CopyRead, Target::CopyWrite),
        (Target::ElementArray, _) => (Target::CopyRead, Target::ElementArray),
        _ => (src, dst),
    }
}

/// `offsets` と `size` がどれも `COPY_BUFFER_ALIGNMENT` の倍数かを照らす。
fn check_alignment(op: &str, offsets: &[u64], size: u64) -> Result<(), ContractError> {
    let mut values = offsets.iter().chain(std::iter::once(&size));
    if values.any(|value| value % COPY_BUFFER_ALIGNMENT != 0) {
        return Err(ContractError::InvalidArgument(format!(
            "{op}: offset and size must be multiples of {COPY_BUFFER_ALIGNMENT}"
        )));
    }
    Ok(())
}

/// `byte_len` のバッファの `offset` から `size` バイトの範囲。収まらなければ `None`。
pub(super) fn range_within(offset: u64, size: u64, byte_len: u64) -> Option<Range<usize>> {
    let end = offset.checked_add(size).filter(|end| *end <= byte_len)?;
    Some(usize::try_from(offset).ok()?..usize::try_from(end).ok()?)
}

/// 範囲の先頭と長さを、GL に渡す型にする。`i32` に収まらなければ `None`。
pub(super) fn gl_span(range: &Range<usize>) -> Option<(i32, i32)> {
    let offset = i32::try_from(range.start).ok()?;
    let size = i32::try_from(range.len()).ok()?;
    offset.checked_add(size)?;
    Some((offset, size))
}

impl GlDevice {
    pub(super) fn operand(&self, buffers: &Buffers, handle: &BufferHandle) -> Operand {
        let generation = handle.__backend_generation();
        let id = handle.__backend_id();
        let entry = buffers.live.get(&id).map(|buffer| Entry {
            id,
            issued_matches: buffer.generation == generation,
            size_matches: handle.size() == buffer.byte_len,
            usage: buffer.usage,
            byte_len: buffer.byte_len,
            gl_buffer: buffer.name.is_some(),
        });
        Operand {
            same_device: handle.__backend_device_id() == self.id,
            generation_current: generation == self.generation(),
            entry,
        }
    }

    /// ハンドルが指す表の識別子。照らす順と拒否は、写しと埋めのハンドルと同じ。
    pub(super) fn checked_buffer(
        &self,
        buffers: &Buffers,
        handle: &BufferHandle,
    ) -> Result<u64, ContractError> {
        check_operand(self.operand(buffers, handle)).map(|entry| entry.id)
    }

    /// `encoder` の記録に、`src` の範囲を `dst` へ写す命令を足す。組は、ハンドルと offset。長さ 0 は、全部の照らしを
    /// 通した後に何も足さない。
    ///
    /// - 照らす順は、ロスト（`DeviceLost`）、記録先、device（`DeviceMismatch`）、世代と表と大きさ、用途（元は
    ///   `DOWNLOAD`、先は `UPLOAD`）、範囲、整列、同じバッファ（後ろはどれも `InvalidArgument`）。各段は元、先の順。
    /// - 元だけが GL の buffer を持つ組は `Unsupported`。
    pub(super) fn record_copy(
        &self,
        encoder: &mut CommandEncoder,
        (src, src_offset): (&BufferHandle, u64),
        (dst, dst_offset): (&BufferHandle, u64),
        size: u64,
    ) -> Result<(), ContractError> {
        const OP: &str = "copy_buffer_to_buffer";
        self.check_not_lost()?;
        self.encoders.check_open(encoder.__backend_id())?;
        let (src, dst) = {
            let buffers = self.lock_buffers();
            (self.operand(&buffers, src), self.operand(&buffers, dst))
        };
        if !src.same_device || !dst.same_device {
            return Err(ContractError::DeviceMismatch);
        }
        let (src, dst) = (check_operand(src)?, check_operand(dst)?);
        check_copy_usage(src.usage, UsageRole::CopyBufferSource)?;
        check_copy_usage(dst.usage, UsageRole::CopyBufferDestination)?;
        validate_buffer_range(src_offset, size, src.byte_len)?;
        validate_buffer_range(dst_offset, size, dst.byte_len)?;
        check_alignment(OP, &[src_offset, dst_offset], size)?;
        if src.id == dst.id {
            return Err(ContractError::InvalidArgument(
                "copy_buffer_to_buffer: source and destination must be different buffers"
                    .to_owned(),
            ));
        }
        if size == 0 {
            return Ok(());
        }
        if src.gl_buffer && !dst.gl_buffer {
            return Err(unsupported(OP));
        }
        let command = Command::CopyBuffer {
            src: src.id,
            src_offset,
            dst: dst.id,
            dst_offset,
            size,
        };
        self.encoders.record(encoder.__backend_id(), command)?;
        encoder.__backend_record();
        Ok(())
    }

    /// `CopyBuffer` の実行。どちらも GL の buffer なら GL に写させ、どちらも持たなければ CPU 側のメモリを写す。
    /// 元だけが持たなければ、この時点の CPU 側のメモリを GL の buffer へ書く。
    ///
    /// `Err` は、範囲が表の長さに収まらず、何も書かなかったときの操作の名前。
    pub(super) fn run_copy(
        &self,
        gl: &Current<'_>,
        (src, src_offset): (u64, u64),
        (dst, dst_offset): (u64, u64),
        size: u64,
    ) -> Result<(), &'static str> {
        const OP: &str = "copy_buffer_to_buffer";
        // 表の錠の扱いは `run_clear` と同じ。
        let mut buffers = self.lock_buffers();
        let from = range_within(src_offset, size, buffers.held(src).byte_len).ok_or(OP)?;
        let to = range_within(dst_offset, size, buffers.held(dst).byte_len).ok_or(OP)?;
        let (source, destination) = (buffers.held(src), buffers.held(dst));
        match (&source.name, &destination.name) {
            (Some(source_name), Some(destination_name)) => {
                let (read_offset, size) = gl_span(&from).ok_or(OP)?;
                let (write_offset, _) = gl_span(&to).ok_or(OP)?;
                let (read, write) =
                    copy_targets(target_of(source.usage), target_of(destination.usage));
                // 先が `ELEMENT_ARRAY_BUFFER` のときは、`run_clear` と同じく `restore_state` が束縛した vertex array object に入る。
                gl.bind_buffer(read, Some(source_name));
                gl.bind_buffer(write, Some(destination_name));
                gl.copy_buffer(read, write, read_offset, write_offset, size);
                gl.bind_buffer(read, None);
                gl.bind_buffer(write, None);
                Ok(())
            }
            (None, None) => {
                // 元と先を同時に借りるため、先のメモリをいったん外す。錠を持ったままなので、外からは見えない。
                let mut memory = buffers.held_mut(dst).memory.take();
                // 対応付け中のバッファを使う投入は、番号を取る前に拒んでいる。ビューを貸していれば読み書きしない。
                let written = (|| {
                    let source = buffers.held(src).memory.as_ref()?;
                    let bytes = source.bytes(&self.maps, src).ok()?.get(from)?;
                    let destination = memory.as_mut()?.bytes_mut(&self.maps, dst).ok()?;
                    destination.get_mut(to)?.copy_from_slice(bytes);
                    Some(())
                })();
                buffers.held_mut(dst).memory = memory;
                written.ok_or(OP)
            }
            (None, Some(destination_name)) => {
                let memory = source.memory.as_ref().ok_or(OP)?;
                let bytes = memory.bytes(&self.maps, src).map_err(|_| OP)?;
                let bytes = bytes.get(from).ok_or(OP)?;
                let (write_offset, _) = gl_span(&to).ok_or(OP)?;
                // 先の target の束縛の扱いは、GL の buffer どうしと同じ。
                let (_, write) =
                    copy_targets(target_of(source.usage), target_of(destination.usage));
                gl.bind_buffer(write, Some(destination_name));
                gl.write_buffer(write, write_offset, bytes);
                gl.bind_buffer(write, None);
                Ok(())
            }
            (Some(_), None) => Err(OP),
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
            // 対応付け中のバッファを使う投入は、番号を取る前に拒んでいる。ビューを貸していれば書かない。
            let memory = buffer.memory.as_mut().ok_or(OP)?;
            let bytes = memory.bytes_mut(&self.maps, id).map_err(|_| OP)?;
            bytes.get_mut(range).ok_or(OP)?.fill(0);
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
    const DOWNLOAD: BufferUsage = BufferUsage::DOWNLOAD;
    const INDEX: BufferUsage = BufferUsage::INDEX;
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
                .answering(Call::Gl(GlCall::GenBuffers), &[22, 61, 62, 63])
                .answering(Call::Gl(GlCall::GenFramebuffers), &[33, 44])
                .answering(
                    Call::Gl(GlCall::FenceSync),
                    &[81, 82, 83, 84, 85, 86, 87, 88],
                )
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
        memory_by_id(device, handle.__backend_id())
    }

    fn memory_by_id(device: &GlDevice, id: u64) -> Vec<u8> {
        let buffers = device.lock_buffers();
        let memory = buffers.held(id).memory.as_ref();
        let memory = memory.expect("the buffer has a CPU side");
        memory
            .bytes(&device.maps, id)
            .expect("no view is lent")
            .to_vec()
    }

    fn fill_memory(device: &GlDevice, handle: &BufferHandle, byte: u8) {
        let mut buffers = device.lock_buffers();
        let id = handle.__backend_id();
        let memory = buffers.held_mut(id).memory.as_mut();
        let memory = memory.expect("the buffer has a CPU side");
        memory
            .bytes_mut(&device.maps, id)
            .expect("no view is lent")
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
        assert_eq!(memory_by_id(&device, id), [[0; 4], [7; 4]].concat());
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

    // GL-269
    #[test]
    fn a_copy_between_gl_buffers_picks_the_targets_from_the_usages() {
        let same = ("0x8F36", "0x8F37");
        for (source, destination, (read, write)) in [
            (DOWNLOAD, UPLOAD, same),
            (DOWNLOAD | INDEX, UPLOAD | INDEX, same),
            (DOWNLOAD, UPLOAD | INDEX, ("0x8892", "0x8893")),
            (DOWNLOAD | INDEX, UPLOAD, ("0x8F36", "0x8893")),
            // map の read のバッファは CPU 側のメモリも持つが、GL の buffer どうしとして写す。
            (DOWNLOAD, UPLOAD | BufferUsage::MAP_READ, same),
        ] {
            let (fixture, device) = Fixture::open(Simulation::new());
            let source = device.allocate(32, source).unwrap();
            let destination = device.allocate(32, destination).unwrap();
            let (result, calls) = fixture.during(|| {
                submit(&device, |encoder| {
                    device
                        .copy_buffer_to_buffer(encoder, &source, 8, &destination, 4, 12)
                        .unwrap();
                })
            });
            result.unwrap();
            let bind = Call::Gl(GlCall::BindBuffer);
            let binds = [
                format!("{read} 61"),
                format!("{write} 62"),
                format!("{read} 0"),
                format!("{write} 0"),
            ];
            let copied = format!("{read} -> {write} offset=4 size=12 from=8");
            assert_calls(
                &calls,
                &[
                    MARK,
                    RESTORE,
                    Row::passes(bind, &binds[0]),
                    Row::passes(bind, &binds[1]),
                    Row::passes(Call::Gl(GlCall::CopyBufferSubData), &copied),
                    Row::passes(bind, &binds[2]),
                    Row::passes(bind, &binds[3]),
                    SYNC,
                    FLUSH,
                    READ_ERROR,
                ],
            );
            // 元と先の両方を、この投入の完了まで残す。
            let buffers = device.lock_buffers();
            for handle in [&source, &destination] {
                assert_eq!(buffers.held(handle.__backend_id()).last_use, 1);
            }
        }
    }

    // GL-344・GL-307
    #[test]
    fn a_copy_between_cpu_buffers_happens_in_the_recorded_order_without_gl() {
        let (fixture, device) = Fixture::open(Simulation::new());
        let source = device.allocate(16, WRITE | DOWNLOAD | UPLOAD).unwrap();
        let destination = device.allocate(16, WRITE | UPLOAD).unwrap();
        fill_memory(&device, &source, 7);
        fill_memory(&device, &destination, 1);
        let mut first = device.create_encoder();
        let mut second = device.create_encoder();
        let ((), calls) = fixture.during(|| {
            device
                .copy_buffer_to_buffer(&mut first, &source, 0, &destination, 4, 8)
                .unwrap();
            // 写しの後に元を 0 にする。先は、0 にする前の値になる。
            device.clear_buffer(&mut first, &source, 0, 16).unwrap();
            // 後の記録先の写しは、0 にした後の元を読む。
            device
                .copy_buffer_to_buffer(&mut second, &source, 0, &destination, 12, 4)
                .unwrap();
        });
        assert_calls(&calls, &[]);
        assert_eq!(memory_of(&device, &destination), [1; 16]);
        let (result, calls) =
            fixture.during(|| device.submit_recorded(vec![first, second], &[], &[]));
        result.unwrap();
        assert_calls(&calls, &[MARK, RESTORE, RESTORE, SYNC, FLUSH, READ_ERROR]);
        let expected = [[1; 4], [7; 4], [7; 4], [0; 4]].concat();
        assert_eq!(memory_of(&device, &destination), expected);
        assert_eq!(memory_of(&device, &source), [0; 16]);
    }

    // GL-269・GL-344
    #[test]
    fn a_copy_is_checked_when_it_is_recorded() {
        let (fixture, device) = Fixture::open(Simulation::new());
        let source = device.allocate(16, DOWNLOAD | UPLOAD).unwrap();
        let destination = device.allocate(16, DOWNLOAD | UPLOAD).unwrap();
        let cpu = device.allocate(16, WRITE | DOWNLOAD | UPLOAD).unwrap();
        let plain = device.allocate(16, BufferUsage::STORAGE).unwrap();
        let mut encoder = device.create_encoder();
        let mut copy = |src: &BufferHandle, from, dst: &BufferHandle, to, size| {
            device.copy_buffer_to_buffer(&mut encoder, src, from, dst, to, size)
        };
        let ((), calls) = fixture.during(|| {
            for (src, dst, lacking) in [
                (&plain, &destination, "DOWNLOAD"),
                (&source, &plain, "UPLOAD"),
            ] {
                let refused = copy(src, 0, dst, 0, 4);
                assert!(
                    matches!(&refused, Err(ContractError::InvalidArgument(text))
                        if text.starts_with("copy_buffer_to_buffer: ") && text.contains(lacking)),
                    "{refused:?}"
                );
            }
            for (from, to, size) in [(16, 0, 4), (0, 16, 4), (u64::MAX, 0, 4), (0, 0, 20)] {
                assert!(matches!(
                    copy(&source, from, &destination, to, size),
                    Err(ContractError::InvalidArgument(_))
                ));
            }
            for (from, to, size) in [(2, 0, 4), (0, 2, 4), (0, 0, 6)] {
                assert_eq!(
                    copy(&source, from, &destination, to, size),
                    invalid("copy_buffer_to_buffer: offset and size must be multiples of 4")
                );
            }
            // 区間が重ならなくても、同じバッファは断る。長さ 0 も同じ。
            for size in [4, 0] {
                assert_eq!(
                    copy(&source, 0, &source, 8, size),
                    invalid(
                        "copy_buffer_to_buffer: source and destination must be different buffers"
                    )
                );
            }
            let generation = source.__backend_generation();
            let usage = DOWNLOAD | UPLOAD;
            let id = source.__backend_id();
            let other = BufferHandle::__backend_new(generation, id, device.id + 1, 16, usage);
            assert_eq!(
                copy(&source, 0, &other, 0, 4),
                Err(ContractError::DeviceMismatch)
            );
            assert_eq!(
                copy(&source, 0, &cpu, 0, 4),
                Err(unsupported("copy_buffer_to_buffer"))
            );
            // 違反が 2 つ重なれば、先に照らす方を返す。
            let next = generation + 1;
            let stale = BufferHandle::__backend_new(next, id, device.id, 16, usage);
            assert_eq!(
                copy(&stale, 0, &other, 0, 4),
                Err(ContractError::DeviceMismatch)
            );
            assert_eq!(
                copy(&plain, 0, &stale, 0, 4),
                invalid("buffer handle generation does not match the device")
            );
            for (src, dst, size, lacking) in [
                (&plain, &plain, 4, "DOWNLOAD"),
                (&source, &plain, 20, "UPLOAD"),
            ] {
                let refused = copy(src, 0, dst, 0, size);
                assert!(
                    matches!(&refused, Err(ContractError::InvalidArgument(text))
                        if text.contains(lacking)),
                    "{refused:?}"
                );
            }
            let outside = validate_buffer_range(2, 20, 16);
            assert!(outside.is_err());
            assert_eq!(copy(&source, 2, &destination, 0, 20), outside);
            let outside = validate_buffer_range(16, 4, 16);
            assert!(outside.is_err());
            assert_eq!(copy(&source, 2, &destination, 16, 4), outside);
            assert_eq!(
                copy(&source, 2, &source, 0, 4),
                invalid("copy_buffer_to_buffer: offset and size must be multiples of 4")
            );
            // 長さ 0 は、組の種類を見る前に返る。
            assert_eq!(copy(&source, 0, &cpu, 0, 0), Ok(()));
            assert_eq!(copy(&source, 16, &destination, 16, 0), Ok(()));
        });
        assert_calls(&calls, &[]);
        let recorded = device.encoders.finish(&[encoder.__backend_id()]);
        assert_eq!(recorded, Ok(vec![vec![]]));
        let elsewhere = BufferHandle::__backend_new(1, 0, device.id + 1, 16, UPLOAD);
        assert_eq!(
            device.copy_buffer_to_buffer(&mut encoder, &elsewhere, 0, &destination, 0, 4),
            invalid("encoder is not open on this device")
        );
        device.lose();
        assert!(matches!(
            device.copy_buffer_to_buffer(&mut encoder, &source, 0, &destination, 0, 4),
            Err(ContractError::DeviceLost { .. })
        ));
    }

    // GL-344・GL-181
    #[test]
    fn a_submission_with_a_released_copy_operand_is_refused() {
        let (gl, cpu) = (DOWNLOAD | UPLOAD, WRITE | DOWNLOAD | UPLOAD);
        for (from, to) in [(gl, gl), (cpu, cpu), (cpu, gl)] {
            for release_source in [true, false] {
                let (fixture, device) = Fixture::open(Simulation::new());
                let source = device.allocate(16, from).unwrap();
                let destination = device.allocate(16, to).unwrap();
                let mut encoder = device.create_encoder();
                device
                    .copy_buffer_to_buffer(&mut encoder, &source, 0, &destination, 0, 4)
                    .unwrap();
                device.free(if release_source { source } else { destination });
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

    // GL-344
    #[test]
    fn a_copy_whose_range_does_not_fit_writes_nothing_and_fails_its_submission() {
        let cpu = WRITE | DOWNLOAD | UPLOAD;
        for (from, to) in [(cpu, cpu), (DOWNLOAD, UPLOAD), (cpu, UPLOAD)] {
            let (fixture, device) = Fixture::open(Simulation::new());
            let src = device.allocate(16, from).unwrap();
            let dst = device.allocate(8, to).unwrap();
            if from == cpu {
                fill_memory(&device, &src, 7);
            }
            for (src_offset, dst_offset, size) in [(12, 0, 8), (0, 4, 8), (u64::MAX, 0, 4)] {
                // 記録の照らしは通さない値なので、命令を直接積む。
                let (token, calls) = fixture.during(|| {
                    submit(&device, |encoder| {
                        let command = Command::CopyBuffer {
                            src: src.__backend_id(),
                            src_offset,
                            dst: dst.__backend_id(),
                            dst_offset,
                            size,
                        };
                        let id = encoder.__backend_id();
                        device.encoders.record(id, command).unwrap();
                    })
                });
                // 直前の投入の完了の確かめがあるので、写しの呼び出しが無いことだけを見る。
                let writes = [GlCall::CopyBufferSubData, GlCall::BufferSubData].map(Call::Gl);
                assert!(
                    calls.iter().all(|logged| !writes.contains(&logged.call)),
                    "{calls:?}"
                );
                let failure = device.wait_submission(token.unwrap(), None);
                assert!(
                    matches!(
                        failure,
                        Err(ContractError::BackendFailure {
                            op: "copy_buffer_to_buffer",
                            ..
                        })
                    ),
                    "{failure:?}"
                );
            }
            if from == cpu {
                assert_eq!(memory_of(&device, &src), [7; 16]);
            }
            if to == cpu {
                assert_eq!(memory_of(&device, &dst), [0; 8]);
            }
        }
    }

    // GL-344・GL-181
    #[test]
    fn a_source_released_while_its_submission_runs_is_still_copied() {
        let (_fixture, device) = Fixture::open(Simulation::new());
        let usage = WRITE | DOWNLOAD | UPLOAD;
        let source = device.allocate(8, usage).unwrap();
        let destination = device.allocate(8, usage).unwrap();
        fill_memory(&device, &source, 7);
        let command = Command::CopyBuffer {
            src: source.__backend_id(),
            src_offset: 0,
            dst: destination.__backend_id(),
            dst_offset: 4,
            size: 4,
        };
        let recordings = vec![vec![command]];
        let gl = device.enter().unwrap();
        device.start_submission(&gl, &recordings).unwrap();
        device.free(source);
        assert_eq!(device.run(&gl, &recordings[0][0]), Ok(()));
        assert_eq!(memory_of(&device, &destination), [[0; 4], [7; 4]].concat());
    }

    // GL-179・GL-269
    #[test]
    fn contents_on_the_cpu_side_reach_a_gl_buffer_at_the_position_of_the_copy() {
        let cpu = WRITE | DOWNLOAD | UPLOAD;
        for (staged_usage, usage, target) in [
            (cpu, UPLOAD, "0x8F37"),
            (cpu, UPLOAD | INDEX, "0x8893"),
            (cpu, UPLOAD | BufferUsage::MAP_READ, "0x8F37"),
            (cpu | INDEX, UPLOAD, "0x8893"),
        ] {
            let (fixture, device) = Fixture::open(Simulation::new());
            let written = device.allocate(12, cpu).unwrap();
            let staged = device.allocate(12, staged_usage).unwrap();
            let destination = device.allocate(16, usage).unwrap();
            let id = written.__backend_id();
            let contents = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
            device
                .lock_buffers()
                .held_mut(id)
                .memory
                .as_mut()
                .expect("the buffer has a CPU side")
                .bytes_mut(&device.maps, id)
                .expect("no view is lent")
                .copy_from_slice(&contents);
            let mut encoder = device.create_encoder();
            device
                .copy_buffer_to_buffer(&mut encoder, &written, 0, &staged, 0, 12)
                .unwrap();
            device
                .copy_buffer_to_buffer(&mut encoder, &staged, 4, &destination, 8, 8)
                .unwrap();
            // 後の 0 クリアは、先に積んだ書き込みの内容を変えない。
            device.clear_buffer(&mut encoder, &staged, 0, 12).unwrap();
            let (result, calls) =
                fixture.during(|| device.submit_recorded(vec![encoder], &[], &[]));
            result.unwrap();
            let bind = Call::Gl(GlCall::BindBuffer);
            let [bound, unbound] = [61, 0].map(|name| format!("{target} {name}"));
            let data = format!("{target} offset=8 [5, 6, 7, 8, 9, 10, 11, 12]");
            assert_calls(
                &calls,
                &[
                    MARK,
                    RESTORE,
                    Row::passes(bind, &bound),
                    Row::passes(Call::Gl(GlCall::BufferSubData), &data),
                    Row::passes(bind, &unbound),
                    SYNC,
                    FLUSH,
                    READ_ERROR,
                ],
            );
        }
    }

    // GL-307・GL-269
    #[test]
    fn a_later_submission_reads_what_an_unfinished_one_wrote_to_the_cpu_side() {
        let (fixture, device) = Fixture::open(Simulation::new());
        let source = device.allocate(8, WRITE | DOWNLOAD | UPLOAD).unwrap();
        let staged = device.allocate(8, WRITE | DOWNLOAD | UPLOAD).unwrap();
        let destination = device.allocate(8, UPLOAD).unwrap();
        fill_memory(&device, &source, 7);
        submit(&device, |encoder| {
            device
                .copy_buffer_to_buffer(encoder, &source, 0, &staged, 0, 8)
                .unwrap();
        })
        .unwrap();
        // 先の投入の sync は、まだ終わっていないと答える。
        fixture
            .source
            .simulation
            .answer_next(Call::Gl(GlCall::GetSynciv), 0x9118);
        let (result, calls) = fixture.during(|| {
            submit(&device, |encoder| {
                device
                    .copy_buffer_to_buffer(encoder, &staged, 0, &destination, 0, 8)
                    .unwrap();
            })
        });
        result.unwrap();
        assert_eq!(device.confirmed_submission(), 0);
        let written = calls
            .iter()
            .find(|logged| logged.call == Call::Gl(GlCall::BufferSubData));
        let written = written.expect("the second submission writes to GL");
        assert_eq!(written.args, "0x8F37 offset=0 [7, 7, 7, 7, 7, 7, 7, 7]");
    }
}
