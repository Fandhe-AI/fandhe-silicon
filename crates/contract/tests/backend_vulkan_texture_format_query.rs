//! Vulkan の背後実装の 8 ビット系 15 形式（TASK-1322 のポインタ）の鍵の問合せと、2D テクスチャの作成の突き合わせ。
//!
//! 各鍵で `query_ex` が共通の枠を通ること、問合せの値が `S0`・`S2`・`Unsupported` のどれかで理由と根拠が
//! 値ごとに決まっていること、`S2` なら 2D テクスチャが作れて `Unsupported` なら作れないことを公開の口だけで確かめる。
//! どの試験も device に触るので `#[ignore]` を付け、`--ignored` のときだけ走る。
//! 2 本目は実効の版が 1.3 未満の device では `textures()` が `None` になり落ちる。
//! 16 ビット系 15 形式（TASK-1323 のポインタ）も同じ枠で照らす。作成と突き合わせるのは作成の表に行のある 9 形式で、
//! 正規化の 6 形式は値の形だけを照らして各値を出す。作成の試験は実効の版が 1.3 未満の device では落ちる。
//! 32 ビット系・詰め形式 13 形式（TASK-1324 のポインタ）も同じ枠で照らし、13 形式とも 2D テクスチャの作成と突き合わせる。
//! BC 系 14 形式（TASK-1326 のポインタ）も同じ枠で照らし、14 鍵が 1 つの値を返すことを確かめる。作成とは突き合わせない。
//! ETC2・EAC 10 形式と ASTC 42 鍵（TASK-1327 のポインタ）も同じ枠で照らし、同じ機能に結んだ鍵が 1 つの値を返すことを確かめる。作成とは突き合わせない。
//! `R64Uint`・`NV12`・`P010` の 3 鍵（TASK-1325 のポインタ）も同じ枠で照らし、値を出す。作成とは突き合わせない。
//! 深度・ステンシル 5 鍵（TASK-1328 のポインタ）も同じ枠で照らし、`Depth32FloatStencil8` を除く 4 形式を用途 `RENDER_ATTACHMENT` の 2D テクスチャの作成と突き合わせる。
//! `Profile::Graphics` は feature `graphics` を足したときだけ流す。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::{
    BackendKind, CapabilityEvidence, CapabilityLevel, FeatureId,
};
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::texture::{
    TextureDescriptor, TextureDimension, TextureExtent, TextureOps, TextureUsage,
};
use fandhe_silicon_core::texture_format::{AstcBlock, AstcChannel, TextureFormat};
use fandhe_silicon_core::texture_format_key::{self as keys, TEXTURE_FORMAT_ROWS};
use fandhe_silicon_core::texture_format_query_check::{
    check_rowless_texture_format_keys, check_texture_format_features, check_texture_format_queries,
    texture_format_keys_without_rows,
};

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

/// 16 ビット系のうち 2D テクスチャの作成の表に行のある 9 形式と形式の鍵の組。
const SIXTEEN_BIT_CREATED: [(TextureFormat, FeatureId); 9] = [
    (TextureFormat::R16Uint, keys::TEXFORMAT_R16_UINT),
    (TextureFormat::R16Sint, keys::TEXFORMAT_R16_SINT),
    (TextureFormat::R16Float, keys::TEXFORMAT_R16_FLOAT),
    (TextureFormat::Rg16Uint, keys::TEXFORMAT_RG16_UINT),
    (TextureFormat::Rg16Sint, keys::TEXFORMAT_RG16_SINT),
    (TextureFormat::Rg16Float, keys::TEXFORMAT_RG16_FLOAT),
    (TextureFormat::Rgba16Uint, keys::TEXFORMAT_RGBA16_UINT),
    (TextureFormat::Rgba16Sint, keys::TEXFORMAT_RGBA16_SINT),
    (TextureFormat::Rgba16Float, keys::TEXFORMAT_RGBA16_FLOAT),
];

/// 16 ビット系のうち作成の表に行の無い正規化の 6 形式と形式の鍵の組。
const SIXTEEN_BIT_NORMALIZED: [(TextureFormat, FeatureId); 6] = [
    (TextureFormat::R16Unorm, keys::TEXFORMAT_R16_UNORM),
    (TextureFormat::R16Snorm, keys::TEXFORMAT_R16_SNORM),
    (TextureFormat::Rg16Unorm, keys::TEXFORMAT_RG16_UNORM),
    (TextureFormat::Rg16Snorm, keys::TEXFORMAT_RG16_SNORM),
    (TextureFormat::Rgba16Unorm, keys::TEXFORMAT_RGBA16_UNORM),
    (TextureFormat::Rgba16Snorm, keys::TEXFORMAT_RGBA16_SNORM),
];

/// 16 ビット系 15 形式。
fn sixteen_bit() -> Vec<(TextureFormat, FeatureId)> {
    let mut all = SIXTEEN_BIT_CREATED.to_vec();
    all.extend(SIXTEEN_BIT_NORMALIZED);
    all
}

/// 32 ビット系 9 形式と詰め形式 4 形式、計 13 形式と形式の鍵の組。
const THIRTY_TWO_BIT_AND_PACKED: [(TextureFormat, FeatureId); 13] = [
    (TextureFormat::R32Uint, keys::TEXFORMAT_R32_UINT),
    (TextureFormat::R32Sint, keys::TEXFORMAT_R32_SINT),
    (TextureFormat::R32Float, keys::TEXFORMAT_R32_FLOAT),
    (TextureFormat::Rg32Uint, keys::TEXFORMAT_RG32_UINT),
    (TextureFormat::Rg32Sint, keys::TEXFORMAT_RG32_SINT),
    (TextureFormat::Rg32Float, keys::TEXFORMAT_RG32_FLOAT),
    (TextureFormat::Rgba32Uint, keys::TEXFORMAT_RGBA32_UINT),
    (TextureFormat::Rgba32Sint, keys::TEXFORMAT_RGBA32_SINT),
    (TextureFormat::Rgba32Float, keys::TEXFORMAT_RGBA32_FLOAT),
    (TextureFormat::Rgb9e5Ufloat, keys::TEXFORMAT_RGB9E5_UFLOAT),
    (TextureFormat::Rgb10a2Uint, keys::TEXFORMAT_RGB10A2_UINT),
    (TextureFormat::Rgb10a2Unorm, keys::TEXFORMAT_RGB10A2_UNORM),
    (TextureFormat::Rg11b10Ufloat, keys::TEXFORMAT_RG11B10_UFLOAT),
];

/// BC 系 14 形式と形式の鍵の組。
const BC: [(TextureFormat, FeatureId); 14] = [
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

/// 流すプロファイル。`Graphics` は feature `graphics` があるときだけ。
fn profiles() -> Vec<Profile> {
    let mut profiles = vec![Profile::ComputeOnly];
    if cfg!(feature = "graphics") {
        profiles.push(Profile::Graphics);
    }
    profiles
}

/// 指定のプロファイルで device を作る。`Box<dyn Device>` は `Debug` を持たないので `match` で取り出す。
fn new_device(profile: Profile) -> Box<dyn Device> {
    match VulkanDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Vulkan,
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

/// `create_texture` が返す `Unsupported`。
fn unsupported() -> Option<ContractError> {
    Some(ContractError::Unsupported {
        op: "create_texture",
        backend: BackendKind::Vulkan,
    })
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

#[test]
#[ignore = "requires a Vulkan device"]
fn eight_bit_format_keys_pass_the_common_frame() {
    assert_pairs_match_rows(&EIGHT_BIT);
    let keys: Vec<FeatureId> = EIGHT_BIT.iter().map(|&(_, key)| key).collect();
    for profile in profiles() {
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
            let shape = (q.level, q.unsupported_reason, q.evidence);
            match shape {
                (CapabilityLevel::S0, None, None) => {}
                (CapabilityLevel::S2, None, Some(CapabilityEvidence::RuntimeApi)) => {}
                (
                    CapabilityLevel::Unsupported,
                    Some(UnsupportedReason::NotSupported),
                    Some(CapabilityEvidence::RuntimeApi),
                ) => {}
                _ => panic!("{profile:?} {format:?} {q:?}"),
            }
            assert_eq!(device.query(key), q.level, "{profile:?} {format:?}");
        }
    }
}

#[test]
#[ignore = "requires a Vulkan device"]
fn eight_bit_queries_match_2d_texture_creation() {
    for profile in profiles() {
        let device = new_device(profile);
        let ops = textures(device.as_ref());
        for (format, key) in EIGHT_BIT {
            let q = device.query_ex(key);
            println!(
                "{profile:?} {format:?}: level={:?} reason={:?} evidence={:?}",
                q.level, q.unsupported_reason, q.evidence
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
            match q.level {
                CapabilityLevel::S2 => match created {
                    Ok(handle) => {
                        assert_eq!(handle.format(), format, "{profile:?}");
                        assert_eq!(handle.dimension(), TextureDimension::D2, "{profile:?}");
                        ops.destroy_texture(handle);
                    }
                    Err(e) => panic!("{profile:?} {format:?} {q:?} {e:?}"),
                },
                CapabilityLevel::Unsupported => {
                    assert_eq!(created.err(), unsupported(), "{profile:?} {format:?} {q:?}");
                }
                _ => panic!(
                    "{profile:?} {format:?} {q:?} created_ok={}",
                    created.is_ok()
                ),
            }
            assert_ne!(
                q.level,
                CapabilityLevel::Unsupported,
                "{profile:?} {format:?} {q:?}"
            );
        }
    }
}

/// 値を 1 行で出し、理由と根拠が値ごとに決まった形であることを照らす。
fn print_and_check_shape(
    profile: Profile,
    format: TextureFormat,
    q: fandhe_silicon_core::capability::CapabilityQuery,
) {
    println!(
        "{profile:?} {format:?}: level={:?} reason={:?} evidence={:?}",
        q.level, q.unsupported_reason, q.evidence
    );
    match (q.level, q.unsupported_reason, q.evidence) {
        (CapabilityLevel::S0, None, None) => {}
        (CapabilityLevel::S2, None, Some(CapabilityEvidence::RuntimeApi)) => {}
        (
            CapabilityLevel::Unsupported,
            Some(UnsupportedReason::NotSupported),
            Some(CapabilityEvidence::RuntimeApi),
        ) => {}
        _ => panic!("{profile:?} {format:?} {q:?}"),
    }
}

#[test]
#[ignore = "requires a Vulkan device"]
fn sixteen_bit_format_keys_pass_the_common_frame() {
    let pairs = sixteen_bit();
    assert_pairs_match_rows(&pairs);
    let keys: Vec<FeatureId> = pairs.iter().map(|&(_, key)| key).collect();
    for profile in profiles() {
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
        for &(format, key) in &pairs {
            let q = device.query_ex(key);
            print_and_check_shape(profile, format, q);
            assert_eq!(device.query(key), q.level, "{profile:?} {format:?}");
        }
    }
}

#[test]
#[ignore = "requires a Vulkan device"]
fn sixteen_bit_created_formats_match_2d_texture_creation() {
    for profile in profiles() {
        let device = new_device(profile);
        let ops = textures(device.as_ref());
        for (format, key) in SIXTEEN_BIT_CREATED {
            let q = device.query_ex(key);
            print_and_check_shape(profile, format, q);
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
            match q.level {
                CapabilityLevel::S2 => match created {
                    Ok(handle) => {
                        assert_eq!(handle.format(), format, "{profile:?}");
                        assert_eq!(handle.dimension(), TextureDimension::D2, "{profile:?}");
                        ops.destroy_texture(handle);
                    }
                    Err(e) => panic!("{profile:?} {format:?} {q:?} {e:?}"),
                },
                CapabilityLevel::Unsupported => {
                    assert_eq!(created.err(), unsupported(), "{profile:?} {format:?} {q:?}");
                }
                _ => panic!(
                    "{profile:?} {format:?} {q:?} created_ok={}",
                    created.is_ok()
                ),
            }
            assert_ne!(
                q.level,
                CapabilityLevel::Unsupported,
                "{profile:?} {format:?} {q:?}"
            );
        }
    }
}

#[test]
#[ignore = "requires a Vulkan device"]
fn sixteen_bit_normalized_values_follow_the_rule() {
    for profile in profiles() {
        let device = new_device(profile);
        for (format, key) in SIXTEEN_BIT_NORMALIZED {
            let q = device.query_ex(key);
            print_and_check_shape(profile, format, q);
            assert_eq!(device.query(key), q.level, "{profile:?} {format:?}");
        }
    }
}

#[test]
#[ignore = "requires a Vulkan device"]
fn thirty_two_bit_and_packed_format_keys_pass_the_common_frame() {
    assert_pairs_match_rows(&THIRTY_TWO_BIT_AND_PACKED);
    let keys: Vec<FeatureId> = THIRTY_TWO_BIT_AND_PACKED
        .iter()
        .map(|&(_, key)| key)
        .collect();
    for profile in profiles() {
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
        for (format, key) in THIRTY_TWO_BIT_AND_PACKED {
            let q = device.query_ex(key);
            print_and_check_shape(profile, format, q);
            assert_eq!(device.query(key), q.level, "{profile:?} {format:?}");
        }
    }
}

#[test]
#[ignore = "requires a Vulkan device"]
fn thirty_two_bit_and_packed_queries_match_2d_texture_creation() {
    for profile in profiles() {
        let device = new_device(profile);
        let ops = textures(device.as_ref());
        for (format, key) in THIRTY_TWO_BIT_AND_PACKED {
            let q = device.query_ex(key);
            print_and_check_shape(profile, format, q);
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
            match q.level {
                CapabilityLevel::S2 => match created {
                    Ok(handle) => {
                        assert_eq!(handle.format(), format, "{profile:?}");
                        assert_eq!(handle.dimension(), TextureDimension::D2, "{profile:?}");
                        ops.destroy_texture(handle);
                    }
                    Err(e) => panic!("{profile:?} {format:?} {q:?} {e:?}"),
                },
                CapabilityLevel::Unsupported => {
                    assert_eq!(created.err(), unsupported(), "{profile:?} {format:?} {q:?}");
                }
                _ => panic!(
                    "{profile:?} {format:?} {q:?} created_ok={}",
                    created.is_ok()
                ),
            }
            assert_ne!(
                q.level,
                CapabilityLevel::Unsupported,
                "{profile:?} {format:?} {q:?}"
            );
        }
    }
}

#[test]
#[ignore = "requires a Vulkan device"]
fn bc_format_keys_answer_one_runtime_value() {
    assert_pairs_match_rows(&BC);
    let keys: Vec<FeatureId> = BC.iter().map(|&(_, key)| key).collect();
    for profile in profiles() {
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
        let mut values = Vec::new();
        for &(format, key) in &BC {
            let q = device.query_ex(key);
            assert_eq!(device.query(key), q.level, "{profile:?} {format:?}");
            values.push((format, q));
        }
        let first = values[0].1;
        for &(format, q) in &values {
            assert_eq!(q, first, "{profile:?} {format:?}");
        }
        println!(
            "{profile:?} bc: level={:?} reason={:?} evidence={:?}",
            first.level, first.unsupported_reason, first.evidence
        );
        match (first.level, first.unsupported_reason, first.evidence) {
            (CapabilityLevel::S2, None, Some(CapabilityEvidence::RuntimeApi)) => {}
            (
                CapabilityLevel::Unsupported,
                Some(UnsupportedReason::NotSupported),
                Some(CapabilityEvidence::RuntimeApi),
            ) => {}
            _ => panic!("{profile:?} {first:?}"),
        }
    }
}

/// ETC2・EAC 10 形式と形式の鍵の組。
const ETC2_EAC: [(TextureFormat, FeatureId); 10] = [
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
];

/// ASTC のブロックと指定の channel の組の形式と鍵。鍵は機能一覧の行から引く。
fn astc_pairs(channels: &[AstcChannel]) -> Vec<(TextureFormat, FeatureId)> {
    let mut pairs = Vec::new();
    for &block in AstcBlock::all() {
        for &channel in channels {
            let format = TextureFormat::Astc { block, channel };
            let key = TEXTURE_FORMAT_ROWS
                .iter()
                .flat_map(|row| row.keys.iter())
                .find(|k| k.format == format)
                .unwrap_or_else(|| panic!("no key for {format:?}"))
                .key;
            pairs.push((format, key));
        }
    }
    pairs
}

#[test]
#[ignore = "requires a Vulkan device"]
fn etc2_eac_astc_format_keys_answer_one_value_per_feature() {
    let ldr = astc_pairs(&[AstcChannel::Unorm, AstcChannel::UnormSrgb]);
    let hdr = astc_pairs(&[AstcChannel::Hdr]);
    assert_eq!((ETC2_EAC.len(), ldr.len(), hdr.len()), (10, 28, 14));
    for pairs in [&ETC2_EAC[..], &ldr[..], &hdr[..]] {
        assert_pairs_match_rows(pairs);
    }
    let groups = [
        ("etc2", &ETC2_EAC[..]),
        ("astc-ldr", &ldr[..]),
        ("astc-hdr", &hdr[..]),
    ];
    let all: Vec<FeatureId> = groups
        .iter()
        .flat_map(|(_, pairs)| pairs.iter().map(|&(_, key)| key))
        .collect();
    for profile in profiles() {
        let device = new_device(profile);
        assert_eq!(
            check_texture_format_queries(device.as_ref(), &all),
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
            texture_format_keys_without_rows(device.as_ref(), &all),
            Vec::<FeatureId>::new(),
            "{profile:?}"
        );
        for (name, pairs) in groups {
            let mut values = Vec::new();
            for &(format, key) in pairs {
                let q = device.query_ex(key);
                assert_eq!(device.query(key), q.level, "{profile:?} {format:?}");
                values.push((format, q));
            }
            let first = values[0].1;
            for &(format, q) in &values {
                assert_eq!(q, first, "{profile:?} {format:?}");
            }
            println!(
                "{profile:?} {name}: level={:?} reason={:?} evidence={:?}",
                first.level, first.unsupported_reason, first.evidence
            );
            match (first.level, first.unsupported_reason, first.evidence) {
                (CapabilityLevel::S2, None, Some(CapabilityEvidence::RuntimeApi)) => {}
                (
                    CapabilityLevel::Unsupported,
                    Some(UnsupportedReason::NotSupported),
                    Some(CapabilityEvidence::RuntimeApi),
                ) => {}
                (CapabilityLevel::S0, None, None) if name == "astc-hdr" => {}
                _ => panic!("{profile:?} {name} {first:?}"),
            }
        }
    }
}

/// `R64Uint`・`NV12`・`P010` と形式の鍵の組。
const R64_NV12_P010: [(TextureFormat, FeatureId); 3] = [
    (TextureFormat::R64Uint, keys::TEXFORMAT_R64_UINT),
    (TextureFormat::NV12, keys::TEXFORMAT_NV12),
    (TextureFormat::P010, keys::TEXFORMAT_P010),
];

#[test]
#[ignore = "requires a Vulkan device"]
fn r64_uint_nv12_p010_format_keys_pass_the_common_frame() {
    assert_pairs_match_rows(&R64_NV12_P010);
    let keys: Vec<FeatureId> = R64_NV12_P010.iter().map(|&(_, key)| key).collect();
    for profile in profiles() {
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
        for &(format, key) in &R64_NV12_P010 {
            let q = device.query_ex(key);
            assert_eq!(device.query(key), q.level, "{profile:?} {format:?}");
            print_and_check_shape(profile, format, q);
        }
    }
}

/// 深度・ステンシル 5 形式と形式の鍵の組。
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

/// 深度・ステンシルのうち作成と突き合わせる 4 形式（`Depth32FloatStencil8` を除く）。
fn depth_stencil_created() -> Vec<(TextureFormat, FeatureId)> {
    DEPTH_STENCIL
        .iter()
        .copied()
        .filter(|&(format, _)| format != TextureFormat::Depth32FloatStencil8)
        .collect()
}

/// 用途 `RENDER_ATTACHMENT` の 4x4・1 mip・1 層・1 サンプルの 2D 記述子。
fn depth_stencil_descriptor(format: TextureFormat) -> TextureDescriptor<'static> {
    TextureDescriptor::new(
        TextureDimension::D2,
        TextureExtent {
            width: 4,
            height: 4,
            depth_or_array_layers: 1,
        },
        format,
        TextureUsage::RENDER_ATTACHMENT,
    )
}

#[test]
#[ignore = "requires a Vulkan device"]
fn depth_stencil_format_keys_pass_the_common_frame() {
    assert_pairs_match_rows(&DEPTH_STENCIL);
    let keys: Vec<FeatureId> = DEPTH_STENCIL.iter().map(|&(_, key)| key).collect();
    for profile in profiles() {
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
        for &(format, key) in &DEPTH_STENCIL {
            let q = device.query_ex(key);
            assert_eq!(device.query(key), q.level, "{profile:?} {format:?}");
            print_and_check_shape(profile, format, q);
        }
    }
}

#[test]
#[ignore = "requires a Vulkan device"]
fn depth_stencil_queries_match_2d_texture_creation() {
    for profile in profiles() {
        let device = new_device(profile);
        let ops = textures(device.as_ref());
        for (format, key) in depth_stencil_created() {
            let q = device.query_ex(key);
            print_and_check_shape(profile, format, q);
            let created = ops.create_texture(&depth_stencil_descriptor(format));
            match q.level {
                CapabilityLevel::S2 => match created {
                    Ok(handle) => {
                        assert_eq!(handle.format(), format, "{profile:?}");
                        assert_eq!(handle.dimension(), TextureDimension::D2, "{profile:?}");
                        ops.destroy_texture(handle);
                    }
                    Err(e) => panic!("{profile:?} {format:?} {q:?} {e:?}"),
                },
                CapabilityLevel::Unsupported => {
                    assert_eq!(created.err(), unsupported(), "{profile:?} {format:?} {q:?}");
                }
                _ => panic!(
                    "{profile:?} {format:?} {q:?} created_ok={}",
                    created.is_ok()
                ),
            }
        }
    }
}

#[test]
#[ignore = "requires a Vulkan device"]
fn depth_stencil_values_do_not_change_across_queries_and_creation() {
    for profile in profiles() {
        let device = new_device(profile);
        let ops = textures(device.as_ref());
        let first: Vec<_> = DEPTH_STENCIL
            .iter()
            .map(|&(_, key)| device.query_ex(key))
            .collect();
        for (&(format, key), before) in DEPTH_STENCIL.iter().zip(&first) {
            assert_eq!(device.query_ex(key), *before, "{profile:?} {format:?}");
        }
        for (format, _) in depth_stencil_created() {
            let d = depth_stencil_descriptor(format);
            let mut outcomes = Vec::new();
            for _ in 0..2 {
                let created = ops.create_texture(&d);
                outcomes.push(created.is_ok());
                if let Ok(handle) = created {
                    ops.destroy_texture(handle);
                }
            }
            assert_eq!(outcomes[0], outcomes[1], "{profile:?} {format:?}");
        }
        for (&(format, key), before) in DEPTH_STENCIL.iter().zip(&first) {
            let q = device.query_ex(key);
            assert_eq!(q, *before, "{profile:?} {format:?}");
            assert_eq!(device.query(key), before.level, "{profile:?} {format:?}");
        }
    }
}
