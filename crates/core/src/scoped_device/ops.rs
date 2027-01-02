//! `ScopedDevice` の計算・テクスチャ・束縛・計測・パイプラインのキャッシュ・外部連携・ネイティブ・複素数・行列の操作
//! （TASK-140・TASK-2803・TASK-2754 のポインタ）。
//!
//! 各操作は中の device の同じ名前の method を 1 回だけ呼ぶ。`Result` を返す操作は `run` を通り、
//! 中の口が無くなっていれば `Unsupported` を返す。`Result` を返さない操作は中へ渡すだけで、口が無ければ何も返さない・何もしない。
//! 記録に書く欄は、識別子・大きさ・オフセット・個数だけで、外部のハンドルの値は書かない。呼び出し元は `Device` の口（`compute()` など）が返す包み。

use super::ScopedDevice;
use crate::binding::{
    BindGroup, BindGroupDescriptor, BindGroupLayout, BindGroupLayoutDescriptor, BindingOps,
    PipelineLayout, PipelineLayoutDescriptor,
};
use crate::capability_requirement::Requirement;
use crate::compile_diagnostic::CompileDiagnostic;
use crate::complex::{ComplexBuffer, ComplexOp, ComplexOps, ComplexPrecision, complex_feature};
use crate::compute_extension::{
    ComputeExtensionValues, DYNAMIC_SHARED_MEMORY_OPT_IN, PipelineExtensionValues,
    SUBGROUP_SIZE_CONTROL,
};
#[cfg(feature = "shader-validation")]
use crate::debug_capability_key::PIPELINE_SHADER_VALIDATION;
#[cfg(feature = "ext-interop")]
use crate::device_trace::Fields;
use crate::error::ContractError;
#[cfg(feature = "shader-validation")]
use crate::execution::PipelineShaderValidation;
use crate::execution::{
    BindingLayout, CacheKey, CommandEncoder, ComputeOps, ComputePipelineOptions, OperandSpec,
    PipelineHandle, PipelineInput, ThreadgroupMemory,
};
#[cfg(feature = "ext-interop")]
use crate::execution::{ImportedSemaphoreHandle, SubmitToken};
use crate::feature_key::{
    FEATURE_EXTERNAL_TEXTURE, FEATURE_PIPELINE_CACHE, FEATURE_TIMESTAMP_QUERY_INSIDE_ENCODERS,
};
#[cfg(feature = "ext-interop")]
use crate::interop::{
    DrmFormatModifier, DrmNode, ExternalImageDescriptor, ExternalImageHandle, ExternalInterop,
    ExternalMemoryHandle, ExternalSemaphoreHandle, ExternalSharedEventHandle, ImportedImageHandle,
    IpcEventHandle,
};
#[cfg(all(feature = "ext-interop", unix))]
use crate::interop::{ExternalDmaBufHandle, ExternalDrmImageHandle, ShareableMemoryHandle};
use crate::matrix::{MatrixOperand, MatrixOperandSide, MatrixOps};
use crate::memory::BufferHandle;
#[cfg(feature = "ext-interop")]
use crate::memory::BufferUsage;
#[cfg(feature = "native-blocking-wait")]
use crate::native_kernel::{NativeKernelOps, NativeKernelRequest};
use crate::pipeline_build::PipelineBuild;
use crate::pipeline_cache::{
    CreationReport, PipelineCacheDescriptor, PipelineCacheHandle, PipelineCacheOps,
    PipelineCreationOptions,
};
use crate::pipeline_compile_info::{
    PIPELINE_COMPILE_INFO, PIPELINE_OCCUPANCY, PipelineCompileInfo,
};
#[cfg(feature = "hot-reload")]
use crate::pipeline_replace_key::PIPELINE_REPLACE;
use crate::query_set::{QuerySetDescriptor, QuerySetHandle, QuerySetOps};
use crate::sampler::{SamplerDescriptor, SamplerHandle};
use crate::texture::{
    ExternalTexture, ExternalTextureDescriptor, TextureDescriptor, TextureHandle, TextureOps,
    TextureView, TextureViewDescriptor,
};
#[cfg(feature = "ext-interop")]
use crate::texture_format::TextureFormat;
use crate::thread_dispatch_key::PIPELINE_MAX_THREADS;
use std::num::NonZeroU32;

impl ComputeOps for ScopedDevice {
    fn create_pipeline(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        let fields = self.fields(|| vec![("slots", layout.slots.len() as u64)]);
        self.run(
            "compute.create_pipeline",
            fields,
            |d| {
                self.gate_input("create_pipeline", &input)?;
                match d.compute() {
                    Some(ops) => ops.create_pipeline(input, layout),
                    None => Err(self.unsupported("create_pipeline")),
                }
            },
            |v| vec![("id", v.__backend_id())],
        )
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
        let fields = self.fields(|| vec![("pipeline", pipeline.__backend_id())]);
        self.run(
            "compute.compute_pipeline_extension_values",
            fields,
            |d| match d.compute() {
                Some(ops) => ops.compute_pipeline_extension_values(
                    pipeline,
                    threads_per_threadgroup,
                    threadgroup_memory,
                ),
                None => Err(self.unsupported("compute_pipeline_extension_values")),
            },
            |_| Vec::new(),
        )
    }

    fn create_pipeline_checked(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        declared: &[OperandSpec<'_>],
    ) -> Result<PipelineHandle, ContractError> {
        let fields = self.fields(|| {
            vec![
                ("slots", layout.slots.len() as u64),
                ("declared", declared.len() as u64),
            ]
        });
        self.run(
            "compute.create_pipeline_checked",
            fields,
            |d| {
                self.gate_input("create_pipeline_checked", &input)?;
                match d.compute() {
                    Some(ops) => ops.create_pipeline_checked(input, layout, declared),
                    None => Err(self.unsupported("create_pipeline_checked")),
                }
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn create_pipeline_with_requirements(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        requirements: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        let fields = self.fields(|| {
            vec![
                ("slots", layout.slots.len() as u64),
                ("requirements", requirements.len() as u64),
            ]
        });
        self.run(
            "compute.create_pipeline_with_requirements",
            fields,
            |d| {
                self.gate_input("create_pipeline_with_requirements", &input)?;
                match d.compute() {
                    Some(ops) => ops.create_pipeline_with_requirements(input, layout, requirements),
                    None => Err(self.unsupported("create_pipeline_with_requirements")),
                }
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn create_pipeline_checked_with_requirements(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        declared: &[OperandSpec<'_>],
        requirements: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        let fields = self.fields(|| {
            vec![
                ("slots", layout.slots.len() as u64),
                ("declared", declared.len() as u64),
                ("requirements", requirements.len() as u64),
            ]
        });
        self.run(
            "compute.create_pipeline_checked_with_requirements",
            fields,
            |d| {
                self.gate_input("create_pipeline_checked_with_requirements", &input)?;
                match d.compute() {
                    Some(ops) => ops.create_pipeline_checked_with_requirements(
                        input,
                        layout,
                        declared,
                        requirements,
                    ),
                    None => Err(self.unsupported("create_pipeline_checked_with_requirements")),
                }
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn create_pipeline_reported(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        options: &PipelineCreationOptions<'_>,
    ) -> Result<(PipelineHandle, CreationReport), ContractError> {
        let fields = self.fields(|| {
            vec![
                ("slots", layout.slots.len() as u64),
                ("cache", u64::from(options.cache.is_some())),
            ]
        });
        self.run(
            "compute.create_pipeline_reported",
            fields,
            |d| {
                self.gate_input("create_pipeline_reported", &input)?;
                if options.cache.is_some() {
                    self.gate("create_pipeline_reported", FEATURE_PIPELINE_CACHE)?;
                }
                match d.compute() {
                    Some(ops) => ops.create_pipeline_reported(input, layout, options),
                    None => Err(self.unsupported("create_pipeline_reported")),
                }
            },
            |(v, _)| vec![("id", v.__backend_id())],
        )
    }

    fn create_pipeline_with_group_memory(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        requirements: &[Requirement],
        max_dynamic_bytes: u64,
    ) -> Result<PipelineHandle, ContractError> {
        let fields = self.fields(|| {
            vec![
                ("slots", layout.slots.len() as u64),
                ("requirements", requirements.len() as u64),
                ("max_dynamic_bytes", max_dynamic_bytes),
            ]
        });
        self.run(
            "compute.create_pipeline_with_group_memory",
            fields,
            |d| {
                self.gate_input("create_pipeline_with_group_memory", &input)?;
                self.gate(
                    "create_pipeline_with_group_memory",
                    DYNAMIC_SHARED_MEMORY_OPT_IN,
                )?;
                match d.compute() {
                    Some(ops) => ops.create_pipeline_with_group_memory(
                        input,
                        layout,
                        requirements,
                        max_dynamic_bytes,
                    ),
                    None => Err(self.unsupported("create_pipeline_with_group_memory")),
                }
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn create_pipeline_with_subgroup_size(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        requirements: &[Requirement],
        subgroup_size: u32,
    ) -> Result<PipelineHandle, ContractError> {
        let fields = self.fields(|| {
            vec![
                ("slots", layout.slots.len() as u64),
                ("requirements", requirements.len() as u64),
                ("subgroup_size", u64::from(subgroup_size)),
            ]
        });
        self.run(
            "compute.create_pipeline_with_subgroup_size",
            fields,
            |d| {
                self.gate_input("create_pipeline_with_subgroup_size", &input)?;
                self.gate("create_pipeline_with_subgroup_size", SUBGROUP_SIZE_CONTROL)?;
                match d.compute() {
                    Some(ops) => ops.create_pipeline_with_subgroup_size(
                        input,
                        layout,
                        requirements,
                        subgroup_size,
                    ),
                    None => Err(self.unsupported("create_pipeline_with_subgroup_size")),
                }
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn create_pipeline_with_options(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        options: &ComputePipelineOptions,
    ) -> Result<PipelineHandle, ContractError> {
        let fields = self.fields(|| {
            vec![
                ("slots", layout.slots.len() as u64),
                (
                    "zero_initialize_workgroup_memory",
                    u64::from(options.zero_initialize_workgroup_memory()),
                ),
            ]
        });
        self.run(
            "compute.create_pipeline_with_options",
            fields,
            |d| {
                self.gate_input("create_pipeline_with_options", &input)?;
                match d.compute() {
                    Some(ops) => ops.create_pipeline_with_options(input, layout, options),
                    None => Err(self.unsupported("create_pipeline_with_options")),
                }
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn create_pipeline_checked_with_options(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        declared: &[OperandSpec<'_>],
        options: &ComputePipelineOptions,
    ) -> Result<PipelineHandle, ContractError> {
        let fields = self.fields(|| {
            vec![
                ("slots", layout.slots.len() as u64),
                ("declared", declared.len() as u64),
                (
                    "zero_initialize_workgroup_memory",
                    u64::from(options.zero_initialize_workgroup_memory()),
                ),
            ]
        });
        self.run(
            "compute.create_pipeline_checked_with_options",
            fields,
            |d| {
                self.gate_input("create_pipeline_checked_with_options", &input)?;
                match d.compute() {
                    Some(ops) => {
                        ops.create_pipeline_checked_with_options(input, layout, declared, options)
                    }
                    None => Err(self.unsupported("create_pipeline_checked_with_options")),
                }
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    #[cfg(feature = "shader-validation")]
    fn create_pipeline_with_validation(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        validation: PipelineShaderValidation,
    ) -> Result<PipelineHandle, ContractError> {
        let enabled = validation != PipelineShaderValidation::Default;
        let fields = self.fields(|| {
            vec![
                ("slots", layout.slots.len() as u64),
                ("shader_validation", u64::from(enabled)),
            ]
        });
        self.run(
            "compute.create_pipeline_with_validation",
            fields,
            |d| {
                self.gate_input("create_pipeline_with_validation", &input)?;
                if enabled {
                    self.gate(
                        "create_pipeline_with_validation",
                        PIPELINE_SHADER_VALIDATION,
                    )?;
                }
                match d.compute() {
                    Some(ops) => ops.create_pipeline_with_validation(input, layout, validation),
                    None => Err(self.unsupported("create_pipeline_with_validation")),
                }
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    #[cfg(feature = "shader-validation")]
    fn create_pipeline_checked_with_validation(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        declared: &[OperandSpec<'_>],
        validation: PipelineShaderValidation,
    ) -> Result<PipelineHandle, ContractError> {
        let enabled = validation != PipelineShaderValidation::Default;
        let fields = self.fields(|| {
            vec![
                ("slots", layout.slots.len() as u64),
                ("declared", declared.len() as u64),
                ("shader_validation", u64::from(enabled)),
            ]
        });
        self.run(
            "compute.create_pipeline_checked_with_validation",
            fields,
            |d| {
                self.gate_input("create_pipeline_checked_with_validation", &input)?;
                if enabled {
                    self.gate(
                        "create_pipeline_checked_with_validation",
                        PIPELINE_SHADER_VALIDATION,
                    )?;
                }
                match d.compute() {
                    Some(ops) => ops.create_pipeline_checked_with_validation(
                        input, layout, declared, validation,
                    ),
                    None => Err(self.unsupported("create_pipeline_checked_with_validation")),
                }
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    #[cfg(feature = "hot-reload")]
    fn replace_pipeline(
        &self,
        pipeline: &mut PipelineHandle,
        input: PipelineInput<'_>,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| vec![("pipeline", pipeline.__backend_id())]);
        self.run(
            "compute.replace_pipeline",
            fields,
            |d| {
                self.gate_input("replace_pipeline", &input)?;
                self.gate("replace_pipeline", PIPELINE_REPLACE)?;
                match d.compute() {
                    Some(ops) => ops.replace_pipeline(pipeline, input),
                    None => Err(self.unsupported("replace_pipeline")),
                }
            },
            |()| Vec::new(),
        )
    }

    #[cfg(feature = "hot-reload")]
    fn replace_pipeline_checked(
        &self,
        pipeline: &mut PipelineHandle,
        input: PipelineInput<'_>,
        declared: &[OperandSpec<'_>],
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            vec![
                ("pipeline", pipeline.__backend_id()),
                ("declared", declared.len() as u64),
            ]
        });
        self.run(
            "compute.replace_pipeline_checked",
            fields,
            |d| {
                self.gate_input("replace_pipeline_checked", &input)?;
                self.gate("replace_pipeline_checked", PIPELINE_REPLACE)?;
                match d.compute() {
                    Some(ops) => ops.replace_pipeline_checked(pipeline, input, declared),
                    None => Err(self.unsupported("replace_pipeline_checked")),
                }
            },
            |()| Vec::new(),
        )
    }

    #[cfg(feature = "hot-reload")]
    fn pending_pipeline_release_count(&self) -> Option<u64> {
        self.gate("pending_pipeline_release_count", PIPELINE_REPLACE)
            .ok()?;
        self.inner
            .compute()
            .and_then(|ops| ops.pending_pipeline_release_count())
    }

    fn pipeline_cache_key(
        &self,
        input: &PipelineInput<'_>,
        bounds_checked: bool,
    ) -> Option<CacheKey> {
        self.gate_input("pipeline_cache_key", input).ok()?;
        self.inner
            .compute()
            .and_then(|ops| ops.pipeline_cache_key(input, bounds_checked))
    }

    fn compile_diagnostics(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<Vec<CompileDiagnostic>, ContractError> {
        let fields = self.fields(|| vec![("slots", layout.slots.len() as u64)]);
        self.run(
            "compute.compile_diagnostics",
            fields,
            |d| {
                self.gate_input("compile_diagnostics", &input)?;
                match d.compute() {
                    Some(ops) => ops.compile_diagnostics(input, layout),
                    None => Err(self.unsupported("compile_diagnostics")),
                }
            },
            |v| vec![("count", v.len() as u64)],
        )
    }

    fn begin_create_pipeline(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineBuild, ContractError> {
        let fields = self.fields(|| vec![("slots", layout.slots.len() as u64)]);
        self.run(
            "compute.begin_create_pipeline",
            fields,
            |d| {
                self.gate_input("begin_create_pipeline", &input)?;
                match d.compute() {
                    Some(ops) => ops.begin_create_pipeline(input, layout),
                    None => Err(self.unsupported("begin_create_pipeline")),
                }
            },
            |_| Vec::new(),
        )
    }

    fn pipeline_compile_info(
        &self,
        pipeline: &PipelineHandle,
    ) -> Result<PipelineCompileInfo, ContractError> {
        let fields = self.fields(|| vec![("pipeline", pipeline.__backend_id())]);
        self.run(
            "compute.pipeline_compile_info",
            fields,
            |d| {
                self.gate("pipeline_compile_info", PIPELINE_COMPILE_INFO)?;
                match d.compute() {
                    Some(ops) => ops.pipeline_compile_info(pipeline),
                    None => Err(self.unsupported("pipeline_compile_info")),
                }
            },
            |_| Vec::new(),
        )
    }

    fn pipeline_occupancy(
        &self,
        pipeline: &PipelineHandle,
        threads_per_group: u32,
        dynamic_group_memory_bytes: u64,
    ) -> Result<u32, ContractError> {
        let fields = self.fields(|| {
            vec![
                ("pipeline", pipeline.__backend_id()),
                ("threads", u64::from(threads_per_group)),
                ("bytes", dynamic_group_memory_bytes),
            ]
        });
        self.run(
            "compute.pipeline_occupancy",
            fields,
            |d| {
                self.gate("pipeline_occupancy", PIPELINE_OCCUPANCY)?;
                match d.compute() {
                    Some(ops) => ops.pipeline_occupancy(
                        pipeline,
                        threads_per_group,
                        dynamic_group_memory_bytes,
                    ),
                    None => Err(self.unsupported("pipeline_occupancy")),
                }
            },
            |_| Vec::new(),
        )
    }

    fn pipeline_max_threads(&self, pipeline: &PipelineHandle) -> Result<u32, ContractError> {
        let fields = self.fields(|| vec![("pipeline", pipeline.__backend_id())]);
        self.run(
            "compute.pipeline_max_threads",
            fields,
            |d| {
                self.gate("pipeline_max_threads", PIPELINE_MAX_THREADS)?;
                match d.compute() {
                    Some(ops) => ops.pipeline_max_threads(pipeline),
                    None => Err(self.unsupported("pipeline_max_threads")),
                }
            },
            |_| Vec::new(),
        )
    }

    fn pipeline_binding_layout(
        &self,
        pipeline: &PipelineHandle,
    ) -> Result<BindingLayout, ContractError> {
        let fields = self.fields(|| vec![("pipeline", pipeline.__backend_id())]);
        self.run(
            "compute.pipeline_binding_layout",
            fields,
            |d| match d.compute() {
                Some(ops) => ops.pipeline_binding_layout(pipeline),
                None => Err(self.unsupported("pipeline_binding_layout")),
            },
            |v| vec![("slots", v.slots.len() as u64)],
        )
    }

    fn build_parallelism(&self) -> NonZeroU32 {
        match self.inner.compute() {
            Some(ops) => ops.build_parallelism(),
            None => NonZeroU32::MIN,
        }
    }
}

impl BindingOps for ScopedDevice {
    fn create_bind_group_layout(
        &self,
        desc: &BindGroupLayoutDescriptor<'_>,
    ) -> Result<BindGroupLayout, ContractError> {
        let fields = self.fields(|| vec![("entries", desc.entries.len() as u64)]);
        self.run(
            "bindings.create_bind_group_layout",
            fields,
            |d| match d.bindings() {
                Some(ops) => ops.create_bind_group_layout(desc),
                None => Err(self.unsupported("create_bind_group_layout")),
            },
            |_| vec![],
        )
    }

    fn create_pipeline_layout(
        &self,
        desc: &PipelineLayoutDescriptor<'_>,
    ) -> Result<PipelineLayout, ContractError> {
        let fields = self.fields(|| {
            vec![
                ("layouts", desc.bind_group_layouts.len() as u64),
                ("immediate_size", u64::from(desc.immediate_size)),
            ]
        });
        self.run(
            "bindings.create_pipeline_layout",
            fields,
            |d| match d.bindings() {
                Some(ops) => ops.create_pipeline_layout(desc),
                None => Err(self.unsupported("create_pipeline_layout")),
            },
            |_| vec![],
        )
    }

    fn create_bind_group<'a>(
        &self,
        desc: &BindGroupDescriptor<'a>,
    ) -> Result<BindGroup<'a>, ContractError> {
        let fields = self.fields(|| vec![("entries", desc.entries.len() as u64)]);
        self.run(
            "bindings.create_bind_group",
            fields,
            |d| match d.bindings() {
                Some(ops) => ops.create_bind_group(desc),
                None => Err(self.unsupported("create_bind_group")),
            },
            |_| vec![],
        )
    }
}

impl TextureOps for ScopedDevice {
    fn create_texture(&self, desc: &TextureDescriptor<'_>) -> Result<TextureHandle, ContractError> {
        let fields = self.fields(|| {
            vec![
                ("width", u64::from(desc.size.width)),
                ("height", u64::from(desc.size.height)),
                ("layers", u64::from(desc.size.depth_or_array_layers)),
                ("mip_levels", u64::from(desc.mip_level_count)),
                ("samples", u64::from(desc.sample_count)),
            ]
        });
        self.run(
            "textures.create_texture",
            fields,
            |d| match d.textures() {
                Some(ops) => ops.create_texture(desc),
                None => Err(self.unsupported("create_texture")),
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn destroy_texture(&self, texture: TextureHandle) {
        if let Some(ops) = self.inner.textures() {
            let fields = self.fields(|| vec![("texture", texture.__backend_id())]);
            ops.destroy_texture(texture);
            self.record("textures.destroy_texture", Ok(()), fields);
        }
    }

    fn create_view<'t>(
        &self,
        texture: &'t TextureHandle,
        desc: &TextureViewDescriptor,
    ) -> Result<TextureView<'t>, ContractError> {
        let fields = self.fields(|| {
            vec![
                ("texture", texture.__backend_id()),
                ("base_mip_level", u64::from(desc.base_mip_level)),
                ("base_array_layer", u64::from(desc.base_array_layer)),
            ]
        });
        self.run(
            "textures.create_view",
            fields,
            |d| match d.textures() {
                Some(ops) => ops.create_view(texture, desc),
                None => Err(self.unsupported("create_view")),
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn destroy_view<'t>(&self, view: TextureView<'t>) {
        if let Some(ops) = self.inner.textures() {
            let fields = self.fields(|| vec![("view", view.__backend_id())]);
            ops.destroy_view(view);
            self.record("textures.destroy_view", Ok(()), fields);
        }
    }

    fn create_sampler(&self, desc: &SamplerDescriptor<'_>) -> Result<SamplerHandle, ContractError> {
        let fields = self.fields(Vec::new);
        self.run(
            "textures.create_sampler",
            fields,
            |d| match d.textures() {
                Some(ops) => ops.create_sampler(desc),
                None => Err(self.unsupported("create_sampler")),
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn create_external_texture<'v>(
        &self,
        desc: &ExternalTextureDescriptor<'_>,
        planes: &[&'v TextureView<'v>],
    ) -> Result<ExternalTexture<'v>, ContractError> {
        let fields = self.fields(|| {
            vec![
                ("planes", planes.len() as u64),
                ("width", u64::from(desc.width)),
                ("height", u64::from(desc.height)),
            ]
        });
        self.run(
            "textures.create_external_texture",
            fields,
            |d| {
                self.gate("create_external_texture", FEATURE_EXTERNAL_TEXTURE)?;
                match d.textures() {
                    Some(ops) => ops.create_external_texture(desc, planes),
                    None => Err(self.unsupported("create_external_texture")),
                }
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn destroy_external_texture(&self, texture: ExternalTexture<'_>) {
        if let Some(ops) = self.inner.textures() {
            let fields = self.fields(|| vec![("external_texture", texture.__backend_id())]);
            ops.destroy_external_texture(texture);
            self.record("textures.destroy_external_texture", Ok(()), fields);
        }
    }
}

impl PipelineCacheOps for ScopedDevice {
    fn create_cache(
        &self,
        desc: &PipelineCacheDescriptor<'_>,
    ) -> Result<PipelineCacheHandle, ContractError> {
        self.run(
            "pipeline_caches.create_cache",
            self.fields(Vec::new),
            |d| {
                self.gate("create_cache", FEATURE_PIPELINE_CACHE)?;
                match d.pipeline_caches() {
                    Some(ops) => ops.create_cache(desc),
                    None => Err(self.unsupported("create_cache")),
                }
            },
            |_| Vec::new(),
        )
    }

    fn pipeline_cache_data(
        &self,
        cache: &mut PipelineCacheHandle,
    ) -> Result<Vec<u8>, ContractError> {
        self.run(
            "pipeline_caches.pipeline_cache_data",
            self.fields(Vec::new),
            |d| {
                self.gate("pipeline_cache_data", FEATURE_PIPELINE_CACHE)?;
                match d.pipeline_caches() {
                    Some(ops) => ops.pipeline_cache_data(cache),
                    None => Err(self.unsupported("pipeline_cache_data")),
                }
            },
            |v| vec![("bytes", v.len() as u64)],
        )
    }
}

impl QuerySetOps for ScopedDevice {
    fn create_query_set(
        &self,
        desc: &QuerySetDescriptor<'_>,
    ) -> Result<QuerySetHandle, ContractError> {
        let fields = self.fields(|| vec![("count", u64::from(desc.count))]);
        self.run(
            "query_sets.create_query_set",
            fields,
            |d| match d.query_sets() {
                Some(ops) => ops.create_query_set(desc),
                None => Err(self.unsupported("create_query_set")),
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn write_timestamp(
        &self,
        encoder: &mut CommandEncoder,
        query_set: &QuerySetHandle,
        query_index: u32,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            vec![
                ("encoder", encoder.__backend_id()),
                ("query_set", query_set.__backend_id()),
                ("index", u64::from(query_index)),
            ]
        });
        self.run(
            "query_sets.write_timestamp",
            fields,
            |d| {
                self.gate("write_timestamp", FEATURE_TIMESTAMP_QUERY_INSIDE_ENCODERS)?;
                match d.query_sets() {
                    Some(ops) => ops.write_timestamp(encoder, query_set, query_index),
                    None => Err(self.unsupported("write_timestamp")),
                }
            },
            |_| Vec::new(),
        )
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
        let fields = self.fields(|| {
            vec![
                ("encoder", encoder.__backend_id()),
                ("query_set", query_set.__backend_id()),
                ("first", u64::from(first_query)),
                ("count", u64::from(query_count)),
                ("dst", destination.__backend_id()),
                ("offset", destination_offset),
            ]
        });
        self.run(
            "query_sets.resolve_query_set",
            fields,
            |d| match d.query_sets() {
                Some(ops) => ops.resolve_query_set(
                    encoder,
                    query_set,
                    first_query,
                    query_count,
                    destination,
                    destination_offset,
                ),
                None => Err(self.unsupported("resolve_query_set")),
            },
            |_| Vec::new(),
        )
    }

    fn destroy(&self, query_set: QuerySetHandle) {
        if let Some(ops) = self.inner.query_sets() {
            let fields = self.fields(|| vec![("query_set", query_set.__backend_id())]);
            ops.destroy(query_set);
            self.record("query_sets.destroy", Ok(()), fields);
        }
    }

    fn timestamp_period(&self) -> Result<f64, ContractError> {
        let fields = self.fields(Vec::new);
        self.run(
            "query_sets.timestamp_period",
            fields,
            |d| match d.query_sets() {
                Some(ops) => ops.timestamp_period(),
                None => Err(self.unsupported("timestamp_period")),
            },
            |_| Vec::new(),
        )
    }
}

/// 外部の画像の欄。
#[cfg(feature = "ext-interop")]
fn image_fields(desc: &ExternalImageDescriptor) -> Fields {
    vec![
        ("width", u64::from(desc.extent[0])),
        ("height", u64::from(desc.extent[1])),
        ("depth", u64::from(desc.extent[2])),
    ]
}

#[cfg(feature = "ext-interop")]
impl ExternalInterop for ScopedDevice {
    fn export_memory(&self, buffer: &BufferHandle) -> Result<ExternalMemoryHandle, ContractError> {
        let fields = self.fields(|| vec![("buffer", buffer.__backend_id())]);
        self.run(
            "external_interop.export_memory",
            fields,
            |d| match d.external_interop() {
                Some(ops) => ops.export_memory(buffer),
                None => Err(self.unsupported("export_memory")),
            },
            |_| Vec::new(),
        )
    }

    fn import_memory(
        &self,
        external: ExternalMemoryHandle,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        let fields = self.fields(|| vec![("bytes", byte_len), ("usage", u64::from(usage.bits()))]);
        self.run(
            "external_interop.import_memory",
            fields,
            |d| match d.external_interop() {
                Some(ops) => ops.import_memory(external, byte_len, usage),
                None => Err(self.unsupported("import_memory")),
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn export_semaphore(
        &self,
        token: SubmitToken,
    ) -> Result<ExternalSemaphoreHandle, ContractError> {
        let fields = self.fields(|| vec![("sequence", token.sequence)]);
        self.run(
            "external_interop.export_semaphore",
            fields,
            |d| match d.external_interop() {
                Some(ops) => ops.export_semaphore(token),
                None => Err(self.unsupported("export_semaphore")),
            },
            |_| Vec::new(),
        )
    }

    fn import_semaphore(
        &self,
        external: ExternalSemaphoreHandle,
    ) -> Result<ImportedSemaphoreHandle, ContractError> {
        let fields = self.fields(Vec::new);
        self.run(
            "external_interop.import_semaphore",
            fields,
            |d| match d.external_interop() {
                Some(ops) => ops.import_semaphore(external),
                None => Err(self.unsupported("import_semaphore")),
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn export_image(
        &self,
        desc: ExternalImageDescriptor,
    ) -> Result<ExternalImageHandle, ContractError> {
        let fields = self.fields(|| image_fields(&desc));
        self.run(
            "external_interop.export_image",
            fields,
            |d| match d.external_interop() {
                Some(ops) => ops.export_image(desc),
                None => Err(self.unsupported("export_image")),
            },
            |_| Vec::new(),
        )
    }

    fn import_image(
        &self,
        external: ExternalImageHandle,
        desc: ExternalImageDescriptor,
    ) -> Result<ImportedImageHandle, ContractError> {
        let fields = self.fields(|| image_fields(&desc));
        self.run(
            "external_interop.import_image",
            fields,
            |d| match d.external_interop() {
                Some(ops) => ops.import_image(external, desc),
                None => Err(self.unsupported("import_image")),
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn export_semaphore_timeline(
        &self,
        token: SubmitToken,
    ) -> Result<(ExternalSemaphoreHandle, u64), ContractError> {
        let fields = self.fields(|| vec![("sequence", token.sequence)]);
        self.run(
            "external_interop.export_semaphore_timeline",
            fields,
            |d| match d.external_interop() {
                Some(ops) => ops.export_semaphore_timeline(token),
                None => Err(self.unsupported("export_semaphore_timeline")),
            },
            |v| vec![("value", v.1)],
        )
    }

    fn import_semaphore_timeline(
        &self,
        external: ExternalSemaphoreHandle,
        wait_value: u64,
    ) -> Result<ImportedSemaphoreHandle, ContractError> {
        let fields = self.fields(|| vec![("value", wait_value)]);
        self.run(
            "external_interop.import_semaphore_timeline",
            fields,
            |d| match d.external_interop() {
                Some(ops) => ops.import_semaphore_timeline(external, wait_value),
                None => Err(self.unsupported("import_semaphore_timeline")),
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn drm_format_modifiers(
        &self,
        format: TextureFormat,
    ) -> Result<Vec<DrmFormatModifier>, ContractError> {
        let fields = self.fields(Vec::new);
        self.run(
            "external_interop.drm_format_modifiers",
            fields,
            |d| match d.external_interop() {
                Some(ops) => ops.drm_format_modifiers(format),
                None => Err(self.unsupported("drm_format_modifiers")),
            },
            |v| vec![("modifiers", v.len() as u64)],
        )
    }

    // ノード番号はホストの情報なので記録に書かない。
    fn drm_node(&self) -> Result<DrmNode, ContractError> {
        let fields = self.fields(Vec::new);
        self.run(
            "external_interop.drm_node",
            fields,
            |d| match d.external_interop() {
                Some(ops) => ops.drm_node(),
                None => Err(self.unsupported("drm_node")),
            },
            |_| Vec::new(),
        )
    }

    // ハンドルの 64 バイトは記録に書かない。
    fn export_ipc_event(&self, token: &SubmitToken) -> Result<IpcEventHandle, ContractError> {
        let fields = self.fields(|| vec![("sequence", token.sequence)]);
        self.run(
            "external_interop.export_ipc_event",
            fields,
            |d| match d.external_interop() {
                Some(ops) => ops.export_ipc_event(token),
                None => Err(self.unsupported("export_ipc_event")),
            },
            |_| Vec::new(),
        )
    }

    // ハンドルの中身は記録に書かない。
    fn export_shared_event(
        &self,
        token: SubmitToken,
    ) -> Result<(ExternalSharedEventHandle, u64), ContractError> {
        let fields = self.fields(|| vec![("sequence", token.sequence)]);
        self.run(
            "external_interop.export_shared_event",
            fields,
            |d| match d.external_interop() {
                Some(ops) => ops.export_shared_event(token),
                None => Err(self.unsupported("export_shared_event")),
            },
            |v| vec![("value", v.1)],
        )
    }

    fn import_shared_event(
        &self,
        external: ExternalSharedEventHandle,
        wait_value: u64,
    ) -> Result<ImportedSemaphoreHandle, ContractError> {
        let fields = self.fields(|| vec![("value", wait_value)]);
        self.run(
            "external_interop.import_shared_event",
            fields,
            |d| match d.external_interop() {
                Some(ops) => ops.import_shared_event(external, wait_value),
                None => Err(self.unsupported("import_shared_event")),
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    #[cfg(unix)]
    fn export_image_drm(
        &self,
        desc: &ExternalImageDescriptor,
        candidates: &[u64],
    ) -> Result<ExternalDrmImageHandle, ContractError> {
        let fields = self.fields(|| {
            let mut fields = image_fields(desc);
            fields.push(("candidates", candidates.len() as u64));
            fields
        });
        self.run(
            "external_interop.export_image_drm",
            fields,
            |d| match d.external_interop() {
                Some(ops) => ops.export_image_drm(desc, candidates),
                None => Err(self.unsupported("export_image_drm")),
            },
            |v| vec![("modifier", v.modifier())],
        )
    }

    // fd の番号は記録に書かない。
    #[cfg(unix)]
    fn export_memory_dma_buf(
        &self,
        buffer: &BufferHandle,
    ) -> Result<ExternalDmaBufHandle, ContractError> {
        let fields = self.fields(|| vec![("buffer", buffer.__backend_id())]);
        self.run(
            "external_interop.export_memory_dma_buf",
            fields,
            |d| match d.external_interop() {
                Some(ops) => ops.export_memory_dma_buf(buffer),
                None => Err(self.unsupported("export_memory_dma_buf")),
            },
            |_| Vec::new(),
        )
    }

    // fd の番号と識別子の UUID は記録に書かない。
    #[cfg(unix)]
    fn export_memory_shareable(
        &self,
        buffer: &BufferHandle,
    ) -> Result<ShareableMemoryHandle, ContractError> {
        let fields = self.fields(|| vec![("buffer", buffer.__backend_id())]);
        self.run(
            "external_interop.export_memory_shareable",
            fields,
            |d| match d.external_interop() {
                Some(ops) => ops.export_memory_shareable(buffer),
                None => Err(self.unsupported("export_memory_shareable")),
            },
            |_| Vec::new(),
        )
    }
}

impl ComplexOps for ScopedDevice {
    fn record_complex(
        &self,
        encoder: &mut CommandEncoder,
        op: ComplexOp,
        precision: ComplexPrecision,
        elements: u64,
        inputs: &[ComplexBuffer<'_>],
        output: ComplexBuffer<'_>,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            let mut fields = vec![("encoder", encoder.__backend_id()), ("elements", elements)];
            for input in inputs {
                fields.extend([
                    ("input", input.buffer.__backend_id()),
                    ("offset", input.offset),
                ]);
            }
            fields.extend([
                ("output", output.buffer.__backend_id()),
                ("offset", output.offset),
            ]);
            fields
        });
        self.run(
            "complex.record_complex",
            fields,
            |d| {
                self.gate("record_complex", complex_feature(op.class(), precision))?;
                match d.complex() {
                    Some(ops) => {
                        ops.record_complex(encoder, op, precision, elements, inputs, output)
                    }
                    None => Err(self.unsupported("record_complex")),
                }
            },
            |_| Vec::new(),
        )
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
        let fields = self.fields(|| {
            let mut fields = vec![("elements", request.n)];
            fields.extend(inputs.iter().map(|b| ("input", b.__backend_id())));
            fields.extend([
                ("output", output.__backend_id()),
                ("marker", marker.__backend_id()),
            ]);
            fields
        });
        self.run(
            "native_kernels.run",
            fields,
            |d| match d.native_kernels() {
                Some(ops) => ops.run(request, inputs, output, marker),
                None => Err(self.unsupported("run")),
            },
            |_| Vec::new(),
        )
    }
}

impl MatrixOps for ScopedDevice {
    fn backend_kind(&self) -> crate::capability::BackendKind {
        let inner = self.inner.matrices();
        inner.map_or_else(|| self.inner.backend(), |ops| ops.backend_kind())
    }

    fn create_matrix_temporary(
        &self,
        encoder: &mut CommandEncoder,
        byte_len: u64,
    ) -> Result<u64, ContractError> {
        let fields = self.fields(|| vec![("encoder", encoder.__backend_id()), ("bytes", byte_len)]);
        self.run(
            "matrix.create_matrix_temporary",
            fields,
            |d| match d.matrices() {
                Some(ops) => ops.create_matrix_temporary(encoder, byte_len),
                None => Err(self.unsupported("create_matrix_temporary")),
            },
            |index| vec![("temporary", *index)],
        )
    }

    fn record_matrix_copy(
        &self,
        encoder: &mut CommandEncoder,
        rows: u64,
        columns: u64,
        source: MatrixOperandSide<'_>,
        destination: MatrixOperandSide<'_>,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            let mut fields = vec![
                ("encoder", encoder.__backend_id()),
                ("rows", rows),
                ("columns", columns),
            ];
            for side in [&source, &destination] {
                fields.push(match side.matrix {
                    MatrixOperand::Region(region) => ("buffer", region.buffer.__backend_id()),
                    MatrixOperand::Temporary(t) => ("temporary", t.__backend_index()),
                });
            }
            fields
        });
        self.run(
            "matrix.record_matrix_copy",
            fields,
            |d| match d.matrices() {
                Some(ops) => ops.record_matrix_copy(encoder, rows, columns, source, destination),
                None => Err(self.unsupported("record_matrix_copy")),
            },
            |_| Vec::new(),
        )
    }
}
