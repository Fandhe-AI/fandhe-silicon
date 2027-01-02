//! `Device`・`DeviceProvider`・`DeviceDiagnostics` の形を別の crate から固定する公開テスト（TASK-158 のポインタのみ）。
//!
//! 試験用のダミーの device と provider はこのファイルの中だけにあり、公開 API ではない。機材には触れない。
//! 確かめるもの: `Box<dyn Device>` を作れること（オブジェクト安全）、`request` の戻り値の型、
//! 診断の値の読み取りと `Clone`・`PartialEq`、`Device` 越しに `Capabilities` の method と `memory()` を呼べること、既定の `compute()` が `None` であること。
//! 既定の `textures()` が `None` であること（TASK-150 の 3/4。DEV-153 のポインタ）。
//! 背後実装向けの `__backend_next_device_id` が、スレッドをまたいでも重ならず 0 を返さないこと（スレッドを作るので native だけで流す）。

#[macro_use]
#[path = "common/residency_ops_stub.rs"]
mod residency_ops_stub;
#[macro_use]
#[path = "common/residency_submit_stub.rs"]
mod residency_submit_stub;

#[macro_use]
#[path = "common/memory_report_ops_stub.rs"]
mod memory_report_ops_stub;

#[macro_use]
#[path = "common/placement_ops.rs"]
mod placement_ops;

#[macro_use]
#[path = "common/map_ops_stub.rs"]
mod map_ops_stub;

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
    LimitsTable,
};
#[cfg(feature = "sync-request")]
use fandhe_silicon_core::capability_requirement::Requirement;
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, RegistryEntryId, TraceStatus,
};
#[cfg(feature = "sync-request")]
use fandhe_silicon_core::device::{DeviceProvider, DeviceRequest, Profile};
#[cfg(feature = "sync-request")]
use fandhe_silicon_core::device_descriptor::{
    DeviceDescriptor, ExperimentalFeatures, MemoryHints, RequiredLimitValue, Trace,
};
use fandhe_silicon_core::error::{CompletionState, ContractError};
use fandhe_silicon_core::execution::{
    CommandEncoder, CommandQueue, ImportedSemaphoreHandle, SubmitToken,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MemoryOps};
#[cfg(feature = "sync-request")]
use fandhe_silicon_core::value_key::ValueKey;

const LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 1 << 20,
    max_dispatch_dims: [64, 64, 64],
    max_texture_size: 2048,
};

/// 受けた引数をそのままハンドルへ渡す最小のメモリ操作。記憶域は確保しない。
struct DummyMemory;

impl MemoryOps for DummyMemory {
    fn copy_buffer_to_buffer(
        &self,
        _encoder: &mut fandhe_silicon_core::execution::CommandEncoder,
        _src: &BufferHandle,
        _src_offset: u64,
        _dst: &BufferHandle,
        _dst_offset: u64,
        _size: u64,
    ) -> Result<(), ContractError> {
        Ok(())
    }

    fn clear_buffer(
        &self,
        _encoder: &mut fandhe_silicon_core::execution::CommandEncoder,
        _buffer: &BufferHandle,
        _offset: u64,
        _size: u64,
    ) -> Result<(), ContractError> {
        Ok(())
    }

    fn allocate(&self, byte_len: u64, usage: BufferUsage) -> Result<BufferHandle, ContractError> {
        Ok(BufferHandle::__backend_new(0, 1, 1, byte_len, usage))
    }

    fn allocate_transient(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        self.allocate(byte_len, usage)
    }

    fn upload(&self, _: &BufferHandle, _: u64, _: &[u8]) -> Result<(), ContractError> {
        Ok(())
    }

    #[cfg(feature = "native-blocking-wait")]
    fn download_blocking(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<Vec<u8>, ContractError> {
        Ok(Vec::new())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn download_async(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
    ) {
        callback(Ok(Vec::new()));
    }

    #[cfg(target_arch = "wasm32")]
    fn download_async(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>)>,
    ) {
        callback(Ok(Vec::new()));
    }

    fn free(&self, _: BufferHandle) {}

    fn destroy(&self, _: BufferHandle) {}

    residency_ops_stub!();

    memory_report_ops_stub!();

    placement_ops_stub!();

    map_ops_stub!();
    staging_ops_stub!();
}

/// 何も投入しない最小の投入の窓口。
struct DummyQueue;

impl CommandQueue for DummyQueue {
    fn dispatch_ex(
        &self,
        _encoder: &mut fandhe_silicon_core::execution::CommandEncoder,
        _pipeline: &fandhe_silicon_core::execution::PipelineHandle,
        _bindings: &[fandhe_silicon_core::execution::Binding<'_>],
        _consts: &[fandhe_silicon_core::execution::ConstantBinding<'_>],
        _dispatch_dims: [u32; 3],
        _threads_per_threadgroup: [u32; 3],
        _threadgroup_memory: &[fandhe_silicon_core::execution::ThreadgroupMemory],
    ) -> Result<(), fandhe_silicon_core::error::ContractError> {
        Err(fandhe_silicon_core::error::ContractError::Unsupported {
            op: "dispatch_ex",
            backend: fandhe_silicon_core::capability::BackendKind::Metal,
        })
    }

    fn create_encoder(&self) -> CommandEncoder {
        CommandEncoder::__backend_new(1, None)
    }

    fn submit(
        &self,
        _: CommandEncoder,
        _: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        Ok(SubmitToken::__backend_new(1, 1, 1))
    }

    fn submit_many(
        &self,
        _: Vec<CommandEncoder>,
        _: &[SubmitToken],
        _: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        Ok(SubmitToken::__backend_new(1, 1, 1))
    }

    residency_submit_stub!();

    fn poll(&self, _: SubmitToken) -> CompletionState {
        CompletionState::Complete
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState) + Send>) {
        callback(self.poll(token));
    }

    #[cfg(target_arch = "wasm32")]
    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState)>) {
        callback(self.poll(token));
    }

    #[cfg(feature = "native-blocking-wait")]
    fn wait_blocking(
        &self,
        _: SubmitToken,
        _: Option<std::time::Duration>,
    ) -> Result<(), ContractError> {
        Ok(())
    }

    fn max_buffer_bytes(&self) -> u64 {
        0
    }
}

/// 要求の所有形態をそのまま持つダミーの device。
struct DummyDevice {
    errors: fandhe_silicon_core::error_scope::ErrorRouter,
    ownership: DeviceOwnership,
    memory: DummyMemory,
    queue: DummyQueue,
}

impl Capabilities for DummyDevice {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        CapabilityLevel::S1
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

impl Device for DummyDevice {
    fn errors(&self) -> &fandhe_silicon_core::error_scope::ErrorRouter {
        &self.errors
    }

    fn internal_counters(&self) -> fandhe_silicon_core::allocator_report::InternalCounters {
        unreachable!()
    }

    fn allocator_report(&self) -> fandhe_silicon_core::allocator_report::AllocatorReport {
        unreachable!()
    }

    fn backend(&self) -> BackendKind {
        BackendKind::Metal
    }

    fn ownership(&self) -> &DeviceOwnership {
        &self.ownership
    }

    fn generation(&self) -> u64 {
        1
    }

    fn memory(&self) -> &dyn MemoryOps {
        &self.memory
    }

    fn queue(&self) -> &dyn CommandQueue {
        &self.queue
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        DeviceDiagnostics {
            adapter_name: "dummy-adapter".to_string(),
            backend_name: "dummy-backend",
        }
    }
}

/// 指定の所有形態を持つダミーの device。
fn dummy_device(ownership: DeviceOwnership) -> Box<dyn Device> {
    Box::new(DummyDevice {
        errors: fandhe_silicon_core::error_scope::ErrorRouter::new(),
        ownership,
        memory: DummyMemory,
        queue: DummyQueue,
    })
}

/// 組み合わせが成り立たない要求と、作れない要求を値の種類で返し分けるダミーの provider。
#[cfg(feature = "sync-request")]
struct DummyProvider;

#[cfg(feature = "sync-request")]
impl DeviceProvider for DummyProvider {
    fn request(req: DeviceRequest) -> Result<Box<dyn Device>, ContractError> {
        match (req.profile, req.ownership) {
            (Profile::CpuOnly, DeviceOwnership::Shared) => {
                Err(ContractError::InvalidCombination("dummy".to_string()))
            }
            (Profile::Graphics, _) => Err(ContractError::DeviceUnavailable("dummy".to_string())),
            (_, ownership) => Ok(dummy_device(ownership)),
        }
    }
}

#[cfg(feature = "sync-request")]
fn request(profile: Profile, ownership: DeviceOwnership) -> DeviceRequest {
    DeviceRequest {
        backend: BackendKind::Metal,
        profile,
        ownership,
    }
}

#[cfg(feature = "sync-request")]
thread_local! {
    /// 試験のスレッドごとの、`CountingProvider::request` が呼ばれた数。
    static REQUESTS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// `request` を数えて `DummyProvider` へ渡す provider。
#[cfg(feature = "sync-request")]
struct CountingProvider;

#[cfg(feature = "sync-request")]
impl DeviceProvider for CountingProvider {
    fn request(req: DeviceRequest) -> Result<Box<dyn Device>, ContractError> {
        REQUESTS.set(REQUESTS.get() + 1);
        DummyProvider::request(req)
    }
}

// TASK-1423 のポインタ
#[cfg(feature = "sync-request")]
#[test]
fn the_default_descriptor_gives_the_same_result_as_request() {
    let summary = |result: Result<Box<dyn Device>, ContractError>| {
        result.map(|d| (d.backend(), d.generation(), format!("{:?}", d.ownership())))
    };
    let cases: [fn() -> DeviceRequest; 3] = [
        || request(Profile::ComputeOnly, DeviceOwnership::ProductIndependent),
        || request(Profile::CpuOnly, DeviceOwnership::Shared),
        || request(Profile::Graphics, DeviceOwnership::ProductIndependent),
    ];
    for make in cases {
        REQUESTS.set(0);
        let with = CountingProvider::request_with_descriptor(make(), &DeviceDescriptor::default());
        assert_eq!(REQUESTS.get(), 1);
        assert_eq!(summary(with), summary(DummyProvider::request(make())));
    }
}

// TASK-1423 のポインタ
#[cfg(feature = "sync-request")]
#[test]
fn a_non_default_descriptor_is_unsupported_by_default() {
    let changes: [fn(&mut DeviceDescriptor); 6] = [
        |d| {
            d.required_features
                .push(requirement("feature:example", CapabilityLevel::S1))
        },
        |d| {
            let value = RequiredLimitValue::Integer(1);
            d.required_limits.push((ValueKey("limit:example"), value));
        },
        |d| d.experimental_features = ExperimentalFeatures::enabled(),
        |d| d.memory_hints = MemoryHints::MemoryUsage,
        |d| d.trace = Trace::Directory("unused".into()),
        |d| d.pageable_device_memory = true,
    ];
    for change in changes {
        let mut descriptor = DeviceDescriptor::default();
        change(&mut descriptor);
        assert_ne!(descriptor, DeviceDescriptor::default());
        REQUESTS.set(0);
        let req = request(Profile::ComputeOnly, DeviceOwnership::ProductIndependent);
        let result = CountingProvider::request_with_descriptor(req, &descriptor);
        assert_eq!(
            result.err(),
            Some(ContractError::Unsupported {
                op: "request(device descriptor)",
                backend: BackendKind::Metal,
            })
        );
        assert_eq!(REQUESTS.get(), 0);
    }
}

// TASK-1423 のポインタ
#[cfg(feature = "sync-request")]
#[test]
fn a_value_error_of_the_descriptor_is_returned_before_anything_else() {
    let changes: [fn(&mut DeviceDescriptor); 3] = [
        |d| {
            let feature = "feature:EXPERIMENTAL_example";
            d.required_features
                .push(requirement(feature, CapabilityLevel::S1));
        },
        |d| {
            let feature = "feature:example";
            d.required_features
                .push(requirement(feature, CapabilityLevel::S0));
        },
        |d| {
            d.memory_hints = MemoryHints::Manual {
                min_block_bytes: 2,
                max_block_bytes: 1,
            };
        },
    ];
    for change in changes {
        let mut descriptor = DeviceDescriptor::default();
        change(&mut descriptor);
        REQUESTS.set(0);
        let req = request(Profile::ComputeOnly, DeviceOwnership::ProductIndependent);
        let result = CountingProvider::request_with_descriptor(req, &descriptor);
        assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
        assert_eq!(REQUESTS.get(), 0);
    }
}

#[cfg(feature = "sync-request")]
fn requirement(feature: &'static str, required: CapabilityLevel) -> Requirement {
    Requirement {
        feature: FeatureId(feature),
        required,
    }
}

#[cfg(feature = "sync-request")]
#[test]
fn request_returns_boxed_dyn_device() {
    // 関数ポインタへの代入で、戻り値の型が `Result<Box<dyn Device>, ContractError>` であることを固定する。
    let f: fn(DeviceRequest) -> Result<Box<dyn Device>, ContractError> = DummyProvider::request;
    let device: Box<dyn Device> = f(request(
        Profile::ComputeOnly,
        DeviceOwnership::ProductIndependent,
    ))
    .expect("device");
    assert_eq!(device.backend(), BackendKind::Metal);
    assert_eq!(device.generation(), 1);
    assert!(matches!(
        device.ownership(),
        DeviceOwnership::ProductIndependent
    ));
}

#[cfg(feature = "sync-request")]
#[test]
fn request_failures_are_distinguished_by_variant() {
    let invalid = DummyProvider::request(request(Profile::CpuOnly, DeviceOwnership::Shared));
    assert!(matches!(invalid, Err(ContractError::InvalidCombination(_))));
    let unavailable = DummyProvider::request(request(
        Profile::Graphics,
        DeviceOwnership::ProductIndependent,
    ));
    assert!(matches!(
        unavailable,
        Err(ContractError::DeviceUnavailable(_))
    ));
}

#[test]
fn diagnostics_fields_read_clone_and_compare() {
    let device = dummy_device(DeviceOwnership::ProductIndependent);
    let d = device.diagnostics();
    let DeviceDiagnostics {
        adapter_name,
        backend_name,
    } = d.clone();
    let _: String = adapter_name;
    let _: &'static str = backend_name;
    assert_eq!(d, d.clone());
    let other = DeviceDiagnostics {
        adapter_name: "other".to_string(),
        backend_name: d.backend_name,
    };
    assert_ne!(d, other);
    let other_backend = DeviceDiagnostics {
        backend_name: "other-backend",
        ..d.clone()
    };
    assert_ne!(d, other_backend);
    assert_eq!(d.adapter_name, "dummy-adapter");
    assert_eq!(d.backend_name, "dummy-backend");
}

#[test]
fn device_exposes_capabilities_and_memory() {
    let device = dummy_device(DeviceOwnership::ProductIndependent);
    let feature = FeatureId("any");
    assert_eq!(device.query(feature), CapabilityLevel::S1);
    assert_eq!(device.limits(), &LIMITS);
    assert_eq!(
        device.query_ex(feature),
        CapabilityQuery {
            level: CapabilityLevel::S1,
            unsupported_reason: None,
            evidence: None::<CapabilityEvidence>,
        }
    );
    let buf = device
        .memory()
        .allocate(16, BufferUsage::STORAGE)
        .expect("allocate");
    assert_eq!(buf.size(), 16);
    device.memory().free(buf);
}

#[test]
fn device_exposes_the_command_queue() {
    let device = dummy_device(DeviceOwnership::ProductIndependent);
    let queue: &dyn CommandQueue = device.queue();
    let encoder = queue.create_encoder();
    let token = queue.submit(encoder, &[]).expect("submit");
    assert_eq!(queue.poll(token), CompletionState::Complete);
}

#[test]
fn default_compute_is_none_through_dyn_device() {
    let device = dummy_device(DeviceOwnership::ProductIndependent);
    assert!(device.compute().is_none());
}

#[cfg(feature = "graphics")]
#[test]
fn default_graphics_is_none_through_dyn_device() {
    let device = dummy_device(DeviceOwnership::ProductIndependent);
    assert!(device.graphics().is_none());
}

#[test]
fn default_textures_is_none_through_dyn_device() {
    let device = dummy_device(DeviceOwnership::ProductIndependent);
    assert!(device.textures().is_none());
}

// TASK-1423 のポインタ
#[test]
fn default_trace_status_is_not_recording() {
    let device = dummy_device(DeviceOwnership::ProductIndependent);
    assert_eq!(device.trace_status(), TraceStatus::NotRecording);
}

// wasm32 ではスレッドを作れないので、native だけで流す。
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn backend_device_ids_are_unique_and_never_zero_across_threads() {
    let handles: Vec<_> = (0..4)
        .map(|_| {
            std::thread::spawn(|| {
                (0..100)
                    .map(|_| fandhe_silicon_core::device::__backend_next_device_id().expect("id"))
                    .collect::<Vec<u64>>()
            })
        })
        .collect();
    let mut all = Vec::new();
    for handle in handles {
        all.extend(handle.join().expect("thread"));
    }
    assert!(all.iter().all(|id| *id >= 1));
    let total = all.len();
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), total);
}

// TASK-326 のポインタ: 追加の列を作る口の既定の本体。
#[test]
fn create_queue_is_unsupported_by_default() {
    let device = dummy_device(DeviceOwnership::Shared);
    assert_eq!(
        device
            .create_queue(&fandhe_silicon_core::execution::QueueDescriptor::default())
            .map(drop),
        Err(ContractError::Unsupported {
            op: "create_queue",
            backend: device.backend(),
        })
    );
}

// TASK-1417 のポインタ: 識別子の操作の既定の本体。
#[test]
fn identifiers_are_unsupported_by_default() {
    let device = dummy_device(DeviceOwnership::Shared);
    assert_eq!(
        device.registry_entry_id(),
        Err(ContractError::Unsupported {
            op: "registry_entry_id",
            backend: device.backend(),
        })
    );
    assert_eq!(
        device.fingerprint(),
        Err(ContractError::Unsupported {
            op: "fingerprint",
            backend: device.backend(),
        })
    );
}

// TASK-1417 のポインタ
#[test]
fn registry_entry_id_is_compared_and_hashed_by_value() {
    let values = [0, 1, u64::MAX];
    let mut seen = std::collections::HashSet::new();
    for value in values {
        let id = RegistryEntryId::from_u64(value);
        assert_eq!(id.as_u64(), value);
        assert_eq!(id, RegistryEntryId::from_u64(value));
        assert!(seen.insert(id));
        assert!(!seen.insert(RegistryEntryId::from_u64(value)));
    }
}
