//! BLAS と TLAS の作成の記述の型と、device に触れない検査（TASK-2085）。

use crate::capability::{Capabilities, CapabilityLevel, FeatureId};
use crate::capability_requirement::{Requirement, check_requirements};
use crate::error::ContractError;
use crate::feature_key::FEATURE_EXPERIMENTAL_RAY_HIT_VERTEX_RETURN;

use super::{
    AccelerationStructureFlags, AccelerationStructureGeometryFlags,
    AccelerationStructureIndexFormat, AccelerationStructureUpdateMode,
    AccelerationStructureVertexFormat,
};

const ERR_TLAS_FLAGS: &str = "TLAS does not accept the transform or compaction flag";
const ERR_PREFERENCES: &str = "fast trace and fast build flags cannot be combined";
const ERR_UPDATE_NOT_ALLOWED: &str = "acceleration structure was not created to allow update";
const ERR_NO_GEOMETRY: &str = "BLAS requires at least one geometry";
pub(super) const ERR_ZERO_COUNT: &str = "BLAS geometry counts must not be zero";
const ERR_NOT_TRIANGLES: &str = "BLAS triangle vertex or index count must be a multiple of 3";
const ERR_VERTEX_RETURN_FORMAT: &str = "vertex return requires the float32x3 vertex format";
const ERR_GEOMETRY_LIMIT: &str = "BLAS geometry count exceeds the limit";
const ERR_PRIMITIVE_LIMIT: &str = "BLAS primitive count exceeds the limit";
const ERR_INSTANCE_LIMIT: &str = "TLAS instance count exceeds the limit";

/// BLAS の三角形のジオメトリ 1 つの大きさ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlasTriangleSize {
    /// 頂点の形式。
    pub vertex_format: AccelerationStructureVertexFormat,
    /// 頂点の数。
    pub vertex_count: u32,
    /// 索引の大きさ。索引が無ければ `None`。
    pub index: Option<BlasIndexSize>,
    /// ジオメトリのフラグ。
    pub flags: AccelerationStructureGeometryFlags,
}

/// BLAS の三角形のジオメトリの索引の大きさ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlasIndexSize {
    /// 索引の形式。
    pub format: AccelerationStructureIndexFormat,
    /// 索引の数。
    pub count: u32,
}

/// BLAS の AABB のジオメトリ 1 つの大きさ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlasAabbSize {
    /// AABB の数。
    pub primitive_count: u32,
    /// ジオメトリのフラグ。
    pub flags: AccelerationStructureGeometryFlags,
}

/// BLAS のジオメトリの大きさの並び。1 つの BLAS は片方の種類だけを持つ。
///
/// 外の crate の `match` には `_` の腕が要る。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::ray_tracing::BlasGeometrySizes as S;
/// fn name(s: S) -> &'static str {
///     match s {
///         S::Triangles(_) => "triangles",
///         S::Aabbs(_) => "aabbs",
///     }
/// }
/// ```
///
/// ```
/// use fandhe_silicon_core::ray_tracing::BlasGeometrySizes as S;
/// fn name(s: S) -> &'static str {
///     match s {
///         S::Triangles(_) => "triangles",
///         _ => "other",
///     }
/// }
/// assert_eq!(name(S::Triangles(Vec::new())), "triangles");
/// assert_eq!(name(S::Aabbs(Vec::new())), "other");
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum BlasGeometrySizes {
    /// 三角形のジオメトリ。
    Triangles(Vec<BlasTriangleSize>),
    /// AABB のジオメトリ。
    Aabbs(Vec<BlasAabbSize>),
}

/// BLAS の作成の記述。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreateBlasDescriptor<'a> {
    /// ラベル。
    pub label: Option<&'a str>,
    /// 加速構造のフラグ。
    pub flags: AccelerationStructureFlags,
    /// 更新の方式。
    pub update_mode: AccelerationStructureUpdateMode,
}

/// TLAS の作成の記述。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreateTlasDescriptor<'a> {
    /// ラベル。
    pub label: Option<&'a str>,
    /// 加速構造のフラグ。
    pub flags: AccelerationStructureFlags,
    /// 更新の方式。
    pub update_mode: AccelerationStructureUpdateMode,
    /// インスタンスの最大数。
    pub max_instances: u32,
}

/// BLAS の数の上限。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlasCountLimits {
    /// ジオメトリの数の上限。
    pub max_geometry_count: u64,
    /// 全ジオメトリのプリミティブの数の和の上限。
    pub max_primitive_count: u64,
}

/// BLAS の作成の記述と大きさを照らす。
///
/// - 上限は呼ぶ側が `limits` で渡す。確保のバイト数は照らさない。
/// - 外れが複数あるとき、どれを返すかは約束しない。
/// - 能力の照らし（[`check_vertex_return_capability`]）は、この検査の後に呼ぶ。
///
/// ```
/// use fandhe_silicon_core::ray_tracing::{
///     AccelerationStructureFlags, AccelerationStructureGeometryFlags,
///     AccelerationStructureUpdateMode, BlasAabbSize, BlasCountLimits, BlasGeometrySizes,
///     CreateBlasDescriptor, check_create_blas,
/// };
/// let desc = CreateBlasDescriptor {
///     label: None,
///     flags: AccelerationStructureFlags::empty(),
///     update_mode: AccelerationStructureUpdateMode::Build,
/// };
/// let sizes = BlasGeometrySizes::Aabbs(vec![BlasAabbSize {
///     primitive_count: 2,
///     flags: AccelerationStructureGeometryFlags::empty(),
/// }]);
/// let limits = BlasCountLimits { max_geometry_count: 1, max_primitive_count: 2 };
/// assert!(check_create_blas(&desc, &sizes, &limits).is_ok());
/// ```
///
/// # Errors
///
/// 次のときは `ContractError::InvalidArgument`。
/// - フラグ: 速さの 2 つの併用、`PreferUpdate` で `ALLOW_UPDATE` が無い
/// - 大きさ: 並びが空、数が 0、三角形の索引の数（索引が無ければ頂点の数）が 3 の倍数でない
/// - 頂点の返却のフラグがあり、三角形の頂点の形式が `Float32x3` でない
/// - ジオメトリの数かプリミティブの数の和が上限を超える
pub fn check_create_blas(
    desc: &CreateBlasDescriptor<'_>,
    sizes: &BlasGeometrySizes,
    limits: &BlasCountLimits,
) -> Result<(), ContractError> {
    check_flags(desc.flags, desc.update_mode)?;
    let geometry_count = match sizes {
        BlasGeometrySizes::Triangles(list) => list.len(),
        BlasGeometrySizes::Aabbs(list) => list.len(),
    };
    if geometry_count == 0 {
        return Err(invalid(ERR_NO_GEOMETRY));
    }
    if !u64::try_from(geometry_count).is_ok_and(|count| count <= limits.max_geometry_count) {
        return Err(invalid(ERR_GEOMETRY_LIMIT));
    }
    let primitives = match sizes {
        BlasGeometrySizes::Triangles(list) => {
            let vertex_return = desc
                .flags
                .contains(AccelerationStructureFlags::ALLOW_RAY_HIT_VERTEX_RETURN);
            for size in list {
                check_triangle_size(size, vertex_return)?;
            }
            sum_primitives(
                list.iter()
                    .map(|size| u64::from(triangle_corners(size) / 3)),
            )
        }
        BlasGeometrySizes::Aabbs(list) => {
            if list.iter().any(|size| size.primitive_count == 0) {
                return Err(invalid(ERR_ZERO_COUNT));
            }
            sum_primitives(list.iter().map(|size| u64::from(size.primitive_count)))
        }
    };
    if !primitives.is_some_and(|count| count <= limits.max_primitive_count) {
        return Err(invalid(ERR_PRIMITIVE_LIMIT));
    }
    Ok(())
}

/// TLAS の作成の記述を照らす。
///
/// - 上限は呼ぶ側が `max_instance_count` で渡す。確保のバイト数は照らさない。
/// - 外れが複数あるとき、どれを返すかは約束しない。
/// - 能力の照らし（[`check_vertex_return_capability`]）は、この検査の後に呼ぶ。
///
/// ```
/// use fandhe_silicon_core::ray_tracing::{
///     AccelerationStructureFlags, AccelerationStructureUpdateMode, CreateTlasDescriptor,
///     check_create_tlas,
/// };
/// let desc = CreateTlasDescriptor {
///     label: None,
///     flags: AccelerationStructureFlags::empty(),
///     update_mode: AccelerationStructureUpdateMode::Build,
///     max_instances: 4,
/// };
/// assert!(check_create_tlas(&desc, 4).is_ok());
/// assert!(check_create_tlas(&desc, 3).is_err());
/// ```
///
/// # Errors
///
/// 次のときは `ContractError::InvalidArgument`。
/// - `USE_TRANSFORM` か `ALLOW_COMPACTION` を含む
/// - 速さの 2 つのフラグの併用、`PreferUpdate` で `ALLOW_UPDATE` が無い
/// - `max_instances` が上限を超える（0 は通す）
pub fn check_create_tlas(
    desc: &CreateTlasDescriptor<'_>,
    max_instance_count: u64,
) -> Result<(), ContractError> {
    if desc
        .flags
        .contains(AccelerationStructureFlags::USE_TRANSFORM)
        || desc
            .flags
            .contains(AccelerationStructureFlags::ALLOW_COMPACTION)
    {
        return Err(invalid(ERR_TLAS_FLAGS));
    }
    check_flags(desc.flags, desc.update_mode)?;
    if u64::from(desc.max_instances) > max_instance_count {
        return Err(invalid(ERR_INSTANCE_LIMIT));
    }
    Ok(())
}

/// 頂点の返却のフラグを持つ作成が要る能力を、device が満たすかを照らす。
///
/// フラグが無ければ問い合わせずに `Ok(())`。要る段階は `required_level` が返す値。
/// BLAS・TLAS とも、作成の記述の検査の後に呼ぶ。
///
/// ```
/// use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
/// use fandhe_silicon_core::ray_tracing::{
///     AccelerationStructureFlags as F, check_vertex_return_capability,
/// };
/// static LIMITS: LimitsTable = LimitsTable {
///     max_buffer_bytes: 0,
///     max_dispatch_dims: [0, 0, 0],
///     max_texture_size: 0,
/// };
/// struct Dev;
/// impl Capabilities for Dev {
///     fn query(&self, _: FeatureId) -> CapabilityLevel {
///         CapabilityLevel::S1
///     }
///     fn limits(&self) -> &LimitsTable {
///         &LIMITS
///     }
/// }
/// let level: fn(FeatureId) -> CapabilityLevel = |_| CapabilityLevel::S2;
/// assert!(check_vertex_return_capability(F::empty(), &Dev, level).is_ok());
/// assert!(check_vertex_return_capability(F::ALLOW_RAY_HIT_VERTEX_RETURN, &Dev, level).is_err());
/// ```
///
/// # Errors
///
/// 能力が足りなければ `ContractError::CapabilityInsufficient`。
pub fn check_vertex_return_capability<C: Capabilities + ?Sized>(
    flags: AccelerationStructureFlags,
    caps: &C,
    required_level: fn(FeatureId) -> CapabilityLevel,
) -> Result<(), ContractError> {
    if !flags.contains(AccelerationStructureFlags::ALLOW_RAY_HIT_VERTEX_RETURN) {
        return Ok(());
    }
    let feature = FEATURE_EXPERIMENTAL_RAY_HIT_VERTEX_RETURN;
    check_requirements(
        caps,
        &[Requirement {
            feature,
            required: required_level(feature),
        }],
    )
}

/// 作成のフラグが更新を許すかを照らす。
///
/// ```
/// use fandhe_silicon_core::ray_tracing::{AccelerationStructureFlags as F, check_update_allowed};
/// assert!(check_update_allowed(F::ALLOW_UPDATE).is_ok());
/// assert!(check_update_allowed(F::empty()).is_err());
/// ```
///
/// # Errors
///
/// `ALLOW_UPDATE` を含まなければ `ContractError::InvalidArgument`。
pub fn check_update_allowed(flags: AccelerationStructureFlags) -> Result<(), ContractError> {
    if !flags.contains(AccelerationStructureFlags::ALLOW_UPDATE) {
        return Err(invalid(ERR_UPDATE_NOT_ALLOWED));
    }
    Ok(())
}

/// BLAS と TLAS に共通のフラグと更新の方式の照らし。
fn check_flags(
    flags: AccelerationStructureFlags,
    update_mode: AccelerationStructureUpdateMode,
) -> Result<(), ContractError> {
    if flags.contains(AccelerationStructureFlags::PREFER_FAST_TRACE)
        && flags.contains(AccelerationStructureFlags::PREFER_FAST_BUILD)
    {
        return Err(invalid(ERR_PREFERENCES));
    }
    match update_mode {
        AccelerationStructureUpdateMode::Build => Ok(()),
        AccelerationStructureUpdateMode::PreferUpdate => check_update_allowed(flags),
    }
}

pub(super) fn check_triangle_size(
    size: &BlasTriangleSize,
    vertex_return: bool,
) -> Result<(), ContractError> {
    if size.vertex_count == 0 || triangle_corners(size) == 0 {
        return Err(invalid(ERR_ZERO_COUNT));
    }
    if !triangle_corners(size).is_multiple_of(3) {
        return Err(invalid(ERR_NOT_TRIANGLES));
    }
    if vertex_return && size.vertex_format.is_extended() {
        return Err(invalid(ERR_VERTEX_RETURN_FORMAT));
    }
    Ok(())
}

/// 三角形の角の数。索引があれば索引の数、無ければ頂点の数。
fn triangle_corners(size: &BlasTriangleSize) -> u32 {
    size.index.map_or(size.vertex_count, |index| index.count)
}

/// プリミティブの数の和。`u64` に入らなければ `None`。
fn sum_primitives(counts: impl IntoIterator<Item = u64>) -> Option<u64> {
    counts.into_iter().try_fold(0, u64::checked_add)
}

pub(super) fn invalid(message: &str) -> ContractError {
    ContractError::InvalidArgument(message.to_string())
}

#[cfg(test)]
mod tests {
    use super::sum_primitives;

    #[test]
    fn primitive_sum_that_overflows_is_none() {
        assert_eq!(sum_primitives([u64::MAX, 1]), None);
        assert_eq!(sum_primitives([u64::MAX]), Some(u64::MAX));
        assert_eq!(sum_primitives([]), Some(0));
    }
}
