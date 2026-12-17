//! `ScopedDevice` の描画の操作（TASK-140 のポインタ）。
//!
//! 各操作は中の device の `graphics()` から同じ名前の method を引き、1 回だけ呼ぶ。`Result` を返す操作は `run` を通り、
//! 中の口が無くなっていれば `Unsupported` を返す。記録先を作る 2 操作は、口が無ければ拒否つきの記録先を返す。
//! `destroy_offscreen_target` は口が無ければ何もしない。呼び出し元は `Device::graphics` が返す包み。

use super::ScopedDevice;
use crate::capability_requirement::Requirement;
use crate::error::ContractError;
use crate::execution::{
    BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle,
    PipelineInput, SubmitToken,
};
use crate::graphics::{
    DepthConfig, DepthFormat, GraphicsOps, IndexFormat, PixelFormat, RenderEncoder, ScissorRect,
    Viewport,
};
use crate::memory::BufferHandle;
use crate::query_set::QuerySetHandle;
use crate::render_target::RenderTargetHandle;

impl ScopedDevice {
    /// 口が無いときに返す、拒否つきの記録先。device の識別子は 0 にする。
    fn missing_encoder(&self, op: &'static str) -> RenderEncoder {
        RenderEncoder::__backend_new_rejected(self.inner.generation(), 0, 0, self.unsupported(op))
    }
}

impl GraphicsOps for ScopedDevice {
    fn create_render_pipeline(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.create_render_pipeline(vs, fs, layout),
            None => Err(self.unsupported("create_render_pipeline")),
        })
    }

    fn create_render_pipeline_with_depth(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        layout: &BindingLayout,
        depth_format: DepthFormat,
    ) -> Result<PipelineHandle, ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.create_render_pipeline_with_depth(vs, fs, layout, depth_format),
            None => Err(self.unsupported("create_render_pipeline_with_depth")),
        })
    }

    fn create_render_pipeline_with_requirements(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        layout: &BindingLayout,
        requirements: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.create_render_pipeline_with_requirements(vs, fs, layout, requirements),
            None => Err(self.unsupported("create_render_pipeline_with_requirements")),
        })
    }

    fn create_render_pipeline_with_depth_and_requirements(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        layout: &BindingLayout,
        depth_format: DepthFormat,
        requirements: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.create_render_pipeline_with_depth_and_requirements(
                vs,
                fs,
                layout,
                depth_format,
                requirements,
            ),
            None => Err(self.unsupported("create_render_pipeline_with_depth_and_requirements")),
        })
    }

    fn create_offscreen_target(
        &self,
        width: u32,
        height: u32,
        format: PixelFormat,
    ) -> Result<RenderTargetHandle, ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.create_offscreen_target(width, height, format),
            None => Err(self.unsupported("create_offscreen_target")),
        })
    }

    fn create_offscreen_target_with_depth(
        &self,
        width: u32,
        height: u32,
        color_format: PixelFormat,
        depth: DepthConfig,
    ) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.create_offscreen_target_with_depth(width, height, color_format, depth),
            None => Err(self.unsupported("create_offscreen_target_with_depth")),
        })
    }

    fn destroy_offscreen_target(&self, target: RenderTargetHandle) {
        if let Some(ops) = self.inner.graphics() {
            ops.destroy_offscreen_target(target);
        }
    }

    fn create_render_encoder(&self, target: &RenderTargetHandle) -> RenderEncoder {
        match self.inner.graphics() {
            Some(ops) => ops.create_render_encoder(target),
            None => self.missing_encoder("create_render_encoder"),
        }
    }

    fn create_render_encoder_with_depth(
        &self,
        target: &RenderTargetHandle,
        depth_target: &RenderTargetHandle,
        clear_color: [f32; 4],
    ) -> RenderEncoder {
        match self.inner.graphics() {
            Some(ops) => ops.create_render_encoder_with_depth(target, depth_target, clear_color),
            None => self.missing_encoder("create_render_encoder_with_depth"),
        }
    }

    fn draw(
        &self,
        encoder: &mut RenderEncoder,
        pipeline: &PipelineHandle,
        vertex_buffer: &BufferHandle,
        vertex_count: u32,
    ) -> Result<(), ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.draw(encoder, pipeline, vertex_buffer, vertex_count),
            None => Err(self.unsupported("draw")),
        })
    }

    fn draw_ex(
        &self,
        encoder: &mut RenderEncoder,
        pipeline: &PipelineHandle,
        vertex_buffer: &BufferHandle,
        vertex_count: u32,
        vertex_constants: &[ConstantBinding<'_>],
    ) -> Result<(), ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.draw_ex(
                encoder,
                pipeline,
                vertex_buffer,
                vertex_count,
                vertex_constants,
            ),
            None => Err(self.unsupported("draw_ex")),
        })
    }

    fn set_pipeline(
        &self,
        encoder: &mut RenderEncoder,
        pipeline: &PipelineHandle,
    ) -> Result<(), ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.set_pipeline(encoder, pipeline),
            None => Err(self.unsupported("set_pipeline")),
        })
    }

    fn set_vertex_buffer(
        &self,
        encoder: &mut RenderEncoder,
        slot: u32,
        buffer: &BufferHandle,
        offset: u64,
        size: Option<u64>,
    ) -> Result<(), ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.set_vertex_buffer(encoder, slot, buffer, offset, size),
            None => Err(self.unsupported("set_vertex_buffer")),
        })
    }

    fn set_index_buffer(
        &self,
        encoder: &mut RenderEncoder,
        buffer: &BufferHandle,
        format: IndexFormat,
        offset: u64,
        size: Option<u64>,
    ) -> Result<(), ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.set_index_buffer(encoder, buffer, format, offset, size),
            None => Err(self.unsupported("set_index_buffer")),
        })
    }

    fn set_immediates(
        &self,
        encoder: &mut RenderEncoder,
        offset: u32,
        data: &[u8],
    ) -> Result<(), ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.set_immediates(encoder, offset, data),
            None => Err(self.unsupported("set_immediates")),
        })
    }

    fn set_viewport(
        &self,
        encoder: &mut RenderEncoder,
        viewport: Viewport,
    ) -> Result<(), ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.set_viewport(encoder, viewport),
            None => Err(self.unsupported("set_viewport")),
        })
    }

    fn set_scissor_rect(
        &self,
        encoder: &mut RenderEncoder,
        rect: ScissorRect,
    ) -> Result<(), ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.set_scissor_rect(encoder, rect),
            None => Err(self.unsupported("set_scissor_rect")),
        })
    }

    fn set_blend_constant(
        &self,
        encoder: &mut RenderEncoder,
        color: [f32; 4],
    ) -> Result<(), ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.set_blend_constant(encoder, color),
            None => Err(self.unsupported("set_blend_constant")),
        })
    }

    fn set_stencil_reference(
        &self,
        encoder: &mut RenderEncoder,
        reference: u32,
    ) -> Result<(), ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.set_stencil_reference(encoder, reference),
            None => Err(self.unsupported("set_stencil_reference")),
        })
    }

    fn draw_mesh_tasks(
        &self,
        encoder: &mut RenderEncoder,
        group_count: [u32; 3],
    ) -> Result<(), ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.draw_mesh_tasks(encoder, group_count),
            None => Err(self.unsupported("draw_mesh_tasks")),
        })
    }

    fn draw_mesh_tasks_indirect(
        &self,
        encoder: &mut RenderEncoder,
        indirect: &BufferHandle,
        indirect_offset: u64,
    ) -> Result<(), ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.draw_mesh_tasks_indirect(encoder, indirect, indirect_offset),
            None => Err(self.unsupported("draw_mesh_tasks_indirect")),
        })
    }

    fn multi_draw_mesh_tasks_indirect(
        &self,
        encoder: &mut RenderEncoder,
        indirect: &BufferHandle,
        indirect_offset: u64,
        count: u32,
    ) -> Result<(), ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => {
                ops.multi_draw_mesh_tasks_indirect(encoder, indirect, indirect_offset, count)
            }
            None => Err(self.unsupported("multi_draw_mesh_tasks_indirect")),
        })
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
        self.run(|d| match d.graphics() {
            Some(ops) => ops.multi_draw_mesh_tasks_indirect_count(
                encoder,
                indirect,
                indirect_offset,
                count_buffer,
                count_offset,
                max_count,
            ),
            None => Err(self.unsupported("multi_draw_mesh_tasks_indirect_count")),
        })
    }

    fn insert_debug_marker(
        &self,
        encoder: &mut RenderEncoder,
        label: &str,
    ) -> Result<(), ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.insert_debug_marker(encoder, label),
            None => Err(self.unsupported("insert_debug_marker")),
        })
    }

    fn push_debug_group(
        &self,
        encoder: &mut RenderEncoder,
        label: &str,
    ) -> Result<(), ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.push_debug_group(encoder, label),
            None => Err(self.unsupported("push_debug_group")),
        })
    }

    fn pop_debug_group(&self, encoder: &mut RenderEncoder) -> Result<(), ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.pop_debug_group(encoder),
            None => Err(self.unsupported("pop_debug_group")),
        })
    }

    fn write_timestamp(
        &self,
        encoder: &mut RenderEncoder,
        query_set: &QuerySetHandle,
        index: u32,
    ) -> Result<(), ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.write_timestamp(encoder, query_set, index),
            None => Err(self.unsupported("write_timestamp")),
        })
    }

    fn begin_pipeline_statistics_query(
        &self,
        encoder: &mut RenderEncoder,
        query_set: &QuerySetHandle,
        index: u32,
    ) -> Result<(), ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.begin_pipeline_statistics_query(encoder, query_set, index),
            None => Err(self.unsupported("begin_pipeline_statistics_query")),
        })
    }

    fn submit_render(
        &self,
        encoder: RenderEncoder,
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.submit_render(encoder, wait),
            None => Err(self.unsupported("submit_render")),
        })
    }

    fn copy_target_to_buffer(
        &self,
        encoder: &mut CommandEncoder,
        target: &RenderTargetHandle,
        dst: &BufferHandle,
        dst_offset: u64,
    ) -> Result<(), ContractError> {
        self.run(|d| match d.graphics() {
            Some(ops) => ops.copy_target_to_buffer(encoder, target, dst, dst_offset),
            None => Err(self.unsupported("copy_target_to_buffer")),
        })
    }
}
