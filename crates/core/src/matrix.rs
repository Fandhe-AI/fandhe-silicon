//! 行列とベクトルをバッファの上の範囲として表す型（TASK-2754 のポインタ）。
//!
//! 並びは行が先。間隔はバイトで持つ。この file の値の型と純粋関数は device に触れない。
//! 写しの範囲の検査は `copy_check` に、写しを記録する口と一時の値は `ops` に置き、ここから再公開する。

use crate::error::ContractError;
use crate::memory::{BufferHandle, validate_buffer_range};
use crate::shape_check::StridedRegion;

mod copy_check;
mod ops;

pub use copy_check::{MatrixCopySide, validate_matrix_copy};
pub use ops::{
    MatrixOperand, MatrixOperandSide, MatrixOps, MatrixSection, TemporaryMatrix, TemporaryVector,
};

fn invalid(message: String) -> ContractError {
    ContractError::InvalidArgument(message)
}

/// 行の間隔が要素の大きさの倍数で、1 行が収まることを照らす。
fn check_row_stride(
    columns: u64,
    row_stride_bytes: u64,
    element_bytes: u64,
) -> Result<(), ContractError> {
    if !row_stride_bytes.is_multiple_of(element_bytes) {
        return Err(invalid(format!(
            "stride ({row_stride_bytes}) is not a multiple of the element size ({element_bytes})"
        )));
    }
    let row_bytes = columns.checked_mul(element_bytes).ok_or_else(|| {
        invalid(format!(
            "row size overflows u64 (elements {columns}, element size {element_bytes})"
        ))
    })?;
    if row_bytes > row_stride_bytes {
        return Err(invalid(format!(
            "row size ({row_bytes}) exceeds the stride ({row_stride_bytes})"
        )));
    }
    Ok(())
}

/// 行列とベクトルの要素の型。
///
/// ```
/// use fandhe_silicon_core::matrix::MatrixElementType;
///
/// assert_eq!(MatrixElementType::Float16.size_bytes(), 2);
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MatrixElementType {
    /// 符号つき 8 ビット整数。
    Sint8,
    /// 符号なし 8 ビット整数。
    Uint8,
    /// 符号つき 16 ビット整数。
    Sint16,
    /// 符号なし 16 ビット整数。
    Uint16,
    /// 符号つき 32 ビット整数。
    Sint32,
    /// 符号なし 32 ビット整数。
    Uint32,
    /// 16 ビット浮動小数点。
    Float16,
    /// 32 ビット浮動小数点。
    Float32,
}

impl MatrixElementType {
    /// 1 要素のバイト数を返す。
    ///
    /// ```
    /// use fandhe_silicon_core::matrix::MatrixElementType;
    ///
    /// assert_eq!(MatrixElementType::Uint32.size_bytes(), 4);
    /// ```
    pub const fn size_bytes(self) -> u64 {
        match self {
            Self::Sint8 | Self::Uint8 => 1,
            Self::Sint16 | Self::Uint16 | Self::Float16 => 2,
            Self::Sint32 | Self::Uint32 | Self::Float32 => 4,
        }
    }
}

/// 同じ大きさの行列の並びの記述子。
///
/// 値は `new` の検査を通ったものだけが作れる。
///
/// ```
/// use fandhe_silicon_core::matrix::{MatrixDescriptor, MatrixElementType};
///
/// let d = MatrixDescriptor::new(2, 3, 16, 2, 32, MatrixElementType::Float32).unwrap();
/// assert_eq!(d.byte_len(), 60);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatrixDescriptor {
    rows: u64,
    columns: u64,
    row_stride_bytes: u64,
    matrix_count: u64,
    matrix_stride_bytes: u64,
    element_type: MatrixElementType,
    byte_len: u64,
}

impl MatrixDescriptor {
    /// 記述子を作る。
    ///
    /// `matrix_count` が 1 のとき `matrix_stride_bytes` は検査せず、渡された値を持つ。
    ///
    /// # Errors
    ///
    /// 次のとき `ContractError::InvalidArgument`。
    ///
    /// - `rows`・`columns`・`matrix_count` のどれかが 0
    /// - 行の間隔が要素の大きさの倍数でないか、1 行の大きさより小さい
    /// - 行列が 2 つ以上で、行列の間隔が行の間隔の倍数でないか、`row_stride_bytes * rows` より小さい
    /// - 長さの計算が `u64` であふれる
    ///
    /// ```
    /// use fandhe_silicon_core::matrix::{MatrixDescriptor, MatrixElementType};
    ///
    /// assert!(MatrixDescriptor::new(2, 3, 6, 1, 0, MatrixElementType::Float32).is_err());
    /// ```
    pub fn new(
        rows: u64,
        columns: u64,
        row_stride_bytes: u64,
        matrix_count: u64,
        matrix_stride_bytes: u64,
        element_type: MatrixElementType,
    ) -> Result<Self, ContractError> {
        if rows == 0 || columns == 0 || matrix_count == 0 {
            return Err(invalid(format!(
                "matrix dimensions must be non-zero (rows {rows}, columns {columns}, \
                matrix count {matrix_count})"
            )));
        }
        let element_bytes = element_type.size_bytes();
        check_row_stride(columns, row_stride_bytes, element_bytes)?;
        let batch_stride = if matrix_count >= 2 {
            if !matrix_stride_bytes.is_multiple_of(row_stride_bytes) {
                return Err(invalid(format!(
                    "matrix stride ({matrix_stride_bytes}) is not a multiple of the row stride \
                    ({row_stride_bytes})"
                )));
            }
            if row_stride_bytes
                .checked_mul(rows)
                .is_none_or(|bytes| bytes > matrix_stride_bytes)
            {
                return Err(invalid(format!(
                    "matrix stride ({matrix_stride_bytes}) is smaller than row stride \
                    ({row_stride_bytes}) times rows ({rows})"
                )));
            }
            matrix_stride_bytes / element_bytes
        } else {
            0
        };
        let byte_len = StridedRegion {
            offset_bytes: 0,
            rows,
            columns,
            row_stride: row_stride_bytes / element_bytes,
            batch_count: matrix_count,
            batch_stride,
            element_bytes,
        }
        .end_bytes()?;
        Ok(Self {
            rows,
            columns,
            row_stride_bytes,
            matrix_count,
            matrix_stride_bytes,
            element_type,
            byte_len,
        })
    }

    /// 行数。
    pub fn rows(&self) -> u64 {
        self.rows
    }

    /// 列数。
    pub fn columns(&self) -> u64 {
        self.columns
    }

    /// 行の間隔（バイト）。
    pub fn row_stride_bytes(&self) -> u64 {
        self.row_stride_bytes
    }

    /// 行列の数。
    pub fn matrix_count(&self) -> u64 {
        self.matrix_count
    }

    /// 行列の間隔（バイト）。
    pub fn matrix_stride_bytes(&self) -> u64 {
        self.matrix_stride_bytes
    }

    /// 要素の型。
    pub fn element_type(&self) -> MatrixElementType {
        self.element_type
    }

    /// 先頭から最後の要素の終わりまでのバイト数。
    pub fn byte_len(&self) -> u64 {
        self.byte_len
    }

    /// `offset_bytes` に置いた全体が確保長 `buffer_len` に収まるかを照らす。
    ///
    /// `offset_bytes` の整列は見ない。
    ///
    /// # Errors
    ///
    /// 終わりが確保長を超えるか、`u64` であふれるとき `ContractError::InvalidArgument`。
    ///
    /// ```
    /// use fandhe_silicon_core::matrix::{MatrixDescriptor, MatrixElementType};
    ///
    /// let d = MatrixDescriptor::new(2, 2, 4, 1, 0, MatrixElementType::Uint16).unwrap();
    /// assert!(d.validate_range(8, 16).is_ok());
    /// assert!(d.validate_range(8, 15).is_err());
    /// ```
    pub fn validate_range(&self, offset_bytes: u64, buffer_len: u64) -> Result<(), ContractError> {
        validate_buffer_range(offset_bytes, self.byte_len, buffer_len)
    }
}

/// 同じ長さのベクトルの並びの記述子。
///
/// 値は `new` の検査を通ったものだけが作れる。
///
/// ```
/// use fandhe_silicon_core::matrix::{MatrixElementType, VectorDescriptor};
///
/// let d = VectorDescriptor::new(3, 2, 16, MatrixElementType::Float32).unwrap();
/// assert_eq!(d.byte_len(), 28);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VectorDescriptor {
    length: u64,
    vector_count: u64,
    vector_stride_bytes: u64,
    element_type: MatrixElementType,
    byte_len: u64,
}

impl VectorDescriptor {
    /// 記述子を作る。
    ///
    /// # Errors
    ///
    /// 次のとき `ContractError::InvalidArgument`。
    ///
    /// - `length`・`vector_count` のどちらかが 0
    /// - 間隔が要素の大きさの倍数でないか、ベクトル 1 つの大きさより小さい（数が 1 でも見る）
    /// - 長さの計算が `u64` であふれる
    ///
    /// ```
    /// use fandhe_silicon_core::matrix::{MatrixElementType, VectorDescriptor};
    ///
    /// assert!(VectorDescriptor::new(4, 1, 8, MatrixElementType::Float32).is_err());
    /// ```
    pub fn new(
        length: u64,
        vector_count: u64,
        vector_stride_bytes: u64,
        element_type: MatrixElementType,
    ) -> Result<Self, ContractError> {
        if length == 0 || vector_count == 0 {
            return Err(invalid(format!(
                "vector dimensions must be non-zero (length {length}, vector count {vector_count})"
            )));
        }
        let element_bytes = element_type.size_bytes();
        check_row_stride(length, vector_stride_bytes, element_bytes)?;
        let byte_len = StridedRegion {
            offset_bytes: 0,
            rows: vector_count,
            columns: length,
            row_stride: vector_stride_bytes / element_bytes,
            batch_count: 1,
            batch_stride: 0,
            element_bytes,
        }
        .end_bytes()?;
        Ok(Self {
            length,
            vector_count,
            vector_stride_bytes,
            element_type,
            byte_len,
        })
    }

    /// ベクトル 1 つの要素の数。
    pub fn length(&self) -> u64 {
        self.length
    }

    /// ベクトルの数。
    pub fn vector_count(&self) -> u64 {
        self.vector_count
    }

    /// ベクトルの間隔（バイト）。
    pub fn vector_stride_bytes(&self) -> u64 {
        self.vector_stride_bytes
    }

    /// 要素の型。
    pub fn element_type(&self) -> MatrixElementType {
        self.element_type
    }

    /// 先頭から最後の要素の終わりまでのバイト数。
    pub fn byte_len(&self) -> u64 {
        self.byte_len
    }

    /// `offset_bytes` に置いた全体が確保長 `buffer_len` に収まるかを照らす。
    ///
    /// `offset_bytes` の整列は見ない。
    ///
    /// # Errors
    ///
    /// 終わりが確保長を超えるか、`u64` であふれるとき `ContractError::InvalidArgument`。
    ///
    /// ```
    /// use fandhe_silicon_core::matrix::{MatrixElementType, VectorDescriptor};
    ///
    /// let d = VectorDescriptor::new(2, 1, 8, MatrixElementType::Sint32).unwrap();
    /// assert!(d.validate_range(0, 8).is_ok());
    /// assert!(d.validate_range(1, 8).is_err());
    /// ```
    pub fn validate_range(&self, offset_bytes: u64, buffer_len: u64) -> Result<(), ContractError> {
        validate_buffer_range(offset_bytes, self.byte_len, buffer_len)
    }
}

/// バッファの上に置いた行列の並び。
///
/// 値を作るだけでは範囲を照らさない。
///
/// ```
/// use fandhe_silicon_core::matrix::{MatrixDescriptor, MatrixElementType, MatrixRegion};
/// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
///
/// let buffer = BufferHandle::__backend_new(1, 1, 1, 16, BufferUsage::STORAGE);
/// let region = MatrixRegion {
///     buffer: &buffer,
///     offset_bytes: 0,
///     descriptor: MatrixDescriptor::new(2, 2, 8, 1, 0, MatrixElementType::Float32).unwrap(),
/// };
/// assert!(region.descriptor.validate_range(region.offset_bytes, region.buffer.size()).is_ok());
/// ```
#[derive(Debug, Clone, Copy)]
pub struct MatrixRegion<'a> {
    /// 置き先のバッファ。
    pub buffer: &'a BufferHandle,
    /// 先頭の行列の先頭のバイト位置。
    pub offset_bytes: u64,
    /// 並びの形。
    pub descriptor: MatrixDescriptor,
}
