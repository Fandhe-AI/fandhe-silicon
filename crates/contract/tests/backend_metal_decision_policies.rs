//! Metal の背後実装の能力の問合せの結果を決定表と 2 つの利用コードの模擬へ流す試験と、
//! fail-fast の模擬が `request` の失敗を値のまま受けることの試験（TASK-219 のポインタ）。
//!
//! device に触る試験は `#[ignore]` を付ける。
//! macOS 以外ではこのファイルは 0 件になる。

#![cfg(target_os = "macos")]

mod policy_mocks;

use fandhe_silicon_contract::backend_metal::{MetalDefaultDeviceNoneProvider, MetalDeviceProvider};
use fandhe_silicon_core::capability::{BackendKind, FeatureId};
use fandhe_silicon_core::decision::RouteOutput;
use fandhe_silicon_core::device::{DeviceOwnership, DeviceProvider, DeviceRequest, Profile};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::feature_key::{
    FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX, FEATURE_EXPERIMENTAL_MESH_SHADER,
    FEATURE_MAPPABLE_PRIMARY_BUFFERS, FEATURE_MULTI_DRAW_INDIRECT_COUNT, FEATURE_SHADER_F16,
    FEATURE_SHADER_FLOAT32_ATOMIC, FEATURE_SUBGROUP, FEATURE_SUBGROUP_BARRIER,
    FEATURE_TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES, FEATURE_TEXTURE_COMPRESSION_ASTC_HDR,
    FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
};
use policy_mocks::{
    DegradeEvent, Degrading, FailFastError, PrimarySlot, decision_for, request_or_fail,
    route_or_fail,
};

/// 決定表へ流す 11 の機能。
const FEATURES: [FeatureId; 11] = [
    FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX,
    FEATURE_SHADER_F16,
    FEATURE_SUBGROUP,
    FEATURE_SUBGROUP_BARRIER,
    FEATURE_SHADER_FLOAT32_ATOMIC,
    FEATURE_TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES,
    FEATURE_MAPPABLE_PRIMARY_BUFFERS,
    FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
    FEATURE_MULTI_DRAW_INDIRECT_COUNT,
    FEATURE_TEXTURE_COMPRESSION_ASTC_HDR,
    FEATURE_EXPERIMENTAL_MESH_SHADER,
];

fn metal_compute() -> DeviceRequest {
    DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }
}

// DEV-214
/// 既定の device の取得を `None` にする差し込みの `DeviceUnavailable` が、fail-fast の模擬へ値のまま届く。
#[test]
fn fail_fast_returns_the_injected_request_failure_as_is() {
    let direct = match MetalDefaultDeviceNoneProvider::request(metal_compute()) {
        Ok(_) => panic!("request must fail"),
        Err(e) => e,
    };
    assert_eq!(
        direct,
        ContractError::DeviceUnavailable(
            "MTLCreateSystemDefaultDevice returned None (injected)".into()
        )
    );
    let got = match request_or_fail::<MetalDefaultDeviceNoneProvider>(metal_compute()) {
        Ok(_) => panic!("request must fail"),
        Err(e) => e,
    };
    assert_eq!(got, FailFastError::Request(direct));
}

// DEV-214
/// Metal の背後実装のソースは、利用コードの側の名前を含まない。
#[test]
fn the_metal_source_names_no_product() {
    const SOURCE: &str = include_str!("../src/backend_metal.rs");
    let lower = SOURCE.to_ascii_lowercase();
    for word in [
        "fandhe-ai",
        "fandhe_ai",
        "fandhe-db",
        "fandhe_db",
        "vector-db",
        "vector_db",
        "fandhe-3d",
        "fandhe_3d",
    ] {
        assert!(!lower.contains(word), "{word}");
    }
}

// DEV-131
// DEV-132
// DEV-134
/// 11 の機能の `query_ex` の段階を決定表に通し、同じ `Decision` を 2 つの模擬に渡して、方針どおりに分かれることと、
/// 問合せの値・背後実装・診断の値が流す前後で変わらないことを照らす。`diagnostics:` の 1 行と `decision:` の 11 行を出す。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn metal_query_results_flow_into_both_policies() {
    let device = match request_or_fail::<MetalDeviceProvider>(metal_compute()) {
        Ok(device) => device,
        Err(e) => panic!("request: {e:?}"),
    };
    let diagnostics = device.diagnostics();
    println!(
        "diagnostics: adapter={} backend={}",
        diagnostics.adapter_name, diagnostics.backend_name
    );
    assert_eq!(device.backend(), BackendKind::Metal);
    assert_eq!(diagnostics.backend_name, "metal");
    assert!(!diagnostics.adapter_name.is_empty());

    let mut degrading = Degrading::default();
    let mut expected_events = Vec::new();
    for feature in FEATURES {
        let query = device.query_ex(feature);
        let decision = decision_for(query.level);
        let fail_fast = route_or_fail(decision);
        let slot = degrading.slot(feature, decision);
        println!(
            "decision: {} level={:?} output={:?} reason={:?} fail_fast={:?} slot={:?}",
            feature.0, query.level, decision.output, decision.reason, fail_fast, slot
        );
        match decision.output {
            RouteOutput::Route(candidate) => {
                assert_eq!(fail_fast, Ok(candidate), "{feature:?}");
                assert_eq!(slot, PrimarySlot::Route(candidate), "{feature:?}");
            }
            _ => {
                assert_eq!(
                    fail_fast,
                    Err(FailFastError::NoRoute(decision)),
                    "{feature:?}"
                );
                assert_eq!(slot, PrimarySlot::Unavailable, "{feature:?}");
                expected_events.push(DegradeEvent { feature, decision });
            }
        }
        assert_eq!(device.query_ex(feature), query, "{feature:?}");
    }
    assert_eq!(degrading.events(), expected_events.as_slice());
    assert_eq!(device.backend(), BackendKind::Metal);
    assert_eq!(device.diagnostics(), diagnostics);
}
