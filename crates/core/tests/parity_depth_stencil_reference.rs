//! 深度とステンシルの参照 `parity::depth_stencil_reference`（TASK-2244）の結合試験。
//!
//! 期待は手で書いた表で持つ。

use fandhe_silicon_core::graphics::CompareFunction;
use fandhe_silicon_core::parity::depth_stencil_reference::{
    reference_depth_compare, reference_stencil_compare,
};

/// 比較関数と、左の値が右より小さい・等しい・大きいときの期待。
const EXPECTED: [(CompareFunction, [bool; 3]); 8] = [
    (CompareFunction::Never, [false, false, false]),
    (CompareFunction::Less, [true, false, false]),
    (CompareFunction::Equal, [false, true, false]),
    (CompareFunction::LessEqual, [true, true, false]),
    (CompareFunction::Greater, [false, false, true]),
    (CompareFunction::NotEqual, [true, false, true]),
    (CompareFunction::GreaterEqual, [false, true, true]),
    (CompareFunction::Always, [true, true, true]),
];

#[test]
fn depth_compare_puts_the_new_value_on_the_left() {
    let stored = 0.5f32;
    let below = f32::from_bits(stored.to_bits() - 1);
    let above = f32::from_bits(stored.to_bits() + 1);
    for (compare, expected) in EXPECTED {
        for new in [[0.0, stored, 1.0], [below, stored, above]] {
            let actual = new.map(|new| reference_depth_compare(compare, new, stored).unwrap());
            assert_eq!(actual, expected, "{compare:?} new {new:?} stored {stored}");
        }
    }
}

#[test]
fn stencil_compare_puts_the_reference_on_the_left() {
    for (compare, expected) in EXPECTED {
        for (stored, references) in [(128, [127, 128, 129]), (100, [0, 100, 255])] {
            let actual = references
                .map(|reference| reference_stencil_compare(compare, 0xff, reference, stored));
            assert_eq!(
                actual, expected,
                "{compare:?} reference {references:?} stored {stored}"
            );
        }
    }
}
