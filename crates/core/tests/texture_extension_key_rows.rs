//! 画像・サンプラー・メモリの拡張の 26 鍵が、提供しない行・提供する行・値を取れなかった行・
//! 行が無い場合で、能力問合せの口から決めた値を返すことを公開のパスだけで確かめる（TASK-1950）。
//!
//! 行の値と期待はリテラルで書く。行が無い場合は、既定を一覧に無い鍵の値にした空の表で作る。

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
};
use fandhe_silicon_core::capability_rule::{
    CapabilityRuleViolation, CapabilityTable, check_query_ex,
};
use fandhe_silicon_core::capability_table::{FeatureRow, UNLISTED_FEATURE_QUERY, query_from_table};
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::out_of_bounds_access::OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO;
use fandhe_silicon_core::texture_extension_key::{
    BORDER_COLOR_VIEW_SWIZZLE, CUBE_NON_SEAMLESS_SAMPLING, DEPTH_RESOLVE,
    DEPTH_STENCIL_HOST_VISIBLE_STORAGE, LINEAR_TILING_COLOR_ATTACHMENT, MIPMAP_GENERATION,
    MULTISAMPLE_SOURCE_BLIT, SAMPLER_EXTENDED_CUBIC_FILTER, SAMPLER_EXTENDED_CUSTOM_BORDER_COLOR,
    SAMPLER_EXTENDED_LOD_BIAS, SAMPLER_EXTENDED_MIRROR_CLAMP_TO_EDGE,
    SAMPLER_EXTENDED_REDUCTION_MIN_MAX, SAMPLER_EXTENDED_VIEW_MIN_LOD, SAMPLER_EXTENSION_KEYS,
    SAMPLER_YCBCR_TO_RGB, SAMPLING_INSTRUCTIONS_COMPARE_BIAS_GRADIENT,
    SAMPLING_INSTRUCTIONS_QUERY_LOD, SAMPLING_INSTRUCTIONS_READ_EXTENDED,
    SAMPLING_INSTRUCTIONS_U16_COORDINATES, STENCIL_RESOLVE, TEXTURE_3D_SLICE_VIEW_2D_SAMPLED,
    TEXTURE_3D_SLICE_VIEW_2D_STORAGE, TEXTURE_3D_SLICED_VIEW, TEXTURE_EXTENSION_KEYS,
    TEXTURE_MEMORY_COMPRESSION_CONTROL, TEXTURE_MEMORY_COMPRESSION_LOSSY,
    TEXTURE_MEMORY_COMPRESSION_TILING, TEXTURE_MEMORY_COMPRESSION_UNIVERSAL,
};

/// 提供しない行。理由と根拠を持つ。
const fn not_provided(reason: UnsupportedReason, evidence: CapabilityEvidence) -> CapabilityQuery {
    CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(reason),
        evidence: Some(evidence),
    }
}

/// 提供する行。
const PROVIDED: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S2,
    unsupported_reason: None,
    evidence: Some(CapabilityEvidence::RuntimeApi),
};

/// 値を取れなかった行。
const QUERY_FAILURE: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S0,
    unsupported_reason: None,
    evidence: None,
};

/// 行が無い場合の返りのリテラル。
const NO_ROW: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::UnknownFeature),
    evidence: None,
};

/// 提供しない行の 3 通り。
const NOT_PROVIDED_ROWS: [CapabilityQuery; 3] = [
    not_provided(
        UnsupportedReason::NotSupported,
        CapabilityEvidence::FieldRecord,
    ),
    not_provided(UnsupportedReason::NoApi, CapabilityEvidence::RuntimeApi),
    not_provided(
        UnsupportedReason::ProvidedBySameGpu {
            backend: BackendKind::Vulkan,
        },
        CapabilityEvidence::RuntimeApi,
    ),
];

/// 2 つの一覧を並べた 26 鍵。
fn all_keys() -> Vec<FeatureId> {
    SAMPLER_EXTENSION_KEYS
        .iter()
        .chain(TEXTURE_EXTENSION_KEYS.iter())
        .copied()
        .collect()
}

/// 行を置かない表。表に無い鍵は一覧に無い鍵の値を返す。
fn empty_table() -> CapabilityTable {
    CapabilityTable::new().with_default(UNLISTED_FEATURE_QUERY)
}

/// `query_ex`・`query`・`check_query_ex` の 3 つが期待と合うことを見る。
fn assert_answer(device: &dyn Capabilities, key: FeatureId, expected: CapabilityQuery) {
    assert_eq!(device.query_ex(key), expected, "query_ex: {}", key.0);
    assert_eq!(device.query(key), expected.level, "query: {}", key.0);
    assert_eq!(
        check_query_ex(device, key),
        Ok(expected),
        "check_query_ex: {}",
        key.0
    );
}

/// 提供しない行の 3 通りを置き、返りが `Unsupported` と置いた値であることを見る。
fn assert_not_provided(key: FeatureId) {
    for row in NOT_PROVIDED_ROWS {
        let table = empty_table().with(key, row);
        assert_answer(&table, key, row);
        assert_eq!(table.query(key), CapabilityLevel::Unsupported);
    }
}

// TEX-115
#[test]
fn multisample_source_blit_not_provided_rows() {
    assert_not_provided(MULTISAMPLE_SOURCE_BLIT);
}

// TEX-120・TEX-122
#[test]
fn sampler_reduction_min_max_not_provided_rows() {
    assert_not_provided(SAMPLER_EXTENDED_REDUCTION_MIN_MAX);
}

// TEX-121・TEX-123
#[test]
fn sampler_lod_bias_not_provided_rows() {
    assert_not_provided(SAMPLER_EXTENDED_LOD_BIAS);
}

// TEX-124
#[test]
fn sampler_mirror_clamp_to_edge_not_provided_rows() {
    assert_not_provided(SAMPLER_EXTENDED_MIRROR_CLAMP_TO_EDGE);
}

// TEX-125
#[test]
fn sampler_custom_border_color_not_provided_rows() {
    assert_not_provided(SAMPLER_EXTENDED_CUSTOM_BORDER_COLOR);
}

// TEX-126
#[test]
fn border_color_view_swizzle_not_provided_rows() {
    assert_not_provided(BORDER_COLOR_VIEW_SWIZZLE);
}

// TEX-127
#[test]
fn sampler_cubic_filter_not_provided_rows() {
    assert_not_provided(SAMPLER_EXTENDED_CUBIC_FILTER);
}

// TEX-128
#[test]
fn cube_non_seamless_sampling_not_provided_rows() {
    assert_not_provided(CUBE_NON_SEAMLESS_SAMPLING);
}

// TEX-129
#[test]
fn sampler_view_min_lod_not_provided_rows() {
    assert_not_provided(SAMPLER_EXTENDED_VIEW_MIN_LOD);
}

// TEX-130
#[test]
fn sampling_instructions_not_provided_rows() {
    assert_not_provided(SAMPLING_INSTRUCTIONS_QUERY_LOD);
    assert_not_provided(SAMPLING_INSTRUCTIONS_COMPARE_BIAS_GRADIENT);
    assert_not_provided(SAMPLING_INSTRUCTIONS_READ_EXTENDED);
    assert_not_provided(SAMPLING_INSTRUCTIONS_U16_COORDINATES);
}

// TEX-131
#[test]
fn sampler_ycbcr_to_rgb_not_provided_rows() {
    assert_not_provided(SAMPLER_YCBCR_TO_RGB);
}

// TEX-132
#[test]
fn memory_compression_lossy_not_provided_rows() {
    assert_not_provided(TEXTURE_MEMORY_COMPRESSION_LOSSY);
}

// TEX-133
#[test]
fn memory_compression_universal_not_provided_rows() {
    assert_not_provided(TEXTURE_MEMORY_COMPRESSION_UNIVERSAL);
}

// TEX-134
#[test]
fn memory_compression_control_not_provided_rows() {
    assert_not_provided(TEXTURE_MEMORY_COMPRESSION_CONTROL);
}

// TEX-135
#[test]
fn memory_compression_tiling_not_provided_rows() {
    assert_not_provided(TEXTURE_MEMORY_COMPRESSION_TILING);
}

// TEX-138
#[test]
fn linear_tiling_color_attachment_not_provided_rows() {
    assert_not_provided(LINEAR_TILING_COLOR_ATTACHMENT);
}

// TEX-139
#[test]
fn texture_3d_slice_view_2d_not_provided_rows() {
    assert_not_provided(TEXTURE_3D_SLICE_VIEW_2D_SAMPLED);
    assert_not_provided(TEXTURE_3D_SLICE_VIEW_2D_STORAGE);
}

// TEX-140
#[test]
fn texture_3d_sliced_view_not_provided_rows() {
    assert_not_provided(TEXTURE_3D_SLICED_VIEW);
}

// TEX-144
#[test]
fn depth_stencil_host_visible_storage_not_provided_rows() {
    assert_not_provided(DEPTH_STENCIL_HOST_VISIBLE_STORAGE);
}

// TEX-145
#[test]
fn mipmap_generation_not_provided_rows() {
    assert_not_provided(MIPMAP_GENERATION);
}

// TEX-146
#[test]
fn depth_stencil_resolve_not_provided_rows() {
    assert_not_provided(DEPTH_RESOLVE);
    assert_not_provided(STENCIL_RESOLVE);
}

#[test]
fn every_key_is_not_provided_by_each_row() {
    let keys = all_keys();
    assert_eq!(keys.len(), 26);
    for key in keys {
        assert_not_provided(key);
    }
}

#[test]
fn every_key_returns_the_provided_row() {
    for key in all_keys() {
        let table = empty_table().with(key, PROVIDED);
        assert_answer(&table, key, PROVIDED);
        assert_eq!(table.query(key), CapabilityLevel::S2, "{}", key.0);
        assert_eq!(table.query_ex(key).unsupported_reason, None, "{}", key.0);
        assert_eq!(
            table.query_ex(key).evidence,
            Some(CapabilityEvidence::RuntimeApi),
            "{}",
            key.0
        );
    }
}

#[test]
fn every_key_returns_the_query_failure_row() {
    for key in all_keys() {
        let table = empty_table().with(key, QUERY_FAILURE);
        assert_answer(&table, key, QUERY_FAILURE);
        assert_ne!(table.query_ex(key), NO_ROW, "{}", key.0);
        for row in NOT_PROVIDED_ROWS {
            assert_ne!(table.query_ex(key), row, "{}", key.0);
        }
    }
}

#[test]
fn unlisted_value_is_the_literal_expectation() {
    assert_eq!(UNLISTED_FEATURE_QUERY, NO_ROW);
}

#[test]
fn every_key_without_a_row_returns_the_unlisted_value() {
    let table = empty_table();
    for key in all_keys() {
        assert_answer(&table, key, NO_ROW);
    }
}

/// 静的な表から引く口でも、行が無い鍵は評価の関数を呼ばずに行が無い値を返す。
#[test]
fn static_table_without_a_row_returns_the_unlisted_value() {
    static EMPTY: [FeatureRow<CapabilityQuery>; 0] = [];
    for key in all_keys() {
        let got = query_from_table(&EMPTY, key, |_| panic!("not called: {}", key.0));
        assert_eq!(got, NO_ROW, "{}", key.0);
    }
}

#[test]
fn one_row_does_not_leak_to_other_keys() {
    let keys = all_keys();
    let mut compared = 0usize;
    for key in &keys {
        let table = empty_table().with(*key, PROVIDED);
        for other in &keys {
            let want = if other == key { PROVIDED } else { NO_ROW };
            assert_answer(&table, *other, want);
            compared += 1;
        }
    }
    assert_eq!(compared, 26 * 26);
}

// TEX-143
#[test]
fn out_of_bounds_access_image_zero_returns_the_row() {
    let row = not_provided(UnsupportedReason::NoApi, CapabilityEvidence::RuntimeApi);
    let table = empty_table().with(OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO, row);
    assert_answer(&table, OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO, row);
    assert_eq!(
        table.query(OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO),
        CapabilityLevel::Unsupported
    );
}

#[test]
fn unsupported_without_a_reason_is_a_violation() {
    let row = CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: None,
        evidence: Some(CapabilityEvidence::RuntimeApi),
    };
    for key in all_keys() {
        let table = empty_table().with(key, row);
        assert_eq!(
            check_query_ex(&table, key),
            Err(vec![CapabilityRuleViolation::MissingUnsupportedReason {
                feature: key,
                query: row,
            }]),
            "{}",
            key.0
        );
    }
}
