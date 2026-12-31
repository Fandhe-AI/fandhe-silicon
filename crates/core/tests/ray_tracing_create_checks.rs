//! BLAS と TLAS の作成の記述の検査を、外の crate から公開のパスだけで固定する統合テスト（TASK-2085）。
//!
//! 期待は値のリテラルで書き、製品の定数や関数から作らない。

use std::cell::RefCell;

use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::ray_tracing::{
    AccelerationStructureFlags as F, check_update_allowed, check_vertex_return_capability,
};

#[path = "common/ray_tracing_create_rows.rs"]
mod ray_tracing_create_rows;

use ray_tracing_create_rows::{
    BlasRow, count_limit_rows, flags_and_update_mode_rows, geometry_shape_rows, large_count_rows,
    tlas_rows, vertex_return_rows,
};

fn run_blas(rows: &[BlasRow]) {
    for r in rows {
        assert_outcome(r.check(), r.ok, &r.name);
    }
}

#[track_caller]
fn assert_outcome(result: Result<(), ContractError>, ok: bool, name: &str) {
    if ok {
        assert_eq!(result, Ok(()), "{name}");
    } else {
        assert!(
            matches!(result, Err(ContractError::InvalidArgument(_))),
            "{name}: {result:?}"
        );
    }
}

#[test]
fn blas_flags_and_update_mode() {
    run_blas(&flags_and_update_mode_rows());
}

#[test]
fn blas_geometry_shapes() {
    run_blas(&geometry_shape_rows());
}

#[test]
fn blas_vertex_return_needs_float32x3() {
    run_blas(&vertex_return_rows());
}

#[test]
fn blas_count_limits() {
    run_blas(&count_limit_rows());
}

#[test]
fn blas_large_counts_do_not_panic() {
    run_blas(&large_count_rows());
}

#[test]
fn tlas_descriptor_rows() {
    for row in tlas_rows() {
        assert_outcome(row.check(), row.ok, row.name);
    }
}

#[test]
fn update_needs_the_allow_update_flag() {
    let rows = [
        ("empty", F::empty(), false),
        ("other flags", F::ALLOW_COMPACTION | F::LOW_MEMORY, false),
        ("allow update", F::ALLOW_UPDATE, true),
        (
            "allow update with others",
            F::ALLOW_UPDATE | F::LOW_MEMORY,
            true,
        ),
    ];
    for (name, flags, ok) in rows {
        let result = check_update_allowed(flags);
        if ok {
            assert_eq!(result, Ok(()), "{name}");
        } else {
            assert!(
                matches!(result, Err(ContractError::InvalidArgument(_))),
                "{name}: {result:?}"
            );
        }
    }
}

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

/// 問合せられた鍵を順に記録し、決めた段階を返す能力。
struct Counting {
    level: CapabilityLevel,
    seen: RefCell<Vec<FeatureId>>,
}

impl Counting {
    fn new(level: CapabilityLevel) -> Self {
        Self {
            level,
            seen: RefCell::new(Vec::new()),
        }
    }
}

impl Capabilities for Counting {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.seen.borrow_mut().push(feature);
        self.level
    }
    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

fn required(_: FeatureId) -> CapabilityLevel {
    CapabilityLevel::S2
}

const VERTEX_RETURN: FeatureId = FeatureId("feature:EXPERIMENTAL_RAY_HIT_VERTEX_RETURN");

#[test]
fn vertex_return_capability_is_not_queried_without_the_flag() {
    for flags in [
        F::empty(),
        F::ALLOW_UPDATE | F::ALLOW_COMPACTION | F::USE_TRANSFORM,
    ] {
        let caps = Counting::new(CapabilityLevel::Unsupported);
        assert_eq!(
            check_vertex_return_capability(flags, &caps, required),
            Ok(())
        );
        assert!(caps.seen.borrow().is_empty(), "{flags:?}");
    }
}

#[test]
fn vertex_return_capability_queries_only_its_key() {
    for level in [CapabilityLevel::S2, CapabilityLevel::S3] {
        let caps = Counting::new(level);
        let flags = F::ALLOW_RAY_HIT_VERTEX_RETURN | F::ALLOW_UPDATE;
        assert_eq!(
            check_vertex_return_capability(flags, &caps, required),
            Ok(())
        );
        assert_eq!(*caps.seen.borrow(), [VERTEX_RETURN]);
    }
}

#[test]
fn vertex_return_capability_reports_a_shortage() {
    for actual in [
        CapabilityLevel::S1,
        CapabilityLevel::S0,
        CapabilityLevel::Unsupported,
    ] {
        let caps = Counting::new(actual);
        assert_eq!(
            check_vertex_return_capability(F::ALLOW_RAY_HIT_VERTEX_RETURN, &caps, required),
            Err(ContractError::CapabilityInsufficient {
                feature: VERTEX_RETURN,
                required: CapabilityLevel::S2,
                actual,
            })
        );
        assert_eq!(*caps.seen.borrow(), [VERTEX_RETURN]);
    }
}
