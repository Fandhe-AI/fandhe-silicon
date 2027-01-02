//! 複素数の値の型・バイト列の並び・ホストのバイト列との変換（TASK-2742 のポインタ）。
//!
//! 能力の鍵（[`complex_feature`]）、演算を記録先に積む口（[`ComplexOps`]）、その引数の検査（[`validate_complex_operands`]）も持つ。
//!
//! `to_le_bytes`・`from_le_bytes` などで直列化したバイト列の並びは実部、虚部の順で、各成分はリトルエンディアン。
//! 構造体自体のメモリ配置（`repr`）は保証しない。
//! 半精度の 2 型の成分は、それぞれの形式のビット列を `u16` で持つ。

use crate::error::ContractError;

mod capability_key;
mod ops;

pub use capability_key::{
    COMPLEX_CAPABILITY_KEYS, COMPLEX_COMPARE_BF16, COMPLEX_COMPARE_F16, COMPLEX_COMPARE_F32,
    COMPLEX_COMPARE_F64, COMPLEX_CORE_BF16, COMPLEX_CORE_F16, COMPLEX_CORE_F32, COMPLEX_CORE_F64,
    COMPLEX_MATH_BF16, COMPLEX_MATH_F16, COMPLEX_MATH_F32, COMPLEX_MATH_F64, complex_feature,
};
pub use ops::{ComplexBuffer, ComplexOps, ComplexPrecision, validate_complex_operands};

macro_rules! complex_type {
    (
        $(#[$meta:meta])*
        $name:ident, $comp:ty, $n:literal, $half:literal,
        $re:expr, $im:expr, $bytes:expr
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, Default)]
        pub struct $name {
            /// 実部。
            pub re: $comp,
            /// 虚部。
            pub im: $comp,
        }

        impl $name {
            #[doc = concat!("1 要素のバイト数（実部と虚部の合計。`", stringify!($n), "`）。")]
            ///
            /// ```
            #[doc = concat!("use fandhe_silicon_core::complex::", stringify!($name), ";")]
            #[doc = concat!("assert_eq!(", stringify!($name), "::BYTE_SIZE, ", stringify!($n), ");")]
            /// ```
            pub const BYTE_SIZE: usize = $n;

            /// 実部、虚部の順にリトルエンディアンで並べたバイト列を返す。
            ///
            /// ```
            #[doc = concat!("use fandhe_silicon_core::complex::", stringify!($name), ";")]
            #[doc = concat!("let v = ", stringify!($name), " { re: ", stringify!($re), ", im: ", stringify!($im), " };")]
            #[doc = concat!("assert_eq!(v.to_le_bytes(), ", stringify!($bytes), ");")]
            /// ```
            pub fn to_le_bytes(self) -> [u8; $n] {
                let mut out = [0u8; $n];
                out[..$half].copy_from_slice(&self.re.to_le_bytes());
                out[$half..].copy_from_slice(&self.im.to_le_bytes());
                out
            }

            /// 前半を実部、後半を虚部として読む（各成分はリトルエンディアン）。
            ///
            /// ```
            #[doc = concat!("use fandhe_silicon_core::complex::", stringify!($name), ";")]
            #[doc = concat!("let bytes = ", stringify!($bytes), ";")]
            #[doc = concat!("let v = ", stringify!($name), "::from_le_bytes(bytes);")]
            /// assert_eq!(v.to_le_bytes(), bytes);
            /// ```
            pub fn from_le_bytes(bytes: [u8; $n]) -> Self {
                let mut re = [0u8; $half];
                let mut im = [0u8; $half];
                re.copy_from_slice(&bytes[..$half]);
                im.copy_from_slice(&bytes[$half..]);
                Self {
                    re: <$comp>::from_le_bytes(re),
                    im: <$comp>::from_le_bytes(im),
                }
            }

            /// 要素の列を、要素ごとの `to_le_bytes` を順に並べたバイト列へ書き出す。
            ///
            /// 返す長さは `values.len() * BYTE_SIZE`。
            ///
            /// ```
            #[doc = concat!("use fandhe_silicon_core::complex::", stringify!($name), ";")]
            #[doc = concat!("let v = ", stringify!($name), " { re: ", stringify!($re), ", im: ", stringify!($im), " };")]
            #[doc = concat!("let bytes = ", stringify!($name), "::slice_to_le_bytes(&[v, v]);")]
            #[doc = concat!("assert_eq!(bytes.len(), 2 * ", stringify!($name), "::BYTE_SIZE);")]
            /// ```
            pub fn slice_to_le_bytes(values: &[Self]) -> Vec<u8> {
                let mut out = Vec::new();
                if let Some(total) = values.len().checked_mul(Self::BYTE_SIZE) {
                    out.reserve(total);
                }
                for v in values {
                    out.extend_from_slice(&v.to_le_bytes());
                }
                out
            }

            /// バイト列を要素の列へ読み込む。空の入力は空の列を返す。
            ///
            /// # Errors
            ///
            /// 長さが `BYTE_SIZE` の倍数でないとき `ContractError::InvalidArgument`。
            ///
            /// ```
            /// use fandhe_silicon_core::error::ContractError;
            #[doc = concat!("use fandhe_silicon_core::complex::", stringify!($name), ";")]
            #[doc = concat!("let ok = ", stringify!($name), "::slice_from_le_bytes(&", stringify!($bytes), ").unwrap();")]
            /// assert_eq!(ok.len(), 1);
            #[doc = concat!("let bad = ", stringify!($name), "::slice_from_le_bytes(&[0u8; 1]);")]
            /// assert!(matches!(bad, Err(ContractError::InvalidArgument(_))));
            /// ```
            pub fn slice_from_le_bytes(bytes: &[u8]) -> Result<Vec<Self>, ContractError> {
                if bytes.len() % Self::BYTE_SIZE != 0 {
                    return Err(ContractError::InvalidArgument(format!(
                        "byte length {} is not a multiple of the element size {}",
                        bytes.len(),
                        Self::BYTE_SIZE
                    )));
                }
                let mut out = Vec::with_capacity(bytes.len() / Self::BYTE_SIZE);
                for chunk in bytes.chunks_exact(Self::BYTE_SIZE) {
                    let mut arr = [0u8; $n];
                    arr.copy_from_slice(chunk);
                    out.push(Self::from_le_bytes(arr));
                }
                Ok(out)
            }
        }
    };
}

complex_type!(
    /// 単精度の複素数。成分は `f32`。
    Complex32,
    f32,
    8,
    4,
    1.0f32,
    -2.0f32,
    [0u8, 0, 0x80, 0x3f, 0, 0, 0, 0xc0]
);

complex_type!(
    /// 倍精度の複素数。成分は `f64`。
    Complex64,
    f64,
    16,
    8,
    1.0f64,
    -2.0f64,
    [0u8, 0, 0, 0, 0, 0, 0xf0, 0x3f, 0, 0, 0, 0, 0, 0, 0, 0xc0]
);

complex_type!(
    /// 半精度（binary16）の複素数。成分は binary16 のビット列を持つ `u16`。
    ComplexBinary16,
    u16,
    4,
    2,
    0x3c00u16,
    0xc000u16,
    [0u8, 0x3c, 0, 0xc0]
);

complex_type!(
    /// bfloat16 の複素数。成分は bfloat16 のビット列を持つ `u16`。
    ComplexBfloat16,
    u16,
    4,
    2,
    0x3f80u16,
    0xc000u16,
    [0x80u8, 0x3f, 0, 0xc0]
);

/// 複素数の演算の用途の区分。
///
/// ```
/// use fandhe_silicon_core::complex::{ComplexClass, ComplexOp};
/// assert_eq!(ComplexOp::Eq.class(), ComplexClass::Compare);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ComplexClass {
    /// 読み出し・書き込み・実部と虚部の取り出し・組み立て。
    Core,
    /// 等しい・等しくない。
    Compare,
    /// 加減乗除・符号反転・共役・絶対値。
    Math,
}

/// 複素数の演算の種類。
///
/// ```
/// use fandhe_silicon_core::complex::{ComplexClass, ComplexOp};
/// assert_eq!(ComplexOp::Conj.class(), ComplexClass::Math);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ComplexOp {
    /// 読み出し。
    Read,
    /// 書き込み。
    Write,
    /// 実部の取り出し。
    Real,
    /// 虚部の取り出し。
    Imag,
    /// 2 つの実数からの組み立て。
    FromParts,
    /// 等しい。
    Eq,
    /// 等しくない。
    Ne,
    /// 加算。
    Add,
    /// 減算。
    Sub,
    /// 乗算。
    Mul,
    /// 除算。
    Div,
    /// 符号反転。
    Neg,
    /// 共役。
    Conj,
    /// 絶対値。
    Abs,
}

impl ComplexOp {
    /// この演算が属する用途の区分を返す。
    ///
    /// ```
    /// use fandhe_silicon_core::complex::{ComplexClass, ComplexOp};
    /// assert_eq!(ComplexOp::Read.class(), ComplexClass::Core);
    /// assert_eq!(ComplexOp::Abs.class(), ComplexClass::Math);
    /// ```
    pub const fn class(self) -> ComplexClass {
        match self {
            Self::Read | Self::Write | Self::Real | Self::Imag | Self::FromParts => {
                ComplexClass::Core
            }
            Self::Eq | Self::Ne => ComplexClass::Compare,
            Self::Add | Self::Sub | Self::Mul | Self::Div | Self::Neg | Self::Conj | Self::Abs => {
                ComplexClass::Math
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_size_and_layout() {
        assert_eq!(ComplexBinary16::BYTE_SIZE, 4);
        assert_eq!(ComplexBfloat16::BYTE_SIZE, 4);
        assert_eq!(Complex32::BYTE_SIZE, 8);
        assert_eq!(Complex64::BYTE_SIZE, 16);

        let c32 = Complex32 { re: 1.0, im: -2.0 };
        let b = c32.to_le_bytes();
        assert_eq!(&b[..4], &1.0f32.to_le_bytes());
        assert_eq!(&b[4..], &(-2.0f32).to_le_bytes());
        let back = Complex32::from_le_bytes(b);
        assert_eq!(back.re.to_bits(), c32.re.to_bits());
        assert_eq!(back.im.to_bits(), c32.im.to_bits());

        let c64 = Complex64 { re: -0.5, im: 3.25 };
        let b = c64.to_le_bytes();
        assert_eq!(&b[..8], &(-0.5f64).to_le_bytes());
        assert_eq!(&b[8..], &3.25f64.to_le_bytes());
        let back = Complex64::from_le_bytes(b);
        assert_eq!(back.re.to_bits(), c64.re.to_bits());
        assert_eq!(back.im.to_bits(), c64.im.to_bits());

        let h = ComplexBinary16 {
            re: 0x3c00,
            im: 0xc000,
        };
        assert_eq!(h.to_le_bytes(), [0x00, 0x3c, 0x00, 0xc0]);
        let back = ComplexBinary16::from_le_bytes(h.to_le_bytes());
        assert_eq!((back.re, back.im), (0x3c00, 0xc000));

        let g = ComplexBfloat16 {
            re: 0x3f80,
            im: 0xc000,
        };
        assert_eq!(g.to_le_bytes(), [0x80, 0x3f, 0x00, 0xc0]);
        let back = ComplexBfloat16::from_le_bytes(g.to_le_bytes());
        assert_eq!((back.re, back.im), (0x3f80, 0xc000));

        let vals = [c32, Complex32 { re: 0.5, im: 7.0 }];
        let bytes = Complex32::slice_to_le_bytes(&vals);
        assert_eq!(bytes.len(), 2 * Complex32::BYTE_SIZE);
        let back = Complex32::slice_from_le_bytes(&bytes).unwrap();
        assert_eq!(back.len(), 2);
        for (a, b) in vals.iter().zip(back.iter()) {
            assert_eq!(a.re.to_bits(), b.re.to_bits());
            assert_eq!(a.im.to_bits(), b.im.to_bits());
        }
        assert!(Complex32::slice_to_le_bytes(&[]).is_empty());
        assert!(Complex32::slice_from_le_bytes(&[]).unwrap().is_empty());
        assert!(matches!(
            Complex64::slice_from_le_bytes(&[0u8; 17]),
            Err(ContractError::InvalidArgument(_))
        ));
    }

    #[test]
    fn op_classes_cover_all_values() {
        let all = [
            ComplexOp::Read,
            ComplexOp::Write,
            ComplexOp::Real,
            ComplexOp::Imag,
            ComplexOp::FromParts,
            ComplexOp::Eq,
            ComplexOp::Ne,
            ComplexOp::Add,
            ComplexOp::Sub,
            ComplexOp::Mul,
            ComplexOp::Div,
            ComplexOp::Neg,
            ComplexOp::Conj,
            ComplexOp::Abs,
        ];
        let mut counts = [0usize; 3];
        for op in all {
            let expected = match op {
                ComplexOp::Read
                | ComplexOp::Write
                | ComplexOp::Real
                | ComplexOp::Imag
                | ComplexOp::FromParts => ComplexClass::Core,
                ComplexOp::Eq | ComplexOp::Ne => ComplexClass::Compare,
                ComplexOp::Add
                | ComplexOp::Sub
                | ComplexOp::Mul
                | ComplexOp::Div
                | ComplexOp::Neg
                | ComplexOp::Conj
                | ComplexOp::Abs => ComplexClass::Math,
            };
            assert_eq!(op.class(), expected);
            counts[match expected {
                ComplexClass::Core => 0,
                ComplexClass::Compare => 1,
                ComplexClass::Math => 2,
            }] += 1;
        }
        assert_eq!(counts, [5, 2, 7]);
    }
}
