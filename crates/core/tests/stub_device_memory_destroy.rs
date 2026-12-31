//! 試験用の device のバッファの明示の破棄（TASK-324）。`free` との違いと、包む型の転送を公開のパスだけで確かめる。

mod scoped_device;

use std::sync::{Arc, Mutex};

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MemoryOps};
use fandhe_silicon_core::scoped_device::__backend_scoped;
use fandhe_silicon_core::stub_device::StubDeviceProvider;

use scoped_device::Counted;

fn device() -> Box<dyn Device> {
    StubDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    })
    .expect("device")
}

fn usage() -> BufferUsage {
    BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
}

type Downloaded = Vec<Result<Vec<u8>, ContractError>>;

/// `download_async` を流し、callback が呼ばれた回数と最初の結果を返す。
fn download(mem: &dyn MemoryOps, h: &BufferHandle) -> (usize, Result<Vec<u8>, ContractError>) {
    let slot: Arc<Mutex<Downloaded>> = Arc::default();
    let sink = Arc::clone(&slot);
    mem.download_async(
        h,
        0,
        4,
        Box::new(move |r| sink.lock().expect("lock").push(r)),
    );
    let mut got = slot.lock().expect("lock");
    let count = got.len();
    (count, got.remove(0))
}

/// ハンドルの複製。`BufferHandle` は `Clone` でないので、背後実装向けの口で作り直す。
fn dup(h: &BufferHandle) -> BufferHandle {
    BufferHandle::__backend_new(
        h.__backend_generation(),
        h.__backend_id(),
        h.__backend_device_id(),
        h.size(),
        h.usage(),
    )
}

// MEM-43
#[test]
fn destroy_rejects_later_use_like_free() {
    let d = device();
    let mem = d.memory();
    let freed = mem.allocate(4, usage()).expect("alloc");
    let destroyed = mem.allocate(4, usage()).expect("alloc");
    let freed_copy = dup(&freed);
    let destroyed_copy = dup(&destroyed);
    mem.free(freed);
    mem.destroy(destroyed);
    let after_free = mem.upload(&freed_copy, 0, &[1; 4]).expect_err("rejected");
    let after_destroy = mem
        .upload(&destroyed_copy, 0, &[1; 4])
        .expect_err("rejected");
    assert!(matches!(after_destroy, ContractError::InvalidArgument(_)));
    assert_eq!(
        std::mem::discriminant(&after_free),
        std::mem::discriminant(&after_destroy)
    );
    let (free_calls, free_read) = download(mem, &freed_copy);
    let (destroy_calls, destroy_read) = download(mem, &destroyed_copy);
    assert_eq!((free_calls, destroy_calls), (1, 1));
    assert_eq!(
        std::mem::discriminant(&free_read.expect_err("rejected")),
        std::mem::discriminant(&destroy_read.expect_err("rejected"))
    );
}

// MEM-43
#[test]
fn pending_release_count_after_destroy_matches_free() {
    let d = device();
    let mem = d.memory();
    let freed = mem.allocate(4, usage()).expect("alloc");
    mem.free(freed);
    let after_free = mem.pending_release_count();
    let destroyed = mem.allocate(4, usage()).expect("alloc");
    mem.destroy(destroyed);
    assert_eq!(mem.pending_release_count(), after_free);
}

// MEM-43
#[test]
fn destroy_of_another_devices_handle_leaves_own_buffer() {
    let owner = device();
    let other = device();
    let mem = owner.memory();
    let own = mem.allocate(4, usage()).expect("alloc");
    mem.upload(&own, 0, &[1, 2, 3, 4]).expect("pattern");
    let foreign = other.memory().allocate(4, usage()).expect("alloc");
    mem.destroy(foreign);
    mem.upload(&own, 0, &[5; 4]).expect("still writable");
    let (_, read) = download(mem, &own);
    assert_eq!(read.expect("still readable"), vec![5; 4]);
    let copy = dup(&own);
    mem.destroy(own);
    assert!(matches!(
        mem.upload(&copy, 0, &[1; 4]),
        Err(ContractError::InvalidArgument(_))
    ));
}

// MEM-43
#[test]
fn scoped_destroy_reaches_inner_destroy_once_and_never_free() {
    let (inner, ops, _) = Counted::new(None);
    let scoped = __backend_scoped(Box::new(inner));
    scoped
        .memory()
        .destroy(BufferHandle::__backend_new(1, 1, 1, 4, usage()));
    assert_eq!(*ops.borrow(), vec!["MemoryOps::destroy"]);
    assert_eq!(ops.borrow().iter().filter(|n| **n == "free").count(), 0);
}
