//! 上の層の adapter の情報の問合せが、下の層の `info()` を 1 回だけ呼び、返った参照をそのまま返すことの統合テスト（TASK-2390）。

use std::sync::atomic::{AtomicU32, Ordering};

use fandhe_silicon_core::adapter::{AdapterInfo, DeviceType, InfoValue, UnavailableReason};
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
#[cfg(feature = "sync-request")]
use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::device::DeviceRequest;
#[cfg(feature = "sync-request")]
use fandhe_silicon_core::error::ContractError;
#[cfg(feature = "sync-request")]
use fandhe_silicon_core::instance::SyncAdapter;
use fandhe_silicon_core::instance::{Adapter, RequestDeviceCallback};
use fandhe_silicon_upper::UpperAdapter;

/// `info()` だけに答え、呼ばれた回数を数える下の層の adapter。
struct InfoAdapter {
    info: AdapterInfo,
    info_calls: AtomicU32,
}

impl InfoAdapter {
    fn new(info: AdapterInfo) -> Self {
        Self {
            info,
            info_calls: AtomicU32::new(0),
        }
    }
}

impl Capabilities for InfoAdapter {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        unreachable!()
    }

    fn limits(&self) -> &LimitsTable {
        unreachable!()
    }
}

impl Adapter for InfoAdapter {
    fn info(&self) -> &AdapterInfo {
        self.info_calls.fetch_add(1, Ordering::SeqCst);
        &self.info
    }

    fn request_device_then(&self, _: DeviceRequest, _: RequestDeviceCallback) {
        unreachable!()
    }
}

#[cfg(feature = "sync-request")]
impl SyncAdapter for InfoAdapter {
    fn request_device(&self, _: DeviceRequest) -> Result<Box<dyn Device>, ContractError> {
        unreachable!()
    }
}

#[test]
fn info_calls_the_adapter_once_and_returns_the_same_reference() {
    let lower = InfoAdapter::new(AdapterInfo::new(
        BackendKind::Vulkan,
        DeviceType::VirtualGpu,
    ));
    // 包んだ値を捨てた後も借用が使える。
    let info = UpperAdapter::new(&lower).info();
    assert_eq!(lower.info_calls.load(Ordering::SeqCst), 1);
    assert!(std::ptr::eq(info, &lower.info));
}

#[test]
fn info_keeps_the_fields_without_a_source_unavailable() {
    const NONE: UnavailableReason = UnavailableReason::NoSource;
    let lower = InfoAdapter::new(AdapterInfo::new(
        BackendKind::Vulkan,
        DeviceType::VirtualGpu,
    ));
    let info = UpperAdapter::new(&lower).info();
    assert_eq!(info.backend, BackendKind::Vulkan);
    assert_eq!(info.device_type, DeviceType::VirtualGpu);
    assert_eq!(info.name, InfoValue::Unavailable(NONE));
    assert_eq!(info.vendor, InfoValue::Unavailable(NONE));
    assert_eq!(info.device, InfoValue::Unavailable(NONE));
    assert_eq!(info.device_pci_bus_id, InfoValue::Unavailable(NONE));
    assert_eq!(info.driver, InfoValue::Unavailable(NONE));
    assert_eq!(info.driver_info, InfoValue::Unavailable(NONE));
    assert_eq!(info.subgroup_min_size, InfoValue::Unavailable(NONE));
    assert_eq!(info.subgroup_max_size, InfoValue::Unavailable(NONE));
    assert_eq!(info.transient_saves_memory, InfoValue::Unavailable(NONE));
}

#[test]
fn boxed_adapter_can_be_wrapped() {
    let boxed: Box<dyn Adapter> = Box::new(InfoAdapter::new(AdapterInfo::new(
        BackendKind::Vulkan,
        DeviceType::VirtualGpu,
    )));
    assert_eq!(
        UpperAdapter::new(&*boxed).info().backend,
        BackendKind::Vulkan
    );
}

#[cfg(feature = "sync-request")]
#[test]
fn sync_adapter_can_be_wrapped() {
    let boxed: Box<dyn SyncAdapter> = Box::new(InfoAdapter::new(AdapterInfo::new(
        BackendKind::Vulkan,
        DeviceType::VirtualGpu,
    )));
    assert_eq!(
        UpperAdapter::new(&*boxed).info().backend,
        BackendKind::Vulkan
    );
}
