//! コピーと対応付けの整列の値、対応付けの向きの型、整列の検査の純粋関数（TASK-1797 のポインタ）。
//!
//! `memory` から再公開される。確保をせず、背後実装の API も呼ばない（エラーの文字列を除く）。
//! 検査の 2 つの関数は引数の値だけを見る純粋関数で、状態を持たない。

use crate::error::ContractError;

/// コピーの offset と長さが倍数であるべき値（バイト）。
pub const COPY_BUFFER_ALIGNMENT: u64 = 4;

/// 対応付けの offset が倍数であるべき値（バイト）。
pub const MAP_ALIGNMENT: u64 = 8;

/// 対応付けの向き。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MapMode {
    /// 読み出しの向き。
    Read,
    /// 書き込みの向き。
    Write,
}

/// コピーの offset と長さがどちらも [`COPY_BUFFER_ALIGNMENT`] の倍数かを検査する。
///
/// 切り上げはしない。長さ 0 は通る。
///
/// # Errors
///
/// `offset` か `len` が倍数でないとき `ContractError::InvalidArgument`。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::memory::validate_copy_alignment;
///
/// assert_eq!(validate_copy_alignment(0, 0), Ok(()));
/// assert_eq!(validate_copy_alignment(4, 8), Ok(()));
/// assert!(matches!(validate_copy_alignment(2, 8), Err(ContractError::InvalidArgument(_))));
/// assert!(matches!(validate_copy_alignment(4, 6), Err(ContractError::InvalidArgument(_))));
/// ```
pub fn validate_copy_alignment(offset: u64, len: u64) -> Result<(), ContractError> {
    if !offset.is_multiple_of(COPY_BUFFER_ALIGNMENT) {
        return Err(ContractError::InvalidArgument(format!(
            "copy offset ({offset}) is not a multiple of {COPY_BUFFER_ALIGNMENT}"
        )));
    }
    if !len.is_multiple_of(COPY_BUFFER_ALIGNMENT) {
        return Err(ContractError::InvalidArgument(format!(
            "copy length ({len}) is not a multiple of {COPY_BUFFER_ALIGNMENT}"
        )));
    }
    Ok(())
}

/// 対応付けの offset が [`MAP_ALIGNMENT`] の倍数で、長さが [`COPY_BUFFER_ALIGNMENT`] の倍数かを検査する。
///
/// 切り上げはしない。長さ 0 は通る。
///
/// # Errors
///
/// `offset` か `len` が倍数でないとき `ContractError::InvalidArgument`。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::memory::validate_map_alignment;
///
/// assert_eq!(validate_map_alignment(0, 0), Ok(()));
/// assert_eq!(validate_map_alignment(8, 4), Ok(()));
/// assert!(matches!(validate_map_alignment(4, 4), Err(ContractError::InvalidArgument(_))));
/// assert!(matches!(validate_map_alignment(8, 2), Err(ContractError::InvalidArgument(_))));
/// ```
pub fn validate_map_alignment(offset: u64, len: u64) -> Result<(), ContractError> {
    if !offset.is_multiple_of(MAP_ALIGNMENT) {
        return Err(ContractError::InvalidArgument(format!(
            "map offset ({offset}) is not a multiple of {MAP_ALIGNMENT}"
        )));
    }
    if !len.is_multiple_of(COPY_BUFFER_ALIGNMENT) {
        return Err(ContractError::InvalidArgument(format!(
            "map length ({len}) is not a multiple of {COPY_BUFFER_ALIGNMENT}"
        )));
    }
    Ok(())
}
