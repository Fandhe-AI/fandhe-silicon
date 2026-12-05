//! 描画パスの問合せの添字の照らしと、遮蔽の問合せの結果の offset の計算（TASK-840 のポインタ）。

use crate::error::ContractError;
use crate::execution::QUERY_SIZE;

/// 問合せの添字が組の個数の中にあるかを照らす。`index >= set_count` は `InvalidArgument`。
/// `set_count` が 0 のときは常に拒む。device・状態には触れない。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::graphics::check_query_index;
/// assert!(check_query_index(4, 3).is_ok());
/// assert!(matches!(check_query_index(4, 4), Err(ContractError::InvalidArgument(_))));
/// ```
///
/// # Errors
/// `index` が `set_count` 以上のとき `InvalidArgument`。
pub fn check_query_index(set_count: u32, index: u32) -> Result<(), ContractError> {
    if index >= set_count {
        return Err(ContractError::InvalidArgument(format!(
            "query index {index} is out of range for a set of {set_count} queries"
        )));
    }
    Ok(())
}

/// 遮蔽の問合せの結果の offset（`index * QUERY_SIZE`）を数える。
/// `max_offset` を超えるとき、またはあふれるときは `InvalidArgument`。`max_offset` と等しいときは通す。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::graphics::occlusion_offset;
/// assert_eq!(occlusion_offset(1, 8).unwrap(), 8);
/// assert!(matches!(occlusion_offset(1, 7), Err(ContractError::InvalidArgument(_))));
/// ```
///
/// # Errors
/// offset が `max_offset` を超えるか、数えるときにあふれたとき `InvalidArgument`。
pub fn occlusion_offset(index: u32, max_offset: u64) -> Result<u64, ContractError> {
    let offset = u64::from(index).checked_mul(QUERY_SIZE).ok_or_else(|| {
        ContractError::InvalidArgument("occlusion query offset overflows u64".to_string())
    })?;
    if offset > max_offset {
        return Err(ContractError::InvalidArgument(format!(
            "occlusion query offset {offset} exceeds the maximum offset {max_offset}"
        )));
    }
    Ok(offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rejected<T: std::fmt::Debug>(r: Result<T, ContractError>) -> bool {
        matches!(r, Err(ContractError::InvalidArgument(s)) if !s.is_empty())
    }

    #[test]
    fn query_index_boundaries() {
        assert!(rejected(check_query_index(0, 0)));
        assert!(check_query_index(1, 0).is_ok());
        assert!(check_query_index(4, 3).is_ok());
        assert!(rejected(check_query_index(4, 4)));
        assert!(check_query_index(u32::MAX, u32::MAX - 1).is_ok());
        assert!(rejected(check_query_index(u32::MAX, u32::MAX)));
    }

    #[test]
    fn occlusion_offset_boundaries() {
        let top = 8 * u64::from(u32::MAX);
        assert_eq!(occlusion_offset(0, 0).unwrap(), 0);
        assert!(rejected(occlusion_offset(1, 7)));
        assert_eq!(occlusion_offset(1, 8).unwrap(), 8);
        assert_eq!(occlusion_offset(4096, 8 * 4096).unwrap(), 32768);
        assert_eq!(occlusion_offset(u32::MAX, top).unwrap(), top);
        assert!(rejected(occlusion_offset(u32::MAX, top - 1)));
        assert_eq!(occlusion_offset(0, u64::MAX).unwrap(), 0);
    }
}
