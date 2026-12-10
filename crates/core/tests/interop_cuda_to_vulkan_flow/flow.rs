// 外部メモリと完了の合図を別の device へ渡して描く 4 段。契約の操作だけを呼ぶ。

use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    BindingLayout, ImportedSemaphoreHandle, PipelineInput, SubmitToken,
};
use fandhe_silicon_core::graphics::PixelFormat;
use fandhe_silicon_core::interop::ExternalInterop;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};

/// 描く頂点の数。
pub const VERTEX_COUNT: u32 = 3;
/// 頂点の buffer のバイト数（3 頂点 × 4 成分 × 4 バイト）。
pub const VERTEX_BYTES: u64 = 48;

/// 計算側で確保する buffer の用途。
pub fn compute_usage() -> BufferUsage {
    BufferUsage::STORAGE | BufferUsage::EXPORTABLE
}

/// 描画側へ取り込む buffer の用途。
pub fn import_usage() -> BufferUsage {
    BufferUsage::VERTEX
}

/// 描画の段の戻り。`draw` と `submit_render` の結果をそのまま持つ。
pub struct DrawOutcome {
    pub draw: Result<(), ContractError>,
    pub submit: Result<SubmitToken, ContractError>,
}

/// 4 段の戻り。
pub struct FrameOutcome {
    pub vertices: BufferHandle,
    pub imported: BufferHandle,
    pub compute_token: SubmitToken,
    pub draw: DrawOutcome,
}

/// 描画側で draw と投入を呼ぶ。`wait` は投入にそのまま渡す。
pub fn draw_with(
    consumer: &dyn Device,
    vertices: &BufferHandle,
    wait: &[ImportedSemaphoreHandle],
) -> Result<DrawOutcome, ContractError> {
    let g = consumer.graphics().ok_or_else(|| {
        ContractError::InvalidArgument(String::from(
            "the consuming device has no graphics operations",
        ))
    })?;
    let target = g.create_offscreen_target(16, 16, PixelFormat::Rgba8Unorm)?;
    let pipeline = g.create_render_pipeline(
        PipelineInput::Wgsl {
            source: "",
            entry_point: "vs",
        },
        PipelineInput::Wgsl {
            source: "",
            entry_point: "fs",
        },
        &BindingLayout::new(vec![]),
    )?;
    let mut enc = g.create_render_encoder(&target);
    let draw = g.draw(&mut enc, &pipeline, vertices, VERTEX_COUNT);
    let submit = g.submit_render(enc, wait);
    Ok(DrawOutcome { draw, submit })
}

/// 確保、メモリの書き出しと取り込み、合図の書き出しと取り込み、描画の投入の順に流す。
/// 段 1〜3 の失敗はそのまま返し、次の段の操作を呼ばない。
pub fn share_and_draw_frame(
    producer: &dyn Device,
    consumer: &dyn Device,
    exporter: &dyn ExternalInterop,
    importer: &dyn ExternalInterop,
) -> Result<FrameOutcome, ContractError> {
    let vertices = producer.memory().allocate(VERTEX_BYTES, compute_usage())?;
    let external = exporter.export_memory(&vertices)?;
    let imported = importer.import_memory(external, VERTEX_BYTES, import_usage())?;
    let queue = producer.queue();
    let compute_token = queue.submit(queue.create_encoder(), &[])?;
    let sem = exporter.export_semaphore(compute_token)?;
    let wait = importer.import_semaphore(sem)?;
    let draw = draw_with(consumer, &imported, &[wait])?;
    Ok(FrameOutcome {
        vertices,
        imported,
        compute_token,
        draw,
    })
}
