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

const SMALL_ROWS: usize = 3;
const SMALL_DIM: usize = 8;

/// 3 行 8 次元の行列と、すべて 1.0 の列を返す。
fn small_input() -> (Vec<f32>, Vec<f32>) {
    let mut a = vec![0.0_f32; SMALL_ROWS * SMALL_DIM];
    a[..4].copy_from_slice(&[16_777_216.0, 1.0, 1.0, 1.0]);
    a[SMALL_DIM] = 16_777_218.0;
    a[2 * SMALL_DIM] = 33_554_432.0;
    (a, vec![1.0_f32; SMALL_DIM])
}

/// scalar 版の行列積で小さな入力のスコア列を作る。
fn small_scalar_scores(a: &[f32], b: &[f32]) -> Vec<f32> {
    let mut out = vec![0.0_f32; SMALL_ROWS];
    assert!(
        DefaultCpuOps
            .gemm_scalar(a, b, SMALL_ROWS, SMALL_DIM, 1, &mut out)
            .is_ok()
    );
    out
}

/// simd 版の行列積で小さな入力のスコア列を作る。
fn small_simd_scores(a: &[f32], b: &[f32]) -> Vec<f32> {
    let mut out = vec![0.0_f32; SMALL_ROWS];
    assert!(
        DefaultCpuOps
            .gemm_simd(a, b, SMALL_ROWS, SMALL_DIM, 1, &mut out)
            .is_ok()
    );
    out
}

/// 4 レーンの fma を積んで畳む順で小さな入力のスコア列を作る。
fn small_four_lane_scores(a: &[f32], b: &[f32]) -> Vec<f32> {
    a.chunks(SMALL_DIM)
        .map(|row| {
            let mut lane = [0.0_f32; 4];
            for p in (0..SMALL_DIM).step_by(4) {
                for (q, l) in lane.iter_mut().enumerate() {
                    *l = row[p + q].mul_add(b[p + q], *l);
                }
            }
            (lane[0] + lane[1]) + (lane[2] + lane[3])
        })
        .collect()
}

// CPU-17
/// 丸め差が境界の差に届く小さな入力で、k 固定のまま上位集合が変わることを確かめる（TASK-2454）。
#[test]
fn rounding_above_the_boundary_gap_changes_the_top_set_at_a_fixed_k() {
    let (a, b) = small_input();
    let scalar = small_scalar_scores(&a, &b);
    let lanes = small_four_lane_scores(&a, &b);
    let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    assert_eq!(
        bits(&scalar),
        bits(&[16_777_216.0, 16_777_218.0, 33_554_432.0])
    );
    assert_eq!(
        bits(&lanes),
        bits(&[16_777_218.0, 16_777_218.0, 33_554_432.0])
    );
    let differing: Vec<usize> = (0..SMALL_ROWS)
        .filter(|&i| scalar[i].to_bits() != lanes[i].to_bits())
        .collect();
    assert_eq!(differing, [0]);

    let simd = small_simd_scores(&a, &b);
    if !cfg!(all(target_arch = "wasm32", target_feature = "simd128")) {
        let expected = if cfg!(all(target_arch = "aarch64", target_feature = "neon")) {
            &lanes
        } else {
            &scalar
        };
        assert_eq!(bits(&simd), bits(expected));
    }

    let slots = |out: &[(u32, f32)]| out.iter().map(|(s, _)| *s).collect::<Vec<_>>();
    assert_eq!(slots(&top_k_with(Pick::Scalar, &scalar, 1)), [2]);
    assert_eq!(slots(&top_k_with(Pick::Scalar, &lanes, 1)), [2]);
    let by_scalar = top_k_with(Pick::Scalar, &scalar, 2);
    let by_lanes = top_k_with(Pick::Scalar, &lanes, 2);
    assert_eq!(slots(&by_scalar), [2, 1]);
    assert_eq!(slots(&by_lanes), [2, 0]);
    let set = |out: &[(u32, f32)]| {
        slots(out)
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(
        set(&by_scalar)
            .symmetric_difference(&set(&by_lanes))
            .count(),
        2
    );

    let boundary = top_k_with(Pick::Scalar, &scalar, 3);
    let gap = boundary[1].1 - boundary[2].1;
    let max_diff = scalar
        .iter()
        .zip(&lanes)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0_f32, f32::max);
    assert_eq!(gap.to_bits(), 2.0_f32.to_bits());
    assert_eq!(max_diff.to_bits(), 2.0_f32.to_bits());
    assert!(gap <= max_diff);

    for scores in [&scalar, &lanes] {
        for k in [1_usize, 2] {
            let x = top_k_with(Pick::Scalar, scores, k);
            let y = top_k_with(Pick::Simd, scores, k);
            assert_eq!(bits_of(&x), bits_of(&y));
            let reference = reference_topk_f32(scores, k).unwrap();
            for out in [&x, &y] {
                assert!(
                    compare_topk(&reference, &to_entries(out))
                        .unwrap()
                        .is_match()
                );
            }
        }
    }
}
