//! 一時資源を `MTLHeap` の領域に置く（TASK-326 のポインタ）。
//!
//! 領域は位置を指定して置く形のヒープ 1 つで、どの場所が空きかは `TransientRegions` がバッファの表の錠の下で持つ。
//! 表から外した一時資源は、使った投入が終わってから 0 で埋め、その後だけ次へ渡す。
//! ヒープを作る部分・バッファを置く部分・場所を片づける部分は、明示のヒープ（`heap`）と共用する。

use objc2_metal::{MTLHazardTrackingMode, MTLHeap, MTLHeapDescriptor, MTLHeapType};

use crate::backend_metal::finish_region;
use crate::backend_metal::heap_places::retire_place;
use crate::transient_region::needs_own_allocation;

use super::*;

/// 領域 1 つの下位の物。
pub(super) type Heap = Retained<ProtocolObject<dyn MTLHeap>>;

/// 領域 1 つの大きさ（16 MiB）。
pub(super) const REGION_BYTES: u64 = 16 << 20;

/// ヒープとその中のバッファの storage。ヒープとバッファで同じ値を使う。
const OPTIONS: MTLResourceOptions = MTLResourceOptions::StorageModeShared;

/// `length` バイトのバッファをヒープに置くのに要る（大きさ、整列）。
pub(super) fn placement(
    device: &ProtocolObject<dyn MTLDevice>,
    length: usize,
) -> Option<(u64, u64)> {
    let need = device.heapBufferSizeAndAlignWithLength_options(length, OPTIONS);
    Some((need.size.try_into().ok()?, need.align.try_into().ok()?))
}

/// `heap` の `offset` に `length` バイトのバッファを置く。範囲と整列が合わないか、Metal が作れなければ `None`。
///
/// 重なる場所に置いたバッファどうしは同じメモリを指す。呼び出し元は 3 つで、`new_zeroed_heap` はまだ誰にも渡していない
/// ヒープを、`allocate_transient_buffer` と `place_heap_buffer` は表から取った生きている場所を渡す。
pub(super) fn place_buffer(
    device: &ProtocolObject<dyn MTLDevice>,
    heap: &ProtocolObject<dyn MTLHeap>,
    offset: u64,
    length: usize,
) -> Option<Retained<ProtocolObject<dyn MTLBuffer>>> {
    let (size, align) = placement(device, length)?;
    let end = offset.checked_add(size)?;
    if end > u64::try_from(heap.size()).ok()? || !offset.is_multiple_of(align) {
        return None;
    }
    let offset = usize::try_from(offset).ok()?;
    // SAFETY: `offset + 要る大きさ` がヒープの大きさを超えないことと、`offset` が要る整列の倍数であることを、
    // 同じ device に同じ長さと options で問い合わせた値で直前に確かめた。ヒープは同じ `OPTIONS` の storage で作った。
    // 位置を指定する形でないヒープでは Metal が `nil` を返し、`None` になる。
    // 重なりはここでも Metal でも見ないので、呼び出し元が範囲の表で防ぐ。
    unsafe { heap.newBufferWithLength_options_offset(length, OPTIONS, offset) }
}

/// 全バイトが 0 の、`byte_len` バイトのバッファを置けるヒープを 1 つ作る。作れないか、0 で埋められなければ `None`。
/// 錠を持たずに呼ぶ。
///
/// 背後実装は資源の間の順序を Metal の自動の追跡に任せているので、ヒープの既定の「追跡しない」を「追跡する」に替える。
pub(super) fn new_zeroed_heap(
    device: &ProtocolObject<dyn MTLDevice>,
    byte_len: u64,
) -> Option<Heap> {
    let length = usize::try_from(byte_len).ok()?;
    let (size, _) = placement(device, length)?;
    let descriptor = MTLHeapDescriptor::new();
    descriptor.setType(MTLHeapType::Placement);
    descriptor.setStorageMode(MTLStorageMode::Shared);
    descriptor.setHazardTrackingMode(MTLHazardTrackingMode::Tracked);
    descriptor.setSize(usize::try_from(size).ok()?);
    let heap = device.newHeapWithDescriptor(&descriptor)?;
    if heap.storageMode() != MTLStorageMode::Shared
        || heap.hazardTrackingMode() != MTLHazardTrackingMode::Tracked
    {
        return None;
    }
    let whole = place_buffer(device, &heap, 0, length)?;
    zero_buffer(&whole).ok()?;
    Some(heap)
}

impl MetalDevice {
    /// 一時資源を領域に置いて表に載せる。
    ///
    /// 領域に入らない大きさと、export の用途を持つものは、ふつうの確保で作る。
    /// 空きのある領域が無ければ、錠を放してから領域を 1 つ足す。
    ///
    /// 使用量の上限（`set_memory_limit`）は、領域を足すときは領域の全長、空きに置くときは 0 の増え方で照らし、
    /// 超えれば `AllocationFailed`（`requested_bytes` は `byte_len`）。長さの検査と同じく、保留の回収・領域の作成・Metal の確保の前に返す。
    /// 入口で置けた空きを別のスレッドが先に使い、領域を足すことになったときは、回収の後に全長で照らし直して断る。
    pub(super) fn allocate_transient_buffer(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        self.check_not_lost()?;
        if byte_len > REGION_BYTES || needs_own_allocation(usage) {
            return self.allocate(byte_len, usage);
        }
        // 世代は駆動の後に読む（`allocate` と同じ）。
        let generation = self.drive_and_generation();
        self.check_not_lost()?;
        validate_allocation_request(byte_len, self.limits.max_buffer_bytes)?;
        self.check_creation_threshold(byte_len)?;
        let failed = || ContractError::AllocationFailed {
            requested_bytes: byte_len,
        };
        let length = usize::try_from(byte_len).map_err(|_| failed())?;
        let (size, align) = placement(&self.device, length).ok_or_else(failed)?;
        {
            let buffers = self.lock_buffers();
            if !buffers.regions.fits(size) {
                drop(buffers);
                return self.allocate(byte_len, usage);
            }
            // 回収の前に断るための照らし。回収で空く場所は数えないので、回収すれば置ける確保も断ることがある。
            let growth = buffers.regions.growth(size, align)?;
            buffers.blocks.check_limit(growth, byte_len)?;
        }
        self.release_finished();
        let mut buffers = self.lock_buffers();
        let id = buffers.next_id;
        buffers.next_id = id.checked_add(1).ok_or_else(failed)?;
        let slot = buffers.next_slot;
        buffers.next_slot = slot.checked_add(1).ok_or_else(failed)?;
        let mut placed = buffers.place_transient(size, align)?;
        if placed.is_none() {
            // 入口の照らしの後に別のスレッドが空きを使い得るので、領域を足すと決めた錠の中で全長を押さえる。
            let reservation = Reservation::hold(
                buffers,
                &self.buffers,
                Buffers::ledger,
                REGION_BYTES,
                byte_len,
            )?;
            let heap = new_zeroed_heap(&self.device, REGION_BYTES).ok_or_else(failed)?;
            buffers = reservation.settle();
            let number = buffers.next_slot;
            buffers.next_slot = number.checked_add(1).ok_or_else(failed)?;
            buffers.regions.add(number, heap)?;
            buffers
                .blocks
                .record_new(&self.counts, number, REGION_BYTES, REGION_BYTES);
            placed = buffers.place_transient(size, align)?;
        }
        let (range, heap) = placed.ok_or_else(failed)?;
        drop(buffers);
        let Some(buffer) = place_buffer(&self.device, &heap, range.offset(), length) else {
            // 誰も書いていない場所なので、0 で埋めずに空きへ戻す。
            let range = {
                let mut buffers = self.lock_buffers();
                let released = buffers.regions.release(range);
                buffers.regions.begin_zeroing(released)
            };
            self.finish_transient(range);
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
                origin: BufferOrigin::Transient(range),
                class: BufferClass::default(),
            },
        );
        Ok(BufferHandle::__backend_new(
            generation, id, self.id, byte_len, usage,
        ))
    }

    /// 使った投入が終わった一時資源と、明示のヒープに置いたバッファの場所を 0 で埋め、空きへ戻す。どの錠も持たない所から呼ぶ。
    ///
    /// 0 で埋められなかった場所は空きに戻さず、二度と渡さない。
    pub(super) fn retire_transient(&self, entry: BufferEntry) {
        let BufferEntry { buffer, origin, .. } = entry;
        let zero = |buffer: &MetalBuffer| zero_buffer(buffer).is_ok();
        match origin {
            BufferOrigin::Transient(range) => {
                let range = self.lock_buffers().regions.begin_zeroing(range);
                retire_place(buffer, zero, |zeroed| {
                    if zeroed {
                        self.finish_transient(range);
                    }
                });
            }
            BufferOrigin::Placed(place) => {
                let place = self.lock_buffers().heaps.begin_zeroing(place);
                retire_place(buffer, zero, |zeroed| {
                    let gone = self.lock_buffers().heaps.settle(place, zeroed);
                    self.drop_gone_heap(gone);
                });
            }
            BufferOrigin::Allocated | BufferOrigin::Imported => {}
        }
    }

    /// 場所を空きへ戻し、手放す領域（`finish_region`）があれば錠の外で手放す。
    fn finish_transient(&self, range: TransientRange) {
        let gone = finish_region(
            &mut self.lock_buffers().regions,
            range,
            self.released_memory,
        );
        for (number, heap) in gone {
            drop(heap);
            self.lock_buffers()
                .blocks
                .record_returned(&self.counts, number);
        }
    }
}

impl Buffers {
    /// 空きの場所を取り、その領域のヒープの参照と組にする。
    fn place_transient(
        &mut self,
        size: u64,
        align: u64,
    ) -> Result<Option<(TransientRange, Heap)>, ContractError> {
        let placed = self.regions.place(size, align)?;
        Ok(placed.map(|(range, heap)| (range, heap.clone())))
    }
}

impl BufferEntry {
    /// 載っているブロックの番号。一時資源は領域、明示のヒープに置いたバッファはヒープ、ほかは自分の slot。
    pub(super) fn block(&self) -> u64 {
        match &self.origin {
            BufferOrigin::Transient(range) => range.region(),
            BufferOrigin::Placed(place) => place.heap(),
            BufferOrigin::Allocated | BufferOrigin::Imported => self.slot,
        }
    }
}
