//! 一時資源を置く領域の一覧（TASK-326 のポインタ）。
//!
//! 1 つの領域は下位のまとまった確保 1 つで、範囲の使い道は領域ごとの [`PoolRangeTable`] が持つ。
//! 背後実装が、バッファの表と同じ錠の中で呼ぶ。下位の API は呼ばず、`unsafe` を持たない。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{
    BufferUsage, PoolRange, PoolRangeTable, PoolStrategy, ReleasedRange, ZeroingRange,
};

/// 一時資源でも領域に置かず、専用の確保にする用途なら `true`。
pub(crate) fn needs_own_allocation(usage: BufferUsage) -> bool {
    usage.contains(BufferUsage::EXPORTABLE) || usage.contains(BufferUsage::EXPORTABLE_DMA_BUF)
}

/// 一時資源 1 つの場所。`release` → `begin_zeroing` → `finish` の順に 1 度ずつ進め、`finish` した場所だけが次に渡る。
///
/// 途中で落とすと、その場所は二度と渡らない。
#[derive(Debug)]
pub(crate) struct TransientRange {
    region: u64,
    stage: Stage,
}

#[derive(Debug)]
enum Stage {
    Live(PoolRange),
    Released(ReleasedRange),
    Zeroing(ZeroingRange),
}

impl TransientRange {
    /// 領域の番号。
    pub(crate) fn region(&self) -> u64 {
        self.region
    }

    /// 領域の先頭からの位置（バイト）。
    pub(crate) fn offset(&self) -> u64 {
        match &self.stage {
            Stage::Live(range) => range.offset(),
            Stage::Released(range) => range.offset(),
            Stage::Zeroing(range) => range.offset(),
        }
    }

    /// 場所の大きさと状態。検査が読む。
    #[cfg(test)]
    pub(crate) fn place(&self) -> (crate::transient_cases::Place, crate::transient_cases::Held) {
        use crate::transient_cases::{Held, Place};
        let (size, held) = match &self.stage {
            Stage::Live(range) => (range.size(), Held::Live),
            Stage::Released(range) => (range.size(), Held::Released),
            Stage::Zeroing(range) => (range.size(), Held::Zeroing),
        };
        (Place::new(self.region, self.offset(), size), held)
    }
}

/// 領域 1 つ。
#[derive(Debug)]
struct Region<H> {
    number: u64,
    heap: H,
    table: PoolRangeTable,
    /// 空きに戻っていない場所の数。
    held: usize,
}

/// 同じ大きさの領域の一覧。`H` は下位の確保の物。
#[derive(Debug)]
pub(crate) struct TransientRegions<H> {
    region_len: u64,
    regions: Vec<Region<H>>,
}

impl<H> TransientRegions<H> {
    /// `region_len` バイトの領域を並べる、空の一覧。
    pub(crate) fn new(region_len: u64) -> Self {
        Self {
            region_len,
            regions: Vec::new(),
        }
    }

    /// `size` バイトが 1 つの領域に入るか。
    pub(crate) fn fits(&self, size: u64) -> bool {
        size <= self.region_len
    }

    /// 全バイトが 0 の領域を足す。`number` は一覧の中で重ならない番号。
    pub(crate) fn add(&mut self, number: u64, heap: H) -> Result<(), ContractError> {
        let table = PoolRangeTable::new(self.region_len, PoolStrategy::LongLived)?;
        self.regions.push(Region {
            number,
            heap,
            table,
            held: 0,
        });
        Ok(())
    }

    /// `size` バイトの空きを、足した順に領域から探して取る。どの領域にも空きが無ければ `None`。
    ///
    /// 大きさが 0、`alignment` が 2 の冪でない、計算があふれるときは、領域の数に依らず `InvalidArgument`。
    pub(crate) fn place(
        &mut self,
        size: u64,
        alignment: u64,
    ) -> Result<Option<(TransientRange, &H)>, ContractError> {
        // 領域が 1 つも無いと表の検査を通らないので、先に確かめる。
        if size == 0 || !alignment.is_power_of_two() || size.checked_add(alignment - 1).is_none() {
            return Err(ContractError::InvalidArgument(format!(
                "invalid transient request: size {size}, alignment {alignment}"
            )));
        }
        for region in &mut self.regions {
            match region.table.allocate(size, alignment) {
                Ok(range) => {
                    region.held += 1;
                    let range = TransientRange {
                        region: region.number,
                        stage: Stage::Live(range),
                    };
                    return Ok(Some((range, &region.heap)));
                }
                Err(ContractError::AllocationFailed { .. }) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(None)
    }

    /// `size` バイトを置くと、領域の全長の和がいくつ増えるか。いまの空きに置ければ 0、置けなければ領域 1 つ分。何も変えない。
    ///
    /// 0 を返すのは [`Self::place`] が `Some` を返すときに限る。`size` は 1 以上で、領域に入る（[`Self::fits`]）もの。
    /// 使用量の上限の照らしが、場所を取る前に呼ぶ。
    pub(crate) fn growth(&self, size: u64, alignment: u64) -> Result<u64, ContractError> {
        for region in &self.regions {
            if region.table.largest_free(alignment)? >= size {
                return Ok(0);
            }
        }
        Ok(self.region_len)
    }

    fn table(&mut self, number: u64) -> Option<&mut PoolRangeTable> {
        let region = self.regions.iter_mut().find(|r| r.number == number)?;
        Some(&mut region.table)
    }

    /// 生きている場所を解放待ちにする。順の外の場所はそのまま返す。
    pub(crate) fn release(&mut self, range: TransientRange) -> TransientRange {
        let TransientRange { region, stage } = range;
        let stage = match (stage, self.table(region)) {
            (Stage::Live(live), Some(table)) => match table.release(live) {
                Ok(released) => Stage::Released(released),
                Err((_, live)) => Stage::Live(live),
            },
            (stage, _) => stage,
        };
        TransientRange { region, stage }
    }

    /// 解放待ちの場所をゼロ化中にする。使った投入が終わってから呼ぶ。順の外の場所はそのまま返す。
    pub(crate) fn begin_zeroing(&mut self, range: TransientRange) -> TransientRange {
        let TransientRange { region, stage } = range;
        let stage = match (stage, self.table(region)) {
            (Stage::Released(released), Some(table)) => match table.reclaim(released) {
                Ok(zeroing) => Stage::Zeroing(zeroing),
                Err((_, released)) => Stage::Released(released),
            },
            (stage, _) => stage,
        };
        TransientRange { region, stage }
    }

    /// 0 で埋め終えた場所を空きへ戻す。順の外の場所は空きに戻さず、二度と渡さない。
    ///
    /// 戻したことで空の領域が 2 つになったら、その領域を一覧から外して返す（呼び出し側が錠の外で手放す）。
    pub(crate) fn finish(&mut self, range: TransientRange) -> Option<(u64, H)> {
        let index = self.put_back(range)?;
        self.take_surplus(index)
    }

    /// `index` の領域が空で、空の領域が 2 つ以上なら、その領域を一覧から外して返す。
    fn take_surplus(&mut self, index: usize) -> Option<(u64, H)> {
        let empty = self.regions.iter().filter(|r| r.held == 0).count();
        if self.regions[index].held != 0 || empty < 2 {
            return None;
        }
        let region = self.regions.remove(index);
        Some((region.number, region.heap))
    }

    /// ゼロ化中の場所を空きへ戻し、その領域の一覧の中の位置を返す。領域は外さない。順の外の場所は戻さず `None`。
    fn put_back(&mut self, range: TransientRange) -> Option<usize> {
        let Stage::Zeroing(zeroing) = range.stage else {
            return None;
        };
        let index = self.regions.iter().position(|r| r.number == range.region)?;
        let region = &mut self.regions[index];
        region.table.finish_zeroing(zeroing).ok()?;
        region.held = region.held.saturating_sub(1);
        Some(index)
    }

    /// 渡されてから誰も書いていない場所を、0 で埋めずに空きへ戻す。戻り値は [`Self::finish`] と同じ。
    #[cfg_attr(not(feature = "backend-cuda"), allow(dead_code))]
    pub(crate) fn cancel(&mut self, range: TransientRange) -> Option<(u64, H)> {
        let released = self.release(range);
        let zeroing = self.begin_zeroing(released);
        self.finish(zeroing)
    }

    /// 渡されてから誰も書いていない場所を空きへ戻し、いまの空きから取り直す。
    ///
    /// 戻した場所にも置けるので、戻した場所の大きさと整列のままなら場所は `Some`。
    /// 取り直しが別の領域に移って空の領域が 2 つになったら、元の領域を一覧から外して 2 つ目に返す
    /// （呼び出し側が錠の外で手放す）。
    #[cfg_attr(not(feature = "backend-cuda"), allow(dead_code))]
    #[allow(clippy::type_complexity)]
    pub(crate) fn place_again(
        &mut self,
        range: TransientRange,
        size: u64,
        alignment: u64,
    ) -> Result<(Option<(TransientRange, &H)>, Option<(u64, H)>), ContractError> {
        let released = self.release(range);
        let zeroing = self.begin_zeroing(released);
        let index = self.put_back(zeroing);
        // 領域を外す前に、`place` が返す借用を手放す。
        let placed = self.place(size, alignment)?.map(|(range, _)| range);
        let surplus = index.and_then(|index| self.take_surplus(index));
        let placed = placed.and_then(|range| {
            let region = self.regions.iter().find(|r| r.number == range.region)?;
            Some((range, &region.heap))
        });
        Ok((placed, surplus))
    }

    /// 空の領域の全長の和。空きに戻っていない場所（二度と渡さない場所を含む）のある領域は数えない。
    pub(crate) fn empty_bytes(&self) -> u64 {
        self.regions
            .iter()
            .filter(|r| r.held == 0)
            .fold(0, |sum, _| sum.saturating_add(self.region_len))
    }

    /// 空の領域を 1 つ一覧から外し、番号と一緒に返す（呼び出し側が錠の外で手放す）。無ければ `None`。
    pub(crate) fn take_empty(&mut self) -> Option<(u64, H)> {
        let index = self.regions.iter().position(|r| r.held == 0)?;
        let region = self.regions.remove(index);
        Some((region.number, region.heap))
    }

    /// 一覧にある領域の数。
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.regions.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transient_cases::{Held, Place, Table, check_reuse_order};

    const LEN: u64 = 256;

    #[test]
    fn only_export_usages_need_their_own_allocation() {
        let exports = [BufferUsage::EXPORTABLE, BufferUsage::EXPORTABLE_DMA_BUF];
        assert!(!needs_own_allocation(BufferUsage::empty()));
        assert!(!needs_own_allocation(BufferUsage::STORAGE));
        for usage in exports {
            assert!(needs_own_allocation(usage), "{usage:?}");
            assert!(
                needs_own_allocation(usage | BufferUsage::STORAGE),
                "{usage:?}"
            );
        }
        assert!(needs_own_allocation(exports[0] | exports[1]));
    }

    fn regions(count: u64) -> TransientRegions<u64> {
        let mut regions = TransientRegions::new(LEN);
        for number in 0..count {
            regions.add(number, number * 100).expect("add");
        }
        regions
    }

    fn place(regions: &mut TransientRegions<u64>, size: u64) -> TransientRange {
        regions.place(size, 1).expect("valid").expect("free").0
    }

    fn put_back(regions: &mut TransientRegions<u64>, range: TransientRange) -> Option<(u64, u64)> {
        let released = regions.release(range);
        let zeroing = regions.begin_zeroing(released);
        regions.finish(zeroing)
    }

    /// 製品の一覧を、共通の筋書きに掛ける形にしたもの。
    struct Real {
        regions: TransientRegions<u64>,
        ranges: Vec<Option<TransientRange>>,
    }

    impl Table for Real {
        fn allocate(&mut self, size: u64) -> Option<Place> {
            let (range, _) = self.regions.place(size, 1).expect("valid")?;
            let place = range.place().0;
            self.ranges.push(Some(range));
            Some(place)
        }
        fn advance(&mut self, index: usize) {
            let range = self.ranges[index].take().expect("held");
            self.ranges[index] = match range.place().1 {
                Held::Live => Some(self.regions.release(range)),
                Held::Released => Some(self.regions.begin_zeroing(range)),
                Held::Zeroing => {
                    assert_eq!(self.regions.finish(range), None);
                    None
                }
            };
        }
        fn held(&self) -> Vec<(Place, Held)> {
            self.ranges
                .iter()
                .flatten()
                .map(TransientRange::place)
                .collect()
        }
    }

    #[test]
    fn a_place_is_handed_out_again_only_after_zeroing() {
        let mut table = Real {
            regions: regions(1),
            ranges: Vec::new(),
        };
        assert_eq!(check_reuse_order(&mut table, LEN / 4), Ok(()));
    }

    #[test]
    fn places_come_from_the_first_region_with_room() {
        let mut regions = regions(2);
        assert_eq!(regions.growth(LEN, 1), Ok(0));
        let a = place(&mut regions, 200);
        let b = place(&mut regions, 100);
        // 空きは領域ごとに見る。分かれた空きの和（56 + 156）では置けない。
        assert_eq!(regions.growth(156, 1), Ok(0));
        assert_eq!(regions.growth(157, 1), Ok(LEN));
        // 整列で先頭が後ろへずれる分は、空きに数えない（2 つ目の領域の空きは 100 から、64 の倍数では 128 から）。
        assert_eq!(regions.growth(128, 64), Ok(0));
        assert_eq!(regions.growth(129, 64), Ok(LEN));
        let c = place(&mut regions, 56);
        assert_eq!((a.region(), a.offset()), (0, 0));
        assert_eq!((b.region(), b.offset()), (1, 0));
        assert_eq!((c.region(), c.offset()), (0, 200));
        assert!(matches!(regions.place(200, 1), Ok(None)));
        assert!(regions.fits(LEN) && !regions.fits(LEN + 1));
        assert!(matches!(regions.place(LEN + 1, 1), Ok(None)));
    }

    /// 領域の物は、場所と同じ領域のもの。
    #[test]
    fn the_heap_belongs_to_the_same_region() {
        let mut regions = regions(2);
        for expected in [(0, 0), (1, 100)] {
            let (range, heap) = regions.place(LEN, 1).expect("valid").expect("free");
            assert_eq!((range.region(), *heap), expected);
        }
    }

    #[test]
    fn invalid_requests_are_errors() {
        for count in [0, 1] {
            let mut regions = regions(count);
            for (size, alignment) in [(0, 1), (8, 0), (8, 3), (u64::MAX, 2)] {
                assert!(matches!(
                    regions.place(size, alignment),
                    Err(ContractError::InvalidArgument(_))
                ));
            }
        }
        let mut regions = regions(1);
        assert_eq!(place(&mut regions, LEN).offset(), 0);
    }

    /// 数えて外すのは空の領域だけで、空きに戻っていない場所や、途中で落とした場所のある領域は残る。
    #[test]
    fn only_empty_regions_are_counted_and_taken() {
        let mut regions = regions(2);
        assert_eq!(regions.empty_bytes(), 2 * LEN);
        let first = place(&mut regions, LEN);
        assert_eq!(regions.empty_bytes(), LEN);
        assert_eq!(regions.take_empty(), Some((1, 100)));
        assert_eq!((regions.empty_bytes(), regions.take_empty()), (0, None));
        let first = regions.release(first);
        assert_eq!((regions.empty_bytes(), regions.take_empty()), (0, None));
        let first = regions.begin_zeroing(first);
        assert_eq!((regions.empty_bytes(), regions.take_empty()), (0, None));
        assert_eq!(regions.finish(first), None);
        assert_eq!(regions.empty_bytes(), LEN);
        let _ = place(&mut regions, 1);
        assert_eq!((regions.empty_bytes(), regions.take_empty()), (0, None));
        assert_eq!(regions.len(), 1);
    }

    /// 書いていない場所は、0 で埋めずに空きへ戻る。取り直しは前の方の空きを使い、空の領域が 1 つなら外さない。
    #[test]
    fn an_unused_place_is_cancelled_or_placed_again() {
        let mut regions = regions(2);
        let first = place(&mut regions, 64);
        let unused = place(&mut regions, 64);
        assert_eq!(put_back(&mut regions, first), None);
        let (placed, surplus) = regions.place_again(unused, 64, 1).expect("valid");
        assert_eq!(surplus, None);
        let (again, heap) = placed.expect("room");
        assert_eq!((again.region(), again.offset(), *heap), (0, 0, 0));
        assert_eq!((regions.len(), regions.empty_bytes()), (2, LEN));
        // 取り直した場所のほかに、空きに戻っていない場所は無い。
        assert_eq!(regions.growth(LEN - 64, 1), Ok(0));
        // 戻して空の領域が 2 つになれば、余りを返す。
        assert_eq!(regions.cancel(again), Some((0, 0)));
        assert_eq!((regions.len(), regions.empty_bytes()), (1, LEN));
    }

    /// 取り直しが前の領域に移り、元の領域が 2 つ目の空の領域になれば、それを返す。
    #[test]
    fn placing_again_returns_the_region_it_leaves_surplus() {
        let mut regions = regions(3);
        let first = place(&mut regions, 128);
        let _live = place(&mut regions, 128);
        let second = place(&mut regions, LEN);
        let unused = place(&mut regions, 128);
        assert_eq!((second.region(), unused.region()), (1, 2));
        assert_eq!(put_back(&mut regions, first), None);
        assert_eq!(put_back(&mut regions, second), None);
        let (placed, surplus) = regions.place_again(unused, 128, 1).expect("valid");
        let (again, heap) = placed.expect("room");
        assert_eq!((again.region(), again.offset(), *heap), (0, 0, 0));
        assert_eq!(surplus, Some((2, 200)));
        assert_eq!((regions.len(), regions.empty_bytes()), (2, LEN));
    }

    /// 空の領域は 1 つだけ残し、使っている領域は外さない。
    #[test]
    fn only_one_empty_region_is_kept() {
        let mut regions = regions(3);
        let ranges: Vec<_> = (0..3).map(|_| place(&mut regions, LEN)).collect();
        let mut returned = Vec::new();
        for range in ranges {
            returned.extend(put_back(&mut regions, range));
        }
        assert_eq!(returned, [(1, 100), (2, 200)]);
        assert_eq!(regions.len(), 1);
        // 領域を返しても、残した空の領域に置ける。
        assert_eq!(regions.growth(LEN, 1), Ok(0));
        assert_eq!(place(&mut regions, LEN).region(), 0);
    }

    /// 場所が 1 つでも残っている領域は、ほかに空の領域がいくつあっても返らない。
    #[test]
    fn a_region_in_use_is_never_returned() {
        let mut regions = regions(3);
        let first = place(&mut regions, 64);
        let second = place(&mut regions, 64);
        assert_eq!((first.region(), second.region()), (0, 0));
        assert_eq!(put_back(&mut regions, first), None);
        assert_eq!(regions.len(), 3);
        assert_eq!(put_back(&mut regions, second), Some((0, 0)));
    }

    /// 順を飛ばした場所と途中で落とした場所は、空きに戻らず、領域も外れない。
    #[test]
    fn a_skipped_or_dropped_place_is_never_reused() {
        let mut regions = regions(2);
        let live = place(&mut regions, LEN);
        assert_eq!(regions.finish(live), None);
        let live = place(&mut regions, LEN);
        let still_live = regions.begin_zeroing(live);
        assert_eq!(still_live.place().1, Held::Live);
        // 返った場所をここで落とす。
        assert_eq!(regions.release(still_live).place().1, Held::Released);
        assert!(matches!(regions.place(1, 1), Ok(None)));
        assert_eq!(regions.growth(1, 1), Ok(LEN));
        assert_eq!(regions.len(), 2);
    }

    /// 外した領域の番号の場所や別の一覧の場所を渡しても、何も空かない。
    #[test]
    fn a_place_of_another_list_changes_nothing() {
        let (mut own, mut other) = (regions(1), regions(1));
        let kept = place(&mut own, LEN);
        let foreign = place(&mut other, LEN);
        let foreign = own.release(foreign);
        assert_eq!(foreign.place().1, Held::Live);
        assert_eq!(own.finish(foreign), None);
        assert!(matches!(own.place(1, 1), Ok(None)));
        assert_eq!(kept.offset(), 0);
    }
}
