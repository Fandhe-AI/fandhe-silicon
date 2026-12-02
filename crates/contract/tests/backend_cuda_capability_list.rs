//! CUDA の背後実装の能力の一覧・形式単位・表示先の鍵を、`request` で得た device で確かめる試験（TASK-181 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付ける。
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_cuda::CudaDeviceProvider;
use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, KeyList};
use fandhe_silicon_core::capability_rule::check_query_ex;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::feature_key::{FEATURE_MAPPABLE_PRIMARY_BUFFERS, FEATURE_SURFACE};
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;

fn new_device() -> Box<dyn Device> {
    CudaDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Cuda,
        profile: Profile::ComputeOnly,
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

// DEV-101
// DEV-103
#[test]
#[ignore = "requires a CUDA device"]
fn query_list_matches_query_ex_for_every_list() {
    let device = new_device();
    for list in LISTS {
        let keys = list.keys();
        let rows = device.query_list(list);
        assert_eq!(rows.len(), keys.len(), "{list:?}");
        let mut s0 = 0usize;
        let mut unsupported = 0usize;
        for (&key, (row_key, row)) in keys.iter().zip(rows.iter()) {
            assert_eq!(*row_key, key, "{list:?}");
            assert_eq!(*row, device.query_ex(key), "{list:?} {key:?}");
            assert_eq!(device.query(key), row.level, "{list:?} {key:?}");
            check_query_ex(device.as_ref(), key).expect("common rules");
            match row.level {
                // ホストメモリのマップの属性の読み取りに失敗した device では、その機能だけ `S0` が正規の値。
                CapabilityLevel::S0 if key != FEATURE_MAPPABLE_PRIMARY_BUFFERS => s0 += 1,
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
#[ignore = "requires a CUDA device"]
fn texture_format_unit_matches_the_format_key() {
    let device = new_device();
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
#[ignore = "requires a CUDA device"]
fn surface_key_is_unsupported_on_a_requested_device() {
    let device = new_device();
    let q = device.query_ex(FEATURE_SURFACE);
    println!(
        "surface: ComputeOnly level={:?} reason={:?} evidence={:?}",
        q.level, q.unsupported_reason, q.evidence
    );
    assert_eq!(q.level, CapabilityLevel::Unsupported);
    assert_eq!(device.query(FEATURE_SURFACE), CapabilityLevel::Unsupported);
}
