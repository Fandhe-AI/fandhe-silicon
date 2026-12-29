//! `Device::bindings` の既定の本体を、外の crate の device で確かめる（TASK-152 のポインタ）。
//!
//! 中の `StubDevice` は `Some` を返すが、上書きしない device は `None` を返す。

use fandhe_silicon_core::allocator_report::{AllocatorReport, InternalCounters};
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceRequest, Profile,
};
use fandhe_silicon_core::error_scope::ErrorRouter;
use fandhe_silicon_core::execution::CommandQueue;
use fandhe_silicon_core::memory::MemoryOps;
use fandhe_silicon_core::stub_device::StubDevice;

/// 必須の method だけを中の device に委ねる device。
struct Plain(StubDevice);

impl Capabilities for Plain {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.0.query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.0.limits()
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        self.0.query_ex(feature)
    }
}

impl Device for Plain {
    fn errors(&self) -> &ErrorRouter {
        self.0.errors()
    }

    fn internal_counters(&self) -> InternalCounters {
        self.0.internal_counters()
    }

    fn allocator_report(&self) -> AllocatorReport {
        self.0.allocator_report()
    }

    fn backend(&self) -> BackendKind {
        self.0.backend()
    }

    fn ownership(&self) -> &DeviceOwnership {
        self.0.ownership()
    }

    fn generation(&self) -> u64 {
        self.0.generation()
    }

    fn memory(&self) -> &dyn MemoryOps {
        self.0.memory()
    }

    fn queue(&self) -> &dyn CommandQueue {
        self.0.queue()
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        self.0.diagnostics()
    }
}

#[test]
fn bindings_defaults_to_none() {
    let inner = StubDevice::new(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    });
    assert!(inner.bindings().is_some());
    assert!(Plain(inner).bindings().is_none());
}
