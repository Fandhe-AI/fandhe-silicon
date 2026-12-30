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
