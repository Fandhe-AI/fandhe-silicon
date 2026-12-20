//! ブレンドの式の値を `f32` で計算する CPU の参照（TASK-2236）。試験から呼ばれる。
//!
//! feature `test-support` と `graphics` の両方があるときだけ公開される。
//! 式の値をそのまま返し、形式への変換・丸め・切り詰めはしない。
//! 入力の成分が有限でない・0 から 1 の外にある、2 つ目の入力が要るのに無い、
//! アルファの成分に飽和の係数がある、`Min`・`Max` の係数が `One` でない、の各場合は値を計算せず `Err` を返す。

use std::fmt;

use crate::graphics::{BlendComponent, BlendFactor, BlendOperation, BlendState, ColorWrites};

/// ブレンドの入力。成分は R・G・B・A の順。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlendInputs {
    /// シェーダーの 1 つ目の出力。
    pub src: [f32; 4],
    /// シェーダーの 2 つ目の出力。2 つ目の入力を使う係数があるときに要る。
    pub src1: Option<[f32; 4]>,
    /// 描画先の現在の値。
    pub dst: [f32; 4],
    /// ブレンド定数。
    pub constant: [f32; 4],
}

/// [`reference_blend`] が入力を拒む理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlendReferenceError {
    /// 入力の成分が有限でない、または 0 から 1 の外にある。
    InputOutOfRange,
    /// 2 つ目の入力を使う係数があるのに `src1` が無い。
    SecondSourceMissing,
    /// アルファの成分の係数に `SrcAlphaSaturated` がある。
    SaturatedAlphaFactor,
    /// `Min`・`Max` の成分の係数が両方とも `One` ではない。
    MinMaxFactorNotOne,
}

impl fmt::Display for BlendReferenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InputOutOfRange => {
                write!(f, "blend input component is not finite or outside 0 to 1")
            }
            Self::SecondSourceMissing => write!(
                f,
                "second source blend factor requires a second source input"
            ),
            Self::SaturatedAlphaFactor => write!(
                f,
                "saturated source alpha factor is not supported in the alpha component"
            ),
            Self::MinMaxFactorNotOne => write!(
                f,
                "min and max blend operations require both factors to be one"
            ),
        }
    }
}

impl std::error::Error for BlendReferenceError {}

/// 1 チャネルぶんの係数の値を出すための入力。
struct ChannelInputs {
    src_c: f32,
    src_a: f32,
    dst_c: f32,
    dst_a: f32,
    constant_c: f32,
    src1_c: f32,
    src1_a: f32,
}

fn in_range(v: &[f32; 4]) -> bool {
    v.iter().all(|x| x.is_finite() && (0.0..=1.0).contains(x))
}

fn factor_value(f: BlendFactor, ch: &ChannelInputs) -> f32 {
    match f {
        BlendFactor::Zero => 0.0,
        BlendFactor::One => 1.0,
        BlendFactor::Src => ch.src_c,
        BlendFactor::OneMinusSrc => 1.0 - ch.src_c,
        BlendFactor::SrcAlpha => ch.src_a,
        BlendFactor::OneMinusSrcAlpha => 1.0 - ch.src_a,
        BlendFactor::Dst => ch.dst_c,
        BlendFactor::OneMinusDst => 1.0 - ch.dst_c,
        BlendFactor::DstAlpha => ch.dst_a,
        BlendFactor::OneMinusDstAlpha => 1.0 - ch.dst_a,
        BlendFactor::SrcAlphaSaturated => ch.src_a.min(1.0 - ch.dst_a),
        BlendFactor::Constant => ch.constant_c,
        BlendFactor::OneMinusConstant => 1.0 - ch.constant_c,
        BlendFactor::Src1 => ch.src1_c,
        BlendFactor::OneMinusSrc1 => 1.0 - ch.src1_c,
        BlendFactor::Src1Alpha => ch.src1_a,
        BlendFactor::OneMinusSrc1Alpha => 1.0 - ch.src1_a,
    }
}

fn is_one(f: BlendFactor) -> bool {
    match f {
        BlendFactor::One => true,
        BlendFactor::Zero
        | BlendFactor::Src
        | BlendFactor::OneMinusSrc
        | BlendFactor::SrcAlpha
        | BlendFactor::OneMinusSrcAlpha
        | BlendFactor::Dst
        | BlendFactor::OneMinusDst
        | BlendFactor::DstAlpha
        | BlendFactor::OneMinusDstAlpha
        | BlendFactor::SrcAlphaSaturated
        | BlendFactor::Constant
        | BlendFactor::OneMinusConstant
        | BlendFactor::Src1
        | BlendFactor::OneMinusSrc1
        | BlendFactor::Src1Alpha
        | BlendFactor::OneMinusSrc1Alpha => false,
    }
}

/// 1 つの成分の組み合わせを照らす。`alpha` はアルファの成分かどうか。
fn check_component(
    c: &BlendComponent,
    alpha: bool,
    has_src1: bool,
) -> Result<(), BlendReferenceError> {
    let factors = [c.src_factor, c.dst_factor];
    if !has_src1 && factors.iter().any(|f| f.uses_second_source()) {
        return Err(BlendReferenceError::SecondSourceMissing);
    }
    if alpha
        && factors
            .iter()
            .any(|f| matches!(f, BlendFactor::SrcAlphaSaturated))
    {
        return Err(BlendReferenceError::SaturatedAlphaFactor);
    }
    let min_max = match c.operation {
        BlendOperation::Min | BlendOperation::Max => true,
        BlendOperation::Add | BlendOperation::Subtract | BlendOperation::ReverseSubtract => false,
    };
    if min_max && !(is_one(c.src_factor) && is_one(c.dst_factor)) {
        return Err(BlendReferenceError::MinMaxFactorNotOne);
    }
    Ok(())
}

fn apply(c: &BlendComponent, ch: &ChannelInputs, s: f32, d: f32) -> f32 {
    let a = s * factor_value(c.src_factor, ch);
    let b = d * factor_value(c.dst_factor, ch);
    match c.operation {
        BlendOperation::Add => a + b,
        BlendOperation::Subtract => a - b,
        BlendOperation::ReverseSubtract => b - a,
        BlendOperation::Min => a.min(b),
        BlendOperation::Max => a.max(b),
    }
}

/// ブレンドの式の値を返す。`blend` が `None` のときは `src` が元になる。
///
/// 入力の範囲を全成分について先に照らし、続けて `color`、`alpha` の順に成分ごとの組み合わせを照らす。
/// `write_mask` に無いチャネルは `dst` の値のまま返す。結果の形式への変換・丸め・切り詰めはしない。
pub fn reference_blend(
    blend: Option<&BlendState>,
    write_mask: ColorWrites,
    inputs: &BlendInputs,
) -> Result<[f32; 4], BlendReferenceError> {
    let src1_ok = match &inputs.src1 {
        Some(v) => in_range(v),
        None => true,
    };
    if !(in_range(&inputs.src) && src1_ok && in_range(&inputs.dst) && in_range(&inputs.constant)) {
        return Err(BlendReferenceError::InputOutOfRange);
    }
    let [sr, sg, sb, sa] = inputs.src;
    let [dr, dg, db, da] = inputs.dst;
    let [cr, cg, cb, _] = inputs.constant;
    let src1 = inputs.src1.unwrap_or([0.0; 4]);
    let [s1r, s1g, s1b, s1a] = src1;

    let computed = match blend {
        None => [sr, sg, sb, sa],
        Some(state) => {
            let has_src1 = inputs.src1.is_some();
            check_component(&state.color, false, has_src1)?;
            check_component(&state.alpha, true, has_src1)?;
            let ch = |src_c, dst_c, constant_c, src1_c| ChannelInputs {
                src_c,
                src_a: sa,
                dst_c,
                dst_a: da,
                constant_c,
                src1_c,
                src1_a: s1a,
            };
            let ca = inputs.constant[3];
            [
                apply(&state.color, &ch(sr, dr, cr, s1r), sr, dr),
                apply(&state.color, &ch(sg, dg, cg, s1g), sg, dg),
                apply(&state.color, &ch(sb, db, cb, s1b), sb, db),
                apply(&state.alpha, &ch(sa, da, ca, s1a), sa, da),
            ]
        }
    };

    let keep = |bit: ColorWrites, v: f32, old: f32| if write_mask.contains(bit) { v } else { old };
    Ok([
        keep(ColorWrites::RED, computed[0], dr),
        keep(ColorWrites::GREEN, computed[1], dg),
        keep(ColorWrites::BLUE, computed[2], db),
        keep(ColorWrites::ALPHA, computed[3], da),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_strings() {
        assert_eq!(
            BlendReferenceError::InputOutOfRange.to_string(),
            "blend input component is not finite or outside 0 to 1"
        );
        assert_eq!(
            BlendReferenceError::SecondSourceMissing.to_string(),
            "second source blend factor requires a second source input"
        );
        assert_eq!(
            BlendReferenceError::SaturatedAlphaFactor.to_string(),
            "saturated source alpha factor is not supported in the alpha component"
        );
        assert_eq!(
            BlendReferenceError::MinMaxFactorNotOne.to_string(),
            "min and max blend operations require both factors to be one"
        );
    }

    #[test]
    fn factor_values_match_hand_values() {
        // 成分はすべて違う n/32。係数と積が f32 でちょうど表せる。
        let inputs = BlendInputs {
            src: [0.5, 0.25, 0.125, 0.75],
            src1: Some([0.375, 0.625, 0.875, 0.0625]),
            dst: [0.1875, 0.3125, 0.4375, 0.5625],
            constant: [0.6875, 0.8125, 0.9375, 0.03125],
        };
        // 手で計算した値。src[c] * 係数。順は R・G・B。
        let cases: [(BlendFactor, [f32; 3]); 17] = [
            (BlendFactor::Zero, [0.0, 0.0, 0.0]),
            (BlendFactor::One, [0.5, 0.25, 0.125]),
            (BlendFactor::Src, [0.25, 0.0625, 0.015625]),
            (BlendFactor::OneMinusSrc, [0.25, 0.1875, 0.109375]),
            (BlendFactor::SrcAlpha, [0.375, 0.1875, 0.09375]),
            (BlendFactor::OneMinusSrcAlpha, [0.125, 0.0625, 0.03125]),
            (BlendFactor::Dst, [0.09375, 0.078125, 0.0546875]),
            (BlendFactor::OneMinusDst, [0.40625, 0.171875, 0.0703125]),
            (BlendFactor::DstAlpha, [0.28125, 0.140625, 0.0703125]),
            (
                BlendFactor::OneMinusDstAlpha,
                [0.21875, 0.109375, 0.0546875],
            ),
            (
                BlendFactor::SrcAlphaSaturated,
                [0.21875, 0.109375, 0.0546875],
            ),
            (BlendFactor::Constant, [0.34375, 0.203125, 0.1171875]),
            (
                BlendFactor::OneMinusConstant,
                [0.15625, 0.046875, 0.0078125],
            ),
            (BlendFactor::Src1, [0.1875, 0.15625, 0.109375]),
            (BlendFactor::OneMinusSrc1, [0.3125, 0.09375, 0.015625]),
            (BlendFactor::Src1Alpha, [0.03125, 0.015625, 0.0078125]),
            (
                BlendFactor::OneMinusSrc1Alpha,
                [0.46875, 0.234375, 0.1171875],
            ),
        ];
        for (factor, expected) in cases {
            let state = BlendState {
                color: BlendComponent {
                    src_factor: factor,
                    dst_factor: BlendFactor::Zero,
                    operation: BlendOperation::Add,
                },
                alpha: BlendComponent::REPLACE,
            };
            let out = reference_blend(Some(&state), ColorWrites::ALL, &inputs).unwrap();
            assert_eq!(&out[..3], &expected[..], "{factor:?}");
        }
    }

    fn base_inputs() -> BlendInputs {
        BlendInputs {
            src: [0.5, 0.25, 0.125, 0.75],
            src1: None,
            dst: [0.25, 0.5, 0.75, 0.5],
            constant: [0.0; 4],
        }
    }

    fn comp(src: BlendFactor, dst: BlendFactor, op: BlendOperation) -> BlendComponent {
        BlendComponent {
            src_factor: src,
            dst_factor: dst,
            operation: op,
        }
    }

    fn state(color: BlendComponent, alpha: BlendComponent) -> BlendState {
        BlendState { color, alpha }
    }

    #[test]
    fn input_out_of_range_for_every_input() {
        let st = BlendState::REPLACE;
        for bad in [-0.125, 1.5, f32::NAN, f32::INFINITY] {
            for which in 0..4 {
                let mut i = base_inputs();
                i.src1 = Some([0.0; 4]);
                match which {
                    0 => i.src[2] = bad,
                    1 => i.src1 = Some([0.0, bad, 0.0, 0.0]),
                    2 => i.dst[3] = bad,
                    _ => i.constant[0] = bad,
                }
                assert_eq!(
                    reference_blend(Some(&st), ColorWrites::ALL, &i),
                    Err(BlendReferenceError::InputOutOfRange),
                    "{bad} {which}"
                );
            }
        }
        // 範囲の端は受け入れる。
        let mut i = base_inputs();
        i.src = [0.0, 1.0, 0.0, 1.0];
        assert!(reference_blend(Some(&st), ColorWrites::ALL, &i).is_ok());
    }

    #[test]
    fn second_source_missing_and_present() {
        let st = state(
            comp(BlendFactor::Src1, BlendFactor::Zero, BlendOperation::Add),
            BlendComponent::REPLACE,
        );
        let mut i = base_inputs();
        assert_eq!(
            reference_blend(Some(&st), ColorWrites::ALL, &i),
            Err(BlendReferenceError::SecondSourceMissing)
        );
        // alpha 側の係数でも拒む。
        let st_a = state(
            BlendComponent::REPLACE,
            comp(
                BlendFactor::One,
                BlendFactor::Src1Alpha,
                BlendOperation::Add,
            ),
        );
        assert_eq!(
            reference_blend(Some(&st_a), ColorWrites::ALL, &i),
            Err(BlendReferenceError::SecondSourceMissing)
        );
        i.src1 = Some([0.5; 4]);
        assert!(reference_blend(Some(&st), ColorWrites::ALL, &i).is_ok());
    }

    #[test]
    fn saturated_alpha_factor_rejected_only_in_alpha() {
        let sat = |src, dst| comp(src, dst, BlendOperation::Add);
        let i = base_inputs();
        for alpha in [
            sat(BlendFactor::SrcAlphaSaturated, BlendFactor::Zero),
            sat(BlendFactor::One, BlendFactor::SrcAlphaSaturated),
        ] {
            assert_eq!(
                reference_blend(
                    Some(&state(BlendComponent::REPLACE, alpha)),
                    ColorWrites::ALL,
                    &i
                ),
                Err(BlendReferenceError::SaturatedAlphaFactor)
            );
        }
        let ok = state(
            sat(BlendFactor::SrcAlphaSaturated, BlendFactor::Zero),
            BlendComponent::REPLACE,
        );
        assert!(reference_blend(Some(&ok), ColorWrites::ALL, &i).is_ok());
    }

    #[test]
    fn min_max_requires_both_factors_one() {
        let i = base_inputs();
        for op in [BlendOperation::Min, BlendOperation::Max] {
            for (s, d) in [
                (BlendFactor::Zero, BlendFactor::One),
                (BlendFactor::One, BlendFactor::Zero),
                (BlendFactor::SrcAlpha, BlendFactor::SrcAlpha),
            ] {
                let st = state(comp(s, d, op), BlendComponent::REPLACE);
                assert_eq!(
                    reference_blend(Some(&st), ColorWrites::ALL, &i),
                    Err(BlendReferenceError::MinMaxFactorNotOne)
                );
                let st = state(BlendComponent::REPLACE, comp(s, d, op));
                assert_eq!(
                    reference_blend(Some(&st), ColorWrites::ALL, &i),
                    Err(BlendReferenceError::MinMaxFactorNotOne)
                );
            }
        }
    }

    #[test]
    fn error_priority_order() {
        let mut bad_range = base_inputs();
        bad_range.src[0] = 2.0;
        // 入力の範囲が、成分の組み合わせの検査より先。
        let all_bad = state(
            comp(BlendFactor::Src1, BlendFactor::Zero, BlendOperation::Min),
            comp(
                BlendFactor::SrcAlphaSaturated,
                BlendFactor::Zero,
                BlendOperation::Add,
            ),
        );
        assert_eq!(
            reference_blend(Some(&all_bad), ColorWrites::ALL, &bad_range),
            Err(BlendReferenceError::InputOutOfRange)
        );
        // 同じ成分の中では、2 つ目の入力の欠落が Min/Max より先。
        let i = base_inputs();
        let st = state(
            comp(BlendFactor::Src1, BlendFactor::Zero, BlendOperation::Min),
            BlendComponent::REPLACE,
        );
        assert_eq!(
            reference_blend(Some(&st), ColorWrites::ALL, &i),
            Err(BlendReferenceError::SecondSourceMissing)
        );
        // alpha の中では、飽和が Min/Max より先。
        let st = state(
            BlendComponent::REPLACE,
            comp(
                BlendFactor::SrcAlphaSaturated,
                BlendFactor::Zero,
                BlendOperation::Max,
            ),
        );
        assert_eq!(
            reference_blend(Some(&st), ColorWrites::ALL, &i),
            Err(BlendReferenceError::SaturatedAlphaFactor)
        );
        // color の誤りが alpha の誤りより先。
        let st = state(
            comp(BlendFactor::Zero, BlendFactor::Zero, BlendOperation::Min),
            comp(
                BlendFactor::SrcAlphaSaturated,
                BlendFactor::Zero,
                BlendOperation::Add,
            ),
        );
        assert_eq!(
            reference_blend(Some(&st), ColorWrites::ALL, &i),
            Err(BlendReferenceError::MinMaxFactorNotOne)
        );
    }

    #[test]
    fn operations_hand_values() {
        // a = src * SrcAlpha(0.75)、b = dst * One。
        let i = base_inputs();
        let run = |op| {
            let c = comp(BlendFactor::SrcAlpha, BlendFactor::One, op);
            reference_blend(
                Some(&state(c, BlendComponent::REPLACE)),
                ColorWrites::ALL,
                &i,
            )
            .unwrap()
        };
        // a = [0.375, 0.1875, 0.09375]、b = [0.25, 0.5, 0.75]
        assert_eq!(&run(BlendOperation::Add)[..3], &[0.625, 0.6875, 0.84375]);
        assert_eq!(
            &run(BlendOperation::Subtract)[..3],
            &[0.125, -0.3125, -0.65625]
        );
        assert_eq!(
            &run(BlendOperation::ReverseSubtract)[..3],
            &[-0.125, 0.3125, 0.65625]
        );
        // alpha は REPLACE のまま src の値。
        assert_eq!(run(BlendOperation::Add)[3], 0.75);
        // Min・Max は係数 One・One で、src と dst の成分ごとの最小・最大。
        let mm = |op| {
            let c = comp(BlendFactor::One, BlendFactor::One, op);
            reference_blend(Some(&state(c, c)), ColorWrites::ALL, &i).unwrap()
        };
        assert_eq!(mm(BlendOperation::Min), [0.25, 0.25, 0.125, 0.5]);
        assert_eq!(mm(BlendOperation::Max), [0.5, 0.5, 0.75, 0.75]);
    }

    #[test]
    fn alpha_component_uses_own_operation_and_factors() {
        let mut i = base_inputs();
        i.constant = [0.0, 0.0, 0.0, 0.5];
        i.src1 = Some([0.0, 0.0, 0.0, 0.25]);
        // color は Zero 同士、alpha は src_a * Constant + dst_a * Src1Alpha。
        let st = state(
            comp(BlendFactor::Zero, BlendFactor::Zero, BlendOperation::Add),
            comp(
                BlendFactor::Constant,
                BlendFactor::Src1Alpha,
                BlendOperation::Add,
            ),
        );
        let out = reference_blend(Some(&st), ColorWrites::ALL, &i).unwrap();
        assert_eq!(out[..3], [0.0, 0.0, 0.0]);
        // 0.75 * 0.5 + 0.5 * 0.25
        assert_eq!(out[3], 0.5);
        // DstAlpha・OneMinusSrcAlpha もアルファ値で決まる。
        let st = state(
            BlendComponent::REPLACE,
            comp(
                BlendFactor::DstAlpha,
                BlendFactor::OneMinusSrcAlpha,
                BlendOperation::Subtract,
            ),
        );
        // 0.75 * 0.5 - 0.5 * 0.25
        assert_eq!(
            reference_blend(Some(&st), ColorWrites::ALL, &i).unwrap()[3],
            0.25
        );
    }

    #[test]
    fn saturated_both_branches() {
        let st = state(
            comp(
                BlendFactor::SrcAlphaSaturated,
                BlendFactor::Zero,
                BlendOperation::Add,
            ),
            BlendComponent::REPLACE,
        );
        let run = |sa: f32, da: f32| {
            let mut i = base_inputs();
            i.src = [1.0, 1.0, 1.0, sa];
            i.dst[3] = da;
            reference_blend(Some(&st), ColorWrites::ALL, &i).unwrap()[0]
        };
        // src_a < 1 - dst_a: 係数は src_a。
        assert_eq!(run(0.25, 0.5), 0.25);
        // src_a > 1 - dst_a: 係数は 1 - dst_a。
        assert_eq!(run(0.75, 0.5), 0.5);
    }

    #[test]
    fn blend_none_returns_src_with_mask() {
        let i = base_inputs();
        assert_eq!(reference_blend(None, ColorWrites::ALL, &i).unwrap(), i.src);
        // blend なしでも書き込みマスクが効き、マスク外は dst のまま。
        assert_eq!(
            reference_blend(None, ColorWrites::RED, &i).unwrap(),
            [0.5, 0.5, 0.75, 0.5]
        );
        // blend なしは係数の検査をしない（入力の範囲だけ）。
        let mut bad = base_inputs();
        bad.src[0] = -1.0;
        assert_eq!(
            reference_blend(None, ColorWrites::ALL, &bad),
            Err(BlendReferenceError::InputOutOfRange)
        );
    }

    #[test]
    fn write_mask_keeps_dst_outside_mask() {
        let i = base_inputs();
        let st = BlendState::REPLACE;
        assert_eq!(
            reference_blend(Some(&st), ColorWrites::COLOR, &i).unwrap(),
            [0.5, 0.25, 0.125, 0.5]
        );
        assert_eq!(
            reference_blend(Some(&st), ColorWrites::ALPHA, &i).unwrap(),
            [0.25, 0.5, 0.75, 0.75]
        );
        assert_eq!(
            reference_blend(Some(&st), ColorWrites::GREEN, &i).unwrap(),
            [0.25, 0.25, 0.75, 0.5]
        );
        assert_eq!(
            reference_blend(Some(&st), ColorWrites::BLUE, &i).unwrap(),
            [0.25, 0.5, 0.125, 0.5]
        );
    }
}
