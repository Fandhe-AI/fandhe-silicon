//! ブレンドの状態の値の型と、色の出力の並びを能力の問合せに照らす純粋関数の置き場（TASK-2236）。
//!
//! `graphics` モジュールから再公開される（公開のパスは `fandhe_silicon_core::graphics::…`）。
//! 背後実装の API は呼ばず、状態を持たない。

use core::ops::{BitOr, BitOrAssign};

use crate::capability::{Capabilities, CapabilityLevel, FeatureId};
use crate::capability_requirement::{Requirement, check_requirements, satisfies};
use crate::downlevel_key::DOWNLEVEL_INDEPENDENT_BLEND;
use crate::error::ContractError;
use crate::feature_key::{FEATURE_DUAL_SOURCE_BLENDING, FEATURE_FLOAT32_BLENDABLE};
use crate::texture_format::TextureFormat;
use crate::texture_format_features::TextureFormatFeature;

/// ブレンドの係数。17 値を宣言の順に持つ。
///
/// `#[non_exhaustive]` ではない。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlendFactor {
    /// 0。
    Zero,
    /// 1。
    One,
    /// 出力の色。
    Src,
    /// 1 から出力の色を引いた値。
    OneMinusSrc,
    /// 出力のアルファ。
    SrcAlpha,
    /// 1 から出力のアルファを引いた値。
    OneMinusSrcAlpha,
    /// 描画先の色。
    Dst,
    /// 1 から描画先の色を引いた値。
    OneMinusDst,
    /// 描画先のアルファ。
    DstAlpha,
    /// 1 から描画先のアルファを引いた値。
    OneMinusDstAlpha,
    /// 出力のアルファと、1 から描画先のアルファを引いた値の小さい方。
    SrcAlphaSaturated,
    /// ブレンド定数。
    Constant,
    /// 1 からブレンド定数を引いた値。
    OneMinusConstant,
    /// 2 つ目の出力の色。
    Src1,
    /// 1 から 2 つ目の出力の色を引いた値。
    OneMinusSrc1,
    /// 2 つ目の出力のアルファ。
    Src1Alpha,
    /// 1 から 2 つ目の出力のアルファを引いた値。
    OneMinusSrc1Alpha,
}

impl BlendFactor {
    /// 2 つ目の出力を使う係数（最後の 4 値）なら `true`。
    ///
    /// ```
    /// use fandhe_silicon_core::graphics::BlendFactor;
    /// assert!(BlendFactor::Src1.uses_second_source());
    /// assert!(!BlendFactor::Src.uses_second_source());
    /// ```
    #[must_use]
    pub const fn uses_second_source(self) -> bool {
        match self {
            Self::Src1 | Self::OneMinusSrc1 | Self::Src1Alpha | Self::OneMinusSrc1Alpha => true,
            Self::Zero
            | Self::One
            | Self::Src
            | Self::OneMinusSrc
            | Self::SrcAlpha
            | Self::OneMinusSrcAlpha
            | Self::Dst
            | Self::OneMinusDst
            | Self::DstAlpha
            | Self::OneMinusDstAlpha
            | Self::SrcAlphaSaturated
            | Self::Constant
            | Self::OneMinusConstant => false,
        }
    }

    /// ブレンド定数を使う係数（`Constant`・`OneMinusConstant`）なら `true`。
    ///
    /// ```
    /// use fandhe_silicon_core::graphics::BlendFactor;
    /// assert!(BlendFactor::Constant.uses_constant());
    /// assert!(!BlendFactor::One.uses_constant());
    /// ```
    #[must_use]
    pub const fn uses_constant(self) -> bool {
        match self {
            Self::Constant | Self::OneMinusConstant => true,
            Self::Zero
            | Self::One
            | Self::Src
            | Self::OneMinusSrc
            | Self::SrcAlpha
            | Self::OneMinusSrcAlpha
            | Self::Dst
            | Self::OneMinusDst
            | Self::DstAlpha
            | Self::OneMinusDstAlpha
            | Self::SrcAlphaSaturated
            | Self::Src1
            | Self::OneMinusSrc1
            | Self::Src1Alpha
            | Self::OneMinusSrc1Alpha => false,
        }
    }
}

/// ブレンドの演算。既定は `Add`。`#[non_exhaustive]` ではない。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BlendOperation {
    /// 出力側の項と描画先側の項の和。
    #[default]
    Add,
    /// 出力側の項から描画先側の項を引く。
    Subtract,
    /// 描画先側の項から出力側の項を引く。
    ReverseSubtract,
    /// 2 つの項の小さい方。
    Min,
    /// 2 つの項の大きい方。
    Max,
}

/// 色かアルファの 1 つ分のブレンドの式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlendComponent {
    /// 出力側の係数。
    pub src_factor: BlendFactor,
    /// 描画先側の係数。
    pub dst_factor: BlendFactor,
    /// 演算。
    pub operation: BlendOperation,
}

impl BlendComponent {
    /// 出力で置き換える式（`One`・`Zero`・`Add`）。
    pub const REPLACE: Self = Self {
        src_factor: BlendFactor::One,
        dst_factor: BlendFactor::Zero,
        operation: BlendOperation::Add,
    };
    /// 出力を描画先の上に重ねる式（`One`・`OneMinusSrcAlpha`・`Add`）。
    pub const OVER: Self = Self {
        src_factor: BlendFactor::One,
        dst_factor: BlendFactor::OneMinusSrcAlpha,
        operation: BlendOperation::Add,
    };
}

impl Default for BlendComponent {
    /// [`BlendComponent::REPLACE`] を返す。
    fn default() -> Self {
        Self::REPLACE
    }
}

/// 色とアルファのブレンドの状態。
///
/// ```
/// use fandhe_silicon_core::graphics::{BlendComponent, BlendFactor, BlendState};
/// assert_eq!(BlendState::PREMULTIPLIED_ALPHA_BLENDING.color, BlendComponent::OVER);
/// assert_eq!(BlendState::ALPHA_BLENDING.color.src_factor, BlendFactor::SrcAlpha);
/// assert_eq!(BlendState::REPLACE.alpha, BlendComponent::REPLACE);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlendState {
    /// 色（R・G・B）の式。
    pub color: BlendComponent,
    /// アルファの式。
    pub alpha: BlendComponent,
}

impl BlendState {
    /// 色もアルファも [`BlendComponent::REPLACE`]。
    pub const REPLACE: Self = Self {
        color: BlendComponent::REPLACE,
        alpha: BlendComponent::REPLACE,
    };
    /// 色は `SrcAlpha`・`OneMinusSrcAlpha`・`Add`、アルファは [`BlendComponent::OVER`]。
    pub const ALPHA_BLENDING: Self = Self {
        color: BlendComponent {
            src_factor: BlendFactor::SrcAlpha,
            dst_factor: BlendFactor::OneMinusSrcAlpha,
            operation: BlendOperation::Add,
        },
        alpha: BlendComponent::OVER,
    };
    /// 色もアルファも [`BlendComponent::OVER`]。
    pub const PREMULTIPLIED_ALPHA_BLENDING: Self = Self {
        color: BlendComponent::OVER,
        alpha: BlendComponent::OVER,
    };
    /// 色もアルファも `One`・`One`・`Add`。
    pub const ADDITIVE: Self = Self {
        color: BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Add,
        },
        alpha: BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Add,
        },
    };
}

/// 書き込む色のチャネルの集合。内部のビットは非公開で、ビット列から値は作れない。値 0 の定数も無い。
///
/// ```
/// use fandhe_silicon_core::graphics::ColorWrites;
/// assert!(ColorWrites::ALL.contains(ColorWrites::COLOR));
/// assert_eq!((ColorWrites::RED | ColorWrites::ALPHA).bits(), 0b1001);
/// ```
///
/// ```compile_fail,E0423
/// use fandhe_silicon_core::graphics::ColorWrites;
/// let _ = ColorWrites(1);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ColorWrites(u32);

impl ColorWrites {
    /// R チャネル。
    pub const RED: Self = Self(1 << 0);
    /// G チャネル。
    pub const GREEN: Self = Self(1 << 1);
    /// B チャネル。
    pub const BLUE: Self = Self(1 << 2);
    /// アルファチャネル。
    pub const ALPHA: Self = Self(1 << 3);
    /// R・G・B の和。
    pub const COLOR: Self = Self(Self::RED.0 | Self::GREEN.0 | Self::BLUE.0);
    /// 4 チャネルの和。
    pub const ALL: Self = Self(Self::COLOR.0 | Self::ALPHA.0);

    /// ビットの値を返す。
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// `other` のビットをすべて含むか。
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl Default for ColorWrites {
    /// [`ColorWrites::ALL`] を返す。
    fn default() -> Self {
        Self::ALL
    }
}

impl BitOr for ColorWrites {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for ColorWrites {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// 色の出力 1 つ分の状態。外の crate は構造体式で組めず、[`ColorTargetState::new`] で作って欄を書き換える。
///
/// ```
/// use fandhe_silicon_core::graphics::{BlendState, ColorTargetState, ColorWrites};
/// use fandhe_silicon_core::texture_format::TextureFormat;
/// let mut t = ColorTargetState::new(TextureFormat::Rgba8Unorm);
/// assert_eq!(t.blend, None);
/// assert_eq!(t.write_mask, ColorWrites::ALL);
/// t.blend = Some(BlendState::ADDITIVE);
/// assert_eq!(t.blend, Some(BlendState::ADDITIVE));
/// ```
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::graphics::{ColorTargetState, ColorWrites};
/// use fandhe_silicon_core::texture_format::TextureFormat;
/// let _ = ColorTargetState {
///     format: TextureFormat::Rgba8Unorm,
///     blend: None,
///     write_mask: ColorWrites::ALL,
/// };
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct ColorTargetState {
    /// 出力の形式。
    pub format: TextureFormat,
    /// ブレンドの状態。`None` はブレンドしない。
    pub blend: Option<BlendState>,
    /// 書き込むチャネル。
    pub write_mask: ColorWrites,
}

impl ColorTargetState {
    /// `blend` が `None`、`write_mask` が [`ColorWrites::ALL`] の値を返す。
    #[must_use]
    pub fn new(format: TextureFormat) -> Self {
        Self {
            format,
            blend: None,
            write_mask: ColorWrites::ALL,
        }
    }
}

/// ブレンドの式 2 つ（`color`・`alpha`）を順に返す。
fn components(b: &BlendState) -> [BlendComponent; 2] {
    [b.color, b.alpha]
}

/// 式 1 つの係数 2 つ（`src_factor`・`dst_factor`）を順に返す。
fn factors(c: &BlendComponent) -> [BlendFactor; 2] {
    [c.src_factor, c.dst_factor]
}

/// 演算が `Min`・`Max` か。
const fn is_min_max(op: BlendOperation) -> bool {
    match op {
        BlendOperation::Min | BlendOperation::Max => true,
        BlendOperation::Add | BlendOperation::Subtract | BlendOperation::ReverseSubtract => false,
    }
}

/// 32 bit 浮動小数点の 3 形式か。
fn is_float32(format: TextureFormat) -> bool {
    format == TextureFormat::R32Float
        || format == TextureFormat::Rg32Float
        || format == TextureFormat::Rgba32Float
}

/// ブレンドの状態のどこかの係数が 2 つ目の出力を使うか。
fn blend_uses_second_source(b: &BlendState) -> bool {
    components(b)
        .iter()
        .any(|c| factors(c).iter().any(|f| f.uses_second_source()))
}

/// 色の出力の並びを、能力の問合せに照らす。
///
/// 行の順が先で、同じ行の中は出力の 0 番から。行 1〜4 を全部の出力について照らしてから行 5〜7 を照らし、
/// 最初に当たった 1 件を返す。`blend` が `None` の出力は行 1〜6 に当たらない。
/// 1 つの出力の中は `color`、`alpha` の順で、係数は `src_factor`、`dst_factor` の順。
///
/// | 行 | 場合 | 返す値 |
/// | --- | --- | --- |
/// | 1 | 0 番以外の出力の係数が 2 つ目の出力を使う | `InvalidArgument("second source blend factor is only allowed in color target 0")` |
/// | 2 | 2 つ目の出力を使う係数があり、並びの長さ（`None` の枠を含む）が 2 以上 | `InvalidArgument("second source blend factor requires exactly one color target")` |
/// | 3 | 演算が `Min`・`Max` の式で、係数のどちらかが `One` でない | `InvalidArgument("min and max blend operations require both factors to be one")` |
/// | 4 | `blend` が `Some` で、`R32Float`・`Rg32Float`・`Rgba32Float` 以外の形式の `Blendable` が `S2` に満たない | `InvalidArgument("color target format is not blendable")` |
/// | 5 | 2 つ目の出力を使う係数があり、`FEATURE_DUAL_SOURCE_BLENDING` が `required_level` の段階に満たない | `CapabilityInsufficient` |
/// | 6 | 上の 3 形式で `blend` が `Some` で、`FEATURE_FLOAT32_BLENDABLE` が満たない（`Blendable` は見ない） | `CapabilityInsufficient` |
/// | 7 | `Some` の出力が 2 つ以上あり、先頭の `Some` と `blend` か `write_mask` が違う出力があり、`DOWNLEVEL_INDEPENDENT_BLEND` が満たない（`format` は比べない） | `CapabilityInsufficient` |
///
/// 並びが空なら `Ok`。出力の数の上限・面を持たない形式・`blend` が `None` の出力の形式は照らさない。
/// 行 1〜3 で返すときと、`blend` が全部 `None` で行 7 の違いも無いときは、`caps` を呼ばない。
///
/// ```
/// use fandhe_silicon_core::capability::{
///     Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
/// };
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::graphics::{BlendState, ColorTargetState, check_color_targets};
/// use fandhe_silicon_core::texture_format::TextureFormat;
/// use fandhe_silicon_core::texture_format_features::{TextureFormatFeature, TextureFormatFeatures};
///
/// static LIMITS: LimitsTable = LimitsTable {
///     max_buffer_bytes: 0,
///     max_dispatch_dims: [0, 0, 0],
///     max_texture_size: 0,
/// };
/// struct Dev;
/// impl Capabilities for Dev {
///     fn query(&self, _: FeatureId) -> CapabilityLevel {
///         CapabilityLevel::S2
///     }
///     fn limits(&self) -> &LimitsTable {
///         &LIMITS
///     }
///     fn texture_format_features(&self, _: TextureFormat) -> TextureFormatFeatures {
///         let s2 = CapabilityQuery {
///             level: CapabilityLevel::S2,
///             unsupported_reason: None,
///             evidence: None,
///         };
///         let all: Vec<_> = TextureFormatFeature::ALL.iter().map(|&f| (f, s2)).collect();
///         TextureFormatFeatures::new(s2, &all).unwrap()
///     }
/// }
///
/// let mut t = ColorTargetState::new(TextureFormat::Rgba8Unorm);
/// t.blend = Some(BlendState::ALPHA_BLENDING);
/// assert_eq!(check_color_targets(&[Some(t.clone())], &Dev, |_| CapabilityLevel::S2), Ok(()));
///
/// let two = [Some(t.clone()), Some(t)];
/// assert_eq!(
///     check_color_targets(&two, &Dev, |_| CapabilityLevel::S2),
///     Ok(())
/// );
/// let mut s = ColorTargetState::new(TextureFormat::Rgba8Unorm);
/// let mut b = BlendState::REPLACE;
/// b.color.src_factor = fandhe_silicon_core::graphics::BlendFactor::Src1;
/// s.blend = Some(b);
/// assert_eq!(
///     check_color_targets(&[Some(s.clone()), Some(s)], &Dev, |_| CapabilityLevel::S2),
///     Err(ContractError::InvalidArgument(
///         "second source blend factor is only allowed in color target 0".to_string()
///     ))
/// );
/// ```
///
/// # Errors
///
/// 表の行の順に最初に当たった 1 件。
pub fn check_color_targets<C: Capabilities + ?Sized>(
    targets: &[Option<ColorTargetState>],
    caps: &C,
    required_level: fn(FeatureId) -> CapabilityLevel,
) -> Result<(), ContractError> {
    let invalid = |msg: &str| Err(ContractError::InvalidArgument(msg.to_string()));
    let blended = |t: &Option<ColorTargetState>| -> Option<(TextureFormat, BlendState)> {
        t.as_ref().and_then(|t| t.blend.map(|b| (t.format, b)))
    };

    // 行 1
    for (i, t) in targets.iter().enumerate() {
        if let Some((_, b)) = blended(t)
            && i >= 1
            && blend_uses_second_source(&b)
        {
            return invalid("second source blend factor is only allowed in color target 0");
        }
    }
    // 行 2
    let uses_second = targets
        .iter()
        .any(|t| blended(t).is_some_and(|(_, b)| blend_uses_second_source(&b)));
    if uses_second && targets.len() >= 2 {
        return invalid("second source blend factor requires exactly one color target");
    }
    // 行 3
    for t in targets {
        if let Some((_, b)) = blended(t) {
            for c in components(&b) {
                if is_min_max(c.operation) && factors(&c).iter().any(|f| *f != BlendFactor::One) {
                    return invalid("min and max blend operations require both factors to be one");
                }
            }
        }
    }
    // 行 4
    for t in targets {
        if let Some((format, _)) = blended(t)
            && !is_float32(format)
        {
            let level = caps
                .texture_format_features(format)
                .feature(TextureFormatFeature::Blendable)
                .level;
            if !satisfies(level, CapabilityLevel::S2) {
                return invalid("color target format is not blendable");
            }
        }
    }

    let need = |feature: FeatureId| {
        check_requirements(
            caps,
            &[Requirement {
                feature,
                required: required_level(feature),
            }],
        )
    };
    // 行 5
    if uses_second {
        need(FEATURE_DUAL_SOURCE_BLENDING)?;
    }
    // 行 6
    if targets
        .iter()
        .any(|t| blended(t).is_some_and(|(format, _)| is_float32(format)))
    {
        need(FEATURE_FLOAT32_BLENDABLE)?;
    }
    // 行 7
    let mut present = targets.iter().flatten();
    if let Some(first) = present.next()
        && present.any(|t| t.blend != first.blend || t.write_mask != first.write_mask)
    {
        need(DOWNLEVEL_INDEPENDENT_BLEND)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{CapabilityQuery, LimitsTable};
    use std::cell::Cell;

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: 0,
        max_dispatch_dims: [0, 0, 0],
        max_texture_size: 0,
    };

    /// 機能の段階と `Blendable` の段階を欄で与え、問合せの数を数える。
    struct Dev {
        feature_level: CapabilityLevel,
        blendable: CapabilityLevel,
        calls: Cell<u32>,
    }

    impl Dev {
        fn new(feature_level: CapabilityLevel, blendable: CapabilityLevel) -> Self {
            Self {
                feature_level,
                blendable,
                calls: Cell::new(0),
            }
        }
    }

    impl Capabilities for Dev {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            self.calls.set(self.calls.get() + 1);
            self.feature_level
        }
        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
        fn texture_format_features(
            &self,
            _: TextureFormat,
        ) -> crate::texture_format_features::TextureFormatFeatures {
            use crate::texture_format_features::TextureFormatFeatures;
            self.calls.set(self.calls.get() + 1);
            let q = |level| CapabilityQuery {
                level,
                unsupported_reason: None,
                evidence: None,
            };
            match self.blendable {
                CapabilityLevel::S1 | CapabilityLevel::S2 => TextureFormatFeatures::new(
                    q(self.blendable),
                    &[(TextureFormatFeature::Blendable, q(self.blendable))],
                )
                .unwrap(),
                _ => TextureFormatFeatures::new(q(CapabilityLevel::S0), &[]).unwrap(),
            }
        }
    }

    fn level(_: FeatureId) -> CapabilityLevel {
        CapabilityLevel::S3
    }

    fn target(format: TextureFormat, blend: Option<BlendState>) -> Option<ColorTargetState> {
        let mut t = ColorTargetState::new(format);
        t.blend = blend;
        Some(t)
    }

    fn with_factor(f: BlendFactor) -> BlendState {
        let mut b = BlendState::REPLACE;
        b.color.src_factor = f;
        b
    }

    fn comp(s: BlendFactor, d: BlendFactor, o: BlendOperation) -> BlendComponent {
        BlendComponent {
            src_factor: s,
            dst_factor: d,
            operation: o,
        }
    }

    // REND-139
    #[test]
    fn predefined_values_fields() {
        use BlendFactor::{One, OneMinusSrcAlpha, SrcAlpha, Zero};
        use BlendOperation::Add;
        assert_eq!(BlendComponent::REPLACE, comp(One, Zero, Add));
        assert_eq!(BlendComponent::OVER, comp(One, OneMinusSrcAlpha, Add));
        assert_eq!(BlendComponent::default(), BlendComponent::REPLACE);
        assert_eq!(BlendOperation::default(), Add);
        assert_eq!(BlendState::REPLACE.color, comp(One, Zero, Add));
        assert_eq!(BlendState::REPLACE.alpha, comp(One, Zero, Add));
        assert_eq!(
            BlendState::ALPHA_BLENDING.color,
            comp(SrcAlpha, OneMinusSrcAlpha, Add)
        );
        assert_eq!(
            BlendState::ALPHA_BLENDING.alpha,
            comp(One, OneMinusSrcAlpha, Add)
        );
        assert_eq!(
            BlendState::PREMULTIPLIED_ALPHA_BLENDING.color,
            comp(One, OneMinusSrcAlpha, Add)
        );
        assert_eq!(
            BlendState::PREMULTIPLIED_ALPHA_BLENDING.alpha,
            comp(One, OneMinusSrcAlpha, Add)
        );
        assert_eq!(BlendState::ADDITIVE.color, comp(One, One, Add));
        assert_eq!(BlendState::ADDITIVE.alpha, comp(One, One, Add));
        assert_eq!(ColorWrites::RED.bits(), 1);
        assert_eq!(ColorWrites::GREEN.bits(), 2);
        assert_eq!(ColorWrites::BLUE.bits(), 4);
        assert_eq!(ColorWrites::ALPHA.bits(), 8);
        assert_eq!(ColorWrites::COLOR.bits(), 7);
        assert_eq!(ColorWrites::ALL.bits(), 15);
        assert_eq!(ColorWrites::default(), ColorWrites::ALL);
        let mut w = ColorWrites::RED;
        w |= ColorWrites::BLUE;
        assert_eq!(w.bits(), 5);
        assert!(w.contains(ColorWrites::RED));
        assert!(!w.contains(ColorWrites::GREEN));
        let t = ColorTargetState::new(TextureFormat::Rgba8Unorm);
        assert_eq!(t.format, TextureFormat::Rgba8Unorm);
        assert_eq!(t.blend, None);
        assert_eq!(t.write_mask, ColorWrites::ALL);
    }

    // REND-137
    #[test]
    fn check_returns_each_row() {
        use BlendFactor::{One, Src1};
        use BlendOperation::{Max, Min};
        let rgba = TextureFormat::Rgba8Unorm;
        let good = Dev::new(CapabilityLevel::S3, CapabilityLevel::S2);
        let inv = |m: &str| Err(ContractError::InvalidArgument(m.to_string()));

        // 空の並び
        assert_eq!(check_color_targets(&[], &good, level), Ok(()));

        // 行 1（行 2・3 にも当たる並びで、行 1 が先）
        let t = [
            target(rgba, Some(BlendState::REPLACE)),
            target(rgba, Some(with_factor(Src1))),
        ];
        assert_eq!(
            check_color_targets(&t, &good, level),
            inv("second source blend factor is only allowed in color target 0")
        );
        assert_eq!(good.calls.get(), 0);

        // 行 2
        let t = [target(rgba, Some(with_factor(Src1))), None];
        assert_eq!(
            check_color_targets(&t, &good, level),
            inv("second source blend factor requires exactly one color target")
        );

        // 行 3
        for op in [Min, Max] {
            let mut b = BlendState::REPLACE;
            b.color.operation = op;
            b.color.dst_factor = One;
            assert_eq!(
                check_color_targets(&[target(rgba, Some(b))], &good, level),
                Ok(())
            );
            b.alpha = comp(One, BlendFactor::Zero, op);
            assert_eq!(
                check_color_targets(&[target(rgba, Some(b))], &good, level),
                inv("min and max blend operations require both factors to be one")
            );
        }

        // 行 4
        for blendable in [
            CapabilityLevel::S1,
            CapabilityLevel::S0,
            CapabilityLevel::Unsupported,
        ] {
            let dev = Dev::new(CapabilityLevel::S3, blendable);
            assert_eq!(
                check_color_targets(&[target(rgba, Some(BlendState::REPLACE))], &dev, level),
                inv("color target format is not blendable")
            );
            assert_eq!(
                check_color_targets(&[target(rgba, None)], &dev, level),
                Ok(())
            );
        }

        // 行 5・6・7 は feature・required・actual の全欄
        let weak = Dev::new(CapabilityLevel::S1, CapabilityLevel::S2);
        let insufficient = |feature: FeatureId| {
            Err(ContractError::CapabilityInsufficient {
                feature,
                required: CapabilityLevel::S3,
                actual: CapabilityLevel::S1,
            })
        };
        assert_eq!(
            check_color_targets(&[target(rgba, Some(with_factor(Src1)))], &weak, level),
            insufficient(FEATURE_DUAL_SOURCE_BLENDING)
        );
        // 3 形式は Blendable が足りなくても機能で決まる
        let no_blendable = Dev::new(CapabilityLevel::S1, CapabilityLevel::S0);
        assert_eq!(
            check_color_targets(
                &[target(TextureFormat::Rg32Float, Some(BlendState::REPLACE))],
                &no_blendable,
                level
            ),
            insufficient(FEATURE_FLOAT32_BLENDABLE)
        );
        let strong = Dev::new(CapabilityLevel::S3, CapabilityLevel::S0);
        assert_eq!(
            check_color_targets(
                &[target(TextureFormat::R32Float, Some(BlendState::REPLACE))],
                &strong,
                level
            ),
            Ok(())
        );
        let differ = [
            target(rgba, Some(BlendState::REPLACE)),
            None,
            target(rgba, Some(BlendState::ADDITIVE)),
        ];
        assert_eq!(
            check_color_targets(&differ, &weak, level),
            insufficient(DOWNLEVEL_INDEPENDENT_BLEND)
        );
        let mut masked = target(rgba, Some(BlendState::REPLACE));
        if let Some(m) = masked.as_mut() {
            m.write_mask = ColorWrites::RED;
        }
        let same_but_mask = [target(rgba, Some(BlendState::REPLACE)), masked];
        assert_eq!(
            check_color_targets(&same_but_mask, &weak, level),
            insufficient(DOWNLEVEL_INDEPENDENT_BLEND)
        );
        let same = [
            target(rgba, Some(BlendState::REPLACE)),
            None,
            target(TextureFormat::Bgra8Unorm, Some(BlendState::REPLACE)),
        ];
        assert_eq!(check_color_targets(&same, &weak, level), Ok(()));

        // blend が全部 None なら caps を呼ばない
        let none_dev = Dev::new(CapabilityLevel::S0, CapabilityLevel::S0);
        assert_eq!(
            check_color_targets(
                &[target(rgba, None), None, target(rgba, None)],
                &none_dev,
                level
            ),
            Ok(())
        );
        assert_eq!(none_dev.calls.get(), 0);
    }
}
