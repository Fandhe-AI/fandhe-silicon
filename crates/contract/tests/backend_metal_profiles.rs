//! Metal の provider が `CpuOnly` の要求を所有形態によらず拒むことと、鍵の一覧の外の機能 ID を未知の機能として返すことを確かめる試験（TASK-167 のポインタ）。
//!
//! 上の試験は検査で弾かれる入力だけを呼ぶので、device には触らない。
//! 末尾の `#[ignore]` の 2 本は device を作り、`--ignored` を付けたときだけ走る。macOS 以外では 0 件になる。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, FeatureId};
use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, NativeDeviceHandle, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS;

/// 3 つの所有形態。`Imported` が所有する値は複製できないので、呼び出しごとに作り直す。
fn ownerships() -> [DeviceOwnership; 3] {
    [
        DeviceOwnership::ProductIndependent,
        DeviceOwnership::Shared,
        DeviceOwnership::Imported {
            native: NativeDeviceHandle::new(0_u32),
        },
    ]
}

fn metal(profile: Profile, ownership: DeviceOwnership) -> DeviceRequest {
    DeviceRequest {
        backend: BackendKind::Metal,
        profile,
        ownership,
    }
}

/// `Box<dyn Device>` は `Debug` を持たないので、失敗側だけを取り出す。成功したら試験を落とす。
fn expect_err(r: Result<Box<dyn Device>, ContractError>) -> ContractError {
    match r {
        Ok(_) => panic!("expected an error"),
        Err(e) => e,
    }
}

// DEV-64
#[test]
fn cpu_only_is_an_invalid_combination_for_every_ownership() {
    for ownership in ownerships() {
        let e = expect_err(MetalDeviceProvider::request(metal(
            Profile::CpuOnly,
            ownership,
        )));
        assert!(matches!(e, ContractError::InvalidCombination(_)), "{e:?}");
    }
}

/// 鍵の一覧に無い ID（大文字・小文字・空白・綴りの違いと、一覧の外の ID）。
const UNLISTED_IDS: [FeatureId; 5] = [
    FeatureId("feature:shader_f16"),
    FeatureId("feature:SHADER_F16 "),
    FeatureId("feature:SUBGRUOP"),
    FeatureId("feature:not-a-feature"),
    FeatureId(""),
];

/// `ComputeOnly`・`ProductIndependent` で Metal の device を開く。失敗したら試験を落とす。
fn open_compute_only() -> Box<dyn Device> {
    match MetalDeviceProvider::request(metal(
        Profile::ComputeOnly,
        DeviceOwnership::ProductIndependent,
    )) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

// DEV-64
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn cpu_only_is_rejected_where_compute_only_opens_a_device() {
    let device = open_compute_only();
    assert_eq!(device.backend(), BackendKind::Metal);
    for ownership in ownerships() {
        let e = expect_err(MetalDeviceProvider::request(metal(
            Profile::CpuOnly,
            ownership,
        )));
        assert!(matches!(e, ContractError::InvalidCombination(_)), "{e:?}");
    }
}

// DEV-99
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn unlisted_ids_are_unknown_features_on_a_metal_device() {
    let device = open_compute_only();
    for id in UNLISTED_IDS {
        assert!(!FEATURE_QUERY_KEYS.contains(&id), "{id:?}");
        let q = device.query_ex(id);
        println!(
            "query: feature={:?} level={:?} reason={:?} evidence={:?}",
            id.0, q.level, q.unsupported_reason, q.evidence
        );
        assert_eq!(q, UNLISTED_FEATURE_QUERY, "{id:?}");
        assert_eq!(device.query(id), CapabilityLevel::Unsupported, "{id:?}");
    }
}
