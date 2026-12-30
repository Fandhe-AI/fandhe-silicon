//! `UpperInstance` が下の層の操作を 1 回ずつ呼び、成功も失敗も値を変えないことを模擬で確かめる（TASK-2389）。

use std::sync::{Arc, Mutex};

use fandhe_silicon_core::adapter::{
    AdapterInfo, AdapterOptions, DeviceType, FeatureLevel, PowerPreference,
};
use fandhe_silicon_core::backend_set::BackendSet;
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceRequest, NativeDeviceHandle, Profile,
};
use fandhe_silicon_core::diagnostic_message::{DiagnosticMessage, LogKind};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::instance::{
    Adapter, AdapterList, BackendError, Instance, RequestAdapterCallback, RequestDeviceCallback,
    SyncAdapter, SyncInstance, as_custom_adapter,
};
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_upper::{UpperDevice, UpperInstance};

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

/// 模擬が呼ばれた操作と、受けた値。
#[derive(Debug, PartialEq)]
enum Call {
    Enumerate,
    RequestAdapter(AdapterOptions),
    RequestDevice {
        adapter: BackendKind,
        backend: BackendKind,
        profile: Profile,
        ownership: SeenOwnership,
    },
}

/// 模擬が受けた所有形態。`Imported` は包んだ値も残す。
#[derive(Debug, PartialEq)]
enum SeenOwnership {
    ProductIndependent,
    Shared,
    Imported(Option<u32>),
}

fn seen_ownership(ownership: &DeviceOwnership) -> SeenOwnership {
    match ownership {
        DeviceOwnership::ProductIndependent => SeenOwnership::ProductIndependent,
        DeviceOwnership::Shared => SeenOwnership::Shared,
        // 模擬の adapter は背後実装の役なので、包んだ値を読む。
        DeviceOwnership::Imported { native } => {
            SeenOwnership::Imported(native.__backend_downcast_ref::<u32>().copied())
        }
        other => panic!("unexpected ownership: {other:?}"),
    }
}

type Log = Arc<Mutex<Vec<Call>>>;

fn taken(log: &Log) -> Vec<Call> {
    std::mem::take(&mut *log.lock().unwrap())
}

struct MockAdapter {
    info: AdapterInfo,
    log: Log,
}

impl MockAdapter {
    fn new(backend: BackendKind, log: &Log) -> Self {
        Self {
            info: AdapterInfo::new(backend, DeviceType::Cpu),
            log: Arc::clone(log),
        }
    }
}

impl Capabilities for MockAdapter {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        CapabilityLevel::Unsupported
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

impl Adapter for MockAdapter {
    fn info(&self) -> &AdapterInfo {
        &self.info
    }

    fn request_device_then(&self, _: DeviceRequest, _: RequestDeviceCallback) {
        unreachable!()
    }
}

impl SyncAdapter for MockAdapter {
    fn request_device(&self, req: DeviceRequest) -> Result<Box<dyn Device>, ContractError> {
        // `..` を書かずに分解し、要求の項目が増えたらコンパイルで気づけるようにする。
        let DeviceRequest {
            backend,
            profile,
            ownership,
        } = &req;
        self.log.lock().unwrap().push(Call::RequestDevice {
            adapter: self.info.backend,
            backend: *backend,
            profile: *profile,
            ownership: seen_ownership(ownership),
        });
        Ok(Box::new(StubDevice::new(req)))
    }
}

/// `listed` の adapter を列挙し、選択では Cuda の adapter を返す模擬。
struct MockInstance {
    listed: Vec<BackendKind>,
    log: Log,
}

impl MockInstance {
    fn new(log: &Log) -> Self {
        Self {
            listed: vec![BackendKind::Vulkan, BackendKind::Metal],
            log: Arc::clone(log),
        }
    }
}

fn listed_errors() -> Vec<BackendError> {
    vec![BackendError::new(
        BackendKind::Cuda,
        ContractError::DeviceUnavailable("mock".into()),
    )]
}

fn listed_messages() -> Vec<DiagnosticMessage> {
    vec![DiagnosticMessage::from_log(
        BackendKind::Vulkan,
        LogKind::Warning,
        "skipped",
    )]
}

impl Instance for MockInstance {
    fn backends(&self) -> BackendSet {
        unreachable!()
    }

    fn backend_errors(&self) -> &[BackendError] {
        unreachable!()
    }

    fn request_adapter_then(&self, _: &AdapterOptions, _: RequestAdapterCallback) {
        unreachable!()
    }
}

impl SyncInstance for MockInstance {
    fn enumerate_adapters(&self) -> Result<AdapterList, ContractError> {
        self.log.lock().unwrap().push(Call::Enumerate);
        let adapters = self
            .listed
            .iter()
            .map(|&kind| Box::new(MockAdapter::new(kind, &self.log)) as Box<dyn SyncAdapter>)
            .collect();
        Ok(AdapterList::new(adapters, listed_errors()).with_messages(listed_messages()))
    }

    fn request_adapter(
        &self,
        options: &AdapterOptions,
    ) -> Result<Box<dyn SyncAdapter>, ContractError> {
        self.log
            .lock()
            .unwrap()
            .push(Call::RequestAdapter(options.clone()));
        Ok(Box::new(MockAdapter::new(BackendKind::Cuda, &self.log)))
    }
}

#[test]
fn enumerate_adapters_calls_the_instance_once_and_returns_the_list_as_is() {
    let log = Log::default();
    let mock = MockInstance::new(&log);
    let list = UpperInstance::new(&mock)
        .enumerate_adapters()
        .expect("list");
    assert_eq!(taken(&log), vec![Call::Enumerate]);
    let backends: Vec<_> = list.adapters.iter().map(|a| a.info().backend).collect();
    assert_eq!(backends, vec![BackendKind::Vulkan, BackendKind::Metal]);
    assert_eq!(list.errors, listed_errors());
    assert_eq!(list.messages, listed_messages());
}

#[test]
fn enumerate_adapters_keeps_an_empty_list_with_its_errors() {
    let log = Log::default();
    let mut mock = MockInstance::new(&log);
    mock.listed.clear();
    let list = UpperInstance::new(&mock)
        .enumerate_adapters()
        .expect("list");
    assert_eq!(taken(&log), vec![Call::Enumerate]);
    assert!(list.adapters.is_empty());
    assert_eq!(list.errors, listed_errors());
    assert_eq!(list.messages, listed_messages());
}

#[test]
fn a_listed_adapter_receives_the_device_request() {
    let log = Log::default();
    let mock = MockInstance::new(&log);
    let instance = UpperInstance::new(&mock);
    let list = instance.enumerate_adapters().expect("list");
    let req = DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    };
    instance
        .request_device(&*list.adapters[1], req)
        .expect("device");
    assert_eq!(
        taken(&log),
        vec![
            Call::Enumerate,
            Call::RequestDevice {
                adapter: BackendKind::Metal,
                backend: BackendKind::Metal,
                profile: Profile::ComputeOnly,
                ownership: SeenOwnership::ProductIndependent,
            },
        ]
    );
}

#[test]
fn request_adapter_passes_the_options_once_and_returns_the_adapter() {
    let log = Log::default();
    let mock = MockInstance::new(&log);
    let mut options = AdapterOptions::default();
    options.power_preference = PowerPreference::HighPerformance;
    options.force_fallback_adapter = true;
    options.feature_level = FeatureLevel::Compatibility;
    let adapter = UpperInstance::new(&mock)
        .request_adapter(&options)
        .expect("adapter");
    assert_eq!(taken(&log), vec![Call::RequestAdapter(options)]);
    let chosen = as_custom_adapter::<MockAdapter>(&*adapter).expect("mock adapter");
    assert_eq!(chosen.info.backend, BackendKind::Cuda);
}

#[test]
fn request_device_calls_only_the_given_adapter_and_the_device_wraps() {
    let instance_log = Log::default();
    let adapter_log = Log::default();
    let mock = MockInstance::new(&instance_log);
    let adapter = MockAdapter::new(BackendKind::Metal, &adapter_log);
    let req = DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    };
    let device = UpperInstance::new(&mock)
        .request_device(&adapter, req)
        .expect("device");
    assert_eq!(
        taken(&adapter_log),
        vec![Call::RequestDevice {
            adapter: BackendKind::Metal,
            backend: BackendKind::Metal,
            profile: Profile::ComputeOnly,
            ownership: SeenOwnership::ProductIndependent,
        }]
    );
    assert_eq!(taken(&instance_log), vec![]);
    assert_eq!(device.backend(), BackendKind::Metal);

    let queue = UpperDevice::new(&*device).queue();
    let submitted = queue.submit(queue.create_command_encoder().finish());
    assert!(submitted.is_ok());
}

/// `Metal` の adapter に渡す要求と、adapter に届くはずの記録の組。
fn requests() -> [(DeviceRequest, Call); 3] {
    [
        (
            DeviceRequest {
                backend: BackendKind::Metal,
                profile: Profile::CpuOnly,
                ownership: DeviceOwnership::Shared,
            },
            Call::RequestDevice {
                adapter: BackendKind::Metal,
                backend: BackendKind::Metal,
                profile: Profile::CpuOnly,
                ownership: SeenOwnership::Shared,
            },
        ),
        (
            DeviceRequest {
                backend: BackendKind::Metal,
                profile: Profile::Graphics,
                ownership: DeviceOwnership::Imported {
                    native: NativeDeviceHandle::new(7u32),
                },
            },
            Call::RequestDevice {
                adapter: BackendKind::Metal,
                backend: BackendKind::Metal,
                profile: Profile::Graphics,
                ownership: SeenOwnership::Imported(Some(7)),
            },
        ),
        // 背後実装が adapter と違う要求も、上の層は判定せず adapter に任せる。
        (
            DeviceRequest {
                backend: BackendKind::Vulkan,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::ProductIndependent,
            },
            Call::RequestDevice {
                adapter: BackendKind::Metal,
                backend: BackendKind::Vulkan,
                profile: Profile::ComputeOnly,
                ownership: SeenOwnership::ProductIndependent,
            },
        ),
    ]
}

#[test]
fn request_device_passes_every_field_as_is() {
    for (req, expected) in requests() {
        let instance_log = Log::default();
        let adapter_log = Log::default();
        let mock = MockInstance::new(&instance_log);
        let adapter = MockAdapter::new(BackendKind::Metal, &adapter_log);
        let (backend, ownership) = (req.backend, seen_ownership(&req.ownership));
        let device = UpperInstance::new(&mock)
            .request_device(&adapter, req)
            .expect("device");
        assert_eq!(taken(&adapter_log), vec![expected]);
        assert_eq!(taken(&instance_log), vec![]);
        assert_eq!(device.backend(), backend);
        assert_eq!(seen_ownership(device.ownership()), ownership);
    }
}

/// 値を変えずに返すことを確かめる失敗の値。
fn errors() -> [ContractError; 5] {
    [
        ContractError::DeviceUnavailable("unavailable".into()),
        ContractError::InvalidArgument("invalid".into()),
        ContractError::Timeout,
        ContractError::Unsupported {
            op: "mock_op",
            backend: BackendKind::Vulkan,
        },
        ContractError::BackendFailure {
            op: "mock_op",
            backend: BackendKind::Cuda,
            detail: "mock detail".into(),
        },
    ]
}

/// 呼ばれたことを記録して、持っている値で失敗する instance の模擬。
struct FailingInstance {
    error: ContractError,
    log: Log,
}

impl Instance for FailingInstance {
    fn backends(&self) -> BackendSet {
        unreachable!()
    }

    fn backend_errors(&self) -> &[BackendError] {
        unreachable!()
    }

    fn request_adapter_then(&self, _: &AdapterOptions, _: RequestAdapterCallback) {
        unreachable!()
    }
}

impl SyncInstance for FailingInstance {
    fn enumerate_adapters(&self) -> Result<AdapterList, ContractError> {
        self.log.lock().unwrap().push(Call::Enumerate);
        Err(self.error.clone())
    }

    fn request_adapter(
        &self,
        options: &AdapterOptions,
    ) -> Result<Box<dyn SyncAdapter>, ContractError> {
        self.log
            .lock()
            .unwrap()
            .push(Call::RequestAdapter(options.clone()));
        Err(self.error.clone())
    }
}

/// 呼ばれたことを記録して、持っている値で device の要求に失敗する adapter の模擬。
struct FailingAdapter {
    inner: MockAdapter,
    error: ContractError,
}

impl Capabilities for FailingAdapter {
    fn query(&self, id: FeatureId) -> CapabilityLevel {
        self.inner.query(id)
    }

    fn limits(&self) -> &LimitsTable {
        self.inner.limits()
    }
}

impl Adapter for FailingAdapter {
    fn info(&self) -> &AdapterInfo {
        self.inner.info()
    }

    fn request_device_then(&self, _: DeviceRequest, _: RequestDeviceCallback) {
        unreachable!()
    }
}

impl SyncAdapter for FailingAdapter {
    fn request_device(&self, req: DeviceRequest) -> Result<Box<dyn Device>, ContractError> {
        // 成功の模擬で呼び出しを記録してから、結果を失敗に差し替える。
        self.inner.request_device(req)?;
        Err(self.error.clone())
    }
}

#[test]
fn enumerate_adapters_returns_the_instance_error_as_is() {
    for error in errors() {
        let log = Log::default();
        let mock = FailingInstance {
            error: error.clone(),
            log: Arc::clone(&log),
        };
        let got = UpperInstance::new(&mock).enumerate_adapters().err();
        assert_eq!(got, Some(error));
        assert_eq!(taken(&log), vec![Call::Enumerate]);
    }
}

#[test]
fn request_adapter_returns_the_instance_error_as_is() {
    for error in errors() {
        let log = Log::default();
        let mock = FailingInstance {
            error: error.clone(),
            log: Arc::clone(&log),
        };
        let options = AdapterOptions::default();
        let got = UpperInstance::new(&mock).request_adapter(&options).err();
        assert_eq!(got, Some(error));
        assert_eq!(taken(&log), vec![Call::RequestAdapter(options)]);
    }
}

#[test]
fn request_device_returns_the_adapter_error_as_is() {
    for error in errors() {
        let instance_log = Log::default();
        let adapter_log = Log::default();
        let mock = FailingInstance {
            error: ContractError::DeviceUnavailable("instance must not be called".into()),
            log: Arc::clone(&instance_log),
        };
        let adapter = FailingAdapter {
            inner: MockAdapter::new(BackendKind::Metal, &adapter_log),
            error: error.clone(),
        };
        let req = DeviceRequest {
            backend: BackendKind::Metal,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        };
        let got = UpperInstance::new(&mock)
            .request_device(&adapter, req)
            .err();
        assert_eq!(got, Some(error));
        assert_eq!(
            taken(&adapter_log),
            vec![Call::RequestDevice {
                adapter: BackendKind::Metal,
                backend: BackendKind::Metal,
                profile: Profile::ComputeOnly,
                ownership: SeenOwnership::ProductIndependent,
            }]
        );
        assert_eq!(taken(&instance_log), vec![]);
    }
}
