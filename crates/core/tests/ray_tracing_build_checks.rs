//! BLAS の構築の項目の検査を、外の crate から公開のパスだけで固定する統合テスト（TASK-2085）。
//!
//! 期待は値のリテラルで書く。入力の表は `common/ray_tracing_build_rows.rs`。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::ray_tracing::{
    AccelerationStructureFlags as F, BlasAabbGeometry, BlasBuildEntry, BlasGeometries,
    BlasGeometrySizes, BlasHandle, CreatedBlas, check_blas_builds,
};

#[path = "common/ray_tracing_build_rows.rs"]
mod ray_tracing_build_rows;

use ray_tracing_build_rows::*;

#[track_caller]
fn assert_refused(result: Checked, name: &str) {
    assert!(
        matches!(result, Err(ContractError::InvalidArgument(_))),
        "{name}: {result:?}"
    );
}

/// 行を順に流す。BLAS の識別子は項目の位置。
#[track_caller]
fn run_rows(rows: Vec<BuildRow>) {
    for row in rows {
        let count = row.created.len().max(row.given.len());
        let blases: Vec<BlasHandle> = (0_u64..)
            .take(count)
            .map(|id| BlasHandle::__backend_new(0, id, 7))
            .collect();
        let result = check(&row.created, &row.given, &blases);
        if row.ok {
            assert_eq!(result, Ok(()), "{}", row.name);
        } else {
            assert_refused(result, &row.name);
        }
    }
}

#[test]
fn base_rows_pass() {
    run_rows(base_rows());
}

#[test]
fn triangle_counts_follow_the_creation() {
    run_rows(triangle_count_rows());
}

#[test]
fn triangle_attributes_follow_the_creation() {
    run_rows(triangle_attribute_rows());
}

#[test]
fn transform_presence_follows_the_creation_flag() {
    run_rows(transform_presence_rows());
}

#[test]
fn aabbs_follow_the_creation() {
    run_rows(aabb_creation_rows());
}

#[test]
fn kind_and_geometry_count_follow_the_creation() {
    run_rows(kind_and_count_rows());
}

#[test]
fn every_input_buffer_requires_the_blas_input_usage() {
    run_rows(usage_rows());
}

#[test]
fn vertex_range_stays_in_the_buffer() {
    run_rows(vertex_range_rows());
}

#[test]
fn vertex_stride_covers_the_format_and_its_components() {
    run_rows(stride_rows());
}

#[test]
fn index_range_stays_in_the_buffer_and_in_u32() {
    run_rows(index_range_rows());
}

#[test]
fn transform_is_aligned_in_the_buffer_and_in_u32() {
    run_rows(transform_alignment_rows());
}

#[test]
fn aabb_range_and_stride_are_checked() {
    run_rows(aabb_range_rows());
}

#[test]
fn one_bad_geometry_or_entry_refuses_the_whole_build() {
    run_rows(whole_build_rows());
}

#[test]
fn lookup_errors_come_back_unchanged() {
    let blas = BlasHandle::__backend_new(0, 0, 7);
    let buffer = BufferHandle::__backend_new(0, 1, 7, 48, INPUT);
    let size = boxes().size;
    let sizes = BlasGeometrySizes::Aabbs(vec![size]);
    let entries = [BlasBuildEntry {
        blas: &blas,
        geometry: BlasGeometries::Aabbs(vec![BlasAabbGeometry {
            size: &size,
            aabb_buffer: &buffer,
            stride: 24,
            first_primitive: 0,
        }]),
    }];
    let record = CreatedBlas {
        flags: F::empty(),
        sizes: &sizes,
    };
    for error in [
        ContractError::DeviceMismatch,
        ContractError::InvalidArgument("unknown handle".to_string()),
    ] {
        let from_created = check_blas_builds(&entries, |_| Err(error.clone()), |_| Ok((48, INPUT)));
        assert_eq!(from_created, Err(error.clone()));
        let from_buffer = check_blas_builds(&entries, |_| Ok(record), |_| Err(error.clone()));
        assert_eq!(from_buffer, Err(error.clone()));
    }
}

/// handle の申告の長さと用途は使わない。
#[test]
fn handle_claims_are_not_read() {
    let blas = BlasHandle::__backend_new(0, 0, 7);
    let size = boxes().size;
    let sizes = BlasGeometrySizes::Aabbs(vec![size]);
    let run = |claimed_len, claimed_usage, len, usage| {
        let buffer = BufferHandle::__backend_new(0, 1, 7, claimed_len, claimed_usage);
        check_blas_builds(
            &[BlasBuildEntry {
                blas: &blas,
                geometry: BlasGeometries::Aabbs(vec![BlasAabbGeometry {
                    size: &size,
                    aabb_buffer: &buffer,
                    stride: 24,
                    first_primitive: 0,
                }]),
            }],
            |_| {
                Ok(CreatedBlas {
                    flags: F::empty(),
                    sizes: &sizes,
                })
            },
            |_| Ok((len, usage)),
        )
    };
    let other = BufferUsage::STORAGE;
    assert_eq!(run(0, other, 48, INPUT), Ok(()));
    assert_refused(run(u64::MAX, INPUT, 47, INPUT), "claimed length");
    assert_refused(run(u64::MAX, INPUT, 48, other), "claimed usage");
}
