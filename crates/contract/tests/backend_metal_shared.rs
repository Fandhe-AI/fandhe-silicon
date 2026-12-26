//! Metal の `Shared` の device の共有の試験（TASK-170 のポインタ）。
//!
//! device に触るので `#[ignore]` を付け、`--ignored` を付けたときだけ走る。macOS 以外ではこのファイルは 0 件になる。
//! feature `graphics`・`fault-injection` の試験は、その feature を付けたときだけ入る。

#![cfg(target_os = "macos")]

use std::sync::mpsc;
use std::time::Duration;

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, NativeDeviceHandle, Profile,
};
use fandhe_silicon_core::error::ContractError;
#[cfg(feature = "fault-injection")]
use fandhe_silicon_core::error::DeviceLostReason;
#[cfg(feature = "fault-injection")]
use fandhe_silicon_core::fault::{HookFault, inject};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLCreateSystemDefaultDevice, MTLDevice};

/// 読み戻しを待つ上限。
const LIMIT: Duration = Duration::from_secs(10);

type Given = Retained<ProtocolObject<dyn MTLDevice>>;

fn request(profile: Profile, ownership: DeviceOwnership) -> Box<dyn Device> {
    match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile,
        ownership,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

fn shared(profile: Profile) -> Box<dyn Device> {
    request(profile, DeviceOwnership::Shared)
}

fn product_independent() -> Box<dyn Device> {
    request(Profile::ComputeOnly, DeviceOwnership::ProductIndependent)
}

/// 既定の device の複製を包んで `Imported` で要求する。渡した側の値も返す。
fn imported() -> (Given, Box<dyn Device>) {
    let given: Given = MTLCreateSystemDefaultDevice().expect("the default Metal device");
    let device = request(
        Profile::ComputeOnly,
        DeviceOwnership::Imported {
            native: NativeDeviceHandle::new(given.clone()),
        },
    );
    (given, device)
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

/// 確保して `bytes` を書き、読み戻した値が一致することを確かめる。ハンドルは返す。
fn round_trip(device: &dyn Device, bytes: &[u8]) -> BufferHandle {
    let len = bytes.len() as u64;
    let handle = device.memory().allocate(len, usage()).expect("allocate");
    assert_eq!(device.memory().upload(&handle, 0, bytes), Ok(()));
    assert_eq!(read_back(device, &handle, len), Ok(bytes.to_vec()));
    handle
}

/// 互いのバッファを渡すと `DeviceMismatch` になることを確かめる。
fn assert_mismatch(a: &dyn Device, b: &dyn Device) {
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
}

// DEV-17
/// 同じスレッドの 2 回の `Shared` は同じ device で、片方で書いた値をもう片方で読み戻せる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn two_shared_requests_share_one_device_and_its_buffers() {
    let a = shared(Profile::ComputeOnly);
    let b = shared(Profile::ComputeOnly);
    assert_eq!(a.generation(), b.generation());
    for device in [&a, &b] {
        assert_eq!(device.backend(), BackendKind::Metal);
        assert!(matches!(device.ownership(), DeviceOwnership::Shared));
        assert_eq!(device.diagnostics().backend_name, "metal");
    }
    assert_eq!(a.diagnostics().adapter_name, b.diagnostics().adapter_name);

    let bytes_a: Vec<u8> = (0u8..16)
        .map(|i| i.wrapping_mul(3).wrapping_add(1))
        .collect();
    let handle_a = round_trip(a.as_ref(), &bytes_a);
    assert_eq!(read_back(b.as_ref(), &handle_a, 16), Ok(bytes_a));

    let bytes_b: Vec<u8> = (0u8..16)
        .map(|i| i.wrapping_mul(7).wrapping_add(2))
        .collect();
    let handle_b = round_trip(b.as_ref(), &bytes_b);
    assert_eq!(read_back(a.as_ref(), &handle_b, 16), Ok(bytes_b));

    a.memory().free(handle_a);
    b.memory().free(handle_b);
    a.destroy();
    b.destroy();
}

// DEV-17
/// 片方を `Drop` しても残りが使え、全部を落とした後の要求は新しい device になる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_other_shared_device_stays_usable_after_dropping_one() {
    let a = shared(Profile::ComputeOnly);
    let b = shared(Profile::ComputeOnly);
    let generation = a.generation();
    let bytes = [9u8; 16];
    let handle = round_trip(a.as_ref(), &bytes);
    drop(a);
    assert_eq!(read_back(b.as_ref(), &handle, 16), Ok(bytes.to_vec()));
    let fresh = round_trip(b.as_ref(), &[4u8; 16]);
    b.memory().free(fresh);
    b.memory().free(handle);
    drop(b);

    let c = shared(Profile::ComputeOnly);
    assert_ne!(c.generation(), generation);
    let handle = round_trip(c.as_ref(), &[5u8; 16]);
    c.memory().free(handle);
    c.destroy();
}

// DEV-17
/// 片方を `destroy` しても残りが使え、最後の `destroy` の後の要求は新しい device になる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_other_shared_device_stays_usable_after_destroying_one() {
    let a = shared(Profile::ComputeOnly);
    let b = shared(Profile::ComputeOnly);
    let generation = a.generation();
    let bytes = [9u8; 16];
    let handle = round_trip(a.as_ref(), &bytes);
    a.destroy();
    assert_eq!(read_back(b.as_ref(), &handle, 16), Ok(bytes.to_vec()));
    let fresh = round_trip(b.as_ref(), &[4u8; 16]);
    b.memory().free(fresh);
    b.memory().free(handle);
    b.destroy();

    let c = shared(Profile::ComputeOnly);
    assert_ne!(c.generation(), generation);
    let handle = round_trip(c.as_ref(), &[5u8; 16]);
    c.memory().free(handle);
    c.destroy();
}

// DEV-17
/// `Shared` は `ProductIndependent` の device と共有せず、バッファも互いに渡せない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn shared_and_product_independent_devices_do_not_share() {
    let a = shared(Profile::ComputeOnly);
    let independent = product_independent();
    let b = shared(Profile::ComputeOnly);
    assert_ne!(independent.generation(), a.generation());
    assert_eq!(a.generation(), b.generation());
    assert_mismatch(a.as_ref(), independent.as_ref());
    a.destroy();
    b.destroy();
    independent.destroy();
}

// DEV-17
/// `Shared` は `Imported` の device と共有せず、バッファも互いに渡せない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn shared_and_imported_devices_do_not_share() {
    let a = shared(Profile::ComputeOnly);
    let (_given, imported) = imported();
    let b = shared(Profile::ComputeOnly);
    assert_ne!(imported.generation(), a.generation());
    assert_eq!(a.generation(), b.generation());
    assert_mismatch(a.as_ref(), imported.as_ref());
    a.destroy();
    b.destroy();
    imported.destroy();
}

// DEV-17
/// profile が違う `Shared` は別の device で、同じ profile の 2 回目は 1 回目と同じ device になる。
#[cfg(feature = "graphics")]
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn shared_requests_with_different_profiles_get_different_devices() {
    let compute_a = shared(Profile::ComputeOnly);
    let graphics_a = shared(Profile::Graphics);
    let compute_b = shared(Profile::ComputeOnly);
    let graphics_b = shared(Profile::Graphics);
    assert_ne!(compute_a.generation(), graphics_a.generation());
    assert_eq!(compute_a.generation(), compute_b.generation());
    assert_eq!(graphics_a.generation(), graphics_b.generation());
    assert_mismatch(compute_a.as_ref(), graphics_a.as_ref());
    for device in [compute_a, graphics_a, compute_b, graphics_b] {
        device.destroy();
    }
}

// DEV-17
/// 片方のロストは他方にも見え、ロストの後の `Shared` の要求は新しい device を作る。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_loss_on_one_shared_device_reaches_the_other_and_the_next_request_is_new() {
    let a = shared(Profile::ComputeOnly);
    let b = shared(Profile::ComputeOnly);
    assert_eq!(a.generation(), b.generation());
    inject(
        a.fault_hooks(),
        HookFault::DeviceLost(DeviceLostReason::Unknown),
    )
    .expect("loss");
    assert_eq!(
        b.memory().allocate(16, usage()).err(),
        Some(ContractError::DeviceLost {
            generation: b.generation()
        })
    );

    let c = shared(Profile::ComputeOnly);
    assert_ne!(c.generation(), a.generation());
    let handle = round_trip(c.as_ref(), &[6u8; 16]);
    c.memory().free(handle);
    a.destroy();
    b.destroy();
    c.destroy();
}

// TASK-1890 のポインタ。
/// `Shared` の device の `poll_device`・`wait_device` は、もう片方からの投入を数える。
#[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn device_wide_operations_on_one_shared_device_see_the_submissions_of_the_other() {
    use fandhe_silicon_core::error::CompletionStateEx;
    let a = shared(Profile::ComputeOnly);
    let b = shared(Profile::ComputeOnly);
    assert_eq!(b.poll_device(), CompletionStateEx::Complete);
    assert_eq!(b.wait_device(None), Ok(()));
    assert_eq!(inject(a.fault_hooks(), HookFault::ArmGate), Ok(()));
    let encoder = a.queue().create_encoder();
    a.queue().submit(encoder, &[]).expect("submit");
    assert_eq!(b.poll_device(), CompletionStateEx::Pending);
    assert_eq!(
        b.wait_device(Some(Duration::ZERO)),
        Err(ContractError::Timeout)
    );
    assert_eq!(inject(a.fault_hooks(), HookFault::OpenGate), Ok(()));
    assert_eq!(b.wait_device(Some(LIMIT)), Ok(()));
    assert_eq!(b.poll_device(), CompletionStateEx::Complete);
}

// DEV-17
/// 別のスレッドの `Shared` は呼んだスレッドの device と別で、そのスレッドの中では共有される。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_shared_request_on_another_thread_gets_a_different_device() {
    let here = shared(Profile::ComputeOnly);
    let (first, second) = std::thread::spawn(|| {
        let a = shared(Profile::ComputeOnly);
        let b = shared(Profile::ComputeOnly);
        let generations = (a.generation(), b.generation());
        a.destroy();
        b.destroy();
        generations
    })
    .join()
    .expect("the other thread must finish");
    assert_eq!(first, second);
    assert_ne!(first, here.generation());
    here.destroy();
}
