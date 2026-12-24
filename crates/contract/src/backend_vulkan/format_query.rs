//! Vulkan の背後実装のテクスチャの形式の鍵（`texformat:<形式>`）の値。
//!
//! 形式の鍵は機能の鍵の一覧と別の一覧なので、別の表 `TEXTURE_FORMAT_TABLE` で答える。値は `request` の中で 1 回だけ捕捉した
//! optimal tiling の形式特性と表だけから決め、`query` は下位の API を呼ばない。
//! BC・ETC2・EAC・ASTC の行は形式特性を読まず、物理 device の機能
//! `textureCompressionBC`・`textureCompressionETC2`・`textureCompressionASTC_LDR`（`Unorm`・`UnormSrgb`）・
//! `textureCompressionASTC_HDR`（`Hdr`）の真偽から決める。`Hdr` は捕捉が成り立たないとき（版が 1.1 未満）に `S0` を返す。
//! `R64Uint` の行は、拡張 `VK_EXT_shader_image_atomic_int64` を持つこと・`shaderImageInt64Atomics` が真であること・
//! `R64_UINT` の形式特性が `STORAGE_IMAGE` と `STORAGE_IMAGE_ATOMIC` を含むことのすべてがそろうとき `S2`、
//! 捕捉が成り立ってどれかが欠ければ `Unsupported` とし、捕捉が成り立たないとき（版が 1.1 未満）に `S0` を返す。
//! `NV12`・`P010` の行は、`samplerYcbcrConversion` が真であることと、2 平面の形式の形式特性が `SAMPLED_IMAGE`・
//! `TRANSFER_SRC`・`TRANSFER_DST` を含むことがそろうとき `S2`、捕捉が成り立ってどれかが欠ければ `Unsupported` とし、
//! 捕捉が成り立たないとき（版が 1.1 未満）に `S0` を返す。chroma の位置の bit は読まない。
//! 深度・ステンシルの 5 行は、候補の形式を順に見て、optimal tiling の形式特性が `DEPTH_STENCIL_ATTACHMENT` を含む最初の形式を
//! `request` で 1 回だけ選んで記録する（`select_depth_stencil`）。選べたら `S2`、どの候補も含まなければ `Unsupported`、
//! 捕捉が成り立たないとき（版が 1.1 未満）に `S0` を返す。値は記録だけから決め、`query` のたびに選び直さない。
//!
//! spec との対応: TASK-1322・TASK-1323・TASK-1324・TASK-1325・TASK-1326・TASK-1327・TASK-1328（ポインタ表記。説明は `docs/vulkan-texture-format-query.md`）。

use ash::vk;
use fandhe_silicon_core::capability::{
    CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
};
use fandhe_silicon_core::capability_table::{FeatureRow, find_row};
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::texture_format_key::{
    TEXFORMAT_ASTC_B4X4_HDR, TEXFORMAT_ASTC_B4X4_UNORM, TEXFORMAT_ASTC_B4X4_UNORM_SRGB,
    TEXFORMAT_ASTC_B5X4_HDR, TEXFORMAT_ASTC_B5X4_UNORM, TEXFORMAT_ASTC_B5X4_UNORM_SRGB,
    TEXFORMAT_ASTC_B5X5_HDR, TEXFORMAT_ASTC_B5X5_UNORM, TEXFORMAT_ASTC_B5X5_UNORM_SRGB,
    TEXFORMAT_ASTC_B6X5_HDR, TEXFORMAT_ASTC_B6X5_UNORM, TEXFORMAT_ASTC_B6X5_UNORM_SRGB,
    TEXFORMAT_ASTC_B6X6_HDR, TEXFORMAT_ASTC_B6X6_UNORM, TEXFORMAT_ASTC_B6X6_UNORM_SRGB,
    TEXFORMAT_ASTC_B8X5_HDR, TEXFORMAT_ASTC_B8X5_UNORM, TEXFORMAT_ASTC_B8X5_UNORM_SRGB,
    TEXFORMAT_ASTC_B8X6_HDR, TEXFORMAT_ASTC_B8X6_UNORM, TEXFORMAT_ASTC_B8X6_UNORM_SRGB,
    TEXFORMAT_ASTC_B8X8_HDR, TEXFORMAT_ASTC_B8X8_UNORM, TEXFORMAT_ASTC_B8X8_UNORM_SRGB,
    TEXFORMAT_ASTC_B10X5_HDR, TEXFORMAT_ASTC_B10X5_UNORM, TEXFORMAT_ASTC_B10X5_UNORM_SRGB,
    TEXFORMAT_ASTC_B10X6_HDR, TEXFORMAT_ASTC_B10X6_UNORM, TEXFORMAT_ASTC_B10X6_UNORM_SRGB,
    TEXFORMAT_ASTC_B10X8_HDR, TEXFORMAT_ASTC_B10X8_UNORM, TEXFORMAT_ASTC_B10X8_UNORM_SRGB,
    TEXFORMAT_ASTC_B10X10_HDR, TEXFORMAT_ASTC_B10X10_UNORM, TEXFORMAT_ASTC_B10X10_UNORM_SRGB,
    TEXFORMAT_ASTC_B12X10_HDR, TEXFORMAT_ASTC_B12X10_UNORM, TEXFORMAT_ASTC_B12X10_UNORM_SRGB,
    TEXFORMAT_ASTC_B12X12_HDR, TEXFORMAT_ASTC_B12X12_UNORM, TEXFORMAT_ASTC_B12X12_UNORM_SRGB,
    TEXFORMAT_BC1_RGBA_UNORM, TEXFORMAT_BC1_RGBA_UNORM_SRGB, TEXFORMAT_BC2_RGBA_UNORM,
    TEXFORMAT_BC2_RGBA_UNORM_SRGB, TEXFORMAT_BC3_RGBA_UNORM, TEXFORMAT_BC3_RGBA_UNORM_SRGB,
    TEXFORMAT_BC4_R_SNORM, TEXFORMAT_BC4_R_UNORM, TEXFORMAT_BC5_RG_SNORM, TEXFORMAT_BC5_RG_UNORM,
    TEXFORMAT_BC6H_RGB_FLOAT, TEXFORMAT_BC6H_RGB_UFLOAT, TEXFORMAT_BC7_RGBA_UNORM,
    TEXFORMAT_BC7_RGBA_UNORM_SRGB, TEXFORMAT_BGRA8_UNORM, TEXFORMAT_BGRA8_UNORM_SRGB,
    TEXFORMAT_DEPTH16_UNORM, TEXFORMAT_DEPTH24_PLUS, TEXFORMAT_DEPTH24_PLUS_STENCIL8,
    TEXFORMAT_DEPTH32_FLOAT_STENCIL8, TEXFORMAT_EAC_R11_SNORM, TEXFORMAT_EAC_R11_UNORM,
    TEXFORMAT_EAC_RG11_SNORM, TEXFORMAT_EAC_RG11_UNORM, TEXFORMAT_ETC2_RGB8_A1_UNORM,
    TEXFORMAT_ETC2_RGB8_A1_UNORM_SRGB, TEXFORMAT_ETC2_RGB8_UNORM, TEXFORMAT_ETC2_RGB8_UNORM_SRGB,
    TEXFORMAT_ETC2_RGBA8_UNORM, TEXFORMAT_ETC2_RGBA8_UNORM_SRGB, TEXFORMAT_NV12, TEXFORMAT_P010,
    TEXFORMAT_R8_SINT, TEXFORMAT_R8_SNORM, TEXFORMAT_R8_UINT, TEXFORMAT_R8_UNORM,
    TEXFORMAT_R16_FLOAT, TEXFORMAT_R16_SINT, TEXFORMAT_R16_SNORM, TEXFORMAT_R16_UINT,
    TEXFORMAT_R16_UNORM, TEXFORMAT_R32_FLOAT, TEXFORMAT_R32_SINT, TEXFORMAT_R32_UINT,
    TEXFORMAT_R64_UINT, TEXFORMAT_RG8_SINT, TEXFORMAT_RG8_SNORM, TEXFORMAT_RG8_UINT,
    TEXFORMAT_RG8_UNORM, TEXFORMAT_RG11B10_UFLOAT, TEXFORMAT_RG16_FLOAT, TEXFORMAT_RG16_SINT,
    TEXFORMAT_RG16_SNORM, TEXFORMAT_RG16_UINT, TEXFORMAT_RG16_UNORM, TEXFORMAT_RG32_FLOAT,
    TEXFORMAT_RG32_SINT, TEXFORMAT_RG32_UINT, TEXFORMAT_RGB9E5_UFLOAT, TEXFORMAT_RGB10A2_UINT,
    TEXFORMAT_RGB10A2_UNORM, TEXFORMAT_RGBA8_SINT, TEXFORMAT_RGBA8_SNORM, TEXFORMAT_RGBA8_UINT,
    TEXFORMAT_RGBA8_UNORM, TEXFORMAT_RGBA8_UNORM_SRGB, TEXFORMAT_RGBA16_FLOAT,
    TEXFORMAT_RGBA16_SINT, TEXFORMAT_RGBA16_SNORM, TEXFORMAT_RGBA16_UINT, TEXFORMAT_RGBA16_UNORM,
    TEXFORMAT_RGBA32_FLOAT, TEXFORMAT_RGBA32_SINT, TEXFORMAT_RGBA32_UINT, TEXFORMAT_STENCIL8,
};

use super::{
    ContractError, api_version_at_least_1_1, effective_api_version, version_parts, vk_failure,
};

/// 形式の鍵の行の規則。`ash` の `vk::Format` は `Debug` を持たないので、`Debug` を導出しない。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FormatRule {
    /// optimal tiling の形式特性が `SAMPLED_IMAGE` を含むとき `S2`、含まなければ `Unsupported`。
    SampledImage { format: vk::Format },
    /// 物理 device の圧縮形式の機能が真のとき `S2`、偽なら `Unsupported`。形式特性は読まない。
    Compression(CompressionKind),
    /// 64 ビット整数の image atomic。物理 device が拡張 `VK_EXT_shader_image_atomic_int64` を持ち、`shaderImageInt64Atomics` が真で、
    /// 形式特性が `STORAGE_IMAGE` と `STORAGE_IMAGE_ATOMIC` の両方を含むとき `S2`、捕捉が成り立ってどれかが欠ければ
    /// `Unsupported`。機能か形式特性の捕捉が無ければ `S0`。
    Int64ImageAtomic { format: vk::Format },
    /// 2 平面の ycbcr 形式。物理 device の `samplerYcbcrConversion` が真で、形式特性が `SAMPLED_IMAGE`・`TRANSFER_SRC`・
    /// `TRANSFER_DST` をすべて含むとき `S2`、捕捉が成り立ってどれかが欠ければ `Unsupported`。機能か形式特性の捕捉が無ければ `S0`。
    YcbcrSampled { format: vk::Format },
    /// 深度・ステンシルの形式。`candidates` の順に、形式特性が `DEPTH_STENCIL_ATTACHMENT` を含む最初の形式を `request` で選ぶ。
    /// 選べれば `S2`、どの候補も含まなければ `Unsupported`、選びの記録が無ければ `S0`。
    DepthStencil { candidates: &'static [vk::Format] },
}

/// 物理 device の機能の真偽（圧縮形式の行・`R64Uint`・`NV12`・`P010` の行が読む）。`CapabilitySnapshot` の `Copy`・`Eq` を保つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CompressionFeatures {
    /// `textureCompressionBC`。
    pub(super) bc: bool,
    /// `textureCompressionETC2`（ETC2・EAC の行が読む）。
    pub(super) etc2: bool,
    /// `textureCompressionASTC_LDR`（ASTC の `Unorm`・`UnormSrgb` の行が読む）。
    pub(super) astc_ldr: bool,
    /// `textureCompressionASTC_HDR`（ASTC の `Hdr` の行が読む）。`None` は捕捉が成り立たないこと（版が 1.1 未満）。
    pub(super) astc_hdr: Option<bool>,
    /// 拡張 `VK_EXT_shader_image_atomic_int64` を持ち、`shaderImageInt64Atomics` が真か（`R64Uint` の行が読む）。
    /// `None` は捕捉が成り立たないこと（版が 1.1 未満）。
    pub(super) image_int64_atomic: Option<bool>,
    /// `samplerYcbcrConversion` が真か（`NV12`・`P010` の行が読む）。`None` は捕捉が成り立たないこと（版が 1.1 未満）。
    pub(super) sampler_ycbcr_conversion: Option<bool>,
}

/// 圧縮形式の行が読む機能の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CompressionKind {
    /// `textureCompressionBC`。
    Bc,
    /// `textureCompressionETC2`。
    Etc2,
    /// `textureCompressionASTC_LDR`。
    AstcLdr,
    /// `textureCompressionASTC_HDR`。
    AstcHdr,
}

/// 物理 device の機能から圧縮形式の機能の真偽を作る純粋な関数。`open_device` から呼ばれる。
/// `astc_hdr` は [`capture_astc_hdr`]、`image_int64_atomic` は [`capture_image_int64_atomic`]、`sampler_ycbcr_conversion` は
/// [`capture_sampler_ycbcr_conversion`] の結果（捕捉が成り立たなければ `None`）。
pub(super) fn compression_features_of(
    supported: &vk::PhysicalDeviceFeatures,
    astc_hdr: Option<bool>,
    image_int64_atomic: Option<bool>,
    sampler_ycbcr_conversion: Option<bool>,
) -> CompressionFeatures {
    CompressionFeatures {
        bc: supported.texture_compression_bc == vk::TRUE,
        etc2: supported.texture_compression_etc2 == vk::TRUE,
        astc_ldr: supported.texture_compression_astc_ldr == vk::TRUE,
        astc_hdr,
        image_int64_atomic,
        sampler_ycbcr_conversion,
    }
}

/// ASTC の HDR の機能の捕捉。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct AstcHdrCapture {
    /// 機能の真偽。捕捉が成り立たなければ `None`。
    pub(super) supported: Option<bool>,
    /// 機能を有効にするとき、拡張 `VK_EXT_texture_compression_astc_hdr` の名前も有効にする（版が 1.3 未満で機能が真）。
    pub(super) needs_extension: bool,
}

/// ASTC の HDR の機能を捕捉する純粋な部分。実効の版が 1.1 未満なら何も呼ばず `None`。1.3 以上はコアなので
/// `read_feature` だけを 1 回呼ぶ。1.1 以上 1.3 未満は `list_extension` を 1 回呼び、拡張があるときだけ `read_feature` を呼ぶ
/// （無ければ偽）。一覧の取得の失敗は `Err`。`open_device` から呼ばれ、下位の呼び出しは閉包が担う。
pub(super) fn capture_astc_hdr(
    instance_version: u32,
    physical_version: u32,
    list_extension: impl FnOnce() -> Result<bool, vk::Result>,
    read_feature: impl FnOnce() -> bool,
) -> Result<AstcHdrCapture, ContractError> {
    let version = effective_api_version(instance_version, physical_version);
    if !api_version_at_least_1_1(version) {
        return Ok(AstcHdrCapture {
            supported: None,
            needs_extension: false,
        });
    }
    // `VK_EXT_texture_compression_astc_hdr` は Vulkan 1.3 でコアに入った（1.2 の機能の束には無い）。
    // 1.2 以下は拡張の一覧で確かめる。
    let core = {
        let (_, major, minor, _) = version_parts(version);
        (major, minor) >= (1, 3)
    };
    if core {
        return Ok(AstcHdrCapture {
            supported: Some(read_feature()),
            needs_extension: false,
        });
    }
    let listed =
        list_extension().map_err(|e| vk_failure("enumerate_device_extension_properties", e))?;
    let supported = listed && read_feature();
    Ok(AstcHdrCapture {
        supported: Some(supported),
        needs_extension: supported,
    })
}

/// 64 ビット整数の image atomic の捕捉。実効の版が 1.1 未満なら何も呼ばず `None`。1.1 以上は `list_extension` を 1 回呼び、
/// 拡張があるときだけ `read_feature` を 1 回呼ぶ（無ければ `Some(false)`）。一覧の取得の失敗は `Err`。
/// `open_device` から呼ばれ、下位の呼び出しは閉包が担う。
pub(super) fn capture_image_int64_atomic(
    instance_version: u32,
    physical_version: u32,
    list_extension: impl FnOnce() -> Result<bool, vk::Result>,
    read_feature: impl FnOnce() -> bool,
) -> Result<Option<bool>, ContractError> {
    if !api_version_at_least_1_1(effective_api_version(instance_version, physical_version)) {
        return Ok(None);
    }
    let listed =
        list_extension().map_err(|e| vk_failure("enumerate_device_extension_properties", e))?;
    Ok(Some(listed && read_feature()))
}

/// `samplerYcbcrConversion` の捕捉。実効の版が 1.1 未満なら呼ばず `None`。1.1 以上は 1.1 core の機能なので
/// `read_feature` を 1 回だけ呼ぶ。`open_device` から呼ばれ、下位の呼び出しは閉包が担う。
pub(super) fn capture_sampler_ycbcr_conversion(
    instance_version: u32,
    physical_version: u32,
    read_feature: impl FnOnce() -> bool,
) -> Option<bool> {
    if !api_version_at_least_1_1(effective_api_version(instance_version, physical_version)) {
        return None;
    }
    Some(read_feature())
}

/// 形式特性で決める行が読む bit。`SampledImage` の行は `SAMPLED_IMAGE`、`Int64ImageAtomic` の行は
/// `STORAGE_IMAGE` と `STORAGE_IMAGE_ATOMIC`、`YcbcrSampled` の行は `SAMPLED_IMAGE`・`TRANSFER_SRC`・`TRANSFER_DST`。
pub(super) const FORMAT_FEATURE_BITS: vk::FormatFeatureFlags =
    vk::FormatFeatureFlags::SAMPLED_IMAGE;

/// `Int64ImageAtomic` の行が読む bit。
const INT64_IMAGE_ATOMIC_BITS: vk::FormatFeatureFlags = vk::FormatFeatureFlags::from_raw(
    vk::FormatFeatureFlags::STORAGE_IMAGE.as_raw()
        | vk::FormatFeatureFlags::STORAGE_IMAGE_ATOMIC.as_raw(),
);

/// `YcbcrSampled` の行が読む bit。
const YCBCR_SAMPLED_BITS: vk::FormatFeatureFlags = vk::FormatFeatureFlags::from_raw(
    vk::FormatFeatureFlags::SAMPLED_IMAGE.as_raw()
        | vk::FormatFeatureFlags::TRANSFER_SRC.as_raw()
        | vk::FormatFeatureFlags::TRANSFER_DST.as_raw(),
);

/// `DepthStencil` の行が読む bit。
const DEPTH_STENCIL_BITS: vk::FormatFeatureFlags = vk::FormatFeatureFlags::DEPTH_STENCIL_ATTACHMENT;

/// `format` の行が読む bit。表に無い形式は `SAMPLED_IMAGE`。捕捉した値はこの bit だけに絞ってから保持する。
fn bits_read_for(format: vk::Format) -> vk::FormatFeatureFlags {
    let int64 = TEXTURE_FORMAT_TABLE
        .iter()
        .any(|row| matches!(row.rule, FormatRule::Int64ImageAtomic { format: f } if f == format));
    let ycbcr = TEXTURE_FORMAT_TABLE
        .iter()
        .any(|row| matches!(row.rule, FormatRule::YcbcrSampled { format: f } if f == format));
    if depth_stencil_texel_bytes(format).is_some() {
        DEPTH_STENCIL_BITS
    } else if int64 {
        INT64_IMAGE_ATOMIC_BITS
    } else if ycbcr {
        YCBCR_SAMPLED_BITS
    } else {
        FORMAT_FEATURE_BITS
    }
}

/// 深度・ステンシルの候補の形式と 1 テクセルのバイト数。
const DEPTH_STENCIL_CANDIDATES: [(vk::Format, u64); 6] = [
    (vk::Format::S8_UINT, 1),
    (vk::Format::D16_UNORM, 2),
    (vk::Format::X8_D24_UNORM_PACK32, 4),
    (vk::Format::D32_SFLOAT, 4),
    (vk::Format::D24_UNORM_S8_UINT, 4),
    (vk::Format::D32_SFLOAT_S8_UINT, 8),
];

/// 候補の形式の 1 テクセルのバイト数。候補でない形式は `None`。
pub(super) fn depth_stencil_texel_bytes(format: vk::Format) -> Option<u64> {
    DEPTH_STENCIL_CANDIDATES
        .iter()
        .find(|(f, _)| *f == format)
        .map(|(_, bytes)| *bytes)
}

/// 形式の鍵の別の表。行の `source` は一次資料の出どころ。
const SOURCE: &str =
    "Vulkan: vkGetPhysicalDeviceFormatProperties2 (optimalTilingFeatures SAMPLED_IMAGE)";

/// BC 系の行の `source`。
const BC_SOURCE: &str = "Vulkan: vkGetPhysicalDeviceFeatures (textureCompressionBC)";

/// ETC2・EAC の行の `source`。
const ETC2_SOURCE: &str = "Vulkan: vkGetPhysicalDeviceFeatures (textureCompressionETC2)";

/// ASTC の LDR の行の `source`。
const ASTC_LDR_SOURCE: &str = "Vulkan: vkGetPhysicalDeviceFeatures (textureCompressionASTC_LDR)";

/// ASTC の HDR の行の `source`。
const ASTC_HDR_SOURCE: &str = "Vulkan: vkGetPhysicalDeviceFeatures2 (textureCompressionASTC_HDR)";

/// `R64Uint` の行の `source`。
const INT64_IMAGE_ATOMIC_SOURCE: &str = "Vulkan: VK_EXT_shader_image_atomic_int64 (shaderImageInt64Atomics) + vkGetPhysicalDeviceFormatProperties2 (optimalTilingFeatures STORAGE_IMAGE | STORAGE_IMAGE_ATOMIC)";

/// 深度・ステンシルの行の `source`。
const DEPTH_STENCIL_SOURCE: &str =
    "Vulkan: vkGetPhysicalDeviceFormatProperties2 (optimalTilingFeatures DEPTH_STENCIL_ATTACHMENT)";

/// `NV12`・`P010` の行の `source`。
const YCBCR_SAMPLED_SOURCE: &str = "Vulkan: vkGetPhysicalDeviceFeatures2 (samplerYcbcrConversion) + vkGetPhysicalDeviceFormatProperties2 (optimalTilingFeatures SAMPLED_IMAGE | TRANSFER_SRC | TRANSFER_DST)";

macro_rules! bc_row {
    ($key:expr) => {
        FeatureRow {
            feature: $key,
            rule: FormatRule::Compression(CompressionKind::Bc),
            source: BC_SOURCE,
        }
    };
}

macro_rules! etc2_row {
    ($key:expr) => {
        FeatureRow {
            feature: $key,
            rule: FormatRule::Compression(CompressionKind::Etc2),
            source: ETC2_SOURCE,
        }
    };
}

macro_rules! astc_ldr_row {
    ($key:expr) => {
        FeatureRow {
            feature: $key,
            rule: FormatRule::Compression(CompressionKind::AstcLdr),
            source: ASTC_LDR_SOURCE,
        }
    };
}

macro_rules! astc_hdr_row {
    ($key:expr) => {
        FeatureRow {
            feature: $key,
            rule: FormatRule::Compression(CompressionKind::AstcHdr),
            source: ASTC_HDR_SOURCE,
        }
    };
}

macro_rules! row {
    ($key:expr, $format:expr) => {
        FeatureRow {
            feature: $key,
            rule: FormatRule::SampledImage { format: $format },
            source: SOURCE,
        }
    };
}

/// 8 ビット系 15 形式・16 ビット系 15 形式・32 ビット系 9 形式・詰め形式 4 形式・BC 系 14 形式・ETC2・EAC 10 形式・ASTC の `Unorm`・`UnormSrgb` 28 鍵・`Hdr` 14 鍵・`R64Uint` 1 鍵・`NV12`・`P010` 2 鍵・深度・ステンシル 5 鍵の行。
pub(super) static TEXTURE_FORMAT_TABLE: [FeatureRow<FormatRule>; 117] = [
    row!(TEXFORMAT_R8_UNORM, vk::Format::R8_UNORM),
    row!(TEXFORMAT_R8_SNORM, vk::Format::R8_SNORM),
    row!(TEXFORMAT_R8_UINT, vk::Format::R8_UINT),
    row!(TEXFORMAT_R8_SINT, vk::Format::R8_SINT),
    row!(TEXFORMAT_RG8_UNORM, vk::Format::R8G8_UNORM),
    row!(TEXFORMAT_RG8_SNORM, vk::Format::R8G8_SNORM),
    row!(TEXFORMAT_RG8_UINT, vk::Format::R8G8_UINT),
    row!(TEXFORMAT_RG8_SINT, vk::Format::R8G8_SINT),
    row!(TEXFORMAT_RGBA8_UNORM, vk::Format::R8G8B8A8_UNORM),
    row!(TEXFORMAT_RGBA8_UNORM_SRGB, vk::Format::R8G8B8A8_SRGB),
    row!(TEXFORMAT_RGBA8_SNORM, vk::Format::R8G8B8A8_SNORM),
    row!(TEXFORMAT_RGBA8_UINT, vk::Format::R8G8B8A8_UINT),
    row!(TEXFORMAT_RGBA8_SINT, vk::Format::R8G8B8A8_SINT),
    row!(TEXFORMAT_BGRA8_UNORM, vk::Format::B8G8R8A8_UNORM),
    row!(TEXFORMAT_BGRA8_UNORM_SRGB, vk::Format::B8G8R8A8_SRGB),
    row!(TEXFORMAT_R16_UINT, vk::Format::R16_UINT),
    row!(TEXFORMAT_R16_SINT, vk::Format::R16_SINT),
    row!(TEXFORMAT_R16_UNORM, vk::Format::R16_UNORM),
    row!(TEXFORMAT_R16_SNORM, vk::Format::R16_SNORM),
    row!(TEXFORMAT_R16_FLOAT, vk::Format::R16_SFLOAT),
    row!(TEXFORMAT_RG16_UINT, vk::Format::R16G16_UINT),
    row!(TEXFORMAT_RG16_SINT, vk::Format::R16G16_SINT),
    row!(TEXFORMAT_RG16_UNORM, vk::Format::R16G16_UNORM),
    row!(TEXFORMAT_RG16_SNORM, vk::Format::R16G16_SNORM),
    row!(TEXFORMAT_RG16_FLOAT, vk::Format::R16G16_SFLOAT),
    row!(TEXFORMAT_RGBA16_UINT, vk::Format::R16G16B16A16_UINT),
    row!(TEXFORMAT_RGBA16_SINT, vk::Format::R16G16B16A16_SINT),
    row!(TEXFORMAT_RGBA16_UNORM, vk::Format::R16G16B16A16_UNORM),
    row!(TEXFORMAT_RGBA16_SNORM, vk::Format::R16G16B16A16_SNORM),
    row!(TEXFORMAT_RGBA16_FLOAT, vk::Format::R16G16B16A16_SFLOAT),
    row!(TEXFORMAT_R32_UINT, vk::Format::R32_UINT),
    row!(TEXFORMAT_R32_SINT, vk::Format::R32_SINT),
    row!(TEXFORMAT_R32_FLOAT, vk::Format::R32_SFLOAT),
    row!(TEXFORMAT_RG32_UINT, vk::Format::R32G32_UINT),
    row!(TEXFORMAT_RG32_SINT, vk::Format::R32G32_SINT),
    row!(TEXFORMAT_RG32_FLOAT, vk::Format::R32G32_SFLOAT),
    row!(TEXFORMAT_RGBA32_UINT, vk::Format::R32G32B32A32_UINT),
    row!(TEXFORMAT_RGBA32_SINT, vk::Format::R32G32B32A32_SINT),
    row!(TEXFORMAT_RGBA32_FLOAT, vk::Format::R32G32B32A32_SFLOAT),
    row!(TEXFORMAT_RGB9E5_UFLOAT, vk::Format::E5B9G9R9_UFLOAT_PACK32),
    row!(TEXFORMAT_RGB10A2_UINT, vk::Format::A2B10G10R10_UINT_PACK32),
    row!(
        TEXFORMAT_RGB10A2_UNORM,
        vk::Format::A2B10G10R10_UNORM_PACK32
    ),
    row!(
        TEXFORMAT_RG11B10_UFLOAT,
        vk::Format::B10G11R11_UFLOAT_PACK32
    ),
    bc_row!(TEXFORMAT_BC1_RGBA_UNORM),
    bc_row!(TEXFORMAT_BC1_RGBA_UNORM_SRGB),
    bc_row!(TEXFORMAT_BC2_RGBA_UNORM),
    bc_row!(TEXFORMAT_BC2_RGBA_UNORM_SRGB),
    bc_row!(TEXFORMAT_BC3_RGBA_UNORM),
    bc_row!(TEXFORMAT_BC3_RGBA_UNORM_SRGB),
    bc_row!(TEXFORMAT_BC4_R_UNORM),
    bc_row!(TEXFORMAT_BC4_R_SNORM),
    bc_row!(TEXFORMAT_BC5_RG_UNORM),
    bc_row!(TEXFORMAT_BC5_RG_SNORM),
    bc_row!(TEXFORMAT_BC6H_RGB_UFLOAT),
    bc_row!(TEXFORMAT_BC6H_RGB_FLOAT),
    bc_row!(TEXFORMAT_BC7_RGBA_UNORM),
    bc_row!(TEXFORMAT_BC7_RGBA_UNORM_SRGB),
    etc2_row!(TEXFORMAT_ETC2_RGB8_UNORM),
    etc2_row!(TEXFORMAT_ETC2_RGB8_UNORM_SRGB),
    etc2_row!(TEXFORMAT_ETC2_RGB8_A1_UNORM),
    etc2_row!(TEXFORMAT_ETC2_RGB8_A1_UNORM_SRGB),
    etc2_row!(TEXFORMAT_ETC2_RGBA8_UNORM),
    etc2_row!(TEXFORMAT_ETC2_RGBA8_UNORM_SRGB),
    etc2_row!(TEXFORMAT_EAC_R11_UNORM),
    etc2_row!(TEXFORMAT_EAC_R11_SNORM),
    etc2_row!(TEXFORMAT_EAC_RG11_UNORM),
    etc2_row!(TEXFORMAT_EAC_RG11_SNORM),
    astc_ldr_row!(TEXFORMAT_ASTC_B4X4_UNORM),
    astc_ldr_row!(TEXFORMAT_ASTC_B4X4_UNORM_SRGB),
    astc_ldr_row!(TEXFORMAT_ASTC_B5X4_UNORM),
    astc_ldr_row!(TEXFORMAT_ASTC_B5X4_UNORM_SRGB),
    astc_ldr_row!(TEXFORMAT_ASTC_B5X5_UNORM),
    astc_ldr_row!(TEXFORMAT_ASTC_B5X5_UNORM_SRGB),
    astc_ldr_row!(TEXFORMAT_ASTC_B6X5_UNORM),
    astc_ldr_row!(TEXFORMAT_ASTC_B6X5_UNORM_SRGB),
    astc_ldr_row!(TEXFORMAT_ASTC_B6X6_UNORM),
    astc_ldr_row!(TEXFORMAT_ASTC_B6X6_UNORM_SRGB),
    astc_ldr_row!(TEXFORMAT_ASTC_B8X5_UNORM),
    astc_ldr_row!(TEXFORMAT_ASTC_B8X5_UNORM_SRGB),
    astc_ldr_row!(TEXFORMAT_ASTC_B8X6_UNORM),
    astc_ldr_row!(TEXFORMAT_ASTC_B8X6_UNORM_SRGB),
    astc_ldr_row!(TEXFORMAT_ASTC_B8X8_UNORM),
    astc_ldr_row!(TEXFORMAT_ASTC_B8X8_UNORM_SRGB),
    astc_ldr_row!(TEXFORMAT_ASTC_B10X5_UNORM),
    astc_ldr_row!(TEXFORMAT_ASTC_B10X5_UNORM_SRGB),
    astc_ldr_row!(TEXFORMAT_ASTC_B10X6_UNORM),
    astc_ldr_row!(TEXFORMAT_ASTC_B10X6_UNORM_SRGB),
    astc_ldr_row!(TEXFORMAT_ASTC_B10X8_UNORM),
    astc_ldr_row!(TEXFORMAT_ASTC_B10X8_UNORM_SRGB),
    astc_ldr_row!(TEXFORMAT_ASTC_B10X10_UNORM),
    astc_ldr_row!(TEXFORMAT_ASTC_B10X10_UNORM_SRGB),
    astc_ldr_row!(TEXFORMAT_ASTC_B12X10_UNORM),
    astc_ldr_row!(TEXFORMAT_ASTC_B12X10_UNORM_SRGB),
    astc_ldr_row!(TEXFORMAT_ASTC_B12X12_UNORM),
    astc_ldr_row!(TEXFORMAT_ASTC_B12X12_UNORM_SRGB),
    astc_hdr_row!(TEXFORMAT_ASTC_B4X4_HDR),
    astc_hdr_row!(TEXFORMAT_ASTC_B5X4_HDR),
    astc_hdr_row!(TEXFORMAT_ASTC_B5X5_HDR),
    astc_hdr_row!(TEXFORMAT_ASTC_B6X5_HDR),
    astc_hdr_row!(TEXFORMAT_ASTC_B6X6_HDR),
    astc_hdr_row!(TEXFORMAT_ASTC_B8X5_HDR),
    astc_hdr_row!(TEXFORMAT_ASTC_B8X6_HDR),
    astc_hdr_row!(TEXFORMAT_ASTC_B8X8_HDR),
    astc_hdr_row!(TEXFORMAT_ASTC_B10X5_HDR),
    astc_hdr_row!(TEXFORMAT_ASTC_B10X6_HDR),
    astc_hdr_row!(TEXFORMAT_ASTC_B10X8_HDR),
    astc_hdr_row!(TEXFORMAT_ASTC_B10X10_HDR),
    astc_hdr_row!(TEXFORMAT_ASTC_B12X10_HDR),
    astc_hdr_row!(TEXFORMAT_ASTC_B12X12_HDR),
    FeatureRow {
        feature: TEXFORMAT_R64_UINT,
        rule: FormatRule::Int64ImageAtomic {
            format: vk::Format::R64_UINT,
        },
        source: INT64_IMAGE_ATOMIC_SOURCE,
    },
    FeatureRow {
        feature: TEXFORMAT_NV12,
        rule: FormatRule::YcbcrSampled {
            format: vk::Format::G8_B8R8_2PLANE_420_UNORM,
        },
        source: YCBCR_SAMPLED_SOURCE,
    },
    FeatureRow {
        feature: TEXFORMAT_P010,
        rule: FormatRule::YcbcrSampled {
            format: vk::Format::G10X6_B10X6R10X6_2PLANE_420_UNORM_3PACK16,
        },
        source: YCBCR_SAMPLED_SOURCE,
    },
    FeatureRow {
        feature: TEXFORMAT_STENCIL8,
        rule: FormatRule::DepthStencil {
            candidates: &[
                vk::Format::S8_UINT,
                vk::Format::D24_UNORM_S8_UINT,
                vk::Format::D32_SFLOAT_S8_UINT,
            ],
        },
        source: DEPTH_STENCIL_SOURCE,
    },
    FeatureRow {
        feature: TEXFORMAT_DEPTH16_UNORM,
        rule: FormatRule::DepthStencil {
            candidates: &[vk::Format::D16_UNORM],
        },
        source: DEPTH_STENCIL_SOURCE,
    },
    FeatureRow {
        feature: TEXFORMAT_DEPTH24_PLUS,
        rule: FormatRule::DepthStencil {
            candidates: &[vk::Format::X8_D24_UNORM_PACK32, vk::Format::D32_SFLOAT],
        },
        source: DEPTH_STENCIL_SOURCE,
    },
    FeatureRow {
        feature: TEXFORMAT_DEPTH24_PLUS_STENCIL8,
        rule: FormatRule::DepthStencil {
            candidates: &[
                vk::Format::D24_UNORM_S8_UINT,
                vk::Format::D32_SFLOAT_S8_UINT,
            ],
        },
        source: DEPTH_STENCIL_SOURCE,
    },
    FeatureRow {
        feature: TEXFORMAT_DEPTH32_FLOAT_STENCIL8,
        rule: FormatRule::DepthStencil {
            candidates: &[vk::Format::D32_SFLOAT_S8_UINT],
        },
        source: DEPTH_STENCIL_SOURCE,
    },
];

/// 保持できる形式の数の上限。形式特性を読む行の形式と深度・ステンシルの候補を重ならない数まで入れられる大きさ。
const FORMAT_SLOTS: usize = TEXTURE_FORMAT_TABLE.len() + DEPTH_STENCIL_CANDIDATES.len();

/// 形式ごとの形式特性（その形式の行が読む bit に絞った値）。`CapabilitySnapshot` の `Copy`・`Eq` を保つため固定長で持つ。
/// `ash` の flag の型は `Debug` を持たないので、`Debug` を導出しない。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct FormatSnapshot {
    entries: [(vk::Format, vk::FormatFeatureFlags); FORMAT_SLOTS],
    len: usize,
    /// 深度・ステンシルの 5 鍵の選び。捕捉を作るときに 1 回だけ作り、値と作成が同じ記録を使う。
    depth_stencil: DepthStencilChoices,
}

impl FormatSnapshot {
    /// `capture_format_features` が 1 回だけ作った深度・ステンシルの選びの記録。作成はこの値を写して使い、選び直さない。
    pub(super) fn depth_stencil(&self) -> DepthStencilChoices {
        self.depth_stencil
    }

    /// 捕捉した `format` の形式特性が `DEPTH_STENCIL_ATTACHMENT` を含むか。捕捉に無い形式は偽。
    #[cfg(feature = "graphics")]
    pub(super) fn supports_depth_stencil_attachment(&self, format: vk::Format) -> bool {
        self.features_of(format)
            .is_some_and(|features| features.contains(DEPTH_STENCIL_BITS))
    }

    fn features_of(&self, format: vk::Format) -> Option<vk::FormatFeatureFlags> {
        self.entries[..self.len]
            .iter()
            .find(|(f, _)| *f == format)
            .map(|(_, flags)| *flags)
    }
}

/// 形式特性を読む行の `vk::Format` を順に出す。`open_device` が捕捉する形式の一覧に使う。
pub(super) fn table_formats() -> impl Iterator<Item = vk::Format> {
    TEXTURE_FORMAT_TABLE
        .iter()
        .filter_map(|row| match row.rule {
            FormatRule::SampledImage { format }
            | FormatRule::Int64ImageAtomic { format }
            | FormatRule::YcbcrSampled { format } => Some(format),
            FormatRule::Compression(_) | FormatRule::DepthStencil { .. } => None,
        })
}

/// 深度・ステンシルの候補の形式を、重複なしで決まった順に出す。
fn depth_stencil_candidate_formats() -> impl Iterator<Item = vk::Format> {
    DEPTH_STENCIL_CANDIDATES.iter().map(|(format, _)| *format)
}

/// `open_device` が捕捉する形式の一覧。形式特性を読む行の形式のあとに深度・ステンシルの候補が続く。
pub(super) fn captured_formats() -> impl Iterator<Item = vk::Format> {
    table_formats().chain(depth_stencil_candidate_formats())
}

/// 深度・ステンシルの 1 行の選び。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DepthStencilChoice {
    /// 候補の順に見て最初に `DEPTH_STENCIL_ATTACHMENT` を含んだ形式。
    Selected(vk::Format),
    /// どの候補も `DEPTH_STENCIL_ATTACHMENT` を含まない。
    NoCandidate,
    /// 形式特性の捕捉に候補が無い。
    NotCaptured,
}

/// 深度・ステンシルの 5 鍵ごとの選びの記録。`capture_format_features` が 1 回だけ作り、値と作成が同じ記録を使う。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct DepthStencilChoices {
    entries: [(FeatureId, DepthStencilChoice); 5],
}

impl DepthStencilChoices {
    /// どの鍵も記録が無い状態。
    fn unselected() -> Self {
        DepthStencilChoices {
            entries: [(TEXFORMAT_STENCIL8, DepthStencilChoice::NotCaptured); 5],
        }
    }

    /// `feature` の選び。深度・ステンシルの 5 鍵以外は `None`。
    pub(super) fn choice_of(&self, feature: FeatureId) -> Option<DepthStencilChoice> {
        self.entries
            .iter()
            .find(|(key, _)| *key == feature)
            .map(|(_, choice)| *choice)
    }

    /// 選んだ形式。選べていない鍵は `None`。
    pub(super) fn selected_format(&self, feature: FeatureId) -> Option<vk::Format> {
        match self.choice_of(feature)? {
            DepthStencilChoice::Selected(format) => Some(format),
            DepthStencilChoice::NoCandidate | DepthStencilChoice::NotCaptured => None,
        }
    }
}

/// 捕捉した形式特性から、深度・ステンシルの行ごとに候補の順で最初の形式を選ぶ純粋な関数。下位の API を呼ばない。
fn select_depth_stencil(formats: &FormatSnapshot) -> DepthStencilChoices {
    let mut chosen = DepthStencilChoices::unselected();
    let mut next = 0;
    for row in &TEXTURE_FORMAT_TABLE {
        let FormatRule::DepthStencil { candidates } = row.rule else {
            continue;
        };
        // 候補のどれかが未捕捉なら、選びを確定せず NotCaptured にする。
        let mut choice = if candidates
            .iter()
            .all(|format| formats.features_of(*format).is_some())
        {
            DepthStencilChoice::NoCandidate
        } else {
            DepthStencilChoice::NotCaptured
        };
        if choice == DepthStencilChoice::NoCandidate {
            for format in candidates {
                if formats
                    .features_of(*format)
                    .is_some_and(|features| features.contains(DEPTH_STENCIL_BITS))
                {
                    choice = DepthStencilChoice::Selected(*format);
                    break;
                }
            }
        }
        chosen.entries[next] = (row.feature, choice);
        next += 1;
    }
    chosen
}

/// 形式特性の捕捉を作る純粋な部分。実効の版が 1.1 以上のときだけ、同じ `vk::Format` ごとに 1 回 `read` を呼び、
/// 1.1 未満（variant が 0 以外を含む）では呼ばずに `None` を返す。読んだ値はその形式の行が読む bit に絞って保持する。
/// `open_device` から呼ばれ、下位の呼び出しは `read` が担う。
pub(super) fn capture_format_features(
    instance_version: u32,
    physical_version: u32,
    formats: impl IntoIterator<Item = vk::Format>,
    mut read: impl FnMut(vk::Format) -> vk::FormatFeatureFlags,
) -> Option<FormatSnapshot> {
    if !api_version_at_least_1_1(effective_api_version(instance_version, physical_version)) {
        return None;
    }
    let mut snapshot = FormatSnapshot {
        entries: [(vk::Format::UNDEFINED, vk::FormatFeatureFlags::empty()); FORMAT_SLOTS],
        len: 0,
        depth_stencil: DepthStencilChoices::unselected(),
    };
    for format in formats {
        if snapshot.features_of(format).is_some() || snapshot.len == FORMAT_SLOTS {
            continue;
        }
        snapshot.entries[snapshot.len] = (format, read(format) & bits_read_for(format));
        snapshot.len += 1;
    }
    snapshot.depth_stencil = select_depth_stencil(&snapshot);
    Some(snapshot)
}

/// 実際に読んだ値から決めた答え。真なら `S2`、偽なら `Unsupported`。
fn runtime_value(supported: bool) -> CapabilityQuery {
    if supported {
        CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: Some(CapabilityEvidence::RuntimeApi),
        }
    } else {
        CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            evidence: Some(CapabilityEvidence::RuntimeApi),
        }
    }
}

/// 捕捉が無いときの答え。`S0`（理由・根拠なし）。
fn not_captured() -> CapabilityQuery {
    CapabilityQuery {
        level: CapabilityLevel::S0,
        unsupported_reason: None,
        evidence: None,
    }
}

/// 形式の鍵の値。表に行の無い鍵は `None`。形式特性の行は、捕捉が無い、または捕捉にその形式が無ければ `S0`。
/// 圧縮形式の行は、機能の捕捉が無ければ `S0`。`R64Uint` の行は、機能と形式特性の両方の捕捉があるときだけ `S2` か `Unsupported`、
/// どちらかが無ければ `S0`。`NV12`・`P010` の行も同じ形で、機能は `samplerYcbcrConversion`。深度・ステンシルの行は選びの記録だけから決める。同じ機能に結んだ鍵は同じ値を返す。`vulkan_capability_of` から呼ばれる。下位の API を呼ばない。
pub(super) fn format_query_of(
    formats: Option<&FormatSnapshot>,
    compression: Option<CompressionFeatures>,
    feature: FeatureId,
) -> Option<CapabilityQuery> {
    let row = find_row(&TEXTURE_FORMAT_TABLE, feature)?;
    Some(match row.rule {
        FormatRule::SampledImage { format } => match formats.and_then(|s| s.features_of(format)) {
            Some(features) => {
                runtime_value(features.contains(vk::FormatFeatureFlags::SAMPLED_IMAGE))
            }
            None => not_captured(),
        },
        FormatRule::Int64ImageAtomic { format } => {
            let bits = formats.and_then(|s| s.features_of(format));
            match (bits, compression.and_then(|c| c.image_int64_atomic)) {
                (Some(bits), Some(feature)) => {
                    runtime_value(feature && bits.contains(INT64_IMAGE_ATOMIC_BITS))
                }
                _ => not_captured(),
            }
        }
        FormatRule::YcbcrSampled { format } => {
            let bits = formats.and_then(|s| s.features_of(format));
            match (bits, compression.and_then(|c| c.sampler_ycbcr_conversion)) {
                (Some(bits), Some(feature)) => {
                    runtime_value(feature && bits.contains(YCBCR_SAMPLED_BITS))
                }
                _ => not_captured(),
            }
        }
        FormatRule::DepthStencil { .. } => {
            match formats.and_then(|s| s.depth_stencil.choice_of(feature)) {
                Some(DepthStencilChoice::Selected(_)) => runtime_value(true),
                Some(DepthStencilChoice::NoCandidate) => runtime_value(false),
                Some(DepthStencilChoice::NotCaptured) | None => not_captured(),
            }
        }
        FormatRule::Compression(kind) => match compression {
            Some(c) => match kind {
                CompressionKind::Bc => runtime_value(c.bc),
                CompressionKind::Etc2 => runtime_value(c.etc2),
                CompressionKind::AstcLdr => runtime_value(c.astc_ldr),
                CompressionKind::AstcHdr => c.astc_hdr.map_or_else(not_captured, runtime_value),
            },
            None => not_captured(),
        },
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use fandhe_silicon_core::feature_key::FEATURE_SUBGROUP;

    const V1_0: u32 = 1 << 22;
    const V1_1: u32 = (1 << 22) | (1 << 12);

    fn capture(flags: vk::FormatFeatureFlags) -> FormatSnapshot {
        capture_format_features(V1_1, V1_1, table_formats(), |_| flags).expect("captured")
    }

    #[test]
    fn without_capture_every_row_is_s0() {
        for row in &TEXTURE_FORMAT_TABLE {
            let q = format_query_of(None, None, row.feature).expect("row");
            assert_eq!(q.level, CapabilityLevel::S0);
            assert_eq!(q.unsupported_reason, None);
            assert_eq!(q.evidence, None);
        }
    }

    #[test]
    fn sampled_image_is_s2_and_its_absence_is_unsupported() {
        let yes = capture(vk::FormatFeatureFlags::SAMPLED_IMAGE);
        let no = capture(vk::FormatFeatureFlags::BLIT_SRC);
        for row in sampled_rows() {
            let q = format_query_of(Some(&yes), None, row.feature).expect("row");
            assert_eq!(q.level, CapabilityLevel::S2);
            assert_eq!(q.unsupported_reason, None);
            assert_eq!(q.evidence, Some(CapabilityEvidence::RuntimeApi));
            let q = format_query_of(Some(&no), None, row.feature).expect("row");
            assert_eq!(q.level, CapabilityLevel::Unsupported);
            assert_eq!(q.unsupported_reason, Some(UnsupportedReason::NotSupported));
            assert_eq!(q.evidence, Some(CapabilityEvidence::RuntimeApi));
        }
    }

    #[test]
    fn unread_bits_are_dropped_before_keeping() {
        let noisy = vk::FormatFeatureFlags::SAMPLED_IMAGE
            | vk::FormatFeatureFlags::BLIT_SRC
            | vk::FormatFeatureFlags::COLOR_ATTACHMENT;
        assert!(capture(noisy) == capture(vk::FormatFeatureFlags::SAMPLED_IMAGE));
    }

    #[test]
    fn capture_reads_once_per_format_and_only_from_1_1() {
        let calls = Cell::new(0);
        let read = |_| {
            calls.set(calls.get() + 1);
            vk::FormatFeatureFlags::empty()
        };
        assert!(capture_format_features(V1_0, V1_1, table_formats(), read).is_none());
        assert!(capture_format_features(V1_1, V1_0, table_formats(), read).is_none());
        assert!(capture_format_features(V1_1, V1_1 | (1 << 29), table_formats(), read).is_none());
        assert_eq!(calls.get(), 0);
        let doubled = table_formats().chain(table_formats());
        assert!(capture_format_features(V1_1, V1_1, doubled, read).is_some());
        assert_eq!(calls.get(), table_formats().count());
    }

    #[test]
    fn keys_without_a_row_return_none() {
        use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;
        let s = capture(vk::FormatFeatureFlags::SAMPLED_IMAGE);
        assert!(format_query_of(Some(&s), None, FEATURE_SUBGROUP).is_none());
        let missing = TEXTURE_FORMAT_QUERY_KEYS
            .iter()
            .copied()
            .find(|k| find_row(&TEXTURE_FORMAT_TABLE, *k).is_none())
            .expect("a key without a row");
        assert!(format_query_of(Some(&s), None, missing).is_none());
    }

    type CoreFormat = fandhe_silicon_core::texture_format::TextureFormat;

    /// 鍵は `TextureFormat::all()` と `TEXTURE_FORMAT_QUERY_KEYS` を同じ順に突き合わせて引く。
    fn keys_of(wanted: &[CoreFormat]) -> Vec<(CoreFormat, FeatureId)> {
        use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;
        let pairs: Vec<_> = CoreFormat::all()
            .iter()
            .copied()
            .zip(TEXTURE_FORMAT_QUERY_KEYS.iter().copied())
            .collect();
        wanted
            .iter()
            .map(|f| {
                let (_, key) = pairs.iter().find(|(g, _)| g == f).expect("format key");
                (*f, *key)
            })
            .collect()
    }

    /// 8 ビット系 15 形式。
    fn eight_bit_formats() -> Vec<(CoreFormat, FeatureId)> {
        use CoreFormat as F;
        keys_of(&[
            F::R8Unorm,
            F::R8Snorm,
            F::R8Uint,
            F::R8Sint,
            F::Rg8Unorm,
            F::Rg8Snorm,
            F::Rg8Uint,
            F::Rg8Sint,
            F::Rgba8Unorm,
            F::Rgba8UnormSrgb,
            F::Rgba8Snorm,
            F::Rgba8Uint,
            F::Rgba8Sint,
            F::Bgra8Unorm,
            F::Bgra8UnormSrgb,
        ])
    }

    /// 16 ビット系 15 形式。
    fn sixteen_bit_formats() -> Vec<(CoreFormat, FeatureId)> {
        use CoreFormat as F;
        keys_of(&[
            F::R16Uint,
            F::R16Sint,
            F::R16Unorm,
            F::R16Snorm,
            F::R16Float,
            F::Rg16Uint,
            F::Rg16Sint,
            F::Rg16Unorm,
            F::Rg16Snorm,
            F::Rg16Float,
            F::Rgba16Uint,
            F::Rgba16Sint,
            F::Rgba16Unorm,
            F::Rgba16Snorm,
            F::Rgba16Float,
        ])
    }

    /// 32 ビット系 9 形式と詰め形式 4 形式。
    fn thirty_two_bit_and_packed_formats() -> Vec<(CoreFormat, FeatureId)> {
        use CoreFormat as F;
        keys_of(&[
            F::R32Uint,
            F::R32Sint,
            F::R32Float,
            F::Rg32Uint,
            F::Rg32Sint,
            F::Rg32Float,
            F::Rgba32Uint,
            F::Rgba32Sint,
            F::Rgba32Float,
            F::Rgb9e5Ufloat,
            F::Rgb10a2Uint,
            F::Rgb10a2Unorm,
            F::Rg11b10Ufloat,
        ])
    }

    /// BC 系 14 形式。
    fn bc_formats() -> Vec<(CoreFormat, FeatureId)> {
        use CoreFormat as F;
        keys_of(&[
            F::Bc1RgbaUnorm,
            F::Bc1RgbaUnormSrgb,
            F::Bc2RgbaUnorm,
            F::Bc2RgbaUnormSrgb,
            F::Bc3RgbaUnorm,
            F::Bc3RgbaUnormSrgb,
            F::Bc4RUnorm,
            F::Bc4RSnorm,
            F::Bc5RgUnorm,
            F::Bc5RgSnorm,
            F::Bc6hRgbUfloat,
            F::Bc6hRgbFloat,
            F::Bc7RgbaUnorm,
            F::Bc7RgbaUnormSrgb,
        ])
    }

    /// 形式特性で決める行だけ。
    fn sampled_rows() -> impl Iterator<Item = &'static FeatureRow<FormatRule>> {
        TEXTURE_FORMAT_TABLE
            .iter()
            .filter(|r| matches!(r.rule, FormatRule::SampledImage { .. }))
    }

    /// 形式特性で決める行の形式の組（作成の表と突き合わせる 43 形式）。
    fn table_core_formats() -> Vec<(CoreFormat, FeatureId)> {
        let mut all = eight_bit_formats();
        all.extend(sixteen_bit_formats());
        all.extend(thirty_two_bit_and_packed_formats());
        all
    }

    /// 3 つの機能を同じ値にした組。
    fn all_features(on: bool) -> CompressionFeatures {
        CompressionFeatures {
            bc: on,
            etc2: on,
            astc_ldr: on,
            astc_hdr: Some(on),
            image_int64_atomic: Some(on),
            sampler_ycbcr_conversion: Some(on),
        }
    }

    fn s0() -> CapabilityQuery {
        CapabilityQuery {
            level: CapabilityLevel::S0,
            unsupported_reason: None,
            evidence: None,
        }
    }

    fn s2() -> CapabilityQuery {
        CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: Some(CapabilityEvidence::RuntimeApi),
        }
    }

    fn unsupported() -> CapabilityQuery {
        CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            evidence: Some(CapabilityEvidence::RuntimeApi),
        }
    }

    /// ETC2・EAC の 10 鍵。
    fn etc2_keys() -> Vec<FeatureId> {
        use fandhe_silicon_core::texture_format_key as k;
        [
            k::TEXFORMAT_ETC2_RGB8_UNORM,
            k::TEXFORMAT_ETC2_RGB8_UNORM_SRGB,
            k::TEXFORMAT_ETC2_RGB8_A1_UNORM,
            k::TEXFORMAT_ETC2_RGB8_A1_UNORM_SRGB,
            k::TEXFORMAT_ETC2_RGBA8_UNORM,
            k::TEXFORMAT_ETC2_RGBA8_UNORM_SRGB,
            k::TEXFORMAT_EAC_R11_UNORM,
            k::TEXFORMAT_EAC_R11_SNORM,
            k::TEXFORMAT_EAC_RG11_UNORM,
            k::TEXFORMAT_EAC_RG11_SNORM,
        ]
        .to_vec()
    }

    /// ASTC の `Unorm`・`UnormSrgb` の 28 鍵。
    fn astc_ldr_keys() -> Vec<FeatureId> {
        use fandhe_silicon_core::texture_format_key as k;
        [
            k::TEXFORMAT_ASTC_B4X4_UNORM,
            k::TEXFORMAT_ASTC_B4X4_UNORM_SRGB,
            k::TEXFORMAT_ASTC_B5X4_UNORM,
            k::TEXFORMAT_ASTC_B5X4_UNORM_SRGB,
            k::TEXFORMAT_ASTC_B5X5_UNORM,
            k::TEXFORMAT_ASTC_B5X5_UNORM_SRGB,
            k::TEXFORMAT_ASTC_B6X5_UNORM,
            k::TEXFORMAT_ASTC_B6X5_UNORM_SRGB,
            k::TEXFORMAT_ASTC_B6X6_UNORM,
            k::TEXFORMAT_ASTC_B6X6_UNORM_SRGB,
            k::TEXFORMAT_ASTC_B8X5_UNORM,
            k::TEXFORMAT_ASTC_B8X5_UNORM_SRGB,
            k::TEXFORMAT_ASTC_B8X6_UNORM,
            k::TEXFORMAT_ASTC_B8X6_UNORM_SRGB,
            k::TEXFORMAT_ASTC_B8X8_UNORM,
            k::TEXFORMAT_ASTC_B8X8_UNORM_SRGB,
            k::TEXFORMAT_ASTC_B10X5_UNORM,
            k::TEXFORMAT_ASTC_B10X5_UNORM_SRGB,
            k::TEXFORMAT_ASTC_B10X6_UNORM,
            k::TEXFORMAT_ASTC_B10X6_UNORM_SRGB,
            k::TEXFORMAT_ASTC_B10X8_UNORM,
            k::TEXFORMAT_ASTC_B10X8_UNORM_SRGB,
            k::TEXFORMAT_ASTC_B10X10_UNORM,
            k::TEXFORMAT_ASTC_B10X10_UNORM_SRGB,
            k::TEXFORMAT_ASTC_B12X10_UNORM,
            k::TEXFORMAT_ASTC_B12X10_UNORM_SRGB,
            k::TEXFORMAT_ASTC_B12X12_UNORM,
            k::TEXFORMAT_ASTC_B12X12_UNORM_SRGB,
        ]
        .to_vec()
    }

    /// ASTC の `Hdr` の 14 鍵。
    fn astc_hdr_keys() -> Vec<FeatureId> {
        use fandhe_silicon_core::texture_format_key as k;
        [
            k::TEXFORMAT_ASTC_B4X4_HDR,
            k::TEXFORMAT_ASTC_B5X4_HDR,
            k::TEXFORMAT_ASTC_B5X5_HDR,
            k::TEXFORMAT_ASTC_B6X5_HDR,
            k::TEXFORMAT_ASTC_B6X6_HDR,
            k::TEXFORMAT_ASTC_B8X5_HDR,
            k::TEXFORMAT_ASTC_B8X6_HDR,
            k::TEXFORMAT_ASTC_B8X8_HDR,
            k::TEXFORMAT_ASTC_B10X5_HDR,
            k::TEXFORMAT_ASTC_B10X6_HDR,
            k::TEXFORMAT_ASTC_B10X8_HDR,
            k::TEXFORMAT_ASTC_B10X10_HDR,
            k::TEXFORMAT_ASTC_B12X10_HDR,
            k::TEXFORMAT_ASTC_B12X12_HDR,
        ]
        .to_vec()
    }

    #[test]
    fn table_keys_are_the_listed_formats() {
        use std::collections::HashSet;
        let sixteen: HashSet<FeatureId> = sixteen_bit_formats().iter().map(|(_, k)| *k).collect();
        let wide: HashSet<FeatureId> = thirty_two_bit_and_packed_formats()
            .iter()
            .map(|(_, k)| *k)
            .collect();
        let bc: HashSet<FeatureId> = bc_formats().iter().map(|(_, k)| *k).collect();
        let mut expected: HashSet<FeatureId> =
            table_core_formats().iter().map(|(_, k)| *k).collect();
        assert_eq!(expected.len(), 43);
        assert_eq!(bc.len(), 14);
        expected.extend(bc);
        expected.extend(etc2_keys());
        expected.extend(astc_ldr_keys());
        expected.extend(astc_hdr_keys());
        expected.insert(fandhe_silicon_core::texture_format_key::TEXFORMAT_R64_UINT);
        expected.insert(fandhe_silicon_core::texture_format_key::TEXFORMAT_NV12);
        expected.insert(fandhe_silicon_core::texture_format_key::TEXFORMAT_P010);
        expected.extend(depth_keys());
        let listed: HashSet<FeatureId> = TEXTURE_FORMAT_TABLE.iter().map(|r| r.feature).collect();
        assert_eq!(TEXTURE_FORMAT_TABLE.len(), 117);
        assert_eq!(sixteen.len(), 15);
        assert_eq!(wide.len(), 13);
        assert_eq!(expected.len(), 117);
        assert!(listed == expected);
        for key in sixteen.iter().chain(wide.iter()) {
            let count = TEXTURE_FORMAT_TABLE
                .iter()
                .filter(|r| r.feature == *key)
                .count();
            assert_eq!(count, 1);
        }
    }

    #[test]
    fn table_formats_match_the_creation_table() {
        use super::super::texture::FORMATS;
        // `FORMATS` に行の無い 16 ビット正規化 6 形式の期待の対応。
        let not_created = [
            (CoreFormat::R16Unorm, vk::Format::R16_UNORM),
            (CoreFormat::R16Snorm, vk::Format::R16_SNORM),
            (CoreFormat::Rg16Unorm, vk::Format::R16G16_UNORM),
            (CoreFormat::Rg16Snorm, vk::Format::R16G16_SNORM),
            (CoreFormat::Rgba16Unorm, vk::Format::R16G16B16A16_UNORM),
            (CoreFormat::Rgba16Snorm, vk::Format::R16G16B16A16_SNORM),
        ];
        let by_key = table_core_formats();
        let mut without_creation_row = Vec::new();
        for row in sampled_rows() {
            let FormatRule::SampledImage { format } = row.rule else {
                unreachable!()
            };
            let (core_format, _) = by_key
                .iter()
                .find(|(_, k)| *k == row.feature)
                .expect("key of the row");
            match FORMATS.iter().find(|(f, _, _)| f == core_format) {
                Some((_, created, _)) => {
                    assert_eq!(created.as_raw(), format.as_raw(), "{core_format:?}");
                }
                None => {
                    let (_, expected) = not_created
                        .iter()
                        .find(|(f, _)| f == core_format)
                        .unwrap_or_else(|| panic!("no expected format for {core_format:?}"));
                    assert_eq!(expected.as_raw(), format.as_raw(), "{core_format:?}");
                    without_creation_row.push(*core_format);
                }
            }
        }
        assert_eq!(without_creation_row.len(), not_created.len());
        for (f, _) in &not_created {
            assert!(without_creation_row.contains(f), "{f:?}");
        }
    }

    #[test]
    fn only_the_read_format_is_s2_when_a_single_format_has_the_bit() {
        for row in sampled_rows() {
            let FormatRule::SampledImage { format: target } = row.rule else {
                unreachable!()
            };
            let snapshot = capture_format_features(V1_1, V1_1, table_formats(), |f| {
                if f == target {
                    vk::FormatFeatureFlags::SAMPLED_IMAGE
                } else {
                    vk::FormatFeatureFlags::empty()
                }
            })
            .expect("captured");
            for other in sampled_rows() {
                let expected = if other.feature == row.feature {
                    s2()
                } else {
                    unsupported()
                };
                let q = format_query_of(Some(&snapshot), None, other.feature).expect("row");
                assert_eq!(q, expected);
            }
        }
    }

    fn without_sampled_image() -> vk::FormatFeatureFlags {
        vk::FormatFeatureFlags::from_raw(!vk::FormatFeatureFlags::SAMPLED_IMAGE.as_raw())
    }

    #[test]
    fn bits_other_than_sampled_image_are_unsupported_for_every_key() {
        let snapshot = capture(without_sampled_image());
        for row in sampled_rows() {
            assert_eq!(
                format_query_of(Some(&snapshot), None, row.feature),
                Some(unsupported())
            );
        }
    }

    #[test]
    fn narrowing_does_not_change_the_answers() {
        let read_bits = vk::FormatFeatureFlags::SAMPLED_IMAGE
            | vk::FormatFeatureFlags::STORAGE_IMAGE
            | vk::FormatFeatureFlags::STORAGE_IMAGE_ATOMIC
            | vk::FormatFeatureFlags::TRANSFER_SRC
            | vk::FormatFeatureFlags::TRANSFER_DST;
        let all = capture(vk::FormatFeatureFlags::from_raw(!0));
        let only = capture(read_bits);
        assert!(all == only);
        let others = capture(vk::FormatFeatureFlags::from_raw(!read_bits.as_raw()));
        assert!(others == capture(vk::FormatFeatureFlags::empty()));
        for row in sampled_rows() {
            assert_eq!(format_query_of(Some(&all), None, row.feature), Some(s2()));
            assert_eq!(
                format_query_of(Some(&others), None, row.feature),
                Some(unsupported())
            );
            assert_eq!(format_query_of(None, None, row.feature), Some(s0()));
        }
    }

    fn storage_bits() -> vk::FormatFeatureFlags {
        vk::FormatFeatureFlags::STORAGE_IMAGE | vk::FormatFeatureFlags::STORAGE_IMAGE_ATOMIC
    }

    fn compression_with(int64: Option<bool>) -> Option<CompressionFeatures> {
        Some(CompressionFeatures {
            image_int64_atomic: int64,
            sampler_ycbcr_conversion: Some(true),
            ..all_features(true)
        })
    }

    #[test]
    fn r64_uint_row_follows_extension_feature_and_both_storage_bits() {
        use fandhe_silicon_core::texture_format_key::TEXFORMAT_R64_UINT;
        let key = TEXFORMAT_R64_UINT;
        let both = capture(storage_bits());
        let one = capture(vk::FormatFeatureFlags::STORAGE_IMAGE);
        let other = capture(vk::FormatFeatureFlags::STORAGE_IMAGE_ATOMIC);
        let none = capture(vk::FormatFeatureFlags::SAMPLED_IMAGE);
        let on = compression_with(Some(true));
        let off = compression_with(Some(false));
        assert_eq!(format_query_of(Some(&both), on, key), Some(s2()));
        for snapshot in [&one, &other, &none] {
            assert_eq!(
                format_query_of(Some(snapshot), on, key),
                Some(unsupported())
            );
        }
        for snapshot in [&both, &one, &none] {
            assert_eq!(
                format_query_of(Some(snapshot), off, key),
                Some(unsupported())
            );
        }
        assert_eq!(format_query_of(None, on, key), Some(s0()));
        assert_eq!(format_query_of(Some(&both), None, key), Some(s0()));
        assert_eq!(
            format_query_of(Some(&both), compression_with(None), key),
            Some(s0())
        );
        assert_eq!(format_query_of(None, None, key), Some(s0()));
    }

    #[test]
    fn r64_uint_row_ignores_bits_it_does_not_read() {
        use fandhe_silicon_core::texture_format_key::TEXFORMAT_R64_UINT;
        let noisy = capture(
            storage_bits()
                | vk::FormatFeatureFlags::SAMPLED_IMAGE
                | vk::FormatFeatureFlags::BLIT_SRC,
        );
        let on = compression_with(Some(true));
        assert_eq!(
            format_query_of(Some(&noisy), on, TEXFORMAT_R64_UINT),
            Some(s2())
        );
        // 保持する bit は形式ごとに絞られ、sampled の行は storage の bit に影響されない。
        let storage_only = capture(storage_bits());
        for row in sampled_rows() {
            assert_eq!(
                format_query_of(Some(&storage_only), None, row.feature),
                Some(unsupported())
            );
        }
    }

    #[test]
    fn table_formats_include_r64_uint_once() {
        let count = table_formats()
            .filter(|f| f.as_raw() == vk::Format::R64_UINT.as_raw())
            .count();
        assert_eq!(count, 1);
    }

    fn ycbcr_keys() -> [FeatureId; 2] {
        use fandhe_silicon_core::texture_format_key::{TEXFORMAT_NV12, TEXFORMAT_P010};
        [TEXFORMAT_NV12, TEXFORMAT_P010]
    }

    fn ycbcr_compression(feature: Option<bool>) -> Option<CompressionFeatures> {
        Some(CompressionFeatures {
            sampler_ycbcr_conversion: feature,
            ..all_features(true)
        })
    }

    const YCBCR_BITS: [vk::FormatFeatureFlags; 3] = [
        vk::FormatFeatureFlags::SAMPLED_IMAGE,
        vk::FormatFeatureFlags::TRANSFER_SRC,
        vk::FormatFeatureFlags::TRANSFER_DST,
    ];

    #[test]
    fn ycbcr_rows_follow_the_feature_and_three_bits() {
        let all = YCBCR_BITS[0] | YCBCR_BITS[1] | YCBCR_BITS[2];
        for key in ycbcr_keys() {
            let get = |flags, feature| {
                format_query_of(Some(&capture(flags)), ycbcr_compression(feature), key)
            };
            assert_eq!(get(all, Some(true)), Some(s2()));
            for missing in YCBCR_BITS {
                let partial = vk::FormatFeatureFlags::from_raw(all.as_raw() & !missing.as_raw());
                assert_eq!(get(partial, Some(true)), Some(unsupported()));
            }
            assert_eq!(get(all, Some(false)), Some(unsupported()));
            assert_eq!(
                get(vk::FormatFeatureFlags::empty(), Some(true)),
                Some(unsupported())
            );
            assert_eq!(get(all, None), Some(s0()));
            assert_eq!(
                format_query_of(None, ycbcr_compression(Some(true)), key),
                Some(s0())
            );
            assert_eq!(format_query_of(None, None, key), Some(s0()));
        }
    }

    #[test]
    fn ycbcr_rows_ignore_bits_they_do_not_read() {
        let three = YCBCR_BITS[0] | YCBCR_BITS[1] | YCBCR_BITS[2];
        let noisy = three
            | vk::FormatFeatureFlags::MIDPOINT_CHROMA_SAMPLES
            | vk::FormatFeatureFlags::COSITED_CHROMA_SAMPLES
            | vk::FormatFeatureFlags::BLIT_SRC;
        assert!(capture(noisy) == capture(three));
        for key in ycbcr_keys() {
            assert_eq!(
                format_query_of(Some(&capture(noisy)), ycbcr_compression(Some(true)), key),
                Some(s2())
            );
        }
        let transfer = vk::FormatFeatureFlags::TRANSFER_SRC | vk::FormatFeatureFlags::TRANSFER_DST;
        let sampled = capture(vk::FormatFeatureFlags::SAMPLED_IMAGE | transfer);
        let plain = capture(vk::FormatFeatureFlags::SAMPLED_IMAGE);
        for row in sampled_rows() {
            assert_eq!(
                format_query_of(Some(&sampled), None, row.feature),
                format_query_of(Some(&plain), None, row.feature)
            );
        }
    }

    #[test]
    fn table_formats_include_ycbcr_formats_once() {
        for format in [
            vk::Format::G8_B8R8_2PLANE_420_UNORM,
            vk::Format::G10X6_B10X6R10X6_2PLANE_420_UNORM_3PACK16,
        ] {
            assert_eq!(table_formats().filter(|f| *f == format).count(), 1);
        }
    }

    #[test]
    fn sampler_ycbcr_capture_gates_on_version() {
        for (i, p) in [
            (V1_0, V1_0),
            (V1_0, V1_1),
            (V1_1, V1_0),
            (V1_1 | (1 << 29), V1_1),
            (V1_1, V1_1 | (1 << 29)),
        ] {
            let calls = Cell::new(0);
            let got = capture_sampler_ycbcr_conversion(i, p, || {
                calls.set(calls.get() + 1);
                true
            });
            assert_eq!(got, None);
            assert_eq!(calls.get(), 0);
        }
        for version in [
            V1_1,
            vk::make_api_version(0, 1, 2, 0),
            vk::make_api_version(0, 1, 3, 0),
        ] {
            for feature in [false, true] {
                let calls = Cell::new(0);
                let got = capture_sampler_ycbcr_conversion(version, version, || {
                    calls.set(calls.get() + 1);
                    feature
                });
                assert_eq!(got, Some(feature));
                assert_eq!(calls.get(), 1);
            }
        }
    }

    #[test]
    fn image_int64_atomic_capture_gates_on_version_and_extension() {
        let low = [
            (V1_0, V1_0),
            (V1_0, V1_1),
            (V1_1, V1_0),
            (V1_1 | (1 << 29), V1_1),
            (V1_1, V1_1 | (1 << 29)),
        ];
        for (i, p) in low {
            let calls = Cell::new(0);
            let got = capture_image_int64_atomic(
                i,
                p,
                || {
                    calls.set(calls.get() + 1);
                    Ok(true)
                },
                || {
                    calls.set(calls.get() + 1);
                    true
                },
            )
            .expect("capture");
            assert_eq!(got, None);
            assert_eq!(calls.get(), 0);
        }
        for (listed, feature, expected) in [
            (false, true, Some(false)),
            (true, false, Some(false)),
            (true, true, Some(true)),
        ] {
            let lists = Cell::new(0);
            let reads = Cell::new(0);
            let got = capture_image_int64_atomic(
                V1_1,
                V1_1,
                || {
                    lists.set(lists.get() + 1);
                    Ok(listed)
                },
                || {
                    reads.set(reads.get() + 1);
                    feature
                },
            )
            .expect("capture");
            assert_eq!(got, expected);
            assert_eq!(lists.get(), 1);
            assert_eq!(reads.get(), u32::from(listed));
        }
        let failed = capture_image_int64_atomic(
            V1_1,
            V1_1,
            || Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY),
            || true,
        );
        assert!(failed.is_err());
    }

    #[test]
    fn capture_gate_covers_versions_and_reads_each_format_once_in_table_order() {
        use std::cell::RefCell;
        let read_log = RefCell::new(Vec::<i32>::new());
        let read = |f: vk::Format| {
            read_log.borrow_mut().push(f.as_raw());
            vk::FormatFeatureFlags::empty()
        };
        let denied = [
            (V1_0, V1_0),
            (V1_0, V1_1),
            (V1_1, V1_0),
            (V1_1 | (1 << 29), V1_1),
            (V1_1, V1_1 | (1 << 29)),
        ];
        for (i, p) in denied {
            assert!(capture_format_features(i, p, table_formats(), read).is_none());
        }
        assert!(read_log.borrow().is_empty());
        let v1_2 = (1 << 22) | (2 << 12);
        let v1_3 = (1 << 22) | (3 << 12) | 9;
        for (i, p) in [
            (V1_1, V1_1),
            (v1_2, v1_2),
            (v1_3, v1_3),
            (V1_1 | 7, V1_1 | 7),
        ] {
            read_log.borrow_mut().clear();
            let doubled = table_formats().chain(table_formats());
            assert!(capture_format_features(i, p, doubled, read).is_some());
            let expected: Vec<i32> = table_formats().map(|f| f.as_raw()).collect();
            assert_eq!(*read_log.borrow(), expected);
        }
    }

    #[cfg(feature = "test-support")]
    #[test]
    fn common_table_checks_pass_for_every_capture_state() {
        use fandhe_silicon_core::capability_table_check::{check_table_keys, check_table_queries};
        use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;
        assert!(check_table_keys(&TEXTURE_FORMAT_TABLE, TEXTURE_FORMAT_QUERY_KEYS).is_ok());
        let states = [
            None,
            Some(capture(vk::FormatFeatureFlags::SAMPLED_IMAGE)),
            Some(capture(vk::FormatFeatureFlags::BLIT_SRC)),
            Some(capture_all(
                vk::FormatFeatureFlags::DEPTH_STENCIL_ATTACHMENT,
            )),
            Some(capture_all(vk::FormatFeatureFlags::empty())),
        ];
        let compressions = [None, Some(all_features(true)), Some(all_features(false))];
        for state in &states {
            for compression in compressions {
                let result = check_table_queries(
                    &TEXTURE_FORMAT_TABLE,
                    TEXTURE_FORMAT_QUERY_KEYS,
                    |rule: &FormatRule| {
                        let row = TEXTURE_FORMAT_TABLE
                            .iter()
                            .find(|r| r.rule == *rule)
                            .expect("row of the rule");
                        format_query_of(state.as_ref(), compression, row.feature).expect("row")
                    },
                );
                assert!(result.is_ok());
            }
        }
    }

    fn sixteen_bit_keys() -> Vec<FeatureId> {
        sixteen_bit_formats().iter().map(|(_, k)| *k).collect()
    }

    /// 作成の表に行のある 16 ビット系 9 形式。
    fn created_sixteen_bit_formats() -> [CoreFormat; 9] {
        use CoreFormat as F;
        [
            F::R16Uint,
            F::R16Sint,
            F::R16Float,
            F::Rg16Uint,
            F::Rg16Sint,
            F::Rg16Float,
            F::Rgba16Uint,
            F::Rgba16Sint,
            F::Rgba16Float,
        ]
    }

    #[test]
    fn sixteen_bit_keys_are_the_fifteen_constants() {
        use fandhe_silicon_core::texture_format_key::{self as k, TEXTURE_FORMAT_QUERY_KEYS};
        use std::collections::HashSet;
        let expected_pairs = [
            (k::TEXFORMAT_R16_UINT, vk::Format::R16_UINT),
            (k::TEXFORMAT_R16_SINT, vk::Format::R16_SINT),
            (k::TEXFORMAT_R16_UNORM, vk::Format::R16_UNORM),
            (k::TEXFORMAT_R16_SNORM, vk::Format::R16_SNORM),
            (k::TEXFORMAT_R16_FLOAT, vk::Format::R16_SFLOAT),
            (k::TEXFORMAT_RG16_UINT, vk::Format::R16G16_UINT),
            (k::TEXFORMAT_RG16_SINT, vk::Format::R16G16_SINT),
            (k::TEXFORMAT_RG16_UNORM, vk::Format::R16G16_UNORM),
            (k::TEXFORMAT_RG16_SNORM, vk::Format::R16G16_SNORM),
            (k::TEXFORMAT_RG16_FLOAT, vk::Format::R16G16_SFLOAT),
            (k::TEXFORMAT_RGBA16_UINT, vk::Format::R16G16B16A16_UINT),
            (k::TEXFORMAT_RGBA16_SINT, vk::Format::R16G16B16A16_SINT),
            (k::TEXFORMAT_RGBA16_UNORM, vk::Format::R16G16B16A16_UNORM),
            (k::TEXFORMAT_RGBA16_SNORM, vk::Format::R16G16B16A16_SNORM),
            (k::TEXFORMAT_RGBA16_FLOAT, vk::Format::R16G16B16A16_SFLOAT),
        ];
        let keys: HashSet<FeatureId> = sixteen_bit_keys().into_iter().collect();
        let expected: HashSet<FeatureId> = expected_pairs.iter().map(|(key, _)| *key).collect();
        assert_eq!(keys.len(), 15);
        assert!(keys == expected);
        for (key, format) in expected_pairs {
            assert!(TEXTURE_FORMAT_QUERY_KEYS.contains(&key), "{key:?}");
            let rows: Vec<_> = TEXTURE_FORMAT_TABLE
                .iter()
                .filter(|r| r.feature == key)
                .collect();
            assert_eq!(rows.len(), 1, "{key:?}");
            let FormatRule::SampledImage { format: got } = rows[0].rule else {
                unreachable!()
            };
            assert_eq!(got.as_raw(), format.as_raw(), "{key:?}");
        }
    }

    #[test]
    fn sixteen_bit_values_follow_the_capture_state() {
        let with = capture(vk::FormatFeatureFlags::SAMPLED_IMAGE);
        let empty = capture(vk::FormatFeatureFlags::empty());
        let other_bits = capture(without_sampled_image());
        let blit_only = capture(vk::FormatFeatureFlags::BLIT_SRC);
        assert_ne!(s0(), unsupported());
        assert_ne!(s0().level, unsupported().level);
        assert_ne!(s0().unsupported_reason, unsupported().unsupported_reason);
        assert_ne!(s0().evidence, unsupported().evidence);
        for key in sixteen_bit_keys() {
            assert_eq!(format_query_of(None, None, key), Some(s0()), "{key:?}");
            assert_eq!(
                format_query_of(Some(&with), None, key),
                Some(s2()),
                "{key:?}"
            );
            for state in [&empty, &other_bits, &blit_only] {
                assert_eq!(
                    format_query_of(Some(state), None, key),
                    Some(unsupported()),
                    "{key:?}"
                );
            }
        }
    }

    #[test]
    fn sixteen_bit_values_are_s0_below_1_1() {
        let calls = Cell::new(0);
        let read = |_| {
            calls.set(calls.get() + 1);
            vk::FormatFeatureFlags::SAMPLED_IMAGE
        };
        for (i, p) in [(V1_0, V1_1), (V1_1, V1_0), (V1_1 | (1 << 29), V1_1)] {
            let snapshot = capture_format_features(i, p, table_formats(), read);
            assert!(snapshot.is_none());
            for key in sixteen_bit_keys() {
                assert_eq!(format_query_of(snapshot.as_ref(), None, key), Some(s0()));
            }
        }
        assert_eq!(calls.get(), 0);
    }

    #[test]
    fn each_sixteen_bit_format_follows_its_own_capture() {
        let keys = sixteen_bit_keys();
        for target_key in &keys {
            let row = TEXTURE_FORMAT_TABLE
                .iter()
                .find(|r| r.feature == *target_key)
                .expect("row");
            let FormatRule::SampledImage { format: target } = row.rule else {
                unreachable!()
            };
            let snapshot = capture_format_features(V1_1, V1_1, table_formats(), |f| {
                if f == target {
                    vk::FormatFeatureFlags::SAMPLED_IMAGE
                } else {
                    vk::FormatFeatureFlags::empty()
                }
            })
            .expect("captured");
            for key in &keys {
                let expected = if key == target_key {
                    s2()
                } else {
                    unsupported()
                };
                assert_eq!(format_query_of(Some(&snapshot), None, *key), Some(expected));
            }
        }
    }

    #[test]
    fn created_sixteen_bit_formats_are_the_nine_with_a_creation_row() {
        use super::super::texture::FORMATS;
        let created = created_sixteen_bit_formats();
        for (format, _) in sixteen_bit_formats() {
            let has_row = FORMATS.iter().any(|(f, _, _)| *f == format);
            assert_eq!(has_row, created.contains(&format), "{format:?}");
        }
        assert_eq!(created.len(), 9);
        assert_eq!(
            sixteen_bit_formats()
                .iter()
                .filter(|(f, _)| !created.contains(f))
                .count(),
            6
        );
    }

    #[cfg(feature = "test-support")]
    #[test]
    fn sixteen_bit_keys_pass_the_common_table_checks() {
        use fandhe_silicon_core::capability_table_check::{check_table_keys, check_table_queries};
        use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;
        let keys = sixteen_bit_keys();
        let rows: Vec<FeatureRow<FormatRule>> = TEXTURE_FORMAT_TABLE
            .iter()
            .filter(|r| keys.contains(&r.feature))
            .copied()
            .collect();
        assert_eq!(rows.len(), 15);
        assert!(check_table_keys(&rows, TEXTURE_FORMAT_QUERY_KEYS).is_ok());
        let states = [
            None,
            Some(capture(vk::FormatFeatureFlags::SAMPLED_IMAGE)),
            Some(capture(vk::FormatFeatureFlags::BLIT_SRC)),
            Some(capture(without_sampled_image())),
        ];
        for state in &states {
            let result = check_table_queries(&TEXTURE_FORMAT_TABLE, &keys, |rule: &FormatRule| {
                let row = TEXTURE_FORMAT_TABLE
                    .iter()
                    .find(|r| r.rule == *rule)
                    .expect("row of the rule");
                format_query_of(state.as_ref(), None, row.feature).expect("row")
            });
            assert!(result.is_ok());
        }
    }

    fn thirty_two_bit_and_packed_keys() -> Vec<FeatureId> {
        thirty_two_bit_and_packed_formats()
            .iter()
            .map(|(_, k)| *k)
            .collect()
    }

    #[test]
    fn thirty_two_bit_and_packed_keys_are_the_thirteen_constants() {
        use fandhe_silicon_core::texture_format_key::{self as k, TEXTURE_FORMAT_QUERY_KEYS};
        use std::collections::HashSet;
        let expected_pairs = [
            (k::TEXFORMAT_R32_UINT, vk::Format::R32_UINT),
            (k::TEXFORMAT_R32_SINT, vk::Format::R32_SINT),
            (k::TEXFORMAT_R32_FLOAT, vk::Format::R32_SFLOAT),
            (k::TEXFORMAT_RG32_UINT, vk::Format::R32G32_UINT),
            (k::TEXFORMAT_RG32_SINT, vk::Format::R32G32_SINT),
            (k::TEXFORMAT_RG32_FLOAT, vk::Format::R32G32_SFLOAT),
            (k::TEXFORMAT_RGBA32_UINT, vk::Format::R32G32B32A32_UINT),
            (k::TEXFORMAT_RGBA32_SINT, vk::Format::R32G32B32A32_SINT),
            (k::TEXFORMAT_RGBA32_FLOAT, vk::Format::R32G32B32A32_SFLOAT),
            (
                k::TEXFORMAT_RGB9E5_UFLOAT,
                vk::Format::E5B9G9R9_UFLOAT_PACK32,
            ),
            (
                k::TEXFORMAT_RGB10A2_UINT,
                vk::Format::A2B10G10R10_UINT_PACK32,
            ),
            (
                k::TEXFORMAT_RGB10A2_UNORM,
                vk::Format::A2B10G10R10_UNORM_PACK32,
            ),
            (
                k::TEXFORMAT_RG11B10_UFLOAT,
                vk::Format::B10G11R11_UFLOAT_PACK32,
            ),
        ];
        let keys: HashSet<FeatureId> = thirty_two_bit_and_packed_keys().into_iter().collect();
        let expected: HashSet<FeatureId> = expected_pairs.iter().map(|(key, _)| *key).collect();
        assert_eq!(keys.len(), 13);
        assert!(keys == expected);
        for (key, format) in expected_pairs {
            assert!(TEXTURE_FORMAT_QUERY_KEYS.contains(&key), "{key:?}");
            let rows: Vec<_> = TEXTURE_FORMAT_TABLE
                .iter()
                .filter(|r| r.feature == key)
                .collect();
            assert_eq!(rows.len(), 1, "{key:?}");
            let FormatRule::SampledImage { format: got } = rows[0].rule else {
                unreachable!()
            };
            assert_eq!(got.as_raw(), format.as_raw(), "{key:?}");
        }
    }

    #[test]
    fn thirty_two_bit_and_packed_values_follow_the_capture_state() {
        let with = capture(vk::FormatFeatureFlags::SAMPLED_IMAGE);
        let empty = capture(vk::FormatFeatureFlags::empty());
        let other_bits = capture(without_sampled_image());
        let blit_only = capture(vk::FormatFeatureFlags::BLIT_SRC);
        assert_ne!(s0(), unsupported());
        assert_ne!(s0().level, unsupported().level);
        assert_ne!(s0().unsupported_reason, unsupported().unsupported_reason);
        assert_ne!(s0().evidence, unsupported().evidence);
        for key in thirty_two_bit_and_packed_keys() {
            assert_eq!(format_query_of(None, None, key), Some(s0()), "{key:?}");
            assert_eq!(
                format_query_of(Some(&with), None, key),
                Some(s2()),
                "{key:?}"
            );
            for state in [&empty, &other_bits, &blit_only] {
                assert_eq!(
                    format_query_of(Some(state), None, key),
                    Some(unsupported()),
                    "{key:?}"
                );
            }
        }
    }

    #[test]
    fn thirty_two_bit_and_packed_values_are_s0_below_1_1() {
        let calls = Cell::new(0);
        let read = |_| {
            calls.set(calls.get() + 1);
            vk::FormatFeatureFlags::SAMPLED_IMAGE
        };
        for (i, p) in [(V1_0, V1_1), (V1_1, V1_0), (V1_1 | (1 << 29), V1_1)] {
            let snapshot = capture_format_features(i, p, table_formats(), read);
            assert!(snapshot.is_none());
            for key in thirty_two_bit_and_packed_keys() {
                assert_eq!(format_query_of(snapshot.as_ref(), None, key), Some(s0()));
            }
        }
        assert_eq!(calls.get(), 0);
    }

    #[test]
    fn each_thirty_two_bit_and_packed_format_follows_its_own_capture() {
        let keys = thirty_two_bit_and_packed_keys();
        for target_key in &keys {
            let row = TEXTURE_FORMAT_TABLE
                .iter()
                .find(|r| r.feature == *target_key)
                .expect("row");
            let FormatRule::SampledImage { format: target } = row.rule else {
                unreachable!()
            };
            let snapshot = capture_format_features(V1_1, V1_1, table_formats(), |f| {
                if f == target {
                    vk::FormatFeatureFlags::SAMPLED_IMAGE
                } else {
                    vk::FormatFeatureFlags::empty()
                }
            })
            .expect("captured");
            for key in &keys {
                let expected = if key == target_key {
                    s2()
                } else {
                    unsupported()
                };
                assert_eq!(format_query_of(Some(&snapshot), None, *key), Some(expected));
            }
        }
    }

    #[test]
    fn thirty_two_bit_and_packed_formats_match_the_creation_table() {
        use super::super::texture::FORMATS;
        let mut matched = 0;
        for (format, key) in thirty_two_bit_and_packed_formats() {
            let created = FORMATS
                .iter()
                .find(|(f, _, _)| *f == format)
                .expect("creation row");
            let row = TEXTURE_FORMAT_TABLE
                .iter()
                .find(|r| r.feature == key)
                .expect("query row");
            let FormatRule::SampledImage { format: queried } = row.rule else {
                unreachable!()
            };
            assert_eq!(queried.as_raw(), created.1.as_raw(), "{format:?}");
            matched += 1;
        }
        assert_eq!(matched, 13);
    }

    #[cfg(feature = "test-support")]
    #[test]
    fn thirty_two_bit_and_packed_keys_pass_the_common_table_checks() {
        use fandhe_silicon_core::capability_table_check::{check_table_keys, check_table_queries};
        use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;
        let keys = thirty_two_bit_and_packed_keys();
        let rows: Vec<FeatureRow<FormatRule>> = TEXTURE_FORMAT_TABLE
            .iter()
            .filter(|r| keys.contains(&r.feature))
            .copied()
            .collect();
        assert_eq!(rows.len(), 13);
        assert!(check_table_keys(&rows, TEXTURE_FORMAT_QUERY_KEYS).is_ok());
        let states = [
            None,
            Some(capture(vk::FormatFeatureFlags::SAMPLED_IMAGE)),
            Some(capture(vk::FormatFeatureFlags::BLIT_SRC)),
            Some(capture(without_sampled_image())),
        ];
        for state in &states {
            let result = check_table_queries(&TEXTURE_FORMAT_TABLE, &keys, |rule: &FormatRule| {
                let row = TEXTURE_FORMAT_TABLE
                    .iter()
                    .find(|r| r.rule == *rule)
                    .expect("row of the rule");
                format_query_of(state.as_ref(), None, row.feature).expect("row")
            });
            assert!(result.is_ok());
        }
    }

    fn bc_keys() -> Vec<FeatureId> {
        bc_formats().iter().map(|(_, k)| *k).collect()
    }

    #[test]
    fn bc_rows_are_the_fourteen_keys() {
        use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;
        use std::collections::HashSet;
        let keys = bc_keys();
        let set: HashSet<FeatureId> = keys.iter().copied().collect();
        assert_eq!(keys.len(), 14);
        assert_eq!(set.len(), 14);
        let rows: HashSet<FeatureId> = TEXTURE_FORMAT_TABLE
            .iter()
            .filter(|r| r.rule == FormatRule::Compression(CompressionKind::Bc))
            .map(|r| r.feature)
            .collect();
        assert!(rows == set);
        for key in keys {
            assert!(TEXTURE_FORMAT_QUERY_KEYS.contains(&key), "{key:?}");
            let count = TEXTURE_FORMAT_TABLE
                .iter()
                .filter(|r| r.feature == key)
                .count();
            assert_eq!(count, 1, "{key:?}");
        }
    }

    #[test]
    fn bc_values_follow_the_feature_only() {
        let yes = Some(all_features(true));
        let no = Some(all_features(false));
        let with = capture(vk::FormatFeatureFlags::SAMPLED_IMAGE);
        let without = capture(vk::FormatFeatureFlags::empty());
        for key in bc_keys() {
            for formats in [None, Some(&with), Some(&without)] {
                assert_eq!(format_query_of(formats, None, key), Some(s0()), "{key:?}");
                assert_eq!(format_query_of(formats, yes, key), Some(s2()), "{key:?}");
                assert_eq!(
                    format_query_of(formats, no, key),
                    Some(unsupported()),
                    "{key:?}"
                );
            }
        }
    }

    #[test]
    fn bc_rows_do_not_add_format_properties_reads() {
        assert_eq!(sampled_rows().count(), 43);
        assert_eq!(table_formats().count(), 46);
        let bc_rows = TEXTURE_FORMAT_TABLE
            .iter()
            .filter(|r| r.rule == FormatRule::Compression(CompressionKind::Bc))
            .count();
        assert_eq!(bc_rows, 14);
    }

    #[test]
    fn compression_features_follow_the_physical_feature() {
        for (bc, etc2, astc_ldr) in [
            (false, false, false),
            (true, false, false),
            (false, true, false),
            (false, false, true),
            (true, true, true),
        ] {
            let physical = vk::PhysicalDeviceFeatures {
                texture_compression_bc: vk::Bool32::from(bc),
                texture_compression_etc2: vk::Bool32::from(etc2),
                texture_compression_astc_ldr: vk::Bool32::from(astc_ldr),
                ..Default::default()
            };
            for astc_hdr in [None, Some(false), Some(true)] {
                for image_int64_atomic in [None, Some(false), Some(true)] {
                    for sampler_ycbcr_conversion in [None, Some(false), Some(true)] {
                        assert_eq!(
                            compression_features_of(
                                &physical,
                                astc_hdr,
                                image_int64_atomic,
                                sampler_ycbcr_conversion
                            ),
                            CompressionFeatures {
                                bc,
                                etc2,
                                astc_ldr,
                                astc_hdr,
                                image_int64_atomic,
                                sampler_ycbcr_conversion
                            }
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn bc_keys_are_the_fourteen_constants() {
        use CoreFormat as F;
        use fandhe_silicon_core::texture_format_key::{self as k, TEXTURE_FORMAT_QUERY_KEYS};
        use std::collections::HashSet;
        let expected_pairs = [
            (k::TEXFORMAT_BC1_RGBA_UNORM, F::Bc1RgbaUnorm),
            (k::TEXFORMAT_BC1_RGBA_UNORM_SRGB, F::Bc1RgbaUnormSrgb),
            (k::TEXFORMAT_BC2_RGBA_UNORM, F::Bc2RgbaUnorm),
            (k::TEXFORMAT_BC2_RGBA_UNORM_SRGB, F::Bc2RgbaUnormSrgb),
            (k::TEXFORMAT_BC3_RGBA_UNORM, F::Bc3RgbaUnorm),
            (k::TEXFORMAT_BC3_RGBA_UNORM_SRGB, F::Bc3RgbaUnormSrgb),
            (k::TEXFORMAT_BC4_R_UNORM, F::Bc4RUnorm),
            (k::TEXFORMAT_BC4_R_SNORM, F::Bc4RSnorm),
            (k::TEXFORMAT_BC5_RG_UNORM, F::Bc5RgUnorm),
            (k::TEXFORMAT_BC5_RG_SNORM, F::Bc5RgSnorm),
            (k::TEXFORMAT_BC6H_RGB_UFLOAT, F::Bc6hRgbUfloat),
            (k::TEXFORMAT_BC6H_RGB_FLOAT, F::Bc6hRgbFloat),
            (k::TEXFORMAT_BC7_RGBA_UNORM, F::Bc7RgbaUnorm),
            (k::TEXFORMAT_BC7_RGBA_UNORM_SRGB, F::Bc7RgbaUnormSrgb),
        ];
        let keys: HashSet<FeatureId> = bc_keys().into_iter().collect();
        let expected: HashSet<FeatureId> = expected_pairs.iter().map(|(key, _)| *key).collect();
        assert_eq!(keys.len(), 14);
        assert!(keys == expected);
        let formats = bc_formats();
        for (key, format) in expected_pairs {
            assert!(TEXTURE_FORMAT_QUERY_KEYS.contains(&key), "{key:?}");
            assert!(formats.contains(&(format, key)), "{key:?}");
            let rows: Vec<_> = TEXTURE_FORMAT_TABLE
                .iter()
                .filter(|r| r.feature == key)
                .collect();
            assert_eq!(rows.len(), 1, "{key:?}");
            assert!(rows[0].rule == FormatRule::Compression(CompressionKind::Bc));
        }
    }

    #[test]
    fn bc_keys_answer_the_same_value_in_every_state() {
        assert_ne!(s0(), s2());
        assert_ne!(s0(), unsupported());
        assert_ne!(s2(), unsupported());
        let snapshots = [
            None,
            Some(capture(vk::FormatFeatureFlags::SAMPLED_IMAGE)),
            Some(capture(vk::FormatFeatureFlags::empty())),
            Some(capture(without_sampled_image())),
        ];
        let keys = bc_keys();
        for (compression, expected) in [
            (None, s0()),
            (Some(all_features(true)), s2()),
            (Some(all_features(false)), unsupported()),
        ] {
            for formats in &snapshots {
                let first = format_query_of(formats.as_ref(), compression, keys[0]);
                assert_eq!(first, Some(expected));
                for &key in &keys {
                    assert_eq!(
                        format_query_of(formats.as_ref(), compression, key),
                        first,
                        "{key:?}"
                    );
                }
            }
        }
    }

    #[cfg(feature = "test-support")]
    #[test]
    fn bc_keys_pass_the_common_table_checks() {
        use fandhe_silicon_core::capability_table_check::{check_table_keys, check_table_queries};
        use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;
        let keys = bc_keys();
        let rows: Vec<FeatureRow<FormatRule>> = TEXTURE_FORMAT_TABLE
            .iter()
            .filter(|r| keys.contains(&r.feature))
            .copied()
            .collect();
        assert_eq!(rows.len(), 14);
        assert!(check_table_keys(&rows, TEXTURE_FORMAT_QUERY_KEYS).is_ok());
        let formats = [
            None,
            Some(capture(vk::FormatFeatureFlags::SAMPLED_IMAGE)),
            Some(capture(vk::FormatFeatureFlags::BLIT_SRC)),
        ];
        let compressions = [None, Some(all_features(true)), Some(all_features(false))];
        for compression in compressions {
            for state in &formats {
                let result =
                    check_table_queries(&TEXTURE_FORMAT_TABLE, &keys, |rule: &FormatRule| {
                        let row = TEXTURE_FORMAT_TABLE
                            .iter()
                            .find(|r| r.rule == *rule)
                            .expect("row of the rule");
                        format_query_of(state.as_ref(), compression, row.feature).expect("row")
                    });
                assert!(result.is_ok());
            }
        }
    }

    #[test]
    fn compression_state_does_not_change_the_sampled_rows() {
        use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;
        let snapshots = [
            None,
            Some(capture(vk::FormatFeatureFlags::SAMPLED_IMAGE)),
            Some(capture(vk::FormatFeatureFlags::BLIT_SRC)),
            Some(capture(without_sampled_image())),
        ];
        let unlisted: Vec<FeatureId> = TEXTURE_FORMAT_QUERY_KEYS
            .iter()
            .copied()
            .filter(|key| !TEXTURE_FORMAT_TABLE.iter().any(|r| r.feature == *key))
            .collect();
        for formats in &snapshots {
            let formats = formats.as_ref();
            for compression in [Some(all_features(true)), Some(all_features(false))] {
                let mut sampled = 0;
                for row in sampled_rows() {
                    assert_eq!(
                        format_query_of(formats, compression, row.feature),
                        format_query_of(formats, None, row.feature),
                        "{:?}",
                        row.feature
                    );
                    sampled += 1;
                }
                assert_eq!(sampled, 43);
                for &key in unlisted.iter().chain([&FEATURE_SUBGROUP]) {
                    assert_eq!(format_query_of(formats, compression, key), None, "{key:?}");
                }
            }
        }
    }

    #[test]
    fn etc2_and_eac_rows_are_the_ten_keys() {
        use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;
        use std::collections::HashSet;
        let keys = etc2_keys();
        let set: HashSet<FeatureId> = keys.iter().copied().collect();
        assert_eq!(set.len(), 10);
        let rows: Vec<FeatureId> = TEXTURE_FORMAT_TABLE
            .iter()
            .filter(|r| r.rule == FormatRule::Compression(CompressionKind::Etc2))
            .map(|r| r.feature)
            .collect();
        assert_eq!(rows.len(), 10);
        assert!(rows.iter().copied().collect::<HashSet<_>>() == set);
        for key in keys {
            assert!(TEXTURE_FORMAT_QUERY_KEYS.contains(&key), "{key:?}");
        }
    }

    #[test]
    fn astc_ldr_rows_are_the_twenty_eight_keys() {
        use fandhe_silicon_core::texture_format_key::{self as k, TEXTURE_FORMAT_QUERY_KEYS};
        use std::collections::HashSet;
        let keys = astc_ldr_keys();
        let set: HashSet<FeatureId> = keys.iter().copied().collect();
        assert_eq!(set.len(), 28);
        let rows: Vec<FeatureId> = TEXTURE_FORMAT_TABLE
            .iter()
            .filter(|r| r.rule == FormatRule::Compression(CompressionKind::AstcLdr))
            .map(|r| r.feature)
            .collect();
        assert_eq!(rows.len(), 28);
        assert!(rows.iter().copied().collect::<HashSet<_>>() == set);
        for key in keys {
            assert!(TEXTURE_FORMAT_QUERY_KEYS.contains(&key), "{key:?}");
        }
        assert!(find_row(&TEXTURE_FORMAT_TABLE, k::TEXFORMAT_ASTC_B4X4_HDR).is_some());
    }

    #[test]
    fn astc_hdr_rows_are_the_fourteen_keys() {
        use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;
        use std::collections::HashSet;
        let keys = astc_hdr_keys();
        let set: HashSet<FeatureId> = keys.iter().copied().collect();
        assert_eq!(set.len(), 14);
        let rows: Vec<FeatureId> = TEXTURE_FORMAT_TABLE
            .iter()
            .filter(|r| r.rule == FormatRule::Compression(CompressionKind::AstcHdr))
            .map(|r| r.feature)
            .collect();
        assert_eq!(rows.len(), 14);
        assert!(rows.iter().copied().collect::<HashSet<_>>() == set);
        for key in keys {
            assert!(TEXTURE_FORMAT_QUERY_KEYS.contains(&key), "{key:?}");
        }
    }

    #[test]
    // 捕捉が成り立たない（None）ときだけ Hdr の 14 鍵は S0 で、ほかの圧縮形式の鍵は影響を受けない。
    fn astc_hdr_values_follow_the_capture() {
        let features = |astc_hdr| CompressionFeatures {
            bc: true,
            etc2: true,
            astc_ldr: true,
            astc_hdr,
            image_int64_atomic: Some(true),
            sampler_ycbcr_conversion: Some(true),
        };
        for (astc_hdr, expected) in [
            (Some(true), s2()),
            (Some(false), unsupported()),
            (None, s0()),
        ] {
            let c = Some(features(astc_hdr));
            for key in astc_hdr_keys() {
                assert_eq!(format_query_of(None, c, key), Some(expected), "{key:?}");
            }
            for key in astc_ldr_keys().into_iter().chain(bc_keys()) {
                assert_eq!(format_query_of(None, c, key), Some(s2()), "{key:?}");
            }
        }
    }

    fn capture_hdr(
        instance: u32,
        physical: u32,
        ext: Result<bool, vk::Result>,
        feature: bool,
    ) -> (Result<AstcHdrCapture, ContractError>, u32, u32) {
        let lists = Cell::new(0u32);
        let reads = Cell::new(0u32);
        let result = capture_astc_hdr(
            instance,
            physical,
            || {
                lists.set(lists.get() + 1);
                ext
            },
            || {
                reads.set(reads.get() + 1);
                feature
            },
        );
        (result, lists.get(), reads.get())
    }

    #[test]
    // 1.1 未満は閉包を呼ばず None。1.3 以上は一覧を取らず読むだけ。1.1 以上 1.3 未満は拡張があるときだけ読む。
    fn astc_hdr_capture_follows_the_version_gates() {
        const V1_2: u32 = (1 << 22) | (2 << 12);
        const V1_3: u32 = (1 << 22) | (3 << 12);
        let foreign = (1 << 29) | V1_3;
        let none = AstcHdrCapture {
            supported: None,
            needs_extension: false,
        };
        for (iv, pv) in [(V1_0, V1_0), (foreign, V1_3), (V1_3, foreign), (V1_0, V1_3)] {
            assert_eq!(capture_hdr(iv, pv, Ok(true), true), (Ok(none), 0, 0));
        }
        for feature in [false, true] {
            let want = AstcHdrCapture {
                supported: Some(feature),
                needs_extension: false,
            };
            assert_eq!(
                capture_hdr(V1_3, V1_3, Ok(false), feature),
                (Ok(want), 0, 1)
            );
        }
        for (iv, pv) in [(V1_1, V1_1), (V1_2, V1_2), (V1_3, V1_2), (V1_1, V1_3)] {
            for feature in [false, true] {
                let with = AstcHdrCapture {
                    supported: Some(feature),
                    needs_extension: feature,
                };
                assert_eq!(capture_hdr(iv, pv, Ok(true), feature), (Ok(with), 1, 1));
            }
            let without = AstcHdrCapture {
                supported: Some(false),
                needs_extension: false,
            };
            assert_eq!(capture_hdr(iv, pv, Ok(false), true), (Ok(without), 1, 0));
        }
    }

    #[test]
    // 拡張の一覧の取得の失敗は Err で伝わり、機能は読まない。
    fn astc_hdr_capture_propagates_the_list_failure() {
        let e = vk::Result::ERROR_OUT_OF_HOST_MEMORY;
        let (result, lists, reads) = capture_hdr(V1_1, V1_1, Err(e), true);
        assert_eq!(
            result,
            Err(vk_failure("enumerate_device_extension_properties", e))
        );
        assert_eq!((lists, reads), (1, 0));
    }

    #[test]
    fn etc2_and_astc_ldr_values_follow_their_own_feature() {
        let with = capture(vk::FormatFeatureFlags::SAMPLED_IMAGE);
        let without = capture(vk::FormatFeatureFlags::empty());
        let groups = [
            (CompressionKind::Bc, bc_keys()),
            (CompressionKind::Etc2, etc2_keys()),
            (CompressionKind::AstcLdr, astc_ldr_keys()),
            (CompressionKind::AstcHdr, astc_hdr_keys()),
        ];
        for mask in 0..16u8 {
            let c = CompressionFeatures {
                bc: mask & 1 != 0,
                etc2: mask & 2 != 0,
                astc_ldr: mask & 4 != 0,
                astc_hdr: Some(mask & 8 != 0),
                image_int64_atomic: Some(true),
                sampler_ycbcr_conversion: Some(true),
            };
            for (kind, keys) in &groups {
                let on = match kind {
                    CompressionKind::Bc => c.bc,
                    CompressionKind::Etc2 => c.etc2,
                    CompressionKind::AstcLdr => c.astc_ldr,
                    CompressionKind::AstcHdr => c.astc_hdr == Some(true),
                };
                let expected = if on { s2() } else { unsupported() };
                for &key in keys {
                    for formats in [None, Some(&with), Some(&without)] {
                        assert_eq!(
                            format_query_of(formats, Some(c), key),
                            Some(expected),
                            "{key:?}"
                        );
                        assert_eq!(format_query_of(formats, None, key), Some(s0()), "{key:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn etc2_and_eac_keys_are_the_ten_constants() {
        use CoreFormat as F;
        use fandhe_silicon_core::texture_format_key::{self as k, TEXTURE_FORMAT_QUERY_KEYS};
        let expected = [
            (F::Etc2Rgb8Unorm, k::TEXFORMAT_ETC2_RGB8_UNORM),
            (F::Etc2Rgb8UnormSrgb, k::TEXFORMAT_ETC2_RGB8_UNORM_SRGB),
            (F::Etc2Rgb8A1Unorm, k::TEXFORMAT_ETC2_RGB8_A1_UNORM),
            (F::Etc2Rgb8A1UnormSrgb, k::TEXFORMAT_ETC2_RGB8_A1_UNORM_SRGB),
            (F::Etc2Rgba8Unorm, k::TEXFORMAT_ETC2_RGBA8_UNORM),
            (F::Etc2Rgba8UnormSrgb, k::TEXFORMAT_ETC2_RGBA8_UNORM_SRGB),
            (F::EacR11Unorm, k::TEXFORMAT_EAC_R11_UNORM),
            (F::EacR11Snorm, k::TEXFORMAT_EAC_R11_SNORM),
            (F::EacRg11Unorm, k::TEXFORMAT_EAC_RG11_UNORM),
            (F::EacRg11Snorm, k::TEXFORMAT_EAC_RG11_SNORM),
        ];
        let formats: Vec<CoreFormat> = expected.iter().map(|(f, _)| *f).collect();
        assert_eq!(keys_of(&formats), expected.to_vec());
        assert_eq!(etc2_keys(), expected.map(|(_, key)| key).to_vec());
        for (_, key) in expected {
            assert!(TEXTURE_FORMAT_QUERY_KEYS.contains(&key), "{key:?}");
            let rows: Vec<_> = TEXTURE_FORMAT_TABLE
                .iter()
                .filter(|r| r.feature == key)
                .collect();
            assert_eq!(rows.len(), 1, "{key:?}");
            assert!(rows[0].rule == FormatRule::Compression(CompressionKind::Etc2));
        }
    }

    #[test]
    fn astc_keys_are_the_forty_two_core_constants_split_by_channel() {
        use fandhe_silicon_core::texture_format::{AstcBlock, AstcChannel};
        use fandhe_silicon_core::texture_format_key::{
            TEXTURE_FORMAT_QUERY_KEYS, TEXTURE_FORMAT_ROWS,
        };
        use std::collections::HashSet;
        let listed: Vec<_> = TEXTURE_FORMAT_ROWS
            .iter()
            .filter(|r| r.row == "Astc")
            .flat_map(|r| r.keys.iter())
            .collect();
        assert_eq!(listed.len(), 42);
        let ldr: HashSet<FeatureId> = astc_ldr_keys().into_iter().collect();
        let hdr: HashSet<FeatureId> = astc_hdr_keys().into_iter().collect();
        assert_eq!((ldr.len(), hdr.len()), (28, 14));
        assert!(ldr.is_disjoint(&hdr));
        let all: HashSet<FeatureId> = listed.iter().map(|k| k.key).collect();
        assert!(all == ldr.union(&hdr).copied().collect::<HashSet<_>>());
        for &block in AstcBlock::all() {
            for &channel in AstcChannel::all() {
                let format = CoreFormat::Astc { block, channel };
                let found: Vec<_> = listed.iter().filter(|k| k.format == format).collect();
                assert_eq!(found.len(), 1, "{format:?}");
                let key = found[0].key;
                assert!(TEXTURE_FORMAT_QUERY_KEYS.contains(&key), "{key:?}");
                let rows: Vec<_> = TEXTURE_FORMAT_TABLE
                    .iter()
                    .filter(|r| r.feature == key)
                    .collect();
                assert_eq!(rows.len(), 1, "{key:?}");
                let kind = if channel == AstcChannel::Hdr {
                    CompressionKind::AstcHdr
                } else {
                    CompressionKind::AstcLdr
                };
                assert!(rows[0].rule == FormatRule::Compression(kind), "{key:?}");
            }
        }
    }

    #[test]
    // Hdr の 14 鍵の値は欄 astc_hdr だけで決まり、ほかの欄・形式の捕捉に影響されない。
    fn astc_hdr_values_match_the_astc_hdr_field_in_every_state() {
        let snapshots = [
            None,
            Some(capture(vk::FormatFeatureFlags::SAMPLED_IMAGE)),
            Some(capture(vk::FormatFeatureFlags::empty())),
            Some(capture(without_sampled_image())),
        ];
        for mask in 0..8u8 {
            for (astc_hdr, expected) in [
                (None, s0()),
                (Some(false), unsupported()),
                (Some(true), s2()),
            ] {
                let c = Some(CompressionFeatures {
                    bc: mask & 1 != 0,
                    etc2: mask & 2 != 0,
                    astc_ldr: mask & 4 != 0,
                    astc_hdr,
                    image_int64_atomic: Some(true),
                    sampler_ycbcr_conversion: Some(true),
                });
                for formats in &snapshots {
                    for key in astc_hdr_keys() {
                        assert_eq!(
                            format_query_of(formats.as_ref(), c, key),
                            Some(expected),
                            "{key:?}"
                        );
                        assert_eq!(format_query_of(formats.as_ref(), None, key), Some(s0()));
                    }
                }
            }
        }
    }

    #[test]
    // 版の門から取り出した捕捉を通しで当て、Hdr の値だけが門に従い、ETC2・LDR は物理 device の機能に従う。
    fn version_gates_reach_the_hdr_values() {
        const V1_2: u32 = (1 << 22) | (2 << 12);
        const V1_3: u32 = (1 << 22) | (3 << 12);
        let physical = vk::PhysicalDeviceFeatures {
            texture_compression_etc2: vk::TRUE,
            texture_compression_astc_ldr: vk::FALSE,
            ..Default::default()
        };
        for (version, ext, feature, expected) in [
            (V1_0, true, true, s0()),
            (V1_1, false, true, unsupported()),
            (V1_2, false, true, unsupported()),
            (V1_1, true, true, s2()),
            (V1_2, true, false, unsupported()),
            (V1_3, false, true, s2()),
            (V1_3, true, false, unsupported()),
        ] {
            let (cap, _, _) = capture_hdr(version, version, Ok(ext), feature);
            let cap = cap.expect("capture");
            let c = Some(compression_features_of(
                &physical,
                cap.supported,
                Some(true),
                Some(true),
            ));
            for key in astc_hdr_keys() {
                assert_eq!(format_query_of(None, c, key), Some(expected), "{key:?}");
            }
            for key in etc2_keys() {
                assert_eq!(format_query_of(None, c, key), Some(s2()), "{key:?}");
            }
            for key in astc_ldr_keys() {
                assert_eq!(
                    format_query_of(None, c, key),
                    Some(unsupported()),
                    "{key:?}"
                );
            }
        }
    }

    #[cfg(feature = "test-support")]
    #[test]
    fn etc2_eac_astc_keys_pass_the_common_table_checks() {
        use fandhe_silicon_core::capability_table_check::{check_table_keys, check_table_queries};
        use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;
        let mut keys = etc2_keys();
        keys.extend(astc_ldr_keys());
        keys.extend(astc_hdr_keys());
        let rows: Vec<FeatureRow<FormatRule>> = TEXTURE_FORMAT_TABLE
            .iter()
            .filter(|r| keys.contains(&r.feature))
            .copied()
            .collect();
        assert_eq!(rows.len(), 52);
        assert!(check_table_keys(&rows, TEXTURE_FORMAT_QUERY_KEYS).is_ok());
        let formats = [
            None,
            Some(capture(vk::FormatFeatureFlags::SAMPLED_IMAGE)),
            Some(capture(vk::FormatFeatureFlags::BLIT_SRC)),
        ];
        let mut compressions = vec![None];
        for mask in 0..16u8 {
            for hdr in [Some(mask & 8 != 0), None] {
                for int64 in [Some(mask & 1 != 0), None] {
                    compressions.push(Some(CompressionFeatures {
                        bc: mask & 1 != 0,
                        etc2: mask & 2 != 0,
                        astc_ldr: mask & 4 != 0,
                        astc_hdr: hdr,
                        image_int64_atomic: int64,
                        sampler_ycbcr_conversion: Some(true),
                    }));
                }
            }
        }
        for compression in compressions {
            for state in &formats {
                let result =
                    check_table_queries(&TEXTURE_FORMAT_TABLE, &keys, |rule: &FormatRule| {
                        let row = TEXTURE_FORMAT_TABLE
                            .iter()
                            .find(|r| r.rule == *rule)
                            .expect("row of the rule");
                        format_query_of(state.as_ref(), compression, row.feature).expect("row")
                    });
                assert!(result.is_ok());
            }
        }
    }

    #[test]
    // 形式特性の 43 行は圧縮の状態に影響されず、BC は bc だけに従い、行の無い鍵は None。
    fn existing_rows_keep_their_values_for_every_etc2_and_astc_state() {
        let snapshots = [
            None,
            Some(capture(vk::FormatFeatureFlags::SAMPLED_IMAGE)),
            Some(capture(vk::FormatFeatureFlags::empty())),
            Some(capture(without_sampled_image())),
        ];
        let unlisted: Vec<FeatureId> =
            fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS
                .iter()
                .copied()
                .filter(|key| !TEXTURE_FORMAT_TABLE.iter().any(|r| r.feature == *key))
                .collect();
        for mask in 0..8u8 {
            for astc_hdr in [None, Some(false), Some(true)] {
                let c = Some(CompressionFeatures {
                    bc: mask & 1 != 0,
                    etc2: mask & 2 != 0,
                    astc_ldr: mask & 4 != 0,
                    astc_hdr,
                    image_int64_atomic: Some(true),
                    sampler_ycbcr_conversion: Some(true),
                });
                for formats in &snapshots {
                    let formats = formats.as_ref();
                    for row in sampled_rows() {
                        assert_eq!(
                            format_query_of(formats, c, row.feature),
                            format_query_of(formats, None, row.feature),
                            "{:?}",
                            row.feature
                        );
                    }
                    let bc = if mask & 1 != 0 { s2() } else { unsupported() };
                    for key in bc_keys() {
                        assert_eq!(format_query_of(formats, c, key), Some(bc), "{key:?}");
                    }
                    for &key in &unlisted {
                        assert_eq!(format_query_of(formats, c, key), None, "{key:?}");
                    }
                }
            }
        }
    }

    /// 表の形式と深度・ステンシルの候補をすべて捕捉した記録。
    fn capture_all(flags: vk::FormatFeatureFlags) -> FormatSnapshot {
        capture_format_features(V1_1, V1_1, captured_formats(), |_| flags).expect("captured")
    }

    fn depth_keys() -> [FeatureId; 5] {
        [
            TEXFORMAT_STENCIL8,
            TEXFORMAT_DEPTH16_UNORM,
            TEXFORMAT_DEPTH24_PLUS,
            TEXFORMAT_DEPTH24_PLUS_STENCIL8,
            TEXFORMAT_DEPTH32_FLOAT_STENCIL8,
        ]
    }

    fn candidates_of(key: FeatureId) -> &'static [vk::Format] {
        let rows: Vec<_> = TEXTURE_FORMAT_TABLE
            .iter()
            .filter(|r| r.feature == key)
            .collect();
        assert_eq!(rows.len(), 1);
        let FormatRule::DepthStencil { candidates } = rows[0].rule else {
            panic!("not a depth-stencil row");
        };
        candidates
    }

    /// `holders` の形式だけが `DEPTH_STENCIL_ATTACHMENT` を持つ記録。
    fn capture_holding(holders: &[vk::Format]) -> FormatSnapshot {
        capture_format_features(V1_1, V1_1, captured_formats(), |f| {
            if holders.contains(&f) {
                vk::FormatFeatureFlags::DEPTH_STENCIL_ATTACHMENT
            } else {
                vk::FormatFeatureFlags::empty()
            }
        })
        .expect("captured")
    }

    fn value_of(snapshot: Option<&FormatSnapshot>, key: FeatureId) -> CapabilityQuery {
        format_query_of(snapshot, None, key).expect("row")
    }

    #[test]
    fn depth_stencil_rows_are_five_with_the_listed_candidates() {
        use vk::Format as F;
        let want: [(FeatureId, &[vk::Format]); 5] = [
            (
                TEXFORMAT_STENCIL8,
                &[F::S8_UINT, F::D24_UNORM_S8_UINT, F::D32_SFLOAT_S8_UINT],
            ),
            (TEXFORMAT_DEPTH16_UNORM, &[F::D16_UNORM]),
            (
                TEXFORMAT_DEPTH24_PLUS,
                &[F::X8_D24_UNORM_PACK32, F::D32_SFLOAT],
            ),
            (
                TEXFORMAT_DEPTH24_PLUS_STENCIL8,
                &[F::D24_UNORM_S8_UINT, F::D32_SFLOAT_S8_UINT],
            ),
            (TEXFORMAT_DEPTH32_FLOAT_STENCIL8, &[F::D32_SFLOAT_S8_UINT]),
        ];
        for (key, candidates) in want {
            assert!(candidates_of(key) == candidates, "{key:?}");
        }
        let rows = TEXTURE_FORMAT_TABLE
            .iter()
            .filter(|r| matches!(r.rule, FormatRule::DepthStencil { .. }))
            .count();
        assert_eq!(rows, 5);
        assert!(
            TEXTURE_FORMAT_TABLE
                .iter()
                .all(|r| r.feature
                    != fandhe_silicon_core::texture_format_key::TEXFORMAT_DEPTH32_FLOAT)
        );
    }

    #[test]
    fn selection_follows_candidate_order() {
        for key in [
            TEXFORMAT_STENCIL8,
            TEXFORMAT_DEPTH24_PLUS,
            TEXFORMAT_DEPTH24_PLUS_STENCIL8,
        ] {
            let candidates = candidates_of(key);
            // 先頭だけが持つ・先頭だけが持たない・どれも持たない・1 つずつ持つ。
            for (i, expected) in candidates.iter().enumerate() {
                let snapshot = capture_holding(&candidates[i..]);
                let choices = snapshot.depth_stencil;
                assert!(
                    choices.selected_format(key) == Some(*expected),
                    "{key:?} #{i}"
                );
                assert_eq!(value_of(Some(&snapshot), key), s2());
            }
            let only_last = capture_holding(&candidates[candidates.len() - 1..]);
            assert!(
                only_last.depth_stencil.selected_format(key) == candidates.last().copied(),
                "{key:?}"
            );
            let none = capture_holding(&[]);
            assert!(none.depth_stencil.choice_of(key) == Some(DepthStencilChoice::NoCandidate));
            assert_eq!(value_of(Some(&none), key), unsupported());
        }
    }

    #[test]
    fn single_candidate_rows_do_not_substitute() {
        use vk::Format as F;
        let others = capture_holding(&[
            F::S8_UINT,
            F::D24_UNORM_S8_UINT,
            F::X8_D24_UNORM_PACK32,
            F::D32_SFLOAT,
        ]);
        assert_eq!(
            value_of(Some(&others), TEXFORMAT_DEPTH16_UNORM),
            unsupported()
        );
        assert_eq!(
            value_of(Some(&others), TEXFORMAT_DEPTH32_FLOAT_STENCIL8),
            unsupported()
        );
        let own = capture_holding(&[F::D16_UNORM, F::D32_SFLOAT_S8_UINT]);
        assert_eq!(value_of(Some(&own), TEXFORMAT_DEPTH16_UNORM), s2());
        assert_eq!(value_of(Some(&own), TEXFORMAT_DEPTH32_FLOAT_STENCIL8), s2());
        assert!(own.depth_stencil.selected_format(TEXFORMAT_DEPTH16_UNORM) == Some(F::D16_UNORM));
    }

    #[test]
    fn depth_stencil_values_are_s0_without_capture() {
        for key in depth_keys() {
            assert_eq!(value_of(None, key), s0());
        }
        // 候補を捕捉していない記録でも S0 になる。
        let table_only = capture(vk::FormatFeatureFlags::DEPTH_STENCIL_ATTACHMENT);
        for key in depth_keys() {
            assert_eq!(value_of(Some(&table_only), key), s0());
        }
        for (i, p) in [(V1_0, V1_1), (V1_1, V1_0), (V1_1, V1_1 | (1 << 29))] {
            assert!(
                capture_format_features(i, p, captured_formats(), |_| {
                    vk::FormatFeatureFlags::empty()
                })
                .is_none()
            );
        }
    }

    #[test]
    fn values_follow_the_recorded_choice() {
        use vk::Format as F;
        let mut snapshot = capture_holding(&[F::D24_UNORM_S8_UINT]);
        let again = capture_holding(&[F::D24_UNORM_S8_UINT]);
        assert!(snapshot.depth_stencil == again.depth_stencil);
        let before: Vec<_> = depth_keys()
            .iter()
            .map(|k| value_of(Some(&snapshot), *k))
            .collect();
        // 保持した bit が食い違っても、値は記録に従う。
        for entry in &mut snapshot.entries[..snapshot.len] {
            entry.1 = vk::FormatFeatureFlags::empty();
        }
        let after: Vec<_> = depth_keys()
            .iter()
            .map(|k| value_of(Some(&snapshot), *k))
            .collect();
        assert!(before == after);
        assert_eq!(value_of(Some(&snapshot), TEXFORMAT_STENCIL8), s2());
        assert!(
            snapshot.depth_stencil.selected_format(TEXFORMAT_STENCIL8)
                == Some(F::D24_UNORM_S8_UINT)
        );
    }

    #[test]
    fn depth_candidates_keep_only_their_bit_and_do_not_move_other_rows() {
        let all = capture_all(vk::FormatFeatureFlags::from_raw(u32::MAX));
        for (format, _) in DEPTH_STENCIL_CANDIDATES {
            assert!(
                all.features_of(format) == Some(vk::FormatFeatureFlags::DEPTH_STENCIL_ATTACHMENT)
            );
        }
        let depth_only = capture_all(vk::FormatFeatureFlags::DEPTH_STENCIL_ATTACHMENT);
        for row in sampled_rows() {
            assert_eq!(value_of(Some(&depth_only), row.feature), unsupported());
        }
        let sampled = capture_all(vk::FormatFeatureFlags::SAMPLED_IMAGE);
        for row in sampled_rows() {
            assert_eq!(value_of(Some(&sampled), row.feature), s2());
        }
        for key in depth_keys() {
            assert_eq!(value_of(Some(&sampled), key), unsupported());
        }
    }

    #[test]
    fn captured_formats_hold_each_candidate_once_within_the_slots() {
        let formats: Vec<vk::Format> = captured_formats().collect();
        for (format, _) in DEPTH_STENCIL_CANDIDATES {
            assert_eq!(formats.iter().filter(|f| **f == format).count(), 1);
        }
        let mut unique = formats.clone();
        unique.sort_by_key(|f| f.as_raw());
        unique.dedup();
        assert_eq!(unique.len(), formats.len());
        assert!(unique.len() <= FORMAT_SLOTS);
        let calls = Cell::new(0usize);
        let read = |_| {
            calls.set(calls.get() + 1);
            vk::FormatFeatureFlags::empty()
        };
        let doubled = captured_formats().chain(captured_formats());
        let snapshot = capture_format_features(V1_1, V1_1, doubled, read).expect("captured");
        assert_eq!(calls.get(), formats.len());
        assert_eq!(snapshot.len, formats.len());
    }

    /// 捕捉した bit の有無がそのまま答えになり、捕捉に無い形式は偽。
    #[cfg(feature = "graphics")]
    #[test]
    fn depth_attachment_support_follows_the_captured_bit() {
        use vk::{Format as F, FormatFeatureFlags as Bits};
        let capture = |bits| {
            capture_format_features(V1_1, V1_1, [F::D32_SFLOAT], |_| bits).expect("captured")
        };
        let with = capture(Bits::DEPTH_STENCIL_ATTACHMENT | Bits::SAMPLED_IMAGE);
        assert!(with.supports_depth_stencil_attachment(F::D32_SFLOAT));
        assert!(!with.supports_depth_stencil_attachment(F::D16_UNORM));
        assert!(!capture(Bits::SAMPLED_IMAGE).supports_depth_stencil_attachment(F::D32_SFLOAT));
    }

    #[test]
    fn depth_stencil_texel_bytes_are_the_listed_values() {
        use vk::Format as F;
        let want = [
            (F::S8_UINT, 1),
            (F::D16_UNORM, 2),
            (F::X8_D24_UNORM_PACK32, 4),
            (F::D32_SFLOAT, 4),
            (F::D24_UNORM_S8_UINT, 4),
            (F::D32_SFLOAT_S8_UINT, 8),
        ];
        for (format, bytes) in want {
            assert_eq!(depth_stencil_texel_bytes(format), Some(bytes));
        }
        assert_eq!(depth_stencil_texel_bytes(F::R8G8B8A8_UNORM), None);
        assert_eq!(depth_stencil_texel_bytes(F::UNDEFINED), None);
    }

    #[cfg(feature = "test-support")]
    #[test]
    fn depth_stencil_keys_pass_the_common_table_checks() {
        use fandhe_silicon_core::capability_table_check::check_table_queries;
        let keys = depth_keys();
        for snapshot in [
            None,
            Some(capture_all(
                vk::FormatFeatureFlags::DEPTH_STENCIL_ATTACHMENT,
            )),
            Some(capture_all(vk::FormatFeatureFlags::empty())),
        ] {
            let result = check_table_queries(&TEXTURE_FORMAT_TABLE, &keys, |rule: &FormatRule| {
                let row = TEXTURE_FORMAT_TABLE
                    .iter()
                    .find(|r| r.rule == *rule)
                    .expect("row of the rule");
                value_of(snapshot.as_ref(), row.feature)
            });
            assert!(result.is_ok());
        }
    }

    const THREE_FORMATS: [vk::Format; 3] = [
        vk::Format::R64_UINT,
        vk::Format::G8_B8R8_2PLANE_420_UNORM,
        vk::Format::G10X6_B10X6R10X6_2PLANE_420_UNORM_3PACK16,
    ];

    fn three_keys() -> [FeatureId; 3] {
        use fandhe_silicon_core::texture_format_key::{
            TEXFORMAT_NV12, TEXFORMAT_P010, TEXFORMAT_R64_UINT,
        };
        [TEXFORMAT_R64_UINT, TEXFORMAT_NV12, TEXFORMAT_P010]
    }

    fn subsets(bits: &[vk::FormatFeatureFlags]) -> Vec<vk::FormatFeatureFlags> {
        (0..1u32 << bits.len())
            .map(|mask| {
                bits.iter()
                    .enumerate()
                    .filter(|(i, _)| mask & (1 << i) != 0)
                    .fold(vk::FormatFeatureFlags::empty(), |acc, (_, b)| acc | *b)
            })
            .collect()
    }

    #[test]
    fn r64_uint_nv12_p010_values_follow_the_capture_end_to_end() {
        let versions = [
            (V1_0, false),
            (V1_1, true),
            (vk::make_api_version(0, 1, 2, 0), true),
            (vk::make_api_version(0, 1, 3, 0), true),
            (V1_1 | (1 << 29), false),
        ];
        let int64_bits = [
            vk::FormatFeatureFlags::STORAGE_IMAGE,
            vk::FormatFeatureFlags::STORAGE_IMAGE_ATOMIC,
        ];
        for (version, from_1_1) in versions {
            for listed in [false, true] {
                for feature in [false, true] {
                    for flags in subsets(&int64_bits).into_iter().chain(subsets(&YCBCR_BITS)) {
                        let int64 =
                            capture_image_int64_atomic(version, version, || Ok(listed), || feature)
                                .expect("capture");
                        let ycbcr = capture_sampler_ycbcr_conversion(version, version, || feature);
                        let formats =
                            capture_format_features(version, version, table_formats(), |_| flags);
                        let compression = compression_features_of(
                            &vk::PhysicalDeviceFeatures::default(),
                            None,
                            int64,
                            ycbcr,
                        );
                        let [r64, nv12, p010] = three_keys();
                        let got = |key| format_query_of(formats.as_ref(), Some(compression), key);
                        if !from_1_1 {
                            for key in three_keys() {
                                assert_eq!(got(key), Some(s0()));
                            }
                            continue;
                        }
                        let r64_ok = listed && feature && flags.contains(storage_bits());
                        let ycbcr_ok = feature
                            && flags.contains(YCBCR_BITS[0] | YCBCR_BITS[1] | YCBCR_BITS[2]);
                        let pick = |ok| if ok { s2() } else { unsupported() };
                        assert_eq!(got(r64), Some(pick(r64_ok)));
                        assert_eq!(got(nv12), Some(pick(ycbcr_ok)));
                        assert_eq!(got(p010), Some(pick(ycbcr_ok)));
                    }
                }
            }
        }
    }

    #[test]
    fn three_rows_are_s0_only_when_a_capture_is_missing() {
        let all_bits = storage_bits() | YCBCR_BITS[0] | YCBCR_BITS[1] | YCBCR_BITS[2];
        for flags in subsets(&[
            vk::FormatFeatureFlags::STORAGE_IMAGE,
            vk::FormatFeatureFlags::STORAGE_IMAGE_ATOMIC,
            vk::FormatFeatureFlags::SAMPLED_IMAGE,
            vk::FormatFeatureFlags::TRANSFER_SRC,
            vk::FormatFeatureFlags::TRANSFER_DST,
        ])
        .into_iter()
        .chain([all_bits])
        {
            let snapshot = capture(flags);
            for format in THREE_FORMATS {
                assert!(snapshot.features_of(format).is_some());
            }
            for compression in [Some(true), Some(false)] {
                let c = Some(CompressionFeatures {
                    image_int64_atomic: compression,
                    sampler_ycbcr_conversion: compression,
                    ..all_features(true)
                });
                for key in three_keys() {
                    let got = format_query_of(Some(&snapshot), c, key).expect("row");
                    assert!(got.level != CapabilityLevel::S0);
                }
            }
            for key in three_keys() {
                assert_eq!(
                    format_query_of(None, Some(all_features(true)), key),
                    Some(s0())
                );
            }
        }
        for key in three_keys() {
            assert_eq!(
                format_query_of(Some(&capture(all_bits)), None, key),
                Some(s0())
            );
        }
    }

    #[test]
    fn int64_and_ycbcr_fields_do_not_reach_other_rows() {
        let snapshot = capture(storage_bits() | YCBCR_BITS[0] | YCBCR_BITS[1] | YCBCR_BITS[2]);
        let fields = [None, Some(false), Some(true)];
        let three = three_keys();
        let others: Vec<FeatureId> = TEXTURE_FORMAT_TABLE
            .iter()
            .map(|r| r.feature)
            .filter(|k| !three.contains(k))
            .collect();
        assert!(!others.is_empty());
        let make = |int64, ycbcr| {
            Some(CompressionFeatures {
                image_int64_atomic: int64,
                sampler_ycbcr_conversion: ycbcr,
                ..all_features(true)
            })
        };
        let base: Vec<_> = others
            .iter()
            .map(|k| {
                let q = format_query_of(Some(&snapshot), make(Some(true), Some(true)), *k);
                (*k, q)
            })
            .collect();
        for int64 in fields {
            for ycbcr in fields {
                let c = make(int64, ycbcr);
                let get = |key| format_query_of(Some(&snapshot), c, key).expect("row");
                let expect = |field: Option<bool>| match field {
                    None => s0(),
                    Some(true) => s2(),
                    Some(false) => unsupported(),
                };
                assert_eq!(get(three[0]), expect(int64));
                assert_eq!(get(three[1]), expect(ycbcr));
                assert_eq!(get(three[2]), expect(ycbcr));
                for (key, q) in &base {
                    assert_eq!(get(*key), q.expect("row"));
                }
            }
        }
    }

    #[test]
    fn each_unread_bit_leaves_the_three_values_unchanged() {
        let unread = [
            vk::FormatFeatureFlags::VERTEX_BUFFER,
            vk::FormatFeatureFlags::COLOR_ATTACHMENT,
            vk::FormatFeatureFlags::BLIT_SRC,
            vk::FormatFeatureFlags::BLIT_DST,
            vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR,
            vk::FormatFeatureFlags::MIDPOINT_CHROMA_SAMPLES,
            vk::FormatFeatureFlags::COSITED_CHROMA_SAMPLES,
            vk::FormatFeatureFlags::UNIFORM_TEXEL_BUFFER,
            vk::FormatFeatureFlags::STORAGE_TEXEL_BUFFER,
        ];
        let read = [
            (THREE_FORMATS[0], INT64_IMAGE_ATOMIC_BITS),
            (THREE_FORMATS[1], YCBCR_SAMPLED_BITS),
            (THREE_FORMATS[2], YCBCR_SAMPLED_BITS),
        ];
        let compression = Some(all_features(true));
        for base in subsets(&[
            vk::FormatFeatureFlags::STORAGE_IMAGE,
            vk::FormatFeatureFlags::STORAGE_IMAGE_ATOMIC,
            vk::FormatFeatureFlags::SAMPLED_IMAGE,
            vk::FormatFeatureFlags::TRANSFER_SRC,
            vk::FormatFeatureFlags::TRANSFER_DST,
        ]) {
            let plain = capture(base);
            for extra in unread {
                let noisy = capture(base | extra);
                for (format, bits) in read {
                    let kept = noisy.features_of(format).expect("captured");
                    assert!(kept == base & bits);
                    assert!(kept == plain.features_of(format).expect("captured"));
                }
                for key in three_keys() {
                    assert_eq!(
                        format_query_of(Some(&noisy), compression, key),
                        format_query_of(Some(&plain), compression, key)
                    );
                }
            }
        }
    }

    #[cfg(feature = "test-support")]
    #[test]
    fn common_table_checks_pass_when_the_three_rows_are_s2() {
        use fandhe_silicon_core::capability_table_check::check_table_queries;
        use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;
        let flags = storage_bits()
            | vk::FormatFeatureFlags::SAMPLED_IMAGE
            | vk::FormatFeatureFlags::TRANSFER_SRC
            | vk::FormatFeatureFlags::TRANSFER_DST;
        let state = capture(flags);
        for field in [Some(true), Some(false), None] {
            let compression = Some(CompressionFeatures {
                image_int64_atomic: field,
                sampler_ycbcr_conversion: field,
                ..all_features(true)
            });
            let result = check_table_queries(
                &TEXTURE_FORMAT_TABLE,
                TEXTURE_FORMAT_QUERY_KEYS,
                |rule: &FormatRule| {
                    let row = TEXTURE_FORMAT_TABLE
                        .iter()
                        .find(|r| r.rule == *rule)
                        .expect("row of the rule");
                    format_query_of(Some(&state), compression, row.feature).expect("row")
                },
            );
            assert!(result.is_ok());
        }
    }
}
