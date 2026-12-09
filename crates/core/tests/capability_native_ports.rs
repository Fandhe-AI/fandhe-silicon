//! ネイティブの物を受け渡す 5 つの行の能力の問合せの鍵と値、共通の検査（`check_native_ports`）の確認（TASK-198）。
#![cfg(feature = "test-support")]

use fandhe_silicon_core::capability::{
    API_DEVICE_AS_HAL, API_DEVICE_CREATE_BUFFER_FROM_HAL, API_DEVICE_CREATE_TEXTURE_FROM_HAL,
    API_INSTANCE_AS_HAL, API_INSTANCE_FROM_HAL, BackendKind, Capabilities, CapabilityEvidence,
    CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable, NATIVE_PORT_AVAILABLE,
    NATIVE_PORT_NO_API, NATIVE_PORT_NOT_BUILT,
};
use fandhe_silicon_core::capability_rule::{
    CapabilityRuleViolation, CapabilityTable, check_native_ports, check_query, check_query_ex,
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

const KEYS: [FeatureId; 5] = [
    API_INSTANCE_FROM_HAL,
    API_INSTANCE_AS_HAL,
    API_DEVICE_AS_HAL,
    API_DEVICE_CREATE_TEXTURE_FROM_HAL,
    API_DEVICE_CREATE_BUFFER_FROM_HAL,
];

type Rows = Vec<(FeatureId, CapabilityQuery)>;

/// 試験用の device が返す組（instance は口なし、device はビルドに含まれない）。
fn stub_rows() -> Rows {
    vec![
        (API_INSTANCE_FROM_HAL, NATIVE_PORT_NO_API),
        (API_INSTANCE_AS_HAL, NATIVE_PORT_NO_API),
        (API_DEVICE_AS_HAL, NATIVE_PORT_NOT_BUILT),
        (API_DEVICE_CREATE_TEXTURE_FROM_HAL, NATIVE_PORT_NOT_BUILT),
        (API_DEVICE_CREATE_BUFFER_FROM_HAL, NATIVE_PORT_NOT_BUILT),
    ]
}

/// device の 3 鍵を使える値にした組。
fn available_rows() -> Rows {
    let mut rows = stub_rows();
    for row in rows.iter_mut().skip(2) {
        row.1 = NATIVE_PORT_AVAILABLE;
    }
    rows
}

fn table_of(rows: &[(FeatureId, CapabilityQuery)]) -> CapabilityTable {
    rows.iter()
        .fold(CapabilityTable::new(), |t, &(k, v)| t.with(k, v))
}

fn value_of(rows: &[(FeatureId, CapabilityQuery)], key: FeatureId) -> CapabilityQuery {
    rows.iter().find(|r| r.0 == key).unwrap().1
}

fn mismatched(r: Result<(), Vec<CapabilityRuleViolation>>) -> Vec<FeatureId> {
    r.unwrap_err()
        .into_iter()
        .map(|v| match v {
            CapabilityRuleViolation::NativePortMismatch { feature, .. } => feature,
            other => panic!("unexpected violation: {other:?}"),
        })
        .collect()
}

#[test]
fn keys_and_values_match() {
    let strings = [
        "api:wgpu/src/api/instance.rs:from_hal:335",
        "api:wgpu/src/api/instance.rs:as_hal:372",
        "api:wgpu/src/api/device.rs:as_hal:668",
        "api:wgpu/src/api/device.rs:create_texture_from_hal:341",
        "api:wgpu/src/api/device.rs:create_buffer_from_hal:463",
    ];
    for (key, s) in KEYS.iter().zip(strings) {
        assert_eq!(key.0, s);
    }
    assert_eq!(
        NATIVE_PORT_AVAILABLE,
        CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: Some(CapabilityEvidence::RuntimeApi),
        }
    );
    assert_eq!(
        NATIVE_PORT_NO_API,
        CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NoApi),
            evidence: None,
        }
    );
    assert_eq!(
        NATIVE_PORT_NOT_BUILT,
        CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            evidence: None,
        }
    );
}

#[test]
fn keys_are_distinct_and_outside_key_lists() {
    for (i, a) in KEYS.iter().enumerate() {
        for b in &KEYS[i + 1..] {
            assert_ne!(a, b);
        }
        assert!(!FEATURE_QUERY_KEYS.contains(a));
        assert!(!DOWNLEVEL_QUERY_KEYS.contains(a));
        assert!(!LIMIT_QUERY_KEYS.contains(a));
        assert!(!TEXTURE_FORMAT_QUERY_KEYS.contains(a));
        assert!(!a.0.contains("adapter"));
    }
    assert_eq!(
        KEYS.iter().filter(|k| k.0.contains("instance.rs")).count(),
        2
    );
    assert_eq!(KEYS.iter().filter(|k| k.0.contains("device.rs")).count(), 3);
}

#[test]
fn values_pass_the_common_capability_rules() {
    for rows in [stub_rows(), available_rows()] {
        let t = table_of(&rows);
        for (key, value) in rows {
            assert!(check_query(key, value).is_ok());
            assert_eq!(check_query_ex(&t, key), Ok(value));
            assert_eq!(t.query(key), value.level);
        }
    }
}

#[test]
fn check_accepts_tables_through_dyn() {
    for rows in [stub_rows(), available_rows()] {
        let t = table_of(&rows);
        let d: &dyn Capabilities = &t;
        assert!(check_native_ports(d, &rows).is_ok());
    }
}

#[test]
fn check_accepts_empty_rows() {
    assert!(check_native_ports(&CapabilityTable::new(), &[]).is_ok());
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
            assert!(check_native_ports(&*d, &stub_rows()).is_ok());
            assert_eq!(d.query(API_INSTANCE_AS_HAL), CapabilityLevel::Unsupported);
            assert_eq!(d.query_ex(API_DEVICE_AS_HAL), NATIVE_PORT_NOT_BUILT);
            assert!(check_native_ports(&*d, &available_rows()).is_err());
        }
    }
}

#[test]
fn check_rejects_a_missing_row_that_returns_s0() {
    let rows = stub_rows();
    let t = table_of(&rows[1..]);
    assert_eq!(t.query(API_INSTANCE_FROM_HAL), CapabilityLevel::S0);
    assert_eq!(
        mismatched(check_native_ports(&t, &rows)),
        [API_INSTANCE_FROM_HAL]
    );
}

#[test]
fn check_rejects_wrong_reason_and_evidence() {
    let rows = stub_rows();
    let t = table_of(&rows).with(
        API_INSTANCE_FROM_HAL,
        CapabilityQuery {
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            ..NATIVE_PORT_NO_API
        },
    );
    assert_eq!(
        mismatched(check_native_ports(&t, &rows)),
        [API_INSTANCE_FROM_HAL]
    );

    let rows = available_rows();
    let none = CapabilityQuery {
        evidence: None,
        ..NATIVE_PORT_AVAILABLE
    };
    let other = CapabilityQuery {
        evidence: Some(CapabilityEvidence::StaticVendorTable),
        ..NATIVE_PORT_AVAILABLE
    };
    let t = table_of(&rows)
        .with(API_DEVICE_AS_HAL, none)
        .with(API_DEVICE_CREATE_BUFFER_FROM_HAL, other);
    assert_eq!(
        mismatched(check_native_ports(&t, &rows)),
        [API_DEVICE_AS_HAL, API_DEVICE_CREATE_BUFFER_FROM_HAL]
    );
}

#[test]
fn check_collects_unsupported_device_and_s2_instance() {
    // device の 3 鍵が Unsupported を返す実装に使える値を求める。
    let t = table_of(&stub_rows());
    assert_eq!(
        mismatched(check_native_ports(&t, &available_rows())),
        KEYS[2..].to_vec()
    );
    // instance の 2 鍵が S2 を返す実装に口なしを求める。
    let t = table_of(&stub_rows())
        .with(API_INSTANCE_FROM_HAL, NATIVE_PORT_AVAILABLE)
        .with(API_INSTANCE_AS_HAL, NATIVE_PORT_AVAILABLE);
    assert_eq!(
        mismatched(check_native_ports(&t, &stub_rows())),
        KEYS[..2].to_vec()
    );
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
    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        value_of(&stub_rows(), feature)
    }
}

#[test]
fn check_rejects_query_and_query_ex_disagreeing() {
    let violations = check_native_ports(&Disagree, &stub_rows()).unwrap_err();
    assert_eq!(
        violations,
        stub_rows()
            .into_iter()
            .map(
                |(feature, query)| CapabilityRuleViolation::NativePortMismatch {
                    feature,
                    level: CapabilityLevel::S1,
                    query,
                }
            )
            .collect::<Vec<_>>()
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
            mismatched(check_native_ports(&QueryOnly(level), &stub_rows())),
            KEYS.to_vec()
        );
    }
}
