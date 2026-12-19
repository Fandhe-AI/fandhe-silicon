//! 頂点形式の型と表の関数を、外の crate から公開のパスだけで確かめる統合テスト（TASK-2210）。
//!
//! 期待はリテラルか、この試験の中の表で書く。

use std::collections::{BTreeSet, HashSet};

use fandhe_silicon_core::graphics::{VertexFormat, VertexShaderInput, VertexShaderScalar};

use Group::{Float, Float64, Integer, Norm, Packed};
use VertexFormat as V;
use VertexShaderScalar::{F32, I32, U32};

/// 表の行を試験ごとに分ける群。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Group {
    Integer,
    Norm,
    Float,
    Float64,
    Packed,
}

/// 群、`Debug` の名前、値、`byte_size`、`shader_input`、`is_64bit` の順。
type Row = (
    Group,
    &'static str,
    VertexFormat,
    u64,
    Option<(VertexShaderScalar, u32)>,
    bool,
);

const TABLE: [Row; 45] = [
    (Integer, "Uint8", V::Uint8, 1, Some((U32, 1)), false),
    (Integer, "Uint8x2", V::Uint8x2, 2, Some((U32, 2)), false),
    (Integer, "Uint8x4", V::Uint8x4, 4, Some((U32, 4)), false),
    (Integer, "Sint8", V::Sint8, 1, Some((I32, 1)), false),
    (Integer, "Sint8x2", V::Sint8x2, 2, Some((I32, 2)), false),
    (Integer, "Sint8x4", V::Sint8x4, 4, Some((I32, 4)), false),
    (Norm, "Unorm8", V::Unorm8, 1, Some((F32, 1)), false),
    (Norm, "Unorm8x2", V::Unorm8x2, 2, Some((F32, 2)), false),
    (Norm, "Unorm8x4", V::Unorm8x4, 4, Some((F32, 4)), false),
    (Norm, "Snorm8", V::Snorm8, 1, Some((F32, 1)), false),
    (Norm, "Snorm8x2", V::Snorm8x2, 2, Some((F32, 2)), false),
    (Norm, "Snorm8x4", V::Snorm8x4, 4, Some((F32, 4)), false),
    (Integer, "Uint16", V::Uint16, 2, Some((U32, 1)), false),
    (Integer, "Uint16x2", V::Uint16x2, 4, Some((U32, 2)), false),
    (Integer, "Uint16x4", V::Uint16x4, 8, Some((U32, 4)), false),
    (Integer, "Sint16", V::Sint16, 2, Some((I32, 1)), false),
    (Integer, "Sint16x2", V::Sint16x2, 4, Some((I32, 2)), false),
    (Integer, "Sint16x4", V::Sint16x4, 8, Some((I32, 4)), false),
    (Norm, "Unorm16", V::Unorm16, 2, Some((F32, 1)), false),
    (Norm, "Unorm16x2", V::Unorm16x2, 4, Some((F32, 2)), false),
    (Norm, "Unorm16x4", V::Unorm16x4, 8, Some((F32, 4)), false),
    (Norm, "Snorm16", V::Snorm16, 2, Some((F32, 1)), false),
    (Norm, "Snorm16x2", V::Snorm16x2, 4, Some((F32, 2)), false),
    (Norm, "Snorm16x4", V::Snorm16x4, 8, Some((F32, 4)), false),
    (Float, "Float16", V::Float16, 2, Some((F32, 1)), false),
    (Float, "Float16x2", V::Float16x2, 4, Some((F32, 2)), false),
    (Float, "Float16x4", V::Float16x4, 8, Some((F32, 4)), false),
    (Float, "Float32", V::Float32, 4, Some((F32, 1)), false),
    (Float, "Float32x2", V::Float32x2, 8, Some((F32, 2)), false),
    (Float, "Float32x3", V::Float32x3, 12, Some((F32, 3)), false),
    (Float, "Float32x4", V::Float32x4, 16, Some((F32, 4)), false),
    (Integer, "Uint32", V::Uint32, 4, Some((U32, 1)), false),
    (Integer, "Uint32x2", V::Uint32x2, 8, Some((U32, 2)), false),
    (Integer, "Uint32x3", V::Uint32x3, 12, Some((U32, 3)), false),
    (Integer, "Uint32x4", V::Uint32x4, 16, Some((U32, 4)), false),
    (Integer, "Sint32", V::Sint32, 4, Some((I32, 1)), false),
    (Integer, "Sint32x2", V::Sint32x2, 8, Some((I32, 2)), false),
    (Integer, "Sint32x3", V::Sint32x3, 12, Some((I32, 3)), false),
    (Integer, "Sint32x4", V::Sint32x4, 16, Some((I32, 4)), false),
    (Float64, "Float64", V::Float64, 8, None, true),
    (Float64, "Float64x2", V::Float64x2, 16, None, true),
    (Float64, "Float64x3", V::Float64x3, 24, None, true),
    (Float64, "Float64x4", V::Float64x4, 32, None, true),
    (
        Packed,
        "Unorm10_10_10_2",
        V::Unorm10_10_10_2,
        4,
        Some((F32, 4)),
        false,
    ),
    (
        Packed,
        "Unorm8x4Bgra",
        V::Unorm8x4Bgra,
        4,
        Some((F32, 4)),
        false,
    ),
];

/// 群の行数が `count` で、群のどの行も 3 つの関数の返す値と一致することを照らす。
fn assert_group(group: Group, count: usize) {
    let rows: Vec<&Row> = TABLE.iter().filter(|r| r.0 == group).collect();
    assert_eq!(rows.len(), count, "rows of {group:?}");
    for &&(_, name, format, bytes, input, is_64bit) in &rows {
        assert_eq!(format.byte_size(), bytes, "byte_size of {name}");
        let got = format.shader_input().map(|i| (i.scalar(), i.components()));
        assert_eq!(got, input, "shader_input of {name}");
        assert_eq!(format.is_64bit(), is_64bit, "is_64bit of {name}");
    }
}

#[test]
fn variant_names_match_the_literal_list() {
    let want: BTreeSet<String> = TABLE.iter().map(|r| r.1.to_owned()).collect();
    let got: BTreeSet<String> = V::ALL.iter().map(|f| format!("{f:?}")).collect();
    let missing: Vec<&String> = want.difference(&got).collect();
    let extra: Vec<&String> = got.difference(&want).collect();
    assert!(missing.is_empty(), "missing from ALL: {missing:?}");
    assert!(extra.is_empty(), "not in the literal list: {extra:?}");
    assert_eq!(want.len(), 45, "duplicated name in the literal list");
    assert_eq!(V::ALL.len(), 45, "duplicated value in ALL");
    for (_, name, format, ..) in TABLE {
        assert_eq!(format!("{format:?}"), name);
    }
}

// REND-109
#[test]
fn integer_formats_match_the_table() {
    assert_group(Integer, 20);
}

// REND-110
#[test]
fn normalized_formats_match_the_table() {
    assert_group(Norm, 12);
}

// REND-111
#[test]
fn float_formats_match_the_table() {
    assert_group(Float, 7);
}

// REND-112
#[test]
fn float64_formats_have_no_shader_input() {
    assert_group(Float64, 4);
    let wide = [V::Float64, V::Float64x2, V::Float64x3, V::Float64x4];
    for f in wide {
        assert_eq!(f.shader_input(), None, "{f:?}");
        assert!(f.is_64bit(), "{f:?}");
    }
    let others: Vec<V> = V::ALL
        .iter()
        .copied()
        .filter(|f| !wide.contains(f))
        .collect();
    assert_eq!(others.len(), 41);
    for f in others {
        assert!(f.shader_input().is_some(), "{f:?}");
        assert!(!f.is_64bit(), "{f:?}");
    }
}

// REND-114
#[test]
fn packed_formats_match_the_table() {
    assert_group(Packed, 2);
}

#[test]
fn values_are_distinct_and_bounded() {
    let set: HashSet<V> = V::ALL.iter().copied().collect();
    assert_eq!(set.len(), 45);
    for f in V::ALL {
        assert!((1..=32).contains(&f.byte_size()), "byte_size of {f:?}");
        if let Some(i) = f.shader_input() {
            assert!((1..=4).contains(&i.components()), "components of {f:?}");
        }
    }
    let max = V::ALL.iter().map(|f| f.byte_size()).max();
    let largest: Vec<V> = V::ALL
        .iter()
        .copied()
        .filter(|f| Some(f.byte_size()) == max)
        .collect();
    assert_eq!(largest, [V::Float64x4]);
}

#[test]
fn functions_are_usable_in_const() {
    const BYTES: u64 = V::Sint16x2.byte_size();
    const WIDE: [bool; 2] = [V::Float64.is_64bit(), V::Sint16x2.is_64bit()];
    const INPUT: Option<VertexShaderInput> = V::Sint16x2.shader_input();
    const PARTS: Option<(VertexShaderScalar, u32)> = match INPUT {
        Some(i) => Some((i.scalar(), i.components())),
        None => None,
    };
    assert_eq!(BYTES, 4);
    assert_eq!(WIDE, [true, false]);
    assert_eq!(PARTS, Some((I32, 2)));
}
