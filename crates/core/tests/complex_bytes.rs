//! 複素数の値の型のバイト列の往復と、実部・虚部の取り出しの試験（TASK-2742 の 4/6）。
//!
//! feature `test-support` の裏の参照を使う。成分の比べはビット列で行い、許容は使わない。

use fandhe_silicon_core::complex::{Complex32, Complex64, ComplexBfloat16, ComplexBinary16};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::parity::complex_reference::{
    ComplexElement, from_parts, imag_parts, real_parts,
};
use fandhe_silicon_core::parity::cpu_reference::ReferenceError;

/// 成分をビット列へ写す（比較用）。
trait Bits: Copy {
    fn bits(self) -> u64;
}
impl Bits for f32 {
    fn bits(self) -> u64 {
        u64::from(self.to_bits())
    }
}
impl Bits for f64 {
    fn bits(self) -> u64 {
        self.to_bits()
    }
}
impl Bits for u16 {
    fn bits(self) -> u64 {
        u64::from(self)
    }
}

/// 4 型に共通の、バイト列の口と入力の列。
trait Wire: ComplexElement
where
    Self::Real: Bits,
{
    const SIZE: usize;
    /// 特殊値を含む成分の列。
    fn samples() -> Vec<Self::Real>;
    fn to_bytes(self) -> Vec<u8>;
    fn from_bytes(bytes: &[u8]) -> Self;
    fn slice_to_bytes(values: &[Self]) -> Vec<u8>;
    fn slice_from_bytes(bytes: &[u8]) -> Result<Vec<Self>, ContractError>;
    /// 成分の little endian のバイト列。
    fn real_bytes(x: Self::Real) -> Vec<u8>;
}

macro_rules! wire_impl {
    ($t:ty, $real:ty, $samples:expr, $rb:expr) => {
        impl Wire for $t {
            const SIZE: usize = <$t>::BYTE_SIZE;
            fn samples() -> Vec<$real> {
                $samples
            }
            fn to_bytes(self) -> Vec<u8> {
                self.to_le_bytes().to_vec()
            }
            fn from_bytes(bytes: &[u8]) -> Self {
                <$t>::from_le_bytes(bytes.try_into().unwrap())
            }
            fn slice_to_bytes(values: &[Self]) -> Vec<u8> {
                <$t>::slice_to_le_bytes(values)
            }
            fn slice_from_bytes(bytes: &[u8]) -> Result<Vec<Self>, ContractError> {
                <$t>::slice_from_le_bytes(bytes)
            }
            fn real_bytes(x: $real) -> Vec<u8> {
                ($rb)(x)
            }
        }
    };
}

wire_impl!(
    Complex32,
    f32,
    vec![
        1.5,
        0.0,
        -0.0,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::from_bits(0x7fc0_1234),
        f32::from_bits(0xffc0_0001),
        f32::from_bits(1),
        f32::MAX,
        f32::MIN,
    ],
    |x: f32| x.to_le_bytes().to_vec()
);
wire_impl!(
    Complex64,
    f64,
    vec![
        1.5,
        0.0,
        -0.0,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::from_bits(0x7ff8_0000_0000_1234),
        f64::from_bits(0xfff8_0000_0000_0001),
        f64::from_bits(1),
        f64::MAX,
        f64::MIN,
    ],
    |x: f64| x.to_le_bytes().to_vec()
);
wire_impl!(
    ComplexBinary16,
    u16,
    vec![
        0x3c00, 0x0000, 0x8000, 0x7c00, 0xfc00, 0x7e12, 0xfe01, 0x0001, 0x7bff, 0xfbff
    ],
    |x: u16| x.to_le_bytes().to_vec()
);
wire_impl!(
    ComplexBfloat16,
    u16,
    vec![
        0x3f80, 0x0000, 0x8000, 0x7f80, 0xff80, 0x7fc1, 0xffc2, 0x0001, 0x7f7f, 0xff7f
    ],
    |x: u16| x.to_le_bytes().to_vec()
);

/// 各成分が実部・虚部の両方の位置に入る列を作る。
fn values<T: Wire>() -> Vec<T>
where
    T::Real: Bits,
{
    let s = T::samples();
    let n = s.len();
    (0..n)
        .map(|i| T::from_real_imag(s[i], s[(i + 3) % n]))
        .collect()
}

fn parts<T: ComplexElement>(v: T) -> (u64, u64)
where
    T::Real: Bits,
{
    (v.real_part().bits(), v.imag_part().bits())
}

fn assert_same<T: ComplexElement>(actual: &[T], expected: &[T])
where
    T::Real: Bits,
{
    assert_eq!(actual.len(), expected.len());
    for (a, e) in actual.iter().zip(expected) {
        assert_eq!(parts(*a), parts(*e));
    }
}

fn round_trip<T: Wire>(sizes: usize)
where
    T::Real: Bits,
{
    assert_eq!(T::SIZE, sizes);
    let vs = values::<T>();
    let mut joined = Vec::new();
    for v in &vs {
        let bytes = v.to_bytes();
        assert_eq!(bytes.len(), T::SIZE);
        let mut expected = T::real_bytes(v.real_part());
        expected.extend(T::real_bytes(v.imag_part()));
        assert_eq!(bytes, expected);
        assert_eq!(parts(T::from_bytes(&bytes)), parts(*v));
        joined.extend(bytes);
    }
    assert_eq!(T::slice_to_bytes(&vs), joined);
    assert_same(&T::slice_from_bytes(&joined).unwrap(), &vs);
}

// TENSOR-38
#[test]
fn complex_bytes_round_trip() {
    round_trip::<Complex32>(8);
    round_trip::<Complex64>(16);
    round_trip::<ComplexBinary16>(4);
    round_trip::<ComplexBfloat16>(4);
}

fn length_cases<T: Wire>()
where
    T::Real: Bits,
{
    for len in [1, T::SIZE - 1, T::SIZE + 1] {
        let r = T::slice_from_bytes(&vec![0u8; len]);
        assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{len}");
    }
    assert!(T::slice_from_bytes(&[]).unwrap().is_empty());
    assert!(T::slice_to_bytes(&[]).is_empty());
}

// TENSOR-38
#[test]
fn complex_slice_bytes_length_cases() {
    length_cases::<Complex32>();
    length_cases::<Complex64>();
    length_cases::<ComplexBinary16>();
    length_cases::<ComplexBfloat16>();
}

fn extract<T: Wire>()
where
    T::Real: Bits,
{
    let vs = values::<T>();
    let re = real_parts(&vs).unwrap();
    let im = imag_parts(&vs).unwrap();
    for (i, v) in vs.iter().enumerate() {
        assert_eq!(re[i].bits(), v.real_part().bits());
        assert_eq!(im[i].bits(), v.imag_part().bits());
    }
    assert_same(&from_parts::<T>(&re, &im).unwrap(), &vs);

    // 実数の列から作って取り出す。
    let s = T::samples();
    let shifted: Vec<T::Real> = s.iter().rev().copied().collect();
    let built = from_parts::<T>(&s, &shifted).unwrap();
    let re2 = real_parts(&built).unwrap();
    let im2 = imag_parts(&built).unwrap();
    for i in 0..s.len() {
        assert_eq!(re2[i].bits(), s[i].bits());
        assert_eq!(im2[i].bits(), shifted[i].bits());
    }

    // 空の入力は空の出力。
    assert!(real_parts::<T>(&[]).unwrap().is_empty());
    assert!(imag_parts::<T>(&[]).unwrap().is_empty());
    assert!(from_parts::<T>(&[], &[]).unwrap().is_empty());

    let err = from_parts::<T>(&s, &s[..1]);
    assert!(matches!(
        err,
        Err(ReferenceError::LengthMismatch { input: "im", .. })
    ));
}

// TENSOR-41
#[test]
fn complex_parts_extract_exactly() {
    extract::<Complex32>();
    extract::<Complex64>();
    extract::<ComplexBinary16>();
    extract::<ComplexBfloat16>();
}
