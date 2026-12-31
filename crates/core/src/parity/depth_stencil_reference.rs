//! 深度・ステンシルの CPU の参照（TASK-2244）。試験から呼ばれる。
//!
//! feature `test-support` と `graphics` の両方があるときだけ公開される。
//! 深度とステンシルの比較、ステンシルの操作と書き込み、1 サンプル分の更新、深度バイアスを扱う。
//! どれも値を受けて結果を返し、引数は書き換えない。

use crate::error::ContractError;
use crate::graphics::{
    CompareFunction, DepthBiasState, DepthStencilState, StencilFaceState, StencilOperation,
    check_depth_stencil_state,
};

/// 1 サンプルの深度とステンシルの値。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DepthStencilSample {
    /// 深度の値。
    pub depth: f32,
    /// ステンシルの値。
    pub stencil: u8,
}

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

/// ステンシルの操作を当てた値を返す。
///
/// `reference` は `u8` に切り詰める。`stored` にはマスクを掛ける前の値を渡す。
/// 書き込みのマスクは [`reference_stencil_write`] が当てる。
///
/// ```
/// use fandhe_silicon_core::graphics::StencilOperation;
/// use fandhe_silicon_core::parity::depth_stencil_reference::reference_stencil_operation;
///
/// assert_eq!(reference_stencil_operation(StencilOperation::IncrementWrap, 0, 255), 0);
/// ```
#[must_use]
pub fn reference_stencil_operation(operation: StencilOperation, reference: u32, stored: u8) -> u8 {
    match operation {
        StencilOperation::Keep => stored,
        StencilOperation::Zero => 0,
        // ステンシルの値は 8 ビットなので、上位のビットは意図して捨てる。
        StencilOperation::Replace => reference as u8,
        StencilOperation::Invert => !stored,
        StencilOperation::IncrementClamp => stored.saturating_add(1),
        StencilOperation::DecrementClamp => stored.saturating_sub(1),
        StencilOperation::IncrementWrap => stored.wrapping_add(1),
        StencilOperation::DecrementWrap => stored.wrapping_sub(1),
    }
}

/// `write_mask` のビットだけを `value` から取り、残りを `stored` のまま返す。
///
/// `write_mask` は `u8` に切り詰める。
///
/// ```
/// use fandhe_silicon_core::parity::depth_stencil_reference::reference_stencil_write;
///
/// assert_eq!(reference_stencil_write(0x0f, 0xab, 0xcd), 0xad);
/// ```
#[must_use]
pub fn reference_stencil_write(write_mask: u32, stored: u8, value: u8) -> u8 {
    let mask = write_mask as u8;
    (stored & !mask) | (value & mask)
}

/// 1 サンプル分のステンシルテストと深度テストを流し、更新後の値と両方を通ったかを返す。
///
/// `face` には `state.stencil` の `front` か `back` を渡す。`state.bias` は深度の計算に使わないので、
/// `depth` にはバイアスを足した後の値を渡す。`depth` は量子化も切り詰めもしない。
/// `depth_compare` の `None` は `Always`、`depth_write_enabled` の `None` は書かないとして扱う。
///
/// ```
/// use fandhe_silicon_core::graphics::{
///     CompareFunction, DepthBiasState, DepthStencilState, StencilFaceState, StencilState,
/// };
/// use fandhe_silicon_core::parity::depth_stencil_reference::{
///     DepthStencilSample, reference_depth_stencil_update,
/// };
/// use fandhe_silicon_core::texture_format::TextureFormat;
/// let state = DepthStencilState {
///     format: TextureFormat::Depth32Float,
///     depth_write_enabled: Some(true),
///     depth_compare: Some(CompareFunction::Less),
///     stencil: StencilState::default(),
///     bias: DepthBiasState::default(),
/// };
/// let stored = DepthStencilSample { depth: 0.5, stencil: 0 };
/// let face = StencilFaceState::IGNORE;
/// let (next, passed) =
///     reference_depth_stencil_update(&state, &face, 0, 0.25, stored).unwrap();
/// assert!(passed);
/// assert_eq!(next.depth, 0.25);
/// ```
///
/// # Errors
///
/// [`check_depth_stencil_state`] が状態を断るとき、`face` がどちらの面とも違うとき、
/// `depth` か `stored.depth` が NaN のときは [`ContractError::InvalidArgument`]。
pub fn reference_depth_stencil_update(
    state: &DepthStencilState,
    face: &StencilFaceState,
    reference: u32,
    depth: f32,
    stored: DepthStencilSample,
) -> Result<(DepthStencilSample, bool), ContractError> {
    check_depth_stencil_state(state)?;
    if *face != state.stencil.front && *face != state.stencil.back {
        return Err(ContractError::InvalidArgument(format!(
            "face is neither the front nor the back stencil face: {face:?}"
        )));
    }
    // NaN の拒否がステンシルの合否に左右されないように、深度を先に比べる。
    let compare = state.depth_compare.unwrap_or(CompareFunction::Always);
    let depth_passed = reference_depth_compare(compare, depth, stored.depth)?;
    let stencil_enabled = state.stencil.is_enabled();
    let stencil_passed = !stencil_enabled
        || reference_stencil_compare(
            face.compare,
            state.stencil.read_mask,
            reference,
            stored.stencil,
        );
    let passed = stencil_passed && depth_passed;

    let mut next = stored;
    if stencil_enabled {
        let operation = match (stencil_passed, depth_passed) {
            (false, _) => face.fail_op,
            (true, false) => face.depth_fail_op,
            (true, true) => face.pass_op,
        };
        let value = reference_stencil_operation(operation, reference, stored.stencil);
        next.stencil = reference_stencil_write(state.stencil.write_mask, stored.stencil, value);
    }
    if passed && state.depth_write_enabled == Some(true) {
        next.depth = depth;
    }
    Ok((next, passed))
}

/// 深度に足すバイアスの下限と上限。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DepthBiasRange {
    /// 小さいほうの値。
    pub min: f64,
    /// 大きいほうの値。
    pub max: f64,
}

/// `Depth32Float` の三角形の深度バイアスを、Vulkan の仕様の Depth Bias Computation の式で返す。
///
/// - `min`・`max` は、傾きの項の 2 通りの求め方（絶対値の最大と 2 乗和の平方根）が作る幅。
/// - `depths` は 3 頂点の深度で、0 以上。一定の項の単位は、その最大の `f32` の指数で決まる
///   (最大が非正規化数なら、指数は `f32::MIN_POSITIVE` と同じ)。
/// - `dzdx`・`dzdy` が `depths` と合うかは確かめない。
/// - `bias.clamp` は、正なら上限、負なら下限、0 は制限なし。
///
/// ```
/// use fandhe_silicon_core::graphics::DepthBiasState;
/// use fandhe_silicon_core::parity::depth_stencil_reference::reference_depth_bias;
///
/// let bias = DepthBiasState {
///     constant: 0,
///     slope_scale: 2.0,
///     clamp: 0.0,
/// };
/// let range = reference_depth_bias(&bias, [0.0, 0.25, 0.5], 0.25, 0.0).unwrap();
/// assert_eq!((range.min, range.max), (0.5, 0.5));
/// ```
///
/// # Errors
///
/// `depths`・`dzdx`・`dzdy`・`bias.slope_scale`・`bias.clamp` に有限でない値があるとき、
/// `depths` に負の値があるか最大が 0 のときは [`ContractError::InvalidArgument`]。
pub fn reference_depth_bias(
    bias: &DepthBiasState,
    depths: [f32; 3],
    dzdx: f32,
    dzdy: f32,
) -> Result<DepthBiasRange, ContractError> {
    // `f32::max` は NaN を無視するので、最大を取る前に検査する。
    let others = [dzdx, dzdy, bias.slope_scale, bias.clamp];
    if !depths.iter().chain(&others).all(|v| v.is_finite()) {
        return Err(ContractError::InvalidArgument(format!(
            "depth bias inputs must be finite: depths {depths:?}, dzdx {dzdx:?}, \
            dzdy {dzdy:?}, bias {bias:?}"
        )));
    }
    let max_depth = depths.iter().copied().fold(0.0, f32::max);
    if depths.iter().any(|&d| d < 0.0) || max_depth == 0.0 {
        return Err(ContractError::InvalidArgument(format!(
            "depths must not be negative and at least one must be positive: {depths:?}"
        )));
    }
    // 仮数のビットを落とすと、指数の 2 の冪だけが残る。非正規化数の指数は `f32` では最小の正規化数と同じ。
    let floored = f64::from(max_depth.max(f32::MIN_POSITIVE));
    let power = f64::from_bits(floored.to_bits() & f64::INFINITY.to_bits());
    let constant_term = power * f64::from(f32::EPSILON) * f64::from(bias.constant);
    let x = f64::from(dzdx).abs();
    let y = f64::from(dzdy).abs();
    let clamp = f64::from(bias.clamp);
    let value = |slope: f64| {
        let raw = slope * f64::from(bias.slope_scale) + constant_term;
        if clamp > 0.0 {
            raw.min(clamp)
        } else if clamp < 0.0 {
            raw.max(clamp)
        } else {
            raw
        }
    };
    let a = value(x.max(y));
    let b = value((x * x + y * y).sqrt());
    // `slope_scale` が負だと大小が逆になる。
    Ok(DepthBiasRange {
        min: a.min(b),
        max: a.max(b),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::StencilState;
    use crate::texture_format::TextureFormat;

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

    #[test]
    fn stencil_operation_matches_hand_table() {
        use StencilOperation as Op;
        // 参照値 0x15a の下位 8 ビットは 90。
        const INPUTS: [u8; 5] = [0, 1, 100, 254, 255];
        const EXPECTED: [(StencilOperation, [u8; 5]); 8] = [
            (Op::Keep, [0, 1, 100, 254, 255]),
            (Op::Zero, [0, 0, 0, 0, 0]),
            (Op::Replace, [90, 90, 90, 90, 90]),
            (Op::Invert, [255, 254, 155, 1, 0]),
            (Op::IncrementClamp, [1, 2, 101, 255, 255]),
            (Op::DecrementClamp, [0, 0, 99, 253, 254]),
            (Op::IncrementWrap, [1, 2, 101, 255, 0]),
            (Op::DecrementWrap, [255, 0, 99, 253, 254]),
        ];
        for (operation, expected) in EXPECTED {
            let actual = INPUTS.map(|stored| reference_stencil_operation(operation, 0x15a, stored));
            assert_eq!(actual, expected, "{operation:?}");
        }
    }

    #[test]
    fn stencil_write_keeps_bits_outside_mask() {
        for (write_mask, stored, value, expected) in [
            (0xff, 0xab, 0xcd, 0xcd),
            (0, 0xab, 0xcd, 0xab),
            (0x0f, 0xab, 0xcd, 0xad),
            (0xf0, 0x0f, 0x10, 0x1f),
            (0x100, 0xab, 0xcd, 0xab),
        ] {
            assert_eq!(
                reference_stencil_write(write_mask, stored, value),
                expected,
                "{write_mask:#x}"
            );
        }
    }

    const FACE: StencilFaceState = StencilFaceState {
        compare: CompareFunction::Equal,
        fail_op: StencilOperation::Zero,
        depth_fail_op: StencilOperation::Invert,
        pass_op: StencilOperation::IncrementClamp,
    };

    /// 両面が `face` で、深度が `Less`・書き込みありの状態。
    fn state(face: StencilFaceState, read_mask: u32, write_mask: u32) -> DepthStencilState {
        DepthStencilState {
            format: TextureFormat::Depth32FloatStencil8,
            depth_write_enabled: Some(true),
            depth_compare: Some(CompareFunction::Less),
            stencil: StencilState {
                front: face,
                back: face,
                read_mask,
                write_mask,
            },
            bias: DepthBiasState::default(),
        }
    }

    fn sample(depth: f32, stencil: u8) -> DepthStencilSample {
        DepthStencilSample { depth, stencil }
    }

    /// `state` の表の面で更新する。
    fn update(
        state: &DepthStencilState,
        reference: u32,
        depth: f32,
        stored: DepthStencilSample,
    ) -> (DepthStencilSample, bool) {
        reference_depth_stencil_update(state, &state.stencil.front, reference, depth, stored)
            .unwrap()
    }

    #[test]
    fn update_selects_operation_by_test_results() {
        let state = state(FACE, 0xff, 0xff);
        let stored = sample(0.5, 3);
        assert_eq!(update(&state, 4, 0.25, stored), (sample(0.5, 0), false));
        assert_eq!(update(&state, 3, 0.75, stored), (sample(0.5, 252), false));
        assert_eq!(update(&state, 3, 0.25, stored), (sample(0.25, 4), true));
        let no_write = DepthStencilState {
            depth_write_enabled: Some(false),
            ..state
        };
        assert_eq!(update(&no_write, 3, 0.25, stored), (sample(0.5, 4), true));
    }

    #[test]
    fn update_writes_depth_as_given() {
        let bias = DepthBiasState {
            constant: 1_000_000,
            slope_scale: 2.0,
            clamp: 0.5,
        };
        // 0〜1 の外で、粗い刻みにも乗らない値。
        let above = f32::from_bits(1.5f32.to_bits() + 1);
        let below = f32::from_bits((-1.0f32).to_bits() + 1);
        for (compare, depth) in [
            (CompareFunction::Greater, above),
            (CompareFunction::Less, below),
        ] {
            let state = DepthStencilState {
                depth_compare: Some(compare),
                bias,
                ..state(FACE, 0xff, 0xff)
            };
            assert_eq!(
                update(&state, 3, depth, sample(0.5, 3)),
                (sample(depth, 4), true),
                "{compare:?}"
            );
        }
    }

    #[test]
    fn update_applies_operation_to_unmasked_value() {
        let face = StencilFaceState {
            pass_op: StencilOperation::DecrementClamp,
            ..FACE
        };
        let state = state(face, 0x0f, 0xff);
        assert_eq!(
            update(&state, 0x1f, 0.25, sample(0.5, 0xff)),
            (sample(0.25, 0xfe), true)
        );
    }

    #[test]
    fn update_replace_ignores_read_mask() {
        let face = StencilFaceState {
            pass_op: StencilOperation::Replace,
            ..FACE
        };
        let state = state(face, 0x0f, 0xff);
        assert_eq!(
            update(&state, 0x1af, 0.25, sample(0.5, 0x0f)),
            (sample(0.25, 0xaf), true)
        );
    }

    #[test]
    fn update_skips_stencil_when_disabled() {
        let face = StencilFaceState {
            compare: CompareFunction::Never,
            fail_op: StencilOperation::Zero,
            ..StencilFaceState::IGNORE
        };
        let stored = sample(0.5, 7);
        assert_eq!(
            update(&state(face, 0, 0), 0, 0.25, stored),
            (sample(0.25, 7), true)
        );
        assert_eq!(update(&state(face, 1, 0), 0, 0.25, stored), (stored, false));
        let ignore = state(StencilFaceState::IGNORE, 0xff, 0xff);
        assert_eq!(update(&ignore, 9, 0.25, stored), (sample(0.25, 7), true));
    }

    #[test]
    fn update_without_depth_aspect_applies_pass_op() {
        let state = DepthStencilState {
            format: TextureFormat::Stencil8,
            depth_write_enabled: None,
            depth_compare: None,
            ..state(
                StencilFaceState {
                    depth_fail_op: StencilOperation::Keep,
                    ..FACE
                },
                0xff,
                0xff,
            )
        };
        assert_eq!(
            update(&state, 3, 0.75, sample(0.5, 3)),
            (sample(0.5, 4), true)
        );
    }

    #[test]
    fn update_uses_given_face() {
        let back = StencilFaceState {
            pass_op: StencilOperation::Zero,
            ..FACE
        };
        let mut state = state(FACE, 0xff, 0xff);
        state.stencil.back = back;
        let run =
            |face| reference_depth_stencil_update(&state, &face, 3, 0.25, sample(0.5, 3)).unwrap();
        assert_eq!(run(FACE), (sample(0.25, 4), true));
        assert_eq!(run(back), (sample(0.25, 0), true));
    }

    #[test]
    fn update_rejects_invalid_arguments() {
        let valid = state(FACE, 0xff, 0xff);
        let color = DepthStencilState {
            format: TextureFormat::Rgba8Unorm,
            ..valid
        };
        // 参照値 4 はステンシルテストに落ちる。NaN はそれでも断る。
        for (state, face, depth, stored_depth) in [
            (valid, StencilFaceState::IGNORE, 0.25, 0.5),
            (color, FACE, 0.25, 0.5),
            (valid, FACE, f32::NAN, 0.5),
            (valid, FACE, 0.25, f32::NAN),
        ] {
            let result =
                reference_depth_stencil_update(&state, &face, 4, depth, sample(stored_depth, 3));
            assert!(
                matches!(result, Err(ContractError::InvalidArgument(_))),
                "{:?} {face:?} {depth:?} {stored_depth:?}",
                state.format
            );
        }
    }

    fn bias_state(constant: i32, slope_scale: f32, clamp: f32) -> DepthBiasState {
        DepthBiasState {
            constant,
            slope_scale,
            clamp,
        }
    }

    fn range(min: f64, max: f64) -> DepthBiasRange {
        DepthBiasRange { min, max }
    }

    /// 傾き 0 で、一定の項だけを返す。
    fn constant_bias(constant: i32, depths: [f32; 3]) -> DepthBiasRange {
        reference_depth_bias(&bias_state(constant, 0.0, 0.0), depths, 0.0, 0.0).unwrap()
    }

    #[test]
    fn bias_constant_uses_exponent_of_max_depth() {
        let expected = 3.0 * 2f64.powi(-24);
        for depths in [[0.25, 0.5, 0.125], [0.5, 0.125, 0.25], [0.125, 0.25, 0.5]] {
            assert_eq!(
                constant_bias(3, depths),
                range(expected, expected),
                "{depths:?}"
            );
        }
    }

    #[test]
    fn bias_constant_unit_at_exponent_boundaries() {
        let below = |v: f32| f32::from_bits(v.to_bits() - 1);
        for (depth, exponent) in [
            (1.0, -23),
            (below(1.0), -24),
            (0.5, -24),
            (below(0.5), -25),
            (f32::MIN_POSITIVE, -149),
            (below(f32::MIN_POSITIVE), -149),
            (f32::from_bits(1), -149),
        ] {
            let unit = 2f64.powi(exponent);
            assert_eq!(constant_bias(1, [depth; 3]), range(unit, unit), "{depth:e}");
        }
    }

    #[test]
    fn bias_constant_extremes_are_not_rounded() {
        let max = 2_147_483_647.0 * 2f64.powi(-23);
        assert_eq!(constant_bias(i32::MAX, [1.0; 3]), range(max, max));
        assert_eq!(constant_bias(i32::MIN, [1.0; 3]), range(-256.0, -256.0));
    }

    /// 一定の項が 0 で、傾きが (`dzdx`, `dzdy`) の結果。
    fn slope_bias(slope_scale: f32, clamp: f32, dzdx: f32, dzdy: f32) -> DepthBiasRange {
        let bias = bias_state(0, slope_scale, clamp);
        reference_depth_bias(&bias, [0.5; 3], dzdx, dzdy).unwrap()
    }

    #[test]
    fn bias_slope_gives_range() {
        assert_eq!(slope_bias(2.0, 0.0, 3.0, -4.0), range(8.0, 10.0));
        assert_eq!(slope_bias(-2.0, 0.0, 3.0, -4.0), range(-10.0, -8.0));
        assert_eq!(slope_bias(2.0, 0.0, -3.0, 0.0), range(6.0, 6.0));
        assert_eq!(slope_bias(2.0, 0.0, 0.0, -4.0), range(8.0, 8.0));
    }

    #[test]
    fn bias_adds_constant_and_slope_terms() {
        let bias = bias_state(2, 2.0, 0.0);
        let actual = reference_depth_bias(&bias, [1.0; 3], 3.0, -4.0).unwrap();
        let unit = 2f64.powi(-22);
        assert_eq!(actual, range(8.0 + unit, 10.0 + unit));
    }

    #[test]
    fn bias_clamp_applies_to_sum_of_terms() {
        let bias = bias_state(1, 2.0, 9.0);
        let actual = reference_depth_bias(&bias, [1.0; 3], 3.0, -4.0).unwrap();
        assert_eq!(actual, range(8.0 + 2f64.powi(-23), 9.0));
    }

    #[test]
    fn bias_clamp_limits_by_sign() {
        for (slope_scale, clamp, min, max) in [
            (2.0, 9.0, 8.0, 9.0),
            (2.0, 1.0, 1.0, 1.0),
            (2.0, -9.0, 8.0, 10.0),
            (2.0, 0.0, 8.0, 10.0),
            (2.0, -0.0, 8.0, 10.0),
            (-2.0, -9.0, -9.0, -8.0),
            (-2.0, 9.0, -10.0, -8.0),
        ] {
            assert_eq!(
                slope_bias(slope_scale, clamp, 3.0, -4.0),
                range(min, max),
                "{slope_scale} {clamp:?}"
            );
        }
    }

    #[test]
    fn bias_stays_finite_for_largest_inputs() {
        let actual = slope_bias(f32::MAX, 0.0, f32::MAX, f32::MAX);
        assert!(actual.min.is_finite() && actual.max.is_finite());
        assert!(actual.min < actual.max);
    }

    #[test]
    fn bias_rejects_invalid_inputs() {
        let valid = ([0.5; 3], 1.0, 1.0, 1.0, 1.0);
        let mut cases = Vec::new();
        for depths in [[0.0; 3], [-0.0; 3], [-0.25, 0.5, 0.5], [0.5, 0.5, -0.25]] {
            cases.push((depths, valid.1, valid.2, valid.3, valid.4));
        }
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for index in 0..3 {
                let mut case = valid;
                case.0[index] = bad;
                cases.push(case);
            }
            cases.push((valid.0, bad, valid.2, valid.3, valid.4));
            cases.push((valid.0, valid.1, bad, valid.3, valid.4));
            cases.push((valid.0, valid.1, valid.2, bad, valid.4));
            cases.push((valid.0, valid.1, valid.2, valid.3, bad));
        }
        for case in cases {
            let (depths, dzdx, dzdy, slope_scale, clamp) = case;
            let bias = bias_state(1, slope_scale, clamp);
            assert!(
                matches!(
                    reference_depth_bias(&bias, depths, dzdx, dzdy),
                    Err(ContractError::InvalidArgument(_))
                ),
                "{case:?}"
            );
        }
    }

    #[test]
    fn bias_accepts_zero_vertices_and_depth_above_one() {
        let low = 2f64.powi(-24);
        assert_eq!(constant_bias(1, [0.0, -0.0, 0.5]), range(low, low));
        let high = 2f64.powi(-22);
        assert_eq!(constant_bias(1, [0.0, 2.0, 1.0]), range(high, high));
    }
}
