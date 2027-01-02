//! 描画の比較の行を wgpu で描く腕（TASK-855 のポインタ）。
//!
//! 入力・正解の画像・記録の行は core の `parity::draw_gate_inputs`。bin `draw-gate-wgpu` が
//! [`run_draw_gate`] を呼ぶ。描き方と流し方は `docs/draw-gate.md`。

use std::fmt;
use std::ops::Range;
use std::sync::mpsc;

use fandhe_silicon_core::parity::cpu_reference::ReferenceError;
use fandhe_silicon_core::parity::draw_gate_inputs::{
    DRAW_GATE_CLEAR_COLOR, DRAW_GATE_FRAME_COUNT, DRAW_GATE_HEIGHT, DRAW_GATE_VERTEX_STRIDE,
    DRAW_GATE_WIDTH, DrawGateArm, DrawGateCompareError, DrawGateComparison, DrawGateRecord,
    DrawGateRow, DrawGateValidation, draw_gate_vertex_bytes,
};
use wgpu::util::RenderEncoder;

use crate::device::{ErrorWatch, block_on};

/// 描画の WGSL。
pub const DRAW_GATE_WGSL: &str = include_str!("shaders/draw_gate.wgsl");
/// [`DRAW_GATE_WGSL`] の、パイプラインの番号ごとの頂点の入口の名前。
pub const DRAW_GATE_VERTEX_ENTRIES: [&str; 2] = ["vs_pipeline0", "vs_pipeline1"];
/// [`DRAW_GATE_WGSL`] のフラグメントの入口の名前。
pub const DRAW_GATE_FRAGMENT_ENTRY: &str = "fs_main";
/// 間接描画の引数 1 件のバイト数（`u32` 4 個）。
pub const DRAW_GATE_INDIRECT_STRIDE: usize = 16;

const VERTEX_COUNT: u32 = 3;
const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// 1 行のバイト数。256 の倍数なので、texture から buffer への写しに詰め物が要らない。
const ROW_BYTES: u32 = DRAW_GATE_WIDTH * 4;
const _: () = assert!(ROW_BYTES.is_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT));
const IMAGE_BYTES: usize = ROW_BYTES as usize * DRAW_GATE_HEIGHT as usize;

/// wgpu の腕。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WgpuDrawArm {
    /// 描画ごとに `draw` を呼ぶ。
    W1,
    /// [`Self::W1`] と同じ列を render bundle に 1 回記録し、毎フレーム実行する。
    W2,
    /// 組が同じ描画の区間ごとに `multi_draw_indirect` を呼ぶ。
    W3,
}

impl WgpuDrawArm {
    /// 全部の腕。並びは固定。
    pub const ALL: [Self; 3] = [Self::W1, Self::W2, Self::W3];

    /// 記録の行に書く腕。
    pub const fn arm(self) -> DrawGateArm {
        match self {
            Self::W1 => DrawGateArm::W1,
            Self::W2 => DrawGateArm::W2,
            Self::W3 => DrawGateArm::W3,
        }
    }

    /// 記録の行の綴りが一致する腕。wgpu の腕でなければ `None`。
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|arm| arm.arm().name() == name)
    }
}

/// 検証の指定に対応する instance の旗。
pub fn instance_flags(validation: DrawGateValidation) -> wgpu::InstanceFlags {
    match validation {
        DrawGateValidation::Enabled => wgpu::InstanceFlags::debugging(),
        DrawGateValidation::Disabled => wgpu::InstanceFlags::empty(),
    }
}

/// device に要求する機能。
pub fn required_features(arm: WgpuDrawArm) -> wgpu::Features {
    match arm {
        WgpuDrawArm::W1 | WgpuDrawArm::W2 => wgpu::Features::empty(),
        WgpuDrawArm::W3 => wgpu::Features::INDIRECT_FIRST_INSTANCE,
    }
}

/// アダプタの機能が、腕を描くのに足りるか。
///
/// どの腕も、頂点の段の storage と、0 でない開始の instance（Metal では `BASE_VERTEX` が表す）が要る。
pub fn adapter_meets_requirements(
    arm: WgpuDrawArm,
    features: wgpu::Features,
    downlevel: wgpu::DownlevelFlags,
) -> bool {
    let mut flags = wgpu::DownlevelFlags::VERTEX_STORAGE | wgpu::DownlevelFlags::BASE_VERTEX;
    if arm == WgpuDrawArm::W3 {
        flags |= wgpu::DownlevelFlags::INDIRECT_EXECUTION;
    }
    features.contains(required_features(arm)) && downlevel.contains(flags)
}

/// 組が同じ描画の区間と、その区間で使うパイプラインと頂点バッファの番号。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrawGroup {
    /// 描画の番号の区間。
    pub draws: Range<u32>,
    /// パイプラインの番号（0 か 1）。
    pub pipeline: usize,
    /// 頂点バッファの番号（0 か 1）。
    pub vertex_buffer: usize,
}

/// 1 行の描画の並び。3 つの腕はこれだけから命令を作る。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrawPlan {
    groups: Vec<DrawGroup>,
    first_instances: Vec<u32>,
}

impl DrawPlan {
    /// 行の描画の並びを作る。エラー: 大きさがあふれる、または確保に失敗。
    pub fn new(row: DrawGateRow) -> Result<Self, ReferenceError> {
        let runs = row.state_runs()?;
        let mut groups = Vec::new();
        groups.try_reserve_exact(runs.len())?;
        groups.extend(runs.into_iter().map(|draws| DrawGroup {
            pipeline: usize::from(row.pipeline_index(draws.start)),
            vertex_buffer: usize::from(row.vertex_buffer_index(draws.start)),
            draws,
        }));
        let count = usize::try_from(row.draws()).map_err(|_| ReferenceError::SizeOverflow)?;
        let mut first_instances = Vec::new();
        first_instances.try_reserve_exact(count)?;
        // `data_position` は描画の数より小さい番号では必ず値を返す。
        first_instances.extend((0..row.draws()).filter_map(|i| row.data_position(i)));
        Ok(Self {
            groups,
            first_instances,
        })
    }

    /// 区間の列。描画の順で、隙間と重なりはない。
    pub fn groups(&self) -> &[DrawGroup] {
        &self.groups
    }

    /// 描画の順に並ぶ、各描画の開始の instance（描画ごとのデータの位置）。
    pub fn first_instances(&self) -> &[u32] {
        &self.first_instances
    }

    /// 間接描画の引数。描画の順に、頂点の数・instance の数・開始の頂点・開始の instance。
    ///
    /// エラー: 大きさがあふれる、または確保に失敗。
    pub fn indirect_bytes(&self) -> Result<Vec<u8>, ReferenceError> {
        let len = self
            .first_instances
            .len()
            .checked_mul(DRAW_GATE_INDIRECT_STRIDE)
            .ok_or(ReferenceError::SizeOverflow)?;
        let mut out = Vec::new();
        out.try_reserve_exact(len)?;
        for &first_instance in &self.first_instances {
            for word in [VERTEX_COUNT, 1, 0, first_instance] {
                out.extend_from_slice(&word.to_ne_bytes());
            }
        }
        Ok(out)
    }
}

/// 腕の実行の失敗。文言は固定の英語で、アダプタの名前・wgpu のエラーの中身を含まない。
#[derive(Debug)]
#[non_exhaustive]
pub enum DrawGateRunError {
    /// 使える背後実装のアダプタが無い。
    NoAdapter,
    /// アダプタが腕に要る機能を持たない。
    MissingRequirements,
    /// device の要求に失敗した。
    RequestDevice,
    /// 作成または投入が wgpu の検証・確保で拒否された。
    Validation,
    /// 画像の読み戻しに失敗した。
    Readback,
    /// 入力の列を作れなかった。
    Input(ReferenceError),
    /// 正解の画像との比べができなかった。
    Compare(DrawGateCompareError),
}

impl fmt::Display for DrawGateRunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoAdapter => "no adapter is available",
            Self::MissingRequirements => "the adapter lacks a required feature",
            Self::RequestDevice => "device request failed",
            Self::Validation => "wgpu rejected a creation or submission",
            Self::Readback => "image readback failed",
            Self::Input(_) => "the draw inputs could not be built",
            Self::Compare(_) => "the image could not be compared",
        })
    }
}

impl std::error::Error for DrawGateRunError {}

impl From<ReferenceError> for DrawGateRunError {
    fn from(error: ReferenceError) -> Self {
        Self::Input(error)
    }
}

impl From<DrawGateCompareError> for DrawGateRunError {
    fn from(error: DrawGateCompareError) -> Self {
        Self::Compare(error)
    }
}

/// 全部の行の全フレームを `arm` で描き、記録と比べの結果を行・フレームの順に返す。
///
/// 背後実装は macOS では Metal、ほかの OS では Vulkan。環境変数による上書きは読まない。
/// wgpu のエラーなどの失敗が 1 件でもあれば全体が `Err` で、途中までの結果は返さない。
/// 正解と違うだけならエラーにしない（比べの結果で分かる）。
pub fn run_draw_gate(
    arm: WgpuDrawArm,
    validation: DrawGateValidation,
    rows: &[DrawGateRow],
) -> Result<Vec<(DrawGateRecord, DrawGateComparison)>, DrawGateRunError> {
    let (device, queue) = open_device(arm, validation)?;
    let mut out = Vec::new();
    for &row in rows {
        let watch = ErrorWatch::start(&device);
        let drawn = draw_row(&device, &queue, arm, validation, row, &mut out);
        // 読み戻しなどの失敗より、wgpu が拒んだことを先に返す。
        if watch.failed(&device) {
            return Err(DrawGateRunError::Validation);
        }
        drawn?;
    }
    Ok(out)
}

/// アダプタを選び、要る機能が無ければ device を要求する前に失敗する。
fn open_device(
    arm: WgpuDrawArm,
    validation: DrawGateValidation,
) -> Result<(wgpu::Device, wgpu::Queue), DrawGateRunError> {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    // 既定の旗はビルドの形で変わるので、必ず上書きする。
    descriptor.flags = instance_flags(validation);
    descriptor.backends = if cfg!(target_os = "macos") {
        wgpu::Backends::METAL
    } else {
        wgpu::Backends::VULKAN
    };
    let instance = wgpu::Instance::new(descriptor);
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .map_err(|_| DrawGateRunError::NoAdapter)?;
    let downlevel = adapter.get_downlevel_capabilities().flags;
    if !adapter_meets_requirements(arm, adapter.features(), downlevel) {
        return Err(DrawGateRunError::MissingRequirements);
    }
    block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("draw-gate"),
        required_features: required_features(arm),
        ..Default::default()
    }))
    .map_err(|_| DrawGateRunError::RequestDevice)
}

/// 1 行の描画に要る、作り終えた物。
struct RowResources {
    pipelines: [wgpu::RenderPipeline; 2],
    vertex_buffers: [wgpu::Buffer; 2],
    bind_group: wgpu::BindGroup,
    data: wgpu::Buffer,
    color: wgpu::Texture,
    readback: wgpu::Buffer,
}

/// 腕ごとに、行の頭で 1 回だけ作る物。
enum ArmCommands {
    Direct,
    Bundle(wgpu::RenderBundle),
    Indirect(wgpu::Buffer),
}

/// 1 行の全フレームを同じ描画先に描き、記録を `out` に足す。
fn draw_row(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    arm: WgpuDrawArm,
    validation: DrawGateValidation,
    row: DrawGateRow,
    out: &mut Vec<(DrawGateRecord, DrawGateComparison)>,
) -> Result<(), DrawGateRunError> {
    let plan = DrawPlan::new(row)?;
    let resources = create_resources(device, queue, row)?;
    let commands = match arm {
        WgpuDrawArm::W1 => ArmCommands::Direct,
        WgpuDrawArm::W2 => ArmCommands::Bundle(record_bundle(device, &resources, &plan)),
        WgpuDrawArm::W3 => {
            let bytes = plan.indirect_bytes()?;
            let args = create_buffer(
                device,
                bytes.len() as u64,
                wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_DST,
            );
            queue.write_buffer(&args, 0, &bytes);
            ArmCommands::Indirect(args)
        }
    };
    let view = resources.color.create_view(&Default::default());
    for frame in 0..DRAW_GATE_FRAME_COUNT {
        let dynamic = row.frame_data_bytes(frame)?;
        if !dynamic.is_empty() {
            queue.write_buffer(&resources.data, 0, &dynamic);
        }
        submit_frame(device, queue, &resources, &view, &commands, &plan);
        let image = read_back(device, &resources.readback)?;
        let record = DrawGateRecord::new(arm.arm(), row, frame, validation, &image)?;
        out.try_reserve(1).map_err(ReferenceError::from)?;
        out.push(record);
    }
    Ok(())
}

fn create_buffer(device: &wgpu::Device, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("draw-gate"),
        size,
        usage,
        mapped_at_creation: false,
    })
}

fn extent() -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: DRAW_GATE_WIDTH,
        height: DRAW_GATE_HEIGHT,
        depth_or_array_layers: 1,
    }
}

/// パイプライン・buffer・描画先を作り、頂点と最初のデータを書き込む。
fn create_resources(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    row: DrawGateRow,
) -> Result<RowResources, ReferenceError> {
    let vertex_buffers = [0, 1].map(|mark| {
        let bytes = draw_gate_vertex_bytes(mark);
        let buffer = create_buffer(
            device,
            bytes.len() as u64,
            wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        );
        queue.write_buffer(&buffer, 0, &bytes);
        buffer
    });
    let initial = row.initial_data_bytes()?;
    let data = create_buffer(
        device,
        initial.len() as u64,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
    );
    queue.write_buffer(&data, 0, &initial);
    let readback = create_buffer(
        device,
        IMAGE_BYTES as u64,
        wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
    );
    let color = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("draw-gate"),
        size: extent(),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: TARGET_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });

    let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("draw-gate"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("draw-gate"),
        layout: &bind_group_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: data.as_entire_binding(),
        }],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("draw-gate"),
        bind_group_layouts: &[Some(&bind_group_layout)],
        immediate_size: 0,
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("draw-gate"),
        source: wgpu::ShaderSource::Wgsl(DRAW_GATE_WGSL.into()),
    });
    let attributes = [
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x2,
            offset: 0,
            shader_location: 0,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Uint32,
            offset: 8,
            shader_location: 1,
        },
    ];
    let pipelines = DRAW_GATE_VERTEX_ENTRIES.map(|entry| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("draw-gate"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: DRAW_GATE_VERTEX_STRIDE as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attributes,
                })],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(DRAW_GATE_FRAGMENT_ENTRY),
                compilation_options: Default::default(),
                targets: &[Some(TARGET_FORMAT.into())],
            }),
            multiview_mask: None,
            cache: None,
        })
    });
    Ok(RowResources {
        pipelines,
        vertex_buffers,
        bind_group,
        data,
        color,
        readback,
    })
}

/// 区間の頭の状態を設定する。
fn set_group<'a>(
    encoder: &mut impl RenderEncoder<'a>,
    resources: &'a RowResources,
    group: &DrawGroup,
) {
    encoder.set_pipeline(&resources.pipelines[group.pipeline]);
    encoder.set_vertex_buffer(
        0,
        Some(resources.vertex_buffers[group.vertex_buffer].slice(..)),
    );
}

/// 描画ごとの `draw` を積む（W1 のパスと W2 の bundle が共有する）。
fn encode_draws<'a>(
    encoder: &mut impl RenderEncoder<'a>,
    resources: &'a RowResources,
    plan: &DrawPlan,
) {
    encoder.set_bind_group(0, Some(&resources.bind_group), &[]);
    for group in plan.groups() {
        set_group(encoder, resources, group);
        let draws = group.draws.start as usize..group.draws.end as usize;
        for &first in &plan.first_instances()[draws] {
            encoder.draw(0..VERTEX_COUNT, first..first + 1);
        }
    }
}

fn record_bundle(
    device: &wgpu::Device,
    resources: &RowResources,
    plan: &DrawPlan,
) -> wgpu::RenderBundle {
    let mut encoder = device.create_render_bundle_encoder(&wgpu::RenderBundleEncoderDescriptor {
        label: Some("draw-gate"),
        color_formats: &[Some(TARGET_FORMAT)],
        depth_stencil: None,
        sample_count: 1,
        multiview: None,
    });
    encode_draws(&mut encoder, resources, plan);
    encoder.finish(&wgpu::RenderBundleDescriptor {
        label: Some("draw-gate"),
    })
}

/// 消去してから描き、読み戻し用の buffer への写しまでを 1 回で投入する。
fn submit_frame(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    resources: &RowResources,
    view: &wgpu::TextureView,
    commands: &ArmCommands,
    plan: &DrawPlan,
) {
    let [r, g, b, a] = DRAW_GATE_CLEAR_COLOR.map(f64::from);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("draw-gate"),
    });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("draw-gate"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        match commands {
            ArmCommands::Direct => encode_draws(&mut pass, resources, plan),
            ArmCommands::Bundle(bundle) => pass.execute_bundles([bundle]),
            ArmCommands::Indirect(args) => {
                pass.set_bind_group(0, &resources.bind_group, &[]);
                for group in plan.groups() {
                    set_group(&mut pass, resources, group);
                    let offset = u64::from(group.draws.start) * DRAW_GATE_INDIRECT_STRIDE as u64;
                    pass.multi_draw_indirect(args, offset, group.draws.end - group.draws.start);
                }
            }
        }
    }
    encoder.copy_texture_to_buffer(
        resources.color.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &resources.readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(ROW_BYTES),
                rows_per_image: None,
            },
        },
        extent(),
    );
    queue.submit([encoder.finish()]);
}

/// 期限なしで完了を待ち、画像を写して返す。buffer は次のフレームのために unmap する。
fn read_back(device: &wgpu::Device, readback: &wgpu::Buffer) -> Result<Vec<u8>, DrawGateRunError> {
    let (tx, rx) = mpsc::channel();
    readback.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        })
        .map_err(|_| DrawGateRunError::Readback)?;
    if !matches!(rx.try_recv(), Ok(Ok(()))) {
        return Err(DrawGateRunError::Readback);
    }
    let mut out = Vec::new();
    {
        let view = readback
            .slice(..)
            .get_mapped_range()
            .map_err(|_| DrawGateRunError::Readback)?;
        out.try_reserve_exact(view.len())
            .map_err(ReferenceError::from)?;
        out.extend_from_slice(&view);
    }
    readback.unmap();
    Ok(out)
}
