//! 明示のヒープの一覧と、ヒープの中の場所の進み方（TASK-1817 のポインタ）。
//!
//! どの場所が空きかはヒープごとの [`PoolRangeTable`] が持つ。呼び出し側が指定した位置は、ここで空きと照らしてからだけ
//! 下位へ渡る。下位は重なりを見ないので、置いたバッファどうしが重ならないことはこの表に依る。
//! 背後実装が、バッファの表と同じ錠の中で呼ぶ。下位の API は呼ばず、`unsafe` を持たない。

use std::collections::BTreeMap;

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{
    BufferUsage, PoolRange, PoolRangeTable, PoolStrategy, PurgeableState, ReleasedRange,
    ZeroingRange,
};

/// 置いたバッファ 1 つの場所。`release` → `begin_zeroing` → `finish` の順に 1 度ずつ進め、`finish` した場所だけが次に渡る。
///
/// 途中で落とすと、その場所は二度と渡らない。
#[derive(Debug)]
pub(super) struct HeapPlace {
    heap: u64,
    offset: u64,
    stage: Stage,
}

#[derive(Debug)]
enum Stage {
    Live(PoolRange),
    Released(ReleasedRange),
    Zeroing(ZeroingRange),
}

impl HeapPlace {
    /// ヒープの番号。
    pub(super) fn heap(&self) -> u64 {
        self.heap
    }

    /// ヒープの先頭からの位置（バイト）。
    pub(super) fn offset(&self) -> u64 {
        self.offset
    }
}

/// ヒープ 1 つ。
#[derive(Debug)]
struct Heap<H> {
    native: H,
    table: PoolRangeTable,
    generation: u64,
    usage: BufferUsage,
    /// 空きに戻っていない場所の数。
    held: usize,
    /// 解放を受けたか。受けた後は新しい場所を渡さない。
    released: bool,
}

/// Metal の purgeable の状態の生の値を写す。3 つの状態のほかの値は `BackendFailure`。
pub(super) fn purgeable_state(raw: u64) -> Result<PurgeableState, ContractError> {
    match raw {
        2 => Ok(PurgeableState::NonVolatile),
        3 => Ok(PurgeableState::Volatile),
        4 => Ok(PurgeableState::Empty),
        _ => Err(ContractError::BackendFailure {
            op: "heap_purgeable_state",
            backend: BackendKind::Metal,
            detail: format!("unknown purgeable state value {raw}"),
        }),
    }
}

/// ヒープの一覧。鍵は背後実装が払い出す番号で、使い直さない。`H` は下位の確保の物。
#[derive(Debug)]
pub(super) struct HeapList<H> {
    heaps: BTreeMap<u64, Heap<H>>,
}

fn unknown() -> ContractError {
    ContractError::InvalidArgument("heap handle is not in this device's table".into())
}

impl<H> HeapList<H> {
    pub(super) fn new() -> Self {
        Self {
            heaps: BTreeMap::new(),
        }
    }

    /// 全バイトが 0 のヒープを足す。`number` は一覧の中で重ならない番号。
    pub(super) fn add(
        &mut self,
        number: u64,
        native: H,
        byte_len: u64,
        generation: u64,
        usage: BufferUsage,
    ) -> Result<(), ContractError> {
        let table = PoolRangeTable::new(byte_len, PoolStrategy::LongLived)?;
        self.heaps.insert(
            number,
            Heap {
                native,
                table,
                generation,
                usage,
                held: 0,
                released: false,
            },
        );
        Ok(())
    }

    /// ハンドルが指す、解放を受けていないヒープ。
    fn open(&mut self, number: u64, generation: u64) -> Result<&mut Heap<H>, ContractError> {
        let heap = self.heaps.get_mut(&number).ok_or_else(unknown)?;
        if heap.released {
            return Err(unknown());
        }
        if heap.generation != generation {
            return Err(ContractError::InvalidArgument(
                "heap handle generation does not match this device".into(),
            ));
        }
        Ok(heap)
    }

    /// ハンドルが指す、解放を受けていないヒープの下位の物。
    pub(super) fn native(&mut self, number: u64, generation: u64) -> Result<&H, ContractError> {
        Ok(&self.open(number, generation)?.native)
    }

    /// ヒープを作ったときの用途。
    pub(super) fn usage(
        &mut self,
        number: u64,
        generation: u64,
    ) -> Result<BufferUsage, ContractError> {
        Ok(self.open(number, generation)?.usage)
    }

    /// `offset` から `size` バイトの場所を取る。全部が空きでなければ取らず、何も変えない。
    pub(super) fn take_at(
        &mut self,
        number: u64,
        generation: u64,
        offset: u64,
        size: u64,
        alignment: u64,
    ) -> Result<(HeapPlace, &H), ContractError> {
        let heap = self.open(number, generation)?;
        let range = heap.table.allocate_at(offset, size, alignment)?;
        heap.held += 1;
        let place = HeapPlace {
            heap: number,
            offset,
            stage: Stage::Live(range),
        };
        Ok((place, &heap.native))
    }

    /// `alignment` の整列で置ける、続いた空きの最大の大きさ。解放待ちとゼロ化中の場所は空きに数えない。
    pub(super) fn largest_free(
        &mut self,
        number: u64,
        generation: u64,
        alignment: u64,
    ) -> Result<u64, ContractError> {
        self.open(number, generation)?.table.largest_free(alignment)
    }

    /// 持っているヒープの大きさ。解放を受けて、場所が残っている物も答える。
    pub(super) fn byte_len(&self, number: u64) -> Option<u64> {
        self.heaps.get(&number).map(|heap| heap.table.byte_len())
    }

    /// 生きている場所を解放待ちにする。順の外の場所はそのまま返す。
    pub(super) fn release(&mut self, place: HeapPlace) -> HeapPlace {
        let HeapPlace {
            heap: number,
            offset,
            stage,
        } = place;
        let stage = match (stage, self.heaps.get_mut(&number)) {
            (Stage::Live(live), Some(heap)) => match heap.table.release(live) {
                Ok(released) => Stage::Released(released),
                Err((_, live)) => Stage::Live(live),
            },
            (stage, _) => stage,
        };
        HeapPlace {
            heap: number,
            offset,
            stage,
        }
    }

    /// 解放待ちの場所をゼロ化中にする。使った投入が終わってから呼ぶ。順の外の場所はそのまま返す。
    pub(super) fn begin_zeroing(&mut self, place: HeapPlace) -> HeapPlace {
        let HeapPlace {
            heap: number,
            offset,
            stage,
        } = place;
        let stage = match (stage, self.heaps.get_mut(&number)) {
            (Stage::Released(released), Some(heap)) => match heap.table.reclaim(released) {
                Ok(zeroing) => Stage::Zeroing(zeroing),
                Err((_, released)) => Stage::Released(released),
            },
            (stage, _) => stage,
        };
        HeapPlace {
            heap: number,
            offset,
            stage,
        }
    }

    /// 場所を指す物を手放した後の扱いを、0 で埋められたかで決める。戻り値は [`Self::finish`] と同じ。
    pub(super) fn settle(&mut self, place: HeapPlace, zeroed: bool) -> Option<(u64, H)> {
        if zeroed {
            self.finish(place)
        } else {
            self.abandon(place)
        }
    }

    /// 下位の物を落とさずに一覧を空にする。忘れた対応付けのビューがある device の `Drop` が呼ぶ。
    pub(super) fn forget_all(&mut self) {
        std::mem::forget(std::mem::take(&mut self.heaps));
    }

    /// 0 で埋め終え、場所を指す物を手放した場所を空きへ戻す。順の外の場所は空きに戻さない。
    ///
    /// 解放を受けたヒープの最後の場所なら、ヒープを一覧から外して番号と一緒に返す（呼び出し側が錠の外で手放す）。
    pub(super) fn finish(&mut self, place: HeapPlace) -> Option<(u64, H)> {
        let Stage::Zeroing(zeroing) = place.stage else {
            return None;
        };
        let heap = self.heaps.get_mut(&place.heap)?;
        heap.table.finish_zeroing(zeroing).ok()?;
        heap.held = heap.held.saturating_sub(1);
        self.take_gone(place.heap)
    }

    /// 渡されてから誰も書いていない場所を、0 で埋めずに空きへ戻す。戻り値は [`Self::finish`] と同じ。
    pub(super) fn cancel(&mut self, place: HeapPlace) -> Option<(u64, H)> {
        let released = self.release(place);
        let zeroing = self.begin_zeroing(released);
        self.finish(zeroing)
    }

    /// 0 で埋められなかった場所を捨てる。範囲の表では空きに戻さないので、この場所は二度と渡らない。
    /// 場所を指す物を手放した後に呼ぶ。
    ///
    /// ヒープを手放すのを妨げる数からは外すので、解放を受けたヒープの最後の場所なら返す。
    pub(super) fn abandon(&mut self, place: HeapPlace) -> Option<(u64, H)> {
        let heap = self.heaps.get_mut(&place.heap)?;
        heap.held = heap.held.saturating_sub(1);
        self.take_gone(place.heap)
    }

    /// ヒープの解放を受ける。場所が残っていなければ、一覧から外して返す。
    /// 一覧に無いハンドルと世代の違うハンドルは何も変えない。
    pub(super) fn release_heap(&mut self, number: u64, generation: u64) -> Option<(u64, H)> {
        self.open(number, generation).ok()?.released = true;
        self.take_gone(number)
    }

    /// 解放を受けて場所が残っていないヒープを、一覧から外して返す。
    fn take_gone(&mut self, number: u64) -> Option<(u64, H)> {
        let heap = self.heaps.get(&number)?;
        if !heap.released || heap.held != 0 {
            return None;
        }
        self.heaps.remove(&number).map(|heap| (number, heap.native))
    }
}

/// 場所を指す `buffer` を片づける順。`zero` で 0 に埋め、`buffer` を手放し、その後に `settle` で場所の扱いを決める。
/// `settle` には、0 で埋められたかを渡す。
pub(super) fn retire_place<B>(buffer: B, zero: impl FnOnce(&B) -> bool, settle: impl FnOnce(bool)) {
    let zeroed = zero(&buffer);
    // 場所を指す物が残ったまま、次へ渡さない。
    drop(buffer);
    settle(zeroed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const LEN: u64 = 256;

    fn list() -> HeapList<&'static str> {
        let mut heaps = HeapList::new();
        heaps
            .add(1, "native", LEN, 7, BufferUsage::STORAGE)
            .expect("add");
        heaps
    }

    fn take(
        heaps: &mut HeapList<&'static str>,
        offset: u64,
        size: u64,
    ) -> Result<HeapPlace, ContractError> {
        heaps
            .take_at(1, 7, offset, size, 16)
            .map(|(place, _)| place)
    }

    fn free(heaps: &mut HeapList<&'static str>, place: HeapPlace) -> Option<(u64, &'static str)> {
        let released = heaps.release(place);
        let zeroing = heaps.begin_zeroing(released);
        heaps.finish(zeroing)
    }

    fn is_invalid<T>(result: Result<T, ContractError>) -> bool {
        matches!(result, Err(ContractError::InvalidArgument(_)))
    }

    // TASK-1817 のポインタ。
    #[test]
    fn overlapping_and_misaligned_places_are_refused_and_change_nothing() {
        let mut heaps = list();
        let _held = take(&mut heaps, 64, 64).expect("free place");
        for (offset, size) in [(64, 16), (112, 32), (48, 32), (8, 16), (240, 32)] {
            assert!(
                is_invalid(take(&mut heaps, offset, size)),
                "{offset} {size}"
            );
        }
        assert_eq!(heaps.largest_free(1, 7, 16), Ok(128));
        assert!(take(&mut heaps, 0, 64).is_ok());
        assert!(take(&mut heaps, 128, 128).is_ok());
    }

    // TASK-1817 のポインタ。
    #[test]
    fn a_place_comes_back_only_after_release_zeroing_and_finish() {
        let mut heaps = list();
        let place = take(&mut heaps, 0, LEN).expect("free place");
        let released = heaps.release(place);
        assert!(is_invalid(take(&mut heaps, 0, 16)));
        assert_eq!(heaps.largest_free(1, 7, 1), Ok(0));
        let zeroing = heaps.begin_zeroing(released);
        assert!(is_invalid(take(&mut heaps, 0, 16)));
        assert_eq!(heaps.largest_free(1, 7, 1), Ok(0));
        assert_eq!(heaps.finish(zeroing), None);
        assert!(take(&mut heaps, 0, LEN).is_ok());
    }

    // TASK-1817 のポインタ。
    #[test]
    fn a_place_that_skips_a_stage_is_not_given_again() {
        let mut heaps = list();
        let live = take(&mut heaps, 0, 64).expect("free place");
        assert_eq!(heaps.finish(live), None);
        let released = take(&mut heaps, 64, 64).expect("free place");
        let released = heaps.release(released);
        assert_eq!(heaps.finish(released), None);
        assert!(is_invalid(take(&mut heaps, 0, 16)));
        assert!(is_invalid(take(&mut heaps, 64, 16)));
    }

    // TASK-1817 のポインタ。
    #[test]
    fn a_released_heap_goes_away_with_its_last_place() {
        let mut heaps = list();
        let first = take(&mut heaps, 0, 64).expect("free place");
        let second = take(&mut heaps, 64, 64).expect("free place");
        assert_eq!(heaps.release_heap(1, 7), None);
        assert_eq!(free(&mut heaps, first), None);
        assert_eq!(heaps.byte_len(1), Some(LEN));
        assert_eq!(free(&mut heaps, second), Some((1, "native")));
        assert_eq!(heaps.byte_len(1), None);

        let mut empty = list();
        assert_eq!(empty.release_heap(1, 7), Some((1, "native")));
    }

    // TASK-1817 のポインタ。
    #[test]
    fn a_released_heap_takes_no_new_buffer() {
        let mut heaps = list();
        let _held = take(&mut heaps, 0, 64).expect("free place");
        assert_eq!(heaps.release_heap(1, 7), None);
        assert!(is_invalid(take(&mut heaps, 64, 64)));
        assert!(is_invalid(heaps.usage(1, 7)));
        assert!(is_invalid(heaps.largest_free(1, 7, 1)));
        assert!(is_invalid(heaps.native(1, 7)));
    }

    // TASK-1817 のポインタ。
    #[test]
    fn a_heap_that_was_not_released_stays_without_places() {
        let mut heaps = list();
        let place = take(&mut heaps, 0, 64).expect("free place");
        assert_eq!(free(&mut heaps, place), None);
        assert_eq!(heaps.byte_len(1), Some(LEN));
    }

    // TASK-1817 のポインタ。
    #[test]
    fn a_place_that_could_not_be_zeroed_is_never_given_again() {
        let mut heaps = list();
        let place = take(&mut heaps, 0, 64).expect("free place");
        let released = heaps.release(place);
        let zeroing = heaps.begin_zeroing(released);
        assert_eq!(heaps.abandon(zeroing), None);
        assert!(is_invalid(take(&mut heaps, 0, 16)));
        assert_eq!(heaps.largest_free(1, 7, 1), Ok(LEN - 64));
        // この場所だけが残るヒープは、解放を受ければ手放せる。
        assert_eq!(heaps.release_heap(1, 7), Some((1, "native")));
    }

    // TASK-1817 のポインタ。
    #[test]
    fn a_cancelled_place_is_free_and_can_let_a_released_heap_go() {
        let mut heaps = list();
        let place = take(&mut heaps, 0, 64).expect("free place");
        assert_eq!(heaps.cancel(place), None);
        let place = take(&mut heaps, 0, 64).expect("free again");
        assert_eq!(heaps.release_heap(1, 7), None);
        assert_eq!(heaps.cancel(place), Some((1, "native")));
    }

    // TASK-1817 のポインタ。
    #[test]
    fn unknown_numbers_and_other_generations_are_refused() {
        let mut heaps = list();
        assert!(is_invalid(heaps.usage(2, 7)));
        assert!(is_invalid(heaps.usage(1, 8)));
        assert!(is_invalid(heaps.take_at(1, 8, 0, 16, 16)));
        assert_eq!(heaps.release_heap(1, 8), None);
        assert_eq!(heaps.release_heap(2, 7), None);
        assert_eq!(heaps.usage(1, 7), Ok(BufferUsage::STORAGE));
        assert!(is_invalid(heaps.native(2, 7)));
        assert!(is_invalid(heaps.native(1, 8)));
        assert_eq!(heaps.native(1, 7), Ok(&"native"));
    }

    // TASK-1817 のポインタ。
    #[test]
    fn raw_purgeable_values_map_to_the_closed_states() {
        for (raw, state) in [
            (2, PurgeableState::NonVolatile),
            (3, PurgeableState::Volatile),
            (4, PurgeableState::Empty),
        ] {
            assert_eq!(purgeable_state(raw), Ok(state), "{raw}");
        }
        for raw in [0, 1, 5, u64::MAX] {
            assert!(
                matches!(
                    purgeable_state(raw),
                    Err(ContractError::BackendFailure {
                        op: "heap_purgeable_state",
                        backend: BackendKind::Metal,
                        ..
                    })
                ),
                "{raw}"
            );
        }
    }

    // TASK-1817 のポインタ。
    #[test]
    fn the_result_of_zeroing_decides_whether_the_place_comes_back() {
        for (zeroed, largest) in [(true, LEN), (false, LEN - 64)] {
            let mut heaps = list();
            let place = take(&mut heaps, 0, 64).expect("free place");
            let released = heaps.release(place);
            let zeroing = heaps.begin_zeroing(released);
            assert_eq!(heaps.settle(zeroing, zeroed), None);
            assert_eq!(heaps.largest_free(1, 7, 1), Ok(largest), "{zeroed}");
        }
    }

    // TASK-1817 のポインタ。
    #[test]
    fn forgetting_the_list_keeps_every_heap() {
        let native = std::rc::Rc::new(());
        let mut heaps = HeapList::new();
        heaps
            .add(1, native.clone(), LEN, 7, BufferUsage::STORAGE)
            .expect("add");
        heaps.forget_all();
        assert_eq!(heaps.byte_len(1), None);
        drop(heaps);
        assert_eq!(std::rc::Rc::strong_count(&native), 2);
    }

    // TASK-1817 のポインタ。
    #[test]
    fn dropping_the_list_drops_every_heap_with_or_without_places() {
        let native = std::rc::Rc::new(());
        let mut heaps = HeapList::new();
        for number in [1, 2] {
            heaps
                .add(number, native.clone(), LEN, 7, BufferUsage::STORAGE)
                .expect("add");
        }
        let _held = heaps.take_at(1, 7, 0, 64, 16).map(|(place, _)| place);
        drop(heaps);
        assert_eq!(std::rc::Rc::strong_count(&native), 1);
    }

    // TASK-1817 のポインタ。
    #[test]
    fn a_retired_place_is_zeroed_then_dropped_then_settled() {
        struct Logged<'a>(&'a RefCell<Vec<&'static str>>);
        impl Drop for Logged<'_> {
            fn drop(&mut self) {
                self.0.borrow_mut().push("drop");
            }
        }
        for zeroed in [true, false] {
            let log = RefCell::new(Vec::new());
            retire_place(
                Logged(&log),
                |_| {
                    log.borrow_mut().push("zero");
                    zeroed
                },
                |settled| {
                    assert_eq!(settled, zeroed);
                    log.borrow_mut().push("settle");
                },
            );
            assert_eq!(*log.borrow(), ["zero", "drop", "settle"]);
        }
    }
}
