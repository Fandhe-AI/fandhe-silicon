//! BLAS と TLAS の作成の記述の検査を、外の crate から公開のパスだけで固定する統合テスト（TASK-2085）。
//!
//! 期待は値のリテラルで書き、製品の定数や関数から作らない。

use std::cell::RefCell;

use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::ray_tracing::{
    AccelerationStructureFlags as F, AccelerationStructureGeometryFlags,
    AccelerationStructureIndexFormat, AccelerationStructureUpdateMode as Mode,
    AccelerationStructureVertexFormat as Format, BlasAabbSize, BlasCountLimits, BlasGeometrySizes,
    BlasIndexSize, BlasTriangleSize, CreateBlasDescriptor, CreateTlasDescriptor, check_create_blas,
    check_create_tlas, check_update_allowed, check_vertex_return_capability,
};

const NO_LIMIT: u64 = u64::MAX;

/// 索引なしの三角形。
fn tri(vertex_count: u32) -> BlasTriangleSize {
    BlasTriangleSize {
        vertex_format: Format::Float32x3,
        vertex_count,
        index: None,
        flags: AccelerationStructureGeometryFlags::empty(),
    }
}

/// 索引つきの三角形。
fn indexed(vertex_count: u32, index_count: u32) -> BlasTriangleSize {
    BlasTriangleSize {
        index: Some(BlasIndexSize {
            format: AccelerationStructureIndexFormat::Uint16,
            count: index_count,
        }),
        ..tri(vertex_count)
    }
}

fn formatted(vertex_format: Format) -> BlasTriangleSize {
    BlasTriangleSize {
        vertex_format,
        ..tri(3)
    }
}

fn aabb(primitive_count: u32) -> BlasAabbSize {
    BlasAabbSize {
        primitive_count,
        flags: AccelerationStructureGeometryFlags::empty(),
    }
}

fn tris(list: &[BlasTriangleSize]) -> BlasGeometrySizes {
    BlasGeometrySizes::Triangles(list.to_vec())
}

fn aabbs(list: &[BlasAabbSize]) -> BlasGeometrySizes {
    BlasGeometrySizes::Aabbs(list.to_vec())
}

struct BlasRow {
    name: String,
    flags: F,
    mode: Mode,
    sizes: BlasGeometrySizes,
    geometry_limit: u64,
    primitive_limit: u64,
    ok: bool,
}

fn row(name: &str, sizes: BlasGeometrySizes, ok: bool) -> BlasRow {
    BlasRow {
        name: name.to_string(),
        flags: F::empty(),
        mode: Mode::Build,
        sizes,
        geometry_limit: NO_LIMIT,
        primitive_limit: NO_LIMIT,
        ok,
    }
}

impl BlasRow {
    fn flags(mut self, flags: F) -> Self {
        self.flags = flags;
        self
    }

    fn mode(mut self, mode: Mode) -> Self {
        self.mode = mode;
        self
    }

    fn limits(mut self, geometry: u64, primitive: u64) -> Self {
        self.geometry_limit = geometry;
        self.primitive_limit = primitive;
        self
    }
}

fn run_blas(rows: &[BlasRow]) {
    for r in rows {
        let desc = CreateBlasDescriptor {
            label: Some("blas"),
            flags: r.flags,
            update_mode: r.mode,
        };
        let limits = BlasCountLimits {
            max_geometry_count: r.geometry_limit,
            max_primitive_count: r.primitive_limit,
        };
        let result = check_create_blas(&desc, &r.sizes, &limits);
        if r.ok {
            assert_eq!(result, Ok(()), "{}", r.name);
        } else {
            assert!(
                matches!(result, Err(ContractError::InvalidArgument(_))),
                "{}: {result:?}",
                r.name
            );
        }
    }
}

#[test]
fn blas_flags_and_update_mode() {
    let one = || tris(&[tri(3)]);
    run_blas(&[
        row("fast trace", one(), true).flags(F::PREFER_FAST_TRACE),
        row("fast build", one(), true).flags(F::PREFER_FAST_BUILD),
        row("both preferences", one(), false).flags(F::PREFER_FAST_TRACE | F::PREFER_FAST_BUILD),
        row("prefer update, allowed", one(), true)
            .flags(F::ALLOW_UPDATE)
            .mode(Mode::PreferUpdate),
        row("prefer update, not allowed", one(), false).mode(Mode::PreferUpdate),
        row("build without allow update", one(), true),
        row("build with allow update", one(), true).flags(F::ALLOW_UPDATE),
        row("transform on BLAS", one(), true).flags(F::USE_TRANSFORM),
        row("compaction on BLAS", one(), true).flags(F::ALLOW_COMPACTION),
        row("low memory", one(), true).flags(F::LOW_MEMORY),
    ]);
}

#[test]
fn blas_geometry_shapes() {
    run_blas(&[
        row("one triangle geometry", tris(&[tri(3)]), true),
        row("empty triangles", tris(&[]), false),
        row("one aabb geometry", aabbs(&[aabb(1)]), true),
        row("empty aabbs", aabbs(&[]), false),
        row("zero vertices", tris(&[tri(0)]), false),
        row("zero vertices, indexed", tris(&[indexed(0, 3)]), false),
        row("one vertex, indexed", tris(&[indexed(1, 3)]), true),
        row("zero indices", tris(&[indexed(3, 0)]), false),
        row("three indices", tris(&[indexed(3, 3)]), true),
        row("zero aabbs", aabbs(&[aabb(0)]), false),
        row("four indices", tris(&[indexed(3, 4)]), false),
        row("six indices", tris(&[indexed(3, 6)]), true),
        row("four vertices", tris(&[tri(4)]), false),
        row("six vertices", tris(&[tri(6)]), true),
        row("four vertices, indexed", tris(&[indexed(4, 3)]), true),
        row("second triangle is bad", tris(&[tri(3), tri(4)]), false),
        row("second triangle is good", tris(&[tri(3), tri(6)]), true),
        row("second aabb is bad", aabbs(&[aabb(1), aabb(0)]), false),
        row("second aabb is good", aabbs(&[aabb(1), aabb(2)]), true),
    ]);
}

#[test]
fn blas_vertex_return_needs_float32x3() {
    let formats = [
        (Format::Float32x3, true),
        (Format::Float32x2, false),
        (Format::Float16x2, false),
        (Format::Float16x4, false),
        (Format::Snorm16x2, false),
        (Format::Snorm16x4, false),
    ];
    let mut rows = Vec::new();
    for (format, with_vertex_return) in formats {
        rows.push(row(
            &format!("{format:?} without the flag"),
            tris(&[formatted(format)]),
            true,
        ));
        rows.push(
            row(
                &format!("{format:?} with the flag"),
                tris(&[formatted(format)]),
                with_vertex_return,
            )
            .flags(F::ALLOW_RAY_HIT_VERTEX_RETURN),
        );
    }
    rows.push(
        row(
            "second geometry has an extended format",
            tris(&[tri(3), formatted(Format::Float32x2)]),
            false,
        )
        .flags(F::ALLOW_RAY_HIT_VERTEX_RETURN),
    );
    rows.push(
        row("aabbs with the flag", aabbs(&[aabb(1)]), true).flags(F::ALLOW_RAY_HIT_VERTEX_RETURN),
    );
    run_blas(&rows);
}

#[test]
fn blas_count_limits() {
    let two = || tris(&[tri(3), tri(3)]);
    run_blas(&[
        row("geometries at the limit", two(), true).limits(2, NO_LIMIT),
        row("geometries over the limit", two(), false).limits(1, NO_LIMIT),
        row(
            "aabb geometries at the limit",
            aabbs(&[aabb(1), aabb(1)]),
            true,
        )
        .limits(2, NO_LIMIT),
        row(
            "aabb geometries over the limit",
            aabbs(&[aabb(1), aabb(1)]),
            false,
        )
        .limits(1, NO_LIMIT),
        row("indexed at the limit", tris(&[indexed(30, 6)]), true).limits(NO_LIMIT, 2),
        row("indexed over the limit", tris(&[indexed(30, 6)]), false).limits(NO_LIMIT, 1),
        row("vertices at the limit", tris(&[tri(9)]), true).limits(NO_LIMIT, 3),
        row("vertices over the limit", tris(&[tri(9)]), false).limits(NO_LIMIT, 2),
        row("aabbs at the limit", aabbs(&[aabb(5)]), true).limits(NO_LIMIT, 5),
        row("aabbs over the limit", aabbs(&[aabb(5)]), false).limits(NO_LIMIT, 4),
        row("sum at the limit", tris(&[tri(3), indexed(3, 6)]), true).limits(NO_LIMIT, 3),
        row("sum over the limit", tris(&[tri(3), indexed(3, 6)]), false).limits(NO_LIMIT, 2),
    ]);
}

#[test]
fn blas_large_counts_do_not_panic() {
    let huge = || aabbs(&[aabb(u32::MAX), aabb(u32::MAX)]);
    run_blas(&[
        row("large sum at the limit", huge(), true).limits(NO_LIMIT, 8_589_934_590),
        row("large sum over the limit", huge(), false).limits(NO_LIMIT, 8_589_934_589),
        row("large sum without a limit", huge(), true),
    ]);
}

#[test]
fn tlas_descriptor_rows() {
    // (名前, フラグ, 更新の方式, 最大数, 上限, 通るか)
    let rows = [
        ("no flags", F::empty(), Mode::Build, 1, 1, true),
        ("transform", F::USE_TRANSFORM, Mode::Build, 1, 1, false),
        ("compaction", F::ALLOW_COMPACTION, Mode::Build, 1, 1, false),
        ("low memory", F::LOW_MEMORY, Mode::Build, 1, 1, true),
        (
            "vertex return",
            F::ALLOW_RAY_HIT_VERTEX_RETURN,
            Mode::Build,
            1,
            1,
            true,
        ),
        ("fast trace", F::PREFER_FAST_TRACE, Mode::Build, 1, 1, true),
        ("fast build", F::PREFER_FAST_BUILD, Mode::Build, 1, 1, true),
        (
            "both preferences",
            F::PREFER_FAST_TRACE | F::PREFER_FAST_BUILD,
            Mode::Build,
            1,
            1,
            false,
        ),
        (
            "prefer update, allowed",
            F::ALLOW_UPDATE,
            Mode::PreferUpdate,
            1,
            1,
            true,
        ),
        (
            "prefer update, not allowed",
            F::empty(),
            Mode::PreferUpdate,
            1,
            1,
            false,
        ),
        (
            "instances at the limit",
            F::empty(),
            Mode::Build,
            8,
            8,
            true,
        ),
        (
            "instances over the limit",
            F::empty(),
            Mode::Build,
            9,
            8,
            false,
        ),
        ("zero instances", F::empty(), Mode::Build, 0, 8, true),
        (
            "zero instances, zero limit",
            F::empty(),
            Mode::Build,
            0,
            0,
            true,
        ),
        (
            "largest count without a limit",
            F::empty(),
            Mode::Build,
            u32::MAX,
            NO_LIMIT,
            true,
        ),
    ];
    for (name, flags, update_mode, max_instances, limit, ok) in rows {
        let desc = CreateTlasDescriptor {
            label: None,
            flags,
            update_mode,
            max_instances,
        };
        let result = check_create_tlas(&desc, limit);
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
