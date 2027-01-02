//! 描画パスの問合せの添字の照らしと、遮蔽の問合せの結果の offset の計算（TASK-840 のポインタ）。

use crate::error::ContractError;
use crate::execution::QUERY_SIZE;
use crate::query_set::{QuerySetHandle, QueryType};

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

/// 問合せの組の種類が期待と合い、添字が組の個数の中にあるかを照らす。種類を先に、添字を後に照らす。
/// どちらの食い違いも `InvalidArgument`。device・状態には触れない。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::graphics::check_query_use;
/// use fandhe_silicon_core::query_set::{QuerySetHandle, QueryType};
/// let set = QuerySetHandle::__backend_new(1, 1, 1, QueryType::Timestamp, 4);
/// assert!(check_query_use(&set, QueryType::Timestamp, 3).is_ok());
/// assert!(matches!(
///     check_query_use(&set, QueryType::Occlusion, 3),
///     Err(ContractError::InvalidArgument(_))
/// ));
/// ```
///
/// # Errors
/// 組の種類が `expected` と違うとき、または `index` が組の個数以上のとき `InvalidArgument`。
pub fn check_query_use(
    query_set: &QuerySetHandle,
    expected: QueryType,
    index: u32,
) -> Result<(), ContractError> {
    if query_set.ty() != expected {
        return Err(ContractError::InvalidArgument(format!(
            "query set type {:?} does not match the expected type {expected:?}",
            query_set.ty()
        )));
    }
    check_query_index(query_set.count(), index)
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
    use crate::execution::PipelineStatisticsFlags;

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

    #[test]
    fn query_use_type_mismatch_is_rejected() {
        let set = QuerySetHandle::__backend_new(1, 1, 1, QueryType::Timestamp, 4);
        assert!(rejected(check_query_use(
            &set,
            QueryType::PipelineStatistics(PipelineStatisticsFlags::VERTEX_SHADER_INVOCATIONS),
            0
        )));
        assert!(rejected(check_query_use(&set, QueryType::Occlusion, 0)));
        // 添字も範囲外でも、種類の食い違いが先に報告される。
        let Err(ContractError::InvalidArgument(msg)) =
            check_query_use(&set, QueryType::Occlusion, 99)
        else {
            panic!("expected InvalidArgument");
        };
        assert!(msg.contains("does not match the expected type"), "{msg}");
    }

    #[test]
    fn query_use_index_boundaries() {
        let ts = QueryType::Timestamp;
        let mk = |count| QuerySetHandle::__backend_new(1, 1, 1, ts, count);
        assert!(check_query_use(&mk(4), ts, 3).is_ok());
        assert!(rejected(check_query_use(&mk(4), ts, 4)));
        assert!(rejected(check_query_use(&mk(0), ts, 0)));
        assert!(rejected(check_query_use(&mk(u32::MAX), ts, u32::MAX)));
    }

    #[test]
    fn encoder_counts_used_queries() {
        use crate::graphics::RenderEncoder;
        let mut e = RenderEncoder::__backend_new(1, 1, 1);
        assert!(e.__backend_used_query_set_ids().is_empty());
        assert!(e.__backend_use_query(5, 0).is_ok());
        assert!(rejected(e.__backend_use_query(5, 0)));
        assert_eq!(e.__backend_used_query_set_ids(), vec![5]);
        assert!(e.__backend_use_query(5, 1).is_ok());
        assert!(e.__backend_use_query(6, 0).is_ok());
        assert_eq!(e.__backend_used_query_set_ids(), vec![5, 6]);
    }

    #[test]
    fn encoder_counts_are_independent() {
        use crate::graphics::RenderEncoder;
        let mut a = RenderEncoder::__backend_new(1, 1, 1);
        let mut b = RenderEncoder::__backend_new(1, 2, 1);
        assert!(a.__backend_use_query(5, 0).is_ok());
        assert!(b.__backend_use_query(5, 0).is_ok());
        assert!(b.__backend_used_query_set_ids() == vec![5]);
        let r = RenderEncoder::__backend_new_rejected(
            1,
            3,
            1,
            ContractError::InvalidArgument("x".to_string()),
        );
        assert!(r.__backend_used_query_set_ids().is_empty());
    }
}
