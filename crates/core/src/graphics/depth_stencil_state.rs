//! 深度・ステンシルの状態の値の型と、値の規則・能力の要求を作る純粋関数の置き場（TASK-2243）。
//!
//! `graphics` モジュールから再公開される（公開のパスは `fandhe_silicon_core::graphics::…`）。
//! 背後実装の API は呼ばず、状態を持たない。

use super::CompareFunction;
use crate::capability::{CapabilityLevel, FeatureId};
use crate::capability_requirement::Requirement;
use crate::downlevel_key::DOWNLEVEL_DEPTH_BIAS_CLAMP;
use crate::error::ContractError;
use crate::texture_format::TextureFormat;

/// テストの結果でステンシルの値をどう変えるか。既定は `Keep`。
/// 外の crate からは、ワイルドカードの腕の無い `match` は書けない。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::graphics::StencilOperation;
/// fn f(o: StencilOperation) -> u8 {
///     match o {
///         StencilOperation::Keep => 0,
///         StencilOperation::Zero => 1,
///         StencilOperation::Replace => 2,
///         StencilOperation::Invert => 3,
///         StencilOperation::IncrementClamp => 4,
///         StencilOperation::DecrementClamp => 5,
///         StencilOperation::IncrementWrap => 6,
///         StencilOperation::DecrementWrap => 7,
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum StencilOperation {
    /// 変えない。
    #[default]
    Keep,
    /// 0 にする。
    Zero,
    /// 参照値にする。
    Replace,
    /// ビットを反転する。
    Invert,
    /// 1 増やし、上限で止める。
    IncrementClamp,
    /// 1 減らし、0 で止める。
    DecrementClamp,
    /// 1 増やし、上限の次は 0 に戻る。
    IncrementWrap,
    /// 1 減らし、0 の次は上限に戻る。
    DecrementWrap,
}

/// 1 つの面のステンシルの比較と操作。既定は [`StencilFaceState::IGNORE`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StencilFaceState {
    /// 参照値とステンシルの値の比較。
    pub compare: CompareFunction,
    /// ステンシルテストに落ちたときの操作。
    pub fail_op: StencilOperation,
    /// ステンシルテストを通り、深度テストに落ちたときの操作。
    pub depth_fail_op: StencilOperation,
    /// 両方のテストを通ったときの操作。
    pub pass_op: StencilOperation,
}

impl StencilFaceState {
    /// 常に通し、ステンシルの値を変えない。
    pub const IGNORE: Self = Self {
        compare: CompareFunction::Always,
        fail_op: StencilOperation::Keep,
        depth_fail_op: StencilOperation::Keep,
        pass_op: StencilOperation::Keep,
    };

    /// 比較が参照値を使うか、操作のどれかが `Replace` のとき `true`。
    #[must_use]
    pub fn needs_ref_value(&self) -> bool {
        self.compare.needs_ref_value()
            || [self.fail_op, self.depth_fail_op, self.pass_op].contains(&StencilOperation::Replace)
    }
}

impl Default for StencilFaceState {
    fn default() -> Self {
        Self::IGNORE
    }
}

/// ステンシルの状態。既定は両面が [`StencilFaceState::IGNORE`]、マスクが 0。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct StencilState {
    /// 表向きの面。
    pub front: StencilFaceState,
    /// 裏向きの面。
    pub back: StencilFaceState,
    /// 比較の前に、参照値とステンシルの値に掛けるマスク。値は検査しない。
    pub read_mask: u32,
    /// 書き込むビットのマスク。値は検査しない。
    pub write_mask: u32,
}

impl StencilState {
    /// どちらかの面が `IGNORE` と違い、マスクのどちらかが 0 でないとき `true`。
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        (self.front != StencilFaceState::IGNORE || self.back != StencilFaceState::IGNORE)
            && (self.read_mask != 0 || self.write_mask != 0)
    }

    /// どちらかの面が参照値を使うとき `true`。マスクは見ない。
    #[must_use]
    pub fn needs_ref_value(&self) -> bool {
        self.front.needs_ref_value() || self.back.needs_ref_value()
    }
}

/// 深度に足すバイアス。既定は 3 つとも 0。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DepthBiasState {
    /// 深度の形式の最小の単位で数えた、一定のバイアス。
    pub constant: i32,
    /// 面の傾きに比例するバイアスの係数。
    pub slope_scale: f32,
    /// 正は上限、負は下限、0 は制限なし。
    pub clamp: f32,
}

impl DepthBiasState {
    /// `constant` か `slope_scale` が 0 でないとき `true`。`clamp` は見ない。
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.constant != 0 || self.slope_scale != 0.0
    }
}

/// 描画パイプラインの深度・ステンシルの状態。`Default` は実装されていない。
///
/// 欄の値は作る時に検査しない。規則は [`check_depth_stencil_state`] が照らす。
///
/// ```
/// use fandhe_silicon_core::graphics::{
///     CompareFunction, DepthBiasState, DepthStencilState, StencilState, check_depth_stencil_state,
/// };
/// use fandhe_silicon_core::texture_format::TextureFormat;
/// let state = DepthStencilState {
///     format: TextureFormat::Depth32Float,
///     depth_write_enabled: Some(true),
///     depth_compare: Some(CompareFunction::Less),
///     stencil: StencilState::default(),
///     bias: DepthBiasState::default(),
/// };
/// assert!(state.is_depth_enabled());
/// assert!(check_depth_stencil_state(&state).is_ok());
/// ```
///
/// ```compile_fail,E0277
/// use fandhe_silicon_core::graphics::DepthStencilState;
/// fn needs_default<T: Default>() {}
/// needs_default::<DepthStencilState>();
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DepthStencilState {
    /// 描画先の深度・ステンシルの形式。
    pub format: TextureFormat,
    /// 深度を書き込むか。深度の面を持つ形式では `Some` が要る。
    pub depth_write_enabled: Option<bool>,
    /// 深度の比較関数。
    pub depth_compare: Option<CompareFunction>,
    /// ステンシルの状態。
    pub stencil: StencilState,
    /// 深度のバイアス。
    pub bias: DepthBiasState,
}

impl DepthStencilState {
    /// 比較が `Always` 以外か、書き込むとき `true`。`None` は `Always`・`false` として扱う。
    #[must_use]
    pub fn is_depth_enabled(&self) -> bool {
        self.depth_compare
            .is_some_and(|compare| compare != CompareFunction::Always)
            || self.depth_write_enabled == Some(true)
    }
}

/// 状態の値の誤りを、上から照らして最初の 1 件だけ返す。device の能力は照らさない。
///
/// 1. `format` が深度の面もステンシルの面も持たない。
/// 2. `format` が深度の面を持ち、`depth_write_enabled` が `None`。
/// 3. `depth_write_enabled` が `Some(true)` か、どちらかの面の `depth_fail_op` が `Keep` でなく、
///    `depth_compare` が `None`。
/// 4. 深度テストが有効で、`format` が深度の面を持たない。
/// 5. ステンシルテストが有効で、`format` がステンシルの面を持たない。
/// 6. バイアスの `slope_scale` か `clamp` が NaN か無限大。
///
/// # Errors
///
/// 上の規則のどれかに当たると `ContractError::InvalidArgument`。
pub fn check_depth_stencil_state(state: &DepthStencilState) -> Result<(), ContractError> {
    let DepthStencilState {
        format,
        depth_write_enabled,
        depth_compare,
        stencil,
        bias,
    } = state;
    if !format.is_depth_stencil_format() {
        return Err(invalid(format_args!(
            "format has neither a depth nor a stencil aspect: {format:?}"
        )));
    }
    if format.has_depth_aspect() && depth_write_enabled.is_none() {
        return Err(invalid(format_args!(
            "depth_write_enabled is required: {format:?}"
        )));
    }
    let depth_fail_op_is_used =
        [stencil.front, stencil.back].map(|face| face.depth_fail_op) != [StencilOperation::Keep; 2];
    if depth_compare.is_none() && (*depth_write_enabled == Some(true) || depth_fail_op_is_used) {
        return Err(invalid(format_args!(
            "depth_compare is required by depth_write_enabled or depth_fail_op"
        )));
    }
    if state.is_depth_enabled() && !format.has_depth_aspect() {
        return Err(invalid(format_args!(
            "the depth test requires a depth aspect: {format:?}"
        )));
    }
    if stencil.is_enabled() && !format.has_stencil_aspect() {
        return Err(invalid(format_args!(
            "the stencil test requires a stencil aspect: {format:?}"
        )));
    }
    if !bias.slope_scale.is_finite() || !bias.clamp.is_finite() {
        return Err(invalid(format_args!(
            "bias slope_scale and clamp must be finite: {:?}, {:?}",
            bias.slope_scale, bias.clamp
        )));
    }
    Ok(())
}

/// 状態が要る機能を、形式・バイアスの `clamp` の順に並べる。1 つも要らなければ空。
///
/// `clamp` の分は、`clamp` が 0 でないとき、バイアスが有効でなくても入る。
/// `required` は `required_level(feature)` の値。値の誤りは照らさないので、
/// 先に [`check_depth_stencil_state`] を呼ぶ。返した列は `check_requirements` に渡せる。
#[must_use]
pub fn depth_stencil_requirements(
    state: &DepthStencilState,
    required_level: fn(FeatureId) -> CapabilityLevel,
) -> Vec<Requirement> {
    let clamp = (state.bias.clamp != 0.0).then_some(DOWNLEVEL_DEPTH_BIAS_CLAMP);
    state
        .format
        .required_feature()
        .into_iter()
        .chain(clamp)
        .map(|feature| Requirement {
            feature,
            required: required_level(feature),
        })
        .collect()
}

fn invalid(reason: std::fmt::Arguments<'_>) -> ContractError {
    ContractError::InvalidArgument(format!("depth stencil state: {reason}"))
}
