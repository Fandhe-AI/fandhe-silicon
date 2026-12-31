//! 値を返す鍵と段階を返す鍵の定数と一覧（TASK-2543）。feature の条件なしで公開される。
//!
//! 値の鍵は `ValueKey`（`xlimit:` に続けて小文字の名前）、段階の鍵は `FeatureId`
//! （`downlevel:`・`cap:` に続けて大文字の名前）。上限の値の型 `LimitValue` と、段階と値の組の型 `LimitValueQuery` も持つ。

use crate::capability::{CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId};
use crate::error::{ContractError, UnsupportedReason};
use crate::value_key::ValueKey;
use std::num::NonZeroU64;

/// `xlimit:subgroup_min_size` の値の鍵。
pub const XLIMIT_SUBGROUP_MIN_SIZE: ValueKey = ValueKey("xlimit:subgroup_min_size");

/// `xlimit:subgroup_max_size` の値の鍵。
pub const XLIMIT_SUBGROUP_MAX_SIZE: ValueKey = ValueKey("xlimit:subgroup_max_size");

/// `xlimit:max_threadgroup_memory_argument_entries` の値の鍵。
pub const XLIMIT_MAX_THREADGROUP_MEMORY_ARGUMENT_ENTRIES: ValueKey =
    ValueKey("xlimit:max_threadgroup_memory_argument_entries");

/// `xlimit:max_function_constants` の値の鍵。
pub const XLIMIT_MAX_FUNCTION_CONSTANTS: ValueKey = ValueKey("xlimit:max_function_constants");

/// `xlimit:max_explicit_imageblock_bytes` の値の鍵。
pub const XLIMIT_MAX_EXPLICIT_IMAGEBLOCK_BYTES: ValueKey =
    ValueKey("xlimit:max_explicit_imageblock_bytes");

/// `xlimit:max_implicit_imageblock_bytes` の値の鍵。
pub const XLIMIT_MAX_IMPLICIT_IMAGEBLOCK_BYTES: ValueKey =
    ValueKey("xlimit:max_implicit_imageblock_bytes");

/// `xlimit:max_tile_extent_samples_1` の値の鍵。
pub const XLIMIT_MAX_TILE_EXTENT_SAMPLES_1: ValueKey = ValueKey("xlimit:max_tile_extent_samples_1");

/// `xlimit:max_tile_extent_samples_2` の値の鍵。
pub const XLIMIT_MAX_TILE_EXTENT_SAMPLES_2: ValueKey = ValueKey("xlimit:max_tile_extent_samples_2");

/// `xlimit:max_tile_extent_samples_4` の値の鍵。
pub const XLIMIT_MAX_TILE_EXTENT_SAMPLES_4: ValueKey = ValueKey("xlimit:max_tile_extent_samples_4");

/// `xlimit:max_tile_extent_samples_8` の値の鍵。
pub const XLIMIT_MAX_TILE_EXTENT_SAMPLES_8: ValueKey = ValueKey("xlimit:max_tile_extent_samples_8");

/// `xlimit:max_render_pass_samples` の値の鍵。
pub const XLIMIT_MAX_RENDER_PASS_SAMPLES: ValueKey = ValueKey("xlimit:max_render_pass_samples");

/// `xlimit:max_tessellation_factor` の値の鍵。
pub const XLIMIT_MAX_TESSELLATION_FACTOR: ValueKey = ValueKey("xlimit:max_tessellation_factor");

/// `xlimit:max_viewports_and_scissors` の値の鍵。
pub const XLIMIT_MAX_VIEWPORTS_AND_SCISSORS: ValueKey =
    ValueKey("xlimit:max_viewports_and_scissors");

/// `xlimit:max_raster_order_groups` の値の鍵。
pub const XLIMIT_MAX_RASTER_ORDER_GROUPS: ValueKey = ValueKey("xlimit:max_raster_order_groups");

/// `xlimit:max_point_size` の値の鍵。
pub const XLIMIT_MAX_POINT_SIZE: ValueKey = ValueKey("xlimit:max_point_size");

/// `xlimit:max_visibility_query_offset_bytes` の値の鍵。
pub const XLIMIT_MAX_VISIBILITY_QUERY_OFFSET_BYTES: ValueKey =
    ValueKey("xlimit:max_visibility_query_offset_bytes");

/// `xlimit:max_residency_sets_per_queue` の値の鍵。
pub const XLIMIT_MAX_RESIDENCY_SETS_PER_QUEUE: ValueKey =
    ValueKey("xlimit:max_residency_sets_per_queue");

/// `xlimit:max_residency_sets_per_command_buffer` の値の鍵。
pub const XLIMIT_MAX_RESIDENCY_SETS_PER_COMMAND_BUFFER: ValueKey =
    ValueKey("xlimit:max_residency_sets_per_command_buffer");

/// `xlimit:max_indirect_command_buffer_commands` の値の鍵。
pub const XLIMIT_MAX_INDIRECT_COMMAND_BUFFER_COMMANDS: ValueKey =
    ValueKey("xlimit:max_indirect_command_buffer_commands");

/// `xlimit:max_fences` の値の鍵。
pub const XLIMIT_MAX_FENCES: ValueKey = ValueKey("xlimit:max_fences");

/// `xlimit:max_io_commands_per_command_buffer` の値の鍵。
pub const XLIMIT_MAX_IO_COMMANDS_PER_COMMAND_BUFFER: ValueKey =
    ValueKey("xlimit:max_io_commands_per_command_buffer");

/// `xlimit:max_counter_sample_buffer_length` の値の鍵。
pub const XLIMIT_MAX_COUNTER_SAMPLE_BUFFER_LENGTH: ValueKey =
    ValueKey("xlimit:max_counter_sample_buffer_length");

/// `xlimit:max_counter_sample_buffers` の値の鍵。
pub const XLIMIT_MAX_COUNTER_SAMPLE_BUFFERS: ValueKey =
    ValueKey("xlimit:max_counter_sample_buffers");

/// `xlimit:max_performance_counter_heaps_per_process` の値の鍵。
pub const XLIMIT_MAX_PERFORMANCE_COUNTER_HEAPS_PER_PROCESS: ValueKey =
    ValueKey("xlimit:max_performance_counter_heaps_per_process");

/// `xlimit:max_texture_view_pool_entries` の値の鍵。
pub const XLIMIT_MAX_TEXTURE_VIEW_POOL_ENTRIES: ValueKey =
    ValueKey("xlimit:max_texture_view_pool_entries");

/// `xlimit:min_texture_to_buffer_copy_alignment` の値の鍵。
pub const XLIMIT_MIN_TEXTURE_TO_BUFFER_COPY_ALIGNMENT: ValueKey =
    ValueKey("xlimit:min_texture_to_buffer_copy_alignment");

/// `xlimit:max_texture_buffer_width` の値の鍵。
pub const XLIMIT_MAX_TEXTURE_BUFFER_WIDTH: ValueKey = ValueKey("xlimit:max_texture_buffer_width");

/// `xlimit:min_intersection_function_buffer_alignment` の値の鍵。
pub const XLIMIT_MIN_INTERSECTION_FUNCTION_BUFFER_ALIGNMENT: ValueKey =
    ValueKey("xlimit:min_intersection_function_buffer_alignment");

/// `xlimit:min_intersection_function_stride_alignment` の値の鍵。
pub const XLIMIT_MIN_INTERSECTION_FUNCTION_STRIDE_ALIGNMENT: ValueKey =
    ValueKey("xlimit:min_intersection_function_stride_alignment");

/// `xlimit:max_intersection_function_stride` の値の鍵。
pub const XLIMIT_MAX_INTERSECTION_FUNCTION_STRIDE: ValueKey =
    ValueKey("xlimit:max_intersection_function_stride");

/// `xlimit:max_per_stage_resources` の値の鍵。
pub const XLIMIT_MAX_PER_STAGE_RESOURCES: ValueKey = ValueKey("xlimit:max_per_stage_resources");

/// `xlimit:max_layout_storage_buffers` の値の鍵。
pub const XLIMIT_MAX_LAYOUT_STORAGE_BUFFERS: ValueKey =
    ValueKey("xlimit:max_layout_storage_buffers");

/// `xlimit:max_layout_uniform_buffers` の値の鍵。
pub const XLIMIT_MAX_LAYOUT_UNIFORM_BUFFERS: ValueKey =
    ValueKey("xlimit:max_layout_uniform_buffers");

/// `xlimit:max_push_descriptors` の値の鍵。
pub const XLIMIT_MAX_PUSH_DESCRIPTORS: ValueKey = ValueKey("xlimit:max_push_descriptors");

/// `xlimit:max_inline_uniform_total_bytes` の値の鍵。
pub const XLIMIT_MAX_INLINE_UNIFORM_TOTAL_BYTES: ValueKey =
    ValueKey("xlimit:max_inline_uniform_total_bytes");

/// `xlimit:max_per_set_descriptors` の値の鍵。
pub const XLIMIT_MAX_PER_SET_DESCRIPTORS: ValueKey = ValueKey("xlimit:max_per_set_descriptors");

/// `xlimit:max_memory_allocation_bytes` の値の鍵。
pub const XLIMIT_MAX_MEMORY_ALLOCATION_BYTES: ValueKey =
    ValueKey("xlimit:max_memory_allocation_bytes");

/// `xlimit:max_sampler_lod_bias` の値の鍵。
pub const XLIMIT_MAX_SAMPLER_LOD_BIAS: ValueKey = ValueKey("xlimit:max_sampler_lod_bias");

/// `xlimit:sub_texel_precision_bits` の値の鍵。
pub const XLIMIT_SUB_TEXEL_PRECISION_BITS: ValueKey = ValueKey("xlimit:sub_texel_precision_bits");

/// `xlimit:max_layout_dynamic_buffers_total` の値の鍵。
pub const XLIMIT_MAX_LAYOUT_DYNAMIC_BUFFERS_TOTAL: ValueKey =
    ValueKey("xlimit:max_layout_dynamic_buffers_total");

/// `xlimit:compute_unit_count` の値の鍵。
pub const XLIMIT_COMPUTE_UNIT_COUNT: ValueKey = ValueKey("xlimit:compute_unit_count");

/// `xlimit:simd_width` の値の鍵。
pub const XLIMIT_SIMD_WIDTH: ValueKey = ValueKey("xlimit:simd_width");

/// `xlimit:shared_memory_banks` の値の鍵。
pub const XLIMIT_SHARED_MEMORY_BANKS: ValueKey = ValueKey("xlimit:shared_memory_banks");

/// `xlimit:last_level_cache_bytes` の値の鍵。
pub const XLIMIT_LAST_LEVEL_CACHE_BYTES: ValueKey = ValueKey("xlimit:last_level_cache_bytes");

/// `xlimit:max_resident_threads` の値の鍵。
pub const XLIMIT_MAX_RESIDENT_THREADS: ValueKey = ValueKey("xlimit:max_resident_threads");

/// `xlimit:max_linear_dispatch_workgroups` の値の鍵。
pub const XLIMIT_MAX_LINEAR_DISPATCH_WORKGROUPS: ValueKey =
    ValueKey("xlimit:max_linear_dispatch_workgroups");

/// `xlimit:max_linear_mesh_dispatch_workgroups` の値の鍵。
pub const XLIMIT_MAX_LINEAR_MESH_DISPATCH_WORKGROUPS: ValueKey =
    ValueKey("xlimit:max_linear_mesh_dispatch_workgroups");

/// `xlimit:max_descriptor_heap_entries` の値の鍵。
pub const XLIMIT_MAX_DESCRIPTOR_HEAP_ENTRIES: ValueKey =
    ValueKey("xlimit:max_descriptor_heap_entries");

/// `xlimit:array_layout_int2` の値の鍵。
pub const XLIMIT_ARRAY_LAYOUT_INT2: ValueKey = ValueKey("xlimit:array_layout_int2");

/// `xlimit:array_layout_uint2` の値の鍵。
pub const XLIMIT_ARRAY_LAYOUT_UINT2: ValueKey = ValueKey("xlimit:array_layout_uint2");

/// `xlimit:array_layout_float4_e2m1` の値の鍵。
pub const XLIMIT_ARRAY_LAYOUT_FLOAT4_E2M1: ValueKey = ValueKey("xlimit:array_layout_float4_e2m1");

/// `xlimit:array_layout_int4` の値の鍵。
pub const XLIMIT_ARRAY_LAYOUT_INT4: ValueKey = ValueKey("xlimit:array_layout_int4");

/// `xlimit:array_layout_uint4` の値の鍵。
pub const XLIMIT_ARRAY_LAYOUT_UINT4: ValueKey = ValueKey("xlimit:array_layout_uint4");

/// `xlimit:array_layout_float8_e5m2` の値の鍵。
pub const XLIMIT_ARRAY_LAYOUT_FLOAT8_E5M2: ValueKey = ValueKey("xlimit:array_layout_float8_e5m2");

/// `xlimit:array_layout_float8_e4m3` の値の鍵。
pub const XLIMIT_ARRAY_LAYOUT_FLOAT8_E4M3: ValueKey = ValueKey("xlimit:array_layout_float8_e4m3");

/// `xlimit:array_layout_int8` の値の鍵。
pub const XLIMIT_ARRAY_LAYOUT_INT8: ValueKey = ValueKey("xlimit:array_layout_int8");

/// `xlimit:array_layout_uint8` の値の鍵。
pub const XLIMIT_ARRAY_LAYOUT_UINT8: ValueKey = ValueKey("xlimit:array_layout_uint8");

/// `xlimit:array_layout_float16` の値の鍵。
pub const XLIMIT_ARRAY_LAYOUT_FLOAT16: ValueKey = ValueKey("xlimit:array_layout_float16");

/// `xlimit:array_layout_bfloat16` の値の鍵。
pub const XLIMIT_ARRAY_LAYOUT_BFLOAT16: ValueKey = ValueKey("xlimit:array_layout_bfloat16");

/// `xlimit:array_layout_int16` の値の鍵。
pub const XLIMIT_ARRAY_LAYOUT_INT16: ValueKey = ValueKey("xlimit:array_layout_int16");

/// `xlimit:array_layout_uint16` の値の鍵。
pub const XLIMIT_ARRAY_LAYOUT_UINT16: ValueKey = ValueKey("xlimit:array_layout_uint16");

/// `xlimit:array_layout_float32` の値の鍵。
pub const XLIMIT_ARRAY_LAYOUT_FLOAT32: ValueKey = ValueKey("xlimit:array_layout_float32");

/// `xlimit:array_layout_int32` の値の鍵。
pub const XLIMIT_ARRAY_LAYOUT_INT32: ValueKey = ValueKey("xlimit:array_layout_int32");

/// `xlimit:array_layout_uint32` の値の鍵。
pub const XLIMIT_ARRAY_LAYOUT_UINT32: ValueKey = ValueKey("xlimit:array_layout_uint32");

/// `xlimit:array_layout_float8_ue8m0` の値の鍵。
pub const XLIMIT_ARRAY_LAYOUT_FLOAT8_UE8M0: ValueKey = ValueKey("xlimit:array_layout_float8_ue8m0");

/// `xlimit:min_map_offset_alignment` の値の鍵。
///
/// 対応付けの offset の整列の下限（バイト）。`map_async` と `mapped_range` の検査はこの値を使わず、
/// offset に `MAP_ALIGNMENT` の倍数を求める。
pub const XLIMIT_MIN_MAP_OFFSET_ALIGNMENT: ValueKey = ValueKey("xlimit:min_map_offset_alignment");

/// `downlevel:SHADER_MODEL_SM2` の鍵。
pub const DOWNLEVEL_SHADER_MODEL_SM2: FeatureId = FeatureId("downlevel:SHADER_MODEL_SM2");

/// `downlevel:SHADER_MODEL_SM4` の鍵。
pub const DOWNLEVEL_SHADER_MODEL_SM4: FeatureId = FeatureId("downlevel:SHADER_MODEL_SM4");

/// `downlevel:SHADER_MODEL_SM5` の鍵。
pub const DOWNLEVEL_SHADER_MODEL_SM5: FeatureId = FeatureId("downlevel:SHADER_MODEL_SM5");

/// `cap:HOST_TEXTURE_COPY` の鍵。
pub const HOST_TEXTURE_COPY: FeatureId = FeatureId("cap:HOST_TEXTURE_COPY");

/// `cap:SHADER_INDEX_64BIT` の鍵。
pub const SHADER_INDEX_64BIT: FeatureId = FeatureId("cap:SHADER_INDEX_64BIT");

/// `xlimit:` で始まる値の鍵の一覧（66 件）。鍵は互いに異なる。
///
/// # Examples
///
/// ```
/// use fandhe_silicon_core::limit_value::{
///     LIMIT_CAPABILITY_KEYS, SHADER_MODEL_KEYS, XLIMIT_VALUE_KEYS,
/// };
///
/// assert_eq!(XLIMIT_VALUE_KEYS.len(), 66);
/// assert_eq!(SHADER_MODEL_KEYS.len(), 3);
/// assert_eq!(LIMIT_CAPABILITY_KEYS.len(), 2);
/// assert_eq!(XLIMIT_VALUE_KEYS[0].0, "xlimit:subgroup_min_size");
/// ```
pub const XLIMIT_VALUE_KEYS: &[ValueKey] = &[
    XLIMIT_SUBGROUP_MIN_SIZE,
    XLIMIT_SUBGROUP_MAX_SIZE,
    XLIMIT_MAX_THREADGROUP_MEMORY_ARGUMENT_ENTRIES,
    XLIMIT_MAX_FUNCTION_CONSTANTS,
    XLIMIT_MAX_EXPLICIT_IMAGEBLOCK_BYTES,
    XLIMIT_MAX_IMPLICIT_IMAGEBLOCK_BYTES,
    XLIMIT_MAX_TILE_EXTENT_SAMPLES_1,
    XLIMIT_MAX_TILE_EXTENT_SAMPLES_2,
    XLIMIT_MAX_TILE_EXTENT_SAMPLES_4,
    XLIMIT_MAX_TILE_EXTENT_SAMPLES_8,
    XLIMIT_MAX_RENDER_PASS_SAMPLES,
    XLIMIT_MAX_TESSELLATION_FACTOR,
    XLIMIT_MAX_VIEWPORTS_AND_SCISSORS,
    XLIMIT_MAX_RASTER_ORDER_GROUPS,
    XLIMIT_MAX_POINT_SIZE,
    XLIMIT_MAX_VISIBILITY_QUERY_OFFSET_BYTES,
    XLIMIT_MAX_RESIDENCY_SETS_PER_QUEUE,
    XLIMIT_MAX_RESIDENCY_SETS_PER_COMMAND_BUFFER,
    XLIMIT_MAX_INDIRECT_COMMAND_BUFFER_COMMANDS,
    XLIMIT_MAX_FENCES,
    XLIMIT_MAX_IO_COMMANDS_PER_COMMAND_BUFFER,
    XLIMIT_MAX_COUNTER_SAMPLE_BUFFER_LENGTH,
    XLIMIT_MAX_COUNTER_SAMPLE_BUFFERS,
    XLIMIT_MAX_PERFORMANCE_COUNTER_HEAPS_PER_PROCESS,
    XLIMIT_MAX_TEXTURE_VIEW_POOL_ENTRIES,
    XLIMIT_MIN_TEXTURE_TO_BUFFER_COPY_ALIGNMENT,
    XLIMIT_MAX_TEXTURE_BUFFER_WIDTH,
    XLIMIT_MIN_INTERSECTION_FUNCTION_BUFFER_ALIGNMENT,
    XLIMIT_MIN_INTERSECTION_FUNCTION_STRIDE_ALIGNMENT,
    XLIMIT_MAX_INTERSECTION_FUNCTION_STRIDE,
    XLIMIT_MAX_PER_STAGE_RESOURCES,
    XLIMIT_MAX_LAYOUT_STORAGE_BUFFERS,
    XLIMIT_MAX_LAYOUT_UNIFORM_BUFFERS,
    XLIMIT_MAX_PUSH_DESCRIPTORS,
    XLIMIT_MAX_INLINE_UNIFORM_TOTAL_BYTES,
    XLIMIT_MAX_PER_SET_DESCRIPTORS,
    XLIMIT_MAX_MEMORY_ALLOCATION_BYTES,
    XLIMIT_MAX_SAMPLER_LOD_BIAS,
    XLIMIT_SUB_TEXEL_PRECISION_BITS,
    XLIMIT_MAX_LAYOUT_DYNAMIC_BUFFERS_TOTAL,
    XLIMIT_COMPUTE_UNIT_COUNT,
    XLIMIT_SIMD_WIDTH,
    XLIMIT_SHARED_MEMORY_BANKS,
    XLIMIT_LAST_LEVEL_CACHE_BYTES,
    XLIMIT_MAX_RESIDENT_THREADS,
    XLIMIT_MAX_LINEAR_DISPATCH_WORKGROUPS,
    XLIMIT_MAX_LINEAR_MESH_DISPATCH_WORKGROUPS,
    XLIMIT_MAX_DESCRIPTOR_HEAP_ENTRIES,
    XLIMIT_ARRAY_LAYOUT_INT2,
    XLIMIT_ARRAY_LAYOUT_UINT2,
    XLIMIT_ARRAY_LAYOUT_FLOAT4_E2M1,
    XLIMIT_ARRAY_LAYOUT_INT4,
    XLIMIT_ARRAY_LAYOUT_UINT4,
    XLIMIT_ARRAY_LAYOUT_FLOAT8_E5M2,
    XLIMIT_ARRAY_LAYOUT_FLOAT8_E4M3,
    XLIMIT_ARRAY_LAYOUT_INT8,
    XLIMIT_ARRAY_LAYOUT_UINT8,
    XLIMIT_ARRAY_LAYOUT_FLOAT16,
    XLIMIT_ARRAY_LAYOUT_BFLOAT16,
    XLIMIT_ARRAY_LAYOUT_INT16,
    XLIMIT_ARRAY_LAYOUT_UINT16,
    XLIMIT_ARRAY_LAYOUT_FLOAT32,
    XLIMIT_ARRAY_LAYOUT_INT32,
    XLIMIT_ARRAY_LAYOUT_UINT32,
    XLIMIT_ARRAY_LAYOUT_FLOAT8_UE8M0,
    XLIMIT_MIN_MAP_OFFSET_ALIGNMENT,
];

/// `downlevel:SHADER_MODEL_*` の段階の鍵の一覧（3 件）。鍵は互いに異なる。
pub const SHADER_MODEL_KEYS: &[FeatureId] = &[
    DOWNLEVEL_SHADER_MODEL_SM2,
    DOWNLEVEL_SHADER_MODEL_SM4,
    DOWNLEVEL_SHADER_MODEL_SM5,
];

/// `cap:` で始まる段階の鍵の一覧（2 件）。鍵は互いに異なる。
pub const LIMIT_CAPABILITY_KEYS: &[FeatureId] = &[HOST_TEXTURE_COPY, SHADER_INDEX_64BIT];

/// 配列の配置の制約の組で、欄は非公開。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::limit_value::ArrayLayoutConstraint;
/// use std::num::NonZeroU64;
/// let _ = ArrayLayoutConstraint {
///     min_rank: 0,
///     max_rank: 1,
///     extent_multiple: NonZeroU64::MIN,
///     stride_multiple: NonZeroU64::MIN,
///     offset_multiple: NonZeroU64::MIN,
///     allows_block_scaling: false,
/// };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArrayLayoutConstraint {
    min_rank: u32,
    max_rank: u32,
    extent_multiple: NonZeroU64,
    stride_multiple: NonZeroU64,
    offset_multiple: NonZeroU64,
    allows_block_scaling: bool,
}

impl ArrayLayoutConstraint {
    /// rank の下限を返す。
    #[must_use]
    pub const fn min_rank(&self) -> u32 {
        self.min_rank
    }

    /// rank の上限を返す。
    #[must_use]
    pub const fn max_rank(&self) -> u32 {
        self.max_rank
    }

    /// extent の倍数を返す。
    #[must_use]
    pub const fn extent_multiple(&self) -> NonZeroU64 {
        self.extent_multiple
    }

    /// stride の倍数を返す。
    #[must_use]
    pub const fn stride_multiple(&self) -> NonZeroU64 {
        self.stride_multiple
    }

    /// offset の倍数を返す。
    #[must_use]
    pub const fn offset_multiple(&self) -> NonZeroU64 {
        self.offset_multiple
    }

    /// block scaling を持てるかを返す。
    #[must_use]
    pub const fn allows_block_scaling(&self) -> bool {
        self.allows_block_scaling
    }
}

/// 組を作る。定数の初期化でだけ呼び、合わない値はビルドを止める。
const fn array_layout_constraint(
    min_rank: u32,
    max_rank: u32,
    extent_multiple: u64,
    stride_multiple: u64,
    offset_multiple: u64,
    allows_block_scaling: bool,
) -> ArrayLayoutConstraint {
    if min_rank > max_rank || max_rank > 16 {
        panic!("array layout constraint: rank range is invalid");
    }
    let (Some(extent_multiple), Some(stride_multiple), Some(offset_multiple)) = (
        NonZeroU64::new(extent_multiple),
        NonZeroU64::new(stride_multiple),
        NonZeroU64::new(offset_multiple),
    ) else {
        panic!("array layout constraint: multiple must not be zero");
    };
    ArrayLayoutConstraint {
        min_rank,
        max_rank,
        extent_multiple,
        stride_multiple,
        offset_multiple,
        allows_block_scaling,
    }
}

const ARRAY_LAYOUT_ROW_A: ArrayLayoutConstraint =
    array_layout_constraint(1, 16, 32, 512, 128, true);
const ARRAY_LAYOUT_ROW_B: ArrayLayoutConstraint =
    array_layout_constraint(1, 16, 32, 256, 128, true);
const ARRAY_LAYOUT_ROW_C: ArrayLayoutConstraint =
    array_layout_constraint(1, 16, 32, 128, 128, true);
const ARRAY_LAYOUT_ROW_D: ArrayLayoutConstraint = array_layout_constraint(0, 16, 1, 1, 1, true);
const ARRAY_LAYOUT_ROW_E: ArrayLayoutConstraint = array_layout_constraint(0, 16, 1, 1, 2, false);
const ARRAY_LAYOUT_ROW_F: ArrayLayoutConstraint = array_layout_constraint(0, 16, 1, 1, 4, false);

/// 背後実装だけが使う。device の問合せの答えではない。
#[doc(hidden)]
pub const __BACKEND_ARRAY_LAYOUT_CONSTRAINTS: &[(ValueKey, ArrayLayoutConstraint)] = &[
    (XLIMIT_ARRAY_LAYOUT_INT2, ARRAY_LAYOUT_ROW_A),
    (XLIMIT_ARRAY_LAYOUT_UINT2, ARRAY_LAYOUT_ROW_A),
    (XLIMIT_ARRAY_LAYOUT_FLOAT4_E2M1, ARRAY_LAYOUT_ROW_B),
    (XLIMIT_ARRAY_LAYOUT_INT4, ARRAY_LAYOUT_ROW_B),
    (XLIMIT_ARRAY_LAYOUT_UINT4, ARRAY_LAYOUT_ROW_B),
    (XLIMIT_ARRAY_LAYOUT_FLOAT8_E5M2, ARRAY_LAYOUT_ROW_C),
    (XLIMIT_ARRAY_LAYOUT_FLOAT8_E4M3, ARRAY_LAYOUT_ROW_C),
    (XLIMIT_ARRAY_LAYOUT_INT8, ARRAY_LAYOUT_ROW_D),
    (XLIMIT_ARRAY_LAYOUT_UINT8, ARRAY_LAYOUT_ROW_D),
    (XLIMIT_ARRAY_LAYOUT_FLOAT16, ARRAY_LAYOUT_ROW_E),
    (XLIMIT_ARRAY_LAYOUT_BFLOAT16, ARRAY_LAYOUT_ROW_E),
    (XLIMIT_ARRAY_LAYOUT_INT16, ARRAY_LAYOUT_ROW_E),
    (XLIMIT_ARRAY_LAYOUT_UINT16, ARRAY_LAYOUT_ROW_E),
    (XLIMIT_ARRAY_LAYOUT_FLOAT32, ARRAY_LAYOUT_ROW_F),
    (XLIMIT_ARRAY_LAYOUT_INT32, ARRAY_LAYOUT_ROW_F),
    (XLIMIT_ARRAY_LAYOUT_UINT32, ARRAY_LAYOUT_ROW_F),
];

/// 上限の値。外の crate からは、ワイルドカードの腕の無い `match` は書けない。
///
/// ```
/// use fandhe_silicon_core::limit_value::LimitValue;
/// let values = [
///     LimitValue::Integer(7),
///     LimitValue::Extent { width: 2, height: 3 },
///     LimitValue::Float(0.5),
///     LimitValue::Unlimited,
/// ];
/// let kinds: Vec<u8> = values
///     .iter()
///     .map(|v| match v {
///         LimitValue::Integer(_) => 0,
///         LimitValue::Extent { .. } => 1,
///         LimitValue::Float(_) => 2,
///         LimitValue::Unlimited => 3,
///         _ => 255,
///     })
///     .collect();
/// assert_eq!(kinds, [0, 1, 2, 3]);
/// ```
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::limit_value::LimitValue;
/// fn f(v: LimitValue) -> u8 {
///     match v {
///         LimitValue::Integer(_) => 0,
///         LimitValue::Extent { .. } => 1,
///         LimitValue::Float(_) => 2,
///         LimitValue::Unlimited => 3,
///         LimitValue::ArrayLayout(_) => 4,
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum LimitValue {
    /// 整数の値。
    Integer(u64),
    /// 幅と高さの組。
    Extent {
        /// 幅。
        width: u32,
        /// 高さ。
        height: u32,
    },
    /// 浮動小数の値。
    Float(f32),
    /// 上限が無いことを表す。数の値を持たない。
    Unlimited,
    /// 配列の配置の制約の組。
    ArrayLayout(ArrayLayoutConstraint),
}

/// 上限の問合せの結果。段階・非対応の理由・根拠・値の組で、欄は非公開。
///
/// 値を持つのは `with_value` で作った組だけ。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::capability::CapabilityLevel;
/// use fandhe_silicon_core::limit_value::LimitValueQuery;
/// let _ = LimitValueQuery {
///     level: CapabilityLevel::S0,
///     unsupported_reason: None,
///     evidence: None,
///     value: None,
/// };
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LimitValueQuery {
    level: CapabilityLevel,
    unsupported_reason: Option<UnsupportedReason>,
    evidence: Option<CapabilityEvidence>,
    value: Option<LimitValue>,
}

impl LimitValueQuery {
    /// 値を持つ組を作る。
    ///
    /// # Errors
    ///
    /// 次の順で最初に外れた 1 件を `ContractError::InvalidArgument` で返す。
    /// - 段階が `S0`・`Unsupported`（値を持てない）
    /// - 段階が `S3`〜`S6` で根拠が無い
    /// - 値が有限でない `Float`
    ///
    /// ```
    /// use fandhe_silicon_core::capability::{CapabilityEvidence, CapabilityLevel};
    /// use fandhe_silicon_core::limit_value::{LimitValue, LimitValueQuery};
    /// let q = LimitValueQuery::with_value(
    ///     CapabilityLevel::S2,
    ///     Some(CapabilityEvidence::RuntimeApi),
    ///     LimitValue::Integer(32),
    /// )
    /// .unwrap();
    /// assert_eq!(q.level(), CapabilityLevel::S2);
    /// assert_eq!(q.unsupported_reason(), None);
    /// assert_eq!(q.evidence(), Some(CapabilityEvidence::RuntimeApi));
    /// assert_eq!(q.value(), Some(LimitValue::Integer(32)));
    /// ```
    ///
    /// ```
    /// use fandhe_silicon_core::capability::CapabilityLevel;
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::limit_value::{LimitValue, LimitValueQuery};
    /// let r = LimitValueQuery::with_value(CapabilityLevel::S0, None, LimitValue::Integer(1));
    /// assert!(matches!(r, Err(ContractError::InvalidArgument(_))));
    /// ```
    pub fn with_value(
        level: CapabilityLevel,
        evidence: Option<CapabilityEvidence>,
        value: LimitValue,
    ) -> Result<Self, ContractError> {
        let needs_evidence = match level {
            CapabilityLevel::S0 | CapabilityLevel::Unsupported => {
                return Err(ContractError::InvalidArgument(format!(
                    "limit value: level {level:?} must not carry a value"
                )));
            }
            CapabilityLevel::S1 | CapabilityLevel::S2 => false,
            CapabilityLevel::S3
            | CapabilityLevel::S4
            | CapabilityLevel::S5
            | CapabilityLevel::S6 => true,
        };
        if needs_evidence && evidence.is_none() {
            return Err(ContractError::InvalidArgument(format!(
                "limit value: level {level:?} requires evidence"
            )));
        }
        if let LimitValue::Float(v) = value
            && !v.is_finite()
        {
            return Err(ContractError::InvalidArgument(format!(
                "limit value: float {v} is not finite"
            )));
        }
        Ok(Self {
            level,
            unsupported_reason: None,
            evidence,
            value: Some(value),
        })
    }

    /// 非対応の組を作る。段階は `Unsupported`、値は持たない。
    #[must_use]
    pub const fn unsupported(
        reason: UnsupportedReason,
        evidence: Option<CapabilityEvidence>,
    ) -> Self {
        Self {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(reason),
            evidence,
            value: None,
        }
    }

    /// 値の取得に失敗した組を作る。段階は `S0`、ほかの 3 つは持たない。
    #[must_use]
    pub const fn capture_failed() -> Self {
        Self {
            level: CapabilityLevel::S0,
            unsupported_reason: None,
            evidence: None,
            value: None,
        }
    }

    /// 能力の段階を返す。
    #[must_use]
    pub const fn level(&self) -> CapabilityLevel {
        self.level
    }

    /// 非対応の理由を返す。
    #[must_use]
    pub const fn unsupported_reason(&self) -> Option<UnsupportedReason> {
        self.unsupported_reason
    }

    /// 判定の根拠を返す。
    #[must_use]
    pub const fn evidence(&self) -> Option<CapabilityEvidence> {
        self.evidence
    }

    /// 上限の値を返す。
    #[must_use]
    pub const fn value(&self) -> Option<LimitValue> {
        self.value
    }

    /// 段階・理由・根拠の 3 欄を `CapabilityQuery` で返す。
    #[must_use]
    pub const fn query(&self) -> CapabilityQuery {
        CapabilityQuery {
            level: self.level,
            unsupported_reason: self.unsupported_reason,
            evidence: self.evidence,
        }
    }
}

/// 一覧に無い鍵に返す組。段階は `Unsupported`、理由は `UnknownFeature`、根拠と値は無し。
pub const UNLISTED_LIMIT_VALUE_QUERY: LimitValueQuery =
    LimitValueQuery::unsupported(UnsupportedReason::UnknownFeature, None);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability_extension_key::CAPABILITY_EXTENSION_KEYS;
    use crate::capability_table::UNLISTED_FEATURE_QUERY;
    use crate::downlevel_key::DOWNLEVEL_QUERY_KEYS;
    use crate::feature_key::FEATURE_QUERY_KEYS;
    use crate::limit_key::LIMIT_QUERY_KEYS;
    use crate::value_key::LIMIT_VALUE_KEYS;

    fn distinct(keys: &[&str]) -> bool {
        keys.iter().enumerate().all(|(i, k)| !keys[..i].contains(k))
    }

    fn feature_strs(keys: &[FeatureId]) -> Vec<&'static str> {
        keys.iter().map(|k| k.0).collect()
    }

    #[test]
    fn key_lists_are_distinct_and_disjoint() {
        let xlimit: Vec<&str> = XLIMIT_VALUE_KEYS.iter().map(|k| k.0).collect();
        let shader_model = feature_strs(SHADER_MODEL_KEYS);
        let capability = feature_strs(LIMIT_CAPABILITY_KEYS);
        assert!(distinct(&xlimit));
        assert!(distinct(&shader_model));
        assert!(distinct(&capability));
        for k in &xlimit {
            assert!(LIMIT_VALUE_KEYS.iter().all(|v| v.0 != *k), "{k}");
        }
        let existing: Vec<&str> = [
            LIMIT_QUERY_KEYS,
            DOWNLEVEL_QUERY_KEYS,
            FEATURE_QUERY_KEYS,
            CAPABILITY_EXTENSION_KEYS,
        ]
        .iter()
        .flat_map(|list| list.iter().map(|k| k.0))
        .collect();
        for k in shader_model.iter().chain(capability.iter()) {
            assert!(!existing.contains(k), "{k}");
        }
    }

    fn name_ok(name: &str, first: fn(char) -> bool, rest: fn(char) -> bool) -> bool {
        let mut chars = name.chars();
        chars.next().is_some_and(first) && chars.all(rest)
    }

    #[test]
    fn key_names_follow_the_naming_rules() {
        for k in XLIMIT_VALUE_KEYS {
            let name = k.0.strip_prefix("xlimit:").expect("xlimit prefix");
            assert!(
                name_ok(
                    name,
                    |c| c.is_ascii_lowercase(),
                    |c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'
                ),
                "{}",
                k.0
            );
        }
        let groups: [(&[FeatureId], &str); 2] = [
            (SHADER_MODEL_KEYS, "downlevel:"),
            (LIMIT_CAPABILITY_KEYS, "cap:"),
        ];
        for (keys, prefix) in groups {
            for k in keys {
                let name = k.0.strip_prefix(prefix).expect("prefix");
                assert!(
                    name_ok(
                        name,
                        |c| c.is_ascii_uppercase(),
                        |c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'
                    ),
                    "{}",
                    k.0
                );
            }
        }
    }

    #[test]
    fn limit_value_is_partial_eq_only() {
        let a = LimitValue::Float(f32::NAN);
        let b = a;
        assert_ne!(a, b);
        assert_ne!(LimitValue::Unlimited, LimitValue::Integer(0));
        assert_ne!(LimitValue::Unlimited, LimitValue::Integer(u64::MAX));
    }

    #[test]
    fn capture_failed_is_s0_without_parts() {
        let q = LimitValueQuery::capture_failed();
        assert_eq!(q.level(), CapabilityLevel::S0);
        assert_eq!(q.unsupported_reason(), None);
        assert_eq!(q.evidence(), None);
        assert_eq!(q.value(), None);
    }

    #[test]
    fn unlisted_limit_value_query_matches_unlisted_feature_query() {
        assert_eq!(UNLISTED_LIMIT_VALUE_QUERY.query(), UNLISTED_FEATURE_QUERY);
    }

    const EVIDENCE: Option<CapabilityEvidence> = Some(CapabilityEvidence::RuntimeApi);

    #[test]
    fn with_value_rejects_levels_that_cannot_carry_a_value() {
        for level in [CapabilityLevel::S0, CapabilityLevel::Unsupported] {
            let r = LimitValueQuery::with_value(level, EVIDENCE, LimitValue::Integer(1));
            assert!(
                matches!(r, Err(ContractError::InvalidArgument(_))),
                "{level:?}"
            );
        }
    }

    #[test]
    fn with_value_requires_evidence_from_s3_to_s6() {
        for level in [
            CapabilityLevel::S3,
            CapabilityLevel::S4,
            CapabilityLevel::S5,
            CapabilityLevel::S6,
        ] {
            let r = LimitValueQuery::with_value(level, None, LimitValue::Integer(1));
            assert!(
                matches!(r, Err(ContractError::InvalidArgument(_))),
                "{level:?}"
            );
            let q = LimitValueQuery::with_value(level, EVIDENCE, LimitValue::Integer(1)).unwrap();
            assert_eq!(q.evidence(), EVIDENCE);
        }
    }

    #[test]
    fn with_value_accepts_s1_s2_without_evidence() {
        for level in [CapabilityLevel::S1, CapabilityLevel::S2] {
            for value in [
                LimitValue::Integer(0),
                LimitValue::Integer(u64::MAX),
                LimitValue::Extent {
                    width: 0,
                    height: 0,
                },
                LimitValue::Float(-1.5),
                LimitValue::Unlimited,
            ] {
                let q = LimitValueQuery::with_value(level, None, value).unwrap();
                assert_eq!(q.level(), level);
                assert_eq!(q.evidence(), None);
                assert_eq!(q.unsupported_reason(), None);
                assert_eq!(q.value(), Some(value));
            }
        }
    }

    #[test]
    fn with_value_rejects_non_finite_floats() {
        for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let r =
                LimitValueQuery::with_value(CapabilityLevel::S2, EVIDENCE, LimitValue::Float(v));
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{v}");
        }
    }

    #[test]
    fn with_value_reports_the_first_failed_check() {
        let nan = LimitValue::Float(f32::NAN);
        let msg = |r: Result<LimitValueQuery, ContractError>| match r {
            Err(ContractError::InvalidArgument(m)) => m,
            other => panic!("unexpected: {other:?}"),
        };
        // 段階の検査が根拠・値の検査より先
        let m = msg(LimitValueQuery::with_value(CapabilityLevel::S0, None, nan));
        assert!(m.contains("must not carry a value"), "{m}");
        // 根拠の検査が値の検査より先
        let m = msg(LimitValueQuery::with_value(CapabilityLevel::S3, None, nan));
        assert!(m.contains("requires evidence"), "{m}");
        let m = msg(LimitValueQuery::with_value(
            CapabilityLevel::S3,
            EVIDENCE,
            nan,
        ));
        assert!(m.contains("not finite"), "{m}");
    }
}
