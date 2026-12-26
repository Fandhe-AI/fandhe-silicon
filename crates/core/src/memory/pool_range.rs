//! 割り当ての方針の値と、区画の範囲の表（device に依らない純粋な値）。
//!
//! 範囲は「生きている → 解放待ち → ゼロ化中 → 空き」の順に進む。範囲の値は進めるたびに消費され、
//! 空きになった位置だけが次の [`PoolRangeTable::allocate`] に渡る（TASK-1799 のポインタ）。

use core::sync::atomic::{AtomicU64, Ordering};

use super::range_set::{EntryState, RangeSet, ReturnOrder};
use crate::error::ContractError;

/// 割り当ての方針。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PoolStrategy {
    /// 取った順に積み、全部が戻ると先頭から取り直す。
    Linear,
    /// 積んだ順の逆に戻す。
    Stack,
    /// 取った順に戻し、末尾まで来たら先頭へ巻き戻る。
    Ring,
    /// 長く生きる範囲向け。位置の低い空きから合うものを取る。
    LongLived,
}

impl PoolStrategy {
    /// この方針の解放を遅延解放の件数に数えるか。`LongLived` だけ数えない。
    #[must_use]
    pub const fn counts_toward_pending_release(self) -> bool {
        match self {
            Self::Linear | Self::Stack | Self::Ring => true,
            Self::LongLived => false,
        }
    }
}

static NEXT_TABLE_ID: AtomicU64 = AtomicU64::new(1);

/// 区画の範囲の表。
///
/// 表は大きさと方針を持ち、範囲の位置だけを計算する（メモリは確保しない）。
///
/// ```
/// use fandhe_silicon_core::memory::{PoolRangeTable, PoolStrategy};
///
/// let mut table = PoolRangeTable::new(256, PoolStrategy::LongLived)?;
/// let range = table.allocate(64, 16)?;
/// assert_eq!((range.offset(), range.size()), (0, 64));
/// let released = table.release(range).map_err(|(e, _)| e)?;
/// // 解放待ちの間は同じ位置が取れない。
/// assert!(table.allocate(256, 1).is_err());
/// let zeroing = table.reclaim(released).map_err(|(e, _)| e)?;
/// assert_eq!((zeroing.offset(), zeroing.size()), (0, 64));
/// table.finish_zeroing(zeroing).map_err(|(e, _)| e)?;
/// assert_eq!(table.allocate(256, 1)?.offset(), 0);
/// # Ok::<(), fandhe_silicon_core::error::ContractError>(())
/// ```
///
/// 範囲の値は複製できない。
///
/// ```compile_fail,E0599
/// use fandhe_silicon_core::memory::PoolRange;
/// fn f(r: PoolRange) { let _ = r.clone(); }
/// ```
///
/// 位置と大きさは読める。
///
/// ```
/// use fandhe_silicon_core::memory::PoolRange;
/// fn f(r: PoolRange) -> (u64, u64) { (r.offset(), r.size()) }
/// ```
#[derive(Debug)]
pub struct PoolRangeTable {
    id: u64,
    byte_len: u64,
    strategy: PoolStrategy,
    set: RangeSet,
}

/// 表から取った、生きている範囲。
#[derive(Debug)]
pub struct PoolRange {
    table: u64,
    id: u64,
    offset: u64,
    size: u64,
}

/// 解放待ちの範囲。
#[derive(Debug)]
pub struct ReleasedRange {
    table: u64,
    id: u64,
    offset: u64,
    size: u64,
}

/// ゼロ化中の範囲。
#[derive(Debug)]
pub struct ZeroingRange {
    table: u64,
    id: u64,
    offset: u64,
    size: u64,
}

macro_rules! range_accessors {
    ($($ty:ident),*) => {$(
        impl $ty {
            /// 表の先頭からの位置（バイト）。
            #[must_use]
            pub fn offset(&self) -> u64 {
                self.offset
            }

            /// 取ったときに渡した大きさ（バイト）。
            #[must_use]
            pub fn size(&self) -> u64 {
                self.size
            }
        }
    )*};
}
range_accessors!(PoolRange, ReleasedRange, ZeroingRange);

fn foreign() -> ContractError {
    ContractError::InvalidArgument("range belongs to another table".to_string())
}

impl PoolRangeTable {
    /// 大きさと方針を指定して表を作る。
    ///
    /// # Errors
    ///
    /// `byte_len` が 0 のとき `InvalidArgument`。
    pub fn new(byte_len: u64, strategy: PoolStrategy) -> Result<Self, ContractError> {
        if byte_len == 0 {
            return Err(ContractError::InvalidArgument(
                "range table size must not be zero".to_string(),
            ));
        }
        let order = match strategy {
            PoolStrategy::Linear => ReturnOrder::Linear,
            PoolStrategy::Stack => ReturnOrder::Stack,
            PoolStrategy::Ring => ReturnOrder::Ring,
            PoolStrategy::LongLived => ReturnOrder::FirstFit,
        };
        Ok(Self {
            id: NEXT_TABLE_ID.fetch_add(1, Ordering::Relaxed),
            byte_len,
            strategy,
            set: RangeSet::new(byte_len, order),
        })
    }

    /// 表の大きさ（バイト）。
    #[must_use]
    pub fn byte_len(&self) -> u64 {
        self.byte_len
    }

    /// 表の方針。
    #[must_use]
    pub fn strategy(&self) -> PoolStrategy {
        self.strategy
    }

    /// 範囲を 1 つ取る。位置は `alignment` の倍数で、大きさは切り上げない。
    ///
    /// # Errors
    ///
    /// - 大きさが 0、`alignment` が 0 または 2 の冪でない、計算があふれるとき `InvalidArgument`
    /// - 入る位置が無いとき `AllocationFailed`
    ///
    /// どちらの場合も表は変わらない。
    pub fn allocate(&mut self, byte_len: u64, alignment: u64) -> Result<PoolRange, ContractError> {
        let (id, offset) = self.set.allocate(byte_len, alignment)?;
        Ok(PoolRange {
            table: self.id,
            id,
            offset,
            size: byte_len,
        })
    }

    /// 位置を指定して範囲を 1 つ取る。`LongLived` の表だけが受ける。
    ///
    /// 取れるのは、`[offset, offset + byte_len)` の全部が空きのときだけ。生きている・解放待ち・ゼロ化中の範囲とは重ねられない。
    ///
    /// ```
    /// use fandhe_silicon_core::memory::{PoolRangeTable, PoolStrategy};
    ///
    /// let mut table = PoolRangeTable::new(256, PoolStrategy::LongLived)?;
    /// let range = table.allocate_at(64, 64, 16)?;
    /// assert_eq!((range.offset(), range.size()), (64, 64));
    /// // 1 バイトでも重なれば取れない。隣り合うのはよい。
    /// assert!(table.allocate_at(127, 1, 1).is_err());
    /// assert!(table.allocate_at(128, 128, 16).is_ok());
    /// # Ok::<(), fandhe_silicon_core::error::ContractError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// 次のどれかのとき `InvalidArgument`。表は変わらない。
    ///
    /// - 表の方針が `LongLived` でない
    /// - 大きさが 0、`alignment` が 0 または 2 の冪でない
    /// - `byte_len + alignment - 1` があふれる
    /// - `offset` が `alignment` の倍数でない
    /// - 終わりがあふれるか、表の大きさを超える
    /// - 空きでない範囲と重なる
    pub fn allocate_at(
        &mut self,
        offset: u64,
        byte_len: u64,
        alignment: u64,
    ) -> Result<PoolRange, ContractError> {
        let id = self.set.allocate_at(offset, byte_len, alignment)?;
        Ok(PoolRange {
            table: self.id,
            id,
            offset,
            size: byte_len,
        })
    }

    /// `alignment` の倍数に始まる、最も長い続いた空きの大きさ（バイト）。無ければ 0。`LongLived` の表だけが受ける。
    ///
    /// 解放待ち・ゼロ化中の範囲は空きに数えない。
    ///
    /// ```
    /// use fandhe_silicon_core::memory::{PoolRangeTable, PoolStrategy};
    ///
    /// let mut table = PoolRangeTable::new(256, PoolStrategy::LongLived)?;
    /// let _low = table.allocate_at(0, 100, 1)?;
    /// assert_eq!(table.largest_free(1)?, 156);
    /// assert_eq!(table.largest_free(64)?, 128);
    /// # Ok::<(), fandhe_silicon_core::error::ContractError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// 表の方針が `LongLived` でないとき、`alignment` が 0 または 2 の冪でないとき `InvalidArgument`。
    pub fn largest_free(&self, alignment: u64) -> Result<u64, ContractError> {
        self.set.largest_free(alignment)
    }

    /// 数える方針での解放待ちの範囲の数。`LongLived` は常に 0。
    ///
    /// ゼロ化中と、`finish_zeroing` を終えた範囲は数えない。
    ///
    /// ```
    /// use fandhe_silicon_core::memory::{PoolRangeTable, PoolStrategy};
    ///
    /// for (strategy, expected) in [(PoolStrategy::LongLived, 0), (PoolStrategy::Linear, 1)] {
    ///     let mut table = PoolRangeTable::new(64, strategy)?;
    ///     assert_eq!(table.counted_pending_releases(), 0);
    ///     let range = table.allocate(32, 1)?;
    ///     let _released = table.release(range).map_err(|(e, _)| e)?;
    ///     assert_eq!(table.counted_pending_releases(), expected);
    /// }
    /// # Ok::<(), fandhe_silicon_core::error::ContractError>(())
    /// ```
    #[must_use]
    pub fn counted_pending_releases(&self) -> u64 {
        if self.strategy.counts_toward_pending_release() {
            self.set.released_count()
        } else {
            0
        }
    }

    /// 生きている範囲を解放待ちにする。
    ///
    /// # Errors
    ///
    /// 別の表の範囲のとき `InvalidArgument`。表は変わらず、渡した範囲の値を誤りと一緒に返すので、元の表で続けられる。
    pub fn release(
        &mut self,
        range: PoolRange,
    ) -> Result<ReleasedRange, (ContractError, PoolRange)> {
        if range.table != self.id {
            return Err((foreign(), range));
        }
        if let Err(error) = self
            .set
            .advance(range.id, EntryState::Live, EntryState::Released)
        {
            return Err((error, range));
        }
        Ok(ReleasedRange {
            table: range.table,
            id: range.id,
            offset: range.offset,
            size: range.size,
        })
    }

    /// 解放待ちの範囲をゼロ化中にする。
    ///
    /// # Errors
    ///
    /// 別の表の範囲のとき `InvalidArgument`。表は変わらず、渡した範囲の値を誤りと一緒に返すので、元の表で続けられる。
    pub fn reclaim(
        &mut self,
        range: ReleasedRange,
    ) -> Result<ZeroingRange, (ContractError, ReleasedRange)> {
        if range.table != self.id {
            return Err((foreign(), range));
        }
        if let Err(error) = self
            .set
            .advance(range.id, EntryState::Released, EntryState::Zeroing)
        {
            return Err((error, range));
        }
        Ok(ZeroingRange {
            table: range.table,
            id: range.id,
            offset: range.offset,
            size: range.size,
        })
    }

    /// ゼロ化を終えた範囲を空きへ戻す。
    ///
    /// # Errors
    ///
    /// 別の表の範囲のとき `InvalidArgument`。表は変わらず、渡した範囲の値を誤りと一緒に返すので、元の表で続けられる。
    pub fn finish_zeroing(
        &mut self,
        range: ZeroingRange,
    ) -> Result<(), (ContractError, ZeroingRange)> {
        if range.table != self.id {
            return Err((foreign(), range));
        }
        self.set.retire(range.id).map_err(|error| (error, range))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [PoolStrategy; 4] = [
        PoolStrategy::Linear,
        PoolStrategy::Stack,
        PoolStrategy::Ring,
        PoolStrategy::LongLived,
    ];

    #[test]
    fn only_long_lived_is_not_counted() {
        for (strategy, expected) in [
            (PoolStrategy::Linear, true),
            (PoolStrategy::Stack, true),
            (PoolStrategy::Ring, true),
            (PoolStrategy::LongLived, false),
        ] {
            assert_eq!(strategy.counts_toward_pending_release(), expected);
        }
    }

    #[test]
    fn pending_release_count_follows_release_reclaim_and_finish() {
        for strategy in ALL {
            let expected = u64::from(strategy.counts_toward_pending_release());
            let mut table = PoolRangeTable::new(64, strategy).unwrap();
            let range = table.allocate(32, 1).unwrap();
            assert_eq!(table.counted_pending_releases(), 0);
            let released = table.release(range).map_err(|(e, _)| e).unwrap();
            assert_eq!(table.counted_pending_releases(), expected);
            let zeroing = table.reclaim(released).map_err(|(e, _)| e).unwrap();
            assert_eq!(table.counted_pending_releases(), 0);
            table.finish_zeroing(zeroing).map_err(|(e, _)| e).unwrap();
            assert_eq!(table.counted_pending_releases(), 0);
        }
    }

    #[test]
    fn three_allocations_do_not_overlap() {
        for strategy in ALL {
            let mut table = PoolRangeTable::new(256, strategy).expect("table");
            let offsets: Vec<u64> = (0..3)
                .map(|_| table.allocate(64, 1).expect("allocate").offset())
                .collect();
            assert_eq!(offsets, [0, 64, 128], "{strategy:?}");
        }
    }

    #[test]
    fn invalid_allocations_leave_table_unchanged() {
        for strategy in ALL {
            let mut table = PoolRangeTable::new(256, strategy).expect("table");
            for (size, alignment) in [(0, 1), (64, 3), (u64::MAX, 2)] {
                assert!(
                    matches!(
                        table.allocate(size, alignment),
                        Err(ContractError::InvalidArgument(_))
                    ),
                    "{strategy:?} {size} {alignment}"
                );
            }
            assert_eq!(table.allocate(64, 1).expect("allocate").offset(), 0);
        }
    }

    #[test]
    fn space_returns_only_after_zeroing() {
        let mut table = PoolRangeTable::new(64, PoolStrategy::LongLived).expect("table");
        let range = table.allocate(64, 1).expect("allocate");
        let released = table.release(range).expect("release");
        assert!(matches!(
            table.allocate(64, 1),
            Err(ContractError::AllocationFailed { .. })
        ));
        let zeroing = table.reclaim(released).expect("reclaim");
        assert!(matches!(
            table.allocate(64, 1),
            Err(ContractError::AllocationFailed { .. })
        ));
        table.finish_zeroing(zeroing).expect("finish");
        assert_eq!(table.allocate(64, 1).expect("allocate").offset(), 0);
    }

    fn finish(table: &mut PoolRangeTable, range: PoolRange) {
        let released = table.release(range).expect("release");
        let zeroing = table.reclaim(released).expect("reclaim");
        table.finish_zeroing(zeroing).expect("finish");
    }

    fn zeroing_of(table: &mut PoolRangeTable, range: PoolRange) -> ZeroingRange {
        let released = table.release(range).expect("release");
        table.reclaim(released).expect("reclaim")
    }

    #[test]
    fn zero_length_table_is_rejected() {
        for strategy in ALL {
            assert!(matches!(
                PoolRangeTable::new(0, strategy),
                Err(ContractError::InvalidArgument(_))
            ));
        }
    }

    #[test]
    fn foreign_range_is_rejected_and_returned() {
        let mut a = PoolRangeTable::new(64, PoolStrategy::Linear).expect("a");
        let mut b = PoolRangeTable::new(64, PoolStrategy::Linear).expect("b");
        let range = a.allocate(64, 1).expect("allocate");
        let (error, range) = b.release(range).expect_err("foreign release");
        assert!(matches!(error, ContractError::InvalidArgument(_)));
        let released = a.release(range).expect("retry on own table");
        let (error, released) = b.reclaim(released).expect_err("foreign reclaim");
        assert!(matches!(error, ContractError::InvalidArgument(_)));
        let zeroing = a.reclaim(released).expect("retry");
        let (error, zeroing) = b.finish_zeroing(zeroing).expect_err("foreign finish");
        assert!(matches!(error, ContractError::InvalidArgument(_)));
        a.finish_zeroing(zeroing).expect("retry");
        assert_eq!(a.allocate(64, 1).expect("allocate").offset(), 0);
    }

    #[test]
    fn linear_reuses_only_after_all_returned() {
        let mut table = PoolRangeTable::new(128, PoolStrategy::Linear).expect("table");
        let r0 = table.allocate(64, 1).expect("r0");
        let r1 = table.allocate(64, 1).expect("r1");
        let z1 = zeroing_of(&mut table, r1);
        table.finish_zeroing(z1).expect("finish");
        assert!(table.allocate(64, 1).is_err());
        finish(&mut table, r0);
        assert_eq!(table.allocate(128, 1).expect("whole").offset(), 0);
    }

    #[test]
    fn stack_returns_in_reverse_order() {
        let mut table = PoolRangeTable::new(192, PoolStrategy::Stack).expect("table");
        let r0 = table.allocate(64, 1).expect("r0");
        let r1 = table.allocate(64, 1).expect("r1");
        let r2 = table.allocate(64, 1).expect("r2");
        finish(&mut table, r0);
        finish(&mut table, r1);
        assert!(table.allocate(64, 1).is_err(), "top is still live");
        finish(&mut table, r2);
        let a = table.allocate(64, 1).expect("a");
        let b = table.allocate(64, 1).expect("b");
        assert_eq!((a.offset(), b.offset()), (0, 64));
    }

    #[test]
    fn ring_wraps_around_without_overlap() {
        let mut table = PoolRangeTable::new(192, PoolStrategy::Ring).expect("table");
        let r0 = table.allocate(64, 1).expect("r0");
        let r1 = table.allocate(64, 1).expect("r1");
        let _r2 = table.allocate(64, 1).expect("r2");
        assert!(table.allocate(64, 1).is_err());
        // 先頭を飛ばして 2 番目を戻しても、先頭が残る間は空かない。
        finish(&mut table, r1);
        assert!(table.allocate(64, 1).is_err());
        finish(&mut table, r0);
        let w = table.allocate(128, 1).expect("wrap");
        assert_eq!(w.offset(), 0);
        assert!(table.allocate(1, 1).is_err(), "would overlap the live tail");
    }

    #[test]
    fn long_lived_fills_gap_out_of_order() {
        let mut table = PoolRangeTable::new(192, PoolStrategy::LongLived).expect("table");
        let r0 = table.allocate(64, 1).expect("r0");
        let r1 = table.allocate(64, 1).expect("r1");
        let r2 = table.allocate(64, 1).expect("r2");
        // ゼロ化の完了は順不同。
        let z1 = zeroing_of(&mut table, r1);
        let z0 = zeroing_of(&mut table, r0);
        table.finish_zeroing(z1).expect("finish 1");
        let gap = table.allocate(64, 1).expect("gap");
        assert_eq!(gap.offset(), 64);
        table.finish_zeroing(z0).expect("finish 0");
        let low = table.allocate(64, 1).expect("low");
        assert_eq!(low.offset(), 0);
        assert_eq!(r2.offset(), 128);
    }
}
