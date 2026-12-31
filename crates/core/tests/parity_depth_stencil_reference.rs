//! 深度とステンシルの参照 `parity::depth_stencil_reference`（TASK-2244）の結合試験。
//!
//! 期待は手で書いた表で持つ。

use fandhe_silicon_core::graphics::{
    CompareFunction, DepthBiasState, DepthStencilState, StencilFaceState, StencilOperation,
    StencilState,
};
use fandhe_silicon_core::parity::depth_stencil_reference::{
    DepthStencilSample, reference_depth_compare, reference_depth_stencil_update,
    reference_stencil_compare, reference_stencil_operation,
};
use fandhe_silicon_core::texture_format::TextureFormat;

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

#[test]
fn stencil_operation_covers_both_ends() {
    use StencilOperation as Op;
    // 参照値 0x13c の下位 8 ビットは 60。格納値は 0・90・255。
    const OPERATIONS: [(StencilOperation, [u8; 3]); 8] = [
        (Op::Keep, [0, 90, 255]),
        (Op::Zero, [0, 0, 0]),
        (Op::Replace, [60, 60, 60]),
        (Op::Invert, [255, 165, 0]),
        (Op::IncrementClamp, [1, 91, 255]),
        (Op::DecrementClamp, [0, 89, 254]),
        (Op::IncrementWrap, [1, 91, 0]),
        (Op::DecrementWrap, [255, 89, 254]),
    ];
    for (operation, expected) in OPERATIONS {
        let actual =
            [0, 90, 255].map(|stored| reference_stencil_operation(operation, 0x13c, stored));
        assert_eq!(actual, expected, "{operation:?}");
    }
}

#[test]
fn stencil_compare_ignores_bits_outside_the_read_mask() {
    // マスク後は、参照値 7・8・9 と格納値 8 の比較になる。
    for upper in [0, 0xffff_ff00u32] {
        for (compare, expected) in EXPECTED {
            let actual = [0xf7, 0xa8, 0x09].map(|reference| {
                reference_stencil_compare(compare, 0x0f | upper, reference | upper, 0x58)
            });
            assert_eq!(actual, expected, "{compare:?} upper {upper:#x}");
        }
    }
}

/// 深度が `Less`・書き込みありの状態。
fn state(stencil: StencilState) -> DepthStencilState {
    DepthStencilState {
        format: TextureFormat::Depth32FloatStencil8,
        depth_write_enabled: Some(true),
        depth_compare: Some(CompareFunction::Less),
        stencil,
        bias: DepthBiasState::default(),
    }
}

fn sample(depth: f32, stencil: u8) -> DepthStencilSample {
    DepthStencilSample { depth, stencil }
}

#[test]
fn update_applies_each_mask_to_its_own_step() {
    use StencilOperation as Op;
    // (通ったときの操作, 読みのマスク, 書きのマスク, 参照値, 格納値, 期待)
    const CASES: [(StencilOperation, u32, u32, u32, u8, u8); 8] = [
        (Op::Invert, 0x0f, 0xf0, 0x35, 0xa5, 0x55),
        (Op::Replace, 0x0f, 0xf0, 0x35, 0xa5, 0x35),
        (Op::Zero, 0xf0, 0x0f, 0xa0, 0xa5, 0xa0),
        (Op::IncrementWrap, 0x0f, 0xf0, 0x0f, 0x0f, 0x1f),
        (Op::IncrementWrap, 0xf0, 0x0f, 0x00, 0x0f, 0x00),
        (Op::DecrementWrap, 0xf0, 0x0f, 0x10, 0x10, 0x1f),
        (Op::Invert, 0x00, 0xff, 0x35, 0xa5, 0x5a),
        (Op::Invert, 0xff, 0x00, 0xa5, 0xa5, 0xa5),
    ];
    for upper in [0, 0xffff_ff00u32] {
        for (pass_op, read_mask, write_mask, reference, stored, expected) in CASES {
            let face = StencilFaceState {
                compare: CompareFunction::Equal,
                fail_op: Op::Keep,
                depth_fail_op: Op::Keep,
                pass_op,
            };
            let state = state(StencilState {
                front: face,
                back: face,
                read_mask: read_mask | upper,
                write_mask: write_mask | upper,
            });
            let actual = reference_depth_stencil_update(
                &state,
                &face,
                reference | upper,
                0.25,
                sample(0.5, stored),
            )
            .unwrap();
            assert_eq!(
                actual,
                (sample(0.25, expected), true),
                "{pass_op:?} read {read_mask:#x} write {write_mask:#x} \
                reference {reference:#x} stored {stored:#x} upper {upper:#x}"
            );
        }
    }
}

/// 3 つの操作が互いに違う面。
const DISTINCT_OPERATIONS: StencilFaceState = StencilFaceState {
    compare: CompareFunction::Equal,
    fail_op: StencilOperation::IncrementWrap,
    depth_fail_op: StencilOperation::DecrementWrap,
    pass_op: StencilOperation::Invert,
};

#[test]
fn update_picks_the_operation_from_both_results() {
    let face = DISTINCT_OPERATIONS;
    let state = state(StencilState {
        front: face,
        back: face,
        read_mask: 0xff,
        write_mask: 0xff,
    });
    // (参照値, 新しい深度, 期待の値, 通ったか)。格納値は深度 0.5・ステンシル 0x40。
    for (reference, depth, expected, passed) in [
        (0x41, 0.25, sample(0.5, 0x41), false),
        (0x41, 0.75, sample(0.5, 0x41), false),
        (0x40, 0.75, sample(0.5, 0x3f), false),
        (0x40, 0.25, sample(0.25, 0xbf), true),
    ] {
        let actual =
            reference_depth_stencil_update(&state, &face, reference, depth, sample(0.5, 0x40))
                .unwrap();
        assert_eq!(
            actual,
            (expected, passed),
            "reference {reference:#x} depth {depth}"
        );
    }
}

#[test]
fn update_keeps_the_stencil_when_ignored_or_disabled() {
    let ignore = StencilFaceState::IGNORE;
    let never_zero = StencilFaceState {
        compare: CompareFunction::Never,
        fail_op: StencilOperation::Zero,
        depth_fail_op: StencilOperation::Zero,
        pass_op: StencilOperation::Zero,
    };
    // (表の面, 裏の面, 渡す面, 両方のマスク)
    for (front, back, face, mask) in [
        (DISTINCT_OPERATIONS, ignore, ignore, 0xff),
        (ignore, ignore, ignore, 0xff),
        (never_zero, never_zero, never_zero, 0),
    ] {
        let state = state(StencilState {
            front,
            back,
            read_mask: mask,
            write_mask: mask,
        });
        for (depth, expected, passed) in [
            (0.25, sample(0.25, 0x40), true),
            (0.75, sample(0.5, 0x40), false),
        ] {
            let actual =
                reference_depth_stencil_update(&state, &face, 0x41, depth, sample(0.5, 0x40))
                    .unwrap();
            assert_eq!(
                actual,
                (expected, passed),
                "front {front:?} face {face:?} mask {mask:#x} depth {depth}"
            );
        }
    }
}
