//! 書き込み専用のホストの領域と、その一部へ書くだけの値の置き場。
//!
//! `memory` から再公開される（TASK-2965 のポインタ）。背後実装の API は呼ばない。
//! 範囲の検査は `validate_buffer_range` に委ねる。

use core::fmt;

use super::{MappedRangeMutIter, validate_buffer_range};
use crate::error::ContractError;

/// 書き込みを溜めるホストの領域。作った時点で全バイトが 0。
///
/// 値を手放すまで、作るときに渡した大きさの分のホストのメモリを持つ。複数の値の合計は数えず、上限も当てない。
///
/// 中身を読む口は、背後実装が写すときの [`Self::as_slice`] だけ。書く側には [`StagingSlice`] を渡し、この型は渡さない。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::memory::__BackendStagingRegion;
/// let region = __BackendStagingRegion::new(4).unwrap();
/// assert_eq!(region.as_slice(), &[0; 4]);
/// assert!(matches!(
///     __BackendStagingRegion::new(u64::MAX),
///     Err(ContractError::AllocationFailed { requested_bytes: u64::MAX })
/// ));
/// ```
#[doc(hidden)]
#[allow(non_camel_case_types)]
pub struct __BackendStagingRegion {
    bytes: Vec<u8>,
}

impl __BackendStagingRegion {
    /// `len` バイトの領域を 0 で初期化して作る。長さ 0 も受理する。
    ///
    /// # Errors
    ///
    /// ホストのメモリを確保できないときと、`len` が `usize` に入らないとき、`len` を載せた
    /// `ContractError::AllocationFailed`。
    pub fn new(len: u64) -> Result<Self, ContractError> {
        let failed = || ContractError::AllocationFailed {
            requested_bytes: len,
        };
        let n = usize::try_from(len).map_err(|_| failed())?;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(n).map_err(|_| failed())?;
        bytes.resize(n, 0);
        Ok(Self { bytes })
    }

    /// 領域の全体。背後実装が宛先へ写すときに読む。
    pub fn as_slice(&self) -> &[u8] {
        &self.bytes
    }
}

impl fmt::Debug for __BackendStagingRegion {
    /// 長さだけを出す。中身は出さない。
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("__BackendStagingRegion")
            .field("len", &self.bytes.len())
            .finish()
    }
}

/// 書き込み専用のホストの領域の一部を排他で借り、書くだけの値。
///
/// 欄は非公開で、中身を返す口は無い。次の書き方はどれも型の段階で落ちる。
///
/// ```compile_fail,E0608
/// use fandhe_silicon_core::memory::StagingSlice;
/// fn f(mut part: StagingSlice<'_>) {
///     let _ = part[0];
/// }
/// ```
///
/// ```compile_fail,E0608
/// use fandhe_silicon_core::memory::StagingSlice;
/// fn f(mut part: StagingSlice<'_>) {
///     let _ = &part[..];
/// }
/// ```
///
/// ```compile_fail,E0614
/// use fandhe_silicon_core::memory::StagingSlice;
/// fn f(mut part: StagingSlice<'_>) {
///     let _ = *part;
/// }
/// ```
///
/// ```compile_fail,E0599
/// use fandhe_silicon_core::memory::StagingSlice;
/// fn f(mut part: StagingSlice<'_>) {
///     let _ = part.as_ref();
/// }
/// ```
///
/// ```compile_fail,E0308
/// use fandhe_silicon_core::memory::StagingSlice;
/// fn f(mut part: StagingSlice<'_>) {
///     let s: &[u8] = &part;
///     let _ = s;
/// }
/// ```
///
/// ```compile_fail,E0614
/// use fandhe_silicon_core::memory::StagingSlice;
/// fn f(mut part: StagingSlice<'_>) {
///     for b in part.iter_mut() {
///         let _ = *b;
///     }
/// }
/// ```
///
/// 書く形は通る。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::memory::StagingSlice;
/// fn f(mut part: StagingSlice<'_>) -> Result<(), ContractError> {
///     part.slice(0, 4)?.copy_from_slice(&[1, 2, 3, 4])?;
///     part.write_at(4, 5)?;
///     for b in part.iter_mut() {
///         b.write(0);
///     }
///     Ok(())
/// }
/// ```
///
/// 絞った値が生きている間は、同じ値から次を絞れない。
///
/// ```compile_fail,E0499
/// use fandhe_silicon_core::memory::StagingSlice;
/// fn f(mut part: StagingSlice<'_>) {
///     let a = part.slice(0, 4).unwrap();
///     let b = part.slice(4, 4).unwrap();
///     let _ = (a.len(), b.len());
/// }
/// ```
///
/// 使い切ってから次を絞る形は通る。
///
/// ```
/// use fandhe_silicon_core::memory::StagingSlice;
/// fn f(mut part: StagingSlice<'_>) {
///     let a = part.slice(0, 4).unwrap().len();
///     let b = part.slice(4, 4).unwrap().len();
///     let _ = (a, b);
/// }
/// ```
pub struct StagingSlice<'b> {
    bytes: &'b mut [u8],
}

impl StagingSlice<'_> {
    /// バイト数。失敗しない。
    pub fn len(&self) -> u64 {
        self.bytes.len() as u64
    }

    /// 長さが 0 のとき真。
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// 先頭からの相対で `offset` から `len` バイトを絞った値を返す。長さちょうど・長さ 0 も受理し、整列は求めない。
    ///
    /// # Errors
    ///
    /// 終端 `offset + len` が `u64` であふれるか、この値の長さを超えるとき
    /// `ContractError::InvalidArgument`（`validate_buffer_range` の値のまま）。
    pub fn slice(&mut self, offset: u64, len: u64) -> Result<StagingSlice<'_>, ContractError> {
        validate_buffer_range(offset, len, self.len())?;
        let narrowed = usize::try_from(offset).ok().and_then(|start| {
            let n = usize::try_from(len).ok()?;
            let end = start.checked_add(n)?;
            self.bytes.get_mut(start..end)
        });
        match narrowed {
            Some(bytes) => Ok(StagingSlice { bytes }),
            None => Err(ContractError::InvalidArgument(format!(
                "staging range (offset {offset}, len {len}) does not fit in usize"
            ))),
        }
    }

    /// `src` を全体へ先頭から書く。整列は求めない。
    ///
    /// # Errors
    ///
    /// `src` の長さがこの値の長さと異なるとき `ContractError::InvalidArgument`。このとき何も書かない。
    pub fn copy_from_slice(&mut self, src: &[u8]) -> Result<(), ContractError> {
        if src.len() != self.bytes.len() {
            return Err(ContractError::InvalidArgument(format!(
                "staging copy length mismatch: destination len {}, source len {}",
                self.bytes.len(),
                src.len()
            )));
        }
        self.bytes.copy_from_slice(src);
        Ok(())
    }

    /// 先頭から `index` 番目の 1 バイトへ `value` を書く。
    ///
    /// # Errors
    ///
    /// `index` が長さ以上のとき `ContractError::InvalidArgument`。このとき何も書かない。
    pub fn write_at(&mut self, index: u64, value: u8) -> Result<(), ContractError> {
        match usize::try_from(index)
            .ok()
            .and_then(|i| self.bytes.get_mut(i))
        {
            Some(slot) => {
                *slot = value;
                Ok(())
            }
            None => Err(ContractError::InvalidArgument(format!(
                "staging index {index} out of bounds for len {}",
                self.len()
            ))),
        }
    }

    /// 1 バイトずつの書き口を先頭から順に返す列を作る。要素からも中身は読めない。
    pub fn iter_mut(&mut self) -> MappedRangeMutIter<'_> {
        MappedRangeMutIter::from_init(self.bytes)
    }
}

impl fmt::Debug for StagingSlice<'_> {
    /// 長さだけを出す。中身は出さない。
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StagingSlice")
            .field("len", &self.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 失敗のときに内容が変わらないことを見分けるための、0 でない並び。
    const PATTERN: [u8; 8] = [0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7];

    fn whole(region: &mut __BackendStagingRegion) -> StagingSlice<'_> {
        StagingSlice {
            bytes: &mut region.bytes,
        }
    }

    fn patterned() -> __BackendStagingRegion {
        let mut region = __BackendStagingRegion::new(PATTERN.len() as u64).unwrap();
        whole(&mut region).copy_from_slice(&PATTERN).unwrap();
        region
    }

    fn is_invalid<T>(r: Result<T, ContractError>) -> bool {
        matches!(r, Err(ContractError::InvalidArgument(_)))
    }

    #[test]
    fn new_region_is_zeroed_and_has_the_requested_length() {
        for n in [0u64, 1, 5, 4096] {
            let mut region = __BackendStagingRegion::new(n).unwrap();
            assert_eq!(region.as_slice(), vec![0u8; n as usize]);
            let part = whole(&mut region);
            assert_eq!(part.len(), n);
            assert_eq!(part.is_empty(), n == 0);
        }
    }

    #[test]
    fn region_allocation_failure_reports_the_requested_bytes() {
        for n in [u64::MAX, isize::MAX as u64 + 1] {
            assert_eq!(
                __BackendStagingRegion::new(n).map(|_| ()),
                Err(ContractError::AllocationFailed { requested_bytes: n })
            );
        }
    }

    #[test]
    fn slice_writes_land_at_the_offset_from_the_parent() {
        let mut region = patterned();
        {
            let mut part = whole(&mut region);
            let mut child = part.slice(2, 5).unwrap();
            assert_eq!(child.len(), 5);
            child.slice(1, 2).unwrap().copy_from_slice(&[1, 2]).unwrap();
            child.write_at(4, 3).unwrap();
        }
        assert_eq!(region.as_slice(), &[0xA0, 0xA1, 0xA2, 1, 2, 0xA5, 3, 0xA7]);
    }

    #[test]
    fn slice_accepts_the_exact_end_and_zero_length() {
        let mut region = patterned();
        let mut part = whole(&mut region);
        assert_eq!(part.slice(0, 8).unwrap().len(), 8);
        assert_eq!(part.slice(7, 1).unwrap().len(), 1);
        assert!(part.slice(8, 0).unwrap().is_empty());
        assert!(part.slice(0, 0).unwrap().is_empty());
    }

    #[test]
    fn slice_rejects_ranges_past_the_end_and_overflow() {
        let mut region = patterned();
        let mut part = whole(&mut region);
        for (o, l) in [
            (0, 9),
            (8, 1),
            (9, 0),
            (4, 5),
            (1, u64::MAX),
            (u64::MAX, 1),
            (u64::MAX, u64::MAX),
        ] {
            let got = part.slice(o, l).map(|_| ());
            assert!(is_invalid(got.clone()), "offset {o}, len {l}");
            assert_eq!(got, validate_buffer_range(o, l, 8));
        }
        assert_eq!(part.len(), 8);
        assert_eq!(region.as_slice(), &PATTERN);
    }

    #[test]
    fn child_is_bounded_by_its_own_length() {
        let mut region = patterned();
        {
            let mut part = whole(&mut region);
            let mut child = part.slice(2, 4).unwrap();
            assert!(is_invalid(child.slice(0, 5)));
            assert!(is_invalid(child.slice(4, 1)));
            assert!(is_invalid(child.write_at(4, 1)));
            assert!(is_invalid(child.copy_from_slice(&[1; 6])));
        }
        assert_eq!(region.as_slice(), &PATTERN);
    }

    #[test]
    fn copy_from_slice_rejects_length_mismatch_without_writing() {
        let mut region = patterned();
        {
            let mut part = whole(&mut region);
            assert!(is_invalid(part.copy_from_slice(&[1; 7])));
            assert!(is_invalid(part.copy_from_slice(&[1; 9])));
            assert!(is_invalid(part.copy_from_slice(&[])));
        }
        assert_eq!(region.as_slice(), &PATTERN);
    }

    #[test]
    fn write_at_rejects_out_of_bounds_index_without_writing() {
        let mut region = patterned();
        {
            let mut part = whole(&mut region);
            assert!(is_invalid(part.write_at(8, 1)));
            assert!(is_invalid(part.write_at(u64::MAX, 1)));
        }
        assert_eq!(region.as_slice(), &PATTERN);
        whole(&mut region).write_at(0, 1).unwrap();
        whole(&mut region).write_at(7, 2).unwrap();
        assert_eq!(
            region.as_slice(),
            &[1, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 2]
        );
    }

    #[test]
    fn empty_value_accepts_only_empty_writes() {
        let mut region = __BackendStagingRegion::new(0).unwrap();
        let mut part = whole(&mut region);
        assert_eq!(part.copy_from_slice(&[]), Ok(()));
        assert!(is_invalid(part.copy_from_slice(&[1])));
        assert!(is_invalid(part.write_at(0, 1)));
        assert!(part.slice(0, 0).unwrap().is_empty());
        assert!(is_invalid(part.slice(0, 1)));
        assert!(part.iter_mut().next().is_none());
    }

    #[test]
    fn iter_mut_writes_in_order_and_counts_down() {
        let mut region = patterned();
        {
            let mut part = whole(&mut region);
            let mut child = part.slice(1, 3).unwrap();
            let mut it = child.iter_mut();
            assert_eq!(it.size_hint(), (3, Some(3)));
            it.next().unwrap().write(1);
            // 書かずに捨てた要素のバイトは変わらない。
            let _ = it.next().unwrap();
            assert_eq!(it.len(), 1);
            it.next().unwrap().write(3);
            assert_eq!(it.len(), 0);
            assert!(it.next().is_none());
        }
        assert_eq!(
            region.as_slice(),
            &[0xA0, 1, 0xA2, 3, 0xA4, 0xA5, 0xA6, 0xA7]
        );
    }

    #[test]
    fn debug_shows_lengths_only() {
        let mut region = patterned();
        assert_eq!(format!("{region:?}"), "__BackendStagingRegion { len: 8 }");
        let mut part = whole(&mut region);
        assert_eq!(format!("{part:?}"), "StagingSlice { len: 8 }");
        let mut it = part.iter_mut();
        assert_eq!(format!("{it:?}"), "MappedRangeMutIter { remaining: 8 }");
        assert_eq!(format!("{:?}", it.next().unwrap()), "MappedByteMut { .. }");
    }

    #[test]
    fn values_are_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<__BackendStagingRegion>();
        assert_send_sync::<StagingSlice<'static>>();
    }
}
