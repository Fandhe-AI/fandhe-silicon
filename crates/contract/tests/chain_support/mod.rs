//! 連鎖の試験（`cpu_ops_chain_*`）が共有する入力の生成とスコア列の計算。
//! `mod chain_support;` で取り込む。試験ごとに使わない関数があるので dead_code を許す。

#![allow(dead_code)]

use fandhe_silicon_contract::cpu_ops::{CpuOps, DefaultCpuOps};
use fandhe_silicon_core::parity::gemm_inputs::{GEMM_INPUT_SEED, GemmGateRow, SplitMix64};
use fandhe_silicon_core::parity::topk::TopKEntry;

pub const N: usize = 20_000;
pub const DIM: usize = 128;

/// 乱数列の読み始めの位置。37x41x53 の行の B の直後。
pub fn start() -> u64 {
    let row = GemmGateRow::Odd37x41x53;
    row.b_offset() + u64::try_from(row.b_len().unwrap()).unwrap()
}

/// matrix（N x DIM 件、行優先）と query（DIM 件）を返す。
pub fn chain_input() -> (Vec<f32>, Vec<f32>) {
    assert_eq!(start(), 143_398);
    let mut rng = SplitMix64::new(GEMM_INPUT_SEED);
    rng.skip(start());
    let query: Vec<f32> = (0..DIM).map(|_| rng.next_signed_unit_f32()).collect();
    let matrix: Vec<f32> = (0..N * DIM).map(|_| rng.next_signed_unit_f32()).collect();
    (matrix, query)
}

/// 4 レーンに fma で積み、`(l0 + l1) + (l2 + l3)` で畳む参照。`DIM` は 4 の倍数。
pub fn four_lane_scores(matrix: &[f32], query: &[f32]) -> Vec<f32> {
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

pub fn scalar_scores(matrix: &[f32], query: &[f32]) -> Vec<f32> {
    let mut out = vec![0.0_f32; N];
    let r = DefaultCpuOps.gemm_scalar(matrix, query, N, DIM, 1, &mut out);
    assert!(r.is_ok());
    out
}

pub fn simd_scores(matrix: &[f32], query: &[f32]) -> Vec<f32> {
    let mut out = vec![0.0_f32; N];
    let r = DefaultCpuOps.gemm_simd(matrix, query, N, DIM, 1, &mut out);
    assert!(r.is_ok());
    out
}

pub fn to_entries(out: &[(u32, f32)]) -> Vec<TopKEntry> {
    out.iter().map(|(s, v)| TopKEntry::new(*s, *v)).collect()
}
