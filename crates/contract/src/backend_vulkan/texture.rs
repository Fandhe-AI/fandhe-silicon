//! Vulkan の背後実装のテクスチャの作成と破棄（`TextureOps`）。
//!
//! テクスチャは `OPTIMAL` の image 1 つと、それだけに結び付けた `DEVICE_LOCAL` のメモリの組で、表はバッファの表と同じ錠
//! （`Buffers` の `textures`）の中に置く。確保の数の照らしはバッファの確保と同じ判定を使う。作る前に、core の記述子の検査、
//! この背後実装が作る形か、形式と用途の組の上限（`vkGetPhysicalDeviceImageFormatProperties`）の順に照らす。
//! 下位の呼び出しは `TextureCalls` の裏に置き、作成の順と途中の失敗の後始末は device に触らない試験で確かめる。
//!
//! spec との対応: TASK-400（ポインタ表記。説明は `docs/vulkan-texture-create.md`）・
//! TASK-401（view の引数の照らし。`docs/vulkan-texture-view.md`）。

use std::collections::BTreeMap;

use ash::vk;
use fandhe_silicon_core::capability::{
    Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::sampler::{SamplerDescriptor, SamplerHandle};
use fandhe_silicon_core::texture::{
    ExternalTexture, ExternalTextureDescriptor, ResolvedTextureView, TextureAspect,
    TextureCopySpec, TextureDescriptor, TextureDimension, TextureHandle, TextureOps, TextureOrigin,
    TextureUsage, TextureView, TextureViewDescriptor, TextureViewDimension, resolve_texture_view,
    validate_texture_descriptor,
};
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_features::{TextureFormatFeature, TextureFormatFeatures};
use fandhe_silicon_core::texture_format_key::{
    TEXFORMAT_DEPTH24_PLUS, TEXFORMAT_DEPTH24_PLUS_STENCIL8, TEXFORMAT_STENCIL8,
};

use super::format_query::{self, DepthStencilChoices};
use super::{BACKEND, Buffers, MemoryTable, VulkanDevice, remove_issued, unsupported};
use checked::CheckedTexture;

/// 失敗の値に載せる操作の名前。
const OP: &str = "create_texture";

/// view の作成の失敗の値に載せる操作の名前。
const VIEW_OP: &str = "create_view";

/// 作成が読む、`open_device` が捕捉した値。
pub(super) struct TextureContext {
    /// device を作った物理 device。形式ごとの上限の問合せに使う。
    pub(super) physical: vk::PhysicalDevice,
    /// `open_device` が捕捉した深度・ステンシルの選び。捕捉が無いときは `None`。作成は選び直さない。
    pub(super) depth_stencil: Option<DepthStencilChoices>,
    /// 実効の版が 1.3 以上か。偽なら `textures()` は口を出さず、`create_texture` は `Unsupported`。
    pub(super) version_supported: bool,
}

/// 1 つのテクスチャの native の資源。解放は `destroy_raw_texture` だけが行う。
struct RawTexture {
    image: vk::Image,
    memory: vk::DeviceMemory,
}

/// テクスチャの表の 1 件。
struct TextureEntry {
    raw: RawTexture,
    /// 払い出したときの device の世代。
    generation: u64,
    /// 作ったときの記述子の値。名前と `view_formats` は持たない。
    source: TextureDescriptor<'static>,
    /// image を作った `VkFormat`。
    format: vk::Format,
}

/// device が持つテクスチャの表。識別子は 1 から払い出し、再利用しない。
#[derive(Default)]
pub(super) struct TextureTable {
    last_id: u64,
    map: BTreeMap<u64, TextureEntry>,
}

impl TextureTable {
    /// 表にあるテクスチャの数。1 件に 1 つの `VkDeviceMemory` を持つ。
    pub(super) fn len(&self) -> usize {
        self.map.len()
    }

    /// 識別子と払い出しの世代が表の項目と一致するか。表は変えない。
    #[cfg_attr(not(test), allow(dead_code))]
    fn contains_issued(&self, id: u64, generation: u64) -> bool {
        self.issued(id, generation).is_some()
    }

    /// 識別子と払い出しの世代が一致する項目。
    fn issued(&self, id: u64, generation: u64) -> Option<&TextureEntry> {
        self.map.get(&id).filter(|e| e.generation == generation)
    }

    /// view の元になるテクスチャの、作ったときの記述子と `VkFormat`。handle の持つ値は使わない。
    ///
    /// 別の device の handle は表を引かずに `DeviceMismatch`、表に無い・世代違いは `InvalidArgument`。
    fn issued_source(
        &self,
        device_id: u64,
        texture: &TextureHandle,
    ) -> Result<(TextureDescriptor<'static>, vk::Format), ContractError> {
        if texture.__backend_device_id() != device_id {
            return Err(ContractError::DeviceMismatch);
        }
        let id = texture.__backend_id();
        self.issued(id, texture.__backend_generation())
            .map(|e| (e.source.clone(), e.format))
            .ok_or_else(|| {
                ContractError::InvalidArgument(format!(
                    "{VIEW_OP}: texture {id} is not in the device table"
                ))
            })
    }

    /// 次に払い出す識別子。尽きていたら `None`。表は変えない。
    fn next_id(&self) -> Option<u64> {
        self.last_id.checked_add(1)
    }
}

/// 作るテクスチャの形式の表。1 行は、core の形式・Vulkan の形式・1 テクセルのバイト数。`VkFormat` は公開しない。
pub(super) const FORMATS: [(TextureFormat, vk::Format, u64); 39] = [
    (TextureFormat::R8Unorm, vk::Format::R8_UNORM, 1),
    (TextureFormat::R8Snorm, vk::Format::R8_SNORM, 1),
    (TextureFormat::R8Uint, vk::Format::R8_UINT, 1),
    (TextureFormat::R8Sint, vk::Format::R8_SINT, 1),
    (TextureFormat::R16Uint, vk::Format::R16_UINT, 2),
    (TextureFormat::R16Sint, vk::Format::R16_SINT, 2),
    (TextureFormat::R16Float, vk::Format::R16_SFLOAT, 2),
    (TextureFormat::Rg8Unorm, vk::Format::R8G8_UNORM, 2),
    (TextureFormat::Rg8Snorm, vk::Format::R8G8_SNORM, 2),
    (TextureFormat::Rg8Uint, vk::Format::R8G8_UINT, 2),
    (TextureFormat::Rg8Sint, vk::Format::R8G8_SINT, 2),
    (TextureFormat::Depth16Unorm, vk::Format::D16_UNORM, 2),
    (TextureFormat::R32Uint, vk::Format::R32_UINT, 4),
    (TextureFormat::R32Sint, vk::Format::R32_SINT, 4),
    (TextureFormat::R32Float, vk::Format::R32_SFLOAT, 4),
    (TextureFormat::Rg16Uint, vk::Format::R16G16_UINT, 4),
    (TextureFormat::Rg16Sint, vk::Format::R16G16_SINT, 4),
    (TextureFormat::Rg16Float, vk::Format::R16G16_SFLOAT, 4),
    (TextureFormat::Rgba8Unorm, vk::Format::R8G8B8A8_UNORM, 4),
    (TextureFormat::Rgba8UnormSrgb, vk::Format::R8G8B8A8_SRGB, 4),
    (TextureFormat::Rgba8Snorm, vk::Format::R8G8B8A8_SNORM, 4),
    (TextureFormat::Rgba8Uint, vk::Format::R8G8B8A8_UINT, 4),
    (TextureFormat::Rgba8Sint, vk::Format::R8G8B8A8_SINT, 4),
    (TextureFormat::Bgra8Unorm, vk::Format::B8G8R8A8_UNORM, 4),
    (TextureFormat::Bgra8UnormSrgb, vk::Format::B8G8R8A8_SRGB, 4),
    (
        TextureFormat::Rgb9e5Ufloat,
        vk::Format::E5B9G9R9_UFLOAT_PACK32,
        4,
    ),
    (
        TextureFormat::Rgb10a2Uint,
        vk::Format::A2B10G10R10_UINT_PACK32,
        4,
    ),
    (
        TextureFormat::Rgb10a2Unorm,
        vk::Format::A2B10G10R10_UNORM_PACK32,
        4,
    ),
    (
        TextureFormat::Rg11b10Ufloat,
        vk::Format::B10G11R11_UFLOAT_PACK32,
        4,
    ),
    (TextureFormat::Depth32Float, vk::Format::D32_SFLOAT, 4),
    (TextureFormat::Rg32Uint, vk::Format::R32G32_UINT, 8),
    (TextureFormat::Rg32Sint, vk::Format::R32G32_SINT, 8),
    (TextureFormat::Rg32Float, vk::Format::R32G32_SFLOAT, 8),
    (TextureFormat::Rgba16Uint, vk::Format::R16G16B16A16_UINT, 8),
    (TextureFormat::Rgba16Sint, vk::Format::R16G16B16A16_SINT, 8),
    (
        TextureFormat::Rgba16Float,
        vk::Format::R16G16B16A16_SFLOAT,
        8,
    ),
    (TextureFormat::Rgba32Uint, vk::Format::R32G32B32A32_UINT, 16),
    (TextureFormat::Rgba32Sint, vk::Format::R32G32B32A32_SINT, 16),
    (
        TextureFormat::Rgba32Float,
        vk::Format::R32G32B32A32_SFLOAT,
        16,
    ),
];

/// 形式の表に無く、device の記録から形式を引く 3 形式と、その記録の鍵。
const SUBSTITUTED: [(TextureFormat, FeatureId); 3] = [
    (TextureFormat::Stencil8, TEXFORMAT_STENCIL8),
    (TextureFormat::Depth24Plus, TEXFORMAT_DEPTH24_PLUS),
    (
        TextureFormat::Depth24PlusStencil8,
        TEXFORMAT_DEPTH24_PLUS_STENCIL8,
    ),
];

/// 作る形式の `VkFormat` と 1 テクセルのバイト数。順は `FORMATS`、3 形式の記録、バイト数の表。
/// どれも引けない形式（記録に形式が無い・`Depth32FloatStencil8` を含む）は `None`。
fn texture_format_of(
    format: TextureFormat,
    depth_stencil: Option<&DepthStencilChoices>,
) -> Option<(vk::Format, u64)> {
    if let Some((_, vk_format, bytes)) = FORMATS.iter().find(|(f, _, _)| *f == format) {
        return Some((*vk_format, *bytes));
    }
    let (_, key) = SUBSTITUTED.iter().find(|(f, _)| *f == format)?;
    let selected = depth_stencil?.selected_format(*key)?;
    let bytes = format_query::depth_stencil_texel_bytes(selected)?;
    Some((selected, bytes))
}

/// 作る image の内容。`plan_texture` が作る。
#[derive(Clone)]
struct TextureSpec {
    /// 元の記述子の値（名前と `view_formats` は除く）。表に記録する。
    source: TextureDescriptor<'static>,
    format: vk::Format,
    image_type: vk::ImageType,
    extent: vk::Extent3D,
    mip_levels: u32,
    array_layers: u32,
    samples: vk::SampleCountFlags,
    usage: vk::ImageUsageFlags,
    /// 1 テクセルのバイト数。
    texel_bytes: u64,
}

impl std::fmt::Debug for TextureSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextureSpec")
            .field("format", &self.format.as_raw())
            .field(
                "extent",
                &(self.extent.width, self.extent.height, self.extent.depth),
            )
            .finish_non_exhaustive()
    }
}

impl TextureSpec {
    /// mip 0 の全部の層・サンプルのバイト数。あふれたら `InvalidArgument`。
    fn requested_bytes(&self) -> Result<u64, ContractError> {
        let samples = u64::from(sample_count_value(self.samples));
        [
            u64::from(self.extent.width),
            u64::from(self.extent.height),
            u64::from(self.extent.depth),
            u64::from(self.array_layers),
            samples,
        ]
        .into_iter()
        .try_fold(self.texel_bytes, u64::checked_mul)
        .ok_or_else(|| {
            ContractError::InvalidArgument("texture byte size overflows u64".to_string())
        })
    }
}

/// サンプル数の旗を数に戻す。作る値は `TYPE_1`・`TYPE_4` だけ。
fn sample_count_value(samples: vk::SampleCountFlags) -> u32 {
    if samples == vk::SampleCountFlags::TYPE_4 {
        4
    } else {
        1
    }
}

/// 下位の呼び出しの失敗を写す。メモリ不足は `AllocationFailed`、ほかは `BackendFailure`。
fn failure(call: &str, result: vk::Result, requested_bytes: u64) -> ContractError {
    match result {
        vk::Result::ERROR_OUT_OF_HOST_MEMORY | vk::Result::ERROR_OUT_OF_DEVICE_MEMORY => {
            ContractError::AllocationFailed { requested_bytes }
        }
        other => ContractError::BackendFailure {
            op: OP,
            backend: BACKEND,
            detail: format!("{call}: {other:?}"),
        },
    }
}

/// 用途を image の用途の旗に写す。写せない用途は `None`。
fn image_usage(usage: TextureUsage, depth: bool) -> Option<vk::ImageUsageFlags> {
    if usage.contains(TextureUsage::TRANSIENT_ATTACHMENT)
        || usage.contains(TextureUsage::STORAGE_ATOMIC)
    {
        return None;
    }
    let render = if depth {
        vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT
    } else {
        vk::ImageUsageFlags::COLOR_ATTACHMENT
    };
    let mapping = [
        (TextureUsage::COPY_SRC, vk::ImageUsageFlags::TRANSFER_SRC),
        (TextureUsage::COPY_DST, vk::ImageUsageFlags::TRANSFER_DST),
        (TextureUsage::TEXTURE_BINDING, vk::ImageUsageFlags::SAMPLED),
        (TextureUsage::STORAGE_BINDING, vk::ImageUsageFlags::STORAGE),
        (TextureUsage::RENDER_ATTACHMENT, render),
    ];
    Some(
        mapping
            .into_iter()
            .filter(|(bit, _)| usage.contains(*bit))
            .fold(vk::ImageUsageFlags::empty(), |acc, (_, flag)| acc | flag),
    )
}

/// 記述子から作る image の内容を決める純粋関数。下位の API を呼ばない。
///
/// 作らない形（形式の表に無く device の記録にも形式が無い形式・`TRANSIENT_ATTACHMENT` か `STORAGE_ATOMIC` の用途・元の形式と違う `view_formats`・
/// サンプル数が 1 と 4 以外・サンプル数 4 で層数が 2 以上）は `Unsupported`。
fn plan_texture(
    desc: &TextureDescriptor<'_>,
    depth_stencil: Option<&DepthStencilChoices>,
) -> Result<TextureSpec, ContractError> {
    let (format, texel_bytes) =
        texture_format_of(desc.format, depth_stencil).ok_or_else(|| unsupported(OP))?;
    let usage = image_usage(desc.usage, desc.format.is_depth_stencil_format())
        .ok_or_else(|| unsupported(OP))?;
    if desc.view_formats.iter().any(|f| *f != desc.format) {
        return Err(unsupported(OP));
    }
    let layers = desc.size.depth_or_array_layers;
    let samples = match desc.sample_count {
        1 => vk::SampleCountFlags::TYPE_1,
        4 if layers == 1 || desc.dimension == TextureDimension::D3 => vk::SampleCountFlags::TYPE_4,
        _ => return Err(unsupported(OP)),
    };
    let (image_type, depth, array_layers) = match desc.dimension {
        TextureDimension::D1 => (vk::ImageType::TYPE_1D, 1, layers),
        TextureDimension::D2 => (vk::ImageType::TYPE_2D, 1, layers),
        TextureDimension::D3 => (vk::ImageType::TYPE_3D, layers, 1),
        _ => return Err(unsupported(OP)),
    };
    let mut source = TextureDescriptor::new(desc.dimension, desc.size, desc.format, desc.usage);
    source.mip_level_count = desc.mip_level_count;
    source.sample_count = desc.sample_count;
    Ok(TextureSpec {
        source,
        format,
        image_type,
        extent: vk::Extent3D {
            width: desc.size.width,
            height: desc.size.height,
            depth,
        },
        mip_levels: desc.mip_level_count,
        array_layers,
        samples,
        usage,
        texel_bytes,
    })
}

/// 形式と用途の組の問合せの結果に、作る image を照らす純粋関数。
///
/// 問合せが `VK_ERROR_FORMAT_NOT_SUPPORTED`、または 1 mip・1 層・1 サンプルも作れない答え、要るサンプル数が無い答えは
/// `Unsupported`。大きさの各軸・層数・mip の段数が上限を超えれば `InvalidArgument`（上限ちょうどは通す）。
/// ほかの失敗は `BackendFailure`。
fn check_texture_limits(
    spec: &TextureSpec,
    properties: Result<vk::ImageFormatProperties, vk::Result>,
) -> Result<(), ContractError> {
    let p = match properties {
        Ok(p) => p,
        Err(vk::Result::ERROR_FORMAT_NOT_SUPPORTED) => return Err(unsupported(OP)),
        // 大きさが未確定の段なので、メモリ不足も含めて `AllocationFailed` には写さない。
        Err(e) => {
            return Err(ContractError::BackendFailure {
                op: OP,
                backend: BACKEND,
                detail: format!("get_physical_device_image_format_properties: {e:?}"),
            });
        }
    };
    let max = p.max_extent;
    if p.max_mip_levels == 0
        || p.max_array_layers == 0
        || max.width == 0
        || max.height == 0
        || max.depth == 0
        || !p.sample_counts.contains(vk::SampleCountFlags::TYPE_1)
    {
        return Err(unsupported(OP));
    }
    let exceeded = |name: &str, value: u32, limit: u32| {
        (value > limit).then(|| {
            ContractError::InvalidArgument(format!(
                "texture {name} {value} exceeds the limit {limit} of the format"
            ))
        })
    };
    let e = spec.extent;
    if let Some(err) = exceeded("width", e.width, max.width)
        .or_else(|| exceeded("height", e.height, max.height))
        .or_else(|| exceeded("depth", e.depth, max.depth))
        .or_else(|| exceeded("array layers", spec.array_layers, p.max_array_layers))
        .or_else(|| exceeded("mip levels", spec.mip_levels, p.max_mip_levels))
    {
        return Err(err);
    }
    if !p.sample_counts.contains(spec.samples) {
        return Err(unsupported(OP));
    }
    Ok(())
}

/// 作る image view の内容。`plan_view` が作る。
#[derive(Clone, Copy, PartialEq, Eq)]
struct ViewSpec {
    view_type: vk::ImageViewType,
    format: vk::Format,
    aspect: vk::ImageAspectFlags,
    base_mip_level: u32,
    level_count: u32,
    base_array_layer: u32,
    layer_count: u32,
}

impl std::fmt::Debug for ViewSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ViewSpec")
            .field("view_type", &self.view_type.as_raw())
            .field("format", &self.format.as_raw())
            .field("aspect", &self.aspect.as_raw())
            .field("base_mip_level", &self.base_mip_level)
            .field("level_count", &self.level_count)
            .field("base_array_layer", &self.base_array_layer)
            .field("layer_count", &self.layer_count)
            .finish()
    }
}

/// 解決済みの view の値から image view の内容を決める純粋関数（TASK-401）。下位の API を呼ばない。
///
/// `source` と `format` はテクスチャを作ったときの記述子と `VkFormat`、`view` は同じ記述子から解決した値。
/// 次は `Unsupported`: 写せない用途を持つか標本化・storage・描画先のどの用途も持たないテクスチャ、写さない次元とサンプル数の組
/// （`Cube`・`CubeArray`・4 サンプルの `D2Array` を含む）、元と違う形式、平面の面。
fn plan_view(
    source: &TextureDescriptor<'_>,
    format: vk::Format,
    view: &ResolvedTextureView,
) -> Result<ViewSpec, ContractError> {
    let viewable = vk::ImageUsageFlags::SAMPLED
        | vk::ImageUsageFlags::STORAGE
        | vk::ImageUsageFlags::COLOR_ATTACHMENT
        | vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT;
    if !image_usage(source.usage, source.format.is_depth_stencil_format())
        .is_some_and(|usage| usage.intersects(viewable))
    {
        return Err(unsupported(VIEW_OP));
    }
    let view_type = match (source.dimension, view.dimension(), source.sample_count) {
        (TextureDimension::D1, TextureViewDimension::D1, 1) => vk::ImageViewType::TYPE_1D,
        (TextureDimension::D2, TextureViewDimension::D2, 1 | 4) => vk::ImageViewType::TYPE_2D,
        (TextureDimension::D2, TextureViewDimension::D2Array, 1) => {
            vk::ImageViewType::TYPE_2D_ARRAY
        }
        (TextureDimension::D3, TextureViewDimension::D3, 1) => vk::ImageViewType::TYPE_3D,
        _ => return Err(unsupported(VIEW_OP)),
    };
    if view.format() != source.format
        || !matches!(
            view.aspect(),
            TextureAspect::All | TextureAspect::DepthOnly | TextureAspect::StencilOnly
        )
    {
        return Err(unsupported(VIEW_OP));
    }
    // 面は core の形式が持つ物だけ。実物の `VkFormat` の余分な面は含めない。
    let aspect = [
        (
            source.format.has_color_aspect(),
            vk::ImageAspectFlags::COLOR,
        ),
        (
            source.format.has_depth_aspect(),
            vk::ImageAspectFlags::DEPTH,
        ),
        (
            source.format.has_stencil_aspect(),
            vk::ImageAspectFlags::STENCIL,
        ),
    ]
    .into_iter()
    .filter(|(has, _)| *has)
    .fold(vk::ImageAspectFlags::empty(), |acc, (_, flag)| acc | flag);
    if aspect.is_empty() {
        return Err(unsupported(VIEW_OP));
    }
    Ok(ViewSpec {
        view_type,
        format,
        aspect,
        base_mip_level: view.base_mip_level(),
        level_count: view.mip_level_count(),
        base_array_layer: view.base_array_layer(),
        layer_count: view.array_layer_count(),
    })
}

/// view の照らしで使う能力の答え。機能の段階と上限は中の device の答え。形式の要素は、core の照らしが読む用途の
/// 2 要素（描画先・storage）だけを持ち、テクスチャの作成の用途に在る分を `S2` と答える
/// （作成の用途と形式の組は、作成のときに `check_texture_limits` を通っている）。
/// 並べていない要素は未掲載の値で、device の答えではない。
struct RecordedUsage<'a, C: ?Sized> {
    device: &'a C,
    usage: TextureUsage,
}

impl<C: Capabilities + ?Sized> Capabilities for RecordedUsage<'_, C> {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.device.query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.device.limits()
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        self.device.query_ex(feature)
    }

    fn texture_format_features(&self, format: TextureFormat) -> TextureFormatFeatures {
        let supported = CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: None,
        };
        let entries: Vec<_> = [
            (
                TextureUsage::RENDER_ATTACHMENT,
                TextureFormatFeature::UsageRenderAttachment,
            ),
            (
                TextureUsage::STORAGE_BINDING,
                TextureFormatFeature::UsageStorageBinding,
            ),
        ]
        .into_iter()
        .filter(|(usage, _)| self.usage.contains(*usage))
        .map(|(_, feature)| (feature, supported))
        .collect();
        // 単位も要素も `S2` で重複が無いので、この入力では `new` は失敗せず、代替には来ない。
        TextureFormatFeatures::new(supported, &entries)
            .unwrap_or_else(|_| self.device.texture_format_features(format))
    }
}

/// view の作成の前の照らし。下位の API を呼ばず、表も変えない。
///
/// `version_supported` が偽（実効の版が 1.3 未満）なら、何も照らさず `Unsupported`。
/// ほかの順は、`ensure_not_lost`、`issued_source`（device と表の照らし）、core の `resolve_texture_view`、`plan_view`。
fn check_view_request<C: Capabilities + ?Sized>(
    caps: &C,
    desc: &TextureViewDescriptor,
    version_supported: bool,
    ensure_not_lost: impl FnOnce() -> Result<(), ContractError>,
    issued_source: impl FnOnce() -> Result<(TextureDescriptor<'static>, vk::Format), ContractError>,
) -> Result<ViewSpec, ContractError> {
    if !version_supported {
        return Err(unsupported(VIEW_OP));
    }
    ensure_not_lost()?;
    let (source, format) = issued_source()?;
    let recorded = RecordedUsage {
        device: caps,
        usage: source.usage,
    };
    let view = resolve_texture_view(&source, desc, &recorded)?;
    plan_view(&source, format, &view)
}

/// 照らし終えた内容の型の置き場。欄をこの module に閉じ、`CheckedTexture` の値を `new` だけが作れるようにする。
mod checked {
    use fandhe_silicon_core::error::ContractError;

    use super::{TextureCalls, TextureSpec, check_texture_limits};

    /// `check_texture_limits` を通った、作る image の内容。`create_image` はこの値だけを受けるので、照らす前に
    /// image を作る経路は無い。
    pub(super) struct CheckedTexture(TextureSpec);

    impl CheckedTexture {
        /// 形式と用途の組を問い合わせて照らし、通ったときだけ値を返す。
        pub(super) fn new(
            calls: &impl TextureCalls,
            spec: TextureSpec,
        ) -> Result<Self, ContractError> {
            check_texture_limits(&spec, calls.format_properties(&spec))?;
            Ok(Self(spec))
        }

        /// 照らし終えた内容。
        pub(super) fn spec(&self) -> &TextureSpec {
            &self.0
        }
    }
}

/// テクスチャの作成と解放が使う下位の呼び出し。実物は `VulkanTextureCalls`、試験は記録するだけの値。
trait TextureCalls {
    /// 形式と用途の組で作れる `OPTIMAL` の image の上限を読む。
    fn format_properties(
        &self,
        spec: &TextureSpec,
    ) -> Result<vk::ImageFormatProperties, vk::Result>;
    /// 照らし終えた内容の image を作る。
    fn create_image(&self, checked: &CheckedTexture) -> Result<vk::Image, vk::Result>;
    /// 作った image の要るメモリを読む。
    fn memory_requirements(&self, image: vk::Image) -> vk::MemoryRequirements;
    /// image に使う専用のメモリを確保する。
    fn allocate_memory(
        &self,
        image: vk::Image,
        size: u64,
        memory_type_index: u32,
    ) -> Result<vk::DeviceMemory, vk::Result>;
    /// image にメモリの先頭から結び付ける。
    fn bind_memory(&self, image: vk::Image, memory: vk::DeviceMemory) -> Result<(), vk::Result>;
    /// image を壊す。
    fn destroy_image(&self, image: vk::Image);
    /// メモリを解放する。
    fn free_memory(&self, memory: vk::DeviceMemory);
}

/// 作り終えた分を、image・メモリの順に 1 回ずつ解放する。
fn release_texture_parts(
    calls: &impl TextureCalls,
    image: vk::Image,
    memory: Option<vk::DeviceMemory>,
) {
    calls.destroy_image(image);
    if let Some(memory) = memory {
        calls.free_memory(memory);
    }
}

/// テクスチャ 1 つの native の資源を、持ち主の値を消費して解放する。
fn destroy_raw_texture(calls: &impl TextureCalls, raw: RawTexture) {
    release_texture_parts(calls, raw.image, Some(raw.memory));
}

/// テクスチャを 1 つ作る。順は、image・要るメモリ・メモリ型の選び・確保数の照らし・確保・結び付け。
///
/// 途中で失敗したら、作り終えた分を解放してから返す。合うメモリ型が無いとき（大きさが上限を超えるときを含む）と
/// `admit` が偽のときは、`vkAllocateMemory` を呼ばずに `AllocationFailed`。
fn create_raw_texture(
    calls: &impl TextureCalls,
    memory: MemoryTable<'_>,
    checked: &CheckedTexture,
    bytes: u64,
    admit: impl FnOnce() -> bool,
) -> Result<RawTexture, ContractError> {
    let exhausted = || ContractError::AllocationFailed {
        requested_bytes: bytes,
    };
    let image = calls
        .create_image(checked)
        .map_err(|e| failure("create_image", e, bytes))?;
    let requirements = calls.memory_requirements(image);
    let Ok(index) = memory.select(
        vk::MemoryPropertyFlags::DEVICE_LOCAL,
        requirements.size,
        requirements.memory_type_bits,
    ) else {
        release_texture_parts(calls, image, None);
        return Err(exhausted());
    };
    if !admit() {
        release_texture_parts(calls, image, None);
        return Err(exhausted());
    }
    let allocated = match calls.allocate_memory(image, requirements.size, index) {
        Ok(allocated) => allocated,
        Err(e) => {
            release_texture_parts(calls, image, None);
            return Err(failure("allocate_memory", e, bytes));
        }
    };
    match calls.bind_memory(image, allocated) {
        Ok(()) => Ok(RawTexture {
            image,
            memory: allocated,
        }),
        Err(e) => {
            release_texture_parts(calls, image, Some(allocated));
            Err(failure("bind_image_memory", e, bytes))
        }
    }
}

/// 作成の前の照らしを全部行う。何も作らず、表も錠も触らない。
///
/// 順は、`ensure_not_lost`、core の記述子の検査、`plan_texture`、下位の呼び出しの有無（`calls` が `None` なら
/// `DeviceUnavailable`）、形式と用途の組の上限、バイト数の計算。
fn check_texture_request<'a, C: TextureCalls>(
    calls: Option<&'a C>,
    max_texture_size: u32,
    desc: &TextureDescriptor<'_>,
    depth_stencil: Option<&DepthStencilChoices>,
    ensure_not_lost: impl FnOnce() -> Result<(), ContractError>,
) -> Result<(&'a C, CheckedTexture, u64), ContractError> {
    ensure_not_lost()?;
    validate_texture_descriptor(
        desc,
        max_texture_size,
        max_texture_size,
        max_texture_size,
        u32::MAX,
    )?;
    let spec = plan_texture(desc, depth_stencil)?;
    let calls = calls
        .ok_or_else(|| ContractError::DeviceUnavailable(format!("{OP}: device is not open")))?;
    let checked = CheckedTexture::new(calls, spec)?;
    let bytes = checked.spec().requested_bytes()?;
    Ok((calls, checked, bytes))
}

/// テクスチャを作って表に入れ、識別子を返す。バッファの表の錠の中で呼ぶ。
///
/// 識別子が尽きているときは、下位の作成を呼ばずに `AllocationFailed`。識別子は作れたときだけ進める。
fn create_and_register(
    calls: &impl TextureCalls,
    memory: MemoryTable<'_>,
    checked: &CheckedTexture,
    bytes: u64,
    buffers: &mut Buffers,
    generation: u64,
    admit: impl FnOnce(&mut Buffers) -> bool,
) -> Result<u64, ContractError> {
    let id = buffers
        .textures
        .next_id()
        .ok_or(ContractError::AllocationFailed {
            requested_bytes: bytes,
        })?;
    let raw = create_raw_texture(calls, memory, checked, bytes, || admit(buffers))?;
    let spec = checked.spec();
    buffers.textures.last_id = id;
    buffers.textures.map.insert(
        id,
        TextureEntry {
            raw,
            generation,
            source: spec.source.clone(),
            format: spec.format,
        },
    );
    Ok(id)
}

/// `device_id` の device の表から、handle のテクスチャを外して返す。解放は呼び出し側が行う。
///
/// 別の device の handle と、払い出しの世代と識別子の組が表に無い handle は、表を変えずに `None`。
fn take_texture(
    table: &mut TextureTable,
    device_id: u64,
    texture: &TextureHandle,
) -> Option<RawTexture> {
    if texture.__backend_device_id() != device_id {
        return None;
    }
    remove_issued(
        &mut table.map,
        texture.__backend_id(),
        texture.__backend_generation(),
        |entry| entry.generation,
    )
    .map(|entry| entry.raw)
}

/// 作る image の値。tiling は `OPTIMAL`、共有は `EXCLUSIVE`、初めの配置は `UNDEFINED`。旗と `pNext` は無い。
fn image_create_info(spec: &TextureSpec) -> vk::ImageCreateInfo<'static> {
    vk::ImageCreateInfo::default()
        .flags(IMAGE_FLAGS)
        .image_type(spec.image_type)
        .format(spec.format)
        .extent(spec.extent)
        .mip_levels(spec.mip_levels)
        .array_layers(spec.array_layers)
        .samples(spec.samples)
        .tiling(IMAGE_TILING)
        .usage(spec.usage)
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .initial_layout(vk::ImageLayout::UNDEFINED)
}

/// image の並べ方。上限の問合せと `image_create_info` の両方が使う。
const IMAGE_TILING: vk::ImageTiling = vk::ImageTiling::OPTIMAL;
/// image の作成の旗（無し）。上限の問合せと `image_create_info` の両方が使う。
const IMAGE_FLAGS: vk::ImageCreateFlags = vk::ImageCreateFlags::empty();

/// `TextureCalls` の実物。`VulkanDevice` が持つ instance・物理 device・device を借りる。
struct VulkanTextureCalls<'a> {
    instance: &'a ash::Instance,
    physical: vk::PhysicalDevice,
    device: &'a ash::Device,
}

impl TextureCalls for VulkanTextureCalls<'_> {
    fn format_properties(
        &self,
        spec: &TextureSpec,
    ) -> Result<vk::ImageFormatProperties, vk::Result> {
        // SAFETY: `instance` は生きている instance、`physical` はその instance が列挙した物理 device。形式は `FORMATS` の値か、`open_device` が device の表に記録した深度・ステンシルの形式で、
        // 種類・用途は `plan_texture` が記述子から作った 1.0 core の値で、用途は空でなく、作成の旗は無い。出力は ash が用意する局所の値で、
        // 失敗のときは読まれない。
        unsafe {
            self.instance.get_physical_device_image_format_properties(
                self.physical,
                spec.format,
                spec.image_type,
                IMAGE_TILING,
                spec.usage,
                IMAGE_FLAGS,
            )
        }
    }

    fn create_image(&self, checked: &CheckedTexture) -> Result<vk::Image, vk::Result> {
        let info = image_create_info(checked.spec());
        // SAFETY: `device` は生きている device。`info` は呼び出しの間だけ生きる局所の値で、`pNext` は無い。値は
        // `CheckedTexture` を通ったもの（形式は `FORMATS` か device の記録から来る）で、`format_properties` が同じ形式・種類・並べ方・用途・旗で問い合わせた組の答えの
        // 中（各軸・層数・mip の段数が上限以下で、要るサンプル数が `sampleCounts` にある）にある。共有は `EXCLUSIVE`、
        // 初めの配置は `UNDEFINED`。
        unsafe { self.device.create_image(&info, None) }
    }

    fn memory_requirements(&self, image: vk::Image) -> vk::MemoryRequirements {
        // SAFETY: `image` は直前にこの device から作った、破棄していない image。分かれた面を持たない形式で、旗も無い。
        unsafe { self.device.get_image_memory_requirements(image) }
    }

    fn allocate_memory(
        &self,
        image: vk::Image,
        size: u64,
        memory_type_index: u32,
    ) -> Result<vk::DeviceMemory, vk::Result> {
        let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(size)
            .memory_type_index(memory_type_index)
            .push_next(&mut dedicated);
        // SAFETY: `device` は生きている device。`info` と `dedicated` は呼び出しの間だけ生きる局所の値で、`pNext` は
        // `VkMemoryDedicatedAllocateInfo`（1.1 core）の 1 つだけ。その `image` はこの device から作った、メモリを結び付けていない
        // image。`size` は image の要るメモリの大きさそのもの。メモリ型の添字は `MemoryTable::select` が選んだもので、1 回の確保の上限とその型のヒープの
        // 大きさの両方が `size` 以上あり、有効にしていない機能（`protectedMemory`・`deviceCoherentMemory`）の型ではない。
        // 生きている確保の数（`maxMemoryAllocationCount`）は、`create_raw_texture` が呼び出し側の `admit` に照らしてから呼ぶ。
        unsafe { self.device.allocate_memory(&info, None) }
    }

    fn bind_memory(&self, image: vk::Image, memory: vk::DeviceMemory) -> Result<(), vk::Result> {
        // SAFETY: `image` はメモリを結び付けていない image、`memory` はその image を指定した専用の確保で、要る大きさと、要るメモリ型の
        // ビットに含まれる型のメモリ。offset 0 は整列の要求を満たす。どちらもほかの呼び出しに見えていない。
        unsafe { self.device.bind_image_memory(image, memory, 0) }
    }

    fn destroy_image(&self, image: vk::Image) {
        // SAFETY: `image` はこの device から作ったもので、持ち主の値を消費して 1 回だけ渡される。view は作っておらず、
        // テクスチャを使う投入は無いので、GPU の処理は image を使っていない。結び付けたメモリより先に壊す。
        unsafe { self.device.destroy_image(image, None) }
    }

    fn free_memory(&self, memory: vk::DeviceMemory) {
        // SAFETY: `memory` はこの device から確保したもので、持ち主の値を消費して 1 回だけ渡される。結び付けた image は
        // 先に壊していて、マップはしていない。
        unsafe { self.device.free_memory(memory, None) }
    }
}

/// device の破棄で、表に残るテクスチャを全部解放する。`Native` が device を破棄する前に呼ぶ。
pub(super) fn destroy_all(
    instance: &ash::Instance,
    context: &TextureContext,
    device: &ash::Device,
    table: &mut TextureTable,
) {
    let calls = VulkanTextureCalls {
        instance,
        physical: context.physical,
        device,
    };
    for entry in std::mem::take(&mut table.map).into_values() {
        destroy_raw_texture(&calls, entry.raw);
    }
}

impl VulkanDevice {
    /// 開いている device の下位の呼び出しの口を返す。
    fn texture_calls(&self) -> Option<VulkanTextureCalls<'_>> {
        self.native
            .device
            .as_ref()
            .map(|device| VulkanTextureCalls {
                instance: &self.native.instance,
                physical: self.texture.physical,
                device,
            })
    }
}

/// テクスチャの作成と破棄を行う。`create_view` は引数を照らすだけで view を作らず、`destroy_view` は何もせず、
/// `create_sampler` は `sampler` module へ渡す。`create_external_texture` は `Unsupported` で、破棄は何もしない。
impl TextureOps for VulkanDevice {
    /// ロストの照らし、記述子の検査、作る形の照らし、形式と用途の組の上限の順に照らしてから、テクスチャを 1 つ作る。
    ///
    /// ロストの後は `DeviceLost`。core の検査のエラーはそのまま返す。作らない形と、形式と用途の組を作れない device は
    /// `Unsupported`、大きさ・層数・mip の段数が上限を超えれば `InvalidArgument`。メモリが確保できないとき・確保の数が
    /// 上限のとき・識別子が尽きたときは `AllocationFailed`（mip 0 の全部の層・サンプルのバイト数）。
    /// 下位の作成の失敗は、`allocate` と同じくロストの印を立てない。
    fn create_texture(&self, desc: &TextureDescriptor<'_>) -> Result<TextureHandle, ContractError> {
        if !self.texture.version_supported {
            return Err(unsupported(OP));
        }
        let calls = self.texture_calls();
        let (calls, checked, bytes) = check_texture_request(
            calls.as_ref(),
            self.limits.max_texture_size,
            desc,
            self.texture.depth_stencil.as_ref(),
            || {
                self.check_not_lost()?;
                self.release_finished();
                Ok(())
            },
        )?;
        let mut buffers = self.lock();
        let generation = self.current_generation();
        let id = create_and_register(
            calls,
            self.memory_table(),
            &checked,
            bytes,
            &mut buffers,
            generation,
            |buffers| self.admit_native_allocation(buffers, 0),
        )?;
        Ok(TextureHandle::__backend_new(generation, id, self.id, desc))
    }

    /// この device の表のテクスチャを外して、image・メモリを解放する。別の device の handle と表に無い handle は何もしない。
    /// ロストの後も解放する。
    fn destroy_texture(&self, texture: TextureHandle) {
        // 確保数の照らし（`admit_native_allocation`）が生きたメモリを数え落とさないよう、錠は解放の完了まで保持する。
        let mut buffers = self.lock();
        if let Some(raw) = take_texture(&mut buffers.textures, self.id, &texture)
            && let Some(calls) = self.texture_calls()
        {
            destroy_raw_texture(&calls, raw);
        }
    }

    /// 引数を照らし、最初に当たった 1 件を返す。どれにも当たらなくても view は作らず `Unsupported`。
    ///
    /// 順は、ロスト（`DeviceLost`）、別の device（`DeviceMismatch`）、表に無い・世代違い（`InvalidArgument`）、
    /// core の `resolve_texture_view`（そのエラーのまま）、image view へ写さない組（`Unsupported`）。判定は作成のときに
    /// 記録した値で行う。実効の版が 1.3 未満の device は、照らさずに `Unsupported`。
    fn create_view<'t>(
        &self,
        texture: &'t TextureHandle,
        desc: &TextureViewDescriptor,
    ) -> Result<TextureView<'t>, ContractError> {
        check_view_request(
            self,
            desc,
            self.texture.version_supported,
            || self.check_not_lost(),
            || self.lock().textures.issued_source(self.id, texture),
        )?;
        Err(unsupported(VIEW_OP))
    }

    fn destroy_view<'t>(&self, view: TextureView<'t>) {
        let _ = view;
    }

    fn create_external_texture<'v>(
        &self,
        _desc: &ExternalTextureDescriptor<'_>,
        _planes: &[&'v TextureView<'v>],
    ) -> Result<ExternalTexture<'v>, ContractError> {
        Err(ContractError::Unsupported {
            op: "create_external_texture",
            backend: BACKEND,
        })
    }

    fn destroy_external_texture(&self, texture: ExternalTexture<'_>) {
        let _ = texture;
    }

    fn create_sampler(&self, desc: &SamplerDescriptor<'_>) -> Result<SamplerHandle, ContractError> {
        self.create_sampler_impl(desc)
    }
}

/// 作成の鍵（`API_DEVICE_CREATE_TEXTURE`・`API_DEVICE_CREATE_SAMPLER`）と、拡大と縮小で違うフィルタの鍵（`SAMPLER_SEPARATE_MIN_MAG_FILTER`）の値。捕捉と実効の版 1.3 以上が成り立てば `S2`、なければ `S0`。理由・根拠は無い。
pub(super) fn create_texture_query(
    captured: bool,
) -> fandhe_silicon_core::capability::CapabilityQuery {
    use fandhe_silicon_core::capability::{CapabilityLevel, CapabilityQuery};
    CapabilityQuery {
        level: if captured {
            CapabilityLevel::S2
        } else {
            CapabilityLevel::S0
        },
        unsupported_reason: None,
        evidence: None,
    }
}

/// 描画先の用途・一時的な描画先の用途・マルチサンプルのテクスチャの 3 つの鍵の値。ほかの鍵は `None`。
///
/// `version_1_3` は、捕捉した実効の版が 1.3 以上か（`create_texture` の門と同じ）。捕捉が無ければ `S0`。
/// 描画先の用途と 4 サンプルは 1.0 core のどの device も持つので、版だけで決める。一時的な描画先は `create_texture` が
/// 作らないので、常に `Unsupported`。device のプロファイルは見ない。
pub(super) fn texture_kind_query(
    version_1_3: Option<bool>,
    feature: fandhe_silicon_core::capability::FeatureId,
) -> Option<fandhe_silicon_core::capability::CapabilityQuery> {
    use fandhe_silicon_core::capability::{CapabilityEvidence, CapabilityLevel, CapabilityQuery};
    use fandhe_silicon_core::error::UnsupportedReason;
    use fandhe_silicon_core::texture::{
        TEXTURE_MULTISAMPLE, TEXTURE_RENDER_ATTACHMENT, TEXTURE_TRANSIENT_ATTACHMENT,
    };
    let created = if feature == TEXTURE_RENDER_ATTACHMENT || feature == TEXTURE_MULTISAMPLE {
        true
    } else if feature == TEXTURE_TRANSIENT_ATTACHMENT {
        false
    } else {
        return None;
    };
    let evidence = Some(CapabilityEvidence::RuntimeApi);
    Some(match version_1_3 {
        None => CapabilityQuery {
            level: CapabilityLevel::S0,
            unsupported_reason: None,
            evidence: None,
        },
        Some(true) if created => CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence,
        },
        Some(_) => CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            evidence: evidence.filter(|_| created),
        },
    })
}

/// コピーの指定から写した、Vulkan のコピーの指定の値。
#[derive(Clone, Copy, PartialEq, Eq)]
// 記録の操作から呼ばれる値。非試験のビルドには呼ぶ側が無いので dead_code を許す。
#[cfg_attr(not(test), allow(dead_code))]
pub(super) struct VulkanCopyLocation {
    /// mip の段。
    pub(super) mip_level: u32,
    /// 始まりの層。1 次元・2 次元は原点の z、3 次元は 0。
    pub(super) base_array_layer: u32,
    /// texel の位置。3 次元は z に原点の z が入り、1 次元・2 次元は z が 0。
    pub(super) offset: vk::Offset3D,
}

impl std::fmt::Debug for VulkanCopyLocation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VulkanCopyLocation")
            .field("mip_level", &self.mip_level)
            .field("base_array_layer", &self.base_array_layer)
            .field("offset", &(self.offset.x, self.offset.y, self.offset.z))
            .finish()
    }
}

/// コピーの失敗の値に載せる操作の名前。
#[cfg_attr(not(test), allow(dead_code))]
const COPY_OP: &str = "texture_copy_location";

/// mip の段の 1 辺の大きさ（最小 1）。32 以上の段でも panic しない。
#[cfg_attr(not(test), allow(dead_code))]
fn mip_extent(extent: u32, mip_level: u32) -> u32 {
    extent.checked_shr(mip_level).unwrap_or(0).max(1)
}

/// コピーの指定（ハンドル・mip の段・原点）を Vulkan の mip・層・offset へ写す。記述子だけで決まり、device には触れない。
///
/// 照らす順は mip の段、原点の z、原点の x・y、`i32` への変換で、外れたら `InvalidArgument`。
#[cfg_attr(not(test), allow(dead_code))]
fn texture_copy_location(
    texture: &TextureHandle,
    mip_level: u32,
    origin: TextureOrigin,
) -> Result<VulkanCopyLocation, ContractError> {
    let out_of_range = |field: &str, value: u32, limit: u32| {
        ContractError::InvalidArgument(format!(
            "{COPY_OP}: {field} {value} is out of range (limit {limit})"
        ))
    };
    let overflow = |field: &str, value: u32| {
        ContractError::InvalidArgument(format!("{COPY_OP}: {field} {value} does not fit in i32"))
    };
    let mips = texture.mip_level_count();
    if mip_level >= mips {
        return Err(out_of_range("mip_level", mip_level, mips));
    }
    let is_3d = texture.dimension() == TextureDimension::D3;
    let depth = texture.depth_or_array_layers();
    let z_limit = if is_3d {
        mip_extent(depth, mip_level)
    } else {
        depth
    };
    if origin.z >= z_limit {
        return Err(out_of_range("origin.z", origin.z, z_limit));
    }
    let width = mip_extent(texture.width(), mip_level);
    if origin.x >= width {
        return Err(out_of_range("origin.x", origin.x, width));
    }
    let height = if texture.dimension() == TextureDimension::D1 {
        1
    } else {
        mip_extent(texture.height(), mip_level)
    };
    if origin.y >= height {
        return Err(out_of_range("origin.y", origin.y, height));
    }
    let x = i32::try_from(origin.x).map_err(|_| overflow("origin.x", origin.x))?;
    let y = i32::try_from(origin.y).map_err(|_| overflow("origin.y", origin.y))?;
    let (base_array_layer, z) = if is_3d {
        let z = i32::try_from(origin.z).map_err(|_| overflow("origin.z", origin.z))?;
        (0, z)
    } else {
        (origin.z, 0)
    };
    Ok(VulkanCopyLocation {
        mip_level,
        base_array_layer,
        offset: vk::Offset3D { x, y, z },
    })
}

/// コピーの指定のハンドルを照らす。別の device は表を引かずに `DeviceMismatch`、表に無いものは `InvalidArgument`。
#[cfg_attr(not(test), allow(dead_code))]
fn resolve_texture_copy(
    handle_device_id: u64,
    own_device_id: u64,
    id: u64,
    contains: impl FnOnce(u64) -> bool,
) -> Result<(), ContractError> {
    if handle_device_id != own_device_id {
        return Err(ContractError::DeviceMismatch);
    }
    if !contains(id) {
        return Err(ContractError::InvalidArgument(format!(
            "{COPY_OP}: texture {id} is not in the device table"
        )));
    }
    Ok(())
}

impl VulkanDevice {
    /// コピーの指定を照らして Vulkan の mip・層・offset へ写す。
    ///
    /// 照らす順は、ロスト（`DeviceLost`）、別の device（`DeviceMismatch`）、表に無い・世代違い
    /// （`InvalidArgument`）、`texture_copy_location` の範囲の照らし。表は変えない。ロスト確認（未回収の投入があれば `vkGetFenceStatus`）のほかに Vulkan の関数は呼ばない。
    // 記録の操作から呼ぶ口。非試験のビルドには呼ぶ側が無い。
    #[cfg_attr(not(test), allow(dead_code))]
    fn texture_copy_location(
        &self,
        spec: &TextureCopySpec<&TextureHandle>,
    ) -> Result<VulkanCopyLocation, ContractError> {
        self.check_not_lost()?;
        let texture = spec.texture;
        {
            let buffers = self.lock();
            resolve_texture_copy(
                texture.__backend_device_id(),
                self.id,
                texture.__backend_id(),
                |id| {
                    buffers
                        .textures
                        .contains_issued(id, texture.__backend_generation())
                },
            )?;
        }
        texture_copy_location(texture, spec.mip_level, spec.origin)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use ash::vk::Handle;
    use fandhe_silicon_core::capability::{API_DEVICE_CREATE_TEXTURE, CapabilityLevel};
    use fandhe_silicon_core::texture::TextureExtent;

    use super::super::{CapabilitySnapshot, vulkan_capability_of};
    use super::*;

    /// ash の型は `Debug` を持たないので、`==` で比べる `assert_eq!`。
    macro_rules! assert_eq {
        ($a:expr, $b:expr $(,)?) => {
            assert!($a == $b)
        };
    }

    /// 呼ばれた下位の呼び出しの名前を記録し、指定の呼び出しに結果コードを差し込む。
    pub(super) struct Recorder {
        calls: RefCell<Vec<&'static str>>,
        formats: RefCell<Vec<vk::Format>>,
        properties: Result<vk::ImageFormatProperties, vk::Result>,
        fail: Option<(&'static str, vk::Result)>,
        requirements: vk::MemoryRequirements,
        next_handle: Cell<u64>,
    }

    fn big_properties() -> vk::ImageFormatProperties {
        vk::ImageFormatProperties {
            max_extent: vk::Extent3D {
                width: 16384,
                height: 16384,
                depth: 2048,
            },
            max_mip_levels: 15,
            max_array_layers: 2048,
            sample_counts: vk::SampleCountFlags::TYPE_1 | vk::SampleCountFlags::TYPE_4,
            max_resource_size: u64::MAX,
        }
    }

    impl Recorder {
        pub(super) fn new() -> Self {
            Self {
                calls: RefCell::default(),
                formats: RefCell::default(),
                properties: Ok(big_properties()),
                fail: None,
                requirements: vk::MemoryRequirements {
                    size: 4096,
                    alignment: 256,
                    memory_type_bits: 1,
                },
                next_handle: Cell::new(1),
            }
        }

        fn failing(call: &'static str, result: vk::Result) -> Self {
            Self {
                fail: Some((call, result)),
                ..Self::new()
            }
        }

        fn names(&self) -> Vec<&'static str> {
            self.calls.borrow().clone()
        }

        fn note(&self, name: &'static str) -> Result<(), vk::Result> {
            self.calls.borrow_mut().push(name);
            match self.fail {
                Some((call, result)) if call == name => Err(result),
                _ => Ok(()),
            }
        }

        fn fresh(&self) -> u64 {
            let value = self.next_handle.get();
            self.next_handle.set(value + 1);
            value
        }
    }

    impl TextureCalls for Recorder {
        fn format_properties(
            &self,
            spec: &TextureSpec,
        ) -> Result<vk::ImageFormatProperties, vk::Result> {
            self.formats.borrow_mut().push(spec.format);
            self.calls.borrow_mut().push("format_properties");
            self.properties
        }
        fn create_image(&self, checked: &CheckedTexture) -> Result<vk::Image, vk::Result> {
            self.formats.borrow_mut().push(checked.spec().format);
            self.note("create_image")?;
            Ok(vk::Image::from_raw(self.fresh()))
        }
        fn memory_requirements(&self, _image: vk::Image) -> vk::MemoryRequirements {
            self.calls.borrow_mut().push("memory_requirements");
            self.requirements
        }
        fn allocate_memory(
            &self,
            _i: vk::Image,
            _s: u64,
            _t: u32,
        ) -> Result<vk::DeviceMemory, vk::Result> {
            self.note("allocate_memory")?;
            Ok(vk::DeviceMemory::from_raw(self.fresh()))
        }
        fn bind_memory(&self, _i: vk::Image, _m: vk::DeviceMemory) -> Result<(), vk::Result> {
            self.note("bind_memory")
        }
        fn destroy_image(&self, _image: vk::Image) {
            self.calls.borrow_mut().push("destroy_image");
        }
        fn free_memory(&self, _memory: vk::DeviceMemory) {
            self.calls.borrow_mut().push("free_memory");
        }
    }

    const TYPES: [vk::MemoryType; 1] = [vk::MemoryType {
        property_flags: vk::MemoryPropertyFlags::DEVICE_LOCAL,
        heap_index: 0,
    }];
    const HEAPS: [u64; 1] = [1 << 30];

    pub(super) fn memory() -> MemoryTable<'static> {
        MemoryTable {
            types: &TYPES,
            heap_sizes: &HEAPS,
            max_allocation_size: 1 << 30,
        }
    }

    const MAX: u32 = 16384;

    fn desc(
        dimension: TextureDimension,
        w: u32,
        h: u32,
        d: u32,
        format: TextureFormat,
        usage: TextureUsage,
    ) -> TextureDescriptor<'static> {
        TextureDescriptor::new(
            dimension,
            TextureExtent {
                width: w,
                height: h,
                depth_or_array_layers: d,
            },
            format,
            usage,
        )
    }

    pub(super) fn d2(format: TextureFormat, usage: TextureUsage) -> TextureDescriptor<'static> {
        desc(TextureDimension::D2, 8, 8, 1, format, usage)
    }

    pub(super) fn request(
        calls: &Recorder,
        d: &TextureDescriptor<'_>,
    ) -> Result<(CheckedTexture, u64), ContractError> {
        request_with(calls, d, None)
    }

    pub(super) fn request_with(
        calls: &Recorder,
        d: &TextureDescriptor<'_>,
        depth_stencil: Option<&DepthStencilChoices>,
    ) -> Result<(CheckedTexture, u64), ContractError> {
        check_texture_request(Some(calls), MAX, d, depth_stencil, || Ok(())).map(|(_, c, b)| (c, b))
    }

    /// `holders` の形式だけが `DEPTH_STENCIL_ATTACHMENT` を持つと捕捉した記録。
    pub(super) fn choices(holders: &[vk::Format]) -> DepthStencilChoices {
        format_query::capture_format_features(
            vk::API_VERSION_1_1,
            vk::API_VERSION_1_1,
            format_query::captured_formats(),
            |f| {
                if holders.contains(&f) {
                    vk::FormatFeatureFlags::DEPTH_STENCIL_ATTACHMENT
                } else {
                    vk::FormatFeatureFlags::empty()
                }
            },
        )
        .expect("captured")
        .depth_stencil()
    }

    /// 深度・ステンシルの候補を捕捉していない記録。
    fn not_captured() -> DepthStencilChoices {
        format_query::capture_format_features(
            vk::API_VERSION_1_1,
            vk::API_VERSION_1_1,
            format_query::table_formats(),
            |_| vk::FormatFeatureFlags::empty(),
        )
        .expect("captured")
        .depth_stencil()
    }

    fn assert_unsupported(err: ContractError) {
        assert!(
            matches!(
                err,
                ContractError::Unsupported {
                    op: "create_texture",
                    backend: BACKEND
                }
            ),
            "{err:?}"
        );
    }

    #[test]
    fn untouched_shapes_are_unsupported_and_call_nothing() {
        // TEX-21
        let ms = |count| {
            let mut d = d2(TextureFormat::Rgba8Unorm, TextureUsage::RENDER_ATTACHMENT);
            d.sample_count = count;
            d
        };
        let mut layered = ms(4);
        layered.size.depth_or_array_layers = 2;
        let mut views = d2(TextureFormat::Rgba8Unorm, TextureUsage::TEXTURE_BINDING);
        let srgb = [TextureFormat::Rgba8UnormSrgb];
        views.view_formats = &srgb;
        let cases = [
            d2(TextureFormat::Stencil8, TextureUsage::COPY_DST),
            d2(TextureFormat::Depth24Plus, TextureUsage::COPY_DST),
            d2(TextureFormat::Depth24PlusStencil8, TextureUsage::COPY_DST),
            d2(TextureFormat::R16Unorm, TextureUsage::COPY_DST),
            d2(
                TextureFormat::Rgba8Unorm,
                TextureUsage::TRANSIENT_ATTACHMENT | TextureUsage::RENDER_ATTACHMENT,
            ),
            d2(TextureFormat::R32Uint, TextureUsage::STORAGE_ATOMIC),
            views,
            ms(2),
            ms(8),
            layered,
        ];
        for case in &cases {
            let calls = Recorder::new();
            let err = request(&calls, case).err().expect("must be rejected");
            let core_error = matches!(err, ContractError::InvalidArgument(_));
            // core の検査が先に拒むものは InvalidArgument、それ以外は Unsupported。どちらも下位を呼ばない。
            if !core_error {
                assert_unsupported(err);
            }
            assert!(calls.names().is_empty(), "{:?}", calls.names());
        }
    }

    #[test]
    fn stencil_and_depth_formats_outside_the_table_are_unsupported() {
        for format in [
            TextureFormat::Stencil8,
            TextureFormat::Depth24Plus,
            TextureFormat::Depth24PlusStencil8,
            TextureFormat::R16Unorm,
        ] {
            assert_unsupported(
                plan_texture(&d2(format, TextureUsage::COPY_DST), None)
                    .expect_err("outside the table"),
            );
        }
        assert_unsupported(
            plan_texture(
                &d2(
                    TextureFormat::Rgba8Unorm,
                    TextureUsage::TRANSIENT_ATTACHMENT | TextureUsage::RENDER_ATTACHMENT,
                ),
                None,
            )
            .expect_err("transient"),
        );
        assert_unsupported(
            plan_texture(
                &d2(TextureFormat::R32Uint, TextureUsage::STORAGE_ATOMIC),
                None,
            )
            .expect_err("atomic"),
        );
        let mut views = d2(TextureFormat::Rgba8Unorm, TextureUsage::TEXTURE_BINDING);
        let srgb = [TextureFormat::Rgba8UnormSrgb];
        views.view_formats = &srgb;
        assert_unsupported(plan_texture(&views, None).expect_err("view formats"));
        for count in [2, 8] {
            let mut d = d2(TextureFormat::Rgba8Unorm, TextureUsage::RENDER_ATTACHMENT);
            d.sample_count = count;
            assert_unsupported(plan_texture(&d, None).expect_err("sample count"));
        }
        let mut d = d2(TextureFormat::Rgba8Unorm, TextureUsage::RENDER_ATTACHMENT);
        d.sample_count = 4;
        d.size.depth_or_array_layers = 2;
        assert_unsupported(plan_texture(&d, None).expect_err("layered multisample"));
        d.size.depth_or_array_layers = 1;
        assert_eq!(
            plan_texture(&d, None).unwrap().samples,
            vk::SampleCountFlags::TYPE_4
        );
    }

    const SUBSTITUTED_FORMATS: [TextureFormat; 3] = [
        TextureFormat::Stencil8,
        TextureFormat::Depth24Plus,
        TextureFormat::Depth24PlusStencil8,
    ];

    #[test]
    fn substituted_formats_use_the_recorded_format() {
        // TEX-21
        let cases = [
            (TextureFormat::Stencil8, vk::Format::S8_UINT, 1),
            (TextureFormat::Stencil8, vk::Format::D24_UNORM_S8_UINT, 4),
            (TextureFormat::Stencil8, vk::Format::D32_SFLOAT_S8_UINT, 8),
            (
                TextureFormat::Depth24Plus,
                vk::Format::X8_D24_UNORM_PACK32,
                4,
            ),
            (TextureFormat::Depth24Plus, vk::Format::D32_SFLOAT, 4),
            (
                TextureFormat::Depth24PlusStencil8,
                vk::Format::D24_UNORM_S8_UINT,
                4,
            ),
            (
                TextureFormat::Depth24PlusStencil8,
                vk::Format::D32_SFLOAT_S8_UINT,
                8,
            ),
        ];
        for (format, holder, bytes) in cases {
            let recorded = choices(&[holder]);
            let calls = Recorder::new();
            let d = d2(format, TextureUsage::COPY_DST);
            let (checked, requested) = request_with(&calls, &d, Some(&recorded)).unwrap();
            assert_eq!(requested, 8 * 8 * bytes);
            assert_eq!(checked.spec().texel_bytes, bytes);
            let memory = memory();
            let mut buffers = Buffers::default();
            create_and_register(&calls, memory, &checked, requested, &mut buffers, 1, |_| {
                true
            })
            .unwrap();
            assert_eq!(calls.formats.borrow().clone(), vec![holder, holder]);
        }
    }

    #[test]
    fn substituted_formats_without_a_record_are_unsupported_and_call_nothing() {
        // TEX-21
        let records = [None, Some(choices(&[])), Some(not_captured())];
        for record in &records {
            for format in SUBSTITUTED_FORMATS {
                let calls = Recorder::new();
                let d = d2(format, TextureUsage::COPY_DST);
                assert_unsupported(request_with(&calls, &d, record.as_ref()).err().unwrap());
                assert!(calls.names().is_empty(), "{:?}", calls.names());
            }
        }
    }

    #[test]
    fn depth32_float_stencil8_stays_unsupported() {
        // TEX-21
        let recorded = choices(&[vk::Format::D32_SFLOAT_S8_UINT]);
        let calls = Recorder::new();
        let d = d2(TextureFormat::Depth32FloatStencil8, TextureUsage::COPY_DST);
        assert_unsupported(request_with(&calls, &d, Some(&recorded)).err().unwrap());
        assert!(calls.names().is_empty());
    }

    #[test]
    fn table_formats_ignore_the_record() {
        // TEX-22
        let all: Vec<vk::Format> = format_query::captured_formats().collect();
        let records = [None, Some(choices(&[])), Some(choices(&all))];
        for (format, vk_format, bytes) in FORMATS {
            for record in &records {
                assert_eq!(
                    texture_format_of(format, record.as_ref()),
                    Some((vk_format, bytes))
                );
            }
        }
    }

    #[test]
    fn substituted_bytes_follow_the_selected_format_and_reject_overflow() {
        // TEX-23
        let recorded = choices(&[vk::Format::D32_SFLOAT_S8_UINT]);
        let mut d = d2(TextureFormat::Stencil8, TextureUsage::COPY_DST);
        let mut spec = plan_texture(&d, Some(&recorded)).unwrap();
        assert_eq!(spec.texel_bytes, 8);
        spec.extent.width = u32::MAX;
        spec.extent.height = u32::MAX;
        spec.extent.depth = u32::MAX;
        spec.array_layers = u32::MAX;
        spec.samples = vk::SampleCountFlags::TYPE_4;
        assert!(matches!(
            spec.requested_bytes(),
            Err(ContractError::InvalidArgument(_))
        ));
        d.format = TextureFormat::Depth24Plus;
        let recorded = choices(&[vk::Format::D32_SFLOAT]);
        let plan = plan_texture(&d, Some(&recorded)).unwrap();
        assert_eq!(plan.format, vk::Format::D32_SFLOAT);
        assert_eq!(plan.texel_bytes, 4);
    }

    #[test]
    fn depth_stencil_render_attachment_maps_to_depth_stencil_usage() {
        // TEX-21
        let all: Vec<vk::Format> = format_query::captured_formats().collect();
        let recorded = choices(&all);
        for format in [
            TextureFormat::Stencil8,
            TextureFormat::Depth24Plus,
            TextureFormat::Depth24PlusStencil8,
            TextureFormat::Depth16Unorm,
        ] {
            let d = d2(format, TextureUsage::RENDER_ATTACHMENT);
            let usage = plan_texture(&d, Some(&recorded)).unwrap().usage;
            assert_eq!(usage, vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT);
        }
        let d = d2(TextureFormat::Rgba8Unorm, TextureUsage::RENDER_ATTACHMENT);
        let usage = plan_texture(&d, Some(&recorded)).unwrap().usage;
        assert_eq!(usage, vk::ImageUsageFlags::COLOR_ATTACHMENT);
    }

    #[test]
    fn table_formats_render_attachment_usage_follows_depth_aspect() {
        // TEX-21: 表の全形式で、深度の面を持つことと深度・ステンシルの形式であることが一致する
        let all: Vec<vk::Format> = format_query::captured_formats().collect();
        let recorded = choices(&all);
        for (format, _, _) in FORMATS {
            assert_eq!(format.is_depth_stencil_format(), format.has_depth_aspect());
            let d = d2(format, TextureUsage::RENDER_ATTACHMENT);
            let usage = plan_texture(&d, Some(&recorded)).unwrap().usage;
            let expected = if format.has_depth_aspect() {
                vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT
            } else {
                vk::ImageUsageFlags::COLOR_ATTACHMENT
            };
            assert_eq!(usage, expected);
        }
    }

    #[test]
    fn core_validation_errors_pass_through_without_calls() {
        let calls = Recorder::new();
        let empty = d2(TextureFormat::Rgba8Unorm, TextureUsage::empty());
        let err = request(&calls, &empty).err().unwrap();
        assert!(matches!(err, ContractError::InvalidArgument(_)));
        let wide = desc(
            TextureDimension::D2,
            MAX + 1,
            1,
            1,
            TextureFormat::Rgba8Unorm,
            TextureUsage::COPY_DST,
        );
        let err = request(&calls, &wide).err().unwrap();
        assert!(matches!(err, ContractError::InvalidArgument(_)));
        assert!(calls.names().is_empty());
    }

    #[test]
    fn lost_device_is_reported_before_anything() {
        let calls = Recorder::new();
        let d = d2(TextureFormat::Rgba8Unorm, TextureUsage::COPY_DST);
        let lost = || Err(ContractError::DeviceLost { generation: 3 });
        let err = check_texture_request(Some(&calls), MAX, &d, None, lost)
            .err()
            .unwrap();
        assert!(matches!(err, ContractError::DeviceLost { generation: 3 }));
        assert!(calls.names().is_empty());
    }

    #[test]
    fn missing_device_is_unavailable_before_the_query() {
        let d = d2(TextureFormat::Rgba8Unorm, TextureUsage::COPY_DST);
        let err = check_texture_request::<Recorder>(None, MAX, &d, None, || Ok(()))
            .err()
            .unwrap();
        assert!(matches!(err, ContractError::DeviceUnavailable(_)));
    }

    #[test]
    fn format_query_answers_map_to_the_failure_kinds() {
        let d = d2(TextureFormat::Rgba8Unorm, TextureUsage::COPY_DST);
        let mut calls = Recorder::new();
        calls.properties = Err(vk::Result::ERROR_FORMAT_NOT_SUPPORTED);
        assert_unsupported(request(&calls, &d).err().unwrap());
        for code in [
            vk::Result::ERROR_INITIALIZATION_FAILED,
            vk::Result::ERROR_OUT_OF_HOST_MEMORY,
            vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
        ] {
            calls.properties = Err(code);
            assert!(matches!(
                request(&calls, &d).err().unwrap(),
                ContractError::BackendFailure {
                    op: "create_texture",
                    ..
                }
            ));
        }
        for edit in [
            (|p: &mut vk::ImageFormatProperties| p.max_mip_levels = 0) as fn(&mut _),
            |p| p.max_array_layers = 0,
            |p| p.max_extent.width = 0,
            |p| p.max_extent.height = 0,
            |p| p.max_extent.depth = 0,
            |p| p.sample_counts = vk::SampleCountFlags::TYPE_4,
        ] {
            let mut p = big_properties();
            edit(&mut p);
            calls.properties = Ok(p);
            assert_unsupported(request(&calls, &d).err().unwrap());
        }
        assert!(!calls.names().contains(&"create_image"));
    }

    #[test]
    fn limits_above_the_answer_are_invalid_and_the_limit_itself_passes() {
        let mut calls = Recorder::new();
        let mut p = big_properties();
        p.max_extent = vk::Extent3D {
            width: 8,
            height: 8,
            depth: 4,
        };
        p.max_array_layers = 3;
        p.max_mip_levels = 2;
        calls.properties = Ok(p);
        let ok = |w, h, dim, layers, mips| {
            let mut d = desc(
                dim,
                w,
                h,
                layers,
                TextureFormat::Rgba8Unorm,
                TextureUsage::COPY_DST,
            );
            d.mip_level_count = mips;
            d
        };
        let edge = ok(8, 8, TextureDimension::D2, 3, 2);
        assert!(request(&calls, &edge).is_ok());
        let edge3 = ok(8, 8, TextureDimension::D3, 4, 2);
        assert!(request(&calls, &edge3).is_ok());
        let too_deep = ok(8, 8, TextureDimension::D3, 5, 1);
        let too_many_layers = ok(8, 8, TextureDimension::D2, 4, 1);
        let too_many_mips = ok(8, 8, TextureDimension::D2, 1, 3);
        let too_wide = ok(9, 8, TextureDimension::D2, 1, 1);
        let too_tall = ok(8, 8, TextureDimension::D2, 1, 1);
        for (case, needle) in [
            (too_deep, "depth 5"),
            (too_many_layers, "array layers 4"),
            (too_many_mips, "mip levels 3"),
            (too_wide, "width 9"),
        ] {
            match request(&calls, &case).err().unwrap() {
                ContractError::InvalidArgument(msg) => assert!(msg.contains(needle), "{msg}"),
                other => panic!("{other:?}"),
            }
        }
        assert!(request(&calls, &too_tall).is_ok());
        assert!(!calls.names().contains(&"create_image"));
    }

    #[test]
    fn multisample_count_missing_from_the_answer_is_unsupported() {
        let mut calls = Recorder::new();
        let mut p = big_properties();
        p.sample_counts = vk::SampleCountFlags::TYPE_1;
        calls.properties = Ok(p);
        let mut d = d2(TextureFormat::Rgba8Unorm, TextureUsage::RENDER_ATTACHMENT);
        d.sample_count = 4;
        assert_unsupported(request(&calls, &d).err().unwrap());
    }

    #[test]
    fn format_table_maps_39_formats_one_to_one() {
        // TEX-22
        assert_eq!(FORMATS.len(), 39);
        let want: Vec<TextureFormat> = TextureFormat::all()
            .iter()
            .copied()
            .filter(|f| f.required_feature().is_none())
            .filter(|f| {
                !matches!(
                    f,
                    TextureFormat::Stencil8
                        | TextureFormat::Depth24Plus
                        | TextureFormat::Depth24PlusStencil8
                )
            })
            .collect();
        let mut have: Vec<TextureFormat> = FORMATS.iter().map(|(f, _, _)| *f).collect();
        for f in &want {
            assert!(have.contains(f), "{f:?} is missing");
        }
        have.sort_by_key(|f| format!("{f:?}"));
        have.dedup();
        assert_eq!(have.len(), 39);
        assert_eq!(want.len(), 39);
        let mut vk_formats: Vec<i32> = FORMATS.iter().map(|(_, v, _)| v.as_raw()).collect();
        vk_formats.sort_unstable();
        vk_formats.dedup();
        assert_eq!(vk_formats.len(), 39);
    }

    #[test]
    fn format_table_spot_checks() {
        let find = |f: TextureFormat| FORMATS.iter().find(|(x, _, _)| *x == f).copied().unwrap();
        assert_eq!(
            find(TextureFormat::Rgb9e5Ufloat).1,
            vk::Format::E5B9G9R9_UFLOAT_PACK32
        );
        assert_eq!(
            find(TextureFormat::Rg11b10Ufloat).1,
            vk::Format::B10G11R11_UFLOAT_PACK32
        );
        assert_eq!(
            find(TextureFormat::Rgb10a2Unorm).1,
            vk::Format::A2B10G10R10_UNORM_PACK32
        );
        assert_eq!(
            find(TextureFormat::Rgb10a2Uint).1,
            vk::Format::A2B10G10R10_UINT_PACK32
        );
        assert_eq!(
            find(TextureFormat::Depth16Unorm),
            (TextureFormat::Depth16Unorm, vk::Format::D16_UNORM, 2)
        );
        assert_eq!(
            find(TextureFormat::Depth32Float),
            (TextureFormat::Depth32Float, vk::Format::D32_SFLOAT, 4)
        );
        assert_eq!(find(TextureFormat::Rgba32Float).2, 16);
        assert_eq!(find(TextureFormat::R8Unorm).2, 1);
        assert_eq!(find(TextureFormat::Rg32Float).2, 8);
    }

    #[test]
    fn usage_maps_to_image_flags_by_aspect() {
        let all = TextureUsage::COPY_SRC
            | TextureUsage::COPY_DST
            | TextureUsage::TEXTURE_BINDING
            | TextureUsage::STORAGE_BINDING
            | TextureUsage::RENDER_ATTACHMENT;
        let base = vk::ImageUsageFlags::TRANSFER_SRC
            | vk::ImageUsageFlags::TRANSFER_DST
            | vk::ImageUsageFlags::SAMPLED
            | vk::ImageUsageFlags::STORAGE;
        assert_eq!(
            image_usage(all, false),
            Some(base | vk::ImageUsageFlags::COLOR_ATTACHMENT)
        );
        assert_eq!(
            image_usage(all, true),
            Some(base | vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT)
        );
        assert_eq!(
            image_usage(TextureUsage::COPY_SRC, false),
            Some(vk::ImageUsageFlags::TRANSFER_SRC)
        );
    }

    #[test]
    fn plan_follows_the_dimension() {
        let usage = TextureUsage::COPY_DST;
        let mut d = desc(
            TextureDimension::D1,
            16,
            1,
            3,
            TextureFormat::R8Unorm,
            usage,
        );
        d.mip_level_count = 2;
        let s = plan_texture(&d, None).unwrap();
        assert_eq!(s.image_type, vk::ImageType::TYPE_1D);
        assert_eq!(
            (s.extent.width, s.extent.height, s.extent.depth),
            (16, 1, 1)
        );
        assert_eq!((s.array_layers, s.mip_levels), (3, 2));
        let s = plan_texture(
            &desc(TextureDimension::D2, 4, 5, 6, TextureFormat::R8Unorm, usage),
            None,
        )
        .unwrap();
        assert_eq!(s.image_type, vk::ImageType::TYPE_2D);
        assert_eq!((s.extent.width, s.extent.height, s.extent.depth), (4, 5, 1));
        assert_eq!(
            (s.array_layers, s.samples),
            (6, vk::SampleCountFlags::TYPE_1)
        );
        let s = plan_texture(
            &desc(TextureDimension::D3, 4, 5, 6, TextureFormat::R8Unorm, usage),
            None,
        )
        .unwrap();
        assert_eq!(s.image_type, vk::ImageType::TYPE_3D);
        assert_eq!((s.extent.width, s.extent.height, s.extent.depth), (4, 5, 6));
        assert_eq!(s.array_layers, 1);
        let info = image_create_info(&s);
        assert_eq!(info.tiling, vk::ImageTiling::OPTIMAL);
        assert_eq!(info.initial_layout, vk::ImageLayout::UNDEFINED);
        assert_eq!(info.sharing_mode, vk::SharingMode::EXCLUSIVE);
        assert_eq!(info.flags, vk::ImageCreateFlags::empty());
    }

    #[test]
    fn requested_bytes_multiplies_everything_and_rejects_overflow() {
        // TEX-23
        let mut d = desc(
            TextureDimension::D2,
            4,
            3,
            5,
            TextureFormat::Rgba32Float,
            TextureUsage::RENDER_ATTACHMENT,
        );
        d.sample_count = 1;
        assert_eq!(
            plan_texture(&d, None).unwrap().requested_bytes().unwrap(),
            16 * 4 * 3 * 5
        );
        let mut ms = d2(TextureFormat::Rgba8Unorm, TextureUsage::RENDER_ATTACHMENT);
        ms.sample_count = 4;
        assert_eq!(
            plan_texture(&ms, None).unwrap().requested_bytes().unwrap(),
            4 * 8 * 8 * 4
        );
        let mut spec = plan_texture(&d, None).unwrap();
        spec.extent.width = u32::MAX;
        spec.extent.height = u32::MAX;
        spec.extent.depth = u32::MAX;
        assert!(matches!(
            spec.requested_bytes().unwrap_err(),
            ContractError::InvalidArgument(_)
        ));
    }

    pub(super) fn checked_and_bytes(calls: &Recorder) -> (CheckedTexture, u64) {
        let d = d2(TextureFormat::Rgba8Unorm, TextureUsage::COPY_DST);
        let r = request(calls, &d).unwrap();
        calls.calls.borrow_mut().clear();
        r
    }

    #[test]
    fn creation_runs_the_calls_in_order() {
        let calls = Recorder::new();
        let (checked, bytes) = checked_and_bytes(&calls);
        let raw = create_raw_texture(&calls, memory(), &checked, bytes, || true).unwrap();
        assert_eq!(
            calls.names(),
            [
                "create_image",
                "memory_requirements",
                "allocate_memory",
                "bind_memory"
            ]
        );
        destroy_raw_texture(&calls, raw);
        assert_eq!(&calls.names()[4..], ["destroy_image", "free_memory"]);
    }

    #[test]
    fn failures_release_the_parts_in_reverse_order() {
        // TEX-24
        let exhausted = |e: ContractError| {
            assert!(
                matches!(
                    e,
                    ContractError::AllocationFailed {
                        requested_bytes: 256
                    }
                ),
                "{e:?}"
            )
        };
        let probe = Recorder::new();
        let (checked, bytes) = checked_and_bytes(&probe);
        assert_eq!(bytes, 256);

        let calls = Recorder::failing("create_image", vk::Result::ERROR_OUT_OF_DEVICE_MEMORY);
        exhausted(
            create_raw_texture(&calls, memory(), &checked, bytes, || true)
                .err()
                .unwrap(),
        );
        assert_eq!(calls.names(), ["create_image"]);

        let calls = Recorder::failing("create_image", vk::Result::ERROR_UNKNOWN);
        assert!(matches!(
            create_raw_texture(&calls, memory(), &checked, bytes, || true)
                .err()
                .unwrap(),
            ContractError::BackendFailure { .. }
        ));

        let mut calls = Recorder::new();
        calls.requirements.memory_type_bits = 0;
        exhausted(
            create_raw_texture(&calls, memory(), &checked, bytes, || true)
                .err()
                .unwrap(),
        );
        assert_eq!(
            calls.names(),
            ["create_image", "memory_requirements", "destroy_image"]
        );

        let calls = Recorder::new();
        exhausted(
            create_raw_texture(&calls, memory(), &checked, bytes, || false)
                .err()
                .unwrap(),
        );
        assert_eq!(
            calls.names(),
            ["create_image", "memory_requirements", "destroy_image"]
        );

        let calls = Recorder::failing("allocate_memory", vk::Result::ERROR_OUT_OF_HOST_MEMORY);
        exhausted(
            create_raw_texture(&calls, memory(), &checked, bytes, || true)
                .err()
                .unwrap(),
        );
        assert_eq!(
            calls.names(),
            [
                "create_image",
                "memory_requirements",
                "allocate_memory",
                "destroy_image"
            ]
        );

        let calls = Recorder::failing("allocate_memory", vk::Result::ERROR_UNKNOWN);
        assert!(matches!(
            create_raw_texture(&calls, memory(), &checked, bytes, || true)
                .err()
                .unwrap(),
            ContractError::BackendFailure { .. }
        ));

        let calls = Recorder::failing("bind_memory", vk::Result::ERROR_UNKNOWN);
        assert!(matches!(
            create_raw_texture(&calls, memory(), &checked, bytes, || true)
                .err()
                .unwrap(),
            ContractError::BackendFailure { .. }
        ));
        assert_eq!(
            &calls.names()[3..],
            ["bind_memory", "destroy_image", "free_memory"]
        );
    }

    #[test]
    fn registration_issues_ids_from_one_and_does_not_skip_on_failure() {
        // TEX-25
        let mut buffers = Buffers::default();
        let ok = Recorder::new();
        let (checked, bytes) = checked_and_bytes(&ok);
        let make = |calls: &Recorder, buffers: &mut Buffers| {
            create_and_register(calls, memory(), &checked, bytes, buffers, 7, |_| true)
        };
        assert_eq!(make(&ok, &mut buffers).unwrap(), 1);
        let bad = Recorder::failing("create_image", vk::Result::ERROR_UNKNOWN);
        assert!(make(&bad, &mut buffers).is_err());
        assert_eq!(make(&ok, &mut buffers).unwrap(), 2);
        assert_eq!(buffers.textures.len(), 2);
        assert_eq!(buffers.in_use_allocations(), 2);

        let mut exhausted = Buffers::default();
        exhausted.textures.last_id = u64::MAX;
        let untouched = Recorder::new();
        let err = make(&untouched, &mut exhausted).err().unwrap();
        assert!(matches!(
            err,
            ContractError::AllocationFailed {
                requested_bytes: 256
            }
        ));
        assert!(untouched.names().is_empty());
        assert_eq!(exhausted.textures.len(), 0);
    }

    #[test]
    fn take_texture_ignores_foreign_stale_and_unknown_handles() {
        let calls = Recorder::new();
        let (checked, bytes) = checked_and_bytes(&calls);
        let mut buffers = Buffers::default();
        let id = create_and_register(&calls, memory(), &checked, bytes, &mut buffers, 7, |_| true)
            .unwrap();
        let d = d2(TextureFormat::Rgba8Unorm, TextureUsage::COPY_DST);
        let handle =
            |generation, id, device| TextureHandle::__backend_new(generation, id, device, &d);
        let table = &mut buffers.textures;
        assert!(take_texture(table, 1, &handle(7, id, 2)).is_none());
        assert!(take_texture(table, 1, &handle(8, id, 1)).is_none());
        assert!(take_texture(table, 1, &handle(7, id + 1, 1)).is_none());
        assert_eq!(table.len(), 1);
        let raw = take_texture(table, 1, &handle(7, id, 1)).expect("own handle");
        assert_eq!(table.len(), 0);
        assert!(take_texture(table, 1, &handle(7, id, 1)).is_none());
        calls.calls.borrow_mut().clear();
        destroy_raw_texture(&calls, raw);
        assert_eq!(calls.names(), ["destroy_image", "free_memory"]);
    }

    #[test]
    fn destroy_all_releases_every_entry() {
        let calls = Recorder::new();
        let (checked, bytes) = checked_and_bytes(&calls);
        let mut buffers = Buffers::default();
        for _ in 0..2 {
            create_and_register(&calls, memory(), &checked, bytes, &mut buffers, 1, |_| true)
                .unwrap();
        }
        calls.calls.borrow_mut().clear();
        for entry in std::mem::take(&mut buffers.textures.map).into_values() {
            destroy_raw_texture(&calls, entry.raw);
        }
        assert_eq!(
            calls.names(),
            [
                "destroy_image",
                "free_memory",
                "destroy_image",
                "free_memory"
            ]
        );
        assert_eq!(buffers.textures.len(), 0);
    }

    /// 3 つの鍵の値が、捕捉の有無と実効の版に従い、一時的な描画先はどの版でも使えると答えない。
    #[test]
    fn texture_kind_keys_follow_the_captured_version() {
        use fandhe_silicon_core::capability::{CapabilityEvidence, CapabilityQuery};
        use fandhe_silicon_core::error::UnsupportedReason;
        use fandhe_silicon_core::texture::{
            TEXTURE_MULTISAMPLE, TEXTURE_RENDER_ATTACHMENT, TEXTURE_TRANSIENT_ATTACHMENT,
        };
        let q = |level, unsupported_reason, evidence| CapabilityQuery {
            level,
            unsupported_reason,
            evidence,
        };
        let runtime = Some(CapabilityEvidence::RuntimeApi);
        let refused = Some(UnsupportedReason::NotSupported);
        for (version, created, transient) in [
            (
                Some(vk::API_VERSION_1_3),
                q(CapabilityLevel::S2, None, runtime),
                q(CapabilityLevel::Unsupported, refused, None),
            ),
            (
                Some(vk::API_VERSION_1_2),
                q(CapabilityLevel::Unsupported, refused, runtime),
                q(CapabilityLevel::Unsupported, refused, None),
            ),
            (
                None,
                q(CapabilityLevel::S0, None, None),
                q(CapabilityLevel::S0, None, None),
            ),
        ] {
            let snapshot = version.map(|api_version| CapabilitySnapshot {
                api_version,
                subgroup: None,
                formats: None,
                compression: None,
                out_of_bounds: None,
            });
            for (key, expected) in [
                (TEXTURE_RENDER_ATTACHMENT, created),
                (TEXTURE_MULTISAMPLE, created),
                (TEXTURE_TRANSIENT_ATTACHMENT, transient),
            ] {
                assert_eq!(vulkan_capability_of(snapshot.as_ref(), key), expected);
            }
        }
    }

    #[test]
    fn create_texture_key_has_two_values() {
        // TEX-26
        let captured = CapabilitySnapshot {
            api_version: vk::API_VERSION_1_3,
            subgroup: None,
            formats: None,
            compression: None,
            out_of_bounds: None,
        };
        for (snapshot, level) in [
            (Some(&captured), CapabilityLevel::S2),
            (None, CapabilityLevel::S0),
        ] {
            let q = vulkan_capability_of(snapshot, API_DEVICE_CREATE_TEXTURE);
            assert_eq!(q.level, level);
            assert!(q.unsupported_reason.is_none());
            assert!(q.evidence.is_none());
        }
    }
}

#[cfg(test)]
mod texture_copy_location_tests {
    use super::*;
    use fandhe_silicon_core::texture::{TextureCopySpec, TextureExtent};

    fn handle(dimension: TextureDimension, (w, h, d): (u32, u32, u32), mips: u32) -> TextureHandle {
        handle_with(1, 1, 1, dimension, (w, h, d), mips)
    }

    fn handle_with(
        generation: u64,
        id: u64,
        device_id: u64,
        dimension: TextureDimension,
        (w, h, d): (u32, u32, u32),
        mips: u32,
    ) -> TextureHandle {
        let mut desc = TextureDescriptor::new(
            dimension,
            TextureExtent {
                width: w,
                height: h,
                depth_or_array_layers: d,
            },
            TextureFormat::Rgba8Unorm,
            TextureUsage::empty(),
        );
        desc.mip_level_count = mips;
        TextureHandle::__backend_new(generation, id, device_id, &desc)
    }

    fn at(x: u32, y: u32, z: u32) -> TextureOrigin {
        TextureOrigin { x, y, z }
    }

    fn parts(l: VulkanCopyLocation) -> (u32, u32, (i32, i32, i32)) {
        (
            l.mip_level,
            l.base_array_layer,
            (l.offset.x, l.offset.y, l.offset.z),
        )
    }

    fn rejected(r: Result<VulkanCopyLocation, ContractError>, field: &str) {
        match r {
            Err(ContractError::InvalidArgument(m)) => {
                assert!(m.contains("texture_copy_location"), "{m}");
                assert!(m.contains(field), "{m}");
            }
            other => panic!("expected InvalidArgument, got {other:?}"),
        }
    }

    fn rejected_any(r: Result<VulkanCopyLocation, ContractError>) {
        assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
    }

    // TEX-20
    #[test]
    fn whole_maps_to_zero() {
        let h = handle(TextureDimension::D2, (8, 8, 1), 4);
        let spec = TextureCopySpec::whole(&h);
        let l = texture_copy_location(spec.texture, spec.mip_level, spec.origin).unwrap();
        assert_eq!(parts(l), (0, 0, (0, 0, 0)));
    }

    // TEX-20
    #[test]
    fn d2_mip_and_origin_map() {
        let h = handle(TextureDimension::D2, (8, 8, 1), 4);
        let l = texture_copy_location(&h, 1, at(3, 2, 0)).unwrap();
        assert_eq!(parts(l), (1, 0, (3, 2, 0)));
    }

    // TEX-20
    #[test]
    fn d2_array_z_maps_to_layer() {
        let h = handle(TextureDimension::D2, (8, 8, 4), 1);
        let l = texture_copy_location(&h, 0, at(0, 0, 3)).unwrap();
        assert_eq!(parts(l), (0, 3, (0, 0, 0)));
    }

    // TEX-20
    #[test]
    fn d3_z_maps_to_offset() {
        let h = handle(TextureDimension::D3, (8, 8, 8), 2);
        let l = texture_copy_location(&h, 1, at(1, 2, 3)).unwrap();
        assert_eq!(parts(l), (1, 0, (1, 2, 3)));
    }

    // TEX-20
    #[test]
    fn d1_maps_x_and_layer_and_rejects_y() {
        let h = handle(TextureDimension::D1, (8, 1, 3), 1);
        let l = texture_copy_location(&h, 0, at(5, 0, 2)).unwrap();
        assert_eq!(parts(l), (0, 2, (5, 0, 0)));
        rejected(texture_copy_location(&h, 0, at(0, 1, 0)), "origin.y");
    }

    // TEX-20
    #[test]
    fn out_of_range_is_rejected_at_the_boundary() {
        let h = handle(TextureDimension::D2, (8, 8, 4), 4);
        assert!(texture_copy_location(&h, 3, at(0, 0, 0)).is_ok());
        rejected(texture_copy_location(&h, 4, at(0, 0, 0)), "mip_level");
        assert!(texture_copy_location(&h, 0, at(0, 0, 3)).is_ok());
        rejected(texture_copy_location(&h, 0, at(0, 0, 4)), "origin.z");
        // mip 1 の幅・高さは 4。
        assert!(texture_copy_location(&h, 1, at(3, 3, 0)).is_ok());
        rejected(texture_copy_location(&h, 1, at(4, 0, 0)), "origin.x");
        rejected(texture_copy_location(&h, 1, at(0, 4, 0)), "origin.y");
        // 3 次元の mip 1 の奥行きは 4。
        let h3 = handle(TextureDimension::D3, (8, 8, 8), 2);
        assert!(texture_copy_location(&h3, 1, at(0, 0, 3)).is_ok());
        rejected(texture_copy_location(&h3, 1, at(0, 0, 4)), "origin.z");
    }

    // TEX-20
    #[test]
    fn extreme_values_do_not_panic() {
        let h = handle(TextureDimension::D2, (8, 8, 4), 4);
        rejected(
            texture_copy_location(&h, u32::MAX, at(0, 0, 0)),
            "mip_level",
        );
        rejected(texture_copy_location(&h, 0, at(u32::MAX, 0, 0)), "origin.x");
        rejected(texture_copy_location(&h, 0, at(0, u32::MAX, 0)), "origin.y");
        rejected(texture_copy_location(&h, 0, at(0, 0, u32::MAX)), "origin.z");
        let h3 = handle(TextureDimension::D3, (8, 8, 8), 1);
        rejected(
            texture_copy_location(&h3, 0, at(0, 0, u32::MAX)),
            "origin.z",
        );
        // 段数を偽った記述子でも、32 以上の段でシフトが panic しない。
        let many = handle(TextureDimension::D2, (8, 8, 1), 40);
        for mip in [31, 32, 33, 39] {
            let _ = texture_copy_location(&many, mip, at(0, 0, 0));
        }
        rejected_any(texture_copy_location(&many, 32, at(1, 0, 0)));
    }

    // TEX-20
    #[test]
    fn i32_overflow_is_rejected() {
        let wide = handle(TextureDimension::D2, (u32::MAX, u32::MAX, 1), 1);
        let max = i32::MAX as u32;
        let l = texture_copy_location(&wide, 0, at(max, max, 0)).unwrap();
        assert_eq!(parts(l), (0, 0, (i32::MAX, i32::MAX, 0)));
        rejected(
            texture_copy_location(&wide, 0, at(max + 1, 0, 0)),
            "origin.x",
        );
        rejected(
            texture_copy_location(&wide, 0, at(0, max + 1, 0)),
            "origin.y",
        );
        let deep = handle(TextureDimension::D3, (1, 1, u32::MAX), 1);
        assert!(texture_copy_location(&deep, 0, at(0, 0, max)).is_ok());
        rejected(
            texture_copy_location(&deep, 0, at(0, 0, max + 1)),
            "origin.z",
        );
    }

    // TEX-20
    #[test]
    fn result_depends_only_on_the_descriptor() {
        let a = handle_with(1, 1, 1, TextureDimension::D2, (8, 8, 4), 3);
        let b = handle_with(9, 7, 5, TextureDimension::D2, (8, 8, 4), 3);
        let first = texture_copy_location(&a, 2, at(1, 1, 3)).unwrap();
        assert_eq!(first, texture_copy_location(&a, 2, at(1, 1, 3)).unwrap());
        assert_eq!(first, texture_copy_location(&b, 2, at(1, 1, 3)).unwrap());
    }
}

#[cfg(test)]
mod texture_copy_resolve_tests {
    use super::tests::{Recorder, checked_and_bytes, memory};
    use super::*;
    use std::cell::Cell;

    fn table() -> (Buffers, u64) {
        let calls = Recorder::new();
        let (checked, bytes) = checked_and_bytes(&calls);
        let mut buffers = Buffers::default();
        let id = create_and_register(&calls, memory(), &checked, bytes, &mut buffers, 7, |_| true)
            .unwrap();
        (buffers, id)
    }

    // TEX-20
    #[test]
    fn foreign_device_is_mismatch_without_lookup() {
        let looked_up = Cell::new(false);
        let r = resolve_texture_copy(2, 1, 1, |_| {
            looked_up.set(true);
            true
        });
        assert!(matches!(r, Err(ContractError::DeviceMismatch)));
        assert!(!looked_up.get());
    }

    // TEX-20
    #[test]
    fn missing_texture_is_invalid_argument() {
        let r = resolve_texture_copy(1, 1, 5, |_| false);
        let Err(ContractError::InvalidArgument(msg)) = r else {
            panic!("expected InvalidArgument");
        };
        assert!(msg.contains("texture_copy_location"));
    }

    // TEX-20
    #[test]
    fn stale_generation_is_invalid_argument() {
        let (buffers, id) = table();
        let t = &buffers.textures;
        for (gen_, probe) in [(8, id), (7, id + 1)] {
            let r = resolve_texture_copy(1, 1, probe, |i| t.contains_issued(i, gen_));
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))));
        }
        assert_eq!(t.len(), 1);
    }

    // TEX-20
    #[test]
    fn issued_texture_resolves() {
        let (buffers, id) = table();
        let t = &buffers.textures;
        assert!(resolve_texture_copy(1, 1, id, |i| t.contains_issued(i, 7)).is_ok());
        assert!(t.contains_issued(id, 7));
        assert_eq!(t.len(), 1);
    }

    // TEX-20
    #[test]
    fn mismatch_comes_before_lookup() {
        let r = resolve_texture_copy(2, 1, 99, |_| false);
        assert!(matches!(r, Err(ContractError::DeviceMismatch)));
    }
}

#[cfg(test)]
mod texture_copy_device_tests {
    use super::super::open_device;
    use super::*;
    use fandhe_silicon_core::capability::BackendKind;
    #[cfg(feature = "fault-injection")]
    use fandhe_silicon_core::device::Device;
    use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
    #[cfg(feature = "fault-injection")]
    use fandhe_silicon_core::error::DeviceLostReason;
    #[cfg(feature = "fault-injection")]
    use fandhe_silicon_core::fault::{HookFault, inject};
    use fandhe_silicon_core::texture::TextureExtent;

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    fn desc(
        dimension: TextureDimension,
        (w, h, d): (u32, u32, u32),
        mips: u32,
    ) -> TextureDescriptor<'static> {
        let mut desc = TextureDescriptor::new(
            dimension,
            TextureExtent {
                width: w,
                height: h,
                depth_or_array_layers: d,
            },
            TextureFormat::Rgba8Unorm,
            TextureUsage::COPY_SRC | TextureUsage::COPY_DST | TextureUsage::TEXTURE_BINDING,
        );
        desc.mip_level_count = mips;
        desc
    }

    /// 作れたら記述子と handle の問い合わせの一致を確かめて返す。`Unsupported` なら `None`。
    fn create(d: &VulkanDevice, desc: &TextureDescriptor) -> Option<TextureHandle> {
        match d.create_texture(desc) {
            Ok(h) => {
                assert_eq!(h.dimension(), desc.dimension);
                assert_eq!(h.width(), desc.size.width);
                assert_eq!(h.height(), desc.size.height);
                assert_eq!(h.depth_or_array_layers(), desc.size.depth_or_array_layers);
                assert_eq!(h.mip_level_count(), desc.mip_level_count);
                Some(h)
            }
            Err(ContractError::Unsupported {
                op: "create_texture",
                backend: BackendKind::Vulkan,
            }) => None,
            Err(e) => panic!("create_texture failed: {e:?}"),
        }
    }

    fn at(x: u32, y: u32, z: u32) -> TextureOrigin {
        TextureOrigin { x, y, z }
    }

    fn parts(l: VulkanCopyLocation) -> (u32, u32, (i32, i32, i32)) {
        (
            l.mip_level,
            l.base_array_layer,
            (l.offset.x, l.offset.y, l.offset.z),
        )
    }

    fn locate(
        d: &VulkanDevice,
        h: &TextureHandle,
        mip: u32,
        o: TextureOrigin,
    ) -> Result<VulkanCopyLocation, ContractError> {
        d.texture_copy_location(&TextureCopySpec::new(h, mip, o))
    }

    fn ok(
        d: &VulkanDevice,
        h: &TextureHandle,
        mip: u32,
        o: TextureOrigin,
    ) -> (u32, u32, (i32, i32, i32)) {
        parts(locate(d, h, mip, o).expect("texture_copy_location"))
    }

    fn invalid(r: Result<VulkanCopyLocation, ContractError>) {
        match r {
            Err(ContractError::InvalidArgument(m)) => {
                assert!(m.contains("texture_copy_location"), "{m}");
            }
            other => panic!("expected InvalidArgument, got {other:?}"),
        }
    }

    // TEX-20
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn d2_mip_levels_map_to_level() {
        let d = open();
        let Some(h) = create(&d, &desc(TextureDimension::D2, (8, 8, 1), 4)) else {
            return;
        };
        for mip in 0..h.mip_level_count() {
            assert_eq!(ok(&d, &h, mip, at(0, 0, 0)), (mip, 0, (0, 0, 0)));
        }
        assert_eq!(ok(&d, &h, 1, at(3, 2, 0)), (1, 0, (3, 2, 0)));
        invalid(locate(&d, &h, h.mip_level_count(), at(0, 0, 0)));
        invalid(locate(&d, &h, 3, at(1, 0, 0)));
        d.destroy_texture(h);
    }

    // TEX-20
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn d2_array_layers_map_to_base_array_layer() {
        let d = open();
        let Some(h) = create(&d, &desc(TextureDimension::D2, (8, 8, 4), 1)) else {
            return;
        };
        for z in 0..h.depth_or_array_layers() {
            assert_eq!(ok(&d, &h, 0, at(0, 0, z)), (0, z, (0, 0, 0)));
        }
        invalid(locate(&d, &h, 0, at(0, 0, h.depth_or_array_layers())));
        d.destroy_texture(h);
    }

    // TEX-20
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn d3_origin_z_maps_to_offset_z() {
        let d = open();
        let Some(h) = create(&d, &desc(TextureDimension::D3, (4, 4, 4), 3)) else {
            return;
        };
        for z in 0..h.depth_or_array_layers() {
            let z32 = i32::try_from(z).unwrap();
            assert_eq!(ok(&d, &h, 0, at(0, 0, z)), (0, 0, (0, 0, z32)));
        }
        invalid(locate(&d, &h, 0, at(0, 0, h.depth_or_array_layers())));
        assert_eq!(ok(&d, &h, 1, at(0, 0, 1)), (1, 0, (0, 0, 1)));
        invalid(locate(&d, &h, 1, at(0, 0, 2)));
        assert_eq!(ok(&d, &h, 2, at(0, 0, 0)), (2, 0, (0, 0, 0)));
        invalid(locate(&d, &h, 2, at(0, 0, 1)));
        d.destroy_texture(h);
    }

    // TEX-20
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn d1_origin_x_maps_to_offset_x() {
        let d = open();
        let Some(h) = create(&d, &desc(TextureDimension::D1, (8, 1, 1), 1)) else {
            return;
        };
        for x in 0..h.width() {
            let x32 = i32::try_from(x).unwrap();
            assert_eq!(ok(&d, &h, 0, at(x, 0, 0)), (0, 0, (x32, 0, 0)));
        }
        invalid(locate(&d, &h, 0, at(h.width(), 0, 0)));
        invalid(locate(&d, &h, 0, at(0, 1, 0)));
        d.destroy_texture(h);
    }

    // TEX-20
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn destroyed_or_foreign_texture_is_rejected() {
        let a = open();
        let b = open();
        let desc = desc(TextureDimension::D2, (8, 8, 1), 1);
        let Some(h) = create(&a, &desc) else {
            return;
        };
        // `TextureHandle` は Clone を持たず破棄は所有を取るので、同じ値の写しを先に作る。
        let copy = TextureHandle::__backend_new(
            h.__backend_generation(),
            h.__backend_id(),
            h.__backend_device_id(),
            &desc,
        );
        assert!(locate(&a, &copy, 0, at(0, 0, 0)).is_ok());
        assert!(matches!(
            locate(&b, &h, 0, at(0, 0, 0)),
            Err(ContractError::DeviceMismatch)
        ));
        a.destroy_texture(h);
        invalid(locate(&a, &copy, 0, at(0, 0, 0)));
    }

    // TEX-20
    #[cfg(feature = "fault-injection")]
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn lost_device_is_device_lost() {
        let d = open();
        let Some(h) = create(&d, &desc(TextureDimension::D2, (8, 8, 1), 1)) else {
            return;
        };
        assert_eq!(
            inject(
                d.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown)
            ),
            Ok(())
        );
        assert!(matches!(
            locate(&d, &h, 0, at(0, 0, 0)),
            Err(ContractError::DeviceLost { .. })
        ));
        assert!(matches!(
            locate(&d, &h, 99, at(0, 0, 0)),
            Err(ContractError::DeviceLost { .. })
        ));
        d.destroy_texture(h);
    }
}

/// テクスチャの破棄を Vulkan の device で照らす試験。どの試験も `#[ignore]` 付き（TASK-402 のポインタ）。
#[cfg(test)]
mod texture_destroy_device_tests {
    use super::super::open_device;
    use super::*;
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::texture::TextureExtent;

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    fn desc() -> TextureDescriptor<'static> {
        TextureDescriptor::new(
            TextureDimension::D2,
            TextureExtent {
                width: 8,
                height: 8,
                depth_or_array_layers: 1,
            },
            TextureFormat::Rgba8Unorm,
            TextureUsage::TEXTURE_BINDING,
        )
    }

    /// 作れたら handle を返す。`Unsupported` なら `None`。
    fn create(d: &VulkanDevice) -> Option<TextureHandle> {
        match d.create_texture(&desc()) {
            Ok(h) => Some(h),
            Err(ContractError::Unsupported {
                op: "create_texture",
                backend: BackendKind::Vulkan,
            }) => None,
            Err(e) => panic!("create_texture failed: {e:?}"),
        }
    }

    // 錠は 1 回の呼び出しごとに取り、値を返す式の終わりで手放す。
    fn table_len(d: &VulkanDevice) -> usize {
        d.lock().textures.len()
    }

    fn in_table(d: &VulkanDevice, id: u64) -> bool {
        d.lock().textures.map.contains_key(&id)
    }

    fn allocations(d: &VulkanDevice) -> usize {
        d.lock().in_use_allocations()
    }

    // TEX-19
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn destroyed_texture_leaves_the_table_and_releases_the_memory() {
        let d = open();
        let len0 = table_len(&d);
        let alloc0 = allocations(&d);
        let Some(h) = create(&d) else {
            return;
        };
        let id = h.__backend_id();
        assert_eq!(table_len(&d), len0 + 1);
        assert!(in_table(&d, id));
        assert_eq!(allocations(&d), alloc0 + 1);

        d.destroy_texture(h);

        assert!(!in_table(&d, id));
        assert_eq!(table_len(&d), len0);
        assert_eq!(allocations(&d), alloc0);
    }

    // TEX-19
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn other_textures_stay_after_one_is_destroyed() {
        let d = open();
        let len0 = table_len(&d);
        let alloc0 = allocations(&d);
        let Some(a) = create(&d) else {
            return;
        };
        let Some(b) = create(&d) else {
            d.destroy_texture(a);
            return;
        };
        let (id_a, id_b) = (a.__backend_id(), b.__backend_id());
        assert_eq!(table_len(&d), len0 + 2);
        assert_eq!(allocations(&d), alloc0 + 2);

        d.destroy_texture(a);

        assert!(!in_table(&d, id_a));
        assert!(in_table(&d, id_b));
        assert_eq!(table_len(&d), len0 + 1);
        assert_eq!(allocations(&d), alloc0 + 1);

        d.destroy_texture(b);

        assert!(!in_table(&d, id_b));
        assert_eq!(table_len(&d), len0);
        assert_eq!(allocations(&d), alloc0);
    }

    fn forge(generation: u64, id: u64, device_id: u64) -> TextureHandle {
        TextureHandle::__backend_new(generation, id, device_id, &desc())
    }

    fn state(d: &VulkanDevice) -> (usize, usize) {
        (table_len(d), allocations(d))
    }

    // TEX-19
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn foreign_and_unknown_texture_destroy_changes_nothing() {
        let a = open();
        let b = open();
        let before_a = state(&a);
        let before_b = state(&b);
        let Some(ta) = create(&a) else {
            return;
        };
        let Some(tb) = create(&b) else {
            a.destroy_texture(ta);
            return;
        };
        let (g_a, id_a, dev_a) = (
            ta.__backend_generation(),
            ta.__backend_id(),
            ta.__backend_device_id(),
        );
        let (g_b, id_b, dev_b) = (
            tb.__backend_generation(),
            tb.__backend_id(),
            tb.__backend_device_id(),
        );
        assert_eq!(id_a, id_b);
        assert_ne!(dev_a, dev_b);
        let after_a = state(&a);
        let after_b = state(&b);

        let forged = [
            forge(g_b, id_b, dev_b),
            forge(g_a, u64::MAX, dev_a),
            forge(g_a, 0, dev_a),
            forge(g_a.wrapping_add(1), id_a, dev_a),
        ];
        for h in forged {
            a.destroy_texture(h);
            assert_eq!(state(&a), after_a);
            assert!(in_table(&a, id_a));
            assert_eq!(state(&b), after_b);
            assert!(in_table(&b, id_b));
        }

        a.destroy_texture(ta);
        b.destroy_texture(tb);
        assert_eq!(state(&a), before_a);
        assert_eq!(state(&b), before_b);
    }

    // TEX-19
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn repeated_texture_destroy_changes_nothing() {
        let d = open();
        let before = state(&d);
        let Some(h) = create(&d) else {
            return;
        };
        let (g, id, dev) = (
            h.__backend_generation(),
            h.__backend_id(),
            h.__backend_device_id(),
        );

        d.destroy_texture(h);
        assert_eq!(state(&d), before);
        assert!(!in_table(&d, id));

        d.destroy_texture(forge(g, id, dev));
        assert_eq!(state(&d), before);

        let Some(h2) = create(&d) else {
            return;
        };
        let id2 = h2.__backend_id();
        assert_ne!(id2, id);
        let after_second = state(&d);

        d.destroy_texture(forge(g, id, dev));
        assert!(in_table(&d, id2));
        assert_eq!(state(&d), after_second);

        d.destroy_texture(h2);
        assert_eq!(state(&d), before);
    }

    // TEX-19
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn texture_ids_are_not_reused_after_destroy() {
        let d = open();
        let before = state(&d);
        let Some(h1) = create(&d) else {
            return;
        };
        let id1 = h1.__backend_id();
        d.destroy_texture(h1);
        let Some(h2) = create(&d) else {
            return;
        };
        assert!(h2.__backend_id() > id1);
        d.destroy_texture(h2);
        assert_eq!(state(&d), before);
    }
}

#[cfg(test)]
mod texture_view_plan_tests {
    use fandhe_silicon_core::capability::{
        Capabilities, CapabilityLevel, CapabilityQuery, LimitsTable,
    };
    use fandhe_silicon_core::texture::{TextureExtent, resolve_texture_view};
    use fandhe_silicon_core::texture_format_features::{
        TextureFormatFeature, TextureFormatFeatures,
    };

    use super::*;

    const SAMPLED: TextureUsage = TextureUsage::TEXTURE_BINDING;

    /// どの機能も持つ device。
    struct Everything;
    impl Capabilities for Everything {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            CapabilityLevel::S2
        }
        fn limits(&self) -> &LimitsTable {
            unreachable!()
        }
        fn texture_format_features(&self, _: TextureFormat) -> TextureFormatFeatures {
            let query = CapabilityQuery {
                level: CapabilityLevel::S2,
                unsupported_reason: None,
                evidence: None,
            };
            let all: Vec<_> = TextureFormatFeature::ALL
                .iter()
                .map(|f| (*f, query))
                .collect();
            TextureFormatFeatures::new(query, &all).unwrap()
        }
    }

    fn texture(
        dimension: TextureDimension,
        layers: u32,
        format: TextureFormat,
        usage: TextureUsage,
    ) -> TextureDescriptor<'static> {
        let height = if dimension == TextureDimension::D1 {
            1
        } else {
            8
        };
        TextureDescriptor::new(
            dimension,
            TextureExtent {
                width: 8,
                height,
                depth_or_array_layers: layers,
            },
            format,
            usage,
        )
    }

    fn d2(format: TextureFormat, usage: TextureUsage) -> TextureDescriptor<'static> {
        texture(TextureDimension::D2, 1, format, usage)
    }

    fn view_of(dimension: TextureViewDimension) -> TextureViewDescriptor {
        let mut desc = TextureViewDescriptor::new();
        desc.dimension = Some(dimension);
        desc
    }

    fn with_aspect(aspect: TextureAspect) -> TextureViewDescriptor {
        let mut desc = TextureViewDescriptor::new();
        desc.aspect = aspect;
        desc
    }

    /// core の検査を通してから写す。core が断る入力は試験の誤りとして止める。
    fn plan(
        source: &TextureDescriptor<'_>,
        format: vk::Format,
        desc: &TextureViewDescriptor,
    ) -> Result<ViewSpec, ContractError> {
        let view = resolve_texture_view(source, desc, &Everything).unwrap();
        plan_view(source, format, &view)
    }

    fn rejected(source: &TextureDescriptor<'_>, desc: &TextureViewDescriptor) {
        let err = plan(source, vk::Format::R8G8B8A8_UNORM, desc).unwrap_err();
        assert!(
            matches!(
                err,
                ContractError::Unsupported {
                    op: "create_view",
                    backend: BACKEND
                }
            ),
            "{err:?}"
        );
    }

    fn passes(source: &TextureDescriptor<'_>, desc: &TextureViewDescriptor) {
        plan(source, vk::Format::R8G8B8A8_UNORM, desc).unwrap();
    }

    fn spec(
        view_type: vk::ImageViewType,
        (base_mip_level, level_count): (u32, u32),
        (base_array_layer, layer_count): (u32, u32),
    ) -> ViewSpec {
        ViewSpec {
            view_type,
            format: vk::Format::R8G8B8A8_UNORM,
            aspect: vk::ImageAspectFlags::COLOR,
            base_mip_level,
            level_count,
            base_array_layer,
            layer_count,
        }
    }

    #[test]
    fn dimensions_map_to_view_types_and_ranges() {
        let rgba = TextureFormat::Rgba8Unorm;
        let format = vk::Format::R8G8B8A8_UNORM;
        let all = TextureViewDescriptor::new();

        let mut source = texture(TextureDimension::D1, 1, rgba, SAMPLED);
        source.mip_level_count = 4;
        assert_eq!(
            plan(&source, format, &all).unwrap(),
            spec(vk::ImageViewType::TYPE_1D, (0, 4), (0, 1))
        );

        let mut source = d2(rgba, SAMPLED);
        source.mip_level_count = 4;
        assert_eq!(
            plan(&source, format, &all).unwrap(),
            spec(vk::ImageViewType::TYPE_2D, (0, 4), (0, 1))
        );

        let mut source = texture(TextureDimension::D2, 6, rgba, SAMPLED);
        source.mip_level_count = 4;
        let mut desc = view_of(TextureViewDimension::D2Array);
        desc.base_mip_level = 1;
        desc.mip_level_count = Some(2);
        desc.base_array_layer = 2;
        desc.array_layer_count = Some(3);
        assert_eq!(
            plan(&source, format, &desc).unwrap(),
            spec(vk::ImageViewType::TYPE_2D_ARRAY, (1, 2), (2, 3))
        );

        let source = texture(TextureDimension::D3, 1, rgba, SAMPLED);
        assert_eq!(
            plan(&source, format, &all).unwrap(),
            spec(vk::ImageViewType::TYPE_3D, (0, 1), (0, 1))
        );

        let mut source = d2(rgba, TextureUsage::RENDER_ATTACHMENT);
        source.sample_count = 4;
        assert_eq!(
            plan(&source, format, &all).unwrap(),
            spec(vk::ImageViewType::TYPE_2D, (0, 1), (0, 1))
        );
    }

    #[test]
    fn one_layer_of_a_layered_texture_is_a_2d_view() {
        let source = texture(TextureDimension::D2, 4, TextureFormat::Rgba8Unorm, SAMPLED);
        let mut desc = view_of(TextureViewDimension::D2);
        desc.base_array_layer = 3;
        assert_eq!(
            plan(&source, vk::Format::R8G8B8A8_UNORM, &desc).unwrap(),
            spec(vk::ImageViewType::TYPE_2D, (0, 1), (3, 1))
        );
    }

    #[test]
    fn depth_of_a_3d_texture_is_not_counted_as_layers() {
        let source = texture(TextureDimension::D3, 8, TextureFormat::Rgba8Unorm, SAMPLED);
        let desc = TextureViewDescriptor::new();
        assert_eq!(
            plan(&source, vk::Format::R8G8B8A8_UNORM, &desc).unwrap(),
            spec(vk::ImageViewType::TYPE_3D, (0, 1), (0, 1))
        );
    }

    #[test]
    fn aspects_follow_the_core_format() {
        use TextureFormat as F;
        use vk::ImageAspectFlags as A;
        let cases = [
            (F::Rgba8Unorm, vk::Format::R8G8B8A8_UNORM, A::COLOR),
            (F::Depth16Unorm, vk::Format::D16_UNORM, A::DEPTH),
            (F::Depth32Float, vk::Format::D32_SFLOAT, A::DEPTH),
            (
                F::Depth24PlusStencil8,
                vk::Format::D24_UNORM_S8_UINT,
                A::DEPTH | A::STENCIL,
            ),
            (F::Stencil8, vk::Format::D24_UNORM_S8_UINT, A::STENCIL),
            (F::Depth24Plus, vk::Format::D32_SFLOAT, A::DEPTH),
        ];
        for (core_format, format, aspect) in cases {
            let source = d2(core_format, SAMPLED);
            let got = plan(&source, format, &TextureViewDescriptor::new()).unwrap();
            assert!(got.format == format, "{core_format:?}: {got:?}");
            assert!(got.aspect == aspect, "{core_format:?}: {got:?}");
        }
    }

    #[test]
    fn single_aspect_views_pass_only_when_the_format_is_unchanged() {
        let depth = d2(TextureFormat::Depth32Float, SAMPLED);
        let got = plan(
            &depth,
            vk::Format::D32_SFLOAT,
            &with_aspect(TextureAspect::DepthOnly),
        )
        .unwrap();
        assert!(got.aspect == vk::ImageAspectFlags::DEPTH, "{got:?}");

        let stencil = d2(TextureFormat::Stencil8, SAMPLED);
        let got = plan(
            &stencil,
            vk::Format::S8_UINT,
            &with_aspect(TextureAspect::StencilOnly),
        )
        .unwrap();
        assert!(got.aspect == vk::ImageAspectFlags::STENCIL, "{got:?}");

        let combined = d2(TextureFormat::Depth24PlusStencil8, SAMPLED);
        passes(&combined, &TextureViewDescriptor::new());
        rejected(&combined, &with_aspect(TextureAspect::DepthOnly));
        rejected(&combined, &with_aspect(TextureAspect::StencilOnly));
    }

    #[test]
    fn a_format_other_than_the_source_is_unsupported() {
        const SRGB: [TextureFormat; 1] = [TextureFormat::Rgba8UnormSrgb];
        let mut source = d2(TextureFormat::Rgba8Unorm, SAMPLED);
        source.view_formats = &SRGB;
        passes(&source, &TextureViewDescriptor::new());
        let mut desc = TextureViewDescriptor::new();
        desc.format = Some(TextureFormat::Rgba8UnormSrgb);
        rejected(&source, &desc);

        let planar = d2(TextureFormat::NV12, SAMPLED);
        rejected(&planar, &with_aspect(TextureAspect::Plane0));
    }

    #[test]
    fn dimensions_and_sample_counts_without_a_mapping_are_unsupported() {
        let rgba = TextureFormat::Rgba8Unorm;

        let cube = texture(TextureDimension::D2, 6, rgba, SAMPLED);
        passes(&cube, &view_of(TextureViewDimension::D2Array));
        rejected(&cube, &view_of(TextureViewDimension::Cube));
        rejected(&cube, &view_of(TextureViewDimension::CubeArray));

        let mut source = d2(rgba, TextureUsage::RENDER_ATTACHMENT);
        source.sample_count = 4;
        passes(&source, &view_of(TextureViewDimension::D2));
        rejected(&source, &view_of(TextureViewDimension::D2Array));

        source.sample_count = 2;
        rejected(&source, &view_of(TextureViewDimension::D2));
    }

    #[test]
    fn a_view_capable_texture_usage_is_required() {
        use TextureUsage as U;
        let rgba = TextureFormat::Rgba8Unorm;
        let all = TextureViewDescriptor::new();
        for usage in [U::COPY_SRC, U::COPY_DST, U::COPY_SRC | U::COPY_DST] {
            rejected(&d2(rgba, usage), &all);
        }
        for usage in [U::TEXTURE_BINDING, U::STORAGE_BINDING, U::RENDER_ATTACHMENT] {
            passes(&d2(rgba, usage | U::COPY_SRC), &all);
        }
        passes(&d2(TextureFormat::Depth32Float, U::RENDER_ATTACHMENT), &all);
        // image の用途に写せない用途。
        rejected(
            &d2(rgba, U::RENDER_ATTACHMENT | U::TRANSIENT_ATTACHMENT),
            &all,
        );

        // 見るのはテクスチャの用途で、view で絞った用途ではない。
        let mut narrowed = TextureViewDescriptor::new();
        narrowed.usage = Some(U::COPY_SRC);
        passes(&d2(rgba, U::TEXTURE_BINDING | U::COPY_SRC), &narrowed);
    }

    #[test]
    fn ranges_at_the_u32_limit_are_copied_as_is() {
        let mut source = texture(
            TextureDimension::D2,
            u32::MAX,
            TextureFormat::Rgba8Unorm,
            SAMPLED,
        );
        source.mip_level_count = u32::MAX;
        for (base, count) in [(0, u32::MAX), (u32::MAX - 1, 1)] {
            let mut desc = view_of(TextureViewDimension::D2Array);
            desc.base_mip_level = base;
            desc.mip_level_count = Some(count);
            desc.base_array_layer = base;
            desc.array_layer_count = Some(count);
            assert_eq!(
                plan(&source, vk::Format::R8G8B8A8_UNORM, &desc).unwrap(),
                spec(
                    vk::ImageViewType::TYPE_2D_ARRAY,
                    (base, count),
                    (base, count)
                )
            );
        }
    }
}

#[cfg(test)]
mod texture_view_request_tests {
    use std::cell::Cell;

    use fandhe_silicon_core::downlevel_key::DOWNLEVEL_CUBE_ARRAY_TEXTURES;
    use fandhe_silicon_core::feature_key::FEATURE_MULTISAMPLE_ARRAY;
    use fandhe_silicon_core::texture::TextureExtent;

    use super::super::{CapabilitySnapshot, vulkan_capability_of};
    use super::tests::{Recorder, choices, d2, memory, request_with};
    use super::*;

    const DEVICE: u64 = 1;
    const GENERATION: u64 = 7;

    /// 形式の要素を持たない能力の答え。機能の段階はどれも `level`。
    struct Bare {
        level: CapabilityLevel,
    }
    impl Capabilities for Bare {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            self.level
        }
        fn limits(&self) -> &LimitsTable {
            unreachable!()
        }
    }

    const BARE: Bare = Bare {
        level: CapabilityLevel::S2,
    };

    /// 実効の版 1.3 の `VulkanDevice` が返すのと同じ能力の答え。
    struct Captured;
    impl Capabilities for Captured {
        fn query(&self, feature: FeatureId) -> CapabilityLevel {
            self.query_ex(feature).level
        }
        fn limits(&self) -> &LimitsTable {
            unreachable!()
        }
        fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
            let snapshot = CapabilitySnapshot {
                api_version: vk::API_VERSION_1_3,
                subgroup: None,
                formats: None,
                compression: None,
                out_of_bounds: None,
            };
            vulkan_capability_of(Some(&snapshot), feature)
        }
    }

    fn texture(
        dimension: TextureDimension,
        (width, height, depth_or_array_layers): (u32, u32, u32),
        (mips, samples): (u32, u32),
        format: TextureFormat,
        usage: TextureUsage,
    ) -> TextureDescriptor<'static> {
        let size = TextureExtent {
            width,
            height,
            depth_or_array_layers,
        };
        let mut desc = TextureDescriptor::new(dimension, size, format, usage);
        desc.mip_level_count = mips;
        desc.sample_count = samples;
        desc
    }

    fn layered(layers: u32, mips: u32) -> TextureDescriptor<'static> {
        texture(
            TextureDimension::D2,
            (8, 8, layers),
            (mips, 1),
            TextureFormat::Rgba8Unorm,
            TextureUsage::TEXTURE_BINDING,
        )
    }

    /// 表に `desc` のテクスチャを入れ、その handle を返す。
    fn register(
        buffers: &mut Buffers,
        desc: &TextureDescriptor<'_>,
        depth_stencil: Option<&DepthStencilChoices>,
    ) -> TextureHandle {
        let calls = Recorder::new();
        let (checked, bytes) = request_with(&calls, desc, depth_stencil).unwrap();
        let id = create_and_register(
            &calls,
            memory(),
            &checked,
            bytes,
            buffers,
            GENERATION,
            |_| true,
        )
        .unwrap();
        TextureHandle::__backend_new(GENERATION, id, DEVICE, desc)
    }

    fn check<C: Capabilities>(
        buffers: &Buffers,
        caps: &C,
        handle: &TextureHandle,
        desc: &TextureViewDescriptor,
    ) -> Result<ViewSpec, ContractError> {
        check_view_request(
            caps,
            desc,
            true,
            || Ok(()),
            || buffers.textures.issued_source(DEVICE, handle),
        )
    }

    fn range(mips: (u32, Option<u32>), layers: (u32, Option<u32>)) -> TextureViewDescriptor {
        let mut desc = TextureViewDescriptor::new();
        (desc.base_mip_level, desc.mip_level_count) = mips;
        (desc.base_array_layer, desc.array_layer_count) = layers;
        desc
    }

    fn view_of(dimension: TextureViewDimension) -> TextureViewDescriptor {
        let mut desc = TextureViewDescriptor::new();
        desc.dimension = Some(dimension);
        desc
    }

    /// どのテクスチャでも core の検査が断る記述子。
    fn invalid_view() -> TextureViewDescriptor {
        range((100, Some(1)), (0, None))
    }

    fn assert_invalid(err: ContractError, prefix: &str) {
        assert!(
            matches!(&err, ContractError::InvalidArgument(m) if m.starts_with(prefix)),
            "{err:?}"
        );
    }

    fn assert_view_unsupported(err: ContractError) {
        assert!(
            matches!(
                err,
                ContractError::Unsupported {
                    op: "create_view",
                    backend: BACKEND
                }
            ),
            "{err:?}"
        );
    }

    #[test]
    fn a_lost_device_is_reported_before_the_handle_and_the_descriptor() {
        let buffers = Buffers::default();
        let foreign = TextureHandle::__backend_new(GENERATION, 1, DEVICE + 1, &layered(1, 1));
        let looked_up = Cell::new(false);
        let err = check_view_request(
            &BARE,
            &invalid_view(),
            true,
            || Err(ContractError::DeviceLost { generation: 9 }),
            || {
                looked_up.set(true);
                buffers.textures.issued_source(DEVICE, &foreign)
            },
        )
        .err()
        .unwrap();
        assert!(
            matches!(err, ContractError::DeviceLost { generation: 9 }),
            "{err:?}"
        );
        assert!(!looked_up.get());
    }

    #[test]
    fn a_device_below_1_3_is_unsupported_before_every_check() {
        let buffers = Buffers::default();
        let foreign = TextureHandle::__backend_new(GENERATION, 1, DEVICE + 1, &layered(1, 1));
        let reached = Cell::new(false);
        let err = check_view_request(
            &BARE,
            &invalid_view(),
            false,
            || {
                reached.set(true);
                Err(ContractError::DeviceLost { generation: 9 })
            },
            || {
                reached.set(true);
                buffers.textures.issued_source(DEVICE, &foreign)
            },
        )
        .err()
        .unwrap();
        assert_view_unsupported(err);
        assert!(!reached.get());
    }

    #[test]
    fn a_vulkan_device_stops_cube_array_and_multisample_array_at_the_capability_check() {
        let mut buffers = Buffers::default();
        let cubes = register(&mut buffers, &layered(6, 1), None);
        let multisample = texture(
            TextureDimension::D2,
            (8, 8, 1),
            (1, 4),
            TextureFormat::Rgba8Unorm,
            TextureUsage::RENDER_ATTACHMENT,
        );
        let samples = register(&mut buffers, &multisample, None);
        for (handle, dimension, key) in [
            (
                &cubes,
                TextureViewDimension::CubeArray,
                DOWNLEVEL_CUBE_ARRAY_TEXTURES,
            ),
            (
                &samples,
                TextureViewDimension::D2Array,
                FEATURE_MULTISAMPLE_ARRAY,
            ),
        ] {
            let err = check(&buffers, &Captured, handle, &view_of(dimension))
                .err()
                .unwrap();
            assert!(
                matches!(
                    err,
                    ContractError::CapabilityInsufficient {
                        feature,
                        actual: CapabilityLevel::Unsupported,
                        ..
                    } if feature == key
                ),
                "{err:?}"
            );
        }
        // `Cube` は能力の要素を持たず、写さない組で止まる。
        let err = check(
            &buffers,
            &Captured,
            &cubes,
            &view_of(TextureViewDimension::Cube),
        )
        .err()
        .unwrap();
        assert_view_unsupported(err);
    }

    #[test]
    fn a_foreign_handle_is_a_mismatch_before_the_descriptor() {
        let mut buffers = Buffers::default();
        let own = register(&mut buffers, &layered(1, 1), None);
        let foreign = TextureHandle::__backend_new(
            GENERATION,
            own.__backend_id(),
            DEVICE + 1,
            &layered(1, 1),
        );
        let err = check(&buffers, &BARE, &foreign, &invalid_view())
            .err()
            .unwrap();
        assert!(matches!(err, ContractError::DeviceMismatch), "{err:?}");
        assert_eq!(buffers.textures.len(), 1);
    }

    #[test]
    fn unknown_stale_and_destroyed_handles_are_rejected_before_the_descriptor() {
        let desc = layered(1, 1);
        let mut buffers = Buffers::default();
        let own = register(&mut buffers, &desc, None);
        let id = own.__backend_id();
        let forged = [
            TextureHandle::__backend_new(GENERATION, id + 1, DEVICE, &desc),
            TextureHandle::__backend_new(GENERATION + 1, id, DEVICE, &desc),
        ];
        for handle in &forged {
            let err = check(&buffers, &BARE, handle, &invalid_view())
                .err()
                .unwrap();
            assert_invalid(err, "create_view:");
            assert_eq!(buffers.textures.len(), 1);
        }
        assert!(take_texture(&mut buffers.textures, DEVICE, &own).is_some());
        let err = check(&buffers, &BARE, &own, &invalid_view()).err().unwrap();
        assert_invalid(err, "create_view:");
        assert_eq!(buffers.textures.len(), 0);
    }

    #[test]
    fn ranges_outside_the_texture_keep_the_core_error() {
        let mut buffers = Buffers::default();
        let handle = register(&mut buffers, &layered(4, 2), None);
        for desc in [
            range((2, Some(1)), (0, None)),
            range((0, Some(3)), (0, None)),
            range((0, None), (4, Some(1))),
            range((0, None), (0, Some(5))),
        ] {
            let err = check(&buffers, &BARE, &handle, &desc).err().unwrap();
            assert_invalid(err, "texture view [");
        }
        assert_eq!(buffers.textures.len(), 1);
    }

    #[test]
    fn the_recorded_values_decide_the_range_not_the_handle() {
        let mut buffers = Buffers::default();
        let small = register(&mut buffers, &layered(2, 1), None);
        let large = register(&mut buffers, &layered(4, 3), None);
        let mut last = range((2, Some(1)), (3, Some(1)));
        last.dimension = Some(TextureViewDimension::D2);

        let inflated =
            TextureHandle::__backend_new(GENERATION, small.__backend_id(), DEVICE, &layered(4, 3));
        let err = check(&buffers, &BARE, &inflated, &last).err().unwrap();
        assert_invalid(err, "texture view [");

        let shrunk =
            TextureHandle::__backend_new(GENERATION, large.__backend_id(), DEVICE, &layered(2, 1));
        let got = check(&buffers, &BARE, &shrunk, &last).unwrap();
        assert_eq!((got.base_mip_level, got.base_array_layer), (2, 3));
    }

    #[test]
    fn a_cube_array_view_is_checked_for_the_capability_then_not_mapped() {
        let mut buffers = Buffers::default();
        let handle = register(&mut buffers, &layered(6, 1), None);
        let cube_array = view_of(TextureViewDimension::CubeArray);
        let lacking = Bare {
            level: CapabilityLevel::Unsupported,
        };
        let err = check(&buffers, &lacking, &handle, &cube_array)
            .err()
            .unwrap();
        assert!(
            matches!(err, ContractError::CapabilityInsufficient { .. }),
            "{err:?}"
        );
        let err = check(&buffers, &BARE, &handle, &cube_array).err().unwrap();
        assert_view_unsupported(err);
        let err = check(
            &buffers,
            &BARE,
            &handle,
            &view_of(TextureViewDimension::Cube),
        )
        .err()
        .unwrap();
        assert_view_unsupported(err);
    }

    #[test]
    fn a_format_other_than_the_texture_is_refused_by_the_core_check() {
        let mut buffers = Buffers::default();
        let handle = register(&mut buffers, &layered(1, 1), None);
        let mut desc = TextureViewDescriptor::new();
        desc.format = Some(TextureFormat::Rgba8UnormSrgb);
        let err = check(&buffers, &BARE, &handle, &desc).err().unwrap();
        assert!(matches!(err, ContractError::InvalidArgument(_)), "{err:?}");
    }

    #[test]
    fn one_aspect_of_a_combined_format_and_a_multisample_array_are_not_mapped() {
        let recorded = choices(&[vk::Format::D24_UNORM_S8_UINT]);
        let mut buffers = Buffers::default();
        let combined = d2(
            TextureFormat::Depth24PlusStencil8,
            TextureUsage::TEXTURE_BINDING,
        );
        let handle = register(&mut buffers, &combined, Some(&recorded));
        for aspect in [TextureAspect::DepthOnly, TextureAspect::StencilOnly] {
            let mut desc = TextureViewDescriptor::new();
            desc.aspect = aspect;
            let err = check(&buffers, &BARE, &handle, &desc).err().unwrap();
            assert_view_unsupported(err);
        }

        let multisample = texture(
            TextureDimension::D2,
            (8, 8, 1),
            (1, 4),
            TextureFormat::Rgba8Unorm,
            TextureUsage::RENDER_ATTACHMENT,
        );
        let handle = register(&mut buffers, &multisample, None);
        let array = view_of(TextureViewDimension::D2Array);
        let err = check(&buffers, &BARE, &handle, &array).err().unwrap();
        assert_view_unsupported(err);
    }

    #[test]
    fn a_copy_only_texture_has_no_view() {
        let mut buffers = Buffers::default();
        let desc = d2(TextureFormat::Rgba8Unorm, TextureUsage::COPY_DST);
        let handle = register(&mut buffers, &desc, None);
        let err = check(&buffers, &BARE, &handle, &TextureViewDescriptor::new())
            .err()
            .unwrap();
        assert_view_unsupported(err);
        assert_eq!(buffers.textures.len(), 1);
    }

    #[test]
    fn attachment_and_storage_textures_pass_without_format_feature_answers() {
        use TextureDimension as Dim;
        use TextureFormat as F;
        use TextureUsage as U;
        let rgba = F::Rgba8Unorm;
        let cases = [
            texture(
                Dim::D1,
                (256, 1, 1),
                (1, 1),
                rgba,
                U::TEXTURE_BINDING | U::COPY_DST,
            ),
            texture(
                Dim::D2,
                (64, 32, 1),
                (7, 1),
                rgba,
                U::RENDER_ATTACHMENT | U::TEXTURE_BINDING,
            ),
            texture(
                Dim::D2,
                (16, 16, 6),
                (1, 1),
                F::R32Float,
                U::STORAGE_BINDING | U::COPY_SRC,
            ),
            texture(Dim::D2, (64, 64, 1), (1, 4), rgba, U::RENDER_ATTACHMENT),
            texture(
                Dim::D3,
                (16, 8, 4),
                (3, 1),
                F::Rgba16Float,
                U::TEXTURE_BINDING,
            ),
            texture(
                Dim::D2,
                (128, 128, 1),
                (1, 1),
                F::Depth16Unorm,
                U::RENDER_ATTACHMENT,
            ),
        ];
        let mut buffers = Buffers::default();
        for desc in &cases {
            let handle = register(&mut buffers, desc, None);
            let got = check(&buffers, &BARE, &handle, &TextureViewDescriptor::new());
            assert!(got.is_ok(), "{desc:?}: {got:?}");
        }
    }

    #[test]
    fn the_view_takes_the_format_selected_at_creation() {
        for selected in [vk::Format::X8_D24_UNORM_PACK32, vk::Format::D32_SFLOAT] {
            let recorded = choices(&[selected]);
            let mut buffers = Buffers::default();
            let desc = d2(TextureFormat::Depth24Plus, TextureUsage::TEXTURE_BINDING);
            let handle = register(&mut buffers, &desc, Some(&recorded));
            let (_, stored) = buffers.textures.issued_source(DEVICE, &handle).unwrap();
            assert!(stored == selected);
            let got = check(&buffers, &BARE, &handle, &TextureViewDescriptor::new()).unwrap();
            assert!(got.format == selected, "{got:?}");
        }
    }
}
