//! `Device::errors` が返す部品の公開テスト（TASK-140 のポインタのみ）。
//!
//! 試験用のダミーの device はこのファイルの中だけにあり、公開 API ではない。機材には触れない。
//! 確かめるもの: 呼び出しごとに同じ部品が返ること、`dyn Device` 越しに口を登録して配送できること、
//! device どうしで範囲が共有されないこと、`StubDevice` が部品を持つだけで操作の失敗を範囲へ入れないこと。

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

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{Device, DeviceDiagnostics, DeviceOwnership};
use fandhe_silicon_core::error::{CompletionState, ContractError};
use fandhe_silicon_core::error_scope::{
    ErrorFilter, ErrorRouter, ErrorScopes, UncapturedErrorNotify,
};
use fandhe_silicon_core::execution::{
    CommandEncoder, CommandQueue, ImportedSemaphoreHandle, SubmitToken,
};
use fandhe_silicon_core::memory::{
    BufferHandle, BufferUsage, MapMode, MappedRange, MappedRangeMut, MemoryOps,
};

const LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 1 << 20,
    max_dispatch_dims: [64, 64, 64],
    max_texture_size: 2048,
};

/// 受けた引数をそのままハンドルへ渡す最小のメモリ操作。記憶域は確保しない。
struct DummyMemory;

/// 対応付けを持たない試験用の型が返す `Unsupported`。
fn map_unsupported(op: &'static str) -> ContractError {
    ContractError::Unsupported {
        op,
        backend: BackendKind::Metal,
    }
}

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

    #[cfg(not(target_arch = "wasm32"))]
    fn map_async(
        &self,
        _: &BufferHandle,
        _: MapMode,
        _: u64,
        _: u64,
        callback: Box<dyn FnOnce(Result<(), ContractError>) + Send>,
    ) {
        callback(Err(map_unsupported("map_async")));
    }

    #[cfg(target_arch = "wasm32")]
    fn map_async(
        &self,
        _: &BufferHandle,
        _: MapMode,
        _: u64,
        _: u64,
        callback: Box<dyn FnOnce(Result<(), ContractError>)>,
    ) {
        callback(Err(map_unsupported("map_async")));
    }

    fn unmap(&self, _: &mut BufferHandle) -> Result<(), ContractError> {
        Err(map_unsupported("unmap"))
    }

    fn mapped_range<'a>(
        &'a self,
        _: &'a BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<MappedRange<'a>, ContractError> {
        Err(map_unsupported("mapped_range"))
    }

    fn mapped_range_mut<'a>(
        &'a self,
        _: &'a mut BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<MappedRangeMut<'a>, ContractError> {
        Err(map_unsupported("mapped_range_mut"))
    }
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

/// 欄に部品を持つだけのダミーの device。
struct DummyDevice {
    errors: ErrorRouter,
    ownership: DeviceOwnership,
    memory: DummyMemory,
    queue: DummyQueue,
}

impl DummyDevice {
    fn new() -> Self {
        Self {
            errors: ErrorRouter::new(),
            ownership: DeviceOwnership::ProductIndependent,
            memory: DummyMemory,
            queue: DummyQueue,
        }
    }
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
    fn errors(&self) -> &ErrorRouter {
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

fn invalid() -> ContractError {
    ContractError::InvalidArgument("x".to_string())
}

// DEV-174
#[test]
fn errors_returns_the_same_router_every_time() {
    let device = DummyDevice::new();
    let scope = device.errors().push_error_scope(ErrorFilter::Validation);
    let error = invalid();
    device
        .errors()
        .record_returned(ErrorFilter::of(&error), &error);
    assert_eq!(scope.pop(), Ok(Some(error)));
}

// DEV-173
#[test]
fn the_router_is_reachable_through_dyn_device() {
    let device: Box<dyn Device> = Box::new(DummyDevice::new());
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&calls);
    device
        .errors()
        .set_uncaptured_error_callback(Box::new(move |_| {
            seen.fetch_add(1, Ordering::SeqCst);
        }));
    device.errors().deliver_uncaptured(invalid());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

// DEV-174
#[test]
fn two_devices_do_not_share_scopes() {
    let a = DummyDevice::new();
    let b = DummyDevice::new();
    let scope = a.errors().push_error_scope(ErrorFilter::Validation);
    let error = invalid();
    b.errors().record_returned(ErrorFilter::of(&error), &error);
    assert_eq!(scope.pop(), Ok(None));
}

// DEV-174
#[cfg(feature = "test-support")]
#[test]
fn stub_device_only_holds_the_router() {
    use fandhe_silicon_core::device::{DeviceProvider, DeviceRequest, Profile};
    use fandhe_silicon_core::stub_device::StubDeviceProvider;

    let request = || DeviceRequest {
        backend: BackendKind::Vulkan,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    };
    let device = StubDeviceProvider::request(request()).unwrap();
    let other = StubDeviceProvider::request(request()).unwrap();
    let buffer = other
        .memory()
        .allocate(16, BufferUsage::STORAGE)
        .expect("allocate on the other device");
    let outer = device.errors().push_error_scope(ErrorFilter::Validation);
    let middle = device.errors().push_error_scope(ErrorFilter::OutOfMemory);
    let inner = device.errors().push_error_scope(ErrorFilter::Internal);
    assert!(device.memory().upload(&buffer, 0, &[0; 4]).is_err());
    assert_eq!(inner.pop(), Ok(None));
    assert_eq!(middle.pop(), Ok(None));
    assert_eq!(outer.pop(), Ok(None));
}
