//! 能力の拡張の鍵の定数と一覧（TASK-2496）。
//!
//! 鍵は静的な定数（`FeatureId`）で、能力問合せの口（`capability` モジュール）へ渡して使う。
//! 鍵があることは、その機能を使えることを意味しない。値は問合せの結果で決まる。

use crate::capability::FeatureId;
use crate::out_of_bounds_access::{
    OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED, OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO,
    OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING, OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO,
    OUT_OF_BOUNDS_ACCESS_PER_PIPELINE,
};
use crate::texture_extension_key::{
    SAMPLER_EXTENDED_CUBIC_FILTER, SAMPLER_EXTENDED_CUSTOM_BORDER_COLOR, SAMPLER_EXTENDED_LOD_BIAS,
    SAMPLER_EXTENDED_MIRROR_CLAMP_TO_EDGE, SAMPLER_EXTENDED_REDUCTION_MIN_MAX,
    SAMPLER_EXTENDED_VIEW_MIN_LOD, TEXTURE_MEMORY_COMPRESSION_CONTROL,
    TEXTURE_MEMORY_COMPRESSION_LOSSY, TEXTURE_MEMORY_COMPRESSION_TILING,
    TEXTURE_MEMORY_COMPRESSION_UNIVERSAL,
};

/// 基本の subgroup 演算の集合を使えるかを問う鍵。
pub const FEATURE_SUBGROUP_BASIC: FeatureId = FeatureId("feature:SUBGROUP.BASIC");

/// 投票の subgroup 演算の集合を使えるかを問う鍵。
pub const FEATURE_SUBGROUP_VOTE: FeatureId = FeatureId("feature:SUBGROUP.VOTE");

/// 算術の subgroup 演算の集合を使えるかを問う鍵。
pub const FEATURE_SUBGROUP_ARITHMETIC: FeatureId = FeatureId("feature:SUBGROUP.ARITHMETIC");

/// ballot の subgroup 演算の集合を使えるかを問う鍵。
pub const FEATURE_SUBGROUP_BALLOT: FeatureId = FeatureId("feature:SUBGROUP.BALLOT");

/// shuffle の subgroup 演算の集合を使えるかを問う鍵。
pub const FEATURE_SUBGROUP_SHUFFLE: FeatureId = FeatureId("feature:SUBGROUP.SHUFFLE");

/// 相対の shuffle の subgroup 演算の集合を使えるかを問う鍵。
pub const FEATURE_SUBGROUP_SHUFFLE_RELATIVE: FeatureId =
    FeatureId("feature:SUBGROUP.SHUFFLE_RELATIVE");

/// fragment と compute での quad の subgroup 演算の集合を使えるかを問う鍵。
pub const FEATURE_SUBGROUP_QUAD_FRAGMENT_COMPUTE: FeatureId =
    FeatureId("feature:SUBGROUP.QUAD_FRAGMENT_COMPUTE");

/// quad 内の投票の集約（ballot）を使えるかを問う鍵。
pub const SUBGROUP_QUAD_BALLOT: FeatureId = FeatureId("cap:SUBGROUP_QUAD_BALLOT");

/// quad 内の縮約を使えるかを問う鍵。
pub const SUBGROUP_QUAD_REDUCTION: FeatureId = FeatureId("cap:SUBGROUP_QUAD_REDUCTION");

/// quad 内の投票を使えるかを問う鍵。
pub const SUBGROUP_QUAD_VOTE: FeatureId = FeatureId("cap:SUBGROUP_QUAD_VOTE");

/// subgroup 内の回転を使えるかを問う鍵。
pub const SUBGROUP_EXTENDED_OPERATIONS_ROTATE: FeatureId =
    FeatureId("cap:SUBGROUP_EXTENDED_OPERATIONS_ROTATE");

/// クラスタ単位の subgroup 内の回転を使えるかを問う鍵。
pub const SUBGROUP_EXTENDED_OPERATIONS_CLUSTERED_ROTATE: FeatureId =
    FeatureId("cap:SUBGROUP_EXTENDED_OPERATIONS_CLUSTERED_ROTATE");

/// 値を埋めながらの subgroup 内のシフトを使えるかを問う鍵。
pub const SUBGROUP_EXTENDED_OPERATIONS_SHIFT_FILL: FeatureId =
    FeatureId("cap:SUBGROUP_EXTENDED_OPERATIONS_SHIFT_FILL");

/// クラスタ単位の subgroup 演算を使えるかを問う鍵。
pub const SUBGROUP_EXTENDED_OPERATIONS_CLUSTERED: FeatureId =
    FeatureId("cap:SUBGROUP_EXTENDED_OPERATIONS_CLUSTERED");

/// 分割単位の subgroup 演算を使えるかを問う鍵。
pub const SUBGROUP_EXTENDED_OPERATIONS_PARTITIONED: FeatureId =
    FeatureId("cap:SUBGROUP_EXTENDED_OPERATIONS_PARTITIONED");

/// subgroup 演算で拡張した値の型を使えるかを問う鍵。
pub const SUBGROUP_EXTENDED_TYPES: FeatureId = FeatureId("cap:SUBGROUP_EXTENDED_TYPES");

/// subgroup の再収束の保証を使えるかを問う鍵。
pub const SUBGROUP_RECONVERGENCE: FeatureId = FeatureId("cap:SUBGROUP_RECONVERGENCE");

/// 協調行列の形の組を使えるかを問う鍵。
pub const COOPERATIVE_MATRIX_SHAPES: FeatureId = FeatureId("cap:COOPERATIVE_MATRIX_SHAPES");

/// 協調行列の拡張した演算を使えるかを問う鍵。
pub const COOPERATIVE_MATRIX_EXTENDED: FeatureId = FeatureId("cap:COOPERATIVE_MATRIX_EXTENDED");

/// 協調ベクトルを使えるかを問う鍵。
pub const COOPERATIVE_VECTOR: FeatureId = FeatureId("cap:COOPERATIVE_VECTOR");

/// シェーダー内の線形代数の演算を使えるかを問う鍵。
pub const SHADER_LINEAR_ALGEBRA: FeatureId = FeatureId("cap:SHADER_LINEAR_ALGEBRA");

/// シェーダー内の 2 次元の行列積を使えるかを問う鍵。
pub const SHADER_MATMUL_2D: FeatureId = FeatureId("cap:SHADER_MATMUL_2D");

/// シェーダー内の畳み込みを使えるかを問う鍵。
pub const SHADER_CONVOLUTION_REDUCE_CONVOLUTION: FeatureId =
    FeatureId("cap:SHADER_CONVOLUTION_REDUCE_CONVOLUTION");

/// シェーダー内の行方向の縮約を使えるかを問う鍵。
pub const SHADER_CONVOLUTION_REDUCE_ROW_REDUCTION: FeatureId =
    FeatureId("cap:SHADER_CONVOLUTION_REDUCE_ROW_REDUCTION");

/// シェーダー内の列方向の縮約を使えるかを問う鍵。
pub const SHADER_CONVOLUTION_REDUCE_COLUMN_REDUCTION: FeatureId =
    FeatureId("cap:SHADER_CONVOLUTION_REDUCE_COLUMN_REDUCTION");

/// シェーダー内の協調配列を使えるかを問う鍵。
pub const SHADER_CONVOLUTION_REDUCE_COOPERATIVE_ARRAY: FeatureId =
    FeatureId("cap:SHADER_CONVOLUTION_REDUCE_COOPERATIVE_ARRAY");

/// 行列演算の加速を使えるかを問う鍵。
pub const MATRIX_ACCELERATION: FeatureId = FeatureId("cap:MATRIX_ACCELERATION");

/// 行列積の命令を使えるかを問う鍵。
pub const MATRIX_MULTIPLY_INSTRUCTIONS: FeatureId = FeatureId("cap:MATRIX_MULTIPLY_INSTRUCTIONS");

/// 16 ビット浮動小数点の格納を使えるかを問う鍵。
pub const F16_STORAGE: FeatureId = FeatureId("cap:F16_STORAGE");

/// シェーダー内の 8 ビット整数を使えるかを問う鍵。
pub const SHADER_INT8: FeatureId = FeatureId("cap:SHADER_INT8");

/// シェーダー内の bfloat16 を使えるかを問う鍵。
pub const SHADER_BF16: FeatureId = FeatureId("cap:SHADER_BF16");

/// シェーダー内の TF32 を使えるかを問う鍵。
pub const SHADER_TF32: FeatureId = FeatureId("cap:SHADER_TF32");

/// シェーダー内の 8 ビット浮動小数点を使えるかを問う鍵。
pub const SHADER_FP8: FeatureId = FeatureId("cap:SHADER_FP8");

/// シェーダー内のブロック単位でスケールする浮動小数点を使えるかを問う鍵。
pub const SHADER_BLOCK_SCALED_FLOAT: FeatureId = FeatureId("cap:SHADER_BLOCK_SCALED_FLOAT");

/// シェーダー内の整数の内積を使えるかを問う鍵。
pub const SHADER_INTEGER_DOT_PRODUCT: FeatureId = FeatureId("cap:SHADER_INTEGER_DOT_PRODUCT");

/// シェーダー内の長いベクトルを使えるかを問う鍵。
pub const SHADER_LONG_VECTOR: FeatureId = FeatureId("cap:SHADER_LONG_VECTOR");

/// workgroup メモリへの浮動小数点の atomic 加算を使えるかを問う鍵。
pub const FLOAT_ATOMIC_ADD_WORKGROUP_IMAGE_WORKGROUP: FeatureId =
    FeatureId("cap:FLOAT_ATOMIC_ADD_WORKGROUP_IMAGE_WORKGROUP");

/// 画像への浮動小数点の atomic 加算を使えるかを問う鍵。
pub const FLOAT_ATOMIC_ADD_WORKGROUP_IMAGE_IMAGE: FeatureId =
    FeatureId("cap:FLOAT_ATOMIC_ADD_WORKGROUP_IMAGE_IMAGE");

/// 32 ビット浮動小数点の atomic の最小・最大を使えるかを問う鍵。
pub const FLOAT_ATOMIC_EXTENDED_F32_MIN_MAX: FeatureId =
    FeatureId("cap:FLOAT_ATOMIC_EXTENDED_F32_MIN_MAX");

/// 32 ビット浮動小数点の atomic の比較交換を使えるかを問う鍵。
pub const FLOAT_ATOMIC_EXTENDED_F32_COMPARE_EXCHANGE: FeatureId =
    FeatureId("cap:FLOAT_ATOMIC_EXTENDED_F32_COMPARE_EXCHANGE");

/// 16 ビット浮動小数点の atomic を使えるかを問う鍵。
pub const FLOAT_ATOMIC_EXTENDED_F16: FeatureId = FeatureId("cap:FLOAT_ATOMIC_EXTENDED_F16");

/// 16 ビット浮動小数点のベクトルの atomic を使えるかを問う鍵。
pub const FLOAT_ATOMIC_EXTENDED_F16_VECTOR: FeatureId =
    FeatureId("cap:FLOAT_ATOMIC_EXTENDED_F16_VECTOR");

/// 128 ビット整数の atomic を使えるかを問う鍵。
pub const WIDE_ATOMIC_INT128: FeatureId = FeatureId("cap:WIDE_ATOMIC_INT128");

/// 浮動小数点のベクトルの atomic 加算を使えるかを問う鍵。
pub const WIDE_ATOMIC_FLOAT_VECTOR_ADD: FeatureId = FeatureId("cap:WIDE_ATOMIC_FLOAT_VECTOR_ADD");

/// 疎な画像への 64 ビット整数の atomic を使えるかを問う鍵。
pub const SPARSE_IMAGE_ATOMIC_INT64: FeatureId = FeatureId("cap:SPARSE_IMAGE_ATOMIC_INT64");

/// 疎な画像への 32 ビット浮動小数点の atomic を使えるかを問う鍵。
pub const SPARSE_IMAGE_ATOMIC_FLOAT32: FeatureId = FeatureId("cap:SPARSE_IMAGE_ATOMIC_FLOAT32");

/// 描画先の現在の値の読み出しを使えるかを問う鍵。
pub const FRAMEBUFFER_FETCH: FeatureId = FeatureId("cap:FRAMEBUFFER_FETCH");

/// 領域ごとの可変レートのシェーディングを使えるかを問う鍵。
pub const VARIABLE_RATE_SHADING_REGION_MAP: FeatureId =
    FeatureId("cap:VARIABLE_RATE_SHADING_REGION_MAP");

/// 描画ごとの可変レートのシェーディングを使えるかを問う鍵。
pub const VARIABLE_RATE_SHADING_PER_DRAW: FeatureId =
    FeatureId("cap:VARIABLE_RATE_SHADING_PER_DRAW");

/// プリミティブごとの可変レートのシェーディングを使えるかを問う鍵。
pub const VARIABLE_RATE_SHADING_PER_PRIMITIVE: FeatureId =
    FeatureId("cap:VARIABLE_RATE_SHADING_PER_PRIMITIVE");

/// レート画像による可変レートのシェーディングを使えるかを問う鍵。
pub const VARIABLE_RATE_SHADING_RATE_IMAGE: FeatureId =
    FeatureId("cap:VARIABLE_RATE_SHADING_RATE_IMAGE");

/// 密度マップによる可変レートのシェーディングを使えるかを問う鍵。
pub const VARIABLE_RATE_SHADING_DENSITY_MAP: FeatureId =
    FeatureId("cap:VARIABLE_RATE_SHADING_DENSITY_MAP");

/// シェーダー内の順序つきのラスタライズを使えるかを問う鍵。
pub const RASTER_ORDER_SHADER_ORDERED: FeatureId = FeatureId("cap:RASTER_ORDER_SHADER_ORDERED");

/// アタッチメントへの順序つきのアクセスを使えるかを問う鍵。
pub const RASTER_ORDER_ATTACHMENT_ACCESS: FeatureId =
    FeatureId("cap:RASTER_ORDER_ATTACHMENT_ACCESS");

/// シェーダーからの viewport 番号の出力を使えるかを問う鍵。
pub const VIEWPORT_LAYER_OUTPUT_VIEWPORT_INDEX: FeatureId =
    FeatureId("cap:VIEWPORT_LAYER_OUTPUT_VIEWPORT_INDEX");

/// シェーダーからの layer 番号の出力を使えるかを問う鍵。
pub const VIEWPORT_LAYER_OUTPUT_LAYER_INDEX: FeatureId =
    FeatureId("cap:VIEWPORT_LAYER_OUTPUT_LAYER_INDEX");

/// 深度の範囲の検査を使えるかを問う鍵。
pub const DEPTH_CONTROL_EXTENDED_BOUNDS_TEST: FeatureId =
    FeatureId("cap:DEPTH_CONTROL_EXTENDED_BOUNDS_TEST");

/// 深度の 0〜1 への固定を使えるかを問う鍵。
pub const DEPTH_CONTROL_EXTENDED_CLAMP_ZERO_ONE: FeatureId =
    FeatureId("cap:DEPTH_CONTROL_EXTENDED_CLAMP_ZERO_ONE");

/// 深度の bias の表現の指定を使えるかを問う鍵。
pub const DEPTH_CONTROL_EXTENDED_BIAS_REPRESENTATION: FeatureId =
    FeatureId("cap:DEPTH_CONTROL_EXTENDED_BIAS_REPRESENTATION");

/// 深度の固定の範囲の指定を使えるかを問う鍵。
pub const DEPTH_CONTROL_EXTENDED_CLAMP_RANGE: FeatureId =
    FeatureId("cap:DEPTH_CONTROL_EXTENDED_CLAMP_RANGE");

/// 範囲に制限のない深度を使えるかを問う鍵。
pub const DEPTH_CONTROL_EXTENDED_UNRESTRICTED_RANGE: FeatureId =
    FeatureId("cap:DEPTH_CONTROL_EXTENDED_UNRESTRICTED_RANGE");

/// 深度のクリップの有効・無効の指定を使えるかを問う鍵。
pub const DEPTH_CONTROL_EXTENDED_CLIP_ENABLE: FeatureId =
    FeatureId("cap:DEPTH_CONTROL_EXTENDED_CLIP_ENABLE");

/// −1〜1 の深度のクリップ範囲を使えるかを問う鍵。
pub const DEPTH_CONTROL_EXTENDED_CLIP_NEGATIVE_ONE_TO_ONE: FeatureId =
    FeatureId("cap:DEPTH_CONTROL_EXTENDED_CLIP_NEGATIVE_ONE_TO_ONE");

/// 標本の位置の指定を使えるかを問う鍵。
pub const SAMPLE_LOCATIONS_COVERAGE_PROGRAMMABLE_LOCATIONS: FeatureId =
    FeatureId("cap:SAMPLE_LOCATIONS_COVERAGE_PROGRAMMABLE_LOCATIONS");

/// 深度検査の後のカバレッジの取得を使えるかを問う鍵。
pub const SAMPLE_LOCATIONS_COVERAGE_POST_DEPTH_COVERAGE: FeatureId =
    FeatureId("cap:SAMPLE_LOCATIONS_COVERAGE_POST_DEPTH_COVERAGE");

/// 色の出力先のアタッチメントの対応づけを使えるかを問う鍵。
pub const COLOR_OUTPUT_CONTROL_ATTACHMENT_MAPPING: FeatureId =
    FeatureId("cap:COLOR_OUTPUT_CONTROL_ATTACHMENT_MAPPING");

/// 色の書き込みの有効・無効の動的な指定を使えるかを問う鍵。
pub const COLOR_OUTPUT_CONTROL_DYNAMIC_WRITE_ENABLE: FeatureId =
    FeatureId("cap:COLOR_OUTPUT_CONTROL_DYNAMIC_WRITE_ENABLE");

/// 使わないアタッチメントの扱いの指定を使えるかを問う鍵。
pub const COLOR_OUTPUT_CONTROL_UNUSED_ATTACHMENTS: FeatureId =
    FeatureId("cap:COLOR_OUTPUT_CONTROL_UNUSED_ATTACHMENTS");

/// 高度なブレンドを使えるかを問う鍵。
pub const COLOR_OUTPUT_CONTROL_ADVANCED_BLEND: FeatureId =
    FeatureId("cap:COLOR_OUTPUT_CONTROL_ADVANCED_BLEND");

/// 読み込み・書き戻しをしない指定を使えるかを問う鍵。
pub const COLOR_OUTPUT_CONTROL_LOAD_STORE_NONE: FeatureId =
    FeatureId("cap:COLOR_OUTPUT_CONTROL_LOAD_STORE_NONE");

/// 書き戻しの遅延を使えるかを問う鍵。
pub const COLOR_OUTPUT_CONTROL_DEFERRED_STORE: FeatureId =
    FeatureId("cap:COLOR_OUTPUT_CONTROL_DEFERRED_STORE");

/// 複数のプレーンを持つ形式の拡張を使えるかを問う鍵。
pub const MULTI_PLANAR_FORMATS_EXTENDED: FeatureId = FeatureId("cap:MULTI_PLANAR_FORMATS_EXTENDED");

/// 1 つの slot に配列を束縛することを使えるかを問う鍵。
pub const BINDING_EXTENDED_ARRAY_IN_SLOT: FeatureId =
    FeatureId("cap:BINDING_EXTENDED_ARRAY_IN_SLOT");

/// 動的な大きさの束縛の表を使えるかを問う鍵。
pub const BINDING_EXTENDED_DYNAMIC_TABLE: FeatureId =
    FeatureId("cap:BINDING_EXTENDED_DYNAMIC_TABLE");

/// バッファで裏づけた束縛を使えるかを問う鍵。
pub const BINDING_EXTENDED_BUFFER_BACKED: FeatureId =
    FeatureId("cap:BINDING_EXTENDED_BUFFER_BACKED");

/// ヒープの添字による束縛の参照を使えるかを問う鍵。
pub const BINDING_EXTENDED_HEAP_INDEX: FeatureId = FeatureId("cap:BINDING_EXTENDED_HEAP_INDEX");

/// 種類を後で決める束縛を使えるかを問う鍵。
pub const BINDING_EXTENDED_MUTABLE_TYPE: FeatureId = FeatureId("cap:BINDING_EXTENDED_MUTABLE_TYPE");

/// 記録中の束縛の直接の更新を使えるかを問う鍵。
pub const BINDING_EXTENDED_PUSH_UPDATE: FeatureId = FeatureId("cap:BINDING_EXTENDED_PUSH_UPDATE");

/// 束縛へ埋め込む定数を使えるかを問う鍵。
pub const BINDING_EXTENDED_INLINE_CONSTANTS: FeatureId =
    FeatureId("cap:BINDING_EXTENDED_INLINE_CONSTANTS");

/// レイトレーシングのクラスタを使えるかを問う鍵。
pub const RAY_TRACING_ADVANCED_CLUSTERS: FeatureId = FeatureId("cap:RAY_TRACING_ADVANCED_CLUSTERS");

/// レイトレーシングの分割したインスタンスを使えるかを問う鍵。
pub const RAY_TRACING_ADVANCED_PARTITIONED_INSTANCES: FeatureId =
    FeatureId("cap:RAY_TRACING_ADVANCED_PARTITIONED_INSTANCES");

/// レイトレーシングの球の形状を使えるかを問う鍵。
pub const RAY_TRACING_ADVANCED_SPHERES: FeatureId = FeatureId("cap:RAY_TRACING_ADVANCED_SPHERES");

/// レイトレーシングの構造の検証を使えるかを問う鍵。
pub const RAY_TRACING_ADVANCED_VALIDATION: FeatureId =
    FeatureId("cap:RAY_TRACING_ADVANCED_VALIDATION");

/// 浮動小数点の非正規化数の扱いの指定を使えるかを問う鍵。
pub const FLOAT_DENORM_CONTROL: FeatureId = FeatureId("cap:FLOAT_DENORM_CONTROL");

/// デバッグ用のマーカーが届くかを問う鍵。
pub const DEBUG_MARKER_DELIVERY: FeatureId = FeatureId("cap:DEBUG_MARKER_DELIVERY");

/// ほかの API とのメモリ・同期の受け渡しを使えるかを問う鍵。
pub const EXTERNAL_INTEROP: FeatureId = FeatureId("cap:EXTERNAL_INTEROP");

/// `Device::create_queue` で queue を追加できるかを問う鍵。
pub const MULTI_QUEUE: FeatureId = FeatureId("cap:MULTI_QUEUE");

/// OS が持つ計算のカーネルの集まりを使えるかを問う鍵。
///
/// Metal では Metal Performance Shaders（MPS）を指す。
/// 鍵があることは、その集まりを呼ぶ口があることを意味しない。
pub const SYSTEM_KERNEL_LIBRARY: FeatureId = FeatureId("cap:SYSTEM_KERNEL_LIBRARY");

/// subgroup 演算の集合の鍵の一覧（長さ 7・宣言の順）。
pub const SUBGROUP_SET_KEYS: &[FeatureId] = &[
    FEATURE_SUBGROUP_BASIC,
    FEATURE_SUBGROUP_VOTE,
    FEATURE_SUBGROUP_ARITHMETIC,
    FEATURE_SUBGROUP_BALLOT,
    FEATURE_SUBGROUP_SHUFFLE,
    FEATURE_SUBGROUP_SHUFFLE_RELATIVE,
    FEATURE_SUBGROUP_QUAD_FRAGMENT_COMPUTE,
];

/// `cap:` の拡張の能力の鍵の一覧（長さ 96・宣言の順）。
///
/// ```
/// use fandhe_silicon_core::capability_extension_key::{
///     CAPABILITY_ENTRY_KEYS, CAPABILITY_EXTENSION_KEYS, SUBGROUP_SET_KEYS,
/// };
///
/// assert_eq!(SUBGROUP_SET_KEYS.len(), 7);
/// assert_eq!(SUBGROUP_SET_KEYS[0].0, "feature:SUBGROUP.BASIC");
/// assert_eq!(CAPABILITY_EXTENSION_KEYS.len(), 96);
/// assert_eq!(CAPABILITY_EXTENSION_KEYS[0].0, "cap:SUBGROUP_QUAD_BALLOT");
/// assert_eq!(CAPABILITY_ENTRY_KEYS.len(), 14);
/// assert_eq!(CAPABILITY_ENTRY_KEYS[0].0, "cap:SUBGROUP_EXTENDED_TYPES");
/// ```
pub const CAPABILITY_EXTENSION_KEYS: &[FeatureId] = &[
    SUBGROUP_QUAD_BALLOT,
    SUBGROUP_QUAD_REDUCTION,
    SUBGROUP_QUAD_VOTE,
    SUBGROUP_EXTENDED_OPERATIONS_ROTATE,
    SUBGROUP_EXTENDED_OPERATIONS_CLUSTERED_ROTATE,
    SUBGROUP_EXTENDED_OPERATIONS_SHIFT_FILL,
    SUBGROUP_EXTENDED_OPERATIONS_CLUSTERED,
    SUBGROUP_EXTENDED_OPERATIONS_PARTITIONED,
    SUBGROUP_EXTENDED_TYPES,
    SUBGROUP_RECONVERGENCE,
    COOPERATIVE_MATRIX_SHAPES,
    COOPERATIVE_MATRIX_EXTENDED,
    COOPERATIVE_VECTOR,
    SHADER_LINEAR_ALGEBRA,
    SHADER_MATMUL_2D,
    SHADER_CONVOLUTION_REDUCE_CONVOLUTION,
    SHADER_CONVOLUTION_REDUCE_ROW_REDUCTION,
    SHADER_CONVOLUTION_REDUCE_COLUMN_REDUCTION,
    SHADER_CONVOLUTION_REDUCE_COOPERATIVE_ARRAY,
    MATRIX_ACCELERATION,
    MATRIX_MULTIPLY_INSTRUCTIONS,
    F16_STORAGE,
    SHADER_INT8,
    SHADER_BF16,
    SHADER_TF32,
    SHADER_FP8,
    SHADER_BLOCK_SCALED_FLOAT,
    SHADER_INTEGER_DOT_PRODUCT,
    SHADER_LONG_VECTOR,
    FLOAT_ATOMIC_ADD_WORKGROUP_IMAGE_WORKGROUP,
    FLOAT_ATOMIC_ADD_WORKGROUP_IMAGE_IMAGE,
    FLOAT_ATOMIC_EXTENDED_F32_MIN_MAX,
    FLOAT_ATOMIC_EXTENDED_F32_COMPARE_EXCHANGE,
    FLOAT_ATOMIC_EXTENDED_F16,
    FLOAT_ATOMIC_EXTENDED_F16_VECTOR,
    WIDE_ATOMIC_INT128,
    WIDE_ATOMIC_FLOAT_VECTOR_ADD,
    SPARSE_IMAGE_ATOMIC_INT64,
    SPARSE_IMAGE_ATOMIC_FLOAT32,
    FRAMEBUFFER_FETCH,
    VARIABLE_RATE_SHADING_REGION_MAP,
    VARIABLE_RATE_SHADING_PER_DRAW,
    VARIABLE_RATE_SHADING_PER_PRIMITIVE,
    VARIABLE_RATE_SHADING_RATE_IMAGE,
    VARIABLE_RATE_SHADING_DENSITY_MAP,
    RASTER_ORDER_SHADER_ORDERED,
    RASTER_ORDER_ATTACHMENT_ACCESS,
    VIEWPORT_LAYER_OUTPUT_VIEWPORT_INDEX,
    VIEWPORT_LAYER_OUTPUT_LAYER_INDEX,
    DEPTH_CONTROL_EXTENDED_BOUNDS_TEST,
    DEPTH_CONTROL_EXTENDED_CLAMP_ZERO_ONE,
    DEPTH_CONTROL_EXTENDED_BIAS_REPRESENTATION,
    DEPTH_CONTROL_EXTENDED_CLAMP_RANGE,
    DEPTH_CONTROL_EXTENDED_UNRESTRICTED_RANGE,
    DEPTH_CONTROL_EXTENDED_CLIP_ENABLE,
    DEPTH_CONTROL_EXTENDED_CLIP_NEGATIVE_ONE_TO_ONE,
    SAMPLE_LOCATIONS_COVERAGE_PROGRAMMABLE_LOCATIONS,
    SAMPLE_LOCATIONS_COVERAGE_POST_DEPTH_COVERAGE,
    COLOR_OUTPUT_CONTROL_ATTACHMENT_MAPPING,
    COLOR_OUTPUT_CONTROL_DYNAMIC_WRITE_ENABLE,
    COLOR_OUTPUT_CONTROL_UNUSED_ATTACHMENTS,
    COLOR_OUTPUT_CONTROL_ADVANCED_BLEND,
    COLOR_OUTPUT_CONTROL_LOAD_STORE_NONE,
    COLOR_OUTPUT_CONTROL_DEFERRED_STORE,
    SAMPLER_EXTENDED_REDUCTION_MIN_MAX,
    SAMPLER_EXTENDED_LOD_BIAS,
    SAMPLER_EXTENDED_MIRROR_CLAMP_TO_EDGE,
    SAMPLER_EXTENDED_CUSTOM_BORDER_COLOR,
    SAMPLER_EXTENDED_CUBIC_FILTER,
    SAMPLER_EXTENDED_VIEW_MIN_LOD,
    TEXTURE_MEMORY_COMPRESSION_LOSSY,
    TEXTURE_MEMORY_COMPRESSION_UNIVERSAL,
    TEXTURE_MEMORY_COMPRESSION_CONTROL,
    TEXTURE_MEMORY_COMPRESSION_TILING,
    MULTI_PLANAR_FORMATS_EXTENDED,
    BINDING_EXTENDED_ARRAY_IN_SLOT,
    BINDING_EXTENDED_DYNAMIC_TABLE,
    BINDING_EXTENDED_BUFFER_BACKED,
    BINDING_EXTENDED_HEAP_INDEX,
    BINDING_EXTENDED_MUTABLE_TYPE,
    BINDING_EXTENDED_PUSH_UPDATE,
    BINDING_EXTENDED_INLINE_CONSTANTS,
    RAY_TRACING_ADVANCED_CLUSTERS,
    RAY_TRACING_ADVANCED_PARTITIONED_INSTANCES,
    RAY_TRACING_ADVANCED_SPHERES,
    RAY_TRACING_ADVANCED_VALIDATION,
    OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED,
    OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO,
    OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO,
    OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING,
    OUT_OF_BOUNDS_ACCESS_PER_PIPELINE,
    FLOAT_DENORM_CONTROL,
    DEBUG_MARKER_DELIVERY,
    EXTERNAL_INTEROP,
    MULTI_QUEUE,
    SYSTEM_KERNEL_LIBRARY,
];

/// 要素の列を伴いうる鍵の一覧（長さ 14）。`CAPABILITY_EXTENSION_KEYS` の部分列で、順も同じ。
pub const CAPABILITY_ENTRY_KEYS: &[FeatureId] = &[
    SUBGROUP_EXTENDED_TYPES,
    COOPERATIVE_MATRIX_SHAPES,
    COOPERATIVE_MATRIX_EXTENDED,
    COOPERATIVE_VECTOR,
    SHADER_LINEAR_ALGEBRA,
    SHADER_MATMUL_2D,
    MATRIX_MULTIPLY_INSTRUCTIONS,
    SHADER_INT8,
    SHADER_BF16,
    SHADER_TF32,
    SHADER_FP8,
    SHADER_BLOCK_SCALED_FLOAT,
    SHADER_LONG_VECTOR,
    FLOAT_DENORM_CONTROL,
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature_key::FEATURE_QUERY_KEYS;

    fn all_lists() -> [&'static [FeatureId]; 3] {
        [
            SUBGROUP_SET_KEYS,
            CAPABILITY_EXTENSION_KEYS,
            CAPABILITY_ENTRY_KEYS,
        ]
    }

    #[test]
    fn keys_are_unique_and_disjoint_from_feature_query_keys() {
        for list in all_lists() {
            for (i, key) in list.iter().enumerate() {
                assert!(!list[i + 1..].contains(key), "duplicate key: {}", key.0);
            }
        }
        for key in SUBGROUP_SET_KEYS.iter().chain(CAPABILITY_EXTENSION_KEYS) {
            assert!(
                !FEATURE_QUERY_KEYS.contains(key),
                "key overlaps FEATURE_QUERY_KEYS: {}",
                key.0
            );
        }
        for key in SUBGROUP_SET_KEYS {
            assert!(!CAPABILITY_EXTENSION_KEYS.contains(key));
        }
        let mut rest = CAPABILITY_EXTENSION_KEYS.iter();
        for entry in CAPABILITY_ENTRY_KEYS {
            assert!(rest.any(|k| k == entry), "not a subsequence: {}", entry.0);
        }
    }

    #[test]
    fn key_names_are_upper_snake() {
        let named = [
            (SUBGROUP_SET_KEYS, "feature:SUBGROUP."),
            (CAPABILITY_EXTENSION_KEYS, "cap:"),
            (CAPABILITY_ENTRY_KEYS, "cap:"),
        ];
        for (list, prefix) in named {
            for key in list {
                let name = key.0.strip_prefix(prefix).expect("prefix");
                assert!(
                    name.starts_with(|c: char| c.is_ascii_uppercase()),
                    "{}",
                    key.0
                );
                assert!(
                    name.chars()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'),
                    "{}",
                    key.0
                );
            }
        }
    }

    #[test]
    fn list_lengths_match_the_documented_counts() {
        assert_eq!(SUBGROUP_SET_KEYS.len(), 7);
        assert_eq!(CAPABILITY_EXTENSION_KEYS.len(), 96);
        assert_eq!(CAPABILITY_ENTRY_KEYS.len(), 14);
    }

    #[test]
    fn every_declared_constant_is_in_a_list() {
        let src = include_str!("capability_extension_key.rs");
        let body = &src[..src.find("mod tests").expect("tests module")];
        let lists_at = body.find("pub const SUBGROUP_SET_KEYS").expect("lists");
        let (decls, lists) = body.split_at(lists_at);
        let mut count = 0;
        for line in decls.lines() {
            let Some(rest) = line.strip_prefix("pub const ") else {
                continue;
            };
            let Some((name, ty)) = rest.split_once(": ") else {
                continue;
            };
            if !ty.starts_with("FeatureId") {
                continue;
            }
            count += 1;
            assert!(
                lists.contains(&format!("    {name},")),
                "constant not in any list: {name}"
            );
        }
        assert!(count >= 85, "too few constants scanned: {count}");
    }
}
