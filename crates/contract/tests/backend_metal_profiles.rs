//! Metal の provider が `CpuOnly` の要求を所有形態によらず拒むことを確かめる試験（TASK-167 のポインタ）。
//!
//! 検査で弾かれる入力だけを呼ぶので、device には触らない。macOS 以外では 0 件になる。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, NativeDeviceHandle, Profile,
};
use fandhe_silicon_core::error::ContractError;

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
