//! 利用者が実装した device を上の層へ渡せることと、具体型へ戻せることの統合テスト（TASK-2929）。
//!
//! 利用者の型は `StubDevice` を包んで委譲するだけで、このファイルの中にだけある。公開のパスだけを使う。

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceRequest, Profile, as_custom,
};
use fandhe_silicon_core::execution::CommandQueue;
use fandhe_silicon_core::memory::{BufferUsage, MemoryOps};
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_upper::{Buffer, UpperDevice};

/// `StubDevice` へ委譲する利用者の device。
struct MyDevice {
    inner: StubDevice,
}

impl MyDevice {
    fn new() -> Self {
        Self {
            inner: StubDevice::new(DeviceRequest {
                backend: BackendKind::Metal,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::ProductIndependent,
            }),
        }
    }
}

impl Capabilities for MyDevice {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.inner.query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.inner.limits()
    }
}

impl Device for MyDevice {
    fn errors(&self) -> &fandhe_silicon_core::error_scope::ErrorRouter {
        self.inner.errors()
    }

    fn internal_counters(&self) -> fandhe_silicon_core::allocator_report::InternalCounters {
        self.inner.internal_counters()
    }

    fn allocator_report(&self) -> fandhe_silicon_core::allocator_report::AllocatorReport {
        self.inner.allocator_report()
    }

    fn backend(&self) -> BackendKind {
        self.inner.backend()
    }

    fn ownership(&self) -> &DeviceOwnership {
        self.inner.ownership()
    }

    fn generation(&self) -> u64 {
        self.inner.generation()
    }

    fn memory(&self) -> &dyn MemoryOps {
        self.inner.memory()
    }

    fn queue(&self) -> &dyn CommandQueue {
        self.inner.queue()
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        self.inner.diagnostics()
    }
}

#[test]
fn custom_device_is_accepted_by_the_upper_layer() {
    let dev = MyDevice::new();
    let queue = UpperDevice::new(&dev).queue();
    let buffer = queue
        .create_command_encoder()
        .begin_compute_pass()
        .end()
        .finish();
    queue.submit(buffer).expect("submit");
}

#[test]
fn buffer_from_the_custom_device_can_be_wrapped() {
    let dev = MyDevice::new();
    let handle = dev
        .memory()
        .allocate(64, BufferUsage::STORAGE)
        .expect("allocate");
    let buffer = Buffer::from_handle(handle);
    assert_eq!(buffer.handle().size(), 64);
}

#[test]
fn custom_device_is_returned_as_its_own_type_only() {
    let dev = MyDevice::new();
    assert!(as_custom::<MyDevice>(&dev).is_some());
    assert!(as_custom::<StubDevice>(&dev).is_none());
}

#[cfg(feature = "native-blocking-wait")]
#[test]
fn wait_blocking_passes_through_the_custom_device() {
    let dev = MyDevice::new();
    let upper = UpperDevice::new(&dev);
    let queue = upper.queue();
    let id = queue
        .submit(queue.create_command_encoder().finish())
        .expect("submit");
    queue.wait_blocking(id, None).expect("wait");
}
