//! Metal の背後実装の custom の口を、公開の口だけから呼ぶ契約テスト（TASK-2929 のポインタ）。
//!
//! device に触る試験は `#[ignore]` を付け、`--ignored` を付けたときだけ走る。
//! macOS 以外ではこのファイルは 0 件になる。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::{
    API_DEVICE_AS_CUSTOM, API_DEVICE_FROM_CUSTOM, API_INSTANCE_FROM_CORE, BackendKind,
    CORE_PORT_UNSUPPORTED, CUSTOM_PORT_AVAILABLE, Capabilities, CapabilityLevel, CapabilityQuery,
    FeatureId, KeyList, LimitsTable,
};
use fandhe_silicon_core::capability_rule::check_custom_ports;
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceProvider, DeviceRequest, Profile, as_custom,
};
use fandhe_silicon_core::execution::CommandQueue;
use fandhe_silicon_core::memory::MemoryOps;
use fandhe_silicon_core::scoped_device::__backend_unscoped;
use fandhe_silicon_core::stub_device::StubDevice;

const REQUEST: DeviceRequest = DeviceRequest {
    backend: BackendKind::Metal,
    profile: Profile::ComputeOnly,
    ownership: DeviceOwnership::ProductIndependent,
};

const ROWS: [(FeatureId, CapabilityQuery); 3] = [
    (API_DEVICE_AS_CUSTOM, CUSTOM_PORT_AVAILABLE),
    (API_DEVICE_FROM_CUSTOM, CUSTOM_PORT_AVAILABLE),
    (API_INSTANCE_FROM_CORE, CORE_PORT_UNSUPPORTED),
];

const LISTS: [KeyList; 4] = [
    KeyList::Features,
    KeyList::Downlevel,
    KeyList::Limits,
    KeyList::TextureFormats,
];

fn new_device() -> Box<dyn Device> {
    MetalDeviceProvider::request(REQUEST).expect("request")
}

/// 利用者が実装した device。内側の device へ委ねる。
struct UserDevice(Box<dyn Device>);

impl Capabilities for UserDevice {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.0.query(feature)
    }
    fn limits(&self) -> &LimitsTable {
        self.0.limits()
    }
}

impl Device for UserDevice {
    fn errors(&self) -> &fandhe_silicon_core::error_scope::ErrorRouter {
        self.0.errors()
    }

    fn internal_counters(&self) -> fandhe_silicon_core::allocator_report::InternalCounters {
        self.0.internal_counters()
    }

    fn allocator_report(&self) -> fandhe_silicon_core::allocator_report::AllocatorReport {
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

fn user_device() -> UserDevice {
    UserDevice(Box::new(StubDevice::new(REQUEST)))
}

// TASK-2929 のポインタ。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn custom_ports_return_the_fixed_value_over_the_public_api() {
    let device = new_device();
    for (key, expected) in ROWS {
        assert_eq!(device.query_ex(key), expected, "{key:?}");
        assert_eq!(device.query(key), expected.level, "{key:?}");
    }
    assert!(check_custom_ports(device.as_ref()).is_ok());
}

// TASK-2929 のポインタ。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn metal_device_does_not_return_to_a_user_type() {
    let device = new_device();
    assert!(as_custom::<UserDevice>(&*device).is_none());
    assert!(as_custom::<UserDevice>(__backend_unscoped(&*device)).is_none());
    assert!(as_custom::<StubDevice>(&*device).is_none());
    assert!(as_custom::<StubDevice>(__backend_unscoped(&*device)).is_none());
}

// TASK-2929 のポインタ。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_user_device_returns_to_its_own_type() {
    let metal = new_device();
    assert!(as_custom::<UserDevice>(&*metal).is_none());
    assert!(as_custom::<UserDevice>(__backend_unscoped(&*metal)).is_none());

    let boxed: Box<dyn Device> = Box::new(user_device());
    assert!(as_custom::<UserDevice>(&*boxed).is_some());
    assert!(as_custom::<StubDevice>(&*boxed).is_none());
}

// TASK-2929 のポインタ。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn custom_ports_are_absent_from_every_query_list() {
    let device = new_device();
    for list in LISTS {
        for (key, _) in device.query_list(list) {
            assert!(
                !ROWS.iter().any(|(row, _)| *row == key),
                "{key:?} appears in {list:?}"
            );
        }
    }
}
