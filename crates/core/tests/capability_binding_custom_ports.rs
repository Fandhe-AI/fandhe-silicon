//! 束縛の組・束縛の組の配置・パイプラインの配置の as_custom の行の能力の問合せの鍵と値、共通の検査（check_binding_custom_ports）の確認（TASK-430）。
#![cfg(feature = "test-support")]

use fandhe_silicon_core::capability::{
    API_BIND_GROUP_AS_CUSTOM, API_BIND_GROUP_LAYOUT_AS_CUSTOM, API_DEVICE_AS_CUSTOM,
    API_PIPELINE_LAYOUT_AS_CUSTOM, API_RENDER_PASS_AS_CUSTOM, API_RENDER_PIPELINE_AS_CUSTOM,
    BackendKind, CUSTOM_PORT_AVAILABLE, Capabilities, CapabilityEvidence, CapabilityLevel,
    CapabilityQuery, FeatureId, LimitsTable, NATIVE_PORT_NO_API, NATIVE_PORT_NOT_BUILT,
};
use fandhe_silicon_core::capability_rule::{
    CapabilityRuleViolation, CapabilityTable, check_binding_custom_ports, check_custom_ports,
    check_instance_custom_ports, check_query_ex, check_render_custom_ports,
};
use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::downlevel_key::DOWNLEVEL_QUERY_KEYS;
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS;
use fandhe_silicon_core::limit_key::LIMIT_QUERY_KEYS;
use fandhe_silicon_core::stub_device::StubDeviceProvider;
use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;

const KEYS: [FeatureId; 3] = [
    API_BIND_GROUP_AS_CUSTOM,
    API_BIND_GROUP_LAYOUT_AS_CUSTOM,
    API_PIPELINE_LAYOUT_AS_CUSTOM,
];

fn decided_table() -> CapabilityTable {
    KEYS.into_iter().fold(CapabilityTable::new(), |t, key| {
        t.with(key, NATIVE_PORT_NO_API)
    })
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
fn keys_and_value_are_fixed() {
    assert_eq!(
        KEYS.map(|key| key.0),
        [
            "api:wgpu/src/api/bind_group.rs:as_custom:23",
            "api:wgpu/src/api/bind_group_layout.rs:as_custom:26",
            "api:wgpu/src/api/pipeline_layout.rs:as_custom:21",
        ]
    );
    assert_eq!(
        NATIVE_PORT_NO_API,
        CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NoApi),
            evidence: None,
        }
    );
}

#[test]
fn keys_are_outside_key_lists_and_differ_from_other_custom_keys() {
    for key in KEYS {
        for other in [
            API_DEVICE_AS_CUSTOM,
            API_RENDER_PIPELINE_AS_CUSTOM,
            API_RENDER_PASS_AS_CUSTOM,
        ] {
            assert_ne!(key, other);
        }
        assert!(!FEATURE_QUERY_KEYS.contains(&key));
        assert!(!DOWNLEVEL_QUERY_KEYS.contains(&key));
        assert!(!LIMIT_QUERY_KEYS.contains(&key));
        assert!(!TEXTURE_FORMAT_QUERY_KEYS.contains(&key));
    }
}

#[test]
fn check_accepts_the_fixed_table_through_dyn() {
    let t = decided_table();
    let d: &dyn Capabilities = &t;
    assert_eq!(check_binding_custom_ports(d), Ok(()));
    for key in KEYS {
        assert_eq!(check_query_ex(d, key), Ok(NATIVE_PORT_NO_API));
    }
}

#[test]
fn check_accepts_the_stub_device_for_every_backend_and_profile() {
    for backend in [BackendKind::Metal, BackendKind::Vulkan, BackendKind::Cuda] {
        for profile in [Profile::CpuOnly, Profile::ComputeOnly, Profile::Graphics] {
            let d: Box<dyn Device> = StubDeviceProvider::request(DeviceRequest {
                backend,
                profile,
                ownership: DeviceOwnership::ProductIndependent,
            })
            .expect("device");
            assert_eq!(check_binding_custom_ports(&*d), Ok(()));
            for key in KEYS {
                assert_eq!(d.query(key), CapabilityLevel::Unsupported);
                assert_eq!(d.query_ex(key), NATIVE_PORT_NO_API);
            }
            assert_eq!(check_custom_ports(&*d), Ok(()));
            assert_eq!(check_render_custom_ports(&*d), Ok(()));
            assert_eq!(check_instance_custom_ports(&*d), Ok(()));
        }
    }
}

#[test]
fn check_rejects_each_missing_row() {
    for missing in KEYS {
        let t = KEYS
            .into_iter()
            .filter(|&key| key != missing)
            .fold(CapabilityTable::new(), |t, key| {
                t.with(key, NATIVE_PORT_NO_API)
            });
        assert_eq!(mismatched(check_binding_custom_ports(&t)), [missing]);
    }
}

#[test]
fn check_rejects_each_wrong_value() {
    let wrong = [
        CUSTOM_PORT_AVAILABLE,
        NATIVE_PORT_NOT_BUILT,
        UNLISTED_FEATURE_QUERY,
        CapabilityQuery {
            evidence: Some(CapabilityEvidence::RuntimeApi),
            ..NATIVE_PORT_NO_API
        },
    ];
    for key in KEYS {
        for value in wrong {
            let t = decided_table().with(key, value);
            assert_eq!(
                mismatched(check_binding_custom_ports(&t)),
                [key],
                "{value:?}"
            );
        }
    }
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
        NATIVE_PORT_NO_API
    }
}

#[test]
fn check_rejects_query_and_query_ex_disagreeing() {
    assert_eq!(
        check_binding_custom_ports(&Disagree).unwrap_err(),
        KEYS.map(|feature| CapabilityRuleViolation::CustomPortMismatch {
            feature,
            level: CapabilityLevel::S1,
            query: NATIVE_PORT_NO_API,
        })
    );
}
