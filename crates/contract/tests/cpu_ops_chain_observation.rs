//! GEMM の出力のスコア列を部分 Top-k へ渡す連鎖について、scalar 版のスコアと 4 レーンの和の順の
//! スコアの 2 通りに部分 Top-k をかけた結果を、3 つの指標で比べる外の試験（TASK-998 のポインタ）。
//! feature `cpu-ops` と `test-support` が有効な組でだけ走る。入力は固定の seed から決定的に作る。

use std::collections::BTreeSet;

use fandhe_silicon_contract::cpu_ops::{CpuOps, DefaultCpuOps};
use fandhe_silicon_core::parity::gemm_inputs::{GEMM_INPUT_SEED, GemmGateRow, SplitMix64};
use fandhe_silicon_core::parity::tolerance::{T1, compare_f32};
use fandhe_silicon_core::parity::topk::{TopKEntry, compare_topk, reference_topk_f32};

const N: usize = 20_000;
const DIM: usize = 128;
const K: usize = 64;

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

fn top_k(scores: &[f32]) -> Vec<(u32, f32)> {
    let mut out = vec![(7u32, 7.0f32); K];
    let r = DefaultCpuOps.topk_partial_scalar(scores, K, &mut out);
    assert!(r.is_ok());
    out
}

fn to_entries(out: &[(u32, f32)]) -> Vec<TopKEntry> {
    out.iter().map(|(s, v)| TopKEntry::new(*s, *v)).collect()
}

/// 位置ごとのスロットの一致の件数・スロットの集合の対称差の件数・スコアのビット列の一致の件数。
fn three_indices(a: &[(u32, f32)], b: &[(u32, f32)]) -> (usize, usize, usize) {
    let slots = a.iter().zip(b).filter(|(x, y)| x.0 == y.0).count();
    let set_a: BTreeSet<u32> = a.iter().map(|e| e.0).collect();
    let set_b: BTreeSet<u32> = b.iter().map(|e| e.0).collect();
    let diff = set_a.symmetric_difference(&set_b).count();
    let bits = a
        .iter()
        .zip(b)
        .filter(|(x, y)| x.1.to_bits() == y.1.to_bits())
        .count();
    (slots, diff, bits)
}

fn max_abs_diff(a: &[f32], b: &[f32]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0_f32, f32::max)
}

// PARITY-24
/// 連鎖の入力の長さと有限性、読み始めの位置を確かめる（TASK-998）。
#[test]
fn chain_input_has_the_recorded_shape() {
    let (matrix, query) = chain_input();
    assert_eq!(query.len(), 128);
    assert_eq!(matrix.len(), 2_560_000);
    assert!(query.iter().chain(&matrix).all(|x| x.is_finite()));
    assert_eq!(start(), 143_398);
}

// PARITY-24
/// 4 レーンのスコアが scalar 版と丸め差だけ違うこと、`gemm_simd` が neon 有効の aarch64 では
/// 4 レーンの参照と、wasm32 の simd128 を除くそれ以外のビルドでは scalar 版とビットまで一致することを確かめる（TASK-998）。
#[test]
fn four_lane_scores_differ_from_scalar_scores_by_rounding() {
    let (matrix, query) = chain_input();
    let scalar = scalar_scores(&matrix, &query);
    let lanes = four_lane_scores(&matrix, &query);
    let c = compare_f32(&scalar, &lanes, T1).unwrap();
    assert_eq!(c.compared(), 20_000);
    assert!(c.is_match());
    assert!(
        scalar
            .iter()
            .zip(&lanes)
            .any(|(a, b)| a.to_bits() != b.to_bits())
    );
    assert_eq!(max_abs_diff(&scalar, &lanes), 5.722046e-6_f32);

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
}

// PARITY-24
/// k=64 の 2 つの結果の 3 指標と、同じスコア列に対する CPU 参照との一致を確かめる（TASK-998）。
#[test]
fn chain_three_indices_at_k64() {
    let (matrix, query) = chain_input();
    let scalar = scalar_scores(&matrix, &query);
    let lanes = four_lane_scores(&matrix, &query);
    let top_scalar = top_k(&scalar);
    let top_lanes = top_k(&lanes);
    assert_eq!(three_indices(&top_scalar, &top_lanes), (64, 0, 11));

    for (scores, out) in [(&scalar, &top_scalar), (&lanes, &top_lanes)] {
        let reference = reference_topk_f32(scores, K).unwrap();
        assert!(
            compare_topk(&reference, &to_entries(out))
                .unwrap()
                .is_match()
        );
    }

    let mut sorted = scalar.clone();
    sorted.sort_by(|a, b| b.total_cmp(a));
    let gap = sorted[K - 1] - sorted[K];
    assert!(gap > 1000.0 * max_abs_diff(&scalar, &lanes));
}

// PARITY-24
/// 3 指標の補助の関数が、入れ替えとスロットの置き換えを数えることを確かめる（TASK-998）。
#[test]
fn three_indices_detect_a_swap_and_a_replacement() {
    let (matrix, query) = chain_input();
    let base = top_k(&scalar_scores(&matrix, &query));
    assert_eq!(three_indices(&base, &base), (64, 0, 64));

    let mut swapped = base.clone();
    swapped.swap(0, 1);
    let (slots, diff, _) = three_indices(&base, &swapped);
    assert_eq!((slots, diff), (62, 0));

    let mut replaced = base.clone();
    replaced[K - 1].0 = u32::MAX;
    assert_eq!(three_indices(&base, &replaced).1, 2);
}
