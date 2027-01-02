//! GEMM→加算→Relu とバッチの積和→部分 Top-k を、背後実装の選択とカーネルの供給だけを受けて流す試験用の本体（TASK-433 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。device の試験のファイルは、`open_device` に背後実装の provider を、
//! フローの関数に段ごとの `StageKernel`（パイプラインの入力・配置・定数・起動の形）と入力の列を渡す。確保・書き込み・記録・投入・待ち・
//! 読み出し・解放はこの module だけが呼び、呼ぶのは共通の crate の trait（`Device`・`MemoryOps`・`CommandQueue`・`ComputeOps`）の
//! 口だけにする。背後実装の種類で分かれる処理は、失敗の語の対応（`error_kind`）のほかに置かない。
//!
//! どのフローも、段のすべてを 1 つの記録先に続けて記録し、1 回で投入する。段の間は読み戻さず、前の段の出力のバッファを
//! 次の段に束縛する。束縛は slot 0 から続けて並べ、`offset` は 0（段を要素の範囲で分ける `run_gemm_add_relu_parts` の切れは除く）。失敗の文言は固定の語で、値とハンドルの識別子を含まない。
//!
//! 1 つのカーネルを 1 つのパイプラインで N 回続けて記録し、1 回で投入する `run_repeated` もある（TASK-637 のポインタ）。

use std::fmt;
use std::time::Duration;

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{CompletionState, ContractError};
use fandhe_silicon_core::execution::{
    Binding, BindingLayout, ConstantBinding, PipelineInput, ThreadgroupMemory,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};

use crate::dispatch_flow_cases::{BatchOutputs, CaseError, FlowOutputs};

/// 1 回の投入の完了を待つ上限。過ぎたら `timeout` の失敗にする。
const WAIT: Duration = Duration::from_secs(10);

/// GEMM→加算→Relu で、前の段の出力をそのまま束縛して使い回すバッファの数（GEMM の出力と加算の出力）。
pub(crate) const FLOW_SHARED_BUFFERS: u32 = 2;
/// バッチの積和→部分 Top-k で、前の段の出力をそのまま束縛して使い回すバッファの数（得点）。
pub(crate) const BATCH_SHARED_BUFFERS: u32 = 1;

/// 段の名前を持たない手順（確保・記録先・投入・読み出し）の失敗に付ける名前。
const WHOLE: &str = "flow";

/// 背後実装ごとに供給する、1 段のカーネルと起動の形。束縛はフローが決める。
pub(crate) struct StageKernel<'a> {
    pub(crate) input: PipelineInput<'a>,
    pub(crate) launch: StageLaunch<'a>,
}

/// 1 段の起動の形。
#[derive(Clone, Copy)]
pub(crate) struct StageLaunch<'a> {
    /// 束縛と定数の slot の並び。
    pub(crate) layout: &'a [u32],
    /// 定数の slot とバイト列。この並びのまま渡す。
    pub(crate) constants: &'a [(u32, Vec<u8>)],
    /// threadgroup の数。
    pub(crate) groups: [u32; 3],
    /// threadgroup あたりのスレッド数。
    pub(crate) threads: [u32; 3],
    /// threadgroup メモリの index とバイト数。
    pub(crate) threadgroup_memory: Option<(u32, u32)>,
}

/// フローの失敗。どれも固定の語で、契約のエラーは `error_kind` の種類に写す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RunError {
    stage: &'static str,
    step: &'static str,
    kind: &'static str,
}

impl RunError {
    pub(crate) fn new(stage: &'static str, step: &'static str, kind: &'static str) -> Self {
        Self { stage, step, kind }
    }

    /// 確保の前の検査の失敗。
    pub(crate) fn check(stage: &'static str, e: CaseError) -> Self {
        Self::new(stage, "check", e.kind())
    }
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "run failed: stage={} step={} kind={}",
            self.stage, self.step, self.kind
        )
    }
}

/// 契約のエラーを、値を含まない固定の種類の文字列に写す。
pub(crate) fn error_kind(e: &ContractError) -> &'static str {
    match e {
        ContractError::InvalidCombination(_) => "invalid-combination",
        ContractError::DeviceUnavailable(_) => "device-unavailable",
        ContractError::DeviceLost { .. } => "device-lost",
        ContractError::DeviceMismatch => "device-mismatch",
        ContractError::InvalidArgument(_) => "invalid-argument",
        ContractError::AllocationFailed { .. } => "allocation-failed",
        ContractError::ArtifactRejected { kind, .. } => match *kind {
            "msl" => "artifact-rejected-msl",
            "compute-pipeline" => "artifact-rejected-pipeline",
            "cuda-c" => "artifact-rejected-cuda-c",
            "module" => "artifact-rejected-module",
            "function" => "artifact-rejected-function",
            _ => "artifact-rejected",
        },
        ContractError::ValidationFailed(_) => "validation-failed",
        ContractError::Timeout => "timeout",
        ContractError::Unsupported { .. } => "unsupported",
        ContractError::CapabilityInsufficient { .. } => "capability-insufficient",
        ContractError::DeviceIdentityMismatch { .. } => "device-identity-mismatch",
        ContractError::UnsupportedExtensionDefault { .. } => "unsupported-extension-default",
        ContractError::BackendFailure { .. } => "backend-failure",
        ContractError::CapacityExceeded { .. } => "capacity-exceeded",
        _ => "other",
    }
}

/// 選んだ背後実装の device を 1 つ作る（ComputeOnly・ProductIndependent）。
pub(crate) fn open_device<P: DeviceProvider>(
    backend: BackendKind,
) -> Result<Box<dyn Device>, RunError> {
    P::request(DeviceRequest {
        backend,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .map_err(|e| RunError::new(WHOLE, "request", error_kind(&e)))
}

/// フローが確保する 1 つのバッファ。要素はどれも 4 バイト。
enum Buffer<'a> {
    /// 確保して、この列を書き込む。
    Input(&'a [f32]),
    /// 要素数だけ確保し、完了の後に全体を読む。
    Output(usize),
}

/// 1 段を要素の範囲で分けて記録するときの 1 切れ。`offset` は、段の束縛の全部に足すバイト数。
pub(crate) struct StagePart<'a> {
    pub(crate) kernel: StageKernel<'a>,
    pub(crate) offset: u64,
}

/// 1 回の dispatch。`buffers` は、slot 0 から順に束縛するバッファの番号。
struct Stage<'a> {
    name: &'static str,
    kernel: StageKernel<'a>,
    buffers: &'a [usize],
    /// 束縛の全部の `offset`。
    offset: u64,
}

/// 段のすべてを 1 回で投入し、`Output` のバッファの中身を番号の順に返す。確保したバッファは成否に関わらず解放する。
///
/// 待ちの失敗（時間切れを含む）では、投入が終わる前に `free` を呼ぶことがある。使っている投入が終わるまで
/// バッファの解放を保留する、背後実装の `free` の動きに頼る。
fn run(
    device: &dyn Device,
    buffers: &[Buffer<'_>],
    stages: Vec<Stage<'_>>,
) -> Result<Vec<Vec<[u8; 4]>>, RunError> {
    let mut held: Vec<BufferHandle> = Vec::new();
    let result = run_held(device, buffers, stages, &mut held);
    for buffer in held {
        device.memory().free(buffer);
    }
    result
}

/// `run` の本体。確保したバッファは、失敗したときも `held` に残し、解放は呼ぶ側の `run` に任せる。
fn run_held(
    device: &dyn Device,
    buffers: &[Buffer<'_>],
    stages: Vec<Stage<'_>>,
    held: &mut Vec<BufferHandle>,
) -> Result<Vec<Vec<[u8; 4]>>, RunError> {
    let whole = |step, e: &ContractError| RunError::new(WHOLE, step, error_kind(e));
    let compute = device
        .compute()
        .ok_or_else(|| RunError::new(WHOLE, "compute", "no-compute"))?;
    let mut ready = Vec::with_capacity(stages.len());
    for stage in stages {
        let StageKernel { input, launch } = stage.kernel;
        let pipeline = compute
            .create_pipeline(input, &BindingLayout::new(launch.layout.to_vec()))
            .map_err(|e| RunError::new(stage.name, "pipeline", error_kind(&e)))?;
        ready.push((stage.name, pipeline, launch, stage.buffers, stage.offset));
    }

    let memory = device.memory();
    let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    for buffer in buffers {
        let len = match buffer {
            Buffer::Input(data) => data.len(),
            Buffer::Output(len) => *len,
        };
        let handle = memory
            .allocate(byte_len("allocate", len)?, usage)
            .map_err(|e| whole("allocate", &e))?;
        held.push(handle);
        if let (Buffer::Input(data), Some(handle)) = (buffer, held.last()) {
            let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_ne_bytes()).collect();
            memory
                .upload(handle, 0, &bytes)
                .map_err(|e| whole("upload", &e))?;
        }
    }

    let queue = device.queue();
    let mut encoder = queue.create_encoder();
    for (name, pipeline, launch, at, offset) in &ready {
        let bindings: Vec<Binding<'_>> = (0u32..)
            .zip(*at)
            .map(|(slot, &at)| Binding::new(slot, &held[at], *offset))
            .collect();
        let constants: Vec<ConstantBinding<'_>> = launch
            .constants
            .iter()
            .map(|(slot, bytes)| ConstantBinding::new(*slot, bytes))
            .collect();
        let threadgroup_memory: Vec<ThreadgroupMemory> = launch
            .threadgroup_memory
            .iter()
            .map(|&(index, bytes)| ThreadgroupMemory::new(index, bytes))
            .collect();
        queue
            .dispatch_ex(
                &mut encoder,
                pipeline,
                &bindings,
                &constants,
                launch.groups,
                launch.threads,
                &threadgroup_memory,
            )
            .map_err(|e| RunError::new(name, "dispatch", error_kind(&e)))?;
    }
    let token = queue
        .submit(encoder, &[])
        .map_err(|e| whole("submit", &e))?;
    queue
        .wait_blocking(token, Some(WAIT))
        .map_err(|e| whole("wait", &e))?;
    if queue.poll(token) != CompletionState::Complete {
        return Err(RunError::new(WHOLE, "poll", "not-complete"));
    }

    let mut outputs = Vec::new();
    for (buffer, handle) in buffers.iter().zip(held.iter()) {
        if let Buffer::Output(len) = buffer {
            let bytes = memory
                .download_blocking(handle, 0, byte_len("download", *len)?)
                .map_err(|e| whole("download", &e))?;
            match bytes.as_chunks::<4>() {
                (words, []) if words.len() == *len => outputs.push(words.to_vec()),
                _ => return Err(RunError::new(WHOLE, "download", "length-mismatch")),
            }
        }
    }
    Ok(outputs)
}

/// 4 バイトの要素 `len` 個のバイト数。表せなければ `step` の失敗にする。
fn byte_len(step: &'static str, len: usize) -> Result<u64, RunError> {
    len.checked_mul(4)
        .and_then(|bytes| u64::try_from(bytes).ok())
        .ok_or_else(|| RunError::new(WHOLE, step, "size-overflow"))
}

/// 読み出した 4 バイトの列を、ネイティブエンディアンの `f32` の列にする。
fn to_f32(words: &[[u8; 4]]) -> Vec<f32> {
    words.iter().map(|w| f32::from_ne_bytes(*w)).collect()
}

/// `run` の出力の数が、フローの出力の数と違う（`Output` の並びの書き間違い）ときの失敗。
fn output_count() -> RunError {
    RunError::new(WHOLE, "download", "output-count")
}

/// GEMM の段だけを流し、`out_len` 要素の出力を返す。束縛は `a`・`b`・出力。
/// `a`・`b`・`out_len` が GEMM の形状と合うことは照らさない。呼ぶ側が先に確かめる。
pub(crate) fn run_gemm(
    device: &dyn Device,
    kernel: StageKernel<'_>,
    a: &[f32],
    b: &[f32],
    out_len: usize,
) -> Result<Vec<f32>, RunError> {
    let buffers = [Buffer::Input(a), Buffer::Input(b), Buffer::Output(out_len)];
    let stages = vec![Stage {
        name: "gemm",
        kernel,
        buffers: &[0, 1, 2],
        offset: 0,
    }];
    let [out] = <[_; 1]>::try_from(run(device, &buffers, stages)?).map_err(|_| output_count())?;
    Ok(to_f32(&out))
}

/// GEMM→加算→Relu の 3 段を流す。`kernels` は段の順で、3 段の出力の要素数はどれも加算の第 2 項 `addend` と同じ。
///
/// 束縛は、GEMM が `a`・`b`・出力、加算が GEMM の出力・`addend`・出力、Relu が加算の出力・出力。バッファは 6 つ。
/// `a`・`b`・`addend` の長さが GEMM の形状と合うことは照らさない。呼ぶ側が先に確かめる。
pub(crate) fn run_gemm_add_relu(
    device: &dyn Device,
    kernels: [StageKernel<'_>; 3],
    a: &[f32],
    b: &[f32],
    addend: &[f32],
) -> Result<FlowOutputs, RunError> {
    let [gemm, add, relu] = kernels;
    let whole_range = |kernel| vec![StagePart { kernel, offset: 0 }];
    run_gemm_add_relu_parts(
        device,
        gemm,
        whole_range(add),
        whole_range(relu),
        a,
        b,
        addend,
    )
}

/// `run_gemm_add_relu` と同じ 3 段を、加算と Relu を要素の範囲の切れに分けて流す。切れは順に記録し、投入は 1 回。
///
/// 起動の組の数が device の上限を超える段に使う。切れが要素の全部を覆うことと `offset` の境界は、呼ぶ側が確かめる。
pub(crate) fn run_gemm_add_relu_parts(
    device: &dyn Device,
    gemm: StageKernel<'_>,
    add: Vec<StagePart<'_>>,
    relu: Vec<StagePart<'_>>,
    a: &[f32],
    b: &[f32],
    addend: &[f32],
) -> Result<FlowOutputs, RunError> {
    let len = addend.len();
    let buffers = [
        Buffer::Input(a),
        Buffer::Input(b),
        Buffer::Output(len),
        Buffer::Input(addend),
        Buffer::Output(len),
        Buffer::Output(len),
    ];
    let mut stages = vec![Stage {
        name: "gemm",
        kernel: gemm,
        buffers: &[0, 1, 2],
        offset: 0,
    }];
    stages.extend(add.into_iter().map(|part| Stage {
        name: "add",
        kernel: part.kernel,
        buffers: &[2, 3, 4],
        offset: part.offset,
    }));
    stages.extend(relu.into_iter().map(|part| Stage {
        name: "relu",
        kernel: part.kernel,
        buffers: &[4, 5],
        offset: part.offset,
    }));
    let [gemm, add, relu] =
        <[_; 3]>::try_from(run(device, &buffers, stages)?).map_err(|_| output_count())?;
    Ok(FlowOutputs {
        gemm: to_f32(&gemm),
        add: to_f32(&add),
        relu: to_f32(&relu),
    })
}

/// バッチの積和→部分 Top-k の 2 段を流す。`kernels` は段の順。
///
/// 束縛は、得点が `queries`・`docs`・得点、部分 Top-k が得点・候補の値・候補の番号。バッファは 5 つ。
/// 列の長さと出力の要素数が規模と合うことは照らさない。呼ぶ側が先に確かめる。
pub(crate) fn run_scores_topk(
    device: &dyn Device,
    kernels: [StageKernel<'_>; 2],
    queries: &[f32],
    docs: &[f32],
    score_len: usize,
    candidate_len: usize,
) -> Result<BatchOutputs, RunError> {
    let buffers = [
        Buffer::Input(queries),
        Buffer::Input(docs),
        Buffer::Output(score_len),
        Buffer::Output(candidate_len),
        Buffer::Output(candidate_len),
    ];
    let [scores, topk] = kernels;
    let stages = vec![
        Stage {
            name: "scores",
            kernel: scores,
            buffers: &[0, 1, 2],
            offset: 0,
        },
        Stage {
            name: "topk",
            kernel: topk,
            buffers: &[2, 3, 4],
            offset: 0,
        },
    ];
    let [scores, vals, idx] =
        <[_; 3]>::try_from(run(device, &buffers, stages)?).map_err(|_| output_count())?;
    Ok(BatchOutputs {
        scores: to_f32(&scores),
        cand_vals: to_f32(&vals),
        cand_idx: idx.iter().map(|w| u32::from_ne_bytes(*w)).collect(),
    })
}

/// `run_repeated` の失敗に付ける段の名前。
const REPEAT: &str = "repeat";

/// 1 つのカーネルを、1 つのパイプラインと 1 つのバッファで `count` 回記録し、1 回で投入して全体を返す。
///
/// 束縛は slot 0 に 1 つ（`offset` 0）、定数は `launch` のとおり。`count` が 0 のときは確保の前に断る。
/// `initial` の長さが起動の形と合うことは照らさない。呼ぶ側が先に確かめる。確保したバッファは成否に関わらず解放する。
pub(crate) fn run_repeated(
    device: &dyn Device,
    kernel: StageKernel<'_>,
    initial: &[f32],
    count: u32,
) -> Result<Vec<f32>, RunError> {
    if count == 0 {
        return Err(RunError::new(REPEAT, "check", "zero-count"));
    }
    let mut held: Vec<BufferHandle> = Vec::new();
    let result = run_repeated_held(device, kernel, initial, count, &mut held);
    for buffer in held {
        device.memory().free(buffer);
    }
    result
}

/// `run_repeated` の本体。確保したバッファは、失敗したときも `held` に残し、解放は呼ぶ側に任せる。
fn run_repeated_held(
    device: &dyn Device,
    kernel: StageKernel<'_>,
    initial: &[f32],
    count: u32,
    held: &mut Vec<BufferHandle>,
) -> Result<Vec<f32>, RunError> {
    let whole = |step, e: &ContractError| RunError::new(WHOLE, step, error_kind(e));
    let compute = device
        .compute()
        .ok_or_else(|| RunError::new(WHOLE, "compute", "no-compute"))?;
    let StageKernel { input, launch } = kernel;
    let pipeline = compute
        .create_pipeline(input, &BindingLayout::new(launch.layout.to_vec()))
        .map_err(|e| RunError::new(REPEAT, "pipeline", error_kind(&e)))?;

    let memory = device.memory();
    let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    let len = byte_len("allocate", initial.len())?;
    let handle = memory
        .allocate(len, usage)
        .map_err(|e| whole("allocate", &e))?;
    held.push(handle);
    let bytes: Vec<u8> = initial.iter().flat_map(|v| v.to_ne_bytes()).collect();
    memory
        .upload(&held[0], 0, &bytes)
        .map_err(|e| whole("upload", &e))?;

    let queue = device.queue();
    let mut encoder = queue.create_encoder();
    let bindings = [Binding::new(0, &held[0], 0)];
    let constants: Vec<ConstantBinding<'_>> = launch
        .constants
        .iter()
        .map(|(slot, bytes)| ConstantBinding::new(*slot, bytes))
        .collect();
    let threadgroup_memory: Vec<ThreadgroupMemory> = launch
        .threadgroup_memory
        .iter()
        .map(|&(index, bytes)| ThreadgroupMemory::new(index, bytes))
        .collect();
    for _ in 0..count {
        queue
            .dispatch_ex(
                &mut encoder,
                &pipeline,
                &bindings,
                &constants,
                launch.groups,
                launch.threads,
                &threadgroup_memory,
            )
            .map_err(|e| RunError::new(REPEAT, "dispatch", error_kind(&e)))?;
    }
    let token = queue
        .submit(encoder, &[])
        .map_err(|e| whole("submit", &e))?;
    queue
        .wait_blocking(token, Some(WAIT))
        .map_err(|e| whole("wait", &e))?;
    if queue.poll(token) != CompletionState::Complete {
        return Err(RunError::new(WHOLE, "poll", "not-complete"));
    }

    let bytes = memory
        .download_blocking(&held[0], 0, len)
        .map_err(|e| whole("download", &e))?;
    match bytes.as_chunks::<4>() {
        (words, []) if words.len() == initial.len() => Ok(to_f32(words)),
        _ => Err(RunError::new(WHOLE, "download", "length-mismatch")),
    }
}

#[cfg(test)]
mod pure_tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
    use fandhe_silicon_core::device::DeviceDiagnostics;
    use fandhe_silicon_core::execution::{
        CommandEncoder, CommandQueue, ComputeOps, ImportedSemaphoreHandle, PipelineHandle,
        SubmitToken,
    };
    use fandhe_silicon_core::memory::MemoryOps;
    use fandhe_silicon_core::stub_device::StubDeviceProvider;
    use fandhe_silicon_core::test_frame::Verdict;

    use super::*;
    use crate::dispatch_call_probe::{CallProbe, ExpectedDispatch};

    /// 1 段の計算。束縛の中身を slot の順に受け、最後の 1 つか 2 つの束縛へ書く中身を返す。
    type HostStage = fn(&[Vec<f32>]) -> Vec<Vec<f32>>;

    /// `HostDevice` の外から見る状態。
    #[derive(Default)]
    struct HostState {
        /// 確保して解放していないバッファの数。
        live: Cell<usize>,
        /// 失敗させる手順の名前と、その手順の何回目か（0 から）。
        fail: Cell<Option<(&'static str, usize)>>,
        dispatched: Cell<usize>,
        submitted: Cell<usize>,
    }

    impl HostState {
        /// 解放していないバッファ・dispatch・投入の数。
        fn counts(&self) -> (usize, usize, usize) {
            (self.live.get(), self.dispatched.get(), self.submitted.get())
        }
    }

    /// 試験用の device（`StubDevice`）に、host で計算する dispatch と手順ごとの失敗を足した device。
    /// dispatch は記録の時点で `stages` を順に当て、束縛したバッファの中身を書き換える。
    struct HostDevice {
        inner: Box<dyn Device>,
        stages: Vec<HostStage>,
        state: Rc<HostState>,
    }

    impl HostDevice {
        fn new(stages: &[HostStage]) -> (Self, Rc<HostState>) {
            let state = Rc::new(HostState::default());
            let device = Self {
                inner: open_device::<StubDeviceProvider>(BackendKind::Metal).expect("device"),
                stages: stages.to_vec(),
                state: Rc::clone(&state),
            };
            (device, state)
        }

        /// 仕込んだ手順の、仕込んだ回なら失敗を返す。
        fn step(&self, name: &'static str) -> Result<(), ContractError> {
            match self.state.fail.get() {
                Some((step, 0)) if step == name => Err(ContractError::DeviceMismatch),
                Some((step, n)) if step == name => {
                    self.state.fail.set(Some((step, n - 1)));
                    Ok(())
                }
                _ => Ok(()),
            }
        }
    }

    impl Capabilities for HostDevice {
        fn query(&self, feature: FeatureId) -> CapabilityLevel {
            self.inner.query(feature)
        }

        fn limits(&self) -> &LimitsTable {
            self.inner.limits()
        }
    }

    impl Device for HostDevice {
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
            self
        }

        fn queue(&self) -> &dyn CommandQueue {
            self
        }

        fn compute(&self) -> Option<&dyn ComputeOps> {
            self.step("compute").ok()?;
            Some(self)
        }

        fn diagnostics(&self) -> DeviceDiagnostics {
            self.inner.diagnostics()
        }
    }

    impl ComputeOps for HostDevice {
        fn compute_extension_values(
            &self,
        ) -> fandhe_silicon_core::compute_extension::ComputeExtensionValues {
            fandhe_silicon_core::compute_extension::ComputeExtensionValues::new()
        }

        fn compute_pipeline_extension_values(
            &self,
            _pipeline: &fandhe_silicon_core::execution::PipelineHandle,
            _threads_per_threadgroup: [u32; 3],
            _threadgroup_memory: &[fandhe_silicon_core::execution::ThreadgroupMemory],
        ) -> Result<
            fandhe_silicon_core::compute_extension::PipelineExtensionValues,
            fandhe_silicon_core::error::ContractError,
        > {
            Err(fandhe_silicon_core::error::ContractError::Unsupported {
                op: "compute_pipeline_extension_values",
                backend: self.inner.backend(),
            })
        }

        fn pipeline_binding_layout(
            &self,
            _: &fandhe_silicon_core::execution::PipelineHandle,
        ) -> Result<
            fandhe_silicon_core::execution::BindingLayout,
            fandhe_silicon_core::error::ContractError,
        > {
            Err(fandhe_silicon_core::error::ContractError::DeviceMismatch)
        }

        fn pipeline_max_threads(
            &self,
            _: &fandhe_silicon_core::execution::PipelineHandle,
        ) -> Result<u32, fandhe_silicon_core::error::ContractError> {
            Err(fandhe_silicon_core::error::ContractError::Unsupported {
                op: "pipeline_max_threads",
                backend: self.inner.backend(),
            })
        }

        fn create_pipeline(
            &self,
            input: PipelineInput<'_>,
            layout: &BindingLayout,
        ) -> Result<PipelineHandle, ContractError> {
            self.step("pipeline")?;
            let compute = self.inner.compute().expect("compute");
            compute.create_pipeline(input, layout)
        }
    }

    impl MemoryOps for HostDevice {
        fn allocate(&self, len: u64, usage: BufferUsage) -> Result<BufferHandle, ContractError> {
            self.step("allocate")?;
            let buffer = self.inner.memory().allocate(len, usage)?;
            self.state.live.set(self.state.live.get() + 1);
            Ok(buffer)
        }

        fn allocate_transient(
            &self,
            byte_len: u64,
            usage: BufferUsage,
        ) -> Result<BufferHandle, ContractError> {
            self.step("allocate_transient")?;
            let buffer = self.inner.memory().allocate_transient(byte_len, usage)?;
            self.state.live.set(self.state.live.get() + 1);
            Ok(buffer)
        }

        fn upload(&self, dst: &BufferHandle, at: u64, bytes: &[u8]) -> Result<(), ContractError> {
            self.step("upload")?;
            self.inner.memory().upload(dst, at, bytes)
        }

        fn download_blocking(
            &self,
            src: &BufferHandle,
            at: u64,
            len: u64,
        ) -> Result<Vec<u8>, ContractError> {
            self.step("download")?;
            let mut bytes = self.inner.memory().download_blocking(src, at, len)?;
            for (cut, count) in [("cut-byte", 1), ("cut-word", 4)] {
                if self.step(cut).is_err() {
                    bytes.truncate(bytes.len() - count);
                }
            }
            Ok(bytes)
        }

        fn download_async(
            &self,
            src: &BufferHandle,
            at: u64,
            len: u64,
            callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
        ) {
            self.inner.memory().download_async(src, at, len, callback);
        }

        fn free(&self, buffer: BufferHandle) {
            self.state.live.set(self.state.live.get() - 1);
            self.inner.memory().free(buffer);
        }

        fn destroy(&self, buffer: BufferHandle) {
            self.state.live.set(self.state.live.get() - 1);
            self.inner.memory().destroy(buffer);
        }

        fn copy_buffer_to_buffer(
            &self,
            encoder: &mut CommandEncoder,
            src: &BufferHandle,
            src_at: u64,
            dst: &BufferHandle,
            dst_at: u64,
            len: u64,
        ) -> Result<(), ContractError> {
            let memory = self.inner.memory();
            memory.copy_buffer_to_buffer(encoder, src, src_at, dst, dst_at, len)
        }

        fn clear_buffer(
            &self,
            encoder: &mut CommandEncoder,
            buffer: &BufferHandle,
            at: u64,
            len: u64,
        ) -> Result<(), ContractError> {
            self.inner.memory().clear_buffer(encoder, buffer, at, len)
        }

        placement_ops_forward!(self, self.inner.memory());

        fn release_heap(&self, heap: fandhe_silicon_core::memory::HeapHandle) {
            self.inner.memory().release_heap(heap)
        }

        fn create_residency_set(
            &self,
        ) -> Result<fandhe_silicon_core::memory::ResidencySetHandle, ContractError> {
            self.inner.memory().create_residency_set()
        }

        fn residency_set_add(
            &self,
            set: &fandhe_silicon_core::memory::ResidencySetHandle,
            buffer: &BufferHandle,
        ) -> Result<(), ContractError> {
            self.inner.memory().residency_set_add(set, buffer)
        }

        fn residency_set_remove(
            &self,
            set: &fandhe_silicon_core::memory::ResidencySetHandle,
            buffer: &BufferHandle,
        ) -> Result<(), ContractError> {
            self.inner.memory().residency_set_remove(set, buffer)
        }

        fn residency_set_commit(
            &self,
            set: &fandhe_silicon_core::memory::ResidencySetHandle,
        ) -> Result<(), ContractError> {
            self.inner.memory().residency_set_commit(set)
        }

        fn release_residency_set(&self, set: fandhe_silicon_core::memory::ResidencySetHandle) {
            self.inner.memory().release_residency_set(set)
        }

        fn set_residency_priority(
            &self,
            buffer: &BufferHandle,
            priority: fandhe_silicon_core::memory::ResidencyPriority,
        ) -> Result<(), ContractError> {
            self.inner.memory().set_residency_priority(buffer, priority)
        }

        fn set_residency_limit(&self, byte_len: Option<u64>) -> Result<(), ContractError> {
            self.inner.memory().set_residency_limit(byte_len)
        }

        fn memory_report(&self) -> fandhe_silicon_core::memory::MemoryReport {
            self.inner.memory().memory_report()
        }

        fn reset_peak_memory(&self) {
            self.inner.memory().reset_peak_memory();
        }

        fn set_memory_limit(&self, limit: Option<u64>) -> Result<(), ContractError> {
            self.inner.memory().set_memory_limit(limit)
        }

        fn release_cached_memory(&self) -> Result<u64, ContractError> {
            self.inner.memory().release_cached_memory()
        }

        fn take_memory_events(
            &self,
        ) -> Result<fandhe_silicon_core::memory::MemoryEvents, ContractError> {
            self.inner.memory().take_memory_events()
        }

        map_ops_stub!();
        staging_ops_stub!();
    }

    impl CommandQueue for HostDevice {
        fn create_encoder(&self) -> CommandEncoder {
            self.inner.queue().create_encoder()
        }

        fn submit(
            &self,
            commands: CommandEncoder,
            wait: &[ImportedSemaphoreHandle],
        ) -> Result<SubmitToken, ContractError> {
            self.step("submit")?;
            self.state.submitted.set(self.state.submitted.get() + 1);
            self.inner.queue().submit(commands, wait)
        }

        fn submit_many(
            &self,
            commands: Vec<CommandEncoder>,
            after: &[SubmitToken],
            wait: &[ImportedSemaphoreHandle],
        ) -> Result<SubmitToken, ContractError> {
            self.inner.queue().submit_many(commands, after, wait)
        }

        fn submit_with_residency_sets(
            &self,
            commands: Vec<CommandEncoder>,
            after: &[SubmitToken],
            wait: &[ImportedSemaphoreHandle],
            residency_sets: &[&fandhe_silicon_core::memory::ResidencySetHandle],
        ) -> Result<SubmitToken, ContractError> {
            self.inner
                .queue()
                .submit_with_residency_sets(commands, after, wait, residency_sets)
        }

        fn poll(&self, token: SubmitToken) -> CompletionState {
            match self.step("poll") {
                Ok(()) => self.inner.queue().poll(token),
                Err(_) => CompletionState::Pending,
            }
        }

        fn on_complete(
            &self,
            token: SubmitToken,
            callback: Box<dyn FnOnce(CompletionState) + Send>,
        ) {
            self.inner.queue().on_complete(token, callback);
        }

        fn wait_blocking(
            &self,
            token: SubmitToken,
            timeout: Option<Duration>,
        ) -> Result<(), ContractError> {
            assert_eq!(timeout, Some(WAIT));
            self.step("wait")?;
            self.inner.queue().wait_blocking(token, timeout)
        }

        fn dispatch_ex(
            &self,
            _encoder: &mut CommandEncoder,
            _pipeline: &PipelineHandle,
            bindings: &[Binding<'_>],
            _consts: &[ConstantBinding<'_>],
            _dispatch_dims: [u32; 3],
            _threads_per_threadgroup: [u32; 3],
            _threadgroup_memory: &[ThreadgroupMemory],
        ) -> Result<(), ContractError> {
            self.step("dispatch")?;
            let memory = self.inner.memory();
            let mut contents = Vec::new();
            for binding in bindings {
                let len = binding.buffer.size();
                let bytes = memory.download_blocking(binding.buffer, 0, len)?;
                contents.push(to_f32(bytes.as_chunks::<4>().0));
            }
            let at = self.state.dispatched.get();
            self.state.dispatched.set(at + 1);
            let written = self.stages[at](&contents);
            for (binding, data) in bindings[bindings.len() - written.len()..]
                .iter()
                .zip(written)
            {
                let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_ne_bytes()).collect();
                memory.upload(binding.buffer, 0, &bytes)?;
            }
            Ok(())
        }

        fn max_buffer_bytes(&self) -> u64 {
            self.inner.queue().max_buffer_bytes()
        }
    }

    fn zip_with(a: &[f32], b: &[f32], f: fn(f32, f32) -> f32) -> Vec<f32> {
        a.iter().zip(b).map(|(a, b)| f(*a, *b)).collect()
    }

    /// 段の代わりの計算。順に、要素の積、要素の和、負を 0 にする。
    const FLOW: [HostStage; 3] = [
        |b| vec![zip_with(&b[0], &b[1], |a, b| a * b)],
        |b| vec![zip_with(&b[0], &b[1], |a, b| a + b)],
        |b| vec![b[0].iter().map(|v| v.max(0.0)).collect()],
    ];
    /// 段の代わりの計算。得点は要素の積、部分 Top-k は得点の 2 倍と、得点のビット列に 1 を足した番号。
    const BATCH: [HostStage; 2] = [
        |b| vec![zip_with(&b[0], &b[1], |a, b| a * b)],
        |b| {
            let next = |v: &f32| f32::from_bits(v.to_bits() + 1);
            vec![
                b[0].iter().map(|v| v * 2.0).collect(),
                b[0].iter().map(next).collect(),
            ]
        },
    ];

    /// 束縛 `bindings` 個の後に定数を 1 個渡す、中身の無いカーネル。
    fn supply(launch: &(Vec<u32>, Vec<(u32, Vec<u8>)>)) -> StageKernel<'_> {
        StageKernel {
            input: PipelineInput::Msl {
                source: "",
                entry_point: "k",
            },
            launch: StageLaunch {
                layout: &launch.0,
                constants: &launch.1,
                groups: [1, 1, 1],
                threads: [1, 1, 1],
                threadgroup_memory: Some((0, 16)),
            },
        }
    }

    fn launch(bindings: u32) -> (Vec<u32>, Vec<(u32, Vec<u8>)>) {
        let constant = (bindings, vec![bindings as u8; 4]);
        ((0..=bindings).collect(), vec![constant])
    }

    fn expected(bindings: &[u32]) -> Vec<ExpectedDispatch> {
        let one = |&bindings: &u32| ExpectedDispatch {
            bindings,
            constants: launch(bindings).1,
        };
        bindings.iter().map(one).collect()
    }

    const A: [f32; 2] = [1.0, -2.0];
    const B: [f32; 2] = [3.0, 4.0];
    const C: [f32; 2] = [0.5, 1.0];

    fn flow(device: &dyn Device) -> Result<FlowOutputs, RunError> {
        let [three, two] = [launch(3), launch(2)];
        let kernels = [supply(&three), supply(&three), supply(&two)];
        run_gemm_add_relu(device, kernels, &A, &B, &C)
    }

    #[test]
    fn the_flow_chains_the_stages_through_shared_buffers_in_one_submit() {
        let (device, state) = HostDevice::new(&FLOW);
        let probe = CallProbe::open(Box::new(device)).expect("open");
        let out = flow(&probe).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(out.gemm, [3.0, -8.0]);
        assert_eq!(out.add, [3.5, -7.0]);
        assert_eq!(out.relu, [3.5, 0.0]);
        assert_eq!(
            probe.finish(Verdict::Match, FLOW_SHARED_BUFFERS, &expected(&[3, 3, 2])),
            Verdict::Match
        );
        assert_eq!(state.counts(), (0, 3, 1));
    }

    #[test]
    fn the_batch_passes_the_scores_buffer_to_the_second_stage() {
        let (device, state) = HostDevice::new(&BATCH);
        let probe = CallProbe::open(Box::new(device)).expect("open");
        let three = launch(3);
        let kernels = [supply(&three), supply(&three)];
        let out = run_scores_topk(&probe, kernels, &A, &B, 2, 2).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(out.scores, [3.0, -8.0]);
        assert_eq!(out.cand_vals, [6.0, -16.0]);
        assert_eq!(
            out.cand_idx,
            [3.0f32.to_bits() + 1, (-8.0f32).to_bits() + 1]
        );
        assert_eq!(
            probe.finish(Verdict::Match, BATCH_SHARED_BUFFERS, &expected(&[3, 3])),
            Verdict::Match
        );
        assert_eq!(state.counts(), (0, 2, 1));
    }

    #[test]
    fn downloaded_words_keep_their_bits() {
        let bits = [1.5f32, -0.0, f32::NAN, f32::INFINITY].map(f32::to_bits);
        let back = to_f32(&bits.map(u32::to_ne_bytes));
        assert_eq!(back.iter().map(|v| v.to_bits()).collect::<Vec<_>>(), bits);
    }

    #[test]
    fn the_single_stage_returns_its_output() {
        let (device, state) = HostDevice::new(&FLOW);
        let probe = CallProbe::open(Box::new(device)).expect("open");
        let three = launch(3);
        let out = run_gemm(&probe, supply(&three), &A, &B, 2).expect("run");
        assert_eq!(out, [3.0, -8.0]);
        assert_eq!(
            probe.finish(Verdict::Match, 0, &expected(&[3])),
            Verdict::Match
        );
        assert_eq!(state.counts(), (0, 1, 1));
    }

    #[test]
    fn every_failure_names_its_step_and_frees_the_buffers() {
        let failed = |stage, step| RunError::new(stage, step, "device-mismatch");
        let short = RunError::new("flow", "download", "length-mismatch");
        for (step, nth, want) in [
            ("compute", 0, RunError::new("flow", "compute", "no-compute")),
            ("pipeline", 0, failed("gemm", "pipeline")),
            ("pipeline", 2, failed("relu", "pipeline")),
            ("allocate", 0, failed("flow", "allocate")),
            ("allocate", 5, failed("flow", "allocate")),
            ("upload", 2, failed("flow", "upload")),
            ("dispatch", 0, failed("gemm", "dispatch")),
            ("dispatch", 1, failed("add", "dispatch")),
            ("dispatch", 2, failed("relu", "dispatch")),
            ("submit", 0, failed("flow", "submit")),
            ("wait", 0, failed("flow", "wait")),
            ("poll", 0, RunError::new("flow", "poll", "not-complete")),
            ("download", 2, failed("flow", "download")),
            ("cut-byte", 0, short),
            ("cut-word", 1, short),
        ] {
            let (device, state) = HostDevice::new(&FLOW);
            state.fail.set(Some((step, nth)));
            assert_eq!(flow(&device).err(), Some(want), "{step} {nth}");
            assert_eq!(state.live.get(), 0, "{step} {nth}");
        }
        assert_eq!(
            byte_len("download", usize::MAX),
            Err(RunError::new("flow", "download", "size-overflow"))
        );
        assert_eq!(
            RunError::new("add", "dispatch", "timeout").to_string(),
            "run failed: stage=add step=dispatch kind=timeout"
        );
        assert_eq!(
            RunError::check("scores", CaseError::InvalidK),
            RunError::new("scores", "check", "invalid-k")
        );
    }

    /// 段の代わりの計算。束縛した列の各要素に 1 を足す。
    const ADD_ONE: HostStage = |b| vec![b[0].iter().map(|v| v + 1.0).collect()];

    fn repeat_launch() -> (Vec<u32>, Vec<(u32, Vec<u8>)>) {
        (vec![0, 1], vec![(1, vec![2u8; 4])])
    }

    #[test]
    fn the_same_kernel_is_recorded_n_times_in_one_submit() {
        for n in [1usize, 8] {
            let (device, state) = HostDevice::new(&vec![ADD_ONE; n]);
            // 2 回目のパイプラインの作成を失敗させ、作成が 1 回だけであることを確かめる。
            state.fail.set(Some(("pipeline", 1)));
            let probe = CallProbe::open(Box::new(device)).expect("open");
            let one = repeat_launch();
            let out = run_repeated(&probe, supply(&one), &[0.0, 5.0], n as u32)
                .unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(out, [n as f32, 5.0 + n as f32]);
            let want = vec![
                ExpectedDispatch {
                    bindings: 1,
                    constants: one.1.clone(),
                };
                n
            ];
            assert_eq!(
                probe.finish(Verdict::Match, n as u32 - 1, &want),
                Verdict::Match
            );
            assert_eq!(state.counts(), (0, n, 1));
        }
    }

    #[test]
    fn the_repeated_run_rejects_zero_and_frees_on_every_failure() {
        let (device, state) = HostDevice::new(&[ADD_ONE; 8]);
        let one = repeat_launch();
        assert_eq!(
            run_repeated(&device, supply(&one), &[0.0], 0).err(),
            Some(RunError::new("repeat", "check", "zero-count"))
        );
        assert_eq!(state.counts(), (0, 0, 0));
        let failed = |stage, step| RunError::new(stage, step, "device-mismatch");
        let short = RunError::new("flow", "download", "length-mismatch");
        for (step, nth, want) in [
            ("compute", 0, RunError::new("flow", "compute", "no-compute")),
            ("pipeline", 0, failed("repeat", "pipeline")),
            ("allocate", 0, failed("flow", "allocate")),
            ("upload", 0, failed("flow", "upload")),
            ("dispatch", 0, failed("repeat", "dispatch")),
            ("dispatch", 7, failed("repeat", "dispatch")),
            ("submit", 0, failed("flow", "submit")),
            ("wait", 0, failed("flow", "wait")),
            ("poll", 0, RunError::new("flow", "poll", "not-complete")),
            ("download", 0, failed("flow", "download")),
            ("cut-byte", 0, short),
            ("cut-word", 0, short),
        ] {
            let (device, state) = HostDevice::new(&[ADD_ONE; 8]);
            state.fail.set(Some((step, nth)));
            let got = run_repeated(&device, supply(&one), &[0.0, 1.0], 8).err();
            assert_eq!(got, Some(want), "{step} {nth}");
            assert_eq!(state.live.get(), 0, "{step} {nth}");
        }
    }

    /// フローの本体が、背後実装の module・背後実装の種類・条件付きのコンパイルに触れない。
    #[test]
    fn the_flow_does_not_depend_on_a_backend() {
        let source = include_str!("dispatch_flow.rs");
        let body = source.split("#[cfg(test)]").next().expect("body");
        assert!(body.contains("fn run_held("));
        for word in ["BackendKind::", "cfg(", "cfg!", ".backend()"] {
            assert!(!body.contains(word), "{word}");
        }
        assert_eq!(body.matches("crate::").count(), 1);
        assert!(body.contains("use crate::dispatch_flow_cases::"));
    }
}
