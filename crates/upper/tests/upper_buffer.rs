//! 上の層のバッファの作成と破棄が、下-1 の値と失敗をそのまま受け渡すことの統合テスト（TASK-2391）。

use fandhe_silicon_core::allocator_report::{CoreCounters, ResourceKind};
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_upper::UpperDevice;

fn stub() -> StubDevice {
    StubDevice::new(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    })
}

fn counters(dev: &StubDevice) -> CoreCounters {
    dev.internal_counters().core(ResourceKind::Buffer)
}

#[test]
fn create_buffer_wraps_the_allocated_handle() {
    let dev = stub();
    let buffer = UpperDevice::new(&dev)
        .create_buffer(64, BufferUsage::STORAGE)
        .unwrap();
    assert_eq!(buffer.handle().size(), 64);
    assert_eq!(buffer.handle().usage(), BufferUsage::STORAGE);
    assert_eq!(counters(&dev).created(), 1);
    assert_eq!(counters(&dev).released(), 0);
}

#[test]
fn create_buffer_returns_the_contract_error_as_is() {
    let dev = stub();
    let upper = UpperDevice::new(&dev)
        .create_buffer(u64::MAX, BufferUsage::STORAGE)
        .expect_err("over the limit");
    let direct = dev
        .memory()
        .allocate(u64::MAX, BufferUsage::STORAGE)
        .expect_err("over the limit");
    assert_eq!(upper, direct);
    assert_eq!(counters(&dev).created(), 0);
}

#[test]
fn destroy_releases_the_buffer_and_drop_does_not() {
    let dev = stub();
    let upper = UpperDevice::new(&dev);
    let destroyed = upper.create_buffer(64, BufferUsage::STORAGE).unwrap();

    destroyed.destroy(&upper);
    assert_eq!(counters(&dev).released(), 1);
    assert_eq!(counters(&dev).live(), 0);

    {
        let _dropped = upper.create_buffer(64, BufferUsage::STORAGE).unwrap();
    }
    assert_eq!(counters(&dev).released(), 1);
    assert_eq!(counters(&dev).live(), 1);
}

#[test]
fn destroy_with_another_device_changes_no_count() {
    let owner = stub();
    let other = stub();
    let buffer = UpperDevice::new(&owner)
        .create_buffer(64, BufferUsage::STORAGE)
        .unwrap();

    buffer.destroy(&UpperDevice::new(&other));

    assert_eq!(counters(&owner).created(), 1);
    assert_eq!(counters(&owner).released(), 0);
    assert_eq!(counters(&owner).live(), 1);
    assert_eq!(counters(&other).created(), 0);
    assert_eq!(counters(&other).released(), 0);
    assert_eq!(counters(&other).live(), 0);
}

/// `StubDevice` は `free` と `destroy` の動きが同じなので、呼び出しの記録の行の名前で見分ける。
#[test]
fn destroy_calls_the_contract_destroy_and_not_free() {
    use fandhe_silicon_core::device_descriptor::Trace;
    use fandhe_silicon_core::device_trace::__backend_begin_trace;
    use fandhe_silicon_core::scoped_device::__backend_scoped_with_trace;
    use std::time::{SystemTime, UNIX_EPOCH};

    // 記録の置き場は実行ごとに新しく作る（`target` の中に残る）。
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("upper-buffer-{}-{nanos}", std::process::id()));
    std::fs::create_dir(&dir).expect("create a scratch directory");
    let trace = __backend_begin_trace(&Trace::Directory(dir.clone())).expect("begin");
    let dev = __backend_scoped_with_trace(Box::new(stub()), trace);
    let upper = UpperDevice::new(&*dev);

    upper
        .create_buffer(64, BufferUsage::STORAGE)
        .unwrap()
        .destroy(&upper);

    let text = std::fs::read_to_string(dir.join("fandhe-silicon-trace-1.txt")).expect("read");
    let calls = |name: &str| {
        text.lines()
            .filter(|line| line.split(' ').next() == Some(name))
            .count()
    };
    assert_eq!(calls("memory.destroy"), 1, "{text}");
    assert_eq!(calls("memory.free"), 0, "{text}");
}
