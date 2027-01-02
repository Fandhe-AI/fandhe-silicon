//! 検証の層を通しても、ロストの通知先の登録が中の device の口へ届くことを確かめる（TASK-2397）。
//!
//! feature `api-validation` の下だけ。ロストは `FaultStub` の模擬で、device には触らない。
#![cfg(all(
    feature = "api-validation",
    feature = "test-support",
    feature = "fault-injection"
))]

use std::rc::Rc;
use std::sync::{Arc, Mutex};

use fandhe_silicon_core::allocator_report::{AllocatorReport, InternalCounters};
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceRequest, Profile,
};
use fandhe_silicon_core::device_lost::DeviceLostNotify;
use fandhe_silicon_core::error::DeviceLostReason;
use fandhe_silicon_core::error_scope::ErrorRouter;
use fandhe_silicon_core::execution::CommandQueue;
use fandhe_silicon_core::fault::FaultHooks;
use fandhe_silicon_core::fault::stub::FaultStub;
use fandhe_silicon_core::memory::MemoryOps;
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_core::validation_layer::ValidationLayer;

/// 契約の操作を `StubDevice` へ渡し、通知の口に `FaultStub` を返す device。
struct LostDevice {
    inner: StubDevice,
    stub: Rc<FaultStub>,
}

impl Capabilities for LostDevice {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.inner.query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.inner.limits()
    }
}

impl Device for LostDevice {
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

    fn errors(&self) -> &ErrorRouter {
        self.inner.errors()
    }

    fn internal_counters(&self) -> InternalCounters {
        self.inner.internal_counters()
    }

    fn allocator_report(&self) -> AllocatorReport {
        self.inner.allocator_report()
    }

    fn lost_notify(&self) -> Option<&dyn DeviceLostNotify> {
        Some(&*self.stub)
    }
}

#[test]
fn the_validation_layer_passes_the_port_of_the_inner_device() {
    let stub = Rc::new(FaultStub::new());
    let layer = ValidationLayer::new(Box::new(LostDevice {
        inner: StubDevice::new(DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::Shared,
        }),
        stub: Rc::clone(&stub),
    }));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&seen);
    layer
        .lost_notify()
        .expect("lost_notify")
        .set_lost_callback(Box::new(move |reason| record.lock().unwrap().push(reason)));
    stub.simulate_device_lost(DeviceLostReason::Unknown)
        .unwrap();
    assert_eq!(*seen.lock().unwrap(), vec![DeviceLostReason::Unknown]);
}
