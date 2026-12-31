//! BLAS の構築の記述の型と、device に触れない検査（TASK-2085）。

use crate::error::ContractError;
use crate::memory::{BufferHandle, BufferUsage, validate_buffer_range};

use super::create::{ERR_ZERO_COUNT, check_triangle_size, invalid};
use super::{
    AccelerationStructureFlags, BlasAabbSize, BlasGeometrySizes, BlasHandle, BlasTriangleSize,
};

const ERR_USAGE: &str = "BLAS build input buffer requires the BLAS_INPUT usage";
const ERR_KIND: &str = "BLAS geometry kind differs from the creation";
const ERR_GEOMETRY_COUNT: &str = "BLAS geometry count differs from the creation";
const ERR_MISMATCH: &str = "BLAS geometry does not match the creation";
const ERR_INDEX_PRESENCE: &str = "BLAS index buffer presence does not match the geometry size";
const ERR_TRANSFORM_PRESENCE: &str = "BLAS transform presence does not match the creation flag";
const ERR_STRIDE: &str = "BLAS geometry stride is invalid";
const ERR_RANGE: &str = "BLAS build input range exceeds the buffer";
const ERR_TRANSFORM_ALIGNMENT: &str = "BLAS transform offset must be a multiple of 16";
const ERR_OFFSET_TOO_LARGE: &str = "BLAS build input offset exceeds the u32 range";

/// 変換の行列 1 つのバイト長。
const TRANSFORM_BYTES: u64 = 48;
/// 変換の offset の整列。
const TRANSFORM_ALIGNMENT: u64 = 16;
/// AABB 1 つのバイト長（stride の下限）。
const AABB_BYTES: u64 = 24;
/// AABB の stride の倍数。
const AABB_STRIDE_ALIGNMENT: u64 = 8;

/// BLAS の構築に渡す三角形のジオメトリ 1 つ。
#[derive(Debug, Clone, Copy)]
pub struct BlasTriangleGeometry<'a> {
    /// この構築で使う大きさ。
    pub size: &'a BlasTriangleSize,
    /// 頂点のバッファ。
    pub vertex_buffer: &'a BufferHandle,
    /// 最初の頂点の位置（頂点の数え）。
    pub first_vertex: u32,
    /// 頂点の間隔（バイト）。
    pub vertex_stride: u64,
    /// 索引のバッファ。索引が無ければ `None`。
    pub index: Option<BlasIndexBuffer<'a>>,
    /// 変換の行列のバッファ。変換が無ければ `None`。
    pub transform: Option<BlasTransformBuffer<'a>>,
}

/// 三角形のジオメトリの索引のバッファ。
#[derive(Debug, Clone, Copy)]
pub struct BlasIndexBuffer<'a> {
    /// 索引のバッファ。
    pub buffer: &'a BufferHandle,
    /// 最初の索引の位置（索引の数え）。
    pub first_index: u32,
}

/// 三角形のジオメトリの変換の行列のバッファ。
#[derive(Debug, Clone, Copy)]
pub struct BlasTransformBuffer<'a> {
    /// 変換の行列のバッファ。
    pub buffer: &'a BufferHandle,
    /// 行列の先頭の位置（バイト）。
    pub offset: u64,
}

/// BLAS の構築に渡す AABB のジオメトリ 1 つ。
#[derive(Debug, Clone, Copy)]
pub struct BlasAabbGeometry<'a> {
    /// この構築で使う大きさ。
    pub size: &'a BlasAabbSize,
    /// AABB のバッファ。
    pub aabb_buffer: &'a BufferHandle,
    /// AABB の間隔（バイト）。
    pub stride: u64,
    /// 最初の AABB の位置（AABB の数え）。
    pub first_primitive: u32,
}

/// BLAS の構築に渡すジオメトリの並び。
///
/// 外の crate の `match` には `_` の腕が要る。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::ray_tracing::BlasGeometries as G;
/// fn name(g: G<'_>) -> &'static str {
///     match g {
///         G::Triangles(_) => "triangles",
///         G::Aabbs(_) => "aabbs",
///     }
/// }
/// ```
///
/// ```
/// use fandhe_silicon_core::ray_tracing::BlasGeometries as G;
/// fn name(g: G<'_>) -> &'static str {
///     match g {
///         G::Triangles(_) => "triangles",
///         _ => "other",
///     }
/// }
/// assert_eq!(name(G::Triangles(Vec::new())), "triangles");
/// assert_eq!(name(G::Aabbs(Vec::new())), "other");
/// ```
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum BlasGeometries<'a> {
    /// 三角形のジオメトリ。
    Triangles(Vec<BlasTriangleGeometry<'a>>),
    /// AABB のジオメトリ。
    Aabbs(Vec<BlasAabbGeometry<'a>>),
}

/// 1 つの BLAS の構築の項目。
#[derive(Debug, Clone)]
pub struct BlasBuildEntry<'a> {
    /// 構築する BLAS。
    pub blas: &'a BlasHandle,
    /// 入力のジオメトリ。
    pub geometry: BlasGeometries<'a>,
}

/// BLAS の作成のときの記録。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreatedBlas<'a> {
    /// 作成のフラグ。
    pub flags: AccelerationStructureFlags,
    /// 作成の大きさ。
    pub sizes: &'a BlasGeometrySizes,
}

/// BLAS の構築の項目を、作成のときの記録とバッファの長さ・用途に照らす。
///
/// - `created` は作成のときの記録、`buffer` はバッファの実際の長さと用途を返す。
///   handle の `size`・`usage` は読まない。
/// - 1 件でも外れたら全体を断る。構築の記録は `Ok(())` を受けてから呼ぶ側が行う。
/// - 索引のバッファの中身は照らさない。
/// - 外れが複数あるとき、どれを返すかは約束しない。
///
/// ```
/// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
/// use fandhe_silicon_core::ray_tracing::{
///     AccelerationStructureFlags, AccelerationStructureGeometryFlags, BlasAabbGeometry,
///     BlasAabbSize, BlasBuildEntry, BlasGeometries, BlasGeometrySizes, BlasHandle, CreatedBlas,
///     check_blas_builds,
/// };
/// let size = BlasAabbSize {
///     primitive_count: 2,
///     flags: AccelerationStructureGeometryFlags::empty(),
/// };
/// let sizes = BlasGeometrySizes::Aabbs(vec![size]);
/// let blas = BlasHandle::__backend_new(0, 1, 1);
/// let buffer = BufferHandle::__backend_new(0, 2, 1, 48, BufferUsage::BLAS_INPUT);
/// let entries = [BlasBuildEntry {
///     blas: &blas,
///     geometry: BlasGeometries::Aabbs(vec![BlasAabbGeometry {
///         size: &size,
///         aabb_buffer: &buffer,
///         stride: 24,
///         first_primitive: 0,
///     }]),
/// }];
/// let created = |_: &BlasHandle| {
///     Ok(CreatedBlas {
///         flags: AccelerationStructureFlags::empty(),
///         sizes: &sizes,
///     })
/// };
/// assert!(check_blas_builds(&entries, created, |_| Ok((48, BufferUsage::BLAS_INPUT))).is_ok());
/// assert!(check_blas_builds(&entries, created, |_| Ok((47, BufferUsage::BLAS_INPUT))).is_err());
/// ```
///
/// # Errors
///
/// `created`・`buffer` の `Err` はそのまま返す。次のときは `ContractError::InvalidArgument`。
/// - 作成との違い: 種類、ジオメトリの数、頂点の形式、ジオメトリのフラグ、索引の有無と形式、
///   作成より大きい数。変換の有無が作成の `USE_TRANSFORM` と揃わない（三角形）
/// - 数が 0、三角形の索引の数（索引が無ければ頂点の数）が 3 の倍数でない
/// - 大きさの索引の有無と `index` の有無が揃わない
/// - 用途に `BLAS_INPUT` が無い、stride か変換の offset の下限・倍数の外れ
/// - 範囲がバッファを超える、索引・AABB・変換の先頭のバイト位置が `u32` に入らない
pub fn check_blas_builds<'r, R, B>(
    entries: &[BlasBuildEntry<'_>],
    mut created: R,
    mut buffer: B,
) -> Result<(), ContractError>
where
    R: FnMut(&BlasHandle) -> Result<CreatedBlas<'r>, ContractError>,
    B: FnMut(&BufferHandle) -> Result<(u64, BufferUsage), ContractError>,
{
    for entry in entries {
        let record = created(entry.blas)?;
        match (&entry.geometry, record.sizes) {
            (BlasGeometries::Triangles(list), BlasGeometrySizes::Triangles(sizes)) => {
                check_geometry_count(list.len(), sizes.len())?;
                let use_transform = record
                    .flags
                    .contains(AccelerationStructureFlags::USE_TRANSFORM);
                for (geometry, size) in list.iter().zip(sizes) {
                    check_triangles(geometry, size, use_transform, &mut buffer)?;
                }
            }
            (BlasGeometries::Aabbs(list), BlasGeometrySizes::Aabbs(sizes)) => {
                check_geometry_count(list.len(), sizes.len())?;
                for (geometry, size) in list.iter().zip(sizes) {
                    check_aabbs(geometry, size, &mut buffer)?;
                }
            }
            _ => return Err(invalid(ERR_KIND)),
        }
    }
    Ok(())
}

fn check_geometry_count(given: usize, created: usize) -> Result<(), ContractError> {
    if given != created {
        return Err(invalid(ERR_GEOMETRY_COUNT));
    }
    Ok(())
}

fn check_triangles<B>(
    geometry: &BlasTriangleGeometry<'_>,
    created: &BlasTriangleSize,
    use_transform: bool,
    buffer: &mut B,
) -> Result<(), ContractError>
where
    B: FnMut(&BufferHandle) -> Result<(u64, BufferUsage), ContractError>,
{
    let size = geometry.size;
    check_triangle_size(size, false)?;
    let index_matches = match (size.index, created.index) {
        (None, None) => true,
        (Some(given), Some(made)) => given.format == made.format && given.count <= made.count,
        _ => false,
    };
    if !index_matches
        || size.vertex_format != created.vertex_format
        || size.flags != created.flags
        || size.vertex_count > created.vertex_count
    {
        return Err(invalid(ERR_MISMATCH));
    }
    if use_transform != geometry.transform.is_some() {
        return Err(invalid(ERR_TRANSFORM_PRESENCE));
    }

    let format = size.vertex_format;
    if geometry.vertex_stride < format.byte_size()
        || !geometry
            .vertex_stride
            .is_multiple_of(format.component_byte_size())
    {
        return Err(invalid(ERR_STRIDE));
    }
    let vertex_len = input_len(buffer, geometry.vertex_buffer)?;
    check_elements(
        geometry.first_vertex,
        size.vertex_count,
        geometry.vertex_stride,
        vertex_len,
    )?;

    match (size.index, geometry.index) {
        (None, None) => {}
        (Some(index_size), Some(index)) => {
            let index_len = input_len(buffer, index.buffer)?;
            let offset = check_elements(
                index.first_index,
                index_size.count,
                index_size.format.byte_size(),
                index_len,
            )?;
            check_fits_u32(offset)?;
        }
        _ => return Err(invalid(ERR_INDEX_PRESENCE)),
    }

    if let Some(transform) = geometry.transform {
        let transform_len = input_len(buffer, transform.buffer)?;
        if !transform.offset.is_multiple_of(TRANSFORM_ALIGNMENT) {
            return Err(invalid(ERR_TRANSFORM_ALIGNMENT));
        }
        check_range(transform.offset, TRANSFORM_BYTES, transform_len)?;
        check_fits_u32(transform.offset)?;
    }
    Ok(())
}

fn check_aabbs<B>(
    geometry: &BlasAabbGeometry<'_>,
    created: &BlasAabbSize,
    buffer: &mut B,
) -> Result<(), ContractError>
where
    B: FnMut(&BufferHandle) -> Result<(u64, BufferUsage), ContractError>,
{
    let size = geometry.size;
    if size.primitive_count == 0 {
        return Err(invalid(ERR_ZERO_COUNT));
    }
    if size.flags != created.flags || size.primitive_count > created.primitive_count {
        return Err(invalid(ERR_MISMATCH));
    }
    if geometry.stride < AABB_BYTES || !geometry.stride.is_multiple_of(AABB_STRIDE_ALIGNMENT) {
        return Err(invalid(ERR_STRIDE));
    }
    let len = input_len(buffer, geometry.aabb_buffer)?;
    let offset = check_elements(
        geometry.first_primitive,
        size.primitive_count,
        geometry.stride,
        len,
    )?;
    check_fits_u32(offset)
}

/// 構築の入力に使えるバッファかを照らし、実際の長さを返す。
fn input_len<B>(buffer: &mut B, handle: &BufferHandle) -> Result<u64, ContractError>
where
    B: FnMut(&BufferHandle) -> Result<(u64, BufferUsage), ContractError>,
{
    let (len, usage) = buffer(handle)?;
    if !usage.contains(BufferUsage::BLAS_INPUT) {
        return Err(invalid(ERR_USAGE));
    }
    Ok(len)
}

/// 間隔 `unit` の `first` 番目から `count` 個の範囲を照らし、先頭のバイト位置を返す。
fn check_elements(
    first: u32,
    count: u32,
    unit: u64,
    buffer_len: u64,
) -> Result<u64, ContractError> {
    let offset = u64::from(first).checked_mul(unit);
    let len = u64::from(count).checked_mul(unit);
    let (Some(offset), Some(len)) = (offset, len) else {
        return Err(invalid(ERR_RANGE));
    };
    check_range(offset, len, buffer_len)?;
    Ok(offset)
}

/// 範囲の照らし。エラーの文は値を含まないものに替える。
fn check_range(offset: u64, len: u64, buffer_len: u64) -> Result<(), ContractError> {
    validate_buffer_range(offset, len, buffer_len).map_err(|_| invalid(ERR_RANGE))
}

fn check_fits_u32(offset: u64) -> Result<(), ContractError> {
    u32::try_from(offset)
        .map(|_| ())
        .map_err(|_| invalid(ERR_OFFSET_TOO_LARGE))
}
