//! バッファの対応付けの 4 つの操作（TASK-349 のポインタ）。
//!
//! 対応付けは、範囲を host のメモリへ写して貸す。写すのは `download_async` と同じ読み出しの経路、書き込みの向きの写しを
//! device のメモリへ戻すのは `upload` と同じ転送の経路で、どちらも新しい driver の呼び出しを足さない。

use super::buffer_map::{MapCallback, Unmapping, cancelled_map};
use super::*;

/// 失敗の値に載せる `map_async` の名前。取り消した待ちの転送を見分けるのにも使う。
pub(super) const MAP_ASYNC: &str = "map_async";

/// 対応付けのための読み出しか。
pub(super) fn is_mapping(role: UsageRole) -> bool {
    matches!(role, UsageRole::MapRead | UsageRole::MapWrite)
}

/// 待ちを取り消した対応付けの callback を、取り消した読み戻しの列に並べられる形にする。ロストの値はそのまま渡す。
pub(super) fn cancelled_callback(callback: MapCallback) -> ReadbackCallback {
    Box::new(move |result| {
        callback(Err(match result {
            Err(lost @ ContractError::DeviceLost { .. }) => lost,
            _ => cancelled_map(),
        }));
    })
}

impl CudaDevice {
    /// 対応付けの操作の先頭の照らし。ロスト、対応付けの機能があると分からない device の順に断る。
    fn check_mappable(&self, op: &'static str) -> Result<(), ContractError> {
        self.check_not_lost()?;
        if matches!(
            self.query(FEATURE_MAPPABLE_PRIMARY_BUFFERS),
            CapabilityLevel::Unsupported | CapabilityLevel::S0
        ) {
            return self.map_unsupported(op);
        }
        Ok(())
    }

    /// 対応付けの操作のハンドルの照らし。照らす順は、device、世代、表、大きさ。
    pub(super) fn check_map_handle(
        &self,
        buffers: &Buffers,
        handle: &BufferHandle,
    ) -> Result<(), ContractError> {
        check_transfer_operand(self.transfer_operand(buffers, handle)).map(drop)
    }

    /// 記録・投入が触るバッファに、対応付けの待ちの間か対応付け中のものがあれば `InvalidArgument`。
    pub(super) fn check_all_unmapped(
        &self,
        ids: impl IntoIterator<Item = u64>,
    ) -> Result<(), ContractError> {
        ids.into_iter()
            .try_for_each(|id| self.maps.check_not_mapped(id))
    }

    /// `map_async` の本体。
    pub(super) fn start_map(
        &self,
        buffer: &BufferHandle,
        mode: MapMode,
        offset: u64,
        len: u64,
        callback: MapCallback,
    ) {
        let role = match mode {
            MapMode::Read => UsageRole::MapRead,
            MapMode::Write => UsageRole::MapWrite,
        };
        let mut slot = Some(callback);
        let started = self.check_mappable(MAP_ASYNC).and_then(|()| {
            self.begin_async_read(MAP_ASYNC, role, buffer, offset, len, |memory| {
                let id = buffer.__backend_id();
                let memory = Arc::clone(memory);
                let ticket = self
                    .maps
                    .begin(id, mode, (offset, len), memory, &mut slot)?;
                let maps = Arc::clone(&self.maps);
                let settle: ReadbackCallback = Box::new(move |result| {
                    if let Some((callback, value)) = maps.settle(id, ticket, result) {
                        callback(value);
                    }
                });
                Ok(settle)
            })
        });
        let settled = match started {
            Ok(AsyncStart::Registered) => None,
            Ok(AsyncStart::Now {
                started,
                mark,
                callback,
            }) => Some((callback, self.finish_read(started, mark))),
            Err(e) => slot.take().map(|callback| {
                let refused: ReadbackCallback =
                    Box::new(move |result| callback(result.map(|_| ())));
                (refused, Err(e))
            }),
        };
        self.deliver_settled(settled);
    }

    /// `unmap` の本体。待ちの間なら取り消し、書き込みの向きの写しは device のメモリへ戻してから戻る。
    pub(super) fn end_map(&self, buffer: &BufferHandle) -> Result<(), ContractError> {
        let _deliver = self.lost_delivery();
        self.check_mappable("unmap")?;
        let id = buffer.__backend_id();
        let generation = buffer.__backend_generation();
        let (callback, waits) = {
            let mut buffers = self.lock();
            self.check_map_handle(&buffers, buffer)?;
            match self.maps.begin_unmap(id)? {
                Unmapping::Done => return Ok(()),
                Unmapping::WriteBack { bytes, offset } => {
                    return self.write_back(&mut buffers, id, bytes, offset);
                }
                Unmapping::Cancelled(callback) => {
                    let mut subs = self.lock_submissions();
                    (callback, subs.take_readbacks_of(id, generation))
                }
            }
        };
        // 取り消した読み出しの印を外してから戻る。戻った後の `upload` と投入を、残った印で断らない。
        drop(self.detach_waits(waits));
        self.finish_map_transfers(id);
        self.cancel_map(callback, generation);
        Ok(())
    }

    /// 書き込みの向きの写しを device のメモリへ戻し、対応付けを消す。失敗したら対応付けと写しを残す。
    ///
    /// 呼ぶ側が表の錠を持つ。待ち方は `upload` と同じ。
    fn write_back(
        &self,
        buffers: &mut Buffers,
        id: u64,
        bytes: Vec<u8>,
        offset: u64,
    ) -> Result<(), ContractError> {
        let sent = self.send_copy(buffers, id, &bytes, offset);
        let memory = buffers.map.get(&id).map(|entry| Arc::clone(&entry.slice));
        self.maps.end_write_back(id, bytes, offset, memory, sent)
    }

    fn send_copy(
        &self,
        buffers: &mut Buffers,
        id: u64,
        bytes: &[u8],
        offset: u64,
    ) -> Result<(), ContractError> {
        if bytes.is_empty() {
            return Ok(());
        }
        let entry = buffers
            .map
            .get_mut(&id)
            .ok_or_else(|| ContractError::InvalidArgument("unknown buffer handle".into()))?;
        let start = usize::try_from(offset)
            .map_err(|_| ContractError::InvalidArgument("offset exceeds usize".into()))?;
        let slice = unshared_slice(&mut entry.slice, "unmap")?;
        upload_in_chunks(
            bytes,
            UploadStaging::with_capacity,
            UploadStaging::fill,
            // 範囲は対応付けたときに照らしたので、和はあふれず、確保の長さを超えない。
            |sent, staging| self.send_upload_chunk(slice, start + sent, staging),
        )
    }

    /// 取り消した対応付けのために積んだ転送の終わりを待ち、印を外す。結果は読まない。錠を持たずに呼ぶ。
    fn finish_map_transfers(&self, id: u64) {
        let cancelled: Vec<InFlightRead> = {
            let mut guard = self
                .in_flight
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let (cancelled, kept) = std::mem::take(&mut *guard)
                .into_iter()
                .partition(|item| item.buffer_id == id && item.op == MAP_ASYNC);
            *guard = kept;
            cancelled
        };
        for item in cancelled {
            drop(self.finish_in_flight(item));
        }
    }

    /// 取り消した対応付けの callback を 1 回呼ぶ。`generation` より後にロストしていれば `DeviceLost`。錠を持たずに呼ぶ。
    pub(super) fn cancel_map(&self, callback: MapCallback, generation: u64) {
        let current = self.current_generation();
        callback(Err(if current > generation {
            ContractError::DeviceLost {
                generation: current,
            }
        } else {
            cancelled_map()
        }));
    }

    /// `mapped_range` の本体。
    pub(super) fn lend_map<'a>(
        &'a self,
        buffer: &BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<MappedRange<'a>, ContractError> {
        self.check_mappable("mapped_range")?;
        self.check_map_handle(&self.lock(), buffer)?;
        self.maps.lend(buffer.__backend_id(), offset, len)
    }

    /// `mapped_range_mut` の本体。
    pub(super) fn lend_map_mut<'a>(
        &'a self,
        buffer: &BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<MappedRangeMut<'a>, ContractError> {
        self.check_mappable("mapped_range_mut")?;
        self.check_map_handle(&self.lock(), buffer)?;
        self.maps.lend_mut(buffer.__backend_id(), offset, len)
    }
}

/// 取り消した待ちの値の試験。device を使わない。
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    /// 待ちの間の `free` は、取り消した読み戻しの列から値を受ける。届くのは `map_async` の名前の取り消しで、ロストはそのまま。
    #[test]
    fn a_cancelled_waiting_mapping_reports_the_map_async_name() {
        let lost = ContractError::DeviceLost { generation: 7 };
        for (given, expected) in [
            (freed_while_waiting(MAP_ASYNC), cancelled_map()),
            (lost.clone(), lost),
        ] {
            let (sender, receiver) = channel();
            let callback: MapCallback = Box::new(move |result| sender.send(result).expect("send"));
            cancelled_callback(callback)(Err(given));
            assert_eq!(receiver.try_recv(), Ok(Err(expected)));
            assert!(receiver.try_recv().is_err());
        }
        assert_eq!(
            cancelled_map(),
            ContractError::InvalidArgument("map_async: the mapping was cancelled".into())
        );
    }
}
