//! CUDA の `CudaC` の入力から作ったパイプラインで、GEMM→加算→Relu とバッチの積和→部分 Top-k を投入する
//! device の要る試験と、その純粋な部品（TASK-525・TASK-433 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。このファイルが持つのは、背後実装の選択と、CUDA C の 5 つのカーネル
//! （ヘッダを読まない）と、GEMM と要素ごとの演算の起動の形だけ。確保から解放までは `dispatch_flow`、入力の生成・
//! CPU の参照・バッチの起動の形・候補の併合・判定は `dispatch_flow_cases` が持つ。
//! device の部分は `device` module にあり、`#[ignore]` 付き。エラーは固定の英語の文言で、値を含めない。

use crate::dispatch_flow_cases::{CaseError, Launch, to_u32, u32_ne_bytes};

/// GEMM の入口名。
const GEMM_ENTRY: &str = "gemm_tiled";
/// 要素ごとの加算の入口名。
const ADD_ENTRY: &str = "ew_add_f32";
/// 要素ごとの Relu の入口名。
const RELU_ENTRY: &str = "ew_relu_f32";
/// クエリ×文書の内積の入口名。
const SCORES_ENTRY: &str = "batch_scores";
/// クエリごとの部分 Top-k の入口名。
const TOPK_ENTRY: &str = "batch_topk_partial";

/// GEMM の block の一辺のスレッド数。
const TILE: u32 = 16;
/// 要素ごとの演算の block のスレッド数。
const EW_THREADS: u32 = 256;

/// `c (m×n) = a (m×k) * b (k×n)`。スレッドが 1 要素を持ち、0 から `k` の昇順に `fmaf` で積む。
/// 引数は slot 0〜2 のバッファと、slot 3 の `GemmDims`（`m`・`n`・`k` の順の `unsigned int`）。
const GEMM_SOURCE: &str = r#"
struct GemmDims {
    unsigned int m;
    unsigned int n;
    unsigned int k;
};

extern "C" __global__ void gemm_tiled(const float* a, const float* b, float* c, GemmDims d) {
    unsigned int col = blockIdx.x * blockDim.x + threadIdx.x;
    unsigned int row = blockIdx.y * blockDim.y + threadIdx.y;
    if (row < d.m && col < d.n) {
        float acc = 0.0f;
        for (unsigned int p = 0; p < d.k; ++p) {
            acc = fmaf(a[row * d.k + p], b[p * d.n + col], acc);
        }
        c[row * d.n + col] = acc;
    }
}
"#;

/// `out[i] = a[i] + b[i]`。引数は slot 0〜2 のバッファと、slot 3 の要素数。
const ADD_SOURCE: &str = r#"
extern "C" __global__ void ew_add_f32(const float* a, const float* b, float* out, unsigned int numel) {
    unsigned int i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i < numel) {
        out[i] = a[i] + b[i];
    }
}
"#;

/// `out[i]` は `input[i] > 0` ならその値、それ以外は `+0.0`。引数は slot 0〜1 のバッファと、slot 2 の要素数。
const RELU_SOURCE: &str = r#"
extern "C" __global__ void ew_relu_f32(const float* input, float* out, unsigned int numel) {
    unsigned int i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i < numel) {
        float x = input[i];
        out[i] = x > 0.0f ? x : 0.0f;
    }
}
"#;

/// `scores[q * n_docs + doc]` はクエリ `q` と文書 `doc` の内積で、0 から `dim` の昇順に `fmaf` で積む。
/// 引数は slot 0〜2 のバッファと、slot 3 の `ScoreDims`（`n_docs`・`dim`・`n_queries` の順の `unsigned int`）。
const SCORES_SOURCE: &str = r#"
struct ScoreDims {
    unsigned int n_docs;
    unsigned int dim;
    unsigned int n_queries;
};

extern "C" __global__ void batch_scores(const float* queries, const float* docs, float* scores, ScoreDims p) {
    unsigned int doc = blockIdx.x * blockDim.x + threadIdx.x;
    unsigned int q = blockIdx.y * blockDim.y + threadIdx.y;
    if (doc < p.n_docs && q < p.n_queries) {
        float acc = 0.0f;
        for (unsigned int d = 0; d < p.dim; ++d) {
            acc = fmaf(queries[q * p.dim + d], docs[doc * p.dim + d], acc);
        }
        scores[q * p.n_docs + doc] = acc;
    }
}
"#;

/// block `q` がクエリ `q` の得点の行を持ち、スレッド `t` は文書 `t`, `t + blockDim.x`, … のうち有限の得点から
/// 全順序の降順・同点は文書の番号の昇順に `k` 件を選んで、`(q * blockDim.x + t) * k` から書く。足りない枠は
/// 得点 `-inf`・番号 `0xffffffff`。引数は slot 0〜2 のバッファと、slot 3 の `TopkDims`（`n_docs`・`k` の順の
/// `unsigned int`）。
const TOPK_SOURCE: &str = r#"
#define MAX_K 16

struct TopkDims {
    unsigned int n_docs;
    unsigned int k;
};

__device__ unsigned int order_key(float x) {
    unsigned int u = __float_as_uint(x);
    return (u & 0x80000000u) ? ~u : (u | 0x80000000u);
}

__device__ bool finite_bits(float x) {
    return (__float_as_uint(x) & 0x7f800000u) != 0x7f800000u;
}

extern "C" __global__ void batch_topk_partial(const float* scores, float* cand_vals, unsigned int* cand_idx, TopkDims p) {
    unsigned int q = blockIdx.x;
    unsigned int t = threadIdx.x;
    unsigned int k = p.k < MAX_K ? p.k : MAX_K;
    if (k == 0) {
        return;
    }
    float vals[MAX_K];
    unsigned int keys[MAX_K];
    unsigned int idxs[MAX_K];
    unsigned int count = 0;
    const float* row = scores + q * p.n_docs;
    for (unsigned int doc = t; doc < p.n_docs; doc += blockDim.x) {
        float v = row[doc];
        if (!finite_bits(v)) {
            continue;
        }
        unsigned int key = order_key(v);
        unsigned int pos = count;
        if (count == k) {
            if (!(key > keys[k - 1])) {
                continue;
            }
            pos = k - 1;
        } else {
            count += 1;
        }
        while (pos > 0 && key > keys[pos - 1]) {
            vals[pos] = vals[pos - 1];
            keys[pos] = keys[pos - 1];
            idxs[pos] = idxs[pos - 1];
            pos -= 1;
        }
        vals[pos] = v;
        keys[pos] = key;
        idxs[pos] = doc;
    }
    unsigned int base = (q * blockDim.x + t) * k;
    for (unsigned int j = 0; j < k; ++j) {
        if (j < count) {
            cand_vals[base + j] = vals[j];
            cand_idx[base + j] = idxs[j];
        } else {
            cand_vals[base + j] = __uint_as_float(0xff800000u);
            cand_idx[base + j] = 0xffffffffu;
        }
    }
}
"#;

/// 束縛 `bindings` 個（slot 0 から）の直後の slot に、`u32` を並べた定数 1 個を置く起動の形。
fn launch(groups: [u32; 3], threads: [u32; 3], bindings: u32, constant: &[u32]) -> Launch {
    Launch {
        threads,
        groups,
        layout: (0..=bindings).collect(),
        constants: vec![(bindings, u32_ne_bytes(constant))],
    }
}

/// GEMM の起動の形。x が列（`n`）、y が行（`m`）で、block は `TILE`×`TILE`。定数は `{ m, n, k }`。
/// カーネルが使う添字の積（`m*k`・`k*n`・`m*n`）も `u32` に収まることを照らす。
fn gemm_launch(m: usize, k: usize, n: usize) -> Result<Launch, CaseError> {
    for p in [m.checked_mul(k), k.checked_mul(n), m.checked_mul(n)] {
        to_u32(p.ok_or(CaseError::SizeOverflow)?)?;
    }
    let (m, k, n) = (to_u32(m)?, to_u32(k)?, to_u32(n)?);
    Ok(launch(
        [n.div_ceil(TILE), m.div_ceil(TILE), 1],
        [TILE, TILE, 1],
        3,
        &[m, n, k],
    ))
}

/// 要素ごとの演算の起動の形。定数は要素数。長さ 0 は `LengthMismatch`。
fn elementwise_launch(len: usize, bindings: u32) -> Result<Launch, CaseError> {
    let len = to_u32(len)?;
    if len == 0 {
        return Err(CaseError::LengthMismatch);
    }
    Ok(launch(
        [len.div_ceil(EW_THREADS), 1, 1],
        [EW_THREADS, 1, 1],
        bindings,
        &[len],
    ))
}

#[cfg(test)]
mod pure_tests {
    use fandhe_silicon_core::parity::gemm_inputs::{GemmGateRow, generate_f32};

    use super::*;
    use crate::dispatch_flow_cases::MAX_K;

    #[test]
    fn flow_rows_have_their_input_lengths() {
        for (row, (m, n, k)) in [
            (GemmGateRow::Odd37x41x53, (37, 41, 53)),
            (GemmGateRow::Sq512, (512, 512, 512)),
            (GemmGateRow::Sq2048, (2048, 2048, 2048)),
        ] {
            assert_eq!((row.m(), row.n(), row.k()), (m, n, k));
            let inputs = generate_f32(row).expect("inputs");
            assert_eq!((inputs.a().len(), inputs.b().len()), (m * k, k * n));
        }
    }

    #[test]
    fn gemm_launch_covers_columns_and_rows_with_16x16_blocks() {
        assert_eq!(
            gemm_launch(37, 53, 41),
            Ok(Launch {
                threads: [16, 16, 1],
                groups: [3, 3, 1],
                layout: vec![0, 1, 2, 3],
                constants: vec![(3, u32_ne_bytes(&[37, 41, 53]))],
            })
        );
        for (edge, groups) in [(512, [32, 32, 1]), (2048, [128, 128, 1])] {
            assert_eq!(gemm_launch(edge, edge, edge).map(|l| l.groups), Ok(groups));
        }
        // x は列（`n`）、y は行（`m`）。
        assert_eq!(gemm_launch(16, 1, 17).map(|l| l.groups), Ok([2, 1, 1]));
        for (m, k, n) in [
            (usize::MAX, 1, 1),
            (65_536, 65_536, 1),
            (1, 65_536, 65_536),
            (65_536, 1, 65_536),
        ] {
            assert_eq!(gemm_launch(m, k, n), Err(CaseError::SizeOverflow));
        }
    }

    #[test]
    fn elementwise_launch_uses_256_threads_and_rejects_zero() {
        for (bindings, layout) in [(3, vec![0, 1, 2, 3]), (2, vec![0, 1, 2])] {
            assert_eq!(
                elementwise_launch(1517, bindings),
                Ok(Launch {
                    threads: [256, 1, 1],
                    groups: [6, 1, 1],
                    layout,
                    constants: vec![(bindings, u32_ne_bytes(&[1517]))],
                })
            );
        }
        for (len, groups) in [(262_144, 1024), (4_194_304, 16384)] {
            assert_eq!(
                elementwise_launch(len, 3).map(|l| l.groups),
                Ok([groups, 1, 1])
            );
        }
        assert_eq!(elementwise_launch(0, 3), Err(CaseError::LengthMismatch));
        assert_eq!(
            elementwise_launch(usize::MAX, 3),
            Err(CaseError::SizeOverflow)
        );
    }

    #[test]
    fn kernel_sources_declare_their_entries_without_headers() {
        for (source, entry) in [
            (GEMM_SOURCE, GEMM_ENTRY),
            (ADD_SOURCE, ADD_ENTRY),
            (RELU_SOURCE, RELU_ENTRY),
            (SCORES_SOURCE, SCORES_ENTRY),
            (TOPK_SOURCE, TOPK_ENTRY),
        ] {
            let decl = format!("extern \"C\" __global__ void {entry}(");
            assert_eq!(source.matches(decl.as_str()).count(), 1, "{entry}");
            assert_eq!(source.matches("extern \"C\"").count(), 1, "{entry}");
            assert_eq!(source.matches("#include").count(), 0, "{entry}");
        }
        assert_eq!(
            [GEMM_ENTRY, ADD_ENTRY, RELU_ENTRY, SCORES_ENTRY, TOPK_ENTRY],
            [
                "gemm_tiled",
                "ew_add_f32",
                "ew_relu_f32",
                "batch_scores",
                "batch_topk_partial"
            ]
        );
        assert_eq!(TOPK_SOURCE.matches("#define MAX_K 16").count(), 1);
        assert_eq!(MAX_K, 16);
    }
}

/// device に投入して待ち、出力を読む部分と、それを使う `#[ignore]` 付きの試験。
mod device {
    use std::sync::mpsc;
    use std::time::Duration;

    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::Device;
    use fandhe_silicon_core::execution::PipelineInput;
    use fandhe_silicon_core::parity::gemm_inputs::{GemmGateRow, GemmInputsF32, generate_f32};
    use fandhe_silicon_core::test_frame::{
        Declaration, Label, MachineCombination, RunResult, RunSetting, Subject, Verdict,
        judge_and_export,
    };

    use super::{
        ADD_ENTRY, ADD_SOURCE, GEMM_ENTRY, GEMM_SOURCE, RELU_ENTRY, RELU_SOURCE, SCORES_ENTRY,
        SCORES_SOURCE, TOPK_ENTRY, TOPK_SOURCE, elementwise_launch, gemm_launch,
    };
    use crate::backend_cuda::CudaDeviceProvider;
    use crate::dispatch_flow::{
        self, RunError, StageKernel, StageLaunch, run_gemm_add_relu, run_scores_topk,
    };
    use crate::dispatch_flow_cases::{
        BatchInputs, BatchOutputs, CaseError, FlowOutputs, INPUT_SEED, LARGE, Launch, SMALL, Scale,
        TOP_K, addend, batch_verdict, flow_reference, flow_verdict, generate_inputs,
        reference_scores, scores_launch, topk_launch,
    };

    /// 各試験の device の部分（device の作成から最後の比べまで）の上限。入力と CPU の参照はその前に作る。
    const LIMIT: Duration = Duration::from_secs(60);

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

    fn open_device() -> Result<Box<dyn Device>, RunError> {
        dispatch_flow::open_device::<CudaDeviceProvider>(BackendKind::Cuda)
    }

    /// 1 段の CUDA C のカーネルと起動の形を、共通の本体に渡す形にする。
    fn stage_kernel<'a>(source: &'a str, entry: &'a str, launch: &'a Launch) -> StageKernel<'a> {
        StageKernel {
            input: PipelineInput::CudaC {
                source,
                entry_point: entry,
            },
            launch: StageLaunch {
                layout: &launch.layout,
                constants: &launch.constants,
                groups: launch.groups,
                threads: launch.threads,
                threadgroup_memory: None,
            },
        }
    }

    /// GEMM→加算→Relu の 3 段を 1 回の投入で流す。確保の前に、第 2 項の長さと起動の形を確かめる。
    fn run_flow(
        device: &dyn Device,
        row: GemmGateRow,
        inputs: &GemmInputsF32,
        second: &[f32],
    ) -> Result<FlowOutputs, RunError> {
        if Some(second.len()) != row.m().checked_mul(row.n()) {
            return Err(RunError::check("add", CaseError::LengthMismatch));
        }
        let gemm =
            gemm_launch(row.m(), row.k(), row.n()).map_err(|e| RunError::check("gemm", e))?;
        let add = elementwise_launch(second.len(), 3).map_err(|e| RunError::check("add", e))?;
        let relu = elementwise_launch(second.len(), 2).map_err(|e| RunError::check("relu", e))?;
        let supply = [
            stage_kernel(GEMM_SOURCE, GEMM_ENTRY, &gemm),
            stage_kernel(ADD_SOURCE, ADD_ENTRY, &add),
            stage_kernel(RELU_SOURCE, RELU_ENTRY, &relu),
        ];
        run_gemm_add_relu(device, supply, inputs.a(), inputs.b(), second)
    }

    /// バッチの積和→部分 Top-k の 2 段を 1 回の投入で流す。確保の前に、規模を確かめる。
    fn run_batch(
        device: &dyn Device,
        scale: Scale,
        inputs: &BatchInputs,
    ) -> Result<BatchOutputs, RunError> {
        let scores = scores_launch(scale).map_err(|e| RunError::check("scores", e))?;
        let topk = topk_launch(scale, TOP_K).map_err(|e| RunError::check("topk", e))?;
        let score_len = scale
            .score_len()
            .map_err(|e| RunError::check("scores", e))?;
        let candidate_len = scale
            .candidate_len(TOP_K)
            .map_err(|e| RunError::check("topk", e))?;
        let supply = [
            stage_kernel(SCORES_SOURCE, SCORES_ENTRY, &scores),
            stage_kernel(TOPK_SOURCE, TOPK_ENTRY, &topk),
        ];
        run_scores_topk(
            device,
            supply,
            &inputs.queries,
            &inputs.docs,
            score_len,
            candidate_len,
        )
    }

    fn subject(test_id: &str, behavior: &str, thresholds: &[&str]) -> Subject {
        Subject::from_parts(test_id, &[behavior], thresholds).expect("subject")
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

    /// 1 つの形状の GEMM→加算→Relu を流し、3 段の出力がどれも CPU の参照と T-1 で一致するときだけ `Match`。
    /// 入力と参照は上限の外で作る。
    fn flow_case(test_id: &'static str, row: GemmGateRow) {
        let inputs = generate_f32(row).expect("inputs");
        let second = addend(row.m() * row.n()).expect("addend");
        let expected = flow_reference(inputs.a(), inputs.b(), row.m(), row.k(), row.n(), &second)
            .expect("reference");
        within(move || {
            judge(
                &subject(test_id, "ART-80", &["t-1"]),
                || match open_device().and_then(|d| run_flow(&*d, row, &inputs, &second)) {
                    Ok(out) => flow_verdict(row.name(), &expected, &out),
                    Err(e) => {
                        println!("{e}");
                        Verdict::Mismatch
                    }
                },
            );
        });
    }

    /// 1 つの規模のバッチの積和→部分 Top-k を流す。得点が CPU の参照と T-1 で一致し、候補の併合がクエリごとに
    /// 同じ GPU の得点の全量からの Top-k とビット同一（T-2）で、全クエリがそろうときだけ `Match`。
    /// 入力と参照は上限の外で作る。
    fn batch_case(test_id: &'static str, scale: Scale) {
        let inputs = generate_inputs(scale, INPUT_SEED).expect("inputs");
        let expected = reference_scores(scale, &inputs).expect("reference scores");
        within(move || {
            judge(
                &subject(test_id, "ART-80", &["t-1", "t-2"]),
                || match open_device().and_then(|d| run_batch(&*d, scale, &inputs)) {
                    Ok(out) => batch_verdict(scale, TOP_K, &expected, &out),
                    Err(e) => {
                        println!("{e}");
                        Verdict::Mismatch
                    }
                },
            );
        });
    }

    // ART-80
    /// 37×41×53 の GEMM→加算→Relu の 3 段が CPU の参照と一致する。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn cudac_gemm_add_relu_odd_matches_reference() {
        flow_case("cuda_cudac_flow_a_odd", GemmGateRow::Odd37x41x53);
    }

    // ART-80
    /// 512×512×512 の GEMM→加算→Relu の 3 段が CPU の参照と一致する。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn cudac_gemm_add_relu_sq512_matches_reference() {
        flow_case("cuda_cudac_flow_a_sq512", GemmGateRow::Sq512);
    }

    // ART-80
    /// 2048×2048×2048 の GEMM→加算→Relu の 3 段が CPU の参照と一致する。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn cudac_gemm_add_relu_sq2048_matches_reference() {
        flow_case("cuda_cudac_flow_a_sq2048", GemmGateRow::Sq2048);
    }

    // ART-80
    /// 文書 20000・次元 128・クエリ 64 の得点と部分 Top-k が参照と一致する。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn cudac_scores_and_topk_small_match_reference() {
        batch_case("cuda_cudac_flow_b_small", SMALL);
    }

    // ART-80
    /// 文書 100000・次元 128・クエリ 64 の得点と部分 Top-k が参照と一致する。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn cudac_scores_and_topk_large_match_reference() {
        batch_case("cuda_cudac_flow_b_large", LARGE);
    }
}
