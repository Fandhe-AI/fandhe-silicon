//! 操作の口を持たない device に対する上の層の戻り値の統合テスト（TASK-2389）。
//!
//! `NoOpsDevice` は `backend()` のほかの必須の method が panic するので、ほかの操作を呼べば試験が落ちる。

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::CommandQueue;
use fandhe_silicon_core::memory::MemoryOps;
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_upper::UpperDevice;

const BACKENDS: [BackendKind; 3] = [BackendKind::Metal, BackendKind::Vulkan, BackendKind::Cuda];

/// compute と描画の口を契約の既定（`None`）のままにする device。
struct NoOpsDevice(BackendKind);

impl Capabilities for NoOpsDevice {
    fn query(&self, _feature: FeatureId) -> CapabilityLevel {
        unreachable!()
    }

    fn limits(&self) -> &LimitsTable {
        unreachable!()
    }
}

impl Device for NoOpsDevice {
    fn backend(&self) -> BackendKind {
        self.0
    }

    fn errors(&self) -> &fandhe_silicon_core::error_scope::ErrorRouter {
        unreachable!()
    }

    fn internal_counters(&self) -> fandhe_silicon_core::allocator_report::InternalCounters {
        unreachable!()
    }

    fn allocator_report(&self) -> fandhe_silicon_core::allocator_report::AllocatorReport {
        unreachable!()
    }

    fn ownership(&self) -> &DeviceOwnership {
        unreachable!()
    }

    fn generation(&self) -> u64 {
        unreachable!()
    }

    fn memory(&self) -> &dyn MemoryOps {
        unreachable!()
    }

    fn queue(&self) -> &dyn CommandQueue {
        unreachable!()
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        unreachable!()
    }
}

fn stub(profile: Profile) -> StubDevice {
    StubDevice::new(DeviceRequest {
        backend: BackendKind::Metal,
        profile,
        ownership: DeviceOwnership::ProductIndependent,
    })
}

#[test]
fn compute_ops_without_compute_is_unsupported_and_calls_nothing_else() {
    for backend in BACKENDS {
        let dev = NoOpsDevice(backend);
        assert_eq!(
            UpperDevice::new(&dev).compute_ops().err(),
            Some(ContractError::Unsupported {
                op: "compute_ops",
                backend,
            })
        );
    }
}

#[test]
fn compute_ops_returns_the_operations_of_the_device() {
    let dev = stub(Profile::ComputeOnly);
    // `UpperDevice` の一時値が消えた後も使える。
    let ops = UpperDevice::new(&dev).compute_ops().expect("compute");
    let expected = dev.compute().expect("stub compute");
    assert!(std::ptr::addr_eq(ops, expected));
}
