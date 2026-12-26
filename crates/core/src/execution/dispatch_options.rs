//! dispatch ごとに添える指定の型と、時刻の書き込みの指定を照らす純粋関数。
//!
//! 値を持つだけで、記録先も背後実装も触らない。対応づけ: TASK-2040（ポインタのみ）。

use crate::error::ContractError;
use crate::query_set::{QuerySetHandle, QueryType};

/// dispatch の前後の時刻を、問合せの組へ書く指定。
///
/// `new` は両方の添字を `None` で作る。値は検査せずに保持し、照らすのは [`validate_dispatch_timestamp_writes`]。
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct DispatchTimestampWrites<'a> {
    /// 書き先の問合せの組。
    pub query_set: &'a QuerySetHandle,
    /// dispatch の仕事が始まる前の時刻を書く添字。
    pub beginning_index: Option<u32>,
    /// dispatch の仕事が終わった後の時刻を書く添字。
    pub end_index: Option<u32>,
}

impl<'a> DispatchTimestampWrites<'a> {
    /// 添字は両方 `None` で作る。
    #[must_use]
    pub const fn new(query_set: &'a QuerySetHandle) -> Self {
        Self {
            query_set,
            beginning_index: None,
            end_index: None,
        }
    }
}

/// 1 回の dispatch に添える指定。既定は何も添えない。
///
/// 外の crate は `new` か `default` で作り、欄へ代入する。
///
/// ```
/// use fandhe_silicon_core::execution::{DispatchOptions, DispatchTimestampWrites};
/// use fandhe_silicon_core::query_set::{QuerySetHandle, QueryType};
/// let set = QuerySetHandle::__backend_new(1, 1, 1, QueryType::Timestamp, 2);
/// let mut writes = DispatchTimestampWrites::new(&set);
/// writes.beginning_index = Some(0);
/// writes.end_index = Some(1);
/// let mut options = DispatchOptions::new();
/// assert!(options.timestamp_writes.is_none());
/// options.timestamp_writes = Some(writes);
/// ```
///
/// 構造体式は拒まれる。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::execution::DispatchOptions;
/// let _ = DispatchOptions { timestamp_writes: None };
/// ```
#[derive(Debug, Clone, Copy, Default)]
#[non_exhaustive]
pub struct DispatchOptions<'a> {
    /// 時刻を書く指定。`None` なら書かない。
    pub timestamp_writes: Option<DispatchTimestampWrites<'a>>,
}

impl DispatchOptions<'_> {
    /// 何も添えない指定を作る。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            timestamp_writes: None,
        }
    }
}

/// 時刻の書き込みの指定を、組の種類・添字の有無・重なり・範囲の順に照らす。
///
/// 見るのは指定と、組のハンドルが持つ種類と個数だけ。組と記録先の device と、device が時刻の問合せを持つかは照らさない。
///
/// ```
/// use fandhe_silicon_core::execution::{DispatchTimestampWrites, validate_dispatch_timestamp_writes};
/// use fandhe_silicon_core::query_set::{QuerySetHandle, QueryType};
/// let set = QuerySetHandle::__backend_new(1, 1, 1, QueryType::Timestamp, 2);
/// let mut writes = DispatchTimestampWrites::new(&set);
/// assert!(validate_dispatch_timestamp_writes(&writes).is_err());
/// writes.end_index = Some(1);
/// assert!(validate_dispatch_timestamp_writes(&writes).is_ok());
/// writes.end_index = Some(2);
/// assert!(validate_dispatch_timestamp_writes(&writes).is_err());
/// ```
///
/// # Errors
///
/// 次の順で最初に当たったものを `ContractError::InvalidArgument` で返す。
///
/// - 組の種類が `QueryType::Timestamp` でない
/// - 添字が両方とも `None`
/// - 2 つの添字が同じ
/// - 添字が組の個数以上（開始、終了の順に見る）
pub fn validate_dispatch_timestamp_writes(
    writes: &DispatchTimestampWrites<'_>,
) -> Result<(), ContractError> {
    let invalid = |message: String| Err(ContractError::InvalidArgument(message));
    let ty = writes.query_set.ty();
    if ty != QueryType::Timestamp {
        return invalid(format!(
            "timestamp writes need a timestamp query set, got {ty:?}"
        ));
    }
    let (beginning, end) = (writes.beginning_index, writes.end_index);
    if beginning.is_none() && end.is_none() {
        return invalid("timestamp writes have no index".to_string());
    }
    if let Some(index) = beginning
        && end == beginning
    {
        return invalid(format!(
            "timestamp writes use the same index for both ends: {index}"
        ));
    }
    let count = writes.query_set.count();
    match [beginning, end]
        .into_iter()
        .flatten()
        .find(|index| *index >= count)
    {
        Some(index) => invalid(format!(
            "timestamp write index {index} is out of range for a query set of {count}"
        )),
        None => Ok(()),
    }
}
