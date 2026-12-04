//! バッチの積和と部分 Top-k の device の要る試験と、その純粋な部品（TASK-485 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。クエリ×文書の内積（得点）を 1 段目、
//! クエリごとの部分 Top-k を 2 段目として Metal の device に投入し、CPU の参照と比べる。
//! カーネルはこのファイルの文字列の定数で、`Msl` として作る。入力の生成・得点の参照・起動の形・
//! 候補の併合・判定は `dispatch_flow_cases` にある。device の部分は macOS で `native-blocking-wait` を
//! 有効にしたビルドの `device` module にあり、`#[ignore]` 付きで専用の実機の回でだけ流す。
//! エラーは固定の英語の文言で、値を含めない。

#[cfg(not(target_arch = "wasm32"))]
use crate::dispatch_call_probe::ExpectedDispatch;
#[cfg(not(target_arch = "wasm32"))]
use crate::dispatch_flow_cases::{CaseError, Scale, scores_launch, topk_launch};

/// 得点の段の入口名。
const SCORES_ENTRY: &str = "scores_f32";
/// 部分 Top-k の段の入口名。
const TOPK_ENTRY: &str = "topk_partial_f32";

/// 得点と部分 Top-k の 2 段が `dispatch_ex` に渡す束縛の数と定数。
#[cfg(not(target_arch = "wasm32"))]
fn batch_dispatches(scale: Scale, k: usize) -> Result<Vec<ExpectedDispatch>, CaseError> {
    Ok(vec![
        ExpectedDispatch {
            bindings: 3,
            constants: scores_launch(scale)?.constants,
        },
        ExpectedDispatch {
            bindings: 3,
            constants: topk_launch(scale, k)?.constants,
        },
    ])
}

/// 2 つの段のカーネル（Metal Shading Language）。
///
/// 得点: 1 スレッドが（クエリ, 文書）の内積を `fma` で次元の昇順に積む。
/// 部分 Top-k: threadgroup 1 つがクエリ 1 つ。スレッド `t` は文書 `t, t+256, …` を見て、
/// 値の大きい順（同じ値は先に見た小さい番号を前）の局所の上位 `k` 件を自分の枠に書く。
/// 埋まらない枠の番兵は、値の比べを使わずビット列で書く。
const MSL_SOURCE: &str = r#"
#include <metal_stdlib>
using namespace metal;

#define MAX_K 16

struct ScoreParams {
    uint n_docs;
    uint dim;
    uint n_queries;
};

struct TopkParams {
    uint n_docs;
    uint k;
};

kernel void scores_f32(
    device const float* queries [[buffer(0)]],
    device const float* docs [[buffer(1)]],
    device float* scores [[buffer(2)]],
    constant ScoreParams& p [[buffer(3)]],
    uint2 gid [[thread_position_in_grid]])
{
    uint doc = gid.x;
    uint q = gid.y;
    if (doc >= p.n_docs || q >= p.n_queries) {
        return;
    }
    float acc = 0.0f;
    for (uint d = 0; d < p.dim; ++d) {
        acc = fma(queries[q * p.dim + d], docs[doc * p.dim + d], acc);
    }
    scores[q * p.n_docs + doc] = acc;
}

kernel void topk_partial_f32(
    device const float* scores [[buffer(0)]],
    device float* cand_vals [[buffer(1)]],
    device uint* cand_idx [[buffer(2)]],
    constant TopkParams& p [[buffer(3)]],
    uint q [[threadgroup_position_in_grid]],
    uint t [[thread_position_in_threadgroup]])
{
    float vals[MAX_K];
    uint idxs[MAX_K];
    uint k = min(p.k, (uint)MAX_K);
    uint count = 0;
    device const float* row = scores + q * p.n_docs;
    for (uint doc = t; doc < p.n_docs; doc += 256) {
        float v = row[doc];
        uint pos = count;
        if (count == k) {
            if (!(v > vals[k - 1])) {
                continue;
            }
            pos = k - 1;
        } else {
            count += 1;
        }
        while (pos > 0 && v > vals[pos - 1]) {
            vals[pos] = vals[pos - 1];
            idxs[pos] = idxs[pos - 1];
            pos -= 1;
        }
        vals[pos] = v;
        idxs[pos] = doc;
    }
    uint base = (q * 256 + t) * p.k;
    for (uint j = 0; j < p.k; ++j) {
        if (j < count) {
            cand_vals[base + j] = vals[j];
            cand_idx[base + j] = idxs[j];
        } else {
            cand_vals[base + j] = as_type<float>(0xFF800000u);
            cand_idx[base + j] = 0xFFFFFFFFu;
        }
    }
}
"#;

/// device に投入して待ち、出力を読む部分と、それを使う `#[ignore]` 付きの試験。
#[cfg(all(target_os = "macos", feature = "native-blocking-wait"))]
mod device {
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::Device;
    use fandhe_silicon_core::execution::PipelineInput;
    use fandhe_silicon_core::test_frame::{
        Declaration, Label, MachineCombination, RunResult, RunSetting, Subject, Verdict,
        judge_and_export,
    };

    use super::{MSL_SOURCE, SCORES_ENTRY, TOPK_ENTRY, batch_dispatches};
    use crate::backend_metal::MetalDeviceProvider;
    use crate::dispatch_call_probe::CallProbe;
    use crate::dispatch_flow::{
        self, BATCH_SHARED_BUFFERS, RunError, StageKernel, StageLaunch, error_kind, run_scores_topk,
    };
    use crate::dispatch_flow_cases::{
        BatchInputs, BatchOutputs, INPUT_SEED, LARGE, Launch, SMALL, Scale, TOP_K, batch_verdict,
        generate_inputs, reference_scores, scores_launch, topk_launch,
    };

    fn open_device() -> Result<Box<dyn Device>, RunError> {
        dispatch_flow::open_device::<MetalDeviceProvider>(BackendKind::Metal)
    }

    /// 1 段の入口名と起動の形を、共通の本体に渡す形にする。
    fn stage_kernel<'a>(entry: &'a str, launch: &'a Launch) -> StageKernel<'a> {
        StageKernel {
            input: PipelineInput::Msl {
                source: MSL_SOURCE,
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

    /// 2 段を 1 回の投入で流す。確保の前に、規模と `k` を確かめる。
    fn run_batch(
        device: &dyn Device,
        scale: Scale,
        k: usize,
        inputs: &BatchInputs,
    ) -> Result<BatchOutputs, RunError> {
        let scores = scores_launch(scale).map_err(|e| RunError::check("scores", e))?;
        let topk = topk_launch(scale, k).map_err(|e| RunError::check("topk", e))?;
        let score_len = scale
            .score_len()
            .map_err(|e| RunError::check("scores", e))?;
        let candidate_len = scale
            .candidate_len(k)
            .map_err(|e| RunError::check("topk", e))?;
        let supply = [
            stage_kernel(SCORES_ENTRY, &scores),
            stage_kernel(TOPK_ENTRY, &topk),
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

    fn subject(test_id: &str, behavior: &str) -> Subject {
        Subject::from_parts(test_id, &[behavior], &["t-1", "t-2"]).expect("subject")
    }

    /// 試験の枠で判定して書き出し、OK でなければ失敗にする。
    fn judge(subject: &Subject, body: impl FnOnce() -> Verdict) {
        let declaration =
            Declaration::from_parts(&[MachineCombination::MetalMacMini], &[]).expect("declaration");
        let setting = RunSetting::from_env();
        let outcome = judge_and_export(subject, &declaration, &setting, |_| {
            RunResult::Verdict(body())
        })
        .expect("export failed");
        assert_eq!(outcome.label(), &Label::Ok);
    }

    /// 1 つの規模を流して、得点と全クエリの部分 Top-k が CPU の参照と一致したときだけ `Match`。
    fn batch_case(test_id: &str, behavior: &str, scale: Scale) {
        let k = TOP_K;
        let inputs = generate_inputs(scale, INPUT_SEED).expect("inputs");
        let expected_scores = reference_scores(scale, &inputs).expect("reference scores");
        judge(&subject(test_id, behavior), || {
            let device = match open_device() {
                Ok(d) => d,
                Err(e) => {
                    println!("{e}");
                    return Verdict::Mismatch;
                }
            };
            run_and_judge(&*device, scale, k, &inputs, &expected_scores)
        });
    }

    /// 2 段を流し、得点と全クエリの部分 Top-k が CPU の参照と一致したときだけ `Match`。
    fn run_and_judge(
        device: &dyn Device,
        scale: Scale,
        k: usize,
        inputs: &BatchInputs,
        expected_scores: &[f32],
    ) -> Verdict {
        match run_batch(device, scale, k, inputs) {
            Ok(out) => batch_verdict(scale, k, expected_scores, &out),
            Err(e) => {
                println!("{e}");
                Verdict::Mismatch
            }
        }
    }

    /// 2 段の出力に加えて、段ごとの束縛・定数と、確保が 2 段の入力と出力のバッファだけであることを照らす。
    fn batch_calls_case(test_id: &str, behavior: &str, scale: Scale) {
        let k = TOP_K;
        let inputs = generate_inputs(scale, INPUT_SEED).expect("inputs");
        let expected_scores = reference_scores(scale, &inputs).expect("reference scores");
        let want = batch_dispatches(scale, k).expect("dispatches");
        judge(&subject(test_id, behavior), || {
            let device = match open_device() {
                Ok(d) => d,
                Err(e) => {
                    println!("{e}");
                    return Verdict::Mismatch;
                }
            };
            let probe = match CallProbe::open(device) {
                Ok(probe) => probe,
                Err(e) => {
                    println!("opening allocation failed: kind={}", error_kind(&e));
                    return Verdict::Mismatch;
                }
            };
            let output = run_and_judge(&probe, scale, k, &inputs, &expected_scores);
            probe.finish(output, BATCH_SHARED_BUFFERS, &want)
        });
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn scores_and_topk_small_match_reference() {
        // 項目 ID のポインタ: ART-79
        batch_case("batch_topk_small", "ART-79", SMALL);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn scores_and_topk_large_match_reference() {
        batch_case("batch_topk_large", "ART-79", LARGE);
    }

    mod bindings {
        use super::*;

        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn batch_small_passes_one_constant_per_stage_without_allocating() {
            // 項目 ID のポインタ: BIND-4
            batch_calls_case("batch_calls_small", "BIND-4", SMALL);
        }

        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn batch_large_passes_one_constant_per_stage_without_allocating() {
            // 項目 ID のポインタ: BIND-4
            batch_calls_case("batch_calls_large", "BIND-4", LARGE);
        }
    }
}

#[cfg(test)]
mod pure_tests {
    use super::*;
    use crate::dispatch_flow_cases::MAX_K;

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn batch_dispatches_pass_three_buffers_and_one_constant_per_stage() {
        use crate::dispatch_flow_cases::{LARGE, SMALL, TOP_K, u32_ne_bytes};

        let d = batch_dispatches(LARGE, TOP_K).expect("dispatches");
        assert_eq!(
            d,
            vec![
                ExpectedDispatch {
                    bindings: 3,
                    constants: vec![(3, u32_ne_bytes(&[100_000, 128, 64]))],
                },
                ExpectedDispatch {
                    bindings: 3,
                    constants: vec![(3, u32_ne_bytes(&[100_000, 10]))],
                },
            ]
        );
        assert_eq!(batch_dispatches(SMALL, 0), Err(CaseError::InvalidK));
    }

    #[test]
    fn msl_source_defines_both_entries() {
        for entry in [SCORES_ENTRY, TOPK_ENTRY] {
            assert!(
                MSL_SOURCE.contains(&format!("kernel void {entry}(")),
                "{entry}"
            );
        }
        assert!(MSL_SOURCE.contains(&format!("#define MAX_K {MAX_K}")));
    }
}
