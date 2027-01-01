//! Vulkan の背後実装の能力の一覧・形式単位・表示先の鍵を、`request` で得た device で確かめる試験（TASK-180 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付け、`--ignored` を付けたときだけ走る。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, CapabilityQuery, KeyList};
use fandhe_silicon_core::capability_rule::check_query_ex;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::feature_key::FEATURE_SURFACE;
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;

/// 指定のプロファイルで Vulkan の device を `request` から得る。
fn new_device(profile: Profile) -> Box<dyn Device> {
    VulkanDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("request")
}

const LISTS: [KeyList; 4] = [
    KeyList::Features,
    KeyList::Downlevel,
    KeyList::Limits,
    KeyList::TextureFormats,
];

const SURFACE_NOT_SUPPORTED: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::NotSupported),
    evidence: None,
};

// DEV-101
// DEV-103
#[test]
#[ignore = "requires a Vulkan device"]
fn query_list_matches_query_ex_for_every_list() {
    let device = new_device(Profile::ComputeOnly);
    for list in LISTS {
        let keys = list.keys();
        let rows = device.query_list(list);
        assert_eq!(rows.len(), keys.len(), "{list:?}");
        let mut s0 = 0usize;
        let mut unsupported = 0usize;
        for (&key, (row_key, row)) in keys.iter().zip(rows.iter()) {
            assert_eq!(*row_key, key, "{list:?}");
            assert_eq!(*row, device.query_ex(key), "{list:?} {key:?}");
            check_query_ex(device.as_ref(), key).expect("common rules");
            match row.level {
                CapabilityLevel::S0 => s0 += 1,
                CapabilityLevel::Unsupported => unsupported += 1,
                _ => {}
            }
        }
        println!(
            "list: {list:?} keys={} s0={s0} unsupported={unsupported}",
            keys.len()
        );
        assert_eq!(s0, 0, "{list:?}");
    }
}

// DEV-104
#[test]
#[ignore = "requires a Vulkan device"]
fn texture_format_unit_matches_the_format_key() {
    let device = new_device(Profile::ComputeOnly);
    let formats = TextureFormat::all();
    assert_eq!(formats.len(), TEXTURE_FORMAT_QUERY_KEYS.len());
    for (&format, &key) in formats.iter().zip(TEXTURE_FORMAT_QUERY_KEYS.iter()) {
        assert_eq!(
            device.texture_format_features(format).format_query(),
            device.query_ex(key),
            "{format:?}"
        );
    }
}

#[test]
#[ignore = "requires a Vulkan device"]
fn surface_key_is_not_supported_on_a_requested_device() {
    let mut profiles = vec![Profile::ComputeOnly];
    if cfg!(feature = "graphics") {
        profiles.push(Profile::Graphics);
    }
    for profile in profiles {
        let device = new_device(profile);
        let q = device.query_ex(FEATURE_SURFACE);
        println!(
            "surface: {profile:?} level={:?} reason={:?} evidence={:?}",
            q.level, q.unsupported_reason, q.evidence
        );
        assert_eq!(q, SURFACE_NOT_SUPPORTED, "{profile:?}");
        assert_eq!(
            device.query(FEATURE_SURFACE),
            CapabilityLevel::Unsupported,
            "{profile:?}"
        );
    }
}
