//! GL のバッファの対応付けで使う値の変換（TASK-2648 のポインタ）。
//!
//! 対応付けの状態とビューの貸し出しの数えは、背後実装で共通の `crate::map_ledger` が持つ。

#![forbid(unsafe_code)]
#![cfg_attr(not(test), expect(dead_code, reason = "called only from tests"))]

use fandhe_silicon_core::error::ContractError;

/// 範囲の始まりと長さを GL の値にする。どちらかが `i32` に収まらなければ `InvalidArgument`。
pub(super) fn gl_range(offset: u64, len: u64) -> Result<(i32, i32), ContractError> {
    i32::try_from(offset)
        .ok()
        .zip(i32::try_from(len).ok())
        .ok_or_else(|| {
            ContractError::InvalidArgument(
                "the mapped range does not fit in the GL size type".to_owned(),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    // GL-331
    #[test]
    fn a_range_beyond_the_gl_size_type_is_refused() {
        let max = i32::MAX.unsigned_abs();
        assert_eq!(gl_range(0, 0), Ok((0, 0)));
        assert_eq!(
            gl_range(u64::from(max), u64::from(max)),
            Ok((i32::MAX, i32::MAX))
        );
        for (offset, len) in [
            (u64::from(max) + 1, 0),
            (0, u64::from(max) + 1),
            (u64::MAX, 4),
        ] {
            let refused = matches!(
                gl_range(offset, len),
                Err(ContractError::InvalidArgument(_))
            );
            assert!(refused, "{offset} {len}");
        }
    }
}
