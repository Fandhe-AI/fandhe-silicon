//! `scoped_device_forward`・`scoped_device_scopes` の試験の部品（TASK-140 のポインタのみ）。
//!
//! 全 method を自分で持つ device `Counted` と、操作の表。機材には触れない。

#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::num::NonZeroU32;
use std::rc::Rc;

use fandhe_silicon_core::allocator_report::{
    AllocationReport, AllocatorReport, InternalCounters, MemoryBlockReport, ResourceKind,
};
use fandhe_silicon_core::binding::{
    BindGroup, BindGroupDescriptor, BindGroupLayout, BindGroupLayoutDescriptor, BindingOps,
    PipelineLayout, PipelineLayoutDescriptor,
};
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, KeyList, LimitsTable,
};
use fandhe_silicon_core::capability_requirement::Requirement;
use fandhe_silicon_core::capture::{
    __BackendCaptureCloser, CaptureDestination, CaptureRegion, DeviceCapture,
};
use fandhe_silicon_core::compile_diagnostic::{CompileDiagnostic, DiagnosticSeverity};
use fandhe_silicon_core::complex::{ComplexBuffer, ComplexOp, ComplexOps, ComplexPrecision};
use fandhe_silicon_core::compute_extension::{ComputeExtensionValues, PipelineExtensionValues};
use fandhe_silicon_core::compute_extension::{
    MemoryOrder, MemoryScope, SyncCombination, SyncOperation,
};
use fandhe_silicon_core::cuda_tile::TileEntry;
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, RegistryEntryId, TraceStatus,
};
use fandhe_silicon_core::device_fingerprint::DeviceFingerprint;
use fandhe_silicon_core::error::{CompletionState, CompletionStateEx, ContractError, RetryPolicy};
use fandhe_silicon_core::error_scope::ErrorRouter;
#[cfg(feature = "shader-validation")]
use fandhe_silicon_core::execution::PipelineShaderValidation;
use fandhe_silicon_core::execution::{
    Binding, BindingLayout, CacheKey, CheckedBindings, CommandEncoder, CommandQueue, ComputeOps,
    ComputePipelineOptions, ConstantBinding, DispatchOptions, DispatchTimestampWrites, GpuTiming,
    ImportedSemaphoreHandle, OperandSpec, PipelineHandle, PipelineInput, QueueDescriptor,
    SubmitToken, ThreadgroupMemory,
};
#[cfg(feature = "graphics")]
use fandhe_silicon_core::graphics::{
    CompareFunction, DepthConfig, DepthFormat, DrawRange, FragmentState, GraphicsOps, IndexFormat,
    IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect,
    ShaderModuleSource, VertexState, Viewport,
};
use fandhe_silicon_core::instance_flags::InstanceFlags;
#[cfg(feature = "ext-interop")]
use fandhe_silicon_core::interop::{
    DrmDeviceNumber, DrmFormatModifier, DrmNode, ExternalImageDescriptor, ExternalImageFormat,
    ExternalImageHandle, ExternalImageLayout, ExternalImageTiling, ExternalInterop,
    ExternalMemoryHandle, ExternalSemaphoreHandle, ExternalSharedEventHandle, ImportedImageHandle,
    IpcEventHandle, PhysicalGpuId,
};
#[cfg(all(feature = "ext-interop", unix))]
use fandhe_silicon_core::interop::{
    DrmPlaneLayout, ExternalDmaBufHandle, ExternalDrmImageHandle, ShareableMemoryHandle,
};
use fandhe_silicon_core::launch_attributes::LaunchAttributes;
use fandhe_silicon_core::limit_value::{LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY};
use fandhe_silicon_core::memory::{
    __BackendStagingRegion, AllocationDescriptor, BufferHandle, BufferRequirements, BufferUsage,
    DedicatedRequirement, HeapDescriptor, HeapHandle, MapMode, MappedRange, MappedRangeMut,
    MemoryAdvice, MemoryLocation, MemoryOps, MemoryPlacement, PurgeableState, ResidencyPriority,
    ResidencySetHandle, StagingWrite,
};
#[cfg(feature = "native-blocking-wait")]
use fandhe_silicon_core::native_kernel::{
    NativeKernelOp, NativeKernelOps, NativeKernelRequest, NativeKernelRoute,
};
use fandhe_silicon_core::pipeline_build::{__BackendBuildJob, PipelineBuild};
use fandhe_silicon_core::pipeline_cache::{
    CreationReport, PipelineCacheDescriptor, PipelineCacheHandle, PipelineCacheOps,
    PipelineCreationOptions,
};
use fandhe_silicon_core::pipeline_compile_info::{
    CompileStatistic, CompileStatisticValue, PipelineCompileInfo, PipelineExecutableInfo,
};
use fandhe_silicon_core::pipeline_input_kind::{PipelineInputKind, PipelineInputKinds};
use fandhe_silicon_core::query_set::{QuerySetDescriptor, QuerySetHandle, QuerySetOps, QueryType};
#[cfg(feature = "graphics")]
use fandhe_silicon_core::render_target::RenderTargetHandle;
use fandhe_silicon_core::sampler::{SamplerDescriptor, SamplerHandle};
use fandhe_silicon_core::texture::{
    ExternalTexture, ExternalTextureDescriptor, ExternalTextureFormat, TextureDescriptor,
    TextureDimension, TextureExtent, TextureHandle, TextureOps, TextureUsage, TextureView,
    TextureViewDescriptor,
};
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_features::TextureFormatFeatures;
use fandhe_silicon_core::value_key::ValueKey;

pub const LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 1 << 20,
    max_dispatch_dims: [64, 64, 64],
    max_texture_size: 2048,
};

/// `Counted::trace_status` が返す値（既定の `NotRecording` と違う値）。
pub const TRACE_STATUS: TraceStatus = TraceStatus::Stopped(std::io::ErrorKind::WriteZero);

/// `Counted::check_bindings` が返す組の、束縛ごとの容量。
pub const CHECKED_CAPACITY: u64 = 1234;

/// `Counted::check_bindings` が返す組の上限。
pub const CHECKED_LIMIT: u64 = 5678;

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

/// `Counted` が返す計数器。
pub fn counters() -> InternalCounters {
    let mut counters = InternalCounters::new();
    counters.set_core_totals(ResourceKind::Buffer, 5, 2);
    counters.set_backend_totals(ResourceKind::Buffer, 4, 1, 96);
    counters.set_pending_release(ResourceKind::Buffer, Some(1));
    counters
}

/// `Counted` が返す報告。
pub fn report() -> AllocatorReport {
    AllocatorReport::new(
        vec![AllocationReport::new(24, 0)],
        vec![MemoryBlockReport::new(32, 24)],
    )
}

/// 全 method を自分で持つ device。操作は `ops`、口や情報の取得は `gets` に記録する。
pub struct Counted {
    pub errors: ErrorRouter,
    pub ownership: DeviceOwnership,
    pub fail: Option<ContractError>,
    /// `true` なら `create_queue` は `fail` に依らず列を返す。
    pub added_opens: bool,
    /// 開始は成功し、仕事の `run` だけが返す失敗。
    pub build_failure: Option<ContractError>,
    pub ops: Log,
    pub gets: Log,
    pub ports: Ports,
    /// 同じ型の引数が並ぶ操作が受けた値。
    pub args: Rc<RefCell<Vec<u64>>>,
    /// 記録先を作る操作が返す拒否。`None` なら通常の記録先を返す。
    pub reject: Option<ContractError>,
    /// `true` なら `fault_hooks`・`artifact_hooks` が自分自身の口を返す。
    pub hooks: bool,
    /// 次に呼ばれた操作が、名前を記録した後に `report_queue` へ積む報告。
    pub reports: RefCell<Vec<ContractError>>,
    /// `upload` だけが返す失敗。呼び出しの途中で差し替えられる。
    pub upload_fail: Rc<RefCell<Option<ContractError>>>,
    /// `finish_buffer_write` だけが返す失敗。呼び出しの途中で差し替えられる。
    pub finish_fail: Rc<RefCell<Option<ContractError>>>,
    /// `generation` が返す値。呼び出しの途中で差し替えられる。
    pub generation_now: Rc<Cell<u64>>,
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
            added_opens: false,
            build_failure: None,
            ops: Rc::clone(&ops),
            gets: Rc::clone(&gets),
            ports,
            args: Rc::default(),
            reject: None,
            hooks: false,
            reports: RefCell::default(),
            upload_fail: Rc::default(),
            finish_fail: Rc::default(),
            generation_now: Rc::new(Cell::new(7)),
        };
        (device, ops, gets)
    }

    fn op(&self, name: &'static str) {
        self.ops.borrow_mut().push(name);
        let reports = std::mem::take(&mut *self.reports.borrow_mut());
        let queue = self.errors.report_queue();
        for error in reports {
            queue.push(error);
        }
    }

    /// 名前を受けた操作が、その長さを `args` に記録する。
    fn label_length(&self, label: Option<&str>) {
        if let Some(label) = label {
            self.args.borrow_mut().push(label.len() as u64);
        }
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

    fn query_entries(
        &self,
        _: FeatureId,
    ) -> fandhe_silicon_core::capability_entries::CapabilityEntries {
        self.op("query_entries");
        fandhe_silicon_core::capability_entries::CapabilityEntries::capture_failed()
    }

    fn query_value(&self, _: ValueKey) -> LimitValueQuery {
        self.op("query_value");
        UNLISTED_LIMIT_VALUE_QUERY
    }

    fn tile_entries(&self) -> Vec<TileEntry> {
        self.op("tile_entries");
        Vec::new()
    }

    fn instance_flags_supported(&self) -> InstanceFlags {
        self.op("instance_flags_supported");
        InstanceFlags::DISCARD_HAL_LABELS
    }
}

/// 閉じられたことを `gets` に記録する捕捉の口。
struct LoggedCapture(Log);

impl __BackendCaptureCloser for LoggedCapture {
    fn finish(self: Box<Self>) -> Result<(), ContractError> {
        self.0.borrow_mut().push("capture finish");
        Ok(())
    }
}

impl MemoryOps for Counted {
    fn allocate(&self, byte_len: u64, usage: BufferUsage) -> Result<BufferHandle, ContractError> {
        self.op("allocate");
        self.result(BufferHandle::__backend_new(1, 11, 1, byte_len, usage))
    }

    fn allocate_transient(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        self.op("allocate_transient");
        self.result(BufferHandle::__backend_new(1, 11, 1, byte_len, usage))
    }

    fn upload(&self, _: &BufferHandle, _: u64, _: &[u8]) -> Result<(), ContractError> {
        self.op("upload");
        if let Some(e) = self.upload_fail.borrow().clone() {
            return Err(e);
        }
        self.result(())
    }

    fn write_buffer_with<'a>(
        &'a self,
        dst: &'a BufferHandle,
        dst_offset: u64,
        size: u64,
    ) -> Result<StagingWrite<'a>, ContractError> {
        self.op("write_buffer_with");
        let args = [dst.__backend_id(), dst_offset, size];
        self.args.borrow_mut().extend(args);
        self.result(())?;
        let region = __BackendStagingRegion::new(size)?;
        Ok(StagingWrite::__backend_new(self, dst, dst_offset, region))
    }

    /// 領域の中身も `args` に入れる。
    fn finish_buffer_write(
        &self,
        dst: &BufferHandle,
        dst_offset: u64,
        region: __BackendStagingRegion,
    ) -> Result<(), ContractError> {
        self.op("finish_buffer_write");
        if let Some(e) = self.finish_fail.borrow().clone() {
            return Err(e);
        }
        let mut args = self.args.borrow_mut();
        args.extend([dst.__backend_id(), dst_offset]);
        args.extend(region.as_slice().iter().map(|&b| u64::from(b)));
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

    #[cfg(not(target_arch = "wasm32"))]
    fn map_async(
        &self,
        buffer: &BufferHandle,
        mode: MapMode,
        offset: u64,
        len: u64,
        callback: Box<dyn FnOnce(Result<(), ContractError>) + Send>,
    ) {
        self.op("map_async");
        self.args.borrow_mut().extend([
            buffer.__backend_id(),
            u64::from(mode == MapMode::Write),
            offset,
            len,
        ]);
        callback(self.result(()));
    }

    #[cfg(target_arch = "wasm32")]
    fn map_async(
        &self,
        buffer: &BufferHandle,
        mode: MapMode,
        offset: u64,
        len: u64,
        callback: Box<dyn FnOnce(Result<(), ContractError>)>,
    ) {
        self.op("map_async");
        self.args.borrow_mut().extend([
            buffer.__backend_id(),
            u64::from(mode == MapMode::Write),
            offset,
            len,
        ]);
        callback(self.result(()));
    }

    fn unmap(&self, buffer: &mut BufferHandle) -> Result<(), ContractError> {
        self.op("unmap");
        self.args.borrow_mut().push(buffer.__backend_id());
        self.result(())
    }

    fn mapped_range<'a>(
        &'a self,
        buffer: &'a BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<MappedRange<'a>, ContractError> {
        self.op("mapped_range");
        let args = [buffer.__backend_id(), offset, len];
        self.args.borrow_mut().extend(args);
        self.result(())
            .map(|()| MappedRange::__backend_new(&[5, 6, 7]))
    }

    fn mapped_range_mut<'a>(
        &'a self,
        buffer: &'a mut BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<MappedRangeMut<'a>, ContractError> {
        self.op("mapped_range_mut");
        let args = [buffer.__backend_id(), offset, len];
        self.args.borrow_mut().extend(args);
        self.result(())
            .map(|()| MappedRangeMut::__backend_new(&mut []))
    }

    fn free(&self, _: BufferHandle) {
        self.op("free");
    }

    fn destroy(&self, _: BufferHandle) {
        self.op("MemoryOps::destroy");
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

    fn create_residency_set(&self) -> Result<ResidencySetHandle, ContractError> {
        self.op("create_residency_set");
        self.result(residency_set())
    }

    fn residency_set_add(
        &self,
        set: &ResidencySetHandle,
        buffer: &BufferHandle,
    ) -> Result<(), ContractError> {
        self.op("residency_set_add");
        self.args
            .borrow_mut()
            .extend([set.__backend_id(), buffer.__backend_id()]);
        self.result(())
    }

    fn residency_set_remove(
        &self,
        set: &ResidencySetHandle,
        buffer: &BufferHandle,
    ) -> Result<(), ContractError> {
        self.op("residency_set_remove");
        self.args
            .borrow_mut()
            .extend([set.__backend_id(), buffer.__backend_id()]);
        self.result(())
    }

    fn residency_set_commit(&self, set: &ResidencySetHandle) -> Result<(), ContractError> {
        self.op("residency_set_commit");
        self.args.borrow_mut().push(set.__backend_id());
        self.result(())
    }

    fn release_residency_set(&self, set: ResidencySetHandle) {
        self.op("release_residency_set");
        self.args.borrow_mut().push(set.__backend_id());
    }

    fn set_residency_priority(
        &self,
        buffer: &BufferHandle,
        priority: ResidencyPriority,
    ) -> Result<(), ContractError> {
        self.op("set_residency_priority");
        self.args
            .borrow_mut()
            .extend([buffer.__backend_id(), u64::from(priority.value().to_bits())]);
        self.result(())
    }

    fn set_residency_limit(&self, byte_len: Option<u64>) -> Result<(), ContractError> {
        self.op("set_residency_limit");
        self.args
            .borrow_mut()
            .extend([u64::from(byte_len.is_some()), byte_len.unwrap_or(0)]);
        self.result(())
    }

    fn memory_report(&self) -> fandhe_silicon_core::memory::MemoryReport {
        self.op("memory_report");
        fandhe_silicon_core::memory::MemoryReport::new(
            Vec::new(),
            fandhe_silicon_core::memory::HeldMemory::new(1, 2, 3, Some(4)),
            6,
        )
    }

    fn reset_peak_memory(&self) {
        self.op("reset_peak_memory");
    }

    fn set_memory_limit(&self, _: Option<u64>) -> Result<(), ContractError> {
        self.op("set_memory_limit");
        self.result(())
    }

    fn release_cached_memory(&self) -> Result<u64, ContractError> {
        self.op("release_cached_memory");
        self.result(7)
    }

    fn take_memory_events(
        &self,
    ) -> Result<fandhe_silicon_core::memory::MemoryEvents, ContractError> {
        self.op("take_memory_events");
        self.result(fandhe_silicon_core::memory::MemoryEvents::new(
            Vec::new(),
            8,
        ))
    }

    fn allocate_placed(&self, desc: &AllocationDescriptor) -> Result<BufferHandle, ContractError> {
        self.op("allocate_placed");
        self.result(BufferHandle::__backend_new(
            1,
            12,
            1,
            desc.byte_len(),
            desc.usage(),
        ))
    }

    fn is_write_combined(&self, _: &BufferHandle) -> Result<bool, ContractError> {
        self.op("is_write_combined");
        self.result(true)
    }

    fn prefetch_buffer(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
        _: MemoryLocation,
    ) -> Result<(), ContractError> {
        self.op("prefetch_buffer");
        self.result(())
    }

    fn advise_buffer(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
        _: MemoryAdvice,
    ) -> Result<(), ContractError> {
        self.op("advise_buffer");
        self.result(())
    }

    fn discard_buffer(&self, _: &BufferHandle, _: u64, _: u64) -> Result<(), ContractError> {
        self.op("discard_buffer");
        self.result(())
    }

    fn discard_and_prefetch_buffer(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
        _: MemoryLocation,
    ) -> Result<(), ContractError> {
        self.op("discard_and_prefetch_buffer");
        self.result(())
    }

    fn create_heap(&self, desc: &HeapDescriptor) -> Result<HeapHandle, ContractError> {
        self.op("create_heap");
        self.args
            .borrow_mut()
            .extend([desc.byte_len(), u64::from(desc.usage().bits())]);
        self.result(heap_handle())
    }

    fn place_buffer(
        &self,
        heap: &HeapHandle,
        offset: u64,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        self.op("place_buffer");
        let args = [
            heap.__backend_id(),
            offset,
            byte_len,
            u64::from(usage.bits()),
        ];
        self.args.borrow_mut().extend(args);
        self.result(BufferHandle::__backend_new(1, 13, 1, byte_len, usage))
    }

    fn release_heap(&self, heap: HeapHandle) {
        self.op("release_heap");
        self.args.borrow_mut().push(heap.__backend_id());
    }

    fn heap_max_available(&self, heap: &HeapHandle, alignment: u64) -> Result<u64, ContractError> {
        self.op("heap_max_available");
        self.args
            .borrow_mut()
            .extend([heap.__backend_id(), alignment]);
        self.result(768)
    }

    fn heap_purgeable_state(&self, heap: &HeapHandle) -> Result<PurgeableState, ContractError> {
        self.op("heap_purgeable_state");
        self.args.borrow_mut().push(heap.__backend_id());
        self.result(PurgeableState::Volatile)
    }

    fn buffer_requirements(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferRequirements, ContractError> {
        self.op("buffer_requirements");
        self.args
            .borrow_mut()
            .extend([byte_len, u64::from(usage.bits())]);
        self.result(BufferRequirements::__backend_new(96, 32))
    }

    fn dedicated_requirement(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<DedicatedRequirement, ContractError> {
        self.op("dedicated_requirement");
        self.args
            .borrow_mut()
            .extend([byte_len, u64::from(usage.bits())]);
        self.result(DedicatedRequirement::Preferred)
    }
}

/// `Counted::create_queue` が返す列。呼び出しを `added` の後に控えるので、既定の列へ流れた呼び出しと区別できる。
pub struct AddedQueue<'a>(&'a Counted);

impl CommandQueue for AddedQueue<'_> {
    fn create_encoder(&self) -> CommandEncoder {
        self.0.op("added");
        self.0.create_encoder()
    }

    fn submit(
        &self,
        a0: CommandEncoder,
        a1: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.0.op("added");
        self.0.submit(a0, a1)
    }

    fn submit_many(
        &self,
        a0: Vec<CommandEncoder>,
        a1: &[SubmitToken],
        a2: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.0.op("added");
        self.0.submit_many(a0, a1, a2)
    }

    fn submit_with_residency_sets(
        &self,
        a0: Vec<CommandEncoder>,
        a1: &[SubmitToken],
        a2: &[ImportedSemaphoreHandle],
        a3: &[&ResidencySetHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.0.op("added");
        self.0.submit_with_residency_sets(a0, a1, a2, a3)
    }

    fn poll(&self, a0: SubmitToken) -> CompletionState {
        self.0.op("added");
        self.0.poll(a0)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn on_complete(&self, a0: SubmitToken, a1: Box<dyn FnOnce(CompletionState) + Send>) {
        self.0.op("added");
        self.0.on_complete(a0, a1)
    }

    #[cfg(target_arch = "wasm32")]
    fn on_complete(&self, a0: SubmitToken, a1: Box<dyn FnOnce(CompletionState)>) {
        self.0.op("added");
        self.0.on_complete(a0, a1)
    }

    #[cfg(feature = "native-blocking-wait")]
    fn wait_blocking(
        &self,
        a0: SubmitToken,
        a1: Option<std::time::Duration>,
    ) -> Result<(), ContractError> {
        self.0.op("added");
        self.0.wait_blocking(a0, a1)
    }

    fn poll_ex(&self, a0: SubmitToken) -> CompletionStateEx {
        self.0.op("added");
        self.0.poll_ex(a0)
    }

    fn submit_ex(
        &self,
        a0: CommandEncoder,
        a1: &[ImportedSemaphoreHandle],
        a2: RetryPolicy,
    ) -> Result<SubmitToken, ContractError> {
        self.0.op("added");
        self.0.submit_ex(a0, a1, a2)
    }

    #[cfg(feature = "ext-interop")]
    fn submit_exportable(
        &self,
        a0: CommandEncoder,
        a1: &[ImportedSemaphoreHandle],
        a2: bool,
    ) -> Result<SubmitToken, ContractError> {
        self.0.op("added");
        self.0.submit_exportable(a0, a1, a2)
    }

    fn gpu_timing(&self, a0: SubmitToken) -> GpuTiming {
        self.0.op("added");
        self.0.gpu_timing(a0)
    }

    fn begin_capture(&self, a0: &CaptureDestination) -> Result<CaptureRegion, ContractError> {
        self.0.op("added");
        self.0.begin_capture(a0)
    }

    fn set_encoder_label(&self, a0: &mut CommandEncoder, a1: &str) -> Result<(), ContractError> {
        self.0.op("added");
        self.0.set_encoder_label(a0, a1)
    }

    fn dispatch_ex(
        &self,
        a0: &mut CommandEncoder,
        a1: &PipelineHandle,
        a2: &[Binding<'_>],
        a3: &[ConstantBinding<'_>],
        a4: [u32; 3],
        a5: [u32; 3],
        a6: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.0.op("added");
        self.0.dispatch_ex(a0, a1, a2, a3, a4, a5, a6)
    }

    fn dispatch(
        &self,
        a0: &mut CommandEncoder,
        a1: &PipelineHandle,
        a2: &[Binding<'_>],
        a3: [u32; 3],
    ) -> Result<(), ContractError> {
        self.0.op("added");
        self.0.dispatch(a0, a1, a2, a3)
    }

    fn dispatch_indirect_ex(
        &self,
        a0: &mut CommandEncoder,
        a1: &PipelineHandle,
        a2: &[Binding<'_>],
        a3: &[ConstantBinding<'_>],
        a4: &BufferHandle,
        a5: u64,
        a6: [u32; 3],
        a7: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.0.op("added");
        self.0.dispatch_indirect_ex(a0, a1, a2, a3, a4, a5, a6, a7)
    }

    fn max_buffer_bytes(&self) -> u64 {
        self.0.op("added");
        self.0.max_buffer_bytes()
    }

    fn dispatch_checked(
        &self,
        a0: &mut CommandEncoder,
        a1: &PipelineHandle,
        a2: &[Binding<'_>],
        a3: &[ConstantBinding<'_>],
        a4: &[OperandSpec<'_>],
        a5: [u32; 3],
        a6: [u32; 3],
        a7: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.0.op("added");
        self.0.dispatch_checked(a0, a1, a2, a3, a4, a5, a6, a7)
    }

    fn check_bindings<'a>(
        &self,
        a0: &'a PipelineHandle,
        a1: &'a [Binding<'a>],
        a2: &'a [ConstantBinding<'a>],
        a3: &[OperandSpec<'_>],
    ) -> Result<CheckedBindings<'a>, ContractError> {
        self.0.op("added");
        self.0.check_bindings(a0, a1, a2, a3)
    }

    fn dispatch_threads_ex(
        &self,
        a0: &mut CommandEncoder,
        a1: &PipelineHandle,
        a2: &[Binding<'_>],
        a3: &[ConstantBinding<'_>],
        a4: [u32; 3],
        a5: [u32; 3],
        a6: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.0.op("added");
        self.0.dispatch_threads_ex(a0, a1, a2, a3, a4, a5, a6)
    }

    fn dispatch_prechecked(
        &self,
        a0: &mut CommandEncoder,
        a1: &CheckedBindings<'_>,
        a2: [u32; 3],
        a3: [u32; 3],
        a4: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.0.op("added");
        self.0.dispatch_prechecked(a0, a1, a2, a3, a4)
    }

    fn dispatch_with_attributes(
        &self,
        a0: &mut CommandEncoder,
        a1: &PipelineHandle,
        a2: &[Binding<'_>],
        a3: &[ConstantBinding<'_>],
        a4: [u32; 3],
        a5: [u32; 3],
        a6: &[ThreadgroupMemory],
        a7: &LaunchAttributes,
    ) -> Result<(), ContractError> {
        self.0.op("added");
        self.0
            .dispatch_with_attributes(a0, a1, a2, a3, a4, a5, a6, a7)
    }

    fn dispatch_with_options(
        &self,
        a0: &mut CommandEncoder,
        a1: &PipelineHandle,
        a2: &[Binding<'_>],
        a3: &[ConstantBinding<'_>],
        a4: [u32; 3],
        a5: [u32; 3],
        a6: &[ThreadgroupMemory],
        a7: &DispatchOptions<'_>,
    ) -> Result<(), ContractError> {
        self.0.op("added");
        self.0.dispatch_with_options(a0, a1, a2, a3, a4, a5, a6, a7)
    }

    fn dispatch_checked_with_options(
        &self,
        a0: &mut CommandEncoder,
        a1: &PipelineHandle,
        a2: &[Binding<'_>],
        a3: &[ConstantBinding<'_>],
        a4: &[OperandSpec<'_>],
        a5: [u32; 3],
        a6: [u32; 3],
        a7: &[ThreadgroupMemory],
        a8: &DispatchOptions<'_>,
    ) -> Result<(), ContractError> {
        self.0.op("added");
        self.0
            .dispatch_checked_with_options(a0, a1, a2, a3, a4, a5, a6, a7, a8)
    }

    fn dispatch_prechecked_with_options(
        &self,
        a0: &mut CommandEncoder,
        a1: &CheckedBindings<'_>,
        a2: [u32; 3],
        a3: [u32; 3],
        a4: &[ThreadgroupMemory],
        a5: &DispatchOptions<'_>,
    ) -> Result<(), ContractError> {
        self.0.op("added");
        self.0
            .dispatch_prechecked_with_options(a0, a1, a2, a3, a4, a5)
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

    fn submit_with_residency_sets(
        &self,
        commands: Vec<CommandEncoder>,
        after: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
        residency_sets: &[&ResidencySetHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.op("submit_with_residency_sets");
        self.args.borrow_mut().extend(
            [commands.len(), wait.len()]
                .map(|n| n as u64)
                .into_iter()
                .chain(after.iter().map(|t| t.sequence))
                .chain(residency_sets.iter().map(|s| s.__backend_id())),
        );
        self.result(SubmitToken::__backend_new(1, 105, 1))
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

    fn begin_capture(&self, _: &CaptureDestination) -> Result<CaptureRegion, ContractError> {
        self.op("begin_capture");
        self.result(CaptureRegion::__backend_new(Box::new(LoggedCapture(
            Rc::clone(&self.gets),
        ))))
    }

    fn set_encoder_label(
        &self,
        encoder: &mut CommandEncoder,
        label: &str,
    ) -> Result<(), ContractError> {
        self.op("set_encoder_label");
        let mut args = self.args.borrow_mut();
        args.push(encoder.__backend_id());
        args.extend(label.bytes().map(u64::from));
        self.result(())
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

    fn dispatch_indirect_ex(
        &self,
        _: &mut CommandEncoder,
        _: &PipelineHandle,
        _: &[Binding<'_>],
        _: &[ConstantBinding<'_>],
        indirect: &BufferHandle,
        indirect_offset: u64,
        threads: [u32; 3],
        _: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.op("dispatch_indirect_ex");
        let mut args = self.args.borrow_mut();
        args.extend([indirect.__backend_id(), indirect_offset]);
        args.extend(threads.map(u64::from));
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

    /// 組が持つ値は、既定の本体が使う大きさと上限のどちらとも違う `CHECKED_CAPACITY`・`CHECKED_LIMIT`。
    fn check_bindings<'a>(
        &self,
        pipeline: &'a PipelineHandle,
        bindings: &'a [Binding<'a>],
        consts: &'a [ConstantBinding<'a>],
        declared: &[OperandSpec<'_>],
    ) -> Result<CheckedBindings<'a>, ContractError> {
        self.op("check_bindings");
        self.result(())?;
        CheckedBindings::__backend_check(
            pipeline,
            bindings,
            consts,
            declared,
            |_| Ok(CHECKED_CAPACITY),
            CHECKED_LIMIT,
        )
    }

    fn dispatch_threads_ex(
        &self,
        _: &mut CommandEncoder,
        _: &PipelineHandle,
        _: &[Binding<'_>],
        _: &[ConstantBinding<'_>],
        grid: [u32; 3],
        threads: [u32; 3],
        _: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.op("dispatch_threads_ex");
        self.args
            .borrow_mut()
            .extend(grid.into_iter().chain(threads).map(u64::from));
        self.result(())
    }

    fn dispatch_prechecked(
        &self,
        _: &mut CommandEncoder,
        checked: &CheckedBindings<'_>,
        dims: [u32; 3],
        threads: [u32; 3],
        _: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.op("dispatch_prechecked");
        self.args.borrow_mut().extend(
            [
                checked.__backend_max_buffer_bytes(),
                checked.__backend_capacity(0).unwrap_or(0),
            ]
            .into_iter()
            .chain(dims.map(u64::from))
            .chain(threads.map(u64::from)),
        );
        self.result(())
    }

    fn dispatch_with_attributes(
        &self,
        _: &mut CommandEncoder,
        _: &PipelineHandle,
        _: &[Binding<'_>],
        _: &[ConstantBinding<'_>],
        dims: [u32; 3],
        threads: [u32; 3],
        _: &[ThreadgroupMemory],
        attributes: &LaunchAttributes,
    ) -> Result<(), ContractError> {
        self.op("dispatch_with_attributes");
        self.args.borrow_mut().extend(
            dims.into_iter()
                .chain(threads)
                .chain(attributes.cluster_size().unwrap_or_default())
                .chain([u32::from(attributes.is_cooperative())])
                .map(u64::from),
        );
        self.result(())
    }

    fn dispatch_with_options(
        &self,
        _: &mut CommandEncoder,
        _: &PipelineHandle,
        _: &[Binding<'_>],
        _: &[ConstantBinding<'_>],
        dims: [u32; 3],
        threads: [u32; 3],
        _: &[ThreadgroupMemory],
        options: &DispatchOptions<'_>,
    ) -> Result<(), ContractError> {
        self.op("dispatch_with_options");
        self.args
            .borrow_mut()
            .extend(option_args(dims, threads, options));
        self.result(())
    }

    fn dispatch_checked_with_options(
        &self,
        _: &mut CommandEncoder,
        _: &PipelineHandle,
        _: &[Binding<'_>],
        _: &[ConstantBinding<'_>],
        _: &[OperandSpec<'_>],
        dims: [u32; 3],
        threads: [u32; 3],
        _: &[ThreadgroupMemory],
        options: &DispatchOptions<'_>,
    ) -> Result<(), ContractError> {
        self.op("dispatch_checked_with_options");
        self.args
            .borrow_mut()
            .extend(option_args(dims, threads, options));
        self.result(())
    }

    fn dispatch_prechecked_with_options(
        &self,
        _: &mut CommandEncoder,
        _: &CheckedBindings<'_>,
        dims: [u32; 3],
        threads: [u32; 3],
        _: &[ThreadgroupMemory],
        options: &DispatchOptions<'_>,
    ) -> Result<(), ContractError> {
        self.op("dispatch_prechecked_with_options");
        self.args
            .borrow_mut()
            .extend(option_args(dims, threads, options));
        self.result(())
    }
}

/// 指定を受ける dispatch の引数の写し。書き先の組の識別子と添字は、指定があるときだけ並ぶ。
fn option_args(dims: [u32; 3], threads: [u32; 3], options: &DispatchOptions<'_>) -> Vec<u64> {
    let mut args: Vec<u64> = dims.into_iter().chain(threads).map(u64::from).collect();
    if let Some(writes) = &options.timestamp_writes {
        args.push(writes.query_set.__backend_id());
        args.extend(
            [writes.beginning_index, writes.end_index]
                .map(|index| index.map_or(u64::MAX, u64::from)),
        );
    }
    args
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

    fn create_pipeline_reported(
        &self,
        _: PipelineInput<'_>,
        _: &BindingLayout,
        options: &PipelineCreationOptions<'_>,
    ) -> Result<(PipelineHandle, CreationReport), ContractError> {
        self.op("create_pipeline_reported");
        // 入れ物を受けたときは、その中の値を引数として残す。
        let seen = options
            .cache
            .map(|c| *c.__backend_contents::<u64>().unwrap());
        self.args.borrow_mut().extend(seen);
        self.result((PipelineHandle::__backend_new(56, 11), creation_report()))
    }

    fn create_pipeline_with_group_memory(
        &self,
        _: PipelineInput<'_>,
        _: &BindingLayout,
        requirements: &[Requirement],
        max_dynamic_bytes: u64,
    ) -> Result<PipelineHandle, ContractError> {
        self.op("create_pipeline_with_group_memory");
        self.args
            .borrow_mut()
            .extend([requirements.len() as u64, max_dynamic_bytes]);
        self.result(PipelineHandle::__backend_new(57, 11))
    }

    fn create_pipeline_with_subgroup_size(
        &self,
        _: PipelineInput<'_>,
        layout: &BindingLayout,
        requirements: &[Requirement],
        subgroup_size: u32,
    ) -> Result<PipelineHandle, ContractError> {
        self.op("create_pipeline_with_subgroup_size");
        self.args.borrow_mut().extend([
            layout.slots.len() as u64,
            requirements.len() as u64,
            u64::from(subgroup_size),
        ]);
        self.result(PipelineHandle::__backend_new(62, 11))
    }

    fn create_pipeline_with_options(
        &self,
        _: PipelineInput<'_>,
        layout: &BindingLayout,
        options: &ComputePipelineOptions,
    ) -> Result<PipelineHandle, ContractError> {
        self.op("create_pipeline_with_options");
        self.args.borrow_mut().extend([
            layout.slots.len() as u64,
            u64::from(options.zero_initialize_workgroup_memory()),
        ]);
        self.result(PipelineHandle::__backend_new(58, 11))
    }

    fn create_pipeline_checked_with_options(
        &self,
        _: PipelineInput<'_>,
        layout: &BindingLayout,
        declared: &[OperandSpec<'_>],
        options: &ComputePipelineOptions,
    ) -> Result<PipelineHandle, ContractError> {
        self.op("create_pipeline_checked_with_options");
        self.args.borrow_mut().extend([
            layout.slots.len() as u64,
            declared.len() as u64,
            u64::from(options.zero_initialize_workgroup_memory()),
        ]);
        self.result(PipelineHandle::__backend_new(59, 11))
    }

    #[cfg(feature = "shader-validation")]
    fn create_pipeline_with_validation(
        &self,
        _: PipelineInput<'_>,
        layout: &BindingLayout,
        validation: PipelineShaderValidation,
    ) -> Result<PipelineHandle, ContractError> {
        self.op("create_pipeline_with_validation");
        self.args.borrow_mut().extend([
            layout.slots.len() as u64,
            u64::from(validation == PipelineShaderValidation::Enabled),
        ]);
        self.result(PipelineHandle::__backend_new(60, 11))
    }

    #[cfg(feature = "shader-validation")]
    fn create_pipeline_checked_with_validation(
        &self,
        _: PipelineInput<'_>,
        layout: &BindingLayout,
        declared: &[OperandSpec<'_>],
        validation: PipelineShaderValidation,
    ) -> Result<PipelineHandle, ContractError> {
        self.op("create_pipeline_checked_with_validation");
        self.args.borrow_mut().extend([
            layout.slots.len() as u64,
            declared.len() as u64,
            u64::from(validation == PipelineShaderValidation::Enabled),
        ]);
        self.result(PipelineHandle::__backend_new(61, 11))
    }

    #[cfg(feature = "hot-reload")]
    fn replace_pipeline(
        &self,
        pipeline: &mut PipelineHandle,
        input: PipelineInput<'_>,
    ) -> Result<(), ContractError> {
        self.op("replace_pipeline");
        self.args
            .borrow_mut()
            .extend([pipeline.__backend_id(), input_len(&input)]);
        self.result(())
    }

    #[cfg(feature = "hot-reload")]
    fn replace_pipeline_checked(
        &self,
        pipeline: &mut PipelineHandle,
        input: PipelineInput<'_>,
        declared: &[OperandSpec<'_>],
    ) -> Result<(), ContractError> {
        self.op("replace_pipeline_checked");
        self.args.borrow_mut().extend([
            pipeline.__backend_id(),
            input_len(&input),
            declared.len() as u64,
        ]);
        self.result(())
    }

    #[cfg(feature = "hot-reload")]
    fn pending_pipeline_release_count(&self) -> Option<u64> {
        self.op("pending_pipeline_release_count");
        Some(63)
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

    fn pipeline_compile_info(
        &self,
        _: &PipelineHandle,
    ) -> Result<PipelineCompileInfo, ContractError> {
        self.op("pipeline_compile_info");
        self.result(compile_info())
    }

    fn pipeline_occupancy(&self, _: &PipelineHandle, _: u32, _: u64) -> Result<u32, ContractError> {
        self.op("pipeline_occupancy");
        self.result(7)
    }

    fn pipeline_max_threads(&self, pipeline: &PipelineHandle) -> Result<u32, ContractError> {
        self.op("pipeline_max_threads");
        self.args.borrow_mut().push(pipeline.__backend_id());
        self.result(896)
    }

    fn pipeline_binding_layout(
        &self,
        pipeline: &PipelineHandle,
    ) -> Result<BindingLayout, ContractError> {
        self.op("pipeline_binding_layout");
        self.args.borrow_mut().push(pipeline.__backend_id());
        self.result(BindingLayout::new(vec![3, 1, 1]))
    }

    fn begin_create_pipeline(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineBuild, ContractError> {
        self.op("begin_create_pipeline");
        let job = CountedBuildJob {
            failure: self.build_failure.clone(),
        };
        let build = PipelineBuild::__backend_new(&input, layout, Box::new(job))?;
        self.result(build)
    }

    fn build_parallelism(&self) -> NonZeroU32 {
        self.op("build_parallelism");
        NonZeroU32::new(3).unwrap()
    }
}

/// `begin_create_pipeline` が組む仕事。`run` は仕込んだ失敗か識別子 55 のハンドルを返す。
struct CountedBuildJob {
    failure: Option<ContractError>,
}

impl __BackendBuildJob for CountedBuildJob {
    fn lost_generation(&self) -> Option<u64> {
        None
    }

    fn create(
        &mut self,
        _: PipelineInput<'_>,
        _: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        match &self.failure {
            Some(e) => Err(e.clone()),
            None => Ok(PipelineHandle::__backend_new(55, 11)),
        }
    }

    fn discard(&mut self, _: PipelineHandle) {}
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

/// `pipeline_compile_info` が返す値。
pub fn compile_info() -> PipelineCompileInfo {
    PipelineCompileInfo::new(vec![
        PipelineExecutableInfo::new("main", "").with_statistics(vec![CompileStatistic::new(
            "n",
            "",
            CompileStatisticValue::U64(3),
        )]),
    ])
}

/// `compile_diagnostics` が返す値。
pub fn diagnostics() -> Vec<CompileDiagnostic> {
    vec![CompileDiagnostic::new(DiagnosticSeverity::Warning, "w")]
}

impl BindingOps for Counted {
    fn create_bind_group_layout(
        &self,
        desc: &BindGroupLayoutDescriptor<'_>,
    ) -> Result<BindGroupLayout, ContractError> {
        self.op("create_bind_group_layout");
        self.label_length(desc.label);
        self.result(BindGroupLayout::__backend_new(11, desc))
    }

    fn create_pipeline_layout(
        &self,
        desc: &PipelineLayoutDescriptor<'_>,
    ) -> Result<PipelineLayout, ContractError> {
        self.op("create_pipeline_layout");
        self.label_length(desc.label);
        self.result(PipelineLayout::__backend_new(11, desc))
    }

    fn create_bind_group<'a>(
        &self,
        desc: &BindGroupDescriptor<'a>,
    ) -> Result<BindGroup<'a>, ContractError> {
        self.op("create_bind_group");
        self.label_length(desc.label);
        self.result(BindGroup::__backend_new(11, desc.layout, desc.entries))
    }
}

impl TextureOps for Counted {
    fn create_texture(&self, desc: &TextureDescriptor<'_>) -> Result<TextureHandle, ContractError> {
        self.op("create_texture");
        self.result(TextureHandle::__backend_new(1, 61, 11, desc))
    }

    fn destroy_texture(&self, _: TextureHandle) {
        self.op("destroy_texture");
    }

    fn create_view<'t>(
        &self,
        texture: &'t TextureHandle,
        _: &TextureViewDescriptor,
    ) -> Result<TextureView<'t>, ContractError> {
        self.op("create_view");
        self.result(TextureView::__backend_new(texture, 1, 64, 11))
    }

    fn destroy_view<'t>(&self, _: TextureView<'t>) {
        self.op("destroy_view");
    }

    fn create_external_texture<'v>(
        &self,
        _: &ExternalTextureDescriptor<'_>,
        planes: &[&'v TextureView<'v>],
    ) -> Result<ExternalTexture<'v>, ContractError> {
        self.op("create_external_texture");
        self.result(ExternalTexture::__backend_new(planes, 1, 65, 11))
    }

    fn destroy_external_texture(&self, _: ExternalTexture<'_>) {
        self.op("destroy_external_texture");
    }

    fn create_sampler(&self, _: &SamplerDescriptor<'_>) -> Result<SamplerHandle, ContractError> {
        self.op("create_sampler");
        self.result(SamplerHandle::__backend_new(1, 62, 11))
    }
}

/// `Counted::create_pipeline_reported` が返す報告。
pub fn creation_report() -> CreationReport {
    let mut report = CreationReport::new();
    report.duration_ns = Some(9);
    report.cache_hit = Some(true);
    report
}

/// 中に 1 つの数を持つ入れ物。
pub fn pipeline_cache(value: u64) -> PipelineCacheHandle {
    PipelineCacheHandle::__backend_new(11, value)
}

impl PipelineCacheOps for Counted {
    fn create_cache(
        &self,
        desc: &PipelineCacheDescriptor<'_>,
    ) -> Result<PipelineCacheHandle, ContractError> {
        self.op("create_cache");
        self.result(pipeline_cache(
            desc.label.map_or(0, |label| label.len() as u64),
        ))
    }

    fn pipeline_cache_data(
        &self,
        cache: &mut PipelineCacheHandle,
    ) -> Result<Vec<u8>, ContractError> {
        self.op("pipeline_cache_data");
        let value = *cache.__backend_contents::<u64>().unwrap();
        self.result(value.to_le_bytes().to_vec())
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

    // 引数が届いたことを見分けられるよう、形式ごとに違う値を返す。
    fn drm_format_modifiers(
        &self,
        format: TextureFormat,
    ) -> Result<Vec<DrmFormatModifier>, ContractError> {
        self.op("drm_format_modifiers");
        let planes = if format == TextureFormat::Rgba8Unorm {
            1
        } else {
            2
        };
        self.result(vec![DrmFormatModifier::new(71, planes)])
    }

    fn drm_node(&self) -> Result<DrmNode, ContractError> {
        self.op("drm_node");
        self.result(DrmNode::new(
            Some(DrmDeviceNumber::new(226, 1)),
            Some(DrmDeviceNumber::new(226, 129)),
        ))
    }

    // 引数が届いたことを見分けられるよう、通し番号を先頭の 8 バイトに写す。
    fn export_ipc_event(&self, token: &SubmitToken) -> Result<IpcEventHandle, ContractError> {
        self.op("export_ipc_event");
        let mut bytes = [0u8; 64];
        bytes[..8].copy_from_slice(&token.sequence.to_le_bytes());
        self.result(IpcEventHandle::__backend_new(bytes, None))
    }

    // 引数が届いたことを見分けられるよう、通し番号を中身にして返す。
    fn export_shared_event(
        &self,
        token: SubmitToken,
    ) -> Result<(ExternalSharedEventHandle, u64), ContractError> {
        self.op("export_shared_event");
        let source = PhysicalGpuId {
            device_uuid: [72; 16],
            driver_uuid: None,
        };
        self.result((
            ExternalSharedEventHandle::__backend_new(token.sequence, Some(source)),
            73,
        ))
    }

    // 引数が届いたことを見分けられるよう、中身と識別子と待つ値を戻り値の id に写す。
    fn import_shared_event(
        &self,
        external: ExternalSharedEventHandle,
        wait_value: u64,
    ) -> Result<ImportedSemaphoreHandle, ContractError> {
        self.op("import_shared_event");
        let source = external
            .__backend_source_gpu()
            .map_or(0, |id| u64::from(id.device_uuid[0]));
        let payload = external.__backend_into_payload::<u64>().unwrap_or(0);
        self.result(ImportedSemaphoreHandle::__backend_new(
            payload * 1_000_000 + source * 1_000 + wait_value,
        ))
    }

    // 引数が届いたことを見分けられるよう、候補と記述子の値を戻り値に写す。
    #[cfg(unix)]
    fn export_image_drm(
        &self,
        desc: &ExternalImageDescriptor,
        candidates: &[u64],
    ) -> Result<ExternalDrmImageHandle, ContractError> {
        self.op("export_image_drm");
        let plane = DrmPlaneLayout::new(
            u64::from(desc.extent[0]),
            u64::from(desc.extent[1]),
            candidates.len() as u64,
        );
        self.result(ExternalDrmImageHandle::__backend_new(
            null_fd(),
            candidates.first().copied().unwrap_or(0),
            vec![plane],
        ))
    }

    #[cfg(unix)]
    fn export_memory_dma_buf(
        &self,
        buffer: &BufferHandle,
    ) -> Result<ExternalDmaBufHandle, ContractError> {
        self.op("export_memory_dma_buf");
        self.result(ExternalDmaBufHandle::__backend_new(
            null_fd(),
            buffer.size(),
            buffer.__backend_id(),
        ))
    }

    #[cfg(unix)]
    fn export_memory_shareable(
        &self,
        buffer: &BufferHandle,
    ) -> Result<ShareableMemoryHandle, ContractError> {
        self.op("export_memory_shareable");
        self.result(ShareableMemoryHandle::__backend_new(
            null_fd(),
            buffer.size(),
            buffer.__backend_id(),
            None,
        ))
    }
}

#[cfg(all(feature = "ext-interop", unix))]
fn null_fd() -> std::os::fd::OwnedFd {
    std::fs::File::open("/dev/null").expect("open").into()
}

/// `Counted::record_complex` が `args` の先頭に積む、演算と精度の番号。
pub fn complex_codes(op: ComplexOp, precision: ComplexPrecision) -> [u64; 2] {
    use ComplexOp as O;
    use ComplexPrecision as P;
    const OPS: [O; 14] = [
        O::Read,
        O::Write,
        O::Real,
        O::Imag,
        O::FromParts,
        O::Eq,
        O::Ne,
        O::Add,
        O::Sub,
        O::Mul,
        O::Div,
        O::Neg,
        O::Conj,
        O::Abs,
    ];
    const PRECISIONS: [P; 4] = [P::F16, P::Bf16, P::F32, P::F64];
    let op = OPS.iter().position(|o| *o == op).expect("listed operation");
    let precision = PRECISIONS
        .iter()
        .position(|p| *p == precision)
        .expect("listed precision");
    [op as u64, precision as u64]
}

impl ComplexOps for Counted {
    fn record_complex(
        &self,
        _: &mut CommandEncoder,
        op: ComplexOp,
        precision: ComplexPrecision,
        elements: u64,
        inputs: &[ComplexBuffer<'_>],
        output: ComplexBuffer<'_>,
    ) -> Result<(), ContractError> {
        self.op("record_complex");
        let mut args = self.args.borrow_mut();
        args.extend(complex_codes(op, precision));
        args.push(elements);
        for operand in inputs.iter().chain([&output]) {
            args.extend([operand.buffer.__backend_id(), operand.offset]);
        }
        drop(args);
        self.result(())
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

/// 入力の長さ（`vs` と `fs` を見分ける）。
#[cfg(any(feature = "graphics", feature = "hot-reload"))]
fn input_len(input: &PipelineInput<'_>) -> u64 {
    match input {
        PipelineInput::Wgsl { source, .. } => source.len() as u64,
        _ => 0,
    }
}

/// 記述子の成果物が WGSL なら、ソースの長さ。
#[cfg(feature = "graphics")]
fn wgsl_len(module: &ShaderModuleSource<'_>) -> u64 {
    match module {
        ShaderModuleSource::Wgsl { source } => source.len() as u64,
        _ => 0,
    }
}

#[cfg(feature = "graphics")]
impl Counted {
    /// 記録先を受ける操作の戻り。記録先が拒否つきならその値を、無ければ仕込んだ失敗か `Ok` を返す。
    fn on_encoder(&self, encoder: &RenderEncoder) -> Result<(), ContractError> {
        match encoder.__backend_rejected() {
            Some(e) => Err(e.clone()),
            None => self.result(()),
        }
    }

    fn push_args(&self, values: impl IntoIterator<Item = u64>) {
        self.args.borrow_mut().extend(values);
    }

    fn new_encoder(&self, id: u64) -> RenderEncoder {
        match &self.reject {
            Some(e) => RenderEncoder::__backend_new_rejected(1, id, 11, e.clone()),
            None => RenderEncoder::__backend_new(1, id, 11),
        }
    }
}

#[cfg(feature = "graphics")]
impl GraphicsOps for Counted {
    fn create_render_pipeline(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        _: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        self.op("create_render_pipeline");
        self.push_args([input_len(&vs), input_len(&fs)]);
        self.result(PipelineHandle::__backend_new(71, 11))
    }

    fn create_render_pipeline_with_depth(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        _: &BindingLayout,
        _: DepthFormat,
    ) -> Result<PipelineHandle, ContractError> {
        self.op("create_render_pipeline_with_depth");
        self.push_args([input_len(&vs), input_len(&fs)]);
        self.result(PipelineHandle::__backend_new(72, 11))
    }

    fn create_render_pipeline_with_requirements(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        _: &BindingLayout,
        _: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        self.op("create_render_pipeline_with_requirements");
        self.push_args([input_len(&vs), input_len(&fs)]);
        self.result(PipelineHandle::__backend_new(73, 11))
    }

    fn create_render_pipeline_with_depth_and_requirements(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        _: &BindingLayout,
        _: DepthFormat,
        _: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        self.op("create_render_pipeline_with_depth_and_requirements");
        self.push_args([input_len(&vs), input_len(&fs)]);
        self.result(PipelineHandle::__backend_new(74, 11))
    }

    fn create_render_pipeline_with_descriptor(
        &self,
        desc: &RenderPipelineDescriptor<'_>,
    ) -> Result<PipelineHandle, ContractError> {
        self.op("create_render_pipeline_with_descriptor");
        let fragment = desc.fragment.as_ref();
        self.push_args([
            wgsl_len(&desc.vertex.module),
            fragment.map_or(0, |f| wgsl_len(&f.module)),
            desc.color_targets().len() as u64,
        ]);
        self.result(PipelineHandle::__backend_new(75, 11))
    }

    fn render_pipeline_binding_layout(
        &self,
        pipeline: &PipelineHandle,
    ) -> Result<BindingLayout, ContractError> {
        self.op("render_pipeline_binding_layout");
        self.push_args([pipeline.__backend_id()]);
        self.result(BindingLayout::new(vec![7, 5]))
    }

    fn create_offscreen_target(
        &self,
        width: u32,
        height: u32,
        _: PixelFormat,
    ) -> Result<RenderTargetHandle, ContractError> {
        self.op("create_offscreen_target");
        self.push_args([u64::from(width), u64::from(height)]);
        self.result(RenderTargetHandle::__backend_new(1, 81, 11))
    }

    fn create_offscreen_target_with_depth(
        &self,
        width: u32,
        height: u32,
        _: PixelFormat,
        _: DepthConfig,
    ) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> {
        self.op("create_offscreen_target_with_depth");
        self.push_args([u64::from(width), u64::from(height)]);
        self.result((
            RenderTargetHandle::__backend_new(1, 82, 11),
            RenderTargetHandle::__backend_new(1, 83, 11),
        ))
    }

    fn destroy_offscreen_target(&self, _: RenderTargetHandle) {
        self.op("destroy_offscreen_target");
    }

    fn create_render_encoder(&self, _: &RenderTargetHandle) -> RenderEncoder {
        self.op("create_render_encoder");
        self.new_encoder(91)
    }

    fn create_render_encoder_with_depth(
        &self,
        target: &RenderTargetHandle,
        depth_target: &RenderTargetHandle,
        clear_color: [f32; 4],
    ) -> RenderEncoder {
        self.op("create_render_encoder_with_depth");
        self.push_args([
            target.__backend_id(),
            depth_target.__backend_id(),
            u64::from(clear_color[0].to_bits()),
        ]);
        self.new_encoder(92)
    }

    fn draw(
        &self,
        encoder: &mut RenderEncoder,
        _: &PipelineHandle,
        vertex_buffer: &BufferHandle,
        vertex_count: u32,
    ) -> Result<(), ContractError> {
        self.op("draw");
        self.push_args([vertex_buffer.__backend_id(), u64::from(vertex_count)]);
        self.on_encoder(encoder)
    }

    fn draw_ex(
        &self,
        encoder: &mut RenderEncoder,
        _: &PipelineHandle,
        vertex_buffer: &BufferHandle,
        vertex_count: u32,
        vertex_constants: &[ConstantBinding<'_>],
    ) -> Result<(), ContractError> {
        self.op("draw_ex");
        self.push_args([
            vertex_buffer.__backend_id(),
            u64::from(vertex_count),
            vertex_constants.len() as u64,
        ]);
        self.on_encoder(encoder)
    }

    fn set_pipeline(
        &self,
        encoder: &mut RenderEncoder,
        _: &PipelineHandle,
    ) -> Result<(), ContractError> {
        self.op("set_pipeline");
        self.on_encoder(encoder)
    }

    fn set_vertex_buffer(
        &self,
        encoder: &mut RenderEncoder,
        slot: u32,
        _: &BufferHandle,
        offset: u64,
        size: Option<u64>,
    ) -> Result<(), ContractError> {
        self.op("set_vertex_buffer");
        self.push_args([u64::from(slot), offset, size.unwrap_or(0)]);
        self.on_encoder(encoder)
    }

    fn set_index_buffer(
        &self,
        encoder: &mut RenderEncoder,
        _: &BufferHandle,
        format: IndexFormat,
        offset: u64,
        size: Option<u64>,
    ) -> Result<(), ContractError> {
        self.op("set_index_buffer");
        self.push_args([
            u64::from(format == IndexFormat::Uint16),
            offset,
            size.unwrap_or(0),
        ]);
        self.on_encoder(encoder)
    }

    fn set_immediates(
        &self,
        encoder: &mut RenderEncoder,
        offset: u32,
        data: &[u8],
    ) -> Result<(), ContractError> {
        self.op("set_immediates");
        self.push_args([u64::from(offset), data.len() as u64]);
        self.on_encoder(encoder)
    }

    fn set_bind_group(
        &self,
        encoder: &mut RenderEncoder,
        index: u32,
        group: &BindGroup<'_>,
        dynamic_offsets: &[u32],
    ) -> Result<(), ContractError> {
        self.op("set_bind_group");
        self.push_args([u64::from(index), group.__backend_device_id()]);
        self.push_args(dynamic_offsets.iter().map(|&offset| u64::from(offset)));
        self.on_encoder(encoder)
    }

    fn set_viewport(
        &self,
        encoder: &mut RenderEncoder,
        viewport: Viewport,
    ) -> Result<(), ContractError> {
        self.op("set_viewport");
        self.push_args([
            u64::from(viewport.x.to_bits()),
            u64::from(viewport.y.to_bits()),
            u64::from(viewport.width.to_bits()),
            u64::from(viewport.height.to_bits()),
            u64::from(viewport.min_depth.to_bits()),
            u64::from(viewport.max_depth.to_bits()),
        ]);
        self.on_encoder(encoder)
    }

    fn set_scissor_rect(
        &self,
        encoder: &mut RenderEncoder,
        rect: ScissorRect,
    ) -> Result<(), ContractError> {
        self.op("set_scissor_rect");
        self.push_args([
            u64::from(rect.x),
            u64::from(rect.y),
            u64::from(rect.width),
            u64::from(rect.height),
        ]);
        self.on_encoder(encoder)
    }

    fn set_blend_constant(
        &self,
        encoder: &mut RenderEncoder,
        color: [f32; 4],
    ) -> Result<(), ContractError> {
        self.op("set_blend_constant");
        self.push_args(color.map(|c| u64::from(c.to_bits())));
        self.on_encoder(encoder)
    }

    fn set_stencil_reference(
        &self,
        encoder: &mut RenderEncoder,
        reference: u32,
    ) -> Result<(), ContractError> {
        self.op("set_stencil_reference");
        self.push_args([u64::from(reference)]);
        self.on_encoder(encoder)
    }

    fn draw_range(
        &self,
        encoder: &mut RenderEncoder,
        range: DrawRange,
    ) -> Result<(), ContractError> {
        self.op("draw_range");
        self.push_args(
            [
                range.first_vertex,
                range.vertex_count,
                range.first_instance,
                range.instance_count,
            ]
            .map(u64::from),
        );
        self.on_encoder(encoder)
    }

    fn draw_indexed(
        &self,
        encoder: &mut RenderEncoder,
        range: IndexedDrawRange,
    ) -> Result<(), ContractError> {
        self.op("draw_indexed");
        self.push_args(
            [
                range.first_index,
                range.index_count,
                range.base_vertex.cast_unsigned(),
                range.first_instance,
                range.instance_count,
            ]
            .map(u64::from),
        );
        self.on_encoder(encoder)
    }

    fn draw_mesh_tasks(
        &self,
        encoder: &mut RenderEncoder,
        group_count: [u32; 3],
    ) -> Result<(), ContractError> {
        self.op("draw_mesh_tasks");
        self.push_args(group_count.map(u64::from));
        self.on_encoder(encoder)
    }

    fn draw_mesh_tasks_indirect(
        &self,
        encoder: &mut RenderEncoder,
        indirect: &BufferHandle,
        indirect_offset: u64,
    ) -> Result<(), ContractError> {
        self.op("draw_mesh_tasks_indirect");
        self.push_args([indirect.__backend_id(), indirect_offset]);
        self.on_encoder(encoder)
    }

    fn multi_draw_mesh_tasks_indirect(
        &self,
        encoder: &mut RenderEncoder,
        indirect: &BufferHandle,
        indirect_offset: u64,
        count: u32,
    ) -> Result<(), ContractError> {
        self.op("multi_draw_mesh_tasks_indirect");
        self.push_args([indirect.__backend_id(), indirect_offset, u64::from(count)]);
        self.on_encoder(encoder)
    }

    fn multi_draw_mesh_tasks_indirect_count(
        &self,
        encoder: &mut RenderEncoder,
        indirect: &BufferHandle,
        indirect_offset: u64,
        count_buffer: &BufferHandle,
        count_offset: u64,
        max_count: u32,
    ) -> Result<(), ContractError> {
        self.op("multi_draw_mesh_tasks_indirect_count");
        self.push_args([
            indirect.__backend_id(),
            indirect_offset,
            count_buffer.__backend_id(),
            count_offset,
            u64::from(max_count),
        ]);
        self.on_encoder(encoder)
    }

    fn insert_debug_marker(
        &self,
        encoder: &mut RenderEncoder,
        label: &str,
    ) -> Result<(), ContractError> {
        self.op("insert_debug_marker");
        self.push_args([label.len() as u64]);
        self.on_encoder(encoder)
    }

    fn push_debug_group(
        &self,
        encoder: &mut RenderEncoder,
        label: &str,
    ) -> Result<(), ContractError> {
        self.op("push_debug_group");
        self.push_args([label.len() as u64]);
        self.on_encoder(encoder)
    }

    fn pop_debug_group(&self, encoder: &mut RenderEncoder) -> Result<(), ContractError> {
        self.op("pop_debug_group");
        self.on_encoder(encoder)
    }

    fn write_timestamp(
        &self,
        encoder: &mut RenderEncoder,
        _: &QuerySetHandle,
        index: u32,
    ) -> Result<(), ContractError> {
        self.op("GraphicsOps::write_timestamp");
        self.push_args([u64::from(index)]);
        self.on_encoder(encoder)
    }

    fn begin_pipeline_statistics_query(
        &self,
        encoder: &mut RenderEncoder,
        _: &QuerySetHandle,
        index: u32,
    ) -> Result<(), ContractError> {
        self.op("begin_pipeline_statistics_query");
        self.push_args([u64::from(index)]);
        self.on_encoder(encoder)
    }

    fn submit_render(
        &self,
        encoder: RenderEncoder,
        _: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.op("submit_render");
        self.on_encoder(&encoder)?;
        self.result(SubmitToken::__backend_new(1, 105, 1))
    }

    fn copy_target_to_buffer(
        &self,
        _: &mut CommandEncoder,
        target: &RenderTargetHandle,
        _: &BufferHandle,
        dst_offset: u64,
    ) -> Result<(), ContractError> {
        self.op("copy_target_to_buffer");
        self.push_args([target.__backend_id(), dst_offset]);
        self.result(())
    }
}

impl Device for Counted {
    fn start_capture(&self, _: &CaptureDestination) -> Result<DeviceCapture, ContractError> {
        self.op("start_capture");
        self.result(DeviceCapture::__backend_new(Box::new(LoggedCapture(
            Rc::clone(&self.gets),
        ))))
    }

    fn registry_entry_id(&self) -> Result<RegistryEntryId, ContractError> {
        self.op("registry_entry_id");
        self.result(RegistryEntryId::from_u64(41))
    }

    fn fingerprint(&self) -> Result<DeviceFingerprint, ContractError> {
        self.op("fingerprint");
        self.result(DeviceFingerprint::from_u64(43))
    }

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
        self.generation_now.get()
    }

    fn accepted_pipeline_inputs(&self) -> PipelineInputKinds {
        PipelineInputKinds::new()
            .with(PipelineInputKind::Msl)
            .with(PipelineInputKind::Ptx)
            .with(PipelineInputKind::Wgsl)
            .with(PipelineInputKind::WgslWithOptions)
    }

    fn memory(&self) -> &dyn MemoryOps {
        self.get("memory");
        self
    }

    fn queue(&self) -> &dyn CommandQueue {
        self.get("queue");
        self
    }

    fn create_queue(
        &self,
        _: &QueueDescriptor,
    ) -> Result<Box<dyn CommandQueue + '_>, ContractError> {
        self.op("create_queue");
        let queue: Box<dyn CommandQueue + '_> = Box::new(AddedQueue(self));
        if self.added_opens {
            Ok(queue)
        } else {
            self.result(queue)
        }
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

    fn internal_counters(&self) -> InternalCounters {
        self.get("internal_counters");
        counters()
    }

    fn allocator_report(&self) -> AllocatorReport {
        self.get("allocator_report");
        report()
    }

    fn compute(&self) -> Option<&dyn fandhe_silicon_core::execution::ComputeOps> {
        self.port("compute").then_some(self)
    }

    #[cfg(feature = "graphics")]
    fn graphics(&self) -> Option<&dyn fandhe_silicon_core::graphics::GraphicsOps> {
        self.port("graphics").then_some(self)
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
        self.hooks.then_some(self)
    }

    fn textures(&self) -> Option<&dyn fandhe_silicon_core::texture::TextureOps> {
        self.port("textures").then_some(self)
    }

    fn bindings(&self) -> Option<&dyn BindingOps> {
        self.port("bindings").then_some(self)
    }

    fn complex(&self) -> Option<&dyn fandhe_silicon_core::complex::ComplexOps> {
        self.port("complex").then_some(self)
    }

    fn query_sets(&self) -> Option<&dyn fandhe_silicon_core::query_set::QuerySetOps> {
        self.port("query_sets").then_some(self)
    }

    fn pipeline_caches(
        &self,
    ) -> Option<&dyn fandhe_silicon_core::pipeline_cache::PipelineCacheOps> {
        self.port("pipeline_caches").then_some(self)
    }

    fn diagnostic_messages(
        &self,
    ) -> Option<&dyn fandhe_silicon_core::diagnostic_message::DiagnosticMessageNotify> {
        self.port("diagnostic_messages").then_some(self)
    }

    fn dropped_logs(
        &self,
    ) -> Option<&dyn fandhe_silicon_core::diagnostic_message::DroppedLogReport> {
        self.port("dropped_logs").then_some(self)
    }

    #[cfg(feature = "native-blocking-wait")]
    fn native_kernels(&self) -> Option<&dyn fandhe_silicon_core::native_kernel::NativeKernelOps> {
        self.port("native_kernels").then_some(self)
    }

    #[cfg(feature = "artifact-inspection")]
    fn artifact_hooks(&self) -> Option<&dyn fandhe_silicon_core::artifact::ArtifactHooks> {
        self.get("artifact_hooks");
        self.hooks.then_some(self)
    }

    fn trace_status(&self) -> TraceStatus {
        self.get("trace_status");
        TRACE_STATUS
    }

    fn destroy(self: Box<Self>) {
        self.op("destroy");
    }
}

impl fandhe_silicon_core::diagnostic_message::DiagnosticMessageNotify for Counted {
    fn set_diagnostic_message_callback(
        &self,
        _: fandhe_silicon_core::diagnostic_message::DiagnosticMessageCallback,
    ) {
        self.op("set_diagnostic_message_callback");
    }

    fn take_diagnostic_messages(
        &self,
    ) -> fandhe_silicon_core::diagnostic_message::RetainedMessages {
        self.op("take_diagnostic_messages");
        fandhe_silicon_core::diagnostic_message::DiagnosticMessageRouter::new()
            .take_diagnostic_messages()
    }
}

/// 既定の本体からは出ない件数を返す。
impl fandhe_silicon_core::diagnostic_message::DroppedLogReport for Counted {
    fn dropped_log_count(&self) -> fandhe_silicon_core::diagnostic_message::DroppedLogCount {
        self.op("dropped_log_count");
        fandhe_silicon_core::diagnostic_message::DroppedLogCount::Counted(31)
    }
}

/// 既定の本体のままの口。各操作は `Err` を返す。
#[cfg(feature = "fault-injection")]
impl fandhe_silicon_core::fault::FaultHooks for Counted {}

/// 仕込んだ失敗があれば `Err` を返す口。
#[cfg(feature = "artifact-inspection")]
impl fandhe_silicon_core::artifact::ArtifactHooks for Counted {
    fn compile_and_write_binary_archive(
        &self,
        _: &str,
        _: &str,
        _: fandhe_silicon_core::execution::MslMathMode,
        _: &std::path::Path,
    ) -> Result<Vec<u8>, ContractError> {
        self.op("compile_and_write_binary_archive");
        self.result(Vec::new())
    }

    fn create_pipeline_from_archive_path(
        &self,
        _: &str,
        _: &str,
        _: fandhe_silicon_core::execution::MslMathMode,
        _: &std::path::Path,
        _: bool,
    ) -> Result<PipelineHandle, ContractError> {
        self.op("create_pipeline_from_archive_path");
        self.result(pipeline())
    }

    fn create_pipeline_checked_from_metallib(
        &self,
        _: &std::path::Path,
        _: &str,
        _: &[OperandSpec<'_>],
    ) -> Result<PipelineHandle, ContractError> {
        self.op("create_pipeline_checked_from_metallib");
        self.result(pipeline())
    }

    fn create_pipeline_checked_from_archive_path(
        &self,
        _: &str,
        _: &str,
        _: fandhe_silicon_core::execution::MslMathMode,
        _: &std::path::Path,
        _: bool,
        _: &[OperandSpec<'_>],
    ) -> Result<PipelineHandle, ContractError> {
        self.op("create_pipeline_checked_from_archive_path");
        self.result(pipeline())
    }
}

pub type Failable = (&'static str, fn(&dyn Device) -> Result<(), ContractError>);
pub type Other = (&'static str, fn(&dyn Device));

pub fn buffer() -> BufferHandle {
    BufferHandle::__backend_new(1, 1, 1, 64, BufferUsage::STORAGE)
}

/// 置き場つきの確保の記述子。
fn placed() -> AllocationDescriptor {
    AllocationDescriptor::new(64, BufferUsage::STORAGE, MemoryPlacement::GpuOnly)
}

pub fn pipeline() -> PipelineHandle {
    PipelineHandle::__backend_new(1, 1)
}

pub fn token() -> SubmitToken {
    SubmitToken::__backend_new(1, 1, 1)
}

pub fn encoder() -> CommandEncoder {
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

pub fn query_set() -> QuerySetHandle {
    QuerySetHandle::__backend_new(1, 1, 1, QueryType::Timestamp, 4)
}

/// 組の添字 2・3 に時刻を書く指定。
pub fn timed(query_set: &QuerySetHandle) -> DispatchOptions<'_> {
    let mut writes = DispatchTimestampWrites::new(query_set);
    writes.beginning_index = Some(2);
    writes.end_index = Some(3);
    let mut options = DispatchOptions::new();
    options.timestamp_writes = Some(writes);
    options
}

/// DRM の問合せの引数と戻り値が、包みを通っても変わらないこと。
#[cfg(feature = "ext-interop")]
pub fn check_drm_queries(device: &dyn Device) {
    let interop = device.external_interop().unwrap();
    for (format, planes) in [
        (TextureFormat::Rgba8Unorm, 1),
        (TextureFormat::Bgra8Unorm, 2),
    ] {
        assert_eq!(
            interop.drm_format_modifiers(format),
            Ok(vec![DrmFormatModifier::new(71, planes)])
        );
    }
    assert_eq!(
        interop.drm_node(),
        Ok(DrmNode::new(
            Some(DrmDeviceNumber::new(226, 1)),
            Some(DrmDeviceNumber::new(226, 129)),
        ))
    );
}

/// dma-buf と画像の export の引数と戻り値が、包みを通っても変わらないこと。
#[cfg(all(feature = "ext-interop", unix))]
pub fn check_dma_buf_exports(device: &dyn Device, buffer: &BufferHandle) {
    let interop = device.external_interop().unwrap();
    let desc = image_desc();
    let image = interop.export_image_drm(&desc, &[81, 82]).unwrap();
    assert_eq!(image.modifier(), 81);
    let plane = DrmPlaneLayout::new(u64::from(desc.extent[0]), u64::from(desc.extent[1]), 2);
    assert_eq!(image.planes(), [plane]);
    let memory = interop.export_memory_dma_buf(buffer).unwrap();
    assert_eq!(
        (memory.byte_len(), memory.allocation_size()),
        (buffer.size(), buffer.__backend_id())
    );
}

/// イベントとメモリの export の引数と戻り値が、包みを通っても変わらないこと。`buffer` は unix でだけ使う。
#[cfg(feature = "ext-interop")]
pub fn check_process_exports(device: &dyn Device, buffer: &BufferHandle) {
    let interop = device.external_interop().unwrap();
    let event = interop
        .export_ipc_event(&SubmitToken::__backend_new(1, 0x0102, 1))
        .unwrap();
    let mut expected = [0u8; 64];
    expected[..2].copy_from_slice(&[2, 1]);
    assert_eq!(event.into_bytes(), expected);
    #[cfg(unix)]
    {
        let memory = interop.export_memory_shareable(buffer).unwrap();
        assert_eq!(
            (memory.byte_len(), memory.allocation_size()),
            (buffer.size(), buffer.__backend_id())
        );
    }
    #[cfg(not(unix))]
    let _ = buffer;
}

/// 共有イベントの export と import の引数と戻り値が、包みを通っても変わらないこと。
#[cfg(feature = "ext-interop")]
pub fn check_shared_events(device: &dyn Device) {
    let interop = device.external_interop().unwrap();
    let source = PhysicalGpuId {
        device_uuid: [72; 16],
        driver_uuid: None,
    };
    let (handle, value) = interop
        .export_shared_event(SubmitToken::__backend_new(1, 0x0102, 1))
        .unwrap();
    assert_eq!(value, 73);
    assert_eq!(handle.__backend_source_gpu(), Some(&source));
    assert_eq!(handle.__backend_into_payload::<u64>(), Some(0x0102));
    let handle = ExternalSharedEventHandle::__backend_new(5_u64, Some(source));
    let imported = interop.import_shared_event(handle, 7).unwrap();
    assert_eq!(imported.__backend_id(), 5_072_007);
}

/// 任意の口が要る `Result` を返す操作の表。
pub fn port_failable() -> Vec<Failable> {
    #[cfg_attr(
        not(any(
            feature = "native-blocking-wait",
            feature = "ext-interop",
            feature = "graphics"
        )),
        allow(unused_mut)
    )]
    let mut rows: Vec<Failable> = vec![
        #[cfg(feature = "hot-reload")]
        ("replace_pipeline", |d| {
            d.compute()
                .unwrap()
                .replace_pipeline(&mut PipelineHandle::__backend_new(51, 11), input())
        }),
        #[cfg(feature = "hot-reload")]
        ("replace_pipeline_checked", |d| {
            d.compute().unwrap().replace_pipeline_checked(
                &mut PipelineHandle::__backend_new(51, 11),
                input(),
                &[],
            )
        }),
        #[cfg(feature = "shader-validation")]
        ("create_pipeline_with_validation", |d| {
            d.compute()
                .unwrap()
                .create_pipeline_with_validation(input(), &layout(), Default::default())
                .map(drop)
        }),
        #[cfg(feature = "shader-validation")]
        ("create_pipeline_checked_with_validation", |d| {
            d.compute()
                .unwrap()
                .create_pipeline_checked_with_validation(
                    input(),
                    &layout(),
                    &[],
                    Default::default(),
                )
                .map(drop)
        }),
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
        ("create_pipeline_reported", |d| {
            d.compute()
                .unwrap()
                .create_pipeline_reported(input(), &layout(), &PipelineCreationOptions::new())
                .map(drop)
        }),
        ("create_cache", |d| {
            d.pipeline_caches()
                .unwrap()
                .create_cache(&PipelineCacheDescriptor::new())
                .map(drop)
        }),
        ("pipeline_cache_data", |d| {
            d.pipeline_caches()
                .unwrap()
                .pipeline_cache_data(&mut pipeline_cache(1))
                .map(drop)
        }),
        ("create_pipeline_with_group_memory", |d| {
            d.compute()
                .unwrap()
                .create_pipeline_with_group_memory(input(), &layout(), &[], 65_536)
                .map(drop)
        }),
        ("create_pipeline_with_subgroup_size", |d| {
            d.compute()
                .unwrap()
                .create_pipeline_with_subgroup_size(input(), &layout(), &[], 32)
                .map(drop)
        }),
        ("create_pipeline_with_options", |d| {
            d.compute()
                .unwrap()
                .create_pipeline_with_options(
                    input(),
                    &layout(),
                    &ComputePipelineOptions::new(true),
                )
                .map(drop)
        }),
        ("create_pipeline_checked_with_options", |d| {
            d.compute()
                .unwrap()
                .create_pipeline_checked_with_options(
                    input(),
                    &layout(),
                    &[],
                    &ComputePipelineOptions::new(false),
                )
                .map(drop)
        }),
        ("compile_diagnostics", |d| {
            d.compute()
                .unwrap()
                .compile_diagnostics(input(), &layout())
                .map(drop)
        }),
        ("pipeline_compile_info", |d| {
            d.compute()
                .unwrap()
                .pipeline_compile_info(&pipeline())
                .map(drop)
        }),
        ("pipeline_occupancy", |d| {
            d.compute()
                .unwrap()
                .pipeline_occupancy(&pipeline(), 64, 0)
                .map(drop)
        }),
        ("pipeline_max_threads", |d| {
            d.compute()
                .unwrap()
                .pipeline_max_threads(&pipeline())
                .map(drop)
        }),
        ("pipeline_binding_layout", |d| {
            d.compute()
                .unwrap()
                .pipeline_binding_layout(&pipeline())
                .map(drop)
        }),
        ("begin_create_pipeline", |d| {
            d.compute()
                .unwrap()
                .begin_create_pipeline(input(), &layout())
                .map(drop)
        }),
        ("create_texture", |d| {
            d.textures()
                .unwrap()
                .create_texture(&texture_desc())
                .map(drop)
        }),
        ("create_view", |d| {
            d.textures()
                .unwrap()
                .create_view(&texture(), &TextureViewDescriptor::new())
                .map(drop)
        }),
        ("create_external_texture", |d| {
            let t = texture();
            let v = TextureView::__backend_new(&t, 1, 1, 1);
            let desc = ExternalTextureDescriptor::new(ExternalTextureFormat::Rgba);
            d.textures()
                .unwrap()
                .create_external_texture(&desc, &[&v])
                .map(drop)
        }),
        ("create_sampler", |d| {
            d.textures()
                .unwrap()
                .create_sampler(&SamplerDescriptor::default())
                .map(drop)
        }),
        ("create_bind_group_layout", |d| {
            d.bindings()
                .unwrap()
                .create_bind_group_layout(&BindGroupLayoutDescriptor::new(&[]))
                .map(drop)
        }),
        ("create_pipeline_layout", |d| {
            d.bindings()
                .unwrap()
                .create_pipeline_layout(&PipelineLayoutDescriptor::new(&[], 0))
                .map(drop)
        }),
        ("create_bind_group", |d| {
            let layout = BindGroupLayout::__backend_new(11, &BindGroupLayoutDescriptor::new(&[]));
            d.bindings()
                .unwrap()
                .create_bind_group(&BindGroupDescriptor::new(&layout, &[]))
                .map(drop)
        }),
        ("record_complex", |d| {
            let buffer = buffer();
            let operand = ComplexBuffer {
                buffer: &buffer,
                offset: 0,
            };
            d.complex().unwrap().record_complex(
                &mut encoder(),
                ComplexOp::Neg,
                ComplexPrecision::F32,
                1,
                &[operand],
                operand,
            )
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
    rows.extend::<[Failable; 13]>([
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
        ("drm_format_modifiers", |d| {
            d.external_interop()
                .unwrap()
                .drm_format_modifiers(TextureFormat::Rgba8Unorm)
                .map(drop)
        }),
        ("drm_node", |d| {
            d.external_interop().unwrap().drm_node().map(drop)
        }),
        ("export_ipc_event", |d| {
            d.external_interop()
                .unwrap()
                .export_ipc_event(&token())
                .map(drop)
        }),
        ("export_shared_event", |d| {
            d.external_interop()
                .unwrap()
                .export_shared_event(token())
                .map(drop)
        }),
        ("import_shared_event", |d| {
            d.external_interop()
                .unwrap()
                .import_shared_event(ExternalSharedEventHandle::__backend_new((), None), 5)
                .map(drop)
        }),
    ]);
    #[cfg(all(feature = "ext-interop", unix))]
    rows.extend::<[Failable; 3]>([
        ("export_image_drm", |d| {
            d.external_interop()
                .unwrap()
                .export_image_drm(&image_desc(), &[0])
                .map(drop)
        }),
        ("export_memory_dma_buf", |d| {
            d.external_interop()
                .unwrap()
                .export_memory_dma_buf(&buffer())
                .map(drop)
        }),
        ("export_memory_shareable", |d| {
            d.external_interop()
                .unwrap()
                .export_memory_shareable(&buffer())
                .map(drop)
        }),
    ]);
    #[cfg(feature = "native-blocking-wait")]
    rows.push(("run", |d| {
        d.native_kernels()
            .unwrap()
            .run(&native_request(), &[], &buffer(), &buffer())
    }));
    #[cfg(feature = "graphics")]
    rows.extend(graphics_failable());
    rows
}

#[cfg(feature = "graphics")]
fn render_encoder() -> RenderEncoder {
    RenderEncoder::__backend_new(1, 1, 1)
}

#[cfg(feature = "graphics")]
fn render_target() -> RenderTargetHandle {
    RenderTargetHandle::__backend_new(1, 1, 1)
}

#[cfg(feature = "graphics")]
fn depth_config() -> DepthConfig {
    DepthConfig {
        format: DepthFormat::Depth32Float,
        clear_value: 1.0,
        compare: CompareFunction::Less,
        write_enabled: true,
    }
}

/// 描画の `Result` を返す操作の表。
#[cfg(feature = "graphics")]
fn graphics_failable() -> Vec<Failable> {
    vec![
        ("create_render_pipeline", |d| {
            d.graphics()
                .unwrap()
                .create_render_pipeline(input(), input(), &layout())
                .map(drop)
        }),
        ("create_render_pipeline_with_depth", |d| {
            d.graphics()
                .unwrap()
                .create_render_pipeline_with_depth(
                    input(),
                    input(),
                    &layout(),
                    DepthFormat::Depth32Float,
                )
                .map(drop)
        }),
        ("create_render_pipeline_with_requirements", |d| {
            d.graphics()
                .unwrap()
                .create_render_pipeline_with_requirements(input(), input(), &layout(), &[])
                .map(drop)
        }),
        ("create_render_pipeline_with_depth_and_requirements", |d| {
            d.graphics()
                .unwrap()
                .create_render_pipeline_with_depth_and_requirements(
                    input(),
                    input(),
                    &layout(),
                    DepthFormat::Depth32Float,
                    &[],
                )
                .map(drop)
        }),
        ("create_render_pipeline_with_descriptor", |d| {
            let module = || ShaderModuleSource::Wgsl { source: "s" };
            let mut desc = RenderPipelineDescriptor::new(VertexState::new(module()));
            desc.fragment = Some(FragmentState::new(module()));
            d.graphics()
                .unwrap()
                .create_render_pipeline_with_descriptor(&desc)
                .map(drop)
        }),
        ("render_pipeline_binding_layout", |d| {
            d.graphics()
                .unwrap()
                .render_pipeline_binding_layout(&pipeline())
                .map(drop)
        }),
        ("create_offscreen_target", |d| {
            d.graphics()
                .unwrap()
                .create_offscreen_target(4, 2, PixelFormat::Rgba8Unorm)
                .map(drop)
        }),
        ("create_offscreen_target_with_depth", |d| {
            d.graphics()
                .unwrap()
                .create_offscreen_target_with_depth(4, 2, PixelFormat::Rgba8Unorm, depth_config())
                .map(drop)
        }),
        ("draw", |d| {
            d.graphics()
                .unwrap()
                .draw(&mut render_encoder(), &pipeline(), &buffer(), 3)
        }),
        ("draw_ex", |d| {
            d.graphics()
                .unwrap()
                .draw_ex(&mut render_encoder(), &pipeline(), &buffer(), 3, &[])
        }),
        ("set_pipeline", |d| {
            d.graphics()
                .unwrap()
                .set_pipeline(&mut render_encoder(), &pipeline())
        }),
        ("set_vertex_buffer", |d| {
            d.graphics()
                .unwrap()
                .set_vertex_buffer(&mut render_encoder(), 0, &buffer(), 0, None)
        }),
        ("set_index_buffer", |d| {
            d.graphics().unwrap().set_index_buffer(
                &mut render_encoder(),
                &buffer(),
                IndexFormat::Uint16,
                0,
                None,
            )
        }),
        ("set_immediates", |d| {
            d.graphics()
                .unwrap()
                .set_immediates(&mut render_encoder(), 0, &[0; 4])
        }),
        ("set_bind_group", |d| {
            let layout = BindGroupLayout::__backend_new(1, &BindGroupLayoutDescriptor::new(&[]));
            d.graphics().unwrap().set_bind_group(
                &mut render_encoder(),
                0,
                &BindGroup::__backend_new(1, &layout, &[]),
                &[],
            )
        }),
        ("set_viewport", |d| {
            d.graphics().unwrap().set_viewport(
                &mut render_encoder(),
                Viewport {
                    x: 0.0,
                    y: 0.0,
                    width: 4.0,
                    height: 2.0,
                    min_depth: 0.0,
                    max_depth: 1.0,
                },
            )
        }),
        ("set_scissor_rect", |d| {
            d.graphics().unwrap().set_scissor_rect(
                &mut render_encoder(),
                ScissorRect {
                    x: 0,
                    y: 0,
                    width: 4,
                    height: 2,
                },
            )
        }),
        ("set_blend_constant", |d| {
            d.graphics()
                .unwrap()
                .set_blend_constant(&mut render_encoder(), [0.0; 4])
        }),
        ("set_stencil_reference", |d| {
            d.graphics()
                .unwrap()
                .set_stencil_reference(&mut render_encoder(), 1)
        }),
        ("draw_range", |d| {
            d.graphics().unwrap().draw_range(
                &mut render_encoder(),
                DrawRange {
                    first_vertex: 0,
                    vertex_count: 3,
                    first_instance: 0,
                    instance_count: 1,
                },
            )
        }),
        ("draw_indexed", |d| {
            d.graphics().unwrap().draw_indexed(
                &mut render_encoder(),
                IndexedDrawRange {
                    first_index: 0,
                    index_count: 3,
                    base_vertex: 0,
                    first_instance: 0,
                    instance_count: 1,
                },
            )
        }),
        ("draw_mesh_tasks", |d| {
            d.graphics()
                .unwrap()
                .draw_mesh_tasks(&mut render_encoder(), [1, 1, 1])
        }),
        ("draw_mesh_tasks_indirect", |d| {
            d.graphics()
                .unwrap()
                .draw_mesh_tasks_indirect(&mut render_encoder(), &buffer(), 0)
        }),
        ("multi_draw_mesh_tasks_indirect", |d| {
            d.graphics().unwrap().multi_draw_mesh_tasks_indirect(
                &mut render_encoder(),
                &buffer(),
                0,
                2,
            )
        }),
        ("multi_draw_mesh_tasks_indirect_count", |d| {
            d.graphics().unwrap().multi_draw_mesh_tasks_indirect_count(
                &mut render_encoder(),
                &buffer(),
                0,
                &buffer(),
                0,
                2,
            )
        }),
        ("insert_debug_marker", |d| {
            d.graphics()
                .unwrap()
                .insert_debug_marker(&mut render_encoder(), "m")
        }),
        ("push_debug_group", |d| {
            d.graphics()
                .unwrap()
                .push_debug_group(&mut render_encoder(), "g")
        }),
        ("pop_debug_group", |d| {
            d.graphics().unwrap().pop_debug_group(&mut render_encoder())
        }),
        ("GraphicsOps::write_timestamp", |d| {
            d.graphics()
                .unwrap()
                .write_timestamp(&mut render_encoder(), &query_set(), 2)
        }),
        ("begin_pipeline_statistics_query", |d| {
            d.graphics().unwrap().begin_pipeline_statistics_query(
                &mut render_encoder(),
                &query_set(),
                1,
            )
        }),
        ("submit_render", |d| {
            d.graphics()
                .unwrap()
                .submit_render(render_encoder(), &[])
                .map(drop)
        }),
        ("copy_target_to_buffer", |d| {
            d.graphics().unwrap().copy_target_to_buffer(
                &mut encoder(),
                &render_target(),
                &buffer(),
                8,
            )
        }),
    ]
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
    #[cfg_attr(not(feature = "graphics"), allow(unused_mut))]
    let mut rows: Vec<Other> = vec![
        ("compute_extension_values", |d| {
            let _ = d.compute().unwrap().compute_extension_values();
        }),
        ("pipeline_cache_key", |d| {
            let _ = d.compute().unwrap().pipeline_cache_key(&input(), true);
        }),
        ("build_parallelism", |d| {
            let _ = d.compute().unwrap().build_parallelism();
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
        ("destroy_external_texture", |d| {
            d.textures()
                .unwrap()
                .destroy_external_texture(ExternalTexture::__backend_new(&[], 1, 1, 1))
        }),
        ("QuerySetOps::destroy", |d| {
            d.query_sets().unwrap().destroy(query_set())
        }),
    ];
    #[cfg(feature = "graphics")]
    rows.extend::<[Other; 3]>([
        ("destroy_offscreen_target", |d| {
            d.graphics()
                .unwrap()
                .destroy_offscreen_target(render_target())
        }),
        ("create_render_encoder", |d| {
            let _ = d
                .graphics()
                .unwrap()
                .create_render_encoder(&render_target());
        }),
        ("create_render_encoder_with_depth", |d| {
            let _ = d.graphics().unwrap().create_render_encoder_with_depth(
                &render_target(),
                &render_target(),
                [0.0; 4],
            );
        }),
    ]);
    rows
}

/// `Result` を返す操作の表。値は捨てて `Ok(())` に揃える。
pub fn failable() -> Vec<Failable> {
    let mut all = base_failable();
    all.extend(port_failable());
    all
}

/// 試験用の常駐の集合のハンドル。
pub fn residency_set() -> ResidencySetHandle {
    ResidencySetHandle::__backend_new(1, 61, 1)
}

/// 試験用のヒープのハンドル。
pub fn heap_handle() -> HeapHandle {
    HeapHandle::__backend_new(1, 71, 1)
}

/// 包みのヒープの操作に渡した値と中の戻り値が、変わらずに届くこと。`args` は中の `Counted` の欄。
pub fn check_heap_arguments(device: &dyn Device, args: &RefCell<Vec<u64>>) {
    let memory = device.memory();
    let storage = BufferUsage::STORAGE;
    let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD;
    let heap = memory
        .create_heap(&HeapDescriptor::new(4096, usage))
        .unwrap();
    assert_eq!(heap.__backend_id(), 71);
    let placed = memory.place_buffer(&heap, 256, 80, storage).unwrap();
    assert_eq!((placed.size(), placed.usage()), (80, storage));
    assert_eq!(memory.heap_max_available(&heap, 16), Ok(768));
    assert_eq!(
        memory.heap_purgeable_state(&heap),
        Ok(PurgeableState::Volatile)
    );
    assert_eq!(
        memory.buffer_requirements(72, usage),
        Ok(BufferRequirements::__backend_new(96, 32))
    );
    assert_eq!(
        memory.dedicated_requirement(88, storage),
        Ok(DedicatedRequirement::Preferred)
    );
    memory.release_heap(heap);
    let (all, one) = (u64::from(usage.bits()), u64::from(storage.bits()));
    assert_eq!(
        *args.borrow(),
        [
            4096, all, 71, 256, 80, one, 71, 16, 71, 72, all, 88, one, 71
        ]
    );
}

/// 試験用の常駐の優先度。
pub fn residency_priority() -> ResidencyPriority {
    ResidencyPriority::new(0.5).expect("a value in the range")
}

/// 書き込みの値を作る操作と確定に渡した値が、変わらずに中へ届くこと。`args` は中の `Counted` の欄。
pub fn check_staging_arguments(device: &dyn Device, args: &RefCell<Vec<u64>>) {
    let buffer = BufferHandle::__backend_new(1, 99, 1, 64, BufferUsage::UPLOAD);
    let mut write = device.memory().write_buffer_with(&buffer, 8, 4).unwrap();
    write.copy_from_slice(&[5, 6, 7, 8]).unwrap();
    write.finish().unwrap();
    assert_eq!(*args.borrow(), [99, 8, 4, 99, 8, 5, 6, 7, 8]);
}

/// 包みの常駐の操作に渡した値が、変わらずに中へ届くこと。`args` は中の `Counted` の欄。
pub fn check_residency_arguments(device: &dyn Device, args: &RefCell<Vec<u64>>) {
    let memory = device.memory();
    let buffer = BufferHandle::__backend_new(1, 99, 1, 64, BufferUsage::STORAGE);
    let set = memory.create_residency_set().unwrap();
    memory.residency_set_add(&set, &buffer).unwrap();
    memory.residency_set_remove(&set, &buffer).unwrap();
    memory.residency_set_commit(&set).unwrap();
    memory
        .set_residency_priority(&buffer, residency_priority())
        .unwrap();
    memory.set_residency_limit(Some(4096)).unwrap();
    memory.set_residency_limit(None).unwrap();
    let after = [SubmitToken::__backend_new(1, 7, 1)];
    let token = device
        .queue()
        .submit_with_residency_sets(vec![encoder(), encoder()], &after, &[], &[&set, &set])
        .unwrap();
    assert_eq!(token.sequence, 105);
    memory.release_residency_set(set);
    let bits = u64::from(0.5_f32.to_bits());
    assert_eq!(
        *args.borrow(),
        [
            61, 99, 61, 99, 61, 99, bits, 1, 4096, 0, 0, 2, 0, 7, 61, 61, 61
        ]
    );
}

/// `Result` を返さない操作の表。
pub fn others() -> Vec<Other> {
    let mut all = base_others();
    all.extend(port_others());
    all
}

/// 束縛も定数も持たない組。包みを通さずに作る。
pub fn empty_checked(pipeline: &PipelineHandle) -> CheckedBindings<'_> {
    match CheckedBindings::__backend_check(pipeline, &[], &[], &[], |_| Ok(0), 0) {
        Ok(checked) => checked,
        Err(e) => panic!("the empty set passes the checks: {e:?}"),
    }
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
        ("allocate_transient", |d| {
            d.memory()
                .allocate_transient(8, BufferUsage::STORAGE)
                .map(drop)
        }),
        ("upload", |d| d.memory().upload(&buffer(), 0, &[0; 4])),
        ("write_buffer_with", |d| {
            d.memory().write_buffer_with(&buffer(), 0, 4).map(drop)
        }),
        ("finish_buffer_write", |d| {
            let region = __BackendStagingRegion::new(4)?;
            d.memory().finish_buffer_write(&buffer(), 0, region)
        }),
        ("copy_buffer_to_buffer", |d| {
            d.memory()
                .copy_buffer_to_buffer(&mut encoder(), &buffer(), 0, &buffer(), 0, 4)
        }),
        ("clear_buffer", |d| {
            d.memory().clear_buffer(&mut encoder(), &buffer(), 0, 4)
        }),
        ("create_residency_set", |d| {
            d.memory().create_residency_set().map(drop)
        }),
        ("residency_set_add", |d| {
            d.memory().residency_set_add(&residency_set(), &buffer())
        }),
        ("residency_set_remove", |d| {
            d.memory().residency_set_remove(&residency_set(), &buffer())
        }),
        ("residency_set_commit", |d| {
            d.memory().residency_set_commit(&residency_set())
        }),
        ("set_residency_priority", |d| {
            d.memory()
                .set_residency_priority(&buffer(), residency_priority())
        }),
        ("set_residency_limit", |d| {
            d.memory().set_residency_limit(Some(64))
        }),
        ("create_heap", |d| {
            d.memory()
                .create_heap(&HeapDescriptor::new(64, BufferUsage::STORAGE))
                .map(drop)
        }),
        ("place_buffer", |d| {
            d.memory()
                .place_buffer(&heap_handle(), 0, 8, BufferUsage::STORAGE)
                .map(drop)
        }),
        ("heap_max_available", |d| {
            d.memory().heap_max_available(&heap_handle(), 16).map(drop)
        }),
        ("heap_purgeable_state", |d| {
            d.memory().heap_purgeable_state(&heap_handle()).map(drop)
        }),
        ("buffer_requirements", |d| {
            d.memory()
                .buffer_requirements(8, BufferUsage::STORAGE)
                .map(drop)
        }),
        ("dedicated_requirement", |d| {
            d.memory()
                .dedicated_requirement(8, BufferUsage::STORAGE)
                .map(drop)
        }),
        ("set_memory_limit", |d| d.memory().set_memory_limit(Some(4))),
        ("release_cached_memory", |d| {
            d.memory().release_cached_memory().map(drop)
        }),
        ("take_memory_events", |d| {
            d.memory().take_memory_events().map(drop)
        }),
        ("allocate_placed", |d| {
            d.memory().allocate_placed(&placed()).map(drop)
        }),
        ("is_write_combined", |d| {
            d.memory().is_write_combined(&buffer()).map(drop)
        }),
        ("prefetch_buffer", |d| {
            d.memory()
                .prefetch_buffer(&buffer(), 0, 4, MemoryLocation::Device)
        }),
        ("advise_buffer", |d| {
            d.memory()
                .advise_buffer(&buffer(), 0, 4, MemoryAdvice::ReadMostly)
        }),
        ("discard_buffer", |d| {
            d.memory().discard_buffer(&buffer(), 0, 4)
        }),
        ("discard_and_prefetch_buffer", |d| {
            d.memory()
                .discard_and_prefetch_buffer(&buffer(), 0, 4, MemoryLocation::Host)
        }),
        ("unmap", |d| d.memory().unmap(&mut buffer())),
        ("mapped_range", |d| {
            d.memory().mapped_range(&buffer(), 0, 4).map(drop)
        }),
        ("mapped_range_mut", |d| {
            d.memory().mapped_range_mut(&mut buffer(), 0, 4).map(drop)
        }),
        ("create_queue", |d| {
            d.create_queue(&Default::default()).map(drop)
        }),
        ("submit", |d| d.queue().submit(encoder(), &[]).map(drop)),
        ("submit_many", |d| {
            d.queue().submit_many(vec![encoder()], &[], &[]).map(drop)
        }),
        ("submit_with_residency_sets", |d| {
            d.queue()
                .submit_with_residency_sets(vec![encoder()], &[], &[], &[&residency_set()])
                .map(drop)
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
        ("dispatch_indirect_ex", |d| {
            d.queue().dispatch_indirect_ex(
                &mut encoder(),
                &pipeline(),
                &[],
                &[],
                &buffer(),
                0,
                [1, 1, 1],
                &[],
            )
        }),
        ("begin_capture", |d| {
            d.queue()
                .begin_capture(&CaptureDestination::DeveloperTools)
                .map(drop)
        }),
        ("start_capture", |d| {
            d.start_capture(&CaptureDestination::TraceDocument("secret/path".into()))
                .map(drop)
        }),
        ("registry_entry_id", |d| d.registry_entry_id().map(drop)),
        ("fingerprint", |d| d.fingerprint().map(drop)),
        ("set_encoder_label", |d| {
            d.queue().set_encoder_label(&mut encoder(), "secret pass")
        }),
        ("dispatch_threads_ex", |d| {
            d.queue().dispatch_threads_ex(
                &mut encoder(),
                &pipeline(),
                &[],
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            )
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
        ("check_bindings", |d| {
            d.queue()
                .check_bindings(&pipeline(), &[], &[], &[])
                .map(drop)
        }),
        ("dispatch_prechecked", |d| {
            let pipeline = pipeline();
            let checked = empty_checked(&pipeline);
            d.queue()
                .dispatch_prechecked(&mut encoder(), &checked, [1, 1, 1], [1, 1, 1], &[])
        }),
        ("dispatch_with_attributes", |d| {
            d.queue().dispatch_with_attributes(
                &mut encoder(),
                &pipeline(),
                &[],
                &[],
                [2, 1, 1],
                [1, 1, 1],
                &[],
                &LaunchAttributes::new().with_cluster_size([2, 1, 1]),
            )
        }),
        ("dispatch_with_options", |d| {
            let set = query_set();
            d.queue().dispatch_with_options(
                &mut encoder(),
                &pipeline(),
                &[],
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
                &timed(&set),
            )
        }),
        ("dispatch_checked_with_options", |d| {
            let set = query_set();
            d.queue().dispatch_checked_with_options(
                &mut encoder(),
                &pipeline(),
                &[],
                &[],
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
                &timed(&set),
            )
        }),
        ("dispatch_prechecked_with_options", |d| {
            let (pipeline, set) = (pipeline(), query_set());
            let checked = empty_checked(&pipeline);
            d.queue().dispatch_prechecked_with_options(
                &mut encoder(),
                &checked,
                [1, 1, 1],
                [1, 1, 1],
                &[],
                &timed(&set),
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
        ("map_async", |d| {
            let callback = Box::new(|_: Result<(), ContractError>| {});
            d.memory()
                .map_async(&buffer(), MapMode::Read, 0, 4, callback);
        }),
        ("free", |d| d.memory().free(buffer())),
        ("MemoryOps::destroy", |d| d.memory().destroy(buffer())),
        ("release_residency_set", |d| {
            d.memory().release_residency_set(residency_set())
        }),
        ("release_heap", |d| d.memory().release_heap(heap_handle())),
        #[cfg(feature = "hot-reload")]
        ("pending_pipeline_release_count", |d| {
            let _ = d.compute().unwrap().pending_pipeline_release_count();
        }),
        ("pending_release_count", |d| {
            let _ = d.memory().pending_release_count();
        }),
        ("memory_report", |d| {
            let _ = d.memory().memory_report();
        }),
        ("reset_peak_memory", |d| d.memory().reset_peak_memory()),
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
        ("query_entries", |d| {
            let _ = d.query_entries(FeatureId("k"));
        }),
        ("query_value", |d| {
            let _ = d.query_value(ValueKey("k"));
        }),
        ("tile_entries", |d| {
            let _ = d.tile_entries();
        }),
        ("instance_flags_supported", |d| {
            assert_eq!(
                d.instance_flags_supported(),
                InstanceFlags::DISCARD_HAL_LABELS
            );
        }),
    ]
}
