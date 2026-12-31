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
fn info_keeps_known_values_as_is() {
    let mut expected = AdapterInfo::new(BackendKind::Cuda, DeviceType::DiscreteGpu);
    expected.name = InfoValue::Known(" Example (1.2.3) ".into());
    expected.vendor = InfoValue::Known(1);
    expected.device = InfoValue::Known(0);
    expected.device_pci_bus_id = InfoValue::Known("0000:01:00.0".into());
    expected.driver = InfoValue::Known(String::new());
    expected.driver_info = InfoValue::Known("2".into());
    expected.subgroup_min_size = InfoValue::Known(3);
    expected.subgroup_max_size = InfoValue::Known(4);
    expected.transient_saves_memory = InfoValue::Known(false);

    let lower = InfoAdapter::new(expected.clone());
    assert_eq!(*UpperAdapter::new(&lower).info(), expected);
}

#[test]
fn info_keeps_the_reason_a_value_is_missing() {
    fn failed<T>(op: &'static str) -> InfoValue<T> {
        InfoValue::ReadFailed {
            op,
            detail: format!("{op}: code 3"),
        }
    }
    const HIDDEN: UnavailableReason = UnavailableReason::NotExposed;

    let mut unexposed = AdapterInfo::new(BackendKind::Metal, DeviceType::IntegratedGpu);
    unexposed.name = InfoValue::Unavailable(HIDDEN);
    unexposed.vendor = InfoValue::Unavailable(HIDDEN);
    unexposed.device = InfoValue::Unavailable(HIDDEN);
    unexposed.device_pci_bus_id = InfoValue::Unavailable(HIDDEN);
    unexposed.driver = InfoValue::Unavailable(HIDDEN);
    unexposed.driver_info = InfoValue::Unavailable(HIDDEN);
    unexposed.subgroup_min_size = InfoValue::Unavailable(HIDDEN);
    unexposed.subgroup_max_size = InfoValue::Unavailable(HIDDEN);
    unexposed.transient_saves_memory = InfoValue::Unavailable(HIDDEN);

    let mut unread = AdapterInfo::new(BackendKind::Metal, DeviceType::IntegratedGpu);
    unread.name = failed("name");
    unread.vendor = failed("vendor");
    unread.device = failed("device");
    unread.device_pci_bus_id = failed("device_pci_bus_id");
    unread.driver = failed("driver");
    unread.driver_info = failed("driver_info");
    unread.subgroup_min_size = failed("subgroup_min_size");
    unread.subgroup_max_size = failed("subgroup_max_size");
    unread.transient_saves_memory = failed("transient_saves_memory");

    for expected in [unexposed, unread] {
        let lower = InfoAdapter::new(expected.clone());
        assert_eq!(*UpperAdapter::new(&lower).info(), expected);
    }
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
