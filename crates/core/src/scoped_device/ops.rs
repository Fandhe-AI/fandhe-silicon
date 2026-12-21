//! `ScopedDevice` の計算・テクスチャ・計測・外部連携・ネイティブの操作（TASK-140 のポインタ）。
//!
//! 各操作は中の device の同じ名前の method を 1 回だけ呼ぶ。`Result` を返す操作は `run` を通り、
//! 中の口が無くなっていれば `Unsupported` を返す。`Result` を返さない操作は中へ渡すだけで、口が無ければ何も返さない・何もしない。
//! 呼び出し元は `Device` の口（`compute()` など）が返す包み。

use super::ScopedDevice;
use crate::capability_requirement::Requirement;
use crate::compile_diagnostic::CompileDiagnostic;
use crate::compute_extension::{ComputeExtensionValues, PipelineExtensionValues};
use crate::error::ContractError;
use crate::execution::{
    BindingLayout, CacheKey, CommandEncoder, ComputeOps, OperandSpec, PipelineHandle,
    PipelineInput, ThreadgroupMemory,
};
#[cfg(feature = "ext-interop")]
use crate::execution::{ImportedSemaphoreHandle, SubmitToken};
#[cfg(feature = "ext-interop")]
use crate::interop::{
    ExternalImageDescriptor, ExternalImageHandle, ExternalInterop, ExternalMemoryHandle,
    ExternalSemaphoreHandle, ImportedImageHandle,
};
use crate::memory::BufferHandle;
#[cfg(feature = "ext-interop")]
use crate::memory::BufferUsage;
#[cfg(feature = "native-blocking-wait")]
use crate::native_kernel::{NativeKernelOps, NativeKernelRequest};
use crate::pipeline_build::PipelineBuild;
use crate::pipeline_compile_info::PipelineCompileInfo;
use crate::query_set::{QuerySetDescriptor, QuerySetHandle, QuerySetOps};
use crate::sampler::{SamplerDescriptor, SamplerHandle};
use crate::texture::{TextureDescriptor, TextureHandle, TextureOps, TextureView};
use std::num::NonZeroU32;

impl ComputeOps for ScopedDevice {
    fn create_pipeline(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        self.run(|d| match d.compute() {
            Some(ops) => ops.create_pipeline(input, layout),
            None => Err(self.unsupported("create_pipeline")),
        })
    }

    fn compute_extension_values(&self) -> ComputeExtensionValues {
        match self.inner.compute() {
            Some(ops) => ops.compute_extension_values(),
            None => ComputeExtensionValues::new(),
        }
    }

    fn compute_pipeline_extension_values(
        &self,
        pipeline: &PipelineHandle,
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<PipelineExtensionValues, ContractError> {
        self.run(|d| match d.compute() {
            Some(ops) => ops.compute_pipeline_extension_values(
                pipeline,
                threads_per_threadgroup,
                threadgroup_memory,
            ),
            None => Err(self.unsupported("compute_pipeline_extension_values")),
        })
    }

    fn create_pipeline_checked(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        declared: &[OperandSpec<'_>],
    ) -> Result<PipelineHandle, ContractError> {
        self.run(|d| match d.compute() {
            Some(ops) => ops.create_pipeline_checked(input, layout, declared),
            None => Err(self.unsupported("create_pipeline_checked")),
        })
    }

    fn create_pipeline_with_requirements(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        requirements: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        self.run(|d| match d.compute() {
            Some(ops) => ops.create_pipeline_with_requirements(input, layout, requirements),
            None => Err(self.unsupported("create_pipeline_with_requirements")),
        })
    }

    fn create_pipeline_checked_with_requirements(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        declared: &[OperandSpec<'_>],
        requirements: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        self.run(|d| match d.compute() {
            Some(ops) => {
                ops.create_pipeline_checked_with_requirements(input, layout, declared, requirements)
            }
            None => Err(self.unsupported("create_pipeline_checked_with_requirements")),
        })
    }

    fn pipeline_cache_key(
        &self,
        input: &PipelineInput<'_>,
        bounds_checked: bool,
    ) -> Option<CacheKey> {
        self.inner
            .compute()
            .and_then(|ops| ops.pipeline_cache_key(input, bounds_checked))
    }

    fn compile_diagnostics(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<Vec<CompileDiagnostic>, ContractError> {
        self.run(|d| match d.compute() {
            Some(ops) => ops.compile_diagnostics(input, layout),
            None => Err(self.unsupported("compile_diagnostics")),
        })
    }

    fn begin_create_pipeline(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineBuild, ContractError> {
        self.run(|d| match d.compute() {
            Some(ops) => ops.begin_create_pipeline(input, layout),
            None => Err(self.unsupported("begin_create_pipeline")),
        })
    }

    fn pipeline_compile_info(
        &self,
        pipeline: &PipelineHandle,
    ) -> Result<PipelineCompileInfo, ContractError> {
        self.run(|d| match d.compute() {
            Some(ops) => ops.pipeline_compile_info(pipeline),
            None => Err(self.unsupported("pipeline_compile_info")),
        })
    }

    fn pipeline_occupancy(
        &self,
        pipeline: &PipelineHandle,
        threads_per_group: u32,
        dynamic_group_memory_bytes: u64,
    ) -> Result<u32, ContractError> {
        self.run(|d| match d.compute() {
            Some(ops) => {
                ops.pipeline_occupancy(pipeline, threads_per_group, dynamic_group_memory_bytes)
            }
            None => Err(self.unsupported("pipeline_occupancy")),
        })
    }

    fn build_parallelism(&self) -> NonZeroU32 {
        match self.inner.compute() {
            Some(ops) => ops.build_parallelism(),
            None => NonZeroU32::MIN,
        }
    }
}

impl TextureOps for ScopedDevice {
    fn create_texture(&self, desc: &TextureDescriptor<'_>) -> Result<TextureHandle, ContractError> {
        self.run(|d| match d.textures() {
            Some(ops) => ops.create_texture(desc),
            None => Err(self.unsupported("create_texture")),
        })
    }

    fn destroy_texture(&self, texture: TextureHandle) {
        if let Some(ops) = self.inner.textures() {
            ops.destroy_texture(texture)
        }
    }

    fn destroy_view<'t>(&self, view: TextureView<'t>) {
        if let Some(ops) = self.inner.textures() {
            ops.destroy_view(view)
        }
    }

    fn create_sampler(&self, desc: &SamplerDescriptor<'_>) -> Result<SamplerHandle, ContractError> {
        self.run(|d| match d.textures() {
            Some(ops) => ops.create_sampler(desc),
            None => Err(self.unsupported("create_sampler")),
        })
    }
}

impl QuerySetOps for ScopedDevice {
    fn create_query_set(
        &self,
        desc: &QuerySetDescriptor<'_>,
    ) -> Result<QuerySetHandle, ContractError> {
        self.run(|d| match d.query_sets() {
            Some(ops) => ops.create_query_set(desc),
            None => Err(self.unsupported("create_query_set")),
        })
    }

    fn write_timestamp(
        &self,
        encoder: &mut CommandEncoder,
        query_set: &QuerySetHandle,
        query_index: u32,
    ) -> Result<(), ContractError> {
        self.run(|d| match d.query_sets() {
            Some(ops) => ops.write_timestamp(encoder, query_set, query_index),
            None => Err(self.unsupported("write_timestamp")),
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
        self.run(|d| match d.query_sets() {
            Some(ops) => ops.resolve_query_set(
                encoder,
                query_set,
                first_query,
                query_count,
                destination,
                destination_offset,
            ),
            None => Err(self.unsupported("resolve_query_set")),
        })
    }

    fn destroy(&self, query_set: QuerySetHandle) {
        if let Some(ops) = self.inner.query_sets() {
            ops.destroy(query_set)
        }
    }

    fn timestamp_period(&self) -> Result<f64, ContractError> {
        self.run(|d| match d.query_sets() {
            Some(ops) => ops.timestamp_period(),
            None => Err(self.unsupported("timestamp_period")),
        })
    }
}

#[cfg(feature = "ext-interop")]
impl ExternalInterop for ScopedDevice {
    fn export_memory(&self, buffer: &BufferHandle) -> Result<ExternalMemoryHandle, ContractError> {
        self.run(|d| match d.external_interop() {
            Some(ops) => ops.export_memory(buffer),
            None => Err(self.unsupported("export_memory")),
        })
    }

    fn import_memory(
        &self,
        external: ExternalMemoryHandle,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        self.run(|d| match d.external_interop() {
            Some(ops) => ops.import_memory(external, byte_len, usage),
            None => Err(self.unsupported("import_memory")),
        })
    }

    fn export_semaphore(
        &self,
        token: SubmitToken,
    ) -> Result<ExternalSemaphoreHandle, ContractError> {
        self.run(|d| match d.external_interop() {
            Some(ops) => ops.export_semaphore(token),
            None => Err(self.unsupported("export_semaphore")),
        })
    }

    fn import_semaphore(
        &self,
        external: ExternalSemaphoreHandle,
    ) -> Result<ImportedSemaphoreHandle, ContractError> {
        self.run(|d| match d.external_interop() {
            Some(ops) => ops.import_semaphore(external),
            None => Err(self.unsupported("import_semaphore")),
        })
    }

    fn export_image(
        &self,
        desc: ExternalImageDescriptor,
    ) -> Result<ExternalImageHandle, ContractError> {
        self.run(|d| match d.external_interop() {
            Some(ops) => ops.export_image(desc),
            None => Err(self.unsupported("export_image")),
        })
    }

    fn import_image(
        &self,
        external: ExternalImageHandle,
        desc: ExternalImageDescriptor,
    ) -> Result<ImportedImageHandle, ContractError> {
        self.run(|d| match d.external_interop() {
            Some(ops) => ops.import_image(external, desc),
            None => Err(self.unsupported("import_image")),
        })
    }

    fn export_semaphore_timeline(
        &self,
        token: SubmitToken,
    ) -> Result<(ExternalSemaphoreHandle, u64), ContractError> {
        self.run(|d| match d.external_interop() {
            Some(ops) => ops.export_semaphore_timeline(token),
            None => Err(self.unsupported("export_semaphore_timeline")),
        })
    }

    fn import_semaphore_timeline(
        &self,
        external: ExternalSemaphoreHandle,
        wait_value: u64,
    ) -> Result<ImportedSemaphoreHandle, ContractError> {
        self.run(|d| match d.external_interop() {
            Some(ops) => ops.import_semaphore_timeline(external, wait_value),
            None => Err(self.unsupported("import_semaphore_timeline")),
        })
    }
}

#[cfg(feature = "native-blocking-wait")]
impl NativeKernelOps for ScopedDevice {
    fn run(
        &self,
        request: &NativeKernelRequest,
        inputs: &[&BufferHandle],
        output: &BufferHandle,
        marker: &BufferHandle,
    ) -> Result<(), ContractError> {
        self.run(|d| match d.native_kernels() {
            Some(ops) => ops.run(request, inputs, output, marker),
            None => Err(self.unsupported("run")),
        })
    }
}
