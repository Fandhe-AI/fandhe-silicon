//! 行列の写しの範囲の検査（TASK-2754 のポインタ）。
//!
//! `matrix` モジュールの一部。写しは行わず、引数だけを照らす。
//! `BufferHandle::size` は範囲の検査の正ではないため、背後実装は自分の記録でも照らす。

use super::{MatrixRegion, invalid};
use crate::error::ContractError;
use crate::memory::same_buffer;
use crate::shape_check::StridedRegion;

/// 写しの片側（元または先）。
///
/// ```
/// use fandhe_silicon_core::matrix::{
///     MatrixCopySide, MatrixDescriptor, MatrixElementType, MatrixRegion,
/// };
/// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
///
/// let buffer = BufferHandle::__backend_new(1, 1, 1, 16, BufferUsage::STORAGE);
/// let side = MatrixCopySide {
///     matrix: MatrixRegion {
///         buffer: &buffer,
///         offset_bytes: 0,
///         descriptor: MatrixDescriptor::new(2, 2, 8, 1, 0, MatrixElementType::Float32).unwrap(),
///     },
///     matrix_index: 0,
///     row_origin: 0,
///     column_origin: 0,
///     transposed: false,
/// };
/// assert!(!side.transposed);
/// ```
#[derive(Debug, Clone, Copy)]
pub struct MatrixCopySide<'a> {
    /// バッファの上の行列の並び。
    pub matrix: MatrixRegion<'a>,
    /// 並びの中の行列の番号。
    pub matrix_index: u64,
    /// 起点の行。
    pub row_origin: u64,
    /// 起点の列。
    pub column_origin: u64,
    /// この側を転置して扱う。真なら、この側の範囲は行数と列数を入れ替える。
    pub transposed: bool,
}

/// `rows` 行 `columns` 列の写しの引数を照らす。
///
/// - 転置した側の起点は、行と列のどちらも 0 だけを受ける。
/// - 同じバッファの上では、両側の触る最初の要素から最後の要素の終わりまでを 1 つの範囲とし、
///   重なれば拒む。接するだけなら通す。
/// - 同じバッファかは、2 つのハンドルの世代・識別子・device の識別子が一致するかで見る。別の値が同じ記憶を指すかは見ない。
/// - この関数は device を受け取らないので、ハンドルが写しを行う device の払い出したものかは照らさない（写しを積む側が
///   照らす）。用途も照らさない。確保長は `BufferHandle::size` と照らす。
///
/// # Errors
///
/// `rows`・`columns` が 0、要素の型の違い、並びや範囲がバッファや行列を超える、番号が行列の数以上、
/// 上の条件に反するとき `ContractError::InvalidArgument`。
///
/// ```
/// use fandhe_silicon_core::matrix::{
///     MatrixCopySide, MatrixDescriptor, MatrixElementType, MatrixRegion, validate_matrix_copy,
/// };
/// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
///
/// let buffer = BufferHandle::__backend_new(1, 1, 1, 32, BufferUsage::STORAGE);
/// let descriptor = MatrixDescriptor::new(2, 2, 8, 2, 16, MatrixElementType::Float32).unwrap();
/// let side = |matrix_index| MatrixCopySide {
///     matrix: MatrixRegion { buffer: &buffer, offset_bytes: 0, descriptor },
///     matrix_index,
///     row_origin: 0,
///     column_origin: 0,
///     transposed: false,
/// };
/// assert!(validate_matrix_copy(2, 2, side(0), side(1)).is_ok());
/// assert!(validate_matrix_copy(2, 2, side(0), side(0)).is_err());
/// ```
pub fn validate_matrix_copy(
    rows: u64,
    columns: u64,
    source: MatrixCopySide<'_>,
    destination: MatrixCopySide<'_>,
) -> Result<(), ContractError> {
    if rows == 0 || columns == 0 {
        return Err(invalid(format!(
            "copy size must be non-zero (rows {rows}, columns {columns})"
        )));
    }
    let source_type = source.matrix.descriptor.element_type();
    let destination_type = destination.matrix.descriptor.element_type();
    if source_type != destination_type {
        return Err(invalid(format!(
            "element types differ (source {source_type:?}, destination {destination_type:?})"
        )));
    }
    let (source_start, source_end) = touched_range("source", rows, columns, &source)?;
    let (destination_start, destination_end) =
        touched_range("destination", rows, columns, &destination)?;
    if same_buffer(source.matrix.buffer, destination.matrix.buffer)
        && source_start < destination_end
        && destination_start < source_end
    {
        return Err(invalid(format!(
            "source range [{source_start}, {source_end}) overlaps destination range \
            [{destination_start}, {destination_end})"
        )));
    }
    Ok(())
}

/// 片側を照らし、触るバイトの範囲 `[start, end)` を返す。
fn touched_range(
    name: &str,
    rows: u64,
    columns: u64,
    side: &MatrixCopySide<'_>,
) -> Result<(u64, u64), ContractError> {
    let MatrixRegion {
        buffer,
        offset_bytes,
        descriptor,
    } = side.matrix;
    descriptor.validate_range(offset_bytes, buffer.size())?;
    if side.matrix_index >= descriptor.matrix_count() {
        return Err(invalid(format!(
            "{name} matrix index ({}) is out of range (matrix count {})",
            side.matrix_index,
            descriptor.matrix_count()
        )));
    }
    if side.transposed && (side.row_origin != 0 || side.column_origin != 0) {
        return Err(invalid(format!(
            "{name} is transposed, so its origin must be zero (row {}, column {})",
            side.row_origin, side.column_origin
        )));
    }
    let (row_extent, column_extent) = if side.transposed {
        (columns, rows)
    } else {
        (rows, columns)
    };
    let fits = |origin: u64, extent: u64, limit: u64| {
        origin.checked_add(extent).is_some_and(|end| end <= limit)
    };
    if !fits(side.row_origin, row_extent, descriptor.rows())
        || !fits(side.column_origin, column_extent, descriptor.columns())
    {
        return Err(invalid(format!(
            "{name} region exceeds the matrix (origin {}, {}; extent {row_extent}, \
            {column_extent}; matrix {}, {})",
            side.row_origin,
            side.column_origin,
            descriptor.rows(),
            descriptor.columns()
        )));
    }
    let element_bytes = descriptor.element_type().size_bytes();
    let start = side
        .matrix_index
        .checked_mul(descriptor.matrix_stride_bytes())
        .and_then(|matrix| {
            let row = side.row_origin.checked_mul(descriptor.row_stride_bytes())?;
            let column = side.column_origin.checked_mul(element_bytes)?;
            offset_bytes
                .checked_add(matrix)?
                .checked_add(row)?
                .checked_add(column)
        })
        .ok_or_else(|| invalid(format!("{name} region start overflows u64")))?;
    let end = StridedRegion {
        offset_bytes: start,
        rows: row_extent,
        columns: column_extent,
        row_stride: descriptor.row_stride_bytes() / element_bytes,
        batch_count: 1,
        batch_stride: 0,
        element_bytes,
    }
    .end_bytes()?;
    Ok((start, end))
}
