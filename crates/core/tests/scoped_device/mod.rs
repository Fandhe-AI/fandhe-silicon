//! `scoped_device_forward` の試験の部品（TASK-140 のポインタのみ）。
//!
//! 全 method を自分で持つ device `Counted` と、操作の表。機材には触れない。

#![allow(dead_code)]

use std::cell::RefCell;
use std::rc::Rc;

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, KeyList, LimitsTable,
};
use fandhe_silicon_core::capability_requirement::Requirement;
use fandhe_silicon_core::compile_diagnostic::{CompileDiagnostic, DiagnosticSeverity};
use fandhe_silicon_core::compute_extension::{ComputeExtensionValues, PipelineExtensionValues};
use fandhe_silicon_core::compute_extension::{
    MemoryOrder, MemoryScope, SyncCombination, SyncOperation,
};
use fandhe_silicon_core::device::{Device, DeviceDiagnostics, DeviceOwnership};
use fandhe_silicon_core::error::{CompletionState, CompletionStateEx, ContractError, RetryPolicy};
use fandhe_silicon_core::error_scope::ErrorRouter;
use fandhe_silicon_core::execution::{
    Binding, BindingLayout, CacheKey, CommandEncoder, CommandQueue, ComputeOps, ConstantBinding,
    GpuTiming, ImportedSemaphoreHandle, OperandSpec, PipelineHandle, PipelineInput, SubmitToken,
    ThreadgroupMemory,
};
#[cfg(feature = "ext-interop")]
use fandhe_silicon_core::interop::{
    ExternalImageDescriptor, ExternalImageFormat, ExternalImageHandle, ExternalImageLayout,
    ExternalImageTiling, ExternalInterop, ExternalMemoryHandle, ExternalSemaphoreHandle,
    ImportedImageHandle,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MemoryOps};
#[cfg(feature = "native-blocking-wait")]
use fandhe_silicon_core::native_kernel::{
    NativeKernelOp, NativeKernelOps, NativeKernelRequest, NativeKernelRoute,
};
use fandhe_silicon_core::query_set::{QuerySetDescriptor, QuerySetHandle, QuerySetOps, QueryType};
use fandhe_silicon_core::sampler::{SamplerDescriptor, SamplerHandle};
use fandhe_silicon_core::texture::{
    TextureDescriptor, TextureDimension, TextureExtent, TextureHandle, TextureOps, TextureUsage,
    TextureView,
};
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_features::TextureFormatFeatures;

pub const LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 1 << 20,
    max_dispatch_dims: [64, 64, 64],
    max_texture_size: 2048,
};

/// 呼ばれた method の名前を順に記録する入れ物。
pub type Log = Rc<RefCell<Vec<&'static str>>>;

/// 任意の口の出し方。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Ports {
    /// 常に `Some`。
    All,
    /// 常に `None`。
    Nothing,
    /// 同じ口の 1 回目だけ `Some`（`gets` の同名の数で数える）。
    FirstOnly,
}

/// 全 method を自分で持つ device。操作は `ops`、口や情報の取得は `gets` に記録する。
pub struct Counted {
    pub errors: ErrorRouter,
    pub ownership: DeviceOwnership,
    pub fail: Option<ContractError>,
    pub ops: Log,
    pub gets: Log,
    pub ports: Ports,
    /// 同じ型の引数が並ぶ操作が受けた値。
    pub args: Rc<RefCell<Vec<u64>>>,
}

impl Counted {
    pub fn new(fail: Option<ContractError>) -> (Self, Log, Log) {
        Self::with_ports(fail, Ports::All)
    }

    pub fn with_ports(fail: Option<ContractError>, ports: Ports) -> (Self, Log, Log) {
        let ops = Log::default();
        let gets = Log::default();
        let device = Self {
            errors: ErrorRouter::new(),
            ownership: DeviceOwnership::Shared,
            fail,
            ops: Rc::clone(&ops),
            gets: Rc::clone(&gets),
            ports,
            args: Rc::default(),
        };
        (device, ops, gets)
    }

    fn op(&self, name: &'static str) {
        self.ops.borrow_mut().push(name);
    }

    fn get(&self, name: &'static str) {
        self.gets.borrow_mut().push(name);
    }

    /// 口の名前を `gets` に記録し、この呼び出しで口を出すかを返す。
    fn port(&self, name: &'static str) -> bool {
        let before = self.gets.borrow().iter().filter(|n| **n == name).count();
        self.get(name);
        match self.ports {
            Ports::All => true,
            Ports::Nothing => false,
            Ports::FirstOnly => before == 0,
        }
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

impl ComputeOps for Counted {
    fn create_pipeline(
        &self,
        _: PipelineInput<'_>,
        _: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        self.op("create_pipeline");
        self.result(PipelineHandle::__backend_new(51, 11))
    }

    fn compute_extension_values(&self) -> ComputeExtensionValues {
        self.op("compute_extension_values");
        ComputeExtensionValues::new().with_max_cluster_size(8)
    }

    fn compute_pipeline_extension_values(
        &self,
        _: &PipelineHandle,
        _: [u32; 3],
        _: &[ThreadgroupMemory],
    ) -> Result<PipelineExtensionValues, ContractError> {
        self.op("compute_pipeline_extension_values");
        self.result(PipelineExtensionValues::new().with_max_cluster_size(4))
    }

    fn create_pipeline_checked(
        &self,
        _: PipelineInput<'_>,
        _: &BindingLayout,
        _: &[OperandSpec<'_>],
    ) -> Result<PipelineHandle, ContractError> {
        self.op("create_pipeline_checked");
        self.result(PipelineHandle::__backend_new(52, 11))
    }

    fn create_pipeline_with_requirements(
        &self,
        _: PipelineInput<'_>,
        _: &BindingLayout,
        _: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        self.op("create_pipeline_with_requirements");
        self.result(PipelineHandle::__backend_new(53, 11))
    }

    fn create_pipeline_checked_with_requirements(
        &self,
        _: PipelineInput<'_>,
        _: &BindingLayout,
        _: &[OperandSpec<'_>],
        _: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        self.op("create_pipeline_checked_with_requirements");
        self.result(PipelineHandle::__backend_new(54, 11))
    }

    fn pipeline_cache_key(&self, _: &PipelineInput<'_>, bounds_checked: bool) -> Option<CacheKey> {
        self.op("pipeline_cache_key");
        Some(cache_key(bounds_checked))
    }

    fn compile_diagnostics(
        &self,
        _: PipelineInput<'_>,
        _: &BindingLayout,
    ) -> Result<Vec<CompileDiagnostic>, ContractError> {
        self.op("compile_diagnostics");
        self.result(diagnostics())
    }
}

/// `pipeline_cache_key` が返す値。
pub fn cache_key(bounds_checked: bool) -> CacheKey {
    CacheKey {
        source_hash: 77,
        compiler_id: "counted",
        compiler_version: 1,
        target: "t",
        options_hash: 2,
        bounds_checked,
        specialization_hash: 3,
        driver_version: Some(4),
    }
}

/// `compile_diagnostics` が返す値。
pub fn diagnostics() -> Vec<CompileDiagnostic> {
    vec![CompileDiagnostic::new(DiagnosticSeverity::Warning, "w")]
}

impl TextureOps for Counted {
    fn create_texture(&self, desc: &TextureDescriptor<'_>) -> Result<TextureHandle, ContractError> {
        self.op("create_texture");
        self.result(TextureHandle::__backend_new(1, 61, 11, desc))
    }

    fn destroy_texture(&self, _: TextureHandle) {
        self.op("destroy_texture");
    }

    fn destroy_view<'t>(&self, _: TextureView<'t>) {
        self.op("destroy_view");
    }

    fn create_sampler(&self, _: &SamplerDescriptor<'_>) -> Result<SamplerHandle, ContractError> {
        self.op("create_sampler");
        self.result(SamplerHandle::__backend_new(1, 62, 11))
    }
}

impl QuerySetOps for Counted {
    fn create_query_set(
        &self,
        desc: &QuerySetDescriptor<'_>,
    ) -> Result<QuerySetHandle, ContractError> {
        self.op("create_query_set");
        self.result(QuerySetHandle::__backend_new(
            1, 63, 11, desc.ty, desc.count,
        ))
    }

    fn write_timestamp(
        &self,
        _: &mut CommandEncoder,
        _: &QuerySetHandle,
        query_index: u32,
    ) -> Result<(), ContractError> {
        self.op("QuerySetOps::write_timestamp");
        self.args.borrow_mut().push(u64::from(query_index));
        self.result(())
    }

    fn resolve_query_set(
        &self,
        _: &mut CommandEncoder,
        _: &QuerySetHandle,
        first_query: u32,
        query_count: u32,
        _: &BufferHandle,
        destination_offset: u64,
    ) -> Result<(), ContractError> {
        self.op("resolve_query_set");
        self.args.borrow_mut().extend([
            u64::from(first_query),
            u64::from(query_count),
            destination_offset,
        ]);
        self.result(())
    }

    fn destroy(&self, _: QuerySetHandle) {
        self.op("QuerySetOps::destroy");
    }

    fn timestamp_period(&self) -> Result<f64, ContractError> {
        self.op("timestamp_period");
        self.result(1.5)
    }
}

#[cfg(feature = "ext-interop")]
impl ExternalInterop for Counted {
    fn export_memory(&self, _: &BufferHandle) -> Result<ExternalMemoryHandle, ContractError> {
        self.op("export_memory");
        self.result(ExternalMemoryHandle::__backend_new(64, false, None))
    }

    fn import_memory(
        &self,
        _: ExternalMemoryHandle,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        self.op("import_memory");
        self.result(BufferHandle::__backend_new(1, 65, 11, byte_len, usage))
    }

    fn export_semaphore(&self, _: SubmitToken) -> Result<ExternalSemaphoreHandle, ContractError> {
        self.op("export_semaphore");
        self.result(ExternalSemaphoreHandle::__backend_new(66, false))
    }

    fn import_semaphore(
        &self,
        _: ExternalSemaphoreHandle,
    ) -> Result<ImportedSemaphoreHandle, ContractError> {
        self.op("import_semaphore");
        self.result(ImportedSemaphoreHandle::__backend_new(67))
    }

    fn export_image(
        &self,
        _: ExternalImageDescriptor,
    ) -> Result<ExternalImageHandle, ContractError> {
        self.op("export_image");
        self.result(ExternalImageHandle::__backend_new(68, false))
    }

    fn import_image(
        &self,
        _: ExternalImageHandle,
        _: ExternalImageDescriptor,
    ) -> Result<ImportedImageHandle, ContractError> {
        self.op("import_image");
        self.result(ImportedImageHandle::__backend_new(69))
    }

    fn export_semaphore_timeline(
        &self,
        _: SubmitToken,
    ) -> Result<(ExternalSemaphoreHandle, u64), ContractError> {
        self.op("export_semaphore_timeline");
        self.result((ExternalSemaphoreHandle::__backend_new(70, true), 9))
    }

    fn import_semaphore_timeline(
        &self,
        _: ExternalSemaphoreHandle,
        wait_value: u64,
    ) -> Result<ImportedSemaphoreHandle, ContractError> {
        self.op("import_semaphore_timeline");
        self.result(ImportedSemaphoreHandle::__backend_new(wait_value))
    }
}

#[cfg(feature = "native-blocking-wait")]
impl NativeKernelOps for Counted {
    fn run(
        &self,
        _: &NativeKernelRequest,
        _: &[&BufferHandle],
        output: &BufferHandle,
        marker: &BufferHandle,
    ) -> Result<(), ContractError> {
        self.op("run");
        self.args
            .borrow_mut()
            .extend([output.__backend_id(), marker.__backend_id()]);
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
        self.port("compute").then_some(self)
    }

    #[cfg(feature = "graphics")]
    fn graphics(&self) -> Option<&dyn fandhe_silicon_core::graphics::GraphicsOps> {
        self.get("graphics");
        None
    }

    #[cfg(feature = "ext-interop")]
    fn external_interop(&self) -> Option<&dyn fandhe_silicon_core::interop::ExternalInterop> {
        self.port("external_interop").then_some(self)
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
        self.port("textures").then_some(self)
    }

    fn query_sets(&self) -> Option<&dyn fandhe_silicon_core::query_set::QuerySetOps> {
        self.port("query_sets").then_some(self)
    }

    #[cfg(feature = "native-blocking-wait")]
    fn native_kernels(&self) -> Option<&dyn fandhe_silicon_core::native_kernel::NativeKernelOps> {
        self.port("native_kernels").then_some(self)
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

fn input() -> PipelineInput<'static> {
    PipelineInput::Wgsl {
        source: "s",
        entry_point: "main",
    }
}

fn layout() -> BindingLayout {
    BindingLayout::new(vec![0])
}

pub fn texture_desc() -> TextureDescriptor<'static> {
    TextureDescriptor::new(
        TextureDimension::D2,
        TextureExtent {
            width: 4,
            height: 2,
            depth_or_array_layers: 1,
        },
        TextureFormat::Rgba8Unorm,
        TextureUsage::COPY_SRC,
    )
}

fn texture() -> TextureHandle {
    TextureHandle::__backend_new(1, 1, 1, &texture_desc())
}

fn query_set() -> QuerySetHandle {
    QuerySetHandle::__backend_new(1, 1, 1, QueryType::Timestamp, 4)
}

/// 任意の口が要る `Result` を返す操作の表。
pub fn port_failable() -> Vec<Failable> {
    #[cfg_attr(
        not(any(feature = "native-blocking-wait", feature = "ext-interop")),
        allow(unused_mut)
    )]
    let mut rows: Vec<Failable> = vec![
        ("create_pipeline", |d| {
            d.compute()
                .unwrap()
                .create_pipeline(input(), &layout())
                .map(drop)
        }),
        ("compute_pipeline_extension_values", |d| {
            d.compute()
                .unwrap()
                .compute_pipeline_extension_values(&pipeline(), [1, 1, 1], &[])
                .map(drop)
        }),
        ("create_pipeline_checked", |d| {
            d.compute()
                .unwrap()
                .create_pipeline_checked(input(), &layout(), &[])
                .map(drop)
        }),
        ("create_pipeline_with_requirements", |d| {
            d.compute()
                .unwrap()
                .create_pipeline_with_requirements(input(), &layout(), &[])
                .map(drop)
        }),
        ("create_pipeline_checked_with_requirements", |d| {
            d.compute()
                .unwrap()
                .create_pipeline_checked_with_requirements(input(), &layout(), &[], &[])
                .map(drop)
        }),
        ("compile_diagnostics", |d| {
            d.compute()
                .unwrap()
                .compile_diagnostics(input(), &layout())
                .map(drop)
        }),
        ("create_texture", |d| {
            d.textures()
                .unwrap()
                .create_texture(&texture_desc())
                .map(drop)
        }),
        ("create_sampler", |d| {
            d.textures()
                .unwrap()
                .create_sampler(&SamplerDescriptor::default())
                .map(drop)
        }),
        ("create_query_set", |d| {
            d.query_sets()
                .unwrap()
                .create_query_set(&QuerySetDescriptor::new(QueryType::Timestamp, 4))
                .map(drop)
        }),
        ("QuerySetOps::write_timestamp", |d| {
            d.query_sets()
                .unwrap()
                .write_timestamp(&mut encoder(), &query_set(), 2)
        }),
        ("resolve_query_set", |d| {
            d.query_sets().unwrap().resolve_query_set(
                &mut encoder(),
                &query_set(),
                1,
                3,
                &buffer(),
                16,
            )
        }),
        ("timestamp_period", |d| {
            d.query_sets().unwrap().timestamp_period().map(drop)
        }),
    ];
    #[cfg(feature = "ext-interop")]
    rows.extend::<[Failable; 8]>([
        ("export_memory", |d| {
            d.external_interop()
                .unwrap()
                .export_memory(&buffer())
                .map(drop)
        }),
        ("import_memory", |d| {
            d.external_interop()
                .unwrap()
                .import_memory(
                    ExternalMemoryHandle::__backend_new(1, false, None),
                    8,
                    BufferUsage::STORAGE,
                )
                .map(drop)
        }),
        ("export_semaphore", |d| {
            d.external_interop()
                .unwrap()
                .export_semaphore(token())
                .map(drop)
        }),
        ("import_semaphore", |d| {
            d.external_interop()
                .unwrap()
                .import_semaphore(ExternalSemaphoreHandle::__backend_new(1, false))
                .map(drop)
        }),
        ("export_image", |d| {
            d.external_interop()
                .unwrap()
                .export_image(image_desc())
                .map(drop)
        }),
        ("import_image", |d| {
            d.external_interop()
                .unwrap()
                .import_image(ExternalImageHandle::__backend_new(1, false), image_desc())
                .map(drop)
        }),
        ("export_semaphore_timeline", |d| {
            d.external_interop()
                .unwrap()
                .export_semaphore_timeline(token())
                .map(drop)
        }),
        ("import_semaphore_timeline", |d| {
            d.external_interop()
                .unwrap()
                .import_semaphore_timeline(ExternalSemaphoreHandle::__backend_new(1, true), 5)
                .map(drop)
        }),
    ]);
    #[cfg(feature = "native-blocking-wait")]
    rows.push(("run", |d| {
        d.native_kernels()
            .unwrap()
            .run(&native_request(), &[], &buffer(), &buffer())
    }));
    rows
}

#[cfg(feature = "ext-interop")]
pub fn image_desc() -> ExternalImageDescriptor {
    ExternalImageDescriptor {
        format: ExternalImageFormat::Rgba8Unorm,
        extent: [2, 2, 1],
        tiling: ExternalImageTiling::Optimal,
        initial_layout: ExternalImageLayout::Undefined,
        dedicated: None,
    }
}

#[cfg(feature = "native-blocking-wait")]
pub fn native_request() -> NativeKernelRequest {
    NativeKernelRequest {
        op: NativeKernelOp::F16Fma,
        route: NativeKernelRoute::Native,
        n: 4,
        m: None,
    }
}

/// 任意の口が要る `Result` を返さない操作の表。
pub fn port_others() -> Vec<Other> {
    vec![
        ("compute_extension_values", |d| {
            let _ = d.compute().unwrap().compute_extension_values();
        }),
        ("pipeline_cache_key", |d| {
            let _ = d.compute().unwrap().pipeline_cache_key(&input(), true);
        }),
        ("destroy_texture", |d| {
            d.textures().unwrap().destroy_texture(texture())
        }),
        ("destroy_view", |d| {
            let t = texture();
            d.textures()
                .unwrap()
                .destroy_view(TextureView::__backend_new(&t, 1, 1, 1))
        }),
        ("QuerySetOps::destroy", |d| {
            d.query_sets().unwrap().destroy(query_set())
        }),
    ]
}

/// `Result` を返す操作の表。値は捨てて `Ok(())` に揃える。
pub fn failable() -> Vec<Failable> {
    let mut all = base_failable();
    all.extend(port_failable());
    all
}

/// `Result` を返さない操作の表。
pub fn others() -> Vec<Other> {
    let mut all = base_others();
    all.extend(port_others());
    all
}

fn base_failable() -> Vec<Failable> {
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

fn base_others() -> Vec<Other> {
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
