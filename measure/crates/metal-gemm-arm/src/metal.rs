//! Metal を直接呼んで GEMM の 1 セルを投入する橋の module（TASK-1008・TASK-1065 のポインタ）。macOS 向けだけ。
//!
//! 描画の比較の入口（`run_draw_gate_row`。TASK-855 のポインタ）は、同じ橋の中で 1 行を 4 フレーム描く。呼び出し元は bin `draw-gate-metal`。
//!
//! 門の入口は 1 回投入し、性能の run の入口（`run_g5_perf`・`run_g7_perf`）は用意を 1 回だけして決めた回数だけ投入する。
//!
//! この crate で `unsafe` を書くのはこのファイルだけ（`src/lib.rs` の `mod metal;` の宣言にだけ lint の許可を付ける）。
//! 呼び出し元は腕の試験（門の枠の `run_cell` と性能の run の枠に渡す腕）で、
//! 外へ出すのは `unsafe fn` の `run_g5`・`run_g5_perf`（実行時に受けるカーネルの安全条件を呼び出し側が保証する）と、safe な `run_g6`・`run_g7`・`run_g7_perf`・`run_draw_gate_row`・[`run_single_element_add_gpu_times`] だけ（`run_g5`・`run_g6`・`run_g7`・2 つの性能の入口・`run_draw_gate_row` と起動の表 `crate::launch` は feature `gemm-gate` の裏）。起動の表の値を Metal の呼び出しに写し、
//! 完了を待ってからだけ出力を読む。`objc2-foundation` は使わず、`NSString` と 2 つの生成の呼び出しは
//! `msg_send!` で扱う。エラーの中身は読まず、固定の [`ArmError`] にする。

use std::ffi::c_void;
#[cfg(feature = "gemm-gate")]
use std::path::Path;
use std::ptr::{self, NonNull};
#[cfg(feature = "gemm-gate")]
use std::time::Duration;
use std::time::Instant;

#[cfg(feature = "gemm-gate")]
use fandhe_silicon_core::parity::cpu_reference::ReferenceError;
#[cfg(feature = "gemm-gate")]
use fandhe_silicon_core::parity::draw_gate_inputs::{
    DRAW_GATE_CLEAR_COLOR, DRAW_GATE_FRAME_COUNT, DRAW_GATE_HEIGHT, DRAW_GATE_WIDTH, DrawGateRow,
    draw_gate_vertex_bytes,
};
#[cfg(feature = "gemm-gate")]
use fandhe_silicon_core::parity::gemm_gate::{GateInputs, GateOutput};
#[cfg(feature = "gemm-gate")]
use fandhe_silicon_core::parity::gemm_inputs::GemmInputDtype;
#[cfg(feature = "gemm-gate")]
use fandhe_silicon_core::parity::gemm_perf::{PerfCounts, PerfSeries, PerfSubmission};
#[cfg(feature = "gemm-gate")]
use fandhe_silicon_core::parity::gemm_population::{GemmGateArm, GemmGateCell};
use objc2::rc::{Allocated, Retained, autoreleasepool};
use objc2::runtime::{AnyClass, AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{msg_send, sel};
// コマンドラインのプログラムで `MTLCreateSystemDefaultDevice` が既定の device を返すには、
// Core Graphics がリンクされている必要がある。参照を置いてリンクを確実にする（シンボルは使わない）。
use objc2_core_graphics as _;
#[cfg(feature = "gemm-gate")]
use objc2_metal::{
    MTLBlitCommandEncoder, MTLClearColor, MTLDataType, MTLFunctionConstantValues, MTLGPUFamily,
    MTLIndirectCommandBuffer, MTLIndirectCommandBufferDescriptor, MTLIndirectCommandType,
    MTLIndirectRenderCommand, MTLLoadAction, MTLMathFloatingPointFunctions, MTLMathMode, MTLOrigin,
    MTLPixelFormat, MTLPrimitiveType, MTLRenderCommandEncoder, MTLRenderPassDescriptor,
    MTLRenderPipelineDescriptor, MTLRenderPipelineState, MTLRenderStages, MTLResourceUsage,
    MTLStorageMode, MTLStoreAction, MTLTexture, MTLTextureDescriptor, MTLTextureUsage,
};
use objc2_metal::{
    MTLBuffer, MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandEncoder, MTLCommandQueue,
    MTLCompileOptions, MTLComputeCommandEncoder, MTLComputePipelineState,
    MTLCreateSystemDefaultDevice, MTLDevice, MTLFunction, MTLLibrary, MTLResourceOptions, MTLSize,
};

use crate::ArmError;
#[cfg(feature = "gemm-gate")]
use crate::coopmat::{CoopmatLaunch, coopmat_launch_for};
#[cfg(feature = "gemm-gate")]
use crate::draw_gate::{
    DRAW_GATE_COMMAND_VERTEX_BINDINGS, DRAW_GATE_FRAGMENT_ENTRY, DRAW_GATE_INDIRECT_STRIDE,
    DRAW_GATE_MSL, DRAW_GATE_VERTEX_COUNT, MetalDrawArm, PlannedCommand, PlannedDraw,
    check_command_range, check_indirect_range, check_readback_range, check_vertex_range,
    constant_entries, execution_ranges, indirect_argument_bytes, planned_commands, planned_draws,
};
#[cfg(feature = "gemm-gate")]
use crate::external::{
    EXTERNAL_TILE, ExternalError, ExternalKernel, check_g5_request, check_g5_shape,
    external_launch_for,
};
#[cfg(feature = "gemm-gate")]
use crate::launch::{
    BufferLayout, ConstantValue, Launch, OutputKind, crop_matrix, launch_for, pad_matrix, pad8_dim,
};
#[cfg(feature = "gemm-gate")]
use crate::single_add::gpu_ns_from_seconds;
use crate::single_add::{
    ADDEND_VALUE, BINDING_COUNT, BINDING_OFFSETS, CONSTANT_INDEX, DISPATCH_GROUPS,
    DISPATCH_THREADS, ELEMENTS, INITIAL_VALUE, LaunchTime, MAX_DEVICE_NAME_BYTES,
    SingleAddGpuTimes, check_binding_offsets, check_dispatch_dims, check_final_value,
    check_launch_counts, check_operands, display_bounded, is_warmup_launch, launch_time,
};
#[cfg(feature = "gemm-gate")]
use crate::source::SourceError;
use crate::source::{ELEMENTWISE_ADD_ENTRY, verify_elementwise_source};
#[cfg(feature = "gemm-gate")]
use crate::{MetallibFacts, PipelineFacts, SourceFacts};

/// UTF-8 を表す `NSStringEncoding` の値。
const UTF8_ENCODING: usize = 4;

/// `Dims`（buffer 3）。値は、`run_g6` では詰めた後の M・N・K、`run_g5`・`run_g5_perf` では元の M・N・K。
#[repr(C)]
#[derive(Clone, Copy)]
#[cfg(feature = "gemm-gate")]
struct Dims {
    m: u32,
    n: u32,
    k: u32,
}

/// `GemmStrides`（f32 の buffer 4）。
#[repr(C)]
#[derive(Clone, Copy)]
#[cfg(feature = "gemm-gate")]
struct Strides {
    lda: u32,
    ldb: u32,
    trans_a: u32,
    trans_b: u32,
}

/// `TileClassRegion`（f32 の buffer 5）。
#[repr(C)]
#[derive(Clone, Copy)]
#[cfg(feature = "gemm-gate")]
struct Region {
    row_off: u32,
    col_off: u32,
    rows: u32,
    cols: u32,
}

/// `SplitKParams`（f32 の buffer 6）。
#[repr(C)]
#[derive(Clone, Copy)]
#[cfg(feature = "gemm-gate")]
struct SplitK {
    partitions: u32,
    k_per_partition: u32,
    reserved0: u32,
    reserved1: u32,
}

/// `CoopmatDims`（cooperative matrix の kernel の buffer 3）。並びは m・k・n で、値は実効の M・K・N。
#[repr(C)]
#[derive(Clone, Copy)]
#[cfg(feature = "gemm-gate")]
struct CoopmatDims {
    m: u32,
    k: u32,
    n: u32,
}

/// 門の `G5` のセルを、実行時に照らしたソースで 1 回だけ投入し、出力（M×N、行優先）と事実を返す。
///
/// 手順は、腕・起動の形・dtype・入力の長さの検査、検証レイヤーの確認、環境変数で受けたソースの照合と
/// 入口名の検査の順で、ここまでは device を作らない。続けて照合を通ったメモリ上の文字列をコンパイルし
/// （コンパイルのオプションは設定しない）、入口名の関数で pipeline を作り、buffer 0〜2 に A・B・C、
/// buffer 3 に元の M・N・K の `Dims` を束縛して 1 回投入する。成果物（パス・バイト列・digest）は引数で受けない。
/// 検証レイヤーが無効、ソースの設定が未設定・不正、照合が通らないときは `Err` を返す。
///
/// # Safety
///
/// 環境変数が指すソースの sha256 の照合は、内容がそのバイト列であることしか保証しない。呼び出し側は、
/// そのソースの入口が、buffer 0・1 をセルの入力の型（f32 のセルは `float`、f16acc のセルは `half`）の、
/// buffer 2 を `float` の行優先の列（A・B は読み取りだけ、C だけ書き込み、範囲は M・N・K から決まる）として、
/// buffer 3 を `Dims` として宣言どおりにだけ使い、範囲外のアクセスや
/// 共有バッファへの競合する書き込み、無限ループを持たない監査済みのカーネルであることを保証しなければならない。
#[cfg(feature = "gemm-gate")]
pub unsafe fn run_g5(
    cell: GemmGateCell,
    inputs: &GateInputs,
) -> Result<(GateOutput, SourceFacts), ArmError> {
    check_g5_request(cell, inputs)?;
    let (prepared, source_sha256, c_elems) = prepare_g5(cell, inputs)?;
    submit_once(&prepared)?;

    let out = read_buffer::<f32>(&prepared.c, c_elems)?;
    let facts = SourceFacts {
        max_total_threads_per_threadgroup: prepared.pipeline.maxTotalThreadsPerThreadgroup(),
        source_sha256,
    };
    Ok((GateOutput::F32(out), facts))
}

/// 1 回の投入に要る物の組。`V` は buffer 3 に渡す定数で、`Dims` か `CoopmatDims`。
#[cfg(feature = "gemm-gate")]
struct PreparedDispatch<V: Copy> {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    pipeline: Retained<ProtocolObject<dyn MTLComputePipelineState>>,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    a: Retained<ProtocolObject<dyn MTLBuffer>>,
    b: Retained<ProtocolObject<dyn MTLBuffer>>,
    c: Retained<ProtocolObject<dyn MTLBuffer>>,
    constants: V,
    groups: MTLSize,
    threads: MTLSize,
}

/// `G5` の用意（起動の形からキューの作成まで）。戻りは、用意した組・ソースの sha256・C の要素数。
///
/// 呼び出し側は腕と入力の形を検査してから呼ぶ。実行時に受けたソースをコンパイルするので、
/// 返した組を投入してよいのは `unsafe fn` の入口からだけ。
#[cfg(feature = "gemm-gate")]
fn prepare_g5(
    cell: GemmGateCell,
    inputs: &GateInputs,
) -> Result<(PreparedDispatch<Dims>, [u8; 32], usize), ArmError> {
    let launch = external_launch_for(cell).ok_or(ArmError::UnsupportedCell)?;
    let (m, n, k) = (cell.row().m(), cell.row().n(), cell.row().k());
    let c_elems = m.checked_mul(n).ok_or(ArmError::Overflow)?;
    let kernel = ExternalKernel::from_env().map_err(|e| match e {
        ExternalError::Source(SourceError::DigestMismatch) => ArmError::SourceMismatch,
        _ => ArmError::KernelSettingsInvalid,
    })?;

    let device = MTLCreateSystemDefaultDevice().ok_or(ArmError::NoDevice)?;
    let source_string = make_nsstring(kernel.source())?;
    let library = new_library(&device, &source_string, &MTLCompileOptions::new())?;
    let name_string = make_nsstring(kernel.entry())?;
    let function = new_function_by_name(&library, &name_string)?;
    let pipeline = device
        .newComputePipelineStateWithFunction_error(&function)
        .map_err(|_| ArmError::PipelineFailed)?;
    let max_threads = pipeline.maxTotalThreadsPerThreadgroup();
    if launch.threads_width * launch.threads_height > max_threads {
        return Err(ArmError::ThreadsExceeded);
    }

    // 入力の種類がセルの dtype に合うことと、長さが M×K・K×N であることは `check_g5_shape` が確かめた。
    let (a, b) = match inputs {
        GateInputs::F32(i) => (
            new_filled_buffer(&device, i.a())?,
            new_filled_buffer(&device, i.b())?,
        ),
        GateInputs::Binary16(i) => (
            new_filled_buffer(&device, i.a())?,
            new_filled_buffer(&device, i.b())?,
        ),
    };
    let c = new_shared_buffer(&device, c_elems, size_of::<f32>())?;
    zero_buffer(&c)?;

    let queue = device.newCommandQueue().ok_or(ArmError::AllocationFailed)?;
    let constants = Dims {
        m: to_u32(m)?,
        n: to_u32(n)?,
        k: to_u32(k)?,
    };
    let prepared = PreparedDispatch {
        device,
        pipeline,
        queue,
        a,
        b,
        c,
        constants,
        groups: MTLSize {
            width: launch.groups_width,
            height: launch.groups_height,
            depth: 1,
        },
        threads: MTLSize {
            width: EXTERNAL_TILE,
            height: EXTERNAL_TILE,
            depth: 1,
        },
    };
    Ok((prepared, kernel.sha256(), c_elems))
}

/// command buffer を 1 つ作り、用意した組の dispatch を 1 回だけ積んで返す（`commit` はしない）。
#[cfg(feature = "gemm-gate")]
fn encode_dispatch<V: Copy>(
    prepared: &PreparedDispatch<V>,
) -> Result<Retained<ProtocolObject<dyn MTLCommandBuffer>>, ArmError> {
    let command_buffer = prepared
        .queue
        .commandBuffer()
        .ok_or(ArmError::SubmitFailed)?;
    let encoder = command_buffer
        .computeCommandEncoder()
        .ok_or(ArmError::SubmitFailed)?;
    encoder.setComputePipelineState(&prepared.pipeline);
    bind_buffers(&encoder, &[&prepared.a, &prepared.b, &prepared.c]);
    set_bytes(&encoder, &prepared.constants, 3);
    encoder.dispatchThreadgroups_threadsPerThreadgroup(prepared.groups, prepared.threads);
    encoder.endEncoding();
    Ok(command_buffer)
}

/// 用意した組を 1 回投入し、完了を待って状態を確かめる。
#[cfg(feature = "gemm-gate")]
fn submit_once<V: Copy>(prepared: &PreparedDispatch<V>) -> Result<(), ArmError> {
    let command_buffer = encode_dispatch(prepared)?;
    command_buffer.commit();
    command_buffer.waitUntilCompleted();
    if command_buffer.status() != MTLCommandBufferStatus::Completed {
        return Err(ArmError::SubmitFailed);
    }
    Ok(())
}

/// 性能の run の `G5` の腕。用意を 1 回だけして `counts.total()` 回投入し、時間と最後の出力を返す。
///
/// 検証レイヤーは求めない。断る順は、腕・入力の種類・入力の長さ、ソースの受け取り、device の作成。
/// ソースの受け取りと用意は [`run_g5`] と同じ。出力は最後の投入のものだけを読み、比べは呼び出し側が持つ。
///
/// # Safety
///
/// 環境変数が指すソースの sha256 の照合は、内容がそのバイト列であることしか保証しない。呼び出し側は、
/// そのソースの入口が、buffer 0・1 をセルの入力の型（f32 のセルは `float`、f16acc のセルは `half`）の、
/// buffer 2 を `float` の行優先の列（A・B は読み取りだけ、C だけ書き込み、範囲は M・N・K から決まる）として、
/// buffer 3 を `Dims` として宣言どおりにだけ使い、範囲外のアクセスや
/// 共有バッファへの競合する書き込み、無限ループを持たない監査済みのカーネルであることを保証しなければならない。
///
/// この入口は検証レイヤーを求めない。呼び出し側は、同じ sha256 のソースが、同じセルの門の run を
/// 検証レイヤーつきで通ったことを確かめてから呼ぶ。
#[cfg(feature = "gemm-gate")]
pub unsafe fn run_g5_perf(
    cell: GemmGateCell,
    inputs: &GateInputs,
    counts: PerfCounts,
) -> Result<PerfSeries, ArmError> {
    check_g5_shape(cell, inputs)?;
    let (prepared, source_sha256, c_elems) = prepare_g5(cell, inputs)?;
    let submissions = submit_series(&prepared, counts)?;

    let started = Instant::now();
    let output = read_buffer::<f32>(&prepared.c, c_elems)?;
    let readback_ns = duration_ns(started.elapsed())?;
    Ok(PerfSeries {
        submissions,
        readback_ns,
        output,
        kernel_sha256: source_sha256,
        device_name: device_name_string(&prepared.device)?,
    })
}

/// 性能の run の `G7` の腕。用意を 1 回だけして `counts.total()` 回投入し、時間と最後の出力を返す。
///
/// カーネルは [`run_g7`] と同じく crate の中の MSL から作る metallib で、`kernel_sha256` はその sha256。
/// `readback_ns` は詰めた形の C の読み出しだけで、M×N への切り出しは含まない。
#[cfg(feature = "gemm-gate")]
pub fn run_g7_perf(
    cell: GemmGateCell,
    inputs: &GateInputs,
    counts: PerfCounts,
) -> Result<PerfSeries, ArmError> {
    let (prepared, launch, c_elems, built) = prepare_g7(cell, inputs)?;
    let submissions = submit_series(&prepared, counts)?;

    let started = Instant::now();
    let padded_out = read_buffer::<f32>(&prepared.c, c_elems)?;
    let readback_ns = duration_ns(started.elapsed())?;
    let (m, n) = (cell.row().m(), cell.row().n());
    let output = crop_matrix(&padded_out, launch.eff_m, launch.eff_n, m, n)?;
    let kernel_sha256 = built.sha256();
    drop(built);
    Ok(PerfSeries {
        submissions,
        readback_ns,
        output,
        kernel_sha256,
        device_name: device_name_string(&prepared.device)?,
    })
}

/// 門の `G6` のセルを 1 回だけ投入し、出力（M×N、行優先）と pipeline の事実を返す。
///
/// `source` は投入の前に [`crate::source::verify_source`] で固定のハッシュと照らし、
/// 一致しないときは何もコンパイルせず `Err(ArmError::SourceMismatch)` を返す（バッファの束縛の
/// SAFETY が前提とする入口の型・アクセス範囲を、呼び出し側の約束に頼らず保つため）。腕・dtype・入力の長さが
/// セルと食い違うとき、設定の関数が無いとき、スレッド数が pipeline の上限を超えるとき、
/// 完了の状態が完了でないときは、device に出力を読まず `Err` を返す。
#[cfg(feature = "gemm-gate")]
pub fn run_g6(
    cell: GemmGateCell,
    inputs: &GateInputs,
    source: &str,
) -> Result<(GateOutput, PipelineFacts), ArmError> {
    if cell.arm() != GemmGateArm::G6 {
        return Err(ArmError::UnsupportedCell);
    }
    let source =
        crate::source::verify_source(source.as_bytes()).map_err(|_| ArmError::SourceMismatch)?;
    let launch = launch_for(cell).ok_or(ArmError::UnsupportedCell)?;
    let (m, n, k) = (cell.row().m(), cell.row().n(), cell.row().k());
    if pad8_dim(m)? != launch.eff_m || pad8_dim(n)? != launch.eff_n || pad8_dim(k)? != launch.eff_k
    {
        return Err(ArmError::LengthMismatch);
    }
    match (launch.output, inputs) {
        (OutputKind::F32, GateInputs::F32(i)) => {
            let (out, facts) = dispatch(&launch, source, (m, n, k), i.a(), i.b(), 0.0_f32)?;
            Ok((GateOutput::F32(out), facts))
        }
        (OutputKind::Binary16, GateInputs::Binary16(i)) => {
            let (out, facts) = dispatch(&launch, source, (m, n, k), i.a(), i.b(), 0_u16)?;
            Ok((GateOutput::Binary16(out), facts))
        }
        _ => Err(ArmError::DtypeMismatch),
    }
}

/// `numel`（buffer 3）。要素ごとの演算のカーネルが読む要素数。
#[repr(C)]
#[derive(Clone, Copy)]
struct Numel {
    value: u32,
}

/// 固定のソースの f32 の加算を、要素数 1 で `warmup + measured` 回だけ 1 つずつ投入し、投入ごとの時刻を返す。
///
/// `source` は device を作る前に [`verify_elementwise_source`] で固定の sha256 と照らし、
/// 一致しないときは何もコンパイルせず `Err(ArmError::SourceMismatch)` を返す。回数は
/// [`check_launch_counts`] で検査する。投入ごとの手順は、時刻を取る、束縛の宣言の検査、dispatch の大きさの検査、
/// command buffer とエンコーダの作成、束縛の offset とバッファ長の比較、dispatch、`commit` の直後に時刻を取る、の順で、
/// 続けて完了を待ち、完了の状態を確かめてから `GPUStartTime`・`GPUEndTime` を読む。
/// 2 つの 1 要素のバッファを投入ごとに入れ替えて、定数 1.0 のバッファを足していき、
/// 最後の値が投入の回数と一致しなければ `Err(ArmError::OutputMismatch)` を返す。
/// 結果の列は投入の前に確保し、計時の区間の中では確保しない。
/// 返す値には、device が返した名前（`device_name`）と最後の出力の値（`final_value`）を含む。
/// GPU の時刻が不正なとき、または `GPUStartTime`・`GPUEndTime` のセレクタが実装されていないときは `Err(ArmError::InvalidGpuTime)`。
pub fn run_single_element_add_gpu_times(
    source: &str,
    warmup: usize,
    measured: usize,
) -> Result<SingleAddGpuTimes, ArmError> {
    let total = check_launch_counts(warmup, measured)?;
    let source =
        verify_elementwise_source(source.as_bytes()).map_err(|_| ArmError::SourceMismatch)?;
    // device の作成から最後の照らしまでの一時オブジェクトは、この外側の pool が排出する。
    // pool の外へ出すのは `SingleAddGpuTimes` か `ArmError` だけで、pool の中の参照は持ち出さない。
    autoreleasepool(|_| add_with_device(source, warmup, measured, total))
}

/// 検査を終えた入力で device を作り、投入と最後の照らしまでを行う。外側の pool の中から呼ばれる。
fn add_with_device(
    source: &str,
    warmup: usize,
    measured: usize,
    total: usize,
) -> Result<SingleAddGpuTimes, ArmError> {
    let device = MTLCreateSystemDefaultDevice().ok_or(ArmError::NoDevice)?;
    let device_name = device_name_string(&device)?;
    let source_string = make_nsstring(source)?;
    let library = new_library(&device, &source_string, &MTLCompileOptions::new())?;
    let name_string = make_nsstring(ELEMENTWISE_ADD_ENTRY)?;
    let function = new_function_by_name(&library, &name_string)?;
    let pipeline = device
        .newComputePipelineStateWithFunction_error(&function)
        .map_err(|_| ArmError::PipelineFailed)?;
    let max_threads = pipeline.maxTotalThreadsPerThreadgroup();
    let max_buffer_bytes =
        u64::try_from(device.maxBufferLength()).map_err(|_| ArmError::Overflow)?;

    let elems = usize::try_from(ELEMENTS).map_err(|_| ArmError::Overflow)?;
    let first = new_shared_buffer(&device, elems, size_of::<f32>())?;
    let second = new_shared_buffer(&device, elems, size_of::<f32>())?;
    let ones = new_shared_buffer(&device, elems, size_of::<f32>())?;
    write_buffer(&first, &[INITIAL_VALUE])?;
    zero_buffer(&second)?;
    write_buffer(&ones, &[ADDEND_VALUE])?;
    let lens: [usize; BINDING_COUNT] = [first.length(), ones.length(), second.length()];
    let mut buffer_lens = [0_u64; BINDING_COUNT];
    for (out, len) in buffer_lens.iter_mut().zip(lens) {
        *out = u64::try_from(len).map_err(|_| ArmError::Overflow)?;
    }

    let mut warmup_times = Vec::new();
    warmup_times
        .try_reserve_exact(warmup)
        .map_err(|_| ArmError::AllocationFailed)?;
    let mut measured_times = Vec::new();
    measured_times
        .try_reserve_exact(measured)
        .map_err(|_| ArmError::AllocationFailed)?;

    let queue = device.newCommandQueue().ok_or(ArmError::AllocationFailed)?;
    let numel = Numel { value: ELEMENTS };
    let (mut current, mut next) = (&first, &second);
    for index in 0..total {
        // 1 回分の Objective-C の一時オブジェクトを、計時の区間の外（`commit` の後に時刻を取り終えてから）で
        // 排出するため、pool は `Instant::now()` より前に開く。失敗の経路も pool の中で閉じる。
        let time = autoreleasepool(|_| -> Result<LaunchTime, ArmError> {
            let started = Instant::now();
            check_operands(buffer_lens, max_buffer_bytes)?;
            check_dispatch_dims(DISPATCH_GROUPS, DISPATCH_THREADS, max_threads)?;
            let command_buffer = queue.commandBuffer().ok_or(ArmError::SubmitFailed)?;
            let encoder = command_buffer
                .computeCommandEncoder()
                .ok_or(ArmError::SubmitFailed)?;
            if let Err(e) = check_binding_offsets(BINDING_OFFSETS, buffer_lens) {
                // 作ったエンコーダは閉じてから捨てる。
                encoder.endEncoding();
                return Err(e);
            }
            encoder.setComputePipelineState(&pipeline);
            // 束縛は slot 0 が読み取りの `current`、slot 1 が読み取りの `ones`、slot 2 が書き込み先の `next`。
            // 固定のソースの `ew_add_f32` は、slot 0・1 を読み取り、slot 2 に書き、slot 3 を `u32` の要素数として読む。
            // 書き込み・読み出しは、グリッドの位置が要素数より小さいときの同じ位置の要素だけ。要素数 1・グリッド 1 の
            // この投入が触るのは、3 つのバッファの要素 0（先頭の 4 バイト）だけで、各バッファは 1 要素分の長さを持つ。
            // 検査した `buffer_lens`・`BINDING_OFFSETS`・`DISPATCH_*` と、ここで束縛・dispatch する値は同じ定数・同じバッファ。
            bind_buffers(&encoder, &[current, &ones, next]);
            set_bytes(&encoder, &numel, CONSTANT_INDEX);
            encoder.dispatchThreadgroups_threadsPerThreadgroup(
                MTLSize {
                    width: DISPATCH_GROUPS[0],
                    height: DISPATCH_GROUPS[1],
                    depth: DISPATCH_GROUPS[2],
                },
                MTLSize {
                    width: DISPATCH_THREADS[0],
                    height: DISPATCH_THREADS[1],
                    depth: DISPATCH_THREADS[2],
                },
            );
            encoder.endEncoding();
            command_buffer.commit();
            // 時刻は `commit` の直後に取り、変換の失敗は完了の待ちの後に返す。
            let elapsed = started.elapsed();
            command_buffer.waitUntilCompleted();
            if command_buffer.status() != MTLCommandBufferStatus::Completed {
                return Err(ArmError::SubmitFailed);
            }
            let (start, end) = command_buffer_gpu_seconds(&command_buffer)?;
            launch_time(elapsed, start, end)
        })?;
        if is_warmup_launch(index, warmup) {
            warmup_times.push(time);
        } else {
            measured_times.push(time);
        }
        std::mem::swap(&mut current, &mut next);
    }

    // 最後の投入の出力は、入れ替えの後の `current` にある。
    let last = read_buffer::<f32>(current, 1)?;
    let final_value = last.first().copied();
    check_final_value(final_value, total)?;
    Ok(SingleAddGpuTimes {
        warmup: warmup_times,
        measured: measured_times,
        max_total_threads_per_threadgroup: max_threads,
        device_name,
        final_value: final_value.ok_or(ArmError::OutputMismatch)?,
    })
}

/// device が返した名前を、上限つきで `String` に写す（`unsafe` を使わない）。
fn device_name_string(device: &ProtocolObject<dyn MTLDevice>) -> Result<String, ArmError> {
    display_bounded(&device.name(), MAX_DEVICE_NAME_BYTES)
}

/// 完了した command buffer の `GPUStartTime`・`GPUEndTime`（秒）を読んで返す。
///
/// 呼び出し側は完了の状態を確かめた後にだけ呼ぶ。呼ぶ前に 2 つのセレクタの実装を確かめ、無ければ `InvalidGpuTime`。
fn command_buffer_gpu_seconds(
    command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
) -> Result<(f64, f64), ArmError> {
    if !command_buffer.respondsToSelector(sel!(GPUStartTime))
        || !command_buffer.respondsToSelector(sel!(GPUEndTime))
    {
        return Err(ArmError::InvalidGpuTime);
    }
    let start = command_buffer.GPUStartTime();
    let end = command_buffer.GPUEndTime();
    Ok((start, end))
}

/// 門の `G7` のセルを、MSL から作った metallib で 1 回だけ投入し、出力（M×N、行優先）と事実を返す。
///
/// 腕・起動の形・dtype・入力の長さの検査は offline compiler も device も呼ぶ前に済ませ、食い違うときは `Err` を返す。
/// 成果物（パス・バイト列）は外から受けず、腕の中で作った metallib だけを読む。作業のディレクトリは
/// 出力を読み終えるまで保持し、どの出口でも消える。
#[cfg(feature = "gemm-gate")]
pub fn run_g7(
    cell: GemmGateCell,
    inputs: &GateInputs,
) -> Result<(GateOutput, MetallibFacts), ArmError> {
    let (prepared, launch, c_elems, built) = prepare_g7(cell, inputs)?;
    submit_once(&prepared)?;

    let padded_out = read_buffer::<f32>(&prepared.c, c_elems)?;
    let (m, n) = (cell.row().m(), cell.row().n());
    let out = crop_matrix(&padded_out, launch.eff_m, launch.eff_n, m, n)?;
    let facts = MetallibFacts {
        max_total_threads_per_threadgroup: prepared.pipeline.maxTotalThreadsPerThreadgroup(),
        metallib_sha256: built.sha256(),
    };
    drop(built);
    Ok((GateOutput::F32(out), facts))
}

/// `G7` の用意の戻り。用意した組・起動の形・C の要素数（詰めた後）・metallib の作業のディレクトリ。
///
/// 最後の値は、呼び出し側が出力を読み終えるまで持つ。
#[cfg(feature = "gemm-gate")]
type CoopmatPrepared = (
    PreparedDispatch<CoopmatDims>,
    CoopmatLaunch,
    usize,
    crate::metallib::Built,
);

/// `G7` の用意。腕・起動の形・dtype と入力の種類を検査してから [`prepare_coopmat`] を呼ぶ。
#[cfg(feature = "gemm-gate")]
fn prepare_g7(cell: GemmGateCell, inputs: &GateInputs) -> Result<CoopmatPrepared, ArmError> {
    if cell.arm() != GemmGateArm::G7 {
        return Err(ArmError::UnsupportedCell);
    }
    let launch = coopmat_launch_for(cell).ok_or(ArmError::UnsupportedCell)?;
    let dims = (cell.row().m(), cell.row().n(), cell.row().k());
    match (cell.dtype(), inputs) {
        (GemmInputDtype::F32, GateInputs::F32(i)) => {
            prepare_coopmat(launch, dims, i.a(), i.b(), 0.0_f32)
        }
        (GemmInputDtype::F16Acc, GateInputs::Binary16(i)) => {
            prepare_coopmat(launch, dims, i.a(), i.b(), 0_u16)
        }
        _ => Err(ArmError::DtypeMismatch),
    }
}

/// 入力の要素の型 `T`（f32 か binary16 のビット列）で A・B を詰め、metallib からキューまでを用意する。
///
/// `T` はカーネルが宣言する A・B の要素の型と同じ大きさで、組は `prepare_g7` の `match` が決める。C は常に f32。
#[cfg(feature = "gemm-gate")]
fn prepare_coopmat<T: Copy>(
    launch: CoopmatLaunch,
    (m, n, k): (usize, usize, usize),
    a: &[T],
    b: &[T],
    zero: T,
) -> Result<CoopmatPrepared, ArmError> {
    let a_padded = pad_matrix(a, m, k, launch.eff_m, launch.eff_k, zero)?;
    let b_padded = pad_matrix(b, k, n, launch.eff_k, launch.eff_n, zero)?;
    let c_elems = launch
        .eff_m
        .checked_mul(launch.eff_n)
        .ok_or(ArmError::Overflow)?;

    // 作業のディレクトリは出力を読み終えるまで保持する。
    let built = crate::metallib::build_metallib(&launch.kernel)?;

    let device = MTLCreateSystemDefaultDevice().ok_or(ArmError::NoDevice)?;
    let url = file_url(built.metallib())?;
    let library = new_library_from_url(&device, &url)?;
    let name_string = make_nsstring(launch.kernel.entry)?;
    let function = new_function_by_name(&library, &name_string)?;
    let pipeline = device
        .newComputePipelineStateWithFunction_error(&function)
        .map_err(|_| ArmError::PipelineFailed)?;
    let max_threads = pipeline.maxTotalThreadsPerThreadgroup();
    if launch.threads > max_threads {
        return Err(ArmError::ThreadsExceeded);
    }

    let a_buffer = new_shared_buffer(&device, a_padded.len(), size_of::<T>())?;
    let b_buffer = new_shared_buffer(&device, b_padded.len(), size_of::<T>())?;
    let c_buffer = new_shared_buffer(&device, c_elems, size_of::<f32>())?;
    write_buffer(&a_buffer, &a_padded)?;
    write_buffer(&b_buffer, &b_padded)?;
    zero_buffer(&c_buffer)?;

    let queue = device.newCommandQueue().ok_or(ArmError::AllocationFailed)?;
    let constants = CoopmatDims {
        m: to_u32(launch.eff_m)?,
        k: to_u32(launch.eff_k)?,
        n: to_u32(launch.eff_n)?,
    };
    let prepared = PreparedDispatch {
        device,
        pipeline,
        queue,
        a: a_buffer,
        b: b_buffer,
        c: c_buffer,
        constants,
        groups: MTLSize {
            width: launch.groups_width,
            height: launch.groups_height,
            depth: 1,
        },
        threads: MTLSize {
            width: launch.threads,
            height: 1,
            depth: 1,
        },
    };
    Ok((prepared, launch, c_elems, built))
}

/// 用意した組を `counts.total()` 回、前の完了を待ってから次を投入し、投入ごとの時間を投入の順に返す。
///
/// `encode_ns` は command buffer の作成の直前から `commit` の直前まで、`submit_complete_ns` はそこから
/// 完了の待ちの戻りの直後まで。完了の状態と GPU の時刻は、時間を取り終えてから読む。
#[cfg(feature = "gemm-gate")]
fn submit_series<V: Copy>(
    prepared: &PreparedDispatch<V>,
    counts: PerfCounts,
) -> Result<Vec<PerfSubmission>, ArmError> {
    let total = counts.total();
    let mut submissions = Vec::new();
    submissions
        .try_reserve_exact(total)
        .map_err(|_| ArmError::AllocationFailed)?;
    for _ in 0..total {
        // 1 回分の一時オブジェクトは、時間の区間の外で pool が排出する。
        let submission = autoreleasepool(|_| -> Result<PerfSubmission, ArmError> {
            let started = Instant::now();
            let command_buffer = encode_dispatch(prepared)?;
            let encoded = Instant::now();
            command_buffer.commit();
            command_buffer.waitUntilCompleted();
            let completed = Instant::now();
            if command_buffer.status() != MTLCommandBufferStatus::Completed {
                return Err(ArmError::SubmitFailed);
            }
            let (start, end) = command_buffer_gpu_seconds(&command_buffer)?;
            Ok(PerfSubmission {
                submit_complete_ns: duration_ns(completed.duration_since(encoded))?,
                encode_ns: duration_ns(encoded.duration_since(started))?,
                gpu_ns: Some(gpu_ns_from_seconds(start, end)?),
            })
        })?;
        submissions.push(submission);
    }
    Ok(submissions)
}

/// 経過時間を整数の ns にする。`u64` に収まらなければ `Overflow`。
#[cfg(feature = "gemm-gate")]
fn duration_ns(elapsed: Duration) -> Result<u64, ArmError> {
    u64::try_from(elapsed.as_nanos()).map_err(|_| ArmError::Overflow)
}

/// 詰め物 → コンパイル → pipeline → バッファ → 投入 → 完了待ち → 切り出し、を 1 回だけ行う。
#[cfg(feature = "gemm-gate")]
fn dispatch<T: Copy>(
    launch: &Launch,
    source: &str,
    (m, n, k): (usize, usize, usize),
    a: &[T],
    b: &[T],
    zero: T,
) -> Result<(Vec<T>, PipelineFacts), ArmError> {
    let a_padded = pad_matrix(a, m, k, launch.eff_m, launch.eff_k, zero)?;
    let b_padded = pad_matrix(b, k, n, launch.eff_k, launch.eff_n, zero)?;
    let c_elems = launch
        .eff_m
        .checked_mul(launch.eff_n)
        .ok_or(ArmError::Overflow)?;

    let device = MTLCreateSystemDefaultDevice().ok_or(ArmError::NoDevice)?;
    let options = compile_options()?;
    let source_string = make_nsstring(source)?;
    let name_string = make_nsstring(launch.entry.name())?;
    let library = new_library(&device, &source_string, &options)?;
    let values = MTLFunctionConstantValues::new();
    for (index, value) in launch.constants {
        let index = usize::try_from(index).map_err(|_| ArmError::Overflow)?;
        match value {
            ConstantValue::UInt(v) => set_constant(&values, &v, MTLDataType::UInt, index),
            ConstantValue::Bool(v) => set_constant(&values, &v, MTLDataType::Bool, index),
        }
    }
    let function = new_function(&library, &name_string, &values)?;
    let pipeline = device
        .newComputePipelineStateWithFunction_error(&function)
        .map_err(|_| ArmError::PipelineFailed)?;
    let max_threads = pipeline.maxTotalThreadsPerThreadgroup();
    if launch.threads > max_threads {
        return Err(ArmError::ThreadsExceeded);
    }

    let a_buffer = new_shared_buffer(&device, a_padded.len(), size_of::<T>())?;
    let b_buffer = new_shared_buffer(&device, b_padded.len(), size_of::<T>())?;
    let c_buffer = new_shared_buffer(&device, c_elems, size_of::<T>())?;
    write_buffer(&a_buffer, &a_padded)?;
    write_buffer(&b_buffer, &b_padded)?;
    zero_buffer(&c_buffer)?;

    let queue = device.newCommandQueue().ok_or(ArmError::AllocationFailed)?;
    let command_buffer = queue.commandBuffer().ok_or(ArmError::SubmitFailed)?;
    let encoder = command_buffer
        .computeCommandEncoder()
        .ok_or(ArmError::SubmitFailed)?;
    encoder.setComputePipelineState(&pipeline);
    bind_buffers(&encoder, &[&a_buffer, &b_buffer, &c_buffer]);
    let dims = Dims {
        m: to_u32(launch.eff_m)?,
        n: to_u32(launch.eff_n)?,
        k: to_u32(launch.eff_k)?,
    };
    set_bytes(&encoder, &dims, 3);
    if launch.buffers == BufferLayout::F32Seven {
        let strides = Strides {
            lda: dims.k,
            ldb: dims.n,
            trans_a: 0,
            trans_b: 0,
        };
        let region = Region {
            row_off: 0,
            col_off: 0,
            rows: to_u32(launch.groups_height)?,
            cols: to_u32(launch.groups_width)?,
        };
        let split_k = SplitK {
            partitions: 1,
            k_per_partition: dims.k,
            reserved0: 0,
            reserved1: 0,
        };
        set_bytes(&encoder, &strides, 4);
        set_bytes(&encoder, &region, 5);
        set_bytes(&encoder, &split_k, 6);
    }
    set_threadgroup_memory(&encoder, launch.threadgroup_memory);
    encoder.dispatchThreadgroups_threadsPerThreadgroup(
        MTLSize {
            width: launch.groups_width,
            height: launch.groups_height,
            depth: 1,
        },
        MTLSize {
            width: launch.threads,
            height: 1,
            depth: 1,
        },
    );
    encoder.endEncoding();
    command_buffer.commit();
    command_buffer.waitUntilCompleted();
    if command_buffer.status() != MTLCommandBufferStatus::Completed {
        return Err(ArmError::SubmitFailed);
    }

    let padded_out = read_buffer::<T>(&c_buffer, c_elems)?;
    let out = crop_matrix(&padded_out, launch.eff_m, launch.eff_n, m, n)?;
    let facts = PipelineFacts {
        max_total_threads_per_threadgroup: max_threads,
        threadgroup_memory_length: launch.threadgroup_memory,
    };
    Ok((out, facts))
}

#[cfg(feature = "gemm-gate")]
fn to_u32(x: usize) -> Result<u32, ArmError> {
    u32::try_from(x).map_err(|_| ArmError::Overflow)
}

/// 数学モードを `Safe`、関数の精度を `Precise` にしたコンパイルのオプションを作る。
///
/// 設定の関数を持たない環境では、設定を呼ぶ前に `Err` を返し、既定のオプションで黙って作らない。
/// 言語版は設定しない。
#[cfg(feature = "gemm-gate")]
fn compile_options() -> Result<Retained<MTLCompileOptions>, ArmError> {
    let options = MTLCompileOptions::new();
    if !options.respondsToSelector(sel!(setMathMode:))
        || !options.respondsToSelector(sel!(setMathFloatingPointFunctions:))
    {
        return Err(ArmError::MissingCompileOption);
    }
    options.setMathMode(MTLMathMode::Safe);
    options.setMathFloatingPointFunctions(MTLMathFloatingPointFunctions::Precise);
    Ok(options)
}

/// UTF-8 の文字列から `NSString` を作る。
fn make_nsstring(text: &str) -> Result<Retained<AnyObject>, ArmError> {
    let class = AnyClass::get(c"NSString").ok_or(ArmError::AllocationFailed)?;
    let bytes = text.as_ptr().cast::<c_void>();
    // SAFETY: `class` は実行時から得た `NSString` のクラスで、`alloc` は引数を取らず `Allocated` を返す。
    // `initWithBytes:length:encoding:` には、`text` の先頭を指す `bytes` と、その実際の長さ `text.len()`、
    // UTF-8 を表す定数 4 を渡す。`text` は `&str` なので有効な UTF-8 で、この呼び出しの間だけ生き、
    // 初期化は内容をコピーする。戻りは失敗で nil になりうるので `Option` で受ける。
    let object: Option<Retained<AnyObject>> = unsafe {
        let allocated: Allocated<AnyObject> = msg_send![class, alloc];
        msg_send![allocated, initWithBytes: bytes, length: text.len(), encoding: UTF8_ENCODING]
    };
    object.ok_or(ArmError::AllocationFailed)
}

/// ソースの文字列から library を作る。失敗の中身は読まず固定の `Err` にする。
fn new_library(
    device: &ProtocolObject<dyn MTLDevice>,
    source: &AnyObject,
    options: &MTLCompileOptions,
) -> Result<Retained<ProtocolObject<dyn MTLLibrary>>, ArmError> {
    let mut error: *mut AnyObject = ptr::null_mut();
    // SAFETY: `device` は生きている Metal の device で、`newLibraryWithSource:options:error:` を受ける。
    // `source` は `make_nsstring` が作った `NSString`、`options` は生きている `MTLCompileOptions`で、
    // どれもこの呼び出しの間だけ参照される。最後の引数は `NSError **` に当たる、局所の
    // `*mut AnyObject` を指す書き込み先で、呼び出しの間だけ生きる。戻りは `new` 系の所有で、
    // 失敗で nil になりうるので `Option` で受ける。
    let library: Option<Retained<ProtocolObject<dyn MTLLibrary>>> = unsafe {
        msg_send![device, newLibraryWithSource: source, options: options, error: &mut error]
    };
    library.ok_or(ArmError::CompileFailed)
}

/// library から、function constant を当てた入口の関数を作る。失敗の中身は読まない。
#[cfg(feature = "gemm-gate")]
fn new_function(
    library: &ProtocolObject<dyn MTLLibrary>,
    name: &AnyObject,
    values: &MTLFunctionConstantValues,
) -> Result<Retained<ProtocolObject<dyn MTLFunction>>, ArmError> {
    let mut error: *mut AnyObject = ptr::null_mut();
    // SAFETY: `library` は生きている library で、`newFunctionWithName:constantValues:error:` を受ける。
    // `name` は `make_nsstring` が作った `NSString`、`values` は生きている `MTLFunctionConstantValues`で、
    // どれもこの呼び出しの間だけ参照される。最後の引数は `NSError **` に当たる、局所の
    // `*mut AnyObject` を指す書き込み先で、呼び出しの間だけ生きる。戻りは `new` 系の所有で、
    // 失敗で nil になりうるので `Option` で受ける。
    let function: Option<Retained<ProtocolObject<dyn MTLFunction>>> = unsafe {
        msg_send![library, newFunctionWithName: name, constantValues: values, error: &mut error]
    };
    function.ok_or(ArmError::FunctionFailed)
}

/// ファイルのパスから `NSURL` を作る。
#[cfg(feature = "gemm-gate")]
fn file_url(path: &Path) -> Result<Retained<AnyObject>, ArmError> {
    let text = path.to_str().ok_or(ArmError::WorkDirFailed)?;
    let path_string = make_nsstring(text)?;
    let class = AnyClass::get(c"NSURL").ok_or(ArmError::AllocationFailed)?;
    // SAFETY: `class` は実行時から得た `NSURL` のクラスで、`fileURLWithPath:` はクラスメソッドとして
    // `NSString` を 1 つ取る。`path_string` は `make_nsstring` が作った生きている `NSString` で、
    // 呼び出しの間だけ参照される。戻りは自動解放のオブジェクトで、`Retained` が保持を取る。
    // 失敗で nil になりうるので `Option` で受ける。
    let url: Option<Retained<AnyObject>> =
        unsafe { msg_send![class, fileURLWithPath: &*path_string] };
    url.ok_or(ArmError::WorkDirFailed)
}

/// metallib のファイルの URL から library を作る。失敗の中身は読まず固定の `Err` にする。
#[cfg(feature = "gemm-gate")]
fn new_library_from_url(
    device: &ProtocolObject<dyn MTLDevice>,
    url: &AnyObject,
) -> Result<Retained<ProtocolObject<dyn MTLLibrary>>, ArmError> {
    let mut error: *mut AnyObject = ptr::null_mut();
    // SAFETY: `device` は生きている Metal の device で、`newLibraryWithURL:error:` を受ける。
    // `url` は `file_url` が作った生きている `NSURL` で、この呼び出しの間だけ参照される。
    // 最後の引数は `NSError **` に当たる、局所の `*mut AnyObject` を指す書き込み先で、呼び出しの間だけ
    // 生きる。戻りは `new` 系の所有で、失敗で nil になりうるので `Option` で受ける。
    let library: Option<Retained<ProtocolObject<dyn MTLLibrary>>> =
        unsafe { msg_send![device, newLibraryWithURL: url, error: &mut error] };
    library.ok_or(ArmError::LibraryLoadFailed)
}

/// library から、名前で入口の関数を作る（function constant は使わない）。
fn new_function_by_name(
    library: &ProtocolObject<dyn MTLLibrary>,
    name: &AnyObject,
) -> Result<Retained<ProtocolObject<dyn MTLFunction>>, ArmError> {
    // SAFETY: `library` は生きている library で、`newFunctionWithName:` を受ける。
    // `name` は `make_nsstring` が作った生きている `NSString` で、この呼び出しの間だけ参照される。
    // 戻りは `new` 系の所有で、見つからないと nil になるので `Option` で受ける。
    let function: Option<Retained<ProtocolObject<dyn MTLFunction>>> =
        unsafe { msg_send![library, newFunctionWithName: name] };
    function.ok_or(ArmError::FunctionFailed)
}

/// function constant を 1 つ設定する。`value` の型は `data_type` の大きさと一致させる呼び出しだけがある
/// （`UInt` は `u32`、`Bool` は `bool`）。
#[cfg(feature = "gemm-gate")]
fn set_constant<V>(
    values: &MTLFunctionConstantValues,
    value: &V,
    data_type: MTLDataType,
    index: usize,
) {
    let pointer = NonNull::from(value).cast::<c_void>();
    // SAFETY: `pointer` は `value` を指す非 null のポインタで、この呼び出しの間だけ生きる。呼び出し側は
    // `data_type` が `UInt` のとき `V = u32`（4 バイト・4 バイト整列）、`Bool` のとき `V = bool`（1 バイト）
    // だけを渡し、Metal が読む大きさと整列が `V` と一致する。`index` は表の固定の値（0〜17）で、
    // Metal は設定の値をコピーする。
    unsafe {
        values.setConstantValue_type_atIndex(pointer, data_type, index);
    }
}

/// 共有のストレージモードのバッファを `elems × elem_size` バイトで確保する。0 長は拒否する。
fn new_shared_buffer(
    device: &ProtocolObject<dyn MTLDevice>,
    elems: usize,
    elem_size: usize,
) -> Result<Retained<ProtocolObject<dyn MTLBuffer>>, ArmError> {
    let bytes = elems.checked_mul(elem_size).ok_or(ArmError::Overflow)?;
    if bytes == 0 {
        return Err(ArmError::AllocationFailed);
    }
    device
        .newBufferWithLength_options(bytes, MTLResourceOptions::StorageModeShared)
        .ok_or(ArmError::AllocationFailed)
}

/// `data` と同じ長さの共有バッファを作り、`data` を書く。
#[cfg(feature = "gemm-gate")]
fn new_filled_buffer<T: Copy>(
    device: &ProtocolObject<dyn MTLDevice>,
    data: &[T],
) -> Result<Retained<ProtocolObject<dyn MTLBuffer>>, ArmError> {
    let buffer = new_shared_buffer(device, data.len(), size_of::<T>())?;
    write_buffer(&buffer, data)?;
    Ok(buffer)
}

/// バッファの先頭へ `data` を書く。バッファの長さを超える書き込みは拒否する。
fn write_buffer<T: Copy>(
    buffer: &ProtocolObject<dyn MTLBuffer>,
    data: &[T],
) -> Result<(), ArmError> {
    let bytes = data
        .len()
        .checked_mul(size_of::<T>())
        .ok_or(ArmError::Overflow)?;
    if bytes > buffer.length() {
        return Err(ArmError::LengthMismatch);
    }
    let destination = buffer.contents().cast::<T>();
    // SAFETY: `destination` は共有ストレージのバッファの先頭で、長さは直前の検査で `bytes` 以上と分かり、
    // バッファは CPU から書ける。`T` の整列は Metal のバッファの先頭の整列（16 バイト以上）に収まる。
    // `data` は別の確保なので領域は重ならない。この時点でそのバッファを使う GPU の仕事は、未投入か、
    // 完了を確かめ済み。
    unsafe {
        ptr::copy_nonoverlapping(data.as_ptr(), destination.as_ptr(), data.len());
    }
    Ok(())
}

/// バッファの全体を 0 で埋める。
fn zero_buffer(buffer: &ProtocolObject<dyn MTLBuffer>) -> Result<(), ArmError> {
    let destination = buffer.contents().cast::<u8>();
    // SAFETY: `destination` は共有ストレージのバッファの先頭で、`length()` バイトが CPU から書ける。
    // この時点でそのバッファを使う GPU の仕事は投入されていない。
    unsafe {
        ptr::write_bytes(destination.as_ptr(), 0, buffer.length());
    }
    Ok(())
}

/// 完了待ちの後のバッファから、先頭の `elems` 要素を読む。バッファの長さを超える読み出しは拒否する。
fn read_buffer<T: Copy>(
    buffer: &ProtocolObject<dyn MTLBuffer>,
    elems: usize,
) -> Result<Vec<T>, ArmError> {
    let bytes = elems
        .checked_mul(size_of::<T>())
        .ok_or(ArmError::Overflow)?;
    if bytes > buffer.length() {
        return Err(ArmError::LengthMismatch);
    }
    let source = buffer.contents().cast::<T>();
    // SAFETY: 呼び出し側は `waitUntilCompleted` と完了の状態の確認の後にだけ呼ぶので、GPU の書き込みは
    // 終わっていて、CPU との読み書きが重ならない。`source` はバッファの先頭で、長さは直前の検査で
    // `elems` 要素以上と分かる。バッファは 0 で埋めてから渡したので全要素が初期化済みで、
    // `T` は `f32` か `u16` か `u8` でどんなビット列も有効な値になる。
    let slice = unsafe { std::slice::from_raw_parts(source.as_ptr(), elems) };
    Ok(slice.to_vec())
}

/// A・B・C を buffer 0〜2 に offset 0 で束縛する。
fn bind_buffers(
    encoder: &ProtocolObject<dyn MTLComputeCommandEncoder>,
    buffers: &[&Retained<ProtocolObject<dyn MTLBuffer>>; 3],
) {
    // SAFETY: 3 つのバッファは呼び出し側が保持していて、完了待ちが終わるまで生きる（エンコーダは
    // 保持しないため、呼び出し側の保持が生存を保証する）。offset 0 はどのバッファの範囲にも収まり、
    // index 0〜2 は kernel が宣言する buffer の範囲内。固定のソースの腕ではソースの sha256 の照合が
    // その前提を保つ。`run_g5`・`run_g5_perf` の腕では、ソースと入口が宣言どおりにだけ buffer を使うことを
    // それぞれの `# Safety` の契約として呼び出し側が保証する（照合・入口名の形の検査・門の入口の検証レイヤーは
    // 補助で、データ競合や束縛の契約までは保証しない）。内容は kernel が読む型（f32 か binary16）の
    // 行優先の列で、C だけが書かれる。
    // 要素ごとの加算の腕（`run_single_element_add_gpu_times`）では、固定のソースの入口が slot 0・1 を読み、
    // slot 2 に書くだけで、要素数 1・グリッド 1 のため各バッファの先頭の 1 要素にしか触れない
    // （呼び出し箇所のコメントに根拠がある）。
    unsafe {
        for (index, buffer) in buffers.iter().enumerate() {
            encoder.setBuffer_offset_atIndex(Some(&***buffer), 0, index);
        }
    }
}

/// `repr(C)` の小さな値を `setBytes` で渡す。
fn set_bytes<V: Copy>(
    encoder: &ProtocolObject<dyn MTLComputeCommandEncoder>,
    value: &V,
    index: usize,
) {
    let pointer = NonNull::from(value).cast::<c_void>();
    // SAFETY: `pointer` は `value` を指す非 null のポインタで、`size_of::<V>()` バイトが読める。`V` は
    // この module の `repr(C)` の `u32` だけの構造体で、padding を持たない。Metal は呼び出しの間に
    // バイト列をコピーするので、`value` の生存はこの呼び出しの間で足りる。大きさは 4096 バイト未満で、
    // `index` は kernel が宣言する buffer の範囲内。両方の腕で、その前提は `bind_buffers` の根拠と同じ手順が保つ。
    unsafe {
        encoder.setBytes_length_atIndex(pointer, size_of::<V>(), index);
    }
}

/// threadgroup のメモリ長を index 0 に設定する。
#[cfg(feature = "gemm-gate")]
fn set_threadgroup_memory(encoder: &ProtocolObject<dyn MTLComputeCommandEncoder>, length: usize) {
    // SAFETY: index 0 は kernel が宣言する threadgroup のメモリの先頭で、`length` は起動の表の値
    // （16 の倍数で、device の上限より小さい固定値）。設定は呼び出しの間にエンコーダの状態へ書かれるだけ。
    unsafe {
        encoder.setThreadgroupMemoryLength_atIndex(length, 0);
    }
}

/// 描画先の 1 行のバイト数（`Rgba8Unorm`）。
#[cfg(feature = "gemm-gate")]
const DRAW_ROW_BYTES: usize = DRAW_GATE_WIDTH as usize * 4;
/// 描画先の全体のバイト数。読み戻しのバッファの長さ。
#[cfg(feature = "gemm-gate")]
const DRAW_IMAGE_BYTES: usize = DRAW_ROW_BYTES * DRAW_GATE_HEIGHT as usize;
/// 頂点の段の buffer の番号。頂点。
#[cfg(feature = "gemm-gate")]
const DRAW_VERTEX_INDEX: usize = 0;
/// 頂点の段の buffer の番号。描画ごとの `[i, dyn]`。
#[cfg(feature = "gemm-gate")]
const DRAW_DATA_INDEX: usize = 1;

/// 描画の比較の 1 行を `arm` で描き、フレームの順に画像（行優先の `Rgba8Unorm`）を返す。
///
/// 同じ描画先に、フレームごとに消去してから描く。フレームの完了を待って状態を確かめてから画像を読み、
/// その後で次のフレームのデータを書く。GPU が読み書きする範囲は投入の前に照らし、外れたら投入しない。
/// 失敗が 1 件でもあれば全体が `Err`。正解との比べは呼び出し側が持つ。
#[cfg(feature = "gemm-gate")]
pub fn run_draw_gate_row(arm: MetalDrawArm, row: DrawGateRow) -> Result<Vec<Vec<u8>>, ArmError> {
    autoreleasepool(|_| draw_row(arm, row))
}

/// 1 行の描画に要る、腕に依らない物。完了の待ちが終わるまで、`draw_row` が全部を保持する。
#[cfg(feature = "gemm-gate")]
struct DrawTargets {
    pipelines: [Retained<ProtocolObject<dyn MTLRenderPipelineState>>; 2],
    vertices: [Retained<ProtocolObject<dyn MTLBuffer>>; 2],
    texture: Retained<ProtocolObject<dyn MTLTexture>>,
    readback: Retained<ProtocolObject<dyn MTLBuffer>>,
}

/// 腕ごとの、描画ごとのデータの渡し方。
#[cfg(feature = "gemm-gate")]
enum DrawData {
    /// CPU 側に持つデータの全体。描画ごとに 8 バイトを定数として写す。
    Constants(Vec<u8>),
    /// 全件のデータのバッファと、間接描画の引数のバッファ。
    Indirect {
        data: Retained<ProtocolObject<dyn MTLBuffer>>,
        arguments: Retained<ProtocolObject<dyn MTLBuffer>>,
    },
    /// 全件のデータのバッファと、行の頭で 1 回だけ記録した間接コマンドバッファ。
    Commands {
        data: Retained<ProtocolObject<dyn MTLBuffer>>,
        commands: Retained<ProtocolObject<dyn MTLIndirectCommandBuffer>>,
    },
}

/// 1 フレームで積む描画の渡し方。
#[cfg(feature = "gemm-gate")]
enum DrawFrame<'a> {
    /// 描画の順に並ぶ定数。
    Constants(Vec<[u8; 8]>),
    /// 全件のデータのバッファと、間接描画の引数のバッファ。
    Indirect {
        data: &'a ProtocolObject<dyn MTLBuffer>,
        arguments: &'a ProtocolObject<dyn MTLBuffer>,
    },
    /// 全件のデータのバッファと、記録済みの間接コマンドバッファ。
    Commands {
        data: &'a ProtocolObject<dyn MTLBuffer>,
        commands: &'a ProtocolObject<dyn MTLIndirectCommandBuffer>,
    },
}

/// device・パイプライン・バッファ・描画先を作り、範囲を照らしてから全フレームを描く。
#[cfg(feature = "gemm-gate")]
fn draw_row(arm: MetalDrawArm, row: DrawGateRow) -> Result<Vec<Vec<u8>>, ArmError> {
    let device = MTLCreateSystemDefaultDevice().ok_or(ArmError::NoDevice)?;
    // 描画の間接コマンドバッファは、Apple3 か Mac2 の族の device で使える。
    if arm.supports_indirect_commands()
        && !(device.supportsFamily(MTLGPUFamily::Apple3)
            || device.supportsFamily(MTLGPUFamily::Mac2))
    {
        return Err(ArmError::DeviceUnsupported);
    }
    let targets = new_draw_targets(&device, arm)?;
    let draws = planned_draws(row)?;
    for vertex_buffer in &targets.vertices {
        check_vertex_range(0, DRAW_GATE_VERTEX_COUNT, vertex_buffer.length())?;
    }
    check_readback_range(
        DRAW_GATE_WIDTH as usize,
        DRAW_GATE_HEIGHT as usize,
        DRAW_ROW_BYTES,
        targets.readback.length(),
    )?;

    let initial = row.initial_data_bytes().map_err(input_error)?;
    let mut data = match arm {
        MetalDrawArm::Plain => DrawData::Constants(initial),
        MetalDrawArm::Indirect => {
            let bytes = indirect_argument_bytes(&draws)?;
            let data = new_shared_buffer(&device, initial.len(), 1)?;
            write_buffer(&data, &initial)?;
            let arguments = new_shared_buffer(&device, bytes.len(), 1)?;
            write_buffer(&arguments, &bytes)?;
            let vertex_len = targets.vertices[0]
                .length()
                .min(targets.vertices[1].length());
            check_indirect_range(
                &bytes,
                arguments.length(),
                row.draws(),
                vertex_len,
                data.length(),
            )?;
            DrawData::Indirect { data, arguments }
        }
        MetalDrawArm::CommandBuffer => {
            let planned = planned_commands(&draws)?;
            let data = new_shared_buffer(&device, initial.len(), 1)?;
            write_buffer(&data, &initial)?;
            let vertex_len = targets.vertices[0]
                .length()
                .min(targets.vertices[1].length());
            check_command_range(&planned, row.draws(), vertex_len, data.length())?;
            let commands = record_commands(&device, &targets, &data, &planned)?;
            DrawData::Commands { data, commands }
        }
    };

    let queue = device.newCommandQueue().ok_or(ArmError::AllocationFailed)?;
    let mut images = Vec::new();
    for frame in 0..DRAW_GATE_FRAME_COUNT {
        let head = row.frame_data_bytes(frame).map_err(input_error)?;
        // 前のフレームは完了を確かめ終えているので、GPU が読むバッファを書き換えてよい。
        let commands = match &mut data {
            DrawData::Constants(bytes) => {
                bytes
                    .get_mut(..head.len())
                    .ok_or(ArmError::LengthMismatch)?
                    .copy_from_slice(&head);
                DrawFrame::Constants(constant_entries(bytes, &draws)?)
            }
            DrawData::Indirect { data, arguments } => {
                write_buffer(data, &head)?;
                DrawFrame::Indirect { data, arguments }
            }
            DrawData::Commands { data, commands } => {
                write_buffer(data, &head)?;
                DrawFrame::Commands { data, commands }
            }
        };
        let image = autoreleasepool(|_| draw_frame(&queue, &targets, &draws, &commands))?;
        images
            .try_reserve(1)
            .map_err(|_| ArmError::AllocationFailed)?;
        images.push(image);
    }
    Ok(images)
}

/// 共通の入力を作る関数の失敗を、腕の失敗に写す。
#[cfg(feature = "gemm-gate")]
fn input_error(error: ReferenceError) -> ArmError {
    match error {
        ReferenceError::AllocationFailed => ArmError::AllocationFailed,
        ReferenceError::LengthMismatch { .. } => ArmError::LengthMismatch,
        ReferenceError::SizeOverflow => ArmError::Overflow,
    }
}

/// 固定の MSL からパイプラインを作り、頂点バッファ・描画先・0 で埋めた読み戻しのバッファを用意する。
#[cfg(feature = "gemm-gate")]
fn new_draw_targets(
    device: &ProtocolObject<dyn MTLDevice>,
    arm: MetalDrawArm,
) -> Result<DrawTargets, ArmError> {
    let source = make_nsstring(DRAW_GATE_MSL)?;
    let library = new_library(device, &source, &MTLCompileOptions::new())?;
    let fragment_name = make_nsstring(DRAW_GATE_FRAGMENT_ENTRY)?;
    let fragment = new_function_by_name(&library, &fragment_name)?;
    let pipeline = |entry: &str| {
        let name = make_nsstring(entry)?;
        let vertex = new_function_by_name(&library, &name)?;
        new_draw_pipeline(device, &vertex, &fragment, arm.supports_indirect_commands())
    };
    let [first, second] = arm.vertex_entries();
    let pipelines = [pipeline(first)?, pipeline(second)?];

    let vertex_buffer = |mark: u32| {
        let bytes = draw_gate_vertex_bytes(mark);
        let buffer = new_shared_buffer(device, bytes.len(), 1)?;
        write_buffer(&buffer, &bytes)?;
        Ok::<_, ArmError>(buffer)
    };
    let vertices = [vertex_buffer(0)?, vertex_buffer(1)?];

    let texture = new_draw_texture(device)?;
    let readback = new_shared_buffer(device, DRAW_IMAGE_BYTES, 1)?;
    zero_buffer(&readback)?;
    Ok(DrawTargets {
        pipelines,
        vertices,
        texture,
        readback,
    })
}

/// 色の添付が 1 つ（`Rgba8Unorm`）の描画のパイプラインを作る。失敗の中身は読まない。
#[cfg(feature = "gemm-gate")]
fn new_draw_pipeline(
    device: &ProtocolObject<dyn MTLDevice>,
    vertex: &ProtocolObject<dyn MTLFunction>,
    fragment: &ProtocolObject<dyn MTLFunction>,
    indirect_commands: bool,
) -> Result<Retained<ProtocolObject<dyn MTLRenderPipelineState>>, ArmError> {
    let descriptor = MTLRenderPipelineDescriptor::new();
    if indirect_commands {
        descriptor.setSupportIndirectCommandBuffers(true);
    }
    descriptor.setVertexFunction(Some(vertex));
    descriptor.setFragmentFunction(Some(fragment));
    let attachments = descriptor.colorAttachments();
    // SAFETY: 渡す添え字は定数 0 で、色の添付の上限（8）の内にある。`attachments` は直前に作って
    // この関数が保持している記述子の物で、戻りは `Retained` が保持する。
    let color = unsafe { attachments.objectAtIndexedSubscript(0) };
    color.setPixelFormat(MTLPixelFormat::RGBA8Unorm);
    device
        .newRenderPipelineStateWithDescriptor_error(&descriptor)
        .map_err(|_| ArmError::PipelineFailed)
}

/// 描画先のテクスチャ（`DRAW_GATE_WIDTH` × `DRAW_GATE_HEIGHT` の `Rgba8Unorm`、GPU だけが読み書きする）を作る。
#[cfg(feature = "gemm-gate")]
fn new_draw_texture(
    device: &ProtocolObject<dyn MTLDevice>,
) -> Result<Retained<ProtocolObject<dyn MTLTexture>>, ArmError> {
    // SAFETY: 幅と高さは定数 `DRAW_GATE_WIDTH`・`DRAW_GATE_HEIGHT`（どちらも 512）で、0 ではなく
    // 2 次元のテクスチャの大きさの上限の内にある。ミップは作らない。形式の `RGBA8Unorm` は描画先に使える。
    let descriptor = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            MTLPixelFormat::RGBA8Unorm,
            DRAW_GATE_WIDTH as usize,
            DRAW_GATE_HEIGHT as usize,
            false,
        )
    };
    descriptor.setStorageMode(MTLStorageMode::Private);
    descriptor.setUsage(MTLTextureUsage::RenderTarget);
    device
        .newTextureWithDescriptor(&descriptor)
        .ok_or(ArmError::AllocationFailed)
}

/// 消去してから全部の描画を積み、画像を読み戻しのバッファへ写して投入し、完了を確かめてから読む。
#[cfg(feature = "gemm-gate")]
fn draw_frame(
    queue: &ProtocolObject<dyn MTLCommandQueue>,
    targets: &DrawTargets,
    draws: &[PlannedDraw],
    commands: &DrawFrame<'_>,
) -> Result<Vec<u8>, ArmError> {
    let pass = MTLRenderPassDescriptor::renderPassDescriptor();
    let attachments = pass.colorAttachments();
    // SAFETY: 渡す添え字は定数 0 で、色の添付の上限（8）の内にある。`attachments` はこの関数が
    // 保持している記述子の物で、戻りは `Retained` が保持する。
    let color = unsafe { attachments.objectAtIndexedSubscript(0) };
    color.setTexture(Some(&targets.texture));
    color.setLoadAction(MTLLoadAction::Clear);
    color.setStoreAction(MTLStoreAction::Store);
    let [red, green, blue, alpha] = DRAW_GATE_CLEAR_COLOR.map(f64::from);
    color.setClearColor(MTLClearColor {
        red,
        green,
        blue,
        alpha,
    });

    let command_buffer = queue.commandBuffer().ok_or(ArmError::SubmitFailed)?;
    let encoder = command_buffer
        .renderCommandEncoderWithDescriptor(&pass)
        .ok_or(ArmError::SubmitFailed)?;
    // ここから `endEncoding` までは早く戻らない（閉じていないエンコーダを捨てない）。
    encode_draws(&encoder, targets, draws, commands);
    encoder.endEncoding();

    let blit = command_buffer
        .blitCommandEncoder()
        .ok_or(ArmError::SubmitFailed)?;
    copy_image(&blit, &targets.texture, &targets.readback);
    blit.endEncoding();

    command_buffer.commit();
    command_buffer.waitUntilCompleted();
    if command_buffer.status() != MTLCommandBufferStatus::Completed {
        return Err(ArmError::SubmitFailed);
    }
    read_buffer::<u8>(&targets.readback, DRAW_IMAGE_BYTES)
}

/// 描画の順に全部の描画を積む。直に呼ぶ描画と間接描画では、パイプラインと頂点バッファを、組が変わる
/// 描画の前でだけ encoder に設定する。間接コマンドバッファでは命令が自分で持つので設定せず、命令が使う
/// バッファを知らせてから、全部の命令を上限以下の範囲に分けて順に実行する。
///
/// 呼び出し側（`draw_row`）が、頂点の範囲と、間接描画の引数か命令が読む範囲を照らしてから呼ぶ。
#[cfg(feature = "gemm-gate")]
fn encode_draws(
    encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    targets: &DrawTargets,
    draws: &[PlannedDraw],
    commands: &DrawFrame<'_>,
) {
    let mut bound = None;
    let mut set_state = |draw: &PlannedDraw| {
        let state = (draw.pipeline, draw.vertex_buffer);
        if bound != Some(state) {
            encoder.setRenderPipelineState(&targets.pipelines[usize::from(draw.pipeline)]);
            bind_vertex_stage_buffer(
                encoder,
                &targets.vertices[usize::from(draw.vertex_buffer)],
                DRAW_VERTEX_INDEX,
            );
            bound = Some(state);
        }
    };
    match commands {
        DrawFrame::Constants(constants) => {
            for (draw, constant) in draws.iter().zip(constants) {
                set_state(draw);
                set_vertex_constant(encoder, constant);
                draw_triangle(encoder);
            }
        }
        DrawFrame::Indirect { data, arguments } => {
            bind_vertex_stage_buffer(encoder, data, DRAW_DATA_INDEX);
            for (index, draw) in draws.iter().enumerate() {
                set_state(draw);
                // `index < draws.len()` で、引数のバッファは全件ぶんの長さを照らしてある。
                draw_triangle_indirect(encoder, arguments, index * DRAW_GATE_INDIRECT_STRIDE);
            }
        }
        DrawFrame::Commands { data, commands } => {
            // 命令の中のバッファは encoder に束縛しないので、実行の前に使い方を知らせる。
            for buffer in [&*targets.vertices[0], &*targets.vertices[1], *data] {
                encoder.useResource_usage_stages(
                    ProtocolObject::from_ref(buffer),
                    MTLResourceUsage::Read,
                    MTLRenderStages::Vertex,
                );
            }
            execute_commands(encoder, commands, draws.len());
        }
    }
}

/// 頂点の段の buffer `index` に、バッファを offset 0 で束縛する。
#[cfg(feature = "gemm-gate")]
fn bind_vertex_stage_buffer(
    encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    buffer: &ProtocolObject<dyn MTLBuffer>,
    index: usize,
) {
    // SAFETY: 呼び出し元は `encode_draws` だけで、`index` は定数 `DRAW_VERTEX_INDEX`（0）か
    // `DRAW_DATA_INDEX`（1）。offset 0 はどのバッファの範囲にも収まる。バッファは `draw_row` の
    // `targets` か `data` が、`draw_frame` の `waitUntilCompleted` の後まで保持する。長さは、
    // シェーダーが引く範囲以上と `draw_row` が投入の前に照らす（頂点は `check_vertex_range`、
    // データは `check_indirect_range`）。中身は CPU が書いた値で、GPU が使う間は書き換えない。
    // 型は、頂点が MSL の `Vertex` と同じ 16 バイトの要素、データが `uint2` と同じ 8 バイトの要素。
    unsafe {
        encoder.setVertexBuffer_offset_atIndex(Some(buffer), 0, index);
    }
}

/// 描画 1 件の定数 `[i, dyn]` を、頂点の段の buffer 1 に写して渡す。
#[cfg(feature = "gemm-gate")]
fn set_vertex_constant(encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>, constant: &[u8; 8]) {
    let pointer = NonNull::from(constant).cast::<c_void>();
    // SAFETY: `pointer` は生きている 8 バイトの配列 `constant` を指す非 null のポインタで、長さは
    // その `constant.len()`。Metal はこの呼び出しの中で中身を写し、ポインタを持ち続けない。
    // 番号は定数 `DRAW_DATA_INDEX`（1）で、8 バイトは入口が宣言する `uint2` の大きさと同じ。
    unsafe {
        encoder.setVertexBytes_length_atIndex(pointer, constant.len(), DRAW_DATA_INDEX);
    }
}

/// 頂点 0〜2 の三角形を 1 つ描く。
#[cfg(feature = "gemm-gate")]
fn draw_triangle(encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>) {
    // SAFETY: 読む頂点は 0 から `DRAW_GATE_VERTEX_COUNT` 個で、束縛中の頂点バッファがその範囲を持つことは
    // `draw_row` の `check_vertex_range` が同じ定数で照らしてある。パイプライン・頂点バッファ・定数は、
    // 呼び出し元の `encode_draws` がこの呼び出しより前に設定する。
    unsafe {
        encoder.drawPrimitives_vertexStart_vertexCount(
            MTLPrimitiveType::Triangle,
            0,
            DRAW_GATE_VERTEX_COUNT as usize,
        );
    }
}

/// 引数のバッファの `offset` の 1 件で、三角形を間接描画する。
#[cfg(feature = "gemm-gate")]
fn draw_triangle_indirect(
    encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    arguments: &ProtocolObject<dyn MTLBuffer>,
    offset: usize,
) {
    // SAFETY: `offset` は `encode_draws` が `描画の番号 × DRAW_GATE_INDIRECT_STRIDE`（16。4 の倍数）で
    // 作り、番号は描画の数より小さい。`draw_row` の `check_indirect_range` が、全件の引数がバッファに
    // 収まること、頂点の範囲が頂点バッファの中であること、instance の数が 1 で、開始の instance が
    // 描画の数より小さくデータのバッファの中であることを照らしてある。バッファは `draw_row` の `data` が
    // 完了の待ちの後まで保持し、照らした後は引数を書き換えない。中身は `indirect_argument_bytes` が作る
    // 1 件が `u32` 4 個（頂点の数・instance の数・開始の頂点・開始の instance）の並び。
    unsafe {
        encoder.drawPrimitives_indirectBuffer_indirectBufferOffset(
            MTLPrimitiveType::Triangle,
            arguments,
            offset,
        );
    }
}

/// 描画の順に 1 命令ずつ記録した間接コマンドバッファを作る。行の頭で 1 回だけ呼ぶ。
///
/// 命令はパイプラインと頂点の段の 2 つのバッファを自分で持つ（encoder から継がない）。呼び出し側
/// （`draw_row`）が `check_command_range` で命令の件数と範囲を照らしてから呼ぶ。
#[cfg(feature = "gemm-gate")]
fn record_commands(
    device: &ProtocolObject<dyn MTLDevice>,
    targets: &DrawTargets,
    data: &ProtocolObject<dyn MTLBuffer>,
    planned: &[PlannedCommand],
) -> Result<Retained<ProtocolObject<dyn MTLIndirectCommandBuffer>>, ArmError> {
    let descriptor = MTLIndirectCommandBufferDescriptor::new();
    descriptor.setCommandTypes(MTLIndirectCommandType::Draw);
    descriptor.setInheritPipelineState(false);
    descriptor.setInheritBuffers(false);
    descriptor.setMaxVertexBufferBindCount(DRAW_GATE_COMMAND_VERTEX_BINDINGS);
    descriptor.setMaxFragmentBufferBindCount(0);
    // SAFETY: 件数は `planned.len()` で、`draw_row` の `check_command_range` が行の描画の数（0 でなく、
    // 多くて 100,000）と同じことを照らしてある。置き場は、CPU から記録するので共有のストレージ。
    // 確保できなければ nil が返り、`Option` で受ける。
    let commands = unsafe {
        device.newIndirectCommandBufferWithDescriptor_maxCommandCount_options(
            &descriptor,
            planned.len(),
            MTLResourceOptions::StorageModeShared,
        )
    }
    .ok_or(ArmError::AllocationFailed)?;
    for (index, planned_command) in planned.iter().enumerate() {
        // SAFETY: `index < planned.len()` で、それは直前に確保した命令の件数。この間接コマンドバッファは
        // まだどの command buffer にも積んでいないので、GPU は使っていない。
        let command = unsafe { commands.indirectRenderCommandAtIndex(index) };
        command.setRenderPipelineState(&targets.pipelines[usize::from(planned_command.pipeline)]);
        set_command_vertex_buffer(
            &command,
            &targets.vertices[usize::from(planned_command.vertex_buffer)],
            DRAW_VERTEX_INDEX,
        );
        set_command_vertex_buffer(&command, data, DRAW_DATA_INDEX);
        record_draw(&command, planned_command);
    }
    Ok(commands)
}

/// 命令の、頂点の段の buffer `index` に、バッファを offset 0 で記録する。
#[cfg(feature = "gemm-gate")]
fn set_command_vertex_buffer(
    command: &ProtocolObject<dyn MTLIndirectRenderCommand>,
    buffer: &ProtocolObject<dyn MTLBuffer>,
    index: usize,
) {
    // SAFETY: 呼び出し元は `record_commands` だけで、`index` は定数 `DRAW_VERTEX_INDEX`（0）か
    // `DRAW_DATA_INDEX`（1）。どちらも記述子に設定した `DRAW_GATE_COMMAND_VERTEX_BINDINGS`（2）未満。
    // offset 0 はどのバッファの範囲にも収まる。間接コマンドバッファはバッファを保持しないので、
    // `draw_row` の `targets` と `data` が最後のフレームの完了の待ちまで持つ。長さは `draw_row` が
    // `check_command_range` で照らしてある。型は、頂点が MSL の `Vertex` と同じ 16 バイトの要素、
    // データが `uint2` と同じ 8 バイトの要素。
    unsafe {
        command.setVertexBuffer_offset_atIndex(buffer, 0, index);
    }
}

/// 命令に、三角形の描画を記録する。
#[cfg(feature = "gemm-gate")]
fn record_draw(command: &ProtocolObject<dyn MTLIndirectRenderCommand>, planned: &PlannedCommand) {
    // SAFETY: 値は `draw_row` の `check_command_range` が照らした `planned` の欄をそのまま渡す。頂点の
    // 範囲は頂点バッファの中、instance の数は 1、開始の instance は描画の数より小さくデータの
    // バッファの中。この命令は、まだ GPU に投入していない。
    unsafe {
        command.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
            MTLPrimitiveType::Triangle,
            planned.vertex_start as usize,
            planned.vertex_count as usize,
            planned.instance_count as usize,
            planned.first_instance as usize,
        );
    }
}

/// 間接コマンドバッファの命令 0 から `count` 件を、順に実行する命令を積む。1 つの命令の範囲は
/// `execution_ranges` が分ける上限以下。
#[cfg(feature = "gemm-gate")]
fn execute_commands(
    encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    commands: &ProtocolObject<dyn MTLIndirectCommandBuffer>,
    count: usize,
) {
    for range in execution_ranges(count) {
        // SAFETY: 呼び出し元は `encode_draws` だけで、`count` は描画の数。`range` は `execution_ranges` が
        // 分けた空でない範囲で、終わりは `count` 以下、長さは Metal の条件の 0x4000（16,384）以下。
        // `record_commands` が `count` 件で確保し、全件を記録してある（件数は `check_command_range` が
        // 照らした）。命令が参照するパイプラインは `targets.pipelines` が、使うバッファは `targets` と
        // `data` が完了の待ちの後まで持つ。バッファは `encode_draws` が直前に同じ encoder へ
        // `useResource` で知らせてある。間接コマンドバッファも `draw_row` の `data` が持ち、記録した後は
        // 書き直さない。データのバッファへの CPU の書き込みは、前のフレームの完了を確かめた後だけ。
        unsafe {
            encoder.executeCommandsInBuffer_withRange(commands, range.into());
        }
    }
}

/// 描画先の全体を、読み戻しのバッファへ詰め物なしで写す命令を積む。
#[cfg(feature = "gemm-gate")]
fn copy_image(
    blit: &ProtocolObject<dyn MTLBlitCommandEncoder>,
    texture: &ProtocolObject<dyn MTLTexture>,
    readback: &ProtocolObject<dyn MTLBuffer>,
) {
    // SAFETY: 写す範囲はスライス 0・ミップ 0 の原点から `DRAW_GATE_WIDTH` × `DRAW_GATE_HEIGHT` × 1 で、
    // `new_draw_texture` が同じ定数で作ったテクスチャの全体。書き先は offset 0 から行の幅
    // `DRAW_ROW_BYTES` × 高さで、バッファに収まることは `draw_row` の `check_readback_range` が
    // 照らしてある。テクスチャとバッファは `draw_row` の `targets` が完了の待ちの後まで保持し、
    // CPU は完了を確かめた後にだけバッファを読む。この命令は、`draw_frame` が描画のエンコーダを閉じた
    // 後に同じ command buffer へ積む。テクスチャは device から作り、ハザード追跡の指定を変えていない
    // （既定は追跡あり）ので、写しは描画の書き込みの後になる。
    unsafe {
        blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toBuffer_destinationOffset_destinationBytesPerRow_destinationBytesPerImage(
            texture,
            0,
            0,
            MTLOrigin { x: 0, y: 0, z: 0 },
            MTLSize {
                width: DRAW_GATE_WIDTH as usize,
                height: DRAW_GATE_HEIGHT as usize,
                depth: 1,
            },
            readback,
            0,
            DRAW_ROW_BYTES,
            DRAW_IMAGE_BYTES,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `NSString` を作って UTF-8 のバイト長を読み戻せる（device を作らない）。
    #[test]
    fn nsstring_round_trips_byte_length() {
        let text = "abc あ";
        let object = make_nsstring(text).expect("nsstring");
        // SAFETY: `object` は `make_nsstring` が作った生きている `NSString` で、
        // `lengthOfBytesUsingEncoding:` は `NSStringEncoding` を 1 つ取り `NSUInteger` を返す。
        let length: usize =
            unsafe { msg_send![&*object, lengthOfBytesUsingEncoding: UTF8_ENCODING] };
        assert_eq!(length, text.len());
    }

    /// コンパイルのオプションに設定した 2 つが読み戻せる（device を作らない）。
    #[test]
    #[cfg(feature = "gemm-gate")]
    fn compile_options_hold_both_settings() {
        let options = compile_options().expect("options");
        assert_eq!(options.mathMode(), MTLMathMode::Safe);
        assert_eq!(
            options.mathFloatingPointFunctions(),
            MTLMathFloatingPointFunctions::Precise
        );
    }

    /// `MTLFunctionConstantValues` に 2 種類の値を設定できる（device を作らない）。
    #[test]
    #[cfg(feature = "gemm-gate")]
    fn function_constant_values_accept_both_kinds() {
        let values = MTLFunctionConstantValues::new();
        set_constant(&values, &7_u32, MTLDataType::UInt, 0);
        set_constant(&values, &true, MTLDataType::Bool, 5);
    }

    /// 絶対パスから作った `NSURL` がファイルの URL で、パスのバイト長が一致する（device を作らない）。
    #[test]
    #[cfg(feature = "gemm-gate")]
    fn file_url_round_trips_path() {
        let text = "/tmp/measure-metal-gemm-arm/abc.metallib";
        let url = file_url(Path::new(text)).expect("url");
        // SAFETY: `url` は `file_url` が作った生きている `NSURL` で、`path` は引数なしで `NSString` を返し、
        // `isFileURL` は `BOOL` を返す。`lengthOfBytesUsingEncoding:` は `NSStringEncoding` を 1 つ取り
        // `NSUInteger` を返す。取り出した `NSString` は自動解放で、この関数の間は生きている。
        let (length, is_file): (usize, bool) = unsafe {
            let path_string: Retained<AnyObject> = msg_send![&*url, path];
            let length: usize = msg_send![&*path_string, lengthOfBytesUsingEncoding: UTF8_ENCODING];
            let is_file: bool = msg_send![&*url, isFileURL];
            (length, is_file)
        };
        assert_eq!(length, text.len());
        assert!(is_file);
    }
}
