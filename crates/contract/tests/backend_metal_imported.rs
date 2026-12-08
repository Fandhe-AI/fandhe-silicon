//! Metal の `Imported` の device の採用と、渡した側の device の寿命の試験（TASK-170 のポインタ）。
//!
//! device に触るので `#[ignore]` を付け、`--ignored` を付けたときだけ走る。macOS 以外ではこのファイルは 0 件になる。

#![cfg(target_os = "macos")]

use std::sync::mpsc;
use std::time::Duration;

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, NativeDeviceHandle, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLCreateSystemDefaultDevice, MTLDevice, MTLResourceOptions};

/// 読み戻しを待つ上限。
const LIMIT: Duration = Duration::from_secs(10);

type Given = Retained<ProtocolObject<dyn MTLDevice>>;

/// 試験の中で取る、渡す側の device。
fn given_device() -> Given {
    MTLCreateSystemDefaultDevice().expect("the default Metal device")
}

/// `given` の複製を包んで `Imported` で要求する。
fn imported(given: &Given) -> Box<dyn Device> {
    match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Imported {
            native: NativeDeviceHandle::new(given.clone()),
        },
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

fn product_independent() -> Box<dyn Device> {
    match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

fn usage() -> BufferUsage {
    BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
}

/// `download_async` の結果を channel で受けて返す。
fn read_back(
    device: &dyn Device,
    handle: &BufferHandle,
    len: u64,
) -> Result<Vec<u8>, ContractError> {
    let (sender, receiver) = mpsc::channel();
    device.memory().download_async(
        handle,
        0,
        len,
        Box::new(move |result| {
            let _ = sender.send(result);
        }),
    );
    receiver.recv_timeout(LIMIT).expect("callback must run")
}

/// 渡した側の device で queue とバッファを作れることを確かめる。
fn assert_given_device_is_usable(given: &Given) {
    assert!(given.newCommandQueue().is_some(), "queue after release");
    assert!(
        given
            .newBufferWithLength_options(16, MTLResourceOptions::StorageModeShared)
            .is_some(),
        "buffer after release"
    );
}

// DEV-18
/// 採用した device で確保・書き込み・読み戻しができ、所有形態と adapter 名が渡した device のものになる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn imported_device_adopts_the_given_device_and_round_trips_bytes() {
    let given = given_device();
    let device = imported(&given);
    assert_eq!(device.backend(), BackendKind::Metal);
    assert!(matches!(
        device.ownership(),
        DeviceOwnership::Imported { .. }
    ));
    assert!(device.generation() >= 1);
    let diagnostics = device.diagnostics();
    assert_eq!(diagnostics.backend_name, "metal");
    assert_eq!(diagnostics.adapter_name, given.name().to_string());

    let handle = device.memory().allocate(16, usage()).expect("allocate");
    let bytes: Vec<u8> = (0u8..16)
        .map(|i| i.wrapping_mul(5).wrapping_add(1))
        .collect();
    assert_eq!(device.memory().upload(&handle, 0, &bytes), Ok(()));
    assert_eq!(read_back(device.as_ref(), &handle, 16), Ok(bytes));
    device.memory().free(handle);
    device.destroy();
    assert_given_device_is_usable(&given);
}

// DEV-18
/// 投入を待たずに `Drop` しても落ちず、渡した側の device は使える。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_given_device_stays_usable_after_dropping_an_imported_device_with_a_submission_in_flight() {
    let given = given_device();
    let device = imported(&given);
    let _handle = device.memory().allocate(16, usage()).expect("allocate");
    let queue = device.queue();
    queue.submit(queue.create_encoder(), &[]).expect("submit");
    drop(device);
    assert_given_device_is_usable(&given);
}

// DEV-18
/// 投入を待たずに `destroy` しても落ちず、渡した側の device は使える。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_given_device_stays_usable_after_destroying_an_imported_device_with_a_submission_in_flight() {
    let given = given_device();
    let device = imported(&given);
    let _handle = device.memory().allocate(16, usage()).expect("allocate");
    let queue = device.queue();
    queue.submit(queue.create_encoder(), &[]).expect("submit");
    device.destroy();
    assert_given_device_is_usable(&given);
}

// DEV-18
/// 同じ device を渡した 2 つの `Imported` は別の device で、バッファを互いに渡すと `DeviceMismatch` になる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn two_imported_devices_from_one_given_device_do_not_share() {
    let given = given_device();
    let a = imported(&given);
    let b = imported(&given);
    assert_ne!(a.generation(), b.generation());
    let handle_a = a.memory().allocate(16, usage()).expect("allocate a");
    let handle_b = b.memory().allocate(16, usage()).expect("allocate b");
    assert_eq!(
        b.memory().upload(&handle_a, 0, &[0u8; 16]),
        Err(ContractError::DeviceMismatch)
    );
    assert_eq!(
        a.memory().upload(&handle_b, 0, &[0u8; 16]),
        Err(ContractError::DeviceMismatch)
    );
    a.destroy();
    b.destroy();
    assert_given_device_is_usable(&given);
}

// DEV-18
/// `Imported` と `ProductIndependent` は別の device で、バッファを互いに渡すと `DeviceMismatch` になる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn imported_and_product_independent_devices_do_not_share() {
    let given = given_device();
    let a = imported(&given);
    let b = product_independent();
    assert_ne!(a.generation(), b.generation());
    let handle_a = a.memory().allocate(16, usage()).expect("allocate a");
    let handle_b = b.memory().allocate(16, usage()).expect("allocate b");
    assert_eq!(
        b.memory().upload(&handle_a, 0, &[0u8; 16]),
        Err(ContractError::DeviceMismatch)
    );
    assert_eq!(
        a.memory().upload(&handle_b, 0, &[0u8; 16]),
        Err(ContractError::DeviceMismatch)
    );
    a.destroy();
    b.destroy();
}
