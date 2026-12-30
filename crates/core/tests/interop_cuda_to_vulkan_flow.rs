//! 外部メモリと完了の合図を渡して描く 4 段を、試験用の device と呼び出しを記録する
//! `ExternalInterop` の実装で流す試験（TASK-991 の 1/4）。
//!
//! 確かめるのは呼び出しの順と値の受け渡しで、描画の結果ではない。機材には触れない。

#[path = "interop_cuda_to_vulkan_flow/flow.rs"]
mod flow;

use std::cell::RefCell;
use std::rc::Rc;

use fandhe_silicon_core::binding::BindGroup;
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
    DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat,
    RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport,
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
    fn errors(&self) -> &fandhe_silicon_core::error_scope::ErrorRouter {
        self.inner.errors()
    }

    fn internal_counters(&self) -> fandhe_silicon_core::allocator_report::InternalCounters {
        self.inner.internal_counters()
    }

    fn allocator_report(&self) -> fandhe_silicon_core::allocator_report::AllocatorReport {
        self.inner.allocator_report()
    }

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
    fn create_render_pipeline_with_descriptor(
        &self,
        desc: &RenderPipelineDescriptor<'_>,
    ) -> Result<PipelineHandle, ContractError> {
        self.g().create_render_pipeline_with_descriptor(desc)
    }
    fn render_pipeline_binding_layout(
        &self,
        pipeline: &PipelineHandle,
    ) -> Result<BindingLayout, ContractError> {
        self.g().render_pipeline_binding_layout(pipeline)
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
    fn set_bind_group(
        &self,
        encoder: &mut RenderEncoder,
        index: u32,
        group: &BindGroup<'_>,
        dynamic_offsets: &[u32],
    ) -> Result<(), ContractError> {
        self.g()
            .set_bind_group(encoder, index, group, dynamic_offsets)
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

    fn draw_range(
        &self,
        encoder: &mut RenderEncoder,
        range: DrawRange,
    ) -> Result<(), ContractError> {
        self.g().draw_range(encoder, range)
    }

    fn draw_indexed(
        &self,
        encoder: &mut RenderEncoder,
        range: IndexedDrawRange,
    ) -> Result<(), ContractError> {
        self.g().draw_indexed(encoder, range)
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

// 4 段のソースの走査（TASK-991 の 2/4）。

const FLOW_SOURCE: &str = include_str!("interop_cuda_to_vulkan_flow/flow.rs");
const NAME_CHECK_CONF: &str = include_str!("../../../public-name-check.conf");

/// 4 段のソースが呼んでよい契約の操作の名前。
const CONTRACT_CALLS: &[&str] = &[
    "export_memory",
    "import_memory",
    "export_semaphore",
    "import_semaphore",
    "allocate",
    "create_encoder",
    "submit",
    "create_offscreen_target",
    "create_render_pipeline",
    "create_render_encoder",
    "draw",
    "submit_render",
    "memory",
    "queue",
    "graphics",
    "ok_or_else",
];

/// 背後実装を指す固定の語句（行への部分一致）。
const BACKEND_TERMS: &[&str] = &[
    "fandhe_silicon_contract",
    "backend_cuda",
    "backend_vulkan",
    "backend_metal",
    "BackendKind",
];

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// 空白と `//`・`/* */` のコメントを飛ばした次の位置。
fn skip_space_and_comments(src: &str, mut k: usize) -> usize {
    let bytes = src.as_bytes();
    loop {
        while k < bytes.len() && bytes[k].is_ascii_whitespace() {
            k += 1;
        }
        if bytes[k..].starts_with(b"//") {
            k = bytes[k..]
                .iter()
                .position(|b| *b == b'\n')
                .map_or(bytes.len(), |n| k + n);
        } else if bytes[k..].starts_with(b"/*") {
            // Rust のブロックコメントは入れ子にできるので深さを数える。
            let mut depth = 1;
            k += 2;
            while depth > 0 && k < bytes.len() {
                if bytes[k..].starts_with(b"/*") {
                    depth += 1;
                    k += 2;
                } else if bytes[k..].starts_with(b"*/") {
                    depth -= 1;
                    k += 2;
                } else {
                    k += 1;
                }
            }
        } else {
            return k;
        }
    }
}

/// 位置 `i` が raw 文字列（`r`・`br`・`cr` の接頭辞と 0 個以上の `#` と `"`）の始まりなら、
/// 接頭辞の文字数を返す。直前が識別子の文字なら始まりではない。
fn raw_prefix_len(c: &[char], i: usize) -> Option<usize> {
    if i > 0 && is_ident_continue(c[i - 1]) {
        return None;
    }
    let p = match (c.get(i), c.get(i + 1)) {
        (Some('r'), _) => 1,
        (Some('b' | 'c'), Some('r')) => 2,
        _ => return None,
    };
    let mut j = i + p;
    while c.get(j) == Some(&'#') {
        j += 1;
    }
    (c.get(j) == Some(&'"')).then_some(p)
}

/// コメントと文字列・文字リテラルの中身を空白に置き換えた写し（改行は残す）。
///
/// 対応する字句: `//`・入れ子の `/* */`・`"..."`（`b`・`c` の接頭辞付きを含む）・
/// raw 文字列（`r`・`br`・`cr`）・エスケープ付きを含む文字リテラルとバイト文字。
/// ライフタイムは文字リテラルと区別する。コメントと文字列の外に非 ASCII の文字が
/// 現れる入力は対応の範囲外で、`non_ascii_code_count` が数えて試験を落とす。
fn blank_comments_and_literals(src: &str) -> String {
    let c: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let blank = |ch: char| if ch == '\n' { '\n' } else { ' ' };
    let mut i = 0;
    while i < c.len() {
        let at = |k: usize, n: usize| c.get(k + n).copied();
        if c[i] == '/' && at(i, 1) == Some('/') {
            while i < c.len() && c[i] != '\n' {
                out.push(' ');
                i += 1;
            }
        } else if c[i] == '/' && at(i, 1) == Some('*') {
            // ブロックコメントは入れ子にできるので深さを数える。
            let mut depth = 0;
            while i < c.len() {
                if c[i] == '/' && at(i, 1) == Some('*') {
                    depth += 1;
                    out.push_str("  ");
                    i += 2;
                } else if c[i] == '*' && at(i, 1) == Some('/') {
                    depth -= 1;
                    out.push_str("  ");
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    out.push(blank(c[i]));
                    i += 1;
                }
            }
        } else if raw_prefix_len(&c, i).is_some() {
            // raw 文字列 `r#"..."#`・`br#"..."#`・`cr#"..."#`。
            let mut hashes = 0;
            for _ in 0..raw_prefix_len(&c, i).unwrap_or(1) {
                out.push(c[i]);
                i += 1;
            }
            while c.get(i) == Some(&'#') {
                hashes += 1;
                out.push('#');
                i += 1;
            }
            out.push('"');
            i += 1;
            while i < c.len() {
                if c[i] == '"' && (1..=hashes).all(|n| c.get(i + n) == Some(&'#')) {
                    out.push('"');
                    out.extend(std::iter::repeat_n('#', hashes));
                    i += 1 + hashes;
                    break;
                }
                out.push(blank(c[i]));
                i += 1;
            }
        } else if c[i] == '"' {
            out.push('"');
            i += 1;
            while i < c.len() && c[i] != '"' {
                if c[i] == '\\' && i + 1 < c.len() {
                    out.push(' ');
                    i += 1;
                }
                out.push(blank(c[i]));
                i += 1;
            }
            if i < c.len() {
                out.push('"');
                i += 1;
            }
        } else if c[i] == '\'' && at(i, 1) == Some('\\') {
            // エスケープ付きの文字リテラル（`'\\'`・`'\''`・`'\u{..}'` を含む）。
            // `\` の直後の 1 文字は閉じの `'` と見なさず必ず消費してから、閉じの `'` まで進む。
            out.push_str("'  ");
            i += 3;
            while i < c.len() && c[i] != '\'' {
                out.push(blank(c[i]));
                i += 1;
            }
            if i < c.len() {
                out.push('\'');
                i += 1;
            }
        } else if c[i] == '\'' && at(i, 2) == Some('\'') {
            // 1 文字の文字リテラル（ライフタイムは当たらない）。
            out.push_str("' '");
            i += 3;
        } else {
            out.push(c[i]);
            i += 1;
        }
    }
    out
}

/// 識別子の先頭になれる文字（ASCII の英字と `_`。非 ASCII は範囲外で別に数える）。
fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_ascii_alphabetic()
}

/// 識別子の続きになれる文字（ASCII の英数字と `_`）。
fn is_ident_continue(c: char) -> bool {
    c == '_' || c.is_ascii_alphanumeric()
}

/// コメントと文字列・文字リテラルの外にある、連続した非 ASCII の文字の塊の数。
/// 走査が識別子として読み違えうる入力なので、1 塊ごとに違反として数える（fail-closed）。
fn non_ascii_code_count(raw: &str) -> usize {
    let mut runs = 0;
    let mut prev_non_ascii = false;
    for ch in blank_comments_and_literals(raw).chars() {
        let non_ascii = !ch.is_ascii();
        if non_ascii && !prev_non_ascii {
            runs += 1;
        }
        prev_non_ascii = non_ascii;
    }
    runs
}

/// `.名前(` と `.名前::<` の形のメソッド呼び出しの名前を出現の順に集める。
/// コメントと文字列の中は数えない。名前は ASCII の識別子だけ認識し、
/// 非 ASCII の識別子は `non_ascii_code_count` が違反として数える。
/// `Foo::new(` のような関連関数・自由関数の呼び出しは対象外（別の試験で語句を固定する）。
fn call_names(raw: &str) -> Vec<String> {
    let blanked = blank_comments_and_literals(raw);
    let src = blanked.as_str();
    let bytes = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let after_dot = bytes[i] == b'.' && (i == 0 || bytes[i - 1] != b'.');
        if !after_dot {
            i += 1;
            continue;
        }
        let mut start = skip_space_and_comments(src, i + 1);
        // raw 識別子 `r#名前` は接頭辞を除いた名前で数える。
        if src[start..].starts_with("r#")
            && src[start + 2..].chars().next().is_some_and(is_ident_start)
        {
            start += 2;
        }
        if !src[start..].chars().next().is_some_and(is_ident_start) {
            i += 1;
            continue;
        }
        let end = start
            + src[start..]
                .char_indices()
                .find(|(_, ch)| !is_ident_continue(*ch))
                .map_or(src.len() - start, |(n, _)| n);
        let k = skip_space_and_comments(src, end);
        // `::` と `<` の間の空白・コメントも読み飛ばす。
        let is_turbofish = bytes[k..].starts_with(b"::")
            && bytes.get(skip_space_and_comments(src, k + 2)) == Some(&b'<');
        if bytes.get(k) == Some(&b'(') || is_turbofish {
            out.push(src[start..end].to_string());
        }
        i = end;
    }
    out
}

/// 一覧に無い名前の呼び出しの出現の数。コード中の非 ASCII の文字の塊も 1 件ずつ足す。
fn unlisted_call_count(src: &str) -> usize {
    call_names(src)
        .iter()
        .filter(|n| !CONTRACT_CALLS.contains(&n.as_str()))
        .count()
        + non_ascii_code_count(src)
}

/// 設定の指定の節の語を集める（空行と `#` の行は飛ばす）。
fn conf_section<'a>(conf: &'a str, section: &str) -> Vec<&'a str> {
    let mut current = "";
    let mut out = Vec::new();
    for line in conf.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            current = name;
        } else if current == section {
            out.push(line);
        }
    }
    out
}

fn normalize(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// 固定の語句・`[words]`・`[names]`・`[calls]` のどれかに当たる行の数。
fn backend_term_line_count(src: &str, conf: &str) -> usize {
    let names: Vec<String> = conf_section(conf, "names")
        .into_iter()
        .map(normalize)
        .collect();
    let words = conf_section(conf, "words");
    let calls: Vec<String> = conf_section(conf, "calls")
        .into_iter()
        .map(str::to_ascii_lowercase)
        .collect();
    src.lines()
        .filter(|line| {
            if BACKEND_TERMS.iter().any(|t| line.contains(t)) {
                return true;
            }
            let lower = line.to_ascii_lowercase();
            if calls.iter().any(|c| lower.contains(c.as_str())) {
                return true;
            }
            line.split(|c: char| !is_word_byte(c as u8) || !c.is_ascii())
                .filter(|w| !w.is_empty())
                .any(|w| {
                    let n = normalize(w);
                    words.iter().any(|x| x.eq_ignore_ascii_case(w))
                        || names.iter().any(|x| n.contains(x.as_str()))
                })
        })
        .count()
}

// 4 段のソースが呼ぶのは契約の操作だけで、一覧に無い呼び出しは 0 件。
#[test]
fn the_flow_source_calls_only_the_listed_contract_operations() {
    assert_eq!(unlisted_call_count(FLOW_SOURCE), 0);
    let seen: std::collections::BTreeSet<String> = call_names(FLOW_SOURCE).into_iter().collect();
    let want: std::collections::BTreeSet<String> =
        CONTRACT_CALLS.iter().map(|s| s.to_string()).collect();
    assert_eq!(seen, want);
}

// 4 段のソースに背後実装の名前・設定の語を含む行は 0 行。
#[test]
fn the_flow_source_has_no_backend_names_or_listed_words() {
    assert_eq!(backend_term_line_count(FLOW_SOURCE, NAME_CHECK_CONF), 0);
    assert!(!conf_section(NAME_CHECK_CONF, "names").is_empty());
    assert!(!conf_section(NAME_CHECK_CONF, "words").is_empty());
    assert!(!conf_section(NAME_CHECK_CONF, "calls").is_empty());
}

// 一覧に無い呼び出しを 1 つ足すと件数が 1 になる。
#[test]
fn an_added_unlisted_call_counts_once() {
    let src = format!("{FLOW_SOURCE}\nx.export_semaphore_vendor_ext(\n");
    assert_eq!(unlisted_call_count(&src), 1);
}

// 非 ASCII の名前の呼び出しも一覧外として数える。
#[test]
fn an_added_non_ascii_call_counts_once() {
    let src = format!("{FLOW_SOURCE}\nx.追加操作();\ny.r#café_op();\n");
    assert_eq!(unlisted_call_count(&src), 2);
}

// 結合文字を含む識別子など、コードの中の非 ASCII は読み違えを避けて違反として数える。
#[test]
fn non_ascii_in_code_fails_closed_but_not_in_comments_or_strings() {
    let bad = format!("{FLOW_SOURCE}\nx.cafe\u{301}_op();\n");
    assert_eq!(unlisted_call_count(&bad), 1);
    let ok = format!("{FLOW_SOURCE}\n// 注釈\nlet s = \"é\"; let c = 'é'; /* ü */\n");
    assert_eq!(unlisted_call_count(&ok), 0);
}

// `b`・`c` の接頭辞の raw 文字列の中は消し、後続の呼び出しは数える。
#[test]
fn prefixed_raw_strings_are_blanked_and_following_calls_counted() {
    let src = "let a = br#\"q.vendor_ext()\"#; x.one();\nlet b = cr##\"q.vendor_ext()\"#\"##; y.two();\nlet c = b\"w.vendor_ext()\"; z.three(); let d = rb.four();\n";
    assert_eq!(call_names(src), ["one", "two", "three", "four"]);
}

// エスケープ付きの文字リテラルの後の呼び出しを見逃さず、後続の `"` を文字列の開始と誤らない。
#[test]
fn escaped_char_literals_do_not_hide_or_open_strings() {
    for lit in [
        "'\\\\'",
        "'\\''",
        "'\\n'",
        "'\\u{1F600}'",
        "b'\\\\'",
        "'\\\"'",
    ] {
        let src = format!("let c = {lit}; a.one(); let s = \"p.vendor_ext()\"; b.two();\n");
        assert_eq!(call_names(&src), ["one", "two"], "{lit}");
    }
    let src = "fn f<'a>(x: &'a str) { x.one(); } let q = 'z'; y.two();";
    assert_eq!(call_names(src), ["one", "two"]);
}

// コメントと文字列の中の呼び出しは数えない。
#[test]
fn calls_inside_comments_and_strings_are_not_counted() {
    let src = "// x.vendor_ext()\n/* y.vendor_ext() /* z.a() */ */\nlet s = \"w.vendor_ext()\";\nlet r = r#\"q.vendor_ext()\"#;\nlet c = '\"'; a.submit();\n";
    assert_eq!(call_names(src), vec!["submit".to_string()]);
}

// 背後実装の種別の行を 1 つ足すと件数が 1 になる。
#[test]
fn an_added_backend_kind_counts_once() {
    let src = format!("{FLOW_SOURCE}\nBackendKind::Cuda\n");
    assert_eq!(backend_term_line_count(&src, NAME_CHECK_CONF), 1);
}

// 設定の語と名前の部分一致をそれぞれ 1 行足すと件数が 1 になる。
#[test]
fn an_added_conf_word_counts_once() {
    let word = conf_section(NAME_CHECK_CONF, "words")[0];
    let src = format!("{FLOW_SOURCE}\n// {word}\n");
    assert_eq!(backend_term_line_count(&src, NAME_CHECK_CONF), 1);
    let name = conf_section(NAME_CHECK_CONF, "names")[0];
    let src = format!("{FLOW_SOURCE}\nlet my_{name}_value = 0;\n");
    assert_eq!(backend_term_line_count(&src, NAME_CHECK_CONF), 1);
}

// 設定の `[calls]` の形の行を 1 つ足すと件数が 1 になる。
#[test]
fn an_added_conf_call_counts_once() {
    let call = conf_section(NAME_CHECK_CONF, "calls")[0];
    let src = format!("{FLOW_SOURCE}\nx.{call});\n");
    assert_eq!(backend_term_line_count(&src, NAME_CHECK_CONF), 1);
}

// ドットの後・名前の後の空白・コメントを挟んだ呼び出しも数える。
#[test]
fn an_added_call_after_dot_whitespace_or_comment_counts_once() {
    for tail in [
        "x. vendor_extension()",
        "x.\n    vendor_extension()",
        "x. /* c */ vendor_extension()",
        "x. // c\n vendor_extension()",
        "x.vendor_extension /* c */ ()",
        "x.vendor_extension // c\n ()",
        "x.vendor_extension /* c */ ::<u8>()",
        "x. /* outer /* inner */ outer */ vendor_extension()",
        "x.r#vendor_extension()",
        "x.vendor_extension:: <u8>()",
        "x.vendor_extension::/* c */<u8>()",
        "x. /* 注釈 */ vendor_extension()",
        "x.vendor_extension // 注釈\n ()",
    ] {
        let src = format!("{FLOW_SOURCE}\n{tail};\n");
        assert_eq!(unlisted_call_count(&src), 1, "{tail}");
    }
}
