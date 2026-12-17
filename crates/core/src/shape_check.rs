//! 次元と範囲の形を照らす純粋関数と型（TASK-2740 のポインタ）。
//!
//! 下位の API を呼ぶ前に、次元の食い違い・範囲の超過・`u64` のあふれを
//! `ContractError::InvalidArgument` で返す。確保はしない（エラーの文字列を除く）。

use crate::error::ContractError;
use crate::memory::validate_buffer_range;

fn invalid(message: String) -> ContractError {
    ContractError::InvalidArgument(message)
}

/// 左の列数と右の行数が等しいかを照らす。
///
/// # Errors
///
/// 2 つの値が違うとき `ContractError::InvalidArgument`。
///
/// ```
/// use fandhe_silicon_core::shape_check::validate_inner_dimension;
///
/// assert!(validate_inner_dimension(4, 4).is_ok());
/// assert!(validate_inner_dimension(3, 4).is_err());
/// ```
pub fn validate_inner_dimension(left_columns: u64, right_rows: u64) -> Result<(), ContractError> {
    if left_columns != right_rows {
        return Err(invalid(format!(
            "inner dimension mismatch (left columns {left_columns}, right rows {right_rows})"
        )));
    }
    Ok(())
}

/// 期待の extents と実際の extents が同じかを照らす。
///
/// 先に次元の数（rank）を比べ、次に先頭から各次元を比べる。空どうしは通る。
///
/// # Errors
///
/// rank が違うか、どれかの次元が違うとき `ContractError::InvalidArgument`。
///
/// ```
/// use fandhe_silicon_core::shape_check::validate_extents_match;
///
/// assert!(validate_extents_match(&[2, 3], &[2, 3]).is_ok());
/// assert!(validate_extents_match(&[2, 3], &[2, 4]).is_err());
/// assert!(validate_extents_match(&[2, 3], &[2]).is_err());
/// ```
pub fn validate_extents_match(expected: &[u64], actual: &[u64]) -> Result<(), ContractError> {
    if expected.len() != actual.len() {
        return Err(invalid(format!(
            "extents rank mismatch (expected {}, actual {})",
            expected.len(),
            actual.len()
        )));
    }
    for (index, (e, a)) in expected.iter().zip(actual).enumerate() {
        if e != a {
            return Err(invalid(format!(
                "extent mismatch at dimension {index} (expected {e}, actual {a})"
            )));
        }
    }
    Ok(())
}

/// 行の間隔とバッチを持つ範囲の記述。
///
/// 間隔と件数は要素数、`offset_bytes` はバイト、`element_bytes` は 1 要素のバイト数。
///
/// ```
/// use fandhe_silicon_core::shape_check::StridedRegion;
///
/// let region = StridedRegion {
///     offset_bytes: 16,
///     rows: 3,
///     columns: 4,
///     row_stride: 8,
///     batch_count: 2,
///     batch_stride: 32,
///     element_bytes: 4,
/// };
/// assert_eq!(region.end_bytes().unwrap(), 224);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StridedRegion {
    /// 範囲の先頭のバイト位置。
    pub offset_bytes: u64,
    /// 行数。
    pub rows: u64,
    /// 列数。
    pub columns: u64,
    /// 行の間隔（要素数）。
    pub row_stride: u64,
    /// バッチの件数。
    pub batch_count: u64,
    /// バッチの間隔（要素数）。
    pub batch_stride: u64,
    /// 1 要素のバイト数。
    pub element_bytes: u64,
}

impl StridedRegion {
    /// 範囲の終端のバイト位置を返す。
    ///
    /// 終端は `offset_bytes + ((batch_count - 1) * batch_stride + (rows - 1) * row_stride + columns) * element_bytes`。
    /// 計算は全部 `checked_*` で行う。`element_bytes` が 0 なら拒む。
    /// `rows`・`columns`・`batch_count` のどれかが 0 なら、間隔を計算せずに `offset_bytes` を返す。
    /// 行の間隔の下限・整列・重なりは見ない。0 の可否は呼び手が決める。
    ///
    /// # Errors
    ///
    /// `element_bytes` が 0 のとき、または計算が `u64` であふれるとき `ContractError::InvalidArgument`。
    ///
    /// ```
    /// use fandhe_silicon_core::shape_check::StridedRegion;
    ///
    /// let dense = StridedRegion {
    ///     offset_bytes: 0,
    ///     rows: 2,
    ///     columns: 3,
    ///     row_stride: 3,
    ///     batch_count: 1,
    ///     batch_stride: 0,
    ///     element_bytes: 4,
    /// };
    /// assert_eq!(dense.end_bytes().unwrap(), 24);
    /// ```
    pub fn end_bytes(self) -> Result<u64, ContractError> {
        if self.element_bytes == 0 {
            return Err(invalid("element size is 0".to_string()));
        }
        if self.rows == 0 || self.columns == 0 || self.batch_count == 0 {
            return Ok(self.offset_bytes);
        }
        let overflow = || invalid(format!("strided region end overflows u64 ({self:?})"));
        let batch_span = (self.batch_count - 1)
            .checked_mul(self.batch_stride)
            .ok_or_else(overflow)?;
        let row_span = (self.rows - 1)
            .checked_mul(self.row_stride)
            .ok_or_else(overflow)?;
        let elements = batch_span
            .checked_add(row_span)
            .and_then(|v| v.checked_add(self.columns))
            .ok_or_else(overflow)?;
        elements
            .checked_mul(self.element_bytes)
            .and_then(|bytes| bytes.checked_add(self.offset_bytes))
            .ok_or_else(overflow)
    }
}

/// 範囲が確保長に収まるかを照らす。
///
/// `end_bytes` を求め、`offset_bytes` から終端までを `validate_buffer_range` に当てる。
/// 終端が確保長ちょうどなら通る。件数などが 0 でも、`offset_bytes` が確保長を超えれば拒む。
///
/// # Errors
///
/// `end_bytes` が失敗するとき、または範囲が確保長を超えるとき `ContractError::InvalidArgument`。
///
/// ```
/// use fandhe_silicon_core::shape_check::{StridedRegion, validate_strided_region};
///
/// let region = StridedRegion {
///     offset_bytes: 0,
///     rows: 2,
///     columns: 3,
///     row_stride: 3,
///     batch_count: 1,
///     batch_stride: 0,
///     element_bytes: 4,
/// };
/// assert!(validate_strided_region(region, 24).is_ok());
/// assert!(validate_strided_region(region, 23).is_err());
/// ```
pub fn validate_strided_region(
    region: StridedRegion,
    buffer_len: u64,
) -> Result<(), ContractError> {
    let end = region.end_bytes()?;
    let len = end
        .checked_sub(region.offset_bytes)
        .ok_or_else(|| invalid("strided region end precedes offset".to_string()))?;
    validate_buffer_range(region.offset_bytes, len, buffer_len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::complex::Complex32;

    fn rejected<T: std::fmt::Debug>(r: Result<T, ContractError>) -> bool {
        matches!(r, Err(ContractError::InvalidArgument(_)))
    }

    fn region(
        offset_bytes: u64,
        rows: u64,
        columns: u64,
        row_stride: u64,
        batch_count: u64,
        batch_stride: u64,
        element_bytes: u64,
    ) -> StridedRegion {
        StridedRegion {
            offset_bytes,
            rows,
            columns,
            row_stride,
            batch_count,
            batch_stride,
            element_bytes,
        }
    }

    #[test]
    fn inner_dimension() {
        assert!(validate_inner_dimension(4, 4).is_ok());
        assert!(rejected(validate_inner_dimension(3, 4)));
    }

    #[test]
    fn extents() {
        assert!(validate_extents_match(&[2, 3], &[2, 3]).is_ok());
        assert!(validate_extents_match(&[], &[]).is_ok());
        assert!(rejected(validate_extents_match(&[2, 3], &[2])));
        assert!(rejected(validate_extents_match(&[2], &[2, 3])));
        assert!(rejected(validate_extents_match(&[2, 3], &[5, 3])));
        assert!(rejected(validate_extents_match(&[2, 3], &[2, 5])));
    }

    #[test]
    fn end_bytes_value() {
        assert_eq!(region(16, 3, 4, 8, 2, 32, 4).end_bytes().unwrap(), 224);
        assert_eq!(region(0, 2, 3, 3, 1, 0, 4).end_bytes().unwrap(), 24);
        assert_eq!(region(0, 1, 5, 0, 1, 0, 2).end_bytes().unwrap(), 10);
    }

    #[test]
    fn buffer_boundary() {
        let r = region(16, 3, 4, 8, 2, 32, 4);
        assert!(validate_strided_region(r, 224).is_ok());
        assert!(rejected(validate_strided_region(r, 223)));
    }

    #[test]
    fn complex_element_size() {
        let r = region(0, 2, 2, 2, 1, 0, Complex32::BYTE_SIZE as u64);
        let need = 4 * Complex32::BYTE_SIZE as u64;
        assert!(validate_strided_region(r, need).is_ok());
        assert!(rejected(validate_strided_region(r, need - 1)));
    }

    #[test]
    fn product_overflow() {
        assert!(rejected(region(0, 1, 1, 0, 3, u64::MAX, 1).end_bytes()));
        assert!(rejected(region(0, 3, 1, u64::MAX, 1, 0, 1).end_bytes()));
        assert!(rejected(region(0, 1, u64::MAX, 0, 1, 0, 2).end_bytes()));
    }

    #[test]
    fn sum_overflow() {
        assert!(rejected(
            region(0, 2, 1, u64::MAX, 2, u64::MAX, 1).end_bytes()
        ));
        assert!(rejected(region(0, 2, 2, u64::MAX, 1, 0, 1).end_bytes()));
        assert!(rejected(region(u64::MAX, 1, 1, 0, 1, 0, 1).end_bytes()));
    }

    #[test]
    fn overflow_boundary() {
        assert_eq!(
            region(u64::MAX - 1, 1, 1, 0, 1, 0, 1).end_bytes().unwrap(),
            u64::MAX
        );
    }

    #[test]
    fn zero_extent_returns_offset() {
        assert_eq!(
            region(8, 0, 4, u64::MAX, 2, u64::MAX, 4)
                .end_bytes()
                .unwrap(),
            8
        );
        assert_eq!(
            region(8, 4, 0, u64::MAX, 2, u64::MAX, 4)
                .end_bytes()
                .unwrap(),
            8
        );
        assert_eq!(
            region(8, 4, 4, u64::MAX, 0, u64::MAX, 4)
                .end_bytes()
                .unwrap(),
            8
        );
    }

    #[test]
    fn zero_extent_against_buffer() {
        let r = region(32, 0, 4, 4, 1, 0, 4);
        assert!(validate_strided_region(r, 32).is_ok());
        assert!(rejected(validate_strided_region(r, 31)));
    }

    #[test]
    fn zero_element_bytes_rejected() {
        assert!(rejected(region(0, 2, 2, 2, 1, 0, 0).end_bytes()));
        assert!(rejected(region(0, 0, 2, 2, 1, 0, 0).end_bytes()));
        assert!(rejected(validate_strided_region(
            region(0, 0, 0, 0, 0, 0, 0),
            100
        )));
    }

    #[test]
    fn stride_below_columns_is_not_checked() {
        assert_eq!(region(0, 3, 4, 2, 1, 0, 1).end_bytes().unwrap(), 8);
        assert_eq!(region(0, 3, 4, 0, 1, 0, 1).end_bytes().unwrap(), 4);
        assert!(validate_strided_region(region(0, 3, 4, 0, 1, 0, 1), 4).is_ok());
    }
}
