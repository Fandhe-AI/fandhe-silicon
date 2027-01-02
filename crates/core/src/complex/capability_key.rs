//! 複素数の演算の能力の問合せの鍵（TASK-2803）。用途の区分と成分の精度の組ごとに 1 つ。
//!
//! 鍵があることは、その演算を使えることを意味しない。値は問合せの結果で決まる。

use super::{ComplexClass, ComplexPrecision};
use crate::capability::FeatureId;

/// 成分が binary16 の複素数の、読み出し・書き込み・取り出し・組み立ての鍵。
pub const COMPLEX_CORE_F16: FeatureId = FeatureId("cap:COMPLEX_CORE_F16");

/// 成分が bfloat16 の複素数の、読み出し・書き込み・取り出し・組み立ての鍵。
pub const COMPLEX_CORE_BF16: FeatureId = FeatureId("cap:COMPLEX_CORE_BF16");

/// 成分が f32 の複素数の、読み出し・書き込み・取り出し・組み立ての鍵。
pub const COMPLEX_CORE_F32: FeatureId = FeatureId("cap:COMPLEX_CORE_F32");

/// 成分が f64 の複素数の、読み出し・書き込み・取り出し・組み立ての鍵。
pub const COMPLEX_CORE_F64: FeatureId = FeatureId("cap:COMPLEX_CORE_F64");

/// 成分が binary16 の複素数の、比較の鍵。
pub const COMPLEX_COMPARE_F16: FeatureId = FeatureId("cap:COMPLEX_COMPARE_F16");

/// 成分が bfloat16 の複素数の、比較の鍵。
pub const COMPLEX_COMPARE_BF16: FeatureId = FeatureId("cap:COMPLEX_COMPARE_BF16");

/// 成分が f32 の複素数の、比較の鍵。
pub const COMPLEX_COMPARE_F32: FeatureId = FeatureId("cap:COMPLEX_COMPARE_F32");

/// 成分が f64 の複素数の、比較の鍵。
pub const COMPLEX_COMPARE_F64: FeatureId = FeatureId("cap:COMPLEX_COMPARE_F64");

/// 成分が binary16 の複素数の、四則・符号反転・共役・絶対値の鍵。
pub const COMPLEX_MATH_F16: FeatureId = FeatureId("cap:COMPLEX_MATH_F16");

/// 成分が bfloat16 の複素数の、四則・符号反転・共役・絶対値の鍵。
pub const COMPLEX_MATH_BF16: FeatureId = FeatureId("cap:COMPLEX_MATH_BF16");

/// 成分が f32 の複素数の、四則・符号反転・共役・絶対値の鍵。
pub const COMPLEX_MATH_F32: FeatureId = FeatureId("cap:COMPLEX_MATH_F32");

/// 成分が f64 の複素数の、四則・符号反転・共役・絶対値の鍵。
pub const COMPLEX_MATH_F64: FeatureId = FeatureId("cap:COMPLEX_MATH_F64");

/// このモジュールの鍵の一覧。順は区分の順、その中で精度の順。
pub const COMPLEX_CAPABILITY_KEYS: &[FeatureId] = &[
    COMPLEX_CORE_F16,
    COMPLEX_CORE_BF16,
    COMPLEX_CORE_F32,
    COMPLEX_CORE_F64,
    COMPLEX_COMPARE_F16,
    COMPLEX_COMPARE_BF16,
    COMPLEX_COMPARE_F32,
    COMPLEX_COMPARE_F64,
    COMPLEX_MATH_F16,
    COMPLEX_MATH_BF16,
    COMPLEX_MATH_F32,
    COMPLEX_MATH_F64,
];

/// 区分と精度の組の鍵を返す。
///
/// ```
/// use fandhe_silicon_core::complex::{ComplexClass, ComplexPrecision, complex_feature};
/// let key = complex_feature(ComplexClass::Math, ComplexPrecision::F32);
/// assert_eq!(key.0, "cap:COMPLEX_MATH_F32");
/// ```
pub const fn complex_feature(class: ComplexClass, precision: ComplexPrecision) -> FeatureId {
    match (class, precision) {
        (ComplexClass::Core, ComplexPrecision::F16) => COMPLEX_CORE_F16,
        (ComplexClass::Core, ComplexPrecision::Bf16) => COMPLEX_CORE_BF16,
        (ComplexClass::Core, ComplexPrecision::F32) => COMPLEX_CORE_F32,
        (ComplexClass::Core, ComplexPrecision::F64) => COMPLEX_CORE_F64,
        (ComplexClass::Compare, ComplexPrecision::F16) => COMPLEX_COMPARE_F16,
        (ComplexClass::Compare, ComplexPrecision::Bf16) => COMPLEX_COMPARE_BF16,
        (ComplexClass::Compare, ComplexPrecision::F32) => COMPLEX_COMPARE_F32,
        (ComplexClass::Compare, ComplexPrecision::F64) => COMPLEX_COMPARE_F64,
        (ComplexClass::Math, ComplexPrecision::F16) => COMPLEX_MATH_F16,
        (ComplexClass::Math, ComplexPrecision::Bf16) => COMPLEX_MATH_BF16,
        (ComplexClass::Math, ComplexPrecision::F32) => COMPLEX_MATH_F32,
        (ComplexClass::Math, ComplexPrecision::F64) => COMPLEX_MATH_F64,
    }
}
