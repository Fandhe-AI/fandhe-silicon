//! `Device::poll_device`・`Device::wait_device` を、ファイルの中だけの最小の device・試験用の device・包む型で、公開のパスだけで確かめる試験（TASK-1879）。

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
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{CompletionState, CompletionStateEx, ContractError};
use fandhe_silicon_core::execution::{
    CommandEncoder, CommandQueue, ImportedSemaphoreHandle, SubmitToken,
};
use fandhe_silicon_core::memory::{
    BufferHandle, BufferUsage, MapMode, MappedRange, MappedRangeMut, MemoryOps,
};
use fandhe_silicon_core::scoped_device::__backend_scoped;
use fandhe_silicon_core::stub_device::StubDeviceProvider;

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

/// `poll_device`・`wait_device` を上書きしない最小の device。
struct BareDevice {
    errors: fandhe_silicon_core::error_scope::ErrorRouter,
    backend: BackendKind,
    ownership: DeviceOwnership,
    memory: DummyMemory,
    queue: DummyQueue,
}

impl Capabilities for BareDevice {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        CapabilityLevel::S1
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

impl Device for BareDevice {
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
        self.backend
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
            adapter_name: "bare".to_string(),
            backend_name: "bare",
        }
    }
}

const BACKENDS: [BackendKind; 2] = [BackendKind::Metal, BackendKind::Vulkan];

fn bare(backend: BackendKind) -> BareDevice {
    BareDevice {
        errors: fandhe_silicon_core::error_scope::ErrorRouter::new(),
        backend,
        ownership: DeviceOwnership::Shared,
        memory: DummyMemory,
        queue: DummyQueue,
    }
}

fn stub(backend: BackendKind) -> Box<dyn Device> {
    StubDeviceProvider::request(DeviceRequest {
        backend,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    })
    .expect("device")
}

fn submit_one(device: &dyn Device) -> SubmitToken {
    let q = device.queue();
    q.submit(q.create_encoder(), &[]).expect("submit")
}

// CMD-175
#[test]
fn bare_device_poll_device_is_unknown() {
    for backend in BACKENDS {
        assert_eq!(bare(backend).poll_device(), CompletionStateEx::Unknown);
    }
}

// CMD-175
#[test]
fn stub_device_poll_device_is_complete_before_and_after_submit() {
    let d = stub(BackendKind::Vulkan);
    assert_eq!(d.poll_device(), CompletionStateEx::Complete);
    submit_one(d.as_ref());
    assert_eq!(d.poll_device(), CompletionStateEx::Complete);
}

// CMD-175
#[test]
fn scoped_device_poll_device_matches_inner() {
    let d = stub(BackendKind::Metal);
    let expected = d.poll_device();
    let scoped = __backend_scoped(d);
    assert_eq!(expected, CompletionStateEx::Complete);
    assert_eq!(scoped.poll_device(), expected);
}

// CMD-137
#[test]
fn unissued_token_is_lost_through_poll_and_poll_ex() {
    let d = stub(BackendKind::Vulkan);
    let mut unissued = submit_one(d.as_ref());
    unissued.sequence += 1;
    assert_eq!(d.queue().poll(unissued), CompletionState::Lost);
    assert_eq!(d.queue().poll_ex(unissued), CompletionStateEx::Lost);
}

#[cfg(feature = "native-blocking-wait")]
mod blocking {
    use super::*;
    use std::time::Duration;

    // CMD-175
    #[test]
    fn bare_device_wait_device_is_unsupported_with_its_backend() {
        for backend in BACKENDS {
            let d = bare(backend);
            for timeout in [None, Some(Duration::ZERO)] {
                assert_eq!(
                    d.wait_device(timeout),
                    Err(ContractError::Unsupported {
                        op: "wait_device",
                        backend,
                    })
                );
            }
        }
    }

    // CMD-175
    #[test]
    fn stub_device_wait_device_is_ok_before_and_after_submit() {
        let d = stub(BackendKind::Vulkan);
        assert_eq!(d.wait_device(None), Ok(()));
        submit_one(d.as_ref());
        assert_eq!(d.wait_device(None), Ok(()));
    }

    // CMD-175
    #[test]
    fn scoped_device_wait_device_matches_inner() {
        let d = stub(BackendKind::Metal);
        let expected = d.wait_device(None);
        let scoped = __backend_scoped(d);
        assert_eq!(expected, Ok(()));
        assert_eq!(scoped.wait_device(None), expected);
    }
}
