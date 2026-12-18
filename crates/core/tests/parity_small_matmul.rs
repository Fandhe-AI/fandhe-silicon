//! 小さな行列積の試験の入力・CPU の参照・f64 の参照を受ける比べを、公開のパスだけで確かめる
//! （spec TASK-2172 の 3/4。ポインタのみ）。feature `test-support` の裏にだけ存在する検証用の道具を対象にする。
//!
//! 期待はリテラルか、試験の中で独立に書いた計算（整数の積和は `i64`、特殊値の分類は手書きの数え上げ）で作る。

use fandhe_silicon_core::parity::binary16::binary16_bits_to_f64;
use fandhe_silicon_core::parity::cpu_reference::ReferenceError;
use fandhe_silicon_core::parity::fallback_compare::{
    FallbackVerdict, OrderVerdict, compare_relative_sum_f64_reference, judge_order_f64_reference,
    judge_relative_sum_f32, judge_relative_sum_f64_reference,
};
use fandhe_silicon_core::parity::small_matmul_inputs::{
    SMALL_MATMUL_SHAPES, SmallMatmulF16Kind, SmallMatmulF32Kind, SmallMatmulShape,
    generate_small_matmul_f16, generate_small_matmul_f32, is_exact_f32_input,
};
use fandhe_silicon_core::parity::small_matmul_reference::{
    flush_reference_defined_f32, reference_small_matmul_f16, reference_small_matmul_f32,
    reference_small_matmul_f32_flush,
};
use fandhe_silicon_core::parity::tolerance::CompareError;

const fn shape(m: usize, k: usize, n: usize) -> SmallMatmulShape {
    SmallMatmulShape { m, k, n }
}

fn bits32(values: &[f32]) -> Vec<u32> {
    values.iter().map(|v| v.to_bits()).collect()
}

fn f32_to_f64(values: &[f32]) -> Vec<f64> {
    values.iter().map(|&v| f64::from(v)).collect()
}

fn f16_to_f64(values: &[u16]) -> Vec<f64> {
    values.iter().map(|&v| binary16_bits_to_f64(v)).collect()
}

/// `2^e` を f32 で作る（正確に表せる指数だけに使う）。
fn pow2_f32(e: i32) -> f32 {
    2f64.powi(e) as f32
}

// FB-83
#[test]
fn shapes_cover_tile_multiples_ones_and_remainders() {
    let expected = [
        (1, 1, 1),
        (1, 8, 8),
        (8, 1, 8),
        (8, 8, 1),
        (8, 8, 8),
        (16, 16, 16),
        (8, 64, 8),
        (7, 8, 8),
        (8, 7, 8),
        (8, 8, 7),
        (9, 9, 9),
        (15, 17, 13),
    ];
    assert_eq!(SMALL_MATMUL_SHAPES.len(), 12);
    let (mut multiples, mut ones, mut remainders) = (0, 0, 0);
    for (s, &(m, k, n)) in SMALL_MATMUL_SHAPES.iter().zip(&expected) {
        assert_eq!(*s, shape(m, k, n));
        if [m, k, n].iter().all(|d| d % 8 == 0) {
            multiples += 1;
        } else if [m, k, n].contains(&1) {
            ones += 1;
        } else {
            remainders += 1;
        }
        assert_eq!(s.a_len(), Ok(m * k));
        assert_eq!(s.b_len(), Ok(k * n));
        assert_eq!(s.c_len(), Ok(m * n));
    }
    assert_eq!((multiples, ones, remainders), (3, 4, 5));
    assert_eq!(SMALL_MATMUL_SHAPES.iter().map(|s| s.k).max(), Some(64));
}

// FB-83
#[test]
fn inputs_are_deterministic_and_sized() {
    for &s in &SMALL_MATMUL_SHAPES {
        for kind in SmallMatmulF32Kind::ALL {
            let x = generate_small_matmul_f32(kind, s).unwrap();
            let y = generate_small_matmul_f32(kind, s).unwrap();
            assert_eq!(x.shape(), s);
            assert_eq!(x.a().len(), s.m * s.k);
            assert_eq!(x.b().len(), s.k * s.n);
            assert_eq!(bits32(x.a()), bits32(y.a()), "{} {s:?}", kind.name());
            assert_eq!(bits32(x.b()), bits32(y.b()), "{} {s:?}", kind.name());
        }
        for kind in SmallMatmulF16Kind::ALL {
            let x = generate_small_matmul_f16(kind, s).unwrap();
            let y = generate_small_matmul_f16(kind, s).unwrap();
            assert_eq!(x.shape(), s);
            assert_eq!(x.a().len(), s.m * s.k);
            assert_eq!(x.b().len(), s.k * s.n);
            assert_eq!(x.a(), y.a(), "{} {s:?}", kind.name());
            assert_eq!(x.b(), y.b(), "{} {s:?}", kind.name());
        }
    }
}

// FB-73
#[test]
fn exact_inputs_are_exact() {
    for &s in &SMALL_MATMUL_SHAPES {
        let inputs = generate_small_matmul_f32(SmallMatmulF32Kind::Exact, s).unwrap();
        let to_int = |x: f32| -> i64 {
            assert_eq!(x.fract(), 0.0);
            assert!((-16.0..=16.0).contains(&x), "{x}");
            x as i64
        };
        let a: Vec<i64> = inputs.a().iter().map(|&x| to_int(x)).collect();
        let b: Vec<i64> = inputs.b().iter().map(|&x| to_int(x)).collect();
        let reference = reference_small_matmul_f32(inputs.a(), inputs.b(), s).unwrap();
        let rounded = reference.rounded_f32().unwrap();
        assert_eq!(rounded.len(), s.m * s.n);
        for i in 0..s.m {
            for j in 0..s.n {
                let (mut sum, mut abs_sum) = (0i64, 0i64);
                for l in 0..s.k {
                    let p = a[i * s.k + l] * b[l * s.n + j];
                    sum += p;
                    abs_sum += p.abs();
                }
                assert!(abs_sum < 1 << 24, "{s:?} ({i},{j})");
                let idx = i * s.n + j;
                assert_eq!(reference.values()[idx], sum as f64);
                assert_eq!(reference.abs_sums()[idx], abs_sum as f64);
                if sum != 0 {
                    assert_eq!(rounded[idx].to_bits(), (sum as f32).to_bits());
                } else {
                    assert_eq!(rounded[idx], 0.0);
                }
            }
        }
        assert_eq!(is_exact_f32_input(inputs.a(), inputs.b(), s), Ok(true));
    }
}

// FB-73
#[test]
fn exact_predicate_boundaries() {
    let one = shape(1, 1, 1);
    assert_eq!(is_exact_f32_input(&[4095.0], &[4097.0], one), Ok(true));
    assert_eq!(is_exact_f32_input(&[4096.0], &[4096.0], one), Ok(false));
    assert_eq!(is_exact_f32_input(&[0.5], &[2.0], one), Ok(false));
    assert_eq!(is_exact_f32_input(&[f32::NAN], &[1.0], one), Ok(false));
    let pair = shape(1, 2, 1);
    let big = 8_388_608.0;
    assert_eq!(
        is_exact_f32_input(&[big, big], &[1.0, 1.0], pair),
        Ok(false)
    );
    assert_eq!(
        is_exact_f32_input(&[-0.0, 3.0], &[2.0, -0.0], pair),
        Ok(true)
    );
    assert_eq!(
        is_exact_f32_input(&[1.0], &[1.0, 1.0], pair),
        Err(ReferenceError::LengthMismatch {
            input: "a",
            expected: 2,
            actual: 1
        })
    );
}

// FB-74
#[test]
fn reference_is_f64_sum_without_rounding() {
    let tiny = pow2_f32(-25);
    let reference =
        reference_small_matmul_f32(&[1.0, tiny, tiny], &[1.0, 1.0, 1.0], shape(1, 3, 1)).unwrap();
    let expected = 1.0 + 2f64.powi(-24);
    assert_eq!(reference.values(), &[expected]);
    assert_eq!(reference.abs_sums(), &[expected]);
    assert_eq!(reference.len(), 1);
    assert!(!reference.is_empty());
    assert_eq!(reference.rounded_f32().unwrap(), vec![1.0f32]);

    let s = shape(2, 3, 2);
    let a = [1.0, -2.0, 3.0, 4.0, 5.0, -6.0];
    let b = [7.0, 8.0, -9.0, 10.0, 11.0, 12.0];
    let values = [58.0, 24.0, -83.0, 10.0];
    let abs_sums = [58.0, 64.0, 139.0, 154.0];
    let r32 = reference_small_matmul_f32(&a, &b, s).unwrap();
    assert_eq!(r32.values(), &values);
    assert_eq!(r32.abs_sums(), &abs_sums);
    let a16 = [0x3C00, 0xC000, 0x4200, 0x4400, 0x4500, 0xC600];
    let b16 = [0x4700, 0x4800, 0xC880, 0x4900, 0x4980, 0x4A00];
    let r16 = reference_small_matmul_f16(&a16, &b16, s).unwrap();
    assert_eq!(r16.values(), &values);
    assert_eq!(r16.abs_sums(), &abs_sums);
}

// FB-74
#[test]
fn reference_rejects_bad_lengths() {
    let s = shape(2, 3, 2);
    let mismatch = |input, expected, actual| {
        Err(ReferenceError::LengthMismatch {
            input,
            expected,
            actual,
        })
    };
    let (a, b) = ([0.0f32; 6], [0.0f32; 6]);
    assert_eq!(
        reference_small_matmul_f32(&a[..5], &b, s).err(),
        mismatch("a", 6, 5).err()
    );
    assert_eq!(
        reference_small_matmul_f32(&a, &b[..4], s).err(),
        mismatch("b", 6, 4).err()
    );
    assert_eq!(
        reference_small_matmul_f32(&a[..5], &b[..4], s).err(),
        mismatch("a", 6, 5).err()
    );
    assert_eq!(
        reference_small_matmul_f16(&[0; 6], &[0; 3], s).err(),
        mismatch("b", 6, 3).err()
    );
    assert_eq!(
        flush_reference_defined_f32(&a[..1], &b, s),
        mismatch("a", 6, 1)
    );
    assert_eq!(
        reference_small_matmul_f32_flush(&a, &b[..1], s).err(),
        mismatch("b", 6, 1).err()
    );

    // 積があふれる形は、空のスライスでも長さの検査より先に拒む。
    for overflow in [
        shape(usize::MAX, 2, 1),
        shape(1, usize::MAX, 2),
        shape(usize::MAX, 1, 2),
    ] {
        let err = Err(ReferenceError::SizeOverflow);
        assert_eq!(
            reference_small_matmul_f32(&[], &[], overflow).err(),
            err.clone().err()
        );
        assert_eq!(
            reference_small_matmul_f16(&[], &[], overflow).err(),
            err.clone().err()
        );
        assert_eq!(is_exact_f32_input(&[], &[], overflow), err);
        assert_eq!(flush_reference_defined_f32(&[], &[], overflow), err);
        assert_eq!(
            reference_small_matmul_f32_flush(&[], &[], overflow).err(),
            err.err()
        );
    }

    // 次元 0 は拒まない。
    let empty_rows = reference_small_matmul_f32(&[], &[0.0; 6], shape(0, 3, 2)).unwrap();
    assert!(empty_rows.is_empty());
    let empty_cols = reference_small_matmul_f32(&[0.0; 6], &[], shape(2, 3, 0)).unwrap();
    assert_eq!(empty_cols.len(), 0);
    let zero_k = reference_small_matmul_f32(&[], &[], shape(2, 0, 2)).unwrap();
    assert_eq!(zero_k.len(), 4);
    for (v, s) in zero_k.values().iter().zip(zero_k.abs_sums()) {
        assert_eq!(v.to_bits(), 0);
        assert_eq!(s.to_bits(), 0);
    }
}

const SPECIAL_F32_NAN_FIRST: [f32; 5] = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -0.0];
const SPECIAL_F16_BITS: [u16; 5] = [0x7E00, 0x7C00, 0xFC00, 0x0000, 0x8000];

/// 添字 `t` の a の要素に置かれる 5 値の番号。
fn a_slot(t: usize) -> Option<usize> {
    t.is_multiple_of(7).then_some((t / 7) % 5)
}

/// 添字 `t` の b の要素に置かれる 5 値の番号。
fn b_slot(t: usize) -> Option<usize> {
    (t % 11 == 3).then_some((t / 11 + 2) % 5)
}

// FB-73
#[test]
fn special_inputs_place_each_value() {
    let s = shape(16, 16, 16);
    let f32_inputs = generate_small_matmul_f32(SmallMatmulF32Kind::Special, s).unwrap();
    let f16_inputs = generate_small_matmul_f16(SmallMatmulF16Kind::Special, s).unwrap();
    for (values, slot_of) in [
        (f32_inputs.a(), a_slot as fn(usize) -> Option<usize>),
        (f32_inputs.b(), b_slot as fn(usize) -> Option<usize>),
    ] {
        let mut seen = [false; 5];
        for (t, &x) in values.iter().enumerate() {
            match slot_of(t) {
                Some(slot) => {
                    seen[slot] = true;
                    let want = SPECIAL_F32_NAN_FIRST[slot];
                    if want.is_nan() {
                        assert!(x.is_nan(), "index {t}");
                    } else {
                        assert_eq!(x.to_bits(), want.to_bits(), "index {t}");
                    }
                }
                None => {
                    assert_eq!(x.fract(), 0.0, "index {t}");
                    assert!((-16.0..=16.0).contains(&x), "index {t}");
                }
            }
        }
        assert_eq!(seen, [true; 5]);
    }
    for (values, slot_of) in [
        (f16_inputs.a(), a_slot as fn(usize) -> Option<usize>),
        (f16_inputs.b(), b_slot as fn(usize) -> Option<usize>),
    ] {
        let mut seen = [false; 5];
        for (t, &x) in values.iter().enumerate() {
            match slot_of(t) {
                Some(slot) => {
                    seen[slot] = true;
                    assert_eq!(x, SPECIAL_F16_BITS[slot], "index {t}");
                }
                None => assert_ne!((x >> 10) & 0x1f, 0x1f, "index {t}"),
            }
        }
        assert_eq!(seen, [true; 5]);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Term {
    Nan,
    PosInf,
    NegInf,
    Finite,
}

/// 積 `x * y` の区分を手で数える。
fn term(x: f64, y: f64) -> Term {
    if x.is_nan() || y.is_nan() {
        return Term::Nan;
    }
    if (x.is_infinite() && y == 0.0) || (y.is_infinite() && x == 0.0) {
        return Term::Nan;
    }
    if x.is_infinite() || y.is_infinite() {
        return if x.is_sign_negative() != y.is_sign_negative() {
            Term::NegInf
        } else {
            Term::PosInf
        };
    }
    Term::Finite
}

fn check_special_reference(s: SmallMatmulShape, a: &[f64], b: &[f64], values: &[f64]) {
    for i in 0..s.m {
        for j in 0..s.n {
            let terms: Vec<Term> = (0..s.k)
                .map(|l| term(a[i * s.k + l], b[l * s.n + j]))
                .collect();
            let has = |t: Term| terms.contains(&t);
            let expect_nan = has(Term::Nan) || (has(Term::PosInf) && has(Term::NegInf));
            let got = values[i * s.n + j];
            assert_eq!(got.is_nan(), expect_nan, "{s:?} ({i},{j})");
            if !expect_nan && has(Term::PosInf) {
                assert_eq!(got, f64::INFINITY);
            } else if !expect_nan && has(Term::NegInf) {
                assert_eq!(got, f64::NEG_INFINITY);
            }
        }
    }
}

// FB-73
#[test]
fn special_reference_follows_the_order() {
    let inf = f32::INFINITY;
    let one_by_two = shape(1, 2, 1);
    let r = |a: [f32; 2], b: [f32; 2]| {
        reference_small_matmul_f32(&a, &b, one_by_two)
            .unwrap()
            .values()[0]
    };
    assert_eq!(r([inf, 1.0], [1.0, 1.0]), f64::INFINITY);
    assert!(r([inf, -inf], [1.0, 1.0]).is_nan());
    assert!(r([inf, 1.0], [0.0, 1.0]).is_nan());
    assert_eq!(r([-0.0, -0.0], [1.0, 1.0]), 0.0);

    let mut margins = [-1.0; 3];
    let cmp = compare_relative_sum_f64_reference(
        &[f64::NAN, f64::NAN, 0.0],
        &[f32::NAN, inf, -0.0],
        &[1.0; 3],
        &mut margins,
    )
    .unwrap();
    assert_eq!(cmp.compared(), 3);
    assert_eq!(cmp.mismatched(), 1);
    assert_eq!(cmp.first_mismatch(), Some(1));

    for &s in &SMALL_MATMUL_SHAPES {
        let f32_inputs = generate_small_matmul_f32(SmallMatmulF32Kind::Special, s).unwrap();
        let r32 = reference_small_matmul_f32(f32_inputs.a(), f32_inputs.b(), s).unwrap();
        check_special_reference(
            s,
            &f32_to_f64(f32_inputs.a()),
            &f32_to_f64(f32_inputs.b()),
            r32.values(),
        );
        let f16_inputs = generate_small_matmul_f16(SmallMatmulF16Kind::Special, s).unwrap();
        let r16 = reference_small_matmul_f16(f16_inputs.a(), f16_inputs.b(), s).unwrap();
        check_special_reference(
            s,
            &f16_to_f64(f16_inputs.a()),
            &f16_to_f64(f16_inputs.b()),
            r16.values(),
        );
    }
}

// FB-76
#[test]
fn subnormal_inputs_agree() {
    for &s in &SMALL_MATMUL_SHAPES {
        let inputs = generate_small_matmul_f32(SmallMatmulF32Kind::Subnormal, s).unwrap();
        assert!(inputs.a().iter().any(|x| x.is_subnormal()), "{s:?}");
        for &x in inputs.a().iter().chain(inputs.b()) {
            if !x.is_subnormal() {
                assert!([-1.0, 0.0, 1.0].contains(&x), "{x}");
            }
        }
        assert_eq!(
            flush_reference_defined_f32(inputs.a(), inputs.b(), s),
            Ok(true)
        );
        let flush = reference_small_matmul_f32_flush(inputs.a(), inputs.b(), s).unwrap();
        assert!(flush.is_some(), "{s:?}");
    }
}

// FB-76
#[test]
fn flush_reference_replaces_inputs_and_result() {
    let s = shape(1, 2, 1);
    let sub = f32::from_bits(1);
    assert!(sub.is_subnormal());
    let keep = reference_small_matmul_f32(&[sub, 1.0], &[1.0, 1.0], s).unwrap();
    assert_eq!(keep.values(), &[f64::from(sub) + 1.0]);
    let flush = reference_small_matmul_f32_flush(&[sub, 1.0], &[1.0, 1.0], s)
        .unwrap()
        .unwrap();
    assert_eq!(flush.values(), &[1.0f32]);
    assert_eq!(flush.abs_sums(), &[1.0]);
    assert_eq!(flush.len(), 1);

    let a = [pow2_f32(-125), -(pow2_f32(-125) - pow2_f32(-148))];
    let keep = reference_small_matmul_f32(&a, &[1.0, 1.0], s).unwrap();
    assert_eq!(keep.values(), &[2f64.powi(-148)]);
    let flush = reference_small_matmul_f32_flush(&a, &[1.0, 1.0], s)
        .unwrap()
        .unwrap();
    assert_eq!(flush.values()[0].to_bits(), 0);
    assert_eq!(flush.abs_sums(), &[2f64.powi(-124) - 2f64.powi(-148)]);
}

// FB-76
#[test]
fn diverging_inputs_have_no_flush_reference() {
    let one = shape(1, 1, 1);
    let cases = [
        (pow2_f32(-100), pow2_f32(-30)),
        (pow2_f32(-140), pow2_f32(20)),
        (f32::from_bits(1), f32::INFINITY),
        (f32::from_bits(1), f32::NAN),
    ];
    for (a, b) in cases {
        assert_eq!(
            flush_reference_defined_f32(&[a], &[b], one),
            Ok(false),
            "{a:e} {b:e}"
        );
        assert!(
            reference_small_matmul_f32_flush(&[a], &[b], one)
                .unwrap()
                .is_none()
        );
    }
}

// FB-74
#[test]
fn f64_reference_judge_boundaries() {
    use FallbackVerdict::{RelativeSumExceeded, WithinRelativeSum};
    assert_eq!(
        judge_relative_sum_f64_reference(1.0, 2.0, 1024.0),
        WithinRelativeSum
    );
    assert_eq!(
        judge_relative_sum_f64_reference(1.0, 2.0, 512.0),
        RelativeSumExceeded
    );

    let reference = 1.0 + 2f64.powi(-24);
    assert_eq!(
        judge_relative_sum_f64_reference(reference, 1.0, 0.0),
        RelativeSumExceeded
    );
    assert_eq!(
        judge_relative_sum_f32(reference as f32, 1.0, 0.0),
        WithinRelativeSum
    );

    for bad in [f64::NAN, -1.0, f64::INFINITY] {
        assert_eq!(
            judge_relative_sum_f64_reference(1.0, 1.0, bad),
            RelativeSumExceeded,
            "{bad}"
        );
    }

    let inf = f32::INFINITY;
    let order = [
        (f64::NAN, f32::NAN, OrderVerdict::BothNan),
        (f64::INFINITY, inf, OrderVerdict::SameInfinity),
        (1.0, f32::NAN, OrderVerdict::NonFiniteMismatch),
        (0.0, -0.0, OrderVerdict::BothZero),
    ];
    for (r, a, want) in order {
        assert_eq!(judge_order_f64_reference(r, a), want);
    }

    let references = [f64::NAN, f64::INFINITY, 1.0, 0.0, 1.0, 1.0];
    let actuals = [f32::NAN, inf, f32::NAN, -0.0, 2.0, 2.0];
    let abs_sums = [1.0, 1.0, 1.0, 1.0, 1024.0, 512.0];
    let mut margins = [-1.0; 6];
    let cmp =
        compare_relative_sum_f64_reference(&references, &actuals, &abs_sums, &mut margins).unwrap();
    assert_eq!(cmp.compared(), 6);
    assert_eq!(cmp.mismatched(), 2);
    assert_eq!(cmp.first_mismatch(), Some(2));
    assert_eq!(
        margins,
        [0.0, 0.0, f64::INFINITY, 0.0, 1.0 / 1024.0, 1.0 / 512.0]
    );

    let mut untouched = [-1.0; 1];
    assert_eq!(
        compare_relative_sum_f64_reference(&[1.0, 2.0], &[1.0, 2.0], &[1.0, 1.0], &mut untouched),
        Err(CompareError::LengthMismatch {
            reference: 2,
            actual: 1
        })
    );
    assert_eq!(untouched, [-1.0]);
}

#[test]
fn zero_dimension_with_huge_dimension_returns_immediately() {
    // 0 の次元と巨大な次元の組は、確保も反復も無しで真を返す。c の要素数があふれる組は従来どおり誤り。
    for s in [
        shape(usize::MAX, 0, 1),
        shape(1, 0, usize::MAX),
        shape(0, 0, usize::MAX),
        shape(usize::MAX, 0, 0),
    ] {
        assert_eq!(is_exact_f32_input(&[], &[], s), Ok(true), "{s:?}");
        assert_eq!(flush_reference_defined_f32(&[], &[], s), Ok(true), "{s:?}");
    }
    let overflow = shape(usize::MAX, 0, 2);
    assert_eq!(
        is_exact_f32_input(&[], &[], overflow),
        Err(ReferenceError::SizeOverflow)
    );
    assert_eq!(
        flush_reference_defined_f32(&[], &[], overflow),
        Err(ReferenceError::SizeOverflow)
    );
}
