//! instance と adapter の trait を、外の crate の小さい模擬で確かめる（TASK-2967）。
//! device は `test-support` の `StubDevice` を使う。wasm32 の部分は型検査だけ（`make wasm-verify`）。

use std::any::Any;
use std::sync::{Arc, Mutex};

use fandhe_silicon_core::adapter::{
    AdapterConsumption, AdapterInfo, AdapterOptions, DeviceType, FeatureLevel, FeatureLevelSupport,
};
use fandhe_silicon_core::backend_set::BackendSet;
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::diagnostic_message::{DiagnosticMessage, LogKind};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::instance::{
    Adapter, AdapterList, BackendError, Instance, RequestAdapterCallback, RequestDeviceCallback,
    SyncAdapter, SyncInstance, as_custom_adapter, as_custom_instance,
};
use fandhe_silicon_core::stub_device::StubDevice;

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

/// 模擬の instance と adapter が共有所有する中身。
struct Shared {
    backends: Vec<BackendKind>,
    errors: Vec<BackendError>,
}

struct MockInstance {
    shared: Arc<Shared>,
}

struct MockAdapter {
    info: AdapterInfo,
    consumption: AdapterConsumption,
    shared: Arc<Shared>,
}

impl MockAdapter {
    fn new(backend: BackendKind, shared: Arc<Shared>) -> Self {
        Self {
            info: AdapterInfo::new(backend, DeviceType::Cpu),
            consumption: AdapterConsumption::new(),
            shared,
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

    fn request_device_then(&self, req: DeviceRequest, callback: RequestDeviceCallback) {
        callback(self.request_device(req));
    }
}

impl SyncAdapter for MockAdapter {
    // `Profile::CpuOnly` は作成の失敗の経路に当てる。
    fn request_device(&self, req: DeviceRequest) -> Result<Box<dyn Device>, ContractError> {
        if req.backend != self.info.backend || !self.shared.backends.contains(&req.backend) {
            return Err(ContractError::InvalidCombination("backend mismatch".into()));
        }
        let attempt = self.consumption.try_begin("request_device")?;
        if req.profile == Profile::CpuOnly {
            return Err(ContractError::DeviceUnavailable("mock failure".into()));
        }
        let device = Box::new(StubDevice::new(req));
        attempt.commit();
        Ok(device)
    }
}

impl Instance for MockInstance {
    fn backends(&self) -> BackendSet {
        let bits = self
            .shared
            .backends
            .iter()
            .fold(0, |bits, &kind| bits | BackendSet::from_kind(kind).bits());
        BackendSet::from_bits_retain(bits)
    }

    fn backend_errors(&self) -> &[BackendError] {
        &self.shared.errors
    }

    fn request_adapter_then(&self, options: &AdapterOptions, callback: RequestAdapterCallback) {
        callback(
            self.request_adapter(options)
                .map(|adapter| adapter as Box<dyn Adapter>),
        );
    }
}

impl SyncInstance for MockInstance {
    fn enumerate_adapters(&self) -> Result<AdapterList, ContractError> {
        let adapters = self
            .shared
            .backends
            .iter()
            .map(|&kind| {
                Box::new(MockAdapter::new(kind, Arc::clone(&self.shared))) as Box<dyn SyncAdapter>
            })
            .collect();
        Ok(AdapterList::new(adapters, self.shared.errors.clone()))
    }

    // `force_fallback_adapter` は拒否の経路に当てる。
    fn request_adapter(
        &self,
        options: &AdapterOptions,
    ) -> Result<Box<dyn SyncAdapter>, ContractError> {
        if options.force_fallback_adapter {
            return Err(ContractError::InvalidArgument("mock rejection".into()));
        }
        let first = self.enumerate_adapters()?.adapters.into_iter().next();
        first.ok_or_else(|| ContractError::DeviceUnavailable("no adapter".into()))
    }
}

fn instance() -> MockInstance {
    MockInstance {
        shared: Arc::new(Shared {
            backends: vec![BackendKind::Vulkan],
            errors: vec![BackendError::new(
                BackendKind::Metal,
                ContractError::DeviceUnavailable("mock".into()),
            )],
        }),
    }
}

fn adapter() -> Box<dyn SyncAdapter> {
    instance()
        .request_adapter(&AdapterOptions::default())
        .expect("mock adapter")
}

fn request(backend: BackendKind, profile: Profile) -> DeviceRequest {
    DeviceRequest {
        backend,
        profile,
        ownership: DeviceOwnership::ProductIndependent,
    }
}

fn good_request() -> DeviceRequest {
    request(BackendKind::Vulkan, Profile::ComputeOnly)
}

/// コールバックが受けた値を、呼ばれた順に残す。
type Seen = Arc<Mutex<Vec<Result<(), ContractError>>>>;

fn device_callback(seen: &Seen) -> RequestDeviceCallback {
    let seen = Arc::clone(seen);
    Box::new(move |r| seen.lock().unwrap().push(r.map(|_| ())))
}

fn adapter_callback(seen: &Seen) -> RequestAdapterCallback {
    let seen = Arc::clone(seen);
    Box::new(move |r| seen.lock().unwrap().push(r.map(|_| ())))
}

#[test]
fn trait_objects_convert_and_keep_working() {
    let sync_instance: Box<dyn SyncInstance> = Box::new(instance());
    let plain: &dyn Instance = &*sync_instance;
    assert_eq!(plain.backends(), BackendSet::VULKAN);
    assert_eq!(plain.backend_errors().len(), 1);

    let sync_adapter: Box<dyn SyncAdapter> = adapter();
    let plain: Box<dyn Adapter> = sync_adapter;
    assert_eq!(plain.info().backend, BackendKind::Vulkan);
    let seen = Seen::default();
    plain.request_device_then(good_request(), device_callback(&seen));
    assert_eq!(*seen.lock().unwrap(), vec![Ok(())]);
}

#[test]
fn adapter_callback_is_called_once_with_the_sync_value() {
    let instance = instance();
    for reject in [false, true] {
        let mut options = AdapterOptions::default();
        options.force_fallback_adapter = reject;
        let seen = Seen::default();
        instance.request_adapter_then(&options, adapter_callback(&seen));
        let sync = instance.request_adapter(&options).map(|_| ());
        assert_eq!(sync.is_err(), reject);
        assert_eq!(*seen.lock().unwrap(), vec![sync]);
    }
}

#[test]
fn device_callback_is_called_once_with_the_sync_value() {
    let inputs = [
        (BackendKind::Vulkan, Profile::ComputeOnly),
        (BackendKind::Vulkan, Profile::CpuOnly),
        (BackendKind::Metal, Profile::ComputeOnly),
    ];
    for (backend, profile) in inputs {
        let seen = Seen::default();
        adapter().request_device_then(request(backend, profile), device_callback(&seen));
        let sync = adapter()
            .request_device(request(backend, profile))
            .map(|_| ());
        assert_eq!(*seen.lock().unwrap(), vec![sync]);
    }
}

#[test]
fn adapter_creates_one_device_and_allows_retry_after_failure() {
    let adapter = adapter();
    let mismatch = adapter.request_device(request(BackendKind::Metal, Profile::ComputeOnly));
    assert!(matches!(
        mismatch.err(),
        Some(ContractError::InvalidCombination(_))
    ));
    let failed = adapter.request_device(request(BackendKind::Vulkan, Profile::CpuOnly));
    assert!(matches!(
        failed.err(),
        Some(ContractError::DeviceUnavailable(_))
    ));
    assert!(adapter.request_device(good_request()).is_ok());
    let again = adapter.request_device(good_request());
    assert!(matches!(
        again.err(),
        Some(ContractError::InvalidArgument(_))
    ));
}

#[test]
fn adapter_works_after_the_instance_is_dropped() {
    let instance = instance();
    let adapter = instance
        .request_adapter(&AdapterOptions::default())
        .expect("mock adapter");
    drop(instance);
    let device = adapter.request_device(good_request()).expect("device");
    drop(adapter);
    assert_eq!(device.backend(), BackendKind::Vulkan);
}

#[test]
fn trait_objects_are_send_and_sync() {
    fn assert_send_sync<T: Send + Sync + ?Sized>() {}
    assert_send_sync::<dyn Adapter>();
    assert_send_sync::<dyn SyncAdapter>();
    assert_send_sync::<dyn Instance>();
    assert_send_sync::<dyn SyncInstance>();
}

#[test]
fn concrete_types_are_reachable_through_any() {
    let adapter: Box<dyn Adapter> = adapter();
    let any: &dyn Any = &*adapter;
    let mock = any.downcast_ref::<MockAdapter>().expect("mock adapter");
    assert!(!mock.consumption.is_consumed());

    let instance: Box<dyn Instance> = Box::new(instance());
    let any: &dyn Any = &*instance;
    let mock = any.downcast_ref::<MockInstance>().expect("mock instance");
    assert_eq!(mock.shared.backends, vec![BackendKind::Vulkan]);
}

/// `MockAdapter` を包む、利用者のもう 1 つの型。
struct WrappedAdapter(MockAdapter);

impl Capabilities for WrappedAdapter {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.0.query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.0.limits()
    }
}

impl Adapter for WrappedAdapter {
    fn info(&self) -> &AdapterInfo {
        self.0.info()
    }

    fn request_device_then(&self, req: DeviceRequest, callback: RequestDeviceCallback) {
        self.0.request_device_then(req, callback);
    }
}

/// `MockInstance` を包む、利用者のもう 1 つの型。表示先の型は `S`。
struct WrappedInstance(MockInstance);

impl<S> Instance<S> for WrappedInstance {
    fn backends(&self) -> BackendSet {
        self.0.backends()
    }

    fn backend_errors(&self) -> &[BackendError] {
        self.0.backend_errors()
    }

    fn request_adapter_then(&self, _: &AdapterOptions<S>, callback: RequestAdapterCallback) {
        self.0
            .request_adapter_then(&AdapterOptions::default(), callback);
    }
}

// TASK-2929 のポインタ。
#[test]
fn a_user_adapter_returns_only_to_its_own_type() {
    let boxed: Box<dyn SyncAdapter> = adapter();
    let mock = as_custom_adapter::<MockAdapter>(&*boxed).expect("mock adapter");
    assert_eq!(mock.info.backend, BackendKind::Vulkan);
    assert!(as_custom_adapter::<WrappedAdapter>(&*boxed).is_none());

    let shared = instance().shared;
    let wrapped: Box<dyn Adapter> =
        Box::new(WrappedAdapter(MockAdapter::new(BackendKind::Cuda, shared)));
    let back = as_custom_adapter::<WrappedAdapter>(&*wrapped).expect("wrapped adapter");
    assert_eq!(back.0.info.backend, BackendKind::Cuda);
    assert!(as_custom_adapter::<MockAdapter>(&*wrapped).is_none());
}

// TASK-2929 のポインタ。
#[test]
fn a_user_instance_returns_only_to_its_own_type() {
    let boxed: Box<dyn SyncInstance> = Box::new(instance());
    let mock = as_custom_instance::<MockInstance, _>(&*boxed).expect("mock instance");
    assert_eq!(mock.shared.backends, vec![BackendKind::Vulkan]);
    assert!(as_custom_instance::<WrappedInstance, _>(&*boxed).is_none());

    let wrapped: Box<dyn Instance> = Box::new(WrappedInstance(instance()));
    assert!(as_custom_instance::<WrappedInstance, _>(&*wrapped).is_some());
    assert!(as_custom_instance::<MockInstance, _>(&*wrapped).is_none());
}

// TASK-2929 のポインタ。
#[test]
fn an_instance_with_a_user_surface_type_returns_to_its_own_type() {
    struct UserSurface;

    let wrapped: Box<dyn Instance<UserSurface>> = Box::new(WrappedInstance(instance()));
    let back = as_custom_instance::<WrappedInstance, UserSurface>(&*wrapped).expect("wrapped");
    assert_eq!(back.0.shared.backends, vec![BackendKind::Vulkan]);
}

#[test]
fn default_feature_level_support_answers_from_the_adapter_backend() {
    use BackendKind::{Cuda, Dx12Compute, Gl, Metal, Vulkan};
    use FeatureLevel::{Compatibility, Core};
    let supported = FeatureLevelSupport::Supported;
    let needs_gl =
        FeatureLevelSupport::Unsupported(UnsupportedReason::RequiresBackend { backend: Gl });
    let not_supported = FeatureLevelSupport::Unsupported(UnsupportedReason::NotSupported);
    let table = [
        (Metal, Core, supported),
        (Metal, Compatibility, needs_gl),
        (Vulkan, Core, supported),
        (Vulkan, Compatibility, needs_gl),
        (Cuda, Core, supported),
        (Cuda, Compatibility, needs_gl),
        (Dx12Compute, Core, not_supported),
        (Dx12Compute, Compatibility, not_supported),
        (Gl, Core, not_supported),
        (Gl, Compatibility, not_supported),
    ];
    let shared = instance().shared;
    for (backend, level, expected) in table {
        let adapter = MockAdapter::new(backend, Arc::clone(&shared));
        assert_eq!(
            adapter.feature_level_support(level),
            expected,
            "{backend:?} {level:?}"
        );
    }
}

#[test]
fn value_types_keep_the_given_fields() {
    let error = BackendError::new(BackendKind::Cuda, ContractError::DeviceMismatch);
    assert_eq!(error.backend, BackendKind::Cuda);
    assert_eq!(error.error, ContractError::DeviceMismatch);

    let list = AdapterList::new(vec![adapter()], vec![error.clone()]);
    assert_eq!(list.adapters.len(), 1);
    assert_eq!(list.adapters[0].info().backend, BackendKind::Vulkan);
    assert_eq!(list.errors, vec![error]);
    assert_eq!(list.messages, []);
    let message = DiagnosticMessage::from_log(BackendKind::Vulkan, LogKind::Warning, "skipped");
    let list = list.with_messages(vec![message.clone()]);
    assert_eq!(list.adapters.len(), 1);
    assert_eq!(list.errors.len(), 1);
    assert_eq!(list.messages, vec![message]);
}

/// 呼び出しは実行しない。`Rc` を捕まえる（`Send` でない）関数がコールバックの型に入ることの型検査だけを見る。
#[cfg(target_arch = "wasm32")]
mod wasm32 {
    use std::cell::Cell;
    use std::rc::Rc;

    use fandhe_silicon_core::instance::{RequestAdapterCallback, RequestDeviceCallback};

    #[allow(dead_code)]
    fn callbacks_accept_closures_that_are_not_send()
    -> (RequestAdapterCallback, RequestDeviceCallback) {
        let calls = Rc::new(Cell::new(0));
        let calls2 = Rc::clone(&calls);
        (
            Box::new(move |_| calls.set(calls.get() + 1)),
            Box::new(move |_| calls2.set(calls2.get() + 1)),
        )
    }
}
