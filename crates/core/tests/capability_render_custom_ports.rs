//! 描画パイプラインと描画パスの as_custom の行の能力の問合せの鍵と値、共通の検査（check_render_custom_ports）の確認（TASK-867）。
#![cfg(feature = "test-support")]

use fandhe_silicon_core::capability::{
    API_DEVICE_AS_CUSTOM, API_DEVICE_FROM_CUSTOM, API_RENDER_PASS_AS_CUSTOM,
    API_RENDER_PIPELINE_AS_CUSTOM, BackendKind, CORE_PORT_UNSUPPORTED, CUSTOM_PORT_AVAILABLE,
    Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::capability_rule::{
    CapabilityRuleViolation, CapabilityTable, check_custom_ports, check_query, check_query_ex,
    check_render_custom_ports,
};
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, NativeDeviceHandle, Profile,
};
use fandhe_silicon_core::downlevel_key::DOWNLEVEL_QUERY_KEYS;
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS;
use fandhe_silicon_core::limit_key::LIMIT_QUERY_KEYS;
use fandhe_silicon_core::stub_device::StubDeviceProvider;
use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;

const KEYS: [FeatureId; 2] = [API_RENDER_PIPELINE_AS_CUSTOM, API_RENDER_PASS_AS_CUSTOM];

fn decided_table() -> CapabilityTable {
    CapabilityTable::new()
        .with(API_RENDER_PIPELINE_AS_CUSTOM, CUSTOM_PORT_AVAILABLE)
        .with(API_RENDER_PASS_AS_CUSTOM, CUSTOM_PORT_AVAILABLE)
}

/// 違反した鍵の一覧を取り出す。
fn mismatched(r: Result<(), Vec<CapabilityRuleViolation>>) -> Vec<FeatureId> {
    r.unwrap_err()
        .into_iter()
        .map(|v| match v {
            CapabilityRuleViolation::CustomPortMismatch { feature, .. } => feature,
            other => panic!("unexpected violation: {other:?}"),
        })
        .collect()
}

#[test]
fn keys_and_values_are_decided() {
    assert_eq!(
        API_RENDER_PIPELINE_AS_CUSTOM,
        FeatureId("api:wgpu/src/api/render_pipeline.rs:as_custom:34")
    );
    assert_eq!(
        API_RENDER_PASS_AS_CUSTOM,
        FeatureId("api:wgpu/src/api/render_pass.rs:as_custom:410")
    );
    assert_eq!(
        CUSTOM_PORT_AVAILABLE,
        CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: Some(CapabilityEvidence::RuntimeApi),
        }
    );
}

#[test]
fn keys_are_distinct_and_outside_key_lists() {
    assert_ne!(KEYS[0], KEYS[1]);
    for key in KEYS {
        assert_ne!(key, API_DEVICE_AS_CUSTOM);
        assert_ne!(key, API_DEVICE_FROM_CUSTOM);
        assert!(!FEATURE_QUERY_KEYS.contains(&key));
        assert!(!DOWNLEVEL_QUERY_KEYS.contains(&key));
        assert!(!LIMIT_QUERY_KEYS.contains(&key));
        assert!(!TEXTURE_FORMAT_QUERY_KEYS.contains(&key));
    }
}

#[test]
fn values_pass_the_common_capability_rules() {
    let t = decided_table();
    for key in KEYS {
        assert!(check_query(key, CUSTOM_PORT_AVAILABLE).is_ok());
        assert_eq!(check_query_ex(&t, key), Ok(CUSTOM_PORT_AVAILABLE));
        assert_eq!(t.query(key), CUSTOM_PORT_AVAILABLE.level);
    }
}

#[test]
fn check_accepts_the_decided_table_through_dyn() {
    let t = decided_table();
    let d: &dyn Capabilities = &t;
    assert!(check_render_custom_ports(d).is_ok());
}

#[test]
fn check_accepts_the_stub_device_for_every_profile_and_ownership() {
    for profile in [Profile::CpuOnly, Profile::ComputeOnly, Profile::Graphics] {
        for ownership in [
            DeviceOwnership::ProductIndependent,
            DeviceOwnership::Imported {
                native: NativeDeviceHandle::new(7u32),
            },
        ] {
            let d: Box<dyn Device> = StubDeviceProvider::request(DeviceRequest {
                backend: BackendKind::Vulkan,
                profile,
                ownership,
            })
            .expect("device");
            assert!(check_render_custom_ports(&*d).is_ok());
            for key in KEYS {
                assert_eq!(d.query(key), CapabilityLevel::S2);
                assert_eq!(d.query_ex(key), CUSTOM_PORT_AVAILABLE);
            }
        }
    }
}

#[test]
fn existing_custom_ports_check_is_unchanged() {
    let d: Box<dyn Device> = StubDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile: Profile::Graphics,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("device");
    assert!(check_custom_ports(&*d).is_ok());
}

#[test]
fn check_rejects_a_missing_row_that_returns_s0() {
    let t = CapabilityTable::new().with(API_RENDER_PASS_AS_CUSTOM, CUSTOM_PORT_AVAILABLE);
    assert_eq!(t.query(API_RENDER_PIPELINE_AS_CUSTOM), CapabilityLevel::S0);
    assert_eq!(
        mismatched(check_render_custom_ports(&t)),
        [API_RENDER_PIPELINE_AS_CUSTOM]
    );
}

#[test]
fn check_rejects_unsupported_values() {
    let t = CapabilityTable::new()
        .with(API_RENDER_PIPELINE_AS_CUSTOM, CORE_PORT_UNSUPPORTED)
        .with(API_RENDER_PASS_AS_CUSTOM, CORE_PORT_UNSUPPORTED);
    assert_eq!(mismatched(check_render_custom_ports(&t)), KEYS);
}

#[test]
fn check_rejects_a_wrong_reason() {
    let wrong = CapabilityQuery {
        unsupported_reason: Some(UnsupportedReason::UnknownFeature),
        ..CUSTOM_PORT_AVAILABLE
    };
    let t = decided_table().with(API_RENDER_PASS_AS_CUSTOM, wrong);
    assert_eq!(
        mismatched(check_render_custom_ports(&t)),
        [API_RENDER_PASS_AS_CUSTOM]
    );
}

#[test]
fn check_rejects_wrong_evidence() {
    let none = CapabilityQuery {
        evidence: None,
        ..CUSTOM_PORT_AVAILABLE
    };
    let other = CapabilityQuery {
        evidence: Some(CapabilityEvidence::StaticVendorTable),
        ..CUSTOM_PORT_AVAILABLE
    };
    let t = CapabilityTable::new()
        .with(API_RENDER_PIPELINE_AS_CUSTOM, none)
        .with(API_RENDER_PASS_AS_CUSTOM, other);
    assert_eq!(mismatched(check_render_custom_ports(&t)), KEYS);
}

/// `query` と `query_ex` の段階が食い違う実装。
struct Disagree;

impl Capabilities for Disagree {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        CapabilityLevel::S1
    }
    fn limits(&self) -> &LimitsTable {
        unreachable!("limits is not read by the check")
    }
    fn query_ex(&self, _: FeatureId) -> CapabilityQuery {
        CUSTOM_PORT_AVAILABLE
    }
}

#[test]
fn check_rejects_query_and_query_ex_disagreeing() {
    let violations = check_render_custom_ports(&Disagree).unwrap_err();
    assert_eq!(
        violations,
        KEYS.map(|feature| CapabilityRuleViolation::CustomPortMismatch {
            feature,
            level: CapabilityLevel::S1,
            query: CUSTOM_PORT_AVAILABLE,
        })
    );
}

/// `query` だけ上書きし、`query_ex` は既定の実装のままの実装。
struct QueryOnly(CapabilityLevel);

impl Capabilities for QueryOnly {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        self.0
    }
    fn limits(&self) -> &LimitsTable {
        unreachable!("limits is not read by the check")
    }
}

#[test]
fn check_rejects_query_only_implementations() {
    for level in [CapabilityLevel::Unsupported, CapabilityLevel::S2] {
        assert_eq!(
            mismatched(check_render_custom_ports(&QueryOnly(level))),
            KEYS.to_vec()
        );
    }
}
