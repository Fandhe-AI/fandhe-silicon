//! 描画の参照の画像を wgpu で作る経路（TASK-164 のポインタ）。
//!
//! 入力（頂点と行列のバイト列・描画先の大きさ・消去の値）は
//! `fandhe_silicon_core::parity::draw_inputs` のものをそのまま使い、同じ入力で描く側と照らせるように
//! 画像と一緒にファイルへ書く。bin `scene-reference` が [`write_scene_reference`] を呼ぶ。
//! 描くのは 2 枚で、深度つき（`Depth32Float`・`Less`・書き込みあり）と深度なし。
//! 画像は `Rgba8Unorm`、行優先で行の間に詰め物なし。

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use fandhe_silicon_core::parity::draw_inputs::{
    DRAW_CLEAR_COLOR, DRAW_CLEAR_DEPTH, DRAW_NORMAL_OFFSET, DRAW_TARGET_HEIGHT, DRAW_TARGET_WIDTH,
    DRAW_VERTEX_COUNT, DRAW_VERTEX_STRIDE, draw_matrix_bytes, draw_vertex_bytes,
};

use crate::device::{ErrorWatch, block_on};

/// 描画の WGSL。
pub const SCENE_WGSL: &str = include_str!("shaders/scene.wgsl");
/// [`SCENE_WGSL`] の頂点の入口の名前。
pub const SCENE_VERTEX_ENTRY: &str = "vs_main";
/// [`SCENE_WGSL`] のフラグメントの入口の名前。
pub const SCENE_FRAGMENT_ENTRY: &str = "fs_main";

/// 深度つきで描いた画像のファイル名。
pub const DEPTH_IMAGE_FILE: &str = "depth.rgba";
/// 深度なしで描いた画像のファイル名。
pub const NO_DEPTH_IMAGE_FILE: &str = "no-depth.rgba";
/// 描画に使った頂点のバイト列のファイル名。
pub const VERTEX_FILE: &str = "vertices.bin";
/// 描画に使った行列のバイト列のファイル名。
pub const MATRIX_FILE: &str = "matrix.bin";

/// 1 行のバイト数。256 の倍数なので、texture から buffer への写しに詰め物が要らない。
const ROW_BYTES: u32 = DRAW_TARGET_WIDTH * 4;
const _: () = assert!(ROW_BYTES.is_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT));
/// 1 枚の画像のバイト数。
pub const IMAGE_BYTES: usize = ROW_BYTES as usize * DRAW_TARGET_HEIGHT as usize;

/// 読み戻しの完了を待つ期限。
const WAIT_TIMEOUT: Duration = Duration::from_secs(60);

/// 描画に使う wgpu の背後実装。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneBackend {
    /// 参照の画像を作る背後実装。
    Metal,
    /// Metal の無い環境で、この経路が動くことを確かめるための背後実装。
    Vulkan,
}

/// 描いた 2 枚の画像。どちらも [`IMAGE_BYTES`] バイト。
#[derive(Debug)]
pub struct SceneImages {
    /// 深度つき。
    pub with_depth: Vec<u8>,
    /// 深度なし。
    pub without_depth: Vec<u8>,
}

/// 描画と書き出しの失敗。文言は固定の英語で、パス・アダプタの名前・wgpu のエラーの中身を含まない。
#[derive(Debug)]
#[non_exhaustive]
pub enum SceneError {
    /// 書き出す先のファイルが既にある。
    OutputExists,
    /// 書き出す先がディレクトリでない・無い、またはファイルの確かめ・作成・書き込みに失敗した。
    Write,
    /// 入力の列の確保に失敗した。
    Input,
    /// 指定の背後実装の使えるアダプタが無い。
    NoAdapter,
    /// device の要求に失敗した。
    RequestDevice,
    /// 作成または投入が wgpu の検証・確保で拒否された。
    Validation,
    /// 画像の読み戻しに失敗した。
    Readback,
    /// 投入の完了を待つ期限が切れた。
    Timeout,
}

impl std::fmt::Display for SceneError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            Self::OutputExists => "an output file already exists",
            Self::Write => "the output files could not be written",
            Self::Input => "the draw inputs could not be allocated",
            Self::NoAdapter => "no adapter is available",
            Self::RequestDevice => "device request failed",
            Self::Validation => "wgpu rejected a creation or submission",
            Self::Readback => "image readback failed",
            Self::Timeout => "timed out waiting for the submission",
        };
        f.write_str(text)
    }
}

impl std::error::Error for SceneError {}

/// 2 枚の画像と、使った頂点・行列のバイト列を `dir`（既にあるディレクトリ）へ書く。
///
/// `dir` が無いかディレクトリでなければ [`SceneError::Write`] を、
/// 4 つのファイル名のどれかが既にあれば、device に触れる前に [`SceneError::OutputExists`] を返し、
/// どちらも何も書かない。ファイルは新規作成だけで開くので、上書きしない。途中の書き込みの失敗では、
/// それまでに書いたファイルが残る。
pub fn write_scene_reference(dir: &Path, backend: SceneBackend) -> Result<(), SceneError> {
    // 無い先へ描いてから書き込みで失敗しないよう、device より先に確かめる。
    if !fs::metadata(dir).is_ok_and(|m| m.is_dir()) {
        return Err(SceneError::Write);
    }
    let names = [
        DEPTH_IMAGE_FILE,
        NO_DEPTH_IMAGE_FILE,
        VERTEX_FILE,
        MATRIX_FILE,
    ];
    for name in names {
        // リンク先の無いリンクも「ある」と数えるため、リンクをたどらずに確かめる。
        match fs::symlink_metadata(dir.join(name)) {
            Ok(_) => return Err(SceneError::OutputExists),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Err(SceneError::Write),
        }
    }
    let vertices = draw_vertex_bytes().map_err(|_| SceneError::Input)?;
    let matrix = draw_matrix_bytes();
    let images = render(backend, &vertices, &matrix)?;
    let contents: [&[u8]; 4] = [
        &images.with_depth,
        &images.without_depth,
        &vertices,
        &matrix,
    ];
    for (name, bytes) in names.into_iter().zip(contents) {
        write_new(&dir.join(name), bytes)?;
    }
    Ok(())
}

/// 無いファイルを作って書く。
fn write_new(path: &Path, bytes: &[u8]) -> Result<(), SceneError> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| match e.kind() {
            io::ErrorKind::AlreadyExists => SceneError::OutputExists,
            _ => SceneError::Write,
        })?;
    file.write_all(bytes).map_err(|_| SceneError::Write)
}

/// 指定の背後実装で 2 枚を描いて読み戻す。
pub fn render_scene(backend: SceneBackend) -> Result<SceneImages, SceneError> {
    let vertices = draw_vertex_bytes().map_err(|_| SceneError::Input)?;
    render(backend, &vertices, &draw_matrix_bytes())
}

/// [`render_scene`] と [`write_scene_reference`] に共通の本体。
fn render(
    backend: SceneBackend,
    vertices: &[u8],
    matrix: &[u8],
) -> Result<SceneImages, SceneError> {
    let (device, queue) = open_device(backend)?;
    Ok(SceneImages {
        with_depth: draw(&device, &queue, vertices, matrix, true)?,
        without_depth: draw(&device, &queue, vertices, matrix, false)?,
    })
}

/// 指定の背後実装だけからアダプタを選ぶ。環境変数による背後実装の上書きは読まない。
fn open_device(backend: SceneBackend) -> Result<(wgpu::Device, wgpu::Queue), SceneError> {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = match backend {
        SceneBackend::Metal => wgpu::Backends::METAL,
        SceneBackend::Vulkan => wgpu::Backends::VULKAN,
    };
    let instance = wgpu::Instance::new(descriptor);
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .map_err(|_| SceneError::NoAdapter)?;
    block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("scene"),
        ..Default::default()
    }))
    .map_err(|_| SceneError::RequestDevice)
}

/// 1 枚を描いて読み戻す。`depth` が真なら深度の添付と深度の検査を足す。
fn draw(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    vertices: &[u8],
    matrix: &[u8],
    depth: bool,
) -> Result<Vec<u8>, SceneError> {
    let watch = ErrorWatch::start(device);
    let readback = build_and_submit(device, queue, vertices, matrix, depth);
    // 期限切れはここで返す（この先の `failed` は期限なしで待つ）。
    let mapped = map_and_wait(device, &readback)?;
    if watch.failed(device) {
        return Err(SceneError::Validation);
    }
    if !mapped {
        return Err(SceneError::Readback);
    }
    copy_mapped(&readback)
}

/// 描画先・パイプライン・束縛を作り、描画と読み戻し用の写しを 1 回で投入する。
fn build_and_submit(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    vertices: &[u8],
    matrix: &[u8],
    depth: bool,
) -> wgpu::Buffer {
    let buffer = |size: u64, usage: wgpu::BufferUsages| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene"),
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let vertex_buffer = buffer(
        vertices.len() as u64,
        wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
    );
    let uniform = buffer(
        matrix.len() as u64,
        wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    );
    let readback = buffer(
        IMAGE_BYTES as u64,
        wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
    );
    queue.write_buffer(&vertex_buffer, 0, vertices);
    queue.write_buffer(&uniform, 0, matrix);

    let extent = wgpu::Extent3d {
        width: DRAW_TARGET_WIDTH,
        height: DRAW_TARGET_HEIGHT,
        depth_or_array_layers: 1,
    };
    let texture = |format: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("scene"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    };
    let color = texture(
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
    );
    let color_view = color.create_view(&Default::default());
    let depth_view = depth.then(|| {
        texture(
            wgpu::TextureFormat::Depth32Float,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        )
        .create_view(&Default::default())
    });

    let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("scene"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("scene"),
        layout: &bind_group_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("scene"),
        bind_group_layouts: &[Some(&bind_group_layout)],
        immediate_size: 0,
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("scene"),
        source: wgpu::ShaderSource::Wgsl(SCENE_WGSL.into()),
    });
    let attribute = |offset: usize, shader_location: u32| wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x3,
        offset: offset as u64,
        shader_location,
    };
    let attributes = [attribute(0, 0), attribute(DRAW_NORMAL_OFFSET, 1)];
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("scene"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some(SCENE_VERTEX_ENTRY),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: DRAW_VERTEX_STRIDE as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &attributes,
            })],
        },
        // 既定は三角形の並びで、裏面を捨てない。
        primitive: Default::default(),
        depth_stencil: depth.then(|| wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some(SCENE_FRAGMENT_ENTRY),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
        }),
        multiview_mask: None,
        cache: None,
    });

    let [r, g, b, a] = DRAW_CLEAR_COLOR.map(f64::from);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("scene"),
    });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: depth_view.as_ref().map(|view| {
                wgpu::RenderPassDepthStencilAttachment {
                    view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(DRAW_CLEAR_DEPTH),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.set_vertex_buffer(0, vertex_buffer.slice(..));
        pass.draw(0..DRAW_VERTEX_COUNT as u32, 0..1);
    }
    encoder.copy_texture_to_buffer(
        color.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(ROW_BYTES),
                rows_per_image: None,
            },
        },
        extent,
    );
    queue.submit([encoder.finish()]);
    readback
}

/// 読み戻し用の buffer の map を頼み、期限つきで投入の完了を待つ。戻りは map できたか。
fn map_and_wait(device: &wgpu::Device, readback: &wgpu::Buffer) -> Result<bool, SceneError> {
    let (tx, rx) = mpsc::channel();
    readback.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(WAIT_TIMEOUT),
        })
        .map_err(wait_error)?;
    Ok(matches!(rx.try_recv(), Ok(Ok(()))))
}

/// 完了の待ちの失敗を分ける。期限切れは、読み戻しそのものの失敗と別の値にする。
fn wait_error(error: wgpu::PollError) -> SceneError {
    match error {
        wgpu::PollError::Timeout => SceneError::Timeout,
        wgpu::PollError::WrongSubmissionIndex(..) => SceneError::Readback,
    }
}

/// map 済みの buffer の中身を写して返す。
fn copy_mapped(readback: &wgpu::Buffer) -> Result<Vec<u8>, SceneError> {
    let view = readback
        .slice(..)
        .get_mapped_range()
        .map_err(|_| SceneError::Readback)?;
    if view.len() != IMAGE_BYTES {
        return Err(SceneError::Readback);
    }
    let mut out = Vec::new();
    out.try_reserve_exact(IMAGE_BYTES)
        .map_err(|_| SceneError::Readback)?;
    out.extend_from_slice(&view);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{SceneError, wait_error};

    #[test]
    fn a_wait_timeout_is_told_apart_from_a_readback_failure() {
        assert!(matches!(
            wait_error(wgpu::PollError::Timeout),
            SceneError::Timeout
        ));
        assert!(matches!(
            wait_error(wgpu::PollError::WrongSubmissionIndex(1, 0)),
            SceneError::Readback
        ));
    }
}
