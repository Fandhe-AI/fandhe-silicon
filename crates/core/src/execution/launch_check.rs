//! compute の起動の前に、定数の長さ・スレッドグループの大きさ・共有メモリ・間接の引数を照らす純粋関数。
//!
//! どれも状態を持たず、入力を変えない。背後実装の記録の口が呼ぶのは `validate_constant_alignment` と `validate_threadgroup`。
//! 対応づけ: TASK-2040（ポインタのみ）。

use super::{ConstantBinding, ThreadgroupMemory};
use crate::error::ContractError;

/// 定数の長さの整列。バイト数。
const CONSTANT_LEN_ALIGNMENT: usize = 4;

/// 定数の `bytes` の長さが、1 件ずつ 4 の倍数かを照らす。
///
/// 空の `bytes` は通る。長さの合計は照らさない。
///
/// ```
/// use fandhe_silicon_core::execution::{ConstantBinding, validate_constant_alignment};
/// assert!(validate_constant_alignment(&[ConstantBinding::new(0, &[0; 8])]).is_ok());
/// // 合計は 8 でも、1 件ずつ見る。
/// let split = [ConstantBinding::new(0, &[0; 6]), ConstantBinding::new(1, &[0; 2])];
/// assert!(validate_constant_alignment(&split).is_err());
/// ```
///
/// # Errors
///
/// 4 の倍数でない最初の 1 件の `ContractError::InvalidArgument`。
pub fn validate_constant_alignment(consts: &[ConstantBinding<'_>]) -> Result<(), ContractError> {
    match consts
        .iter()
        .find(|c| !c.bytes.len().is_multiple_of(CONSTANT_LEN_ALIGNMENT))
    {
        Some(c) => Err(ContractError::InvalidArgument(format!(
            "constant slot {} has {} bytes, which is not a multiple of {CONSTANT_LEN_ALIGNMENT}",
            c.slot,
            c.bytes.len()
        ))),
        None => Ok(()),
    }
}

/// [`validate_threadgroup`] が照らす上限。欄は全部要る。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThreadgroupLimits {
    /// 次元ごとのスレッド数の上限。
    pub max_threads: [u32; 3],
    /// 3 次元の積の上限。
    pub max_total_threads: u64,
    /// 1 つのスレッドグループの共有メモリの上限。バイト数。
    pub max_memory_bytes: u64,
}

/// スレッドグループの大きさと共有メモリを、上限に照らす。
///
/// `static_memory_bytes` は、パイプラインが `memory` とは別に持つ共有メモリの大きさ。無ければ 0。
/// `memory` の `index` は見ない。
///
/// ```
/// use fandhe_silicon_core::execution::{ThreadgroupLimits, ThreadgroupMemory, validate_threadgroup};
/// let limits = ThreadgroupLimits {
///     max_threads: [1024, 1024, 64],
///     max_total_threads: 1024,
///     max_memory_bytes: 32768,
/// };
/// let memory = [ThreadgroupMemory::new(0, 32000)];
/// assert!(validate_threadgroup([32, 32, 1], &memory, 768, &limits).is_ok());
/// assert!(validate_threadgroup([32, 32, 1], &memory, 769, &limits).is_err());
/// ```
///
/// # Errors
///
/// 次の順で最初に当たった 1 件の `ContractError::InvalidArgument`。
///
/// 1. `threads` のどれかが 0。
/// 2. `threads` のどれかが、その次元の上限を超える。
/// 3. `threads` の積があふれるか、上限を超える。
/// 4. `memory` の `bytes` と `static_memory_bytes` の和があふれるか、上限を超える。
pub fn validate_threadgroup(
    threads: [u32; 3],
    memory: &[ThreadgroupMemory],
    static_memory_bytes: u64,
    limits: &ThreadgroupLimits,
) -> Result<(), ContractError> {
    if threads.contains(&0) {
        return Err(invalid(format!(
            "threads_per_threadgroup {threads:?} contains zero"
        )));
    }
    if threads
        .iter()
        .zip(limits.max_threads)
        .any(|(t, max)| *t > max)
    {
        return Err(invalid(format!(
            "threads_per_threadgroup {threads:?} exceeds the limit {:?}",
            limits.max_threads
        )));
    }
    let total = threads
        .iter()
        .try_fold(1_u64, |total, t| total.checked_mul(u64::from(*t)))
        .ok_or_else(|| {
            invalid(format!(
                "threads_per_threadgroup {threads:?} overflows the total thread count"
            ))
        })?;
    if total > limits.max_total_threads {
        return Err(invalid(format!(
            "threads_per_threadgroup {threads:?} has {total} threads, over the limit {}",
            limits.max_total_threads
        )));
    }
    let bytes = memory_total(memory, static_memory_bytes)?;
    if bytes > limits.max_memory_bytes {
        return Err(invalid(format!(
            "threadgroup memory needs {bytes} bytes, over the limit {}",
            limits.max_memory_bytes
        )));
    }
    Ok(())
}

/// スレッドグループの大きさと共有メモリを、シェーダーの宣言の値と照らす。
///
/// `memory` は `bytes` の和だけを比べ、`index` と件数は見ない。空なら和は 0。
///
/// # Errors
///
/// 次の順で最初に当たった 1 件の `ContractError::InvalidArgument`。
///
/// 1. `threads` が `declared_threads` と次元ごとに等しくない。
/// 2. `memory` の `bytes` の和があふれるか、`declared_memory_bytes` と等しくない。
pub fn validate_threadgroup_declaration(
    threads: [u32; 3],
    memory: &[ThreadgroupMemory],
    declared_threads: [u32; 3],
    declared_memory_bytes: u64,
) -> Result<(), ContractError> {
    if threads != declared_threads {
        return Err(invalid(format!(
            "threads_per_threadgroup {threads:?} differs from the shader's {declared_threads:?}"
        )));
    }
    let bytes = memory_total(memory, 0)?;
    if bytes != declared_memory_bytes {
        return Err(invalid(format!(
            "threadgroup memory of {bytes} bytes differs from the shader's {declared_memory_bytes} bytes"
        )));
    }
    Ok(())
}

/// 引数の誤りを作る。
fn invalid(reason: String) -> ContractError {
    ContractError::InvalidArgument(reason)
}

/// `memory` の `bytes` と `base` の和。
fn memory_total(memory: &[ThreadgroupMemory], base: u64) -> Result<u64, ContractError> {
    memory
        .iter()
        .try_fold(base, |total, m| total.checked_add(u64::from(m.bytes)))
        .ok_or_else(|| invalid("threadgroup memory total overflows".to_string()))
}

/// 間接の dispatch の引数の判定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndirectDispatchDecision {
    /// このグループ数で実行する。
    Run([u32; 3]),
    /// 何も実行しない。
    Skip(IndirectDispatchSkip),
}

/// 間接の dispatch で何も実行しない理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndirectDispatchSkip {
    /// どれかの次元が 0。
    ZeroGroups,
    /// 上限を超える次元がある。
    ExceedsLimit {
        /// 次元ごとの、超えるかどうか。
        axes: [bool; 3],
    },
}

/// 間接の dispatch の引数のグループ数を、次元ごとに上限と比べる。
///
/// 上限と等しい値は通る。0 の次元と上限を超える次元の両方があれば、`ZeroGroups` を返す。
///
/// ```
/// use fandhe_silicon_core::execution::{
///     IndirectDispatchDecision, IndirectDispatchSkip, indirect_dispatch_decision,
/// };
/// let max = [u32::MAX, 65535, 65535];
/// assert_eq!(
///     indirect_dispatch_decision([1, 65535, 2], max),
///     IndirectDispatchDecision::Run([1, 65535, 2])
/// );
/// assert_eq!(
///     indirect_dispatch_decision([1, 65536, 2], max),
///     IndirectDispatchDecision::Skip(IndirectDispatchSkip::ExceedsLimit {
///         axes: [false, true, false]
///     })
/// );
/// ```
#[must_use]
pub fn indirect_dispatch_decision(
    groups: [u32; 3],
    max_groups: [u32; 3],
) -> IndirectDispatchDecision {
    if groups.contains(&0) {
        return IndirectDispatchDecision::Skip(IndirectDispatchSkip::ZeroGroups);
    }
    let axes = std::array::from_fn(|i| groups[i] > max_groups[i]);
    if axes.contains(&true) {
        return IndirectDispatchDecision::Skip(IndirectDispatchSkip::ExceedsLimit { axes });
    }
    IndirectDispatchDecision::Run(groups)
}
