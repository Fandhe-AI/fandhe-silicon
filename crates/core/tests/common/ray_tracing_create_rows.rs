//! BLAS と TLAS の作成の検査の入力の表（TASK-2085）。検査とスタブの試験が共有する。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::ray_tracing::{
    AccelerationStructureFlags as F, AccelerationStructureGeometryFlags,
    AccelerationStructureIndexFormat, AccelerationStructureUpdateMode as Mode,
    AccelerationStructureVertexFormat as Format, BlasAabbSize, BlasCountLimits, BlasGeometrySizes,
    BlasIndexSize, BlasTriangleSize, CreateBlasDescriptor, CreateTlasDescriptor, check_create_blas,
    check_create_tlas,
};

pub const NO_LIMIT: u64 = u64::MAX;

/// 索引なしの三角形。
pub fn tri(vertex_count: u32) -> BlasTriangleSize {
    BlasTriangleSize {
        vertex_format: Format::Float32x3,
        vertex_count,
        index: None,
        flags: AccelerationStructureGeometryFlags::empty(),
    }
}

/// 索引つきの三角形。
pub fn indexed(vertex_count: u32, index_count: u32) -> BlasTriangleSize {
    BlasTriangleSize {
        index: Some(BlasIndexSize {
            format: AccelerationStructureIndexFormat::Uint16,
            count: index_count,
        }),
        ..tri(vertex_count)
    }
}

pub fn formatted(vertex_format: Format) -> BlasTriangleSize {
    BlasTriangleSize {
        vertex_format,
        ..tri(3)
    }
}

pub fn aabb(primitive_count: u32) -> BlasAabbSize {
    BlasAabbSize {
        primitive_count,
        flags: AccelerationStructureGeometryFlags::empty(),
    }
}

pub fn tris(list: &[BlasTriangleSize]) -> BlasGeometrySizes {
    BlasGeometrySizes::Triangles(list.to_vec())
}

pub fn aabbs(list: &[BlasAabbSize]) -> BlasGeometrySizes {
    BlasGeometrySizes::Aabbs(list.to_vec())
}

pub struct BlasRow {
    pub name: String,
    pub flags: F,
    pub mode: Mode,
    pub sizes: BlasGeometrySizes,
    pub geometry_limit: u64,
    pub primitive_limit: u64,
    pub ok: bool,
}

pub fn row(name: &str, sizes: BlasGeometrySizes, ok: bool) -> BlasRow {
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
    pub fn flags(mut self, flags: F) -> Self {
        self.flags = flags;
        self
    }

    pub fn mode(mut self, mode: Mode) -> Self {
        self.mode = mode;
        self
    }

    pub fn limits(mut self, geometry: u64, primitive: u64) -> Self {
        self.geometry_limit = geometry;
        self.primitive_limit = primitive;
        self
    }

    /// 行の記述と大きさを作成の検査に流す。
    pub fn check(&self) -> Result<(), ContractError> {
        let desc = CreateBlasDescriptor {
            label: Some("blas"),
            flags: self.flags,
            update_mode: self.mode,
        };
        let limits = BlasCountLimits {
            max_geometry_count: self.geometry_limit,
            max_primitive_count: self.primitive_limit,
        };
        check_create_blas(&desc, &self.sizes, &limits)
    }
}

pub fn flags_and_update_mode_rows() -> Vec<BlasRow> {
    let one = || tris(&[tri(3)]);
    vec![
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
    ]
}

pub fn geometry_shape_rows() -> Vec<BlasRow> {
    vec![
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
    ]
}

pub fn vertex_return_rows() -> Vec<BlasRow> {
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
    rows
}

pub fn count_limit_rows() -> Vec<BlasRow> {
    let two = || tris(&[tri(3), tri(3)]);
    vec![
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
    ]
}

pub fn large_count_rows() -> Vec<BlasRow> {
    let huge = || aabbs(&[aabb(u32::MAX), aabb(u32::MAX)]);
    vec![
        row("large sum at the limit", huge(), true).limits(NO_LIMIT, 8_589_934_590),
        row("large sum over the limit", huge(), false).limits(NO_LIMIT, 8_589_934_589),
        row("large sum without a limit", huge(), true),
    ]
}

/// TLAS の作成の検査の 1 行。
pub struct TlasRow {
    pub name: &'static str,
    pub flags: F,
    pub mode: Mode,
    pub max_instances: u32,
    pub limit: u64,
    pub ok: bool,
}

impl TlasRow {
    /// 行の記述を作成の検査に流す。
    pub fn check(&self) -> Result<(), ContractError> {
        let desc = CreateTlasDescriptor {
            label: None,
            flags: self.flags,
            update_mode: self.mode,
            max_instances: self.max_instances,
        };
        check_create_tlas(&desc, self.limit)
    }
}

pub fn tlas_rows() -> Vec<TlasRow> {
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
    rows.into_iter()
        .map(|(name, flags, mode, max_instances, limit, ok)| TlasRow {
            name,
            flags,
            mode,
            max_instances,
            limit,
            ok,
        })
        .collect()
}
