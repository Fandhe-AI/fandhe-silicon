//! 数値リテラルの値と定数式の評価（TASK-1618）。
//!
//! 入力は構文木・ソース・名前解決の結果と、型検査の `Checker`。
//! 返すのはスカラー・ベクトル・行列・配列・構造体の値で、定数式でない式は `None`。
//! 扱うもの: リテラル・`const` の参照・単項・二項・型の構築子と変換・添字・メンバー・swizzle・`const_assert`。
//! 組み込み関数の呼び出しの値は `const_builtin` が求める。
//! `override` の値の表を持つ評価器（[`ConstEvaluator::with_override_values`]）だけが、`override` を含む式も評価する。
//! 扱わないもの: 能力の判定。
//! 誤りは固定の英語の句と位置（[`SemanticError`]）で、入力の断片を載せない。
//! 値の要素・評価の手数・参照の深さに上限があり、確保の前に照らす。panic しない。
//! crate の中だけにあり、`check_source`・`check_unit` から呼ばれる。

use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::HashMap;

use super::WgslScalar;
use super::ast::{
    Accessor, BinaryExpression, BinaryOperand, BinaryOperator, Block, CallExpression, ConstDecl,
    Declaration, Expression, ExpressionKind, Ident, Literal, PostfixExpression, Statement,
    StatementKind, TranslationUnit, UnaryExpression, UnaryOperator,
};
use super::builtin_types::result_member;
use super::const_builtin;
use super::lexer::NumberKind;
use super::resolve::{Binding, LocalKind, MAX_REFERENCE_DEPTH, Resolution, SemanticError};
use super::span::Span;
use super::typecheck::{CallTyped, Checker, LocalTypes, Stage, binary_type};
use super::types::{ArrayCount, NamedType, Scalar, Type, VectorSize};

/// 1 つの値のスカラーの数の上限。
pub(crate) const MAX_VALUE_ELEMENTS: u64 = 65_536;
/// 1 つの評価器が数える手数の上限。
pub(crate) const MAX_EVALUATION_STEPS: u64 = 1_048_576;
/// 式の入れ子（`evaluate` の再帰）の上限。スタックを守る。
const MAX_NESTING: usize = 512;

/// 呼び出しの引数の評価の結果（定数の値の並び・全部が定数か・定数の引数の位置と値）。
type EvaluatedArguments = (Vec<ConstValue>, bool, Vec<(usize, ConstValue)>);

const LITERAL_OUTSIDE: &str = "literal is outside the source";
const LITERAL_RANGE: &str = "numeric literal is out of range for its type";
const HEX_FLOAT_INEXACT: &str = "hexadecimal float literal is not exactly representable";
pub(super) const OVERFLOW: &str = "constant expression overflows";
const DIV_ZERO: &str = "division by zero in a constant expression";
const REM_ZERO: &str = "remainder by zero in a constant expression";
const SHIFT_AMOUNT: &str = "shift amount is out of range in a constant expression";
const SHIFT_OVERFLOW: &str = "left shift overflows in a constant expression";
pub(super) const NOT_FINITE: &str = "floating-point result is not finite";
pub(super) const CONVERT_RANGE: &str = "value is out of range for the conversion target";
const INDEX_RANGE: &str = "index is out of range in a constant expression";
const ASSERT_FAILED: &str = "const assertion failed";
const TOO_MANY_ELEMENTS: &str = "constant value has too many elements";
const TOO_MANY_STEPS: &str = "constant evaluation takes too many steps";
const TOO_DEEP: &str = "constant reference chain is too deep";
pub(super) const NOT_CONSTANT: &str = "expression is not a constant expression";
pub(super) const NO_VALUE: &str = "constant expression has no value here";
const SHAPE_MISMATCH: &str = "constant value does not match the shape of the target type";
const COUNT_RANGE: &str = "count must be a positive integer within range";

type Eval<T> = Result<T, SemanticError>;

fn fail<T>(message: &'static str, span: Span) -> Eval<T> {
    Err(SemanticError::new(message, span))
}

// ---- f16 の補助 ----

/// 2 の `k` 乗。`k` は -1074 以上 1023 以下。
pub(super) fn pow2_f64(k: i64) -> f64 {
    if k >= -1022 {
        f64::from_bits(u64::try_from(k + 1023).unwrap_or(0) << 52)
    } else {
        f64::from_bits(1u64 << u32::try_from(k + 1074).unwrap_or(0))
    }
}

/// `f64` を最近接偶数で f16 のビット列へ丸める。非正規化数を保ち、65520 以上は ±Inf、NaN は静かな NaN。
pub(crate) fn f16_bits_from_f64(x: f64) -> u16 {
    if x.is_nan() {
        return 0x7E00;
    }
    let sign: u16 = if x.is_sign_negative() { 0x8000 } else { 0 };
    let abs = x.abs();
    if abs >= 65520.0 {
        return sign | 0x7C00;
    }
    // 非正規化数の範囲（2^-14 未満）は刻みが 2^-24 で、桁上がりが最小の正規数のビットにそのまま続く。
    if abs < pow2_f64(-14) {
        let r = (abs * pow2_f64(24)).round_ties_even();
        return sign | f16_small(r);
    }
    let exponent = i64::try_from((abs.to_bits() >> 52) & 0x7FF).unwrap_or(0) - 1023;
    let r = (abs * pow2_f64(10 - exponent)).round_ties_even();
    let base = u32::try_from(exponent + 15).unwrap_or(0) << 10;
    let mantissa = (r as u32).saturating_sub(1024);
    sign | u16::try_from(base + mantissa).unwrap_or(0x7C00)
}

fn f16_small(r: f64) -> u16 {
    u16::try_from(r as u32).unwrap_or(0x0400)
}

/// f16 のビット列を `f32` へ戻す（正確）。
pub(crate) fn f16_bits_to_f32(bits: u16) -> f32 {
    let sign = u32::from(bits >> 15) << 31;
    let exponent = u32::from((bits >> 10) & 0x1F);
    let fraction = u32::from(bits & 0x3FF);
    if exponent == 0 {
        let magnitude = (fraction as f32) * f32::from_bits(0x3380_0000);
        return if sign == 0 { magnitude } else { -magnitude };
    }
    if exponent == 31 {
        return if fraction != 0 {
            f32::NAN
        } else if sign == 0 {
            f32::INFINITY
        } else {
            f32::NEG_INFINITY
        };
    }
    f32::from_bits(sign | ((exponent + 112) << 23) | (fraction << 13))
}

/// 符号なしの大きさ（無限大は 65536 とみなす）。丸めの隣接値の中点を求めるのに使う。
fn f16_magnitude(bits: u16) -> f64 {
    if bits & 0x7FFF >= 0x7C00 {
        65536.0
    } else {
        f64::from(f16_bits_to_f32(bits & 0x7FFF))
    }
}

// ---- 10 進の厳密な比較（f16 の中点の判定に使う） ----

/// `digits × 10^exp` の形の非負の 10 進数を比べる。
fn cmp_decimal(a: (&[u8], i64), b: (&[u8], i64)) -> Ordering {
    fn normalize(digits: &[u8], exp: i64) -> (&[u8], i64) {
        let start = digits.iter().position(|d| *d != 0).unwrap_or(digits.len());
        let trimmed = digits.get(start..).unwrap_or(&[]);
        let end = trimmed
            .iter()
            .rposition(|d| *d != 0)
            .map_or(0, |position| position + 1);
        let zeros = i64::try_from(trimmed.len() - end).unwrap_or(0);
        (trimmed.get(..end).unwrap_or(&[]), exp.saturating_add(zeros))
    }
    let (da, ea) = normalize(a.0, a.1);
    let (db, eb) = normalize(b.0, b.1);
    match (da.is_empty(), db.is_empty()) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Less,
        (false, true) => return Ordering::Greater,
        (false, false) => {}
    }
    let top_a = i64::try_from(da.len())
        .unwrap_or(i64::MAX)
        .saturating_add(ea);
    let top_b = i64::try_from(db.len())
        .unwrap_or(i64::MAX)
        .saturating_add(eb);
    if top_a != top_b {
        return top_a.cmp(&top_b);
    }
    for i in 0..da.len().max(db.len()) {
        let x = da.get(i).copied().unwrap_or(0);
        let y = db.get(i).copied().unwrap_or(0);
        if x != y {
            return x.cmp(&y);
        }
    }
    Ordering::Equal
}

/// 指数部の綴り（符号つき 10 進）を飽和させて読む。
fn exponent_value(text: &str) -> Option<i64> {
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    if digits.is_empty() {
        return None;
    }
    let mut value: i64 = 0;
    for byte in digits.bytes() {
        let digit = byte.checked_sub(b'0').filter(|d| *d <= 9)?;
        value = value
            .saturating_mul(10)
            .saturating_add(i64::from(digit))
            .min(1 << 31);
    }
    Some(if negative { -value } else { value })
}

/// 10 進の浮動小数の綴りを、数字の列と 10 の指数に分ける。
fn decimal_parts(body: &str) -> Option<(Vec<u8>, i64)> {
    let (mantissa, exponent) = match body.split_once(['e', 'E']) {
        Some((m, e)) => (m, exponent_value(e)?),
        None => (body, 0),
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let mut digits = Vec::with_capacity(int.len() + frac.len());
    for byte in int.bytes().chain(frac.bytes()) {
        digits.push(byte.checked_sub(b'0').filter(|d| *d <= 9)?);
    }
    let scale = i64::try_from(frac.len()).ok()?;
    Some((digits, exponent.checked_sub(scale)?))
}

/// 正の有限な `f64` の厳密な 10 進展開（数字の列と 10 の指数）。
fn exact_decimal(value: f64) -> Option<(Vec<u8>, i64)> {
    let bits = value.to_bits();
    let field = i64::try_from((bits >> 52) & 0x7FF).ok()?;
    let fraction = bits & ((1u64 << 52) - 1);
    let (mut mantissa, mut exponent) = if field == 0 {
        (fraction, -1074)
    } else {
        (fraction | (1u64 << 52), field - 1075)
    };
    if mantissa == 0 {
        return Some((Vec::new(), 0));
    }
    let zeros = mantissa.trailing_zeros();
    mantissa >>= zeros;
    exponent += i64::from(zeros);
    let (integer, scale) = if exponent < 0 {
        let power = 5u128.checked_pow(u32::try_from(-exponent).ok()?)?;
        (u128::from(mantissa).checked_mul(power)?, exponent)
    } else {
        let shifted = u128::from(mantissa).checked_shl(u32::try_from(exponent).ok()?)?;
        (shifted, 0)
    };
    let digits = integer
        .to_string()
        .bytes()
        .map(|b| b.wrapping_sub(b'0'))
        .collect();
    Some((digits, scale))
}

/// 10 進の綴りから f16 のビット列を 1 回の丸めで求める。`f64` が中点に当たるときだけ綴りを厳密に比べる。
fn decimal_to_f16_bits(body: &str) -> Option<u16> {
    let x: f64 = body.parse().ok()?;
    if !x.is_finite() {
        return None;
    }
    let rounded = f16_bits_from_f64(x);
    let value = f16_magnitude(rounded);
    if value == x {
        return Some(rounded);
    }
    let (low, high) = if value > x {
        (rounded.checked_sub(1)?, rounded)
    } else {
        (rounded, rounded.checked_add(1)?)
    };
    let middle = (f16_magnitude(low) + f16_magnitude(high)) / 2.0;
    if middle != x {
        return Some(rounded);
    }
    let (digits, exponent) = decimal_parts(body)?;
    let (mid_digits, mid_exponent) = exact_decimal(middle)?;
    Some(
        match cmp_decimal((&digits, exponent), (&mid_digits, mid_exponent)) {
            Ordering::Greater => high,
            Ordering::Less => low,
            Ordering::Equal if low % 2 == 0 => low,
            Ordering::Equal => high,
        },
    )
}

// ---- 値 ----

/// スカラーの値。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ScalarValue {
    /// `bool`。
    Bool(bool),
    /// 抽象の整数。
    AbstractInt(i64),
    /// 抽象の浮動小数。
    AbstractFloat(f64),
    /// `i32`。
    I32(i32),
    /// `u32`。
    U32(u32),
    /// `f32`。
    F32(f32),
    /// `f16`（IEEE 754 のビット列）。
    F16(u16),
    /// `f64`。
    F64(f64),
    /// `i16`。
    I16(i16),
    /// `u16`。
    U16(u16),
    /// `i64`。
    I64(i64),
    /// `u64`。
    U64(u64),
}

fn concrete(w: WgslScalar) -> Scalar {
    Scalar::Concrete(w)
}

/// 整数の型の幅と符号。整数でなければ `None`。
pub(super) fn int_info(s: Scalar) -> Option<(u32, bool)> {
    Some(match s {
        Scalar::AbstractInt => (64, true),
        Scalar::Concrete(w) => match w {
            WgslScalar::I32 => (32, true),
            WgslScalar::U32 => (32, false),
            WgslScalar::I16 => (16, true),
            WgslScalar::U16 => (16, false),
            WgslScalar::I64 => (64, true),
            WgslScalar::U64 => (64, false),
            _ => return None,
        },
        Scalar::AbstractFloat => return None,
    })
}

/// 浮動小数の型の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FloatKind {
    Abstract,
    F64,
    F32,
    F16,
}

pub(super) fn float_kind(s: Scalar) -> Option<FloatKind> {
    Some(match s {
        Scalar::AbstractFloat => FloatKind::Abstract,
        Scalar::Concrete(WgslScalar::F64) => FloatKind::F64,
        Scalar::Concrete(WgslScalar::F32) => FloatKind::F32,
        Scalar::Concrete(WgslScalar::F16) => FloatKind::F16,
        _ => return None,
    })
}

/// 2 の補数で `bits` 幅へ折り返す（`bits` は 64 以下）。
pub(super) fn wrap_int(v: i128, bits: u32, signed: bool) -> i128 {
    let modulus: u128 = 1u128 << bits;
    let low = (v as u128) % modulus;
    if signed && low >= modulus >> 1 {
        (low as i128) - (modulus as i128)
    } else {
        low as i128
    }
}

impl ScalarValue {
    /// 値の型。
    pub(crate) fn scalar(&self) -> Scalar {
        match self {
            Self::Bool(_) => concrete(WgslScalar::Bool),
            Self::AbstractInt(_) => Scalar::AbstractInt,
            Self::AbstractFloat(_) => Scalar::AbstractFloat,
            Self::I32(_) => concrete(WgslScalar::I32),
            Self::U32(_) => concrete(WgslScalar::U32),
            Self::F32(_) => concrete(WgslScalar::F32),
            Self::F16(_) => concrete(WgslScalar::F16),
            Self::F64(_) => concrete(WgslScalar::F64),
            Self::I16(_) => concrete(WgslScalar::I16),
            Self::U16(_) => concrete(WgslScalar::U16),
            Self::I64(_) => concrete(WgslScalar::I64),
            Self::U64(_) => concrete(WgslScalar::U64),
        }
    }

    pub(super) fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub(super) fn as_int(&self) -> Option<i128> {
        Some(match *self {
            Self::AbstractInt(v) | Self::I64(v) => i128::from(v),
            Self::I32(v) => i128::from(v),
            Self::U32(v) => i128::from(v),
            Self::I16(v) => i128::from(v),
            Self::U16(v) => i128::from(v),
            Self::U64(v) => i128::from(v),
            _ => return None,
        })
    }

    pub(super) fn as_float(&self) -> Option<f64> {
        Some(match *self {
            Self::AbstractFloat(v) | Self::F64(v) => v,
            Self::F32(v) => f64::from(v),
            Self::F16(bits) => f64::from(f16_bits_to_f32(bits)),
            _ => return None,
        })
    }

    /// 整数の型 `kind` の値。範囲の外なら `None`。
    pub(super) fn from_int(kind: Scalar, v: i128) -> Option<Self> {
        match kind {
            Scalar::AbstractInt => i64::try_from(v).ok().map(Self::AbstractInt),
            Scalar::Concrete(WgslScalar::I32) => i32::try_from(v).ok().map(Self::I32),
            Scalar::Concrete(WgslScalar::U32) => u32::try_from(v).ok().map(Self::U32),
            Scalar::Concrete(WgslScalar::I16) => i16::try_from(v).ok().map(Self::I16),
            Scalar::Concrete(WgslScalar::U16) => u16::try_from(v).ok().map(Self::U16),
            Scalar::Concrete(WgslScalar::I64) => i64::try_from(v).ok().map(Self::I64),
            Scalar::Concrete(WgslScalar::U64) => u64::try_from(v).ok().map(Self::U64),
            _ => None,
        }
    }

    /// 浮動小数の型 `kind` の値へ丸める。浮動小数の型でなければ `None`。
    pub(super) fn from_float(kind: Scalar, x: f64) -> Option<Self> {
        Some(match float_kind(kind)? {
            FloatKind::Abstract => Self::AbstractFloat(x),
            FloatKind::F64 => Self::F64(x),
            FloatKind::F32 => Self::F32(x as f32),
            FloatKind::F16 => Self::F16(f16_bits_from_f64(x)),
        })
    }

    fn zero(kind: Scalar) -> Option<Self> {
        if kind == concrete(WgslScalar::Bool) {
            return Some(Self::Bool(false));
        }
        Self::from_int(kind, 0).or_else(|| Self::from_float(kind, 0.0))
    }
}

/// 値。ベクトルは成分の列、行列は列の並び。
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ConstValue {
    /// スカラー。
    Scalar(ScalarValue),
    /// ベクトル（2 から 4 成分）。
    Vector(Vec<ScalarValue>),
    /// 行列（列の並び。各列は 2 から 4 成分）。
    Matrix(Vec<Vec<ScalarValue>>),
    /// 配列。
    Array {
        /// 要素の型。
        element: Type,
        /// 要素。
        items: Vec<ConstValue>,
    },
    /// 構造体。
    Struct {
        /// 構造体の宣言の添字。
        decl: u32,
        /// メンバーの値（宣言の順）。
        members: Vec<ConstValue>,
    },
    /// `modf`・`frexp` の結果の構造体（メンバーは `fract` と `whole`・`exp` の順）。
    BuiltinResult {
        /// 結果の型。
        ty: NamedType,
        /// メンバーの値。
        members: Vec<ConstValue>,
    },
}

pub(super) fn vector_size(len: usize) -> Option<VectorSize> {
    match len {
        2 => Some(VectorSize::Two),
        3 => Some(VectorSize::Three),
        4 => Some(VectorSize::Four),
        _ => None,
    }
}

pub(super) fn size_len(size: VectorSize) -> usize {
    match size {
        VectorSize::Two => 2,
        VectorSize::Three => 3,
        VectorSize::Four => 4,
    }
}

impl ConstValue {
    /// 値の型。ベクトル・行列の大きさが 2 から 4 でなければ `None`。
    pub(crate) fn ty(&self) -> Option<Type> {
        Some(match self {
            Self::Scalar(v) => Type::Scalar(v.scalar()),
            Self::Vector(items) => Type::Vector {
                size: vector_size(items.len())?,
                scalar: items.first()?.scalar(),
            },
            Self::Matrix(columns) => {
                let first = columns.first()?;
                Type::Matrix {
                    columns: vector_size(columns.len())?,
                    rows: vector_size(first.len())?,
                    scalar: first.first()?.scalar(),
                }
            }
            Self::Array { element, items } => Type::Array {
                element: Box::new(element.clone()),
                count: ArrayCount::Fixed(u32::try_from(items.len()).ok()?),
            },
            Self::Struct { decl, .. } => Type::Struct(*decl),
            Self::BuiltinResult { ty, .. } => Type::Named(*ty),
        })
    }

    /// 含むスカラーの数。
    pub(crate) fn scalar_count(&self) -> u64 {
        match self {
            Self::Scalar(_) => 1,
            Self::Vector(items) => items.len() as u64,
            Self::Matrix(columns) => columns.iter().map(|c| c.len() as u64).sum(),
            Self::Array { items, .. } => items.iter().map(Self::scalar_count).sum(),
            Self::Struct { members, .. } | Self::BuiltinResult { members, .. } => {
                members.iter().map(Self::scalar_count).sum()
            }
        }
    }
}

// ---- リテラル ----

fn float_from_hex(kind: NumberKind, body: &str) -> Result<ScalarValue, &'static str> {
    if kind == NumberKind::F16 {
        return Err(HEX_FLOAT_INEXACT);
    }
    let (mantissa, exponent) = match body.split_once(['p', 'P']) {
        Some((m, e)) => (m, exponent_value(e).ok_or(HEX_FLOAT_INEXACT)?),
        None => (body, 0),
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let mut nibbles = Vec::with_capacity(int.len() + frac.len());
    for c in int.chars().chain(frac.chars()) {
        let digit = c.to_digit(16).ok_or(HEX_FLOAT_INEXACT)?;
        nibbles.push(digit);
    }
    let lead = nibbles.iter().take_while(|d| **d == 0).count();
    let rest = nibbles.get(lead..).unwrap_or(&[]);
    let trail = rest.iter().rev().take_while(|d| **d == 0).count();
    let core = rest.get(..rest.len() - trail).unwrap_or(&[]);
    let make = |value: f64| {
        if kind == NumberKind::F32 {
            ScalarValue::F32(value as f32)
        } else {
            ScalarValue::AbstractFloat(value)
        }
    };
    if core.is_empty() {
        return Ok(make(0.0));
    }
    if core.len() > 32 {
        return Err(HEX_FLOAT_INEXACT);
    }
    let mut value: u128 = 0;
    for digit in core {
        value = (value << 4) | u128::from(*digit);
    }
    let frac_nibbles = i64::try_from(frac.len()).map_err(|_| HEX_FLOAT_INEXACT)?;
    let trailing = i64::try_from(trail).map_err(|_| HEX_FLOAT_INEXACT)?;
    let mut scale = (trailing - frac_nibbles) * 4;
    let zeros = value.trailing_zeros();
    value >>= zeros;
    scale += i64::from(zeros);
    let bits = i64::from(128 - value.leading_zeros());
    let (precision, max_exp, min_exp) = if kind == NumberKind::F32 {
        (24, 127, -149)
    } else {
        (53, 1023, -1074)
    };
    let total = scale.checked_add(exponent).ok_or(HEX_FLOAT_INEXACT)?;
    if bits > precision || total + bits - 1 > max_exp || total < min_exp {
        return Err(HEX_FLOAT_INEXACT);
    }
    Ok(make((value as f64) * pow2_f64(total)))
}

/// 数値リテラルの綴りから値を求める。型の範囲の外は固定の句で拒否する。
pub(crate) fn literal_value(kind: NumberKind, text: &str) -> Result<ScalarValue, &'static str> {
    let hex = text.starts_with("0x") || text.starts_with("0X");
    let strip = |suffixes: &[char]| text.strip_suffix(suffixes).unwrap_or(text);
    match kind {
        NumberKind::AbstractInt | NumberKind::I32 | NumberKind::U32 => {
            let body = if kind == NumberKind::AbstractInt {
                text
            } else {
                strip(&['i', 'u'])
            };
            let (digits, radix) = if hex {
                (body.get(2..).ok_or(LITERAL_RANGE)?, 16)
            } else {
                (body, 10)
            };
            match kind {
                NumberKind::U32 => u32::from_str_radix(digits, radix)
                    .map(ScalarValue::U32)
                    .map_err(|_| LITERAL_RANGE),
                NumberKind::I32 => i64::from_str_radix(digits, radix)
                    .ok()
                    .and_then(|v| i32::try_from(v).ok())
                    .map(ScalarValue::I32)
                    .ok_or(LITERAL_RANGE),
                _ => i64::from_str_radix(digits, radix)
                    .map(ScalarValue::AbstractInt)
                    .map_err(|_| LITERAL_RANGE),
            }
        }
        NumberKind::AbstractFloat | NumberKind::F32 | NumberKind::F16 => {
            let body = match kind {
                NumberKind::F32 => strip(&['f']),
                NumberKind::F16 => strip(&['h']),
                _ => text,
            };
            if hex {
                return float_from_hex(kind, body.get(2..).ok_or(LITERAL_RANGE)?);
            }
            match kind {
                NumberKind::F32 => body
                    .parse::<f32>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .map(ScalarValue::F32)
                    .ok_or(LITERAL_RANGE),
                NumberKind::F16 => decimal_to_f16_bits(body)
                    .filter(|bits| bits & 0x7FFF < 0x7C00)
                    .map(ScalarValue::F16)
                    .ok_or(LITERAL_RANGE),
                _ => body
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .map(ScalarValue::AbstractFloat)
                    .ok_or(LITERAL_RANGE),
            }
        }
    }
}

// ---- スカラーの変換と演算 ----

/// 整数から、型 `target` に丸めた浮動小数（`f64` の搬送値）。
fn int_to_float(target: Scalar, v: i128) -> f64 {
    if float_kind(target) == Some(FloatKind::F32) {
        f64::from(v as f32)
    } else {
        v as f64
    }
}

fn finite_float(target: Scalar, x: f64) -> Result<ScalarValue, &'static str> {
    let value = ScalarValue::from_float(target, x).ok_or(CONVERT_RANGE)?;
    if value.as_float().is_some_and(f64::is_finite) {
        Ok(value)
    } else {
        Err(CONVERT_RANGE)
    }
}

/// スカラーを `target` へ変換する（構築子の変換。抽象の整数は範囲を照らし、具体の整数はビットを読み替える。
/// 浮動小数から整数は、範囲の外なら境界の値へ寄せる）。
fn convert_scalar(v: &ScalarValue, target: Scalar) -> Result<ScalarValue, &'static str> {
    if v.scalar() == target {
        return Ok(*v);
    }
    if target == concrete(WgslScalar::Bool) {
        let truth = match v.as_int() {
            Some(i) => i != 0,
            None => v.as_float().is_some_and(|x| x != 0.0),
        };
        return Ok(ScalarValue::Bool(truth));
    }
    if let Some(b) = v.as_bool() {
        return if int_info(target).is_some() {
            ScalarValue::from_int(target, i128::from(b)).ok_or(CONVERT_RANGE)
        } else {
            finite_float(target, if b { 1.0 } else { 0.0 })
        };
    }
    if let Some(i) = v.as_int() {
        if let Some((bits, signed)) = int_info(target) {
            let value = if v.scalar() == Scalar::AbstractInt {
                i
            } else {
                wrap_int(i, bits, signed)
            };
            return ScalarValue::from_int(target, value).ok_or(CONVERT_RANGE);
        }
        return finite_float(target, int_to_float(target, i));
    }
    let x = v.as_float().ok_or(CONVERT_RANGE)?;
    if let Some((bits, signed)) = int_info(target) {
        let value = float_to_int_clamped(x, float_precision(v.scalar()), bits, signed);
        return ScalarValue::from_int(target, value).ok_or(CONVERT_RANGE);
    }
    finite_float(target, x)
}

/// 浮動小数の元の型の仮数の幅（暗黙の先頭の 1 を含む）。
fn float_precision(source: Scalar) -> u32 {
    match float_kind(source) {
        Some(FloatKind::F16) => 11,
        Some(FloatKind::F32) => 24,
        _ => 53,
    }
}

/// 0 の方向へ切り捨てた値が整数の型の範囲の外なら、変換先と元の型の両方で
/// 正確に表せる最も近い境界の値へ寄せる。`precision` は元の型の仮数の幅。
fn float_to_int_clamped(x: f64, precision: u32, bits: u32, signed: bool) -> i128 {
    let magnitude_bits = if signed { bits - 1 } else { bits };
    let max: i128 = if magnitude_bits > precision {
        (1i128 << magnitude_bits) - (1i128 << (magnitude_bits - precision))
    } else {
        (1i128 << magnitude_bits) - 1
    };
    let min: i128 = if signed {
        -(1i128 << magnitude_bits)
    } else {
        0
    };
    let t = x.trunc();
    if t >= max as f64 {
        max
    } else if t <= min as f64 {
        min
    } else {
        t as i128
    }
}

/// 自動の変換。抽象の葉だけを変える。
fn auto_leaf(v: &ScalarValue, target: Scalar) -> Result<ScalarValue, &'static str> {
    if v.scalar().is_abstract() && v.scalar() != target {
        convert_scalar(v, target)
    } else {
        Ok(*v)
    }
}

fn apply64(op: BinaryOperator, a: f64, b: f64) -> Result<f64, &'static str> {
    Ok(match op {
        BinaryOperator::Add => a + b,
        BinaryOperator::Subtract => a - b,
        BinaryOperator::Multiply => a * b,
        BinaryOperator::Divide => a / b,
        BinaryOperator::Modulo => a % b,
        _ => return Err(NO_VALUE),
    })
}

fn apply32(op: BinaryOperator, a: f32, b: f32) -> Result<f32, &'static str> {
    Ok(match op {
        BinaryOperator::Add => a + b,
        BinaryOperator::Subtract => a - b,
        BinaryOperator::Multiply => a * b,
        BinaryOperator::Divide => a / b,
        BinaryOperator::Modulo => a % b,
        _ => return Err(NO_VALUE),
    })
}

/// 浮動小数の 1 演算。その型で丸め、有限でなければ拒否する。
pub(super) fn float_arith(
    kind: FloatKind,
    op: BinaryOperator,
    a: f64,
    b: f64,
) -> Result<f64, &'static str> {
    let result = match kind {
        FloatKind::Abstract | FloatKind::F64 => apply64(op, a, b)?,
        FloatKind::F32 => f64::from(apply32(op, a as f32, b as f32)?),
        FloatKind::F16 => {
            let wide = f64::from(apply32(op, a as f32, b as f32)?);
            f64::from(f16_bits_to_f32(f16_bits_from_f64(wide)))
        }
    };
    if result.is_finite() {
        Ok(result)
    } else {
        Err(NOT_FINITE)
    }
}

/// 整数の加減乗除・剰余・ビット演算。抽象は溢れを拒否し、具体は折り返す。
fn int_arith(
    common: Scalar,
    op: BinaryOperator,
    x: i128,
    y: i128,
) -> Result<ScalarValue, &'static str> {
    let (bits, signed) = int_info(common).ok_or(NO_VALUE)?;
    let abstract_int = common == Scalar::AbstractInt;
    let finish = |v: i128, wrap: bool| {
        let value = if wrap && !abstract_int {
            wrap_int(v, bits, signed)
        } else {
            v
        };
        ScalarValue::from_int(common, value).ok_or(OVERFLOW)
    };
    match op {
        BinaryOperator::Add => finish(x + y, true),
        BinaryOperator::Subtract => finish(x - y, true),
        BinaryOperator::Multiply => finish(x.wrapping_mul(y), true),
        BinaryOperator::Divide => {
            if y == 0 {
                return Err(DIV_ZERO);
            }
            finish(x / y, false)
        }
        BinaryOperator::Modulo => {
            if y == 0 {
                return Err(REM_ZERO);
            }
            let minimum = if signed { -(1i128 << (bits - 1)) } else { 0 };
            if signed && x == minimum && y == -1 {
                return Err(OVERFLOW);
            }
            finish(x % y, false)
        }
        BinaryOperator::And => finish(x & y, true),
        BinaryOperator::Or => finish(x | y, true),
        BinaryOperator::Xor => finish(x ^ y, true),
        _ => Err(NO_VALUE),
    }
}

/// シフト。右の量は負なら拒否する。
fn shift_arith(
    op: BinaryOperator,
    left: &ScalarValue,
    right: &ScalarValue,
) -> Result<ScalarValue, &'static str> {
    let kind = left.scalar();
    let (bits, signed) = int_info(kind).ok_or(NO_VALUE)?;
    let x = left.as_int().ok_or(NO_VALUE)?;
    let amount = right.as_int().ok_or(NO_VALUE)?;
    if amount < 0 {
        return Err(SHIFT_AMOUNT);
    }
    let abstract_int = kind == Scalar::AbstractInt;
    if op == BinaryOperator::ShiftRight {
        if !abstract_int && amount >= i128::from(bits) {
            return Err(SHIFT_AMOUNT);
        }
        let by = u32::try_from(amount.min(127)).map_err(|_| SHIFT_AMOUNT)?;
        return ScalarValue::from_int(kind, x >> by).ok_or(OVERFLOW);
    }
    if !abstract_int && amount >= i128::from(bits) {
        return Err(SHIFT_AMOUNT);
    }
    if signed {
        let magnitude = if x < 0 { !x } else { x };
        let used = 128 - magnitude.leading_zeros();
        let spare = i128::from(bits) - i128::from(used);
        if spare <= amount {
            return Err(SHIFT_OVERFLOW);
        }
        let by = u32::try_from(amount).map_err(|_| SHIFT_AMOUNT)?;
        return ScalarValue::from_int(kind, x << by).ok_or(SHIFT_OVERFLOW);
    }
    let by = u32::try_from(amount).map_err(|_| SHIFT_AMOUNT)?;
    let shifted = (x as u128) << by;
    let value = i128::try_from(shifted).map_err(|_| SHIFT_OVERFLOW)?;
    ScalarValue::from_int(kind, value).ok_or(SHIFT_OVERFLOW)
}

fn compare(
    op: BinaryOperator,
    a: &ScalarValue,
    b: &ScalarValue,
) -> Result<ScalarValue, &'static str> {
    let ordering = if let (Some(x), Some(y)) = (a.as_int(), b.as_int()) {
        x.cmp(&y)
    } else if let (Some(x), Some(y)) = (a.as_float(), b.as_float()) {
        x.partial_cmp(&y).ok_or(NOT_FINITE)?
    } else if let (Some(x), Some(y)) = (a.as_bool(), b.as_bool()) {
        if !matches!(op, BinaryOperator::Equal | BinaryOperator::NotEqual) {
            return Err(NO_VALUE);
        }
        x.cmp(&y)
    } else {
        return Err(NO_VALUE);
    };
    Ok(ScalarValue::Bool(match op {
        BinaryOperator::Equal => ordering == Ordering::Equal,
        BinaryOperator::NotEqual => ordering != Ordering::Equal,
        BinaryOperator::LessThan => ordering == Ordering::Less,
        BinaryOperator::LessThanEqual => ordering != Ordering::Greater,
        BinaryOperator::GreaterThan => ordering == Ordering::Greater,
        BinaryOperator::GreaterThanEqual => ordering != Ordering::Less,
        _ => return Err(NO_VALUE),
    }))
}

/// 2 つのスカラーの二項演算。両方とも `common`（シフトは左の型と右の整数）にそろっている。
pub(super) fn leaf_op(
    op: BinaryOperator,
    common: Scalar,
    a: &ScalarValue,
    b: &ScalarValue,
) -> Result<ScalarValue, &'static str> {
    match op {
        BinaryOperator::Equal
        | BinaryOperator::NotEqual
        | BinaryOperator::LessThan
        | BinaryOperator::LessThanEqual
        | BinaryOperator::GreaterThan
        | BinaryOperator::GreaterThanEqual => compare(op, a, b),
        BinaryOperator::ShiftLeft | BinaryOperator::ShiftRight => shift_arith(op, a, b),
        BinaryOperator::ShortCircuitAnd | BinaryOperator::ShortCircuitOr => {
            let (x, y) = (a.as_bool().ok_or(NO_VALUE)?, b.as_bool().ok_or(NO_VALUE)?);
            Ok(ScalarValue::Bool(
                if op == BinaryOperator::ShortCircuitAnd {
                    x && y
                } else {
                    x || y
                },
            ))
        }
        _ => {
            if let (Some(x), Some(y)) = (a.as_bool(), b.as_bool()) {
                return match op {
                    BinaryOperator::And => Ok(ScalarValue::Bool(x & y)),
                    BinaryOperator::Or => Ok(ScalarValue::Bool(x | y)),
                    _ => Err(NO_VALUE),
                };
            }
            if let (Some(x), Some(y)) = (a.as_int(), b.as_int()) {
                return int_arith(common, op, x, y);
            }
            let kind = float_kind(common).ok_or(NO_VALUE)?;
            let (x, y) = (a.as_float().ok_or(NO_VALUE)?, b.as_float().ok_or(NO_VALUE)?);
            let result = float_arith(kind, op, x, y)?;
            ScalarValue::from_float(common, result).ok_or(NO_VALUE)
        }
    }
}

fn unary_leaf(op: UnaryOperator, v: &ScalarValue) -> Result<ScalarValue, &'static str> {
    use ScalarValue as V;
    Ok(match (op, *v) {
        (UnaryOperator::Negation, V::AbstractInt(x)) => {
            V::AbstractInt(x.checked_neg().ok_or(OVERFLOW)?)
        }
        (UnaryOperator::Negation, V::I32(x)) => V::I32(x.wrapping_neg()),
        (UnaryOperator::Negation, V::I16(x)) => V::I16(x.wrapping_neg()),
        (UnaryOperator::Negation, V::I64(x)) => V::I64(x.wrapping_neg()),
        (UnaryOperator::Negation, V::AbstractFloat(x)) => V::AbstractFloat(-x),
        (UnaryOperator::Negation, V::F64(x)) => V::F64(-x),
        (UnaryOperator::Negation, V::F32(x)) => V::F32(-x),
        (UnaryOperator::Negation, V::F16(bits)) => V::F16(bits ^ 0x8000),
        (UnaryOperator::LogicalNot, V::Bool(b)) => V::Bool(!b),
        (UnaryOperator::Complement, V::AbstractInt(x)) => V::AbstractInt(!x),
        (UnaryOperator::Complement, V::I32(x)) => V::I32(!x),
        (UnaryOperator::Complement, V::U32(x)) => V::U32(!x),
        (UnaryOperator::Complement, V::I16(x)) => V::I16(!x),
        (UnaryOperator::Complement, V::U16(x)) => V::U16(!x),
        (UnaryOperator::Complement, V::I64(x)) => V::I64(!x),
        (UnaryOperator::Complement, V::U64(x)) => V::U64(!x),
        _ => return Err(NO_VALUE),
    })
}

// ---- ベクトル・行列の演算の下ごしらえ ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shape {
    Scalar,
    Vector(usize),
    /// 列数と行数。
    Matrix(usize, usize),
}

/// 形と、列優先に並べた成分。
pub(super) struct Flat {
    pub(super) shape: Shape,
    pub(super) leaves: Vec<ScalarValue>,
}

pub(super) fn flatten(v: &ConstValue) -> Option<Flat> {
    Some(match v {
        ConstValue::Scalar(s) => Flat {
            shape: Shape::Scalar,
            leaves: vec![*s],
        },
        ConstValue::Vector(items) => Flat {
            shape: Shape::Vector(items.len()),
            leaves: items.clone(),
        },
        ConstValue::Matrix(columns) => Flat {
            shape: Shape::Matrix(columns.len(), columns.first()?.len()),
            leaves: columns.iter().flatten().copied().collect(),
        },
        _ => return None,
    })
}

pub(super) fn rebuild(shape: Shape, leaves: Vec<ScalarValue>) -> Option<ConstValue> {
    match shape {
        Shape::Scalar => match leaves.as_slice() {
            [one] => Some(ConstValue::Scalar(*one)),
            _ => None,
        },
        Shape::Vector(n) => (leaves.len() == n).then_some(ConstValue::Vector(leaves)),
        Shape::Matrix(columns, rows) => {
            if leaves.len() != columns.checked_mul(rows)? || rows == 0 {
                return None;
            }
            Some(ConstValue::Matrix(
                leaves
                    .chunks_exact(rows)
                    .map(<[ScalarValue]>::to_vec)
                    .collect(),
            ))
        }
    }
}

/// 項ごとの乗算と加算を順に行い、毎回有限かを照らす。
pub(super) fn dot<'v>(
    common: Scalar,
    terms: impl Iterator<Item = (&'v ScalarValue, &'v ScalarValue)>,
) -> Result<ScalarValue, &'static str> {
    let mut sum: Option<ScalarValue> = None;
    for (x, y) in terms {
        let product = leaf_op(BinaryOperator::Multiply, common, x, y)?;
        sum = Some(match sum {
            None => product,
            Some(acc) => leaf_op(BinaryOperator::Add, common, &acc, &product)?,
        });
    }
    sum.ok_or(NO_VALUE)
}

/// 行列とベクトル・行列と行列の積。
fn matrix_product(
    common: Scalar,
    a: &Flat,
    b: &Flat,
) -> Result<(Shape, Vec<ScalarValue>), &'static str> {
    fn at(
        flat: &Flat,
        column: usize,
        row: usize,
        rows: usize,
    ) -> Result<&ScalarValue, &'static str> {
        flat.leaves.get(column * rows + row).ok_or(NO_VALUE)
    }
    match (a.shape, b.shape) {
        (Shape::Matrix(c, r), Shape::Vector(n)) if n == c => {
            let mut out = Vec::with_capacity(r);
            for i in 0..r {
                let terms = (0..c)
                    .map(|j| Ok((at(a, j, i, r)?, b.leaves.get(j).ok_or(NO_VALUE)?)))
                    .collect::<Result<Vec<_>, &'static str>>()?;
                out.push(dot(common, terms.into_iter())?);
            }
            Ok((Shape::Vector(r), out))
        }
        (Shape::Vector(n), Shape::Matrix(c, r)) if n == r => {
            let mut out = Vec::with_capacity(c);
            for j in 0..c {
                let terms = (0..r)
                    .map(|i| Ok((a.leaves.get(i).ok_or(NO_VALUE)?, at(b, j, i, r)?)))
                    .collect::<Result<Vec<_>, &'static str>>()?;
                out.push(dot(common, terms.into_iter())?);
            }
            Ok((Shape::Vector(c), out))
        }
        (Shape::Matrix(c1, r1), Shape::Matrix(c2, r2)) if c1 == r2 => {
            let mut out = Vec::with_capacity(c2 * r1);
            for k in 0..c2 {
                for i in 0..r1 {
                    let terms = (0..c1)
                        .map(|j| Ok((at(a, j, i, r1)?, at(b, k, j, r2)?)))
                        .collect::<Result<Vec<_>, &'static str>>()?;
                    out.push(dot(common, terms.into_iter())?);
                }
            }
            Ok((Shape::Matrix(c2, r1), out))
        }
        _ => Err(NO_VALUE),
    }
}

/// 成分ごとの演算。片方がスカラーなら複製する。
fn elementwise(
    op: BinaryOperator,
    common: Scalar,
    a: &Flat,
    b: &Flat,
) -> Result<(Shape, Vec<ScalarValue>), &'static str> {
    let shape = if a.shape == b.shape {
        a.shape
    } else if a.shape == Shape::Scalar {
        b.shape
    } else if b.shape == Shape::Scalar {
        a.shape
    } else {
        return Err(NO_VALUE);
    };
    let n = a.leaves.len().max(b.leaves.len());
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let x = a
            .leaves
            .get(if a.shape == Shape::Scalar { 0 } else { i })
            .ok_or(NO_VALUE)?;
        let y = b
            .leaves
            .get(if b.shape == Shape::Scalar { 0 } else { i })
            .ok_or(NO_VALUE)?;
        out.push(leaf_op(op, common, x, y)?);
    }
    Ok((shape, out))
}

/// swizzle の綴りから成分の位置を求める。
fn swizzle(name: &str) -> Option<Vec<usize>> {
    if !(1..=4).contains(&name.chars().count()) {
        return None;
    }
    for set in ["xyzw", "rgba"] {
        let positions: Option<Vec<usize>> = name.chars().map(|c| set.find(c)).collect();
        if positions.is_some() {
            return positions;
        }
    }
    None
}

// ---- 評価器 ----

/// 定数式の評価器。モジュールの評価の手数・`const` の値の控えを 1 つで持つ。
pub(crate) struct ConstEvaluator<'a> {
    unit: &'a TranslationUnit,
    source: &'a str,
    resolution: &'a Resolution,
    local_consts: HashMap<u32, &'a ConstDecl>,
    module_memo: RefCell<HashMap<u32, ConstValue>>,
    local_memo: RefCell<HashMap<u32, ConstValue>>,
    steps: Cell<u64>,
    local_depth: Cell<usize>,
    nesting: Cell<usize>,
    walking: Cell<bool>,
    walk_position: Cell<usize>,
    /// `override` の宣言の添字から値への表。`None` なら `override` を含む式は値なしになる。
    override_values: Option<RefCell<HashMap<u32, ScalarValue>>>,
}

fn collect_block<'a>(
    block: &'a Block,
    resolution: &Resolution,
    out: &mut HashMap<u32, &'a ConstDecl>,
) {
    for statement in &block.statements {
        collect_statement(statement, resolution, out);
    }
}

fn collect_statement<'a>(
    statement: &'a Statement,
    resolution: &Resolution,
    out: &mut HashMap<u32, &'a ConstDecl>,
) {
    match &statement.kind {
        StatementKind::Const(d) => {
            if let Some(local) = resolution.declared_local(&d.name) {
                out.insert(local, d);
            }
        }
        StatementKind::Block(b) => collect_block(b, resolution, out),
        StatementKind::If(s) => {
            collect_block(&s.body, resolution, out);
            for clause in &s.else_ifs {
                collect_block(&clause.body, resolution, out);
            }
            if let Some(b) = &s.otherwise {
                collect_block(b, resolution, out);
            }
        }
        StatementKind::Switch(s) => {
            for clause in &s.clauses {
                collect_block(&clause.body, resolution, out);
            }
        }
        StatementKind::Loop(s) => {
            collect_block(&s.body, resolution, out);
            if let Some(c) = &s.continuing {
                collect_block(&c.body, resolution, out);
            }
        }
        StatementKind::For(s) => {
            if let Some(init) = &s.initializer {
                collect_statement(init, resolution, out);
            }
            if let Some(update) = &s.update {
                collect_statement(update, resolution, out);
            }
            collect_block(&s.body, resolution, out);
        }
        StatementKind::While(s) => collect_block(&s.body, resolution, out),
        _ => {}
    }
}

impl<'a> ConstEvaluator<'a> {
    /// 評価器を作る。関数の中の `const` の宣言を番号で引ける表にする。
    pub(crate) fn new(
        unit: &'a TranslationUnit,
        source: &'a str,
        resolution: &'a Resolution,
    ) -> Self {
        let mut local_consts = HashMap::new();
        for declaration in &unit.declarations {
            if let Declaration::Function(function) = declaration {
                collect_block(&function.body, resolution, &mut local_consts);
            }
        }
        Self {
            unit,
            source,
            resolution,
            local_consts,
            module_memo: RefCell::new(HashMap::new()),
            local_memo: RefCell::new(HashMap::new()),
            steps: Cell::new(0),
            local_depth: Cell::new(0),
            nesting: Cell::new(0),
            walking: Cell::new(false),
            walk_position: Cell::new(0),
            override_values: None,
        }
    }

    /// `override` の値の表を持つ評価器にする。表は空で始まる。
    pub(super) fn with_override_values(mut self) -> Self {
        self.override_values = Some(RefCell::new(HashMap::new()));
        self
    }

    /// `override`（宣言の添字 `declaration`）の値を表に置く。表が無ければ何もしない。
    pub(super) fn set_override_value(&self, declaration: u32, value: ScalarValue) {
        if let Some(table) = &self.override_values
            && let Ok(mut map) = table.try_borrow_mut()
        {
            map.insert(declaration, value);
        }
    }

    fn override_value(&self, declaration: u32) -> Option<ScalarValue> {
        let table = self.override_values.as_ref()?;
        table.try_borrow().ok()?.get(&declaration).copied()
    }

    /// 段 `stage` の式を評価できるか。表を持つときは `override` を含む式も評価する。
    fn evaluates(&self, stage: Stage) -> bool {
        stage == Stage::Const || (stage == Stage::Override && self.override_values.is_some())
    }

    /// `override` の初期値を評価し、宣言の型 `target` の値にしてスカラーで返す。
    /// 定数式でない・スカラーでない・範囲外のときは `Err`。
    pub(super) fn override_initializer(
        &self,
        checker: &Checker<'_>,
        e: &Expression,
        target: &Type,
    ) -> Eval<ScalarValue> {
        let value = self.constant(checker, &LocalTypes::default(), e)?;
        match self.convert(value, target, e.span)? {
            ConstValue::Scalar(v) => Ok(v),
            _ => fail(NO_VALUE, e.span),
        }
    }

    #[cfg(test)]
    pub(super) fn steps(&self) -> u64 {
        self.steps.get()
    }

    pub(super) fn tick(&self, amount: u64, span: Span) -> Eval<()> {
        let next = self
            .steps
            .get()
            .checked_add(amount)
            .filter(|n| *n <= MAX_EVALUATION_STEPS);
        match next {
            Some(n) => {
                self.steps.set(n);
                Ok(())
            }
            None => fail(TOO_MANY_STEPS, span),
        }
    }

    /// 控えの有無だけを複製なしで調べる。
    fn memo_contains(memo: &RefCell<HashMap<u32, ConstValue>>, key: u32, span: Span) -> Eval<bool> {
        match memo.try_borrow() {
            Ok(map) => Ok(map.contains_key(&key)),
            Err(_) => fail(NO_VALUE, span),
        }
    }

    /// 控えの値を、複製の前に大きさの分の手数を数えてから返す。
    fn memo_get_charged(
        &self,
        memo: &RefCell<HashMap<u32, ConstValue>>,
        key: u32,
        span: Span,
    ) -> Eval<Option<ConstValue>> {
        let Ok(map) = memo.try_borrow() else {
            return fail(NO_VALUE, span);
        };
        match map.get(&key) {
            Some(value) => {
                self.tick(value.scalar_count(), span)?;
                Ok(Some(value.clone()))
            }
            None => Ok(None),
        }
    }

    fn memo_put(
        memo: &RefCell<HashMap<u32, ConstValue>>,
        key: u32,
        value: ConstValue,
        span: Span,
    ) -> Eval<()> {
        match memo.try_borrow_mut() {
            Ok(mut map) => {
                map.insert(key, value);
                Ok(())
            }
            Err(_) => fail(NO_VALUE, span),
        }
    }

    // ---- 型の大きさ・構造体 ----

    fn struct_member_types(&self, checker: &Checker<'_>, decl: u32) -> Eval<Vec<Type>> {
        let found = usize::try_from(decl)
            .ok()
            .and_then(|slot| self.unit.declarations.get(slot));
        let Some(Declaration::Struct(declaration)) = found else {
            return fail(NO_VALUE, Span::new(0, 0));
        };
        declaration
            .members
            .iter()
            .map(|member| checker.type_spec(&member.ty))
            .collect()
    }

    /// 型のスカラーの数。上限を超えたら確保の前に拒否する。
    fn type_scalar_count(&self, checker: &Checker<'_>, ty: &Type, span: Span) -> Eval<u64> {
        let count = match ty {
            Type::Scalar(_) => 1,
            Type::Vector { size, .. } => size_len(*size) as u64,
            Type::Matrix { columns, rows, .. } => (size_len(*columns) * size_len(*rows)) as u64,
            Type::Array {
                element,
                count: ArrayCount::Fixed(n),
            } => self
                .type_scalar_count(checker, element, span)?
                .checked_mul(u64::from(*n))
                .ok_or_else(|| SemanticError::new(TOO_MANY_ELEMENTS, span))?,
            Type::Struct(decl) => {
                let mut total: u64 = 0;
                for member in self.struct_member_types(checker, *decl)? {
                    total = total
                        .checked_add(self.type_scalar_count(checker, &member, span)?)
                        .filter(|t| *t <= MAX_VALUE_ELEMENTS)
                        .ok_or_else(|| SemanticError::new(TOO_MANY_ELEMENTS, span))?;
                }
                total
            }
            _ => return fail(NO_VALUE, span),
        };
        if count > MAX_VALUE_ELEMENTS {
            return fail(TOO_MANY_ELEMENTS, span);
        }
        Ok(count)
    }

    fn zero(&self, checker: &Checker<'_>, ty: &Type, span: Span) -> Eval<ConstValue> {
        let leaf =
            |s: Scalar| ScalarValue::zero(s).ok_or_else(|| SemanticError::new(NO_VALUE, span));
        Ok(match ty {
            Type::Scalar(s) => ConstValue::Scalar(leaf(*s)?),
            Type::Vector { size, scalar } => {
                ConstValue::Vector(vec![leaf(*scalar)?; size_len(*size)])
            }
            Type::Matrix {
                columns,
                rows,
                scalar,
            } => ConstValue::Matrix(vec![
                vec![leaf(*scalar)?; size_len(*rows)];
                size_len(*columns)
            ]),
            Type::Array {
                element,
                count: ArrayCount::Fixed(n),
            } => {
                let item = self.zero(checker, element, span)?;
                let n =
                    usize::try_from(*n).map_err(|_| SemanticError::new(TOO_MANY_ELEMENTS, span))?;
                ConstValue::Array {
                    element: (**element).clone(),
                    items: vec![item; n],
                }
            }
            Type::Struct(decl) => {
                let mut members = Vec::new();
                for member in self.struct_member_types(checker, *decl)? {
                    members.push(self.zero(checker, &member, span)?);
                }
                ConstValue::Struct {
                    decl: *decl,
                    members,
                }
            }
            _ => return fail(NO_VALUE, span),
        })
    }

    // ---- 変換 ----

    /// 自動の変換。値の抽象の葉を `target` の葉へ具体化し、範囲を照らす。具体の葉は変えない。
    pub(crate) fn convert(&self, value: ConstValue, target: &Type, span: Span) -> Eval<ConstValue> {
        self.tick(value.scalar_count(), span)?;
        self.convert_uncounted(value, target, span)
    }

    /// 手数を数えない変換の本体。入れ子の配列は外側で一度だけ数える。
    fn convert_uncounted(&self, value: ConstValue, target: &Type, span: Span) -> Eval<ConstValue> {
        let leaf =
            |v: &ScalarValue, t: Scalar| auto_leaf(v, t).map_err(|m| SemanticError::new(m, span));
        match (value, target) {
            (ConstValue::Scalar(v), Type::Scalar(t)) => Ok(ConstValue::Scalar(leaf(&v, *t)?)),
            (ConstValue::Vector(items), Type::Vector { size, scalar }) => {
                if items.len() != size_len(*size) {
                    return fail(SHAPE_MISMATCH, span);
                }
                Ok(ConstValue::Vector(
                    items
                        .iter()
                        .map(|v| leaf(v, *scalar))
                        .collect::<Eval<Vec<_>>>()?,
                ))
            }
            (
                ConstValue::Matrix(columns),
                Type::Matrix {
                    columns: c,
                    rows,
                    scalar,
                },
            ) => {
                if columns.len() != size_len(*c)
                    || columns.iter().any(|col| col.len() != size_len(*rows))
                {
                    return fail(SHAPE_MISMATCH, span);
                }
                let mut out = Vec::with_capacity(columns.len());
                for column in &columns {
                    out.push(
                        column
                            .iter()
                            .map(|v| leaf(v, *scalar))
                            .collect::<Eval<Vec<_>>>()?,
                    );
                }
                Ok(ConstValue::Matrix(out))
            }
            (ConstValue::Array { items, .. }, Type::Array { element, count }) => {
                if let ArrayCount::Fixed(n) = count
                    && usize::try_from(*n).ok() != Some(items.len())
                {
                    return fail(SHAPE_MISMATCH, span);
                }
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(self.convert_uncounted(item, element, span)?);
                }
                Ok(ConstValue::Array {
                    element: (**element).clone(),
                    items: out,
                })
            }
            (v @ ConstValue::Struct { .. }, Type::Struct(_)) => Ok(v),
            (v @ ConstValue::BuiltinResult { .. }, Type::Named(n)) => match &v {
                ConstValue::BuiltinResult { ty, .. } if ty == n => Ok(v),
                _ => fail(SHAPE_MISMATCH, span),
            },
            _ => fail(SHAPE_MISMATCH, span),
        }
    }

    // ---- 評価の入口 ----

    /// 式を評価する。定数式でなければ `None`。子は必ず 1 回評価し、その誤りを先に返す。
    pub(crate) fn evaluate(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        e: &Expression,
    ) -> Eval<Option<ConstValue>> {
        let depth = self.nesting.get();
        if depth >= MAX_NESTING {
            return fail(TOO_DEEP, e.span);
        }
        self.nesting.set(depth + 1);
        let result = self.evaluate_inner(checker, locals, e);
        self.nesting.set(depth);
        result
    }

    /// 定数式として評価する。定数式でなければ拒否する。
    pub(crate) fn constant(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        e: &Expression,
    ) -> Eval<ConstValue> {
        self.evaluate(checker, locals, e)?
            .ok_or_else(|| SemanticError::new(NOT_CONSTANT, e.span))
    }

    fn evaluate_inner(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        e: &Expression,
    ) -> Eval<Option<ConstValue>> {
        self.tick(1, e.span)?;
        match &e.kind {
            ExpressionKind::Literal(literal) => self.evaluate_literal(e, literal),
            ExpressionKind::Identifier(ident) => {
                self.identifier(checker, locals, &ident.name, e.span)
            }
            ExpressionKind::Paren(inner) => self.evaluate(checker, locals, inner),
            ExpressionKind::Unary(u) => self.evaluate_unary(checker, locals, u),
            ExpressionKind::Binary(b) => self.evaluate_binary(checker, locals, e, b),
            ExpressionKind::Call(call) => self.call(checker, locals, call),
            ExpressionKind::Postfix(p) => self.evaluate_postfix(checker, locals, p),
        }
    }

    /// リテラルの値。`evaluate_inner` から呼ばれる。再帰の道の枠に腕の局所変数を重ねないため別の関数にしてある。
    #[inline(never)]
    fn evaluate_literal(&self, e: &Expression, literal: &Literal) -> Eval<Option<ConstValue>> {
        match literal {
            Literal::Bool(b) => Ok(Some(ConstValue::Scalar(ScalarValue::Bool(*b)))),
            Literal::Number(kind) => {
                let text = e
                    .text(self.source)
                    .ok_or_else(|| SemanticError::new(LITERAL_OUTSIDE, e.span))?;
                let value =
                    literal_value(*kind, text).map_err(|m| SemanticError::new(m, e.span))?;
                Ok(Some(ConstValue::Scalar(value)))
            }
        }
    }

    /// 単項式の評価。
    /// `evaluate_inner` から呼ばれる。
    #[inline(never)]
    fn evaluate_unary(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        u: &UnaryExpression,
    ) -> Eval<Option<ConstValue>> {
        let mut current = self.evaluate(checker, locals, &u.operand)?;
        for operation in u.operators.iter().rev() {
            if matches!(
                operation.operator,
                UnaryOperator::Indirection | UnaryOperator::AddressOf
            ) {
                current = None;
                continue;
            }
            if let Some(value) = current {
                current = Some(self.unary(operation.operator, value, operation.operator_span)?);
            }
        }
        Ok(current)
    }

    /// 二項式の評価。`evaluate_inner` から呼ばれる。
    /// 左辺の再帰の枠を小さく保つため、左辺を評価したらすぐ `binary_rest` へ渡す。
    #[inline(never)]
    fn evaluate_binary(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        e: &Expression,
        b: &BinaryExpression,
    ) -> Eval<Option<ConstValue>> {
        let current = self.evaluate(checker, locals, &b.first)?;
        self.binary_rest(checker, locals, e, b, current)
    }

    /// 二項式の左辺 `current` の後ろの演算を順に畳む。`evaluate_binary` から呼ばれる。
    /// 右辺の再帰の道の上にあるので、演算ごとの畳み込みは `fold_operands` に出して枠を小さく保つ。
    #[inline(never)]
    fn binary_rest(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        e: &Expression,
        b: &BinaryExpression,
        mut current: Option<ConstValue>,
    ) -> Eval<Option<ConstValue>> {
        let mut left_ty = checker.value(locals, &b.first)?.ty;
        for operand in &b.rest {
            let right_ty = checker.value(locals, &operand.operand)?.ty;
            let operator_ty = binary_type(operand.operator, &left_ty, &right_ty);
            // 短絡: 左辺で決まるときは右辺を評価しない。右辺が定数式のときだけ左辺の値を保つ。
            let decided = matches!(
                (operand.operator, &current),
                (
                    BinaryOperator::ShortCircuitAnd,
                    Some(ConstValue::Scalar(ScalarValue::Bool(false)))
                ) | (
                    BinaryOperator::ShortCircuitOr,
                    Some(ConstValue::Scalar(ScalarValue::Bool(true)))
                )
            );
            if decided {
                let stage = checker.value(locals, &operand.operand)?.stage;
                if !self.evaluates(stage) {
                    current = None;
                }
                continue;
            }
            let right = self.evaluate(checker, locals, &operand.operand)?;
            current = self.fold_operands(operand, (&left_ty, &right_ty), e.span, current, right)?;
            left_ty = operator_ty.unwrap_or(left_ty);
        }
        Ok(current)
    }

    /// 左右の値を二項演算に畳む。片方だけが定数なら、その値が相手の型の葉へ入るかを照らして `None` を返す。
    /// `binary_rest` から呼ばれる。
    #[inline(never)]
    fn fold_operands(
        &self,
        operand: &BinaryOperand,
        (left_ty, right_ty): (&Type, &Type),
        span: Span,
        left: Option<ConstValue>,
        right: Option<ConstValue>,
    ) -> Eval<Option<ConstValue>> {
        match (left, right) {
            (Some(l), Some(r)) => Ok(Some(self.binary(
                operand.operator,
                operand.operator_span,
                l,
                r,
            )?)),
            (Some(l), None) => {
                self.operand_range(operand.operator, &l, left_ty, right_ty, false, span)?;
                Ok(None)
            }
            (None, Some(r)) => {
                self.operand_range(operand.operator, &r, right_ty, left_ty, true, span)?;
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    /// 添字・メンバー参照の評価。`evaluate_inner` から呼ばれる。
    #[inline(never)]
    fn evaluate_postfix(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        p: &PostfixExpression,
    ) -> Eval<Option<ConstValue>> {
        let current = self.evaluate(checker, locals, &p.base)?;
        self.postfix_rest(checker, locals, p, current)
    }

    /// 基底の値 `current` に添字・メンバーの参照を順に当てる。`evaluate_postfix` から呼ばれる。
    /// 基底の再帰の枠を小さく保つため、基底を評価したらすぐここへ渡す。
    #[inline(never)]
    fn postfix_rest(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        p: &PostfixExpression,
        mut current: Option<ConstValue>,
    ) -> Eval<Option<ConstValue>> {
        for accessor in &p.accessors {
            match accessor {
                Accessor::Index { index: ie, span } => {
                    let index = self.evaluate(checker, locals, ie)?;
                    current = match (current, index) {
                        (Some(base), Some(i)) => {
                            // 定数でない添字の前に、抽象の基底は具体の型へ変換する。
                            let base = if checker.value(locals, ie)?.stage == Stage::Const {
                                base
                            } else {
                                match base.ty() {
                                    Some(ty) => self.convert(base, &ty.concretize(), *span)?,
                                    None => base,
                                }
                            };
                            Some(self.index(base, &i, *span)?)
                        }
                        (None, Some(i)) => {
                            // 定数でない基底への定数の添字は、具体の整数型へ入る値かを照らす。
                            let ty = checker.value(locals, ie)?.ty.concretize();
                            self.convert(i, &ty, ie.span)?;
                            None
                        }
                        _ => None,
                    };
                }
                Accessor::Member(name) => {
                    current = match current {
                        Some(base) => Some(self.member(base, name)?),
                        None => None,
                    };
                }
            }
        }
        Ok(current)
    }

    /// 片方の被演算子だけが定数式のとき、その値を相手の具体の型の葉へ変換できるか照らす。
    /// 式全体は定数式でなくても、`x + -1`（`x: u32`）のような範囲外を拒否する。
    /// シフトは右辺を `u32`、左辺を演算の結果の型の葉へ変換できるかを照らす。
    fn operand_range(
        &self,
        op: BinaryOperator,
        constant: &ConstValue,
        constant_ty: &Type,
        other_ty: &Type,
        constant_is_right: bool,
        span: Span,
    ) -> Eval<()> {
        if matches!(op, BinaryOperator::ShiftLeft | BinaryOperator::ShiftRight) {
            // 右辺は `u32` の葉へ、左辺は演算の結果の型の葉（右辺が具体なら抽象整数は `i32`）へ入るかを照らす。
            let target = if constant_is_right {
                Some(Scalar::Concrete(WgslScalar::U32))
            } else {
                binary_type(op, constant_ty, other_ty).and_then(|t| t.leaf_scalar())
            };
            if let (Some(target), Some(flat)) = (target, flatten(constant)) {
                for leaf in &flat.leaves {
                    auto_leaf(leaf, target).map_err(|m| SemanticError::new(m, span))?;
                }
            }
            return Ok(());
        }
        let (Some(a), Some(b)) = (constant_ty.leaf_scalar(), other_ty.leaf_scalar()) else {
            return Ok(());
        };
        let Some(common) = a.combine(b) else {
            return Ok(());
        };
        if let Some(flat) = flatten(constant) {
            for leaf in &flat.leaves {
                auto_leaf(leaf, common).map_err(|m| SemanticError::new(m, span))?;
            }
        }
        Ok(())
    }

    fn identifier(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        name: &Ident,
        _span: Span,
    ) -> Eval<Option<ConstValue>> {
        match self.resolution.binding(name) {
            Some(Binding::Module(number)) => {
                let slot = usize::try_from(number).ok();
                match slot.and_then(|s| self.unit.declarations.get(s)) {
                    Some(Declaration::Const(_)) => {
                        // 手数の計上（複製の大きさ）は module_constant の中で行う。
                        Ok(Some(self.module_constant(checker, number)?))
                    }
                    Some(Declaration::Override(d)) if self.override_values.is_some() => {
                        match self.override_value(number) {
                            Some(value) => Ok(Some(ConstValue::Scalar(value))),
                            None => fail(NO_VALUE, d.span),
                        }
                    }
                    _ => Ok(None),
                }
            }
            Some(Binding::Local(number)) => {
                let kind = self.resolution.local(number).map(|d| d.kind());
                if kind == Some(LocalKind::Const) {
                    Ok(Some(self.local_constant(checker, locals, number)?))
                } else {
                    Ok(None)
                }
            }
            _ => Ok(None),
        }
    }

    // ---- const の値 ----

    fn eval_module_const(&self, checker: &Checker<'_>, index: u32, d: &ConstDecl) -> Eval<()> {
        if Self::memo_contains(&self.module_memo, index, d.span)? {
            return Ok(());
        }
        let value = self.constant(checker, &LocalTypes::default(), &d.initializer)?;
        let value = match &d.ty {
            Some(spec) => self.convert(value, &checker.type_spec(spec)?, d.span)?,
            None => value,
        };
        Self::memo_put(&self.module_memo, index, value, d.span)
    }

    /// モジュールの `const` の値。参照先が先の順に、対象までの `const` を評価して控える。
    pub(crate) fn module_constant(&self, checker: &Checker<'_>, decl: u32) -> Eval<ConstValue> {
        let span = Span::new(0, 0);
        self.tick(1, span)?;
        // 控えの値は複製の前に大きさの分の手数を数える。
        if let Some(value) = self.memo_get_charged(&self.module_memo, decl, span)? {
            return Ok(value);
        }
        if self.walking.get() {
            return fail(NO_VALUE, span);
        }
        self.walking.set(true);
        let walked = self.walk_to(checker, decl);
        self.walking.set(false);
        walked?;
        self.memo_get_charged(&self.module_memo, decl, span)?
            .ok_or_else(|| SemanticError::new(NO_VALUE, span))
    }

    fn walk_to(&self, checker: &Checker<'_>, decl: u32) -> Eval<()> {
        // 評価済みの先頭は走査しない。位置を保ち、走査 1 件ごとに手数を数える。
        let order = self.resolution.order();
        while let Some(&index) = order.get(self.walk_position.get()) {
            self.tick(1, Span::new(0, 0))?;
            let slot = usize::try_from(index).ok();
            if let Some(Declaration::Const(d)) = slot.and_then(|s| self.unit.declarations.get(s)) {
                self.eval_module_const(checker, index, d)?;
            }
            self.walk_position.set(self.walk_position.get() + 1);
            if index == decl {
                break;
            }
        }
        Ok(())
    }

    /// 関数の中の `const` の値。呼び手は文の順に呼ぶ。控えに無い参照は再帰で評価し、深さに上限がある。
    pub(crate) fn local_constant(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        local: u32,
    ) -> Eval<ConstValue> {
        let span = self
            .local_consts
            .get(&local)
            .map_or(Span::new(0, 0), |d| d.span);
        if let Some(value) = self.memo_get_charged(&self.local_memo, local, span)? {
            return Ok(value);
        }
        let Some(decl) = self.local_consts.get(&local).copied() else {
            return fail(NO_VALUE, span);
        };
        let depth = self.local_depth.get();
        if depth > MAX_REFERENCE_DEPTH {
            return fail(TOO_DEEP, decl.span);
        }
        self.local_depth.set(depth + 1);
        let result = self.eval_local_const(checker, locals, local, decl);
        self.local_depth.set(depth);
        result
    }

    fn eval_local_const(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        local: u32,
        decl: &ConstDecl,
    ) -> Eval<ConstValue> {
        let value = self.constant(checker, locals, &decl.initializer)?;
        self.finish_local_const(checker, local, decl, value)
    }

    /// 初期値の値 `value` を宣言の型へ変換して控える。`eval_local_const` から呼ばれる。
    /// 参照の連鎖の再帰の道の上にあるので、変換の枠は別の関数に出す。
    #[inline(never)]
    fn finish_local_const(
        &self,
        checker: &Checker<'_>,
        local: u32,
        decl: &ConstDecl,
        value: ConstValue,
    ) -> Eval<ConstValue> {
        let value = match &decl.ty {
            Some(spec) => self.convert(value, &checker.type_spec(spec)?, decl.span)?,
            None => value,
        };
        Self::memo_put(&self.local_memo, local, value.clone(), decl.span)?;
        Ok(value)
    }

    /// `const_assert` の式。偽なら式の位置で拒否する。
    pub(crate) fn const_assert(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        e: &Expression,
    ) -> Eval<()> {
        match self.constant(checker, locals, e)? {
            ConstValue::Scalar(ScalarValue::Bool(true)) => Ok(()),
            ConstValue::Scalar(ScalarValue::Bool(false)) => fail(ASSERT_FAILED, e.span),
            _ => fail(NO_VALUE, e.span),
        }
    }

    /// モジュールの `const` と `const_assert` を参照先が先の順に評価し、最初の誤り 1 件で止める。
    pub(crate) fn module_constants(&self, checker: &Checker<'_>) -> Eval<()> {
        self.walking.set(true);
        let walked = self.module_constants_walk(checker);
        self.walking.set(false);
        walked
    }

    fn module_constants_walk(&self, checker: &Checker<'_>) -> Eval<()> {
        let locals = LocalTypes::default();
        for &index in self.resolution.order() {
            let slot = usize::try_from(index).ok();
            match slot.and_then(|s| self.unit.declarations.get(s)) {
                Some(Declaration::Const(d)) => self.eval_module_const(checker, index, d)?,
                Some(Declaration::ConstAssert(a)) => {
                    self.const_assert(checker, &locals, &a.expression)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// 配列の個数の式の値。1 以上で `u32` に収まる整数だけを返す。
    pub(crate) fn count(&self, checker: &Checker<'_>, e: &Expression) -> Eval<u32> {
        let value = self.constant(checker, &LocalTypes::default(), e)?;
        let ConstValue::Scalar(v) = value else {
            return fail(COUNT_RANGE, e.span);
        };
        let integer = matches!(
            v,
            ScalarValue::AbstractInt(_) | ScalarValue::I32(_) | ScalarValue::U32(_)
        );
        match v
            .as_int()
            .filter(|_| integer)
            .and_then(|n| u32::try_from(n).ok())
        {
            Some(n) if n >= 1 => Ok(n),
            _ => fail(COUNT_RANGE, e.span),
        }
    }

    // ---- 演算 ----

    fn unary(&self, op: UnaryOperator, value: ConstValue, span: Span) -> Eval<ConstValue> {
        let map = |v: &ScalarValue| unary_leaf(op, v).map_err(|m| SemanticError::new(m, span));
        self.tick(value.scalar_count(), span)?;
        match value {
            ConstValue::Scalar(v) => Ok(ConstValue::Scalar(map(&v)?)),
            ConstValue::Vector(items) => Ok(ConstValue::Vector(
                items.iter().map(map).collect::<Eval<Vec<_>>>()?,
            )),
            _ => fail(NO_VALUE, span),
        }
    }

    fn binary(
        &self,
        op: BinaryOperator,
        span: Span,
        left: ConstValue,
        right: ConstValue,
    ) -> Eval<ConstValue> {
        self.tick(left.scalar_count().max(right.scalar_count()), span)?;
        let (Some(lt), Some(rt)) = (left.ty(), right.ty()) else {
            return fail(NO_VALUE, span);
        };
        let Some(result_ty) = binary_type(op, &lt, &rt) else {
            return fail(NO_VALUE, span);
        };
        let (Some(la), Some(lb), Some(lr)) =
            (lt.leaf_scalar(), rt.leaf_scalar(), result_ty.leaf_scalar())
        else {
            return fail(NO_VALUE, span);
        };
        let shift = matches!(op, BinaryOperator::ShiftLeft | BinaryOperator::ShiftRight);
        let Some(common) = (if shift { Some(lr) } else { la.combine(lb) }) else {
            return fail(NO_VALUE, span);
        };
        let (Some(mut a), Some(mut b)) = (flatten(&left), flatten(&right)) else {
            return fail(NO_VALUE, span);
        };
        let wrap = |m: &'static str| SemanticError::new(m, span);
        for leaf in &mut a.leaves {
            *leaf = auto_leaf(leaf, common).map_err(wrap)?;
        }
        if !shift {
            for leaf in &mut b.leaves {
                *leaf = auto_leaf(leaf, common).map_err(wrap)?;
            }
        }
        let algebraic = op == BinaryOperator::Multiply
            && a.shape != Shape::Scalar
            && b.shape != Shape::Scalar
            && (matches!(a.shape, Shape::Matrix(..)) || matches!(b.shape, Shape::Matrix(..)));
        let (shape, leaves) = if algebraic {
            matrix_product(common, &a, &b)
        } else {
            elementwise(op, common, &a, &b)
        }
        .map_err(wrap)?;
        rebuild(shape, leaves).ok_or_else(|| SemanticError::new(NO_VALUE, span))
    }

    fn index(&self, base: ConstValue, index: &ConstValue, span: Span) -> Eval<ConstValue> {
        let ConstValue::Scalar(i) = index else {
            return fail(NO_VALUE, span);
        };
        let integer = matches!(
            i,
            ScalarValue::AbstractInt(_) | ScalarValue::I32(_) | ScalarValue::U32(_)
        );
        let position = i
            .as_int()
            .filter(|_| integer)
            .and_then(|n| usize::try_from(n).ok());
        let Some(position) = position else {
            return fail(INDEX_RANGE, span);
        };
        let picked = match base {
            ConstValue::Vector(items) => items.get(position).map(|v| ConstValue::Scalar(*v)),
            ConstValue::Matrix(columns) => columns.get(position).cloned().map(ConstValue::Vector),
            ConstValue::Array { items, .. } => items.into_iter().nth(position),
            _ => return fail(NO_VALUE, span),
        };
        let value = picked.ok_or_else(|| SemanticError::new(INDEX_RANGE, span))?;
        self.tick(value.scalar_count(), span)?;
        Ok(value)
    }

    fn member(&self, base: ConstValue, name: &Ident) -> Eval<ConstValue> {
        let text = name
            .text(self.source)
            .ok_or_else(|| SemanticError::new(LITERAL_OUTSIDE, name.span))?;
        match base {
            ConstValue::Struct { decl, members } => {
                let declaration = usize::try_from(decl)
                    .ok()
                    .and_then(|slot| self.unit.declarations.get(slot));
                let Some(Declaration::Struct(sd)) = declaration else {
                    return fail(NO_VALUE, name.span);
                };
                let position = sd
                    .members
                    .iter()
                    .position(|m| m.name.text(self.source) == Some(text));
                let value = position.and_then(|p| members.into_iter().nth(p));
                let value = value.ok_or_else(|| SemanticError::new(NO_VALUE, name.span))?;
                self.tick(value.scalar_count(), name.span)?;
                Ok(value)
            }
            ConstValue::BuiltinResult { ty, members } => {
                result_member(ty, text).ok_or_else(|| SemanticError::new(NO_VALUE, name.span))?;
                let position = usize::from(text != "fract");
                let value = members
                    .into_iter()
                    .nth(position)
                    .ok_or_else(|| SemanticError::new(NO_VALUE, name.span))?;
                self.tick(value.scalar_count(), name.span)?;
                Ok(value)
            }
            ConstValue::Vector(items) => {
                let positions =
                    swizzle(text).ok_or_else(|| SemanticError::new(NO_VALUE, name.span))?;
                let mut picked = Vec::with_capacity(positions.len());
                for p in positions {
                    let v = items
                        .get(p)
                        .ok_or_else(|| SemanticError::new(INDEX_RANGE, name.span))?;
                    picked.push(*v);
                }
                match picked.as_slice() {
                    [one] => Ok(ConstValue::Scalar(*one)),
                    _ => Ok(ConstValue::Vector(picked)),
                }
            }
            _ => fail(NO_VALUE, name.span),
        }
    }

    // ---- 呼び出し ----

    /// 文の位置の呼び出しを、式の位置と同じ処理（定数の評価・引数の範囲検証）で検査する。値は捨てる。
    pub(crate) fn call_statement(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        call: &CallExpression,
    ) -> Eval<()> {
        self.call(checker, locals, call).map(|_| ())
    }

    fn call(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        call: &CallExpression,
    ) -> Eval<Option<ConstValue>> {
        let arguments = self.evaluate_arguments(checker, locals, call)?;
        self.call_resolved(checker, locals, call, arguments)
    }

    /// 呼び出しの引数を左から評価する。`call` から呼ばれる。
    /// 引数の再帰の道の上にあるので、結果の組み立ては `call_resolved` に分けて枠を小さく保つ。
    #[inline(never)]
    fn evaluate_arguments(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        call: &CallExpression,
    ) -> Eval<EvaluatedArguments> {
        let mut values = Vec::with_capacity(call.arguments.len());
        let mut all_constant = true;
        let mut const_args: Vec<(usize, ConstValue)> = Vec::new();
        for (index, argument) in call.arguments.iter().enumerate() {
            match self.evaluate(checker, locals, argument)? {
                Some(value) => {
                    const_args.push((index, value.clone()));
                    values.push(value);
                }
                None => all_constant = false,
            }
        }
        Ok((values, all_constant, const_args))
    }

    /// 評価した引数から、組み込み関数・ユーザー関数・型の構築のどれかとして呼び出しを処理する。
    /// `call` から呼ばれる。
    #[inline(never)]
    fn call_resolved(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        call: &CallExpression,
        (values, all_constant, const_args): EvaluatedArguments,
    ) -> Eval<Option<ConstValue>> {
        match self.resolution.binding(&call.callee.name) {
            Some(Binding::BuiltinFunction) => {
                let typed = checker.call_typed(locals, call)?;
                self.convert_arguments(typed.parameters.as_deref(), &const_args, call)?;
                let result = typed.result.as_ref();
                if !all_constant || !result.is_some_and(|t| self.evaluates(t.stage)) {
                    return Ok(None);
                }
                let name = call
                    .callee
                    .name
                    .text(self.source)
                    .ok_or_else(|| SemanticError::new(LITERAL_OUTSIDE, call.span))?;
                if result.is_some_and(|t| t.stage == Stage::Override) {
                    return self.override_builtin(name, values, &typed, call.span);
                }
                const_builtin::evaluate(self, name, values, call.span)
            }
            Some(Binding::Module(number)) => {
                let slot = usize::try_from(number).ok();
                if matches!(
                    slot.and_then(|s| self.unit.declarations.get(s)),
                    Some(Declaration::Function(_))
                ) {
                    self.convert_arguments(checker.function_params(number), &const_args, call)?;
                    return Ok(None);
                }
                self.construct_call(checker, locals, call, (all_constant, values, &const_args))
            }
            Some(Binding::PredeclaredType | Binding::TypeGenerator) => {
                self.construct_call(checker, locals, call, (all_constant, values, &const_args))
            }
            _ => Ok(None),
        }
    }

    /// `override` を含む組み込み関数の呼び出しを、型検査が選んだ具体の型で評価する。
    /// 引数を仮引数の型へ変換してから計算し、結果も型検査が決めた型へ変換する。
    fn override_builtin(
        &self,
        name: &str,
        values: Vec<ConstValue>,
        typed: &CallTyped,
        span: Span,
    ) -> Eval<Option<ConstValue>> {
        let Some(parameters) = typed.parameters.as_deref() else {
            return Ok(None);
        };
        let mut converted = Vec::with_capacity(values.len());
        for (index, value) in values.into_iter().enumerate() {
            match parameters.get(index) {
                Some(parameter) => converted.push(self.convert(value, parameter, span)?),
                None => return fail(NO_VALUE, span),
            }
        }
        let Some(value) = const_builtin::evaluate(self, name, converted, span)? else {
            return Ok(None);
        };
        match typed.result.as_ref() {
            Some(result) => Ok(Some(self.convert(value, &result.ty, span)?)),
            None => Ok(Some(value)),
        }
    }

    /// 呼び出しの定数の引数を、選ばれた形の仮引数の型へ個別に変換して範囲外を拒否する。
    /// 式の呼び出し（ユーザー関数・組み込み関数）と文の呼び出しの共通の入口。
    /// `parameters` は引数ごとの変換先（`Checker::call_typed` が返す）で、`None` なら何もしない。
    pub(crate) fn convert_arguments(
        &self,
        parameters: Option<&[Type]>,
        const_args: &[(usize, ConstValue)],
        call: &CallExpression,
    ) -> Eval<()> {
        let Some(parameters) = parameters else {
            return Ok(());
        };
        for (index, value) in const_args {
            if let Some(param) = parameters.get(*index) {
                let span = call.arguments.get(*index).map_or(call.span, |a| a.span);
                self.convert(value.clone(), param, span)?;
            }
        }
        Ok(())
    }

    fn construct_call(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        call: &CallExpression,
        (all_constant, values, const_args): (bool, Vec<ConstValue>, &[(usize, ConstValue)]),
    ) -> Eval<Option<ConstValue>> {
        if !all_constant {
            // 非定数の引数があっても、定数の引数は要素・メンバーの型へ入るかを照らす。
            let typed = checker.call_typed(locals, call)?;
            self.convert_arguments(typed.parameters.as_deref(), const_args, call)?;
            return Ok(None);
        }
        let typed = checker
            .call_result(locals, call)?
            .ok_or_else(|| SemanticError::new(NO_VALUE, call.span))?;
        self.construct(checker, &typed.ty, values, call.span)
            .map(Some)
    }

    /// 型 `ty` の値を、引数の値から作る。引数が無ければ零の値。
    fn construct(
        &self,
        checker: &Checker<'_>,
        ty: &Type,
        args: Vec<ConstValue>,
        span: Span,
    ) -> Eval<ConstValue> {
        let count = self.type_scalar_count(checker, ty, span)?;
        self.tick(count, span)?;
        if args.is_empty() {
            return self.zero(checker, ty, span);
        }
        let to = |v: &ScalarValue, t: Scalar| {
            convert_scalar(v, t).map_err(|m| SemanticError::new(m, span))
        };
        match ty {
            Type::Scalar(target) => match args.as_slice() {
                [ConstValue::Scalar(v)] => Ok(ConstValue::Scalar(to(v, *target)?)),
                _ => fail(NO_VALUE, span),
            },
            Type::Vector { size, scalar } => {
                let leaves = Self::leaves_of(&args, span)?;
                let n = size_len(*size);
                let leaves = match leaves.as_slice() {
                    [one] => vec![*one; n],
                    _ => leaves,
                };
                if leaves.len() != n {
                    return fail(NO_VALUE, span);
                }
                Ok(ConstValue::Vector(
                    leaves
                        .iter()
                        .map(|v| to(v, *scalar))
                        .collect::<Eval<Vec<_>>>()?,
                ))
            }
            Type::Matrix {
                columns,
                rows,
                scalar,
            } => {
                let leaves = Self::leaves_of(&args, span)?;
                let (c, r) = (size_len(*columns), size_len(*rows));
                if leaves.len() != c * r {
                    return fail(NO_VALUE, span);
                }
                let converted = leaves
                    .iter()
                    .map(|v| to(v, *scalar))
                    .collect::<Eval<Vec<_>>>()?;
                Ok(ConstValue::Matrix(
                    converted
                        .chunks_exact(r)
                        .map(<[ScalarValue]>::to_vec)
                        .collect(),
                ))
            }
            Type::Array {
                element,
                count: ArrayCount::Fixed(n),
            } => {
                if usize::try_from(*n).ok() != Some(args.len()) {
                    return fail(NO_VALUE, span);
                }
                let mut items = Vec::with_capacity(args.len());
                for arg in args {
                    items.push(self.convert(arg, element, span)?);
                }
                Ok(ConstValue::Array {
                    element: (**element).clone(),
                    items,
                })
            }
            Type::Struct(decl) => {
                let types = self.struct_member_types(checker, *decl)?;
                if types.len() != args.len() {
                    return fail(NO_VALUE, span);
                }
                let mut members = Vec::with_capacity(args.len());
                for (arg, member) in args.into_iter().zip(&types) {
                    members.push(self.convert(arg, member, span)?);
                }
                Ok(ConstValue::Struct {
                    decl: *decl,
                    members,
                })
            }
            _ => fail(NO_VALUE, span),
        }
    }

    /// スカラー・ベクトル・行列の引数を、列優先の成分の列へ平らにする。
    fn leaves_of(args: &[ConstValue], span: Span) -> Eval<Vec<ScalarValue>> {
        let mut out = Vec::new();
        for arg in args {
            match flatten(arg) {
                Some(flat) => out.extend(flat.leaves),
                None => return fail(NO_VALUE, span),
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::super::parse_source;
    use super::super::resolve::resolve;
    use super::*;

    type Failure = (&'static str, (u32, u32));
    type V = ScalarValue;

    fn pos(source: &str, e: SemanticError) -> Failure {
        let loc = e.span().location(source).expect("location");
        (e.message(), (loc.line, loc.column))
    }

    fn run<R>(
        source: &str,
        f: impl FnOnce(
            &ConstEvaluator<'_>,
            &Checker<'_>,
            &TranslationUnit,
            &Resolution,
        ) -> Result<R, SemanticError>,
    ) -> Result<R, Failure> {
        let unit = parse_source(source).expect("parse");
        let resolution = resolve(&unit, source).expect("resolve");
        let ev = ConstEvaluator::new(&unit, source, &resolution);
        let count = |c: &Checker<'_>, e: &Expression| ev.count(c, e);
        let checker =
            Checker::new(&unit, source, &resolution, &count).map_err(|e| pos(source, e))?;
        f(&ev, &checker, &unit, &resolution).map_err(|e| pos(source, e))
    }

    fn module(source: &str, name: &str) -> Result<ConstValue, Failure> {
        run(source, |ev, checker, unit, _| {
            ev.module_constants(checker)?;
            let index = unit
                .declarations
                .iter()
                .position(
                    |d| matches!(d, Declaration::Const(c) if c.name.text(source) == Some(name)),
                )
                .expect("const");
            ev.module_constant(checker, u32::try_from(index).expect("index"))
        })
    }

    fn val(expr: &str) -> ConstValue {
        module(&format!("const zz = {expr};"), "zz").expect("value")
    }

    fn valt(ty: &str, expr: &str) -> ConstValue {
        module(&format!("const zz: {ty} = {expr};"), "zz").expect("value")
    }

    fn rej(expr: &str) -> &'static str {
        module(&format!("const zz = {expr};"), "zz")
            .expect_err("rejected")
            .0
    }

    fn rejt(ty: &str, expr: &str) -> &'static str {
        module(&format!("const zz: {ty} = {expr};"), "zz")
            .expect_err("rejected")
            .0
    }

    fn s(v: ScalarValue) -> ConstValue {
        ConstValue::Scalar(v)
    }

    fn lit(kind: NumberKind, text: &str) -> Result<ScalarValue, &'static str> {
        literal_value(kind, text)
    }

    /// 関数の本体の `const` を宣言の順に型づけし、最後の `const` の値を `local_constant` で求める。
    fn last_local(body: &str) -> Result<ConstValue, Failure> {
        let source = format!("fn probe(p: i32) {{ {body} }}\n");
        run(&source, |ev, checker, unit, resolution| {
            let index = u32::try_from(unit.declarations.len() - 1).expect("index");
            let mut locals = checker.parameter_locals(index)?;
            let Declaration::Function(f) = &unit.declarations[unit.declarations.len() - 1] else {
                panic!()
            };
            let mut last = 0;
            for statement in &f.body.statements {
                if let StatementKind::Const(d) = &statement.kind {
                    let ty = match &d.ty {
                        Some(spec) => checker.type_spec(spec)?,
                        None => checker.expression(&locals, &d.initializer)?.ty,
                    };
                    last = resolution.declared_local(&d.name).expect("local");
                    locals.declare(last, LocalKind::Const, ty, Stage::Const);
                }
            }
            ev.local_constant(checker, &locals, last)
        })
    }

    /// `fn probe(p: i32) { let a = EXPR; }` の初期値を評価する。
    fn runtime(expr: &str) -> Result<Option<ConstValue>, Failure> {
        let source = format!("fn probe(p: i32) {{ let a = {expr}; }}\n");
        run(&source, |ev, checker, unit, _| {
            let index = unit.declarations.len() - 1;
            let locals = checker.parameter_locals(u32::try_from(index).expect("index"))?;
            let Declaration::Function(f) = &unit.declarations[index] else {
                panic!()
            };
            let StatementKind::Let(l) = &f.body.statements[0].kind else {
                panic!()
            };
            ev.evaluate(checker, &locals, &l.initializer)
        })
    }

    #[test]
    fn literal_values() {
        use NumberKind as K;
        assert_eq!(lit(K::AbstractInt, "0"), Ok(V::AbstractInt(0)));
        assert_eq!(lit(K::AbstractInt, "123"), Ok(V::AbstractInt(123)));
        assert_eq!(lit(K::I32, "2147483647i"), Ok(V::I32(i32::MAX)));
        assert_eq!(lit(K::U32, "4294967295u"), Ok(V::U32(u32::MAX)));
        assert_eq!(lit(K::I32, "0x7fffffffi"), Ok(V::I32(i32::MAX)));
        assert_eq!(lit(K::U32, "0xFFFFFFFFu"), Ok(V::U32(u32::MAX)));
        assert_eq!(
            lit(K::AbstractInt, "0x7FFFFFFFFFFFFFFF"),
            Ok(V::AbstractInt(i64::MAX))
        );
        assert_eq!(lit(K::AbstractFloat, "1.5"), Ok(V::AbstractFloat(1.5)));
        assert_eq!(lit(K::AbstractFloat, ".5"), Ok(V::AbstractFloat(0.5)));
        assert_eq!(lit(K::AbstractFloat, "1e3"), Ok(V::AbstractFloat(1000.0)));
        assert_eq!(lit(K::F32, "1.5f"), Ok(V::F32(1.5)));
        assert_eq!(lit(K::F16, "0.5h"), Ok(V::F16(0x3800)));
        assert_eq!(lit(K::AbstractFloat, "0x1.8p1"), Ok(V::AbstractFloat(3.0)));
        assert_eq!(lit(K::F32, "0x1p-2f"), Ok(V::F32(0.25)));
        assert_eq!(lit(K::AbstractFloat, "0x0p0"), Ok(V::AbstractFloat(0.0)));
    }

    #[test]
    fn literal_rejections() {
        use NumberKind as K;
        assert_eq!(lit(K::I32, "2147483648i"), Err(LITERAL_RANGE));
        assert_eq!(lit(K::U32, "4294967296u"), Err(LITERAL_RANGE));
        assert_eq!(lit(K::I32, "0x80000000i"), Err(LITERAL_RANGE));
        assert_eq!(
            lit(K::AbstractInt, "9223372036854775808"),
            Err(LITERAL_RANGE)
        );
        assert_eq!(lit(K::F32, "1e39f"), Err(LITERAL_RANGE));
        assert_eq!(lit(K::AbstractFloat, "1e309"), Err(LITERAL_RANGE));
        assert_eq!(lit(K::F16, "65520.0h"), Err(LITERAL_RANGE));
        assert_eq!(lit(K::F32, "0x1.000001p0f"), Err(HEX_FLOAT_INEXACT));
        assert_eq!(lit(K::F16, "0x1p0h"), Err(HEX_FLOAT_INEXACT));
        assert_eq!(lit(K::AbstractFloat, "0x1p-1075"), Err(HEX_FLOAT_INEXACT));
        assert_eq!(lit(K::AbstractFloat, "0x1p1024"), Err(HEX_FLOAT_INEXACT));
    }

    #[test]
    fn f16_rounding_is_single_and_ties_use_the_spelling() {
        use NumberKind as K;
        assert_eq!(lit(K::F16, "2.98023223876953125e-8h"), Ok(V::F16(0)));
        assert_eq!(lit(K::F16, "2.980232238769531251e-8h"), Ok(V::F16(1)));
        assert_eq!(lit(K::F16, "2.980232238769531249e-8h"), Ok(V::F16(0)));
        assert_eq!(lit(K::F16, "65504.0h"), Ok(V::F16(0x7BFF)));
        assert_eq!(f16_bits_from_f64(1.0), 0x3C00);
        assert_eq!(f16_bits_from_f64(-2.0), 0xC000);
        assert_eq!(f16_bits_from_f64(f64::NAN), 0x7E00);
        assert_eq!(f16_bits_to_f32(0x3C00), 1.0);
        assert_eq!(f16_bits_to_f32(0x0001), 2f32.powi(-24));
        assert!(f16_bits_to_f32(0x7C00).is_infinite());
        assert!(f16_bits_to_f32(0x7E00).is_nan());
    }

    #[test]
    fn concretization_follows_the_declared_type() {
        assert_eq!(valt("u32", "1"), s(V::U32(1)));
        assert_eq!(valt("f32", "1"), s(V::F32(1.0)));
        assert_eq!(val("1 + 1.5"), s(V::AbstractFloat(2.5)));
        assert_eq!(rejt("u32", "-1"), CONVERT_RANGE);
        assert_eq!(rejt("i32", "3000000000"), CONVERT_RANGE);
        assert_eq!(rejt("f16", "70000.0"), CONVERT_RANGE);
    }

    #[test]
    fn overflow_zero_and_shift() {
        assert_eq!(rej("9223372036854775807 + 1"), OVERFLOW);
        assert_eq!(rej("-(-9223372036854775807 - 1)"), OVERFLOW);
        assert_eq!(val("2147483647i + 1i"), s(V::I32(i32::MIN)));
        assert_eq!(val("0u - 1u"), s(V::U32(u32::MAX)));
        assert_eq!(rej("1i / 0i"), DIV_ZERO);
        assert_eq!(rej("1 % 0"), REM_ZERO);
        assert_eq!(rej("(-2147483647i - 1i) / -1i"), OVERFLOW);
        assert_eq!(rej("1u << 32u"), SHIFT_AMOUNT);
        assert_eq!(rej("1i << 31u"), SHIFT_OVERFLOW);
        assert_eq!(rej("0xFFFFFFFFu << 1u"), SHIFT_OVERFLOW);
        assert_eq!(val("1u << 31u"), s(V::U32(0x8000_0000)));
        assert_eq!(val("1 << 62"), s(V::AbstractInt(1 << 62)));
        assert_eq!(rej("1 << 63"), SHIFT_OVERFLOW);
        assert_eq!(val("-8 >> 100"), s(V::AbstractInt(-1)));
        assert_eq!(val("7 / 2"), s(V::AbstractInt(3)));
        assert_eq!(val("-7 % 3"), s(V::AbstractInt(-1)));
        assert_eq!(val("~0u"), s(V::U32(u32::MAX)));
        assert_eq!(val("(6 & 3) | 8"), s(V::AbstractInt(10)));
    }

    #[test]
    fn floats_round_per_operation_and_reject_non_finite() {
        assert_eq!(rej("1e38f * 10.0f"), NOT_FINITE);
        assert_eq!(rej("1.0 / 0.0"), NOT_FINITE);
        assert_eq!(rej("0.0 / 0.0"), NOT_FINITE);
        assert_eq!(val("65504.0h + 8.0h"), s(V::F16(0x7BFF)));
        assert_eq!(rej("65504.0h + 16.0h"), NOT_FINITE);
        assert_eq!(val("2.0h * 3.0h"), s(V::F16(0x4600)));
        assert_eq!(val("0.1f + 0.2f"), s(V::F32(0.1f32 + 0.2f32)));
        assert_eq!(val("5.5 % 2.0"), s(V::AbstractFloat(1.5)));
        assert_eq!(val("-(1.5f)"), s(V::F32(-1.5)));
        assert_eq!(val("-0.0 == 0.0"), s(V::Bool(true)));
        assert_eq!(val("1.5f < 2.0f"), s(V::Bool(true)));
        assert_eq!(val("1 < 2.5"), s(V::Bool(true)));
        assert_eq!(val("true && false"), s(V::Bool(false)));
        assert_eq!(val("true | false"), s(V::Bool(true)));
        assert_eq!(val("!true"), s(V::Bool(false)));
    }

    #[test]
    fn conversions() {
        assert_eq!(val("i32(3e9)"), s(V::I32(i32::MAX)));
        assert_eq!(val("u32(-1.0)"), s(V::U32(0)));
        assert_eq!(val("i32(3e9f)"), s(V::I32(2_147_483_520)));
        assert_eq!(rej("f16(70000.0)"), CONVERT_RANGE);
        assert_eq!(rej("u32(-1)"), CONVERT_RANGE);
        assert_eq!(val("i32(1.9)"), s(V::I32(1)));
        assert_eq!(val("i32(-1.9)"), s(V::I32(-1)));
        assert_eq!(val("u32(-1i)"), s(V::U32(u32::MAX)));
        assert_eq!(val("bool(0.0)"), s(V::Bool(false)));
        assert_eq!(val("bool(-0.0)"), s(V::Bool(false)));
        assert_eq!(val("bool(2)"), s(V::Bool(true)));
        assert_eq!(val("f32(1u)"), s(V::F32(1.0)));
        assert_eq!(val("u32(true)"), s(V::U32(1)));
        assert_eq!(val("f32(1.0h)"), s(V::F32(1.0)));
        assert_eq!(val("f16(1.5f)"), s(V::F16(0x3E00)));
        assert_eq!(val("i32(2.5f) + 1"), s(V::I32(3)));
    }

    #[test]
    fn float_to_integer_conversions_clamp_to_the_bounds() {
        assert_eq!(val("i32(3e9f)"), s(V::I32(2_147_483_520)));
        assert_eq!(val("i32(-3e9f)"), s(V::I32(i32::MIN)));
        assert_eq!(val("i32(2147483648.0f)"), s(V::I32(2_147_483_520)));
        assert_eq!(val("i32(-2147483904.0f)"), s(V::I32(i32::MIN)));
        assert_eq!(val("u32(4294967296.0f)"), s(V::U32(4_294_967_040)));
        assert_eq!(val("u32(-1.0f)"), s(V::U32(0)));
        assert_eq!(val("i32(3e9)"), s(V::I32(i32::MAX)));
        assert_eq!(val("u32(1e20)"), s(V::U32(u32::MAX)));
        assert_eq!(
            val("vec2<i32>(vec2<f32>(1.0, 3e9))"),
            ConstValue::Vector(vec![V::I32(1), V::I32(2_147_483_520)])
        );

        let conv = |v: ScalarValue, t: WgslScalar| convert_scalar(&v, Scalar::Concrete(t));
        let big16 = V::F16(0x7BFF); // 65504
        let neg16 = V::F16(0xFBFF); // -65504
        assert_eq!(conv(big16, WgslScalar::U16), Ok(V::U16(65504)));
        assert_eq!(conv(neg16, WgslScalar::U16), Ok(V::U16(0)));
        assert_eq!(conv(big16, WgslScalar::I16), Ok(V::I16(32752)));
        assert_eq!(conv(neg16, WgslScalar::I16), Ok(V::I16(i16::MIN)));
        assert_eq!(conv(V::F32(1e10), WgslScalar::I16), Ok(V::I16(i16::MAX)));
        assert_eq!(
            conv(V::F32(1e30), WgslScalar::I64),
            Ok(V::I64(i64::MAX - (1 << 39) + 1))
        );
        assert_eq!(
            conv(V::F64(1e30), WgslScalar::I64),
            Ok(V::I64(i64::MAX - (1 << 10) + 1))
        );
        assert_eq!(
            conv(V::AbstractFloat(1e30), WgslScalar::U64),
            Ok(V::U64(u64::MAX - (1 << 11) + 1))
        );
        assert_eq!(conv(V::AbstractFloat(-1.0), WgslScalar::U64), Ok(V::U64(0)));
    }

    #[test]
    fn constructors_and_access() {
        let f32s = |v: &[f32]| ConstValue::Vector(v.iter().map(|x| V::F32(*x)).collect());
        assert_eq!(val("vec3<f32>(1, 2, 3)"), f32s(&[1.0, 2.0, 3.0]));
        assert_eq!(val("vec3<f32>(2)"), f32s(&[2.0, 2.0, 2.0]));
        assert_eq!(
            val("vec3(1, 2.0, 3)"),
            ConstValue::Vector(vec![
                V::AbstractFloat(1.0),
                V::AbstractFloat(2.0),
                V::AbstractFloat(3.0)
            ])
        );
        assert_eq!(
            val("vec2<u32>(vec2(1, 2))"),
            ConstValue::Vector(vec![V::U32(1), V::U32(2)])
        );
        assert_eq!(
            val("mat2x2<f32>(1, 2, 3, 4)"),
            ConstValue::Matrix(vec![
                vec![V::F32(1.0), V::F32(2.0)],
                vec![V::F32(3.0), V::F32(4.0)]
            ])
        );
        assert_eq!(val("array<i32, 3>(1, 2, 3)[2]"), s(V::I32(3)));
        assert_eq!(
            val("array(1u, 2u)"),
            ConstValue::Array {
                element: Type::Scalar(Scalar::Concrete(WgslScalar::U32)),
                items: vec![s(V::U32(1)), s(V::U32(2))]
            }
        );
        assert_eq!(val("vec4<f32>()"), ConstValue::Vector(vec![V::F32(0.0); 4]));
        assert_eq!(
            val("array<i32, 4>()"),
            ConstValue::Array {
                element: Type::Scalar(Scalar::Concrete(WgslScalar::I32)),
                items: vec![s(V::I32(0)); 4]
            }
        );
        assert_eq!(
            val("vec3(1, 2, 3).zy"),
            ConstValue::Vector(vec![V::AbstractInt(3), V::AbstractInt(2)])
        );
        assert_eq!(val("vec3(1, 2, 3).g"), s(V::AbstractInt(2)));
        assert_eq!(val("vec3(1, 2, 3)[1]"), s(V::AbstractInt(2)));
        assert_eq!(rej("array<i32, 3>(1, 2, 3)[3]"), INDEX_RANGE);
        assert_eq!(rej("array<i32, 3>(1, 2, 3)[-1]"), INDEX_RANGE);
    }

    #[test]
    fn short_circuit_skips_decided_right_side() {
        let get = |src: &str| module(src, "x").expect("value");
        assert_eq!(get("const x = false && (1 / 0 == 0);"), s(V::Bool(false)));
        assert_eq!(get("const x = true || (1 / 0 == 0);"), s(V::Bool(true)));
        assert!(module("const x = true && (1 / 0 == 0);", "x").is_err());
    }

    #[test]
    fn structs_matrices_and_references() {
        let decls = "struct S { a: i32, b: f32 }\nconst s = S(1, 2);\nconst zero = S();\n";
        let get = |name: &str, tail: &str| module(&format!("{decls}{tail}"), name).expect("value");
        assert_eq!(get("x", "const x = s.a;"), s(V::I32(1)));
        assert_eq!(get("x", "const x = s.b;"), s(V::F32(2.0)));
        assert_eq!(get("x", "const x = zero.b;"), s(V::F32(0.0)));
        let m = "const m = mat2x2<f32>(1, 2, 3, 4);\n";
        assert_eq!(
            module(&format!("{m}const c = m[1];"), "c").expect("value"),
            ConstValue::Vector(vec![V::F32(3.0), V::F32(4.0)])
        );
        assert_eq!(
            module(&format!("{m}const c = m * vec2<f32>(1, 1);"), "c").expect("value"),
            ConstValue::Vector(vec![V::F32(4.0), V::F32(6.0)])
        );
        assert_eq!(
            module(&format!("{m}const c = vec2<f32>(1, 1) * m;"), "c").expect("value"),
            ConstValue::Vector(vec![V::F32(3.0), V::F32(7.0)])
        );
        assert_eq!(
            module(&format!("{m}const c = m * m;"), "c").expect("value"),
            ConstValue::Matrix(vec![
                vec![V::F32(7.0), V::F32(10.0)],
                vec![V::F32(15.0), V::F32(22.0)]
            ])
        );
        assert_eq!(
            module("const b = a + 1;\nconst a = 2;\nconst c = b * a;", "c").expect("value"),
            s(V::AbstractInt(6))
        );
    }

    #[test]
    fn const_assert_and_first_failure() {
        assert!(module("const_assert 1 < 2;\nconst a = 1;", "a").is_ok());
        assert_eq!(
            module("const a = 1;\nconst_assert 2 < 1;", "a"),
            Err((ASSERT_FAILED, (2, 14)))
        );
        assert_eq!(
            module("const a = 1 / 0;\nconst b = 1 % 0;", "b"),
            Err((DIV_ZERO, (1, 13)))
        );
    }

    #[test]
    fn runtime_expressions_surface_constant_errors() {
        assert_eq!(runtime("p + 1 / 0"), Err((DIV_ZERO, (1, 34))));
        assert_eq!(runtime("p + 1"), Ok(None));
        assert_eq!(runtime("1 + 2"), Ok(Some(s(V::AbstractInt(3)))));
    }

    #[test]
    fn builtin_calls_are_evaluated_or_left_to_runtime() {
        assert_eq!(val("abs(-1)"), s(V::AbstractInt(1)));
        assert_eq!(rej("extractBits(1u, 0u, 1u)"), NOT_CONSTANT);
        assert_eq!(runtime("extractBits(1u, 0u, 1u)"), Ok(None));
        assert_eq!(runtime("abs(p)"), Ok(None));
    }

    #[test]
    fn runtime_operands_are_range_checked() {
        assert!(runtime("p << -1").is_err());
        assert!(runtime("p << 1").is_ok());
        assert!(runtime("max(p, 3000000000)").is_err());
        assert_eq!(runtime("max(p, 1)"), Ok(None));
    }

    /// 関数の本体を丸ごと型づけし（定数の評価つき）、最初の拒否を返す。文の呼び出しの照合に使う。
    fn bodies(source: &str) -> Result<(), Failure> {
        run(source, |ev, checker, unit, resolution| {
            crate::wgsl::typecheck_stmt::check_bodies(checker, unit, resolution, Some(ev))
        })
    }

    #[test]
    fn builtin_arguments_convert_per_parameter() {
        let call = |expr: &str| runtime(expr).map(|_| ());
        // 仮引数ごとに個別の変換先を使う。
        assert!(call("ldexp(1.5f, 3000000000)").is_err());
        assert!(call("ldexp(1.5f, 3)").is_ok());
        assert!(call("extractBits(p, -1, 1)").is_err());
        assert!(call("extractBits(p, 0, 1)").is_ok());
        assert!(call("extractBits(-1, u32(p), 1)").is_ok());
        assert!(call("extractBits(-1, u32(p), -1)").is_err());
        assert!(call("max(u32(p), -1)").is_err());
        assert!(call("max(u32(p), 1)").is_ok());
    }

    /// 抽象の定数が実行時の値と組み合わさって具体の型へ落ちる箇所を、拒否と受理の両方向で照らす。
    #[test]
    fn abstract_constants_are_range_checked_where_they_concretize() {
        let body = |b: &str| {
            bodies(&format!(
                "var<private> g: u32;\nfn f(x: u32, xi: i32) {{ var a: array<u32, 2>; {b} }}\n"
            ))
        };
        // シフトの左辺（右辺が具体の `u32`）は結果の型 `i32` の範囲で照らす。
        assert!(body("let y = 3000000000 << x;").is_err());
        assert!(body("let y = 3000000000 >> x;").is_err());
        assert!(body("let y = (3000000000 << x) + 1;").is_err());
        assert!(body("let y = -(3000000000 << x);").is_err());
        assert!(body("if (3000000000 << x) == 0 {}").is_err());
        assert!(body("let y = 3 << x;").is_ok());
        assert!(body("let y = 3000000000u << x;").is_ok());
        // シフトの右辺は `u32` の範囲で照らす。
        assert!(body("let y = x << 5000000000;").is_err());
        assert!(body("g <<= 5000000000;").is_err());
        assert!(body("g <<= 3000000000;").is_ok());
        // 値を捨てる代入は値を具体の型へ落とす。
        assert!(body("_ = 3000000000;").is_err());
        assert!(body("_ = 3000000000 << x;").is_err());
        assert!(body("_ = 5;").is_ok());
        // 定数でない基底への定数の添字は具体の整数型の範囲で照らす。
        assert!(body("let y = a[3000000000];").is_err());
        assert!(body("let y = a[3000000000 << x];").is_err());
        assert!(body("let y = a[1];").is_ok());
        assert!(body("let y = a[x + 1];").is_ok());
    }

    #[test]
    fn constructor_arguments_convert_per_element() {
        let src = |ty: &str, body: &str| {
            bodies(&format!(
                "struct S {{ a: u32, b: u32 }}\nfn f(x: u32, v: vec2<u32>) {{ {ty} {body}; }}\n"
            ))
        };
        let init = |e: &str| src("let y =", e);
        assert!(init("vec2<u32>(x, -1)").is_err());
        assert!(init("vec2<u32>(x, 1)").is_ok());
        assert!(init("vec2(x, -1)").is_err());
        assert!(init("vec2(x, 1)").is_ok());
        assert!(init("vec3<u32>(v, -1)").is_err());
        assert!(init("vec3<u32>(v, 1)").is_ok());
        assert!(init("array<u32, 2>(x, -1)").is_err());
        assert!(init("array<u32, 2>(x, 1)").is_ok());
        assert!(init("array(x, -1)").is_err());
        assert!(init("S(x, -1)").is_err());
        assert!(init("S(x, 1)").is_ok());
        assert!(init("mat2x2<f32>(f32(x), -1, 1, 1)").is_ok());
        assert!(init("mat2x2<f32>(f32(x), 1e50, 1, 1)").is_err());
    }

    #[test]
    fn call_statements_use_the_overload_parameters() {
        let ok = |body: &str| bodies(&format!("fn f(x: u32, a: i32) {{ {body} }}\n"));
        assert!(ok("_ = max(x, -1);").is_err());
        assert!(ok("_ = max(x, 1);").is_ok());
        let atomic = |arg: &str| {
            bodies(&format!(
                "var<workgroup> w: atomic<u32>;\nfn f() {{ atomicAdd(&w, {arg}); }}\n"
            ))
        };
        assert!(atomic("-1").is_err());
        assert!(atomic("1").is_ok());
        let user = |arg: &str| bodies(&format!("fn g(v: u32) {{}}\nfn f() {{ g({arg}); }}\n"));
        assert!(user("-1").is_err());
        assert!(user("1").is_ok());
        let whole = |expr: &str| bodies(&format!("fn f() {{ {expr}; }}\n"));
        assert!(whole("clamp(1, 2, 0)").is_err());
        assert!(whole("clamp(0, 1, 2)").is_ok());
        assert!(whole("ldexp(1.0f, 200)").is_err());
        assert!(whole("ldexp(1.0f, 2)").is_ok());
    }

    #[test]
    fn limits() {
        assert!(module("const a = array<array<i32, 256>, 256>();", "a").is_ok());
        assert_eq!(
            module("const a = array<array<i32, 256>, 257>();", "a"),
            Err((TOO_MANY_ELEMENTS, (1, 11)))
        );
        let many: String = (0..32)
            .map(|i| format!("const c{i} = array<i32, 65536>();\n"))
            .collect();
        assert_eq!(module(&many, "c31").expect_err("steps").0, TOO_MANY_STEPS);
        assert_eq!(rej("array<i32, 65537>()"), TOO_MANY_ELEMENTS);
    }

    fn chain(len: usize) -> String {
        let mut body = String::from("const c0 = 1;\n");
        for i in 1..len {
            body.push_str(&format!("const c{i} = c{} + 1;\n", i - 1));
        }
        body
    }

    #[test]
    fn local_constants_and_reference_depth() {
        assert_eq!(
            last_local("const a = 2;\nconst b = a * 3;"),
            Ok(s(V::AbstractInt(6)))
        );
        assert_eq!(last_local(&chain(129)), Ok(s(V::AbstractInt(129))));
        assert_eq!(last_local(&chain(130)).expect_err("deep").0, TOO_DEEP);
    }

    /// 参照の連鎖の上限いっぱいの評価が、2 MiB より小さい 1 MiB のスレッドのスタックに収まること。
    /// 溢れるとプロセスごと落ちるので、上限の内側の入力で呼び出し元を落とせないことの回帰の守りになる。
    #[test]
    fn reference_chain_fits_in_a_small_stack() {
        let outcome = std::thread::Builder::new()
            .stack_size(1024 * 1024)
            .spawn(|| {
                let ok = last_local(&chain(129)) == Ok(s(V::AbstractInt(129)));
                let deep = last_local(&chain(130)).expect_err("deep").0 == TOO_DEEP;
                (ok, deep)
            })
            .expect("spawn")
            .join()
            .expect("no panic");
        assert_eq!(outcome, (true, true));
    }

    #[test]
    fn array_counts_use_the_evaluator() {
        let check = |source: &str| run(source, |_, _, _, _| Ok(()));
        assert_eq!(
            check("const k = 3;\nvar<private> a: array<f32, k * 2>;"),
            Ok(())
        );
        assert_eq!(
            check("const k = 0;\nvar<private> a: array<f32, k>;")
                .expect_err("zero")
                .0,
            COUNT_RANGE
        );
        assert_eq!(
            check("var<private> a: array<f32, -1>;")
                .expect_err("negative")
                .0,
            COUNT_RANGE
        );
        assert_eq!(
            check("var<private> a: array<f32, 5000000000>;")
                .expect_err("large")
                .0,
            COUNT_RANGE
        );
    }

    #[test]
    fn messages_are_short_ascii() {
        for m in [
            LITERAL_OUTSIDE,
            LITERAL_RANGE,
            HEX_FLOAT_INEXACT,
            OVERFLOW,
            DIV_ZERO,
            REM_ZERO,
            SHIFT_AMOUNT,
            SHIFT_OVERFLOW,
            NOT_FINITE,
            CONVERT_RANGE,
            INDEX_RANGE,
            ASSERT_FAILED,
            TOO_MANY_ELEMENTS,
            TOO_MANY_STEPS,
            TOO_DEEP,
            NOT_CONSTANT,
            NO_VALUE,
            COUNT_RANGE,
        ] {
            assert!(m.len() <= 128 && m.is_ascii(), "{m}");
        }
    }

    #[test]
    fn messages_do_not_echo_spellings() {
        let source = "const secret_name = 1 / 0;";
        let failure = module(source, "secret_name").expect_err("rejected");
        assert!(!failure.0.contains("secret"));
    }
}
