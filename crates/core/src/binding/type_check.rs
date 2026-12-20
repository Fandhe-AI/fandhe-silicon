//! 束縛の種類ごとの検査の関数。
//!
//! どれも状態を持たない純粋関数で、入力を変えない。照らす順に最初に当たった 1 件を返し、panic しない。
//! 対応づけ: TASK-1999（ポインタのみ）。

use super::{BindingType, SamplerBindingType, TextureSampleType};
use crate::capability::{Capabilities, CapabilityLevel, FeatureId};
use crate::capability_requirement::{Requirement, check_requirements, satisfies};
use crate::error::ContractError;
use crate::feature_key::{
    FEATURE_EXPERIMENTAL_RAY_HIT_VERTEX_RETURN, FEATURE_EXPERIMENTAL_RAY_QUERY,
    FEATURE_EXTERNAL_TEXTURE,
};
use crate::sampler::{FilterMode, MipmapFilterMode, ResolvedSampler};
use crate::texture::{ResolvedTextureView, TextureAspect, TextureUsage, TextureViewDimension};
use crate::texture_format::TextureFormat;
use crate::texture_format_features::{TextureFormatFeature, TextureFormatFeatures};

/// 引数の誤りの `ContractError::InvalidArgument` を固定の文字列で作る。
fn invalid(msg: &str) -> ContractError {
    ContractError::InvalidArgument(msg.to_string())
}

/// 形式が標本化で持つ種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FormatKind {
    Float,
    Depth,
    Sint,
    Uint,
    /// 種別が 1 つに決まらない形式。どの宣言にも合わない。
    None,
}

/// 形式の種別を返す。新しい形式が増えるとコンパイルエラーになる。
fn format_kind(format: TextureFormat) -> FormatKind {
    use TextureFormat as F;
    match format {
        F::R8Uint
        | F::R16Uint
        | F::Rg8Uint
        | F::R32Uint
        | F::Rg16Uint
        | F::Rgba8Uint
        | F::Rgb10a2Uint
        | F::R64Uint
        | F::Rg32Uint
        | F::Rgba16Uint
        | F::Rgba32Uint
        | F::Stencil8 => FormatKind::Uint,
        F::R8Sint
        | F::R16Sint
        | F::Rg8Sint
        | F::R32Sint
        | F::Rg16Sint
        | F::Rgba8Sint
        | F::Rg32Sint
        | F::Rgba16Sint
        | F::Rgba32Sint => FormatKind::Sint,
        F::Depth16Unorm | F::Depth24Plus | F::Depth32Float => FormatKind::Depth,
        F::Depth24PlusStencil8 | F::Depth32FloatStencil8 | F::NV12 | F::P010 => FormatKind::None,
        F::R8Unorm
        | F::R8Snorm
        | F::R16Unorm
        | F::R16Snorm
        | F::R16Float
        | F::Rg8Unorm
        | F::Rg8Snorm
        | F::R32Float
        | F::Rg16Unorm
        | F::Rg16Snorm
        | F::Rg16Float
        | F::Rgba8Unorm
        | F::Rgba8UnormSrgb
        | F::Rgba8Snorm
        | F::Bgra8Unorm
        | F::Bgra8UnormSrgb
        | F::Rgb9e5Ufloat
        | F::Rgb10a2Unorm
        | F::Rg11b10Ufloat
        | F::Rg32Float
        | F::Rgba16Unorm
        | F::Rgba16Snorm
        | F::Rgba16Float
        | F::Rgba32Float
        | F::Bc1RgbaUnorm
        | F::Bc1RgbaUnormSrgb
        | F::Bc2RgbaUnorm
        | F::Bc2RgbaUnormSrgb
        | F::Bc3RgbaUnorm
        | F::Bc3RgbaUnormSrgb
        | F::Bc4RUnorm
        | F::Bc4RSnorm
        | F::Bc5RgUnorm
        | F::Bc5RgSnorm
        | F::Bc6hRgbUfloat
        | F::Bc6hRgbFloat
        | F::Bc7RgbaUnorm
        | F::Bc7RgbaUnormSrgb
        | F::Etc2Rgb8Unorm
        | F::Etc2Rgb8UnormSrgb
        | F::Etc2Rgb8A1Unorm
        | F::Etc2Rgb8A1UnormSrgb
        | F::Etc2Rgba8Unorm
        | F::Etc2Rgba8UnormSrgb
        | F::EacR11Unorm
        | F::EacR11Snorm
        | F::EacRg11Unorm
        | F::EacRg11Snorm
        | F::Astc { .. } => FormatKind::Float,
    }
}

/// 種別の形式を、宣言の標本の型が受けるかを返す。`filterable` は形式がフィルタ可かどうか。
fn kind_accepts(kind: FormatKind, sample_type: TextureSampleType, filterable: bool) -> bool {
    match sample_type {
        TextureSampleType::Float { filterable: true } => kind == FormatKind::Float && filterable,
        TextureSampleType::Float { filterable: false } => {
            matches!(kind, FormatKind::Float | FormatKind::Depth)
        }
        TextureSampleType::Depth => kind == FormatKind::Depth,
        TextureSampleType::Sint => kind == FormatKind::Sint,
        TextureSampleType::Uint => kind == FormatKind::Uint,
    }
}

/// 束縛の種類の宣言どうしの整合を照らす。
///
/// 能力は問い合わせない。storage テクスチャのアクセスと形式の能力、加速構造・外部テクスチャの
/// 機能は照らさない（後者は [`check_acceleration_structure_capability`]・
/// [`check_external_texture_capability`] が照らす）。
///
/// ```
/// use fandhe_silicon_core::binding::{BindingType, TextureSampleType, check_binding_type};
/// use fandhe_silicon_core::texture::TextureViewDimension;
/// let ok = BindingType::texture(TextureSampleType::Depth, TextureViewDimension::D2, true);
/// assert!(check_binding_type(&ok).is_ok());
/// let bad = BindingType::texture(TextureSampleType::Depth, TextureViewDimension::D2Array, true);
/// assert!(check_binding_type(&bad).is_err());
/// ```
///
/// # Errors
///
/// 次の順に照らし、最初に当たった 1 件を `ContractError::InvalidArgument` で返す。
///
/// 1. `Texture` で `multisampled` かつ次元が `D2` でない。
/// 2. `Texture` で `multisampled` かつ標本の型が `Float { filterable: true }`。
/// 3. `StorageTexture` で次元が `Cube`・`CubeArray`。
pub fn check_binding_type(ty: &BindingType) -> Result<(), ContractError> {
    match ty {
        BindingType::Texture {
            sample_type,
            view_dimension,
            multisampled: true,
        } => {
            if *view_dimension != TextureViewDimension::D2 {
                return Err(invalid(
                    "multisampled texture binding must be two-dimensional",
                ));
            }
            if *sample_type == (TextureSampleType::Float { filterable: true }) {
                return Err(invalid("multisampled texture binding cannot be filterable"));
            }
            Ok(())
        }
        BindingType::StorageTexture {
            view_dimension: TextureViewDimension::Cube | TextureViewDimension::CubeArray,
            ..
        } => Err(invalid("storage texture binding cannot be a cube view")),
        _ => Ok(()),
    }
}

/// 加速構造の束縛が要る機能を device が満たすかを照らす。
///
/// 要求は ray query の機能で、`vertex_return` が真のときは続けて頂点の返却の機能。
/// 偽のとき 2 つめの鍵は問い合わせない。要る段階は `required_level` が返す値。
///
/// ```
/// use fandhe_silicon_core::binding::check_acceleration_structure_capability;
/// use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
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
/// assert!(check_acceleration_structure_capability(true, &Dev, |_| CapabilityLevel::S2).is_ok());
/// assert!(check_acceleration_structure_capability(false, &Dev, |_| CapabilityLevel::S3).is_err());
/// ```
///
/// # Errors
///
/// 要求を鍵の順（ray query、次に頂点の返却）に照らし、最初の不足の
/// `ContractError::CapabilityInsufficient` を返す。
pub fn check_acceleration_structure_capability<C: Capabilities + ?Sized>(
    vertex_return: bool,
    caps: &C,
    required_level: fn(FeatureId) -> CapabilityLevel,
) -> Result<(), ContractError> {
    let mut reqs = vec![Requirement {
        feature: FEATURE_EXPERIMENTAL_RAY_QUERY,
        required: required_level(FEATURE_EXPERIMENTAL_RAY_QUERY),
    }];
    if vertex_return {
        reqs.push(Requirement {
            feature: FEATURE_EXPERIMENTAL_RAY_HIT_VERTEX_RETURN,
            required: required_level(FEATURE_EXPERIMENTAL_RAY_HIT_VERTEX_RETURN),
        });
    }
    check_requirements(caps, &reqs)
}

/// 外部テクスチャの束縛が要る機能を device が満たすかを照らす。
///
/// 要る段階は `required_level` が返す値。
///
/// ```
/// use fandhe_silicon_core::binding::check_external_texture_capability;
/// use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
/// static LIMITS: LimitsTable = LimitsTable {
///     max_buffer_bytes: 0,
///     max_dispatch_dims: [0, 0, 0],
///     max_texture_size: 0,
/// };
/// struct Dev;
/// impl Capabilities for Dev {
///     fn query(&self, _: FeatureId) -> CapabilityLevel {
///         CapabilityLevel::S1
///     }
///     fn limits(&self) -> &LimitsTable {
///         &LIMITS
///     }
/// }
/// assert!(check_external_texture_capability(&Dev, |_| CapabilityLevel::S1).is_ok());
/// assert!(check_external_texture_capability(&Dev, |_| CapabilityLevel::S2).is_err());
/// ```
///
/// # Errors
///
/// 機能の段階が足りないとき `ContractError::CapabilityInsufficient`。
pub fn check_external_texture_capability<C: Capabilities + ?Sized>(
    caps: &C,
    required_level: fn(FeatureId) -> CapabilityLevel,
) -> Result<(), ContractError> {
    check_requirements(
        caps,
        &[Requirement {
            feature: FEATURE_EXTERNAL_TEXTURE,
            required: required_level(FEATURE_EXTERNAL_TEXTURE),
        }],
    )
}

/// サンプラーの束縛の種類と、検査を通ったサンプラーの値の整合を照らす。
///
/// ```
/// use fandhe_silicon_core::binding::{SamplerBindingType, check_sampler_binding};
/// use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
/// use fandhe_silicon_core::sampler::{FilterMode, SamplerDescriptor, check_sampler_descriptor};
/// # static LIMITS: LimitsTable = LimitsTable {
/// #     max_buffer_bytes: 0,
/// #     max_dispatch_dims: [0, 0, 0],
/// #     max_texture_size: 0,
/// # };
/// # struct Dev;
/// # impl Capabilities for Dev {
/// #     fn query(&self, _: FeatureId) -> CapabilityLevel {
/// #         CapabilityLevel::S2
/// #     }
/// #     fn limits(&self) -> &LimitsTable {
/// #         &LIMITS
/// #     }
/// # }
/// let mut desc = SamplerDescriptor::default();
/// desc.mag_filter = FilterMode::Linear;
/// let sampler = check_sampler_descriptor(&desc, &Dev, |_| CapabilityLevel::S1).unwrap();
/// assert!(check_sampler_binding(SamplerBindingType::Filtering, &sampler).is_ok());
/// assert!(check_sampler_binding(SamplerBindingType::NonFiltering, &sampler).is_err());
/// ```
///
/// # Errors
///
/// 次の順に照らし、最初に当たった 1 件を `ContractError::InvalidArgument` で返す。
///
/// 1. `NonFiltering` で、拡大・縮小・mip のフィルタのどれかが `Linear`。
/// 2. `Comparison` で比較関数が無い。
/// 3. `Filtering`・`NonFiltering` で比較関数がある。
pub fn check_sampler_binding(
    ty: SamplerBindingType,
    sampler: &ResolvedSampler,
) -> Result<(), ContractError> {
    match ty {
        SamplerBindingType::NonFiltering => {
            if sampler.mag_filter() == FilterMode::Linear
                || sampler.min_filter() == FilterMode::Linear
                || sampler.mipmap_filter() == MipmapFilterMode::Linear
            {
                return Err(invalid(
                    "non-filtering sampler binding requires nearest filters",
                ));
            }
            if sampler.compare().is_some() {
                return Err(invalid(
                    "sampler binding does not accept a comparison sampler",
                ));
            }
            Ok(())
        }
        SamplerBindingType::Comparison => {
            if sampler.compare().is_none() {
                return Err(invalid(
                    "comparison sampler binding requires a comparison sampler",
                ));
            }
            Ok(())
        }
        SamplerBindingType::Filtering => {
            if sampler.compare().is_some() {
                return Err(invalid(
                    "sampler binding does not accept a comparison sampler",
                ));
            }
            Ok(())
        }
    }
}

/// 標本化するテクスチャの束縛と、検査を通った view の整合を照らす。
///
/// `features` は view の形式の値、`sample_count` は元のテクスチャのサンプル数を呼び手が渡す。
/// `Float { filterable: true }` は、形式が浮動小数で `Filterable` の要素が `S2` 以上のときだけ受ける。
/// 深度とステンシルの両方を持つ形式と多平面の形式は、どの標本の型にも合わない。
///
/// ```
/// use fandhe_silicon_core::binding::{TextureSampleType, check_texture_binding};
/// use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable};
/// use fandhe_silicon_core::texture::{
///     TextureDescriptor, TextureDimension, TextureExtent, TextureUsage, TextureViewDescriptor,
///     TextureViewDimension, resolve_texture_view,
/// };
/// use fandhe_silicon_core::texture_format::TextureFormat;
/// use fandhe_silicon_core::texture_format_features::TextureFormatFeatures;
/// # static LIMITS: LimitsTable = LimitsTable {
/// #     max_buffer_bytes: 0,
/// #     max_dispatch_dims: [0, 0, 0],
/// #     max_texture_size: 0,
/// # };
/// # struct Dev;
/// # impl Capabilities for Dev {
/// #     fn query(&self, _: FeatureId) -> CapabilityLevel {
/// #         CapabilityLevel::S2
/// #     }
/// #     fn limits(&self) -> &LimitsTable {
/// #         &LIMITS
/// #     }
/// # }
/// let size = TextureExtent { width: 8, height: 8, depth_or_array_layers: 1 };
/// let texture = TextureDescriptor::new(
///     TextureDimension::D2,
///     size,
///     TextureFormat::Rgba8Uint,
///     TextureUsage::TEXTURE_BINDING,
/// );
/// let view = resolve_texture_view(&texture, &TextureViewDescriptor::new(), &Dev).unwrap();
/// let s2 = CapabilityQuery { level: CapabilityLevel::S2, unsupported_reason: None, evidence: None };
/// let features = TextureFormatFeatures::new(s2, &[]).unwrap();
/// let dim = TextureViewDimension::D2;
/// assert!(check_texture_binding(TextureSampleType::Uint, dim, false, &view, 1, &features).is_ok());
/// assert!(check_texture_binding(TextureSampleType::Sint, dim, false, &view, 1, &features).is_err());
/// ```
///
/// # Errors
///
/// 次の順に照らし、最初に当たった 1 件を `ContractError::InvalidArgument` で返す。
///
/// 1. view の aspect が `All` で、形式が深度とステンシルの両方を持つ。
/// 2. `sample_count` が 0、または 2 以上かどうかが `multisampled` と違う。
/// 3. view の形式の種別が標本の型に合わない。
/// 4. view の次元が `view_dimension` と違う。
/// 5. view の用途に `TEXTURE_BINDING` が無い。
pub fn check_texture_binding(
    sample_type: TextureSampleType,
    view_dimension: TextureViewDimension,
    multisampled: bool,
    view: &ResolvedTextureView,
    sample_count: u32,
    features: &TextureFormatFeatures,
) -> Result<(), ContractError> {
    let format = view.format();
    if view.aspect() == TextureAspect::All && format.is_combined_depth_stencil_format() {
        return Err(invalid("texture view must select a single aspect"));
    }
    if sample_count == 0 || (sample_count > 1) != multisampled {
        return Err(invalid(
            "texture view sample count does not match the binding",
        ));
    }
    let filterable = satisfies(
        features.feature(TextureFormatFeature::Filterable).level,
        CapabilityLevel::S2,
    );
    if !kind_accepts(format_kind(format), sample_type, filterable) {
        return Err(invalid(
            "texture view format does not match the sample type",
        ));
    }
    if view.dimension() != view_dimension {
        return Err(invalid("texture view dimension does not match the binding"));
    }
    if !view.usage().contains(TextureUsage::TEXTURE_BINDING) {
        return Err(invalid("texture view requires texture binding usage"));
    }
    Ok(())
}

/// storage テクスチャの束縛と、検査を通った view の整合を照らす。
///
/// 形式は完全一致で比べる（sRGB の対は別の形式）。
///
/// ```
/// use fandhe_silicon_core::binding::check_storage_texture_binding;
/// use fandhe_silicon_core::capability::{
///     Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
/// };
/// use fandhe_silicon_core::texture::{
///     TextureDescriptor, TextureDimension, TextureExtent, TextureUsage, TextureViewDescriptor,
///     TextureViewDimension, resolve_texture_view,
/// };
/// use fandhe_silicon_core::texture_format::TextureFormat;
/// use fandhe_silicon_core::texture_format_features::{TextureFormatFeature, TextureFormatFeatures};
/// # static LIMITS: LimitsTable = LimitsTable {
/// #     max_buffer_bytes: 0,
/// #     max_dispatch_dims: [0, 0, 0],
/// #     max_texture_size: 0,
/// # };
/// # struct Dev;
/// # impl Capabilities for Dev {
/// #     fn query(&self, _: FeatureId) -> CapabilityLevel {
/// #         CapabilityLevel::S2
/// #     }
/// #     fn limits(&self) -> &LimitsTable {
/// #         &LIMITS
/// #     }
/// #     fn texture_format_features(&self, _: TextureFormat) -> TextureFormatFeatures {
/// #         let s2 = CapabilityQuery { level: CapabilityLevel::S2, unsupported_reason: None, evidence: None };
/// #         let all: Vec<_> = TextureFormatFeature::ALL.iter().map(|&f| (f, s2)).collect();
/// #         TextureFormatFeatures::new(s2, &all).unwrap()
/// #     }
/// # }
/// let size = TextureExtent { width: 8, height: 8, depth_or_array_layers: 1 };
/// let texture = TextureDescriptor::new(
///     TextureDimension::D2,
///     size,
///     TextureFormat::Rgba8Unorm,
///     TextureUsage::STORAGE_BINDING,
/// );
/// let view = resolve_texture_view(&texture, &TextureViewDescriptor::new(), &Dev).unwrap();
/// let dim = TextureViewDimension::D2;
/// assert!(check_storage_texture_binding(TextureFormat::Rgba8Unorm, dim, &view).is_ok());
/// assert!(check_storage_texture_binding(TextureFormat::Rgba8UnormSrgb, dim, &view).is_err());
/// ```
///
/// # Errors
///
/// 次の順に照らし、最初に当たった 1 件を `ContractError::InvalidArgument` で返す。
///
/// 1. view の次元が `view_dimension` と違う。
/// 2. view の形式が `format` と違う。
/// 3. view の mip の段の数が 1 でない。
/// 4. view の用途に `STORAGE_BINDING` が無い。
pub fn check_storage_texture_binding(
    format: TextureFormat,
    view_dimension: TextureViewDimension,
    view: &ResolvedTextureView,
) -> Result<(), ContractError> {
    if view.dimension() != view_dimension {
        return Err(invalid("texture view dimension does not match the binding"));
    }
    if view.format() != format {
        return Err(invalid(
            "storage texture view format does not match the binding",
        ));
    }
    if view.mip_level_count() != 1 {
        return Err(invalid(
            "storage texture view must have exactly one mip level",
        ));
    }
    if !view.usage().contains(TextureUsage::STORAGE_BINDING) {
        return Err(invalid(
            "storage texture view requires storage binding usage",
        ));
    }
    Ok(())
}

/// 外部テクスチャの束縛に渡す view を照らす。`sample_count` は元のテクスチャのサンプル数。
///
/// ```
/// use fandhe_silicon_core::binding::check_external_texture_view;
/// use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
/// use fandhe_silicon_core::texture::{
///     TextureDescriptor, TextureDimension, TextureExtent, TextureUsage, TextureViewDescriptor,
///     resolve_texture_view,
/// };
/// use fandhe_silicon_core::texture_format::TextureFormat;
/// # static LIMITS: LimitsTable = LimitsTable {
/// #     max_buffer_bytes: 0,
/// #     max_dispatch_dims: [0, 0, 0],
/// #     max_texture_size: 0,
/// # };
/// # struct Dev;
/// # impl Capabilities for Dev {
/// #     fn query(&self, _: FeatureId) -> CapabilityLevel {
/// #         CapabilityLevel::S2
/// #     }
/// #     fn limits(&self) -> &LimitsTable {
/// #         &LIMITS
/// #     }
/// # }
/// let size = TextureExtent { width: 8, height: 8, depth_or_array_layers: 1 };
/// let texture = TextureDescriptor::new(
///     TextureDimension::D2,
///     size,
///     TextureFormat::Rgba8Unorm,
///     TextureUsage::TEXTURE_BINDING,
/// );
/// let view = resolve_texture_view(&texture, &TextureViewDescriptor::new(), &Dev).unwrap();
/// assert!(check_external_texture_view(&view, 1).is_ok());
/// assert!(check_external_texture_view(&view, 4).is_err());
/// ```
///
/// # Errors
///
/// 次の順に照らし、最初に当たった 1 件を `ContractError::InvalidArgument` で返す。
///
/// 1. 次元が `D2` でない。
/// 2. mip の段の数が 1 でない。
/// 3. `sample_count` が 1 でない。
/// 4. 形式が `Rgba8Unorm`・`Bgra8Unorm`・`Rgba16Float` のどれでもない。
/// 5. view の用途に `TEXTURE_BINDING` が無い。
pub fn check_external_texture_view(
    view: &ResolvedTextureView,
    sample_count: u32,
) -> Result<(), ContractError> {
    if view.dimension() != TextureViewDimension::D2 {
        return Err(invalid("external texture view must be two-dimensional"));
    }
    if view.mip_level_count() != 1 {
        return Err(invalid(
            "external texture view must have exactly one mip level",
        ));
    }
    if sample_count != 1 {
        return Err(invalid("external texture view must be single-sampled"));
    }
    if !matches!(
        view.format(),
        TextureFormat::Rgba8Unorm | TextureFormat::Bgra8Unorm | TextureFormat::Rgba16Float
    ) {
        return Err(invalid("external texture view format is not accepted"));
    }
    if !view.usage().contains(TextureUsage::TEXTURE_BINDING) {
        return Err(invalid(
            "external texture view requires texture binding usage",
        ));
    }
    Ok(())
}

/// テクスチャの束縛の種類とサンプラーの束縛の種類の組を照らす。
///
/// `ExternalTexture` は `Float { filterable: true }` として数え、どのサンプラーでも通す。
/// 種別を照らすのは `Filtering` のときだけで、`Comparison` と標本の型の組は照らさない。
///
/// ```
/// use fandhe_silicon_core::binding::{
///     BindingType, SamplerBindingType, TextureSampleType, check_sampling_pair,
/// };
/// use fandhe_silicon_core::texture::TextureViewDimension;
/// let uint = BindingType::texture(TextureSampleType::Uint, TextureViewDimension::D2, false);
/// assert!(check_sampling_pair(&uint, SamplerBindingType::NonFiltering).is_ok());
/// assert!(check_sampling_pair(&uint, SamplerBindingType::Filtering).is_err());
/// ```
///
/// # Errors
///
/// 次の順に照らし、最初に当たった 1 件を `ContractError::InvalidArgument` で返す。
///
/// 1. `texture` が `Texture`・`ExternalTexture` でない。
/// 2. `sampler` が `Filtering` で、`Texture` の標本の型が `Float { filterable: false }`・`Sint`・`Uint`。
pub fn check_sampling_pair(
    texture: &BindingType,
    sampler: SamplerBindingType,
) -> Result<(), ContractError> {
    match texture {
        BindingType::ExternalTexture => Ok(()),
        BindingType::Texture { sample_type, .. } => {
            if sampler == SamplerBindingType::Filtering
                && matches!(
                    sample_type,
                    TextureSampleType::Float { filterable: false }
                        | TextureSampleType::Sint
                        | TextureSampleType::Uint
                )
            {
                return Err(invalid(
                    "filtering sampler cannot sample this texture binding",
                ));
            }
            Ok(())
        }
        BindingType::Buffer { .. }
        | BindingType::Sampler { .. }
        | BindingType::StorageTexture { .. }
        | BindingType::AccelerationStructure { .. } => {
            Err(invalid("binding type cannot be sampled"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_kind_counts_match_the_format_list() {
        let (mut f, mut d, mut s, mut u, mut n) = (0, 0, 0, 0, Vec::new());
        for &fmt in TextureFormat::all() {
            match format_kind(fmt) {
                FormatKind::Float => f += 1,
                FormatKind::Depth => d += 1,
                FormatKind::Sint => s += 1,
                FormatKind::Uint => u += 1,
                FormatKind::None => n.push(fmt),
            }
        }
        assert_eq!((u, s, d, n.len(), f), (12, 9, 3, 4, 90));
        assert_eq!(
            n,
            [
                TextureFormat::Depth24PlusStencil8,
                TextureFormat::Depth32FloatStencil8,
                TextureFormat::NV12,
                TextureFormat::P010,
            ]
        );
    }

    #[test]
    fn only_float_formats_accept_filterable_float() {
        let filterable = TextureSampleType::Float { filterable: true };
        for &fmt in TextureFormat::all() {
            let kind = format_kind(fmt);
            assert_eq!(
                kind_accepts(kind, filterable, true),
                kind == FormatKind::Float,
                "{fmt:?}"
            );
        }
    }

    use crate::capability::{CapabilityQuery, LimitsTable};
    use crate::sampler::{CompareFunction, SamplerDescriptor, check_sampler_descriptor};
    use crate::texture::{
        TextureDescriptor, TextureDimension, TextureExtent, TextureViewDescriptor,
        resolve_texture_view,
    };

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: 0,
        max_dispatch_dims: [0, 0, 0],
        max_texture_size: 0,
    };

    struct Dev;

    impl Capabilities for Dev {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            CapabilityLevel::S2
        }
        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
        fn texture_format_features(&self, _: TextureFormat) -> TextureFormatFeatures {
            let all: Vec<_> = TextureFormatFeature::ALL
                .iter()
                .map(|&f| (f, s2()))
                .collect();
            TextureFormatFeatures::new(s2(), &all).unwrap()
        }
    }

    /// 問い合わせられた鍵を順に記録し、`weak` に挙げた鍵だけ S1 を返す device。
    struct Recording {
        weak: Vec<FeatureId>,
        seen: std::cell::RefCell<Vec<FeatureId>>,
    }

    impl Capabilities for Recording {
        fn query(&self, f: FeatureId) -> CapabilityLevel {
            self.seen.borrow_mut().push(f);
            if self.weak.contains(&f) {
                CapabilityLevel::S1
            } else {
                CapabilityLevel::S2
            }
        }
        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
    }

    fn recording(weak: &[FeatureId]) -> Recording {
        Recording {
            weak: weak.to_vec(),
            seen: Default::default(),
        }
    }

    fn insufficient_feature(r: Result<(), ContractError>) -> FeatureId {
        match r {
            Err(ContractError::CapabilityInsufficient { feature, .. }) => feature,
            other => panic!("expected CapabilityInsufficient, got {other:?}"),
        }
    }

    #[test]
    fn acceleration_structure_queries_only_ray_query_without_vertex_return() {
        let dev = recording(&[]);
        assert!(
            check_acceleration_structure_capability(false, &dev, |_| CapabilityLevel::S2).is_ok()
        );
        assert_eq!(*dev.seen.borrow(), [FEATURE_EXPERIMENTAL_RAY_QUERY]);
    }

    #[test]
    fn acceleration_structure_queries_ray_query_then_vertex_return() {
        let dev = recording(&[]);
        assert!(
            check_acceleration_structure_capability(true, &dev, |_| CapabilityLevel::S2).is_ok()
        );
        assert_eq!(
            *dev.seen.borrow(),
            [
                FEATURE_EXPERIMENTAL_RAY_QUERY,
                FEATURE_EXPERIMENTAL_RAY_HIT_VERTEX_RETURN
            ]
        );
    }

    #[test]
    fn acceleration_structure_reports_first_insufficient_key_in_order() {
        let both = recording(&[
            FEATURE_EXPERIMENTAL_RAY_QUERY,
            FEATURE_EXPERIMENTAL_RAY_HIT_VERTEX_RETURN,
        ]);
        let r = check_acceleration_structure_capability(true, &both, |_| CapabilityLevel::S2);
        assert_eq!(insufficient_feature(r), FEATURE_EXPERIMENTAL_RAY_QUERY);

        let only_vertex = recording(&[FEATURE_EXPERIMENTAL_RAY_HIT_VERTEX_RETURN]);
        let r =
            check_acceleration_structure_capability(true, &only_vertex, |_| CapabilityLevel::S2);
        assert_eq!(
            insufficient_feature(r),
            FEATURE_EXPERIMENTAL_RAY_HIT_VERTEX_RETURN
        );

        // vertex_return が false なら、2 つめの鍵が不足でも通る。
        let r =
            check_acceleration_structure_capability(false, &only_vertex, |_| CapabilityLevel::S2);
        assert!(r.is_ok());
    }

    #[test]
    fn external_texture_queries_its_key_and_reports_it_when_insufficient() {
        let ok = recording(&[]);
        assert!(check_external_texture_capability(&ok, |_| CapabilityLevel::S2).is_ok());
        assert_eq!(*ok.seen.borrow(), [FEATURE_EXTERNAL_TEXTURE]);

        let weak = recording(&[FEATURE_EXTERNAL_TEXTURE]);
        let r = check_external_texture_capability(&weak, |_| CapabilityLevel::S2);
        assert_eq!(insufficient_feature(r), FEATURE_EXTERNAL_TEXTURE);
    }

    fn msg(r: Result<(), ContractError>) -> String {
        match r {
            Err(ContractError::InvalidArgument(m)) => m,
            other => panic!("expected InvalidArgument, got {other:?}"),
        }
    }

    fn texture_desc(format: TextureFormat, mips: u32) -> TextureDescriptor<'static> {
        let size = TextureExtent {
            width: 8,
            height: 8,
            depth_or_array_layers: 1,
        };
        let mut t = TextureDescriptor::new(
            TextureDimension::D2,
            size,
            format,
            TextureUsage::TEXTURE_BINDING | TextureUsage::STORAGE_BINDING | TextureUsage::COPY_SRC,
        );
        t.mip_level_count = mips;
        t
    }

    fn view_of(
        format: TextureFormat,
        mips: u32,
        vd: &TextureViewDescriptor,
    ) -> ResolvedTextureView {
        resolve_texture_view(&texture_desc(format, mips), vd, &Dev).unwrap()
    }

    fn sampler(f: impl FnOnce(&mut SamplerDescriptor<'_>)) -> ResolvedSampler {
        let mut d = SamplerDescriptor::default();
        f(&mut d);
        check_sampler_descriptor(&d, &Dev, |_| CapabilityLevel::S1).unwrap()
    }

    fn s2() -> CapabilityQuery {
        CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: None,
        }
    }

    fn features(filterable: bool) -> TextureFormatFeatures {
        let list: &[(TextureFormatFeature, CapabilityQuery)] = if filterable {
            &[(TextureFormatFeature::Filterable, s2())]
        } else {
            &[]
        };
        TextureFormatFeatures::new(s2(), list).unwrap()
    }

    #[test]
    fn binding_type_rejections_follow_the_documented_order() {
        let dim = TextureViewDimension::D2;
        let filt = TextureSampleType::Float { filterable: true };
        // 1 と 2 が両方当たるときは 1 が先。
        let both = BindingType::texture(filt, TextureViewDimension::D2Array, true);
        assert!(msg(check_binding_type(&both)).contains("two-dimensional"));
        let ms_filt = BindingType::texture(filt, dim, true);
        assert!(msg(check_binding_type(&ms_filt)).contains("filterable"));
        let ms_ok = BindingType::texture(TextureSampleType::Depth, dim, true);
        assert!(check_binding_type(&ms_ok).is_ok());
        let ms_nonfilt =
            BindingType::texture(TextureSampleType::Float { filterable: false }, dim, true);
        assert!(check_binding_type(&ms_nonfilt).is_ok());
        for d in [TextureViewDimension::Cube, TextureViewDimension::CubeArray] {
            let st = BindingType::storage_texture(
                crate::texture::StorageTextureAccess::WriteOnly,
                TextureFormat::Rgba8Unorm,
                d,
            );
            assert!(msg(check_binding_type(&st)).contains("cube"));
        }
        let st = BindingType::storage_texture(
            crate::texture::StorageTextureAccess::WriteOnly,
            TextureFormat::Rgba8Unorm,
            dim,
        );
        assert!(check_binding_type(&st).is_ok());
    }

    #[test]
    fn sampler_binding_rejections_follow_the_documented_order() {
        let nearest = sampler(|_| {});
        let linear_mag = sampler(|d| d.mag_filter = FilterMode::Linear);
        let linear_min = sampler(|d| d.min_filter = FilterMode::Linear);
        let linear_mip = sampler(|d| d.mipmap_filter = MipmapFilterMode::Linear);
        let cmp = sampler(|d| d.compare = Some(CompareFunction::Less));
        let cmp_linear = sampler(|d| {
            d.compare = Some(CompareFunction::Less);
            d.mag_filter = FilterMode::Linear;
        });
        let non = SamplerBindingType::NonFiltering;
        assert!(check_sampler_binding(non, &nearest).is_ok());
        for s in [&linear_mag, &linear_min, &linear_mip] {
            assert!(msg(check_sampler_binding(non, s)).contains("nearest"));
        }
        assert!(msg(check_sampler_binding(non, &cmp)).contains("comparison"));
        // 1 が 3 より先。
        assert!(msg(check_sampler_binding(non, &cmp_linear)).contains("nearest"));
        let c = SamplerBindingType::Comparison;
        assert!(msg(check_sampler_binding(c, &nearest)).contains("requires"));
        assert!(check_sampler_binding(c, &cmp).is_ok());
        let f = SamplerBindingType::Filtering;
        assert!(check_sampler_binding(f, &linear_mag).is_ok());
        assert!(msg(check_sampler_binding(f, &cmp)).contains("does not accept"));
    }

    #[test]
    fn texture_binding_rejections_follow_the_documented_order() {
        let d2 = TextureViewDimension::D2;
        let float_f = TextureSampleType::Float { filterable: true };
        let vd = TextureViewDescriptor::new();
        let rgba = view_of(TextureFormat::Rgba8Unorm, 1, &vd);
        let nofeat = features(false);
        let ok = |ty, ms, v: &ResolvedTextureView, n, f| check_texture_binding(ty, d2, ms, v, n, f);
        let feat = features(true);
        assert!(ok(float_f, false, &rgba, 1, &feat).is_ok());
        // 1: aspect All の深度とステンシルの形式（ほかの不一致より先）。
        let ds = view_of(TextureFormat::Depth24PlusStencil8, 1, &vd);
        assert!(msg(ok(TextureSampleType::Depth, true, &ds, 0, &feat)).contains("single aspect"));
        let ds_depth = view_of(
            TextureFormat::Depth24PlusStencil8,
            1,
            &TextureViewDescriptor {
                aspect: TextureAspect::DepthOnly,
                ..TextureViewDescriptor::new()
            },
        );
        assert!(ok(TextureSampleType::Depth, false, &ds_depth, 1, &feat).is_ok());
        // 2: サンプル数（種別の不一致より先）。
        for (ms, n) in [(false, 0), (false, 4), (true, 1)] {
            assert!(msg(ok(TextureSampleType::Uint, ms, &rgba, n, &feat)).contains("sample count"));
        }
        assert!(ok(float_f, true, &rgba, 4, &feat).is_ok());
        // 3: 種別（次元の不一致より先）。
        let other = check_texture_binding(
            TextureSampleType::Uint,
            TextureViewDimension::D2Array,
            false,
            &rgba,
            1,
            &feat,
        );
        assert!(msg(other).contains("format does not match"));
        assert!(msg(ok(float_f, false, &rgba, 1, &nofeat)).contains("format does not match"));
        assert!(
            ok(
                TextureSampleType::Float { filterable: false },
                false,
                &rgba,
                1,
                &nofeat
            )
            .is_ok()
        );
        // 4: 次元。
        let dim = check_texture_binding(
            float_f,
            TextureViewDimension::D2Array,
            false,
            &rgba,
            1,
            &feat,
        );
        assert!(msg(dim).contains("dimension"));
        // 5 の単独。4 は 5 より先。
        let copy_vd = TextureViewDescriptor {
            usage: Some(TextureUsage::COPY_SRC),
            ..TextureViewDescriptor::new()
        };
        let copy_only = view_of(TextureFormat::Rgba8Unorm, 1, &copy_vd);
        let r = check_texture_binding(
            TextureSampleType::Float { filterable: true },
            d2,
            false,
            &copy_only,
            1,
            &features(true),
        );
        assert!(msg(r).contains("usage"));
    }

    #[test]
    fn storage_texture_binding_rejections_follow_the_documented_order() {
        let d2 = TextureViewDimension::D2;
        let rgba = TextureFormat::Rgba8Unorm;
        let one = view_of(rgba, 1, &TextureViewDescriptor::new());
        let four = view_of(rgba, 4, &TextureViewDescriptor::new());
        assert!(check_storage_texture_binding(rgba, d2, &one).is_ok());
        // 1 が 2・3 より先。
        let r = check_storage_texture_binding(
            TextureFormat::Bgra8Unorm,
            TextureViewDimension::D2Array,
            &four,
        );
        assert!(msg(r).contains("dimension"));
        // 2 が 3 より先。
        let r = check_storage_texture_binding(TextureFormat::Bgra8Unorm, d2, &four);
        assert!(msg(r).contains("format"));
        assert!(msg(check_storage_texture_binding(rgba, d2, &four)).contains("mip"));
        // 4 の単独。
        let copy_only = view_of(
            rgba,
            1,
            &TextureViewDescriptor {
                usage: Some(TextureUsage::COPY_SRC),
                ..TextureViewDescriptor::new()
            },
        );
        assert!(msg(check_storage_texture_binding(rgba, d2, &copy_only)).contains("usage"));
        // 3 は 4 より先。
        let copy_four = view_of(
            rgba,
            4,
            &TextureViewDescriptor {
                usage: Some(TextureUsage::COPY_SRC),
                ..TextureViewDescriptor::new()
            },
        );
        assert!(msg(check_storage_texture_binding(rgba, d2, &copy_four)).contains("mip"));
    }

    #[test]
    fn external_texture_view_rejections_follow_the_documented_order() {
        let vd = TextureViewDescriptor::new();
        let rgba = view_of(TextureFormat::Rgba8Unorm, 1, &vd);
        for f in [
            TextureFormat::Rgba8Unorm,
            TextureFormat::Bgra8Unorm,
            TextureFormat::Rgba16Float,
        ] {
            assert!(check_external_texture_view(&view_of(f, 1, &vd), 1).is_ok());
        }
        // 5 の単独。
        let no_binding = view_of(
            TextureFormat::Rgba8Unorm,
            1,
            &TextureViewDescriptor {
                usage: Some(TextureUsage::COPY_SRC),
                ..TextureViewDescriptor::new()
            },
        );
        assert!(msg(check_external_texture_view(&no_binding, 1)).contains("usage"));
        // 4 は 5 より先、3 は 4 より先、2 は 3 より先。
        let bad_fmt = view_of(
            TextureFormat::R8Unorm,
            1,
            &TextureViewDescriptor {
                usage: Some(TextureUsage::COPY_SRC),
                ..TextureViewDescriptor::new()
            },
        );
        assert!(msg(check_external_texture_view(&bad_fmt, 1)).contains("format"));
        let bad_fmt2 = view_of(TextureFormat::R8Unorm, 1, &vd);
        assert!(msg(check_external_texture_view(&bad_fmt2, 4)).contains("single-sampled"));
        let mips = view_of(TextureFormat::R8Unorm, 4, &vd);
        assert!(msg(check_external_texture_view(&mips, 4)).contains("mip"));
        // 1 は 2 より先。
        let arr = view_of(
            TextureFormat::R8Unorm,
            4,
            &TextureViewDescriptor {
                dimension: Some(TextureViewDimension::D2Array),
                ..TextureViewDescriptor::new()
            },
        );
        assert!(msg(check_external_texture_view(&arr, 4)).contains("two-dimensional"));
        assert!(check_external_texture_view(&rgba, 1).is_ok());
    }

    #[test]
    fn sampling_pair_rejections_follow_the_documented_order() {
        let d2 = TextureViewDimension::D2;
        let tex = |t| BindingType::texture(t, d2, false);
        let filtering = SamplerBindingType::Filtering;
        for t in [
            TextureSampleType::Float { filterable: false },
            TextureSampleType::Sint,
            TextureSampleType::Uint,
        ] {
            assert!(msg(check_sampling_pair(&tex(t), filtering)).contains("filtering sampler"));
            assert!(check_sampling_pair(&tex(t), SamplerBindingType::NonFiltering).is_ok());
            assert!(check_sampling_pair(&tex(t), SamplerBindingType::Comparison).is_ok());
        }
        for t in [
            TextureSampleType::Float { filterable: true },
            TextureSampleType::Depth,
        ] {
            assert!(check_sampling_pair(&tex(t), filtering).is_ok());
        }
        assert!(check_sampling_pair(&BindingType::ExternalTexture, filtering).is_ok());
        let st = BindingType::storage_texture(
            crate::texture::StorageTextureAccess::WriteOnly,
            TextureFormat::Rgba8Unorm,
            d2,
        );
        let sam = BindingType::sampler(SamplerBindingType::Filtering);
        for ty in [&st, &sam] {
            assert!(msg(check_sampling_pair(ty, filtering)).contains("cannot be sampled"));
        }
        let accel = BindingType::acceleration_structure(false);
        assert!(msg(check_sampling_pair(&accel, filtering)).contains("cannot be sampled"));
    }
}
