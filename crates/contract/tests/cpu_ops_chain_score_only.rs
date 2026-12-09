//! GEMM の出力のスコア列を部分 Top-k へ渡す連鎖の結果が、渡されたスコア列のビット列だけで
//! 決まることを確かめる外の試験（TASK-2454 のポインタ）。
//! feature `cpu-ops` と `test-support` が有効な組でだけ走る。入力は固定の seed から決定的に作る。

use fandhe_silicon_contract::cpu_ops::{CpuOps, DefaultCpuOps};
use fandhe_silicon_core::parity::gemm_inputs::{GEMM_INPUT_SEED, GemmGateRow, SplitMix64};
use fandhe_silicon_core::parity::topk::{TopKEntry, compare_topk, reference_topk_f32};

const N: usize = 20_000;
const DIM: usize = 128;
const KS: [usize; 3] = [1, 64, 1000];

/// 部分 Top-k の呼び出し先。
#[derive(Clone, Copy)]
enum Pick {
    Scalar,
    Simd,
}

/// 乱数列の読み始めの位置。37x41x53 の行の B の直後。
fn start() -> u64 {
    let row = GemmGateRow::Odd37x41x53;
    row.b_offset() + u64::try_from(row.b_len().unwrap()).unwrap()
}

/// matrix（N x DIM 件、行優先）と query（DIM 件）を返す。
fn chain_input() -> (Vec<f32>, Vec<f32>) {
    assert_eq!(start(), 143_398);
    let mut rng = SplitMix64::new(GEMM_INPUT_SEED);
    rng.skip(start());
    let query: Vec<f32> = (0..DIM).map(|_| rng.next_signed_unit_f32()).collect();
    let matrix: Vec<f32> = (0..N * DIM).map(|_| rng.next_signed_unit_f32()).collect();
    (matrix, query)
}

/// 4 レーンに fma で積み、`(l0 + l1) + (l2 + l3)` で畳む参照。`DIM` は 4 の倍数。
fn four_lane_scores(matrix: &[f32], query: &[f32]) -> Vec<f32> {
    matrix
        .as_chunks::<DIM>()
        .0
        .iter()
        .map(|row| {
            let mut lane = [0.0_f32; 4];
            for p in (0..DIM).step_by(4) {
                for (q, acc) in lane.iter_mut().enumerate() {
                    *acc = row[p + q].mul_add(query[p + q], *acc);
                }
            }
            (lane[0] + lane[1]) + (lane[2] + lane[3])
        })
        .collect()
}

fn scalar_scores(matrix: &[f32], query: &[f32]) -> Vec<f32> {
    let mut out = vec![0.0_f32; N];
    let r = DefaultCpuOps.gemm_scalar(matrix, query, N, DIM, 1, &mut out);
    assert!(r.is_ok());
    out
}

fn simd_scores(matrix: &[f32], query: &[f32]) -> Vec<f32> {
    let mut out = vec![0.0_f32; N];
    let r = DefaultCpuOps.gemm_simd(matrix, query, N, DIM, 1, &mut out);
    assert!(r.is_ok());
    out
}

/// 選んだ呼び出し先で上位 `k` 件を求める。
fn top_k_with(pick: Pick, scores: &[f32], k: usize) -> Vec<(u32, f32)> {
    let mut out = vec![(7u32, 7.0f32); k];
    let r = match pick {
        Pick::Scalar => DefaultCpuOps.topk_partial_scalar(scores, k, &mut out),
        Pick::Simd => DefaultCpuOps.topk_partial_simd(scores, k, &mut out),
    };
    assert!(r.is_ok());
    out
}

/// スロットとスコアのビット列の組。
fn bits_of(out: &[(u32, f32)]) -> Vec<(u32, u32)> {
    out.iter().map(|(s, v)| (*s, v.to_bits())).collect()
}

fn to_entries(out: &[(u32, f32)]) -> Vec<TopKEntry> {
    out.iter().map(|(s, v)| TopKEntry::new(*s, *v)).collect()
}

// CPU-17
/// 結果が渡されたスコア列のビット列だけで決まり、CPU 参照と一致することを確かめる（TASK-2454）。
#[test]
fn chain_result_is_a_function_of_the_score_bits() {
    let (matrix, query) = chain_input();
    let scalar = scalar_scores(&matrix, &query);
    let lanes = four_lane_scores(&matrix, &query);
    for scores in [&scalar, &lanes] {
        let copy: Vec<f32> = scores.iter().map(|x| f32::from_bits(x.to_bits())).collect();
        for k in KS {
            let by_scalar = top_k_with(Pick::Scalar, scores, k);
            let by_simd = top_k_with(Pick::Simd, scores, k);
            assert_eq!(
                bits_of(&top_k_with(Pick::Scalar, &copy, k)),
                bits_of(&by_scalar)
            );
            assert_eq!(bits_of(&by_scalar), bits_of(&by_simd));
            let reference = reference_topk_f32(scores, k).unwrap();
            for out in [&by_scalar, &by_simd] {
                assert!(
                    compare_topk(&reference, &to_entries(out))
                        .unwrap()
                        .is_match()
                );
            }
        }
    }
}

// CPU-17
/// ビットまで同じスコア列なら、作った経路が違っても部分 Top-k の結果が同じことを確かめる（TASK-2454）。
#[test]
fn scores_with_identical_bits_from_different_routes_give_identical_results() {
    let (matrix, query) = chain_input();
    let scalar = scalar_scores(&matrix, &query);
    let lanes = four_lane_scores(&matrix, &query);
    // wasm32 の simd128 版は別の和の順なので、ここではビット一致を確かめない。
    if cfg!(all(target_arch = "wasm32", target_feature = "simd128")) {
        return;
    }
    let simd = simd_scores(&matrix, &query);
    let expected = if cfg!(all(target_arch = "aarch64", target_feature = "neon")) {
        &lanes
    } else {
        &scalar
    };
    assert!(
        simd.iter()
            .zip(expected)
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
    for k in KS {
        let from_simd = top_k_with(Pick::Scalar, &simd, k);
        let from_expected = top_k_with(Pick::Scalar, expected, k);
        assert_eq!(bits_of(&from_simd), bits_of(&from_expected));
    }
}
