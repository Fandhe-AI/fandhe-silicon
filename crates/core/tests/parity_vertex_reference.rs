//! 頂点形式の値の参照 `parity::vertex_reference`（TASK-2212）の結合試験。
//!
//! 入力のバイト列と期待値は、どちらもリテラルで置く。

use std::fmt::Debug;

use fandhe_silicon_core::graphics::{VertexFormat, VertexShaderScalar};
use fandhe_silicon_core::parity::vertex_reference::{VertexValue, reference_vertex_value};

use VertexFormat as F;

/// 変種と成分の数の組。
type Formats = [(VertexFormat, usize)];

const UINT8: &Formats = &[(F::Uint8, 1), (F::Uint8x2, 2), (F::Uint8x4, 4)];
const UINT16: &Formats = &[(F::Uint16, 1), (F::Uint16x2, 2), (F::Uint16x4, 4)];
const UINT32: &Formats = &[
    (F::Uint32, 1),
    (F::Uint32x2, 2),
    (F::Uint32x3, 3),
    (F::Uint32x4, 4),
];
const SINT8: &Formats = &[(F::Sint8, 1), (F::Sint8x2, 2), (F::Sint8x4, 4)];
const SINT16: &Formats = &[(F::Sint16, 1), (F::Sint16x2, 2), (F::Sint16x4, 4)];
const SINT32: &Formats = &[
    (F::Sint32, 1),
    (F::Sint32x2, 2),
    (F::Sint32x3, 3),
    (F::Sint32x4, 4),
];

/// `table`（1 成分のバイト列と期待値）を開始位置をずらしながら循環して並べ、各変種の値を照らす。
/// どの成分の位置にも、表の全部の値が 1 度は現れる。
fn check<T: Copy + Debug>(
    formats: &Formats,
    table: &[(&[u8], T)],
    wrap: fn(Vec<T>) -> VertexValue,
) {
    for &(format, count) in formats {
        for start in 0..table.len() {
            let row = || table.iter().cycle().skip(start).take(count);
            let bytes: Vec<u8> = row().flat_map(|&(b, _)| b.iter().copied()).collect();
            let expected = wrap(row().map(|&(_, v)| v).collect());
            assert_eq!(
                reference_vertex_value(format, &bytes).unwrap(),
                expected,
                "{format:?}, start {start}"
            );
        }
    }
}

// REND-109
#[test]
fn unsigned_integers_keep_their_values_in_component_order() {
    check(
        UINT8,
        &[(&[0x00], 0), (&[0xff], 255), (&[0x01], 1), (&[0x80], 128)],
        VertexValue::U32,
    );
    check(
        UINT16,
        &[
            (&[0x00, 0x00], 0),
            (&[0xff, 0xff], 65535),
            (&[0x02, 0x01], 258),
            (&[0x00, 0x80], 32768),
        ],
        VertexValue::U32,
    );
    check(
        UINT32,
        &[
            (&[0x00, 0x00, 0x00, 0x00], 0),
            (&[0xff, 0xff, 0xff, 0xff], u32::MAX),
            (&[0x04, 0x03, 0x02, 0x01], 0x0102_0304),
            (&[0x00, 0x00, 0x00, 0x80], 0x8000_0000),
        ],
        VertexValue::U32,
    );
}

// REND-109
#[test]
fn signed_integers_keep_their_values_in_component_order() {
    check(
        SINT8,
        &[(&[0x80], -128), (&[0x7f], 127), (&[0xff], -1), (&[0x02], 2)],
        VertexValue::I32,
    );
    check(
        SINT16,
        &[
            (&[0x00, 0x80], -32768),
            (&[0xff, 0x7f], 32767),
            (&[0xfe, 0xff], -2),
            (&[0x02, 0x01], 258),
        ],
        VertexValue::I32,
    );
    check(
        SINT32,
        &[
            (&[0x00, 0x00, 0x00, 0x80], i32::MIN),
            (&[0xff, 0xff, 0xff, 0x7f], i32::MAX),
            (&[0xfe, 0xff, 0xff, 0xff], -2),
            (&[0x04, 0x03, 0x02, 0x01], 0x0102_0304),
        ],
        VertexValue::I32,
    );
}

/// 整数の 2 つの試験の変種が、整数をシェーダーへ渡す変種の全部であること。
#[test]
fn integer_tests_cover_every_integer_format() {
    let tested: Vec<F> = [UINT8, UINT16, UINT32, SINT8, SINT16, SINT32]
        .concat()
        .into_iter()
        .map(|(format, _)| format)
        .collect();
    let integers: Vec<F> = F::ALL
        .iter()
        .copied()
        .filter(|f| {
            matches!(
                f.shader_input().map(|i| i.scalar()),
                Some(VertexShaderScalar::U32 | VertexShaderScalar::I32)
            )
        })
        .collect();

    assert_eq!(tested.len(), integers.len());
    for format in integers {
        assert!(tested.contains(&format), "{format:?}");
    }
}

// REND-110
#[test]
fn unsigned_normalized_formats_map_to_zero_through_one() {
    check(
        &[(F::Unorm8, 1), (F::Unorm8x2, 2), (F::Unorm8x4, 4)],
        &[
            (&[0x00], 0.0),
            (&[0xff], 1.0),
            (&[0x33], 0.2),
            (&[0x80], 0.5019608),
        ],
        VertexValue::F32,
    );
    check(
        &[(F::Unorm16, 1), (F::Unorm16x2, 2), (F::Unorm16x4, 4)],
        &[
            (&[0x00, 0x00], 0.0),
            (&[0xff, 0xff], 1.0),
            (&[0x00, 0x80], 0.5000076),
            (&[0x34, 0x12], 0.071107045),
        ],
        VertexValue::F32,
    );
}

// REND-110
#[test]
fn signed_normalized_formats_map_to_minus_one_through_one() {
    check(
        &[(F::Snorm8, 1), (F::Snorm8x2, 2), (F::Snorm8x4, 4)],
        &[
            (&[0x7f], 1.0),
            (&[0x00], 0.0),
            (&[0x80], -1.0),
            (&[0x81], -1.0),
            (&[0x40], 0.503937),
            (&[0xc0], -0.503937),
        ],
        VertexValue::F32,
    );
    check(
        &[(F::Snorm16, 1), (F::Snorm16x2, 2), (F::Snorm16x4, 4)],
        &[
            (&[0xff, 0x7f], 1.0),
            (&[0x00, 0x00], 0.0),
            (&[0x00, 0x80], -1.0),
            (&[0x01, 0x80], -1.0),
            (&[0x00, 0x40], 0.50001526),
            (&[0x00, 0xc0], -0.50001526),
            (&[0x34, 0x12], 0.14221625),
        ],
        VertexValue::F32,
    );
}
