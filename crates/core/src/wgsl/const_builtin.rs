//! 定数式での組み込み関数の評価（TASK-1618）。
//!
//! 入力は語の綴りと定数の引数の値で、返すのは結果の値。
//! 定数式で値を求めない語（`bitcast`・pack と unpack・ビット列の取り出しと挿入）は値なしで返し、
//! 定数式を要する文脈では呼び手が拒否する。実行時の文脈ではそのまま通る。
//! 浮動小数は演算ごとにその型で丸め、有限でない結果と f16 の範囲を超える丸めは拒否する。
//! 扱わないもの: `override` 式の値・`enable`・能力の判定。
//! 誤りは固定の英語の句と呼び出しの位置で、入力の断片を載せない。評価の手数を数え、panic しない。
//! crate の中だけにあり、`const_eval` の呼び出しの評価から呼ばれる。

use super::WgslScalar;
use super::ast::BinaryOperator;
use super::builtin_types::numeric_builtin;
use super::const_eval::{
    CONVERT_RANGE, ConstEvaluator, ConstValue, Flat, FloatKind, NO_VALUE, NOT_FINITE, OVERFLOW,
    ScalarValue, Shape, dot, f16_bits_from_f64, f16_bits_to_f32, flatten, float_arith, float_kind,
    int_info, leaf_op, pow2_f64, rebuild, wrap_int,
};
use super::resolve::SemanticError;
use super::span::Span;
use super::types::{Scalar, Type};

const CLAMP_BOUNDS: &str = "clamp lower bound exceeds upper bound";

type R<T> = Result<T, &'static str>;

/// 定数式で評価する語。
const EVALUATED: &[&str] = &[
    "abs",
    "acos",
    "acosh",
    "asin",
    "asinh",
    "atan",
    "atan2",
    "atanh",
    "ceil",
    "clamp",
    "cos",
    "cosh",
    "cross",
    "degrees",
    "determinant",
    "distance",
    "dot",
    "exp",
    "exp2",
    "faceForward",
    "floor",
    "fma",
    "fract",
    "frexp",
    "inverseSqrt",
    "ldexp",
    "length",
    "log",
    "log2",
    "max",
    "min",
    "mix",
    "modf",
    "normalize",
    "pow",
    "quantizeToF16",
    "radians",
    "reflect",
    "refract",
    "round",
    "saturate",
    "sign",
    "sin",
    "sinh",
    "smoothstep",
    "sqrt",
    "step",
    "tan",
    "tanh",
    "transpose",
    "trunc",
    "select",
    "all",
    "any",
    "countLeadingZeros",
    "countOneBits",
    "countTrailingZeros",
    "firstLeadingBit",
    "firstTrailingBit",
    "reverseBits",
    "dot4I8Packed",
    "dot4U8Packed",
];

/// 定数式で値を求めない語。
const NOT_EVALUATED: &[&str] = &[
    "extractBits",
    "insertBits",
    "pack4xI8",
    "pack4xU8",
    "pack4xI8Clamp",
    "pack4xU8Clamp",
    "unpack4xI8",
    "unpack4xU8",
    "pack2x16float",
    "pack2x16snorm",
    "pack2x16unorm",
    "pack4x8snorm",
    "pack4x8unorm",
    "unpack2x16float",
    "unpack2x16snorm",
    "unpack2x16unorm",
    "unpack4x8snorm",
    "unpack4x8unorm",
    "bitcast",
];

/// 組み込み関数 `name` を定数の引数 `args` で評価する。値を求めない語・知らない語は `None`。
pub(super) fn evaluate(
    ev: &ConstEvaluator<'_>,
    name: &str,
    args: Vec<ConstValue>,
    span: Span,
) -> Result<Option<ConstValue>, SemanticError> {
    if NOT_EVALUATED.contains(&name) || !EVALUATED.contains(&name) {
        return Ok(None);
    }
    let Some(word) = numeric_builtin(name) else {
        return Ok(None);
    };
    let err = |m: &'static str| SemanticError::new(m, span);
    let types = args
        .iter()
        .map(ConstValue::ty)
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| err(NO_VALUE))?;
    let overload = word
        .resolve(None, &types, true)
        .map_err(|e| err(e.message()))?;
    if overload.parameters.len() != args.len() {
        return Err(err(NO_VALUE));
    }
    let mut converted = Vec::with_capacity(args.len());
    for (arg, parameter) in args.into_iter().zip(&overload.parameters) {
        converted.push(ev.convert(arg, parameter, span)?);
    }
    let count: u64 = converted.iter().map(ConstValue::scalar_count).sum();
    ev.tick(count.saturating_mul(2).saturating_add(1), span)?;
    let value = compute(name, &converted, &overload.result).map_err(err)?;
    if value.ty().as_ref() != Some(&overload.result) {
        return Err(err(NO_VALUE));
    }
    Ok(Some(value))
}

fn compute(name: &str, args: &[ConstValue], result: &Type) -> R<ConstValue> {
    match name {
        "select" => return select(args),
        "all" | "any" => return all_any(name == "all", args),
        "modf" | "frexp" => return split(name == "frexp", args, result),
        _ => {}
    }
    let flats = args
        .iter()
        .map(flatten)
        .collect::<Option<Vec<_>>>()
        .ok_or(NO_VALUE)?;
    let first = flats.first().ok_or(NO_VALUE)?;
    let common = first.leaves.first().ok_or(NO_VALUE)?.scalar();
    match name {
        "dot" | "cross" | "length" | "distance" | "normalize" | "faceForward" | "reflect"
        | "refract" | "determinant" | "transpose" | "dot4I8Packed" | "dot4U8Packed" => {
            composite(name, &flats, common)
        }
        _ => componentwise(name, &flats),
    }
}

/// 成分ごとの語。スカラーの引数は全成分へ複製して使う。
fn componentwise(name: &str, flats: &[Flat]) -> R<ConstValue> {
    let n = flats.iter().map(|f| f.leaves.len()).max().ok_or(NO_VALUE)?;
    let shape = flats
        .iter()
        .find(|f| f.leaves.len() == n)
        .map(|f| f.shape)
        .ok_or(NO_VALUE)?;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let mut a = Vec::with_capacity(flats.len());
        for f in flats {
            let at = if f.shape == Shape::Scalar { 0 } else { i };
            a.push(*f.leaves.get(at).ok_or(NO_VALUE)?);
        }
        out.push(per_leaf(name, &a)?);
    }
    rebuild(shape, out).ok_or(NO_VALUE)
}

fn per_leaf(name: &str, a: &[ScalarValue]) -> R<ScalarValue> {
    let common = a.first().ok_or(NO_VALUE)?.scalar();
    match float_kind(common) {
        Some(kind) => float_leaf(name, kind, common, a),
        None => int_leaf(name, common, a),
    }
}

// ---- 浮動小数 ----

/// `common` の型の値へ丸め、有限でなければ拒否する。
fn finish(common: Scalar, x: f64) -> R<ScalarValue> {
    let value = ScalarValue::from_float(common, x).ok_or(NO_VALUE)?;
    if value.as_float().is_some_and(f64::is_finite) {
        Ok(value)
    } else {
        Err(NOT_FINITE)
    }
}

/// 超越関数など。f32 と f16 は f32 の関数で求め、結果の丸めは呼び手が型で行う。
fn tr(kind: FloatKind, x: f64, on32: fn(f32) -> f32, on64: fn(f64) -> f64) -> f64 {
    match kind {
        FloatKind::F32 | FloatKind::F16 => f64::from(on32(x as f32)),
        FloatKind::Abstract | FloatKind::F64 => on64(x),
    }
}

fn tr2(
    kind: FloatKind,
    x: f64,
    y: f64,
    on32: fn(f32, f32) -> f32,
    on64: fn(f64, f64) -> f64,
) -> f64 {
    match kind {
        FloatKind::F32 | FloatKind::F16 => f64::from(on32(x as f32, y as f32)),
        FloatKind::Abstract | FloatKind::F64 => on64(x, y),
    }
}

fn add(kind: FloatKind, x: f64, y: f64) -> R<f64> {
    float_arith(kind, BinaryOperator::Add, x, y)
}

fn sub(kind: FloatKind, x: f64, y: f64) -> R<f64> {
    float_arith(kind, BinaryOperator::Subtract, x, y)
}

fn mul(kind: FloatKind, x: f64, y: f64) -> R<f64> {
    float_arith(kind, BinaryOperator::Multiply, x, y)
}

fn div(kind: FloatKind, x: f64, y: f64) -> R<f64> {
    float_arith(kind, BinaryOperator::Divide, x, y)
}

fn float_leaf(name: &str, kind: FloatKind, c: Scalar, a: &[ScalarValue]) -> R<ScalarValue> {
    let f = |i: usize| -> R<f64> { a.get(i).and_then(ScalarValue::as_float).ok_or(NO_VALUE) };
    let out = |x: f64| finish(c, x);
    // 型で丸めた定数。
    let constant = |x: f64| -> R<f64> {
        ScalarValue::from_float(c, x)
            .and_then(|v| v.as_float())
            .ok_or(NO_VALUE)
    };
    match name {
        "abs" => out(f(0)?.abs()),
        "sign" => {
            let x = f(0)?;
            out(if x > 0.0 {
                1.0
            } else if x < 0.0 {
                -1.0
            } else {
                0.0
            })
        }
        "min" => {
            let (x, y) = (f(0)?, f(1)?);
            out(if y < x { y } else { x })
        }
        "max" => {
            let (x, y) = (f(0)?, f(1)?);
            out(if y > x { y } else { x })
        }
        "clamp" => {
            let (x, lo, hi) = (f(0)?, f(1)?, f(2)?);
            if lo > hi {
                return Err(CLAMP_BOUNDS);
            }
            out(x.max(lo).min(hi))
        }
        "saturate" => out(f(0)?.clamp(0.0, 1.0)),
        "step" => out(if f(1)? < f(0)? { 0.0 } else { 1.0 }),
        "ceil" => out(f(0)?.ceil()),
        "floor" => out(f(0)?.floor()),
        "trunc" => out(f(0)?.trunc()),
        "round" => out(f(0)?.round_ties_even()),
        "fract" => {
            let x = f(0)?;
            out(sub(kind, x, x.floor())?)
        }
        "radians" => out(mul(kind, f(0)?, constant(std::f64::consts::PI / 180.0)?)?),
        "degrees" => out(mul(kind, f(0)?, constant(180.0 / std::f64::consts::PI)?)?),
        "sin" => out(tr(kind, f(0)?, f32::sin, f64::sin)),
        "cos" => out(tr(kind, f(0)?, f32::cos, f64::cos)),
        "tan" => out(tr(kind, f(0)?, f32::tan, f64::tan)),
        "asin" => out(tr(kind, f(0)?, f32::asin, f64::asin)),
        "acos" => out(tr(kind, f(0)?, f32::acos, f64::acos)),
        "atan" => out(tr(kind, f(0)?, f32::atan, f64::atan)),
        "sinh" => out(tr(kind, f(0)?, f32::sinh, f64::sinh)),
        "cosh" => out(tr(kind, f(0)?, f32::cosh, f64::cosh)),
        "tanh" => out(tr(kind, f(0)?, f32::tanh, f64::tanh)),
        "asinh" => out(tr(kind, f(0)?, f32::asinh, f64::asinh)),
        "acosh" => out(tr(kind, f(0)?, f32::acosh, f64::acosh)),
        "atanh" => out(tr(kind, f(0)?, f32::atanh, f64::atanh)),
        "exp" => out(tr(kind, f(0)?, f32::exp, f64::exp)),
        "exp2" => out(tr(kind, f(0)?, f32::exp2, f64::exp2)),
        "log" => out(tr(kind, f(0)?, f32::ln, f64::ln)),
        "log2" => out(tr(kind, f(0)?, f32::log2, f64::log2)),
        "sqrt" => out(tr(kind, f(0)?, f32::sqrt, f64::sqrt)),
        "inverseSqrt" => out(tr(kind, f(0)?, |v| 1.0 / v.sqrt(), |v| 1.0 / v.sqrt())),
        "atan2" => out(tr2(kind, f(0)?, f(1)?, f32::atan2, f64::atan2)),
        "pow" => out(tr2(kind, f(0)?, f(1)?, f32::powf, f64::powf)),
        "fma" => out(match kind {
            FloatKind::F32 | FloatKind::F16 => {
                f64::from((f(0)? as f32).mul_add(f(1)? as f32, f(2)? as f32))
            }
            FloatKind::Abstract | FloatKind::F64 => f(0)?.mul_add(f(1)?, f(2)?),
        }),
        "mix" => {
            let (x, y, t) = (f(0)?, f(1)?, f(2)?);
            let left = mul(kind, x, sub(kind, 1.0, t)?)?;
            out(add(kind, left, mul(kind, y, t)?)?)
        }
        "smoothstep" => {
            let (lo, hi, x) = (f(0)?, f(1)?, f(2)?);
            let t = div(kind, sub(kind, x, lo)?, sub(kind, hi, lo)?)?.clamp(0.0, 1.0);
            let curve = sub(kind, 3.0, mul(kind, 2.0, t)?)?;
            out(mul(kind, mul(kind, t, t)?, curve)?)
        }
        "ldexp" => {
            let exponent = a.get(1).and_then(ScalarValue::as_int).ok_or(NO_VALUE)?;
            let mut remaining = i64::try_from(exponent.clamp(-2200, 2200)).map_err(|_| NO_VALUE)?;
            let mut x = f(0)?;
            while remaining != 0 {
                let step = remaining.clamp(-1000, 1000);
                x *= pow2_f64(step);
                remaining -= step;
            }
            out(x)
        }
        "quantizeToF16" => {
            let bits = f16_bits_from_f64(f(0)?);
            if bits & 0x7FFF >= 0x7C00 {
                return Err(CONVERT_RANGE);
            }
            Ok(ScalarValue::F32(f16_bits_to_f32(bits)))
        }
        _ => Err(NO_VALUE),
    }
}

// ---- 整数 ----

fn int_leaf(name: &str, c: Scalar, a: &[ScalarValue]) -> R<ScalarValue> {
    let (bits, signed) = int_info(c).ok_or(NO_VALUE)?;
    let i = |n: usize| -> R<i128> { a.get(n).and_then(ScalarValue::as_int).ok_or(NO_VALUE) };
    let make = |v: i128| ScalarValue::from_int(c, wrap_int(v, bits, signed)).ok_or(OVERFLOW);
    let x = i(0)?;
    let mask: u128 = (1u128 << bits) - 1;
    let u = (x as u128) & mask;
    match name {
        "abs" if c == Scalar::AbstractInt && x.abs() > i64::MAX as i128 => Err(OVERFLOW),
        "abs" => make(x.abs()),
        "sign" => make(x.signum()),
        "min" => make(x.min(i(1)?)),
        "max" => make(x.max(i(1)?)),
        "clamp" => {
            let (lo, hi) = (i(1)?, i(2)?);
            if lo > hi {
                return Err(CLAMP_BOUNDS);
            }
            make(x.max(lo).min(hi))
        }
        "countOneBits" => make(i128::from(u.count_ones())),
        "countLeadingZeros" => make(i128::from(u.leading_zeros()) - (128 - i128::from(bits))),
        "countTrailingZeros" => make(if u == 0 {
            i128::from(bits)
        } else {
            i128::from(u.trailing_zeros())
        }),
        "firstLeadingBit" => {
            let w = if signed && x < 0 { !u & mask } else { u };
            make(if w == 0 {
                -1
            } else {
                i128::from(127 - w.leading_zeros())
            })
        }
        "firstTrailingBit" => make(if u == 0 {
            -1
        } else {
            i128::from(u.trailing_zeros())
        }),
        "reverseBits" => {
            make(i128::try_from(u.reverse_bits() >> (128 - bits)).map_err(|_| OVERFLOW)?)
        }
        _ => Err(NO_VALUE),
    }
}

// ---- 合成の語 ----

fn leaf_of(flat: &Flat, index: usize) -> R<ScalarValue> {
    flat.leaves.get(index).copied().ok_or(NO_VALUE)
}

fn op(c: Scalar, o: BinaryOperator, x: &ScalarValue, y: &ScalarValue) -> R<ScalarValue> {
    leaf_op(o, c, x, y)
}

fn dot_of(c: Scalar, a: &Flat, b: &Flat) -> R<ScalarValue> {
    if a.leaves.len() != b.leaves.len() {
        return Err(NO_VALUE);
    }
    dot(c, a.leaves.iter().zip(b.leaves.iter()))
}

fn sqrt_of(c: Scalar, v: &ScalarValue) -> R<ScalarValue> {
    let kind = float_kind(c).ok_or(NO_VALUE)?;
    let x = v.as_float().ok_or(NO_VALUE)?;
    finish(c, tr(kind, x, f32::sqrt, f64::sqrt))
}

/// ベクトルの長さ。スカラーは絶対値。
fn length_of(c: Scalar, v: &Flat) -> R<ScalarValue> {
    if v.shape == Shape::Scalar {
        let x = leaf_of(v, 0)?.as_float().ok_or(NO_VALUE)?;
        return finish(c, x.abs());
    }
    sqrt_of(c, &dot_of(c, v, v)?)
}

fn constant_of(c: Scalar, x: f64) -> R<ScalarValue> {
    ScalarValue::from_float(c, x).ok_or(NO_VALUE)
}

fn composite(name: &str, flats: &[Flat], c: Scalar) -> R<ConstValue> {
    let arg = |i: usize| flats.get(i).ok_or(NO_VALUE);
    let a = arg(0)?;
    let vector = |leaves: Vec<ScalarValue>| rebuild(a.shape, leaves).ok_or(NO_VALUE);
    match name {
        "dot" => Ok(ConstValue::Scalar(dot_of(c, a, arg(1)?)?)),
        "length" => Ok(ConstValue::Scalar(length_of(c, a)?)),
        "distance" => {
            let b = arg(1)?;
            if a.shape == Shape::Scalar {
                let d = op(
                    c,
                    BinaryOperator::Subtract,
                    &leaf_of(a, 0)?,
                    &leaf_of(b, 0)?,
                )?;
                let x = d.as_float().ok_or(NO_VALUE)?;
                return Ok(ConstValue::Scalar(finish(c, x.abs())?));
            }
            let diff = a
                .leaves
                .iter()
                .zip(b.leaves.iter())
                .map(|(x, y)| op(c, BinaryOperator::Subtract, x, y))
                .collect::<R<Vec<_>>>()?;
            let flat = Flat {
                shape: a.shape,
                leaves: diff,
            };
            Ok(ConstValue::Scalar(length_of(c, &flat)?))
        }
        "normalize" => {
            let length = length_of(c, a)?;
            vector(
                a.leaves
                    .iter()
                    .map(|x| op(c, BinaryOperator::Divide, x, &length))
                    .collect::<R<Vec<_>>>()?,
            )
        }
        "faceForward" => {
            let d = dot_of(c, arg(1)?, arg(2)?)?.as_float().ok_or(NO_VALUE)?;
            if d < 0.0 {
                return vector(a.leaves.clone());
            }
            vector(
                a.leaves
                    .iter()
                    .map(|x| finish(c, -x.as_float().ok_or(NO_VALUE)?))
                    .collect::<R<Vec<_>>>()?,
            )
        }
        "reflect" => {
            let b = arg(1)?;
            let k = op(
                c,
                BinaryOperator::Multiply,
                &constant_of(c, 2.0)?,
                &dot_of(c, b, a)?,
            )?;
            let mut out = Vec::with_capacity(a.leaves.len());
            for (x, y) in a.leaves.iter().zip(b.leaves.iter()) {
                let scaled = op(c, BinaryOperator::Multiply, &k, y)?;
                out.push(op(c, BinaryOperator::Subtract, x, &scaled)?);
            }
            vector(out)
        }
        "refract" => refract(c, a, arg(1)?, &leaf_of(arg(2)?, 0)?),
        "cross" => {
            let b = arg(1)?;
            let pair = |i: usize, j: usize| -> R<ScalarValue> {
                let p = op(
                    c,
                    BinaryOperator::Multiply,
                    &leaf_of(a, i)?,
                    &leaf_of(b, j)?,
                )?;
                let q = op(
                    c,
                    BinaryOperator::Multiply,
                    &leaf_of(a, j)?,
                    &leaf_of(b, i)?,
                )?;
                op(c, BinaryOperator::Subtract, &p, &q)
            };
            vector(vec![pair(1, 2)?, pair(2, 0)?, pair(0, 1)?])
        }
        "determinant" => {
            let Shape::Matrix(columns, rows) = a.shape else {
                return Err(NO_VALUE);
            };
            if columns != rows || !(2..=4).contains(&columns) || rows == 0 {
                return Err(NO_VALUE);
            }
            let kind = float_kind(c).ok_or(NO_VALUE)?;
            let values = a
                .leaves
                .iter()
                .map(|v| v.as_float().ok_or(NO_VALUE))
                .collect::<R<Vec<_>>>()?;
            let matrix: Vec<Vec<f64>> = values.chunks_exact(rows).map(<[f64]>::to_vec).collect();
            Ok(ConstValue::Scalar(finish(c, det(kind, &matrix)?)?))
        }
        "transpose" => {
            let Shape::Matrix(columns, rows) = a.shape else {
                return Err(NO_VALUE);
            };
            let mut out = Vec::with_capacity(a.leaves.len());
            for j in 0..rows {
                for i in 0..columns {
                    out.push(leaf_of(a, i.checked_mul(rows).ok_or(NO_VALUE)? + j)?);
                }
            }
            rebuild(Shape::Matrix(rows, columns), out).ok_or(NO_VALUE)
        }
        "dot4I8Packed" | "dot4U8Packed" => {
            let word = |f: &Flat| -> R<[u8; 4]> {
                let v = leaf_of(f, 0)?.as_int().ok_or(NO_VALUE)?;
                Ok(u32::try_from(v).map_err(|_| NO_VALUE)?.to_le_bytes())
            };
            let (x, y) = (word(a)?, word(arg(1)?)?);
            if name == "dot4I8Packed" {
                let sum: i32 = x
                    .iter()
                    .zip(&y)
                    .map(|(p, q)| i32::from(*p as i8) * i32::from(*q as i8))
                    .sum();
                Ok(ConstValue::Scalar(ScalarValue::I32(sum)))
            } else {
                let sum: u32 = x
                    .iter()
                    .zip(&y)
                    .map(|(p, q)| u32::from(*p) * u32::from(*q))
                    .sum();
                Ok(ConstValue::Scalar(ScalarValue::U32(sum)))
            }
        }
        _ => Err(NO_VALUE),
    }
}

fn refract(c: Scalar, e1: &Flat, e2: &Flat, eta: &ScalarValue) -> R<ConstValue> {
    use BinaryOperator::{Add, Multiply, Subtract};
    let one = constant_of(c, 1.0)?;
    let d = dot_of(c, e2, e1)?;
    let squared = op(c, Multiply, &d, &d)?;
    let inner = op(c, Subtract, &one, &squared)?;
    let scaled = op(c, Multiply, &op(c, Multiply, eta, eta)?, &inner)?;
    let k = op(c, Subtract, &one, &scaled)?;
    let leaves = if k.as_float().ok_or(NO_VALUE)? < 0.0 {
        let zero = constant_of(c, 0.0)?;
        vec![zero; e1.leaves.len()]
    } else {
        let s = sqrt_of(c, &k)?;
        let lead = op(c, Add, &op(c, Multiply, eta, &d)?, &s)?;
        let mut out = Vec::with_capacity(e1.leaves.len());
        for (x, y) in e1.leaves.iter().zip(e2.leaves.iter()) {
            let left = op(c, Multiply, eta, x)?;
            out.push(op(c, Subtract, &left, &op(c, Multiply, &lead, y)?)?);
        }
        out
    };
    rebuild(e1.shape, leaves).ok_or(NO_VALUE)
}

/// 行列式。第 1 列に沿った余因子展開で、演算ごとに丸める。
fn det(kind: FloatKind, m: &[Vec<f64>]) -> R<f64> {
    if m.len() == 1 {
        return m.first().and_then(|c| c.first()).copied().ok_or(NO_VALUE);
    }
    let lead = m.first().ok_or(NO_VALUE)?;
    let mut acc = 0.0;
    for (i, head) in lead.iter().enumerate() {
        let minor: Vec<Vec<f64>> = m
            .iter()
            .skip(1)
            .map(|col| {
                col.iter()
                    .enumerate()
                    .filter(|(j, _)| *j != i)
                    .map(|(_, v)| *v)
                    .collect()
            })
            .collect();
        let term = mul(kind, *head, det(kind, &minor)?)?;
        acc = if i % 2 == 0 {
            add(kind, acc, term)?
        } else {
            sub(kind, acc, term)?
        };
    }
    Ok(acc)
}

// ---- 論理・結果の構造体 ----

fn select(args: &[ConstValue]) -> R<ConstValue> {
    let [when_false, when_true, condition] = args else {
        return Err(NO_VALUE);
    };
    if let ConstValue::Scalar(ScalarValue::Bool(b)) = condition {
        return Ok(if *b { when_true } else { when_false }.clone());
    }
    let (f, t, cond) = (
        flatten(when_false).ok_or(NO_VALUE)?,
        flatten(when_true).ok_or(NO_VALUE)?,
        flatten(condition).ok_or(NO_VALUE)?,
    );
    let mut out = Vec::with_capacity(cond.leaves.len());
    for (i, flag) in cond.leaves.iter().enumerate() {
        let pick = if flag.as_bool().ok_or(NO_VALUE)? {
            &t
        } else {
            &f
        };
        out.push(leaf_of(pick, i)?);
    }
    rebuild(Shape::Vector(out.len()), out).ok_or(NO_VALUE)
}

fn all_any(all: bool, args: &[ConstValue]) -> R<ConstValue> {
    let [one] = args else {
        return Err(NO_VALUE);
    };
    let flat = flatten(one).ok_or(NO_VALUE)?;
    let mut flags = Vec::with_capacity(flat.leaves.len());
    for leaf in &flat.leaves {
        flags.push(leaf.as_bool().ok_or(NO_VALUE)?);
    }
    let truth = if all {
        flags.iter().all(|b| *b)
    } else {
        flags.iter().any(|b| *b)
    };
    Ok(ConstValue::Scalar(ScalarValue::Bool(truth)))
}

/// 2 進の指数と仮数への分解。`x` は有限。0 は (0, 0)。
fn frexp64(x: f64) -> (f64, i64) {
    if x == 0.0 || !x.is_finite() {
        return (x, 0);
    }
    let (y, shift) = if x.abs() < f64::MIN_POSITIVE {
        (x * pow2_f64(54), -54)
    } else {
        (x, 0)
    };
    let bits = y.to_bits();
    let exponent = i64::try_from((bits >> 52) & 0x7FF).unwrap_or(0) - 1022;
    let fraction = f64::from_bits((bits & !(0x7FFu64 << 52)) | (1022u64 << 52));
    (fraction, exponent + shift)
}

/// `modf`（小数部と整数部）と `frexp`（仮数と指数）。結果は 2 メンバーの構造体。
fn split(frexp: bool, args: &[ConstValue], result: &Type) -> R<ConstValue> {
    let Type::Named(named) = result else {
        return Err(NO_VALUE);
    };
    let [one] = args else {
        return Err(NO_VALUE);
    };
    let flat = flatten(one).ok_or(NO_VALUE)?;
    let c = leaf_of(&flat, 0)?.scalar();
    let kind = float_kind(c).ok_or(NO_VALUE)?;
    let exponent_type = Scalar::Concrete(match kind {
        FloatKind::F16 => WgslScalar::I16,
        FloatKind::F64 => WgslScalar::I64,
        FloatKind::F32 | FloatKind::Abstract => WgslScalar::I32,
    });
    let (mut firsts, mut seconds) = (Vec::new(), Vec::new());
    for leaf in &flat.leaves {
        let x = leaf.as_float().ok_or(NO_VALUE)?;
        if frexp {
            let (fraction, exponent) = frexp64(x);
            firsts.push(finish(c, fraction)?);
            seconds
                .push(ScalarValue::from_int(exponent_type, i128::from(exponent)).ok_or(OVERFLOW)?);
        } else {
            let whole = x.trunc();
            firsts.push(finish(c, x - whole)?);
            seconds.push(finish(c, whole)?);
        }
    }
    let members = vec![
        rebuild(flat.shape, firsts).ok_or(NO_VALUE)?,
        rebuild(flat.shape, seconds).ok_or(NO_VALUE)?,
    ];
    Ok(ConstValue::BuiltinResult {
        ty: *named,
        members,
    })
}

#[cfg(test)]
mod tests {
    use super::super::ast::{Declaration, Expression, StatementKind, TranslationUnit};
    use super::super::const_eval::NOT_CONSTANT;
    use super::super::parse_source;
    use super::super::resolve::{Resolution, resolve};
    use super::super::typecheck::Checker;
    use super::*;

    type Failure = (&'static str, (u32, u32));
    type V = ScalarValue;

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
        let pos = |e: SemanticError| {
            let loc = e.span().location(source).expect("location");
            (e.message(), (loc.line, loc.column))
        };
        let checker = Checker::new(&unit, source, &resolution, &count).map_err(pos)?;
        f(&ev, &checker, &unit, &resolution).map_err(pos)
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

    fn rej(expr: &str) -> Failure {
        module(&format!("const zz = {expr};"), "zz").expect_err("rejected")
    }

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

    fn s(v: ScalarValue) -> ConstValue {
        ConstValue::Scalar(v)
    }

    fn f32s(xs: &[f32]) -> ConstValue {
        ConstValue::Vector(xs.iter().map(|x| V::F32(*x)).collect())
    }

    fn ty_of(expr: &str) -> Option<Type> {
        val(expr).ty()
    }

    #[test]
    fn every_numeric_word_is_in_exactly_one_group() {
        assert_eq!(EVALUATED.len(), 62);
        assert_eq!(NOT_EVALUATED.len(), 19);
        let mut all: Vec<&str> = EVALUATED.iter().chain(NOT_EVALUATED).copied().collect();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), 81);
        for word in &all {
            assert!(numeric_builtin(word).is_some(), "{word}");
        }
    }

    #[test]
    fn eleven_words_evaluate() {
        assert_eq!(val("modf(1.5).fract"), s(V::F32(0.5)));
        assert_eq!(val("modf(1.5).whole"), s(V::F32(1.0)));
        assert_eq!(val("modf(vec2(1.5, 2.25)).whole"), f32s(&[1.0, 2.0]));
        assert_eq!(val("frexp(8.0).fract"), s(V::F32(0.5)));
        assert_eq!(val("frexp(8.0).exp"), s(V::I32(4)));
        assert_eq!(val("frexp(8.0h).exp"), s(V::I16(4)));
        assert_eq!(val("frexp(0.0).exp"), s(V::I32(0)));
        assert_eq!(valt("f32", "ldexp(1.0, 3)"), s(V::F32(8.0)));
        let v2 = "vec2<f32>";
        assert_eq!(
            valt(
                v2,
                "faceForward(vec2(1.0, 2.0), vec2(1.0, 0.0), vec2(1.0, 0.0))"
            ),
            f32s(&[-1.0, -2.0])
        );
        assert_eq!(
            valt(v2, "reflect(vec2(1.0, -1.0), vec2(0.0, 1.0))"),
            f32s(&[1.0, 1.0])
        );
        assert_eq!(
            valt(v2, "refract(vec2(0.0, -1.0), vec2(0.0, 1.0), 1.0)"),
            f32s(&[0.0, -1.0])
        );
        assert_eq!(
            valt(v2, "refract(vec2(1.0, 0.0), vec2(0.0, 1.0), 2.0)"),
            f32s(&[0.0, 0.0])
        );
        assert_eq!(valt("f32", "mix(0.0, 10.0, 0.25)"), s(V::F32(2.5)));
        assert_eq!(valt("f32", "smoothstep(0.0, 1.0, 0.5)"), s(V::F32(0.5)));
        assert_eq!(
            valt(
                "mat3x2<f32>",
                "transpose(mat2x3<f32>(1.0, 2.0, 3.0, 4.0, 5.0, 6.0))"
            ),
            ConstValue::Matrix(vec![
                vec![V::F32(1.0), V::F32(4.0)],
                vec![V::F32(2.0), V::F32(5.0)],
                vec![V::F32(3.0), V::F32(6.0)],
            ])
        );
        assert_eq!(
            valt("f32", "determinant(mat2x2<f32>(1.0, 2.0, 3.0, 4.0))"),
            s(V::F32(-2.0))
        );
        assert_eq!(
            valt(
                "f32",
                "determinant(mat3x3<f32>(2.0, 0.0, 0.0, 0.0, 3.0, 0.0, 0.0, 0.0, 4.0))"
            ),
            s(V::F32(24.0))
        );
        assert_eq!(val("quantizeToF16(1.0)"), s(V::F32(1.0)));
    }

    #[test]
    fn rejected_words_have_no_constant_value() {
        let calls = [
            "extractBits(1u, 0u, 1u)",
            "insertBits(1u, 1u, 0u, 1u)",
            "pack4xI8(vec4<i32>(1, 2, 3, 4))",
            "pack4xU8(vec4<u32>(1, 2, 3, 4))",
            "pack4xI8Clamp(vec4<i32>(1, 2, 3, 4))",
            "pack4xU8Clamp(vec4<u32>(1, 2, 3, 4))",
            "unpack4xI8(1u)",
            "unpack4xU8(1u)",
            "pack2x16float(vec2<f32>(1.0, 2.0))",
            "pack2x16snorm(vec2<f32>(1.0, 2.0))",
            "pack2x16unorm(vec2<f32>(1.0, 2.0))",
            "pack4x8snorm(vec4<f32>(1.0, 2.0, 3.0, 4.0))",
            "pack4x8unorm(vec4<f32>(1.0, 2.0, 3.0, 4.0))",
            "unpack2x16float(1u)",
            "unpack2x16snorm(1u)",
            "unpack2x16unorm(1u)",
            "unpack4x8snorm(1u)",
            "unpack4x8unorm(1u)",
            "bitcast<u32>(1u)",
        ];
        for call in calls {
            assert_eq!(rej(call), (NOT_CONSTANT, (1, 12)), "{call}");
            assert_eq!(runtime(call), Ok(None), "{call}");
        }
        let assert_source = "const_assert extractBits(1u, 0u, 1u) == 0u;\nconst a = 1;";
        assert_eq!(
            module(assert_source, "a").expect_err("assert").0,
            NOT_CONSTANT
        );
        let count = run(
            "var<private> a: array<u32, extractBits(1u, 0u, 1u)>;",
            |_, _, _, _| Ok(()),
        );
        assert_eq!(count.expect_err("count").0, NOT_CONSTANT);
    }

    #[test]
    fn quantize_to_f16_range() {
        assert_eq!(val("quantizeToF16(65504.0)"), s(V::F32(65504.0)));
        assert_eq!(rej("quantizeToF16(65520.0)").0, CONVERT_RANGE);
        assert_eq!(rej("quantizeToF16(-65520.0)").0, CONVERT_RANGE);
    }

    #[test]
    fn non_finite_results_are_rejected() {
        for call in [
            "sqrt(-1.0)",
            "log(0.0)",
            "inverseSqrt(0.0)",
            "normalize(vec2(0.0, 0.0))",
            "acos(2.0)",
            "ldexp(1.0, 5000)",
        ] {
            assert_eq!(rej(call).0, NOT_FINITE, "{call}");
        }
    }

    #[test]
    fn clamp_bounds() {
        assert_eq!(rej("clamp(1, 3, 2)").0, CLAMP_BOUNDS);
        assert_eq!(rej("clamp(1.0, 3.0, 2.0)").0, CLAMP_BOUNDS);
        assert_eq!(val("clamp(5, 1, 3)"), s(V::AbstractInt(3)));
    }

    #[test]
    fn integer_words() {
        assert_eq!(val("abs(-2147483647i - 1i)"), s(V::I32(i32::MIN)));
        assert_eq!(rej("abs(-9223372036854775807 - 1)").0, OVERFLOW);
        assert_eq!(
            rej("dot(vec2(4611686018427387904, 0), vec2(4, 0))").0,
            OVERFLOW
        );
        assert_eq!(
            val("dot(vec2<i32>(2147483647, 0), vec2<i32>(2, 0))"),
            s(V::I32(-2))
        );
        assert_eq!(val("countLeadingZeros(1u)"), s(V::U32(31)));
        assert_eq!(val("countOneBits(7u)"), s(V::U32(3)));
        assert_eq!(val("countTrailingZeros(8u)"), s(V::U32(3)));
        assert_eq!(val("countTrailingZeros(0u)"), s(V::U32(32)));
        assert_eq!(val("firstLeadingBit(-1i)"), s(V::I32(-1)));
        assert_eq!(val("firstLeadingBit(8u)"), s(V::U32(3)));
        assert_eq!(val("firstTrailingBit(0u)"), s(V::U32(u32::MAX)));
        assert_eq!(val("reverseBits(1u)"), s(V::U32(0x8000_0000)));
        assert_eq!(val("dot4I8Packed(0x01020304u, 0x01010101u)"), s(V::I32(10)));
        assert_eq!(val("dot4I8Packed(0xFFFFFFFFu, 0x01010101u)"), s(V::I32(-4)));
        assert_eq!(
            val("dot4U8Packed(0xFFFFFFFFu, 0x01010101u)"),
            s(V::U32(1020))
        );
    }

    #[test]
    fn exact_words_evaluate() {
        let af = |x: f64| s(V::AbstractFloat(x));
        assert_eq!(val("abs(-3)"), s(V::AbstractInt(3)));
        assert_eq!(val("min(2, 5)"), s(V::AbstractInt(2)));
        assert_eq!(val("max(2, 5)"), s(V::AbstractInt(5)));
        assert_eq!(val("sign(-2.5)"), af(-1.0));
        assert_eq!(val("ceil(1.2)"), af(2.0));
        assert_eq!(val("floor(-1.2)"), af(-2.0));
        assert_eq!(val("round(2.5)"), af(2.0));
        assert_eq!(val("round(3.5)"), af(4.0));
        assert_eq!(val("trunc(-1.7)"), af(-1.0));
        assert_eq!(val("fract(1.25)"), af(0.25));
        assert_eq!(val("saturate(2.0)"), af(1.0));
        assert_eq!(val("step(1.0, 2.0)"), af(1.0));
        assert_eq!(val("step(2.0, 1.0)"), af(0.0));
        assert_eq!(val("min(2.0, 1.0)"), af(1.0));
        assert_eq!(val("sqrt(4.0)"), af(2.0));
        assert_eq!(val("length(vec2(3.0, 4.0))"), af(5.0));
        assert_eq!(val("distance(vec2(1.0, 1.0), vec2(4.0, 5.0))"), af(5.0));
        assert_eq!(
            val("dot(vec3(1.0, 2.0, 3.0), vec3(4.0, 5.0, 6.0))"),
            af(32.0)
        );
        assert_eq!(
            val("normalize(vec2(2.0, 0.0))"),
            ConstValue::Vector(vec![V::AbstractFloat(1.0), V::AbstractFloat(0.0)])
        );
        assert_eq!(
            val("cross(vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0))"),
            ConstValue::Vector(vec![
                V::AbstractFloat(0.0),
                V::AbstractFloat(0.0),
                V::AbstractFloat(1.0)
            ])
        );
        assert_eq!(val("select(1, 2, true)"), s(V::AbstractInt(2)));
        assert_eq!(val("select(1, 2, false)"), s(V::AbstractInt(1)));
        assert_eq!(val("all(vec2(true, false))"), s(V::Bool(false)));
        assert_eq!(val("any(vec2(true, false))"), s(V::Bool(true)));
        assert_eq!(valt("f16", "abs(-1.5h)"), s(V::F16(0x3E00)));
        assert_eq!(valt("f32", "sqrt(4.0f)"), s(V::F32(2.0)));
    }

    #[test]
    fn transcendental_words_accept_and_type() {
        let abstract_float = Some(Type::Scalar(Scalar::AbstractFloat));
        for call in [
            "sin(0.5)",
            "cos(0.5)",
            "tan(0.5)",
            "asin(0.5)",
            "acos(0.5)",
            "atan(0.5)",
            "sinh(0.5)",
            "cosh(0.5)",
            "tanh(0.5)",
            "asinh(0.5)",
            "acosh(1.5)",
            "atanh(0.5)",
            "exp(0.5)",
            "exp2(0.5)",
            "log(1.5)",
            "log2(1.5)",
            "inverseSqrt(4.0)",
            "pow(2.0, 3.0)",
            "atan2(1.0, 1.0)",
            "fma(1.0, 2.0, 3.0)",
            "degrees(1.0)",
            "radians(1.0)",
        ] {
            assert_eq!(ty_of(call), abstract_float, "{call}");
        }
        let f32_type = Some(Type::Scalar(Scalar::Concrete(WgslScalar::F32)));
        assert_eq!(valt("f32", "sin(0.5)").ty(), f32_type);
        let f16_type = Some(Type::Scalar(Scalar::Concrete(WgslScalar::F16)));
        assert_eq!(valt("f16", "exp(0.5h)").ty(), f16_type);
    }

    #[test]
    fn abstract_arguments_concretize() {
        assert_eq!(valt("f32", "abs(-1.5)"), s(V::F32(1.5)));
        assert_eq!(
            val("quantizeToF16(1.0)").ty(),
            Some(Type::Scalar(Scalar::Concrete(WgslScalar::F32)))
        );
    }

    #[test]
    fn evaluation_charges_steps() {
        let result = run("const a = 1;", |ev, _, _, _| {
            let vector = ConstValue::Vector(vec![V::F32(1.0); 3]);
            let before = ev.steps();
            evaluate(ev, "dot", vec![vector.clone(), vector], Span::new(0, 0))?;
            assert!(ev.steps() - before >= 7);
            Ok(())
        });
        assert_eq!(result, Ok(()));
    }

    #[test]
    fn odd_inputs_never_panic() {
        let result = run("const a = 1;", |ev, _, _, _| {
            let span = Span::new(0, 0);
            let one = || s(V::I32(1));
            let array = ConstValue::Array {
                element: Type::Scalar(Scalar::Concrete(WgslScalar::I32)),
                items: Vec::new(),
            };
            let record = ConstValue::Struct {
                decl: 0,
                members: Vec::new(),
            };
            assert!(evaluate(ev, "abs", Vec::new(), span).is_err());
            assert!(evaluate(ev, "abs", vec![one(), one()], span).is_err());
            assert!(evaluate(ev, "abs", vec![s(V::Bool(true))], span).is_err());
            assert!(evaluate(ev, "abs", vec![array], span).is_err());
            assert!(evaluate(ev, "dot", vec![record], span).is_err());
            assert!(evaluate(ev, "min", vec![one(), s(V::U32(1))], span).is_err());
            assert_eq!(evaluate(ev, "", vec![one()], span)?, None);
            assert_eq!(evaluate(ev, "no_such_word", vec![one()], span)?, None);
            assert_eq!(evaluate(ev, "bitcast", vec![one()], span)?, None);
            Ok(())
        });
        assert_eq!(result, Ok(()));
    }

    #[test]
    fn messages_are_short_ascii() {
        assert!(CLAMP_BOUNDS.len() <= 128 && CLAMP_BOUNDS.is_ascii());
    }

    #[test]
    fn messages_do_not_echo_spellings() {
        let failure = module("const secret_low = clamp(1, 3, 2);", "secret_low").expect_err("bad");
        assert!(!failure.0.contains("secret"));
    }
}
