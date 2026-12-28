//! `as_custom` が利用者の実装した device を具体型へ戻すことの公開テスト（TASK-2929）。
//!
//! 試験用のダミーの device はこのファイルの中だけにあり、公開 API ではない。
//! 確かめるもの: 型が合えば `Some`・違えば `None`、`Box<dyn Device>` 越しでも同じ結果になること。
//! feature ごとに、試験用の device の戻し・拡張の口を上書きしない型の既定の返し・`run_f32_probe` への受け渡しを確かめる。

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
use fandhe_silicon_core::device::{Device, DeviceDiagnostics, DeviceOwnership, as_custom};
use fandhe_silicon_core::error::{CompletionState, ContractError};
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

/// 利用者が実装した device を模す型。`tag` で値を見分ける。
struct MyDevice {
    tag: u32,
    memory: DummyMemory,
    queue: DummyQueue,
    errors: fandhe_silicon_core::error_scope::ErrorRouter,
}

/// `MyDevice` とは別の利用者の型。
struct OtherDevice {
    memory: DummyMemory,
    queue: DummyQueue,
    errors: fandhe_silicon_core::error_scope::ErrorRouter,
}

static OWNERSHIP: DeviceOwnership = DeviceOwnership::ProductIndependent;

macro_rules! impl_device {
    ($t:ty) => {
        impl Capabilities for $t {
            fn query(&self, _: FeatureId) -> CapabilityLevel {
                CapabilityLevel::S1
            }

            fn limits(&self) -> &LimitsTable {
                &LIMITS
            }
        }

        impl Device for $t {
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
                &OWNERSHIP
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
                    adapter_name: "custom-adapter".to_string(),
                    backend_name: "custom-backend",
                }
            }
        }
    };
}

impl_device!(MyDevice);
impl_device!(OtherDevice);

fn my(tag: u32) -> MyDevice {
    MyDevice {
        tag,
        memory: DummyMemory,
        queue: DummyQueue,
        errors: fandhe_silicon_core::error_scope::ErrorRouter::new(),
    }
}

fn other() -> OtherDevice {
    OtherDevice {
        memory: DummyMemory,
        queue: DummyQueue,
        errors: fandhe_silicon_core::error_scope::ErrorRouter::new(),
    }
}

#[test]
fn matching_type_returns_some_and_other_type_returns_none() {
    let dev = my(7);
    let d: &dyn Device = &dev;
    let got = as_custom::<MyDevice>(d).expect("same type");
    assert_eq!(got.tag, 7);
    assert!(std::ptr::eq(got, &dev));
    assert!(as_custom::<OtherDevice>(d).is_none());
    let o = other();
    assert!(as_custom::<MyDevice>(&o).is_none());
    assert!(as_custom::<OtherDevice>(&o).is_some());
}

#[test]
fn boxed_device_gives_the_same_result() {
    let boxed: Box<dyn Device> = Box::new(my(3));
    assert_eq!(as_custom::<MyDevice>(&*boxed).map(|d| d.tag), Some(3));
    assert!(as_custom::<OtherDevice>(&*boxed).is_none());
}

#[test]
fn two_values_of_the_same_type_both_return_some() {
    let (a, b) = (my(1), my(2));
    assert_eq!(as_custom::<MyDevice>(&a).map(|d| d.tag), Some(1));
    assert_eq!(as_custom::<MyDevice>(&b).map(|d| d.tag), Some(2));
}

#[cfg(feature = "test-support")]
#[test]
fn stub_device_is_returned_as_its_own_type_only() {
    use fandhe_silicon_core::device::{DeviceRequest, Profile};
    use fandhe_silicon_core::stub_device::StubDevice;

    let stub = StubDevice::new(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    });
    assert!(as_custom::<StubDevice>(&stub).is_some());
    assert!(as_custom::<MyDevice>(&stub).is_none());
    assert!(as_custom::<StubDevice>(&my(1)).is_none());
}

#[cfg(feature = "fault-injection")]
#[test]
fn device_without_fault_hooks_gets_the_default_error() {
    use fandhe_silicon_core::fault::{HookFault, inject};

    let dev = my(1);
    assert!(matches!(
        inject(dev.fault_hooks(), HookFault::OpenGate),
        Err(ContractError::UnsupportedExtensionDefault { op: "fault_hooks" })
    ));
}

#[cfg(feature = "native-blocking-wait")]
#[test]
fn device_without_native_kernels_gets_unsupported_from_the_probe() {
    use fandhe_silicon_core::native_kernel::{
        NativeKernelOp, NativeKernelRequest, NativeKernelRoute, run_f32_probe,
    };

    let dev = my(1);
    let request = NativeKernelRequest {
        op: NativeKernelOp::SubgroupSumF32,
        route: NativeKernelRoute::GpuEmulated,
        n: 4,
        m: None,
    };
    match run_f32_probe(&dev, &request, &[1.0; 4]) {
        Err(ContractError::Unsupported { op, .. }) => assert_eq!(op, "subgroup_sum_f32"),
        other => panic!("unexpected {other:?}"),
    }
}
