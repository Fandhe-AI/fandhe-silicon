//! Vulkan の描画の投入（TASK-874 のポインタ。説明は `docs/vulkan-render-submit.md`）。
//!
//! 記録先の内容を、バッファの表と投入済みの表の錠の中で照らし直し、1 つの command buffer に記録して fence 付きで積む。
//! 記録する命令の列は、device に触らない `render_commands` が作る。単体試験のほかのビルドでは、照らしの前に門が拒む。

use std::collections::{BTreeMap, BTreeSet};
use std::sync::PoisonError;
use std::sync::atomic::Ordering;

use ash::vk;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{ImportedSemaphoreHandle, SubmitToken};
use fandhe_silicon_core::graphics::{CompareFunction, DepthConfig, RenderEncoder};
use fandhe_silicon_core::query_set::RecordedUse;

use super::compute::{self, TakeTargetError, VulkanPipelineCalls};
use super::dispatch::{BindingWrite, DispatchTarget};
use super::render_encoder::{DrawConstants, DrawRecord, RenderRecord, unknown};
use super::render_pipeline::RENDER_DESC_SET_CAPACITY;
use super::{
    BACKEND, Buffers, QueueState, VulkanDevice, mark_buffers, readback, submit_failure, unsupported,
};

const OP: &str = "submit_render";

/// 照らした描画先の image と view と大きさ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TargetView {
    pub(super) image: vk::Image,
    pub(super) view: vk::ImageView,
    pub(super) width: u32,
    pub(super) height: u32,
}

/// 色の描画先と消去の色。
#[derive(Debug, Clone, Copy, PartialEq)]
struct ColorPass {
    target: TargetView,
    clear: [f32; 4],
}

/// 深度の描画先と消去の値と、深度の 3 つの動的な状態。
#[derive(Clone, Copy)]
struct DepthPass {
    target: TargetView,
    clear: f32,
    write: bool,
    compare: vk::CompareOp,
}

/// 描画 1 回分の、投入先と頂点の数と定数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PlannedDraw {
    target: DispatchTarget,
    vertex_count: u32,
    constants: DrawConstants,
}

/// 描画の投入の command buffer に記録する命令 1 つ。
#[derive(Clone, Copy)]
enum RenderCommand {
    /// 前の投入の書き込みを待ち、描画先を消去の前の layout へ移すバリア。
    Prepare(ColorPass, Option<DepthPass>),
    Begin(ColorPass, Option<DepthPass>),
    Viewport(vk::Viewport),
    Scissor(vk::Rect2D),
    /// 深度の test の有無・書き込みの有無・比較。
    Depth(bool, bool, vk::CompareOp),
    Draw(PlannedDraw),
    End,
    /// 後の投入に書き込みを見せ、色の描画先を写しの元の layout へ移すバリア。
    Finish(ColorPass),
}

/// 比較の値の写し。表に無い値は `Unsupported`。
fn compare_op(compare: CompareFunction) -> Result<vk::CompareOp, ContractError> {
    Ok(match compare {
        CompareFunction::Never => vk::CompareOp::NEVER,
        CompareFunction::Less => vk::CompareOp::LESS,
        CompareFunction::Equal => vk::CompareOp::EQUAL,
        CompareFunction::LessEqual => vk::CompareOp::LESS_OR_EQUAL,
        CompareFunction::Greater => vk::CompareOp::GREATER,
        CompareFunction::NotEqual => vk::CompareOp::NOT_EQUAL,
        CompareFunction::GreaterEqual => vk::CompareOp::GREATER_OR_EQUAL,
        CompareFunction::Always => vk::CompareOp::ALWAYS,
        _ => return Err(unsupported(OP)),
    })
}

fn depth_pass(target: TargetView, config: DepthConfig) -> Result<DepthPass, ContractError> {
    Ok(DepthPass {
        target,
        clear: config.clear_value,
        write: config.write_enabled,
        compare: compare_op(config.compare)?,
    })
}

/// 描画先の全体の範囲。
fn full_area(target: TargetView) -> vk::Rect2D {
    vk::Rect2D {
        offset: vk::Offset2D { x: 0, y: 0 },
        extent: vk::Extent2D {
            width: target.width,
            height: target.height,
        },
    }
}

/// 命令の列。描画が無くても、消去だけのパスを記録する。
///
/// viewport は高さを負にして、clip 空間の y の上向きを画像の上に合わせる。深度の無いパスは、深度の test と書き込みを切る。
fn render_commands(
    color: ColorPass,
    depth: Option<DepthPass>,
    draws: &[PlannedDraw],
) -> Vec<RenderCommand> {
    // 2^24 以下の大きさは `f32` で正確に表せる。大きさは作成の時に framebuffer の上限に照らしてある。
    #[allow(clippy::cast_precision_loss)]
    let (width, height) = (color.target.width as f32, color.target.height as f32);
    let mut commands = vec![
        RenderCommand::Prepare(color, depth),
        RenderCommand::Begin(color, depth),
        RenderCommand::Viewport(vk::Viewport {
            x: 0.0,
            y: height,
            width,
            height: -height,
            min_depth: 0.0,
            max_depth: 1.0,
        }),
        RenderCommand::Scissor(full_area(color.target)),
        match depth {
            Some(depth) => RenderCommand::Depth(true, depth.write, depth.compare),
            None => RenderCommand::Depth(false, false, vk::CompareOp::ALWAYS),
        },
    ];
    commands.extend(draws.iter().copied().map(RenderCommand::Draw));
    commands.push(RenderCommand::End);
    commands.push(RenderCommand::Finish(color));
    commands
}

/// 描画先の全体を 0 で消去するだけのパスの命令の列。終わりの layout は写しの元。
fn zero_fill_commands(target: TargetView) -> Vec<RenderCommand> {
    let clear = [0.0; 4];
    render_commands(ColorPass { target, clear }, None, &[])
}

/// 描画先を 0 で消去するだけのパスを、渡した順に記録する。
///
/// 呼ぶのは、`record_render_command` と同じ錠を握った `submit_recorded` の中で、command buffer のほかの命令より前。
pub(super) fn record_zero_fills(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    targets: &[(u64, TargetView)],
) {
    for &(_, target) in targets {
        for command in &zero_fill_commands(target) {
            record_render_command(device, command_buffer, command);
        }
    }
}

/// image の layout を移すバリア。1 mip・1 層の描画先の全体に掛ける。
fn image_barrier(
    image: vk::Image,
    aspect: vk::ImageAspectFlags,
    (src_access, dst_access): (vk::AccessFlags, vk::AccessFlags),
    (old_layout, new_layout): (vk::ImageLayout, vk::ImageLayout),
) -> vk::ImageMemoryBarrier<'static> {
    vk::ImageMemoryBarrier::default()
        .src_access_mask(src_access)
        .dst_access_mask(dst_access)
        .old_layout(old_layout)
        .new_layout(new_layout)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(image)
        .subresource_range(vk::ImageSubresourceRange {
            aspect_mask: aspect,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        })
}

/// 1 回の `vkCmdPipelineBarrier` の中身。
struct Barrier {
    src_stage: vk::PipelineStageFlags,
    dst_stage: vk::PipelineStageFlags,
    memory: vk::MemoryBarrier<'static>,
    images: Vec<vk::ImageMemoryBarrier<'static>>,
}

/// パスの前のバリア。
///
/// 前の投入のコピーと compute の書き込みを、頂点の段の読みに見せる。描画先は、前の投入の書き込みと写しが終わるのを待ち、
/// 消去するので中身を捨てて（`UNDEFINED`）描画の layout へ移す。
fn prepare_barrier(color: ColorPass, depth: Option<DepthPass>) -> Barrier {
    use vk::{AccessFlags as A, ImageLayout as L, PipelineStageFlags as S};
    let mut images = vec![image_barrier(
        color.target.image,
        vk::ImageAspectFlags::COLOR,
        (
            A::COLOR_ATTACHMENT_WRITE,
            A::COLOR_ATTACHMENT_READ | A::COLOR_ATTACHMENT_WRITE,
        ),
        (L::UNDEFINED, L::COLOR_ATTACHMENT_OPTIMAL),
    )];
    let mut stages = S::COLOR_ATTACHMENT_OUTPUT;
    if let Some(depth) = depth {
        stages |= S::EARLY_FRAGMENT_TESTS | S::LATE_FRAGMENT_TESTS;
        images.push(image_barrier(
            depth.target.image,
            vk::ImageAspectFlags::DEPTH,
            (
                A::DEPTH_STENCIL_ATTACHMENT_WRITE,
                A::DEPTH_STENCIL_ATTACHMENT_READ | A::DEPTH_STENCIL_ATTACHMENT_WRITE,
            ),
            (L::UNDEFINED, L::DEPTH_STENCIL_ATTACHMENT_OPTIMAL),
        ));
    }
    Barrier {
        src_stage: S::TRANSFER | S::COMPUTE_SHADER | stages,
        dst_stage: S::VERTEX_SHADER | stages,
        memory: vk::MemoryBarrier::default()
            .src_access_mask(A::TRANSFER_WRITE | A::SHADER_WRITE)
            .dst_access_mask(A::SHADER_READ),
        images,
    }
}

/// パスの後のバリア。
///
/// 色の書き込みを写しの読みに見せて、写しの元の layout へ移す。頂点の段も元に含め、後の投入のコピーと compute が、
/// この投入の頂点バッファの読みより前に書かないようにする。
fn finish_barrier(color: ColorPass) -> Barrier {
    use vk::{AccessFlags as A, ImageLayout as L, PipelineStageFlags as S};
    Barrier {
        src_stage: S::VERTEX_SHADER | S::COLOR_ATTACHMENT_OUTPUT,
        dst_stage: S::TRANSFER | S::COMPUTE_SHADER,
        memory: vk::MemoryBarrier::default(),
        images: vec![image_barrier(
            color.target.image,
            vk::ImageAspectFlags::COLOR,
            (A::COLOR_ATTACHMENT_WRITE, A::TRANSFER_READ),
            (L::COLOR_ATTACHMENT_OPTIMAL, L::TRANSFER_SRC_OPTIMAL),
        )],
    }
}

/// バリアを記録する。
fn record_barrier(device: &ash::Device, command_buffer: vk::CommandBuffer, barrier: &Barrier) {
    // SAFETY: 呼ぶのは `record_render_command` だけで、`command_buffer` の状態と外部同期はそこの説明のとおり。
    // 動的な描画の外で記録する（`render_commands` の先頭と末尾）。段と access の組は対応し、queue family は `COMPUTE` と
    // `GRAPHICS` を持つ。image はこの device の描画先の表の生きている値で、1 mip・1 層。色は `COLOR_ATTACHMENT | TRANSFER_SRC`、
    // 深度は `DEPTH_STENCIL_ATTACHMENT` の用途を持ち、深度の形式は深度だけを持つ `D32_SFLOAT`。始まりの layout は
    // `UNDEFINED`（中身を捨てる）、終わりは同じ command buffer で移した layout。同じ描画先を使う先の投入の書き込みと写しとは、
    // `prepare_barrier` の元の段と access で同期する（完了を待ってから呼ぶ約束は置かない）。配列は局所の値。
    unsafe {
        device.cmd_pipeline_barrier(
            command_buffer,
            barrier.src_stage,
            barrier.dst_stage,
            vk::DependencyFlags::empty(),
            &[barrier.memory],
            &[],
            &barrier.images,
        )
    };
}

/// 色の描画先の付け方。消去して始め、結果を残す。
fn color_attachment(color: ColorPass) -> vk::RenderingAttachmentInfo<'static> {
    vk::RenderingAttachmentInfo::default()
        .image_view(color.target.view)
        .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::STORE)
        .clear_value(vk::ClearValue {
            color: vk::ClearColorValue {
                float32: color.clear,
            },
        })
}

/// 深度の描画先の付け方。消去して始め、結果は捨てる。
fn depth_attachment(depth: DepthPass) -> vk::RenderingAttachmentInfo<'static> {
    vk::RenderingAttachmentInfo::default()
        .image_view(depth.target.view)
        .image_layout(vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::DONT_CARE)
        .clear_value(vk::ClearValue {
            depth_stencil: vk::ClearDepthStencilValue {
                depth: depth.clear,
                stencil: 0,
            },
        })
}

/// 動的な描画のパスを始める。
fn begin_rendering(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    color: ColorPass,
    depth: Option<DepthPass>,
) {
    let colors = [color_attachment(color)];
    let depth = depth.map(depth_attachment);
    let mut info = vk::RenderingInfo::default()
        .render_area(full_area(color.target))
        .layer_count(1)
        .color_attachments(&colors);
    if let Some(depth) = depth.as_ref() {
        info = info.depth_attachment(depth);
    }
    // SAFETY: `command_buffer` の状態と外部同期は `record_render_command` の説明のとおりで、動的な描画の外。device は
    // `dynamicRendering` を有効にして作った（`Profile::Graphics` の `request`）。view は描画先の表の生きている値で、直前の
    // `Prepare` のバリアが上の layout へ移した。範囲は描画先の全体で、色と深度の大きさは同じ（記録先の作成の照らし）。
    // 深度の消去の値は 0 以上 1 以下（同じ照らし）。`info` と指す配列は呼び出しの間だけ生きる局所の値。
    unsafe { device.cmd_begin_rendering(command_buffer, &info) };
}

/// 描画 1 回分のパイプライン・記述子セット・定数・描画を記録する。
fn record_draw(device: &ash::Device, command_buffer: vk::CommandBuffer, draw: &PlannedDraw) {
    // SAFETY: `command_buffer` の状態と外部同期は `record_render_command` の説明のとおり。`pipeline` はこの device の表の
    // 描画パイプラインで、表は device の `Drop` まで破棄しない。色と深度の形式は始めたパスと合う（`draw` の時点の照らし）。
    unsafe {
        device.cmd_bind_pipeline(
            command_buffer,
            vk::PipelineBindPoint::GRAPHICS,
            draw.target.pipeline,
        )
    };
    let sets = [draw.target.set];
    // SAFETY: `command_buffer` は上と同じ。layout とセットは、束縛したパイプラインと表の同じ 1 件の値で、set 0 に 1 つだけ
    // 渡し、動的な offset は無い。セットは投入の前に頂点バッファごとに 1 回だけ書き、使う投入が全部終わるまで書き換えない
    // （`RenderPipelineObjects::take_target` は、終わっていない投入のセットを書き直さない）。配列は局所の値。
    unsafe {
        device.cmd_bind_descriptor_sets(
            command_buffer,
            vk::PipelineBindPoint::GRAPHICS,
            draw.target.layout,
            0,
            &sets,
            &[],
        )
    };
    let bytes = draw.constants.as_bytes();
    if !bytes.is_empty() {
        // SAFETY: `command_buffer` は上と同じ。layout は頂点の段の offset 0 から 64 バイトの範囲を持ち、`bytes` は長さが
        // 4 の倍数で 1 以上 64 以下（`draw` の時点の定数の照らし）。
        unsafe {
            device.cmd_push_constants(
                command_buffer,
                draw.target.layout,
                vk::ShaderStageFlags::VERTEX,
                0,
                bytes,
            )
        };
    }
    // SAFETY: `command_buffer` は上と同じで、動的な描画の中。パイプライン・セット・定数を束縛し、動的な状態の 5 つは描画の前に
    // 全部置いた（`render_commands` の順）。頂点の数 × 1 頂点のバイト数は頂点バッファの長さ以下（`draw` の時点の照らし。長さは
    // 変わらず、投入の時に同じバッファが生きていることを照らし直した）。バッファは、使った投入として番号を足し、この投入が終わるまで
    // 解放も使い回しもしない。
    unsafe { device.cmd_draw(command_buffer, draw.vertex_count, 1, 0, 0) };
}

/// 命令 1 つを記録する。
///
/// 呼ぶのは、バッファの表と投入済みの表の錠を握った `submit_recorded` の中だけ。command pool と `command_buffer` の外部同期は
/// その錠が担い、`command_buffer` はその錠の中で `begin` した recording 状態で、`render_commands` の列を順に受ける。
fn record_render_command(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    command: &RenderCommand,
) {
    match *command {
        RenderCommand::Prepare(color, depth) => {
            record_barrier(device, command_buffer, &prepare_barrier(color, depth));
        }
        RenderCommand::Begin(color, depth) => begin_rendering(device, command_buffer, color, depth),
        RenderCommand::Viewport(viewport) => {
            // SAFETY: `command_buffer` は関数の説明のとおり。幅と高さの絶対値は描画先の大きさで、`maxFramebufferWidth`・
            // `maxFramebufferHeight` 以下。`maxViewportDimensions` はその値以上。深度の範囲は 0〜1。負の高さは版 1.1 以上で
            // 使える（描画の device は 1.3 以上）。配列は局所の値。
            unsafe { device.cmd_set_viewport(command_buffer, 0, &[viewport]) };
        }
        RenderCommand::Scissor(scissor) => {
            // SAFETY: `command_buffer` は関数の説明のとおり。範囲は原点から描画先の大きさまでで、負の offset と桁あふれは無い。
            unsafe { device.cmd_set_scissor(command_buffer, 0, &[scissor]) };
        }
        RenderCommand::Depth(test, write, compare) => {
            // SAFETY: `command_buffer` は関数の説明のとおり。版 1.3 の命令で、描画の device は 1.3 以上（`request` の照らし）。
            unsafe { device.cmd_set_depth_test_enable(command_buffer, test) };
            // SAFETY: 上と同じ。
            unsafe { device.cmd_set_depth_write_enable(command_buffer, write) };
            // SAFETY: 上と同じ。`compare` は `compare_op` が返す `VkCompareOp` の値。
            unsafe { device.cmd_set_depth_compare_op(command_buffer, compare) };
        }
        RenderCommand::Draw(ref draw) => record_draw(device, command_buffer, draw),
        RenderCommand::End => {
            // SAFETY: `command_buffer` は関数の説明のとおりで、`Begin` が始めた動的な描画の中。
            unsafe { device.cmd_end_rendering(command_buffer) };
        }
        RenderCommand::Finish(color) => {
            record_barrier(device, command_buffer, &finish_barrier(color));
        }
    }
}

/// 描画のセットを取れなかったときの値。
fn take_target_failure(error: TakeTargetError, generation: u64) -> ContractError {
    match error {
        TakeTargetError::UnknownPipeline => unknown(OP, "PipelineHandle"),
        TakeTargetError::NoFreeSet => ContractError::CapacityExceeded {
            op: OP,
            backend: BACKEND,
            capacity: RENDER_DESC_SET_CAPACITY,
        },
        TakeTargetError::Allocation(result) => {
            submit_failure("allocate_descriptor_sets", result, generation)
        }
    }
}

fn invalid(cause: &str) -> ContractError {
    ContractError::InvalidArgument(format!("{OP}: {cause}"))
}

impl VulkanDevice {
    /// `submit_render` の本体。記録した描画を 1 回の投入に積み、完了を待たずに印を返す。
    ///
    /// 照らす順は、ロスト、門、device の識別子、記録先が持つ拒否の値、記録先の表、`wait`（semaphore の取り込みの口が無いので、
    /// 空でなければ `InvalidArgument`）、錠の中の照らし（`issue_render`）。どの失敗も何も積まず、番号を消費せず、記録は捨てる
    /// （`vkQueueSubmit` の失敗の後の番号と資源の扱いは `submit` と同じ）。
    pub(super) fn submit_render_encoder(
        &self,
        encoder: &RenderEncoder,
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.check_not_lost()?;
        if !compute::PIPELINE_CREATION_ENABLED {
            return Err(unsupported(OP));
        }
        if encoder.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        if let Some(rejected) = encoder.__backend_rejected() {
            return Err(rejected.clone());
        }
        let (record, draws) = self
            .renders
            .recorded(encoder.__backend_id())
            .ok_or_else(|| unknown(OP, "RenderEncoder"))?;
        if !wait.is_empty() {
            return Err(unknown(OP, "ImportedSemaphoreHandle"));
        }
        let issued = self.issue_render(&record, &draws);
        // 駆動が観測したロストは、積んだ投入の印を捨てずに後の呼び出しと通知で伝える（`submit` と同じ）。
        self.drive_now();
        match issued {
            Ok((generation, sequence)) => {
                Ok(SubmitToken::__backend_new(generation, sequence, self.id))
            }
            Err(error) => {
                self.settle_observed_loss()?;
                Err(error)
            }
        }
    }

    /// 錠の中の段。錠はバッファの表、投入済みの表、パイプラインの表の順に取り、関数を出るときに放す。
    ///
    /// 投入済みの表と解放の保留を回収し、記録した頂点バッファと描画先が全部生きていることを照らしてから積む。通れば、
    /// 同じ錠の中で、使ったバッファ・描画先・記述子セットに使った投入の番号を足し、色の描画先に書いた投入の番号を付ける。
    fn issue_render(
        &self,
        record: &RenderRecord,
        draws: &[DrawRecord],
    ) -> Result<(u64, u64), ContractError> {
        let mut buffers = self.lock();
        let mut state = self.lock_submit();
        let generation = self.current_generation();
        self.reclaim_submitted(&mut state);
        self.retire_finished(&mut buffers, &state);
        if self.loss_seen.load(Ordering::Acquire) {
            return Err(ContractError::DeviceLost { generation });
        }
        let used: BTreeSet<u64> = draws.iter().map(|d| d.vertex_buffer.buffer_id).collect();
        for draw in draws {
            let recorded = draw.vertex_buffer;
            if buffers.map.get(&recorded.buffer_id).map(|e| e.generation)
                != Some(recorded.generation)
            {
                return Err(invalid("a recorded buffer was freed before submit"));
            }
        }
        let view = |generation, id| {
            buffers
                .targets
                .view(generation, id)
                .ok_or_else(|| invalid("a recorded render target was destroyed before submit"))
        };
        let color = ColorPass {
            target: view(record.color.generation, record.color.id)?,
            clear: record.clear_color,
        };
        let depth = match record.depth {
            Some((target, config)) => {
                Some(depth_pass(view(target.generation, target.id)?, config)?)
            }
            None => None,
        };
        let ids: Vec<u64> = used.iter().copied().collect();
        // 読み戻しを待つバッファを使う投入は、何も積まずに断る。
        readback::check_not_waiting(&buffers.reads, &buffers.blocking_reads, ids.iter().copied())?;
        buffers
            .resolves
            .check_submission(&[RecordedUse::Buffers(&ids)])?;
        let mut pipelines = self
            .pipelines
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let planned = self.plan_draws(&buffers, &state, &mut pipelines, draws, generation)?;
        let commands = render_commands(color, depth, &planned);
        let queue = state.queue;
        let sequence = state.submissions.issue(|| {
            let record = |device: &ash::Device, _: usize, command_buffer| {
                for command in &commands {
                    record_render_command(device, command_buffer, command);
                }
            };
            // 描画のパイプラインの中身は替わらないので、付け替える物は無い。
            self.submit_recorded(queue, 1, record, || Ok(()), generation, OP)
        })?;
        let unfinished = |used| state.submissions.is_unfinished(used);
        mark_buffers(
            &mut buffers.map,
            used.iter().copied(),
            sequence,
            &state.submissions,
        );
        buffers
            .targets
            .mark_submitted(record.color.id, sequence, unfinished);
        buffers.targets.mark_written(record.color.id, sequence);
        if let Some((target, _)) = record.depth {
            buffers
                .targets
                .mark_submitted(target.id, sequence, unfinished);
        }
        for draw in draws {
            if let Some(objects) = pipelines.render.get_mut(&draw.pipeline) {
                objects.mark_submitted(draw.vertex_buffer.buffer_id, sequence);
            }
        }
        // 触った資源の全部に番号を付けた後に、積まれていないと言えない失敗を返す。
        let sequence = state
            .submissions
            .confirm_queued(sequence, |submitted| submitted.refused.take())?;
        Ok((generation, sequence))
    }

    /// 描画ごとに記述子セットを取る。バッファの表・投入済みの表・パイプラインの表の錠を握る `issue_render` から呼ぶ。
    fn plan_draws(
        &self,
        buffers: &Buffers,
        state: &QueueState,
        pipelines: &mut compute::PipelineTable,
        draws: &[DrawRecord],
        generation: u64,
    ) -> Result<Vec<PlannedDraw>, ContractError> {
        let Some(device) = self.native.device.as_ref() else {
            return Err(ContractError::BackendFailure {
                op: OP,
                backend: BACKEND,
                detail: "device is not available".into(),
            });
        };
        let calls = VulkanPipelineCalls { device };
        // パイプラインごとの、この投入が使う頂点バッファ。
        let mut keep: BTreeMap<u64, BTreeSet<u64>> = BTreeMap::new();
        for draw in draws {
            let buffers = keep.entry(draw.pipeline).or_default();
            buffers.insert(draw.vertex_buffer.buffer_id);
        }
        draws
            .iter()
            .map(|draw| {
                let id = draw.vertex_buffer.buffer_id;
                let write = buffers
                    .map
                    .get(&id)
                    .map(|entry| BindingWrite {
                        slot: 0,
                        buffer: entry.raw.buffer,
                        offset: 0,
                        range: entry.byte_len,
                    })
                    .ok_or_else(|| unknown(OP, "BufferHandle"))?;
                let target = pipelines
                    .render
                    .get_mut(&draw.pipeline)
                    .ok_or(TakeTargetError::UnknownPipeline)
                    .and_then(|objects| {
                        objects.take_target(&calls, id, write, &keep[&draw.pipeline], |sequence| {
                            state.submissions.is_unfinished(sequence)
                        })
                    })
                    .map_err(|error| {
                        if let TakeTargetError::Allocation(result) = error {
                            self.note_loss(result);
                        }
                        take_target_failure(error, generation)
                    })?;
                Ok(PlannedDraw {
                    target,
                    vertex_count: draw.vertex_count,
                    constants: draw.constants,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use ash::vk::Handle;
    use fandhe_silicon_core::graphics::DepthFormat;

    use super::super::render_encoder::join_constants;
    use super::*;

    fn target(raw: u64) -> TargetView {
        TargetView {
            image: vk::Image::from_raw(raw),
            view: vk::ImageView::from_raw(raw + 1),
            width: 64,
            height: 32,
        }
    }

    const CLEAR: [f32; 4] = [0.0, 0.25, 0.5, 1.0];

    fn color() -> ColorPass {
        ColorPass {
            target: target(10),
            clear: CLEAR,
        }
    }

    fn depth() -> DepthPass {
        let config = DepthConfig {
            format: DepthFormat::Depth32Float,
            clear_value: 0.5,
            compare: CompareFunction::Less,
            write_enabled: false,
        };
        depth_pass(target(20), config).expect("depth_pass")
    }

    fn draw(set: u64) -> PlannedDraw {
        PlannedDraw {
            target: DispatchTarget {
                pipeline: vk::Pipeline::from_raw(1),
                layout: vk::PipelineLayout::from_raw(2),
                set: vk::DescriptorSet::from_raw(set),
            },
            vertex_count: 3,
            constants: join_constants(OP, &[(1, &[7; 8])]).expect("join_constants"),
        }
    }

    /// 命令の列の名前と、描画のセットの値。
    fn names(commands: &[RenderCommand]) -> Vec<String> {
        let name = |command: &RenderCommand| match command {
            RenderCommand::Prepare(..) => "prepare".into(),
            RenderCommand::Begin(..) => "begin".into(),
            RenderCommand::Viewport(_) => "viewport".into(),
            RenderCommand::Scissor(_) => "scissor".into(),
            RenderCommand::Depth(test, write, compare) => {
                format!("depth {test} {write} {}", compare.as_raw())
            }
            RenderCommand::Draw(draw) => format!("draw {}", draw.target.set.as_raw()),
            RenderCommand::End => "end".into(),
            RenderCommand::Finish(_) => "finish".into(),
        };
        commands.iter().map(name).collect()
    }

    // REND-94
    #[test]
    fn commands_run_in_order_and_an_empty_pass_only_clears() {
        let less = vk::CompareOp::LESS.as_raw();
        let always = vk::CompareOp::ALWAYS.as_raw();
        let head = |depth: String| {
            ["prepare", "begin", "viewport", "scissor"]
                .map(String::from)
                .into_iter()
                .chain([depth])
                .collect::<Vec<_>>()
        };
        let mut expected = head(format!("depth true false {less}"));
        expected.extend(["draw 5", "draw 6", "draw 5", "end", "finish"].map(String::from));
        let draws = [draw(5), draw(6), draw(5)];
        assert_eq!(
            names(&render_commands(color(), Some(depth()), &draws)),
            expected
        );
        let mut expected = head(format!("depth false false {always}"));
        expected.extend(["end", "finish"].map(String::from));
        assert_eq!(names(&render_commands(color(), None, &[])), expected);
    }

    /// 0 で埋めるパスは、全部の成分が 0 の消去で始め、描画をせずに写しの元の layout で終える。
    #[test]
    fn a_zero_fill_clears_to_zero_and_ends_ready_for_a_copy() {
        let commands = zero_fill_commands(target(10));
        let empty = names(&render_commands(color(), None, &[]));
        assert_eq!(names(&commands), empty);
        let expected = ColorPass {
            target: target(10),
            clear: [0.0; 4],
        };
        assert!(matches!(commands[0], RenderCommand::Prepare(pass, None) if pass == expected));
        assert!(matches!(commands[1], RenderCommand::Begin(pass, None) if pass == expected));
        assert!(matches!(commands.last(), Some(RenderCommand::Finish(pass)) if *pass == expected));
    }

    #[test]
    fn the_viewport_is_flipped_and_covers_the_target() {
        let commands = render_commands(color(), None, &[]);
        let RenderCommand::Viewport(v) = commands[2] else {
            panic!("expected the viewport");
        };
        assert_eq!(
            [v.x, v.y, v.width, v.height, v.min_depth, v.max_depth],
            [0.0, 32.0, 64.0, -32.0, 0.0, 1.0]
        );
        let RenderCommand::Scissor(area) = commands[3] else {
            panic!("expected the scissor");
        };
        assert_eq!((area.offset.x, area.offset.y), (0, 0));
        assert_eq!((area.extent.width, area.extent.height), (64, 32));
    }

    /// 前の中身を読まない。色も深度も消去で始め、色だけを残す。
    #[test]
    fn attachments_start_with_a_clear_and_only_the_color_is_stored() {
        let raw = |info: vk::RenderingAttachmentInfo<'_>| {
            (
                info.image_view.as_raw(),
                info.image_layout.as_raw(),
                info.load_op.as_raw(),
                info.store_op.as_raw(),
            )
        };
        let clear = vk::AttachmentLoadOp::CLEAR.as_raw();
        assert_eq!(
            raw(color_attachment(color())),
            (
                11,
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL.as_raw(),
                clear,
                vk::AttachmentStoreOp::STORE.as_raw()
            )
        );
        assert_eq!(
            raw(depth_attachment(depth())),
            (
                21,
                vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL.as_raw(),
                clear,
                vk::AttachmentStoreOp::DONT_CARE.as_raw()
            )
        );
    }

    #[test]
    fn every_compare_function_maps_to_its_own_value() {
        for (from, to) in [
            (CompareFunction::Never, vk::CompareOp::NEVER),
            (CompareFunction::Less, vk::CompareOp::LESS),
            (CompareFunction::Equal, vk::CompareOp::EQUAL),
            (CompareFunction::LessEqual, vk::CompareOp::LESS_OR_EQUAL),
            (CompareFunction::Greater, vk::CompareOp::GREATER),
            (CompareFunction::NotEqual, vk::CompareOp::NOT_EQUAL),
            (
                CompareFunction::GreaterEqual,
                vk::CompareOp::GREATER_OR_EQUAL,
            ),
            (CompareFunction::Always, vk::CompareOp::ALWAYS),
        ] {
            assert_eq!(compare_op(from).map(vk::CompareOp::as_raw), Ok(to.as_raw()));
        }
    }

    /// 段の mask 2 つと、image のバリアごとの（image, 元の access, 先の access, 元の layout, 先の layout）。
    type Masks = (u32, u32, Vec<(u64, u32, u32, i32, i32)>);

    fn masks(barrier: &Barrier) -> Masks {
        let images = barrier
            .images
            .iter()
            .map(|image| {
                (
                    image.image.as_raw(),
                    image.src_access_mask.as_raw(),
                    image.dst_access_mask.as_raw(),
                    image.old_layout.as_raw(),
                    image.new_layout.as_raw(),
                )
            })
            .collect();
        (
            barrier.src_stage.as_raw(),
            barrier.dst_stage.as_raw(),
            images,
        )
    }

    /// 前の投入の書き込みと写しを待ち、頂点の段の読みと、後の投入のコピー・compute の間に順を置く。
    #[test]
    fn barriers_order_the_pass_between_earlier_and_later_submissions() {
        use vk::{AccessFlags as A, ImageLayout as L, PipelineStageFlags as S};
        let tests = S::EARLY_FRAGMENT_TESTS | S::LATE_FRAGMENT_TESTS;
        let color_write = A::COLOR_ATTACHMENT_WRITE.as_raw();
        let color_image = (
            10,
            color_write,
            (A::COLOR_ATTACHMENT_READ | A::COLOR_ATTACHMENT_WRITE).as_raw(),
            L::UNDEFINED.as_raw(),
            L::COLOR_ATTACHMENT_OPTIMAL.as_raw(),
        );
        let depth_image = (
            20,
            A::DEPTH_STENCIL_ATTACHMENT_WRITE.as_raw(),
            (A::DEPTH_STENCIL_ATTACHMENT_READ | A::DEPTH_STENCIL_ATTACHMENT_WRITE).as_raw(),
            L::UNDEFINED.as_raw(),
            L::DEPTH_STENCIL_ATTACHMENT_OPTIMAL.as_raw(),
        );
        let earlier = S::TRANSFER | S::COMPUTE_SHADER | S::COLOR_ATTACHMENT_OUTPUT;
        let pass = S::VERTEX_SHADER | S::COLOR_ATTACHMENT_OUTPUT;

        let plain = prepare_barrier(color(), None);
        assert_eq!(
            masks(&plain),
            (earlier.as_raw(), pass.as_raw(), vec![color_image])
        );
        assert_eq!(
            (
                plain.memory.src_access_mask.as_raw(),
                plain.memory.dst_access_mask.as_raw()
            ),
            (
                (A::TRANSFER_WRITE | A::SHADER_WRITE).as_raw(),
                A::SHADER_READ.as_raw()
            )
        );
        assert_eq!(
            masks(&prepare_barrier(color(), Some(depth()))),
            (
                (earlier | tests).as_raw(),
                (pass | tests).as_raw(),
                vec![color_image, depth_image]
            )
        );
        assert_eq!(
            masks(&finish_barrier(color())),
            (
                pass.as_raw(),
                (S::TRANSFER | S::COMPUTE_SHADER).as_raw(),
                vec![(
                    10,
                    color_write,
                    A::TRANSFER_READ.as_raw(),
                    L::COLOR_ATTACHMENT_OPTIMAL.as_raw(),
                    L::TRANSFER_SRC_OPTIMAL.as_raw(),
                )]
            )
        );
    }

    #[test]
    fn a_missing_free_set_maps_to_the_capacity_of_submit_render() {
        assert_eq!(
            take_target_failure(TakeTargetError::NoFreeSet, 1),
            ContractError::CapacityExceeded {
                op: "submit_render",
                backend: BACKEND,
                capacity: 32,
            }
        );
    }
}

/// 本物の device へ描画を投入する試験。画素は読まない。`--ignored` を付けたときだけ走る。
#[cfg(test)]
mod device_tests {
    use std::time::{Duration, Instant};

    use fandhe_silicon_core::capability::BackendKind;
    #[cfg(feature = "fault-injection")]
    use fandhe_silicon_core::device::Device;
    use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::error::CompletionState;
    use fandhe_silicon_core::execution::{CommandQueue, ConstantBinding, PipelineHandle};
    use fandhe_silicon_core::graphics::{DepthFormat, GraphicsOps, PixelFormat};
    use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MemoryOps};
    use fandhe_silicon_core::query_set::{QuerySetDescriptor, QuerySetOps, QueryType};
    use fandhe_silicon_core::render_target::RenderTargetHandle;

    use super::super::open_device;
    use super::super::render_pipeline::render_pipeline_device_tests::admitted_render;
    use super::*;

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::Graphics,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    fn color(device: &VulkanDevice) -> RenderTargetHandle {
        device
            .create_offscreen_target(64, 32, PixelFormat::Rgba8Unorm)
            .expect("create_offscreen_target")
    }

    fn vertices(device: &VulkanDevice) -> BufferHandle {
        device.allocate(48, BufferUsage::STORAGE).expect("allocate")
    }

    fn wait(device: &VulkanDevice, token: SubmitToken) {
        let start = Instant::now();
        while device.poll(token) != CompletionState::Complete {
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "the submission did not complete in time"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// `target` に `buffer` の三角形を 1 つ描く記録先。
    fn triangle(
        device: &VulkanDevice,
        target: &RenderTargetHandle,
        pipeline: &PipelineHandle,
        buffer: &BufferHandle,
    ) -> RenderEncoder {
        let mut encoder = device.create_render_encoder(target);
        assert_eq!(device.draw(&mut encoder, pipeline, buffer, 3), Ok(()));
        encoder
    }

    /// 最後に使った投入の番号。バッファ、描画先の順。
    fn last_uses(
        device: &VulkanDevice,
        buffer: &BufferHandle,
        target: &RenderTargetHandle,
    ) -> (Option<u64>, Option<u64>) {
        let buffers = device.lock();
        (
            buffers.map[&buffer.__backend_id()].uses.newest(),
            buffers.targets.last_submission(target.__backend_id()),
        )
    }

    // REND-25, REND-94
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn recorded_draws_complete_and_mark_what_they_use() {
        let device = open();
        let depth_config = DepthConfig {
            format: DepthFormat::Depth32Float,
            clear_value: 1.0,
            compare: CompareFunction::Less,
            write_enabled: true,
        };
        let (paired, depth) = device
            .create_offscreen_target_with_depth(64, 32, PixelFormat::Rgba8Unorm, depth_config)
            .expect("create_offscreen_target_with_depth");
        let single = color(&device);
        let buffer = vertices(&device);
        assert_eq!(last_uses(&device, &buffer, &single), (None, None));

        let plain = admitted_render(&device, true, None);
        let encoder = triangle(&device, &single, &plain, &buffer);
        let first = device.submit_render(encoder, &[]).expect("submit_render");
        assert_eq!(first.sequence, 1);
        assert_eq!(last_uses(&device, &buffer, &single), (Some(1), Some(1)));
        assert!(device.renders.recorded(1).is_none());

        let with_depth = admitted_render(&device, false, Some(DepthFormat::Depth32Float));
        let mut encoder = device.create_render_encoder_with_depth(&paired, &depth, [0.0; 4]);
        let bytes = [0_u8; 64];
        let constants = [ConstantBinding::new(1, &bytes)];
        for _ in 0..2 {
            assert_eq!(
                device.draw_ex(&mut encoder, &with_depth, &buffer, 3, &constants),
                Ok(())
            );
        }
        let second = device.submit_render(encoder, &[]).expect("submit_render");
        assert_eq!(second.sequence, 2);
        assert_eq!(last_uses(&device, &buffer, &paired), (Some(2), Some(2)));
        assert_eq!(last_uses(&device, &buffer, &depth), (Some(2), Some(2)));
        let written_by = [&single, &paired, &depth]
            .map(|target| device.lock().targets.written_by(target.__backend_id()));
        assert_eq!(written_by, [Some(1), Some(2), None]);
        wait(&device, second);
        assert_eq!(device.poll(first), CompletionState::Complete);
    }

    // REND-25
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn an_encoder_without_draws_is_submitted() {
        let device = open();
        let target = color(&device);
        let encoder = device.create_render_encoder(&target);
        let token = device.submit_render(encoder, &[]).expect("submit_render");
        wait(&device, token);
        device.destroy_offscreen_target(target);
        assert_eq!(device.pending_release_count(), Some(0));
    }

    /// 投入の前に手放した頂点バッファ・描画先・深度の描画先は、何も積まずに拒む。番号は飛ばず、後の投入は通る。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn resources_released_before_the_submission_are_rejected() {
        let device = open();
        let pipeline = admitted_render(&device, true, None);
        let target = color(&device);
        let (kept, released) = (vertices(&device), vertices(&device));
        let mut encoder = triangle(&device, &target, &pipeline, &kept);
        assert_eq!(device.draw(&mut encoder, &pipeline, &released, 3), Ok(()));
        device.free(released);
        assert_eq!(
            device.submit_render(encoder, &[]).err(),
            Some(invalid("a recorded buffer was freed before submit"))
        );
        let config = DepthConfig {
            format: DepthFormat::Depth32Float,
            clear_value: 1.0,
            compare: CompareFunction::Less,
            write_enabled: true,
        };
        let (paired, depth) = device
            .create_offscreen_target_with_depth(64, 32, PixelFormat::Rgba8Unorm, config)
            .expect("create_offscreen_target_with_depth");
        let encoder = device.create_render_encoder_with_depth(&paired, &depth, [0.0; 4]);
        device.destroy_offscreen_target(depth);
        let destroyed = invalid("a recorded render target was destroyed before submit");
        assert_eq!(
            device.submit_render(encoder, &[]).err(),
            Some(destroyed.clone())
        );
        let gone = color(&device);
        let encoder = triangle(&device, &gone, &pipeline, &kept);
        device.destroy_offscreen_target(gone);
        assert_eq!(device.submit_render(encoder, &[]).err(), Some(destroyed));

        assert_eq!(last_uses(&device, &kept, &target), (None, None));
        let encoder = triangle(&device, &target, &pipeline, &kept);
        let token = device.submit_render(encoder, &[]).expect("submit_render");
        assert_eq!(token.sequence, 1);
        wait(&device, token);
    }

    // REND-26
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn foreign_and_rejected_encoders_and_semaphores_are_rejected_in_order() {
        let (device, other) = (open(), open());
        let target = color(&device);
        let semaphore = [ImportedSemaphoreHandle::__backend_new(1)];
        let foreign = other.create_render_encoder(&target);
        assert_eq!(
            device.submit_render(foreign, &semaphore).err(),
            Some(ContractError::DeviceMismatch)
        );
        let foreign_target = color(&other);
        let rejected = device.create_render_encoder(&foreign_target);
        assert_eq!(
            device.submit_render(rejected, &semaphore).err(),
            Some(ContractError::DeviceMismatch)
        );
        let encoder = device.create_render_encoder(&target);
        assert_eq!(
            device.submit_render(encoder, &semaphore).err(),
            Some(unknown(OP, "ImportedSemaphoreHandle"))
        );
        let encoder = device.create_render_encoder(&target);
        let token = device.submit_render(encoder, &[]).expect("submit_render");
        assert_eq!(token.sequence, 1);
        wait(&device, token);
    }

    /// 終わったと確かめていない問合せの解決先を頂点バッファに使う投入は、何も積まずに拒む。番号は付かず飛ばない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn an_unconfirmed_resolve_destination_is_rejected() {
        let device = open();
        let desc = QuerySetDescriptor::new(QueryType::Timestamp, 1);
        let set = match device.create_query_set(&desc) {
            Ok(set) => set,
            // タイムスタンプを使えない device では、解決先を作れないので確かめない。
            Err(error) => {
                assert_eq!(error, super::super::unsupported("create_query_set"));
                return;
            }
        };
        let pipeline = admitted_render(&device, true, None);
        let target = color(&device);
        let buffer = device
            .allocate(48, BufferUsage::STORAGE | BufferUsage::QUERY_RESOLVE)
            .expect("allocate");
        let mut commands = device.create_encoder();
        assert_eq!(
            QuerySetOps::write_timestamp(&device, &mut commands, &set, 0),
            Ok(())
        );
        assert_eq!(
            device.resolve_query_set(&mut commands, &set, 0, 1, &buffer, 0),
            Ok(())
        );
        // この印は、拒否を確かめ終わるまで `poll`・待ちに渡さない。
        let resolve = device.submit(commands, &[]).expect("submit");
        let unconfirmed = device
            .lock()
            .resolves
            .check_submission(&[RecordedUse::Buffers(&[buffer.__backend_id()])])
            .expect_err("the destination is not confirmed");
        let before = last_uses(&device, &buffer, &target);
        let encoder = triangle(&device, &target, &pipeline, &buffer);
        assert_eq!(device.submit_render(encoder, &[]).err(), Some(unconfirmed));
        assert_eq!(last_uses(&device, &buffer, &target), before);

        wait(&device, resolve);
        let encoder = triangle(&device, &target, &pipeline, &buffer);
        let token = device.submit_render(encoder, &[]).expect("submit_render");
        assert_eq!(token.sequence, resolve.sequence + 1);
        wait(&device, token);
    }

    /// 門で止めた投入が使う頂点バッファと描画先は、手放しても、投入が終わるまで解放しない。
    #[cfg(feature = "fault-injection")]
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn resources_in_use_are_released_after_the_submission() {
        use fandhe_silicon_core::fault::{HookFault, inject};

        let device = open();
        let pipeline = admitted_render(&device, true, None);
        let (target, buffer) = (color(&device), vertices(&device));
        let encoder = triangle(&device, &target, &pipeline, &buffer);
        assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
        let token = device.submit_render(encoder, &[]).expect("submit_render");
        device.free(buffer);
        device.destroy_offscreen_target(target);
        assert_eq!(device.pending_release_count(), Some(2));
        assert_eq!(device.poll(token), CompletionState::Pending);
        assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
        wait(&device, token);
        assert_eq!(device.pending_release_count(), Some(0));
    }

    /// 完了は、一般の投入と同じ `on_complete` と `wait_blocking` で待てる。
    // REND-25
    #[cfg(feature = "native-blocking-wait")]
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_render_token_works_with_on_complete_and_wait_blocking() {
        use std::sync::mpsc::channel;

        let device = open();
        let target = color(&device);
        let (sender, receiver) = channel();
        let encoder = device.create_render_encoder(&target);
        let token = device.submit_render(encoder, &[]).expect("submit_render");
        let notify = Box::new(move |state| sender.send(state).expect("send"));
        device.on_complete(token, notify);
        let limit = Duration::from_secs(30);
        assert_eq!(device.wait_blocking(token, Some(limit)), Ok(()));
        assert_eq!(device.poll(token), CompletionState::Complete);
        assert_eq!(receiver.recv_timeout(limit), Ok(CompletionState::Complete));
    }

    /// 同じ描画先へ続けて投入し、間に頂点バッファを塗りつぶす投入を挟んでも、番号の順に全部が完了する。
    // REND-94
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn submissions_to_one_target_complete_in_order() {
        let device = open();
        let pipeline = admitted_render(&device, true, None);
        let target = color(&device);
        let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD;
        let buffer = device.allocate(48, usage).expect("allocate");
        let mut tokens = Vec::new();
        for _ in 0..4 {
            let encoder = triangle(&device, &target, &pipeline, &buffer);
            tokens.push(device.submit_render(encoder, &[]).expect("submit_render"));
            let mut clear = device.create_encoder();
            assert_eq!(device.clear_buffer(&mut clear, &buffer, 0, 48), Ok(()));
            tokens.push(device.submit(clear, &[]).expect("submit"));
        }
        let sequences: Vec<u64> = tokens.iter().map(|token| token.sequence).collect();
        assert_eq!(sequences, (1..=8).collect::<Vec<_>>());
        wait(&device, tokens[7]);
        for token in tokens {
            assert_eq!(device.poll(token), CompletionState::Complete);
        }
    }

    /// 終わった投入のセットは回収して使い回すので、上限より多い頂点バッファを順に描ける。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn finished_submissions_free_their_descriptor_sets() {
        let device = open();
        let pipeline = admitted_render(&device, true, None);
        let target = color(&device);
        for _ in 0..=RENDER_DESC_SET_CAPACITY {
            let encoder = triangle(&device, &target, &pipeline, &vertices(&device));
            let token = device.submit_render(encoder, &[]).expect("submit_render");
            wait(&device, token);
        }
    }

    /// 門で止めた投入の頂点バッファも上限に数える。投入が終わると、次の `draw` が回収して数え直す。
    #[cfg(feature = "fault-injection")]
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn unfinished_submissions_count_toward_the_set_capacity() {
        use fandhe_silicon_core::fault::{HookFault, inject};

        let device = open();
        let pipeline = admitted_render(&device, true, None);
        let target = color(&device);
        let buffers: Vec<_> = (0..=RENDER_DESC_SET_CAPACITY)
            .map(|_| vertices(&device))
            .collect();
        let (over, within) = buffers.split_last().expect("buffers");
        let mut encoder = device.create_render_encoder(&target);
        for buffer in within {
            assert_eq!(device.draw(&mut encoder, &pipeline, buffer, 3), Ok(()));
        }
        assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
        device.submit_render(encoder, &[]).expect("submit_render");
        let mut next = device.create_render_encoder(&target);
        let full = Err(ContractError::CapacityExceeded {
            op: "draw",
            backend: BACKEND,
            capacity: RENDER_DESC_SET_CAPACITY,
        });
        assert_eq!(device.draw(&mut next, &pipeline, over, 3), full);
        assert_eq!(device.draw(&mut next, &pipeline, &within[0], 3), Ok(()));
        assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
        let start = Instant::now();
        // 回収前の容量超過だけを再試行し、ほかの失敗はここで落とす。
        loop {
            match device.draw(&mut next, &pipeline, over, 3) {
                Ok(()) => break,
                failed => assert_eq!(failed, full),
            }
            assert!(start.elapsed() < Duration::from_secs(30), "never reclaimed");
            std::thread::sleep(Duration::from_millis(1));
        }
        let token = device.submit_render(next, &[]).expect("submit_render");
        wait(&device, token);
    }

    /// 下位の投入の失敗は、使用の番号を付けず、通し番号を飛ばさない。`VK_ERROR_DEVICE_LOST` は device をロストへ移す。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_failed_queue_submit_marks_nothing() {
        let device = open();
        let pipeline = admitted_render(&device, true, None);
        let (target, buffer) = (color(&device), vertices(&device));
        let fail = |code: Option<vk::Result>| {
            let mut table = device.injected_results.lock().expect("injected_results");
            table.clear();
            table.extend(code.map(|code| ("queue_submit", code)));
        };
        fail(Some(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY));
        let encoder = triangle(&device, &target, &pipeline, &buffer);
        let failed = device.submit_render(encoder, &[]).err();
        assert!(
            matches!(
                failed,
                Some(ContractError::BackendFailure {
                    op: "queue_submit",
                    ..
                })
            ),
            "{failed:?}"
        );
        assert_eq!(last_uses(&device, &buffer, &target), (None, None));
        let written_by = device.lock().targets.written_by(target.__backend_id());
        assert_eq!(written_by, None);
        fail(None);
        let encoder = triangle(&device, &target, &pipeline, &buffer);
        let token = device.submit_render(encoder, &[]).expect("submit_render");
        assert_eq!(token.sequence, 1);
        wait(&device, token);

        fail(Some(vk::Result::ERROR_DEVICE_LOST));
        let before = device.current_generation();
        let encoder = triangle(&device, &target, &pipeline, &buffer);
        let lost = device.submit_render(encoder, &[]).err();
        let generation = device.current_generation();
        assert_ne!(generation, before);
        assert_eq!(lost, Some(ContractError::DeviceLost { generation }));
    }

    /// 模擬のロストの後は、記録先の内容を見ずに今の世代の `DeviceLost`。
    #[cfg(feature = "fault-injection")]
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn after_a_simulated_loss_submission_returns_device_lost() {
        use fandhe_silicon_core::error::DeviceLostReason;
        use fandhe_silicon_core::fault::{HookFault, inject};

        let device = open();
        let target = color(&device);
        let encoder = device.create_render_encoder(&target);
        let fault = HookFault::DeviceLost(DeviceLostReason::Unknown);
        assert_eq!(inject(device.fault_hooks(), fault), Ok(()));
        assert_eq!(
            device.submit_render(encoder, &[]).err(),
            Some(ContractError::DeviceLost {
                generation: device.current_generation()
            })
        );
    }
}
