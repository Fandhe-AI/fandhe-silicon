//! 一時資源を、`alloc_zeros` で取った領域の中の位置に置く（TASK-352 のポインタ）。
//!
//! どの場所が空きかは `TransientRegions` がバッファの表の錠の下で持つ。手放した一時資源は、使った投入と解決の転送が
//! 終わってから 0 で埋める仕事を積み、その完了を確かめた場所だけを次へ渡す。確かめられない場所は二度と渡さない。

use std::sync::{PoisonError, RwLock};

use super::buffer_memory::{PlacedMemory, Region};
use super::*;
use crate::transient_region::{TransientRange, TransientRegions, needs_own_allocation};

/// 領域 1 つの大きさ（16 MiB）。
pub(super) const REGION_BYTES: u64 = 16 << 20;

/// 場所の先頭の、領域の先頭からの整列（バイト）。
const PLACE_ALIGNMENT: u64 = 256;

/// 一時資源の領域の一覧と、0 で埋める仕事を積んだ場所。`H` は領域のメモリ、`E` は完了の印。
pub(super) struct TransientPlaces<H, E> {
    regions: TransientRegions<H>,
    zeroing: Vec<(TransientRange, E)>,
}

impl<H, E> Default for TransientPlaces<H, E> {
    fn default() -> Self {
        Self::new(REGION_BYTES)
    }
}

impl<H, E> TransientPlaces<H, E> {
    fn new(region_len: u64) -> Self {
        Self {
            regions: TransientRegions::new(region_len),
            zeroing: Vec::new(),
        }
    }

    /// 使い終わった場所をゼロ化中にする。
    fn begin_zeroing(&mut self, range: TransientRange) -> TransientRange {
        let released = self.regions.release(range);
        self.regions.begin_zeroing(released)
    }

    /// 0 で埋める仕事を積んだ場所を、完了を待つ列に入れる。
    fn wait_for_zeroing(&mut self, range: TransientRange, done: E) {
        self.zeroing.push((range, done));
    }

    /// 完了を待つ場所を `done` で照らし、完了した場所を空きへ戻す。余った領域を番号と一緒に返す。
    ///
    /// `Ok(false)` は列に残す。`Err` の場所は空きに戻さずに落とすので、二度と渡らない。
    fn settle(&mut self, done: impl Fn(&E) -> Result<bool, ()>) -> Vec<(u64, H)> {
        let mut surplus = Vec::new();
        for (range, event) in std::mem::take(&mut self.zeroing) {
            match done(&event) {
                Ok(true) => surplus.extend(self.regions.finish(range)),
                Ok(false) => self.zeroing.push((range, event)),
                Err(()) => {}
            }
        }
        surplus
    }
}

/// 最後の持ち主なら領域のメモリを取り出す。ほかに指す物が残っていれば、解放せずに手放して `None`。
fn sole_owner<T>(region: Arc<RwLock<T>>) -> Option<T> {
    match Arc::try_unwrap(region) {
        Ok(memory) => Some(memory.into_inner().unwrap_or_else(PoisonError::into_inner)),
        Err(shared) => {
            std::mem::forget(shared);
            None
        }
    }
}

/// 一時資源の確保の入口で、使用量の上限を照らし、使う空きか増える長さを押さえる。断るときは何も変えない。
///
/// 領域の空きに置ければ場所を、置けなければ足す領域の全長を押さえる。回収で空く場所と、0 で埋め終えたことを
/// 確かめていない場所は、空きに数えない。
fn hold_place<H, E>(
    places: &mut TransientPlaces<H, E>,
    blocks: &mut BlockLedger,
    byte_len: u64,
) -> Result<Hold, ContractError> {
    if places.regions.growth(byte_len, PLACE_ALIGNMENT)? == 0 {
        blocks.check_limit(0, byte_len)?;
        if let Some((range, _)) = places.regions.place(byte_len, PLACE_ALIGNMENT)? {
            return Ok(Hold::Placed(range));
        }
    }
    blocks.reserve(REGION_BYTES, byte_len)?;
    Ok(Hold::Length(REGION_BYTES))
}

impl CudaDevice {
    /// 一時資源を領域に置いて表に載せる。
    ///
    /// 領域に入らない大きさと、export の用途を持つものは、ふつうの確保で作る。領域が device の上限を超えるときも同じ。
    /// 空きのある領域が無ければ、表の錠を放してから領域を 1 つ足す。足せなければ、求めた長さの `AllocationFailed`。
    /// 使用量の上限は、領域を足すなら全長で、保留の回収の前に照らす（`allocate` と同じく、入口で押さえる）。
    pub(super) fn allocate_transient_buffer(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        let _deliver = self.lost_delivery();
        // 世代はロストの照らしの前に読む（`allocate` と同じ）。
        let generation = self.current_generation();
        self.check_not_lost()?;
        let fits = REGION_BYTES <= self.limits.max_buffer_bytes
            && self.lock().transients.regions.fits(byte_len);
        if !fits || needs_own_allocation(usage) {
            return self.allocate(byte_len, usage);
        }
        let len = self.checked_allocation_len(byte_len)?;
        let hold = {
            let buffers = &mut *self.lock();
            hold_place(&mut buffers.transients, &mut buffers.blocks, byte_len)?
        };
        let mut admitted = self.admitted(hold);
        self.release_finished();
        self.drive_callbacks();
        self.settle_pool();
        self.check_not_lost()?;
        let failed = || ContractError::AllocationFailed {
            requested_bytes: byte_len,
        };
        let mut buffers = self.lock();
        let id = buffers.next_id.checked_add(1).ok_or_else(failed)?;
        buffers.next_id = id;
        let (mut placed, surplus) = match admitted.hold.take() {
            // 押さえた場所を戻し、同じ錠の中で取り直す。回収で前の方が空いていれば、そこに置く。
            Some(Hold::Placed(range)) => buffers.place_transient_again(range, byte_len)?,
            hold => {
                admitted.hold = hold;
                (buffers.place_transient(byte_len)?, None)
            }
        };
        // 取り直しで余った領域は、後ろで抜けても台帳に残らないように、ここで錠を放して GPU に返す。
        if let Some((number, region)) = surplus {
            drop(buffers);
            self.release_region(number, region);
            buffers = self.lock();
        }
        if placed.is_none() {
            drop(buffers);
            let region_len = self.checked_allocation_len(REGION_BYTES)?;
            let added = self.new_block(REGION_BYTES, region_len);
            let (table, slice, number) = added.map_err(|e| match e {
                ContractError::AllocationFailed { .. } => failed(),
                other => other,
            })?;
            buffers = table;
            buffers
                .transients
                .regions
                .add(number, Arc::new(RwLock::new(slice)))?;
            placed = buffers.place_transient(byte_len)?;
        }
        // 領域を足したら台帳に載っていて、空きに置けたら増えないので、押さえた長さを戻す。
        if let Some(hold) = admitted.hold.take() {
            buffers.give_back(hold);
        }
        let (range, region) = placed.ok_or_else(failed)?;
        let slot = range.region();
        let place = PlacedMemory::new(region, range, len).ok_or_else(failed)?;
        let memory = BufferMemory::Placed(place);
        Ok(self.insert_buffer(buffers, id, memory, slot, usage, generation))
    }

    /// 解決の転送が残る間、一時資源の項目を保留の列へ回す。手放してよければそのまま返す。錠を持たずに呼ぶ。
    ///
    /// 投入の完了は確かめ済みなので、通し番号は払い出さない 0 にする。
    pub(super) fn hold_for_transfers(&self, entry: BufferEntry) -> Option<BufferEntry> {
        if !entry.slice.is_placed() {
            return Some(entry);
        }
        let mut buffers = self.lock();
        if !transfer_left(&buffers) {
            return Some(entry);
        }
        let to = ReleaseTo::Native;
        buffers.pending.push(0, Held { entry, to });
        self.held.store(buffers.pending.len(), Ordering::Release);
        None
    }

    /// 使い終わった一時資源の場所に 0 で埋める仕事を積み、完了を待つ列に入れる。錠を持たずに呼ぶ。
    ///
    /// 積めなければ場所を落とし、二度と渡さない。
    pub(super) fn retire_transient(&self, place: PlacedMemory) {
        let rejected = catch_unwind(AssertUnwindSafe(|| {
            retire_flow(
                0,
                place,
                |_| true,
                |place| match place.write_all(|view| self.enqueue_zeroing(view)) {
                    Some(Ok(done)) => Ok(done),
                    Some(Err(_)) | None => Err(()),
                },
                |place, done| {
                    // 領域への参照は、場所を空きへ戻す前に落とす。
                    let range = place.into_range();
                    let mut buffers = self.lock();
                    let range = buffers.transients.begin_zeroing(range);
                    buffers.transients.wait_for_zeroing(range, done);
                    None
                },
            )
        }));
        drop(rejected);
    }

    /// 0 で埋め終えた場所を空きへ戻し、余った領域を GPU に返す。錠を持たずに `settle_pool` から呼ばれる。
    /// 余った領域を全部返せたことを確かめられれば `true`。
    pub(super) fn settle_transients(&self) -> bool {
        let surplus = catch_unwind(AssertUnwindSafe(|| {
            self.lock()
                .transients
                .settle(|event| self.zeroing_done(event))
        }))
        .unwrap_or_default();
        release_all(surplus, |(number, region)| {
            self.release_region(number, region)
        })
    }

    /// 一覧から外した領域を GPU に返し、返したかを返す。ほかに指す物が残っていて取り出せなければ `false`。錠を持たずに呼ぶ。
    pub(super) fn release_region(&self, number: u64, region: Region) -> bool {
        sole_owner(region).is_some_and(|slice| self.release_block(number, slice))
    }
}

impl Buffers {
    /// 空きの場所を取り、その領域への参照と組にする。
    fn place_transient(
        &mut self,
        byte_len: u64,
    ) -> Result<Option<(TransientRange, Region)>, ContractError> {
        let placed = self.transients.regions.place(byte_len, PLACE_ALIGNMENT)?;
        Ok(placed.map(|(range, region)| (range, Arc::clone(region))))
    }

    /// 押さえていた場所を戻し、`place_transient` と同じに取り直す。
    ///
    /// 2 つ目は、取り直しで余った領域（呼び出し側が錠の外で GPU に返す）。
    #[allow(clippy::type_complexity)]
    fn place_transient_again(
        &mut self,
        range: TransientRange,
        byte_len: u64,
    ) -> Result<(Option<(TransientRange, Region)>, Option<(u64, Region)>), ContractError> {
        let regions = &mut self.transients.regions;
        let (placed, surplus) = regions.place_again(range, byte_len, PLACE_ALIGNMENT)?;
        let placed = placed.map(|(range, region)| (range, Arc::clone(region)));
        Ok((placed, surplus))
    }

    /// 押さえていた物を戻す。場所を戻して余った領域は、番号と一緒に返す（呼び出し側が錠の外で GPU に返す）。
    pub(super) fn give_back(&mut self, hold: Hold) -> Option<(u64, Region)> {
        match hold {
            Hold::Pooled(key) => self.pool.unhold(key),
            Hold::Length(length) => self.blocks.unreserve(length),
            Hold::Placed(range) => return self.transients.regions.cancel(range),
        }
        None
    }

    /// 使っている場所も、0 で埋めている場所も、渡せなくなった場所も無い領域の全長の和。
    pub(super) fn empty_region_bytes(&self) -> u64 {
        self.transients.regions.empty_bytes()
    }

    /// 空の領域を 1 つ外し、長さ・番号・メモリを返す。ほかに指す物が残っていれば、メモリは `None`。
    pub(super) fn take_empty_region(&mut self) -> Option<(u64, u64, Option<CudaSlice<u8>>)> {
        let (number, region) = self.transients.regions.take_empty()?;
        Some((REGION_BYTES, number, sole_owner(region)))
    }

    /// 0 で埋めている場所。試験が読む。
    #[cfg(test)]
    pub(super) fn zeroing_places(&self) -> impl Iterator<Item = &TransientRange> {
        self.transients.zeroing.iter().map(|(range, _)| range)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, RwLock};

    use super::super::{BlockLedger, ContractError, Hold, ResourceCounts};
    use super::{REGION_BYTES, TransientPlaces, hold_place, sole_owner};
    use crate::transient_cases::{Held, Place, check_handed};
    use crate::transient_region::TransientRange;

    type Places = TransientPlaces<&'static str, Result<bool, ()>>;

    fn with_region() -> Places {
        let mut places = Places::new(128);
        places.regions.add(7, "first").expect("region");
        places
    }

    fn take(places: &mut Places) -> TransientRange {
        let placed = places.regions.place(64, 64).expect("valid");
        placed.expect("room").0
    }

    /// 0 で埋めている場所は、完了を確かめるまで渡らず、確かめた後に渡る。
    #[test]
    fn a_place_is_reused_only_after_its_zeroing_is_confirmed() {
        let mut places = with_region();
        let first = take(&mut places);
        let (place, _) = first.place();
        let zeroing = places.begin_zeroing(first);
        assert_eq!(zeroing.place(), (place, Held::Zeroing));
        places.wait_for_zeroing(zeroing, Ok(false));
        assert!(places.settle(|done| *done).is_empty());
        assert_eq!(places.zeroing.len(), 1);
        let other = take(&mut places);
        assert_eq!(
            check_handed(other.place().0, &[(place, Held::Zeroing)]),
            Ok(())
        );
        assert!(places.regions.place(64, 64).expect("valid").is_none());
        assert!(places.settle(|_| Ok(true)).is_empty());
        assert!(places.zeroing.is_empty());
        assert_eq!(take(&mut places).place().0, place);
    }

    /// 入口で押さえた場所は、別の確保にも手放しにも渡らない。戻せば元の空きになる。
    #[test]
    fn a_held_place_is_kept_from_other_allocations_and_releases() {
        let refused = |requested_bytes| ContractError::AllocationFailed { requested_bytes };
        let counts = ResourceCounts::default();
        let mut blocks = BlockLedger::default();
        blocks.record_new(&counts, 7, REGION_BYTES, REGION_BYTES);
        blocks.set_limit(Some(REGION_BYTES));
        let mut places = Places::default();
        places.regions.add(7, "first").expect("region");
        assert_eq!(places.regions.empty_bytes(), REGION_BYTES);
        let hold = hold_place(&mut places, &mut blocks, REGION_BYTES).expect("room");
        assert!(matches!(&hold, Hold::Placed(range) if range.region() == 7));
        // 残りの空きは無く、領域を足せば上限を超える。
        let inner = hold_place(&mut places, &mut blocks, 64);
        assert_eq!(inner.err(), Some(refused(64)));
        assert_eq!(places.regions.take_empty(), None);
        let Hold::Placed(range) = hold else {
            unreachable!()
        };
        assert_eq!(places.regions.cancel(range), None);
        assert_eq!(places.regions.empty_bytes(), REGION_BYTES);
        // 上限をいまの量より下げた後は、空きに置けても断り、場所を取らない。
        blocks.set_limit(Some(REGION_BYTES - 1));
        let lowered = hold_place(&mut places, &mut blocks, 64);
        assert_eq!(lowered.err(), Some(refused(64)));
        assert_eq!(places.regions.empty_bytes(), REGION_BYTES);

        // 領域を足す確保は全長を押さえ、終わるまで別の確保の分を残さない。
        blocks.set_limit(Some(2 * REGION_BYTES));
        let _live = hold_place(&mut places, &mut blocks, REGION_BYTES).expect("room");
        let added = hold_place(&mut places, &mut blocks, 64).expect("a second region");
        assert!(matches!(added, Hold::Length(REGION_BYTES)));
        assert_eq!(blocks.check_limit(1, 1), Err(refused(1)));
        let inner = hold_place(&mut places, &mut blocks, 64);
        assert_eq!(inner.err(), Some(refused(64)));
        blocks.unreserve(REGION_BYTES);
        assert_eq!(blocks.check_limit(REGION_BYTES, 1), Ok(()));
    }

    /// 完了を確かめられない場所は、後の回収でも戻らず、領域も返らない。
    #[test]
    fn a_place_whose_zeroing_failed_is_never_reused() {
        let mut places = with_region();
        let first = take(&mut places);
        let zeroing = places.begin_zeroing(first);
        places.wait_for_zeroing(zeroing, Err(()));
        assert!(places.settle(|done| *done).is_empty());
        assert!(places.zeroing.is_empty());
        assert!(places.settle(|_| Ok(true)).is_empty());
        let other = take(&mut places);
        assert_eq!(other.place().0, Place::new(7, 64, 64));
        assert!(places.regions.place(64, 64).expect("valid").is_none());
        places.regions.add(8, "second").expect("region");
        let zeroing = places.begin_zeroing(other);
        places.wait_for_zeroing(zeroing, Ok(true));
        assert!(places.settle(|done| *done).is_empty());
        assert_eq!(places.regions.len(), 2);
    }

    /// 空の領域が 2 つになったら、完了を確かめた呼び出しが余りを返す。未完了の場所がある領域は返らない。
    #[test]
    fn a_surplus_region_is_returned_after_the_last_zeroing() {
        let mut places = with_region();
        let (a, b) = (take(&mut places), take(&mut places));
        places.regions.add(8, "second").expect("region");
        for (range, done) in [(a, Ok(true)), (b, Ok(false))] {
            let zeroing = places.begin_zeroing(range);
            places.wait_for_zeroing(zeroing, done);
        }
        assert!(places.settle(|done| *done).is_empty());
        assert_eq!(places.settle(|_| Ok(true)), [(7, "first")]);
        assert_eq!(places.regions.len(), 1);
    }

    /// 0 で埋めている場所のある領域は空に数えず、完了を確かめた後に数える。
    #[test]
    fn a_region_is_empty_only_after_its_zeroing_is_confirmed() {
        let mut places = with_region();
        let place = take(&mut places);
        let zeroing = places.begin_zeroing(place);
        places.wait_for_zeroing(zeroing, Ok(false));
        assert!(places.settle(|done| *done).is_empty());
        assert_eq!(places.regions.empty_bytes(), 0);
        assert_eq!(places.regions.take_empty(), None);
        assert!(places.settle(|_| Ok(true)).is_empty());
        assert_eq!(places.regions.empty_bytes(), 128);
        assert_eq!(places.regions.take_empty(), Some((7, "first")));
    }

    /// 領域を指す物が残っていれば、メモリを落とさない。
    #[test]
    fn a_shared_region_is_not_released() {
        let memory = Arc::new(());
        let region = Arc::new(RwLock::new(Arc::clone(&memory)));
        let reader = Arc::clone(&region);
        assert!(sole_owner(region).is_none());
        drop(reader);
        assert_eq!(Arc::strong_count(&memory), 2);
        let owned = sole_owner(Arc::new(RwLock::new(Arc::clone(&memory))));
        assert!(owned.is_some_and(|m| Arc::ptr_eq(&m, &memory)));
    }
}
