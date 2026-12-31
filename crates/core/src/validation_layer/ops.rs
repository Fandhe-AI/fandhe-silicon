//! `ValidationLayer` のメモリ・キュー・問合せの組の操作（TASK-1563 のポインタ）。
//!
//! 用途を照らす操作は、食い違えば中を呼ばずに `ValidationFailed` を返す。ほかの操作は中の同じ名前の method を 1 回呼ぶ。
//! 外部連携の操作（feature `ext-interop`）も同じ形で、`export_memory`・`export_memory_dma_buf`・`export_memory_shareable` は用途を照らし、`import_memory` は `Ok` のとき用途を覚える。
//! 呼び元は `Device` の口（`memory()`・`queue()`・`query_sets()`・`external_interop()`）が返す層自身。

use super::ValidationLayer;
use crate::error::{CompletionState, CompletionStateEx, ContractError, RetryPolicy};
use crate::execution::{
    Binding, CheckedBindings, CommandEncoder, CommandQueue, ConstantBinding, DispatchOptions,
    GpuTiming, ImportedSemaphoreHandle, OperandSpec, PipelineHandle, SubmitToken,
    ThreadgroupMemory,
};
#[cfg(feature = "ext-interop")]
use crate::interop::{
    DrmFormatModifier, DrmNode, ExternalImageDescriptor, ExternalImageHandle, ExternalInterop,
    ExternalMemoryHandle, ExternalSemaphoreHandle, ExternalSharedEventHandle, ImportedImageHandle,
    IpcEventHandle,
};
#[cfg(all(feature = "ext-interop", unix))]
use crate::interop::{ExternalDmaBufHandle, ExternalDrmImageHandle, ShareableMemoryHandle};
use crate::launch_attributes::LaunchAttributes;
use crate::memory::{
    __BackendStagingRegion, AllocationDescriptor, BufferHandle, BufferRequirements, BufferUsage,
    DedicatedRequirement, HeapDescriptor, HeapHandle, MapMode, MappedRange, MappedRangeMut,
    MemoryAdvice, MemoryEvents, MemoryLocation, MemoryOps, MemoryReport, PurgeableState,
    ResidencyPriority, ResidencySetHandle, StagingWrite, UsageRole,
};
use crate::query_set::{QuerySetDescriptor, QuerySetHandle, QuerySetOps};
#[cfg(feature = "ext-interop")]
use crate::texture_format::TextureFormat;

/// 対応付けの向きに要る用途の役割。
fn map_role(mode: MapMode) -> UsageRole {
    match mode {
        MapMode::Read => UsageRole::MapRead,
        MapMode::Write => UsageRole::MapWrite,
    }
}

impl MemoryOps for ValidationLayer {
    fn allocate(&self, byte_len: u64, usage: BufferUsage) -> Result<BufferHandle, ContractError> {
        let handle = self.call(|d| d.memory().allocate(byte_len, usage))?;
        self.usages.borrow_mut().insert(Self::key(&handle), usage);
        Ok(handle)
    }

    fn allocate_transient(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        let handle = self.call(|d| d.memory().allocate_transient(byte_len, usage))?;
        self.usages.borrow_mut().insert(Self::key(&handle), usage);
        Ok(handle)
    }

    fn upload(
        &self,
        dst: &BufferHandle,
        dst_offset: u64,
        bytes: &[u8],
    ) -> Result<(), ContractError> {
        self.checked("upload", [(dst, UsageRole::UploadDestination)], |d| {
            d.memory().upload(dst, dst_offset, bytes)
        })
    }

    /// 返す値の確定も、この層の `finish_buffer_write` を通す。
    fn write_buffer_with<'a>(
        &'a self,
        dst: &'a BufferHandle,
        dst_offset: u64,
        size: u64,
    ) -> Result<StagingWrite<'a>, ContractError> {
        let write = self.checked(
            "write_buffer_with",
            [(dst, UsageRole::UploadDestination)],
            |d| d.memory().write_buffer_with(dst, dst_offset, size),
        )?;
        Ok(write.__backend_rebind(self))
    }

    fn finish_buffer_write(
        &self,
        dst: &BufferHandle,
        dst_offset: u64,
        region: __BackendStagingRegion,
    ) -> Result<(), ContractError> {
        self.call(|d| d.memory().finish_buffer_write(dst, dst_offset, region))
    }

    #[cfg(feature = "native-blocking-wait")]
    fn download_blocking(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
    ) -> Result<Vec<u8>, ContractError> {
        self.checked(
            "download_blocking",
            [(src, UsageRole::ReadbackSource)],
            |d| d.memory().download_blocking(src, src_offset, byte_len),
        )
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn download_async(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
    ) {
        if !self.skip_checks()
            && let Err(e) = self.check("download_async", [(src, UsageRole::ReadbackSource)])
        {
            callback(Err(e));
            return;
        }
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
        if !self.skip_checks()
            && let Err(e) = self.check("download_async", [(src, UsageRole::ReadbackSource)])
        {
            callback(Err(e));
            return;
        }
        self.inner
            .memory()
            .download_async(src, src_offset, byte_len, callback)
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
        if !self.skip_checks()
            && let Err(e) = self.check("map_async", [(buffer, map_role(mode))])
        {
            callback(Err(e));
            return;
        }
        self.inner
            .memory()
            .map_async(buffer, mode, offset, len, callback)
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
        if !self.skip_checks()
            && let Err(e) = self.check("map_async", [(buffer, map_role(mode))])
        {
            callback(Err(e));
            return;
        }
        self.inner
            .memory()
            .map_async(buffer, mode, offset, len, callback)
    }

    fn unmap(&self, buffer: &mut BufferHandle) -> Result<(), ContractError> {
        self.call(|d| d.memory().unmap(buffer))
    }

    fn mapped_range<'a>(
        &'a self,
        buffer: &'a BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<MappedRange<'a>, ContractError> {
        self.call(|d| d.memory().mapped_range(buffer, offset, len))
    }

    fn mapped_range_mut<'a>(
        &'a self,
        buffer: &'a mut BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<MappedRangeMut<'a>, ContractError> {
        self.call(|d| d.memory().mapped_range_mut(buffer, offset, len))
    }

    fn free(&self, buffer: BufferHandle) {
        self.usages.borrow_mut().remove(&Self::key(&buffer));
        self.inner.memory().free(buffer)
    }

    fn destroy(&self, buffer: BufferHandle) {
        self.usages.borrow_mut().remove(&Self::key(&buffer));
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
        self.checked(
            "copy_buffer_to_buffer",
            [
                (src, UsageRole::CopyBufferSource),
                (dst, UsageRole::CopyBufferDestination),
            ],
            |d| {
                d.memory()
                    .copy_buffer_to_buffer(encoder, src, src_offset, dst, dst_offset, size)
            },
        )
    }

    fn clear_buffer(
        &self,
        encoder: &mut CommandEncoder,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
    ) -> Result<(), ContractError> {
        self.call(|d| d.memory().clear_buffer(encoder, buffer, offset, size))
    }

    fn pending_release_count(&self) -> Option<u64> {
        self.inner.memory().pending_release_count()
    }

    fn allocate_placed(&self, desc: &AllocationDescriptor) -> Result<BufferHandle, ContractError> {
        let handle = self.call(|d| d.memory().allocate_placed(desc))?;
        self.usages
            .borrow_mut()
            .insert(Self::key(&handle), desc.usage());
        Ok(handle)
    }

    fn is_write_combined(&self, buffer: &BufferHandle) -> Result<bool, ContractError> {
        self.call(|d| d.memory().is_write_combined(buffer))
    }

    fn prefetch_buffer(
        &self,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
        to: MemoryLocation,
    ) -> Result<(), ContractError> {
        self.call(|d| d.memory().prefetch_buffer(buffer, offset, size, to))
    }

    fn advise_buffer(
        &self,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
        advice: MemoryAdvice,
    ) -> Result<(), ContractError> {
        self.call(|d| d.memory().advise_buffer(buffer, offset, size, advice))
    }

    fn discard_buffer(
        &self,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
    ) -> Result<(), ContractError> {
        self.call(|d| d.memory().discard_buffer(buffer, offset, size))
    }

    fn discard_and_prefetch_buffer(
        &self,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
        to: MemoryLocation,
    ) -> Result<(), ContractError> {
        self.call(|d| {
            d.memory()
                .discard_and_prefetch_buffer(buffer, offset, size, to)
        })
    }

    fn create_residency_set(&self) -> Result<ResidencySetHandle, ContractError> {
        self.call(|d| d.memory().create_residency_set())
    }

    fn residency_set_add(
        &self,
        set: &ResidencySetHandle,
        buffer: &BufferHandle,
    ) -> Result<(), ContractError> {
        self.call(|d| d.memory().residency_set_add(set, buffer))
    }

    fn residency_set_remove(
        &self,
        set: &ResidencySetHandle,
        buffer: &BufferHandle,
    ) -> Result<(), ContractError> {
        self.call(|d| d.memory().residency_set_remove(set, buffer))
    }

    fn residency_set_commit(&self, set: &ResidencySetHandle) -> Result<(), ContractError> {
        self.call(|d| d.memory().residency_set_commit(set))
    }

    fn release_residency_set(&self, set: ResidencySetHandle) {
        self.inner.memory().release_residency_set(set)
    }

    fn set_residency_priority(
        &self,
        buffer: &BufferHandle,
        priority: ResidencyPriority,
    ) -> Result<(), ContractError> {
        self.call(|d| d.memory().set_residency_priority(buffer, priority))
    }

    fn set_residency_limit(&self, byte_len: Option<u64>) -> Result<(), ContractError> {
        self.call(|d| d.memory().set_residency_limit(byte_len))
    }

    fn memory_report(&self) -> MemoryReport {
        self.inner.memory().memory_report()
    }

    fn reset_peak_memory(&self) {
        self.inner.memory().reset_peak_memory();
    }

    fn set_memory_limit(&self, limit: Option<u64>) -> Result<(), ContractError> {
        self.call(|d| d.memory().set_memory_limit(limit))
    }

    fn release_cached_memory(&self) -> Result<u64, ContractError> {
        self.call(|d| d.memory().release_cached_memory())
    }

    fn take_memory_events(&self) -> Result<MemoryEvents, ContractError> {
        self.call(|d| d.memory().take_memory_events())
    }

    fn create_heap(&self, desc: &HeapDescriptor) -> Result<HeapHandle, ContractError> {
        self.call(|d| d.memory().create_heap(desc))
    }

    fn place_buffer(
        &self,
        heap: &HeapHandle,
        offset: u64,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        let handle = self.call(|d| d.memory().place_buffer(heap, offset, byte_len, usage))?;
        self.usages.borrow_mut().insert(Self::key(&handle), usage);
        Ok(handle)
    }

    fn release_heap(&self, heap: HeapHandle) {
        self.inner.memory().release_heap(heap)
    }

    fn heap_max_available(&self, heap: &HeapHandle, alignment: u64) -> Result<u64, ContractError> {
        self.call(|d| d.memory().heap_max_available(heap, alignment))
    }

    fn heap_purgeable_state(&self, heap: &HeapHandle) -> Result<PurgeableState, ContractError> {
        self.call(|d| d.memory().heap_purgeable_state(heap))
    }

    fn buffer_requirements(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferRequirements, ContractError> {
        self.call(|d| d.memory().buffer_requirements(byte_len, usage))
    }

    fn dedicated_requirement(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<DedicatedRequirement, ContractError> {
        self.call(|d| d.memory().dedicated_requirement(byte_len, usage))
    }
}

/// 検証の層を通した列。`added` が `None` なら中の device の既定の列。
///
/// 用途の表とロストの記憶は写さず、層を借りて使う。
pub(super) struct ValidationQueue<'a> {
    pub(super) layer: &'a ValidationLayer,
    pub(super) added: Option<Box<dyn CommandQueue + 'a>>,
}

impl ValidationQueue<'_> {
    /// 中の列。
    fn target(&self) -> &dyn CommandQueue {
        match &self.added {
            Some(queue) => &**queue,
            None => self.layer.inner.queue(),
        }
    }

    /// `ValidationLayer::call` を、中の列への呼び出しに使う。
    fn call<T>(
        &self,
        f: impl FnOnce(&dyn CommandQueue) -> Result<T, ContractError>,
    ) -> Result<T, ContractError> {
        self.layer.call(|_| f(self.target()))
    }

    /// `ValidationLayer::checked` を、中の列への呼び出しに使う。
    fn checked<'a, T>(
        &self,
        op: &'static str,
        items: impl IntoIterator<Item = (&'a BufferHandle, UsageRole)>,
        f: impl FnOnce(&dyn CommandQueue) -> Result<T, ContractError>,
    ) -> Result<T, ContractError> {
        self.layer.checked(op, items, |_| f(self.target()))
    }
}

impl CommandQueue for ValidationQueue<'_> {
    fn create_encoder(&self) -> CommandEncoder {
        self.target().create_encoder()
    }

    fn submit(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.call(|queue| queue.submit(commands, wait))
    }

    fn submit_many(
        &self,
        commands: Vec<CommandEncoder>,
        after: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.call(|queue| queue.submit_many(commands, after, wait))
    }

    fn submit_with_residency_sets(
        &self,
        commands: Vec<CommandEncoder>,
        after: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
        residency_sets: &[&ResidencySetHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.call(|queue| queue.submit_with_residency_sets(commands, after, wait, residency_sets))
    }

    fn poll(&self, token: SubmitToken) -> CompletionState {
        self.target().poll(token)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState) + Send>) {
        self.target().on_complete(token, callback)
    }

    #[cfg(target_arch = "wasm32")]
    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState)>) {
        self.target().on_complete(token, callback)
    }

    #[cfg(feature = "native-blocking-wait")]
    fn wait_blocking(
        &self,
        token: SubmitToken,
        timeout: Option<std::time::Duration>,
    ) -> Result<(), ContractError> {
        self.call(|queue| queue.wait_blocking(token, timeout))
    }

    fn poll_ex(&self, token: SubmitToken) -> CompletionStateEx {
        self.target().poll_ex(token)
    }

    fn submit_ex(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
        retry: RetryPolicy,
    ) -> Result<SubmitToken, ContractError> {
        self.call(|queue| queue.submit_ex(commands, wait, retry))
    }

    #[cfg(feature = "ext-interop")]
    fn submit_exportable(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
        exportable: bool,
    ) -> Result<SubmitToken, ContractError> {
        self.call(|queue| queue.submit_exportable(commands, wait, exportable))
    }

    fn gpu_timing(&self, token: SubmitToken) -> GpuTiming {
        self.target().gpu_timing(token)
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
        self.checked("dispatch_ex", storage_items(bindings), |queue| {
            queue.dispatch_ex(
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
        self.checked("dispatch", storage_items(bindings), |queue| {
            queue.dispatch(encoder, pipeline, bindings, dispatch_dims)
        })
    }

    fn dispatch_indirect_ex(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        indirect: &BufferHandle,
        indirect_offset: u64,
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        let items = storage_items(bindings).chain([(indirect, UsageRole::IndirectArguments)]);
        self.checked("dispatch_indirect_ex", items, |queue| {
            queue.dispatch_indirect_ex(
                encoder,
                pipeline,
                bindings,
                consts,
                indirect,
                indirect_offset,
                threads_per_threadgroup,
                threadgroup_memory,
            )
        })
    }

    fn set_encoder_label(
        &self,
        encoder: &mut CommandEncoder,
        label: &str,
    ) -> Result<(), ContractError> {
        self.call(|queue| queue.set_encoder_label(encoder, label))
    }

    fn begin_capture(
        &self,
        destination: &crate::capture::CaptureDestination,
    ) -> Result<crate::capture::CaptureRegion, ContractError> {
        self.call(|queue| queue.begin_capture(destination))
    }

    fn max_buffer_bytes(&self) -> u64 {
        self.target().max_buffer_bytes()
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
        self.checked("dispatch_checked", storage_items(bindings), |queue| {
            queue.dispatch_checked(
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

    fn check_bindings<'a>(
        &self,
        pipeline: &'a PipelineHandle,
        bindings: &'a [Binding<'a>],
        consts: &'a [ConstantBinding<'a>],
        declared: &[OperandSpec<'_>],
    ) -> Result<CheckedBindings<'a>, ContractError> {
        self.checked("check_bindings", storage_items(bindings), |queue| {
            queue.check_bindings(pipeline, bindings, consts, declared)
        })
    }

    fn dispatch_threads_ex(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        threads_per_grid: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.checked("dispatch_threads_ex", storage_items(bindings), |queue| {
            queue.dispatch_threads_ex(
                encoder,
                pipeline,
                bindings,
                consts,
                threads_per_grid,
                threads_per_threadgroup,
                threadgroup_memory,
            )
        })
    }

    fn dispatch_prechecked(
        &self,
        encoder: &mut CommandEncoder,
        checked: &CheckedBindings<'_>,
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.checked(
            "dispatch_prechecked",
            storage_items(checked.bindings()),
            |queue| {
                queue.dispatch_prechecked(
                    encoder,
                    checked,
                    dispatch_dims,
                    threads_per_threadgroup,
                    threadgroup_memory,
                )
            },
        )
    }

    fn dispatch_with_attributes(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
        attributes: &LaunchAttributes,
    ) -> Result<(), ContractError> {
        self.checked(
            "dispatch_with_attributes",
            storage_items(bindings),
            |queue| {
                queue.dispatch_with_attributes(
                    encoder,
                    pipeline,
                    bindings,
                    consts,
                    dispatch_dims,
                    threads_per_threadgroup,
                    threadgroup_memory,
                    attributes,
                )
            },
        )
    }

    fn dispatch_with_options(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
        options: &DispatchOptions<'_>,
    ) -> Result<(), ContractError> {
        self.checked("dispatch_with_options", storage_items(bindings), |queue| {
            queue.dispatch_with_options(
                encoder,
                pipeline,
                bindings,
                consts,
                dispatch_dims,
                threads_per_threadgroup,
                threadgroup_memory,
                options,
            )
        })
    }

    fn dispatch_checked_with_options(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        declared: &[OperandSpec<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
        options: &DispatchOptions<'_>,
    ) -> Result<(), ContractError> {
        self.checked(
            "dispatch_checked_with_options",
            storage_items(bindings),
            |queue| {
                queue.dispatch_checked_with_options(
                    encoder,
                    pipeline,
                    bindings,
                    consts,
                    declared,
                    dispatch_dims,
                    threads_per_threadgroup,
                    threadgroup_memory,
                    options,
                )
            },
        )
    }

    fn dispatch_prechecked_with_options(
        &self,
        encoder: &mut CommandEncoder,
        checked: &CheckedBindings<'_>,
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
        options: &DispatchOptions<'_>,
    ) -> Result<(), ContractError> {
        self.checked(
            "dispatch_prechecked_with_options",
            storage_items(checked.bindings()),
            |queue| {
                queue.dispatch_prechecked_with_options(
                    encoder,
                    checked,
                    dispatch_dims,
                    threads_per_threadgroup,
                    threadgroup_memory,
                    options,
                )
            },
        )
    }
}

impl CommandQueue for ValidationLayer {
    fn create_encoder(&self) -> CommandEncoder {
        self.default_queue().create_encoder()
    }

    fn submit(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.default_queue().submit(commands, wait)
    }

    fn submit_many(
        &self,
        commands: Vec<CommandEncoder>,
        after: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.default_queue().submit_many(commands, after, wait)
    }

    fn submit_with_residency_sets(
        &self,
        commands: Vec<CommandEncoder>,
        after: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
        residency_sets: &[&ResidencySetHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.default_queue()
            .submit_with_residency_sets(commands, after, wait, residency_sets)
    }

    fn poll(&self, token: SubmitToken) -> CompletionState {
        self.default_queue().poll(token)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState) + Send>) {
        self.default_queue().on_complete(token, callback)
    }

    #[cfg(target_arch = "wasm32")]
    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState)>) {
        self.default_queue().on_complete(token, callback)
    }

    #[cfg(feature = "native-blocking-wait")]
    fn wait_blocking(
        &self,
        token: SubmitToken,
        timeout: Option<std::time::Duration>,
    ) -> Result<(), ContractError> {
        self.default_queue().wait_blocking(token, timeout)
    }

    fn poll_ex(&self, token: SubmitToken) -> CompletionStateEx {
        self.default_queue().poll_ex(token)
    }

    fn submit_ex(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
        retry: RetryPolicy,
    ) -> Result<SubmitToken, ContractError> {
        self.default_queue().submit_ex(commands, wait, retry)
    }

    #[cfg(feature = "ext-interop")]
    fn submit_exportable(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
        exportable: bool,
    ) -> Result<SubmitToken, ContractError> {
        self.default_queue()
            .submit_exportable(commands, wait, exportable)
    }

    fn gpu_timing(&self, token: SubmitToken) -> GpuTiming {
        self.default_queue().gpu_timing(token)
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
        self.default_queue().dispatch_ex(
            encoder,
            pipeline,
            bindings,
            consts,
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
        )
    }

    fn dispatch(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        dispatch_dims: [u32; 3],
    ) -> Result<(), ContractError> {
        self.default_queue()
            .dispatch(encoder, pipeline, bindings, dispatch_dims)
    }

    fn dispatch_indirect_ex(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        indirect: &BufferHandle,
        indirect_offset: u64,
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.default_queue().dispatch_indirect_ex(
            encoder,
            pipeline,
            bindings,
            consts,
            indirect,
            indirect_offset,
            threads_per_threadgroup,
            threadgroup_memory,
        )
    }

    fn set_encoder_label(
        &self,
        encoder: &mut CommandEncoder,
        label: &str,
    ) -> Result<(), ContractError> {
        self.default_queue().set_encoder_label(encoder, label)
    }

    fn begin_capture(
        &self,
        destination: &crate::capture::CaptureDestination,
    ) -> Result<crate::capture::CaptureRegion, ContractError> {
        self.default_queue().begin_capture(destination)
    }

    fn max_buffer_bytes(&self) -> u64 {
        self.default_queue().max_buffer_bytes()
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
        self.default_queue().dispatch_checked(
            encoder,
            pipeline,
            bindings,
            consts,
            declared,
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
        )
    }

    fn check_bindings<'a>(
        &self,
        pipeline: &'a PipelineHandle,
        bindings: &'a [Binding<'a>],
        consts: &'a [ConstantBinding<'a>],
        declared: &[OperandSpec<'_>],
    ) -> Result<CheckedBindings<'a>, ContractError> {
        self.default_queue()
            .check_bindings(pipeline, bindings, consts, declared)
    }

    fn dispatch_threads_ex(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        threads_per_grid: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.default_queue().dispatch_threads_ex(
            encoder,
            pipeline,
            bindings,
            consts,
            threads_per_grid,
            threads_per_threadgroup,
            threadgroup_memory,
        )
    }

    fn dispatch_prechecked(
        &self,
        encoder: &mut CommandEncoder,
        checked: &CheckedBindings<'_>,
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.default_queue().dispatch_prechecked(
            encoder,
            checked,
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
        )
    }

    fn dispatch_with_attributes(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
        attributes: &LaunchAttributes,
    ) -> Result<(), ContractError> {
        self.default_queue().dispatch_with_attributes(
            encoder,
            pipeline,
            bindings,
            consts,
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
            attributes,
        )
    }

    fn dispatch_with_options(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
        options: &DispatchOptions<'_>,
    ) -> Result<(), ContractError> {
        self.default_queue().dispatch_with_options(
            encoder,
            pipeline,
            bindings,
            consts,
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
            options,
        )
    }

    fn dispatch_checked_with_options(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        declared: &[OperandSpec<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
        options: &DispatchOptions<'_>,
    ) -> Result<(), ContractError> {
        self.default_queue().dispatch_checked_with_options(
            encoder,
            pipeline,
            bindings,
            consts,
            declared,
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
            options,
        )
    }

    fn dispatch_prechecked_with_options(
        &self,
        encoder: &mut CommandEncoder,
        checked: &CheckedBindings<'_>,
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
        options: &DispatchOptions<'_>,
    ) -> Result<(), ContractError> {
        self.default_queue().dispatch_prechecked_with_options(
            encoder,
            checked,
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
            options,
        )
    }
}

/// 束縛の各バッファを storage の役割で並びの順に照らす対。
fn storage_items<'a>(
    bindings: &'a [Binding<'_>],
) -> impl Iterator<Item = (&'a BufferHandle, UsageRole)> {
    bindings
        .iter()
        .map(|b| (b.buffer, UsageRole::StorageBinding))
}

impl QuerySetOps for ValidationLayer {
    fn create_query_set(
        &self,
        desc: &QuerySetDescriptor<'_>,
    ) -> Result<QuerySetHandle, ContractError> {
        self.call(|d| match d.query_sets() {
            Some(ops) => ops.create_query_set(desc),
            None => Err(self.missing("create_query_set")),
        })
    }

    fn write_timestamp(
        &self,
        encoder: &mut CommandEncoder,
        query_set: &QuerySetHandle,
        query_index: u32,
    ) -> Result<(), ContractError> {
        self.call(|d| match d.query_sets() {
            Some(ops) => ops.write_timestamp(encoder, query_set, query_index),
            None => Err(self.missing("write_timestamp")),
        })
    }

    fn resolve_query_set(
        &self,
        encoder: &mut CommandEncoder,
        query_set: &QuerySetHandle,
        first_query: u32,
        query_count: u32,
        destination: &BufferHandle,
        destination_offset: u64,
    ) -> Result<(), ContractError> {
        self.checked(
            "resolve_query_set",
            [(destination, UsageRole::QueryResolveDestination)],
            |d| match d.query_sets() {
                Some(ops) => ops.resolve_query_set(
                    encoder,
                    query_set,
                    first_query,
                    query_count,
                    destination,
                    destination_offset,
                ),
                None => Err(self.missing("resolve_query_set")),
            },
        )
    }

    fn destroy(&self, query_set: QuerySetHandle) {
        if let Some(ops) = self.inner.query_sets() {
            ops.destroy(query_set)
        }
    }

    fn timestamp_period(&self) -> Result<f64, ContractError> {
        self.call(|d| match d.query_sets() {
            Some(ops) => ops.timestamp_period(),
            None => Err(self.missing("timestamp_period")),
        })
    }
}

#[cfg(feature = "ext-interop")]
impl ExternalInterop for ValidationLayer {
    fn export_memory(&self, buffer: &BufferHandle) -> Result<ExternalMemoryHandle, ContractError> {
        self.checked(
            "export_memory",
            [(buffer, UsageRole::Export)],
            |d| match d.external_interop() {
                Some(ops) => ops.export_memory(buffer),
                None => Err(self.missing("export_memory")),
            },
        )
    }

    fn import_memory(
        &self,
        external: ExternalMemoryHandle,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        let handle = self.call(|d| match d.external_interop() {
            Some(ops) => ops.import_memory(external, byte_len, usage),
            None => Err(self.missing("import_memory")),
        })?;
        self.usages.borrow_mut().insert(Self::key(&handle), usage);
        Ok(handle)
    }

    fn export_semaphore(
        &self,
        token: SubmitToken,
    ) -> Result<ExternalSemaphoreHandle, ContractError> {
        self.call(|d| match d.external_interop() {
            Some(ops) => ops.export_semaphore(token),
            None => Err(self.missing("export_semaphore")),
        })
    }

    fn import_semaphore(
        &self,
        external: ExternalSemaphoreHandle,
    ) -> Result<ImportedSemaphoreHandle, ContractError> {
        self.call(|d| match d.external_interop() {
            Some(ops) => ops.import_semaphore(external),
            None => Err(self.missing("import_semaphore")),
        })
    }

    fn export_image(
        &self,
        desc: ExternalImageDescriptor,
    ) -> Result<ExternalImageHandle, ContractError> {
        self.call(|d| match d.external_interop() {
            Some(ops) => ops.export_image(desc),
            None => Err(self.missing("export_image")),
        })
    }

    fn import_image(
        &self,
        external: ExternalImageHandle,
        desc: ExternalImageDescriptor,
    ) -> Result<ImportedImageHandle, ContractError> {
        self.call(|d| match d.external_interop() {
            Some(ops) => ops.import_image(external, desc),
            None => Err(self.missing("import_image")),
        })
    }

    fn export_semaphore_timeline(
        &self,
        token: SubmitToken,
    ) -> Result<(ExternalSemaphoreHandle, u64), ContractError> {
        self.call(|d| match d.external_interop() {
            Some(ops) => ops.export_semaphore_timeline(token),
            None => Err(self.missing("export_semaphore_timeline")),
        })
    }

    fn import_semaphore_timeline(
        &self,
        external: ExternalSemaphoreHandle,
        wait_value: u64,
    ) -> Result<ImportedSemaphoreHandle, ContractError> {
        self.call(|d| match d.external_interop() {
            Some(ops) => ops.import_semaphore_timeline(external, wait_value),
            None => Err(self.missing("import_semaphore_timeline")),
        })
    }

    fn drm_format_modifiers(
        &self,
        format: TextureFormat,
    ) -> Result<Vec<DrmFormatModifier>, ContractError> {
        self.call(|d| match d.external_interop() {
            Some(ops) => ops.drm_format_modifiers(format),
            None => Err(self.missing("drm_format_modifiers")),
        })
    }

    fn drm_node(&self) -> Result<DrmNode, ContractError> {
        self.call(|d| match d.external_interop() {
            Some(ops) => ops.drm_node(),
            None => Err(self.missing("drm_node")),
        })
    }

    fn export_ipc_event(&self, token: &SubmitToken) -> Result<IpcEventHandle, ContractError> {
        self.call(|d| match d.external_interop() {
            Some(ops) => ops.export_ipc_event(token),
            None => Err(self.missing("export_ipc_event")),
        })
    }

    fn export_shared_event(
        &self,
        token: SubmitToken,
    ) -> Result<(ExternalSharedEventHandle, u64), ContractError> {
        self.call(|d| match d.external_interop() {
            Some(ops) => ops.export_shared_event(token),
            None => Err(self.missing("export_shared_event")),
        })
    }

    fn import_shared_event(
        &self,
        external: ExternalSharedEventHandle,
        wait_value: u64,
    ) -> Result<ImportedSemaphoreHandle, ContractError> {
        self.call(|d| match d.external_interop() {
            Some(ops) => ops.import_shared_event(external, wait_value),
            None => Err(self.missing("import_shared_event")),
        })
    }

    #[cfg(unix)]
    fn export_image_drm(
        &self,
        desc: &ExternalImageDescriptor,
        candidates: &[u64],
    ) -> Result<ExternalDrmImageHandle, ContractError> {
        self.call(|d| match d.external_interop() {
            Some(ops) => ops.export_image_drm(desc, candidates),
            None => Err(self.missing("export_image_drm")),
        })
    }

    #[cfg(unix)]
    fn export_memory_dma_buf(
        &self,
        buffer: &BufferHandle,
    ) -> Result<ExternalDmaBufHandle, ContractError> {
        self.checked(
            "export_memory_dma_buf",
            [(buffer, UsageRole::ExportDmaBuf)],
            |d| match d.external_interop() {
                Some(ops) => ops.export_memory_dma_buf(buffer),
                None => Err(self.missing("export_memory_dma_buf")),
            },
        )
    }

    #[cfg(unix)]
    fn export_memory_shareable(
        &self,
        buffer: &BufferHandle,
    ) -> Result<ShareableMemoryHandle, ContractError> {
        self.checked(
            "export_memory_shareable",
            [(buffer, UsageRole::Export)],
            |d| match d.external_interop() {
                Some(ops) => ops.export_memory_shareable(buffer),
                None => Err(self.missing("export_memory_shareable")),
            },
        )
    }
}
