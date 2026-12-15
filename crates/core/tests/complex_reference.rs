//! 複素数の比較と数学の演算の CPU 参照の試験（TASK-2742 の 5/6）。
//!
//! feature `test-support` の裏の参照を使う。成分の比べはビット列で行い、差の幅は使わない。

use fandhe_silicon_core::complex::{Complex32, Complex64, ComplexBfloat16, ComplexBinary16};
use fandhe_silicon_core::parity::binary16::{binary16_bits_to_f32, f32_to_binary16_bits};
use fandhe_silicon_core::parity::complex_reference::{
    ComplexArithmetic, abs, add, bfloat16_bits_to_f32, conjugate, divide, equal,
    f32_to_bfloat16_bits, multiply, negate, not_equal, subtract,
};
use fandhe_silicon_core::parity::cpu_reference::ReferenceError;

/// 成分をビット列へ写す（比較用）。
trait Bits: Copy {
    const SIGN: u64;
    fn bits(self) -> u64;
}
impl Bits for f32 {
    const SIGN: u64 = 0x8000_0000;
    fn bits(self) -> u64 {
        u64::from(self.to_bits())
    }
}
impl Bits for f64 {
    const SIGN: u64 = 0x8000_0000_0000_0000;
    fn bits(self) -> u64 {
        self.to_bits()
    }
}
impl Bits for u16 {
    const SIGN: u64 = 0x8000;
    fn bits(self) -> u64 {
        u64::from(self)
    }
}

/// 4 型に共通の、f32 の値からの組み立てと成分の読み出し。
trait Num: ComplexArithmetic
where
    Self::Real: Bits,
{
    /// f32 の値（4 型のどれでも正確に表せる値だけを渡す）から作る。
    fn mk(re: f32, im: f32) -> Self;
    /// 成分を f64 へ広げる（NaN は NaN のまま）。
    fn widen(x: Self::Real) -> f64;
    /// 特殊値を含む成分の列（`+0`・`-0`・payload つき NaN・最小の非正規化数・有限値）。
    fn samples() -> Vec<Self::Real>;
}

impl Num for Complex32 {
    fn mk(re: f32, im: f32) -> Self {
        Complex32 { re, im }
    }
    fn widen(x: f32) -> f64 {
        f64::from(x)
    }
    fn samples() -> Vec<f32> {
        vec![
            0.0,
            -0.0,
            1.5,
            f32::from_bits(0x7fc0_0001),
            f32::from_bits(1),
            f32::NEG_INFINITY,
        ]
    }
}
impl Num for Complex64 {
    fn mk(re: f32, im: f32) -> Self {
        Complex64 {
            re: f64::from(re),
            im: f64::from(im),
        }
    }
    fn widen(x: f64) -> f64 {
        x
    }
    fn samples() -> Vec<f64> {
        vec![
            0.0,
            -0.0,
            1.5,
            f64::from_bits(0x7ff8_0000_0000_0001),
            f64::from_bits(1),
            f64::NEG_INFINITY,
        ]
    }
}
impl Num for ComplexBinary16 {
    fn mk(re: f32, im: f32) -> Self {
        ComplexBinary16 {
            re: f32_to_binary16_bits(re),
            im: f32_to_binary16_bits(im),
        }
    }
    fn widen(x: u16) -> f64 {
        f64::from(binary16_bits_to_f32(x))
    }
    fn samples() -> Vec<u16> {
        vec![0x0000, 0x8000, 0x3e00, 0x7e01, 0x0001, 0xfc00]
    }
}
impl Num for ComplexBfloat16 {
    fn mk(re: f32, im: f32) -> Self {
        ComplexBfloat16 {
            re: f32_to_bfloat16_bits(re),
            im: f32_to_bfloat16_bits(im),
        }
    }
    fn widen(x: u16) -> f64 {
        f64::from(bfloat16_bits_to_f32(x))
    }
    fn samples() -> Vec<u16> {
        vec![0x0000, 0x8000, 0x3fc0, 0x7fc1, 0x0001, 0xff80]
    }
}

/// 要素の `(実部, 虚部)` のビット列。
fn parts<T: Num>(v: &[T]) -> Vec<(u64, u64)>
where
    T::Real: Bits,
{
    v.iter()
        .map(|x| (x.real_part().bits(), x.imag_part().bits()))
        .collect()
}

fn mismatch(expected: usize, actual: usize) -> ReferenceError {
    ReferenceError::LengthMismatch {
        input: "b",
        expected,
        actual,
    }
}

type EqRow = ([f32; 2], [f32; 2], bool);

/// 比較の表。`(a, b, 期待の equal)`。
fn equality_table() -> Vec<EqRow> {
    let nan = f32::NAN;
    let inf = f32::INFINITY;
    vec![
        ([1.0, 2.0], [1.0, 2.0], true),
        ([1.0, 2.0], [2.0, 2.0], false),
        ([1.0, 2.0], [1.0, 1.0], false),
        ([0.0, 0.0], [-0.0, -0.0], true),
        ([0.0, 1.0], [-0.0, 1.0], true),
        ([1.0, 0.0], [1.0, -0.0], true),
        ([nan, 1.0], [nan, 1.0], false),
        ([1.0, nan], [1.0, nan], false),
        ([nan, nan], [nan, nan], false),
        ([nan, 1.0], [1.0, 1.0], false),
        ([inf, 1.0], [inf, 1.0], true),
        ([inf, 1.0], [-inf, 1.0], false),
    ]
}

fn check_equality<T: Num>()
where
    T::Real: Bits,
{
    let table = equality_table();
    let a: Vec<T> = table.iter().map(|r| T::mk(r.0[0], r.0[1])).collect();
    let b: Vec<T> = table.iter().map(|r| T::mk(r.1[0], r.1[1])).collect();
    let want: Vec<bool> = table.iter().map(|r| r.2).collect();
    let negated: Vec<bool> = want.iter().map(|x| !x).collect();
    assert_eq!(equal(&a, &b).unwrap(), want);
    assert_eq!(not_equal(&a, &b).unwrap(), negated);
    let a2 = [T::mk(1.0, 1.0); 2];
    assert_eq!(equal(&a2, &a2[..1]).err(), Some(mismatch(2, 1)));
    assert_eq!(not_equal(&a2, &a2[..1]).err(), Some(mismatch(2, 1)));
    assert!(equal::<T>(&[], &[]).unwrap().is_empty());
    assert!(not_equal::<T>(&[], &[]).unwrap().is_empty());
}

// TENSOR-39
#[test]
fn complex_equality_cases() {
    check_equality::<Complex32>();
    check_equality::<Complex64>();
    check_equality::<ComplexBinary16>();
    check_equality::<ComplexBfloat16>();
}

fn check_hand_values<T: Num>()
where
    T::Real: Bits,
{
    let (x, y) = (T::mk(1.0, 2.0), T::mk(3.0, 4.0));
    assert_eq!(parts(&add(&[x], &[y]).unwrap()), parts(&[T::mk(4.0, 6.0)]));
    assert_eq!(
        parts(&subtract(&[x], &[y]).unwrap()),
        parts(&[T::mk(-2.0, -2.0)])
    );
    assert_eq!(
        parts(&multiply(&[x], &[y]).unwrap()),
        parts(&[T::mk(-5.0, 10.0)])
    );
    // |c| >= |d| の側。
    let n = T::mk(2.0, 4.0);
    assert_eq!(
        parts(&divide(&[n], &[T::mk(1.0, 1.0)]).unwrap()),
        parts(&[T::mk(3.0, 1.0)])
    );
    // |c| < |d| の側。
    assert_eq!(
        parts(&divide(&[n], &[T::mk(1.0, 2.0)]).unwrap()),
        parts(&[T::mk(2.0, 0.0)])
    );
    let two = [x; 2];
    assert_eq!(add(&two, &two[..1]).err(), Some(mismatch(2, 1)));
    assert_eq!(subtract(&two, &two[..1]).err(), Some(mismatch(2, 1)));
    assert_eq!(multiply(&two, &two[..1]).err(), Some(mismatch(2, 1)));
    assert_eq!(divide(&two, &two[..1]).err(), Some(mismatch(2, 1)));
    assert!(add::<T>(&[], &[]).unwrap().is_empty());
    assert!(subtract::<T>(&[], &[]).unwrap().is_empty());
    assert!(multiply::<T>(&[], &[]).unwrap().is_empty());
    assert!(divide::<T>(&[], &[]).unwrap().is_empty());
}

// TENSOR-40
#[test]
fn complex_math_cases() {
    check_hand_values::<Complex32>();
    check_hand_values::<Complex64>();
    check_hand_values::<ComplexBinary16>();
    check_hand_values::<ComplexBfloat16>();
}

type Widen = fn(u16) -> f32;
type Narrow = fn(f32) -> u16;

/// 16 bit の型では、広げた f32 で同じ式を計算して 1 回だけ丸めた値と一致し、
/// 積を一度丸めてから引いた値とは異なる。
// TENSOR-40
#[test]
fn complex_narrow_types_round_once() {
    // binary16: a = c = 1 + 3 * 2^-10、b = d = 1。
    let (w, n): (Widen, Narrow) = (binary16_bits_to_f32, f32_to_binary16_bits);
    let a = ComplexBinary16 {
        re: 0x3c03,
        im: n(1.0),
    };
    let (fa, fb) = (w(0x3c03), 1.0f32);
    let once = n(fa * fa - fb * fb);
    let twice = n(w(n(fa * fa)) - w(n(fb * fb)));
    assert_ne!(once, twice);
    let out = multiply(&[a], &[a]).unwrap()[0];
    assert_eq!(out.re, once);
    assert_ne!(out.re, twice);
    assert_eq!(out.im, n(fa * fb + fb * fa));

    // bfloat16: a = c = 1 + 3 * 2^-7、b = d = 1。
    let (w, n): (Widen, Narrow) = (bfloat16_bits_to_f32, f32_to_bfloat16_bits);
    let a = ComplexBfloat16 {
        re: 0x3f83,
        im: n(1.0),
    };
    let (fa, fb) = (w(0x3f83), 1.0f32);
    let once = n(fa * fa - fb * fb);
    let twice = n(w(n(fa * fa)) - w(n(fb * fb)));
    assert_ne!(once, twice);
    let out = multiply(&[a], &[a]).unwrap()[0];
    assert_eq!(out.re, once);
    assert_ne!(out.re, twice);
    assert_eq!(out.im, n(fa * fb + fb * fa));
}

fn check_sign_bits<T: Num>()
where
    T::Real: Bits,
{
    let s = T::samples();
    let mut values = Vec::new();
    for &re in &s {
        for &im in &s {
            values.push(T::from_real_imag(re, im));
        }
    }
    let flip = <T::Real as Bits>::SIGN;
    let neg = negate(&values).unwrap();
    let conj = conjugate(&values).unwrap();
    for (i, v) in values.iter().enumerate() {
        let (re, im) = (v.real_part().bits(), v.imag_part().bits());
        assert_eq!(parts(&neg[i..=i]), vec![(re ^ flip, im ^ flip)]);
        assert_eq!(parts(&conj[i..=i]), vec![(re, im ^ flip)]);
    }
    assert_eq!(parts(&negate(&neg).unwrap()), parts(&values));
    assert_eq!(parts(&conjugate(&conj).unwrap()), parts(&values));
    assert!(negate::<T>(&[]).unwrap().is_empty());
    assert!(conjugate::<T>(&[]).unwrap().is_empty());
}

// TENSOR-40
#[test]
fn complex_negate_conjugate_bits() {
    check_sign_bits::<Complex32>();
    check_sign_bits::<Complex64>();
    check_sign_bits::<ComplexBinary16>();
    check_sign_bits::<ComplexBfloat16>();
}

fn check_divide_by_zero<T: Num>()
where
    T::Real: Bits,
{
    for n in [T::mk(1.0, 0.0), T::mk(0.0, 0.0)] {
        let out = divide(&[n], &[T::mk(0.0, 0.0)]).unwrap();
        assert_eq!(out.len(), 1);
        assert!(T::widen(out[0].real_part()).is_nan());
        assert!(T::widen(out[0].imag_part()).is_nan());
    }
}

// TENSOR-40
#[test]
fn complex_divide_by_zero_does_not_panic() {
    check_divide_by_zero::<Complex32>();
    check_divide_by_zero::<Complex64>();
    check_divide_by_zero::<ComplexBinary16>();
    check_divide_by_zero::<ComplexBfloat16>();
}

fn check_abs<T: Num>()
where
    T::Real: Bits,
{
    let inf = f32::INFINITY;
    let nan = f32::NAN;
    let out = abs(&[
        T::mk(3.0, 4.0),
        T::mk(0.0, 0.0),
        T::mk(-0.0, -0.0),
        T::mk(inf, nan),
        T::mk(nan, inf),
        T::mk(-inf, 0.0),
        T::mk(nan, 1.0),
    ])
    .unwrap();
    assert_eq!(T::widen(out[0]), 5.0);
    assert_eq!(out[1].bits(), 0);
    assert_eq!(out[2].bits(), 0);
    for x in &out[3..6] {
        assert_eq!(T::widen(*x), f64::INFINITY);
    }
    assert!(T::widen(out[6]).is_nan());
    assert!(abs::<T>(&[]).unwrap().is_empty());
}

// TENSOR-40
#[test]
fn complex_abs_special_cases() {
    check_abs::<Complex32>();
    check_abs::<Complex64>();
    check_abs::<ComplexBinary16>();
    check_abs::<ComplexBfloat16>();

    // 二乗するとあふれる大きさでも有限で、同じ順の式とビット一致する。
    let (a, s) = (1e30f32, 1e30f32);
    let want = s * ((a / s) * (a / s) + (a / s) * (a / s)).sqrt();
    let out = abs(&[Complex32 { re: a, im: a }]).unwrap();
    assert!(out[0].is_finite());
    assert_eq!(out[0].to_bits(), want.to_bits());
    let (a, s) = (1e300f64, 1e300f64);
    let want = s * ((a / s) * (a / s) + (a / s) * (a / s)).sqrt();
    let out = abs(&[Complex64 { re: a, im: a }]).unwrap();
    assert!(out[0].is_finite());
    assert_eq!(out[0].to_bits(), want.to_bits());

    // 16 bit の 2 型は、広げた f32 で同じ式を計算して 1 回だけ丸めた値と一致する。
    let want = (1.0f32 + 1.0f32).sqrt();
    let r = abs(&[ComplexBinary16::mk(1.0, 1.0)]).unwrap();
    assert_eq!(r[0], f32_to_binary16_bits(want));
    let r = abs(&[ComplexBfloat16::mk(1.0, 1.0)]).unwrap();
    assert_eq!(r[0], f32_to_bfloat16_bits(want));
}
