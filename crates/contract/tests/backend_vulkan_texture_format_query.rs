//! Vulkan の背後実装の 8 ビット系 15 形式（TASK-1322 のポインタ）の鍵の問合せと、2D テクスチャの作成の突き合わせ。
//!
//! 各鍵で `query_ex` が共通の枠を通ること、問合せの値が `S0`・`S2`・`Unsupported` のどれかで理由と根拠が
//! 値ごとに決まっていること、`S2` なら 2D テクスチャが作れて `Unsupported` なら作れないことを公開の口だけで確かめる。
//! どの試験も device に触るので `#[ignore]` を付け、`--ignored` のときだけ走る。
//! 2 本目は実効の版が 1.3 未満の device では `textures()` が `None` になり落ちる。
//! `Profile::Graphics` は feature `graphics` を足したときだけ流す。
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
use fandhe_silicon_core::texture_format::TextureFormat;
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
