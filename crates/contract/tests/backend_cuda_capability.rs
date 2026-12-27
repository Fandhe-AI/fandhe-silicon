//! CUDA の背後実装の能力の問合せを、実の device で確かめる試験（TASK-175 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付け、`--ignored` を付けたときだけ走る。
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_cuda::CudaDeviceProvider;
use fandhe_silicon_core::capability::{
    BackendKind, CapabilityEvidence, CapabilityLevel, CapabilityQuery, KeyList, WEBGPU_DEVICE_PORT,
    WEBGPU_HANDLE_PORT,
};
use fandhe_silicon_core::capability_rule::{
    check_binding_custom_ports, check_query_ex, check_webgpu_ports,
};
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::feature_key::{
    FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX, FEATURE_MAPPABLE_PRIMARY_BUFFERS,
    FEATURE_PIPELINE_CACHE, FEATURE_QUERY_KEYS, FEATURE_SHADER_F16, FEATURE_SHADER_FLOAT32_ATOMIC,
    FEATURE_SUBGROUP, FEATURE_SUBGROUP_BARRIER,
};

fn new_device() -> Box<dyn Device> {
    CudaDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Cuda,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("request")
}

/// request の中で probe が通った機能の問合せの結果。
const S3_PROBED: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S3,
    unsupported_reason: None,
    evidence: Some(CapabilityEvidence::ProbeCompile),
};

/// `adapter_name` の末尾の ` (cuda compute_capability=<major>.<minor>)` から値を読む。
fn compute_capability(device: &dyn Device) -> (i32, i32) {
    let name = device.diagnostics().adapter_name;
    let tail = name
        .rsplit_once("compute_capability=")
        .map(|(_, t)| t.trim_end_matches(')'))
        .expect("compute capability in adapter_name");
    let (major, minor) = tail.split_once('.').expect("major.minor");
    (major.parse().expect("major"), minor.parse().expect("minor"))
}

// DEV-97
#[test]
#[ignore = "requires a CUDA device"]
fn rows_follow_the_compute_capability_and_the_attribute() {
    let device = new_device();
    let cc = compute_capability(device.as_ref());
    let supported = cc >= (7, 5);
    let expected_level = if supported {
        CapabilityLevel::S2
    } else {
        CapabilityLevel::Unsupported
    };
    for key in [FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX, FEATURE_SHADER_F16] {
        let q = device.query_ex(key);
        assert_eq!(q.level, expected_level, "{key:?}");
        assert_eq!(q.evidence, Some(CapabilityEvidence::RuntimeApi), "{key:?}");
    }
    for key in [
        FEATURE_SUBGROUP,
        FEATURE_SUBGROUP_BARRIER,
        FEATURE_SHADER_FLOAT32_ATOMIC,
    ] {
        let q = device.query_ex(key);
        if supported {
            // NVRTC が無い・版の照らしやコンパイルが通らない環境では probe を試せず、表の値のまま。
            let base = (q.level, q.evidence)
                == (CapabilityLevel::S2, Some(CapabilityEvidence::RuntimeApi));
            assert!(q == S3_PROBED || base, "{key:?}: {q:?}");
        } else {
            assert_eq!(q.level, CapabilityLevel::Unsupported, "{key:?}");
            assert_eq!(q.evidence, Some(CapabilityEvidence::RuntimeApi), "{key:?}");
        }
    }
    let m = device.query_ex(FEATURE_MAPPABLE_PRIMARY_BUFFERS);
    assert!(
        m == CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: Some(CapabilityEvidence::RuntimeApi),
        } || m
            == CapabilityQuery {
                level: CapabilityLevel::Unsupported,
                unsupported_reason: Some(UnsupportedReason::NotSupported),
                evidence: Some(CapabilityEvidence::RuntimeApi),
            }
            // 属性の読み取りに失敗した device では、この機能だけ `S0`（理由・根拠なし）になる。
            || m
                == CapabilityQuery {
                    level: CapabilityLevel::S0,
                    unsupported_reason: None,
                    evidence: None,
                },
        "{m:?}"
    );
}

/// probe が通る環境（NVRTC が使える device）だけの試験。通らない環境では `S2` のままなのでこの試験は失敗する。
#[test]
#[ignore = "requires a CUDA device with NVRTC and compute capability 7.5 or later"]
fn probe_rows_return_s3_when_the_probe_passes() {
    let device = new_device();
    assert!(compute_capability(device.as_ref()) >= (7, 5));
    for key in [
        FEATURE_SUBGROUP,
        FEATURE_SUBGROUP_BARRIER,
        FEATURE_SHADER_FLOAT32_ATOMIC,
    ] {
        assert_eq!(device.query_ex(key), S3_PROBED, "{key:?}");
        assert_eq!(device.query(key), CapabilityLevel::S3, "{key:?}");
        // 共通の規則（check_query_ex）を device に当てても同じ値になる。
        let q = check_query_ex(device.as_ref(), key).expect("common rules");
        assert_eq!(q, S3_PROBED, "{key:?}");
    }
}

// DEV-91
#[test]
#[ignore = "requires a CUDA device"]
fn unregistered_keys_do_not_return_s3_over_the_device() {
    let device = new_device();
    let probed = [
        FEATURE_SUBGROUP,
        FEATURE_SUBGROUP_BARRIER,
        FEATURE_SHADER_FLOAT32_ATOMIC,
    ];
    let named = [
        FEATURE_SHADER_F16,
        FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX,
        FEATURE_MAPPABLE_PRIMARY_BUFFERS,
    ];
    for key in named.into_iter().chain(
        FEATURE_QUERY_KEYS
            .iter()
            .copied()
            .filter(|k| !probed.contains(k)),
    ) {
        assert_ne!(device.query_ex(key).level, CapabilityLevel::S3, "{key:?}");
        assert_ne!(device.query(key), CapabilityLevel::S3, "{key:?}");
    }
}

// DEV-88
#[test]
#[ignore = "requires a CUDA device"]
fn every_key_passes_the_common_rules_without_s0() {
    let device = new_device();
    for &key in FEATURE_QUERY_KEYS {
        let q = check_query_ex(device.as_ref(), key).expect("common rules");
        assert_eq!(device.query(key), q.level, "{key:?}");
        // ホストメモリのマップの属性の読み取りに失敗した device では、その機能だけ `S0` が正規の値。
        if key != FEATURE_MAPPABLE_PRIMARY_BUFFERS {
            assert_ne!(q.level, CapabilityLevel::S0, "{key:?}");
        }
        println!(
            "query: feature={} level={:?} reason={:?} evidence={:?}",
            key.0, q.level, q.unsupported_reason, q.evidence
        );
    }
}

// ART-163
/// device の問合せは、CUDA Tile の 4 つの種類とも、入口が無い行を返す。
#[test]
#[ignore = "requires a CUDA device"]
fn tile_entries_answer_no_entry_over_the_device() {
    use fandhe_silicon_core::cuda_tile::TileEntryKind;

    let device = new_device();
    let (major, minor) = compute_capability(device.as_ref());
    println!("compute_capability={major}.{minor}");
    let rows = device.tile_entries();
    assert_eq!(
        rows.iter().map(|row| row.kind).collect::<Vec<_>>(),
        TileEntryKind::ALL
    );
    for row in rows {
        println!(
            "tile_entry: kind={:?} level={:?} reason={:?} evidence={:?} architectures={:?}",
            row.kind,
            row.query.level,
            row.query.unsupported_reason,
            row.query.evidence,
            row.architectures
        );
        assert_eq!(
            row.query,
            CapabilityQuery {
                level: CapabilityLevel::Unsupported,
                unsupported_reason: Some(UnsupportedReason::NoApi),
                evidence: None,
            },
            "{:?}",
            row.kind
        );
        assert!(row.architectures.is_empty(), "{:?}", row.kind);
    }
}

/// device の問合せは、`ProductIndependent` でも `Shared` でも同じ旗の集合を返し、検査の旗を持たない（TASK-1393）。
#[test]
#[ignore = "requires a CUDA device"]
fn the_supported_instance_flags_reach_both_ownerships() {
    use fandhe_silicon_core::instance_flags::InstanceFlags;

    for ownership in [DeviceOwnership::ProductIndependent, DeviceOwnership::Shared] {
        let device = CudaDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Cuda,
            profile: Profile::ComputeOnly,
            ownership,
        })
        .expect("request");
        let supported = device.instance_flags_supported();
        println!(
            "instance_flags_supported: ownership={:?} flags={supported:?}",
            device.ownership()
        );
        assert_eq!(
            supported,
            InstanceFlags::DISCARD_HAL_LABELS
                .union(InstanceFlags::ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER)
                .union(InstanceFlags::VALIDATION_INDIRECT_CALL)
                .union(InstanceFlags::STRICT_WEBGPU_COMPLIANCE)
        );
        assert!(!supported.contains(InstanceFlags::VALIDATION));
        assert!(!supported.contains(InstanceFlags::GPU_BASED_VALIDATION));
    }
}

// TASK-155 のポインタ。
#[test]
#[ignore = "requires a CUDA device"]
fn webgpu_ports_return_the_unsupported_value_over_the_device() {
    let device = new_device();
    for feature in [WEBGPU_DEVICE_PORT, WEBGPU_HANDLE_PORT] {
        let q = device.query_ex(feature);
        println!(
            "query: feature={} level={:?} reason={:?} evidence={:?}",
            feature.0, q.level, q.unsupported_reason, q.evidence
        );
    }
    check_webgpu_ports(device.as_ref()).expect("webgpu ports");
}

// TASK-453 のポインタ。
#[test]
#[ignore = "requires a CUDA device"]
fn binding_custom_ports_are_no_api_over_the_device() {
    use fandhe_silicon_core::capability::{
        API_BIND_GROUP_AS_CUSTOM, API_BIND_GROUP_LAYOUT_AS_CUSTOM, API_PIPELINE_LAYOUT_AS_CUSTOM,
        NATIVE_PORT_NO_API,
    };
    let device = new_device();
    for feature in [
        API_BIND_GROUP_AS_CUSTOM,
        API_BIND_GROUP_LAYOUT_AS_CUSTOM,
        API_PIPELINE_LAYOUT_AS_CUSTOM,
    ] {
        assert_eq!(device.query_ex(feature), NATIVE_PORT_NO_API, "{feature:?}");
    }
    check_binding_custom_ports(device.as_ref()).expect("binding custom ports");
}

// ART-77
/// device の問合せは、パイプラインのキャッシュの鍵に `Unsupported` を返す。一覧の問合せの値も同じ。
#[test]
#[ignore = "requires a CUDA device"]
fn the_pipeline_cache_is_unsupported_over_the_device() {
    let device = new_device();
    let q = check_query_ex(device.as_ref(), FEATURE_PIPELINE_CACHE).expect("common rules");
    println!(
        "query: feature={} level={:?} reason={:?} evidence={:?}",
        FEATURE_PIPELINE_CACHE.0, q.level, q.unsupported_reason, q.evidence
    );
    assert_eq!(q.level, CapabilityLevel::Unsupported);
    assert!(q.unsupported_reason.is_some());
    assert_eq!(
        device.query(FEATURE_PIPELINE_CACHE),
        CapabilityLevel::Unsupported
    );
    let listed: Vec<_> = device
        .query_list(KeyList::Features)
        .into_iter()
        .filter(|(key, _)| *key == FEATURE_PIPELINE_CACHE)
        .collect();
    assert_eq!(listed, [(FEATURE_PIPELINE_CACHE, q)]);
}
