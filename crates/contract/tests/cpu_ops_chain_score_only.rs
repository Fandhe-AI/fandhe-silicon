//! GEMM の出力のスコア列を部分 Top-k へ渡す連鎖の結果が、渡されたスコア列のビット列だけで
//! 決まることを確かめる外の試験（TASK-2454 のポインタ）。
//! feature `cpu-ops` と `test-support` が有効な組でだけ走る。入力は固定の seed から決定的に作る。

mod chain_support;

use chain_support::{chain_input, four_lane_scores, scalar_scores, simd_scores, to_entries};
use fandhe_silicon_contract::cpu_ops::{CpuOps, DefaultCpuOps};
use fandhe_silicon_core::parity::topk::{compare_topk, reference_topk_f32};

const KS: [usize; 3] = [1, 64, 1000];

/// 部分 Top-k の呼び出し先。
#[derive(Clone, Copy)]
enum Pick {
    Scalar,
    Simd,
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

// CPU-17
/// 結果が渡されたスコア列のビット列だけで決まり、CPU 参照と一致することを確かめる（TASK-2454）。
#[test]
fn chain_result_is_a_function_of_the_score_bits() {
    let (matrix, query) = chain_input();
    let scalar = scalar_scores(&matrix, &query);
    let lanes = four_lane_scores(&matrix, &query);
    for scores in [&scalar, &lanes] {
        for k in KS {
            let by_scalar = top_k_with(Pick::Scalar, scores, k);
            let by_simd = top_k_with(Pick::Simd, scores, k);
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
    // wasm32 の simd128 版は別の和の順なので、ここではビット一致を確かめない。
    if cfg!(all(target_arch = "wasm32", target_feature = "simd128")) {
        return;
    }
    let (matrix, query) = chain_input();
    let simd = simd_scores(&matrix, &query);
    // neon が有効な aarch64 では 4 レーンの畳み方と一致する。それ以外のビルドでは
    // `DefaultCpuOps::gemm_simd` が scalar 版と同じ計算をする（`cpu_ops.rs` の `gemm_simd_impl`）。
    let expected = if cfg!(all(target_arch = "aarch64", target_feature = "neon")) {
        four_lane_scores(&matrix, &query)
    } else {
        scalar_scores(&matrix, &query)
    };
    let expected = &expected;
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
