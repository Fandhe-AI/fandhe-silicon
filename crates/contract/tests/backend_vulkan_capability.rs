//! Vulkan の背後実装の能力の問合せを、実の device で確かめる試験（TASK-174 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付け、`--ignored` を付けたときだけ走る。
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::{
    BackendKind, CapabilityEvidence, CapabilityLevel, CapabilityQuery,
};
use fandhe_silicon_core::capability_rule::check_query_ex;
use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::feature_key::{
    FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX, FEATURE_EXPERIMENTAL_MESH_SHADER,
    FEATURE_MULTI_DRAW_INDIRECT_COUNT, FEATURE_QUERY_KEYS, FEATURE_SHADER_F16,
    FEATURE_SHADER_FLOAT32_ATOMIC, FEATURE_SUBGROUP, FEATURE_SUBGROUP_BARRIER,
    FEATURE_TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES, FEATURE_TEXTURE_COMPRESSION_ASTC_HDR,
    FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
};

fn new_device() -> Box<dyn Device> {
    VulkanDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("request")
}

// DEV-96
#[test]
#[ignore = "requires a Vulkan device"]
fn selected_features_return_the_expected_values() {
    let device = new_device();
    // subgroup の 2 行は選ばれた物理 device の版・操作・stage で S1 か Unsupported に分かれる。
    // 条件を満たさない device でも正しい応答なので、どちらか一方の値だけを受理し、2 つの鍵は一致させる。
    let s1 = CapabilityQuery {
        level: CapabilityLevel::S1,
        unsupported_reason: None,
        evidence: Some(CapabilityEvidence::RuntimeApi),
    };
    let not_supported = CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(UnsupportedReason::NotSupported),
        evidence: Some(CapabilityEvidence::RuntimeApi),
    };
    let subgroup = device.query_ex(FEATURE_SUBGROUP);
    assert!(subgroup == s1 || subgroup == not_supported, "{subgroup:?}");
    assert_eq!(device.query_ex(FEATURE_SUBGROUP_BARRIER), subgroup);
    for key in [
        FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX,
        FEATURE_SHADER_F16,
        FEATURE_SHADER_FLOAT32_ATOMIC,
        FEATURE_TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES,
        FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
        FEATURE_EXPERIMENTAL_MESH_SHADER,
        FEATURE_MULTI_DRAW_INDIRECT_COUNT,
        FEATURE_TEXTURE_COMPRESSION_ASTC_HDR,
    ] {
        assert_eq!(device.query_ex(key), UNLISTED_FEATURE_QUERY, "{key:?}");
    }
}

// DEV-88
#[test]
#[ignore = "requires a Vulkan device"]
fn every_key_passes_the_common_rules_without_s0() {
    let device = new_device();
    for &key in FEATURE_QUERY_KEYS {
        let q = check_query_ex(device.as_ref(), key).expect("common rules");
        assert_eq!(device.query(key), q.level, "{key:?}");
        assert_ne!(q.level, CapabilityLevel::S0, "{key:?}");
        println!(
            "query: feature={} level={:?} reason={:?} evidence={:?}",
            key.0, q.level, q.unsupported_reason, q.evidence
        );
    }
}
