//! 長さの平方根に比例する許容の比べと、参照 3 本の走査の確認（spec TASK-88 のポインタのみ）。
//! feature `test-support` の裏にだけ存在する検証用の道具を対象にする。

use fandhe_silicon_core::parity::binary16::{round_slice_to_binary16, widen_binary16_slice};
use fandhe_silicon_core::parity::cpu_reference::{ReferenceError, reference_gemm_f32};
use fandhe_silicon_core::parity::gemm_inputs::SplitMix64;
use fandhe_silicon_core::parity::small_matmul_inputs::{SMALL_MATMUL_SHAPES, SmallMatmulShape};
use fandhe_silicon_core::parity::small_matmul_reference::{
    reference_small_matmul_f16, reference_small_matmul_f32,
};
use fandhe_silicon_core::parity::sqrt_len_compare::{
    SqrtLenComparison, compare_sqrt_len_abs_sum, reference_gemm_sums, sqrt_len_coefficient,
};
use fandhe_silicon_core::parity::tolerance::CompareError;

fn bits32(v: &[f32]) -> Vec<u32> {
    v.iter().map(|x| x.to_bits()).collect()
}

fn bits64(v: &[f64]) -> Vec<u64> {
    v.iter().map(|x| x.to_bits()).collect()
}

fn random_f32(seed: u64, len: usize) -> Vec<f32> {
    let mut rng = SplitMix64::new(seed);
    (0..len).map(|_| rng.next_signed_unit_f32()).collect()
}

fn one(reference: f64, actual: f32, abs_sum: f64, k: usize) -> SqrtLenComparison {
    compare_sqrt_len_abs_sum(&[reference], &[actual], &[abs_sum], k).unwrap()
}

#[test]
fn coefficient_is_8_times_sqrt_k_times_2_pow_minus_24() {
    // 8 × √4096 × 2^-24 = 8 × 64 × 2^-24 = 2^-15。
    assert_eq!(sqrt_len_coefficient(4096), 2f64.powi(-15));
    assert_eq!(sqrt_len_coefficient(1), 2f64.powi(-21));
    assert_eq!(sqrt_len_coefficient(64), 2f64.powi(-18));
    assert_eq!(sqrt_len_coefficient(0), 0.0);
    assert_eq!(
        sqrt_len_coefficient(53),
        8.0 * 53f64.sqrt() * 2f64.powi(-24)
    );
}

#[test]
fn bound_includes_the_edge_and_rejects_the_next_f64() {
    let edge = 1.0 - 2f64.powi(-15);
    let at = one(edge, 1.0, 1.0, 4096);
    assert_eq!(
        (at.exceeded(), at.is_match(), at.max_ratio()),
        (0, true, 1.0)
    );
    let over = one(edge.next_down(), 1.0, 1.0, 4096);
    assert_eq!((over.exceeded(), over.is_match()), (1, false));
    assert!(over.max_ratio() > 1.0);
    // Σ|a||b| に比例する。2 倍なら同じ差は比 0.5。
    assert_eq!(one(edge, 1.0, 2.0, 4096).max_ratio(), 0.5);
    assert_eq!(one(edge, 1.0, 0.5, 4096).exceeded(), 1);
}

#[test]
fn zero_length_or_zero_abs_sum_allows_only_the_exact_value() {
    assert!(one(1.5, 1.5, 3.0, 0).is_match());
    assert_eq!(one(1.5, 1.5f32.next_up(), 3.0, 0).exceeded(), 1);
    for zero in [0.0f32, -0.0] {
        assert!(one(0.0, zero, 0.0, 16).is_match());
    }
    let off = one(0.0, f32::from_bits(1), 0.0, 16);
    assert_eq!((off.exceeded(), off.max_ratio()), (1, f64::INFINITY));
}

#[test]
fn unusable_abs_sum_fails_closed() {
    for s in [f64::NAN, f64::INFINITY, -1.0] {
        let r = one(1.0, 1.0, s, 16);
        assert_eq!((r.exceeded(), r.max_ratio()), (1, f64::INFINITY), "{s}");
    }
}

// 係数が 1 を超える長さは、usize が 64 ビットのときだけ作れる。
#[cfg(target_pointer_width = "64")]
#[test]
fn overflowed_bound_fails_closed() {
    assert!(sqrt_len_coefficient(usize::MAX) > 1.0);
    for actual in [1.0, 2.0] {
        let r = one(1.0, actual, f64::MAX, usize::MAX);
        assert_eq!(
            (r.exceeded(), r.max_ratio()),
            (1, f64::INFINITY),
            "{actual}"
        );
    }
}

#[test]
fn non_finite_values_are_decided_before_the_bound() {
    let same = [
        (f64::NAN, f32::NAN),
        (f64::INFINITY, f32::INFINITY),
        (f64::NEG_INFINITY, f32::NEG_INFINITY),
    ];
    for (r, a) in same {
        let c = one(r, a, f64::NAN, 16);
        assert!(c.is_match(), "{r} {a}");
        assert_eq!((c.max_ratio(), c.max_ratio_at()), (0.0, None));
    }
    let differing = [
        (f64::NAN, 0.0f32),
        (1.0, f32::NAN),
        (f64::INFINITY, f32::NEG_INFINITY),
        (1.0, f32::INFINITY),
        (f64::INFINITY, f32::MAX),
    ];
    for (r, a) in differing {
        let c = one(r, a, f64::INFINITY, 16);
        assert_eq!((c.non_finite_mismatch(), c.exceeded()), (1, 0), "{r} {a}");
        assert!(!c.is_match());
    }
}

#[test]
fn counts_and_the_largest_ratio_position_are_separate() {
    let t = sqrt_len_coefficient(4096);
    let reference = [
        1.0 - t / 2.0,
        1.0 - 3.0 * t,
        f64::NAN,
        1.0 - 2.0 * t,
        1.0 - 3.0 * t,
    ];
    let actual = [1.0f32; 5];
    let c = compare_sqrt_len_abs_sum(&reference, &actual, &[1.0; 5], 4096).unwrap();
    assert_eq!(c.compared(), 5);
    assert_eq!((c.exceeded(), c.non_finite_mismatch()), (3, 1));
    assert_eq!((c.max_ratio(), c.max_ratio_at()), (3.0, Some(1)));
}

#[test]
fn lengths_are_checked_before_elements() {
    let mismatch = |actual| CompareError::LengthMismatch {
        reference: 2,
        actual,
    };
    assert_eq!(
        compare_sqrt_len_abs_sum(&[0.0; 2], &[0.0; 1], &[0.0; 3], 1),
        Err(mismatch(1))
    );
    assert_eq!(
        compare_sqrt_len_abs_sum(&[0.0; 2], &[0.0; 2], &[0.0; 3], 1),
        Err(mismatch(3))
    );
    assert_eq!(
        compare_sqrt_len_abs_sum(&[], &[], &[], 1),
        Err(CompareError::EmptyInput)
    );
}

#[test]
fn f32_sum_of_a_long_same_sign_input_can_exceed_the_bound() {
    // 1 + 2^-24 × 99。昇順の f32 の和は毎回 1 に丸まり、差 99 × 2^-24 が許容 80 × 2^-24 を超える。
    let k = 100;
    let mut a = vec![2f32.powi(-24); k];
    a[0] = 1.0;
    let r = reference_gemm_sums(&a, &vec![1.0; k], 1, k, 1).unwrap();
    assert_eq!(r.f32_values(), &[1.0]);
    let c = compare_sqrt_len_abs_sum(r.f64_values(), r.f32_values(), r.abs_sums(), k).unwrap();
    assert_eq!(c.exceeded(), 1);
}

#[test]
fn one_pass_sums_are_bit_identical_to_the_per_output_references_for_binary16_inputs() {
    for (i, shape) in SMALL_MATMUL_SHAPES.into_iter().enumerate() {
        let SmallMatmulShape { m, k, n } = shape;
        let seed = 88 + i as u64;
        let a16 = round_slice_to_binary16(&random_f32(seed, m * k)).unwrap();
        let b16 = round_slice_to_binary16(&random_f32(seed + 100, k * n)).unwrap();
        let a = widen_binary16_slice(&a16).unwrap();
        let b = widen_binary16_slice(&b16).unwrap();
        let sums = reference_gemm_sums(&a, &b, m, k, n).unwrap();
        let wide = reference_small_matmul_f16(&a16, &b16, shape).unwrap();
        assert_eq!(bits64(sums.f64_values()), bits64(wide.values()), "{i}");
        assert_eq!(bits64(sums.abs_sums()), bits64(wide.abs_sums()), "{i}");
        let narrow = reference_gemm_f32(&a, &b, m, k, n).unwrap();
        assert_eq!(bits32(sums.f32_values()), bits32(&narrow), "{i}");
    }
}

#[test]
fn one_pass_sums_keep_the_ascending_order_for_inexact_f32_inputs() {
    let (m, k, n) = (7, 300, 5);
    let a = random_f32(1, m * k);
    let b = random_f32(2, k * n);
    let sums = reference_gemm_sums(&a, &b, m, k, n).unwrap();
    let narrow = reference_gemm_f32(&a, &b, m, k, n).unwrap();
    assert_eq!(bits32(sums.f32_values()), bits32(&narrow));
    let shape = SmallMatmulShape { m, k, n };
    let wide = reference_small_matmul_f32(&a, &b, shape).unwrap();
    assert_eq!(bits64(sums.f64_values()), bits64(wide.values()));
    assert_eq!(bits64(sums.abs_sums()), bits64(wide.abs_sums()));

    // f64 でも足す順で値が変わる入力。昇順は (1 + 2^60) - 2^60 = 0。
    let big = 2f32.powi(60);
    let r = reference_gemm_sums(&[1.0, big, -big], &[1.0; 3], 1, 3, 1).unwrap();
    assert_eq!(r.f64_values(), &[0.0]);
    assert_eq!(r.f32_values(), &[0.0]);
}

#[test]
fn one_pass_sums_check_lengths_overflow_and_zero_dimensions() {
    assert_eq!(
        reference_gemm_sums(&[0.0; 3], &[0.0; 4], 2, 2, 2),
        Err(ReferenceError::LengthMismatch {
            input: "a",
            expected: 4,
            actual: 3
        })
    );
    assert_eq!(
        reference_gemm_sums(&[0.0; 4], &[0.0; 5], 2, 2, 2),
        Err(ReferenceError::LengthMismatch {
            input: "b",
            expected: 4,
            actual: 5
        })
    );
    for (m, k, n) in [(usize::MAX, 2, 1), (1, usize::MAX, 2), (usize::MAX, 0, 2)] {
        assert_eq!(
            reference_gemm_sums(&[], &[], m, k, n),
            Err(ReferenceError::SizeOverflow)
        );
    }
    let empty = reference_gemm_sums(&[], &[], 2, 0, 2).unwrap();
    assert_eq!(bits32(empty.f32_values()), [0; 4]);
    assert_eq!(bits64(empty.f64_values()), [0; 4]);
    assert_eq!(bits64(empty.abs_sums()), [0; 4]);
    for (m, k, n) in [(0, 3, 2), (2, 3, 0)] {
        let a = vec![1.0; m * k];
        let b = vec![1.0; k * n];
        let r = reference_gemm_sums(&a, &b, m, k, n).unwrap();
        assert!(r.f32_values().is_empty() && r.f64_values().is_empty());
    }
}
