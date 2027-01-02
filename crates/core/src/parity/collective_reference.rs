//! 集合通信の CPU の参照（spec TASK-1802 のポインタのみ）。
//!
//! 結果の一致を確かめる試験から呼ばれる。feature `test-support` の裏にだけ公開される。
//! 入力と出力は、リトルエンディアンで隙間なく並べた要素のバイト列。`inputs[r]` が rank `r` の入力。
//! 浮動小数の和と平均は、rank 0 から順に f64 で足し（平均は f64 で割り）、要素の型へ 1 回だけ丸める。

use super::binary16::{binary16_bits_to_f64, f64_to_binary16_bits};
use crate::collective::ReduceOp;
use crate::error::ContractError;
use crate::execution::DType;

/// 全部の入力を要素ごとに合わせた結果を返す。
///
/// # Errors
///
/// `InvalidArgument`: 入力が無い、長さが 0・そろわない・要素の倍数でない、`op` が `dtype` を受けない。
pub fn reference_all_reduce(
    inputs: &[&[u8]],
    dtype: DType,
    op: ReduceOp,
) -> Result<Vec<u8>, ContractError> {
    check_lengths(inputs)?;
    match dtype {
        DType::F32 => fold(
            inputs,
            |bytes| f64::from(f32::from_le_bytes(bytes)),
            |a, b| join_float(op, a, b),
            |value, count| (finish_float(op, value, count) as f32).to_le_bytes(),
        ),
        DType::F16 => fold(
            inputs,
            |bytes| binary16_bits_to_f64(u16::from_le_bytes(bytes)),
            |a, b| join_float(op, a, b),
            |value, count| f64_to_binary16_bits(finish_float(op, value, count)).to_le_bytes(),
        ),
        DType::U32 => fold(
            inputs,
            u32::from_le_bytes,
            integer(op, u32::wrapping_add)?,
            |value, _| value.to_le_bytes(),
        ),
        DType::I32 => fold(
            inputs,
            i32::from_le_bytes,
            integer(op, i32::wrapping_add)?,
            |value, _| value.to_le_bytes(),
        ),
        DType::Bool => Err(invalid("bool has no reduction")),
        DType::ComplexF32 | DType::ComplexF16 => Err(invalid("complex has no reduction")),
    }
}

/// 入力を rank の順に並べた列を返す。
///
/// # Errors
///
/// `InvalidArgument`: 入力が無い、長さが 0 かそろわない。
pub fn reference_all_gather(inputs: &[&[u8]]) -> Result<Vec<u8>, ContractError> {
    check_lengths(inputs)?;
    Ok(inputs.concat())
}

/// 和を等分し、添字 `r` に rank `r` の区間を入れて返す。
///
/// # Errors
///
/// `reference_all_reduce` の条件と、要素数が入力の数で割り切れないとき `InvalidArgument`。
pub fn reference_reduce_scatter(
    inputs: &[&[u8]],
    dtype: DType,
) -> Result<Vec<Vec<u8>>, ContractError> {
    let sum = reference_all_reduce(inputs, dtype, ReduceOp::Sum)?;
    let part = sum.len() / inputs.len();
    let element = usize::try_from(dtype.byte_size()).map_err(|_| invalid("element size"))?;
    if !sum.len().is_multiple_of(inputs.len()) || !part.is_multiple_of(element) {
        return Err(invalid("element count is not divisible by the input count"));
    }
    Ok(sum.chunks_exact(part).map(<[u8]>::to_vec).collect())
}

/// 全部の rank の範囲が持つ、rank `source` の内容を返す。
///
/// # Errors
///
/// `InvalidArgument`: 入力が無い、長さが 0 かそろわない、`source` が入力の数以上。
pub fn reference_copy_from_rank(inputs: &[&[u8]], source: usize) -> Result<Vec<u8>, ContractError> {
    check_lengths(inputs)?;
    inputs
        .get(source)
        .map(|bytes| bytes.to_vec())
        .ok_or_else(|| invalid("source rank is not less than the input count"))
}

fn check_lengths(inputs: &[&[u8]]) -> Result<(), ContractError> {
    let first = inputs.first().ok_or_else(|| invalid("no inputs"))?;
    if first.is_empty() || inputs.iter().any(|bytes| bytes.len() != first.len()) {
        return Err(invalid("input lengths must be equal and not zero"));
    }
    Ok(())
}

/// 要素ごとに、rank 0 から順に合わせる。
fn fold<const N: usize, V: Copy>(
    inputs: &[&[u8]],
    read: impl Fn([u8; N]) -> V,
    join: impl Fn(V, V) -> V,
    write: impl Fn(V, usize) -> [u8; N],
) -> Result<Vec<u8>, ContractError> {
    let columns = inputs
        .iter()
        .map(|bytes| match bytes.as_chunks::<N>() {
            (elements, []) => Ok(elements),
            _ => Err(invalid(
                "input length is not a multiple of the element size",
            )),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let [first, rest @ ..] = columns.as_slice() else {
        return Err(invalid("no inputs"));
    };
    Ok(first
        .iter()
        .enumerate()
        .flat_map(|(i, start)| {
            let value = rest
                .iter()
                .fold(read(*start), |value, column| join(value, read(column[i])));
            write(value, inputs.len())
        })
        .collect())
}

fn join_float(op: ReduceOp, a: f64, b: f64) -> f64 {
    match op {
        ReduceOp::Sum | ReduceOp::Mean => a + b,
        ReduceOp::Max | ReduceOp::Min if a.is_nan() || b.is_nan() => f64::NAN,
        ReduceOp::Max => a.max(b),
        ReduceOp::Min => a.min(b),
    }
}

fn finish_float(op: ReduceOp, value: f64, count: usize) -> f64 {
    match op {
        ReduceOp::Mean => value / count as f64,
        ReduceOp::Sum | ReduceOp::Max | ReduceOp::Min => value,
    }
}

fn integer<T: Ord>(op: ReduceOp, add: fn(T, T) -> T) -> Result<fn(T, T) -> T, ContractError> {
    match op {
        ReduceOp::Sum => Ok(add),
        ReduceOp::Max => Ok(T::max),
        ReduceOp::Min => Ok(T::min),
        ReduceOp::Mean => Err(invalid("mean does not accept integers")),
    }
}

fn invalid(reason: &str) -> ContractError {
    ContractError::InvalidArgument(format!("collective reference: {reason}"))
}
