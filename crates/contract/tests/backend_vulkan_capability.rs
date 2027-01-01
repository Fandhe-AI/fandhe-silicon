//! Vulkan の背後実装の能力の問合せを、実の device で確かめる試験（TASK-174 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付け、`--ignored` を付けたときだけ走る。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::{
    BackendKind, CapabilityEvidence, CapabilityLevel, CapabilityQuery, WEBGPU_DEVICE_PORT,
    WEBGPU_HANDLE_PORT,
};
use fandhe_silicon_core::capability_rule::{
    check_binding_custom_ports, check_query_ex, check_webgpu_ports,
};
use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::feature_key::{
    FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER, FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO,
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
    let s1 = CapabilityQuery {
        level: CapabilityLevel::S1,
        unsupported_reason: None,
        evidence: Some(CapabilityEvidence::RuntimeApi),
    };
    for key in [FEATURE_SUBGROUP, FEATURE_SUBGROUP_BARRIER] {
        assert_eq!(device.query_ex(key), s1, "{key:?}");
    }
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

// COVF-94・COVF-95
#[test]
#[ignore = "requires a Vulkan device"]
fn address_mode_keys_are_s2_with_runtime_api_on_a_device() {
    let device = new_device();
    let expected = CapabilityQuery {
        level: CapabilityLevel::S2,
        unsupported_reason: None,
        evidence: Some(CapabilityEvidence::RuntimeApi),
    };
    for key in [
        FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO,
        FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER,
    ] {
        let q = device.query_ex(key);
        assert_eq!(q, expected, "{key:?}");
        assert_eq!(device.query(key), CapabilityLevel::S2, "{key:?}");
        println!(
            "query: feature={} level={:?} reason={:?} evidence={:?}",
            key.0, q.level, q.unsupported_reason, q.evidence
        );
    }
}

// TASK-155 のポインタ。
#[test]
#[ignore = "requires a Vulkan device"]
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

// TASK-440 のポインタ。
#[test]
#[ignore = "requires a Vulkan device"]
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
