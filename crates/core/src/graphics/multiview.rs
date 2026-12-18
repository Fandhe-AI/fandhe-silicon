//! multiview の view のマスクの値の型の置き場（TASK-2203）。
//!
//! `graphics` モジュールから再公開される（公開のパスは `fandhe_silicon_core::graphics::…`）。
//! 背後実装の API は呼ばず、状態を持たない。

use crate::error::ContractError;

/// view のマスクを表す 32 ビットの値。欄は非公開で、口から作る。`Default` は無い。
///
/// ```
/// use fandhe_silicon_core::graphics::ViewMask;
/// assert_eq!(ViewMask::from_view_count(1).unwrap().bits(), 1);
/// assert_eq!(ViewMask::from_view_count(32).unwrap().bits(), u32::MAX);
/// ```
///
/// 1 から 32 の外の数は拒まれる。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::graphics::ViewMask;
/// for n in [0, 33] {
///     let Err(ContractError::InvalidArgument(m)) = ViewMask::from_view_count(n) else {
///         panic!("must be rejected");
///     };
///     assert!(m.starts_with("view count must be in 1..=32"));
/// }
/// ```
///
/// ```
/// use fandhe_silicon_core::graphics::ViewMask;
/// let m = ViewMask::from_bits(0b101);
/// assert_eq!(m.view_count(), 2);
/// assert_eq!(m.highest_view(), Some(2));
/// assert!(!m.is_full());
/// ```
///
/// 欄は非公開なので、構造体式では作れない。
///
/// ```compile_fail,E0423
/// use fandhe_silicon_core::graphics::ViewMask;
/// let _ = ViewMask(3);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ViewMask(u32);

impl ViewMask {
    /// ビットの値からそのまま作る。失敗しない。0 も作れる。
    #[must_use]
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    /// view の数 `count`（1 から 32）から、下位 `count` ビットが立つ値を作る。
    ///
    /// # Errors
    ///
    /// `count` が 0 または 33 以上のとき `InvalidArgument`（文言の頭は `view count must be in 1..=32`）。
    pub fn from_view_count(count: u32) -> Result<Self, ContractError> {
        if !(1..=32).contains(&count) {
            return Err(ContractError::InvalidArgument(format!(
                "view count must be in 1..=32: {count:?}"
            )));
        }
        Ok(Self(u32::MAX >> (32 - count)))
    }

    /// ビットの値を返す。
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// 立っているビットの数を返す。
    #[must_use]
    pub const fn view_count(self) -> u32 {
        self.0.count_ones()
    }

    /// 立っている最上位のビットの位置を返す。0 のときは `None`。
    #[must_use]
    pub const fn highest_view(self) -> Option<u32> {
        if self.0 == 0 {
            None
        } else {
            Some(31 - self.0.leading_zeros())
        }
    }

    /// 0 でなく、下位から途切れずにビットが立つとき `true`。
    #[must_use]
    pub const fn is_full(self) -> bool {
        self.0 != 0 && self.0.trailing_ones() == self.0.count_ones()
    }
}

#[cfg(test)]
mod tests {
    use super::ViewMask;

    #[test]
    fn view_count_32_is_all_bits() {
        assert_eq!(ViewMask::from_view_count(32).unwrap().bits(), u32::MAX);
    }

    #[test]
    fn view_count_masks_are_full() {
        for n in 1..=32 {
            let m = ViewMask::from_view_count(n).unwrap();
            assert!(m.is_full());
            assert_eq!(m.view_count(), n);
        }
    }

    #[test]
    fn sparse_masks_are_not_full() {
        for bits in [0, 0b10, 0b101, 0x8000_0000] {
            assert!(!ViewMask::from_bits(bits).is_full());
        }
    }

    #[test]
    fn highest_view_covers_zero_and_bounds() {
        assert_eq!(ViewMask::from_bits(0).highest_view(), None);
        assert_eq!(ViewMask::from_bits(1).highest_view(), Some(0));
        assert_eq!(ViewMask::from_bits(0x8000_0000).highest_view(), Some(31));
        assert_eq!(ViewMask::from_bits(u32::MAX).highest_view(), Some(31));
    }
}
