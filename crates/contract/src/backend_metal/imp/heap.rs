//! 明示のヒープを作ってバッファを置く（TASK-1817 のポインタ）。
//!
//! どの場所が空きかは `HeapList` がバッファの表の錠の下で持つ。下位のヒープは錠の外で作り、錠の外で手放す。
//! 置いたバッファはバッファの表のふつうの項目で、投入の照らし・回収・対応付けはほかのバッファと同じ。

use crate::transient_region::needs_own_allocation;
use fandhe_silicon_core::memory::PurgeableState;
use objc2_metal::{MTLHeap, MTLPurgeableState};

use super::transient_heap::{self, Heap};
use super::*;

impl MetalDevice {
    /// ヒープを作り、全体を 0 で埋めて一覧に載せる。
    ///
    /// 大きさ 0 と `limits().max_buffer_bytes` 超えは `InvalidArgument`、export の用途を含む指定は `Unsupported`。
    /// 使用量の上限はヒープの全長で照らして押さえる。置くときは増えない。
    pub(super) fn create_explicit_heap(
        &self,
        desc: &HeapDescriptor,
    ) -> Result<HeapHandle, ContractError> {
        self.check_not_lost()?;
        // 世代は駆動の後に読む（`allocate` と同じ）。
        let generation = self.drive_and_generation();
        self.check_not_lost()?;
        let byte_len = desc.byte_len();
        validate_allocation_request(byte_len, self.limits.max_buffer_bytes)?;
        if needs_own_allocation(desc.usage()) {
            return Err(ContractError::Unsupported {
                op: "create_heap",
                backend: BACKEND,
            });
        }
        self.check_creation_threshold(byte_len)?;
        let failed = || ContractError::AllocationFailed {
            requested_bytes: byte_len,
        };
        // 増える量は常に全長なので、入口で照らすのと同じ錠の中で押さえる。ヒープは錠の外で作る。
        let reservation = Reservation::hold(
            self.lock_buffers(),
            &self.buffers,
            Buffers::ledger,
            byte_len,
            byte_len,
        )?;
        self.release_finished();
        let heap = transient_heap::new_zeroed_heap(&self.device, byte_len).ok_or_else(failed)?;
        let mut buffers = reservation.settle();
        // ヒープの番号は台帳の鍵と同じ源から払い出し、使い直さない。
        let number = buffers.next_slot;
        buffers.next_slot = number.checked_add(1).ok_or_else(failed)?;
        buffers
            .heaps
            .add(number, heap, byte_len, generation, desc.usage())?;
        buffers
            .blocks
            .record_new(&self.counts, number, byte_len, byte_len);
        Ok(HeapHandle::__backend_new(generation, number, self.id))
    }

    /// `heap` の `offset` にバッファを置く。占める範囲は、`buffer_requirements` が返す大きさ。
    ///
    /// 照らす順は、ロスト・ヒープのハンドル・長さ・用途・位置（範囲の表）。拒んだときは下位を呼ばず、表も変えない。
    pub(super) fn place_heap_buffer(
        &self,
        heap: &HeapHandle,
        offset: u64,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        self.check_not_lost()?;
        if heap.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        let generation = self.drive_and_generation();
        self.check_not_lost()?;
        if heap.__backend_generation() != generation {
            return Err(ContractError::InvalidArgument(
                "heap handle generation does not match this device".into(),
            ));
        }
        let number = heap.__backend_id();
        let heap_usage = self.lock_buffers().heaps.usage(number, generation)?;
        validate_allocation_request(byte_len, self.limits.max_buffer_bytes)?;
        if !heap_usage.contains(usage) {
            return Err(ContractError::InvalidArgument(
                "the buffer usage is not included in the heap usage".into(),
            ));
        }
        let failed = || ContractError::AllocationFailed {
            requested_bytes: byte_len,
        };
        let length = usize::try_from(byte_len).map_err(|_| failed())?;
        let (size, align) = transient_heap::placement(&self.device, length).ok_or_else(failed)?;
        // 解放済みのバッファの場所のうち、投入が終わった物を空きへ戻してから取る。
        self.release_finished();
        let (id, slot, place, native) = {
            let mut buffers = self.lock_buffers();
            let id = buffers.next_id;
            let next_id = id.checked_add(1).ok_or_else(failed)?;
            let slot = buffers.next_slot;
            let next_slot = slot.checked_add(1).ok_or_else(failed)?;
            let (place, native) = buffers
                .heaps
                .take_at(number, generation, offset, size, align)?;
            let native = native.clone();
            // 番号は、場所を取れた後にだけ進める。
            buffers.next_id = next_id;
            buffers.next_slot = next_slot;
            (id, slot, place, native)
        };
        let Some(buffer) =
            transient_heap::place_buffer(&self.device, &native, place.offset(), length)
        else {
            // 誰も書いていない場所なので、0 で埋めずに空きへ戻す。
            let gone = self.lock_buffers().heaps.cancel(place);
            self.drop_gone_heap(gone);
            return Err(failed());
        };
        let mut buffers = self.lock_buffers();
        self.counts.record_allocated();
        buffers.map.insert(
            id,
            BufferEntry {
                buffer,
                slot,
                generation,
                in_flight: InFlightUses::default(),
                usage,
                allocation_len: byte_len,
                origin: BufferOrigin::Placed(place),
                class: BufferClass::default(),
            },
        );
        Ok(BufferHandle::__backend_new(
            generation, id, self.id, byte_len, usage,
        ))
    }

    /// ヒープの解放を受ける。下位のヒープは、置いたバッファの場所が全部片づいた時に手放す。
    ///
    /// 別の device のハンドルと、ロストの後は何もしない。その場合のヒープは device の `Drop` で手放す。
    pub(super) fn release_explicit_heap(&self, heap: HeapHandle) {
        if self.check_not_lost().is_err() || heap.__backend_device_id() != self.id {
            return;
        }
        let gone = self
            .lock_buffers()
            .heaps
            .release_heap(heap.__backend_id(), heap.__backend_generation());
        self.drop_gone_heap(gone);
    }

    /// 続いた空きの最大の大きさ。保留の回収はしないので、回収の前の場所は空きに数えない。
    pub(super) fn explicit_heap_max_available(
        &self,
        heap: &HeapHandle,
        alignment: u64,
    ) -> Result<u64, ContractError> {
        self.check_not_lost()?;
        if heap.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        if heap.__backend_generation() != self.current_generation() {
            return Err(ContractError::InvalidArgument(
                "heap handle generation does not match this device".into(),
            ));
        }
        self.lock_buffers().heaps.largest_free(
            heap.__backend_id(),
            heap.__backend_generation(),
            alignment,
        )
    }

    /// ヒープの purgeable の状態。読むだけで、状態を変えない。
    ///
    /// 下位へ渡す値は、読み取り専用の指定の `KeepCurrent` だけにする。
    pub(super) fn explicit_heap_purgeable_state(
        &self,
        heap: &HeapHandle,
    ) -> Result<PurgeableState, ContractError> {
        self.check_not_lost()?;
        if heap.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        if heap.__backend_generation() != self.current_generation() {
            return Err(ContractError::InvalidArgument(
                "heap handle generation does not match this device".into(),
            ));
        }
        let native = self
            .lock_buffers()
            .heaps
            .native(heap.__backend_id(), heap.__backend_generation())?
            .clone();
        let raw = native.setPurgeableState(MTLPurgeableState::KeepCurrent).0;
        heap_places::purgeable_state(u64::try_from(raw).unwrap_or(u64::MAX))
    }

    /// 置くのに要る大きさと整列。確保せず、状態を変えない。長さの拒み方は `allocate` と同じ。
    pub(super) fn heap_buffer_requirements(
        &self,
        byte_len: u64,
    ) -> Result<BufferRequirements, ContractError> {
        self.check_not_lost()?;
        validate_allocation_request(byte_len, self.limits.max_buffer_bytes)?;
        let failed = || ContractError::AllocationFailed {
            requested_bytes: byte_len,
        };
        let length = usize::try_from(byte_len).map_err(|_| failed())?;
        let (size, align) = transient_heap::placement(&self.device, length).ok_or_else(failed)?;
        Ok(BufferRequirements::__backend_new(size, align))
    }

    /// 一覧から外れたヒープを錠の外で手放し、台帳から外す。
    pub(super) fn drop_gone_heap(&self, gone: Option<(u64, Heap)>) {
        if let Some((number, heap)) = gone {
            drop(heap);
            self.lock_buffers()
                .blocks
                .record_returned(&self.counts, number);
        }
    }
}
