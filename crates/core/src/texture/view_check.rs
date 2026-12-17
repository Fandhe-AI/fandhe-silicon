//! view の記述子の解決と検査の純粋関数（TASK-1943）。
//!
//! `texture` モジュールの一部で、公開のパスは `fandhe_silicon_core::texture::…`。
//! 元のテクスチャの記述子・view の記述子・能力を受け、省略された欄を埋め、
//! 引数の誤りと能力の不足を `Result` で返す。背後実装の API は呼ばない。

use super::{
    TextureAspect, TextureDescriptor, TextureDimension, TextureUsage, TextureViewDescriptor,
    TextureViewDimension, validate_texture_view_format,
};
use crate::capability::{Capabilities, CapabilityLevel};
use crate::capability_requirement::{Requirement, check_requirements, satisfies};
use crate::downlevel_key::DOWNLEVEL_CUBE_ARRAY_TEXTURES;
use crate::error::ContractError;
use crate::feature_key::FEATURE_MULTISAMPLE_ARRAY;
use crate::texture_format::TextureFormat;
use crate::texture_format_features::{TextureFormatFeature, format_key};

/// 検査を通った view の値。欄は非公開で、読み出しの関数で読む。
///
/// [`resolve_texture_view`] だけが作る。外の crate は構造体式で組めない。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::texture::{
///     ResolvedTextureView, TextureAspect, TextureUsage, TextureViewDimension,
/// };
/// use fandhe_silicon_core::texture_format::TextureFormat;
///
/// let _ = ResolvedTextureView {
///     format: TextureFormat::Rgba8Unorm,
///     dimension: TextureViewDimension::D2,
///     usage: TextureUsage::TEXTURE_BINDING,
///     aspect: TextureAspect::All,
///     base_mip_level: 0,
///     mip_level_count: 1,
///     base_array_layer: 0,
///     array_layer_count: 1,
/// };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedTextureView {
    format: TextureFormat,
    dimension: TextureViewDimension,
    usage: TextureUsage,
    aspect: TextureAspect,
    base_mip_level: u32,
    mip_level_count: u32,
    base_array_layer: u32,
    array_layer_count: u32,
}

impl ResolvedTextureView {
    /// view の形式。
    #[must_use]
    pub const fn format(&self) -> TextureFormat {
        self.format
    }

    /// view の次元。
    #[must_use]
    pub const fn dimension(&self) -> TextureViewDimension {
        self.dimension
    }

    /// view の用途。
    #[must_use]
    pub const fn usage(&self) -> TextureUsage {
        self.usage
    }

    /// 指す面。
    #[must_use]
    pub const fn aspect(&self) -> TextureAspect {
        self.aspect
    }

    /// 始まりの mip の段。
    #[must_use]
    pub const fn base_mip_level(&self) -> u32 {
        self.base_mip_level
    }

    /// mip の段の数。
    #[must_use]
    pub const fn mip_level_count(&self) -> u32 {
        self.mip_level_count
    }

    /// 始まりの層の番号。
    #[must_use]
    pub const fn base_array_layer(&self) -> u32 {
        self.base_array_layer
    }

    /// 層の数。
    #[must_use]
    pub const fn array_layer_count(&self) -> u32 {
        self.array_layer_count
    }
}

/// 面に固有の形式。その面を持たない形式は `None`。
fn aspect_format(aspect: TextureAspect, format: TextureFormat) -> Option<TextureFormat> {
    use TextureFormat as F;
    match aspect {
        TextureAspect::All => match format {
            F::NV12 | F::P010 => None,
            other => Some(other),
        },
        TextureAspect::StencilOnly => match format {
            F::Stencil8 | F::Depth24PlusStencil8 | F::Depth32FloatStencil8 => Some(F::Stencil8),
            _ => None,
        },
        TextureAspect::DepthOnly => match format {
            F::Depth16Unorm | F::Depth24Plus | F::Depth32Float => Some(format),
            F::Depth24PlusStencil8 => Some(F::Depth24Plus),
            F::Depth32FloatStencil8 => Some(F::Depth32Float),
            _ => None,
        },
        TextureAspect::Plane0 => match format {
            F::NV12 => Some(F::R8Unorm),
            F::P010 => Some(F::R16Unorm),
            _ => None,
        },
        TextureAspect::Plane1 => match format {
            F::NV12 => Some(F::Rg8Unorm),
            F::P010 => Some(F::Rg16Unorm),
            _ => None,
        },
        TextureAspect::Plane2 => None,
    }
}

/// 元のテクスチャの層数。1 次元と 3 次元は 1（3 次元の奥行きは層数に数えない）。
fn source_layers(texture: &TextureDescriptor<'_>) -> u32 {
    match texture.dimension {
        TextureDimension::D1 | TextureDimension::D3 => 1,
        TextureDimension::D2 => texture.size.depth_or_array_layers,
    }
}

/// 次元の省略を埋めた値。
fn default_dimension(texture: &TextureDescriptor<'_>, layers: u32) -> TextureViewDimension {
    match texture.dimension {
        TextureDimension::D1 => TextureViewDimension::D1,
        TextureDimension::D2 if layers == 1 => TextureViewDimension::D2,
        TextureDimension::D2 => TextureViewDimension::D2Array,
        TextureDimension::D3 => TextureViewDimension::D3,
    }
}

/// 層の数の省略を埋めた値。
fn default_layer_count(dim: TextureViewDimension, layers: u32, base: u32) -> u32 {
    match dim {
        TextureViewDimension::D1 | TextureViewDimension::D2 | TextureViewDimension::D3 => 1,
        TextureViewDimension::Cube => 6,
        TextureViewDimension::D2Array | TextureViewDimension::CubeArray => {
            layers.saturating_sub(base)
        }
    }
}

/// 元の次元と view の次元の組が許されるか。
fn dimension_compatible(source: TextureDimension, view: TextureViewDimension) -> bool {
    match source {
        TextureDimension::D1 => view == TextureViewDimension::D1,
        TextureDimension::D2 => matches!(
            view,
            TextureViewDimension::D2
                | TextureViewDimension::D2Array
                | TextureViewDimension::Cube
                | TextureViewDimension::CubeArray
        ),
        TextureDimension::D3 => view == TextureViewDimension::D3,
    }
}

/// 引数の誤りを、規則の名前を前に付けた文字列で組む。
fn reject(rule: &str, detail: String) -> ContractError {
    ContractError::InvalidArgument(format!("texture view [{rule}]: {detail}"))
}

/// 元のテクスチャの記述子 `texture` と view の記述子 `desc` から、省略を埋めた値を作って検査する。
///
/// `texture` は背後実装が作成の時に記録した値を渡すこと（handle の値を正にしない）。
/// 省略の埋め方は、形式は面に固有の形式（無ければ元の形式）、次元は元が 2 次元で層が 2 以上なら
/// `D2Array`（層が 1 なら `D2`、1 次元・3 次元は同じ次元）、用途は元の用途（空の指定も同じ）、
/// mip の数と層の数は始まりから末尾まで。
///
/// ```
/// use fandhe_silicon_core::capability::{
///     Capabilities, CapabilityLevel, FeatureId, LimitsTable,
/// };
/// use fandhe_silicon_core::texture::{
///     resolve_texture_view, TextureDescriptor, TextureDimension, TextureExtent, TextureUsage,
///     TextureViewDescriptor, TextureViewDimension,
/// };
/// use fandhe_silicon_core::texture_format::TextureFormat;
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
/// }
///
/// let size = TextureExtent { width: 16, height: 16, depth_or_array_layers: 4 };
/// let mut texture = TextureDescriptor::new(
///     TextureDimension::D2,
///     size,
///     TextureFormat::Rgba8Unorm,
///     TextureUsage::TEXTURE_BINDING | TextureUsage::COPY_SRC,
/// );
/// texture.mip_level_count = 5;
///
/// let view = resolve_texture_view(&texture, &TextureViewDescriptor::new(), &Dev).unwrap();
/// assert_eq!(view.dimension(), TextureViewDimension::D2Array);
/// assert_eq!(view.format(), TextureFormat::Rgba8Unorm);
/// assert_eq!(view.mip_level_count(), 5);
/// assert_eq!(view.array_layer_count(), 4);
/// ```
///
/// 範囲を超える指定は縮めずに拒む。
///
/// ```
/// use fandhe_silicon_core::capability::{
///     Capabilities, CapabilityLevel, FeatureId, LimitsTable,
/// };
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::texture::{
///     resolve_texture_view, TextureDescriptor, TextureDimension, TextureExtent, TextureUsage,
///     TextureViewDescriptor,
/// };
/// use fandhe_silicon_core::texture_format::TextureFormat;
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
/// }
///
/// let size = TextureExtent { width: 16, height: 16, depth_or_array_layers: 1 };
/// let mut texture = TextureDescriptor::new(
///     TextureDimension::D2,
///     size,
///     TextureFormat::Rgba8Unorm,
///     TextureUsage::TEXTURE_BINDING,
/// );
/// texture.mip_level_count = 3;
///
/// let mut desc = TextureViewDescriptor::new();
/// desc.base_mip_level = 1;
/// desc.mip_level_count = Some(3);
/// assert!(matches!(
///     resolve_texture_view(&texture, &desc, &Dev),
///     Err(ContractError::InvalidArgument(_))
/// ));
/// ```
///
/// # Errors
///
/// 解決した値を次の順に照らし、最初に当たった 1 件を返す。1〜10 は引数の誤りで
/// `ContractError::InvalidArgument`（文字列は `texture view [規則の名前]:` で始まる。
/// 4 のうち aspect が `All` の場合は `validate_texture_view_format` の文字列のまま）。
/// 1〜10 を全部照らしてから 11〜13 へ進み、1〜10 で返すとき `caps` は呼ばない。
///
/// 1. `usage`: 用途が元の用途に含まれない値を含む。
/// 2. `transient`: 元の用途が `TRANSIENT_ATTACHMENT` を含み、用途が元の用途と同じでない。
/// 3. `aspect`: aspect に固有の形式が無い（多平面の形式の `All` を含む）。
/// 4. `format`: `All` は元の形式でも `view_formats` のどれでもない。それ以外の aspect は固有の形式と違う。
/// 5. `multisample`: 元のサンプル数が 1 より大きく、次元が `D2`・`D2Array` でない。
/// 6. `dimension`: 元の次元と合わない（`D1`←`D1`、`D2`・`D2Array`・`Cube`・`CubeArray`←`D2`、`D3`←`D3` だけ通す）。
/// 7. `array_layer_count`: 層の数が `D1`・`D2`・`D3` で 1 でない、`Cube` で 6 でない、`CubeArray` で 6 の倍数でない。
/// 8. `cube`: `Cube`・`CubeArray` で元の幅と高さが違う。
/// 9. `mip_range`: mip の数が 0、始まりとの和があふれる、和が元の段数を超える。
/// 10. `layer_range`: 層の数が 0、始まりとの和があふれる、和が元の層数を超える。
///
/// 11〜13 は能力の不足で `ContractError::CapabilityInsufficient`。
///
/// 11. 用途が `RENDER_ATTACHMENT`、次に `STORAGE_BINDING` を含み、view の形式のその用途の要素が
///     `S2` を満たさない。`feature` は view の形式の鍵、`actual` は要素の段階。
/// 12. 元のサンプル数が 1 より大きく、次元が `D2Array` で、`FEATURE_MULTISAMPLE_ARRAY` が `S2` を満たさない。
/// 13. 次元が `CubeArray` で、`DOWNLEVEL_CUBE_ARRAY_TEXTURES` が `S2` を満たさない。
///
/// 用途の要素を引く鍵が無い形式は `InvalidArgument`。
pub fn resolve_texture_view<C: Capabilities + ?Sized>(
    texture: &TextureDescriptor<'_>,
    desc: &TextureViewDescriptor,
    caps: &C,
) -> Result<ResolvedTextureView, ContractError> {
    let layers = source_layers(texture);
    let specific = aspect_format(desc.aspect, texture.format);

    let format = desc.format.or(specific).unwrap_or(texture.format);
    let dimension = desc
        .dimension
        .unwrap_or_else(|| default_dimension(texture, layers));
    let usage = match desc.usage {
        Some(u) if !u.is_empty() => u,
        _ => texture.usage,
    };
    let mip_level_count = desc
        .mip_level_count
        .unwrap_or_else(|| texture.mip_level_count.saturating_sub(desc.base_mip_level));
    let array_layer_count = desc
        .array_layer_count
        .unwrap_or_else(|| default_layer_count(dimension, layers, desc.base_array_layer));

    // 1
    if !texture.usage.contains(usage) {
        return Err(reject(
            "usage",
            format!(
                "view usage {usage:?} is not within texture usage {:?}",
                texture.usage
            ),
        ));
    }
    // 2
    if texture.usage.contains(TextureUsage::TRANSIENT_ATTACHMENT) && usage != texture.usage {
        return Err(reject(
            "transient",
            format!(
                "view usage {usage:?} must equal texture usage {:?} for a transient texture",
                texture.usage
            ),
        ));
    }
    // 3
    let Some(specific) = specific else {
        return Err(reject(
            "aspect",
            format!(
                "aspect {:?} has no format in texture format {:?}",
                desc.aspect, texture.format
            ),
        ));
    };
    // 4
    match desc.aspect {
        TextureAspect::All => {
            validate_texture_view_format(texture.format, texture.view_formats, format)?;
        }
        TextureAspect::StencilOnly
        | TextureAspect::DepthOnly
        | TextureAspect::Plane0
        | TextureAspect::Plane1
        | TextureAspect::Plane2 => {
            if format != specific {
                return Err(reject(
                    "format",
                    format!(
                        "view format {format:?} must be {specific:?} for aspect {:?} of texture format {:?}",
                        desc.aspect, texture.format
                    ),
                ));
            }
        }
    }
    // 5
    if texture.sample_count > 1
        && !matches!(
            dimension,
            TextureViewDimension::D2 | TextureViewDimension::D2Array
        )
    {
        return Err(reject(
            "multisample",
            format!(
                "view dimension {dimension:?} is not allowed for sample count {}",
                texture.sample_count
            ),
        ));
    }
    // 6
    if !dimension_compatible(texture.dimension, dimension) {
        return Err(reject(
            "dimension",
            format!(
                "view dimension {dimension:?} does not match texture dimension {:?}",
                texture.dimension
            ),
        ));
    }
    // 7
    let layer_count_ok = match dimension {
        TextureViewDimension::D1 | TextureViewDimension::D2 | TextureViewDimension::D3 => {
            array_layer_count == 1
        }
        TextureViewDimension::Cube => array_layer_count == 6,
        TextureViewDimension::CubeArray => array_layer_count.is_multiple_of(6),
        TextureViewDimension::D2Array => true,
    };
    if !layer_count_ok {
        return Err(reject(
            "array_layer_count",
            format!(
                "array_layer_count {array_layer_count} is not allowed for view dimension {dimension:?}"
            ),
        ));
    }
    // 8
    if matches!(
        dimension,
        TextureViewDimension::Cube | TextureViewDimension::CubeArray
    ) && texture.size.width != texture.size.height
    {
        return Err(reject(
            "cube",
            format!(
                "view dimension {dimension:?} needs a square texture, got {}x{}",
                texture.size.width, texture.size.height
            ),
        ));
    }
    // 9
    let mip_in_range = mip_level_count != 0
        && desc
            .base_mip_level
            .checked_add(mip_level_count)
            .is_some_and(|end| end <= texture.mip_level_count);
    if !mip_in_range {
        return Err(reject(
            "mip_range",
            format!(
                "base_mip_level {} with mip_level_count {mip_level_count} is outside the texture's {} mip levels",
                desc.base_mip_level, texture.mip_level_count
            ),
        ));
    }
    // 10
    let layers_in_range = array_layer_count != 0
        && desc
            .base_array_layer
            .checked_add(array_layer_count)
            .is_some_and(|end| end <= layers);
    if !layers_in_range {
        return Err(reject(
            "layer_range",
            format!(
                "base_array_layer {} with array_layer_count {array_layer_count} is outside the texture's {layers} layers",
                desc.base_array_layer
            ),
        ));
    }

    // 11
    for (usage_bit, feature) in [
        (
            TextureUsage::RENDER_ATTACHMENT,
            TextureFormatFeature::UsageRenderAttachment,
        ),
        (
            TextureUsage::STORAGE_BINDING,
            TextureFormatFeature::UsageStorageBinding,
        ),
    ] {
        if !usage.contains(usage_bit) {
            continue;
        }
        let Some(key) = format_key(format) else {
            return Err(reject(
                "format",
                format!("view format {format:?} has no capability key"),
            ));
        };
        let actual = caps.texture_format_features(format).feature(feature).level;
        if !satisfies(actual, CapabilityLevel::S2) {
            return Err(ContractError::CapabilityInsufficient {
                feature: key,
                required: CapabilityLevel::S2,
                actual,
            });
        }
    }
    // 12
    if texture.sample_count > 1 && dimension == TextureViewDimension::D2Array {
        check_requirements(
            caps,
            &[Requirement {
                feature: FEATURE_MULTISAMPLE_ARRAY,
                required: CapabilityLevel::S2,
            }],
        )?;
    }
    // 13
    if dimension == TextureViewDimension::CubeArray {
        check_requirements(
            caps,
            &[Requirement {
                feature: DOWNLEVEL_CUBE_ARRAY_TEXTURES,
                required: CapabilityLevel::S2,
            }],
        )?;
    }

    Ok(ResolvedTextureView {
        format,
        dimension,
        usage,
        aspect: desc.aspect,
        base_mip_level: desc.base_mip_level,
        mip_level_count,
        base_array_layer: desc.base_array_layer,
        array_layer_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{CapabilityQuery, FeatureId, LimitsTable};
    use crate::texture::TextureExtent;
    use crate::texture_format_features::TextureFormatFeatures;
    use std::cell::Cell;

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: 0,
        max_dispatch_dims: [0, 0, 0],
        max_texture_size: 0,
    };

    /// 呼ばれた回数を数え、機能の段階と用途の要素を差し替えられる `Capabilities`。
    struct Caps {
        calls: Cell<u32>,
        level: CapabilityLevel,
        features: Option<TextureFormatFeatures>,
    }

    impl Caps {
        fn new(level: CapabilityLevel) -> Self {
            Self {
                calls: Cell::new(0),
                level,
                features: None,
            }
        }

        fn calls(&self) -> u32 {
            self.calls.get()
        }
    }

    impl Capabilities for Caps {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            self.calls.set(self.calls.get() + 1);
            self.level
        }

        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }

        fn texture_format_features(&self, format: TextureFormat) -> TextureFormatFeatures {
            self.calls.set(self.calls.get() + 1);
            match self.features {
                Some(f) => f,
                None => {
                    let unit = self.query_ex(format_key(format).unwrap());
                    TextureFormatFeatures::new(unit, &[]).unwrap()
                }
            }
        }
    }

    fn q(level: CapabilityLevel) -> CapabilityQuery {
        CapabilityQuery {
            level,
            unsupported_reason: None,
            evidence: None,
        }
    }

    fn storage_s2() -> TextureFormatFeatures {
        TextureFormatFeatures::new(
            q(CapabilityLevel::S2),
            &[
                (
                    TextureFormatFeature::UsageStorageBinding,
                    q(CapabilityLevel::S2),
                ),
                (
                    TextureFormatFeature::UsageRenderAttachment,
                    q(CapabilityLevel::S2),
                ),
            ],
        )
        .unwrap()
    }

    fn tex(
        dim: TextureDimension,
        w: u32,
        h: u32,
        layers: u32,
        mips: u32,
        format: TextureFormat,
        usage: TextureUsage,
    ) -> TextureDescriptor<'static> {
        let mut t = TextureDescriptor::new(
            dim,
            TextureExtent {
                width: w,
                height: h,
                depth_or_array_layers: layers,
            },
            format,
            usage,
        );
        t.mip_level_count = mips;
        t
    }

    fn base_tex() -> TextureDescriptor<'static> {
        tex(
            TextureDimension::D2,
            16,
            16,
            4,
            5,
            TextureFormat::Rgba8Unorm,
            TextureUsage::TEXTURE_BINDING | TextureUsage::COPY_SRC,
        )
    }

    /// 引数の誤りで拒まれ、規則の名前が文字列に入り、`caps` が呼ばれないこと。
    fn assert_rejected(t: &TextureDescriptor<'_>, d: &TextureViewDescriptor, rule: &str) {
        let caps = Caps::new(CapabilityLevel::S2);
        match resolve_texture_view(t, d, &caps) {
            Err(ContractError::InvalidArgument(s)) => {
                let prefix = format!("texture view [{rule}]:");
                assert!(s.starts_with(&prefix), "expected {prefix}, got {s}");
            }
            other => panic!("expected InvalidArgument [{rule}], got {other:?}"),
        }
        assert_eq!(caps.calls(), 0);
    }

    #[test]
    fn rejects_usage_outside_texture_usage() {
        let mut d = TextureViewDescriptor::new();
        d.usage = Some(TextureUsage::COPY_DST);
        assert_rejected(&base_tex(), &d, "usage");
    }

    #[test]
    fn rejects_partial_usage_of_transient_texture() {
        let t = tex(
            TextureDimension::D2,
            16,
            16,
            1,
            1,
            TextureFormat::Rgba8Unorm,
            TextureUsage::TRANSIENT_ATTACHMENT | TextureUsage::RENDER_ATTACHMENT,
        );
        let mut d = TextureViewDescriptor::new();
        d.usage = Some(TextureUsage::RENDER_ATTACHMENT);
        assert_rejected(&t, &d, "transient");
    }

    #[test]
    fn rejects_aspect_without_format() {
        let mut d = TextureViewDescriptor::new();
        d.aspect = TextureAspect::StencilOnly;
        assert_rejected(&base_tex(), &d, "aspect");
    }

    #[test]
    fn rejects_all_aspect_format_with_existing_message() {
        let t = base_tex();
        let mut d = TextureViewDescriptor::new();
        d.format = Some(TextureFormat::Bgra8Unorm);
        let expected =
            validate_texture_view_format(t.format, t.view_formats, TextureFormat::Bgra8Unorm)
                .unwrap_err();
        let caps = Caps::new(CapabilityLevel::S2);
        assert_eq!(resolve_texture_view(&t, &d, &caps), Err(expected));
        assert_eq!(caps.calls(), 0);
    }

    #[test]
    fn rejects_specific_aspect_format_mismatch() {
        let t = tex(
            TextureDimension::D2,
            16,
            16,
            1,
            1,
            TextureFormat::Depth32FloatStencil8,
            TextureUsage::TEXTURE_BINDING,
        );
        let mut d = TextureViewDescriptor::new();
        d.aspect = TextureAspect::StencilOnly;
        d.format = Some(TextureFormat::Depth32FloatStencil8);
        assert_rejected(&t, &d, "format");
    }

    #[test]
    fn rejects_multisample_cube() {
        let mut t = tex(
            TextureDimension::D2,
            16,
            16,
            6,
            1,
            TextureFormat::Rgba8Unorm,
            TextureUsage::TEXTURE_BINDING,
        );
        t.sample_count = 4;
        let mut d = TextureViewDescriptor::new();
        d.dimension = Some(TextureViewDimension::Cube);
        assert_rejected(&t, &d, "multisample");
    }

    #[test]
    fn rejects_dimension_mismatch() {
        let t = tex(
            TextureDimension::D2,
            16,
            16,
            1,
            1,
            TextureFormat::Rgba8Unorm,
            TextureUsage::TEXTURE_BINDING,
        );
        let mut d = TextureViewDescriptor::new();
        d.dimension = Some(TextureViewDimension::D1);
        assert_rejected(&t, &d, "dimension");
    }

    #[test]
    fn rejects_array_layer_count_for_view_dimension() {
        let t = tex(
            TextureDimension::D2,
            16,
            16,
            6,
            1,
            TextureFormat::Rgba8Unorm,
            TextureUsage::TEXTURE_BINDING,
        );
        let mut d = TextureViewDescriptor::new();
        d.dimension = Some(TextureViewDimension::D2);
        d.array_layer_count = Some(2);
        assert_rejected(&t, &d, "array_layer_count");
    }

    #[test]
    fn rejects_non_square_cube() {
        let t = tex(
            TextureDimension::D2,
            16,
            8,
            6,
            1,
            TextureFormat::Rgba8Unorm,
            TextureUsage::TEXTURE_BINDING,
        );
        let mut d = TextureViewDescriptor::new();
        d.dimension = Some(TextureViewDimension::Cube);
        assert_rejected(&t, &d, "cube");
    }

    #[test]
    fn rejects_mip_range() {
        let t = tex(
            TextureDimension::D2,
            16,
            16,
            1,
            5,
            TextureFormat::Rgba8Unorm,
            TextureUsage::TEXTURE_BINDING,
        );
        for (base, count) in [(0, 6), (u32::MAX, 1), (1, u32::MAX), (0, 0)] {
            let mut d = TextureViewDescriptor::new();
            d.base_mip_level = base;
            d.mip_level_count = Some(count);
            assert_rejected(&t, &d, "mip_range");
        }
        let mut d = TextureViewDescriptor::new();
        d.base_mip_level = 5;
        assert_rejected(&t, &d, "mip_range");
    }

    #[test]
    fn rejects_layer_range() {
        let t = tex(
            TextureDimension::D2,
            16,
            16,
            4,
            1,
            TextureFormat::Rgba8Unorm,
            TextureUsage::TEXTURE_BINDING,
        );
        for (base, count) in [(1, 4), (u32::MAX, 1), (1, u32::MAX), (0, 0)] {
            let mut d = TextureViewDescriptor::new();
            d.dimension = Some(TextureViewDimension::D2Array);
            d.base_array_layer = base;
            d.array_layer_count = Some(count);
            assert_rejected(&t, &d, "layer_range");
        }
    }

    #[test]
    fn resolves_defaults() {
        let caps = Caps::new(CapabilityLevel::S2);
        let v = resolve_texture_view(&base_tex(), &TextureViewDescriptor::new(), &caps).unwrap();
        assert_eq!(v.format(), TextureFormat::Rgba8Unorm);
        assert_eq!(v.dimension(), TextureViewDimension::D2Array);
        assert_eq!(
            v.usage(),
            TextureUsage::TEXTURE_BINDING | TextureUsage::COPY_SRC
        );
        assert_eq!(v.aspect(), TextureAspect::All);
        assert_eq!(v.base_mip_level(), 0);
        assert_eq!(v.mip_level_count(), 5);
        assert_eq!(v.base_array_layer(), 0);
        assert_eq!(v.array_layer_count(), 4);
    }

    #[test]
    fn three_dimensional_depth_is_not_a_layer_count() {
        let t = tex(
            TextureDimension::D3,
            16,
            16,
            16,
            1,
            TextureFormat::Rgba8Unorm,
            TextureUsage::TEXTURE_BINDING,
        );
        let caps = Caps::new(CapabilityLevel::S2);
        let v = resolve_texture_view(&t, &TextureViewDescriptor::new(), &caps).unwrap();
        assert_eq!(v.dimension(), TextureViewDimension::D3);
        assert_eq!(v.array_layer_count(), 1);
    }

    #[test]
    fn aspect_format_table_over_all_formats() {
        use TextureAspect as A;
        use TextureFormat as F;
        // 面を持つ組。ここに無い組は `None`。
        let some: &[(A, F, F)] = &[
            (A::StencilOnly, F::Stencil8, F::Stencil8),
            (A::StencilOnly, F::Depth24PlusStencil8, F::Stencil8),
            (A::StencilOnly, F::Depth32FloatStencil8, F::Stencil8),
            (A::DepthOnly, F::Depth16Unorm, F::Depth16Unorm),
            (A::DepthOnly, F::Depth24Plus, F::Depth24Plus),
            (A::DepthOnly, F::Depth32Float, F::Depth32Float),
            (A::DepthOnly, F::Depth24PlusStencil8, F::Depth24Plus),
            (A::DepthOnly, F::Depth32FloatStencil8, F::Depth32Float),
            (A::Plane0, F::NV12, F::R8Unorm),
            (A::Plane0, F::P010, F::R16Unorm),
            (A::Plane1, F::NV12, F::Rg8Unorm),
            (A::Plane1, F::P010, F::Rg16Unorm),
        ];
        let aspects = [
            A::All,
            A::StencilOnly,
            A::DepthOnly,
            A::Plane0,
            A::Plane1,
            A::Plane2,
        ];
        let mut all_some = 0;
        for &f in TextureFormat::all() {
            for a in aspects {
                let expected = if a == A::All {
                    if matches!(f, F::NV12 | F::P010) {
                        None
                    } else {
                        Some(f)
                    }
                } else {
                    some.iter().find(|r| r.0 == a && r.1 == f).map(|r| r.2)
                };
                if a == A::All && expected.is_some() {
                    all_some += 1;
                }
                assert_eq!(aspect_format(a, f), expected, "{a:?} {f:?}");
            }
        }
        assert_eq!(all_some, TextureFormat::all().len() - 2);
    }

    #[test]
    fn capability_rows_reject_and_pass() {
        // 形式の用途
        let t = tex(
            TextureDimension::D2,
            16,
            16,
            1,
            1,
            TextureFormat::Rgba8Unorm,
            TextureUsage::STORAGE_BINDING,
        );
        let d = TextureViewDescriptor::new();
        let caps = Caps::new(CapabilityLevel::S2);
        let key = format_key(TextureFormat::Rgba8Unorm).unwrap();
        assert_eq!(
            resolve_texture_view(&t, &d, &caps),
            Err(ContractError::CapabilityInsufficient {
                feature: key,
                required: CapabilityLevel::S2,
                actual: CapabilityLevel::Unsupported,
            })
        );
        let mut caps = Caps::new(CapabilityLevel::S2);
        caps.features = Some(storage_s2());
        assert!(resolve_texture_view(&t, &d, &caps).is_ok());

        // マルチサンプルの配列
        let mut t = tex(
            TextureDimension::D2,
            16,
            16,
            2,
            1,
            TextureFormat::Rgba8Unorm,
            TextureUsage::TEXTURE_BINDING,
        );
        t.sample_count = 4;
        let low = Caps::new(CapabilityLevel::S1);
        assert_eq!(
            resolve_texture_view(&t, &d, &low),
            Err(ContractError::CapabilityInsufficient {
                feature: FEATURE_MULTISAMPLE_ARRAY,
                required: CapabilityLevel::S2,
                actual: CapabilityLevel::S1,
            })
        );
        assert!(resolve_texture_view(&t, &d, &Caps::new(CapabilityLevel::S2)).is_ok());

        // 立方体の配列
        let t = tex(
            TextureDimension::D2,
            16,
            16,
            12,
            1,
            TextureFormat::Rgba8Unorm,
            TextureUsage::TEXTURE_BINDING,
        );
        let mut d = TextureViewDescriptor::new();
        d.dimension = Some(TextureViewDimension::CubeArray);
        assert_eq!(
            resolve_texture_view(&t, &d, &Caps::new(CapabilityLevel::Unsupported)),
            Err(ContractError::CapabilityInsufficient {
                feature: DOWNLEVEL_CUBE_ARRAY_TEXTURES,
                required: CapabilityLevel::S2,
                actual: CapabilityLevel::Unsupported,
            })
        );
        assert!(resolve_texture_view(&t, &d, &Caps::new(CapabilityLevel::S2)).is_ok());
    }
}
