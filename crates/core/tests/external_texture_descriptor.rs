//! 外部テクスチャの記述子の値と検査を、別の crate から公開のパスだけで確かめる（TASK-1946）。
//!
//! feature なしで流れる。拒否は `ContractError::InvalidArgument` の種類と、
//! 文字列に当たった欄の名前が入ることを照らす。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::texture::{
    ExternalTextureDescriptor, ExternalTextureFormat, ExternalTextureTransferFunction,
    validate_external_texture_descriptor,
};

use ExternalTextureFormat::{Nv12, Rgba, Yu12};

type Desc = ExternalTextureDescriptor<'static>;
/// 記述子の欄 1 つに値を書く関数。
type Set = fn(&mut Desc, f32);

const NON_FINITE: [f32; 3] = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY];

fn desc(format: ExternalTextureFormat) -> Desc {
    ExternalTextureDescriptor::new(format)
}

#[track_caller]
fn passes(d: &ExternalTextureDescriptor<'_>, planes: usize) {
    assert_eq!(
        validate_external_texture_descriptor(d, planes),
        Ok(()),
        "planes {planes}: {d:?}"
    );
}

/// `InvalidArgument` で拒まれ、文字列に `name` が入ることを照らす。
#[track_caller]
fn rejects(d: &ExternalTextureDescriptor<'_>, planes: usize, name: &str) {
    match validate_external_texture_descriptor(d, planes) {
        Err(ContractError::InvalidArgument(s)) => {
            assert!(s.contains(name), "expected {name:?} in {s:?}");
        }
        other => panic!("expected InvalidArgument with {name:?}, got {other:?}"),
    }
}

// TEX-104
#[test]
fn rgba_needs_one_plane() {
    let d = desc(Rgba);
    passes(&d, 1);
    for planes in [0, 2, 3] {
        rejects(&d, planes, "needs 1 planes");
    }
}

// TEX-105
#[test]
fn nv12_needs_two_planes() {
    let d = desc(Nv12);
    passes(&d, 2);
    for planes in [0, 1, 3] {
        rejects(&d, planes, "needs 2 planes");
    }
}

// TEX-106
#[test]
fn yu12_needs_three_planes() {
    let d = desc(Yu12);
    passes(&d, 3);
    for planes in [0, 1, 2, 4] {
        rejects(&d, planes, "needs 3 planes");
    }
}

// TEX-107
#[test]
fn transfer_function_default_is_identity() {
    let ones = ExternalTextureTransferFunction {
        a: 1.0,
        b: 1.0,
        g: 1.0,
        k: 1.0,
    };
    assert_eq!(ExternalTextureTransferFunction::default(), ones);
    for format in [Rgba, Nv12, Yu12] {
        let d = desc(format);
        assert_eq!(d.src_transfer_function, ones, "{format:?}");
        assert_eq!(d.dst_transfer_function, ones, "{format:?}");
    }
}

// TEX-107
#[test]
fn transfer_function_rejects_non_finite() {
    let params: [(&str, Set); 8] = [
        ("src_transfer_function", |d, v| {
            d.src_transfer_function.a = v;
        }),
        ("src_transfer_function", |d, v| {
            d.src_transfer_function.b = v;
        }),
        ("src_transfer_function", |d, v| {
            d.src_transfer_function.g = v;
        }),
        ("src_transfer_function", |d, v| {
            d.src_transfer_function.k = v;
        }),
        ("dst_transfer_function", |d, v| {
            d.dst_transfer_function.a = v;
        }),
        ("dst_transfer_function", |d, v| {
            d.dst_transfer_function.b = v;
        }),
        ("dst_transfer_function", |d, v| {
            d.dst_transfer_function.g = v;
        }),
        ("dst_transfer_function", |d, v| {
            d.dst_transfer_function.k = v;
        }),
    ];
    for (name, set) in params {
        for v in NON_FINITE {
            let mut d = desc(Rgba);
            set(&mut d, v);
            rejects(&d, 1, name);
        }
        for v in [0.0, -1.0] {
            let mut d = desc(Rgba);
            set(&mut d, v);
            passes(&d, 1);
        }
    }
}

// TEX-108
#[test]
fn transforms_and_matrices_reject_non_finite() {
    for v in [f32::NAN, f32::INFINITY] {
        for i in 0..16 {
            let mut d = desc(Nv12);
            d.yuv_conversion_matrix[i] = v;
            rejects(&d, 2, "yuv_conversion_matrix");
        }
        for i in 0..9 {
            let mut d = desc(Nv12);
            d.gamut_conversion_matrix[i] = v;
            rejects(&d, 2, "gamut_conversion_matrix");
        }
        for i in 0..6 {
            let mut d = desc(Nv12);
            d.sample_transform[i] = v;
            rejects(&d, 2, "sample_transform");

            let mut d = desc(Nv12);
            d.load_transform[i] = v;
            rejects(&d, 2, "load_transform");
        }
    }

    // 90 度・180 度の回転、左右と上下の反転（列優先。1 列目・2 列目・移動の列）。
    for m in [
        [0.0, 1.0, -1.0, 0.0, 1.0, 0.0],
        [-1.0, 0.0, 0.0, -1.0, 1.0, 1.0],
        [-1.0, 0.0, 0.0, 1.0, 1.0, 0.0],
        [1.0, 0.0, 0.0, -1.0, 0.0, 1.0],
    ] {
        let mut d = desc(Nv12);
        d.sample_transform = m;
        d.load_transform = m;
        passes(&d, 2);
    }
}

// TEX-104
#[test]
fn rgba_ignores_the_yuv_matrix() {
    let with_nan = |format| {
        let mut d = desc(format);
        d.yuv_conversion_matrix = [f32::NAN; 16];
        d
    };
    passes(&with_nan(Rgba), 1);
    rejects(&with_nan(Nv12), 2, "yuv_conversion_matrix");
    rejects(&with_nan(Yu12), 3, "yuv_conversion_matrix");
}

// TEX-108
#[test]
fn size_is_both_zero_or_both_non_zero() {
    let sized = |width, height| {
        let mut d = desc(Rgba);
        d.width = width;
        d.height = height;
        d
    };
    for (w, h) in [(0, 0), (1, 1), (u32::MAX, u32::MAX)] {
        passes(&sized(w, h), 1);
    }
    for (w, h) in [(0, 1), (1, 0)] {
        rejects(&sized(w, h), 1, "width and height");
    }
}

#[test]
fn first_failure_is_returned_in_order() {
    let mut d = desc(Nv12);
    d.yuv_conversion_matrix[0] = f32::NAN;
    d.gamut_conversion_matrix[0] = f32::NAN;
    d.src_transfer_function.a = f32::NAN;
    d.dst_transfer_function.a = f32::NAN;
    d.sample_transform[0] = f32::NAN;
    d.load_transform[0] = f32::NAN;
    d.width = 1;

    // 検査は記述子を変えない。NaN があると `==` は使えないので `Debug` の文字列で比べる。
    let before = format!("{d:?}");
    rejects(&d, 0, "yuv_conversion_matrix");
    assert_eq!(format!("{d:?}"), before);

    // 先に当たった違反を 1 つ直すごとに、次の違反が返る。
    let fixes: [(Set, &str); 7] = [
        (
            |d, v| d.yuv_conversion_matrix[0] = v,
            "gamut_conversion_matrix",
        ),
        (
            |d, v| d.gamut_conversion_matrix[0] = v,
            "src_transfer_function",
        ),
        (
            |d, v| d.src_transfer_function.a = v,
            "dst_transfer_function",
        ),
        (|d, v| d.dst_transfer_function.a = v, "sample_transform"),
        (|d, v| d.sample_transform[0] = v, "load_transform"),
        (|d, v| d.load_transform[0] = v, "width and height"),
        (|d, _| d.height = 1, "needs 2 planes, got 0"),
    ];
    for (fix, next) in fixes {
        fix(&mut d, 1.0);
        rejects(&d, 0, next);
    }
    passes(&d, 2);
}

#[test]
fn label_is_not_read() {
    let long = "x".repeat(65_536);
    let mut invalid = desc(Nv12);
    invalid.width = 1;
    for (base, planes) in [(desc(Nv12), 2), (desc(Nv12), 1), (invalid, 2)] {
        let expected = validate_external_texture_descriptor(&base, planes);
        for label in ["", "a\0b", long.as_str()] {
            let mut d = base.clone();
            d.label = Some(label);
            assert_eq!(validate_external_texture_descriptor(&d, planes), expected);
        }
    }
}
