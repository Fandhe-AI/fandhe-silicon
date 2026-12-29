//! 外の crate から見た、BLAS の handle と加速構造の頂点の形式（TASK-684）。

use fandhe_silicon_core::ray_tracing::{AccelerationStructureVertexFormat as F, BlasHandle};

#[test]
fn the_blas_handle_returns_what_the_backend_gave() {
    let h = BlasHandle::__backend_new(5, 3, 1);
    assert_eq!(h.__backend_generation(), 5);
    assert_eq!(h.__backend_id(), 3);
    assert_eq!(h.__backend_device_id(), 1);

    let h = BlasHandle::__backend_new(0, u64::MAX, 7);
    assert_eq!(h.__backend_generation(), 0);
    assert_eq!(h.__backend_id(), u64::MAX);
    assert_eq!(h.__backend_device_id(), 7);

    let h = BlasHandle::__backend_new(u64::MAX, 7, 0);
    assert_eq!(h.__backend_generation(), u64::MAX);
    assert_eq!(h.__backend_id(), 7);
    assert_eq!(h.__backend_device_id(), 0);
}

#[test]
fn vertex_format_sizes_match_the_table() {
    let table = [
        (F::Float32x3, 12, 4),
        (F::Float32x2, 8, 4),
        (F::Float16x2, 4, 2),
        (F::Float16x4, 8, 2),
        (F::Snorm16x2, 4, 2),
        (F::Snorm16x4, 8, 2),
    ];
    for (format, bytes, component_bytes) in table {
        assert_eq!(format.byte_size(), bytes, "{format:?}");
        assert_eq!(format.component_byte_size(), component_bytes, "{format:?}");
    }
}

#[test]
fn only_float32x3_needs_no_extra_capability() {
    let table = [
        (F::Float32x3, false),
        (F::Float32x2, true),
        (F::Float16x2, true),
        (F::Float16x4, true),
        (F::Snorm16x2, true),
        (F::Snorm16x4, true),
    ];
    for (format, extended) in table {
        assert_eq!(format.is_extended(), extended, "{format:?}");
    }
}
