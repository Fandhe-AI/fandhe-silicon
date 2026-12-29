//! GL の device の対応付けの待ちと解除、CPU 側のメモリの持ち方（TASK-2648 のポインタ）。
//!
//! `map_buffer_async`・`unmap_buffer` は `MemoryOps` の `map_async`・`unmap` の本体。CPU に貸すのは、CPU 側のメモリか、
//! 対応付けた範囲の写し（子の `map_copy`）だけ。そのメモリは `HostMemory` の口からしか触れず、ビューを貸している間は参照を作れない。
//! GL の buffer を持つバッファの対応付けは、呼んだ時点の投入が終わった後に読み戻してから成功にする。読み戻すのは、CPU 側の
//! メモリも持つバッファでは全体、GL の buffer だけのバッファでは対応付けた範囲。
//! GL は完了を自分から知らせないので、待ちは `CommandQueue` の操作の中で配る。callback は、錠も順番も持たずに呼ぶ。

#![forbid(unsafe_code)]

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};

use fandhe_silicon_core::memory::{
    UsageRole, validate_buffer_range, validate_map_alignment, validate_usage_for_role,
};

use super::super::mapping::gl_range;
use super::submission::run_callbacks;
use super::*;

const OP: &str = "map_async";

/// 対応付けの結果の通知先。
pub(super) type MapCallback = Box<dyn FnOnce(Result<(), ContractError>) + Send>;

/// 通知していない対応付け 1 件。
pub(super) struct MapWait {
    pub(super) buffer: u64,
    pub(super) ticket: u64,
    pub(super) mode: MapMode,
    pub(super) offset: u64,
    pub(super) len: u64,
    /// 呼んだ時点で、バッファを使う命令を送っていた最後の投入。無ければ 0。
    pub(super) last_use: u64,
    /// 呼んだ時点で、バッファを使う投入のうち完了を確かめていなかったもの。どれが失敗しても、対応付けは失敗にする。
    uses: Vec<u64>,
    callback: MapCallback,
}

/// callback の panic の中身。
pub(super) type Payload = Box<dyn Any + Send>;

/// 通知先を 1 つ呼び、panic は `first` に控える。2 つ目以降の中身は落とさない。
fn call(first: &mut Option<Payload>, callback: MapCallback, result: Result<(), ContractError>) {
    if let Err(payload) = catch_unwind(AssertUnwindSafe(|| callback(result))) {
        match first {
            None => *first = Some(payload),
            // 落とすと、もう一度 panic しうる。
            Some(_) => std::mem::forget(payload),
        }
    }
}

/// 通知先を順に呼び、最初の panic の中身を返す。錠も順番も持たずに呼ぶこと。
pub(super) fn run_maps(ready: Vec<(MapCallback, Result<(), ContractError>)>) -> Option<Payload> {
    let mut first = None;
    for (callback, result) in ready {
        call(&mut first, callback, result);
    }
    first
}

/// 対応付けるバッファが持てる用途の全部。
fn mappable() -> BufferUsage {
    BufferUsage::MAP_READ | BufferUsage::MAP_WRITE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
}

/// callback の panic を呼び手へ渡す。巻き戻しの最中に呼ばれたときは、渡さずに捨てる。
pub(super) fn rethrow(first: Option<Payload>) {
    run_callbacks(first, Vec::new());
}

pub(super) fn cancelled() -> ContractError {
    ContractError::InvalidArgument("map_async was cancelled before it completed".to_owned())
}

impl GlDevice {
    fn lock_map_waits(&self) -> MutexGuard<'_, Vec<MapWait>> {
        self.map_waits
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// 条件に合う待ちを、預かった順に外す。
    fn take_map_waits(&self, ready: impl Fn(&MapWait) -> bool) -> Vec<MapWait> {
        self.lock_map_waits()
            .extract_if(.., |wait| ready(wait))
            .collect()
    }

    /// 対応付けがまだ待ちの間で `unfinished` も真なら、待ちを一覧に預ける。預けないときは返す。
    ///
    /// 照らしと追加を一覧の錠の中で行う。解除と解放は、台帳の項目を消してから一覧を見るので、ここで消えたことを知るか、
    /// 預けた待ちを取り消すかのどちらかになる。完了を確かめた番号も同じ錠の中で読むので、その後の配りは預けた待ちを見る。
    fn keep_waiting(&self, wait: MapWait, unfinished: impl FnOnce() -> bool) -> Option<MapWait> {
        let mut waits = self.lock_map_waits();
        if self.maps.is_waiting(wait.buffer, wait.ticket) && unfinished() {
            waits.push(wait);
            return None;
        }
        Some(wait)
    }

    /// `handle` が指す、この device が持つバッファ。
    ///
    /// 別の device のハンドルは `DeviceMismatch`。表に無いか、記録と合わないハンドルは `InvalidArgument`。
    pub(super) fn own_buffer<'a>(
        &self,
        buffers: &'a Buffers,
        handle: &BufferHandle,
    ) -> Result<&'a LiveBuffer, ContractError> {
        if handle.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        let buffer = self.lookup(buffers, handle)?;
        if handle.size() != buffer.byte_len {
            return Err(ContractError::InvalidArgument(
                "buffer handle size does not match the buffer length".to_owned(),
            ));
        }
        Ok(buffer)
    }

    /// `MemoryOps::map_async` の本体。`callback` を 1 回だけ呼ぶ。
    ///
    /// 照らしで拒むときと、待つ投入が無いときは、この呼び出しの中で呼ぶ。待つ投入があれば預かる。
    /// 読み戻しの順番が上限まで来なければ `Timeout` で、対応付けは残らない。呼ぶスレッドは、順番を持たないこと。
    pub(super) fn map_buffer_async(
        &self,
        handle: &BufferHandle,
        mode: MapMode,
        offset: u64,
        len: u64,
        callback: MapCallback,
    ) {
        let wait = match self.begin_map(handle, mode, offset, len) {
            Ok((ticket, last_use, uses)) => MapWait {
                buffer: handle.__backend_id(),
                ticket,
                mode,
                offset,
                len,
                last_use,
                uses,
                callback,
            },
            Err(error) => return rethrow(run_maps(vec![(callback, Err(error))])),
        };
        let last_use = wait.last_use;
        let unfinished = || last_use > self.confirmed_submission();
        let Some(wait) = self.keep_waiting(wait, unfinished) else {
            return;
        };
        let result = self.settle_map(&wait, || self.enter());
        let mut first = None;
        self.conclude_map(&mut first, wait, result);
        rethrow(first);
    }

    /// 引数と状態を照らして、待ちの状態を作る。返すのは、対応付けの番号、待つ投入の番号、失敗を見る投入の番号。
    fn begin_map(
        &self,
        handle: &BufferHandle,
        mode: MapMode,
        offset: u64,
        len: u64,
    ) -> Result<(u64, u64, Vec<u64>), ContractError> {
        self.check_not_lost()?;
        // 投入の表の錠は、バッファの表の錠の外で取る。
        let confirmed = self.confirmed_submission();
        // 照らしから登録まで表の錠を放さない。間に投入も解放も入らない。
        let buffers = self.lock_buffers();
        let buffer = self.own_buffer(&buffers, handle)?;
        let role = match mode {
            MapMode::Read => UsageRole::MapRead,
            MapMode::Write => UsageRole::MapWrite,
        };
        validate_usage_for_role(buffer.usage, role)?;
        // 問合せの解決先は、呼び出し側が完了を確かめるまで CPU に渡さない。
        buffers.resolves.check_host_access(handle.__backend_id())?;
        // 対応付けと転送のほかの用途を含むバッファは、context の種類に依らず対応付けない。確保では拒まない。
        if !mappable().contains(buffer.usage) {
            return Err(unsupported(OP));
        }
        validate_buffer_range(offset, len, buffer.byte_len)?;
        validate_map_alignment(offset, len)?;
        gl_range(offset, len)?;
        let ticket = self.maps.begin(handle.__backend_id(), mode, offset, len)?;
        let uses = buffer.uses.iter().copied().filter(|&n| n > confirmed);
        Ok((ticket, buffer.last_use, uses.collect()))
    }

    /// 投入を待ち終えた対応付けの結果を決める。`enter` は、読み戻すときだけ呼ぶ。
    ///
    /// `Timeout` は、順番を得られず、何も決めていないことを表す。
    fn settle_map<'c>(
        &self,
        wait: &MapWait,
        enter: impl FnOnce() -> Result<Entered<'c>, ContractError>,
    ) -> Result<(), ContractError> {
        self.check_not_lost()?;
        if !self.maps.is_waiting(wait.buffer, wait.ticket) {
            return Err(cancelled());
        }
        let failure = {
            let submissions = self.lock_submissions();
            let mut used = wait.uses.iter().chain([&wait.last_use]);
            used.find_map(|&number| submissions.failure(number))
        };
        if let Some(detail) = failure {
            return Err(ContractError::BackendFailure {
                op: OP,
                backend: BACKEND,
                detail,
            });
        }
        let held = {
            let buffers = self.lock_buffers();
            let buffer = buffers.live.get(&wait.buffer);
            buffer.map(|buffer| (buffer.name.is_some(), buffer.memory.is_some()))
        };
        // GL の buffer だけなら、範囲の写しを作る。両方を持てば、全体を CPU 側のメモリに読み戻す。
        if held == Some((true, false)) {
            return self.complete_with_copy(wait, enter);
        }
        if held == Some((true, true)) {
            let gl = enter()?;
            self.delete_doomed(&gl)?;
            self.read_in_turn(&gl, OP, wait.buffer, wait.last_use, |_| ())?;
        }
        if !self.maps.complete(wait.buffer, wait.ticket) {
            return Err(cancelled());
        }
        Ok(())
    }

    /// 成功でない対応付けを取り下げてから、通知する。
    fn conclude_map(
        &self,
        first: &mut Option<Payload>,
        wait: MapWait,
        result: Result<(), ContractError>,
    ) {
        if result.is_err() {
            self.maps.abort(wait.buffer, wait.ticket);
        }
        call(first, wait.callback, result);
    }

    /// 待つ投入の結果が決まった対応付けを配る。GPU の完了も順番も待たない。錠も順番も持たずに呼ぶこと。
    ///
    /// 対象は番号で控えて、一覧から 1 件ずつ外して配る。まだ配っていない待ちは一覧に残るので、先の callback の中の解除と解放は、
    /// 一覧にある待ちを取り消し、戻る前に通知する。結果を決めている最中で一覧に無い待ちは、決めている側が通知する。戻り値は、最初の panic の中身。
    pub(super) fn drive_maps(&self) -> Option<Payload> {
        let mut first = None;
        if self.lock_map_waits().is_empty() {
            return first;
        }
        self.confirm_now();
        let lost = self.check_not_lost().is_err();
        let confirmed = self.confirmed_submission();
        let due: Vec<u64> = self
            .lock_map_waits()
            .iter()
            .filter(|wait| lost || wait.last_use <= confirmed)
            .map(|wait| wait.ticket)
            .collect();
        for ticket in due {
            // 無ければ、先の callback かほかのスレッドが取り消したか、配った。
            let Some(wait) = self.take_map_waits(|wait| wait.ticket == ticket).pop() else {
                continue;
            };
            let now = || self.entered(self.part.context.try_enter_now());
            match self.settle_map(&wait, now) {
                // 順番が空いていない。次の操作で配る。
                Err(ContractError::Timeout) => {
                    if let Some(wait) = self.keep_waiting(wait, || true) {
                        self.conclude_map(&mut first, wait, Err(cancelled()));
                    }
                }
                result => self.conclude_map(&mut first, wait, result),
            }
        }
        first
    }

    /// 順番が空いていれば、投入の完了を確かめる。
    fn confirm_now(&self) {
        if let Ok(gl) = self.entered(self.part.context.try_enter_now()) {
            // ロストは、呼び手が印で見る。
            drop(self.delete_doomed(&gl));
        }
    }

    /// device を落とすときに、待ちを全部外して結果を決める。決められないものは `DeviceLost`。通知は呼び手がする。
    pub(super) fn take_all_maps(&self) -> Vec<(MapCallback, Result<(), ContractError>)> {
        if self.lock_map_waits().is_empty() {
            return Vec::new();
        }
        self.confirm_now();
        let confirmed = self.confirmed_submission();
        let lost = || ContractError::DeviceLost {
            generation: self.generation(),
        };
        self.take_map_waits(|_| true)
            .into_iter()
            .map(|wait| {
                let result = if wait.last_use > confirmed {
                    Err(lost())
                } else {
                    let now = || self.entered(self.part.context.try_enter_now());
                    match self.settle_map(&wait, now) {
                        Err(ContractError::Timeout) => Err(lost()),
                        result => result,
                    }
                };
                if result.is_err() {
                    self.maps.abort(wait.buffer, wait.ticket);
                }
                (wait.callback, result)
            })
            .collect()
    }

    /// バッファの待ちを外し、取り消しとして通知する形にする。解除と解放が使う。
    pub(super) fn cancel_maps(&self, buffer: u64) -> Vec<(MapCallback, Result<(), ContractError>)> {
        self.take_map_waits(|wait| wait.buffer == buffer)
            .into_iter()
            .map(|wait| (wait.callback, Err(cancelled())))
            .collect()
    }

    /// `MemoryOps::unmap` の本体。GL を呼ぶのは、書き込みの向きの写しを持つバッファを書き戻すときだけ。
    ///
    /// 待ちの間なら取り消し、callback に `InvalidArgument` を渡す。待ちが一覧にあれば、渡してから戻る。ほかのスレッドが結果を
    /// 決めている最中なら、通知はそのスレッドがする（どちらも 1 回だけ）。対応付けていなければ何もしない。
    /// ビューが戻っていなければ `InvalidArgument` で、対応付けは変わらない。書き戻しに失敗したときは、その失敗を返し、
    /// 対応付けと写しを残す。呼ぶスレッドは、順番を持たないこと。
    pub(super) fn unmap_buffer(&self, handle: &mut BufferHandle) -> Result<(), ContractError> {
        self.check_not_lost()?;
        let cancelled = {
            let mut buffers = self.lock_buffers();
            self.own_buffer(&buffers, handle)?;
            let id = handle.__backend_id();
            let buffer = buffers.live.get_mut(&id);
            if buffer
                .as_ref()
                .and_then(|buffer| buffer.copy.as_ref())
                .is_some_and(|copy| copy.writes && !copy.memory.is_empty())
            {
                drop(buffers);
                return self.write_back(handle);
            }
            self.maps.unmap(id)?;
            if let Some(buffer) = buffer {
                buffer.copy = None;
            }
            self.cancel_maps(id)
        };
        rethrow(run_maps(cancelled));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::super::super::checks::{Row, assert_calls};
    use super::super::super::encoder::Command;
    use super::super::super::simulation::{Call, GlCall};
    use super::super::readback::tests::{
        BIND_61, ES30, Fixture, GET_SYNC, GL33, MAP, MARK, PENDING, READ_ERROR, SIGNALED, UNBIND,
        UNMAP, lost, no_buffer, one_buffer, submit_using,
    };
    use super::*;

    const GET_SUB_DATA: Call = Call::Gl(GlCall::GetBufferSubData);
    const FENCE: Call = Call::Gl(GlCall::FenceSync);
    const READ: BufferUsage = BufferUsage::MAP_READ;
    const WRITE: BufferUsage = BufferUsage::MAP_WRITE;

    /// 届いた結果を、届いた順に持つ。
    type Seen = Arc<Mutex<Vec<Result<(), ContractError>>>>;

    fn map(device: &GlDevice, handle: &BufferHandle, mode: MapMode, seen: &Seen) {
        let seen = Arc::clone(seen);
        let callback: MapCallback = Box::new(move |result| seen.lock().unwrap().push(result));
        device.map_buffer_async(handle, mode, 0, 4, callback);
    }

    fn results(seen: &Seen) -> Vec<Result<(), ContractError>> {
        seen.lock().unwrap().clone()
    }

    fn refused(result: &Result<(), ContractError>) -> bool {
        matches!(result, Err(ContractError::InvalidArgument(_)))
    }

    /// バッファの CPU 側のメモリの中身。
    fn memory(device: &GlDevice, handle: &BufferHandle) -> Vec<u8> {
        let buffers = device.lock_buffers();
        let live = &buffers.live[&handle.__backend_id()];
        let memory = live.memory.as_ref().unwrap();
        memory.bytes().unwrap().to_vec()
    }

    // GL-183・GL-184・GL-185・GL-186
    #[test]
    fn a_buffer_without_a_gl_name_is_mapped_and_unmapped_without_calling_gl() {
        let (fixture, device) = Fixture::open(ES30, no_buffer(), &[]);
        let mut handle = device.allocate(4, WRITE | READ).unwrap();
        for mode in [MapMode::Read, MapMode::Write] {
            let seen = Seen::default();
            let ((), calls) = fixture.during(|| {
                map(&device, &handle, mode, &seen);
                assert_eq!(results(&seen), [Ok(())]);
                assert_eq!(device.unmap_buffer(&mut handle), Ok(()));
                assert_eq!(device.unmap_buffer(&mut handle), Ok(()));
            });
            assert_calls(&calls, &[]);
        }
        fixture.assert_all_used();
    }

    // GL-180・GL-183・GL-184
    #[test]
    fn a_read_mapping_of_a_gl_buffer_reads_the_whole_buffer_back() {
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
            let mut handle = device.allocate(4, READ).unwrap();
            let seen = Seen::default();
            let ((), calls) = fixture.during(|| map(&device, &handle, MapMode::Read, &seen));
            let mut expected = vec![MARK, READ_ERROR, BIND_61];
            expected.extend(read);
            expected.extend([UNBIND, READ_ERROR]);
            assert_calls(&calls, &expected);
            assert_eq!(results(&seen), [Ok(())]);
            assert_eq!(memory(&device, &handle), [5; 4]);
            let ((), calls) = fixture.during(|| device.unmap_buffer(&mut handle).unwrap());
            assert_calls(&calls, &[]);
            fixture.assert_all_used();
        }
    }

    // GL-190
    #[test]
    fn refused_mappings_call_no_gl_function_and_keep_the_state() {
        let (fixture, device) = Fixture::open(ES30, no_buffer(), &[]);
        let readable = device.allocate(4, WRITE).unwrap();
        let seen = Seen::default();
        let ((), calls) = fixture.during(|| {
            // 向きに要る用途が無い。
            map(&device, &readable, MapMode::Read, &seen);
            for (offset, len) in [(0, 8), (4, 0), (0, 2)] {
                let inner = Arc::clone(&seen);
                let callback = Box::new(move |result| inner.lock().unwrap().push(result));
                device.map_buffer_async(&readable, MapMode::Write, offset, len, callback);
            }
        });
        assert_calls(&calls, &[]);
        let seen_now = results(&seen);
        assert_eq!(seen_now.len(), 4);
        assert!(seen_now.iter().all(refused), "{seen_now:?}");
        // 対応付け中に重ねて呼んでも拒み、先の対応付けは残る。
        let seen = Seen::default();
        map(&device, &readable, MapMode::Write, &seen);
        map(&device, &readable, MapMode::Write, &seen);
        assert_eq!(results(&seen)[0], Ok(()));
        assert!(refused(&results(&seen)[1]));
        assert!(
            device
                .maps
                .check_not_mapped(readable.__backend_id())
                .is_err()
        );
    }

    // GL-331
    #[test]
    fn a_mapping_range_beyond_the_gl_size_type_calls_no_gl_function() {
        const BEYOND: u64 = 1 << 31;
        let (fixture, device) = Fixture::open(ES30, no_buffer(), &[]);
        let handle = device.allocate(4, WRITE).unwrap();
        // 確保は GL の大きさの型に収まる長さだけを受けるので、超える範囲はバッファの外でもある。
        let (result, calls) = fixture.during(|| device.allocate(BEYOND, WRITE));
        assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
        assert_calls(&calls, &[]);
        for (offset, len) in [(BEYOND, 4), (0, BEYOND)] {
            let seen = Seen::default();
            let held = Arc::clone(&seen);
            let callback = Box::new(move |result| held.lock().unwrap().push(result));
            let ((), calls) = fixture.during(|| {
                device.map_buffer_async(&handle, MapMode::Write, offset, len, callback);
            });
            assert_calls(&calls, &[]);
            let end = offset + len;
            let expected = ContractError::InvalidArgument(format!(
                "buffer range end ({end}) exceeds allocation length (4)"
            ));
            assert_eq!(results(&seen), [Err(expected)]);
            assert!(device.maps.check_not_mapped(handle.__backend_id()).is_ok());
        }
    }

    #[test]
    fn a_handle_of_another_device_is_a_mismatch() {
        let (_fixture, device) = Fixture::open(ES30, no_buffer(), &[]);
        let (_other_fixture, other) = Fixture::open(ES30, no_buffer(), &[]);
        let mut handle = other.allocate(4, WRITE).unwrap();
        let seen = Seen::default();
        map(&device, &handle, MapMode::Write, &seen);
        assert_eq!(results(&seen), [Err(ContractError::DeviceMismatch)]);
        assert_eq!(
            device.unmap_buffer(&mut handle),
            Err(ContractError::DeviceMismatch)
        );
    }

    /// 1 つの投入がバッファを使っている device。投入の sync は、`signals` の順に答える。
    fn busy(signals: &[u64], errors: &[u64]) -> (Fixture, GlDevice, BufferHandle, SubmitToken) {
        let simulation = no_buffer()
            .answering(FENCE, &[81])
            .answering(GET_SYNC, signals);
        let (fixture, device) = Fixture::open(ES30, simulation, errors);
        let handle = device.allocate(4, WRITE).unwrap();
        let token = submit_using(&device, &handle);
        (fixture, device, handle, token)
    }

    #[test]
    fn a_mapping_waits_for_the_submission_and_is_delivered_by_a_queue_operation() {
        let (fixture, device, handle, token) = busy(&[PENDING, SIGNALED], &[0, 0]);
        let seen = Seen::default();
        map(&device, &handle, MapMode::Write, &seen);
        assert_eq!(results(&seen), []);
        assert!(device.drive_maps().is_none());
        assert_eq!(results(&seen), [], "the submission has not finished");
        device.poll(token);
        assert_eq!(results(&seen), [Ok(())]);
        fixture.assert_all_used();
    }

    #[test]
    fn a_waiting_or_mapped_buffer_is_not_submitted() {
        let (fixture, device, mut handle, _) = busy(&[PENDING, PENDING], &[0]);
        let seen = Seen::default();
        map(&device, &handle, MapMode::Write, &seen);
        let refused_submit = |device: &GlDevice, handle: &BufferHandle| {
            let encoder = device.create_encoder();
            let command = Command::BindBuffer(handle.__backend_id());
            device
                .encoders
                .record(encoder.__backend_id(), command)
                .unwrap();
            let result = device.submit_recorded(vec![encoder], &[], &[]);
            matches!(result, Err(ContractError::InvalidArgument(_)))
        };
        assert!(refused_submit(&device, &handle));
        // 待ちの間の解除は、取り消しを通知する。
        assert_eq!(device.unmap_buffer(&mut handle), Ok(()));
        assert_eq!(results(&seen).len(), 1);
        assert!(refused(&results(&seen)[0]));
        let ((), calls) = fixture.during(|| assert!(device.drive_maps().is_none()));
        assert_calls(&calls, &[]);
    }

    #[test]
    fn freeing_a_waiting_buffer_cancels_the_mapping() {
        let (fixture, device, handle, _) = busy(&[PENDING], &[0]);
        let seen = Seen::default();
        map(&device, &handle, MapMode::Write, &seen);
        let id = handle.__backend_id();
        device.free(handle);
        assert_eq!(device.maps.check_not_mapped(id), Ok(()));
        assert_eq!(results(&seen).len(), 1);
        assert!(refused(&results(&seen)[0]));
        fixture.assert_all_used();
    }

    #[test]
    fn a_failed_submission_fails_the_mapping_and_leaves_the_buffer_unmapped() {
        let (fixture, device, handle, token) = {
            let simulation = no_buffer()
                .answering(FENCE, &[81])
                .answering(GET_SYNC, &[SIGNALED]);
            // 投入の後に読むエラーで、投入を失敗にする。
            let (fixture, device) = Fixture::open(ES30, simulation, &[0x0502, 0, 0]);
            let handle = device.allocate(4, WRITE).unwrap();
            let token = submit_using(&device, &handle);
            (fixture, device, handle, token)
        };
        let seen = Seen::default();
        map(&device, &handle, MapMode::Write, &seen);
        device.poll(token);
        let expected = ContractError::BackendFailure {
            op: "map_async",
            backend: BACKEND,
            detail: "GL_INVALID_OPERATION".to_owned(),
        };
        assert_eq!(results(&seen), [Err(expected)]);
        assert_eq!(device.maps.check_not_mapped(handle.__backend_id()), Ok(()));
        fixture.assert_all_used();
    }

    #[test]
    fn a_failure_of_an_earlier_unfinished_submission_fails_the_mapping() {
        let simulation = no_buffer()
            .answering(FENCE, &[81, 82])
            .answering(GET_SYNC, &[PENDING, SIGNALED, SIGNALED]);
        // 1 つ目の投入の後に読むエラーで、1 つ目だけを失敗にする。
        let (_fixture, device) = Fixture::open(ES30, simulation, &[0x0502, 0, 0, 0, 0]);
        let handle = device.allocate(4, WRITE).unwrap();
        let first = submit_using(&device, &handle);
        let second = submit_using(&device, &handle);
        let seen = Seen::default();
        map(&device, &handle, MapMode::Write, &seen);
        device.poll(second);
        device.poll(second);
        assert_eq!(
            device.submission_state(first),
            CompletionStateEx::RuntimeError
        );
        assert_eq!(device.submission_state(second), CompletionStateEx::Complete);
        let expected = ContractError::BackendFailure {
            op: "map_async",
            backend: BACKEND,
            detail: "GL_INVALID_OPERATION".to_owned(),
        };
        assert_eq!(results(&seen), [Err(expected)]);
    }

    #[test]
    fn a_mapping_after_one_failed_by_an_earlier_submission_succeeds() {
        let simulation = no_buffer()
            .answering(FENCE, &[81, 82])
            .answering(GET_SYNC, &[PENDING, SIGNALED, SIGNALED]);
        // 1 つ目の投入の後に読むエラーで、1 つ目だけを失敗にする。
        let (_fixture, device) = Fixture::open(ES30, simulation, &[0x0502, 0, 0, 0, 0]);
        let handle = device.allocate(4, WRITE).unwrap();
        submit_using(&device, &handle);
        let second = submit_using(&device, &handle);
        let seen = Seen::default();
        map(&device, &handle, MapMode::Write, &seen);
        device.poll(second);
        device.poll(second);
        map(&device, &handle, MapMode::Write, &seen);
        let results = results(&seen);
        assert!(matches!(
            results.as_slice(),
            [Err(ContractError::BackendFailure { .. }), Ok(())]
        ));
    }

    #[test]
    fn a_failed_last_submission_confirmed_before_the_call_fails_the_mapping() {
        let simulation = no_buffer()
            .answering(FENCE, &[81])
            .answering(GET_SYNC, &[SIGNALED, SIGNALED]);
        let (_fixture, device) = Fixture::open(ES30, simulation, &[0x0502, 0, 0, 0]);
        let handle = device.allocate(4, WRITE).unwrap();
        let token = submit_using(&device, &handle);
        device.poll(token);
        assert_eq!(device.confirmed_submission(), token.sequence);
        let seen = Seen::default();
        map(&device, &handle, MapMode::Write, &seen);
        let expected = ContractError::BackendFailure {
            op: "map_async",
            backend: BACKEND,
            detail: "GL_INVALID_OPERATION".to_owned(),
        };
        assert_eq!(results(&seen), [Err(expected)]);
    }

    #[test]
    fn a_lost_device_delivers_the_waiting_mapping_as_lost() {
        let (fixture, device, handle, token) = busy(&[PENDING], &[0]);
        let seen = Seen::default();
        map(&device, &handle, MapMode::Write, &seen);
        device.lose();
        device.poll(token);
        assert_eq!(results(&seen), [Err(lost(&device))]);
        // ロストの後の呼び出しは、その場で拒む。
        let ((), calls) = fixture.during(|| map(&device, &handle, MapMode::Write, &seen));
        assert_calls(&calls, &[]);
        assert_eq!(results(&seen)[1], Err(lost(&device)));
    }

    #[test]
    fn dropping_the_device_delivers_the_waiting_mapping_once() {
        let (_fixture, device, handle, _) = busy(&[PENDING, PENDING], &[0]);
        let seen = Seen::default();
        map(&device, &handle, MapMode::Write, &seen);
        let expected = lost(&device);
        let generation = match expected {
            ContractError::DeviceLost { generation } => generation,
            _ => unreachable!(),
        };
        drop(device);
        assert_eq!(
            results(&seen),
            [Err(ContractError::DeviceLost { generation })]
        );
    }

    #[test]
    fn dropping_the_device_delivers_a_finished_mapping_as_its_result() {
        let (_fixture, device, handle, _) = busy(&[SIGNALED, SIGNALED], &[0, 0, 0, 0]);
        let seen = Seen::default();
        map(&device, &handle, MapMode::Write, &seen);
        assert_eq!(results(&seen), []);
        drop(device);
        assert_eq!(results(&seen), [Ok(())]);
    }

    #[test]
    fn a_busy_turn_leaves_the_mapping_undecided() {
        // 待つ投入が無いときは、順番が来なければ `Timeout` で、対応付けは残らない。
        let (fixture, device) = Fixture::open(ES30, one_buffer(), &[0, 0, 0]);
        let handle = device.allocate(4, READ).unwrap();
        let seen = Seen::default();
        {
            let _turn = fixture.hold_turn();
            map(&device, &handle, MapMode::Read, &seen);
        }
        assert_eq!(results(&seen), [Err(ContractError::Timeout)]);
        assert_eq!(device.maps.check_not_mapped(handle.__backend_id()), Ok(()));
    }

    #[test]
    fn a_panic_of_a_callback_still_delivers_the_next_one() {
        let simulation = no_buffer()
            .answering(FENCE, &[81])
            .answering(GET_SYNC, &[PENDING, SIGNALED]);
        let (_fixture, device) = Fixture::open(ES30, simulation, &[0, 0]);
        let first = device.allocate(4, WRITE).unwrap();
        let second = device.allocate(4, WRITE).unwrap();
        let encoder = device.create_encoder();
        for handle in [&first, &second] {
            let command = Command::BindBuffer(handle.__backend_id());
            device
                .encoders
                .record(encoder.__backend_id(), command)
                .unwrap();
        }
        let token = device.submit_recorded(vec![encoder], &[], &[]).unwrap();
        let panics = Box::new(|_| panic!("callback"));
        device.map_buffer_async(&first, MapMode::Write, 0, 4, panics);
        let seen = Seen::default();
        map(&device, &second, MapMode::Write, &seen);
        let payload = catch_unwind(AssertUnwindSafe(|| device.poll(token)));
        assert!(payload.is_err());
        assert_eq!(results(&seen), [Ok(())]);
    }

    #[test]
    fn a_buffer_with_a_usage_beyond_mapping_and_transfer_is_not_mapped() {
        const TRANSFER: [BufferUsage; 2] = [BufferUsage::UPLOAD, BufferUsage::DOWNLOAD];
        let (fixture, device) = Fixture::open(ES30, no_buffer(), &[]);
        for other in [
            BufferUsage::STORAGE,
            BufferUsage::VERTEX,
            BufferUsage::INDEX,
            BufferUsage::UNIFORM,
            BufferUsage::INDIRECT,
            BufferUsage::QUERY_RESOLVE,
            BufferUsage::EXPORTABLE,
            BufferUsage::BLAS_INPUT,
            BufferUsage::TLAS_INPUT,
            BufferUsage::EXPORTABLE_DMA_BUF,
        ] {
            // 確保は拒まない。
            let handle = device.allocate(4, WRITE | other).unwrap();
            let seen = Seen::default();
            let ((), calls) = fixture.during(|| map(&device, &handle, MapMode::Write, &seen));
            assert_calls(&calls, &[]);
            assert_eq!(results(&seen), [Err(unsupported(OP))], "{other:?}");
            assert_eq!(device.maps.check_not_mapped(handle.__backend_id()), Ok(()));
        }
        // 向きに要る用途の照らしが先。
        let handle = device.allocate(4, WRITE | BufferUsage::STORAGE).unwrap();
        let seen = Seen::default();
        map(&device, &handle, MapMode::Read, &seen);
        assert!(refused(&results(&seen)[0]));
        let [upload, download] = TRANSFER;
        let handle = device
            .allocate(4, WRITE | READ | upload | download)
            .unwrap();
        let seen = Seen::default();
        map(&device, &handle, MapMode::Write, &seen);
        assert_eq!(results(&seen), [Ok(())]);
    }

    #[test]
    fn a_waiting_mapping_is_kept_only_while_pending_and_unfinished() {
        let (_fixture, device) = Fixture::open(ES30, no_buffer(), &[]);
        let handle = device.allocate(4, WRITE).unwrap();
        let buffer = handle.__backend_id();
        let wait = |ticket| MapWait {
            buffer,
            ticket,
            mode: MapMode::Write,
            offset: 0,
            len: 4,
            last_use: 0,
            uses: Vec::new(),
            callback: Box::new(|_| {}),
        };
        let ticket = device.maps.begin(buffer, MapMode::Write, 0, 4).unwrap();
        // 投入の完了を確かめた後と、取り消した後は預けない。
        assert!(device.keep_waiting(wait(ticket), || false).is_some());
        assert!(device.keep_waiting(wait(ticket), || true).is_none());
        device.maps.unmap(buffer).unwrap();
        assert!(device.keep_waiting(wait(ticket), || true).is_some());
        assert_eq!(device.lock_map_waits().len(), 1);
    }

    /// 2 つのバッファを使う投入と、その完了を待つ 1 件目の対応付けの callback を作る。
    fn two_waiting(
        simulation: super::super::super::simulation::Simulation,
    ) -> (GlDevice, [BufferHandle; 2], SubmitToken) {
        let simulation = simulation
            .answering(FENCE, &[81])
            .answering(GET_SYNC, &[PENDING, SIGNALED]);
        let (_fixture, device) = Fixture::open(ES30, simulation, &[0, 0]);
        let handles = [(); 2].map(|()| device.allocate(4, WRITE | BufferUsage::UPLOAD).unwrap());
        let encoder = device.create_encoder();
        for handle in &handles {
            let command = Command::BindBuffer(handle.__backend_id());
            device
                .encoders
                .record(encoder.__backend_id(), command)
                .unwrap();
        }
        let token = device.submit_recorded(vec![encoder], &[], &[]).unwrap();
        (device, handles, token)
    }

    #[test]
    fn a_callback_cancels_the_next_mapping_before_its_own_call_returns() {
        for frees in [false, true] {
            let (device, [first, mut second], token) = two_waiting(no_buffer());
            let device = Arc::new(device);
            let log: Arc<Mutex<Vec<&str>>> = Arc::default();
            let (inner, lines) = (Arc::clone(&device), Arc::clone(&log));
            // 2 件目の通知を預けてから、1 件目の callback に 2 件目の解除か解放をさせる。
            let slot: Arc<Mutex<Option<BufferHandle>>> = Arc::default();
            let taken = Arc::clone(&slot);
            let cancel: MapCallback = Box::new(move |_| {
                let handle = taken.lock().unwrap().take();
                if frees {
                    inner.free(handle.unwrap());
                } else {
                    let mut handle = handle.unwrap();
                    inner.unmap_buffer(&mut handle).unwrap();
                }
                lines.lock().unwrap().push("returned");
            });
            device.map_buffer_async(&first, MapMode::Write, 0, 4, cancel);
            let lines = Arc::clone(&log);
            let note: MapCallback = Box::new(move |result| {
                let line = if refused(&result) {
                    "cancelled"
                } else {
                    "other"
                };
                lines.lock().unwrap().push(line);
            });
            device.map_buffer_async(&second, MapMode::Write, 0, 4, note);
            let held = BufferHandle::__backend_new(
                second.__backend_generation(),
                second.__backend_id(),
                second.__backend_device_id(),
                second.size(),
                second.usage(),
            );
            *slot.lock().unwrap() = Some(std::mem::replace(&mut second, held));
            device.poll(token);
            assert_eq!(*log.lock().unwrap(), ["cancelled", "returned"], "{frees}");
        }
    }

    /// 巻き戻しの途中で、`run` を呼ぶ。
    struct OnDrop<F: FnMut()>(F);

    impl<F: FnMut()> Drop for OnDrop<F> {
        fn drop(&mut self) {
            (self.0)();
        }
    }

    #[test]
    fn a_callback_panic_during_an_unwind_does_not_abort() {
        let (device, [mut first, second], _) = two_waiting(no_buffer());
        let called = Arc::new(Mutex::new(0));
        let panics = || -> MapCallback {
            let called = Arc::clone(&called);
            Box::new(move |_| {
                *called.lock().unwrap() += 1;
                panic!("callback");
            })
        };
        device.map_buffer_async(&first, MapMode::Write, 0, 4, panics());
        device.map_buffer_async(&second, MapMode::Write, 0, 4, panics());
        let mut second = Some(second);
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let _guard = OnDrop(|| {
                // 解除、解放、呼び出しの中の拒否の 3 つの道で通知する。
                device.unmap_buffer(&mut first).unwrap();
                device.map_buffer_async(&first, MapMode::Read, 0, 4, panics());
                device.free(second.take().unwrap());
            });
            panic!("outer");
        }));
        let payload = outcome.unwrap_err();
        assert_eq!(payload.downcast_ref::<&str>(), Some(&"outer"));
        assert_eq!(*called.lock().unwrap(), 3);
    }

    #[test]
    fn a_copy_from_or_to_a_mapped_buffer_is_not_submitted() {
        let usage = WRITE | BufferUsage::DOWNLOAD | BufferUsage::UPLOAD;
        let (fixture, device) = Fixture::open(ES30, no_buffer(), &[0; 8]);
        let mut mapped = device.allocate(8, usage).unwrap();
        let other = device.allocate(8, usage).unwrap();
        for from_mapped in [true, false] {
            let (source, destination) = if from_mapped {
                (&mapped, &other)
            } else {
                (&other, &mapped)
            };
            let mut encoder = device.create_encoder();
            device
                .copy_buffer_to_buffer(&mut encoder, source, 0, destination, 0, 8)
                .unwrap();
            let seen = Seen::default();
            map(&device, &mapped, MapMode::Write, &seen);
            assert_eq!(results(&seen), [Ok(())]);
            let (result, calls) =
                fixture.during(|| device.submit_recorded(vec![encoder], &[], &[]));
            assert!(refused(&result.map(|_| ())), "{from_mapped}");
            assert!(calls.iter().all(|logged| logged.call != FENCE), "{calls:?}");
            device.unmap_buffer(&mut mapped).unwrap();
        }
    }

    #[test]
    fn a_clear_does_not_reach_a_mapped_or_lent_buffer() {
        use fandhe_silicon_core::memory::__BackendMapLender;

        // CPU 側のメモリだけのバッファと、GL の buffer も持つバッファ。
        for (mode, usage) in [(MapMode::Write, WRITE), (MapMode::Read, READ)] {
            let simulation = if mode == MapMode::Write {
                no_buffer()
            } else {
                one_buffer().answering(MAP, &[5]).answering(UNMAP, &[1])
            };
            let errors: &[u64] = if mode == MapMode::Write { &[] } else { &[0; 5] };
            let (fixture, device) = Fixture::open(ES30, simulation, errors);
            let handle = device.allocate(4, usage | BufferUsage::UPLOAD).unwrap();
            let id = handle.__backend_id();
            let seen = Seen::default();
            map(&device, &handle, mode, &seen);
            assert_eq!(results(&seen), [Ok(())]);
            let mut encoder = device.create_encoder();
            device.clear_buffer(&mut encoder, &handle, 0, 4).unwrap();
            let (result, calls) =
                fixture.during(|| device.submit_recorded(vec![encoder], &[], &[]));
            assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
            assert_calls(&calls, &[MARK]);
            // 投入の照らしを通らない道でも、貸している間の CPU 側のメモリは書かない。
            if mode == MapMode::Write {
                let loan = device.maps.lend(id, mode, 0, 4).unwrap();
                let gl = device.enter().unwrap();
                assert_eq!(device.run_clear(&gl, id, 0, 4), Err("clear_buffer"));
                drop(gl);
                device.maps.release(loan);
            }
        }
    }
}
