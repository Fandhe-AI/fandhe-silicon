//! Vulkan の device で、表に無い識別子・偽造・解放の後・世代違い・別の device のバッファのハンドルを
//! `upload`・`download_blocking`・`free` に渡す試験（TASK-330 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付ける。どの試験も本体を別のスレッドで流し、上限の時間で打ち切る。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MemoryOps};
use std::sync::mpsc;
use std::time::Duration;

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// 確保の長さ。
const LEN: u64 = 16;

/// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
fn within(body: impl FnOnce() + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        body();
        let _ = sender.send(());
    });
    match receiver.recv_timeout(LIMIT) {
        Ok(()) => {
            let _ = handle.join();
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            if let Err(payload) = handle.join() {
                std::panic::resume_unwind(payload);
            }
            panic!("the test body ended without reporting");
        }
        Err(mpsc::RecvTimeoutError::Timeout) => {
            panic!("the test body did not end within {LIMIT:?}")
        }
    }
}

fn new_device() -> Box<dyn Device> {
    match VulkanDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Vulkan,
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

fn allocate(memory: &dyn MemoryOps) -> BufferHandle {
    match memory.allocate(LEN, usage()) {
        Ok(h) => h,
        Err(e) => panic!("allocate failed: {e:?}"),
    }
}

fn write(memory: &dyn MemoryOps, handle: &BufferHandle, byte: u8) {
    if let Err(e) = memory.upload(handle, 0, &[byte; LEN as usize]) {
        panic!("upload failed: {e:?}");
    }
}

fn read(memory: &dyn MemoryOps, handle: &BufferHandle) -> Vec<u8> {
    match memory.download_blocking(handle, 0, LEN) {
        Ok(bytes) => bytes,
        Err(e) => panic!("download_blocking failed: {e:?}"),
    }
}

/// `handle` の世代・識別子・device の識別子を差し替えた写しを返す。
fn forged(handle: &BufferHandle, generation: u64, id: u64, device_id: u64) -> BufferHandle {
    BufferHandle::__backend_new(generation, id, device_id, handle.size(), handle.usage())
}

/// `handle` の写しを返す。
fn copy_of(handle: &BufferHandle) -> BufferHandle {
    forged(
        handle,
        handle.__backend_generation(),
        handle.__backend_id(),
        handle.__backend_device_id(),
    )
}

/// 自 device の識別子のまま、表に無い識別子（0 と `u64::MAX`）・解放の後の写し・世代違いにしたハンドルを返す。
fn own_device_forgeries(
    memory: &dyn MemoryOps,
    own: &BufferHandle,
) -> Vec<(&'static str, BufferHandle)> {
    let freed = allocate(memory);
    let freed_copy = copy_of(&freed);
    memory.free(freed);
    let generation = own.__backend_generation();
    let device_id = own.__backend_device_id();
    vec![
        ("id 0", forged(own, generation, 0, device_id)),
        ("id u64::MAX", forged(own, generation, u64::MAX, device_id)),
        ("freed", freed_copy),
        (
            "other generation",
            forged(own, generation + 1, own.__backend_id(), device_id),
        ),
    ]
}

/// どの device のものでもない device の識別子にしたハンドルを返す。
fn foreign_device(own: &BufferHandle) -> BufferHandle {
    forged(
        own,
        own.__backend_generation(),
        own.__backend_id(),
        own.__backend_device_id() ^ u64::MAX,
    )
}

// MEM-79
/// 表に無い識別子・解放の後・世代違いのハンドルは 2 つの口で `InvalidArgument`、どの device のものでもない
/// 識別子は `DeviceMismatch` で拒まれ、自 device のバッファの中身は変わらない。
#[test]
#[ignore = "requires a Vulkan device"]
fn unknown_or_forged_handles_are_rejected_by_upload_and_download_blocking() {
    within(|| {
        let device = new_device();
        let memory = device.memory();
        let own = allocate(memory);
        write(memory, &own, 0x5A);
        for (what, handle) in own_device_forgeries(memory, &own) {
            assert!(
                matches!(
                    memory.upload(&handle, 0, &[0xFF; LEN as usize]),
                    Err(ContractError::InvalidArgument(_))
                ),
                "upload {what}"
            );
            assert!(
                matches!(
                    memory.download_blocking(&handle, 0, LEN),
                    Err(ContractError::InvalidArgument(_))
                ),
                "download_blocking {what}"
            );
        }
        let foreign = foreign_device(&own);
        assert_eq!(
            memory.upload(&foreign, 0, &[0xFF; LEN as usize]),
            Err(ContractError::DeviceMismatch)
        );
        assert_eq!(
            memory.download_blocking(&foreign, 0, LEN),
            Err(ContractError::DeviceMismatch)
        );
        assert_eq!(read(memory, &own), vec![0x5A; LEN as usize]);
        memory.free(own);
    });
}

// MEM-80
/// 2 つの device の最初のバッファは識別子が同じで、別の device のハンドルの `upload`・`download_blocking` は
/// どちらの向きでも `DeviceMismatch` で拒まれ、どちらの device のバッファの中身も変わらない。
#[test]
#[ignore = "requires a Vulkan device"]
fn two_devices_do_not_accept_each_others_buffers() {
    within(|| {
        let a = new_device();
        let b = new_device();
        let on_a = allocate(a.memory());
        let on_b = allocate(b.memory());
        assert_eq!(on_a.__backend_id(), on_b.__backend_id());
        assert_ne!(on_a.__backend_device_id(), on_b.__backend_device_id());
        write(a.memory(), &on_a, 0xA1);
        write(b.memory(), &on_b, 0xB2);
        for (memory, foreign) in [(b.memory(), &on_a), (a.memory(), &on_b)] {
            assert_eq!(
                memory.upload(foreign, 0, &[0xFF; LEN as usize]),
                Err(ContractError::DeviceMismatch)
            );
            assert_eq!(
                memory.download_blocking(foreign, 0, LEN),
                Err(ContractError::DeviceMismatch)
            );
        }
        assert_eq!(read(a.memory(), &on_a), vec![0xA1; LEN as usize]);
        assert_eq!(read(b.memory(), &on_b), vec![0xB2; LEN as usize]);
        a.memory().free(on_a);
        b.memory().free(on_b);
    });
}

// MEM-16
/// 表に無い識別子・解放の後・世代違い・どの device のものでもないハンドルを `free` に渡しても何も起きず、
/// 自 device の 2 つのバッファは中身を保ち、その後の `upload`・`download_blocking` も通る。
#[test]
#[ignore = "requires a Vulkan device"]
fn freeing_unknown_or_forged_handles_is_ignored_and_keeps_own_buffers() {
    within(|| {
        let device = new_device();
        let memory = device.memory();
        let first = allocate(memory);
        let second = allocate(memory);
        write(memory, &first, 0x11);
        write(memory, &second, 0x22);
        let mut handles = own_device_forgeries(memory, &first);
        handles.push(("foreign device", foreign_device(&first)));
        for (_, handle) in handles {
            memory.free(handle);
        }
        assert_eq!(read(memory, &first), vec![0x11; LEN as usize]);
        assert_eq!(read(memory, &second), vec![0x22; LEN as usize]);
        write(memory, &first, 0x33);
        write(memory, &second, 0x44);
        assert_eq!(read(memory, &first), vec![0x33; LEN as usize]);
        assert_eq!(read(memory, &second), vec![0x44; LEN as usize]);
        memory.free(first);
        memory.free(second);
    });
}

/// 別の device のハンドルを `free` に渡しても、自 device の同じ識別子のバッファは中身を保ち、
/// 払い出し元の device のバッファもそのまま読める。
#[test]
#[ignore = "requires a Vulkan device"]
fn freeing_another_devices_handle_keeps_the_buffer_with_the_same_id() {
    within(|| {
        let a = new_device();
        let b = new_device();
        let on_a = allocate(a.memory());
        let on_b = allocate(b.memory());
        assert_eq!(on_a.__backend_id(), on_b.__backend_id());
        write(a.memory(), &on_a, 0xA1);
        write(b.memory(), &on_b, 0xB2);
        b.memory().free(copy_of(&on_a));
        assert_eq!(read(b.memory(), &on_b), vec![0xB2; LEN as usize]);
        assert_eq!(read(a.memory(), &on_a), vec![0xA1; LEN as usize]);
        a.memory().free(on_a);
        b.memory().free(on_b);
    });
}
