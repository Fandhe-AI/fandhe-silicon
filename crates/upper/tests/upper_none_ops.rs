//! 上の層の操作の口の戻り値と、device への呼び出しの統合テスト（TASK-2389）。
//!
//! `OpsDevice` は `backend()`・`compute()`・`graphics()` の呼び出しを記録し、
//! ほかの必須の method は panic する。

use std::cell::RefCell;

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{CommandQueue, ComputeOps};
#[cfg(feature = "graphics")]
use fandhe_silicon_core::graphics::GraphicsOps;
use fandhe_silicon_core::memory::MemoryOps;
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_upper::UpperDevice;

const BACKENDS: [BackendKind; 5] = [
    BackendKind::Metal,
    BackendKind::Vulkan,
    BackendKind::Cuda,
    BackendKind::Dx12Compute,
    BackendKind::Gl,
];

/// 口ごとに、持つ場合だけ `StubDevice` の操作を返す device。
struct OpsDevice {
    backend: BackendKind,
    compute: Option<StubDevice>,
    #[cfg(feature = "graphics")]
    graphics: Option<StubDevice>,
    calls: RefCell<Vec<&'static str>>,
}

impl OpsDevice {
    /// どちらの口も持たない device。
    fn none(backend: BackendKind) -> Self {
        Self {
            backend,
            compute: None,
            #[cfg(feature = "graphics")]
            graphics: None,
            calls: RefCell::default(),
        }
    }

    fn record(&self, name: &'static str) {
        self.calls.borrow_mut().push(name);
    }

    /// これまでの呼び出しを取り出して空にする。
    fn take_calls(&self) -> Vec<&'static str> {
        self.calls.take()
    }
}

impl Capabilities for OpsDevice {
    fn query(&self, _feature: FeatureId) -> CapabilityLevel {
        unreachable!()
    }

    fn limits(&self) -> &LimitsTable {
        unreachable!()
    }
}

impl Device for OpsDevice {
    fn backend(&self) -> BackendKind {
        self.record("backend");
        self.backend
    }

    fn compute(&self) -> Option<&dyn ComputeOps> {
        self.record("compute");
        self.compute.as_ref().and_then(|d| d.compute())
    }

    #[cfg(feature = "graphics")]
    fn graphics(&self) -> Option<&dyn GraphicsOps> {
        self.record("graphics");
        self.graphics.as_ref().and_then(|d| d.graphics())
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
        let dev = OpsDevice::none(backend);
        assert_eq!(
            UpperDevice::new(&dev).compute_ops().err(),
            Some(ContractError::Unsupported {
                op: "compute_ops",
                backend,
            })
        );
        assert_eq!(dev.take_calls(), ["compute", "backend"]);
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

#[test]
fn compute_ops_of_a_device_with_compute_only_asks_for_compute() {
    let dev = OpsDevice {
        compute: Some(stub(Profile::ComputeOnly)),
        ..OpsDevice::none(BackendKind::Metal)
    };
    let ops = UpperDevice::new(&dev).compute_ops().expect("compute");
    assert_eq!(dev.take_calls(), ["compute"]);
    let inner = dev.compute.as_ref().and_then(|d| d.compute());
    assert!(std::ptr::addr_eq(ops, inner.expect("stub compute")));
}

#[test]
fn cpu_only_device_has_no_operations() {
    let dev = stub(Profile::CpuOnly);
    let upper = UpperDevice::new(&dev);
    assert_eq!(
        upper.compute_ops().err(),
        Some(ContractError::Unsupported {
            op: "compute_ops",
            backend: BackendKind::Metal,
        })
    );
    #[cfg(feature = "graphics")]
    assert_eq!(
        upper.graphics_ops().err(),
        Some(ContractError::Unsupported {
            op: "graphics_ops",
            backend: BackendKind::Metal,
        })
    );
}

#[cfg(feature = "graphics")]
#[test]
fn graphics_ops_without_graphics_is_unsupported_and_calls_nothing_else() {
    for backend in BACKENDS {
        let dev = OpsDevice::none(backend);
        assert_eq!(
            UpperDevice::new(&dev).graphics_ops().err(),
            Some(ContractError::Unsupported {
                op: "graphics_ops",
                backend,
            })
        );
        assert_eq!(dev.take_calls(), ["graphics", "backend"]);
    }
}

#[cfg(feature = "graphics")]
#[test]
fn compute_only_device_has_compute_ops_but_no_graphics_ops() {
    let dev = stub(Profile::ComputeOnly);
    let upper = UpperDevice::new(&dev);
    assert!(upper.compute_ops().is_ok());
    assert_eq!(
        upper.graphics_ops().err(),
        Some(ContractError::Unsupported {
            op: "graphics_ops",
            backend: BackendKind::Metal,
        })
    );
}

#[cfg(feature = "graphics")]
#[test]
fn graphics_ops_returns_the_operations_of_the_device() {
    let dev = stub(Profile::Graphics);
    // `UpperDevice` の一時値が消えた後も使える。
    let ops = UpperDevice::new(&dev).graphics_ops().ok();
    let expected = dev.graphics().expect("stub graphics");
    assert!(ops.is_some_and(|ops| std::ptr::addr_eq(ops, expected)));
}

#[cfg(feature = "graphics")]
#[test]
fn graphics_ops_of_a_device_with_graphics_only_asks_for_graphics() {
    let dev = OpsDevice {
        graphics: Some(stub(Profile::Graphics)),
        ..OpsDevice::none(BackendKind::Metal)
    };
    let ops = UpperDevice::new(&dev).graphics_ops().ok();
    assert_eq!(dev.take_calls(), ["graphics"]);
    let inner = dev.graphics.as_ref().and_then(|d| d.graphics());
    let inner = inner.expect("stub graphics");
    assert!(ops.is_some_and(|ops| std::ptr::addr_eq(ops, inner)));
}

#[cfg(feature = "graphics")]
#[test]
fn graphics_only_device_has_no_compute_ops() {
    let dev = OpsDevice {
        graphics: Some(stub(Profile::Graphics)),
        ..OpsDevice::none(BackendKind::Metal)
    };
    let upper = UpperDevice::new(&dev);
    assert_eq!(
        upper.compute_ops().err(),
        Some(ContractError::Unsupported {
            op: "compute_ops",
            backend: BackendKind::Metal,
        })
    );
    assert!(upper.graphics_ops().is_ok());
}
