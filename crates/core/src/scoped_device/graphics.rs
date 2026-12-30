//! `ScopedDevice` の描画の操作（TASK-140 のポインタ）。
//!
//! 各操作は中の device の `graphics()` から同じ名前の method を引き、1 回だけ呼ぶ。`Result` を返す操作は `run` を通り、
//! 中の口が無くなっていれば `Unsupported` を返す。記録先を作る 2 操作は、口が無ければ拒否つきの記録先を返す。
//! `destroy_offscreen_target` は口が無ければ何もしない。呼び出し元は `Device::graphics` が返す包み。

use super::ScopedDevice;
use crate::binding::BindGroup;
use crate::capability_requirement::Requirement;
use crate::device_trace::Fields;
use crate::error::ContractError;
use crate::execution::{
    BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle,
    PipelineInput, SubmitToken,
};
use crate::feature_key::FEATURE_TIMESTAMP_QUERY_INSIDE_PASSES;
use crate::graphics::{
    DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat,
    RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport,
};
use crate::memory::BufferHandle;
use crate::query_set::QuerySetHandle;
use crate::render_target::RenderTargetHandle;

impl ScopedDevice {
    /// 口が無いときに返す、拒否つきの記録先。device の識別子は 0 にする。
    fn missing_encoder(&self, op: &'static str) -> RenderEncoder {
        RenderEncoder::__backend_new_rejected(self.inner.generation(), 0, 0, self.unsupported(op))
    }

    /// 記録先を作る操作の 1 行を書く。拒否つきの記録先なら、その値の名前を書く。
    fn record_encoder(&self, op: &'static str, encoder: &RenderEncoder, targets: Option<Fields>) {
        let fields = targets.map(|mut fields| {
            fields.push(("id", encoder.__backend_id()));
            fields
        });
        let result = encoder.__backend_rejected().map_or(Ok(()), Err);
        self.record(op, result, fields);
    }
}

impl GraphicsOps for ScopedDevice {
    fn create_render_pipeline(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        let fields = self.fields(|| vec![("slots", layout.slots.len() as u64)]);
        self.run(
            "graphics.create_render_pipeline",
            fields,
            |d| {
                self.gate_input("create_render_pipeline", &vs)?;
                self.gate_input("create_render_pipeline", &fs)?;
                match d.graphics() {
                    Some(ops) => ops.create_render_pipeline(vs, fs, layout),
                    None => Err(self.unsupported("create_render_pipeline")),
                }
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn create_render_pipeline_with_depth(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        layout: &BindingLayout,
        depth_format: DepthFormat,
    ) -> Result<PipelineHandle, ContractError> {
        let fields = self.fields(|| vec![("slots", layout.slots.len() as u64)]);
        self.run(
            "graphics.create_render_pipeline_with_depth",
            fields,
            |d| {
                self.gate_input("create_render_pipeline_with_depth", &vs)?;
                self.gate_input("create_render_pipeline_with_depth", &fs)?;
                match d.graphics() {
                    Some(ops) => {
                        ops.create_render_pipeline_with_depth(vs, fs, layout, depth_format)
                    }
                    None => Err(self.unsupported("create_render_pipeline_with_depth")),
                }
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn create_render_pipeline_with_requirements(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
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
            "graphics.create_render_pipeline_with_requirements",
            fields,
            |d| {
                self.gate_input("create_render_pipeline_with_requirements", &vs)?;
                self.gate_input("create_render_pipeline_with_requirements", &fs)?;
                match d.graphics() {
                    Some(ops) => {
                        ops.create_render_pipeline_with_requirements(vs, fs, layout, requirements)
                    }
                    None => Err(self.unsupported("create_render_pipeline_with_requirements")),
                }
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn create_render_pipeline_with_depth_and_requirements(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        layout: &BindingLayout,
        depth_format: DepthFormat,
        requirements: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        let fields = self.fields(|| {
            vec![
                ("slots", layout.slots.len() as u64),
                ("requirements", requirements.len() as u64),
            ]
        });
        self.run(
            "graphics.create_render_pipeline_with_depth_and_requirements",
            fields,
            |d| {
                self.gate_input("create_render_pipeline_with_depth_and_requirements", &vs)?;
                self.gate_input("create_render_pipeline_with_depth_and_requirements", &fs)?;
                match d.graphics() {
                    Some(ops) => ops.create_render_pipeline_with_depth_and_requirements(
                        vs,
                        fs,
                        layout,
                        depth_format,
                        requirements,
                    ),
                    None => {
                        Err(self.unsupported("create_render_pipeline_with_depth_and_requirements"))
                    }
                }
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn create_render_pipeline_with_descriptor(
        &self,
        desc: &RenderPipelineDescriptor<'_>,
    ) -> Result<PipelineHandle, ContractError> {
        let fields = self.fields(|| {
            vec![
                ("vertex_buffers", desc.vertex.buffers.len() as u64),
                ("targets", desc.color_targets().len() as u64),
            ]
        });
        self.run(
            "graphics.create_render_pipeline_with_descriptor",
            fields,
            |d| {
                self.gate_module(
                    "create_render_pipeline_with_descriptor",
                    &desc.vertex.module,
                )?;
                if let Some(fragment) = &desc.fragment {
                    self.gate_module("create_render_pipeline_with_descriptor", &fragment.module)?;
                }
                match d.graphics() {
                    Some(ops) => ops.create_render_pipeline_with_descriptor(desc),
                    None => Err(self.unsupported("create_render_pipeline_with_descriptor")),
                }
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn render_pipeline_binding_layout(
        &self,
        pipeline: &PipelineHandle,
    ) -> Result<BindingLayout, ContractError> {
        let fields = self.fields(|| vec![("pipeline", pipeline.__backend_id())]);
        self.run(
            "graphics.render_pipeline_binding_layout",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.render_pipeline_binding_layout(pipeline),
                None => Err(self.unsupported("render_pipeline_binding_layout")),
            },
            |v| vec![("slots", v.slots.len() as u64)],
        )
    }

    fn create_offscreen_target(
        &self,
        width: u32,
        height: u32,
        format: PixelFormat,
    ) -> Result<RenderTargetHandle, ContractError> {
        let fields =
            self.fields(|| vec![("width", u64::from(width)), ("height", u64::from(height))]);
        self.run(
            "graphics.create_offscreen_target",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.create_offscreen_target(width, height, format),
                None => Err(self.unsupported("create_offscreen_target")),
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn create_offscreen_target_with_depth(
        &self,
        width: u32,
        height: u32,
        color_format: PixelFormat,
        depth: DepthConfig,
    ) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> {
        let fields =
            self.fields(|| vec![("width", u64::from(width)), ("height", u64::from(height))]);
        self.run(
            "graphics.create_offscreen_target_with_depth",
            fields,
            |d| match d.graphics() {
                Some(ops) => {
                    ops.create_offscreen_target_with_depth(width, height, color_format, depth)
                }
                None => Err(self.unsupported("create_offscreen_target_with_depth")),
            },
            |v| vec![("id", v.0.__backend_id()), ("depth_id", v.1.__backend_id())],
        )
    }

    fn destroy_offscreen_target(&self, target: RenderTargetHandle) {
        if let Some(ops) = self.inner.graphics() {
            let fields = self.fields(|| vec![("target", target.__backend_id())]);
            ops.destroy_offscreen_target(target);
            self.record("graphics.destroy_offscreen_target", Ok(()), fields);
        }
    }

    fn create_render_encoder(&self, target: &RenderTargetHandle) -> RenderEncoder {
        let encoder = match self.inner.graphics() {
            Some(ops) => ops.create_render_encoder(target),
            None => self.missing_encoder("create_render_encoder"),
        };
        let fields = self.fields(|| vec![("target", target.__backend_id())]);
        self.record_encoder("graphics.create_render_encoder", &encoder, fields);
        encoder
    }

    fn create_render_encoder_with_depth(
        &self,
        target: &RenderTargetHandle,
        depth_target: &RenderTargetHandle,
        clear_color: [f32; 4],
    ) -> RenderEncoder {
        let encoder = match self.inner.graphics() {
            Some(ops) => ops.create_render_encoder_with_depth(target, depth_target, clear_color),
            None => self.missing_encoder("create_render_encoder_with_depth"),
        };
        let fields = self.fields(|| {
            vec![
                ("target", target.__backend_id()),
                ("depth_target", depth_target.__backend_id()),
            ]
        });
        self.record_encoder(
            "graphics.create_render_encoder_with_depth",
            &encoder,
            fields,
        );
        encoder
    }

    fn draw(
        &self,
        encoder: &mut RenderEncoder,
        pipeline: &PipelineHandle,
        vertex_buffer: &BufferHandle,
        vertex_count: u32,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            vec![
                ("encoder", encoder.__backend_id()),
                ("pipeline", pipeline.__backend_id()),
                ("vertex_buffer", vertex_buffer.__backend_id()),
                ("vertices", u64::from(vertex_count)),
            ]
        });
        self.run(
            "graphics.draw",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.draw(encoder, pipeline, vertex_buffer, vertex_count),
                None => Err(self.unsupported("draw")),
            },
            |_| Vec::new(),
        )
    }

    fn draw_ex(
        &self,
        encoder: &mut RenderEncoder,
        pipeline: &PipelineHandle,
        vertex_buffer: &BufferHandle,
        vertex_count: u32,
        vertex_constants: &[ConstantBinding<'_>],
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            vec![
                ("encoder", encoder.__backend_id()),
                ("pipeline", pipeline.__backend_id()),
                ("vertex_buffer", vertex_buffer.__backend_id()),
                ("vertices", u64::from(vertex_count)),
                ("constants", vertex_constants.len() as u64),
            ]
        });
        self.run(
            "graphics.draw_ex",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.draw_ex(
                    encoder,
                    pipeline,
                    vertex_buffer,
                    vertex_count,
                    vertex_constants,
                ),
                None => Err(self.unsupported("draw_ex")),
            },
            |_| Vec::new(),
        )
    }

    fn set_pipeline(
        &self,
        encoder: &mut RenderEncoder,
        pipeline: &PipelineHandle,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            vec![
                ("encoder", encoder.__backend_id()),
                ("pipeline", pipeline.__backend_id()),
            ]
        });
        self.run(
            "graphics.set_pipeline",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.set_pipeline(encoder, pipeline),
                None => Err(self.unsupported("set_pipeline")),
            },
            |_| Vec::new(),
        )
    }

    fn set_vertex_buffer(
        &self,
        encoder: &mut RenderEncoder,
        slot: u32,
        buffer: &BufferHandle,
        offset: u64,
        size: Option<u64>,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            let mut fields = vec![
                ("encoder", encoder.__backend_id()),
                ("slot", u64::from(slot)),
                ("buffer", buffer.__backend_id()),
                ("offset", offset),
            ];
            fields.extend(size.map(|v| ("bytes", v)));
            fields
        });
        self.run(
            "graphics.set_vertex_buffer",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.set_vertex_buffer(encoder, slot, buffer, offset, size),
                None => Err(self.unsupported("set_vertex_buffer")),
            },
            |_| Vec::new(),
        )
    }

    fn set_index_buffer(
        &self,
        encoder: &mut RenderEncoder,
        buffer: &BufferHandle,
        format: IndexFormat,
        offset: u64,
        size: Option<u64>,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            let mut fields = vec![
                ("encoder", encoder.__backend_id()),
                ("buffer", buffer.__backend_id()),
                ("offset", offset),
            ];
            fields.extend(size.map(|v| ("bytes", v)));
            fields
        });
        self.run(
            "graphics.set_index_buffer",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.set_index_buffer(encoder, buffer, format, offset, size),
                None => Err(self.unsupported("set_index_buffer")),
            },
            |_| Vec::new(),
        )
    }

    fn set_immediates(
        &self,
        encoder: &mut RenderEncoder,
        offset: u32,
        data: &[u8],
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            vec![
                ("encoder", encoder.__backend_id()),
                ("offset", u64::from(offset)),
                ("bytes", data.len() as u64),
            ]
        });
        self.run(
            "graphics.set_immediates",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.set_immediates(encoder, offset, data),
                None => Err(self.unsupported("set_immediates")),
            },
            |_| Vec::new(),
        )
    }

    fn set_bind_group(
        &self,
        encoder: &mut RenderEncoder,
        index: u32,
        group: &BindGroup<'_>,
        dynamic_offsets: &[u32],
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            vec![
                ("encoder", encoder.__backend_id()),
                ("index", u64::from(index)),
                ("entries", group.entries().len() as u64),
                ("dynamic_offsets", dynamic_offsets.len() as u64),
            ]
        });
        self.run(
            "graphics.set_bind_group",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.set_bind_group(encoder, index, group, dynamic_offsets),
                None => Err(self.unsupported("set_bind_group")),
            },
            |_| Vec::new(),
        )
    }

    fn set_viewport(
        &self,
        encoder: &mut RenderEncoder,
        viewport: Viewport,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| vec![("encoder", encoder.__backend_id())]);
        self.run(
            "graphics.set_viewport",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.set_viewport(encoder, viewport),
                None => Err(self.unsupported("set_viewport")),
            },
            |_| Vec::new(),
        )
    }

    fn set_scissor_rect(
        &self,
        encoder: &mut RenderEncoder,
        rect: ScissorRect,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            vec![
                ("encoder", encoder.__backend_id()),
                ("x", u64::from(rect.x)),
                ("y", u64::from(rect.y)),
                ("width", u64::from(rect.width)),
                ("height", u64::from(rect.height)),
            ]
        });
        self.run(
            "graphics.set_scissor_rect",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.set_scissor_rect(encoder, rect),
                None => Err(self.unsupported("set_scissor_rect")),
            },
            |_| Vec::new(),
        )
    }

    fn set_blend_constant(
        &self,
        encoder: &mut RenderEncoder,
        color: [f32; 4],
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| vec![("encoder", encoder.__backend_id())]);
        self.run(
            "graphics.set_blend_constant",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.set_blend_constant(encoder, color),
                None => Err(self.unsupported("set_blend_constant")),
            },
            |_| Vec::new(),
        )
    }

    fn set_stencil_reference(
        &self,
        encoder: &mut RenderEncoder,
        reference: u32,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            vec![
                ("encoder", encoder.__backend_id()),
                ("reference", u64::from(reference)),
            ]
        });
        self.run(
            "graphics.set_stencil_reference",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.set_stencil_reference(encoder, reference),
                None => Err(self.unsupported("set_stencil_reference")),
            },
            |_| Vec::new(),
        )
    }

    fn draw_range(
        &self,
        encoder: &mut RenderEncoder,
        range: DrawRange,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            vec![
                ("encoder", encoder.__backend_id()),
                ("first_vertex", u64::from(range.first_vertex)),
                ("vertices", u64::from(range.vertex_count)),
                ("first_instance", u64::from(range.first_instance)),
                ("instances", u64::from(range.instance_count)),
            ]
        });
        self.run(
            "graphics.draw_range",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.draw_range(encoder, range),
                None => Err(self.unsupported("draw_range")),
            },
            |_| Vec::new(),
        )
    }

    fn draw_indexed(
        &self,
        encoder: &mut RenderEncoder,
        range: IndexedDrawRange,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            // `base_vertex` は符号つきで、符号なしの欄に読み替えると別の数になるので書かない。
            vec![
                ("encoder", encoder.__backend_id()),
                ("first_index", u64::from(range.first_index)),
                ("indices", u64::from(range.index_count)),
                ("first_instance", u64::from(range.first_instance)),
                ("instances", u64::from(range.instance_count)),
            ]
        });
        self.run(
            "graphics.draw_indexed",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.draw_indexed(encoder, range),
                None => Err(self.unsupported("draw_indexed")),
            },
            |_| Vec::new(),
        )
    }

    fn draw_mesh_tasks(
        &self,
        encoder: &mut RenderEncoder,
        group_count: [u32; 3],
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            vec![
                ("encoder", encoder.__backend_id()),
                ("x", u64::from(group_count[0])),
                ("y", u64::from(group_count[1])),
                ("z", u64::from(group_count[2])),
            ]
        });
        self.run(
            "graphics.draw_mesh_tasks",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.draw_mesh_tasks(encoder, group_count),
                None => Err(self.unsupported("draw_mesh_tasks")),
            },
            |_| Vec::new(),
        )
    }

    fn draw_mesh_tasks_indirect(
        &self,
        encoder: &mut RenderEncoder,
        indirect: &BufferHandle,
        indirect_offset: u64,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            vec![
                ("encoder", encoder.__backend_id()),
                ("indirect", indirect.__backend_id()),
                ("offset", indirect_offset),
            ]
        });
        self.run(
            "graphics.draw_mesh_tasks_indirect",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.draw_mesh_tasks_indirect(encoder, indirect, indirect_offset),
                None => Err(self.unsupported("draw_mesh_tasks_indirect")),
            },
            |_| Vec::new(),
        )
    }

    fn multi_draw_mesh_tasks_indirect(
        &self,
        encoder: &mut RenderEncoder,
        indirect: &BufferHandle,
        indirect_offset: u64,
        count: u32,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            vec![
                ("encoder", encoder.__backend_id()),
                ("indirect", indirect.__backend_id()),
                ("offset", indirect_offset),
                ("count", u64::from(count)),
            ]
        });
        self.run(
            "graphics.multi_draw_mesh_tasks_indirect",
            fields,
            |d| match d.graphics() {
                Some(ops) => {
                    ops.multi_draw_mesh_tasks_indirect(encoder, indirect, indirect_offset, count)
                }
                None => Err(self.unsupported("multi_draw_mesh_tasks_indirect")),
            },
            |_| Vec::new(),
        )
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
        let fields = self.fields(|| {
            vec![
                ("encoder", encoder.__backend_id()),
                ("indirect", indirect.__backend_id()),
                ("offset", indirect_offset),
                ("count_buffer", count_buffer.__backend_id()),
                ("count_offset", count_offset),
                ("max_count", u64::from(max_count)),
            ]
        });
        self.run(
            "graphics.multi_draw_mesh_tasks_indirect_count",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.multi_draw_mesh_tasks_indirect_count(
                    encoder,
                    indirect,
                    indirect_offset,
                    count_buffer,
                    count_offset,
                    max_count,
                ),
                None => Err(self.unsupported("multi_draw_mesh_tasks_indirect_count")),
            },
            |_| Vec::new(),
        )
    }

    fn insert_debug_marker(
        &self,
        encoder: &mut RenderEncoder,
        label: &str,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| vec![("encoder", encoder.__backend_id())]);
        self.run(
            "graphics.insert_debug_marker",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.insert_debug_marker(encoder, label),
                None => Err(self.unsupported("insert_debug_marker")),
            },
            |_| Vec::new(),
        )
    }

    fn push_debug_group(
        &self,
        encoder: &mut RenderEncoder,
        label: &str,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| vec![("encoder", encoder.__backend_id())]);
        self.run(
            "graphics.push_debug_group",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.push_debug_group(encoder, label),
                None => Err(self.unsupported("push_debug_group")),
            },
            |_| Vec::new(),
        )
    }

    fn pop_debug_group(&self, encoder: &mut RenderEncoder) -> Result<(), ContractError> {
        let fields = self.fields(|| vec![("encoder", encoder.__backend_id())]);
        self.run(
            "graphics.pop_debug_group",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.pop_debug_group(encoder),
                None => Err(self.unsupported("pop_debug_group")),
            },
            |_| Vec::new(),
        )
    }

    fn write_timestamp(
        &self,
        encoder: &mut RenderEncoder,
        query_set: &QuerySetHandle,
        index: u32,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            vec![
                ("encoder", encoder.__backend_id()),
                ("query_set", query_set.__backend_id()),
                ("index", u64::from(index)),
            ]
        });
        self.run(
            "graphics.write_timestamp",
            fields,
            |d| {
                self.gate("write_timestamp", FEATURE_TIMESTAMP_QUERY_INSIDE_PASSES)?;
                match d.graphics() {
                    Some(ops) => ops.write_timestamp(encoder, query_set, index),
                    None => Err(self.unsupported("write_timestamp")),
                }
            },
            |_| Vec::new(),
        )
    }

    fn begin_pipeline_statistics_query(
        &self,
        encoder: &mut RenderEncoder,
        query_set: &QuerySetHandle,
        index: u32,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            vec![
                ("encoder", encoder.__backend_id()),
                ("query_set", query_set.__backend_id()),
                ("index", u64::from(index)),
            ]
        });
        self.run(
            "graphics.begin_pipeline_statistics_query",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.begin_pipeline_statistics_query(encoder, query_set, index),
                None => Err(self.unsupported("begin_pipeline_statistics_query")),
            },
            |_| Vec::new(),
        )
    }

    fn submit_render(
        &self,
        encoder: RenderEncoder,
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        let fields = self.fields(|| {
            let mut fields = vec![("encoder", encoder.__backend_id())];
            fields.extend(wait.iter().map(|s| ("wait", s.__backend_id())));
            fields
        });
        self.run(
            "graphics.submit_render",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.submit_render(encoder, wait),
                None => Err(self.unsupported("submit_render")),
            },
            |v| vec![("sequence", v.sequence)],
        )
    }

    fn copy_target_to_buffer(
        &self,
        encoder: &mut CommandEncoder,
        target: &RenderTargetHandle,
        dst: &BufferHandle,
        dst_offset: u64,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            vec![
                ("encoder", encoder.__backend_id()),
                ("target", target.__backend_id()),
                ("dst", dst.__backend_id()),
                ("offset", dst_offset),
            ]
        });
        self.run(
            "graphics.copy_target_to_buffer",
            fields,
            |d| match d.graphics() {
                Some(ops) => ops.copy_target_to_buffer(encoder, target, dst, dst_offset),
                None => Err(self.unsupported("copy_target_to_buffer")),
            },
            |_| Vec::new(),
        )
    }
}
