//! device を包む型の骨組み（TASK-140 のポインタ）。
//!
//! 包む型は非公開で、`Box<dyn Device>` を 1 つ持つ。`MemoryOps`・`CommandQueue`・`Capabilities` と、計算・テクスチャ・計測・外部連携・ネイティブの操作（`ops` module）と、feature `graphics` の描画の操作（`graphics` module）の method を
//! 中の同じ method へ 1 回だけ渡し、`Result` を返す操作が `Err` を返したら、同じ値の複製を `ErrorRouter` の範囲へ写す。
//! 呼び手へは値を変えずに返す。`run`・`poll`・`poll_ex` は返す前に、`ErrorRouter` の列に積まれた報告を配る。任意の口は中が `Some` のときだけ包みを返す。届く口は `__backend_scoped`（包む）と `__backend_unscoped`（外側の 1 段を外す）だけ。

use crate::adapter::{FeatureLevel, FeatureLevelSupport};
use crate::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, KeyList, LimitsTable,
};
use crate::capability_entries::CapabilityEntries;
use crate::compute_extension::SyncCombination;
use crate::device::{Device, DeviceDiagnostics, DeviceOwnership, as_custom};
use crate::error::{CompletionState, CompletionStateEx, ContractError, RetryPolicy};
use crate::error_scope::{ErrorFilter, ErrorRouter};
use crate::execution::{
    Binding, CommandEncoder, CommandQueue, ConstantBinding, GpuTiming, ImportedSemaphoreHandle,
    OperandSpec, PipelineHandle, SubmitToken, ThreadgroupMemory,
};
use crate::limit_value::LimitValueQuery;
use crate::memory::{BufferHandle, BufferUsage, MemoryOps};
use crate::pipeline_input_kind::PipelineInputKinds;
use crate::texture_format::TextureFormat;
use crate::texture_format_features::TextureFormatFeatures;
use crate::value_key::ValueKey;

/// 中の device を持つ包み。`Drop` は実装しない（`destroy` で欄を取り出すため）。
struct ScopedDevice {
    inner: Box<dyn Device>,
}

/// `inner` を包んだ device を返す。包みは `inner` の操作が返した `Err` を `inner.errors()` の範囲へ写す。
#[doc(hidden)]
pub fn __backend_scoped(inner: Box<dyn Device>) -> Box<dyn Device> {
    Box::new(ScopedDevice { inner })
}

/// `device` が `__backend_scoped` の返した包みなら中の device を、違えば `device` をそのまま返す。外側の 1 段だけを外す。
#[doc(hidden)]
pub fn __backend_unscoped(device: &dyn Device) -> &dyn Device {
    match as_custom::<ScopedDevice>(device) {
        Some(scoped) => &*scoped.inner,
        None => device,
    }
}

mod ops;

#[cfg(feature = "graphics")]
mod graphics;

impl ScopedDevice {
    /// 中の口が無くなったときの `Unsupported`。
    fn unsupported(&self, op: &'static str) -> ContractError {
        ContractError::Unsupported {
            op,
            backend: self.inner.backend(),
        }
    }

    /// `Result` を返す操作の共通の道。入口で保留の配送を行い、`Err` は値を変えずに返しつつ複製を範囲へ写す。
    /// 返す前に `ErrorRouter::deliver_reports` で、操作の間に積まれた報告を配る。
    fn run<T>(
        &self,
        op: impl FnOnce(&dyn Device) -> Result<T, ContractError>,
    ) -> Result<T, ContractError> {
        let errors = self.inner.errors();
        errors.deliver_pending();
        let result = op(&*self.inner);
        if let Err(e) = &result {
            errors.record_returned(ErrorFilter::of(e), e);
        }
        errors.deliver_reports();
        result
    }
}

impl Capabilities for ScopedDevice {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.inner.query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.inner.limits()
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        self.inner.query_ex(feature)
    }

    fn query_list(&self, list: KeyList) -> Vec<(FeatureId, CapabilityQuery)> {
        self.inner.query_list(list)
    }

    fn query_sync_combination(&self, combination: SyncCombination) -> CapabilityQuery {
        self.inner.query_sync_combination(combination)
    }

    fn texture_format_features(&self, format: TextureFormat) -> TextureFormatFeatures {
        self.inner.texture_format_features(format)
    }

    fn query_entries(&self, key: FeatureId) -> CapabilityEntries {
        self.inner.query_entries(key)
    }

    fn query_value(&self, key: ValueKey) -> LimitValueQuery {
        self.inner.query_value(key)
    }
}

impl MemoryOps for ScopedDevice {
    fn allocate(&self, byte_len: u64, usage: BufferUsage) -> Result<BufferHandle, ContractError> {
        self.run(|d| d.memory().allocate(byte_len, usage))
    }

    fn upload(
        &self,
        dst: &BufferHandle,
        dst_offset: u64,
        bytes: &[u8],
    ) -> Result<(), ContractError> {
        self.run(|d| d.memory().upload(dst, dst_offset, bytes))
    }

    #[cfg(feature = "native-blocking-wait")]
    fn download_blocking(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
    ) -> Result<Vec<u8>, ContractError> {
        self.run(|d| d.memory().download_blocking(src, src_offset, byte_len))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn download_async(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
    ) {
        self.inner
            .memory()
            .download_async(src, src_offset, byte_len, callback)
    }

    #[cfg(target_arch = "wasm32")]
    fn download_async(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>)>,
    ) {
        self.inner
            .memory()
            .download_async(src, src_offset, byte_len, callback)
    }

    fn free(&self, buffer: BufferHandle) {
        self.inner.memory().free(buffer)
    }

    fn destroy(&self, buffer: BufferHandle) {
        self.inner.memory().destroy(buffer)
    }

    fn copy_buffer_to_buffer(
        &self,
        encoder: &mut CommandEncoder,
        src: &BufferHandle,
        src_offset: u64,
        dst: &BufferHandle,
        dst_offset: u64,
        size: u64,
    ) -> Result<(), ContractError> {
        self.run(|d| {
            d.memory()
                .copy_buffer_to_buffer(encoder, src, src_offset, dst, dst_offset, size)
        })
    }

    fn clear_buffer(
        &self,
        encoder: &mut CommandEncoder,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
    ) -> Result<(), ContractError> {
        self.run(|d| d.memory().clear_buffer(encoder, buffer, offset, size))
    }

    fn pending_release_count(&self) -> Option<u64> {
        self.inner.memory().pending_release_count()
    }
}

impl CommandQueue for ScopedDevice {
    fn create_encoder(&self) -> CommandEncoder {
        self.inner.queue().create_encoder()
    }

    fn submit(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.run(|d| d.queue().submit(commands, wait))
    }

    fn submit_many(
        &self,
        commands: Vec<CommandEncoder>,
        after: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.run(|d| d.queue().submit_many(commands, after, wait))
    }

    fn poll(&self, token: SubmitToken) -> CompletionState {
        self.inner.errors().deliver_pending();
        let state = self.inner.queue().poll(token);
        self.inner.errors().deliver_reports();
        state
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState) + Send>) {
        self.inner.queue().on_complete(token, callback)
    }

    #[cfg(target_arch = "wasm32")]
    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState)>) {
        self.inner.queue().on_complete(token, callback)
    }

    #[cfg(feature = "native-blocking-wait")]
    fn wait_blocking(
        &self,
        token: SubmitToken,
        timeout: Option<std::time::Duration>,
    ) -> Result<(), ContractError> {
        self.run(|d| d.queue().wait_blocking(token, timeout))
    }

    fn poll_ex(&self, token: SubmitToken) -> CompletionStateEx {
        self.inner.errors().deliver_pending();
        let state = self.inner.queue().poll_ex(token);
        self.inner.errors().deliver_reports();
        state
    }

    fn submit_ex(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
        retry: RetryPolicy,
    ) -> Result<SubmitToken, ContractError> {
        self.run(|d| d.queue().submit_ex(commands, wait, retry))
    }

    #[cfg(feature = "ext-interop")]
    fn submit_exportable(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
        exportable: bool,
    ) -> Result<SubmitToken, ContractError> {
        self.run(|d| d.queue().submit_exportable(commands, wait, exportable))
    }

    fn gpu_timing(&self, token: SubmitToken) -> GpuTiming {
        self.inner.queue().gpu_timing(token)
    }

    fn dispatch_ex(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.run(|d| {
            d.queue().dispatch_ex(
                encoder,
                pipeline,
                bindings,
                consts,
                dispatch_dims,
                threads_per_threadgroup,
                threadgroup_memory,
            )
        })
    }

    fn dispatch(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        dispatch_dims: [u32; 3],
    ) -> Result<(), ContractError> {
        self.run(|d| {
            d.queue()
                .dispatch(encoder, pipeline, bindings, dispatch_dims)
        })
    }

    fn max_buffer_bytes(&self) -> u64 {
        self.inner.queue().max_buffer_bytes()
    }

    fn dispatch_checked(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        declared: &[OperandSpec<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.run(|d| {
            d.queue().dispatch_checked(
                encoder,
                pipeline,
                bindings,
                consts,
                declared,
                dispatch_dims,
                threads_per_threadgroup,
                threadgroup_memory,
            )
        })
    }
}

impl Device for ScopedDevice {
    fn backend(&self) -> BackendKind {
        self.inner.backend()
    }

    fn ownership(&self) -> &DeviceOwnership {
        self.inner.ownership()
    }

    fn generation(&self) -> u64 {
        self.inner.generation()
    }

    fn feature_level_support(&self, level: FeatureLevel) -> FeatureLevelSupport {
        self.inner.feature_level_support(level)
    }

    fn accepted_pipeline_inputs(&self) -> PipelineInputKinds {
        self.inner.accepted_pipeline_inputs()
    }

    fn memory(&self) -> &dyn MemoryOps {
        self
    }

    fn queue(&self) -> &dyn CommandQueue {
        self
    }

    fn poll_device(&self) -> CompletionStateEx {
        self.inner.errors().deliver_pending();
        let state = self.inner.poll_device();
        self.inner.errors().deliver_reports();
        state
    }

    #[cfg(feature = "native-blocking-wait")]
    fn wait_device(&self, timeout: Option<std::time::Duration>) -> Result<(), ContractError> {
        self.run(|d| d.wait_device(timeout))
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        self.inner.diagnostics()
    }

    fn errors(&self) -> &ErrorRouter {
        self.inner.errors()
    }

    fn compute(&self) -> Option<&dyn crate::execution::ComputeOps> {
        self.inner
            .compute()
            .map(|_| self as &dyn crate::execution::ComputeOps)
    }

    #[cfg(feature = "graphics")]
    fn graphics(&self) -> Option<&dyn crate::graphics::GraphicsOps> {
        self.inner
            .graphics()
            .map(|_| self as &dyn crate::graphics::GraphicsOps)
    }

    #[cfg(feature = "ext-interop")]
    fn external_interop(&self) -> Option<&dyn crate::interop::ExternalInterop> {
        self.inner
            .external_interop()
            .map(|_| self as &dyn crate::interop::ExternalInterop)
    }

    #[cfg(feature = "ext-interop")]
    fn physical_gpu_id(&self) -> Option<crate::interop::PhysicalGpuId> {
        self.inner.physical_gpu_id()
    }

    #[cfg(feature = "fault-injection")]
    fn fault_hooks(&self) -> Option<&dyn crate::fault::FaultHooks> {
        self.inner.fault_hooks()
    }

    fn textures(&self) -> Option<&dyn crate::texture::TextureOps> {
        self.inner
            .textures()
            .map(|_| self as &dyn crate::texture::TextureOps)
    }

    fn query_sets(&self) -> Option<&dyn crate::query_set::QuerySetOps> {
        self.inner
            .query_sets()
            .map(|_| self as &dyn crate::query_set::QuerySetOps)
    }

    #[cfg(feature = "native-blocking-wait")]
    fn native_kernels(&self) -> Option<&dyn crate::native_kernel::NativeKernelOps> {
        self.inner
            .native_kernels()
            .map(|_| self as &dyn crate::native_kernel::NativeKernelOps)
    }

    #[cfg(feature = "artifact-inspection")]
    fn artifact_hooks(&self) -> Option<&dyn crate::artifact::ArtifactHooks> {
        self.inner.artifact_hooks()
    }

    fn destroy(self: Box<Self>) {
        let Self { inner } = *self;
        inner.destroy();
    }
}
