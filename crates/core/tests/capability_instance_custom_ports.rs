//! adapter と instance の 4 つの custom の行の能力の問合せの鍵と値、共通の検査（check_instance_custom_ports）の確認（TASK-2929）。
#![cfg(feature = "test-support")]

use fandhe_silicon_core::capability::{
    API_ADAPTER_AS_CUSTOM, API_ADAPTER_FROM_CUSTOM, API_DEVICE_AS_CUSTOM, API_DEVICE_FROM_CUSTOM,
    API_INSTANCE_AS_CUSTOM, API_INSTANCE_FROM_CORE, API_INSTANCE_FROM_CUSTOM,
    API_RENDER_PASS_AS_CUSTOM, API_RENDER_PIPELINE_AS_CUSTOM, BackendKind, CORE_PORT_UNSUPPORTED,
    CUSTOM_PORT_AVAILABLE, Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery,
    FeatureId, LimitsTable,
};
use fandhe_silicon_core::capability_rule::{
    CapabilityRuleViolation, CapabilityTable, check_custom_ports, check_instance_custom_ports,
    check_query, check_query_ex, check_render_custom_ports,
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

const KEYS: [FeatureId; 4] = [
    API_ADAPTER_AS_CUSTOM,
    API_ADAPTER_FROM_CUSTOM,
    API_INSTANCE_AS_CUSTOM,
    API_INSTANCE_FROM_CUSTOM,
];

fn decided_table() -> CapabilityTable {
    KEYS.into_iter().fold(CapabilityTable::new(), |t, key| {
        t.with(key, CUSTOM_PORT_AVAILABLE)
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
fn keys_and_values_are_decided() {
    assert_eq!(
        KEYS.map(|key| key.0),
        [
            "api:wgpu/src/api/adapter.rs:as_custom:141",
            "api:wgpu/src/api/adapter.rs:from_custom:147",
            "api:wgpu/src/api/instance.rs:as_custom:440",
            "api:wgpu/src/api/instance.rs:from_custom:432",
        ]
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
    for (i, key) in KEYS.into_iter().enumerate() {
        assert!(!KEYS[i + 1..].contains(&key));
        for other in [
            API_DEVICE_AS_CUSTOM,
            API_DEVICE_FROM_CUSTOM,
            API_INSTANCE_FROM_CORE,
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
    assert!(check_instance_custom_ports(d).is_ok());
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
            assert!(check_instance_custom_ports(&*d).is_ok());
            for key in KEYS {
                assert_eq!(d.query(key), CapabilityLevel::S2);
                assert_eq!(d.query_ex(key), CUSTOM_PORT_AVAILABLE);
            }
        }
    }
}

#[test]
fn existing_custom_port_checks_are_unchanged() {
    let d: Box<dyn Device> = StubDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile: Profile::Graphics,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("device");
    assert!(check_custom_ports(&*d).is_ok());
    assert!(check_render_custom_ports(&*d).is_ok());
}

#[test]
fn check_rejects_each_missing_row_that_returns_s0() {
    for missing in KEYS {
        let t = KEYS
            .into_iter()
            .filter(|&key| key != missing)
            .fold(CapabilityTable::new(), |t, key| {
                t.with(key, CUSTOM_PORT_AVAILABLE)
            });
        assert_eq!(t.query(missing), CapabilityLevel::S0);
        assert_eq!(mismatched(check_instance_custom_ports(&t)), [missing]);
    }
}

#[test]
fn check_rejects_each_wrong_value() {
    let wrong = [
        CORE_PORT_UNSUPPORTED,
        CapabilityQuery {
            unsupported_reason: Some(UnsupportedReason::UnknownFeature),
            ..CUSTOM_PORT_AVAILABLE
        },
        CapabilityQuery {
            evidence: None,
            ..CUSTOM_PORT_AVAILABLE
        },
        CapabilityQuery {
            evidence: Some(CapabilityEvidence::StaticVendorTable),
            ..CUSTOM_PORT_AVAILABLE
        },
    ];
    for key in KEYS {
        for value in wrong {
            let t = decided_table().with(key, value);
            assert_eq!(
                mismatched(check_instance_custom_ports(&t)),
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
        CUSTOM_PORT_AVAILABLE
    }
}

#[test]
fn check_rejects_query_and_query_ex_disagreeing() {
    let violations = check_instance_custom_ports(&Disagree).unwrap_err();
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
            mismatched(check_instance_custom_ports(&QueryOnly(level))),
            KEYS.to_vec()
        );
    }
}
