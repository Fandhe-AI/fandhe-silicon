//! Metal の device の `registry_entry_id` と `fingerprint` の試験（TASK-1417 のポインタ）。
//!
//! どの試験も Metal の device に触るので `#[ignore]` を付ける。macOS 以外ではこのファイルは 0 件になる。
//! 識別の値・device 名・OS の版は、失敗の表示を含めて出力しない。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile, RegistryEntryId,
};
use fandhe_silicon_core::device_fingerprint::DeviceFingerprint;
use fandhe_silicon_core::hash::sha256_u64;
use objc2_foundation::NSProcessInfo;
use objc2_metal::{MTLCreateSystemDefaultDevice, MTLDevice};

fn new_device(ownership: DeviceOwnership) -> Box<dyn Device> {
    match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

fn identifiers(device: &dyn Device) -> (RegistryEntryId, DeviceFingerprint) {
    (
        device
            .registry_entry_id()
            .expect("a Metal device must have a registry entry id"),
        device
            .fingerprint()
            .expect("a Metal device must have a fingerprint"),
    )
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn one_device_returns_the_same_identifiers_every_time() {
    let device = new_device(DeviceOwnership::ProductIndependent);
    assert!(
        identifiers(device.as_ref()) == identifiers(device.as_ref()),
        "identifiers of one device changed between calls"
    );
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn two_devices_of_the_default_gpu_return_the_same_identifiers() {
    let first = new_device(DeviceOwnership::ProductIndependent);
    let second = new_device(DeviceOwnership::ProductIndependent);
    let shared = new_device(DeviceOwnership::Shared);
    let expected = identifiers(first.as_ref());
    assert!(
        identifiers(second.as_ref()) == expected,
        "two product independent devices differ"
    );
    assert!(
        identifiers(shared.as_ref()) == expected,
        "the shared device differs"
    );
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_identifiers_come_from_the_metal_device_and_the_os_version() {
    let (registry_entry_id, fingerprint) =
        identifiers(new_device(DeviceOwnership::ProductIndependent).as_ref());
    let metal = MTLCreateSystemDefaultDevice().expect("no default Metal device");
    assert!(
        registry_entry_id == RegistryEntryId::from_u64(metal.registryID()),
        "registry entry id does not match the Metal device"
    );
    let os_version = NSProcessInfo::processInfo()
        .operatingSystemVersionString()
        .to_string();
    let material = format!("metal\0{}\0{os_version}", metal.name());
    assert!(
        fingerprint == DeviceFingerprint::from_u64(sha256_u64(material.as_bytes())),
        "fingerprint does not match the device name and the OS version"
    );
}
