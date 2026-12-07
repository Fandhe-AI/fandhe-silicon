//! CUDA の `Ptx` の入力から作ったパイプラインを投入する device の要る試験と、その純粋な部品（TASK-524 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。このファイルの CUDA C の 3 つのカーネルを NVRTC で PTX のテキストにし、
//! `PipelineInput::Ptx` で作ったパイプラインに 17 ケースの入力（`parity::case_inputs`）を流して、CPU の参照と比べる。
//! 起動の形・バイト列の変換・PTX の版の行の取り出し・出力の行の組み立てはどこでも流れる純粋な部分で、
//! device の部分は `device` module にあり、`#[ignore]` 付き。エラーは固定の英語の文言で、値を含めない。

use std::fmt;

use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::parity::case_inputs::CaseInput;
use fandhe_silicon_core::parity::case_inputs::CaseOutput;
use fandhe_silicon_core::parity::topk::TopKEntry;
use fandhe_silicon_core::parity::topk_inputs::TopKInput;

/// GEMM の入口名。
pub(super) const GEMM_ENTRY: &str = "gemm_main";
/// 要素ごとの Relu の入口名。
pub(super) const RELU_ENTRY: &str = "elementwise_relu_main";
/// 部分 Top-k の入口名。
pub(super) const TOPK_ENTRY: &str = "topk_partial_main";

/// GEMM の block の一辺のスレッド数。
const GEMM_TILE: u32 = 8;
/// Relu の block のスレッド数。
const RELU_THREADS: u32 = 64;
/// 部分 Top-k が埋まらない枠に書くスロット番号。
const SENTINEL_SLOT: u32 = u32::MAX;

/// NVRTC に渡すオプション。
pub(super) const NVRTC_OPTIONS: [&str; 2] =
    ["--gpu-architecture=compute_121", "--frandom-seed=0x5eed"];
/// PTX の見出しのうち、ツールキットの版を載せる行の頭。
const RELEASE_PREFIX: &str = "// Cuda compilation tools, release ";

/// `c (m×n) = a (m×k) * b (k×n)`。各要素は 0 から `k` の昇順に `fmaf` で積む。引数の順は slot 0〜5。
pub(super) const GEMM_SOURCE: &str = "extern \"C\" __global__ void gemm_main(const float* a, const float* b, float* c, unsigned int m, unsigned int k, unsigned int n) { unsigned int col = blockIdx.x * blockDim.x + threadIdx.x; unsigned int row = blockIdx.y * blockDim.y + threadIdx.y; if (row < m && col < n) { float acc = 0.0f; for (unsigned int p = 0; p < k; ++p) { acc = fmaf(a[row * k + p], b[p * n + col], acc); } c[row * n + col] = acc; } }";

/// `output[i]` は `input[i] > 0` ならその値、それ以外は `+0.0`。引数の順は slot 0〜2。
pub(super) const RELU_SOURCE: &str = "extern \"C\" __global__ void elementwise_relu_main(const float* input, float* output, unsigned int length) { unsigned int i = blockIdx.x * blockDim.x + threadIdx.x; if (i < length) { float x = input[i]; output[i] = x > 0.0f ? x : 0.0f; } }";

/// 1 スレッドで、有限のスコアを全順序の降順・同点はスロットの昇順に `k` 件選ぶ。足りない枠はスロット `0xffffffff`。
/// 引数の順は slot 0〜4。
pub(super) const TOPK_SOURCE: &str = "__device__ unsigned int order_key(float x) { unsigned int u = __float_as_uint(x); return (u & 0x80000000u) ? ~u : (u | 0x80000000u); } __device__ bool finite_bits(float x) { return (__float_as_uint(x) & 0x7f800000u) != 0x7f800000u; } extern \"C\" __global__ void topk_partial_main(const float* scores, unsigned int* out_indices, float* out_scores, unsigned int n, unsigned int k) { if (blockIdx.x != 0 || threadIdx.x != 0) { return; } bool have_prev = false; unsigned int prev_key = 0; unsigned int prev_slot = 0; for (unsigned int r = 0; r < k; ++r) { bool found = false; unsigned int best_key = 0; unsigned int best_slot = 0; for (unsigned int i = 0; i < n; ++i) { float x = scores[i]; if (!finite_bits(x)) { continue; } unsigned int key = order_key(x); bool after = !have_prev || key < prev_key || (key == prev_key && i > prev_slot); if (!after) { continue; } if (!found || key > best_key || (key == best_key && i < best_slot)) { found = true; best_key = key; best_slot = i; } } if (found) { out_indices[r] = best_slot; out_scores[r] = scores[best_slot]; have_prev = true; prev_key = best_key; prev_slot = best_slot; } else { out_indices[r] = 0xffffffffu; out_scores[r] = 0.0f; } } }";

/// 部品の失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PartError {
    /// 要素数・添字が `u32` に収まらない。
    SizeOverflow,
    /// 列の長さが期待と違う。
    LengthMismatch,
    /// バイト列の長さが 4 の倍数でない。
    InvalidBytes,
    /// 取り出した件数の後ろの枠に、埋まらない印でないスロットがある。
    MissingSentinel,
}

impl fmt::Display for PartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            Self::SizeOverflow => "size exceeds the supported range",
            Self::LengthMismatch => "sequence length does not match",
            Self::InvalidBytes => "byte length is not a multiple of four",
            Self::MissingSentinel => "an unfilled slot does not hold the sentinel",
        };
        f.write_str(msg)
    }
}

/// 1 回の起動の形。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Launch {
    groups: [u32; 3],
    threads: [u32; 3],
}

fn to_u32(x: usize) -> Result<u32, PartError> {
    u32::try_from(x).map_err(|_| PartError::SizeOverflow)
}

/// `len` を `tile` ごとに覆う block の数。
fn blocks(len: usize, tile: u32) -> Result<u32, PartError> {
    Ok(to_u32(len)?.div_ceil(tile))
}

/// GEMM の起動の形。x が列（`n`）、y が行（`m`）で、block は `GEMM_TILE`×`GEMM_TILE`。
fn gemm_launch(m: usize, n: usize) -> Result<Launch, PartError> {
    Ok(Launch {
        groups: [blocks(n, GEMM_TILE)?, blocks(m, GEMM_TILE)?, 1],
        threads: [GEMM_TILE, GEMM_TILE, 1],
    })
}

/// Relu の起動の形。
fn relu_launch(len: usize) -> Result<Launch, PartError> {
    Ok(Launch {
        groups: [blocks(len, RELU_THREADS)?, 1, 1],
        threads: [RELU_THREADS, 1, 1],
    })
}

/// 部分 Top-k の起動の形（1 block・1 スレッド）。
fn topk_launch() -> Launch {
    Launch {
        groups: [1, 1, 1],
        threads: [1, 1, 1],
    }
}

fn f32_ne_bytes(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_ne_bytes()).collect()
}

fn f32_from_ne_bytes(bytes: &[u8]) -> Result<Vec<f32>, PartError> {
    let (words, rest) = bytes.as_chunks::<4>();
    if !rest.is_empty() {
        return Err(PartError::InvalidBytes);
    }
    Ok(words.iter().map(|w| f32::from_ne_bytes(*w)).collect())
}

fn u32_from_ne_bytes(bytes: &[u8]) -> Result<Vec<u32>, PartError> {
    let (words, rest) = bytes.as_chunks::<4>();
    if !rest.is_empty() {
        return Err(PartError::InvalidBytes);
    }
    Ok(words.iter().map(|w| u32::from_ne_bytes(*w)).collect())
}

/// 部分 Top-k の出力の枠から、先頭 `len` 件を取り出す。残りの枠のスロットは `SENTINEL_SLOT` でなければならない。
fn topk_entries(slots: &[u32], scores: &[f32], len: usize) -> Result<Vec<TopKEntry>, PartError> {
    if slots.len() != scores.len() || len > slots.len() {
        return Err(PartError::LengthMismatch);
    }
    if slots[len..].iter().any(|&s| s != SENTINEL_SLOT) {
        return Err(PartError::MissingSentinel);
    }
    Ok(slots[..len]
        .iter()
        .zip(&scores[..len])
        .map(|(&slot, &score)| TopKEntry::new(slot, score))
        .collect())
}

/// PTX の見出しから、ツールキットの版の行の版（`release ` の後から最初の `,` の前まで）を取り出す。無ければ `None`。
pub(super) fn nvrtc_release(ptx: &str) -> Option<&str> {
    ptx.lines()
        .find_map(|line| line.strip_prefix(RELEASE_PREFIX))
        .and_then(|rest| rest.split(',').next())
}

/// 出力のバイト列。f32 の列は各要素の little endian の 4 バイト、Top-k は 1 件ごとにスロットとスコアのビット列の
/// little endian の 4 バイトずつ。
fn output_bytes(output: &CaseOutput) -> Vec<u8> {
    match output {
        CaseOutput::F32(values) => values.iter().flat_map(|v| v.to_le_bytes()).collect(),
        CaseOutput::TopK(entries) => entries
            .iter()
            .flat_map(|e| {
                let mut b = [0u8; 8];
                b[..4].copy_from_slice(&e.slot().to_le_bytes());
                b[4..].copy_from_slice(&e.score_bits().to_le_bytes());
                b
            })
            .collect(),
    }
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 1 ケースの出力の行。ケースの名前、要素数、出力のバイト列の sha256 と、バイト列そのものの 16 進。
fn output_line(case: &str, output: &CaseOutput) -> String {
    let bytes = output_bytes(output);
    format!(
        "output case={case} len={} sha256={} bytes={}",
        output.len(),
        hex(&sha256_bytes(&bytes)),
        hex(&bytes)
    )
}

/// 追加の部分 Top-k の入力 1 件を `CaseInput` に写す。スコアはビット列のまま写すので、-0.0 の符号を保つ。
fn additional_case_input(input: &TopKInput) -> CaseInput {
    CaseInput::TopK {
        scores: input.scores().to_vec(),
        k: input.k(),
    }
}

#[cfg(test)]
mod pure_tests {
    use fandhe_silicon_core::parity::case_inputs::additional_topk_inputs;
    use fandhe_silicon_core::parity::case_inputs::{
        CaseId, CaseInput, CaseOutput, total_output_len,
    };
    use fandhe_silicon_core::parity::topk::TopKEntry;

    use super::{
        GEMM_ENTRY, GEMM_SOURCE, GEMM_TILE, Launch, NVRTC_OPTIONS, PartError, RELU_ENTRY,
        RELU_SOURCE, RELU_THREADS, SENTINEL_SLOT, TOPK_ENTRY, TOPK_SOURCE, f32_from_ne_bytes,
        f32_ne_bytes, gemm_launch, hex, nvrtc_release, output_bytes, output_line, relu_launch,
        topk_entries, topk_launch, u32_from_ne_bytes,
    };

    #[test]
    fn the_17_cases_are_14_gemm_1_relu_and_2_topk_with_3096_outputs() {
        let (mut gemm, mut relu, mut topk) = (0, 0, 0);
        for id in CaseId::ALL {
            match id.input().expect("input") {
                CaseInput::Gemm(_) => gemm += 1,
                CaseInput::Relu(_) => relu += 1,
                CaseInput::TopK { .. } => topk += 1,
            }
        }
        assert_eq!((gemm, relu, topk), (14, 1, 2));
        assert_eq!(total_output_len(), Ok(3096));
    }

    #[test]
    fn gemm_launch_covers_each_case_with_8x8_blocks() {
        let mut shapes: Vec<[u32; 3]> = Vec::new();
        for id in CaseId::ALL {
            let CaseInput::Gemm(g) = id.input().expect("input") else {
                continue;
            };
            let launch = gemm_launch(g.m(), g.n()).expect("launch");
            assert_eq!(launch.threads, [GEMM_TILE, GEMM_TILE, 1]);
            let [x, y, z] = launch.groups;
            assert_eq!(z, 1);
            assert!(x as usize * GEMM_TILE as usize >= g.n());
            assert!((x as usize - 1) * (GEMM_TILE as usize) < g.n());
            assert!(y as usize * GEMM_TILE as usize >= g.m());
            assert!((y as usize - 1) * (GEMM_TILE as usize) < g.m());
            shapes.push(launch.groups);
        }
        assert_eq!(shapes.len(), 14);
        assert_eq!(shapes.iter().filter(|s| **s == [1, 1, 1]).count(), 12);
        assert_eq!(shapes.iter().filter(|s| **s == [6, 5, 1]).count(), 2);
    }

    #[test]
    fn relu_and_topk_launch_shapes() {
        assert_eq!(
            relu_launch(37),
            Ok(Launch {
                groups: [1, 1, 1],
                threads: [RELU_THREADS, 1, 1],
            })
        );
        assert_eq!(relu_launch(65).map(|l| l.groups), Ok([2, 1, 1]));
        assert_eq!(
            topk_launch(),
            Launch {
                groups: [1, 1, 1],
                threads: [1, 1, 1],
            }
        );
        assert_eq!(relu_launch(usize::MAX), Err(PartError::SizeOverflow));
    }

    #[test]
    fn byte_conversions_round_trip_and_reject_a_partial_word() {
        let values = [1.5_f32, -0.0, f32::NAN, f32::INFINITY];
        let bytes = f32_ne_bytes(&values);
        let back = f32_from_ne_bytes(&bytes).expect("f32");
        assert_eq!(
            back.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            values.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
        );
        assert_eq!(f32_from_ne_bytes(&bytes[..3]), Err(PartError::InvalidBytes));
        assert_eq!(u32_from_ne_bytes(&7_u32.to_ne_bytes()), Ok(vec![7_u32]));
        assert_eq!(u32_from_ne_bytes(&[0, 0]), Err(PartError::InvalidBytes));
    }

    #[test]
    fn topk_entries_take_the_head_and_require_the_sentinel_after_it() {
        let slots = [4_u32, 1, SENTINEL_SLOT];
        let scores = [2.0_f32, -0.0, 0.0];
        let got = topk_entries(&slots, &scores, 2).expect("entries");
        assert_eq!(
            got.iter()
                .map(|e| (e.slot(), e.score_bits()))
                .collect::<Vec<_>>(),
            vec![(4, 2.0_f32.to_bits()), (1, (-0.0_f32).to_bits())]
        );
        assert_eq!(
            topk_entries(&slots, &scores, 1).map(|v| v.len()),
            Err(PartError::MissingSentinel)
        );
        assert_eq!(
            topk_entries(&slots, &scores[..2], 2).map(|v| v.len()),
            Err(PartError::LengthMismatch)
        );
        assert_eq!(
            topk_entries(&slots, &scores, 4).map(|v| v.len()),
            Err(PartError::LengthMismatch)
        );
    }

    #[test]
    fn nvrtc_release_reads_the_version_of_the_toolkit_line() {
        let ptx = "//\n// Generated by NVIDIA NVVM Compiler\n//\n// Cuda compilation tools, release 13.0, V13.0.88\n//\n.version 9.0\n";
        assert_eq!(nvrtc_release(ptx), Some("13.0"));
        assert_eq!(nvrtc_release(".version 9.0\n"), None);
    }

    #[test]
    fn output_line_writes_little_endian_bytes_and_their_sha256() {
        let f = CaseOutput::F32(vec![1.0, -0.0]);
        assert_eq!(hex(&output_bytes(&f)), "0000803f00000080");
        assert_eq!(
            output_line("e-2", &f),
            "output case=e-2 len=2 sha256=0cd40d287b3669a987311a242f957a55c86c626a988a6f0136e0b627684c9fdb bytes=0000803f00000080"
        );
        let t = CaseOutput::TopK(vec![TopKEntry::new(3, 0.5)]);
        assert_eq!(hex(&output_bytes(&t)), "030000000000003f");
    }

    #[test]
    fn additional_case_inputs_keep_the_four_signed_zero_inputs() {
        let inputs = additional_topk_inputs();
        let names: Vec<&str> = inputs.iter().map(|i| i.name()).collect();
        assert_eq!(
            names,
            [
                "signed_zero_adjacent",
                "signed_zero_separated",
                "signed_zero_cut_at_k",
                "signed_zero_repeated"
            ]
        );
        for i in inputs {
            let CaseInput::TopK { scores, k } = super::additional_case_input(i) else {
                panic!("not a top-k input");
            };
            assert_eq!(k, i.k());
            assert!(1 <= k && k <= scores.len());
            assert_eq!(
                scores.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                i.scores().iter().map(|v| v.to_bits()).collect::<Vec<_>>()
            );
            for (before, after) in i.scores().iter().zip(&scores) {
                if *before == 0.0 && before.is_sign_negative() {
                    assert!(after.is_sign_negative());
                }
            }
        }
    }

    #[test]
    fn kernel_sources_declare_the_three_entries_and_the_options_are_fixed() {
        for (source, entry) in [
            (GEMM_SOURCE, GEMM_ENTRY),
            (RELU_SOURCE, RELU_ENTRY),
            (TOPK_SOURCE, TOPK_ENTRY),
        ] {
            let decl = format!("extern \"C\" __global__ void {entry}(");
            assert_eq!(source.matches(decl.as_str()).count(), 1, "{entry}");
        }
        assert_eq!(
            NVRTC_OPTIONS,
            ["--gpu-architecture=compute_121", "--frandom-seed=0x5eed"]
        );
    }
}

/// device に投入して待ち、出力を読む部分と、それを使う `#[ignore]` 付きの試験。
mod device {
    use std::sync::mpsc;
    use std::time::Duration;

    use cudarc::nvrtc::{CompileOptions, compile_ptx_with_opts};
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
    };
    use fandhe_silicon_core::error::{CompletionState, ContractError};
    use fandhe_silicon_core::execution::{
        Binding, BindingLayout, ConstantBinding, PipelineInput, ThreadgroupMemory,
    };
    use fandhe_silicon_core::hash::sha256_bytes;
    use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
    use fandhe_silicon_core::parity::case_inputs::{CaseId, CaseInput, CaseOutput};
    use fandhe_silicon_core::parity::special_values::compare_f32_with_special_values;
    use fandhe_silicon_core::parity::tolerance::T1;
    use fandhe_silicon_core::parity::topk::compare_topk;
    use fandhe_silicon_core::test_frame::{
        Declaration, Label, MachineCombination, RunResult, RunSetting, Subject, Verdict,
        judge_and_export,
    };

    use super::{
        GEMM_ENTRY, GEMM_SOURCE, Launch, NVRTC_OPTIONS, PartError, RELU_ENTRY, RELU_SOURCE,
        TOPK_ENTRY, TOPK_SOURCE, f32_from_ne_bytes, f32_ne_bytes, gemm_launch, hex, nvrtc_release,
        output_line, relu_launch, topk_entries, topk_launch, u32_from_ne_bytes,
    };
    use crate::backend_cuda::CudaDeviceProvider;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);
    /// 1 回の投入の完了を待つ上限。
    const WAIT: Duration = Duration::from_secs(10);

    /// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
    fn within(body: impl FnOnce() + Send + 'static) {
        let (sender, receiver) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            body();
            let _ = sender.send(());
        });
        match receiver.recv_timeout(LIMIT) {
            Ok(()) => {
                let _ = handle.join();
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Err(payload) = handle.join() {
                    std::panic::resume_unwind(payload);
                }
                panic!("the test body ended without reporting");
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                panic!("the test body did not end within {LIMIT:?}")
            }
        }
    }

    /// 失敗した手順と、契約のエラーを写した固定の種類の文字列。
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct RunError {
        step: &'static str,
        kind: &'static str,
    }

    impl std::fmt::Display for RunError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "run failed: step={} kind={}", self.step, self.kind)
        }
    }

    fn err(step: &'static str, kind: &'static str) -> RunError {
        RunError { step, kind }
    }

    fn part(step: &'static str, e: PartError) -> RunError {
        let kind = match e {
            PartError::SizeOverflow => "size-overflow",
            PartError::LengthMismatch => "length-mismatch",
            PartError::InvalidBytes => "invalid-bytes",
            PartError::MissingSentinel => "missing-sentinel",
        };
        err(step, kind)
    }

    /// 契約のエラーを、値を含まない固定の種類の文字列に写す。
    fn error_kind(e: &ContractError) -> &'static str {
        match e {
            ContractError::InvalidCombination(_) => "invalid-combination",
            ContractError::DeviceUnavailable(_) => "device-unavailable",
            ContractError::DeviceLost { .. } => "device-lost",
            ContractError::DeviceMismatch => "device-mismatch",
            ContractError::InvalidArgument(_) => "invalid-argument",
            ContractError::AllocationFailed { .. } => "allocation-failed",
            ContractError::ArtifactRejected { kind, .. } => match *kind {
                "module" => "artifact-rejected-module",
                "function" => "artifact-rejected-function",
                _ => "artifact-rejected",
            },
            ContractError::ValidationFailed(_) => "validation-failed",
            ContractError::Timeout => "timeout",
            ContractError::Unsupported { .. } => "unsupported",
            ContractError::CapabilityInsufficient { .. } => "capability-insufficient",
            ContractError::BackendFailure { .. } => "backend-failure",
            ContractError::CapacityExceeded { .. } => "capacity-exceeded",
            _ => "other",
        }
    }

    /// NVRTC で作った 3 つの PTX のテキスト。
    struct Kernels {
        gemm: String,
        relu: String,
        topk: String,
    }

    /// `source` を `NVRTC_OPTIONS` で PTX のテキストにする。device の NVRTC の呼び出し口を通らない。
    fn nvrtc_ptx(source: &str) -> String {
        let options = CompileOptions {
            options: NVRTC_OPTIONS.iter().map(|o| (*o).to_string()).collect(),
            ..CompileOptions::default()
        };
        compile_ptx_with_opts(source, options)
            .expect("NVRTC")
            .to_src()
    }

    impl Kernels {
        fn compile() -> Self {
            Self {
                gemm: nvrtc_ptx(GEMM_SOURCE),
                relu: nvrtc_ptx(RELU_SOURCE),
                topk: nvrtc_ptx(TOPK_SOURCE),
            }
        }
    }

    /// CUDA の device を 1 つ作る（ComputeOnly・ProductIndependent）。
    fn open_device() -> Result<Box<dyn Device>, RunError> {
        CudaDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Cuda,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .map_err(|e| err("request", error_kind(&e)))
    }

    fn usage() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    /// 確保する。確保したバッファは `held` に積み、添字を返す。
    fn alloc(
        device: &dyn Device,
        bytes: usize,
        held: &mut Vec<BufferHandle>,
    ) -> Result<usize, RunError> {
        let bytes = u64::try_from(bytes).map_err(|_| err("allocate", "size-overflow"))?;
        let buf = device
            .memory()
            .allocate(bytes, usage())
            .map_err(|e| err("allocate", error_kind(&e)))?;
        held.push(buf);
        Ok(held.len() - 1)
    }

    /// 確保して、`data` を書き込む。
    fn alloc_with(
        device: &dyn Device,
        data: &[f32],
        held: &mut Vec<BufferHandle>,
    ) -> Result<usize, RunError> {
        let bytes = f32_ne_bytes(data);
        let id = alloc(device, bytes.len(), held)?;
        device
            .memory()
            .upload(&held[id], 0, &bytes)
            .map_err(|e| err("upload", error_kind(&e)))?;
        Ok(id)
    }

    /// `Ptx` でパイプラインを作り、1 回投入して完了を待つ。束縛の slot は `buffers` の並びの番号で、
    /// 定数の slot はその後ろに `constants` の並びで振る。
    fn dispatch_once(
        device: &dyn Device,
        ptx: &str,
        entry: &str,
        launch: Launch,
        buffers: &[&BufferHandle],
        constants: &[u32],
    ) -> Result<(), RunError> {
        let compute = device
            .compute()
            .ok_or_else(|| err("compute", "no-compute"))?;
        let slot_count = buffers.len() + constants.len();
        let slots: Vec<u32> = (0..slot_count)
            .map(super::to_u32)
            .collect::<Result<_, _>>()
            .map_err(|e| part("layout", e))?;
        let pipeline = compute
            .create_pipeline(
                PipelineInput::Ptx {
                    source: ptx,
                    entry_point: entry,
                },
                &BindingLayout::new(slots),
            )
            .map_err(|e| err("pipeline", error_kind(&e)))?;
        let bindings: Vec<Binding<'_>> = buffers
            .iter()
            .zip(0u32..)
            .map(|(buf, slot)| Binding::new(slot, buf, 0))
            .collect();
        let constant_bytes: Vec<[u8; 4]> = constants.iter().map(|c| c.to_ne_bytes()).collect();
        let first = super::to_u32(buffers.len()).map_err(|e| part("layout", e))?;
        let consts: Vec<ConstantBinding<'_>> = constant_bytes
            .iter()
            .zip(first..)
            .map(|(bytes, slot)| ConstantBinding::new(slot, bytes))
            .collect();
        let tg: Vec<ThreadgroupMemory> = Vec::new();

        let queue = device.queue();
        let mut encoder = queue.create_encoder();
        queue
            .dispatch_ex(
                &mut encoder,
                &pipeline,
                &bindings,
                &consts,
                launch.groups,
                launch.threads,
                &tg,
            )
            .map_err(|e| err("dispatch", error_kind(&e)))?;
        let token = queue
            .submit(encoder, &[])
            .map_err(|e| err("submit", error_kind(&e)))?;
        queue
            .wait_blocking(token, Some(WAIT))
            .map_err(|e| err("wait", error_kind(&e)))?;
        if queue.poll(token) != CompletionState::Complete {
            return Err(err("poll", "not-complete"));
        }
        Ok(())
    }

    /// 完了の確認の後にだけ呼ぶ。バッファの先頭から `len` バイトを読む。
    fn read_bytes(
        device: &dyn Device,
        buf: &BufferHandle,
        len: usize,
    ) -> Result<Vec<u8>, RunError> {
        let bytes = u64::try_from(len).map_err(|_| err("download", "size-overflow"))?;
        device
            .memory()
            .download_blocking(buf, 0, bytes)
            .map_err(|e| err("download", error_kind(&e)))
    }

    /// 1 ケースを流して出力を返す。確保したバッファは成否に関わらず解放する。
    fn run_case(
        device: &dyn Device,
        kernels: &Kernels,
        input: &CaseInput,
    ) -> Result<CaseOutput, RunError> {
        let mut held: Vec<BufferHandle> = Vec::new();
        let result = case_body(device, kernels, input, &mut held);
        for buf in held {
            device.memory().free(buf);
        }
        result
    }

    fn case_body(
        device: &dyn Device,
        kernels: &Kernels,
        input: &CaseInput,
        held: &mut Vec<BufferHandle>,
    ) -> Result<CaseOutput, RunError> {
        let out_len = input
            .output_len()
            .map_err(|_| err("shape", "size-overflow"))?;
        match input {
            CaseInput::Gemm(g) => {
                let launch = gemm_launch(g.m(), g.n()).map_err(|e| part("shape", e))?;
                let dims = [g.m(), g.k(), g.n()]
                    .map(super::to_u32)
                    .into_iter()
                    .collect::<Result<Vec<u32>, _>>()
                    .map_err(|e| part("shape", e))?;
                let c_bytes = out_len
                    .checked_mul(4)
                    .ok_or_else(|| err("shape", "size-overflow"))?;
                let a = alloc_with(device, g.a(), held)?;
                let b = alloc_with(device, g.b(), held)?;
                let c = alloc(device, c_bytes, held)?;
                dispatch_once(
                    device,
                    &kernels.gemm,
                    GEMM_ENTRY,
                    launch,
                    &[&held[a], &held[b], &held[c]],
                    &dims,
                )?;
                let out = f32_from_ne_bytes(&read_bytes(device, &held[c], c_bytes)?)
                    .map_err(|e| part("convert", e))?;
                Ok(CaseOutput::F32(out))
            }
            CaseInput::Relu(values) => {
                let launch = relu_launch(values.len()).map_err(|e| part("shape", e))?;
                let length = super::to_u32(values.len()).map_err(|e| part("shape", e))?;
                let bytes = out_len
                    .checked_mul(4)
                    .ok_or_else(|| err("shape", "size-overflow"))?;
                let inp = alloc_with(device, values, held)?;
                let out = alloc(device, bytes, held)?;
                dispatch_once(
                    device,
                    &kernels.relu,
                    RELU_ENTRY,
                    launch,
                    &[&held[inp], &held[out]],
                    &[length],
                )?;
                let got = f32_from_ne_bytes(&read_bytes(device, &held[out], bytes)?)
                    .map_err(|e| part("convert", e))?;
                Ok(CaseOutput::F32(got))
            }
            CaseInput::TopK { scores, k } => {
                let n = super::to_u32(scores.len()).map_err(|e| part("shape", e))?;
                let k32 = super::to_u32(*k).map_err(|e| part("shape", e))?;
                let bytes = k
                    .checked_mul(4)
                    .ok_or_else(|| err("shape", "size-overflow"))?;
                let inp = alloc_with(device, scores, held)?;
                let idx = alloc(device, bytes, held)?;
                let val = alloc(device, bytes, held)?;
                dispatch_once(
                    device,
                    &kernels.topk,
                    TOPK_ENTRY,
                    topk_launch(),
                    &[&held[inp], &held[idx], &held[val]],
                    &[n, k32],
                )?;
                let slots = u32_from_ne_bytes(&read_bytes(device, &held[idx], bytes)?)
                    .map_err(|e| part("convert", e))?;
                let values = f32_from_ne_bytes(&read_bytes(device, &held[val], bytes)?)
                    .map_err(|e| part("convert", e))?;
                let entries =
                    topk_entries(&slots, &values, out_len).map_err(|e| part("convert", e))?;
                Ok(CaseOutput::TopK(entries))
            }
        }
    }

    /// 参照と出力を比べる。f32 の列は T-1 と NaN・±Inf・±0 の規則、Top-k はスロットとスコアのビット列。
    fn compare(reference: &CaseOutput, actual: &CaseOutput) -> Verdict {
        match (reference, actual) {
            (CaseOutput::F32(r), CaseOutput::F32(a)) => {
                match compare_f32_with_special_values(r, a, T1) {
                    Ok(cmp) => Verdict::from(&cmp),
                    Err(_) => Verdict::Mismatch,
                }
            }
            (CaseOutput::TopK(r), CaseOutput::TopK(a)) => match compare_topk(r, a) {
                Ok(cmp) => Verdict::from(&cmp),
                Err(_) => Verdict::Mismatch,
            },
            _ => Verdict::Mismatch,
        }
    }

    /// 17 ケースを流し、ケースごとの判定と出力を返す。失敗したケースは `None`。
    fn run_all(
        device: &dyn Device,
        kernels: &Kernels,
    ) -> Vec<(CaseId, Verdict, Option<CaseOutput>)> {
        let mut rows = Vec::new();
        for id in CaseId::ALL {
            let (Ok(input), Ok(reference)) = (id.input(), id.reference()) else {
                println!("case={} reference failed", id.name());
                rows.push((id, Verdict::Mismatch, None));
                continue;
            };
            match run_case(device, kernels, &input) {
                Ok(actual) => {
                    let verdict = compare(&reference, &actual);
                    println!(
                        "case={} len={} verdict={verdict:?}",
                        id.name(),
                        actual.len()
                    );
                    rows.push((id, verdict, Some(actual)));
                }
                Err(e) => {
                    println!("case={} {e}", id.name());
                    rows.push((id, Verdict::Mismatch, None));
                }
            }
        }
        rows
    }

    fn subject(test_id: &str, behavior: &str) -> Subject {
        Subject::from_parts(test_id, &[behavior], &["t-1", "t-2"]).expect("subject")
    }

    /// 試験の枠で判定して書き出し、OK でなければ失敗にする。
    fn judge(subject: &Subject, body: impl FnOnce() -> Verdict) {
        let declaration =
            Declaration::from_parts(&[MachineCombination::CudaNodeB], &[]).expect("declaration");
        let setting = RunSetting::from_env();
        let outcome = judge_and_export(subject, &declaration, &setting, |_| {
            RunResult::Verdict(body())
        })
        .expect("export failed");
        assert_eq!(outcome.label(), &Label::Ok);
    }

    // ART-8
    /// NVRTC で作った PTX のテキストを `Ptx` で渡して作ったパイプラインで 17 ケースを流し、全ケースで作成と投入が
    /// 通って CPU の参照と一致する。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn ptx_pipelines_run_the_17_cases_and_match_the_reference() {
        within(|| {
            judge(&subject("cuda_ptx_17_cases", "ART-8"), || {
                let device = match open_device() {
                    Ok(d) => d,
                    Err(e) => {
                        println!("{e}");
                        return Verdict::Mismatch;
                    }
                };
                let kernels = Kernels::compile();
                let rows = run_all(&*device, &kernels);
                let matched = rows.iter().filter(|r| r.1 == Verdict::Match).count();
                println!("cases matched={matched}/{}", CaseId::ALL.len());
                if matched == CaseId::ALL.len() {
                    Verdict::Match
                } else {
                    Verdict::Mismatch
                }
            });
        });
    }

    // ART-19
    /// NVRTC の出力の 3 つの PTX のテキストの版の行が `13.0` で、そのテキストを `Ptx` に渡したパイプラインで 17 ケースが
    /// CPU の参照と一致する。渡したテキストごとの sha256 の行と、ケースごとの出力の行を出す。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn nvrtc_ptx_text_runs_the_17_cases_and_prints_the_outputs() {
        within(|| {
            judge(&subject("cuda_ptx_nvrtc_round_trip", "ART-19"), || {
                let device = match open_device() {
                    Ok(d) => d,
                    Err(e) => {
                        println!("{e}");
                        return Verdict::Mismatch;
                    }
                };
                let kernels = Kernels::compile();
                let mut release_ok = true;
                for (entry, text) in [
                    (GEMM_ENTRY, &kernels.gemm),
                    (RELU_ENTRY, &kernels.relu),
                    (TOPK_ENTRY, &kernels.topk),
                ] {
                    let release = nvrtc_release(text);
                    println!(
                        "ptx entry={entry} release={} sha256={}",
                        release.unwrap_or("none"),
                        hex(&sha256_bytes(text.as_bytes()))
                    );
                    if release != Some("13.0") {
                        release_ok = false;
                    }
                }
                let rows = run_all(&*device, &kernels);
                for (id, _, output) in &rows {
                    if let Some(output) = output {
                        println!("{}", output_line(id.name(), output));
                    }
                }
                let matched = rows.iter().filter(|r| r.1 == Verdict::Match).count();
                println!("cases matched={matched}/{}", CaseId::ALL.len());
                if release_ok && matched == CaseId::ALL.len() {
                    Verdict::Match
                } else {
                    Verdict::Mismatch
                }
            });
        });
    }

    // PARITY-4
    /// `Ptx` で渡して作ったパイプラインで -0.0 を含む部分 Top-k の追加入力 4 件を流し、手で計算した期待の並びと
    /// スロットとスコアのビット列まで一致する。入力ごとの出力の行を標準出力に出す。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn ptx_pipelines_order_signed_zero_topk_inputs() {
        within(|| {
            judge(&subject("cuda_ptx_signed_zero_topk", "PARITY-4"), || {
                let device = match open_device() {
                    Ok(d) => d,
                    Err(e) => {
                        println!("{e}");
                        return Verdict::Mismatch;
                    }
                };
                let kernels = Kernels::compile();
                let inputs = fandhe_silicon_core::parity::case_inputs::additional_topk_inputs();
                let mut matched = 0;
                for i in inputs {
                    let input = super::additional_case_input(i);
                    match run_case(&*device, &kernels, &input) {
                        Ok(actual) => {
                            println!("{}", output_line(i.name(), &actual));
                            let expected = CaseOutput::TopK(i.expected());
                            if compare(&expected, &actual) == Verdict::Match
                                && super::output_bytes(&expected) == super::output_bytes(&actual)
                            {
                                matched += 1;
                            }
                        }
                        Err(e) => println!("case={} {e}", i.name()),
                    }
                }
                println!("cases matched={matched}/{}", inputs.len());
                if matched == inputs.len() {
                    Verdict::Match
                } else {
                    Verdict::Mismatch
                }
            });
        });
    }
}
