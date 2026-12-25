//! Metal の背後実装の能力の問合せの確認（TASK-173 のポインタ）。
//!
//! device に触る試験は `#[ignore]` を付け、`--ignored` を付けたときだけ走る。
//! macOS 以外ではこのファイルは 0 件になる。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::{
    BackendKind, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
    WEBGPU_DEVICE_PORT, WEBGPU_HANDLE_PORT,
};
use fandhe_silicon_core::capability_rule::{
    check_binding_custom_ports, check_query_ex, check_webgpu_ports,
};
use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::feature_key::{
    FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX, FEATURE_EXPERIMENTAL_MESH_SHADER,
    FEATURE_MAPPABLE_PRIMARY_BUFFERS, FEATURE_MULTI_DRAW_INDIRECT_COUNT, FEATURE_QUERY_KEYS,
    FEATURE_SHADER_F16, FEATURE_SHADER_FLOAT32_ATOMIC, FEATURE_SUBGROUP, FEATURE_SUBGROUP_BARRIER,
    FEATURE_TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES, FEATURE_TEXTURE_COMPRESSION_ASTC_HDR,
    FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
};

fn new_device() -> Box<dyn Device> {
    MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("request")
}

const S2: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S2,
    unsupported_reason: None,
    evidence: Some(CapabilityEvidence::RuntimeApi),
};
const NO_API: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::NoApi),
    evidence: None,
};

const S4_LEDGER: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S4,
    unsupported_reason: None,
    evidence: Some(CapabilityEvidence::ImplementationLedger),
};

const EXPECTED: [(FeatureId, CapabilityQuery); 11] = [
    (FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX, S2),
    (FEATURE_SHADER_F16, S4_LEDGER), // request の中で通った probe と台帳の値
    (FEATURE_SUBGROUP, S4_LEDGER),   // request の中で通った probe と台帳の値
    (FEATURE_SUBGROUP_BARRIER, S2),
    (FEATURE_SHADER_FLOAT32_ATOMIC, S4_LEDGER), // request の中で通った probe と台帳の値
    (
        FEATURE_TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES,
        UNLISTED_FEATURE_QUERY,
    ),
    (FEATURE_MAPPABLE_PRIMARY_BUFFERS, S2),
    (FEATURE_VULKAN_EXTERNAL_MEMORY_FD, NO_API),
    (FEATURE_MULTI_DRAW_INDIRECT_COUNT, UNLISTED_FEATURE_QUERY),
    (FEATURE_TEXTURE_COMPRESSION_ASTC_HDR, S2),
    (FEATURE_EXPERIMENTAL_MESH_SHADER, UNLISTED_FEATURE_QUERY),
];

// DEV-95
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn selected_features_return_the_expected_values() {
    let device = new_device();
    for (feature, expected) in EXPECTED {
        let q = device.query_ex(feature);
        println!(
            "query: {} level={:?} reason={:?} evidence={:?}",
            feature.0, q.level, q.unsupported_reason, q.evidence
        );
        assert_eq!(q, expected, "{feature:?}");
        assert_eq!(device.query(feature), expected.level, "{feature:?}");
    }
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn every_key_passes_the_common_rules_without_s0() {
    let device = new_device();
    for &key in FEATURE_QUERY_KEYS {
        let q = check_query_ex(device.as_ref(), key).expect("common rules");
        assert_ne!(q.level, CapabilityLevel::S0, "{key:?}");
        assert_eq!(device.query(key), q.level, "{key:?}");
    }
}

// DEV-92
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn ledgered_features_return_s4_with_implementation_ledger() {
    let device = new_device();
    for key in [
        FEATURE_SHADER_F16,
        FEATURE_SUBGROUP,
        FEATURE_SHADER_FLOAT32_ATOMIC,
    ] {
        assert_eq!(device.query_ex(key), S4_LEDGER, "{key:?}");
        assert_eq!(device.query(key), CapabilityLevel::S4, "{key:?}");
        assert_eq!(
            check_query_ex(device.as_ref(), key).expect("common rules"),
            S4_LEDGER,
            "{key:?}"
        );
    }
}

// DEV-91
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn unprobed_keys_keep_their_values_and_never_report_probe_compile() {
    let probed = [
        FEATURE_SHADER_F16,
        FEATURE_SUBGROUP,
        FEATURE_SHADER_FLOAT32_ATOMIC,
    ];
    let device = new_device();
    for (key, expected) in EXPECTED {
        if !probed.contains(&key) {
            assert_eq!(device.query_ex(key), expected, "{key:?}");
        }
    }
    for &key in FEATURE_QUERY_KEYS {
        if probed.contains(&key) {
            continue;
        }
        let q = device.query_ex(key);
        assert_ne!(q.level, CapabilityLevel::S3, "{key:?}");
        assert_ne!(q.level, CapabilityLevel::S4, "{key:?}");
        assert_ne!(
            q.evidence,
            Some(CapabilityEvidence::ProbeCompile),
            "{key:?}"
        );
        assert_ne!(
            q.evidence,
            Some(CapabilityEvidence::ImplementationLedger),
            "{key:?}"
        );
    }
}

// DEV-92
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn only_ledger_keys_return_s4_over_the_public_api() {
    let device = new_device();
    let s4: Vec<FeatureId> = FEATURE_QUERY_KEYS
        .iter()
        .copied()
        .filter(|&key| device.query_ex(key).level == CapabilityLevel::S4)
        .collect();
    let mut want = vec![
        FEATURE_SHADER_F16,
        FEATURE_SUBGROUP,
        FEATURE_SHADER_FLOAT32_ATOMIC,
    ];
    let mut got = s4.clone();
    want.sort_by_key(|key| key.0);
    got.sort_by_key(|key| key.0);
    assert_eq!(got, want);
    for key in s4 {
        assert_eq!(device.query_ex(key), S4_LEDGER, "{key:?}");
    }
}

// TASK-155 のポインタ。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn webgpu_ports_return_the_unsupported_value_over_the_device() {
    let device = new_device();
    for feature in [WEBGPU_DEVICE_PORT, WEBGPU_HANDLE_PORT] {
        let q = device.query_ex(feature);
        println!(
            "query: {} level={:?} reason={:?} evidence={:?}",
            feature.0, q.level, q.unsupported_reason, q.evidence
        );
    }
    check_webgpu_ports(device.as_ref()).expect("webgpu ports");
}

// TASK-430 のポインタ。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn binding_custom_ports_are_no_api_over_the_device() {
    use fandhe_silicon_core::capability::{
        API_BIND_GROUP_AS_CUSTOM, API_BIND_GROUP_LAYOUT_AS_CUSTOM, API_PIPELINE_LAYOUT_AS_CUSTOM,
    };
    let device = new_device();
    for feature in [
        API_BIND_GROUP_AS_CUSTOM,
        API_BIND_GROUP_LAYOUT_AS_CUSTOM,
        API_PIPELINE_LAYOUT_AS_CUSTOM,
    ] {
        assert_eq!(device.query_ex(feature), NO_API, "{feature:?}");
    }
    check_binding_custom_ports(device.as_ref()).expect("binding custom ports");
}
