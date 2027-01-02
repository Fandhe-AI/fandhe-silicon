//! `UpperDevice::set_device_lost_callback` が、契約の `lost_notify` の口へ関数を渡すことを確かめる（TASK-2397）。
//!
//! ロストは `FaultStub` の模擬で、実際の故障ではない。device には触らない。

use std::cell::Cell;
use std::sync::{Arc, Mutex};

use fandhe_silicon_core::allocator_report::{AllocatorReport, InternalCounters};
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceRequest, Profile,
};
use fandhe_silicon_core::device_lost::{DeviceLostNotify, LostCallback};
use fandhe_silicon_core::error::{ContractError, DeviceLostReason};
use fandhe_silicon_core::error_scope::ErrorRouter;
use fandhe_silicon_core::execution::CommandQueue;
use fandhe_silicon_core::fault::FaultHooks;
use fandhe_silicon_core::fault::stub::FaultStub;
use fandhe_silicon_core::memory::MemoryOps;
use fandhe_silicon_core::scoped_device::__backend_scoped;
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_upper::UpperDevice;

/// 届いた理由の記録。
type Seen = Arc<Mutex<Vec<(u32, DeviceLostReason)>>>;

/// `tag` を付けて理由を記録する関数。
fn recorder(seen: &Seen, tag: u32) -> LostCallback {
    let seen = Arc::clone(seen);
    Box::new(move |reason| seen.lock().unwrap().push((tag, reason)))
}

/// 数えるものと、通知先を持つ部品。
#[derive(Default)]
struct Port {
    stub: FaultStub,
    registrations: Cell<u32>,
    /// `Device`・`Capabilities` の、`lost_notify` と `backend` のほかの呼び出しの数。
    other_calls: Cell<u32>,
}

impl DeviceLostNotify for Port {
    fn set_lost_callback(&self, callback: LostCallback) {
        self.registrations.set(self.registrations.get() + 1);
        DeviceLostNotify::set_lost_callback(&self.stub, callback);
    }
}

/// 契約の操作を `StubDevice` へ渡し、`has_port` のときだけ通知の口を持つ device。
struct LostDevice {
    inner: StubDevice,
    port: std::rc::Rc<Port>,
    has_port: bool,
}

impl LostDevice {
    fn new(has_port: bool) -> (Self, std::rc::Rc<Port>) {
        let port = std::rc::Rc::new(Port::default());
        let device = Self {
            inner: StubDevice::new(DeviceRequest {
                backend: BackendKind::Vulkan,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::Shared,
            }),
            port: std::rc::Rc::clone(&port),
            has_port,
        };
        (device, port)
    }

    fn other(&self) -> &StubDevice {
        self.port.other_calls.set(self.port.other_calls.get() + 1);
        &self.inner
    }
}

impl Capabilities for LostDevice {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.other().query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.other().limits()
    }
}

impl Device for LostDevice {
    fn backend(&self) -> BackendKind {
        self.inner.backend()
    }

    fn ownership(&self) -> &DeviceOwnership {
        self.other().ownership()
    }

    fn generation(&self) -> u64 {
        self.other().generation()
    }

    fn memory(&self) -> &dyn MemoryOps {
        self.other().memory()
    }

    fn queue(&self) -> &dyn CommandQueue {
        self.other().queue()
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        self.other().diagnostics()
    }

    fn errors(&self) -> &ErrorRouter {
        self.other().errors()
    }

    fn internal_counters(&self) -> InternalCounters {
        self.other().internal_counters()
    }

    fn allocator_report(&self) -> AllocatorReport {
        self.other().allocator_report()
    }

    fn lost_notify(&self) -> Option<&dyn DeviceLostNotify> {
        self.has_port
            .then_some(&*self.port as &dyn DeviceLostNotify)
    }
}

#[test]
fn a_registered_callback_receives_each_reason_once() {
    for reason in [
        DeviceLostReason::Destroyed,
        DeviceLostReason::Unknown,
        DeviceLostReason::ValidationError("v".to_string()),
        DeviceLostReason::Unrecoverable("u".to_string()),
    ] {
        let (device, port) = LostDevice::new(true);
        let seen = Seen::default();
        UpperDevice::new(&device)
            .set_device_lost_callback(recorder(&seen, 1))
            .unwrap();
        assert!(seen.lock().unwrap().is_empty());
        port.stub.simulate_device_lost(reason.clone()).unwrap();
        port.stub.simulate_device_lost(reason.clone()).unwrap();
        assert_eq!(*seen.lock().unwrap(), vec![(1, reason)]);
    }
}

#[test]
fn registration_reaches_the_port_once_and_nothing_else() {
    let (device, port) = LostDevice::new(true);
    let upper = UpperDevice::new(&device);
    upper
        .set_device_lost_callback(recorder(&Seen::default(), 1))
        .unwrap();
    assert_eq!(port.registrations.get(), 1);
    assert_eq!(port.other_calls.get(), 0);
}

#[test]
fn a_later_registration_replaces_and_one_after_the_loss_is_not_called() {
    let (device, port) = LostDevice::new(true);
    let upper = UpperDevice::new(&device);
    let seen = Seen::default();
    upper.set_device_lost_callback(recorder(&seen, 1)).unwrap();
    upper.set_device_lost_callback(recorder(&seen, 2)).unwrap();
    port.stub
        .simulate_device_lost(DeviceLostReason::Unknown)
        .unwrap();
    upper.set_device_lost_callback(recorder(&seen, 3)).unwrap();
    port.stub
        .simulate_device_lost(DeviceLostReason::Unknown)
        .unwrap();
    assert_eq!(*seen.lock().unwrap(), vec![(2, DeviceLostReason::Unknown)]);
    assert_eq!(port.registrations.get(), 3);
}

#[test]
fn a_device_without_the_port_is_unsupported_and_drops_the_callback() {
    let (device, port) = LostDevice::new(false);
    let seen = Seen::default();
    let result = UpperDevice::new(&device).set_device_lost_callback(recorder(&seen, 1));
    assert_eq!(
        result,
        Err(ContractError::Unsupported {
            op: "set_device_lost_callback",
            backend: BackendKind::Vulkan,
        })
    );
    // 関数は保持されずに落ちるので、捕まえた値の持ち主は手元の 1 つに戻る。
    assert_eq!(Arc::strong_count(&seen), 1);
    assert!(seen.lock().unwrap().is_empty());
    assert_eq!(port.registrations.get(), 0);
    assert_eq!(port.other_calls.get(), 0);
}

#[test]
fn a_wrapped_device_still_delivers() {
    let (device, port) = LostDevice::new(true);
    let wrapped = __backend_scoped(Box::new(device));
    let seen = Seen::default();
    UpperDevice::new(&*wrapped)
        .set_device_lost_callback(recorder(&seen, 1))
        .unwrap();
    port.stub
        .simulate_device_lost(DeviceLostReason::Destroyed)
        .unwrap();
    assert_eq!(
        *seen.lock().unwrap(),
        vec![(1, DeviceLostReason::Destroyed)]
    );
}
