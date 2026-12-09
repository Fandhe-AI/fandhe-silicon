//! Metal の背後実装の 8 ビット系 15 形式（TASK-1315 のポインタ）と 32 ビット系・詰め形式 13 形式
//! （TASK-1317 のポインタ）と 16 ビット系 15 形式（TASK-1316 のポインタ）の鍵の問合せと、2D テクスチャの作成の突き合わせ。
//! BC 系 14 形式（TASK-1319 のポインタ）も対象に含める。BC の期待は device の `supportsBCTextureCompression` の真偽から決まる。
//! ETC2・EAC 10 形式と ASTC 42 形式（TASK-1320 のポインタ）も対象に含める。ASTC の `Hdr` の鍵は Apple6 以上の device を前提にする。
//! depth-stencil 5 形式（TASK-1321 のポインタ）も対象に含める。期待は Apple2 以上の device を前提にする。
//!
//! 各鍵で `query_ex` が共通の枠を通ること、問合せの値が `Unsupported` でないこと、問合せの値と
//! 同じ形式の 2D テクスチャの作成の可否が一致することを確かめる。
//! どの試験も Metal の device に触るので `#[ignore]` を付ける。macOS 以外ではこのファイルは 0 件になる。
//! どの試験も Apple の GPU family を持つ device（Apple Silicon の Mac）を前提にする。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::{
    BackendKind, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
};
use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::texture::{
    TextureDescriptor, TextureDimension, TextureExtent, TextureHandle, TextureOps, TextureUsage,
};
use fandhe_silicon_core::texture_format::{AstcBlock, AstcChannel, TextureFormat};
use fandhe_silicon_core::texture_format_key::{self as keys, TEXTURE_FORMAT_ROWS};
use fandhe_silicon_core::texture_format_query_check::{
    check_rowless_texture_format_keys, check_texture_format_features, check_texture_format_queries,
    texture_format_keys_without_rows,
};
use objc2_metal::{MTLCreateSystemDefaultDevice, MTLDevice};

/// 8 ビット系 15 形式と形式の鍵の組。
const EIGHT_BIT: [(TextureFormat, FeatureId); 15] = [
    (TextureFormat::R8Unorm, keys::TEXFORMAT_R8_UNORM),
    (TextureFormat::R8Snorm, keys::TEXFORMAT_R8_SNORM),
    (TextureFormat::R8Uint, keys::TEXFORMAT_R8_UINT),
    (TextureFormat::R8Sint, keys::TEXFORMAT_R8_SINT),
    (TextureFormat::Rg8Unorm, keys::TEXFORMAT_RG8_UNORM),
    (TextureFormat::Rg8Snorm, keys::TEXFORMAT_RG8_SNORM),
    (TextureFormat::Rg8Uint, keys::TEXFORMAT_RG8_UINT),
    (TextureFormat::Rg8Sint, keys::TEXFORMAT_RG8_SINT),
    (TextureFormat::Rgba8Unorm, keys::TEXFORMAT_RGBA8_UNORM),
    (
        TextureFormat::Rgba8UnormSrgb,
        keys::TEXFORMAT_RGBA8_UNORM_SRGB,
    ),
    (TextureFormat::Rgba8Snorm, keys::TEXFORMAT_RGBA8_SNORM),
    (TextureFormat::Rgba8Uint, keys::TEXFORMAT_RGBA8_UINT),
    (TextureFormat::Rgba8Sint, keys::TEXFORMAT_RGBA8_SINT),
    (TextureFormat::Bgra8Unorm, keys::TEXFORMAT_BGRA8_UNORM),
    (
        TextureFormat::Bgra8UnormSrgb,
        keys::TEXFORMAT_BGRA8_UNORM_SRGB,
    ),
];

/// 32 ビット系 9 形式・詰め形式 4 形式と形式の鍵の組。
const WIDE_PACKED: [(TextureFormat, FeatureId); 13] = [
    (TextureFormat::R32Uint, keys::TEXFORMAT_R32_UINT),
    (TextureFormat::R32Sint, keys::TEXFORMAT_R32_SINT),
    (TextureFormat::R32Float, keys::TEXFORMAT_R32_FLOAT),
    (TextureFormat::Rgb9e5Ufloat, keys::TEXFORMAT_RGB9E5_UFLOAT),
    (TextureFormat::Rgb10a2Uint, keys::TEXFORMAT_RGB10A2_UINT),
    (TextureFormat::Rgb10a2Unorm, keys::TEXFORMAT_RGB10A2_UNORM),
    (TextureFormat::Rg11b10Ufloat, keys::TEXFORMAT_RG11B10_UFLOAT),
    (TextureFormat::Rg32Uint, keys::TEXFORMAT_RG32_UINT),
    (TextureFormat::Rg32Sint, keys::TEXFORMAT_RG32_SINT),
    (TextureFormat::Rg32Float, keys::TEXFORMAT_RG32_FLOAT),
    (TextureFormat::Rgba32Uint, keys::TEXFORMAT_RGBA32_UINT),
    (TextureFormat::Rgba32Sint, keys::TEXFORMAT_RGBA32_SINT),
    (TextureFormat::Rgba32Float, keys::TEXFORMAT_RGBA32_FLOAT),
];

/// Apple2 以上の device が 13 鍵に返す値（device の結果からは作らない）。
const WIDE_PACKED_EXPECTED: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S2,
    unsupported_reason: None,
    evidence: Some(CapabilityEvidence::RuntimeApi),
};

/// 16 ビット系 15 形式と形式の鍵の組。
const SIXTEEN_BIT: [(TextureFormat, FeatureId); 15] = [
    (TextureFormat::R16Uint, keys::TEXFORMAT_R16_UINT),
    (TextureFormat::R16Sint, keys::TEXFORMAT_R16_SINT),
    (TextureFormat::R16Unorm, keys::TEXFORMAT_R16_UNORM),
    (TextureFormat::R16Snorm, keys::TEXFORMAT_R16_SNORM),
    (TextureFormat::R16Float, keys::TEXFORMAT_R16_FLOAT),
    (TextureFormat::Rg16Uint, keys::TEXFORMAT_RG16_UINT),
    (TextureFormat::Rg16Sint, keys::TEXFORMAT_RG16_SINT),
    (TextureFormat::Rg16Unorm, keys::TEXFORMAT_RG16_UNORM),
    (TextureFormat::Rg16Snorm, keys::TEXFORMAT_RG16_SNORM),
    (TextureFormat::Rg16Float, keys::TEXFORMAT_RG16_FLOAT),
    (TextureFormat::Rgba16Uint, keys::TEXFORMAT_RGBA16_UINT),
    (TextureFormat::Rgba16Sint, keys::TEXFORMAT_RGBA16_SINT),
    (TextureFormat::Rgba16Unorm, keys::TEXFORMAT_RGBA16_UNORM),
    (TextureFormat::Rgba16Snorm, keys::TEXFORMAT_RGBA16_SNORM),
    (TextureFormat::Rgba16Float, keys::TEXFORMAT_RGBA16_FLOAT),
];

/// Apple2 以上の device が 15 鍵に返す値（device の結果からは作らない）。
const SIXTEEN_BIT_EXPECTED: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S2,
    unsupported_reason: None,
    evidence: Some(CapabilityEvidence::RuntimeApi),
};

/// BC 系 14 形式と形式の鍵の組。
const BC_14: [(TextureFormat, FeatureId); 14] = [
    (TextureFormat::Bc1RgbaUnorm, keys::TEXFORMAT_BC1_RGBA_UNORM),
    (
        TextureFormat::Bc1RgbaUnormSrgb,
        keys::TEXFORMAT_BC1_RGBA_UNORM_SRGB,
    ),
    (TextureFormat::Bc2RgbaUnorm, keys::TEXFORMAT_BC2_RGBA_UNORM),
    (
        TextureFormat::Bc2RgbaUnormSrgb,
        keys::TEXFORMAT_BC2_RGBA_UNORM_SRGB,
    ),
    (TextureFormat::Bc3RgbaUnorm, keys::TEXFORMAT_BC3_RGBA_UNORM),
    (
        TextureFormat::Bc3RgbaUnormSrgb,
        keys::TEXFORMAT_BC3_RGBA_UNORM_SRGB,
    ),
    (TextureFormat::Bc4RUnorm, keys::TEXFORMAT_BC4_R_UNORM),
    (TextureFormat::Bc4RSnorm, keys::TEXFORMAT_BC4_R_SNORM),
    (TextureFormat::Bc5RgUnorm, keys::TEXFORMAT_BC5_RG_UNORM),
    (TextureFormat::Bc5RgSnorm, keys::TEXFORMAT_BC5_RG_SNORM),
    (
        TextureFormat::Bc6hRgbUfloat,
        keys::TEXFORMAT_BC6H_RGB_UFLOAT,
    ),
    (TextureFormat::Bc6hRgbFloat, keys::TEXFORMAT_BC6H_RGB_FLOAT),
    (TextureFormat::Bc7RgbaUnorm, keys::TEXFORMAT_BC7_RGBA_UNORM),
    (
        TextureFormat::Bc7RgbaUnormSrgb,
        keys::TEXFORMAT_BC7_RGBA_UNORM_SRGB,
    ),
];

/// BC の性質が真の device が 14 鍵に返す値（device の結果からは作らない）。
const BC_SUPPORTED_EXPECTED: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S2,
    unsupported_reason: None,
    evidence: Some(CapabilityEvidence::RuntimeApi),
};

/// BC の性質が偽の device が 14 鍵に返す値（device の結果からは作らない）。
const BC_UNSUPPORTED_EXPECTED: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::NotSupported),
    evidence: Some(CapabilityEvidence::RuntimeApi),
};

/// 性質の真偽から 14 鍵の期待の値を返す。
fn bc_expected(bc: bool) -> CapabilityQuery {
    if bc {
        BC_SUPPORTED_EXPECTED
    } else {
        BC_UNSUPPORTED_EXPECTED
    }
}

/// 既定の Metal の device の BC 圧縮の性質を読む。
fn device_supports_bc() -> bool {
    MTLCreateSystemDefaultDevice()
        .expect("the default Metal device must exist in this session")
        .supportsBCTextureCompression()
}

/// ETC2・EAC 10 形式と ASTC 42 形式（block が外・channel が内）と形式の鍵の組。
const ETC2_EAC_ASTC: [(TextureFormat, FeatureId); 52] = [
    (
        TextureFormat::Etc2Rgb8Unorm,
        keys::TEXFORMAT_ETC2_RGB8_UNORM,
    ),
    (
        TextureFormat::Etc2Rgb8UnormSrgb,
        keys::TEXFORMAT_ETC2_RGB8_UNORM_SRGB,
    ),
    (
        TextureFormat::Etc2Rgb8A1Unorm,
        keys::TEXFORMAT_ETC2_RGB8_A1_UNORM,
    ),
    (
        TextureFormat::Etc2Rgb8A1UnormSrgb,
        keys::TEXFORMAT_ETC2_RGB8_A1_UNORM_SRGB,
    ),
    (
        TextureFormat::Etc2Rgba8Unorm,
        keys::TEXFORMAT_ETC2_RGBA8_UNORM,
    ),
    (
        TextureFormat::Etc2Rgba8UnormSrgb,
        keys::TEXFORMAT_ETC2_RGBA8_UNORM_SRGB,
    ),
    (TextureFormat::EacR11Unorm, keys::TEXFORMAT_EAC_R11_UNORM),
    (TextureFormat::EacR11Snorm, keys::TEXFORMAT_EAC_R11_SNORM),
    (TextureFormat::EacRg11Unorm, keys::TEXFORMAT_EAC_RG11_UNORM),
    (TextureFormat::EacRg11Snorm, keys::TEXFORMAT_EAC_RG11_SNORM),
    (
        TextureFormat::Astc {
            block: AstcBlock::B4x4,
            channel: AstcChannel::Unorm,
        },
        keys::TEXFORMAT_ASTC_B4X4_UNORM,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B4x4,
            channel: AstcChannel::UnormSrgb,
        },
        keys::TEXFORMAT_ASTC_B4X4_UNORM_SRGB,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B4x4,
            channel: AstcChannel::Hdr,
        },
        keys::TEXFORMAT_ASTC_B4X4_HDR,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B5x4,
            channel: AstcChannel::Unorm,
        },
        keys::TEXFORMAT_ASTC_B5X4_UNORM,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B5x4,
            channel: AstcChannel::UnormSrgb,
        },
        keys::TEXFORMAT_ASTC_B5X4_UNORM_SRGB,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B5x4,
            channel: AstcChannel::Hdr,
        },
        keys::TEXFORMAT_ASTC_B5X4_HDR,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B5x5,
            channel: AstcChannel::Unorm,
        },
        keys::TEXFORMAT_ASTC_B5X5_UNORM,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B5x5,
            channel: AstcChannel::UnormSrgb,
        },
        keys::TEXFORMAT_ASTC_B5X5_UNORM_SRGB,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B5x5,
            channel: AstcChannel::Hdr,
        },
        keys::TEXFORMAT_ASTC_B5X5_HDR,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B6x5,
            channel: AstcChannel::Unorm,
        },
        keys::TEXFORMAT_ASTC_B6X5_UNORM,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B6x5,
            channel: AstcChannel::UnormSrgb,
        },
        keys::TEXFORMAT_ASTC_B6X5_UNORM_SRGB,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B6x5,
            channel: AstcChannel::Hdr,
        },
        keys::TEXFORMAT_ASTC_B6X5_HDR,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B6x6,
            channel: AstcChannel::Unorm,
        },
        keys::TEXFORMAT_ASTC_B6X6_UNORM,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B6x6,
            channel: AstcChannel::UnormSrgb,
        },
        keys::TEXFORMAT_ASTC_B6X6_UNORM_SRGB,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B6x6,
            channel: AstcChannel::Hdr,
        },
        keys::TEXFORMAT_ASTC_B6X6_HDR,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B8x5,
            channel: AstcChannel::Unorm,
        },
        keys::TEXFORMAT_ASTC_B8X5_UNORM,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B8x5,
            channel: AstcChannel::UnormSrgb,
        },
        keys::TEXFORMAT_ASTC_B8X5_UNORM_SRGB,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B8x5,
            channel: AstcChannel::Hdr,
        },
        keys::TEXFORMAT_ASTC_B8X5_HDR,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B8x6,
            channel: AstcChannel::Unorm,
        },
        keys::TEXFORMAT_ASTC_B8X6_UNORM,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B8x6,
            channel: AstcChannel::UnormSrgb,
        },
        keys::TEXFORMAT_ASTC_B8X6_UNORM_SRGB,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B8x6,
            channel: AstcChannel::Hdr,
        },
        keys::TEXFORMAT_ASTC_B8X6_HDR,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B8x8,
            channel: AstcChannel::Unorm,
        },
        keys::TEXFORMAT_ASTC_B8X8_UNORM,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B8x8,
            channel: AstcChannel::UnormSrgb,
        },
        keys::TEXFORMAT_ASTC_B8X8_UNORM_SRGB,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B8x8,
            channel: AstcChannel::Hdr,
        },
        keys::TEXFORMAT_ASTC_B8X8_HDR,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B10x5,
            channel: AstcChannel::Unorm,
        },
        keys::TEXFORMAT_ASTC_B10X5_UNORM,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B10x5,
            channel: AstcChannel::UnormSrgb,
        },
        keys::TEXFORMAT_ASTC_B10X5_UNORM_SRGB,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B10x5,
            channel: AstcChannel::Hdr,
        },
        keys::TEXFORMAT_ASTC_B10X5_HDR,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B10x6,
            channel: AstcChannel::Unorm,
        },
        keys::TEXFORMAT_ASTC_B10X6_UNORM,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B10x6,
            channel: AstcChannel::UnormSrgb,
        },
        keys::TEXFORMAT_ASTC_B10X6_UNORM_SRGB,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B10x6,
            channel: AstcChannel::Hdr,
        },
        keys::TEXFORMAT_ASTC_B10X6_HDR,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B10x8,
            channel: AstcChannel::Unorm,
        },
        keys::TEXFORMAT_ASTC_B10X8_UNORM,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B10x8,
            channel: AstcChannel::UnormSrgb,
        },
        keys::TEXFORMAT_ASTC_B10X8_UNORM_SRGB,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B10x8,
            channel: AstcChannel::Hdr,
        },
        keys::TEXFORMAT_ASTC_B10X8_HDR,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B10x10,
            channel: AstcChannel::Unorm,
        },
        keys::TEXFORMAT_ASTC_B10X10_UNORM,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B10x10,
            channel: AstcChannel::UnormSrgb,
        },
        keys::TEXFORMAT_ASTC_B10X10_UNORM_SRGB,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B10x10,
            channel: AstcChannel::Hdr,
        },
        keys::TEXFORMAT_ASTC_B10X10_HDR,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B12x10,
            channel: AstcChannel::Unorm,
        },
        keys::TEXFORMAT_ASTC_B12X10_UNORM,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B12x10,
            channel: AstcChannel::UnormSrgb,
        },
        keys::TEXFORMAT_ASTC_B12X10_UNORM_SRGB,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B12x10,
            channel: AstcChannel::Hdr,
        },
        keys::TEXFORMAT_ASTC_B12X10_HDR,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B12x12,
            channel: AstcChannel::Unorm,
        },
        keys::TEXFORMAT_ASTC_B12X12_UNORM,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B12x12,
            channel: AstcChannel::UnormSrgb,
        },
        keys::TEXFORMAT_ASTC_B12X12_UNORM_SRGB,
    ),
    (
        TextureFormat::Astc {
            block: AstcBlock::B12x12,
            channel: AstcChannel::Hdr,
        },
        keys::TEXFORMAT_ASTC_B12X12_HDR,
    ),
];

/// Apple2 以上の device が 52 鍵に返す値。`Hdr` の鍵は Apple6 以上の device で同じ値になる（device の結果からは作らない）。
const ETC2_EAC_ASTC_EXPECTED: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S2,
    unsupported_reason: None,
    evidence: Some(CapabilityEvidence::RuntimeApi),
};

/// ASTC の `Hdr` の形式か。
fn is_hdr(format: TextureFormat) -> bool {
    matches!(
        format,
        TextureFormat::Astc {
            channel: AstcChannel::Hdr,
            ..
        }
    )
}

/// 52 組の形式・鍵が重ならず、ASTC の組が block と channel の全組と一致し、件数の内訳が合うことを照らす。
fn assert_etc2_eac_astc_shape() {
    for (i, &(format, key)) in ETC2_EAC_ASTC.iter().enumerate() {
        for &(other_format, other_key) in &ETC2_EAC_ASTC[i + 1..] {
            assert_ne!(format, other_format);
            assert_ne!(key, other_key);
        }
    }
    let astc: Vec<TextureFormat> = ETC2_EAC_ASTC
        .iter()
        .map(|&(format, _)| format)
        .filter(|f| matches!(f, TextureFormat::Astc { .. }))
        .collect();
    assert_eq!(
        astc.len(),
        AstcBlock::all().len() * AstcChannel::all().len()
    );
    for &block in AstcBlock::all() {
        for &channel in AstcChannel::all() {
            assert!(astc.contains(&TextureFormat::Astc { block, channel }));
        }
    }
    let hdr = ETC2_EAC_ASTC.iter().filter(|&&(f, _)| is_hdr(f)).count();
    assert_eq!(astc.len(), 42);
    assert_eq!(ETC2_EAC_ASTC.len() - astc.len(), 10);
    assert_eq!(astc.len() - hdr, 28);
    assert_eq!(hdr, 14);
}

/// depth-stencil 5 形式と形式の鍵の組。
const DEPTH_STENCIL: [(TextureFormat, FeatureId); 5] = [
    (TextureFormat::Stencil8, keys::TEXFORMAT_STENCIL8),
    (TextureFormat::Depth16Unorm, keys::TEXFORMAT_DEPTH16_UNORM),
    (TextureFormat::Depth24Plus, keys::TEXFORMAT_DEPTH24_PLUS),
    (
        TextureFormat::Depth24PlusStencil8,
        keys::TEXFORMAT_DEPTH24_PLUS_STENCIL8,
    ),
    (
        TextureFormat::Depth32FloatStencil8,
        keys::TEXFORMAT_DEPTH32_FLOAT_STENCIL8,
    ),
];

/// Apple2 以上の device が 5 鍵に返す値（device の結果からは作らない）。
const DEPTH_STENCIL_EXPECTED: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S2,
    unsupported_reason: None,
    evidence: Some(CapabilityEvidence::RuntimeApi),
};

/// 指定のプロファイルで device を作る。`Box<dyn Device>` は `Debug` を持たないので `match` で取り出す。
fn new_device(profile: Profile) -> Box<dyn Device> {
    match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(device) => device,
        Err(e) => panic!("request must succeed: {e:?}"),
    }
}

/// `textures()` の口。無ければ落とす。
fn textures(device: &dyn Device) -> &dyn TextureOps {
    match device.textures() {
        Some(ops) => ops,
        None => panic!("textures() must be Some"),
    }
}

/// 組が `TEXTURE_FORMAT_ROWS` の鍵と形式の組と 1 回ずつ一致することを照らす。
fn assert_pairs_match_rows(pairs: &[(TextureFormat, FeatureId)]) {
    for &(format, key) in pairs {
        let hits = TEXTURE_FORMAT_ROWS
            .iter()
            .flat_map(|row| row.keys.iter())
            .filter(|k| k.key == key && k.format == format)
            .count();
        assert_eq!(hits, 1, "{format:?} / {key:?}");
    }
}

/// 作れたテクスチャの問い合わせが記述子と等しいことを照らす。
fn assert_queries(handle: &TextureHandle, d: &TextureDescriptor<'_>) {
    assert_eq!(handle.size(), d.size, "{d:?}");
    assert_eq!(handle.width(), d.size.width, "{d:?}");
    assert_eq!(handle.height(), d.size.height, "{d:?}");
    assert_eq!(
        handle.depth_or_array_layers(),
        d.size.depth_or_array_layers,
        "{d:?}"
    );
    assert_eq!(handle.mip_level_count(), d.mip_level_count, "{d:?}");
    assert_eq!(handle.sample_count(), d.sample_count, "{d:?}");
    assert_eq!(handle.dimension(), d.dimension, "{d:?}");
    assert_eq!(handle.format(), d.format, "{d:?}");
    assert_eq!(handle.usage(), d.usage, "{d:?}");
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn eight_bit_format_keys_pass_the_common_frame() {
    assert_pairs_match_rows(&EIGHT_BIT);
    let keys: Vec<FeatureId> = EIGHT_BIT.iter().map(|&(_, key)| key).collect();
    for profile in [Profile::ComputeOnly, Profile::Graphics] {
        let device = new_device(profile);
        assert_eq!(
            check_texture_format_queries(device.as_ref(), &keys),
            Ok(()),
            "{profile:?}"
        );
        assert_eq!(
            check_texture_format_features(device.as_ref(), TEXTURE_FORMAT_ROWS),
            Ok(()),
            "{profile:?}"
        );
        assert_eq!(
            check_rowless_texture_format_keys(device.as_ref()),
            Ok(()),
            "{profile:?}"
        );
        assert_eq!(
            texture_format_keys_without_rows(device.as_ref(), &keys),
            Vec::<FeatureId>::new(),
            "{profile:?}"
        );
        for (format, key) in EIGHT_BIT {
            let q = device.query_ex(key);
            println!(
                "{profile:?} {format:?}: level={:?} reason={:?} evidence={:?}",
                q.level, q.unsupported_reason, q.evidence
            );
        }
    }
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn eight_bit_queries_match_2d_texture_creation() {
    for profile in [Profile::ComputeOnly, Profile::Graphics] {
        let device = new_device(profile);
        let ops = textures(device.as_ref());
        for (format, key) in EIGHT_BIT {
            let q = device.query_ex(key);
            assert_ne!(
                q.level,
                CapabilityLevel::Unsupported,
                "{profile:?} {format:?} {q:?}"
            );
            let d = TextureDescriptor::new(
                TextureDimension::D2,
                TextureExtent {
                    width: 4,
                    height: 4,
                    depth_or_array_layers: 1,
                },
                format,
                TextureUsage::TEXTURE_BINDING | TextureUsage::COPY_DST,
            );
            let created = ops.create_texture(&d);
            let expected = !matches!(q.level, CapabilityLevel::S0 | CapabilityLevel::Unsupported);
            assert_eq!(
                created.is_ok(),
                expected,
                "{profile:?} {format:?} {q:?} {created:?}"
            );
            if let Ok(handle) = created {
                assert_eq!(handle.format(), format, "{profile:?}");
                assert_eq!(handle.dimension(), TextureDimension::D2, "{profile:?}");
                ops.destroy_texture(handle);
            }
        }
    }
}

// COVT-3
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn wide_and_packed_format_keys_pass_the_common_frame() {
    assert_pairs_match_rows(&WIDE_PACKED);
    let keys: Vec<FeatureId> = WIDE_PACKED.iter().map(|&(_, key)| key).collect();
    for profile in [Profile::ComputeOnly, Profile::Graphics] {
        let device = new_device(profile);
        assert_eq!(
            check_texture_format_queries(device.as_ref(), &keys),
            Ok(()),
            "{profile:?}"
        );
        assert_eq!(
            check_texture_format_features(device.as_ref(), TEXTURE_FORMAT_ROWS),
            Ok(()),
            "{profile:?}"
        );
        assert_eq!(
            check_rowless_texture_format_keys(device.as_ref()),
            Ok(()),
            "{profile:?}"
        );
        assert_eq!(
            texture_format_keys_without_rows(device.as_ref(), &keys),
            Vec::<FeatureId>::new(),
            "{profile:?}"
        );
        for (format, key) in WIDE_PACKED {
            let q = device.query_ex(key);
            println!(
                "{profile:?} {format:?}: level={:?} reason={:?} evidence={:?}",
                q.level, q.unsupported_reason, q.evidence
            );
            assert_ne!(
                q.level,
                CapabilityLevel::Unsupported,
                "{profile:?} {format:?}"
            );
            assert_eq!(q, WIDE_PACKED_EXPECTED, "{profile:?} {format:?}");
        }
    }
}

// COVT-3
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn wide_and_packed_queries_match_2d_texture_creation() {
    for profile in [Profile::ComputeOnly, Profile::Graphics] {
        let device = new_device(profile);
        let ops = textures(device.as_ref());
        for (format, key) in WIDE_PACKED {
            let q = device.query_ex(key);
            assert_ne!(
                q.level,
                CapabilityLevel::Unsupported,
                "{profile:?} {format:?} {q:?}"
            );
            let d = TextureDescriptor::new(
                TextureDimension::D2,
                TextureExtent {
                    width: 4,
                    height: 4,
                    depth_or_array_layers: 1,
                },
                format,
                TextureUsage::TEXTURE_BINDING | TextureUsage::COPY_DST,
            );
            let created = ops.create_texture(&d);
            let expected = !matches!(q.level, CapabilityLevel::S0 | CapabilityLevel::Unsupported);
            assert_eq!(
                created.is_ok(),
                expected,
                "{profile:?} {format:?} {q:?} {created:?}"
            );
            if let Ok(handle) = created {
                assert_eq!(handle.format(), format, "{profile:?}");
                assert_eq!(handle.dimension(), TextureDimension::D2, "{profile:?}");
                ops.destroy_texture(handle);
            }
        }
    }
}

// COVT-7
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn sixteen_bit_format_keys_pass_the_common_frame() {
    assert_pairs_match_rows(&SIXTEEN_BIT);
    let keys: Vec<FeatureId> = SIXTEEN_BIT.iter().map(|&(_, key)| key).collect();
    for profile in [Profile::ComputeOnly, Profile::Graphics] {
        let device = new_device(profile);
        assert_eq!(
            check_texture_format_queries(device.as_ref(), &keys),
            Ok(()),
            "{profile:?}"
        );
        assert_eq!(
            check_texture_format_features(device.as_ref(), TEXTURE_FORMAT_ROWS),
            Ok(()),
            "{profile:?}"
        );
        assert_eq!(
            check_rowless_texture_format_keys(device.as_ref()),
            Ok(()),
            "{profile:?}"
        );
        assert_eq!(
            texture_format_keys_without_rows(device.as_ref(), &keys),
            Vec::<FeatureId>::new(),
            "{profile:?}"
        );
        for (format, key) in SIXTEEN_BIT {
            let q = device.query_ex(key);
            println!(
                "{profile:?} {format:?}: level={:?} reason={:?} evidence={:?}",
                q.level, q.unsupported_reason, q.evidence
            );
            assert_ne!(
                q.level,
                CapabilityLevel::Unsupported,
                "{profile:?} {format:?}"
            );
            assert_eq!(q, SIXTEEN_BIT_EXPECTED, "{profile:?} {format:?}");
        }
    }
}

// COVT-7
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn sixteen_bit_queries_match_2d_texture_creation() {
    for profile in [Profile::ComputeOnly, Profile::Graphics] {
        let device = new_device(profile);
        let ops = textures(device.as_ref());
        for (format, key) in SIXTEEN_BIT {
            let q = device.query_ex(key);
            assert_ne!(
                q.level,
                CapabilityLevel::Unsupported,
                "{profile:?} {format:?} {q:?}"
            );
            let d = TextureDescriptor::new(
                TextureDimension::D2,
                TextureExtent {
                    width: 4,
                    height: 4,
                    depth_or_array_layers: 1,
                },
                format,
                TextureUsage::TEXTURE_BINDING | TextureUsage::COPY_DST,
            );
            let created = ops.create_texture(&d);
            let expected = !matches!(q.level, CapabilityLevel::S0 | CapabilityLevel::Unsupported);
            assert_eq!(
                created.is_ok(),
                expected,
                "{profile:?} {format:?} {q:?} {created:?}"
            );
            if let Ok(handle) = created {
                assert_queries(&handle, &d);
                ops.destroy_texture(handle);
            }
        }
    }
}

// COVT-57
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn bc_format_keys_pass_the_common_frame() {
    assert_pairs_match_rows(&BC_14);
    let keys: Vec<FeatureId> = BC_14.iter().map(|&(_, key)| key).collect();
    let bc = device_supports_bc();
    for profile in [Profile::ComputeOnly, Profile::Graphics] {
        let device = new_device(profile);
        assert_eq!(
            check_texture_format_queries(device.as_ref(), &keys),
            Ok(()),
            "{profile:?}"
        );
        assert_eq!(
            check_texture_format_features(device.as_ref(), TEXTURE_FORMAT_ROWS),
            Ok(()),
            "{profile:?}"
        );
        assert_eq!(
            check_rowless_texture_format_keys(device.as_ref()),
            Ok(()),
            "{profile:?}"
        );
        assert_eq!(
            texture_format_keys_without_rows(device.as_ref(), &keys),
            Vec::<FeatureId>::new(),
            "{profile:?}"
        );
        for (format, key) in BC_14 {
            let q = device.query_ex(key);
            println!(
                "{profile:?} {format:?}: level={:?} reason={:?} evidence={:?}",
                q.level, q.unsupported_reason, q.evidence
            );
            assert_eq!(q, bc_expected(bc), "{profile:?} {format:?}");
            if bc {
                assert_ne!(
                    q.level,
                    CapabilityLevel::Unsupported,
                    "{profile:?} {format:?}"
                );
            } else {
                assert_eq!(
                    q.unsupported_reason,
                    Some(UnsupportedReason::NotSupported),
                    "{profile:?} {format:?}"
                );
            }
        }
    }
}

// COVT-57
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn bc_queries_match_2d_texture_creation() {
    let bc = device_supports_bc();
    for profile in [Profile::ComputeOnly, Profile::Graphics] {
        let device = new_device(profile);
        let ops = textures(device.as_ref());
        for (format, key) in BC_14 {
            let q = device.query_ex(key);
            assert_eq!(q, bc_expected(bc), "{profile:?} {format:?}");
            let (block_w, block_h) = format.block_dimensions();
            let d = TextureDescriptor::new(
                TextureDimension::D2,
                TextureExtent {
                    width: block_w * 4,
                    height: block_h * 4,
                    depth_or_array_layers: 1,
                },
                format,
                TextureUsage::TEXTURE_BINDING | TextureUsage::COPY_DST,
            );
            let created = ops.create_texture(&d);
            let expected = !matches!(q.level, CapabilityLevel::S0 | CapabilityLevel::Unsupported);
            assert_eq!(
                created.is_ok(),
                expected,
                "{profile:?} {format:?} {q:?} {created:?}"
            );
            assert_eq!(
                created.is_ok(),
                bc,
                "{profile:?} {format:?} {q:?} {created:?}"
            );
            match created {
                Ok(handle) => {
                    assert_queries(&handle, &d);
                    ops.destroy_texture(handle);
                }
                Err(e) => assert_eq!(
                    e,
                    ContractError::Unsupported {
                        op: "create_texture",
                        backend: BackendKind::Metal,
                    },
                    "{profile:?} {format:?}"
                ),
            }
        }
    }
}

// COVT-71
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn etc2_eac_astc_format_keys_pass_the_common_frame() {
    assert_etc2_eac_astc_shape();
    assert_pairs_match_rows(&ETC2_EAC_ASTC);
    let keys: Vec<FeatureId> = ETC2_EAC_ASTC.iter().map(|&(_, key)| key).collect();
    for profile in [Profile::ComputeOnly, Profile::Graphics] {
        let device = new_device(profile);
        assert_eq!(
            check_texture_format_queries(device.as_ref(), &keys),
            Ok(()),
            "{profile:?}"
        );
        assert_eq!(
            check_texture_format_features(device.as_ref(), TEXTURE_FORMAT_ROWS),
            Ok(()),
            "{profile:?}"
        );
        assert_eq!(
            check_rowless_texture_format_keys(device.as_ref()),
            Ok(()),
            "{profile:?}"
        );
        assert_eq!(
            texture_format_keys_without_rows(device.as_ref(), &keys),
            Vec::<FeatureId>::new(),
            "{profile:?}"
        );
        for (format, key) in ETC2_EAC_ASTC {
            let q = device.query_ex(key);
            println!(
                "{profile:?} {format:?}: level={:?} reason={:?} evidence={:?}",
                q.level, q.unsupported_reason, q.evidence
            );
            assert_ne!(
                q.level,
                CapabilityLevel::Unsupported,
                "{profile:?} {format:?}"
            );
            assert_eq!(q, ETC2_EAC_ASTC_EXPECTED, "{profile:?} {format:?}");
        }
        let astc = FeatureId("texformat:Astc");
        assert_eq!(device.query_ex(astc), UNLISTED_FEATURE_QUERY, "{profile:?}");
        assert_eq!(
            device.query(astc),
            CapabilityLevel::Unsupported,
            "{profile:?}"
        );
    }
}

// COVT-71
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn etc2_eac_astc_queries_match_2d_texture_creation() {
    for profile in [Profile::ComputeOnly, Profile::Graphics] {
        let device = new_device(profile);
        let ops = textures(device.as_ref());
        for (format, key) in ETC2_EAC_ASTC {
            let q = device.query_ex(key);
            assert_eq!(q, ETC2_EAC_ASTC_EXPECTED, "{profile:?} {format:?}");
            assert_ne!(
                q.level,
                CapabilityLevel::Unsupported,
                "{profile:?} {format:?} {q:?}"
            );
            let (block_w, block_h) = format.block_dimensions();
            let d = TextureDescriptor::new(
                TextureDimension::D2,
                TextureExtent {
                    width: block_w * 4,
                    height: block_h * 4,
                    depth_or_array_layers: 1,
                },
                format,
                TextureUsage::TEXTURE_BINDING | TextureUsage::COPY_DST,
            );
            let created = ops.create_texture(&d);
            let expected = !matches!(q.level, CapabilityLevel::S0 | CapabilityLevel::Unsupported);
            assert_eq!(
                created.is_ok(),
                expected,
                "{profile:?} {format:?} {q:?} {created:?}"
            );
            match created {
                Ok(handle) => {
                    assert_queries(&handle, &d);
                    ops.destroy_texture(handle);
                }
                Err(e) => assert_eq!(
                    e,
                    ContractError::Unsupported {
                        op: "create_texture",
                        backend: BackendKind::Metal,
                    },
                    "{profile:?} {format:?}"
                ),
            }
        }
    }
}

// COVT-106
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn depth_stencil_format_keys_pass_the_common_frame() {
    assert_pairs_match_rows(&DEPTH_STENCIL);
    let keys: Vec<FeatureId> = DEPTH_STENCIL.iter().map(|&(_, key)| key).collect();
    for profile in [Profile::ComputeOnly, Profile::Graphics] {
        let device = new_device(profile);
        assert_eq!(
            check_texture_format_queries(device.as_ref(), &keys),
            Ok(()),
            "{profile:?}"
        );
        assert_eq!(
            check_texture_format_features(device.as_ref(), TEXTURE_FORMAT_ROWS),
            Ok(()),
            "{profile:?}"
        );
        assert_eq!(
            check_rowless_texture_format_keys(device.as_ref()),
            Ok(()),
            "{profile:?}"
        );
        assert_eq!(
            texture_format_keys_without_rows(device.as_ref(), &keys),
            Vec::<FeatureId>::new(),
            "{profile:?}"
        );
        for (format, key) in DEPTH_STENCIL {
            let q = device.query_ex(key);
            println!(
                "{profile:?} {format:?}: level={:?} reason={:?} evidence={:?}",
                q.level, q.unsupported_reason, q.evidence
            );
            assert_ne!(
                q.level,
                CapabilityLevel::Unsupported,
                "{profile:?} {format:?}"
            );
            assert_eq!(q, DEPTH_STENCIL_EXPECTED, "{profile:?} {format:?}");
        }
    }
}

// COVT-106
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn depth_stencil_queries_match_2d_texture_creation() {
    for profile in [Profile::ComputeOnly, Profile::Graphics] {
        let device = new_device(profile);
        let ops = textures(device.as_ref());
        for (format, key) in DEPTH_STENCIL {
            let q = device.query_ex(key);
            assert_eq!(q, DEPTH_STENCIL_EXPECTED, "{profile:?} {format:?}");
            assert_ne!(
                q.level,
                CapabilityLevel::Unsupported,
                "{profile:?} {format:?} {q:?}"
            );
            let (block_w, block_h) = format.block_dimensions();
            let d = TextureDescriptor::new(
                TextureDimension::D2,
                TextureExtent {
                    width: block_w * 4,
                    height: block_h * 4,
                    depth_or_array_layers: 1,
                },
                format,
                TextureUsage::TEXTURE_BINDING | TextureUsage::COPY_DST,
            );
            let created = ops.create_texture(&d);
            let expected = !matches!(q.level, CapabilityLevel::S0 | CapabilityLevel::Unsupported);
            assert_eq!(
                created.is_ok(),
                expected,
                "{profile:?} {format:?} {q:?} {created:?}"
            );
            match created {
                Ok(handle) => {
                    assert_queries(&handle, &d);
                    ops.destroy_texture(handle);
                }
                Err(e) => assert_eq!(
                    e,
                    ContractError::Unsupported {
                        op: "create_texture",
                        backend: BackendKind::Metal,
                    },
                    "{profile:?} {format:?}"
                ),
            }
        }
    }
}

// COVT-106
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn depth_stencil_formats_create_render_attachment_textures() {
    for profile in [Profile::ComputeOnly, Profile::Graphics] {
        let device = new_device(profile);
        let ops = textures(device.as_ref());
        for (format, key) in DEPTH_STENCIL {
            let q = device.query_ex(key);
            assert_eq!(q, DEPTH_STENCIL_EXPECTED, "{profile:?} {format:?}");
            let d = TextureDescriptor::new(
                TextureDimension::D2,
                TextureExtent {
                    width: 4,
                    height: 4,
                    depth_or_array_layers: 1,
                },
                format,
                TextureUsage::RENDER_ATTACHMENT | TextureUsage::TEXTURE_BINDING,
            );
            match ops.create_texture(&d) {
                Ok(handle) => {
                    assert_queries(&handle, &d);
                    ops.destroy_texture(handle);
                }
                Err(e) => panic!("{profile:?} {format:?} must create: {e:?}"),
            }
        }
    }
}
