//! ブレンドの CPU の参照を、外の crate から公開のパスだけで確かめる統合テスト（TASK-2236）。
//!
//! 入力は 2 進でちょうど表せる値で、期待は手で計算した値のリテラル。比べは `==`。

use fandhe_silicon_core::graphics::{
    BlendComponent, BlendFactor, BlendOperation, BlendState, ColorWrites,
};
use fandhe_silicon_core::parity::blend_reference::{
    BlendInputs, BlendReferenceError, reference_blend,
};

use BlendFactor::{
    Constant, Dst, DstAlpha, One, OneMinusConstant, OneMinusDst, OneMinusDstAlpha, OneMinusSrc,
    OneMinusSrc1, OneMinusSrc1Alpha, OneMinusSrcAlpha, Src, Src1, Src1Alpha, SrcAlpha,
    SrcAlphaSaturated, Zero,
};
use BlendOperation::Add;

/// 係数 1 つ。期待は (係数, `src` 側に置いた結果, `dst` 側に置いた結果)。
type Row = (BlendFactor, [f32; 4], [f32; 4]);

fn inputs0() -> BlendInputs {
    BlendInputs {
        src: [0.5, 0.5, 0.75, 0.25],
        src1: Some([0.75, 0.5, 1.0, 0.0]),
        dst: [1.0, 0.25, 0.25, 0.25],
        constant: [0.25, 0.25, 0.75, 1.0],
    }
}

fn inputs1() -> BlendInputs {
    BlendInputs {
        src: [1.0, 1.0, 0.5, 0.25],
        src1: Some([0.0, 0.0, 0.25, 0.25]),
        dst: [0.5, 0.5, 1.0, 1.0],
        constant: [1.0, 0.0, 0.5, 0.0],
    }
}

fn rows0() -> Vec<Row> {
    vec![
        (Zero, [0.0; 4], [0.0; 4]),
        (One, [0.5, 0.5, 0.75, 0.25], [1.0, 0.25, 0.25, 0.25]),
        (
            Src,
            [0.25, 0.25, 0.5625, 0.0625],
            [0.5, 0.125, 0.1875, 0.0625],
        ),
        (
            OneMinusSrc,
            [0.25, 0.25, 0.1875, 0.1875],
            [0.5, 0.125, 0.0625, 0.1875],
        ),
        (
            SrcAlpha,
            [0.125, 0.125, 0.1875, 0.0625],
            [0.25, 0.0625, 0.0625, 0.0625],
        ),
        (
            OneMinusSrcAlpha,
            [0.375, 0.375, 0.5625, 0.1875],
            [0.75, 0.1875, 0.1875, 0.1875],
        ),
        (
            Dst,
            [0.5, 0.125, 0.1875, 0.0625],
            [1.0, 0.0625, 0.0625, 0.0625],
        ),
        (
            OneMinusDst,
            [0.0, 0.375, 0.5625, 0.1875],
            [0.0, 0.1875, 0.1875, 0.1875],
        ),
        (
            DstAlpha,
            [0.125, 0.125, 0.1875, 0.0625],
            [0.25, 0.0625, 0.0625, 0.0625],
        ),
        (
            OneMinusDstAlpha,
            [0.375, 0.375, 0.5625, 0.1875],
            [0.75, 0.1875, 0.1875, 0.1875],
        ),
        (
            Constant,
            [0.125, 0.125, 0.5625, 0.25],
            [0.25, 0.0625, 0.1875, 0.25],
        ),
        (
            OneMinusConstant,
            [0.375, 0.375, 0.1875, 0.0],
            [0.75, 0.1875, 0.0625, 0.0],
        ),
    ]
}

fn rows1() -> Vec<Row> {
    vec![
        (Zero, [0.0; 4], [0.0; 4]),
        (One, [1.0, 1.0, 0.5, 0.25], [0.5, 0.5, 1.0, 1.0]),
        (Src, [1.0, 1.0, 0.25, 0.0625], [0.5, 0.5, 0.5, 0.25]),
        (OneMinusSrc, [0.0, 0.0, 0.25, 0.1875], [0.0, 0.0, 0.5, 0.75]),
        (
            SrcAlpha,
            [0.25, 0.25, 0.125, 0.0625],
            [0.125, 0.125, 0.25, 0.25],
        ),
        (
            OneMinusSrcAlpha,
            [0.75, 0.75, 0.375, 0.1875],
            [0.375, 0.375, 0.75, 0.75],
        ),
        (Dst, [0.5, 0.5, 0.5, 0.25], [0.25, 0.25, 1.0, 1.0]),
        (OneMinusDst, [0.5, 0.5, 0.0, 0.0], [0.25, 0.25, 0.0, 0.0]),
        (DstAlpha, [1.0, 1.0, 0.5, 0.25], [0.5, 0.5, 1.0, 1.0]),
        (OneMinusDstAlpha, [0.0; 4], [0.0; 4]),
        (Constant, [1.0, 0.0, 0.25, 0.0], [0.5, 0.0, 0.5, 0.0]),
        (
            OneMinusConstant,
            [0.0, 1.0, 0.25, 0.25],
            [0.0, 0.5, 0.5, 1.0],
        ),
    ]
}

/// `SrcAlphaSaturated` の R・G・B。(`src` 側, `dst` 側)。
fn sat0() -> ([f32; 3], [f32; 3]) {
    ([0.125, 0.125, 0.1875], [0.25, 0.0625, 0.0625])
}

fn sat1() -> ([f32; 3], [f32; 3]) {
    ([0.0; 3], [0.0; 3])
}

fn second0() -> Vec<Row> {
    vec![
        (Src1, [0.375, 0.25, 0.75, 0.0], [0.75, 0.125, 0.25, 0.0]),
        (
            OneMinusSrc1,
            [0.125, 0.25, 0.0, 0.25],
            [0.25, 0.125, 0.0, 0.25],
        ),
        (Src1Alpha, [0.0; 4], [0.0; 4]),
        (
            OneMinusSrc1Alpha,
            [0.5, 0.5, 0.75, 0.25],
            [1.0, 0.25, 0.25, 0.25],
        ),
    ]
}

fn second1() -> Vec<Row> {
    vec![
        (Src1, [0.0, 0.0, 0.125, 0.0625], [0.0, 0.0, 0.25, 0.25]),
        (
            OneMinusSrc1,
            [1.0, 1.0, 0.375, 0.1875],
            [0.5, 0.5, 0.75, 0.75],
        ),
        (
            Src1Alpha,
            [0.25, 0.25, 0.125, 0.0625],
            [0.125, 0.125, 0.25, 0.25],
        ),
        (
            OneMinusSrc1Alpha,
            [0.75, 0.75, 0.375, 0.1875],
            [0.375, 0.375, 0.75, 0.75],
        ),
    ]
}

const ZERO_ZERO: BlendComponent = BlendComponent {
    src_factor: Zero,
    dst_factor: Zero,
    operation: Add,
};

/// 1 つの式の 1 か所へ係数を置き、もう一方の式は 0 を返す状態を作る。
fn single(f: BlendFactor, dst_side: bool, on_alpha: bool) -> BlendState {
    let c = if dst_side {
        BlendComponent {
            src_factor: Zero,
            dst_factor: f,
            operation: Add,
        }
    } else {
        BlendComponent {
            src_factor: f,
            dst_factor: Zero,
            operation: Add,
        }
    };
    if on_alpha {
        BlendState {
            color: ZERO_ZERO,
            alpha: c,
        }
    } else {
        BlendState {
            color: c,
            alpha: ZERO_ZERO,
        }
    }
}

fn run(f: BlendFactor, dst_side: bool, on_alpha: bool, i: &BlendInputs) -> [f32; 4] {
    reference_blend(Some(&single(f, dst_side, on_alpha)), ColorWrites::ALL, i).unwrap()
}

/// `rows` の期待を、color の R・G・B と alpha の A について照らす。
fn check_rows(rows: &[Row], i: &BlendInputs) {
    for &(f, src_exp, dst_exp) in rows {
        for (dst_side, exp) in [(false, src_exp), (true, dst_exp)] {
            let c = run(f, dst_side, false, i);
            assert_eq!(c[..3], exp[..3], "color {f:?} dst_side={dst_side}");
            assert_eq!(c[3], 0.0, "color {f:?} leaves alpha at zero");
            let a = run(f, dst_side, true, i);
            assert_eq!(a[3], exp[3], "alpha {f:?} dst_side={dst_side}");
            assert_eq!(a[..3], [0.0; 3], "alpha {f:?} leaves color at zero");
        }
    }
}

// REND-136
#[test]
fn thirteen_factors_match_hand_values() {
    for (i, rows, sat) in [(inputs0(), rows0(), sat0()), (inputs1(), rows1(), sat1())] {
        assert_eq!(rows.len(), 12);
        check_rows(&rows, &i);
        // `SrcAlphaSaturated` は color だけ。
        let s = run(SrcAlphaSaturated, false, false, &i);
        assert_eq!(s[..3], sat.0);
        let d = run(SrcAlphaSaturated, true, false, &i);
        assert_eq!(d[..3], sat.1);
    }
}

// REND-137
#[test]
fn second_source_factors_match_hand_values() {
    check_rows(&second0(), &inputs0());
    check_rows(&second1(), &inputs1());

    for i in [inputs0(), inputs1()] {
        let none = BlendInputs { src1: None, ..i };
        for f in [Src1, OneMinusSrc1, Src1Alpha, OneMinusSrc1Alpha] {
            for dst_side in [false, true] {
                for on_alpha in [false, true] {
                    let b = single(f, dst_side, on_alpha);
                    assert_eq!(
                        reference_blend(Some(&b), ColorWrites::ALL, &none),
                        Err(BlendReferenceError::SecondSourceMissing),
                        "{f:?} dst_side={dst_side} alpha={on_alpha}"
                    );
                }
            }
        }
    }
}

// REND-138
#[test]
fn five_operations() {
    let i = BlendInputs {
        src: [0.75, 0.25, 0.5, 1.0],
        src1: None,
        dst: [0.5, 0.75, 0.5, 0.25],
        constant: [0.0; 4],
    };
    let cases = [
        (BlendOperation::Add, [1.25, 1.0, 1.0, 1.25]),
        (BlendOperation::Subtract, [0.25, -0.5, 0.0, 0.75]),
        (BlendOperation::ReverseSubtract, [-0.25, 0.5, 0.0, -0.75]),
        (BlendOperation::Min, [0.5, 0.25, 0.5, 0.25]),
        (BlendOperation::Max, [0.75, 0.75, 0.5, 1.0]),
    ];
    for (op, exp) in cases {
        let c = BlendComponent {
            src_factor: One,
            dst_factor: One,
            operation: op,
        };
        let b = BlendState { color: c, alpha: c };
        assert_eq!(
            reference_blend(Some(&b), ColorWrites::ALL, &i),
            Ok(exp),
            "{op:?}"
        );
    }
}

// REND-139
#[test]
fn predefined_states() {
    let i = BlendInputs {
        src: [1.0, 0.5, 0.25, 0.5],
        src1: None,
        dst: [0.25, 0.75, 0.5, 1.0],
        constant: [0.0; 4],
    };
    let cases = [
        (Some(BlendState::REPLACE), [1.0, 0.5, 0.25, 0.5]),
        (Some(BlendState::ALPHA_BLENDING), [0.625, 0.625, 0.375, 1.0]),
        (
            Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            [1.125, 0.875, 0.5, 1.0],
        ),
        (Some(BlendState::ADDITIVE), [1.25, 1.25, 0.75, 1.5]),
        (None, [1.0, 0.5, 0.25, 0.5]),
    ];
    for (b, exp) in cases {
        assert_eq!(
            reference_blend(b.as_ref(), ColorWrites::ALL, &i),
            Ok(exp),
            "{b:?}"
        );
    }
}

// REND-140
#[test]
fn write_mask_keeps_destination() {
    let i = BlendInputs {
        src: [1.0, 0.5, 0.25, 0.5],
        src1: None,
        dst: [0.25, 0.75, 0.5, 1.0],
        constant: [0.0; 4],
    };
    let masks = [
        (ColorWrites::RED, [true, false, false, false]),
        (ColorWrites::GREEN, [false, true, false, false]),
        (ColorWrites::BLUE, [false, false, true, false]),
        (ColorWrites::ALPHA, [false, false, false, true]),
        (ColorWrites::COLOR, [true, true, true, false]),
        (ColorWrites::ALL, [true, true, true, true]),
    ];
    let cases = [
        (Some(BlendState::ADDITIVE), [1.25, 1.25, 0.75, 1.5]),
        (None, [1.0, 0.5, 0.25, 0.5]),
    ];
    for (b, computed) in cases {
        for (mask, written) in masks {
            let r = reference_blend(b.as_ref(), mask, &i).unwrap();
            for c in 0..4 {
                let exp = if written[c] { computed[c] } else { i.dst[c] };
                assert_eq!(r[c], exp, "{b:?} mask={} channel={c}", mask.bits());
            }
        }
    }
}

#[test]
fn inputs_outside_the_range_are_rejected() {
    let base = BlendInputs {
        src: [0.5; 4],
        src1: Some([0.5; 4]),
        dst: [0.5; 4],
        constant: [0.5; 4],
    };
    let bad = [-0.25, 1.25, f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
    for blend in [None, Some(BlendState::REPLACE)] {
        for input in 0..4 {
            for c in 0..4 {
                for v in bad {
                    let mut i = base;
                    match input {
                        0 => i.src[c] = v,
                        1 => i.src1.as_mut().unwrap()[c] = v,
                        2 => i.dst[c] = v,
                        _ => i.constant[c] = v,
                    }
                    assert_eq!(
                        reference_blend(blend.as_ref(), ColorWrites::ALL, &i),
                        Err(BlendReferenceError::InputOutOfRange),
                        "input={input} c={c} v={v}"
                    );
                }
            }
        }
        for v in [0.0, 1.0, -0.0] {
            let i = BlendInputs {
                src: [v; 4],
                src1: Some([v; 4]),
                dst: [v; 4],
                constant: [v; 4],
            };
            assert!(
                reference_blend(blend.as_ref(), ColorWrites::ALL, &i).is_ok(),
                "{v}"
            );
        }
    }
}

#[test]
fn rejected_combinations() {
    let i = inputs0();
    let factors = [
        Zero,
        One,
        Src,
        OneMinusSrc,
        SrcAlpha,
        OneMinusSrcAlpha,
        Dst,
        OneMinusDst,
        DstAlpha,
        OneMinusDstAlpha,
        SrcAlphaSaturated,
        Constant,
        OneMinusConstant,
        Src1,
        OneMinusSrc1,
        Src1Alpha,
        OneMinusSrc1Alpha,
    ];
    let comp = |s, d, o| BlendComponent {
        src_factor: s,
        dst_factor: d,
        operation: o,
    };

    // 飽和の係数は alpha では拒まれ、color では通る。
    for (s, d) in [(SrcAlphaSaturated, Zero), (Zero, SrcAlphaSaturated)] {
        let on_alpha = BlendState {
            color: BlendComponent::REPLACE,
            alpha: comp(s, d, Add),
        };
        assert_eq!(
            reference_blend(Some(&on_alpha), ColorWrites::ALL, &i),
            Err(BlendReferenceError::SaturatedAlphaFactor)
        );
        let on_color = BlendState {
            color: comp(s, d, Add),
            alpha: BlendComponent::REPLACE,
        };
        assert!(reference_blend(Some(&on_color), ColorWrites::ALL, &i).is_ok());
    }

    // Min・Max は係数の両方が One でなければ拒まれる。
    for op in [BlendOperation::Min, BlendOperation::Max] {
        for f in factors {
            if f == One {
                continue;
            }
            for (s, d) in [(f, One), (One, f)] {
                let on_color = BlendState {
                    color: comp(s, d, op),
                    alpha: BlendComponent::REPLACE,
                };
                assert_eq!(
                    reference_blend(Some(&on_color), ColorWrites::ALL, &i),
                    Err(BlendReferenceError::MinMaxFactorNotOne),
                    "color {op:?} {f:?}"
                );
                if f != SrcAlphaSaturated {
                    let on_alpha = BlendState {
                        color: BlendComponent::REPLACE,
                        alpha: comp(s, d, op),
                    };
                    assert_eq!(
                        reference_blend(Some(&on_alpha), ColorWrites::ALL, &i),
                        Err(BlendReferenceError::MinMaxFactorNotOne),
                        "alpha {op:?} {f:?}"
                    );
                }
            }
        }
    }

    // 順: color の Min の違反が alpha の飽和より先。
    let both = BlendState {
        color: comp(Zero, Zero, BlendOperation::Min),
        alpha: comp(SrcAlphaSaturated, Zero, Add),
    };
    assert_eq!(
        reference_blend(Some(&both), ColorWrites::ALL, &i),
        Err(BlendReferenceError::MinMaxFactorNotOne)
    );

    // 同じ成分では 2 つ目の入力の欠けが Min の違反より先。
    let missing = BlendState {
        color: comp(Src1, One, BlendOperation::Min),
        alpha: BlendComponent::REPLACE,
    };
    let no_src1 = BlendInputs { src1: None, ..i };
    assert_eq!(
        reference_blend(Some(&missing), ColorWrites::ALL, &no_src1),
        Err(BlendReferenceError::SecondSourceMissing)
    );

    // blend が None なら 2 つ目の入力が無くても通る。
    assert!(reference_blend(None, ColorWrites::ALL, &no_src1).is_ok());
}
