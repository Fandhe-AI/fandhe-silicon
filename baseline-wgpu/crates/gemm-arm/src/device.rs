//! g3 のセル（cooperative matrix の WGSL）と、実行時に環境変数で受けて照らす WGSL のセルを wgpu の device で 1 つ流す経路。
//!
//! 実行時に受ける WGSL の経路は `run_g1`（検査ありのシェーダーの作成。この module の safe な関数）と
//! `run_g2`（検査を外したシェーダーの作成。橋の module の `unsafe fn`）で、違いはシェーダーの作成の口だけ。
//! 共通の本体は `pub(crate)` の `run_tiled` で、device の前の検査は `check_g2_request` と共通の `check_request`。
//! 同じ 2 つの WGSL を決めた回数だけ投入して時間を返す入口は `run_g1_perf` と橋の `run_g2_perf` で、本体は `run_tiled_series`。
//!
//! 門の run の枠 `fandhe_silicon_core::parity::gemm_gate` が渡す入力を詰めて GPU へ投入し、
//! 読み戻した出力を M×N に切り出して返す。枠は結果の比べだけを持ち、device にはこの module が触れる。
//! 要る機能が無いアダプタでは device を要求する前に `Err` を返す（別の経路で計算しない）。
//! wgpu の検証の失敗は error scope で受けて `Err` にする（panic しない）。

use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use fandhe_silicon_core::parity::gemm_gate::{GateInputs, GateOutput, ValidationLayerSetting};
use fandhe_silicon_core::parity::gemm_inputs::GemmInputDtype;
use fandhe_silicon_core::parity::gemm_perf::{PerfCounts, PerfSeries, PerfSubmission};
use fandhe_silicon_core::parity::gemm_population::{GemmGateArm, GemmGateCell};

use crate::capture::CaptureError;
use crate::external::{ExternalWgsl, ExternalWgslError};
use crate::layout::{
    GemmLayout, LayoutError, constants_bytes, crop_c, pad_a_binary16, pad_a_f32, pad_b_binary16,
    pad_b_f32, tiled_constants_bytes, tiled_workgroup_count, workgroup_count,
};
use crate::msl::MslError;
use crate::passthrough::PassthroughSourceError;
use crate::{COOPMAT_F16ACC_WGSL, COOPMAT_F32_WGSL, ENTRY_POINT};

/// device の経路の失敗。文言は固定の英語で、wgpu のエラーの中身・アダプタの名前・入力の値を含まない。
#[derive(Debug)]
#[non_exhaustive]
pub enum ArmError {
    /// 使えるアダプタが無い。
    NoAdapter,
    /// アダプタが要る機能を持たない。
    MissingFeatures,
    /// device の要求に失敗した。
    RequestDevice,
    /// 作成または投入が wgpu の検証・確保で拒否された。
    Validation,
    /// 出力の読み戻しに失敗した。
    Readback,
    /// セルがこの経路の腕のものでない。
    WrongArm,
    /// セルの dtype と入力の種類が合わない。
    InputMismatch,
    /// 詰め物・切り出しに失敗した。
    Layout(LayoutError),
    /// 入力の列の長さが、セルの行の M×K・K×N と合わない。
    LengthMismatch,
    /// 検証レイヤーが有効でない。
    ValidationLayerRequired,
    /// 実行時に受けるソースの受け取りに失敗した。
    Source(ExternalWgslError),
    /// 実行時に受ける MSL の読み込みに失敗した。
    PassthroughSource(PassthroughSourceError),
    /// この target ではその経路を流せない。
    UnsupportedTarget,
    /// pipeline の作成の間の記録の受け取りに失敗した。
    Capture(CaptureError),
    /// 受け取ったシェーダーのテキストの読み取りに失敗した。
    Text(MslError),
    /// 受け取ったテキストの言語版を受け付けない。
    LanguageVersion,
    /// Metal の device が無い。
    NoMetalDevice,
    /// Metal の library の作成に失敗した。
    Compile,
    /// Metal の関数の作成に失敗した。
    Function,
    /// Metal の pipeline の作成に失敗した。
    Pipeline,
    /// 1 threadgroup の上限が起動の大きさに足りない。
    ThreadsExceeded,
    /// Metal のバッファなどの確保に失敗した。
    Allocation,
    /// Metal の投入が完了しなかった。
    Submit,
}

impl std::fmt::Display for ArmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            Self::NoAdapter => "no adapter is available",
            Self::MissingFeatures => "the adapter lacks a required feature",
            Self::RequestDevice => "device request failed",
            Self::Validation => "wgpu rejected a creation or submission",
            Self::Readback => "output readback failed",
            Self::WrongArm => "the cell does not belong to this arm",
            Self::InputMismatch => "the inputs do not match the cell dtype",
            Self::Layout(_) => "padding or cropping failed",
            Self::LengthMismatch => "the input length does not match the cell row",
            Self::ValidationLayerRequired => "the validation layer is not enabled",
            Self::Source(_) => "the kernel source was rejected",
            Self::PassthroughSource(_) => "the passthrough kernel source was rejected",
            Self::UnsupportedTarget => "this path is not available on this target",
            Self::Capture(_) => "the shader record could not be captured",
            Self::Text(_) => "the captured shader text was rejected",
            Self::LanguageVersion => "the language version is not accepted",
            Self::NoMetalDevice => "no metal device is available",
            Self::Compile => "the library could not be compiled",
            Self::Function => "the function could not be created",
            Self::Pipeline => "the pipeline could not be created",
            Self::ThreadsExceeded => "the threadgroup size exceeds the pipeline limit",
            Self::Allocation => "an allocation failed",
            Self::Submit => "the submission did not complete",
        };
        f.write_str(text)
    }
}

impl std::error::Error for ArmError {}

impl From<LayoutError> for ArmError {
    fn from(e: LayoutError) -> Self {
        Self::Layout(e)
    }
}

impl From<CaptureError> for ArmError {
    fn from(e: CaptureError) -> Self {
        Self::Capture(e)
    }
}

impl From<MslError> for ArmError {
    fn from(e: MslError) -> Self {
        Self::Text(e)
    }
}

impl From<ExternalWgslError> for ArmError {
    fn from(e: ExternalWgslError) -> Self {
        Self::Source(e)
    }
}

impl From<PassthroughSourceError> for ArmError {
    fn from(e: PassthroughSourceError) -> Self {
        Self::PassthroughSource(e)
    }
}

/// `Future` を noop の `Waker` で完了まで poll し続けて結果を返す（外部 executor を使わない）。
pub(crate) fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
        std::thread::yield_now();
    }
}

/// 値の列を little-endian のバイト列へ並べる。長さのあふれと確保の失敗は `Err`。
fn le_bytes<T: Copy, const N: usize>(
    values: &[T],
    to: impl Fn(T) -> [u8; N],
) -> Result<Vec<u8>, ArmError> {
    let len = values
        .len()
        .checked_mul(N)
        .ok_or(ArmError::Layout(LayoutError::SizeOverflow))?;
    let mut out = Vec::new();
    out.try_reserve_exact(len)
        .map_err(|_| ArmError::Layout(LayoutError::AllocationFailed))?;
    for &v in values {
        out.extend_from_slice(&to(v));
    }
    Ok(out)
}

/// binary16 のビット列を並べ、後ろに 0 を足して 4 バイトの倍数にする。
///
/// storage の束縛と buffer への書き込みの長さは 4 バイトの倍数でなければならない。足すのは多くて 1 要素で、
/// カーネルは M・N・K の範囲だけを読むので、足した要素は使われない。
fn binary16_storage_bytes(values: &[u16]) -> Result<Vec<u8>, ArmError> {
    let mut out = le_bytes(values, u16::to_le_bytes)?;
    let rest = out.len() % 4;
    if rest != 0 {
        out.try_reserve_exact(4 - rest)
            .map_err(|_| ArmError::Layout(LayoutError::AllocationFailed))?;
        out.resize(out.len() + (4 - rest), 0);
    }
    Ok(out)
}

/// g3 のセルを device で流す。門の run の枠の `run_cell` / `run_selected_from_env` の腕として渡す。
///
/// g3 以外のセル・dtype と合わない入力は device に触れず `Err`。出力は常に f32（M×N、行優先）。
pub fn run_g3(cell: GemmGateCell, inputs: &GateInputs) -> Result<GateOutput, ArmError> {
    if cell.arm() != GemmGateArm::G3 {
        return Err(ArmError::WrongArm);
    }
    let layout = GemmLayout::for_row(cell.row())?;
    let (a_bytes, b_bytes, f16) = match (cell.dtype(), inputs) {
        (GemmInputDtype::F32, GateInputs::F32(i)) => (
            le_bytes(&pad_a_f32(&layout, i.a())?, f32::to_le_bytes)?,
            le_bytes(&pad_b_f32(&layout, i.b())?, f32::to_le_bytes)?,
            false,
        ),
        (GemmInputDtype::F16Acc, GateInputs::Binary16(i)) => (
            le_bytes(&pad_a_binary16(&layout, i.a())?, u16::to_le_bytes)?,
            le_bytes(&pad_b_binary16(&layout, i.b())?, u16::to_le_bytes)?,
            true,
        ),
        _ => return Err(ArmError::InputMismatch),
    };
    let c_len = layout.c_padded_len()?;
    let c_bytes = c_len
        .checked_mul(4)
        .and_then(|n| u64::try_from(n).ok())
        .ok_or(ArmError::Layout(LayoutError::SizeOverflow))?;

    let (device, queue) = open_device(g3_features(f16))?;

    let uncaptured = Arc::new(AtomicBool::new(false));
    {
        let flag = Arc::clone(&uncaptured);
        device.on_uncaptured_error(Arc::new(move |_e: wgpu::Error| {
            flag.store(true, Ordering::SeqCst);
        }));
    }
    let oom_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let validation_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);

    let wgsl = if f16 {
        COOPMAT_F16ACC_WGSL
    } else {
        COOPMAT_F32_WGSL
    };
    let readback = build_and_submit(&device, &queue, &layout, &a_bytes, &b_bytes, c_bytes, wgsl);

    // 読み戻し（内部で device.poll(Wait) する）を先に済ませてからスコープを閉じ、
    // 投入後・読み戻し中の GPU 側の失敗も取りこぼさない。pop の future は poll が進める。
    let read = read_back(&device, &readback, c_bytes, c_len);
    let _ = device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: None,
    });
    let validation = block_on(validation_scope.pop());
    let oom = block_on(oom_scope.pop());
    if validation.is_some() || oom.is_some() || uncaptured.load(Ordering::SeqCst) {
        return Err(ArmError::Validation);
    }
    let c_padded = read?;
    Ok(GateOutput::F32(crop_c(&layout, &c_padded)?))
}

/// アダプタを選び、要る機能が無ければ device を要求する前に失敗する。
pub(crate) fn open_device(
    features: wgpu::Features,
) -> Result<(wgpu::Device, wgpu::Queue), ArmError> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .map_err(|_| ArmError::NoAdapter)?;
    if !adapter.features().contains(features) {
        return Err(ArmError::MissingFeatures);
    }
    block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("gemm-arm"),
        required_features: features,
        required_limits: adapter.limits(),
        experimental_features: crate::bridge::experimental_features(),
        memory_hints: wgpu::MemoryHints::Performance,
        trace: wgpu::Trace::Off,
    }))
    .map_err(|_| ArmError::RequestDevice)
}

/// g3 の束縛の配置と pipeline を作る。`build_and_submit` と、pipeline の作成の間の記録を受け取る経路が共有する。
pub(crate) fn create_g3_pipeline(
    device: &wgpu::Device,
    wgsl: &str,
) -> (wgpu::BindGroupLayout, wgpu::ComputePipeline) {
    let entry = |binding: u32, ty: wgpu::BufferBindingType| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("gemm-arm"),
        entries: &[
            entry(0, wgpu::BufferBindingType::Storage { read_only: true }),
            entry(1, wgpu::BufferBindingType::Storage { read_only: true }),
            entry(2, wgpu::BufferBindingType::Storage { read_only: false }),
            entry(3, wgpu::BufferBindingType::Uniform),
        ],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("gemm-arm"),
        bind_group_layouts: &[Some(&bgl)],
        immediate_size: 0,
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("gemm-arm"),
        source: wgpu::ShaderSource::Wgsl(wgsl.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("gemm-arm"),
        layout: Some(&pipeline_layout),
        module: &module,
        entry_point: Some(ENTRY_POINT),
        compilation_options: Default::default(),
        cache: None,
    });
    (bgl, pipeline)
}

/// g3 の device の要求に渡す機能の組。binary16 の入力のときは `SHADER_F16` を足す。
pub(crate) fn g3_features(f16: bool) -> wgpu::Features {
    let mut features = wgpu::Features::EXPERIMENTAL_COOPERATIVE_MATRIX;
    if f16 {
        features |= wgpu::Features::SHADER_F16;
    }
    features
}

/// 入力の buffer・パイプライン・束縛を作って 1 回だけ投入し、読み戻し用の buffer を返す。
fn build_and_submit(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &GemmLayout,
    a_bytes: &[u8],
    b_bytes: &[u8],
    c_bytes: u64,
    wgsl: &str,
) -> wgpu::Buffer {
    let buffer = |label: &'static str, size: u64, usage: wgpu::BufferUsages| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let a = buffer(
        "a",
        a_bytes.len() as u64,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
    );
    let b = buffer(
        "b",
        b_bytes.len() as u64,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
    );
    let c = buffer(
        "c",
        c_bytes,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let dims_bytes = constants_bytes(layout);
    let dims = buffer(
        "dims",
        dims_bytes.len() as u64,
        wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    );
    let readback = buffer(
        "readback",
        c_bytes,
        wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
    );
    queue.write_buffer(&a, 0, a_bytes);
    queue.write_buffer(&b, 0, b_bytes);
    queue.write_buffer(&dims, 0, &dims_bytes);

    let (bgl, pipeline) = create_g3_pipeline(device, wgsl);
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("gemm-arm"),
        layout: &bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: a.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: b.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: c.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: dims.as_entire_binding(),
            },
        ],
    });

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("gemm-arm"),
    });
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("gemm-arm"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        let [x, y, z] = workgroup_count(layout);
        pass.dispatch_workgroups(x, y, z);
    }
    encoder.copy_buffer_to_buffer(&c, 0, &readback, 0, c_bytes);
    queue.submit([encoder.finish()]);
    readback
}

/// 読み戻し用の buffer を map して f32 の列にする。
fn read_back(
    device: &wgpu::Device,
    readback: &wgpu::Buffer,
    c_bytes: u64,
    c_len: usize,
) -> Result<Vec<f32>, ArmError> {
    let (tx, rx) = mpsc::channel();
    readback
        .slice(..c_bytes)
        .map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        })
        .map_err(|_| ArmError::Readback)?;
    match rx.try_recv() {
        Ok(Ok(())) => {}
        _ => return Err(ArmError::Readback),
    }
    let view = readback
        .slice(..c_bytes)
        .get_mapped_range()
        .map_err(|_| ArmError::Readback)?;
    let (chunks, rest) = view.as_chunks::<4>();
    if !rest.is_empty() || chunks.len() != c_len {
        return Err(ArmError::Readback);
    }
    let mut out = Vec::new();
    out.try_reserve_exact(c_len)
        .map_err(|_| ArmError::Layout(LayoutError::AllocationFailed))?;
    out.extend(chunks.iter().map(|c| f32::from_le_bytes(*c)));
    Ok(out)
}

/// 実行時に受ける WGSL の経路の、device の前の検査。device にもソースにも触れない。
///
/// 順は `check_shape`、検証レイヤーが有効か（無効なら `ValidationLayerRequired`）。
pub(crate) fn check_request(
    expected: GemmGateArm,
    cell: GemmGateCell,
    inputs: &GateInputs,
) -> Result<(), ArmError> {
    check_shape(expected, cell, inputs)?;
    if !ValidationLayerSetting::from_env().is_enabled() {
        return Err(ArmError::ValidationLayerRequired);
    }
    Ok(())
}

/// セルと入力の形の検査。環境変数にも device にも触れない。
///
/// 順は、セルの腕が `expected` か（違えば `WrongArm`）、セルの dtype と入力の種類が合うか（f32 は f32、f16acc は
/// binary16。違えば `InputMismatch`）、入力の長さが M×K・K×N か（違えば `LengthMismatch`）。
fn check_shape(
    expected: GemmGateArm,
    cell: GemmGateCell,
    inputs: &GateInputs,
) -> Result<(), ArmError> {
    if cell.arm() != expected {
        return Err(ArmError::WrongArm);
    }
    let lens = match (cell.dtype(), inputs) {
        (GemmInputDtype::F32, GateInputs::F32(i)) => (i.a().len(), i.b().len()),
        (GemmInputDtype::F16Acc, GateInputs::Binary16(i)) => (i.a().len(), i.b().len()),
        _ => return Err(ArmError::InputMismatch),
    };
    let row = cell.row();
    let a_len = row
        .m()
        .checked_mul(row.k())
        .ok_or(ArmError::Layout(LayoutError::SizeOverflow))?;
    let b_len = row
        .k()
        .checked_mul(row.n())
        .ok_or(ArmError::Layout(LayoutError::SizeOverflow))?;
    if lens != (a_len, b_len) {
        return Err(ArmError::LengthMismatch);
    }
    Ok(())
}

/// 検査を外したシェーダーの作成の経路（橋の `run_g2`）の、device の前の検査。
///
/// 橋の `run_g2` が最初に呼ぶ。`Ok` を返してもシェーダーは作らず、device にもソースにも触れない。
pub fn check_g2_request(cell: GemmGateCell, inputs: &GateInputs) -> Result<(), ArmError> {
    check_request(GemmGateArm::G2, cell, inputs)
}

/// 検査ありのシェーダーの作成で、実行時に受けた WGSL のセルを device で流す。
///
/// 手順は `check_request`、ソースの受け取り（`ExternalWgsl::from_env`）、device の要求、
/// シェーダー・パイプラインの作成、1 回の投入、読み戻しの順。成果物は引数で受けない。
/// 戻りは出力と、流したソースの sha256。
pub fn run_g1(cell: GemmGateCell, inputs: &GateInputs) -> Result<(GateOutput, [u8; 32]), ArmError> {
    run_tiled(GemmGateArm::G1, cell, inputs, create_checked_module)
}

/// 検査ありでシェーダーを作る。
fn create_checked_module(device: &wgpu::Device, wgsl: &str) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("gemm-arm-external"),
        source: wgpu::ShaderSource::Wgsl(wgsl.into()),
    })
}

/// 実行時に受ける WGSL の経路に共通の本体。シェーダーの作成だけを `create` で受ける。
pub(crate) fn run_tiled(
    expected: GemmGateArm,
    cell: GemmGateCell,
    inputs: &GateInputs,
    create: fn(&wgpu::Device, &str) -> wgpu::ShaderModule,
) -> Result<(GateOutput, [u8; 32]), ArmError> {
    check_request(expected, cell, inputs)?;
    let wgsl = ExternalWgsl::from_env(cell.dtype())?;
    let (job, features, c_len) = tiled_job(cell, inputs)?;
    let c_bytes = job.c_bytes;

    let (device, queue, _) = open_plain_device(features)?;
    let watch = ErrorWatch::start(&device);

    let readback = build_and_submit_tiled(&device, &queue, create, wgsl.text(), &job);
    let read = read_back(&device, &readback, c_bytes, c_len);
    if watch.failed(&device) {
        return Err(ArmError::Validation);
    }
    Ok((GateOutput::F32(read?), wgsl.sha256()))
}

/// 検査ありのシェーダーの作成で、実行時に受けた WGSL のセルを `counts.total()` 回投入し、時間と最後の出力を返す。
///
/// 検証レイヤーは求めない。断る順は、腕（`WrongArm`）、入力の種類（`InputMismatch`）、入力の長さ
/// （`LengthMismatch`）、ソースの受け取り（`Source`）、device の要求（Metal のアダプタでなければ `NoAdapter`）。
/// 出力は最後の投入のものだけを読み、比べは呼び出し側が持つ。
pub fn run_g1_perf(
    cell: GemmGateCell,
    inputs: &GateInputs,
    counts: PerfCounts,
) -> Result<PerfSeries, ArmError> {
    run_tiled_series(GemmGateArm::G1, cell, inputs, counts, create_checked_module)
}

/// 繰り返しの入口に共通の本体。用意は 1 回で、シェーダーの作成だけを `create` で受ける。
pub(crate) fn run_tiled_series(
    expected: GemmGateArm,
    cell: GemmGateCell,
    inputs: &GateInputs,
    counts: PerfCounts,
    create: fn(&wgpu::Device, &str) -> wgpu::ShaderModule,
) -> Result<PerfSeries, ArmError> {
    check_shape(expected, cell, inputs)?;
    let wgsl = ExternalWgsl::from_env(cell.dtype())?;
    let (job, features, c_len) = tiled_job(cell, inputs)?;

    let (device, queue, info) = open_plain_device(features)?;
    if info.backend != wgpu::Backend::Metal {
        return Err(ArmError::NoAdapter);
    }
    let watch = ErrorWatch::start(&device);

    let prepared = prepare_tiled(&device, &queue, create, wgsl.text(), &job);
    let measured = measure_series(&device, &queue, &prepared, counts, c_len);
    // 繰り返しと読み戻しの `Err` より、検証・確保の失敗を優先して返す。
    if watch.failed(&device) {
        return Err(ArmError::Validation);
    }
    let (submissions, readback_ns, output) = measured?;
    Ok(PerfSeries {
        submissions,
        readback_ns,
        output,
        kernel_sha256: wgsl.sha256(),
        device_name: info.name,
    })
}

/// 書き込みを完了させた後、`counts.total()` 回投入し、最後に C を 1 回だけ読み戻す。
///
/// 戻りは投入ごとの時間、読み戻しの時間（ns）、C。`encode_ns` はエンコーダの作成から投入の直前まで、
/// `submit_complete_ns` は投入の直前から完了待ちの戻りまで。
fn measure_series(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    prepared: &PreparedTiled,
    counts: PerfCounts,
    c_len: usize,
) -> Result<(Vec<PerfSubmission>, u64, Vec<f32>), ArmError> {
    // `write_buffer` の分を、時間の区間の外で完了させる。
    queue.submit([]);
    wait_idle(device)?;
    let mut submissions = Vec::new();
    submissions
        .try_reserve_exact(counts.total())
        .map_err(|_| ArmError::Layout(LayoutError::AllocationFailed))?;
    for _ in 0..counts.total() {
        let start = Instant::now();
        let mut encoder = tiled_encoder(device);
        encode_dispatch(&mut encoder, prepared);
        let commands = encoder.finish();
        let encoded = Instant::now();
        queue.submit([commands]);
        wait_idle(device)?;
        let done = Instant::now();
        submissions.push(PerfSubmission {
            submit_complete_ns: nanos(done.duration_since(encoded))?,
            encode_ns: nanos(encoded.duration_since(start))?,
            gpu_ns: None,
        });
    }

    let start = Instant::now();
    let mut encoder = tiled_encoder(device);
    encode_readback_copy(&mut encoder, prepared);
    queue.submit([encoder.finish()]);
    let output = read_back(device, &prepared.readback, prepared.c_bytes, c_len)?;
    let readback_ns = nanos(start.elapsed())?;
    Ok((submissions, readback_ns, output))
}

/// 投入した仕事の完了を待つ。失敗は `Readback`。
fn wait_idle(device: &wgpu::Device) -> Result<(), ArmError> {
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        })
        .map_err(|_| ArmError::Readback)?;
    Ok(())
}

/// 経過時間を ns の `u64` にする。入らなければ `Err`。
fn nanos(elapsed: Duration) -> Result<u64, ArmError> {
    u64::try_from(elapsed.as_nanos()).map_err(|_| ArmError::Layout(LayoutError::SizeOverflow))
}

/// device の error scope 2 つと、未捕捉のエラーの受け口。
pub(crate) struct ErrorWatch {
    uncaptured: Arc<AtomicBool>,
    // 欄は宣言の順に drop される。scope は開いた順の逆に閉じるので、後に開く `validation` を先に置く。
    validation: wgpu::ErrorScopeGuard,
    oom: wgpu::ErrorScopeGuard,
}

impl ErrorWatch {
    /// 受け口を付けて、確保と検証の error scope を開く。
    pub(crate) fn start(device: &wgpu::Device) -> Self {
        let uncaptured = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&uncaptured);
        device.on_uncaptured_error(Arc::new(move |_e: wgpu::Error| {
            flag.store(true, Ordering::SeqCst);
        }));
        let oom = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        Self {
            uncaptured,
            oom,
            validation,
        }
    }

    /// 完了を待ってから scope を閉じ、どれかに失敗が届いていれば `true`。
    pub(crate) fn failed(self, device: &wgpu::Device) -> bool {
        // pop の future は poll が進める。poll の失敗はここでは見ない。
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        let validation = block_on(self.validation.pop());
        let oom = block_on(self.oom.pop());
        validation.is_some() || oom.is_some() || self.uncaptured.load(Ordering::SeqCst)
    }
}

/// 実行時に受ける WGSL の入力の詰め物と起動の形を作る。戻りは順に、投入の形、要る機能、C の要素数。
fn tiled_job(
    cell: GemmGateCell,
    inputs: &GateInputs,
) -> Result<(TiledJob, wgpu::Features, usize), ArmError> {
    let row = cell.row();
    let (m, n, k) = (row.m(), row.n(), row.k());
    let groups = tiled_workgroup_count(m, n)?;
    let constants = tiled_constants_bytes(m, n, k)?;
    let c_len = m
        .checked_mul(n)
        .ok_or(ArmError::Layout(LayoutError::SizeOverflow))?;
    let c_bytes = c_len
        .checked_mul(4)
        .and_then(|b| u64::try_from(b).ok())
        .ok_or(ArmError::Layout(LayoutError::SizeOverflow))?;
    let (a, b, features) = match (cell.dtype(), inputs) {
        (GemmInputDtype::F32, GateInputs::F32(i)) => (
            le_bytes(i.a(), f32::to_le_bytes)?,
            le_bytes(i.b(), f32::to_le_bytes)?,
            wgpu::Features::empty(),
        ),
        (GemmInputDtype::F16Acc, GateInputs::Binary16(i)) => (
            binary16_storage_bytes(i.a())?,
            binary16_storage_bytes(i.b())?,
            wgpu::Features::SHADER_F16,
        ),
        _ => return Err(ArmError::InputMismatch),
    };
    let job = TiledJob {
        a,
        b,
        c_bytes,
        constants,
        groups,
    };
    Ok((job, features, c_len))
}

/// 実行時に受ける WGSL の 1 回の投入に要る入力と起動の形。
struct TiledJob {
    a: Vec<u8>,
    b: Vec<u8>,
    c_bytes: u64,
    constants: [u8; 16],
    groups: [u32; 3],
}

/// 実験的な機能を要求せずに device を要求する。`features` はセルの入力の型に要る機能だけ（f32 は無し）。
/// アダプタが持たなければ、device を要求する前に失敗する。
fn open_plain_device(
    features: wgpu::Features,
) -> Result<(wgpu::Device, wgpu::Queue, wgpu::AdapterInfo), ArmError> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .map_err(|_| ArmError::NoAdapter)?;
    if !adapter.features().contains(features) {
        return Err(ArmError::MissingFeatures);
    }
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("gemm-arm-external"),
        required_features: features,
        required_limits: adapter.limits(),
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
        memory_hints: wgpu::MemoryHints::Performance,
        trace: wgpu::Trace::Off,
    }))
    .map_err(|_| ArmError::RequestDevice)?;
    Ok((device, queue, adapter.get_info()))
}

/// 実行時に受ける WGSL の投入に要る、作り終えた物。
struct PreparedTiled {
    pipeline: wgpu::ComputePipeline,
    bind_group: wgpu::BindGroup,
    c: wgpu::Buffer,
    readback: wgpu::Buffer,
    groups: [u32; 3],
    c_bytes: u64,
}

/// buffer・パイプライン・束縛を作って入力を書き込む（入口名は指定しない）。投入はしない。
fn prepare_tiled(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    create: fn(&wgpu::Device, &str) -> wgpu::ShaderModule,
    wgsl: &str,
    job: &TiledJob,
) -> PreparedTiled {
    let buffer = |label: &'static str, size: u64, usage: wgpu::BufferUsages| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let a = buffer(
        "a",
        job.a.len() as u64,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
    );
    let b = buffer(
        "b",
        job.b.len() as u64,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
    );
    let c = buffer(
        "c",
        job.c_bytes,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let dims = buffer(
        "dims",
        job.constants.len() as u64,
        wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    );
    let readback = buffer(
        "readback",
        job.c_bytes,
        wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
    );
    queue.write_buffer(&a, 0, &job.a);
    queue.write_buffer(&b, 0, &job.b);
    queue.write_buffer(&dims, 0, &job.constants);

    let entry = |binding: u32, ty: wgpu::BufferBindingType| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("gemm-arm-external"),
        entries: &[
            entry(0, wgpu::BufferBindingType::Storage { read_only: true }),
            entry(1, wgpu::BufferBindingType::Storage { read_only: true }),
            entry(2, wgpu::BufferBindingType::Storage { read_only: false }),
            entry(3, wgpu::BufferBindingType::Uniform),
        ],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("gemm-arm-external"),
        bind_group_layouts: &[Some(&bgl)],
        immediate_size: 0,
    });
    let module = create(device, wgsl);
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("gemm-arm-external"),
        layout: Some(&pipeline_layout),
        module: &module,
        entry_point: None,
        compilation_options: Default::default(),
        cache: None,
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("gemm-arm-external"),
        layout: &bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: a.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: b.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: c.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: dims.as_entire_binding(),
            },
        ],
    });

    PreparedTiled {
        pipeline,
        bind_group,
        c,
        readback,
        groups: job.groups,
        c_bytes: job.c_bytes,
    }
}

/// 実行時に受ける WGSL の経路の command encoder を作る。
fn tiled_encoder(device: &wgpu::Device) -> wgpu::CommandEncoder {
    device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("gemm-arm-external"),
    })
}

/// 起動 1 回の compute pass を積む。
fn encode_dispatch(encoder: &mut wgpu::CommandEncoder, prepared: &PreparedTiled) {
    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
        label: Some("gemm-arm-external"),
        timestamp_writes: None,
    });
    pass.set_pipeline(&prepared.pipeline);
    pass.set_bind_group(0, &prepared.bind_group, &[]);
    let [x, y, z] = prepared.groups;
    pass.dispatch_workgroups(x, y, z);
}

/// C を読み戻し用の buffer へ写す命令を積む。
fn encode_readback_copy(encoder: &mut wgpu::CommandEncoder, prepared: &PreparedTiled) {
    encoder.copy_buffer_to_buffer(&prepared.c, 0, &prepared.readback, 0, prepared.c_bytes);
}

/// 用意して 1 回だけ投入し（起動と写しを 1 つの encoder に積む）、読み戻し用の buffer を返す。
fn build_and_submit_tiled(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    create: fn(&wgpu::Device, &str) -> wgpu::ShaderModule,
    wgsl: &str,
    job: &TiledJob,
) -> wgpu::Buffer {
    let prepared = prepare_tiled(device, queue, create, wgsl, job);
    let mut encoder = tiled_encoder(device);
    encode_dispatch(&mut encoder, &prepared);
    encode_readback_copy(&mut encoder, &prepared);
    queue.submit([encoder.finish()]);
    prepared.readback
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{ArmError, LayoutError, binary16_storage_bytes, nanos};

    #[test]
    fn nanos_rejects_a_duration_that_does_not_fit() {
        assert_eq!(nanos(Duration::from_nanos(7)).expect("nanos"), 7);
        assert!(matches!(
            nanos(Duration::MAX),
            Err(ArmError::Layout(LayoutError::SizeOverflow))
        ));
    }

    #[test]
    fn binary16_bytes_are_little_endian_and_padded_to_four() {
        let cases: [(&[u16], &[u8]); 4] = [
            (&[], &[]),
            (&[0x1234], &[0x34, 0x12, 0, 0]),
            (&[0x1234, 0xabcd], &[0x34, 0x12, 0xcd, 0xab]),
            (&[1, 2, 3], &[1, 0, 2, 0, 3, 0, 0, 0]),
        ];
        for (values, expected) in cases {
            assert_eq!(binary16_storage_bytes(values).expect("bytes"), expected);
        }
    }
}
