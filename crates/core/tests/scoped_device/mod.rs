//! `scoped_device_forward` の試験の部品（TASK-140 のポインタのみ）。
//!
//! 全 method を自分で持つ device `Counted` と、操作の表。機材には触れない。

#![allow(dead_code)]

use std::cell::RefCell;
use std::rc::Rc;

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, KeyList, LimitsTable,
};
use fandhe_silicon_core::compute_extension::{
    MemoryOrder, MemoryScope, SyncCombination, SyncOperation,
};
use fandhe_silicon_core::device::{Device, DeviceDiagnostics, DeviceOwnership};
use fandhe_silicon_core::error::{CompletionState, CompletionStateEx, ContractError, RetryPolicy};
use fandhe_silicon_core::error_scope::ErrorRouter;
use fandhe_silicon_core::execution::{
    Binding, CommandEncoder, CommandQueue, ConstantBinding, GpuTiming, ImportedSemaphoreHandle,
    OperandSpec, PipelineHandle, SubmitToken, ThreadgroupMemory,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MemoryOps};
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_features::TextureFormatFeatures;

pub const LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 1 << 20,
    max_dispatch_dims: [64, 64, 64],
    max_texture_size: 2048,
};

/// 呼ばれた method の名前を順に記録する入れ物。
pub type Log = Rc<RefCell<Vec<&'static str>>>;

/// 全 method を自分で持つ device。操作は `ops`、口や情報の取得は `gets` に記録する。
pub struct Counted {
    pub errors: ErrorRouter,
    pub ownership: DeviceOwnership,
    pub fail: Option<ContractError>,
    pub ops: Log,
    pub gets: Log,
}

impl Counted {
    pub fn new(fail: Option<ContractError>) -> (Self, Log, Log) {
        let ops = Log::default();
        let gets = Log::default();
        let device = Self {
            errors: ErrorRouter::new(),
            ownership: DeviceOwnership::Shared,
            fail,
            ops: Rc::clone(&ops),
            gets: Rc::clone(&gets),
        };
        (device, ops, gets)
    }

    fn op(&self, name: &'static str) {
        self.ops.borrow_mut().push(name);
    }

    fn get(&self, name: &'static str) {
        self.gets.borrow_mut().push(name);
    }

    /// 仕込んだ失敗があればそれを、無ければ `ok` を返す。
    fn result<T>(&self, ok: T) -> Result<T, ContractError> {
        match &self.fail {
            Some(e) => Err(e.clone()),
            None => Ok(ok),
        }
    }
}

impl Capabilities for Counted {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        self.op("query");
        CapabilityLevel::S1
    }

    fn limits(&self) -> &LimitsTable {
        self.op("limits");
        &LIMITS
    }

    fn query_ex(&self, _: FeatureId) -> CapabilityQuery {
        self.op("query_ex");
        CapabilityQuery {
            level: CapabilityLevel::S1,
            unsupported_reason: None,
            evidence: None,
        }
    }

    fn query_list(&self, _: KeyList) -> Vec<(FeatureId, CapabilityQuery)> {
        self.op("query_list");
        Vec::new()
    }

    fn query_sync_combination(&self, _: SyncCombination) -> CapabilityQuery {
        self.op("query_sync_combination");
        CapabilityQuery {
            level: CapabilityLevel::S1,
            unsupported_reason: None,
            evidence: None,
        }
    }

    fn texture_format_features(&self, _: TextureFormat) -> TextureFormatFeatures {
        self.op("texture_format_features");
        TextureFormatFeatures::capture_failed()
    }
}

impl MemoryOps for Counted {
    fn allocate(&self, byte_len: u64, usage: BufferUsage) -> Result<BufferHandle, ContractError> {
        self.op("allocate");
        self.result(BufferHandle::__backend_new(1, 11, 1, byte_len, usage))
    }

    fn upload(&self, _: &BufferHandle, _: u64, _: &[u8]) -> Result<(), ContractError> {
        self.op("upload");
        self.result(())
    }

    #[cfg(feature = "native-blocking-wait")]
    fn download_blocking(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<Vec<u8>, ContractError> {
        self.op("download_blocking");
        self.result(vec![1, 2, 3])
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn download_async(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
    ) {
        self.op("download_async");
        callback(self.result(vec![9]));
    }

    #[cfg(target_arch = "wasm32")]
    fn download_async(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>)>,
    ) {
        self.op("download_async");
        callback(self.result(vec![9]));
    }

    fn free(&self, _: BufferHandle) {
        self.op("free");
    }

    fn copy_buffer_to_buffer(
        &self,
        _: &mut CommandEncoder,
        _: &BufferHandle,
        _: u64,
        _: &BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<(), ContractError> {
        self.op("copy_buffer_to_buffer");
        self.result(())
    }

    fn clear_buffer(
        &self,
        _: &mut CommandEncoder,
        _: &BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<(), ContractError> {
        self.op("clear_buffer");
        self.result(())
    }

    fn pending_release_count(&self) -> Option<u64> {
        self.op("pending_release_count");
        Some(5)
    }
}

impl CommandQueue for Counted {
    fn create_encoder(&self) -> CommandEncoder {
        self.op("create_encoder");
        CommandEncoder::__backend_new(42, None)
    }

    fn submit(
        &self,
        _: CommandEncoder,
        _: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.op("submit");
        self.result(SubmitToken::__backend_new(1, 101, 1))
    }

    fn submit_many(
        &self,
        _: Vec<CommandEncoder>,
        _: &[SubmitToken],
        _: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.op("submit_many");
        self.result(SubmitToken::__backend_new(1, 102, 1))
    }

    fn poll(&self, _: SubmitToken) -> CompletionState {
        self.op("poll");
        CompletionState::Complete
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn on_complete(&self, _: SubmitToken, callback: Box<dyn FnOnce(CompletionState) + Send>) {
        self.op("on_complete");
        callback(CompletionState::Complete);
    }

    #[cfg(target_arch = "wasm32")]
    fn on_complete(&self, _: SubmitToken, callback: Box<dyn FnOnce(CompletionState)>) {
        self.op("on_complete");
        callback(CompletionState::Complete);
    }

    #[cfg(feature = "native-blocking-wait")]
    fn wait_blocking(
        &self,
        _: SubmitToken,
        _: Option<std::time::Duration>,
    ) -> Result<(), ContractError> {
        self.op("wait_blocking");
        self.result(())
    }

    fn poll_ex(&self, _: SubmitToken) -> CompletionStateEx {
        self.op("poll_ex");
        CompletionStateEx::Complete
    }

    fn submit_ex(
        &self,
        _: CommandEncoder,
        _: &[ImportedSemaphoreHandle],
        _: RetryPolicy,
    ) -> Result<SubmitToken, ContractError> {
        self.op("submit_ex");
        self.result(SubmitToken::__backend_new(1, 103, 1))
    }

    #[cfg(feature = "ext-interop")]
    fn submit_exportable(
        &self,
        _: CommandEncoder,
        _: &[ImportedSemaphoreHandle],
        _: bool,
    ) -> Result<SubmitToken, ContractError> {
        self.op("submit_exportable");
        self.result(SubmitToken::__backend_new(1, 104, 1))
    }

    fn gpu_timing(&self, _: SubmitToken) -> GpuTiming {
        self.op("gpu_timing");
        GpuTiming::Reclaimed
    }

    fn dispatch_ex(
        &self,
        _: &mut CommandEncoder,
        _: &PipelineHandle,
        _: &[Binding<'_>],
        _: &[ConstantBinding<'_>],
        _: [u32; 3],
        _: [u32; 3],
        _: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.op("dispatch_ex");
        self.result(())
    }

    fn dispatch(
        &self,
        _: &mut CommandEncoder,
        _: &PipelineHandle,
        _: &[Binding<'_>],
        _: [u32; 3],
    ) -> Result<(), ContractError> {
        self.op("dispatch");
        self.result(())
    }

    fn max_buffer_bytes(&self) -> u64 {
        self.op("max_buffer_bytes");
        4096
    }

    fn dispatch_checked(
        &self,
        _: &mut CommandEncoder,
        _: &PipelineHandle,
        _: &[Binding<'_>],
        _: &[ConstantBinding<'_>],
        _: &[OperandSpec<'_>],
        _: [u32; 3],
        _: [u32; 3],
        _: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.op("dispatch_checked");
        self.result(())
    }
}

impl Device for Counted {
    fn backend(&self) -> BackendKind {
        self.get("backend");
        BackendKind::Vulkan
    }

    fn ownership(&self) -> &DeviceOwnership {
        self.get("ownership");
        &self.ownership
    }

    fn generation(&self) -> u64 {
        self.get("generation");
        7
    }

    fn memory(&self) -> &dyn MemoryOps {
        self.get("memory");
        self
    }

    fn queue(&self) -> &dyn CommandQueue {
        self.get("queue");
        self
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        self.get("diagnostics");
        DeviceDiagnostics {
            adapter_name: "counted-adapter".to_string(),
            backend_name: "counted-backend",
        }
    }

    fn errors(&self) -> &ErrorRouter {
        &self.errors
    }

    fn compute(&self) -> Option<&dyn fandhe_silicon_core::execution::ComputeOps> {
        self.get("compute");
        None
    }

    #[cfg(feature = "graphics")]
    fn graphics(&self) -> Option<&dyn fandhe_silicon_core::graphics::GraphicsOps> {
        self.get("graphics");
        None
    }

    #[cfg(feature = "ext-interop")]
    fn external_interop(&self) -> Option<&dyn fandhe_silicon_core::interop::ExternalInterop> {
        self.get("external_interop");
        None
    }

    #[cfg(feature = "ext-interop")]
    fn physical_gpu_id(&self) -> Option<fandhe_silicon_core::interop::PhysicalGpuId> {
        self.get("physical_gpu_id");
        Some(fandhe_silicon_core::interop::PhysicalGpuId {
            device_uuid: [3; 16],
            driver_uuid: None,
        })
    }

    #[cfg(feature = "fault-injection")]
    fn fault_hooks(&self) -> Option<&dyn fandhe_silicon_core::fault::FaultHooks> {
        self.get("fault_hooks");
        None
    }

    fn textures(&self) -> Option<&dyn fandhe_silicon_core::texture::TextureOps> {
        self.get("textures");
        None
    }

    fn query_sets(&self) -> Option<&dyn fandhe_silicon_core::query_set::QuerySetOps> {
        self.get("query_sets");
        None
    }

    #[cfg(feature = "native-blocking-wait")]
    fn native_kernels(&self) -> Option<&dyn fandhe_silicon_core::native_kernel::NativeKernelOps> {
        self.get("native_kernels");
        None
    }

    #[cfg(feature = "artifact-inspection")]
    fn artifact_hooks(&self) -> Option<&dyn fandhe_silicon_core::artifact::ArtifactHooks> {
        self.get("artifact_hooks");
        None
    }

    fn destroy(self: Box<Self>) {
        self.op("destroy");
    }
}

pub type Failable = (&'static str, fn(&dyn Device) -> Result<(), ContractError>);
pub type Other = (&'static str, fn(&dyn Device));

fn buffer() -> BufferHandle {
    BufferHandle::__backend_new(1, 1, 1, 64, BufferUsage::STORAGE)
}

fn pipeline() -> PipelineHandle {
    PipelineHandle::__backend_new(1, 1)
}

fn token() -> SubmitToken {
    SubmitToken::__backend_new(1, 1, 1)
}

fn encoder() -> CommandEncoder {
    CommandEncoder::__backend_new(1, None)
}

/// `Result` を返す操作の表。値は捨てて `Ok(())` に揃える。
pub fn failable() -> Vec<Failable> {
    #[cfg_attr(
        not(any(feature = "native-blocking-wait", feature = "ext-interop")),
        allow(unused_mut)
    )]
    let mut rows: Vec<Failable> = vec![
        ("allocate", |d| {
            d.memory().allocate(8, BufferUsage::STORAGE).map(drop)
        }),
        ("upload", |d| d.memory().upload(&buffer(), 0, &[0; 4])),
        ("copy_buffer_to_buffer", |d| {
            d.memory()
                .copy_buffer_to_buffer(&mut encoder(), &buffer(), 0, &buffer(), 0, 4)
        }),
        ("clear_buffer", |d| {
            d.memory().clear_buffer(&mut encoder(), &buffer(), 0, 4)
        }),
        ("submit", |d| d.queue().submit(encoder(), &[]).map(drop)),
        ("submit_many", |d| {
            d.queue().submit_many(vec![encoder()], &[], &[]).map(drop)
        }),
        ("submit_ex", |d| {
            d.queue()
                .submit_ex(encoder(), &[], RetryPolicy::NotIdempotent)
                .map(drop)
        }),
        ("dispatch_ex", |d| {
            d.queue().dispatch_ex(
                &mut encoder(),
                &pipeline(),
                &[],
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            )
        }),
        ("dispatch", |d| {
            d.queue()
                .dispatch(&mut encoder(), &pipeline(), &[], [1, 1, 1])
        }),
        ("dispatch_checked", |d| {
            d.queue().dispatch_checked(
                &mut encoder(),
                &pipeline(),
                &[],
                &[],
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            )
        }),
    ];
    #[cfg(feature = "native-blocking-wait")]
    {
        rows.push(("download_blocking", |d| {
            d.memory().download_blocking(&buffer(), 0, 4).map(drop)
        }));
        rows.push(("wait_blocking", |d| d.queue().wait_blocking(token(), None)));
    }
    #[cfg(feature = "ext-interop")]
    rows.push(("submit_exportable", |d| {
        d.queue().submit_exportable(encoder(), &[], true).map(drop)
    }));
    rows
}

/// `Result` を返さない操作の表。
pub fn others() -> Vec<Other> {
    vec![
        ("download_async", |d| {
            d.memory().download_async(&buffer(), 0, 4, Box::new(|_| {}))
        }),
        ("free", |d| d.memory().free(buffer())),
        ("pending_release_count", |d| {
            let _ = d.memory().pending_release_count();
        }),
        ("create_encoder", |d| {
            let _ = d.queue().create_encoder();
        }),
        ("poll", |d| {
            let _ = d.queue().poll(token());
        }),
        ("poll_ex", |d| {
            let _ = d.queue().poll_ex(token());
        }),
        ("on_complete", |d| {
            d.queue().on_complete(token(), Box::new(|_| {}))
        }),
        ("gpu_timing", |d| {
            let _ = d.queue().gpu_timing(token());
        }),
        ("max_buffer_bytes", |d| {
            let _ = d.queue().max_buffer_bytes();
        }),
        ("query", |d| {
            let _ = d.query(FeatureId("k"));
        }),
        ("limits", |d| {
            let _ = d.limits();
        }),
        ("query_ex", |d| {
            let _ = d.query_ex(FeatureId("k"));
        }),
        ("query_list", |d| {
            let _ = d.query_list(KeyList::Features);
        }),
        ("query_sync_combination", |d| {
            let _ = d.query_sync_combination(SyncCombination {
                operation: SyncOperation::Barrier,
                scope: MemoryScope::Device,
                order: MemoryOrder::Relaxed,
            });
        }),
        ("texture_format_features", |d| {
            let _ = d.texture_format_features(TextureFormat::Rgba8Unorm);
        }),
    ]
}
