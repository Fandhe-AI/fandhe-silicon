//! 能力の拡張の鍵の一覧の文字列を別の crate から固定する公開テスト（TASK-2496）。
//!
//! あわせて、行の無い鍵の検査の関数を確かめる。

use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, CapabilityQuery, FeatureId};
use fandhe_silicon_core::capability_extension_check::{
    RowlessCapabilityKey, check_rowless_capability_keys,
};
use fandhe_silicon_core::capability_extension_key::{
    CAPABILITY_ENTRY_KEYS, CAPABILITY_EXTENSION_KEYS, SUBGROUP_SET_KEYS,
};
use fandhe_silicon_core::capability_rule::CapabilityTable;
use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::out_of_bounds_access::{
    OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED, OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO,
    OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING, OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO,
    OUT_OF_BOUNDS_ACCESS_PER_PIPELINE,
};
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_core::texture_extension_key::{
    SAMPLER_EXTENDED_CUBIC_FILTER, SAMPLER_EXTENDED_CUSTOM_BORDER_COLOR, SAMPLER_EXTENDED_LOD_BIAS,
    SAMPLER_EXTENDED_MIRROR_CLAMP_TO_EDGE, SAMPLER_EXTENDED_REDUCTION_MIN_MAX,
    SAMPLER_EXTENDED_VIEW_MIN_LOD, TEXTURE_MEMORY_COMPRESSION_CONTROL,
    TEXTURE_MEMORY_COMPRESSION_LOSSY, TEXTURE_MEMORY_COMPRESSION_TILING,
    TEXTURE_MEMORY_COMPRESSION_UNIVERSAL,
};

const EXPECTED_SUBGROUP_SET: [&str; 7] = [
    "feature:SUBGROUP.BASIC",
    "feature:SUBGROUP.VOTE",
    "feature:SUBGROUP.ARITHMETIC",
    "feature:SUBGROUP.BALLOT",
    "feature:SUBGROUP.SHUFFLE",
    "feature:SUBGROUP.SHUFFLE_RELATIVE",
    "feature:SUBGROUP.QUAD_FRAGMENT_COMPUTE",
];

const EXPECTED_EXTENSION: [&str; 96] = [
    "cap:SUBGROUP_QUAD_BALLOT",
    "cap:SUBGROUP_QUAD_REDUCTION",
    "cap:SUBGROUP_QUAD_VOTE",
    "cap:SUBGROUP_EXTENDED_OPERATIONS_ROTATE",
    "cap:SUBGROUP_EXTENDED_OPERATIONS_CLUSTERED_ROTATE",
    "cap:SUBGROUP_EXTENDED_OPERATIONS_SHIFT_FILL",
    "cap:SUBGROUP_EXTENDED_OPERATIONS_CLUSTERED",
    "cap:SUBGROUP_EXTENDED_OPERATIONS_PARTITIONED",
    "cap:SUBGROUP_EXTENDED_TYPES",
    "cap:SUBGROUP_RECONVERGENCE",
    "cap:COOPERATIVE_MATRIX_SHAPES",
    "cap:COOPERATIVE_MATRIX_EXTENDED",
    "cap:COOPERATIVE_VECTOR",
    "cap:SHADER_LINEAR_ALGEBRA",
    "cap:SHADER_MATMUL_2D",
    "cap:SHADER_CONVOLUTION_REDUCE_CONVOLUTION",
    "cap:SHADER_CONVOLUTION_REDUCE_ROW_REDUCTION",
    "cap:SHADER_CONVOLUTION_REDUCE_COLUMN_REDUCTION",
    "cap:SHADER_CONVOLUTION_REDUCE_COOPERATIVE_ARRAY",
    "cap:MATRIX_ACCELERATION",
    "cap:MATRIX_MULTIPLY_INSTRUCTIONS",
    "cap:F16_STORAGE",
    "cap:SHADER_INT8",
    "cap:SHADER_BF16",
    "cap:SHADER_TF32",
    "cap:SHADER_FP8",
    "cap:SHADER_BLOCK_SCALED_FLOAT",
    "cap:SHADER_INTEGER_DOT_PRODUCT",
    "cap:SHADER_LONG_VECTOR",
    "cap:FLOAT_ATOMIC_ADD_WORKGROUP_IMAGE_WORKGROUP",
    "cap:FLOAT_ATOMIC_ADD_WORKGROUP_IMAGE_IMAGE",
    "cap:FLOAT_ATOMIC_EXTENDED_F32_MIN_MAX",
    "cap:FLOAT_ATOMIC_EXTENDED_F32_COMPARE_EXCHANGE",
    "cap:FLOAT_ATOMIC_EXTENDED_F16",
    "cap:FLOAT_ATOMIC_EXTENDED_F16_VECTOR",
    "cap:WIDE_ATOMIC_INT128",
    "cap:WIDE_ATOMIC_FLOAT_VECTOR_ADD",
    "cap:SPARSE_IMAGE_ATOMIC_INT64",
    "cap:SPARSE_IMAGE_ATOMIC_FLOAT32",
    "cap:FRAMEBUFFER_FETCH",
    "cap:VARIABLE_RATE_SHADING_REGION_MAP",
    "cap:VARIABLE_RATE_SHADING_PER_DRAW",
    "cap:VARIABLE_RATE_SHADING_PER_PRIMITIVE",
    "cap:VARIABLE_RATE_SHADING_RATE_IMAGE",
    "cap:VARIABLE_RATE_SHADING_DENSITY_MAP",
    "cap:RASTER_ORDER_SHADER_ORDERED",
    "cap:RASTER_ORDER_ATTACHMENT_ACCESS",
    "cap:VIEWPORT_LAYER_OUTPUT_VIEWPORT_INDEX",
    "cap:VIEWPORT_LAYER_OUTPUT_LAYER_INDEX",
    "cap:DEPTH_CONTROL_EXTENDED_BOUNDS_TEST",
    "cap:DEPTH_CONTROL_EXTENDED_CLAMP_ZERO_ONE",
    "cap:DEPTH_CONTROL_EXTENDED_BIAS_REPRESENTATION",
    "cap:DEPTH_CONTROL_EXTENDED_CLAMP_RANGE",
    "cap:DEPTH_CONTROL_EXTENDED_UNRESTRICTED_RANGE",
    "cap:DEPTH_CONTROL_EXTENDED_CLIP_ENABLE",
    "cap:DEPTH_CONTROL_EXTENDED_CLIP_NEGATIVE_ONE_TO_ONE",
    "cap:SAMPLE_LOCATIONS_COVERAGE_PROGRAMMABLE_LOCATIONS",
    "cap:SAMPLE_LOCATIONS_COVERAGE_POST_DEPTH_COVERAGE",
    "cap:COLOR_OUTPUT_CONTROL_ATTACHMENT_MAPPING",
    "cap:COLOR_OUTPUT_CONTROL_DYNAMIC_WRITE_ENABLE",
    "cap:COLOR_OUTPUT_CONTROL_UNUSED_ATTACHMENTS",
    "cap:COLOR_OUTPUT_CONTROL_ADVANCED_BLEND",
    "cap:COLOR_OUTPUT_CONTROL_LOAD_STORE_NONE",
    "cap:COLOR_OUTPUT_CONTROL_DEFERRED_STORE",
    "cap:SAMPLER_EXTENDED_REDUCTION_MIN_MAX",
    "cap:SAMPLER_EXTENDED_LOD_BIAS",
    "cap:SAMPLER_EXTENDED_MIRROR_CLAMP_TO_EDGE",
    "cap:SAMPLER_EXTENDED_CUSTOM_BORDER_COLOR",
    "cap:SAMPLER_EXTENDED_CUBIC_FILTER",
    "cap:SAMPLER_EXTENDED_VIEW_MIN_LOD",
    "cap:TEXTURE_MEMORY_COMPRESSION_LOSSY",
    "cap:TEXTURE_MEMORY_COMPRESSION_UNIVERSAL",
    "cap:TEXTURE_MEMORY_COMPRESSION_CONTROL",
    "cap:TEXTURE_MEMORY_COMPRESSION_TILING",
    "cap:MULTI_PLANAR_FORMATS_EXTENDED",
    "cap:BINDING_EXTENDED_ARRAY_IN_SLOT",
    "cap:BINDING_EXTENDED_DYNAMIC_TABLE",
    "cap:BINDING_EXTENDED_BUFFER_BACKED",
    "cap:BINDING_EXTENDED_HEAP_INDEX",
    "cap:BINDING_EXTENDED_MUTABLE_TYPE",
    "cap:BINDING_EXTENDED_PUSH_UPDATE",
    "cap:BINDING_EXTENDED_INLINE_CONSTANTS",
    "cap:RAY_TRACING_ADVANCED_CLUSTERS",
    "cap:RAY_TRACING_ADVANCED_PARTITIONED_INSTANCES",
    "cap:RAY_TRACING_ADVANCED_SPHERES",
    "cap:RAY_TRACING_ADVANCED_VALIDATION",
    "cap:OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED",
    "cap:OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO",
    "cap:OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO",
    "cap:OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING",
    "cap:OUT_OF_BOUNDS_ACCESS_PER_PIPELINE",
    "cap:FLOAT_DENORM_CONTROL",
    "cap:DEBUG_MARKER_DELIVERY",
    "cap:EXTERNAL_INTEROP",
    "cap:MULTI_QUEUE",
    "cap:SYSTEM_KERNEL_LIBRARY",
];

const EXPECTED_ENTRY: [&str; 14] = [
    "cap:SUBGROUP_EXTENDED_TYPES",
    "cap:COOPERATIVE_MATRIX_SHAPES",
    "cap:COOPERATIVE_MATRIX_EXTENDED",
    "cap:COOPERATIVE_VECTOR",
    "cap:SHADER_LINEAR_ALGEBRA",
    "cap:SHADER_MATMUL_2D",
    "cap:MATRIX_MULTIPLY_INSTRUCTIONS",
    "cap:SHADER_INT8",
    "cap:SHADER_BF16",
    "cap:SHADER_TF32",
    "cap:SHADER_FP8",
    "cap:SHADER_BLOCK_SCALED_FLOAT",
    "cap:SHADER_LONG_VECTOR",
    "cap:FLOAT_DENORM_CONTROL",
];

/// 行の無い値とは理由だけが違う値。
const NO_API_QUERY: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::NoApi),
    evidence: None,
};

fn names(keys: &[FeatureId]) -> Vec<&'static str> {
    keys.iter().map(|k| k.0).collect()
}

/// 行の無いはずの 2 つの一覧の全鍵（103）。
fn rowless_keys() -> Vec<FeatureId> {
    let mut keys = SUBGROUP_SET_KEYS.to_vec();
    keys.extend_from_slice(CAPABILITY_EXTENSION_KEYS);
    keys
}

fn rowless_table() -> CapabilityTable {
    CapabilityTable::new().with_default(UNLISTED_FEATURE_QUERY)
}

fn backends() -> [BackendKind; 5] {
    [
        BackendKind::Metal,
        BackendKind::Vulkan,
        BackendKind::Cuda,
        BackendKind::Dx12Compute,
        BackendKind::Gl,
    ]
}

fn profiles() -> [Profile; 3] {
    [Profile::CpuOnly, Profile::ComputeOnly, Profile::Graphics]
}

fn stub(backend: BackendKind, profile: Profile) -> StubDevice {
    StubDevice::new(DeviceRequest {
        backend,
        profile,
        ownership: DeviceOwnership::Shared,
    })
}

// COVF-182
#[test]
fn subgroup_set_keys_match_literals() {
    assert_eq!(SUBGROUP_SET_KEYS.len(), 7);
    assert_eq!(names(SUBGROUP_SET_KEYS), EXPECTED_SUBGROUP_SET.to_vec());
}

#[test]
fn extension_keys_match_literals() {
    assert_eq!(CAPABILITY_EXTENSION_KEYS.len(), 96);
    assert_eq!(
        names(CAPABILITY_EXTENSION_KEYS),
        EXPECTED_EXTENSION.to_vec()
    );
}

#[test]
fn entry_keys_are_a_subset_in_order() {
    assert_eq!(CAPABILITY_ENTRY_KEYS.len(), 14);
    assert_eq!(names(CAPABILITY_ENTRY_KEYS), EXPECTED_ENTRY.to_vec());
    let mut all = CAPABILITY_EXTENSION_KEYS.iter();
    for key in CAPABILITY_ENTRY_KEYS {
        assert!(
            all.any(|k| k == key),
            "{} is missing or out of order in the extension keys",
            key.0
        );
    }
}

#[test]
fn reused_constants_are_the_existing_ones() {
    let reused = [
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
        OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED,
        OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO,
        OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO,
        OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING,
        OUT_OF_BOUNDS_ACCESS_PER_PIPELINE,
    ];
    assert_eq!(reused.len(), 15);
    for key in reused {
        let count = CAPABILITY_EXTENSION_KEYS
            .iter()
            .filter(|k| **k == key)
            .count();
        assert_eq!(count, 1, "{} must appear exactly once", key.0);
    }
}

// COVF-3
#[test]
fn rowless_keys_are_unknown_not_no_api() {
    let keys = rowless_keys();
    assert_eq!(keys.len(), 103);
    assert_eq!(
        check_rowless_capability_keys(&rowless_table(), &keys),
        Ok(())
    );
    assert_eq!(
        check_rowless_capability_keys(&rowless_table(), SUBGROUP_SET_KEYS),
        Ok(())
    );
    assert_eq!(
        check_rowless_capability_keys(&rowless_table(), CAPABILITY_EXTENSION_KEYS),
        Ok(())
    );
    let mut count = 0;
    for backend in backends() {
        for profile in profiles() {
            let d = stub(backend, profile);
            assert_eq!(check_rowless_capability_keys(&d, &keys), Ok(()));
            count += 1;
        }
    }
    assert_eq!(count, 15);
}

#[test]
fn rowless_check_reports_every_mismatch() {
    let keys = rowless_keys();

    let all_no_api = CapabilityTable::new().with_default(NO_API_QUERY);
    let err = check_rowless_capability_keys(&all_no_api, &keys).unwrap_err();
    assert_eq!(err.len(), 103);
    assert_eq!(err.iter().map(|r| r.key).collect::<Vec<_>>(), keys);
    for r in &err {
        assert_eq!(r.level, CapabilityLevel::Unsupported);
        assert_eq!(r.query, NO_API_QUERY);
    }

    let one = CAPABILITY_ENTRY_KEYS[0];
    let t = rowless_table().with(one, NO_API_QUERY);
    assert_eq!(
        check_rowless_capability_keys(&t, &keys),
        Err(vec![RowlessCapabilityKey {
            key: one,
            level: CapabilityLevel::Unsupported,
            query: NO_API_QUERY,
        }])
    );
}
