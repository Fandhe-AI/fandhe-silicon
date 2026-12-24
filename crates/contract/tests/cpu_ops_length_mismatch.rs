//! `cpu_ops` の行列積と要素ごと演算が、長さの合わない入力をどの版でも同じ値で拒み、`out` に
//! 何も書かないことを、寸法と長さの組を総当たりにして確かめる（TASK-2460 のポインタ）。
//! 公開のパスだけを使う。device には触らない。

use fandhe_silicon_contract::cpu_ops::{
    CpuOps, DefaultCpuOps, ReferenceCpuOps, UnaryElementwiseOp,
};
use fandhe_silicon_core::error::ContractError;

/// `out` を埋める語。計算の結果に現れない NaN のビット列を使う。
const FILL: u32 = 0x7fc0_dead;

/// 入力の要素の値。書き込みがあれば `FILL` と違う語になる。
const INPUT: f32 = 1.5;

fn filled(len: usize) -> Vec<f32> {
    vec![f32::from_bits(FILL); len]
}

fn untouched(out: &[f32]) -> bool {
    out.iter().all(|v| v.to_bits() == FILL)
}

/// 4 つの行列積（2 つの型 × 2 つの版）を同じ入力で呼び、戻り値の列を返す。`out` が変わったら落とす。
fn gemm_results(
    (al, bl, ol): (usize, usize, usize),
    (m, k, n): (usize, usize, usize),
) -> [Result<(), ContractError>; 4] {
    let (a, b) = (vec![INPUT; al], vec![INPUT; bl]);
    type Gemm = fn(&[f32], &[f32], usize, usize, usize, &mut [f32]) -> Result<(), ContractError>;
    let versions: [Gemm; 4] = [
        |a, b, m, k, n, o| DefaultCpuOps.gemm_scalar(a, b, m, k, n, o),
        |a, b, m, k, n, o| DefaultCpuOps.gemm_simd(a, b, m, k, n, o),
        |a, b, m, k, n, o| ReferenceCpuOps.gemm_scalar(a, b, m, k, n, o),
        |a, b, m, k, n, o| ReferenceCpuOps.gemm_simd(a, b, m, k, n, o),
    ];
    versions.map(|run| {
        let mut out = filled(ol);
        let result = run(&a, &b, m, k, n, &mut out);
        if result.is_err() {
            assert!(untouched(&out), "lens=({al},{bl},{ol}) dims=({m},{k},{n})");
        }
        result
    })
}

/// `gemm_results` の要素ごと演算の形。
fn elementwise_results(
    op: UnaryElementwiseOp,
    al: usize,
    ol: usize,
) -> [Result<(), ContractError>; 4] {
    let a = vec![INPUT; al];
    type Elementwise = fn(UnaryElementwiseOp, &[f32], &mut [f32]) -> Result<(), ContractError>;
    let versions: [Elementwise; 4] = [
        |op, a, o| DefaultCpuOps.elementwise_scalar(op, a, o),
        |op, a, o| DefaultCpuOps.elementwise_simd(op, a, o),
        |op, a, o| ReferenceCpuOps.elementwise_scalar(op, a, o),
        |op, a, o| ReferenceCpuOps.elementwise_simd(op, a, o),
    ];
    versions.map(|run| {
        let mut out = filled(ol);
        let result = run(op, &a, &mut out);
        if result.is_err() {
            assert!(untouched(&out), "op={op:?} a={al} out={ol}");
        }
        result
    })
}

/// 4 つの戻り値が同じ `InvalidArgument` であることを確かめる。
fn assert_same_rejection(results: &[Result<(), ContractError>; 4], label: &str) {
    assert!(
        matches!(results[0], Err(ContractError::InvalidArgument(_))),
        "{label}: {results:?}"
    );
    assert!(
        results.iter().all(|r| *r == results[0]),
        "{label}: {results:?}"
    );
}

/// `len` と、短い・長い・空・4 レーンの 1 つ分だけ違う長さ。
fn lengths_around(len: usize) -> Vec<usize> {
    let mut lens = vec![
        len,
        0,
        len.saturating_sub(4),
        len.saturating_sub(1),
        len + 1,
        len + 4,
    ];
    lens.sort_unstable();
    lens.dedup();
    lens
}

// TASK-2460 のポインタ。
#[test]
fn gemm_accepts_only_the_exact_lengths() {
    let dims = [0, 1, 3, 4, 5, 9];
    let (mut accepted, mut rejected) = (0_usize, 0_usize);
    for m in dims {
        for k in dims {
            for n in dims {
                for al in lengths_around(m * k) {
                    for bl in lengths_around(k * n) {
                        for ol in lengths_around(m * n) {
                            let results = gemm_results((al, bl, ol), (m, k, n));
                            let label = format!("lens=({al},{bl},{ol}) dims=({m},{k},{n})");
                            if (al, bl, ol) == (m * k, k * n, m * n) {
                                assert!(results.iter().all(Result::is_ok), "{label}");
                                accepted += 1;
                            } else {
                                assert_same_rejection(&results, &label);
                                rejected += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(accepted, dims.len().pow(3));
    assert!(rejected > accepted);
}

// TASK-2460 のポインタ。
#[test]
fn gemm_rejects_overflowing_dimensions() {
    let half = 1_usize << (usize::BITS - 1);
    for (dims, lens) in [
        // 一周した積（0）が渡した長さと一致する入力。
        ((half, 2, 2), (0, 4, 0)),
        ((2, half, 2), (0, 0, 4)),
        ((2, 2, half), (4, 0, 0)),
        // 積の 1 つだけがあふれ、ほかの 2 つは 0 になる入力。
        ((0, half, 2), (0, 0, 0)),
        ((half, 0, 2), (0, 0, 0)),
        ((half, 2, 0), (0, 0, 0)),
        ((usize::MAX, usize::MAX, usize::MAX), (1, 1, 1)),
    ] {
        assert_same_rejection(&gemm_results(lens, dims), &format!("{lens:?} {dims:?}"));
    }
}

// TASK-2460 のポインタ。
#[test]
fn elementwise_accepts_only_equal_lengths() {
    let ops = [
        UnaryElementwiseOp::Relu,
        UnaryElementwiseOp::AddScalar(2.0),
        UnaryElementwiseOp::AddScalar(f32::NAN),
    ];
    for op in ops {
        for al in 0..=17 {
            for ol in 0..=17 {
                let results = elementwise_results(op, al, ol);
                let label = format!("op={op:?} a={al} out={ol}");
                if al == ol {
                    assert!(results.iter().all(Result::is_ok), "{label}");
                } else {
                    assert_same_rejection(&results, &label);
                }
            }
        }
    }
}

// TASK-2460 のポインタ。
#[test]
fn a_rejected_call_does_not_affect_the_next_call() {
    let a = [1.0_f32, 2.0, 3.0, 4.0, 5.0, 6.0];
    let mut out = filled(4);
    assert!(DefaultCpuOps.gemm_simd(&a, &a, 2, 3, 3, &mut out).is_err());
    assert!(untouched(&out));
    DefaultCpuOps.gemm_simd(&a, &a, 2, 3, 2, &mut out).unwrap();
    assert_eq!(out, [22.0, 28.0, 49.0, 64.0]);

    let mut short = filled(5);
    assert!(
        DefaultCpuOps
            .elementwise_simd(UnaryElementwiseOp::AddScalar(1.0), &a, &mut short)
            .is_err()
    );
    assert!(untouched(&short));
    let mut out = filled(6);
    DefaultCpuOps
        .elementwise_simd(UnaryElementwiseOp::AddScalar(1.0), &a, &mut out)
        .unwrap();
    assert_eq!(out, [2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
}
