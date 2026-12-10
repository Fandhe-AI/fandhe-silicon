//! 外部メモリと完了の合図を渡して描く 4 段を、試験用の device と呼び出しを記録する
//! `ExternalInterop` の実装で流す試験（TASK-991 の 1/4）。
//!
//! 確かめるのは呼び出しの順と値の受け渡しで、描画の結果ではない。機材には触れない。

#[path = "interop_cuda_to_vulkan_flow/flow.rs"]
mod flow;

use std::cell::RefCell;
use std::rc::Rc;

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::capability_requirement::Requirement;
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{CompletionState, ContractError};
use fandhe_silicon_core::execution::{
    BindingLayout, CommandEncoder, CommandQueue, ConstantBinding, ImportedSemaphoreHandle,
    PipelineHandle, PipelineInput, SubmitToken,
};
use fandhe_silicon_core::graphics::{
    DepthConfig, DepthFormat, GraphicsOps, IndexFormat, PixelFormat, RenderEncoder, ScissorRect,
    Viewport,
};
use fandhe_silicon_core::interop::{
    ExternalInterop, ExternalMemoryHandle, ExternalSemaphoreHandle,
};
use fandhe_silicon_core::memory::MemoryOps;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::query_set::QuerySetHandle;
use fandhe_silicon_core::render_target::RenderTargetHandle;
use fandhe_silicon_core::stub_device::StubDeviceProvider;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Exporter,
    Importer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Call {
    ExportMemory {
        side: Side,
        buffer_size: u64,
        buffer_usage: BufferUsage,
        returned: u64,
    },
    ImportMemory {
        side: Side,
        external: u64,
        byte_len: u64,
        usage: BufferUsage,
    },
    ExportSemaphore {
        side: Side,
        token: SubmitToken,
        returned: u64,
    },
    ImportSemaphore {
        side: Side,
        external: u64,
        returned: u64,
    },
}

impl Call {
    fn name(&self) -> &'static str {
        match self {
            Call::ExportMemory { .. } => "export_memory",
            Call::ImportMemory { .. } => "import_memory",
            Call::ExportSemaphore { .. } => "export_semaphore",
            Call::ImportSemaphore { .. } => "import_semaphore",
        }
    }

    fn side(&self) -> Side {
        match self {
            Call::ExportMemory { side, .. }
            | Call::ImportMemory { side, .. }
            | Call::ExportSemaphore { side, .. }
            | Call::ImportSemaphore { side, .. } => *side,
        }
    }
}

type Log = Rc<RefCell<Vec<Call>>>;

/// 受けた値を共有のログへ積む。`fail_on` に当たる操作は積んだ後に `Err` を返す。
struct RecordingInterop {
    side: Side,
    log: Log,
    base_id: u64,
    fail_on: Option<&'static str>,
}

impl RecordingInterop {
    fn new(side: Side, log: &Log, base_id: u64, fail_on: Option<&'static str>) -> Self {
        Self {
            side,
            log: Rc::clone(log),
            base_id,
            fail_on,
        }
    }

    fn check(&self, name: &'static str) -> Result<(), ContractError> {
        if self.fail_on == Some(name) {
            return Err(ContractError::InvalidArgument(format!(
                "{name} rejected by the test"
            )));
        }
        Ok(())
    }
}

impl ExternalInterop for RecordingInterop {
    fn export_memory(&self, buffer: &BufferHandle) -> Result<ExternalMemoryHandle, ContractError> {
        self.log.borrow_mut().push(Call::ExportMemory {
            side: self.side,
            buffer_size: buffer.size(),
            buffer_usage: buffer.usage(),
            returned: self.base_id,
        });
        self.check("export_memory")?;
        Ok(ExternalMemoryHandle::__backend_new(
            self.base_id,
            false,
            None,
        ))
    }

    fn import_memory(
        &self,
        external: ExternalMemoryHandle,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        self.log.borrow_mut().push(Call::ImportMemory {
            side: self.side,
            external: external.__backend_id(),
            byte_len,
            usage,
        });
        self.check("import_memory")?;
        Ok(BufferHandle::__backend_new(
            0,
            self.base_id,
            0,
            byte_len,
            usage,
        ))
    }

    fn export_semaphore(
        &self,
        token: SubmitToken,
    ) -> Result<ExternalSemaphoreHandle, ContractError> {
        self.log.borrow_mut().push(Call::ExportSemaphore {
            side: self.side,
            token,
            returned: self.base_id + 1,
        });
        self.check("export_semaphore")?;
        Ok(ExternalSemaphoreHandle::__backend_new(
            self.base_id + 1,
            false,
        ))
    }

    fn import_semaphore(
        &self,
        external: ExternalSemaphoreHandle,
    ) -> Result<ImportedSemaphoreHandle, ContractError> {
        self.log.borrow_mut().push(Call::ImportSemaphore {
            side: self.side,
            external: external.__backend_id(),
            returned: self.base_id + 1,
        });
        self.check("import_semaphore")?;
        Ok(ImportedSemaphoreHandle::__backend_new(self.base_id + 1))
    }
}

fn device(backend: BackendKind, profile: Profile) -> Box<dyn Device> {
    StubDeviceProvider::request(DeviceRequest {
        backend,
        profile,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("device")
}

/// `submit_render` の呼び出しごとの `wait` の中身（取り込んだ合図の識別子の並び）。
type Renders = Rc<RefCell<Vec<Vec<u64>>>>;

/// 描画側の device を包み、`submit_render` へ渡された `wait` を内側へ渡す前に記録する。
struct RecordingDevice {
    inner: Rc<dyn Device>,
    graphics: RecordingGraphics,
}

struct RecordingGraphics {
    inner: Rc<dyn Device>,
    renders: Renders,
}

impl RecordingGraphics {
    fn g(&self) -> &dyn GraphicsOps {
        self.inner.graphics().expect("graphics")
    }
}

impl Capabilities for RecordingDevice {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.inner.query(feature)
    }
    fn limits(&self) -> &LimitsTable {
        self.inner.limits()
    }
}

impl Device for RecordingDevice {
    fn backend(&self) -> BackendKind {
        self.inner.backend()
    }
    fn ownership(&self) -> &DeviceOwnership {
        self.inner.ownership()
    }
    fn generation(&self) -> u64 {
        self.inner.generation()
    }
    fn memory(&self) -> &dyn MemoryOps {
        self.inner.memory()
    }
    fn queue(&self) -> &dyn CommandQueue {
        self.inner.queue()
    }
    fn diagnostics(&self) -> DeviceDiagnostics {
        self.inner.diagnostics()
    }
    fn graphics(&self) -> Option<&dyn GraphicsOps> {
        Some(&self.graphics)
    }
}

impl GraphicsOps for RecordingGraphics {
    fn create_render_pipeline(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        self.g().create_render_pipeline(vs, fs, layout)
    }
    fn create_render_pipeline_with_depth(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        layout: &BindingLayout,
        depth_format: DepthFormat,
    ) -> Result<PipelineHandle, ContractError> {
        self.g()
            .create_render_pipeline_with_depth(vs, fs, layout, depth_format)
    }
    fn create_render_pipeline_with_requirements(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        layout: &BindingLayout,
        requirements: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        self.g()
            .create_render_pipeline_with_requirements(vs, fs, layout, requirements)
    }
    fn create_render_pipeline_with_depth_and_requirements(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        layout: &BindingLayout,
        depth_format: DepthFormat,
        requirements: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        self.g().create_render_pipeline_with_depth_and_requirements(
            vs,
            fs,
            layout,
            depth_format,
            requirements,
        )
    }
    fn create_offscreen_target(
        &self,
        width: u32,
        height: u32,
        format: PixelFormat,
    ) -> Result<RenderTargetHandle, ContractError> {
        self.g().create_offscreen_target(width, height, format)
    }
    fn create_offscreen_target_with_depth(
        &self,
        width: u32,
        height: u32,
        color_format: PixelFormat,
        depth: DepthConfig,
    ) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> {
        self.g()
            .create_offscreen_target_with_depth(width, height, color_format, depth)
    }
    fn destroy_offscreen_target(&self, target: RenderTargetHandle) {
        self.g().destroy_offscreen_target(target)
    }
    fn create_render_encoder(&self, target: &RenderTargetHandle) -> RenderEncoder {
        self.g().create_render_encoder(target)
    }
    fn create_render_encoder_with_depth(
        &self,
        target: &RenderTargetHandle,
        depth_target: &RenderTargetHandle,
        clear_color: [f32; 4],
    ) -> RenderEncoder {
        self.g()
            .create_render_encoder_with_depth(target, depth_target, clear_color)
    }
    fn draw(
        &self,
        encoder: &mut RenderEncoder,
        pipeline: &PipelineHandle,
        vertex_buffer: &BufferHandle,
        vertex_count: u32,
    ) -> Result<(), ContractError> {
        self.g()
            .draw(encoder, pipeline, vertex_buffer, vertex_count)
    }
    fn draw_ex(
        &self,
        encoder: &mut RenderEncoder,
        pipeline: &PipelineHandle,
        vertex_buffer: &BufferHandle,
        vertex_count: u32,
        vertex_constants: &[ConstantBinding<'_>],
    ) -> Result<(), ContractError> {
        self.g().draw_ex(
            encoder,
            pipeline,
            vertex_buffer,
            vertex_count,
            vertex_constants,
        )
    }
    fn set_pipeline(
        &self,
        encoder: &mut RenderEncoder,
        pipeline: &PipelineHandle,
    ) -> Result<(), ContractError> {
        self.g().set_pipeline(encoder, pipeline)
    }
    fn set_vertex_buffer(
        &self,
        encoder: &mut RenderEncoder,
        slot: u32,
        buffer: &BufferHandle,
        offset: u64,
        size: Option<u64>,
    ) -> Result<(), ContractError> {
        self.g()
            .set_vertex_buffer(encoder, slot, buffer, offset, size)
    }
    fn set_index_buffer(
        &self,
        encoder: &mut RenderEncoder,
        buffer: &BufferHandle,
        format: IndexFormat,
        offset: u64,
        size: Option<u64>,
    ) -> Result<(), ContractError> {
        self.g()
            .set_index_buffer(encoder, buffer, format, offset, size)
    }
    fn set_immediates(
        &self,
        encoder: &mut RenderEncoder,
        offset: u32,
        data: &[u8],
    ) -> Result<(), ContractError> {
        self.g().set_immediates(encoder, offset, data)
    }
    fn set_viewport(
        &self,
        encoder: &mut RenderEncoder,
        viewport: Viewport,
    ) -> Result<(), ContractError> {
        self.g().set_viewport(encoder, viewport)
    }
    fn set_scissor_rect(
        &self,
        encoder: &mut RenderEncoder,
        rect: ScissorRect,
    ) -> Result<(), ContractError> {
        self.g().set_scissor_rect(encoder, rect)
    }
    fn set_blend_constant(
        &self,
        encoder: &mut RenderEncoder,
        color: [f32; 4],
    ) -> Result<(), ContractError> {
        self.g().set_blend_constant(encoder, color)
    }
    fn set_stencil_reference(
        &self,
        encoder: &mut RenderEncoder,
        reference: u32,
    ) -> Result<(), ContractError> {
        self.g().set_stencil_reference(encoder, reference)
    }
    fn draw_mesh_tasks(
        &self,
        encoder: &mut RenderEncoder,
        group_count: [u32; 3],
    ) -> Result<(), ContractError> {
        self.g().draw_mesh_tasks(encoder, group_count)
    }
    fn draw_mesh_tasks_indirect(
        &self,
        encoder: &mut RenderEncoder,
        indirect: &BufferHandle,
        indirect_offset: u64,
    ) -> Result<(), ContractError> {
        self.g()
            .draw_mesh_tasks_indirect(encoder, indirect, indirect_offset)
    }
    fn multi_draw_mesh_tasks_indirect(
        &self,
        encoder: &mut RenderEncoder,
        indirect: &BufferHandle,
        indirect_offset: u64,
        count: u32,
    ) -> Result<(), ContractError> {
        self.g()
            .multi_draw_mesh_tasks_indirect(encoder, indirect, indirect_offset, count)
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
        self.g().multi_draw_mesh_tasks_indirect_count(
            encoder,
            indirect,
            indirect_offset,
            count_buffer,
            count_offset,
            max_count,
        )
    }
    fn insert_debug_marker(
        &self,
        encoder: &mut RenderEncoder,
        label: &str,
    ) -> Result<(), ContractError> {
        self.g().insert_debug_marker(encoder, label)
    }
    fn push_debug_group(
        &self,
        encoder: &mut RenderEncoder,
        label: &str,
    ) -> Result<(), ContractError> {
        self.g().push_debug_group(encoder, label)
    }
    fn pop_debug_group(&self, encoder: &mut RenderEncoder) -> Result<(), ContractError> {
        self.g().pop_debug_group(encoder)
    }
    fn write_timestamp(
        &self,
        encoder: &mut RenderEncoder,
        query_set: &QuerySetHandle,
        index: u32,
    ) -> Result<(), ContractError> {
        self.g().write_timestamp(encoder, query_set, index)
    }
    fn begin_pipeline_statistics_query(
        &self,
        encoder: &mut RenderEncoder,
        query_set: &QuerySetHandle,
        index: u32,
    ) -> Result<(), ContractError> {
        self.g()
            .begin_pipeline_statistics_query(encoder, query_set, index)
    }
    fn submit_render(
        &self,
        encoder: RenderEncoder,
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.renders.borrow_mut().push(
            wait.iter()
                .map(ImportedSemaphoreHandle::__backend_id)
                .collect(),
        );
        self.g().submit_render(encoder, wait)
    }
    fn copy_target_to_buffer(
        &self,
        encoder: &mut CommandEncoder,
        target: &RenderTargetHandle,
        dst: &BufferHandle,
        dst_offset: u64,
    ) -> Result<(), ContractError> {
        self.g()
            .copy_target_to_buffer(encoder, target, dst, dst_offset)
    }
}

fn devices() -> (Box<dyn Device>, RecordingDevice, Renders) {
    let renders: Renders = Rc::default();
    let inner: Rc<dyn Device> = Rc::from(device(BackendKind::Vulkan, Profile::Graphics));
    let consumer = RecordingDevice {
        inner: Rc::clone(&inner),
        graphics: RecordingGraphics {
            inner,
            renders: Rc::clone(&renders),
        },
    };
    (
        device(BackendKind::Cuda, Profile::ComputeOnly),
        consumer,
        renders,
    )
}

fn names(log: &Log) -> Vec<&'static str> {
    log.borrow().iter().map(Call::name).collect()
}

fn pair(
    log: &Log,
    exporter_fail: Option<&'static str>,
    importer_fail: Option<&'static str>,
) -> (RecordingInterop, RecordingInterop) {
    (
        RecordingInterop::new(Side::Exporter, log, 100, exporter_fail),
        RecordingInterop::new(Side::Importer, log, 200, importer_fail),
    )
}

// 4 つの操作が 1 回ずつ、書き出し側と取り込み側を交互に、この順で呼ばれる。
#[test]
fn the_four_stages_call_the_contract_operations_in_order() {
    let (p, c, _) = devices();
    let log: Log = Rc::default();
    let (ex, im) = pair(&log, None, None);
    flow::share_and_draw_frame(&*p, &c, &ex, &im).expect("flow");
    assert_eq!(
        names(&log),
        [
            "export_memory",
            "import_memory",
            "export_semaphore",
            "import_semaphore"
        ]
    );
    let sides: Vec<Side> = log.borrow().iter().map(Call::side).collect();
    assert_eq!(
        sides,
        [
            Side::Exporter,
            Side::Importer,
            Side::Exporter,
            Side::Importer
        ]
    );
}

// 書き出した値がそのまま取り込みへ渡り、取り込んだ buffer は元の大きさと取り込みの用途を持つ。
#[test]
fn the_imported_values_are_the_exported_values() {
    let (p, c, _) = devices();
    let log: Log = Rc::default();
    let (ex, im) = pair(&log, None, None);
    let out = flow::share_and_draw_frame(&*p, &c, &ex, &im).expect("flow");
    let calls = log.borrow().clone();
    assert_eq!(
        calls[0],
        Call::ExportMemory {
            side: Side::Exporter,
            buffer_size: 48,
            buffer_usage: BufferUsage::STORAGE | BufferUsage::EXPORTABLE,
            returned: 100,
        }
    );
    assert_eq!(
        calls[1],
        Call::ImportMemory {
            side: Side::Importer,
            external: 100,
            byte_len: 48,
            usage: BufferUsage::VERTEX,
        }
    );
    assert_eq!(
        calls[2],
        Call::ExportSemaphore {
            side: Side::Exporter,
            token: out.compute_token,
            returned: 101,
        }
    );
    assert_eq!(
        calls[3],
        Call::ImportSemaphore {
            side: Side::Importer,
            external: 101,
            returned: 201,
        }
    );
    assert_eq!(out.compute_token.sequence, 1);
    assert_eq!(out.compute_token.generation, p.generation());
    assert_eq!(out.vertices.size(), 48);
    assert_eq!(out.imported.size(), 48);
    assert_eq!(out.imported.usage(), BufferUsage::VERTEX);
}

// 取り込んだ合図は描画の投入の待ちとして届く。試験用の device は待ちつきの投入を拒み、空の待ちなら通す。
#[test]
fn the_imported_semaphore_reaches_submit_render_as_a_wait() {
    let (p, c, renders) = devices();
    let log: Log = Rc::default();
    let (ex, im) = pair(&log, None, None);
    let out = flow::share_and_draw_frame(&*p, &c, &ex, &im).expect("flow");
    // 待ちとして届いたのは取り込んだ合図 201 だけで、1 回の投入に 1 つ。
    assert_eq!(*renders.borrow(), [vec![201u64]]);
    assert!(matches!(
        out.draw.draw,
        Err(ContractError::Unsupported { op: "draw", .. })
    ));
    assert!(matches!(
        out.draw.submit,
        Err(ContractError::Unsupported {
            op: "submit_render(wait)",
            ..
        })
    ));
    let again = flow::draw_with(&c, &out.imported, &[]).expect("draw_with");
    assert_eq!(*renders.borrow(), [vec![201u64], vec![]]);
    let token = again.submit.expect("submit without wait");
    assert_eq!(c.queue().poll(token), CompletionState::Complete);
}

// 取り込みが失敗したら、合図の段も描画の投入も呼ばれない。
#[test]
fn an_import_failure_stops_before_the_semaphore_stage() {
    let (p, c, renders) = devices();
    let log: Log = Rc::default();
    let (ex, im) = pair(&log, None, Some("import_memory"));
    let r = flow::share_and_draw_frame(&*p, &c, &ex, &im);
    assert!(matches!(r, Err(ContractError::InvalidArgument(_))));
    assert_eq!(names(&log), ["export_memory", "import_memory"]);
    assert!(
        renders.borrow().is_empty(),
        "submit_render must not be called"
    );
}

// 合図の書き出しが失敗したら、合図の取り込みも描画の投入も呼ばれない。
#[test]
fn a_semaphore_export_failure_does_not_import_or_submit() {
    let (p, c, renders) = devices();
    let log: Log = Rc::default();
    let (ex, im) = pair(&log, Some("export_semaphore"), None);
    let r = flow::share_and_draw_frame(&*p, &c, &ex, &im);
    assert!(r.is_err());
    assert_eq!(
        names(&log),
        ["export_memory", "import_memory", "export_semaphore"]
    );
    assert!(
        renders.borrow().is_empty(),
        "submit_render must not be called"
    );
}
