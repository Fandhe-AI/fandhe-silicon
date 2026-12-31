//! GL の buffer だけを持つバッファ（`glBufferStorage` を使える context）の対応付けの写し（TASK-2648 のポインタ）。
//!
//! 利用者に貸すのは、対応付けた範囲の写し（`HostMemory`）だけで、ドライバーが返す番地は貸さない。
//! GL の対応付けは、順番を取っている 1 回の呼び出しの中で、作って写して外すまでを終える。persistent の対応付けを
//! 保たないので、coherent かどうかに依らず、`glUnmapBuffer` の後の命令が書いた内容を見る。
//!
//! - 読み: 対応付けの完了の前に、範囲を読む。書き込みの向きでも読むので、ビューで書かなかったバイトは元の値のまま戻る。
//! - 書き戻し: `unmap` が、範囲を write と flush-explicit で対応付け、写し、範囲の全部を flush して外す。
//!   範囲の外のバイトは対応付けないので変わらず、範囲の内は全部を書いて全部を flush するので、値の決まらないバイトは残らない。
//! - ここでは `glMemoryBarrier` を呼ばない。

#![forbid(unsafe_code)]

use fandhe_silicon_core::memory::BufferUsage;

use super::super::buffer::{Allocation, DataUsage};
use super::super::gl::ReadPath;
use super::map_ops::{MapWait, cancelled};
use super::*;

const MAP_OP: &str = "map_async";
const UNMAP_OP: &str = "unmap";

/// 対応付けた範囲の写し。対応付けの完了で作り、解除で捨てる。
pub(super) struct HostCopy {
    pub(super) memory: HostMemory,
    /// 写しの先頭の、バッファの先頭からの位置。
    pub(super) offset: u64,
    /// 書き込みの向き。解除のときに書き戻す。
    pub(super) writes: bool,
}

impl GlDevice {
    /// 範囲の写しを作り、写しを置くことと対応付けの完了を、表の錠の中で一度にする。
    ///
    /// 長さ 0 は GL を呼ばない。`Timeout` は、順番を得られず、何も決めていないことを表す。
    pub(super) fn complete_with_copy<'c>(
        &self,
        wait: &MapWait,
        enter: impl FnOnce() -> Result<Entered<'c>, ContractError>,
    ) -> Result<(), ContractError> {
        let mut memory = HostMemory::new(
            readback::zeroed(wait.len)?,
            Arc::clone(&self.maps),
            wait.buffer,
        );
        let turn = if wait.len == 0 {
            None
        } else {
            let gl = enter()?;
            self.delete_doomed(&gl)?;
            self.keep_earlier_errors(MAP_OP, &gl)?;
            Some(gl)
        };
        let mut buffers = self.lock_buffers();
        // 解除と解放は表の錠の中で台帳を消すので、ここから先で取り消されることはない。
        if !self.maps.is_waiting(wait.buffer, wait.ticket) {
            return Err(cancelled());
        }
        let Some(buffer) = buffers.live.get_mut(&wait.buffer) else {
            return Err(cancelled());
        };
        if let (Some(gl), Some(name)) = (&turn, &buffer.name) {
            let into = memory.bytes_mut()?;
            self.read_range(gl, name, buffer.usage, wait.offset, into)?;
        }
        if !self.maps.complete(wait.buffer, wait.ticket) {
            return Err(cancelled());
        }
        buffer.copy = Some(HostCopy {
            memory,
            offset: wait.offset,
            writes: wait.mode == MapMode::Write,
        });
        Ok(())
    }

    /// GL の buffer の `offset` から `into` の長さを読む。順番を取っていて、`into` が空でないこと。
    fn read_range(
        &self,
        gl: &Current<'_>,
        name: &Buffer,
        usage: BufferUsage,
        offset: u64,
        into: &mut [u8],
    ) -> Result<(), ContractError> {
        let (offset, size) = mapping_range(offset, into.len())?;
        let path = match self.context {
            ContextVersion::Desktop(..) => ReadPath::GetSubData,
            // GLES は対応付けて読むしかなく、読みの旗の無いバッファは対応付けられない。
            ContextVersion::Es(_) if !usage.contains(BufferUsage::MAP_READ) => {
                return self.read_through_staging(gl, name, offset, size, into);
            }
            ContextVersion::Es(_) => ReadPath::Map,
        };
        gl.bind_buffer(Target::CopyRead, Some(name));
        let result = gl.read_buffer(offset, into, path);
        gl.bind_buffer(Target::CopyRead, None);
        self.settle_transfer(MAP_OP, result, &read_errors(gl))
    }

    /// 読める一時のバッファへ写してから読む。一時のバッファは、戻る前に消す。
    fn read_through_staging(
        &self,
        gl: &Current<'_>,
        name: &Buffer,
        offset: i32,
        size: i32,
        into: &mut [u8],
    ) -> Result<(), ContractError> {
        let Some(staging) = gl.create_buffer() else {
            return Err(self.allocation_failure(MAP_OP, &read_errors(gl)));
        };
        gl.bind_buffer(Target::Array, Some(&staging));
        let data = Allocation::Data {
            usage: DataUsage::StreamRead,
        };
        let allocated = gl
            .allocate_buffer(Target::Array, size, data)
            .map_err(|MissingFunction| vec![GL_INVALID_OPERATION])
            .and_then(|()| check_errors(gl));
        let outcome = match allocated {
            Err(errors) => Err(self.allocation_failure(MAP_OP, &errors)),
            Ok(()) => {
                gl.bind_buffer(Target::CopyRead, Some(name));
                gl.copy_to_buffer(Target::Array, offset, 0, size);
                gl.bind_buffer(Target::CopyRead, Some(&staging));
                let result = gl.read_buffer(0, into, ReadPath::Map);
                gl.bind_buffer(Target::CopyRead, None);
                self.settle_transfer(MAP_OP, result, &read_errors(gl))
            }
        };
        gl.bind_buffer(Target::Array, None);
        gl.delete_buffer(staging);
        outcome
    }

    /// 書き込みの向きの写しを GL へ書き戻してから、対応付けを解く。呼ぶスレッドは、順番も錠も持たないこと。
    ///
    /// 失敗したときは、対応付けと写しを変えない。順番が来なければ `Timeout`。
    pub(super) fn write_back(&self, handle: &BufferHandle) -> Result<(), ContractError> {
        let gl = self.enter()?;
        self.delete_doomed(&gl)?;
        self.keep_earlier_errors(UNMAP_OP, &gl)?;
        // 書き終えるまで表の錠を放さない。間にビューは貸さず、解放もされない。貸しているビューがあれば、`bytes` が拒む。
        let mut buffers = self.lock_buffers();
        self.own_buffer(&buffers, handle)?;
        let id = handle.__backend_id();
        let buffer = buffers.live.get_mut(&id).expect("a checked buffer");
        let copy = buffer.copy.as_ref().filter(|copy| copy.writes);
        if let (Some(copy), Some(name)) = (copy, &buffer.name) {
            let bytes = copy.memory.bytes()?;
            let (offset, _) = mapping_range(copy.offset, bytes.len())?;
            gl.bind_buffer(Target::CopyRead, Some(name));
            let result = gl.write_mapped_buffer(offset, bytes);
            gl.bind_buffer(Target::CopyRead, None);
            // 読む側と同じく、null の対応付けと壊れた中身は device をロストにする。どれも対応付けと写しは残る。
            self.settle_transfer(UNMAP_OP, result, &read_errors(&gl))?;
        }
        self.maps.unmap(id)?;
        buffer.copy = None;
        Ok(())
    }
}

/// 写しの範囲を GL の値にする。
fn mapping_range(offset: u64, len: usize) -> Result<(i32, i32), ContractError> {
    let len = u64::try_from(len).expect("a slice length fits in u64");
    super::super::mapping::gl_range(offset, len)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::super::super::checks::{Row, assert_calls};
    use super::super::super::encoder::Command;
    use super::super::super::simulation::{Call, GlCall, Logged, Simulation};
    use super::super::super::values::{GlValues, SAMPLE};
    use super::super::map_ops::MapCallback;
    use super::super::readback::tests::{
        ES30, Fixture, GET_SYNC, GL33, MAP, MARK, PENDING, READ_ERROR, SIGNALED, UNMAP, lost,
        one_buffer,
    };
    use super::*;

    const READ: BufferUsage = BufferUsage::MAP_READ;
    const WRITE: BufferUsage = BufferUsage::MAP_WRITE;
    const BIND: Call = Call::Gl(GlCall::BindBuffer);
    const FENCE: Call = Call::Gl(GlCall::FenceSync);

    /// `glBufferStorage` を持つと答える値。
    const OFFERED: GlValues = GlValues {
        extensions: &["GL_ARB_buffer_storage"],
        ..SAMPLE.gl
    };

    type Seen = Arc<Mutex<Vec<Result<(), ContractError>>>>;

    fn open(
        context: ContextVersion,
        simulation: Simulation,
        errors: &[u64],
    ) -> (Fixture, GlDevice) {
        Fixture::open_valued(OFFERED, context, simulation, errors)
    }

    fn map(device: &GlDevice, handle: &BufferHandle, mode: MapMode, range: (u64, u64)) -> Seen {
        let seen = Seen::default();
        let held = Arc::clone(&seen);
        let callback: MapCallback = Box::new(move |result| held.lock().unwrap().push(result));
        device.map_buffer_async(handle, mode, range.0, range.1, callback);
        seen
    }

    fn results(seen: &Seen) -> Vec<Result<(), ContractError>> {
        seen.lock().unwrap().clone()
    }

    fn is_mapped(device: &GlDevice, handle: &BufferHandle) -> bool {
        device.maps.check_not_mapped(handle.__backend_id()).is_err()
    }

    // GL-183・GL-184・GL-185
    #[test]
    fn a_write_mapping_reads_the_range_and_writes_it_back_on_unmap() {
        // 確保の 61 と、読みの一時の 62。
        let simulation = one_buffer()
            .answering(Call::Gl(GlCall::GenBuffers), &[62])
            .answering(MAP, &[5, 1])
            .answering(UNMAP, &[1, 1]);
        let (fixture, device) = open(ES30, simulation, &[0; 16]);
        let mut handle = device.allocate(24, WRITE).unwrap();
        let (seen, calls) = fixture.during(|| map(&device, &handle, MapMode::Write, (8, 16)));
        assert_eq!(results(&seen), [Ok(())]);
        assert_calls(
            &calls,
            &[
                MARK,
                READ_ERROR,
                Row::passes(Call::Gl(GlCall::GenBuffers), ""),
                Row::passes(BIND, "0x8892 62"),
                Row::passes(
                    Call::Gl(GlCall::BufferData),
                    "0x8892 size=16 undefined usage=0x88E1",
                ),
                READ_ERROR,
                Row::passes(BIND, "0x8F36 61"),
                Row::passes(
                    Call::Gl(GlCall::CopyBufferSubData),
                    "0x8F36 -> 0x8892 offset=0 size=16 from=8",
                ),
                Row::passes(BIND, "0x8F36 62"),
                Row::passes(MAP, "0 16"),
                Row::passes(UNMAP, ""),
                Row::passes(BIND, "0x8F36 0"),
                READ_ERROR,
                Row::passes(BIND, "0x8892 0"),
                Row::passes(Call::Gl(GlCall::DeleteBuffers), "62"),
            ],
        );
        let mut view = device.lend_mapped_range_mut(&mut handle, 16, 8).unwrap();
        view.slice(0, 2).unwrap().copy_from_slice(&[1, 2]).unwrap();
        // 1 バイトずつの書き口も、同じメモリへ届く。書かずに捨てた口のバイトは変わらない。
        view.iter_mut().nth(3).unwrap().write(3);
        drop(view);
        let (result, calls) = fixture.during(|| device.unmap_buffer(&mut handle));
        assert_eq!(result, Ok(()));
        // 書かなかったバイトは、読んだ値のまま戻る。
        assert_calls(
            &calls,
            &[
                MARK,
                READ_ERROR,
                Row::passes(BIND, "0x8F36 61"),
                Row::passes(MAP, "8 16 0x0052"),
                Row::passes(
                    Call::Gl(GlCall::FlushMappedBufferRange),
                    "0 16 [5, 5, 5, 5, 5, 5, 5, 5, 1, 2, 5, 3, 5, 5, 5, 5]",
                ),
                Row::passes(UNMAP, ""),
                Row::passes(BIND, "0x8F36 0"),
                READ_ERROR,
            ],
        );
        assert!(!is_mapped(&device, &handle));
    }

    // GL-183・GL-184・GL-186
    #[test]
    fn a_read_mapping_lends_a_copy_of_the_range_and_unmaps_without_gl() {
        const GET_SUB_DATA: Call = Call::Gl(GlCall::GetBufferSubData);
        for (context, answers, read) in [
            (GL33, &[(GET_SUB_DATA, 5)][..], GET_SUB_DATA),
            (ES30, &[(MAP, 5), (UNMAP, 1)][..], MAP),
        ] {
            let simulation = answers
                .iter()
                .fold(one_buffer(), |simulation, (call, value)| {
                    simulation.answering(*call, &[*value])
                });
            let (fixture, device) = open(context, simulation, &[0; 16]);
            let mut handle = device.allocate(16, READ).unwrap();
            let (seen, calls) = fixture.during(|| map(&device, &handle, MapMode::Read, (8, 8)));
            assert_eq!(results(&seen), [Ok(())]);
            assert!(calls.iter().any(|logged| logged.call == read), "{calls:?}");
            let view = device.lend_mapped_range(&handle, 8, 4).unwrap();
            assert_eq!(view[..], [5; 4]);
            drop(view);
            let (result, calls) = fixture.during(|| device.unmap_buffer(&mut handle));
            assert_eq!(result, Ok(()));
            assert_calls(&calls, &[]);
            assert!(!is_mapped(&device, &handle));
        }
    }

    #[test]
    fn an_empty_range_is_mapped_and_unmapped_without_calling_gl() {
        let (fixture, device) = open(ES30, one_buffer(), &[0; 8]);
        let mut handle = device.allocate(16, WRITE).unwrap();
        let ((), calls) = fixture.during(|| {
            let seen = map(&device, &handle, MapMode::Write, (8, 0));
            assert_eq!(results(&seen), [Ok(())]);
            let view = device.lend_mapped_range_mut(&mut handle, 8, 0).unwrap();
            assert!(view.is_empty());
            drop(view);
            device.unmap_buffer(&mut handle).unwrap();
        });
        assert_calls(&calls, &[]);
    }

    /// 8 バイトのバッファの全体を、書き込みの向きで対応付ける。
    fn written(simulation: Simulation, errors: &[u64]) -> (Fixture, GlDevice, BufferHandle) {
        let simulation = simulation.answering(Call::Gl(GlCall::GetBufferSubData), &[5]);
        let (fixture, device) = open(GL33, simulation, errors);
        let handle = device.allocate(8, WRITE).unwrap();
        let seen = map(&device, &handle, MapMode::Write, (0, 8));
        assert_eq!(results(&seen), [Ok(())]);
        (fixture, device, handle)
    }

    #[test]
    fn an_unmap_that_cannot_run_keeps_the_mapping_and_the_copy() {
        let simulation = one_buffer().answering(MAP, &[1]).answering(UNMAP, &[1]);
        let (fixture, device, mut handle) = written(simulation, &[0; 16]);
        {
            let _turn = fixture.hold_turn();
            assert_eq!(
                device.unmap_buffer(&mut handle),
                Err(ContractError::Timeout)
            );
        }
        assert!(is_mapped(&device, &handle));
        let view = device.lend_mapped_range_mut(&mut handle, 0, 8).unwrap();
        std::mem::forget(view);
        let (result, calls) = fixture.during(|| device.unmap_buffer(&mut handle));
        assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
        assert_calls(&calls, &[MARK, READ_ERROR]);
        assert!(is_mapped(&device, &handle));
    }

    #[test]
    fn a_write_back_with_a_gl_error_fails_and_can_be_tried_again() {
        let simulation = one_buffer()
            .answering(MAP, &[1, 1])
            .answering(UNMAP, &[1, 1]);
        // 確保と読みで 5 回、書き戻しの前に 1 回読む。書いた後の読みにエラーを 1 つ返す。
        let errors = [0, 0, 0, 0, 0, 0, 0x0502, 0, 0, 0, 0, 0];
        let (fixture, device, mut handle) = written(simulation, &errors);
        let mut view = device.lend_mapped_range_mut(&mut handle, 0, 8).unwrap();
        view.copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
        drop(view);
        let expected = ContractError::BackendFailure {
            op: "unmap",
            backend: BACKEND,
            detail: "GL_INVALID_OPERATION".to_owned(),
        };
        // 模擬の書き込みは、渡されたバイトを flush の記録の引数に残す。
        let flush = Call::Gl(GlCall::FlushMappedBufferRange);
        let flushed = |calls: &[Logged]| -> Vec<String> {
            let flushes = calls.iter().filter(|logged| logged.call == flush);
            flushes.map(|logged| logged.args.clone()).collect()
        };
        let bytes = ["0 8 [1, 2, 3, 4, 5, 6, 7, 8]"];
        let (result, calls) = fixture.during(|| device.unmap_buffer(&mut handle));
        assert_eq!(result, Err(expected));
        assert_eq!(flushed(&calls), bytes);
        assert!(is_mapped(&device, &handle));
        let (result, calls) = fixture.during(|| device.unmap_buffer(&mut handle));
        assert_eq!(result, Ok(()));
        assert_eq!(flushed(&calls), bytes);
        assert!(!is_mapped(&device, &handle));
    }

    #[test]
    fn a_corrupted_write_back_loses_the_device_and_keeps_the_mapping() {
        let simulation = one_buffer().answering(MAP, &[1]).answering(UNMAP, &[0]);
        let (fixture, device, mut handle) = written(simulation, &[0; 16]);
        let result = device.unmap_buffer(&mut handle);
        assert_eq!(result, Err(lost(&device)));
        assert!(is_mapped(&device, &handle));
        let (result, calls) = fixture.during(|| device.unmap_buffer(&mut handle));
        assert_eq!(result, Err(lost(&device)));
        assert_calls(&calls, &[]);
    }

    #[test]
    fn a_null_map_in_the_write_back_loses_the_device_and_keeps_the_mapping() {
        // 書き戻しの対応付けは、エラーを残さずに null を返す。
        let simulation = one_buffer().answering(MAP, &[0]);
        let (fixture, device, mut handle) = written(simulation, &[0; 16]);
        let (result, calls) = fixture.during(|| device.unmap_buffer(&mut handle));
        assert_eq!(result, Err(lost(&device)));
        let flush = Call::Gl(GlCall::FlushMappedBufferRange);
        assert!(calls.iter().all(|logged| logged.call != flush), "{calls:?}");
        assert!(is_mapped(&device, &handle));
    }

    #[test]
    fn a_copy_freed_with_a_lent_view_is_kept_until_the_view_returns() {
        const DELETE: Call = Call::Gl(GlCall::DeleteBuffers);
        let simulation = one_buffer().answering(MAP, &[5]).answering(UNMAP, &[1]);
        let (fixture, device) = open(ES30, simulation, &[0; 16]);
        let handle = device.allocate(16, READ).unwrap();
        // 借用の規則で、ビューを持つハンドルは手放せないので、同じ番号のハンドルをもう 1 つ作る。
        let other = BufferHandle::__backend_new(
            device.generation(),
            handle.__backend_id(),
            device.id,
            16,
            handle.usage(),
        );
        assert_eq!(
            results(&map(&device, &handle, MapMode::Read, (8, 8))),
            [Ok(())]
        );
        let view = device.lend_mapped_range(&handle, 8, 8).unwrap();
        let ((), calls) = fixture.during(|| device.free(other));
        assert!(
            calls.iter().all(|logged| logged.call != DELETE),
            "{calls:?}"
        );
        assert_eq!(device.pending_release_count(), Some(1));
        assert_eq!(view[..], [5; 8]);
        drop(view);
        let ((), calls) = fixture.during(|| {
            let gl = device.enter().unwrap();
            device.delete_doomed(&gl).unwrap();
        });
        let deleted = calls.iter().filter(|logged| logged.call == DELETE).count();
        assert_eq!(deleted, 1, "{calls:?}");
        assert_eq!(device.pending_release_count(), Some(0));
    }

    #[test]
    fn dropping_a_device_with_a_forgotten_view_of_a_copy_does_not_panic() {
        let simulation = one_buffer().answering(MAP, &[5]).answering(UNMAP, &[1]);
        let (_fixture, device) = open(ES30, simulation, &[0; 16]);
        let handle = device.allocate(16, READ).unwrap();
        assert_eq!(
            results(&map(&device, &handle, MapMode::Read, (8, 8))),
            [Ok(())]
        );
        std::mem::forget(device.lend_mapped_range(&handle, 8, 8).unwrap());
        drop(device);
    }

    #[test]
    fn freeing_a_write_mapped_buffer_writes_nothing_back() {
        let (fixture, device, handle) = written(one_buffer(), &[0; 16]);
        let id = handle.__backend_id();
        let ((), calls) = fixture.during(|| device.free(handle));
        assert!(calls.iter().all(|logged| logged.call != MAP), "{calls:?}");
        assert_eq!(device.maps.check_not_mapped(id), Ok(()));
        assert_eq!(device.pending_release_count(), Some(0));
    }

    #[test]
    fn a_callback_delivered_by_a_queue_operation_can_write_a_copy_back() {
        const GET_SUB_DATA: Call = Call::Gl(GlCall::GetBufferSubData);
        let simulation = one_buffer()
            .answering(Call::Gl(GlCall::GenBuffers), &[63])
            .answering(GET_SUB_DATA, &[5, 5])
            .answering(MAP, &[1])
            .answering(UNMAP, &[1])
            .answering(FENCE, &[81])
            .answering(GET_SYNC, &[PENDING, SIGNALED]);
        let (fixture, device) = open(GL33, simulation, &[0; 32]);
        let mut mapped = device.allocate(8, WRITE).unwrap();
        let busy = device.allocate(8, READ).unwrap();
        let first = map(&device, &mapped, MapMode::Write, (0, 8));
        assert_eq!(results(&first), [Ok(())]);
        let encoder = device.create_encoder();
        let command = Command::BindBuffer(busy.__backend_id());
        device
            .encoders
            .record(encoder.__backend_id(), command)
            .unwrap();
        let token = device.submit_recorded(vec![encoder], &[], &[]).unwrap();
        let device = Arc::new(device);
        let inner = Arc::clone(&device);
        let seen: Seen = Seen::default();
        let held = Arc::clone(&seen);
        let callback: MapCallback = Box::new(move |_| {
            held.lock().unwrap().push(inner.unmap_buffer(&mut mapped));
        });
        device.map_buffer_async(&busy, MapMode::Read, 0, 8, callback);
        assert_eq!(results(&seen), []);
        let ((), calls) = fixture.during(|| {
            device.poll(token);
        });
        assert_eq!(results(&seen), [Ok(())]);
        let flush = Call::Gl(GlCall::FlushMappedBufferRange);
        assert!(calls.iter().any(|logged| logged.call == flush), "{calls:?}");
    }

    #[test]
    fn a_failed_read_leaves_the_buffer_unmapped_and_it_can_be_mapped_again() {
        let simulation = one_buffer()
            .answering(Call::Gl(GlCall::GenBuffers), &[62, 62])
            .answering(MAP, &[5, 5])
            .answering(UNMAP, &[1, 1]);
        // 確保と読みの前で 5 回読む。一時のバッファからの読みにエラーを 1 つ返す。
        let errors = [0, 0, 0, 0, 0, 0x0502, 0, 0, 0, 0, 0, 0];
        let (fixture, device) = open(ES30, simulation, &errors);
        let handle = device.allocate(8, WRITE).unwrap();
        let (seen, calls) = fixture.during(|| map(&device, &handle, MapMode::Write, (0, 8)));
        assert!(
            matches!(
                results(&seen)[..],
                [Err(ContractError::BackendFailure { .. })]
            ),
            "{:?}",
            results(&seen)
        );
        assert!(!is_mapped(&device, &handle));
        let delete = Call::Gl(GlCall::DeleteBuffers);
        assert!(
            calls.iter().any(|logged| logged.call == delete),
            "{calls:?}"
        );
        let seen = map(&device, &handle, MapMode::Write, (0, 8));
        assert_eq!(results(&seen), [Ok(())]);
    }

    #[test]
    fn a_waiting_mapping_makes_the_copy_after_the_submission() {
        let simulation = one_buffer()
            .answering(Call::Gl(GlCall::GetBufferSubData), &[5])
            .answering(FENCE, &[81])
            .answering(GET_SYNC, &[PENDING, SIGNALED]);
        let (_fixture, device) = open(GL33, simulation, &[0; 16]);
        let handle = device.allocate(8, READ).unwrap();
        let encoder = device.create_encoder();
        let command = Command::BindBuffer(handle.__backend_id());
        device
            .encoders
            .record(encoder.__backend_id(), command)
            .unwrap();
        let token = device.submit_recorded(vec![encoder], &[], &[]).unwrap();
        let seen = map(&device, &handle, MapMode::Read, (0, 8));
        assert!(device.drive_maps().is_none());
        assert_eq!(results(&seen), []);
        device.poll(token);
        assert_eq!(results(&seen), [Ok(())]);
        let view = device.lend_mapped_range(&handle, 0, 8).unwrap();
        assert_eq!(view[..], [5; 8]);
    }
}
