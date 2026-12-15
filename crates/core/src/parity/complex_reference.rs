//! 複素数の bfloat16 の変換と、符号反転・共役・実部と虚部の取り出し・組み立ての CPU 参照（TASK-2742 のポインタ）。
//!
//! 符号反転と共役は符号のビットの整数演算だけで行い、取り出しと組み立ては成分のビット列をそのまま写す。
//! 比較・加算・減算・乗算・除算・絶対値は、32 bit と 64 bit の型ではその精度で、16 bit の 2 型では f32 で計算して 1 回だけ丸める。
//! 入力の長さが 0 のときは空の出力を返す。出力の領域は確保に失敗しても panic せず `ReferenceError` で返す。
//! feature `test-support` の裏にだけ公開される。

use super::binary16::{binary16_bits_to_f32, f32_to_binary16_bits};
use super::cpu_reference::ReferenceError;
use crate::complex::{Complex32, Complex64, ComplexBfloat16, ComplexBinary16};

/// f32 を bfloat16 のビット列へ、最近接偶数で 1 回だけ丸める。
///
/// - NaN は NaN のまま。上位 16 bit を保ち、仮数が 0 になるときは静かな NaN の印の bit を立てる
/// - 無限大は無限大のまま。最大有限値を超える丸めは符号つきの無限大になる
///
/// ```
/// use fandhe_silicon_core::parity::complex_reference::f32_to_bfloat16_bits;
/// assert_eq!(f32_to_bfloat16_bits(1.0), 0x3f80);
/// assert_eq!(f32_to_bfloat16_bits(f32::INFINITY), 0x7f80);
/// ```
pub fn f32_to_bfloat16_bits(x: f32) -> u16 {
    let bits = x.to_bits();
    if x.is_nan() {
        let hi = (bits >> 16) as u16;
        return if hi & 0x007f == 0 { hi | 0x0040 } else { hi };
    }
    let rounded = bits + 0x7fff + ((bits >> 16) & 1);
    (rounded >> 16) as u16
}

/// bfloat16 のビット列を f32 へ正確に広げる（下位 16 bit は 0）。
///
/// ```
/// use fandhe_silicon_core::parity::complex_reference::bfloat16_bits_to_f32;
/// assert_eq!(bfloat16_bits_to_f32(0x3f80), 1.0);
/// ```
pub fn bfloat16_bits_to_f32(bits: u16) -> f32 {
    f32::from_bits(u32::from(bits) << 16)
}

mod sealed {
    pub trait Sealed {}
}

/// 複素数の要素の型（4 精度の複素数）。この crate の外では実装できない。
///
/// ```
/// use fandhe_silicon_core::complex::Complex32;
/// use fandhe_silicon_core::parity::complex_reference::ComplexElement;
/// let v = Complex32 { re: 1.0, im: 2.0 };
/// assert_eq!(v.real_part(), 1.0);
/// assert_eq!(v.conjugated().im, -2.0);
/// ```
pub trait ComplexElement: Copy + sealed::Sealed {
    /// 成分の型（`Complex32` は `f32`、`Complex64` は `f64`、16 bit の 2 型は `u16` のビット列）。
    type Real: Copy;
    /// 実部をそのまま返す。
    fn real_part(self) -> Self::Real;
    /// 虚部をそのまま返す。
    fn imag_part(self) -> Self::Real;
    /// 実部・虚部の順に成分をそのまま置いた値を返す。
    fn from_real_imag(re: Self::Real, im: Self::Real) -> Self;
    /// 両方の成分の符号のビットを反転した値を返す。
    fn negated(self) -> Self;
    /// 虚部の符号のビットだけを反転した値を返す。
    fn conjugated(self) -> Self;
}

macro_rules! element_impl {
    ($name:ty, $real:ty, $flip:expr) => {
        impl sealed::Sealed for $name {}

        impl ComplexElement for $name {
            type Real = $real;

            fn real_part(self) -> $real {
                self.re
            }

            fn imag_part(self) -> $real {
                self.im
            }

            fn from_real_imag(re: $real, im: $real) -> Self {
                Self { re, im }
            }

            fn negated(self) -> Self {
                let flip = $flip;
                Self {
                    re: flip(self.re),
                    im: flip(self.im),
                }
            }

            fn conjugated(self) -> Self {
                let flip = $flip;
                Self {
                    re: self.re,
                    im: flip(self.im),
                }
            }
        }
    };
}

element_impl!(Complex32, f32, |x: f32| f32::from_bits(
    x.to_bits() ^ 0x8000_0000
));
element_impl!(Complex64, f64, |x: f64| f64::from_bits(
    x.to_bits() ^ 0x8000_0000_0000_0000
));
element_impl!(ComplexBinary16, u16, |x: u16| x ^ 0x8000);
element_impl!(ComplexBfloat16, u16, |x: u16| x ^ 0x8000);

fn collect<T, U>(values: &[T], mut f: impl FnMut(&T) -> U) -> Result<Vec<U>, ReferenceError> {
    let mut out = Vec::new();
    out.try_reserve_exact(values.len())
        .map_err(|_| ReferenceError::AllocationFailed)?;
    out.extend(values.iter().map(&mut f));
    Ok(out)
}

/// 各要素の両成分の符号のビットを反転した列を返す。
///
/// ```
/// use fandhe_silicon_core::complex::Complex32;
/// use fandhe_silicon_core::parity::complex_reference::negate;
/// let out = negate(&[Complex32 { re: 1.0, im: -0.0 }]).unwrap();
/// assert_eq!(out[0].re, -1.0);
/// assert_eq!(out[0].im.to_bits(), 0);
/// ```
pub fn negate<T: ComplexElement>(values: &[T]) -> Result<Vec<T>, ReferenceError> {
    collect(values, |v| v.negated())
}

/// 各要素の虚部の符号のビットだけを反転した列を返す。
///
/// ```
/// use fandhe_silicon_core::complex::Complex32;
/// use fandhe_silicon_core::parity::complex_reference::conjugate;
/// let out = conjugate(&[Complex32 { re: 1.0, im: 2.0 }]).unwrap();
/// assert_eq!((out[0].re, out[0].im), (1.0, -2.0));
/// ```
pub fn conjugate<T: ComplexElement>(values: &[T]) -> Result<Vec<T>, ReferenceError> {
    collect(values, |v| v.conjugated())
}

/// 各要素の実部をそのまま取り出した列を返す。
///
/// ```
/// use fandhe_silicon_core::complex::Complex64;
/// use fandhe_silicon_core::parity::complex_reference::real_parts;
/// let out = real_parts(&[Complex64 { re: 3.0, im: 4.0 }]).unwrap();
/// assert_eq!(out, vec![3.0]);
/// ```
pub fn real_parts<T: ComplexElement>(values: &[T]) -> Result<Vec<T::Real>, ReferenceError> {
    collect(values, |v| v.real_part())
}

/// 各要素の虚部をそのまま取り出した列を返す。
///
/// ```
/// use fandhe_silicon_core::complex::Complex64;
/// use fandhe_silicon_core::parity::complex_reference::imag_parts;
/// let out = imag_parts(&[Complex64 { re: 3.0, im: 4.0 }]).unwrap();
/// assert_eq!(out, vec![4.0]);
/// ```
pub fn imag_parts<T: ComplexElement>(values: &[T]) -> Result<Vec<T::Real>, ReferenceError> {
    collect(values, |v| v.imag_part())
}

/// 実部の列と虚部の列から、成分をそのまま置いた複素数の列を返す。
///
/// 2 つの列の長さが違うときは、確保の前に `ReferenceError::LengthMismatch`（`input` は `"im"`）を返す。
///
/// ```
/// use fandhe_silicon_core::complex::Complex32;
/// use fandhe_silicon_core::parity::complex_reference::from_parts;
/// let out = from_parts::<Complex32>(&[1.0, 2.0], &[3.0, 4.0]).unwrap();
/// assert_eq!((out[1].re, out[1].im), (2.0, 4.0));
/// assert!(from_parts::<Complex32>(&[1.0], &[]).is_err());
/// ```
pub fn from_parts<T: ComplexElement>(
    re: &[T::Real],
    im: &[T::Real],
) -> Result<Vec<T>, ReferenceError> {
    if re.len() != im.len() {
        return Err(ReferenceError::LengthMismatch {
            input: "im",
            expected: re.len(),
            actual: im.len(),
        });
    }
    let mut out = Vec::new();
    out.try_reserve_exact(re.len())
        .map_err(|_| ReferenceError::AllocationFailed)?;
    out.extend(re.iter().zip(im).map(|(&r, &i)| T::from_real_imag(r, i)));
    Ok(out)
}

/// 比較・四則・絶対値の要素ごとの計算。この crate の外では実装できない。
///
/// ```
/// use fandhe_silicon_core::complex::Complex32;
/// use fandhe_silicon_core::parity::complex_reference::ComplexArithmetic;
/// let a = Complex32 { re: 1.0, im: 2.0 };
/// let b = Complex32 { re: 3.0, im: 4.0 };
/// let p = a.multiplied(b);
/// assert_eq!((p.re, p.im), (-5.0, 10.0));
/// assert_eq!(b.magnitude(), 5.0);
/// ```
pub trait ComplexArithmetic: ComplexElement {
    /// 実部どうしと虚部どうしが両方とも IEEE の意味で等しいとき真を返す。NaN の成分があれば偽。
    fn equals(self, other: Self) -> bool;
    /// 成分ごとの和を返す。
    fn added(self, other: Self) -> Self;
    /// 成分ごとの差を返す。
    fn subtracted(self, other: Self) -> Self;
    /// `(a·c − b·d, a·d + b·c)` を、積と和を別々に計算して返す。
    fn multiplied(self, other: Self) -> Self;
    /// `|c| >= |d|` で 2 通りに分ける除算の値を返す。除数が 0 でも失敗にせず、式どおりの値を返す。
    fn divided(self, other: Self) -> Self;
    /// 絶対値を同じ精度の実数で返す。
    ///
    /// 両成分が 0 なら `+0`、無限大を含めば `+∞`、そうでなく NaN を含めば NaN、
    /// それ以外は大きいほうの成分で割ってから計算するので桁あふれしにくい。
    fn magnitude(self) -> Self::Real;
}

macro_rules! arithmetic_impl {
    ($name:ty, $calc:ty, $widen:expr, $narrow:expr) => {
        impl ComplexArithmetic for $name {
            fn equals(self, other: Self) -> bool {
                let w = $widen;
                w(self.re) == w(other.re) && w(self.im) == w(other.im)
            }

            fn added(self, other: Self) -> Self {
                let (w, n) = ($widen, $narrow);
                Self {
                    re: n(w(self.re) + w(other.re)),
                    im: n(w(self.im) + w(other.im)),
                }
            }

            fn subtracted(self, other: Self) -> Self {
                let (w, n) = ($widen, $narrow);
                Self {
                    re: n(w(self.re) - w(other.re)),
                    im: n(w(self.im) - w(other.im)),
                }
            }

            fn multiplied(self, other: Self) -> Self {
                let (w, n) = ($widen, $narrow);
                let (a, b, c, d) = (w(self.re), w(self.im), w(other.re), w(other.im));
                Self {
                    re: n(a * c - b * d),
                    im: n(a * d + b * c),
                }
            }

            fn divided(self, other: Self) -> Self {
                let (w, n) = ($widen, $narrow);
                let (a, b, c, d) = (w(self.re), w(self.im), w(other.re), w(other.im));
                let (re, im): ($calc, $calc) = if c.abs() >= d.abs() {
                    let r = d / c;
                    let e = c + d * r;
                    ((a + b * r) / e, (b - a * r) / e)
                } else {
                    let r = c / d;
                    let e = c * r + d;
                    ((a * r + b) / e, (b * r - a) / e)
                };
                Self {
                    re: n(re),
                    im: n(im),
                }
            }

            fn magnitude(self) -> Self::Real {
                let (w, n) = ($widen, $narrow);
                let (a, b): ($calc, $calc) = (w(self.re), w(self.im));
                let m: $calc = if a == 0.0 && b == 0.0 {
                    0.0
                } else if a.is_infinite() || b.is_infinite() {
                    <$calc>::INFINITY
                } else if a.is_nan() || b.is_nan() {
                    <$calc>::NAN
                } else {
                    let s = a.abs().max(b.abs());
                    let (x, y) = (a / s, b / s);
                    s * (x * x + y * y).sqrt()
                };
                n(m)
            }
        }
    };
}

arithmetic_impl!(Complex32, f32, |x: f32| x, |x: f32| x);
arithmetic_impl!(Complex64, f64, |x: f64| x, |x: f64| x);
arithmetic_impl!(
    ComplexBinary16,
    f32,
    |x: u16| binary16_bits_to_f32(x),
    |x: f32| f32_to_binary16_bits(x)
);
arithmetic_impl!(
    ComplexBfloat16,
    f32,
    |x: u16| bfloat16_bits_to_f32(x),
    |x: f32| f32_to_bfloat16_bits(x)
);

fn zip_collect<T: Copy, U>(
    a: &[T],
    b: &[T],
    mut f: impl FnMut(T, T) -> U,
) -> Result<Vec<U>, ReferenceError> {
    if a.len() != b.len() {
        return Err(ReferenceError::LengthMismatch {
            input: "b",
            expected: a.len(),
            actual: b.len(),
        });
    }
    let mut out = Vec::new();
    out.try_reserve_exact(a.len())
        .map_err(|_| ReferenceError::AllocationFailed)?;
    out.extend(a.iter().zip(b).map(|(&x, &y)| f(x, y)));
    Ok(out)
}

/// 要素ごとに「等しい」を判定した真偽の列を返す。NaN の成分を含めば偽、`+0` と `-0` は等しい。
///
/// 2 つの列の長さが違うときは、確保の前に `ReferenceError::LengthMismatch`（`input` は `"b"`）を返す。
///
/// ```
/// use fandhe_silicon_core::complex::Complex32;
/// use fandhe_silicon_core::parity::complex_reference::equal;
/// let a = [Complex32 { re: 1.0, im: 0.0 }, Complex32 { re: f32::NAN, im: 0.0 }];
/// let b = [Complex32 { re: 1.0, im: -0.0 }, Complex32 { re: f32::NAN, im: 0.0 }];
/// assert_eq!(equal(&a, &b).unwrap(), vec![true, false]);
/// ```
pub fn equal<T: ComplexArithmetic>(a: &[T], b: &[T]) -> Result<Vec<bool>, ReferenceError> {
    zip_collect(a, b, |x, y| x.equals(y))
}

/// 要素ごとに「等しくない」を判定した真偽の列（`equal` の否定）を返す。NaN の成分を含めば真。
///
/// ```
/// use fandhe_silicon_core::complex::Complex32;
/// use fandhe_silicon_core::parity::complex_reference::not_equal;
/// let a = [Complex32 { re: f32::NAN, im: 0.0 }];
/// assert_eq!(not_equal(&a, &a).unwrap(), vec![true]);
/// ```
pub fn not_equal<T: ComplexArithmetic>(a: &[T], b: &[T]) -> Result<Vec<bool>, ReferenceError> {
    zip_collect(a, b, |x, y| !x.equals(y))
}

/// 要素ごとの和の列を返す。長さの違いは `equal` と同じく `LengthMismatch` で返す。
///
/// ```
/// use fandhe_silicon_core::complex::Complex32;
/// use fandhe_silicon_core::parity::complex_reference::add;
/// let out = add(&[Complex32 { re: 1.0, im: 2.0 }], &[Complex32 { re: 3.0, im: 4.0 }]).unwrap();
/// assert_eq!((out[0].re, out[0].im), (4.0, 6.0));
/// ```
pub fn add<T: ComplexArithmetic>(a: &[T], b: &[T]) -> Result<Vec<T>, ReferenceError> {
    zip_collect(a, b, |x, y| x.added(y))
}

/// 要素ごとの差の列を返す。長さの違いは `equal` と同じく `LengthMismatch` で返す。
///
/// ```
/// use fandhe_silicon_core::complex::Complex32;
/// use fandhe_silicon_core::parity::complex_reference::subtract;
/// let out = subtract(&[Complex32 { re: 1.0, im: 2.0 }], &[Complex32 { re: 3.0, im: 4.0 }]).unwrap();
/// assert_eq!((out[0].re, out[0].im), (-2.0, -2.0));
/// ```
pub fn subtract<T: ComplexArithmetic>(a: &[T], b: &[T]) -> Result<Vec<T>, ReferenceError> {
    zip_collect(a, b, |x, y| x.subtracted(y))
}

/// 要素ごとの積の列を返す。長さの違いは `equal` と同じく `LengthMismatch` で返す。
///
/// ```
/// use fandhe_silicon_core::complex::Complex64;
/// use fandhe_silicon_core::parity::complex_reference::multiply;
/// let out = multiply(&[Complex64 { re: 1.0, im: 2.0 }], &[Complex64 { re: 3.0, im: 4.0 }]).unwrap();
/// assert_eq!((out[0].re, out[0].im), (-5.0, 10.0));
/// ```
pub fn multiply<T: ComplexArithmetic>(a: &[T], b: &[T]) -> Result<Vec<T>, ReferenceError> {
    zip_collect(a, b, |x, y| x.multiplied(y))
}

/// 要素ごとの商の列を返す。除数が 0 でも失敗にせず、NaN を含みうる値を返す。
///
/// ```
/// use fandhe_silicon_core::complex::Complex32;
/// use fandhe_silicon_core::parity::complex_reference::divide;
/// let out = divide(&[Complex32 { re: 2.0, im: 4.0 }], &[Complex32 { re: 1.0, im: 1.0 }]).unwrap();
/// assert_eq!((out[0].re, out[0].im), (3.0, 1.0));
/// ```
pub fn divide<T: ComplexArithmetic>(a: &[T], b: &[T]) -> Result<Vec<T>, ReferenceError> {
    zip_collect(a, b, |x, y| x.divided(y))
}

/// 各要素の絶対値を同じ精度の実数で並べた列を返す。
///
/// ```
/// use fandhe_silicon_core::complex::Complex32;
/// use fandhe_silicon_core::parity::complex_reference::abs;
/// let out = abs(&[Complex32 { re: 3.0, im: 4.0 }]).unwrap();
/// assert_eq!(out, vec![5.0]);
/// ```
pub fn abs<T: ComplexArithmetic>(values: &[T]) -> Result<Vec<T::Real>, ReferenceError> {
    collect(values, |v| v.magnitude())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bfloat16_round_trips_all_patterns() {
        for bits in 0..=u16::MAX {
            let back = f32_to_bfloat16_bits(bfloat16_bits_to_f32(bits));
            let is_nan = bfloat16_bits_to_f32(bits).is_nan();
            if is_nan {
                assert!(bfloat16_bits_to_f32(back).is_nan(), "{bits:#06x}");
            }
            assert_eq!(back, bits, "{bits:#06x}");
        }
    }

    #[test]
    fn bfloat16_rounding_cases() {
        let r = |b: u32| f32_to_bfloat16_bits(f32::from_bits(b));
        assert_eq!(r(0x3f80_8000), 0x3f80);
        assert_eq!(r(0x3f81_8000), 0x3f82);
        assert_eq!(r(0x3f80_8001), 0x3f81);
        assert_eq!(r(0x3f80_7fff), 0x3f80);
        assert_eq!(f32_to_bfloat16_bits(f32::MAX), 0x7f80);
        assert_eq!(f32_to_bfloat16_bits(f32::NEG_INFINITY), 0xff80);
        assert_eq!(f32_to_bfloat16_bits(-0.0), 0x8000);
        let nan = f32::from_bits(0x7f80_0001);
        assert!(bfloat16_bits_to_f32(f32_to_bfloat16_bits(nan)).is_nan());
        assert!(bfloat16_bits_to_f32(r(0xffff_ffff)).is_nan());
    }

    #[test]
    fn sign_flip_bits_and_edge_cases() {
        let v = Complex32 {
            re: f32::from_bits(0x7fc0_1234),
            im: f32::from_bits(0x0000_0001),
        };
        let n = negate(&[v]).unwrap();
        assert_eq!(n[0].re.to_bits(), 0xffc0_1234);
        assert_eq!(n[0].im.to_bits(), 0x8000_0001);
        let c = conjugate(&[v]).unwrap();
        assert_eq!(c[0].re.to_bits(), 0x7fc0_1234);
        assert_eq!(c[0].im.to_bits(), 0x8000_0001);

        let h = ComplexBfloat16 {
            re: 0x0000,
            im: 0x3f80,
        };
        let n = negate(&[h]).unwrap();
        assert_eq!((n[0].re, n[0].im), (0x8000, 0xbf80));

        let w = Complex64 { re: -0.0, im: 0.0 };
        let c = conjugate(&[w]).unwrap();
        assert_eq!((c[0].re.to_bits(), c[0].im.to_bits()), (1 << 63, 1 << 63));

        assert!(negate::<Complex32>(&[]).unwrap().is_empty());
        assert!(real_parts::<ComplexBinary16>(&[]).unwrap().is_empty());
        assert!(from_parts::<Complex64>(&[], &[]).unwrap().is_empty());
        assert_eq!(
            from_parts::<ComplexBinary16>(&[1, 2], &[3]).unwrap_err(),
            ReferenceError::LengthMismatch {
                input: "im",
                expected: 2,
                actual: 1
            }
        );
    }
}

#[cfg(test)]
mod arithmetic_tests {
    use super::*;

    fn t<T: ComplexElement>(v: &[T]) -> Vec<(T::Real, T::Real)> {
        v.iter().map(|x| (x.real_part(), x.imag_part())).collect()
    }

    fn c32(re: f32, im: f32) -> Complex32 {
        Complex32 { re, im }
    }

    fn h(re: f32, im: f32) -> ComplexBinary16 {
        ComplexBinary16 {
            re: f32_to_binary16_bits(re),
            im: f32_to_binary16_bits(im),
        }
    }

    fn b(re: f32, im: f32) -> ComplexBfloat16 {
        ComplexBfloat16 {
            re: f32_to_bfloat16_bits(re),
            im: f32_to_bfloat16_bits(im),
        }
    }

    #[test]
    fn four_operations_by_hand() {
        let (x, y) = (c32(1.0, 2.0), c32(3.0, 4.0));
        assert_eq!(t(&add(&[x], &[y]).unwrap()), vec![(4.0, 6.0)]);
        assert_eq!(t(&subtract(&[x], &[y]).unwrap()), vec![(-2.0, -2.0)]);
        assert_eq!(t(&multiply(&[x], &[y]).unwrap()), vec![(-5.0, 10.0)]);
        let n = c32(2.0, 4.0);
        let q = divide(&[n], &[c32(1.0, 1.0)]).unwrap();
        assert_eq!(t(&q), vec![(3.0, 1.0)]);
        let q = divide(&[n], &[c32(1.0, 2.0)]).unwrap();
        assert_eq!(t(&q), vec![(2.0, 0.0)]);
        let w = |re: f64, im: f64| Complex64 { re, im };
        let m = multiply(&[w(1.0, 2.0)], &[w(3.0, 4.0)]).unwrap();
        assert_eq!(t(&m), vec![(-5.0, 10.0)]);
        let q = divide(&[w(2.0, 4.0)], &[w(1.0, 2.0)]).unwrap();
        assert_eq!(t(&q), vec![(2.0, 0.0)]);
    }

    #[test]
    fn narrow_types_round_once() {
        let (fx, fy) = (c32(1.5, 2.25), c32(3.0, 0.75));
        let (x, y) = (h(1.5, 2.25), h(3.0, 0.75));
        let m = multiply(&[x], &[y]).unwrap();
        let f = multiply(&[fx], &[fy]).unwrap()[0];
        assert_eq!(t(&m), t(&[h(f.re, f.im)]));
        let d = divide(&[x], &[y]).unwrap();
        let f = divide(&[fx], &[fy]).unwrap()[0];
        assert_eq!(t(&d), t(&[h(f.re, f.im)]));
        let (x, y) = (b(1.5, 2.25), b(3.0, 0.75));
        let m = multiply(&[x], &[y]).unwrap();
        let f = multiply(&[fx], &[fy]).unwrap()[0];
        assert_eq!(t(&m), t(&[b(f.re, f.im)]));
        assert_eq!(
            abs(&[h(3.0, 4.0)]).unwrap(),
            vec![f32_to_binary16_bits(5.0)]
        );
        assert_eq!(
            abs(&[b(3.0, 4.0)]).unwrap(),
            vec![f32_to_bfloat16_bits(5.0)]
        );
    }

    #[test]
    fn divide_by_zero_returns_values() {
        let out = divide(&[c32(1.0, 0.0)], &[c32(0.0, 0.0)]).unwrap();
        assert!(out[0].re.is_nan() || out[0].re.is_infinite());
        let out = divide(&[c32(0.0, 0.0)], &[c32(0.0, 0.0)]).unwrap();
        assert!(out[0].re.is_nan() && out[0].im.is_nan());
    }

    #[test]
    fn abs_special_cases() {
        let out = abs(&[
            c32(0.0, -0.0),
            c32(f32::INFINITY, f32::NAN),
            c32(f32::NAN, 0.0),
            c32(f32::NAN, 1.0),
            c32(3.0, 4.0),
            c32(1e30, 1e30),
        ])
        .unwrap();
        assert_eq!(out[0].to_bits(), 0);
        assert_eq!(out[1], f32::INFINITY);
        assert!(out[2].is_nan() && out[3].is_nan());
        assert_eq!(out[4], 5.0);
        assert!(out[5].is_finite() && out[5] > 1.4e30);
    }

    #[test]
    fn equality_and_length_checks() {
        let a = [c32(1.0, 0.0), c32(f32::NAN, 0.0), c32(1.0, 2.0)];
        let z = [c32(1.0, -0.0), c32(f32::NAN, 0.0), c32(1.0, 3.0)];
        assert_eq!(equal(&a, &z).unwrap(), vec![true, false, false]);
        assert_eq!(not_equal(&a, &z).unwrap(), vec![false, true, true]);
        assert_eq!(equal(&[h(1.0, 2.0)], &[h(1.0, 2.0)]).unwrap(), vec![true]);
        assert_eq!(
            add(&[c32(1.0, 1.0); 2], &[c32(1.0, 1.0)]).unwrap_err(),
            ReferenceError::LengthMismatch {
                input: "b",
                expected: 2,
                actual: 1
            }
        );
        assert!(add::<Complex32>(&[], &[]).unwrap().is_empty());
        assert!(abs::<Complex64>(&[]).unwrap().is_empty());
    }
}
