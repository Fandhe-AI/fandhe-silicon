//! `Device::external_interop`・`Device::physical_gpu_id` の既定と上書きを別の crate から固定する公開テスト（TASK-717）。
//!
//! 試験用のダミーの device はこのファイルの中だけにあり、公開 API ではない。機材には触れない。
//! 確かめるもの: 上書きしない device では `Box<dyn Device>` 越しに両方とも `None`（取得できない扱い）、
//! 上書きした device では `Some` が届くこと。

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

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{Device, DeviceDiagnostics, DeviceOwnership};
use fandhe_silicon_core::error::{CompletionState, ContractError};
use fandhe_silicon_core::execution::{
    CommandEncoder, CommandQueue, ImportedSemaphoreHandle, SubmitToken,
};
use fandhe_silicon_core::interop::{
    ExternalInterop, ExternalMemoryHandle, ExternalSemaphoreHandle, PhysicalGpuId,
};
use fandhe_silicon_core::memory::{
    BufferHandle, BufferUsage, MapMode, MappedRange, MappedRangeMut, MemoryOps,
};

const LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 1 << 20,
    max_dispatch_dims: [64, 64, 64],
    max_texture_size: 2048,
};

const GPU: PhysicalGpuId = PhysicalGpuId {
    device_uuid: [3; 16],
    driver_uuid: None,
};

struct NoMemory;

/// 対応付けを持たない試験用の型が返す `Unsupported`。
fn map_unsupported(op: &'static str) -> ContractError {
    ContractError::Unsupported {
        op,
        backend: BackendKind::Metal,
    }
}

impl MemoryOps for NoMemory {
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

struct Interop;

impl ExternalInterop for Interop {
    fn export_memory(&self, _: &BufferHandle) -> Result<ExternalMemoryHandle, ContractError> {
        Ok(ExternalMemoryHandle::__backend_new(1, false, Some(GPU)))
    }

    fn import_memory(
        &self,
        _: ExternalMemoryHandle,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        Ok(BufferHandle::__backend_new(0, 1, 1, byte_len, usage))
    }

    fn export_semaphore(&self, _: SubmitToken) -> Result<ExternalSemaphoreHandle, ContractError> {
        Ok(ExternalSemaphoreHandle::__backend_new(1, false))
    }

    fn import_semaphore(
        &self,
        _: ExternalSemaphoreHandle,
    ) -> Result<ImportedSemaphoreHandle, ContractError> {
        Ok(ImportedSemaphoreHandle::__backend_new(1))
    }
}

/// 何も投入しない最小の投入の窓口。
struct NoQueue;

impl CommandQueue for NoQueue {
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

/// 相互運用の口を上書きするかを選べるダミーの device。
struct DummyDevice {
    errors: fandhe_silicon_core::error_scope::ErrorRouter,
    overrides: bool,
    interop: Interop,
    ownership: DeviceOwnership,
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
        &NoMemory
    }

    fn queue(&self) -> &dyn CommandQueue {
        &NoQueue
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        DeviceDiagnostics {
            adapter_name: "dummy".to_string(),
            backend_name: "dummy",
        }
    }

    fn external_interop(&self) -> Option<&dyn ExternalInterop> {
        self.overrides
            .then_some(&self.interop as &dyn ExternalInterop)
    }

    fn physical_gpu_id(&self) -> Option<PhysicalGpuId> {
        self.overrides.then_some(GPU)
    }
}

/// 両方の口を上書きしない device。既定の本体が使われる。
struct DefaultDevice {
    errors: fandhe_silicon_core::error_scope::ErrorRouter,
    ownership: DeviceOwnership,
}

impl Capabilities for DefaultDevice {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        CapabilityLevel::S1
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

impl Device for DefaultDevice {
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
        &NoMemory
    }

    fn queue(&self) -> &dyn CommandQueue {
        &NoQueue
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        DeviceDiagnostics {
            adapter_name: "default".to_string(),
            backend_name: "default",
        }
    }
}

#[test]
fn defaults_are_none_through_dyn_device() {
    let device: Box<dyn Device> = Box::new(DefaultDevice {
        errors: fandhe_silicon_core::error_scope::ErrorRouter::new(),
        ownership: DeviceOwnership::ProductIndependent,
    });
    assert!(device.external_interop().is_none());
    assert!(device.physical_gpu_id().is_none());
}

#[test]
fn overridden_accessors_reach_through_dyn_device() {
    let device: Box<dyn Device> = Box::new(DummyDevice {
        errors: fandhe_silicon_core::error_scope::ErrorRouter::new(),
        overrides: true,
        interop: Interop,
        ownership: DeviceOwnership::ProductIndependent,
    });
    assert_eq!(device.physical_gpu_id(), Some(GPU));
    let interop = device.external_interop().expect("interop");
    let buffer = BufferHandle::__backend_new(0, 1, 1, 8, BufferUsage::EXPORTABLE);
    let handle = interop.export_memory(&buffer).expect("export");
    assert_eq!(handle.__backend_source_gpu(), Some(&GPU));
}

#[test]
fn overriding_device_can_still_report_none() {
    let device = DummyDevice {
        errors: fandhe_silicon_core::error_scope::ErrorRouter::new(),
        overrides: false,
        interop: Interop,
        ownership: DeviceOwnership::ProductIndependent,
    };
    assert!(device.external_interop().is_none());
    assert!(device.physical_gpu_id().is_none());
}
