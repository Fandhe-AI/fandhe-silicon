//! 行列とベクトルの記述子を公開のパスから照らす（TASK-2754 のポインタ）。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::matrix::{MatrixDescriptor, MatrixElementType, VectorDescriptor};

const MAX: u64 = u64::MAX;

fn rejected<T: std::fmt::Debug>(r: Result<T, ContractError>) -> bool {
    matches!(r, Err(ContractError::InvalidArgument(_)))
}

fn matrix(
    rows: u64,
    columns: u64,
    row_stride: u64,
    count: u64,
    matrix_stride: u64,
    ty: MatrixElementType,
) -> Result<MatrixDescriptor, ContractError> {
    MatrixDescriptor::new(rows, columns, row_stride, count, matrix_stride, ty)
}

#[test]
fn element_types_report_their_size() {
    use MatrixElementType::*;
    let sizes = [
        (Sint8, 1),
        (Uint8, 1),
        (Sint16, 2),
        (Uint16, 2),
        (Sint32, 4),
        (Uint32, 4),
        (Float16, 2),
        (Float32, 4),
    ];
    for (ty, size) in sizes {
        assert_eq!(ty.size_bytes(), size, "{ty:?}");
    }
}

#[test]
fn descriptors_return_the_given_values() {
    let m = matrix(2, 3, 16, 2, 48, MatrixElementType::Float32).unwrap();
    assert_eq!((m.rows(), m.columns(), m.row_stride_bytes()), (2, 3, 16));
    assert_eq!((m.matrix_count(), m.matrix_stride_bytes()), (2, 48));
    assert_eq!(m.element_type(), MatrixElementType::Float32);

    let v = VectorDescriptor::new(3, 2, 8, MatrixElementType::Uint16).unwrap();
    assert_eq!((v.length(), v.vector_count()), (3, 2));
    assert_eq!(v.vector_stride_bytes(), 8);
    assert_eq!(v.element_type(), MatrixElementType::Uint16);
}

#[test]
fn descriptor_accepts_the_exact_end_and_rejects_one_byte_over() {
    let m = matrix(2, 3, 16, 2, 32, MatrixElementType::Float32).unwrap();
    let v = VectorDescriptor::new(3, 2, 16, MatrixElementType::Float32).unwrap();
    assert_eq!((m.byte_len(), v.byte_len()), (60, 28));
    for offset in [0, 1, 64] {
        assert!(m.validate_range(offset, offset + 60).is_ok());
        assert!(rejected(m.validate_range(offset, offset + 59)));
        assert!(v.validate_range(offset, offset + 28).is_ok());
        assert!(rejected(v.validate_range(offset, offset + 27)));
    }
}

#[test]
fn zero_dimensions_are_rejected() {
    let ty = MatrixElementType::Uint8;
    assert!(rejected(matrix(0, 2, 2, 1, 0, ty)));
    assert!(rejected(matrix(2, 0, 2, 1, 0, ty)));
    assert!(rejected(matrix(2, 2, 2, 0, 4, ty)));
    assert!(rejected(VectorDescriptor::new(0, 1, 4, ty)));
    assert!(rejected(VectorDescriptor::new(4, 0, 4, ty)));
}

#[test]
fn row_stride_must_be_a_multiple_of_the_element_size() {
    let ty = MatrixElementType::Float32;
    assert!(matrix(1, 2, 12, 1, 0, ty).is_ok());
    assert!(rejected(matrix(1, 2, 10, 1, 0, ty)));
    assert!(VectorDescriptor::new(2, 1, 12, ty).is_ok());
    assert!(rejected(VectorDescriptor::new(2, 1, 10, ty)));
}

#[test]
fn a_row_must_fit_in_the_row_stride() {
    let ty = MatrixElementType::Float32;
    assert!(matrix(1, 2, 8, 1, 0, ty).is_ok());
    assert!(rejected(matrix(1, 3, 8, 1, 0, ty)));
    assert!(rejected(VectorDescriptor::new(3, 1, 8, ty)));
}

#[test]
fn matrix_stride_must_be_a_multiple_of_the_row_stride_and_hold_a_matrix() {
    let ty = MatrixElementType::Float32;
    assert!(matrix(2, 2, 8, 2, 16, ty).is_ok());
    assert!(rejected(matrix(2, 2, 8, 2, 20, ty)));
    assert!(rejected(matrix(2, 2, 8, 2, 8, ty)));
}

#[test]
fn matrix_stride_is_not_checked_for_a_single_matrix() {
    let ty = MatrixElementType::Float32;
    for stride in [0, 3, MAX] {
        let m = matrix(2, 2, 8, 1, stride, ty).unwrap();
        assert_eq!((m.byte_len(), m.matrix_stride_bytes()), (16, stride));
    }
}

#[test]
fn every_overflow_is_rejected_without_a_panic() {
    let byte = MatrixElementType::Uint8;
    assert!(rejected(matrix(MAX, 1, 2, 1, 0, byte)));
    assert!(rejected(matrix(MAX, 2, 2, 2, 4, byte)));
    assert!(rejected(matrix(2, MAX, MAX, 1, 0, byte)));
    assert!(rejected(matrix(3, 1, MAX, 1, 0, byte)));
    assert!(rejected(matrix(1, 1, 2, MAX, 2, byte)));
    assert!(rejected(matrix(1, 1, 1, 2, MAX, byte)));
    let word = MatrixElementType::Float32;
    assert!(rejected(matrix(1, MAX, MAX - 3, 1, 0, word)));
    assert!(rejected(matrix(3, 1, MAX - 3, 1, 0, word)));
    assert!(rejected(matrix(1, 1, 4, 2, MAX - 3, word)));

    assert!(rejected(VectorDescriptor::new(MAX, 2, MAX, byte)));
    assert!(rejected(VectorDescriptor::new(1, MAX, 2, byte)));
    assert!(rejected(VectorDescriptor::new(1, 3, MAX, byte)));
    assert!(rejected(VectorDescriptor::new(MAX, 1, MAX - 3, word)));

    let m = matrix(1, 2, 2, 1, 0, byte).unwrap();
    let v = VectorDescriptor::new(2, 1, 2, byte).unwrap();
    assert!(rejected(m.validate_range(MAX, MAX)));
    assert!(rejected(v.validate_range(MAX, MAX)));
}

const SIZED: [MatrixElementType; 3] = [
    MatrixElementType::Sint8,
    MatrixElementType::Uint16,
    MatrixElementType::Float32,
];

#[test]
fn the_range_matches_the_last_element_counted_one_by_one() {
    for ty in SIZED {
        let size = ty.size_bytes();
        for (rows, columns, count) in triples() {
            for (row_gap, matrix_gap) in (0..=2).flat_map(|a| (0..=2).map(move |b| (a, b))) {
                let row_stride = (columns + row_gap) * size;
                let matrix_stride = (rows + matrix_gap) * row_stride;
                let mut end = 0;
                for m in 0..count {
                    for r in 0..rows {
                        for c in 0..columns {
                            let start = m * matrix_stride + r * row_stride + c * size;
                            end = end.max(start + size);
                        }
                    }
                }
                let d = matrix(rows, columns, row_stride, count, matrix_stride, ty).unwrap();
                assert_eq!(d.byte_len(), end);
                assert!(d.validate_range(0, end).is_ok());
                assert!(rejected(d.validate_range(0, end - 1)));
            }
        }
        for (length, count, gap) in triples() {
            let stride = (length + gap - 1) * size;
            let mut end = 0;
            for v in 0..count {
                for i in 0..length {
                    end = end.max(v * stride + i * size + size);
                }
            }
            let d = VectorDescriptor::new(length, count, stride, ty).unwrap();
            assert_eq!(d.byte_len(), end);
            assert!(d.validate_range(0, end).is_ok());
            assert!(rejected(d.validate_range(0, end - 1)));
        }
    }
}

/// 1〜3 の 3 つ組の全部。
fn triples() -> impl Iterator<Item = (u64, u64, u64)> {
    (1..=3).flat_map(|a| (1..=3).flat_map(move |b| (1..=3).map(move |c| (a, b, c))))
}
