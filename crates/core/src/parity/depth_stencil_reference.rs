//! 深度の比較とステンシルの比較の CPU の参照（TASK-2244）。試験から呼ばれる。
//!
//! feature `test-support` と `graphics` の両方があるときだけ公開される。
//! 比較の結果だけを返し、値は書き換えない。

use crate::error::ContractError;
use crate::graphics::CompareFunction;

/// 比較関数を 2 つの値に当てる。`new` が左、`stored` が右。
fn passes<T: PartialOrd>(compare: CompareFunction, new: T, stored: T) -> bool {
    match compare {
        CompareFunction::Never => false,
        CompareFunction::Less => new < stored,
        CompareFunction::Equal => new == stored,
        CompareFunction::LessEqual => new <= stored,
        CompareFunction::Greater => new > stored,
        CompareFunction::NotEqual => new != stored,
        CompareFunction::GreaterEqual => new >= stored,
        CompareFunction::Always => true,
    }
}

/// 深度の比較の結果を返す。`new` が左、`stored` が右。
///
/// 無限大や 0〜1 の外の値も断らずに、そのまま比べる。
///
/// ```
/// use fandhe_silicon_core::graphics::CompareFunction;
/// use fandhe_silicon_core::parity::depth_stencil_reference::reference_depth_compare;
///
/// assert!(reference_depth_compare(CompareFunction::Less, 0.25, 0.5).unwrap());
/// ```
///
/// # Errors
///
/// `new` か `stored` が NaN のときは、比較関数によらず [`ContractError::InvalidArgument`]。
pub fn reference_depth_compare(
    compare: CompareFunction,
    new: f32,
    stored: f32,
) -> Result<bool, ContractError> {
    if new.is_nan() || stored.is_nan() {
        return Err(ContractError::InvalidArgument(format!(
            "depth compare inputs must not be NaN: new {new:?}, stored {stored:?}"
        )));
    }
    Ok(passes(compare, new, stored))
}

/// ステンシルの比較の結果を返す。`reference` が左、`stored` が右。
///
/// `read_mask` と `reference` は `u8` に切り詰め、両方の値に `read_mask` を掛けてから比べる。
/// [`StencilState::is_enabled`](crate::graphics::StencilState::is_enabled) は見ない。
///
/// ```
/// use fandhe_silicon_core::graphics::CompareFunction;
/// use fandhe_silicon_core::parity::depth_stencil_reference::reference_stencil_compare;
///
/// assert!(reference_stencil_compare(CompareFunction::Equal, 0x0f, 0xf1, 0x01));
/// ```
#[must_use]
pub fn reference_stencil_compare(
    compare: CompareFunction,
    read_mask: u32,
    reference: u32,
    stored: u8,
) -> bool {
    // ステンシルの値は 8 ビットなので、上位のビットは意図して捨てる。
    let mask = read_mask as u8;
    passes(compare, reference as u8 & mask, stored & mask)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 比較関数と、左の値が右より小さい・等しい・大きいときの期待。
    const TABLE: [(CompareFunction, bool, bool, bool); 8] = [
        (CompareFunction::Never, false, false, false),
        (CompareFunction::Less, true, false, false),
        (CompareFunction::Equal, false, true, false),
        (CompareFunction::LessEqual, true, true, false),
        (CompareFunction::Greater, false, false, true),
        (CompareFunction::NotEqual, true, false, true),
        (CompareFunction::GreaterEqual, false, true, true),
        (CompareFunction::Always, true, true, true),
    ];

    fn depth(compare: CompareFunction, new: f32, stored: f32) -> bool {
        reference_depth_compare(compare, new, stored).unwrap()
    }

    #[test]
    fn depth_compare_matches_hand_table() {
        for (compare, less, equal, greater) in TABLE {
            assert_eq!(depth(compare, 0.25, 0.5), less, "{compare:?}");
            assert_eq!(depth(compare, 0.5, 0.5), equal, "{compare:?}");
            assert_eq!(depth(compare, 0.75, 0.5), greater, "{compare:?}");
        }
    }

    #[test]
    fn depth_compare_is_not_quantized() {
        let next = f32::from_bits(0.5f32.to_bits() + 1);
        assert!(!depth(CompareFunction::Equal, next, 0.5));
        assert!(depth(CompareFunction::Greater, next, 0.5));
    }

    #[test]
    fn depth_compare_rejects_nan() {
        for (compare, ..) in TABLE {
            for (new, stored) in [(f32::NAN, 0.5), (0.5, f32::NAN), (f32::NAN, f32::NAN)] {
                assert!(
                    matches!(
                        reference_depth_compare(compare, new, stored),
                        Err(ContractError::InvalidArgument(_))
                    ),
                    "{compare:?} {new:?} {stored:?}"
                );
            }
        }
    }

    #[test]
    fn depth_compare_takes_values_outside_unit_range() {
        assert!(depth(CompareFunction::Less, f32::NEG_INFINITY, -1.0));
        assert!(depth(CompareFunction::Greater, f32::INFINITY, 2.0));
        assert!(depth(CompareFunction::Less, -1.0, -0.5));
        assert!(depth(CompareFunction::Greater, 2.0, 1.5));
        assert!(depth(CompareFunction::Equal, f32::INFINITY, f32::INFINITY));
    }

    #[test]
    fn stencil_compare_matches_hand_table() {
        for (compare, less, equal, greater) in TABLE {
            let run = |reference| reference_stencil_compare(compare, 0xff, reference, 2);
            assert_eq!(run(1), less, "{compare:?}");
            assert_eq!(run(2), equal, "{compare:?}");
            assert_eq!(run(3), greater, "{compare:?}");
        }
    }

    #[test]
    fn stencil_compare_masks_both_values() {
        let run = |compare, reference, stored| {
            reference_stencil_compare(compare, 0x0f, reference, stored)
        };
        assert!(run(CompareFunction::Less, 0xf1, 0x02));
        assert!(run(CompareFunction::Greater, 0x01, 0xf0));
    }

    #[test]
    fn stencil_compare_uses_low_eight_bits() {
        let equal = CompareFunction::Equal;
        assert!(reference_stencil_compare(equal, u32::MAX, 0x101, 1));
        assert!(reference_stencil_compare(equal, 0x100, 0x100, 0));
    }

    #[test]
    fn stencil_compare_with_zero_mask() {
        assert!(reference_stencil_compare(CompareFunction::Equal, 0, 3, 7));
        assert!(!reference_stencil_compare(CompareFunction::Less, 0, 3, 7));
    }
}
