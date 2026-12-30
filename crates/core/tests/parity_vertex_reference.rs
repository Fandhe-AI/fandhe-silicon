//! 頂点形式の値の参照 `parity::vertex_reference`（TASK-2212）の結合試験。
//!
//! 値を照らす試験は、入力のバイト列と期待値の両方をリテラルで置く。

use std::fmt::Debug;

use fandhe_silicon_core::error::ContractError;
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

/// `table`（1 成分のバイト列と期待値）を開始位置をずらしながら循環して、開始位置ごとの行にする。
/// どの成分の位置にも、表の全部の値が 1 度は現れる。
fn rows<'a, T: Copy>(
    table: &'a [(&'a [u8], T)],
    count: usize,
) -> impl Iterator<Item = (usize, Vec<u8>, Vec<T>)> + 'a {
    (0..table.len()).map(move |start| {
        let row = || table.iter().cycle().skip(start).take(count);
        let bytes = row().flat_map(|&(b, _)| b.iter().copied()).collect();
        (start, bytes, row().map(|&(_, v)| v).collect())
    })
}

/// 各変種の値を、`table` から作る行で照らす。
fn check<T: Copy + Debug>(
    formats: &Formats,
    table: &[(&[u8], T)],
    wrap: fn(Vec<T>) -> VertexValue,
) {
    for &(format, count) in formats {
        for (start, bytes, expected) in rows(table, count) {
            assert_eq!(
                reference_vertex_value(format, &bytes).unwrap(),
                wrap(expected),
                "{format:?}, start {start}"
            );
        }
    }
}

/// `check` の浮動小数版。NaN と負の零を区別するため、ビット列で照らす。
fn check_bits(formats: &Formats, table: &[(&[u8], u32)]) {
    for &(format, count) in formats {
        for (start, bytes, expected) in rows(table, count) {
            let bits: Vec<u32> = match reference_vertex_value(format, &bytes).unwrap() {
                VertexValue::F32(v) => v.into_iter().map(f32::to_bits).collect(),
                other => panic!("{format:?}, start {start}: {other:?}"),
            };
            assert_eq!(bits, expected, "{format:?}, start {start}");
        }
    }
}

/// `len` バイトの零を渡すと `InvalidArgument` になること。
fn assert_rejected(format: VertexFormat, len: usize) {
    let result = reference_vertex_value(format, &vec![0; len]);
    assert!(
        matches!(result, Err(ContractError::InvalidArgument(_))),
        "{format:?} with {len} bytes: {result:?}"
    );
}

fn byte_len(format: VertexFormat) -> usize {
    usize::try_from(format.byte_size()).unwrap()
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

// REND-111
#[test]
fn half_float_formats_are_widened_bit_exactly() {
    check_bits(
        &[(F::Float16, 1), (F::Float16x2, 2), (F::Float16x4, 4)],
        &[
            (&[0x00, 0x00], 0x0000_0000),
            (&[0x00, 0x80], 0x8000_0000),
            (&[0x01, 0x00], 0x3380_0000),
            (&[0x01, 0x80], 0xb380_0000),
            (&[0xff, 0x03], 0x387f_c000),
            (&[0xff, 0x83], 0xb87f_c000),
            (&[0x00, 0x04], 0x3880_0000),
            (&[0x00, 0x3c], 0x3f80_0000),
            (&[0x00, 0xc0], 0xc000_0000),
            (&[0xff, 0x7b], 0x477f_e000),
            (&[0x00, 0x7c], 0x7f80_0000),
            (&[0x00, 0xfc], 0xff80_0000),
            (&[0x01, 0x7e], 0x7fc0_2000),
            (&[0x00, 0xfe], 0xffc0_0000),
        ],
    );
}

// REND-111
#[test]
fn single_float_formats_keep_their_bits() {
    check_bits(
        &[
            (F::Float32, 1),
            (F::Float32x2, 2),
            (F::Float32x3, 3),
            (F::Float32x4, 4),
        ],
        &[
            (&[0x00, 0x00, 0x00, 0x00], 0x0000_0000),
            (&[0x00, 0x00, 0x00, 0x80], 0x8000_0000),
            (&[0x01, 0x00, 0x00, 0x00], 0x0000_0001),
            (&[0x01, 0x00, 0x00, 0x80], 0x8000_0001),
            (&[0xff, 0xff, 0x7f, 0x00], 0x007f_ffff),
            (&[0x00, 0x00, 0x80, 0x00], 0x0080_0000),
            (&[0xff, 0xff, 0x7f, 0x7f], 0x7f7f_ffff),
            (&[0x00, 0x00, 0x80, 0x7f], 0x7f80_0000),
            (&[0x00, 0x00, 0x80, 0xff], 0xff80_0000),
            (&[0x01, 0x00, 0xc0, 0x7f], 0x7fc0_0001),
            (&[0x00, 0x00, 0xc0, 0xff], 0xffc0_0000),
            (&[0x04, 0x03, 0x02, 0x01], 0x0102_0304),
        ],
    );
}

/// 1 語に詰めた形式の、バイト列ごとの値を照らす。
fn check_packed(format: VertexFormat, cases: &[([u8; 4], [f32; 4])]) {
    for &(bytes, expected) in cases {
        assert_eq!(
            reference_vertex_value(format, &bytes).unwrap(),
            VertexValue::F32(expected.to_vec()),
            "{format:?}, {bytes:02x?}"
        );
    }
}

// REND-114
#[test]
fn packed_10_10_10_2_fields_are_independent() {
    check_packed(
        F::Unorm10_10_10_2,
        &[
            ([0x00, 0x00, 0x00, 0x00], [0.0, 0.0, 0.0, 0.0]),
            ([0xff, 0xff, 0xff, 0xff], [1.0, 1.0, 1.0, 1.0]),
            // 1 つの欄だけ値を持つ
            ([0x55, 0x01, 0x00, 0x00], [0.33333334, 0.0, 0.0, 0.0]),
            ([0x00, 0x54, 0x05, 0x00], [0.0, 0.33333334, 0.0, 0.0]),
            ([0x00, 0x00, 0x50, 0x15], [0.0, 0.0, 0.33333334, 0.0]),
            ([0x00, 0x00, 0x00, 0x40], [0.0, 0.0, 0.0, 0.33333334]),
            // 1 つの欄だけ 0
            ([0x00, 0xfc, 0xff, 0xff], [0.0, 1.0, 1.0, 1.0]),
            ([0xff, 0x03, 0xf0, 0xff], [1.0, 0.0, 1.0, 1.0]),
            ([0xff, 0xff, 0x0f, 0xc0], [1.0, 1.0, 0.0, 1.0]),
            ([0xff, 0xff, 0xff, 0x3f], [1.0, 1.0, 1.0, 0.0]),
            // 欄の値は順に 1・2・3・2
            (
                [0x01, 0x08, 0x30, 0x80],
                [0.0009775171, 0.0019550342, 0.0029325513, 0.6666667],
            ),
        ],
    );
}

// REND-114
#[test]
fn bgra_bytes_are_independent_and_returned_in_rgba_order() {
    check_packed(
        F::Unorm8x4Bgra,
        &[
            ([0xff, 0x00, 0x00, 0x00], [0.0, 0.0, 1.0, 0.0]),
            ([0x00, 0xff, 0x00, 0x00], [0.0, 1.0, 0.0, 0.0]),
            ([0x00, 0x00, 0xff, 0x00], [1.0, 0.0, 0.0, 0.0]),
            ([0x00, 0x00, 0x00, 0xff], [0.0, 0.0, 0.0, 1.0]),
            ([0x00, 0xff, 0xff, 0xff], [1.0, 1.0, 0.0, 1.0]),
            ([0xff, 0x00, 0xff, 0xff], [1.0, 0.0, 1.0, 1.0]),
            ([0xff, 0xff, 0x00, 0xff], [0.0, 1.0, 1.0, 1.0]),
            ([0xff, 0xff, 0xff, 0x00], [1.0, 1.0, 1.0, 0.0]),
            ([0x33, 0x66, 0x99, 0x80], [0.6, 0.4, 0.2, 0.5019608]),
        ],
    );
}

/// 全変種が、`shader_input()` どおりの型と成分の数を返すか、64 ビットとして断られること。
#[test]
fn every_format_matches_its_shader_input_or_is_rejected() {
    let mut returned = 0;
    let mut rejected = Vec::new();
    for &format in F::ALL {
        let Some(input) = format.shader_input() else {
            assert_rejected(format, byte_len(format));
            rejected.push(format);
            continue;
        };
        let value = reference_vertex_value(format, &vec![0; byte_len(format)]).unwrap();
        let (scalar, count) = match value {
            VertexValue::U32(v) => (VertexShaderScalar::U32, v.len()),
            VertexValue::I32(v) => (VertexShaderScalar::I32, v.len()),
            VertexValue::F32(v) => (VertexShaderScalar::F32, v.len()),
        };
        assert_eq!(scalar, input.scalar(), "{format:?}");
        assert_eq!(
            count,
            usize::try_from(input.components()).unwrap(),
            "{format:?}"
        );
        returned += 1;
    }

    assert_eq!(
        rejected,
        [F::Float64, F::Float64x2, F::Float64x3, F::Float64x4]
    );
    assert_eq!(returned, 41);
}

#[test]
fn wrong_lengths_are_rejected_for_every_format() {
    for &format in F::ALL {
        assert_rejected(format, 0);
        assert_rejected(format, byte_len(format) - 1);
        assert_rejected(format, byte_len(format) + 1);
    }
}
