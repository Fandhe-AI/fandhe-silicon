//! Metal の背後実装の adapter と instance の custom の 4 つの行を、公開の口だけから呼ぶ契約テスト（TASK-2929 のポインタ）。
//!
//! device に触る試験は `#[ignore]` を付け、`--ignored` を付けたときだけ走る。
//! macOS 以外ではこのファイルは 0 件になる。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::adapter::{AdapterConsumption, AdapterInfo, AdapterOptions, DeviceType};
use fandhe_silicon_core::backend_set::BackendSet;
use fandhe_silicon_core::capability::{
    API_ADAPTER_AS_CUSTOM, API_ADAPTER_FROM_CUSTOM, API_INSTANCE_AS_CUSTOM,
    API_INSTANCE_FROM_CUSTOM, BackendKind, CUSTOM_PORT_AVAILABLE, Capabilities, CapabilityLevel,
    FeatureId, KeyList, LimitsTable,
};
use fandhe_silicon_core::capability_rule::check_instance_custom_ports;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::instance::{
    Adapter, AdapterList, BackendError, Instance, RequestAdapterCallback, RequestDeviceCallback,
    SyncAdapter, SyncInstance, as_custom_adapter, as_custom_instance,
};

const KEYS: [FeatureId; 4] = [
    API_ADAPTER_AS_CUSTOM,
    API_ADAPTER_FROM_CUSTOM,
    API_INSTANCE_AS_CUSTOM,
    API_INSTANCE_FROM_CUSTOM,
];

const REQUEST: DeviceRequest = DeviceRequest {
    backend: BackendKind::Metal,
    profile: Profile::ComputeOnly,
    ownership: DeviceOwnership::ProductIndependent,
};

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0; 3],
    max_texture_size: 0,
};

/// 利用者が実装した adapter。device は `MetalDeviceProvider` から作る。
struct UserAdapter {
    info: AdapterInfo,
    consumption: AdapterConsumption,
}

impl Capabilities for UserAdapter {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        CapabilityLevel::Unsupported
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

impl Adapter for UserAdapter {
    fn info(&self) -> &AdapterInfo {
        &self.info
    }

    fn request_device_then(&self, req: DeviceRequest, callback: RequestDeviceCallback) {
        callback(self.request_device(req));
    }
}

impl SyncAdapter for UserAdapter {
    fn request_device(&self, req: DeviceRequest) -> Result<Box<dyn Device>, ContractError> {
        let attempt = self.consumption.try_begin("request_device")?;
        let device = MetalDeviceProvider::request(req)?;
        attempt.commit();
        Ok(device)
    }
}

/// 利用者が実装した instance。`UserAdapter` を 1 つ返す。
struct UserInstance;

impl Instance for UserInstance {
    fn backends(&self) -> BackendSet {
        BackendSet::METAL
    }

    fn backend_errors(&self) -> &[BackendError] {
        &[]
    }

    fn request_adapter_then(&self, options: &AdapterOptions, callback: RequestAdapterCallback) {
        callback(
            self.request_adapter(options)
                .map(|adapter| adapter as Box<dyn Adapter>),
        );
    }
}

impl SyncInstance for UserInstance {
    fn enumerate_adapters(&self) -> Result<AdapterList, ContractError> {
        let adapter = self.request_adapter(&AdapterOptions::default())?;
        Ok(AdapterList::new(vec![adapter], Vec::new()))
    }

    fn request_adapter(&self, _: &AdapterOptions) -> Result<Box<dyn SyncAdapter>, ContractError> {
        Ok(Box::new(UserAdapter {
            info: AdapterInfo::new(BackendKind::Metal, DeviceType::IntegratedGpu),
            consumption: AdapterConsumption::new(),
        }))
    }
}

// TASK-2929 のポインタ。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn instance_custom_ports_return_the_fixed_value_over_the_public_api() {
    let device = MetalDeviceProvider::request(REQUEST).expect("Metal device");
    for key in KEYS {
        let query = device.query_ex(key);
        println!("query: feature={} value={query:?}", key.0);
        assert_eq!(query, CUSTOM_PORT_AVAILABLE, "{key:?}");
        assert_eq!(device.query(key), CUSTOM_PORT_AVAILABLE.level, "{key:?}");
    }
    assert_eq!(check_instance_custom_ports(&*device), Ok(()));
}

// TASK-2929 のポインタ。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn instance_custom_ports_are_absent_from_every_query_list() {
    let device = MetalDeviceProvider::request(REQUEST).expect("Metal device");
    for list in [
        KeyList::Features,
        KeyList::Downlevel,
        KeyList::Limits,
        KeyList::TextureFormats,
    ] {
        for (key, _) in device.query_list(list) {
            assert!(!KEYS.contains(&key), "{key:?} appears in {list:?}");
        }
    }
}

// TASK-2929 のポインタ。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_user_instance_and_adapter_return_to_their_types_and_create_a_metal_device() {
    let instance: Box<dyn SyncInstance> = Box::new(UserInstance);
    let instance = as_custom_instance::<UserInstance, _>(&*instance).expect("user instance");
    let adapter = instance
        .request_adapter(&AdapterOptions::default())
        .expect("user adapter");
    let adapter = as_custom_adapter::<UserAdapter>(&*adapter).expect("user adapter type");
    let device = adapter.request_device(REQUEST).expect("Metal device");
    assert_eq!(device.backend(), BackendKind::Metal);
    assert!(adapter.consumption.is_consumed());
}
