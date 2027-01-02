//! 行列の写しの検査を公開のパスから照らす（TASK-2754 のポインタ）。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::matrix::{
    MatrixCopySide, MatrixDescriptor, MatrixElementType, MatrixRegion, validate_matrix_copy,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};

const MAX: u64 = u64::MAX;

fn buffer(id: u64, len: u64) -> BufferHandle {
    BufferHandle::__backend_new(1, id, 1, len, BufferUsage::STORAGE)
}

/// 行の間隔 16 バイトの f32 の行列。
fn descriptor(rows: u64, columns: u64, count: u64) -> MatrixDescriptor {
    let ty = MatrixElementType::Float32;
    MatrixDescriptor::new(rows, columns, 16, count, 16 * rows, ty).unwrap()
}

fn side(buffer: &BufferHandle, offset_bytes: u64, d: MatrixDescriptor) -> MatrixCopySide<'_> {
    MatrixCopySide {
        matrix: MatrixRegion {
            buffer,
            offset_bytes,
            descriptor: d,
        },
        matrix_index: 0,
        row_origin: 0,
        column_origin: 0,
        transposed: false,
    }
}

fn at(mut s: MatrixCopySide<'_>, row: u64, column: u64) -> MatrixCopySide<'_> {
    s.row_origin = row;
    s.column_origin = column;
    s
}

fn indexed(mut s: MatrixCopySide<'_>, index: u64) -> MatrixCopySide<'_> {
    s.matrix_index = index;
    s
}

fn transposed(mut s: MatrixCopySide<'_>) -> MatrixCopySide<'_> {
    s.transposed = true;
    s
}

fn rejected(r: Result<(), ContractError>) -> bool {
    matches!(r, Err(ContractError::InvalidArgument(_)))
}

#[test]
fn accepted_copies() {
    let (a, b) = (buffer(1, 128), buffer(2, 128));
    let src = side(&a, 0, descriptor(2, 3, 2));
    let dst = side(&b, 0, descriptor(2, 3, 2));
    let tall = side(&b, 0, descriptor(3, 2, 1));
    assert!(validate_matrix_copy(2, 3, src, dst).is_ok());
    assert!(validate_matrix_copy(1, 2, at(src, 1, 1), at(dst, 0, 1)).is_ok());
    assert!(validate_matrix_copy(2, 3, indexed(src, 1), indexed(dst, 1)).is_ok());
    assert!(validate_matrix_copy(2, 3, src, transposed(tall)).is_ok());
    assert!(validate_matrix_copy(3, 2, transposed(src), tall).is_ok());
    assert!(validate_matrix_copy(3, 2, transposed(src), transposed(dst)).is_ok());
    assert!(validate_matrix_copy(1, 1, at(src, 1, 2), at(dst, 1, 2)).is_ok());
    // 用途は見ない（STORAGE でない用途どうし・用途の違う組）。
    let uniform = |id| BufferHandle::__backend_new(1, id, 1, 128, BufferUsage::UNIFORM);
    let (c, d) = (uniform(3), uniform(4));
    let uniform_src = side(&c, 0, descriptor(2, 3, 2));
    let uniform_dst = side(&d, 0, descriptor(2, 3, 2));
    assert!(validate_matrix_copy(2, 3, uniform_src, uniform_dst).is_ok());
    assert!(validate_matrix_copy(2, 3, src, uniform_dst).is_ok());
}

#[test]
fn element_types_must_match() {
    let (a, b) = (buffer(1, 64), buffer(2, 64));
    let ty = MatrixElementType::Uint32;
    let other = MatrixDescriptor::new(2, 2, 16, 1, 0, ty).unwrap();
    let r = validate_matrix_copy(2, 2, side(&a, 0, descriptor(2, 2, 1)), side(&b, 0, other));
    assert!(rejected(r));
}

#[test]
fn out_of_range_arguments_are_rejected() {
    let (a, b) = (buffer(1, 64), buffer(2, 64));
    let src = side(&a, 0, descriptor(2, 2, 2));
    let dst = side(&b, 0, descriptor(2, 2, 2));
    let wide = side(&a, 0, descriptor(3, 3, 1));
    let wide_dst = side(&b, 0, descriptor(3, 3, 1));
    let cases = [
        (0, 1, src, dst),
        (1, 0, src, dst),
        (1, 1, indexed(src, 2), dst),
        (1, 1, src, indexed(dst, 2)),
        (3, 1, src, wide_dst),
        (1, 3, wide, dst),
        (2, 2, at(src, 1, 0), dst),
        (2, 2, src, at(dst, 0, 1)),
        (1, 1, transposed(at(src, 1, 0)), dst),
        (1, 1, src, transposed(at(dst, 0, 1))),
        (1, 1, at(src, MAX, 0), dst),
        (1, 1, src, at(dst, 0, MAX)),
        (MAX, 1, src, dst),
        (1, MAX, src, dst),
        (MAX, MAX, transposed(src), transposed(dst)),
    ];
    for (i, (rows, columns, s, d)) in cases.into_iter().enumerate() {
        assert!(rejected(validate_matrix_copy(rows, columns, s, d)), "{i}");
    }
}

#[test]
fn the_whole_matrix_array_must_fit_in_the_buffer() {
    let d = descriptor(2, 2, 2);
    let exact = buffer(1, d.byte_len() + 4);
    let short = buffer(2, d.byte_len() + 3);
    let other = buffer(3, 128);
    assert!(validate_matrix_copy(1, 1, side(&exact, 4, d), side(&other, 0, d)).is_ok());
    assert!(rejected(validate_matrix_copy(
        1,
        1,
        side(&short, 4, d),
        side(&other, 0, d)
    )));
    assert!(rejected(validate_matrix_copy(
        1,
        1,
        side(&other, 0, d),
        side(&short, 4, d)
    )));
    assert!(rejected(validate_matrix_copy(
        1,
        1,
        side(&exact, MAX, d),
        side(&other, 0, d)
    )));
}

#[test]
fn a_copy_within_one_buffer_is_rejected_when_the_ranges_overlap() {
    let a = buffer(1, 256);
    let d = descriptor(4, 4, 2);
    let s = side(&a, 0, d);
    // 重なる。
    assert!(rejected(validate_matrix_copy(2, 2, s, at(s, 1, 1))));
    // 1 要素だけ重なる。
    assert!(rejected(validate_matrix_copy(1, 2, s, at(s, 0, 1))));
    // 接する。
    assert!(validate_matrix_copy(1, 2, s, at(s, 0, 2)).is_ok());
    assert!(validate_matrix_copy(1, 2, at(s, 0, 2), s).is_ok());
    // 離れている。
    assert!(validate_matrix_copy(4, 4, s, indexed(s, 1)).is_ok());
    // 要素は重ならないが、行の隙間に入れ子になる。
    assert!(rejected(validate_matrix_copy(2, 1, s, at(s, 0, 2))));
}

#[test]
fn buffers_are_told_apart_by_generation_id_and_device() {
    let d = descriptor(2, 2, 1);
    let a = buffer(1, 32);
    for other in [
        BufferHandle::__backend_new(2, 1, 1, 32, BufferUsage::STORAGE),
        buffer(2, 32),
        BufferHandle::__backend_new(1, 1, 2, 32, BufferUsage::STORAGE),
    ] {
        assert!(validate_matrix_copy(2, 2, side(&a, 0, d), side(&other, 0, d)).is_ok());
    }
    // 大きさと用途が違っても、同じバッファとして見る。
    let same = BufferHandle::__backend_new(1, 1, 1, 64, BufferUsage::UNIFORM);
    let r = validate_matrix_copy(2, 2, side(&a, 0, d), side(&same, 0, d));
    assert!(rejected(r));
}

/// 片側が触るバイトの範囲を 1 要素ずつ数える。受けない引数なら `None`。
fn counted_span(rows: u64, columns: u64, s: MatrixCopySide<'_>) -> Option<(u64, u64)> {
    let d = s.matrix.descriptor;
    if s.transposed && (s.row_origin, s.column_origin) != (0, 0) {
        return None;
    }
    let size = d.element_type().size_bytes();
    let (mut start, mut end) = (MAX, 0);
    for r in 0..rows {
        for c in 0..columns {
            let (r, c) = if s.transposed { (c, r) } else { (r, c) };
            let (r, c) = (s.row_origin + r, s.column_origin + c);
            if r >= d.rows() || c >= d.columns() {
                return None;
            }
            let byte = s.matrix.offset_bytes
                + s.matrix_index * d.matrix_stride_bytes()
                + r * d.row_stride_bytes()
                + c * size;
            start = start.min(byte);
            end = end.max(byte + size);
        }
    }
    Some((start, end))
}

#[test]
fn the_verdict_matches_the_elements_counted_one_by_one() {
    let a = buffer(1, 256);
    let ty = MatrixElementType::Uint16;
    for (m_rows, m_columns) in [(3, 3), (2, 3), (3, 2)] {
        // 行と行列のどちらにも隙間を置く。
        let row_stride = (m_columns + 1) * 2;
        let matrix_stride = (m_rows + 1) * row_stride;
        let d = MatrixDescriptor::new(m_rows, m_columns, row_stride, 2, matrix_stride, ty).unwrap();
        let mut sides = Vec::new();
        for index in 0..2 {
            for row in 0..=m_rows {
                for column in 0..=m_columns {
                    let s = at(indexed(side(&a, 2, d), index), row, column);
                    sides.extend([s, transposed(s)]);
                }
            }
        }
        for rows in 1..=3 {
            for columns in 1..=3 {
                for &s in &sides {
                    for &t in &sides {
                        let expected = match (
                            counted_span(rows, columns, s),
                            counted_span(rows, columns, t),
                        ) {
                            (Some(x), Some(y)) => !(x.0 < y.1 && y.0 < x.1),
                            _ => false,
                        };
                        let r = validate_matrix_copy(rows, columns, s, t);
                        assert_eq!(r.is_ok(), expected, "{rows}x{columns} {s:?} {t:?}");
                        assert!(expected || rejected(r));
                    }
                }
            }
        }
    }
}
