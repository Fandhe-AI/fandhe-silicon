//! 複素数の bfloat16 の変換と、符号反転・共役・実部と虚部の取り出し・組み立ての CPU 参照（TASK-2742 のポインタ）。
//!
//! 符号反転と共役は符号のビットの整数演算だけで行い、取り出しと組み立ては成分のビット列をそのまま写す。
//! 入力の長さが 0 のときは空の出力を返す。出力の領域は確保に失敗しても panic せず `ReferenceError` で返す。
//! feature `test-support` の裏にだけ公開される。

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
