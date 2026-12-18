//! device 全体の完了の値を集める関数と、要素を順に待つ関数（TASK-1879 のポインタ）。
//!
//! `execution` から再公開する。値は呼び手が渡した列だけから決まり、錠も確保も持たない。
//! 待つ関数は feature `native-blocking-wait` の裏に置く。

use crate::error::CompletionStateEx;
#[cfg(feature = "native-blocking-wait")]
use crate::error::ContractError;
#[cfg(feature = "native-blocking-wait")]
use std::time::{Duration, Instant};

/// 集めるときの順位。小さいほど先に返す。上の 5 つ以外の値は `Unknown` と同じ順位に置く。
fn rank(state: CompletionStateEx) -> u8 {
    match state {
        CompletionStateEx::Pending => 0,
        CompletionStateEx::Lost => 1,
        CompletionStateEx::RuntimeError => 3,
        CompletionStateEx::Complete => 4,
        _ => 2,
    }
}

/// device が持つ投入ごとの値を 1 つにする。
///
/// 列に 1 つでもあれば、`Pending`、`Lost`、`Unknown`、`RuntimeError` の順で最初に当たる値を返す。
/// どれも無ければ `Complete` を返す（空の列も `Complete`）。
/// 上の 5 つ以外の値は `Unknown` と同じ順位で数え、`Complete` にしない。
///
/// ```
/// use fandhe_silicon_core::error::CompletionStateEx;
/// use fandhe_silicon_core::execution::fold_device_poll;
///
/// let folded = fold_device_poll([CompletionStateEx::Lost, CompletionStateEx::Pending]);
/// assert_eq!(folded, CompletionStateEx::Pending);
/// ```
pub fn fold_device_poll(states: impl IntoIterator<Item = CompletionStateEx>) -> CompletionStateEx {
    let mut best: Option<CompletionStateEx> = None;
    for state in states {
        if state == CompletionStateEx::Pending {
            return state;
        }
        best = match best {
            Some(current) if rank(current) <= rank(state) => Some(current),
            _ => Some(state),
        };
    }
    best.unwrap_or(CompletionStateEx::Complete)
}

/// device ごとの値の列を、[`fold_device_poll`] と同じ順位で 1 つにする。空の列は `Complete`。
///
/// ```
/// use fandhe_silicon_core::error::CompletionStateEx;
/// use fandhe_silicon_core::execution::fold_instance_poll;
///
/// assert_eq!(fold_instance_poll([]), CompletionStateEx::Complete);
/// let folded = fold_instance_poll([CompletionStateEx::RuntimeError, CompletionStateEx::Unknown]);
/// assert_eq!(folded, CompletionStateEx::Unknown);
/// ```
pub fn fold_instance_poll(
    states: impl IntoIterator<Item = CompletionStateEx>,
) -> CompletionStateEx {
    fold_device_poll(states)
}

/// 要素を渡された順に `wait` で待つ。期限は呼び出し全体で 1 つを共有する。
///
/// - 各要素へ渡す残りは、`timeout` から経過を引いた値（下回れば `Duration::ZERO`）。`None` は `None` のまま渡す
/// - `DeviceLost` と `Timeout` は、受けた時点でそのまま返し、残りの要素は呼ばない
/// - ほかの失敗は最初の 1 つだけを覚えて残りを続け、全部の後に返す。失敗が無ければ `Ok(())`
///
/// 呼び手は要素を投入の番号の小さい順に並べて渡す。空の列は `Ok(())` で、`wait` を呼ばない。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::execution::wait_each;
///
/// let mut calls = 0;
/// let result = wait_each(&[1, 2, 3], None, |item, _remaining| {
///     calls += 1;
///     if *item == 2 { Err(ContractError::Timeout) } else { Ok(()) }
/// });
/// assert_eq!(result, Err(ContractError::Timeout));
/// assert_eq!(calls, 2);
/// ```
#[cfg(feature = "native-blocking-wait")]
pub fn wait_each<T>(
    items: &[T],
    timeout: Option<Duration>,
    mut wait: impl FnMut(&T, Option<Duration>) -> Result<(), ContractError>,
) -> Result<(), ContractError> {
    let start = Instant::now();
    let mut first: Option<ContractError> = None;
    for item in items {
        let remaining = timeout.map(|t| t.saturating_sub(start.elapsed()));
        match wait(item, remaining) {
            Ok(()) => {}
            Err(e @ (ContractError::DeviceLost { .. } | ContractError::Timeout)) => return Err(e),
            Err(e) => {
                if first.is_none() {
                    first = Some(e);
                }
            }
        }
    }
    first.map_or(Ok(()), Err)
}
