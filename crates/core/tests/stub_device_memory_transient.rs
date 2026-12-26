//! 一時資源の確保 `MemoryOps::allocate_transient`（TASK-326 のポインタ）を、試験用の device で公開のパスだけで確かめる。

use std::sync::{Arc, Mutex};

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MemoryOps};
use fandhe_silicon_core::stub_device::StubDeviceProvider;

fn device() -> Box<dyn Device> {
    StubDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    })
    .expect("device")
}

fn usage() -> BufferUsage {
    BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
}

fn read(memory: &dyn MemoryOps, buffer: &BufferHandle) -> Vec<u8> {
    let slot: Arc<Mutex<Option<Vec<u8>>>> = Arc::default();
    let sink = Arc::clone(&slot);
    let store = move |r: Result<Vec<u8>, ContractError>| *sink.lock().unwrap() = Some(r.unwrap());
    memory.download_async(buffer, 0, buffer.size(), Box::new(store));
    slot.lock().unwrap().take().expect("called")
}

/// 生きている 2 つは別のメモリで、ふつうのバッファと同じ操作で読み書きできる。
#[test]
fn live_transients_do_not_share_contents() {
    let device = device();
    let memory = device.memory();
    let first = memory.allocate_transient(8, usage()).expect("first");
    let second = memory.allocate_transient(8, usage()).expect("second");
    let plain = memory.allocate(8, usage()).expect("plain");
    assert_eq!((first.size(), first.usage()), (8, usage()));
    memory.upload(&first, 0, &[0xAA; 8]).expect("upload");
    assert_eq!(read(memory, &first), [0xAA; 8]);
    assert_eq!(read(memory, &second), [0; 8]);
    assert_eq!(read(memory, &plain), [0; 8]);
}

/// `free` と `destroy` のどちらで手放しても、次の一時資源は全バイトが 0。
#[test]
fn a_later_transient_reads_zero() {
    type Release = fn(&dyn MemoryOps, BufferHandle);
    let releases: [Release; 2] = [|m, b| m.free(b), |m, b| m.destroy(b)];
    let device = device();
    let memory = device.memory();
    for release in releases {
        let first = memory.allocate_transient(16, usage()).expect("first");
        memory.upload(&first, 0, &[0x5A; 16]).expect("upload");
        release(memory, first);
        let next = memory.allocate_transient(16, usage()).expect("next");
        assert_eq!(read(memory, &next), [0; 16]);
        release(memory, next);
    }
}

/// 拒み方は `allocate` と同じ。
#[test]
fn rejections_match_allocate() {
    let device = device();
    let memory = device.memory();
    let over = device.limits().max_buffer_bytes + 1;
    let transient = memory.allocate_transient(over, usage());
    assert!(matches!(transient, Err(ContractError::InvalidArgument(_))));
    let plain = memory.allocate(over, usage());
    assert_eq!(transient.err(), plain.err());
}
