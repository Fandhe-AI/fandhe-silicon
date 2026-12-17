//! テクスチャまわりの拡張の鍵の一覧と文字列を、別の crate から固定する公開テスト（TASK-1950）。

use std::collections::HashSet;

use fandhe_silicon_core::compute_extension::COMPUTE_EXTENSION_KEYS;
use fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS;
use fandhe_silicon_core::out_of_bounds_access::OUT_OF_BOUNDS_ACCESS_KEYS;
use fandhe_silicon_core::texture_extension_key::*;

const EXPECTED_SAMPLER: [&str; 12] = [
    "cap:SAMPLER_EXTENDED_REDUCTION_MIN_MAX",
    "cap:SAMPLER_EXTENDED_LOD_BIAS",
    "cap:SAMPLER_EXTENDED_MIRROR_CLAMP_TO_EDGE",
    "cap:SAMPLER_EXTENDED_CUSTOM_BORDER_COLOR",
    "cap:SAMPLER_EXTENDED_CUBIC_FILTER",
    "cap:SAMPLER_EXTENDED_VIEW_MIN_LOD",
    "cap:BORDER_COLOR_VIEW_SWIZZLE",
    "cap:SAMPLING_INSTRUCTIONS_QUERY_LOD",
    "cap:SAMPLING_INSTRUCTIONS_COMPARE_BIAS_GRADIENT",
    "cap:SAMPLING_INSTRUCTIONS_READ_EXTENDED",
    "cap:SAMPLING_INSTRUCTIONS_U16_COORDINATES",
    "cap:SAMPLER_YCBCR_TO_RGB",
];

const EXPECTED_TEXTURE: [&str; 14] = [
    "cap:MULTISAMPLE_SOURCE_BLIT",
    "cap:CUBE_NON_SEAMLESS_SAMPLING",
    "cap:TEXTURE_MEMORY_COMPRESSION_LOSSY",
    "cap:TEXTURE_MEMORY_COMPRESSION_UNIVERSAL",
    "cap:TEXTURE_MEMORY_COMPRESSION_CONTROL",
    "cap:TEXTURE_MEMORY_COMPRESSION_TILING",
    "cap:LINEAR_TILING_COLOR_ATTACHMENT",
    "cap:TEXTURE_3D_SLICE_VIEW_2D_SAMPLED",
    "cap:TEXTURE_3D_SLICE_VIEW_2D_STORAGE",
    "cap:TEXTURE_3D_SLICED_VIEW",
    "cap:DEPTH_STENCIL_HOST_VISIBLE_STORAGE",
    "cap:MIPMAP_GENERATION",
    "cap:DEPTH_RESOLVE",
    "cap:STENCIL_RESOLVE",
];

/// 2 つの一覧の鍵の文字列を、サンプラー・テクスチャの順に並べる。
fn all_keys() -> impl Iterator<Item = &'static str> {
    SAMPLER_EXTENSION_KEYS
        .iter()
        .chain(TEXTURE_EXTENSION_KEYS.iter())
        .map(|k| k.0)
}

#[test]
fn keys_match_fixed_strings_in_order() {
    assert_eq!(SAMPLER_EXTENSION_KEYS.len(), 12);
    assert_eq!(TEXTURE_EXTENSION_KEYS.len(), 14);
    let sampler: Vec<&str> = SAMPLER_EXTENSION_KEYS.iter().map(|k| k.0).collect();
    let texture: Vec<&str> = TEXTURE_EXTENSION_KEYS.iter().map(|k| k.0).collect();
    assert_eq!(sampler, EXPECTED_SAMPLER);
    assert_eq!(texture, EXPECTED_TEXTURE);

    // 定数と文字列の取り違えを見つけるため、定数を名指しで並べて比べる。
    let sampler_consts = [
        SAMPLER_EXTENDED_REDUCTION_MIN_MAX,
        SAMPLER_EXTENDED_LOD_BIAS,
        SAMPLER_EXTENDED_MIRROR_CLAMP_TO_EDGE,
        SAMPLER_EXTENDED_CUSTOM_BORDER_COLOR,
        SAMPLER_EXTENDED_CUBIC_FILTER,
        SAMPLER_EXTENDED_VIEW_MIN_LOD,
        BORDER_COLOR_VIEW_SWIZZLE,
        SAMPLING_INSTRUCTIONS_QUERY_LOD,
        SAMPLING_INSTRUCTIONS_COMPARE_BIAS_GRADIENT,
        SAMPLING_INSTRUCTIONS_READ_EXTENDED,
        SAMPLING_INSTRUCTIONS_U16_COORDINATES,
        SAMPLER_YCBCR_TO_RGB,
    ];
    let texture_consts = [
        MULTISAMPLE_SOURCE_BLIT,
        CUBE_NON_SEAMLESS_SAMPLING,
        TEXTURE_MEMORY_COMPRESSION_LOSSY,
        TEXTURE_MEMORY_COMPRESSION_UNIVERSAL,
        TEXTURE_MEMORY_COMPRESSION_CONTROL,
        TEXTURE_MEMORY_COMPRESSION_TILING,
        LINEAR_TILING_COLOR_ATTACHMENT,
        TEXTURE_3D_SLICE_VIEW_2D_SAMPLED,
        TEXTURE_3D_SLICE_VIEW_2D_STORAGE,
        TEXTURE_3D_SLICED_VIEW,
        DEPTH_STENCIL_HOST_VISIBLE_STORAGE,
        MIPMAP_GENERATION,
        DEPTH_RESOLVE,
        STENCIL_RESOLVE,
    ];
    assert_eq!(SAMPLER_EXTENSION_KEYS, sampler_consts.as_slice());
    assert_eq!(TEXTURE_EXTENSION_KEYS, texture_consts.as_slice());
}

#[test]
fn keys_are_unique_across_both_lists() {
    let set: HashSet<&str> = all_keys().collect();
    assert_eq!(all_keys().count(), 26);
    assert_eq!(set.len(), 26);
}

#[test]
fn keys_follow_string_rule() {
    for key in all_keys() {
        let rest = key
            .strip_prefix("cap:")
            .unwrap_or_else(|| panic!("`cap:` で始まらない鍵: {key}"));
        assert!(
            rest.chars().next().is_some_and(|c| c.is_ascii_uppercase()),
            "先頭が英大文字でない鍵: {key}"
        );
        assert!(
            rest.chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'),
            "英大文字・数字・`_` 以外を含む鍵: {key}"
        );
    }
}

#[test]
fn stem_only_strings_are_not_listed() {
    let stems = [
        "cap:SAMPLER_EXTENDED",
        "cap:TEXTURE_MEMORY_COMPRESSION",
        "cap:SAMPLING_INSTRUCTIONS",
        "cap:TEXTURE_3D_SLICE_VIEW_2D",
    ];
    for stem in stems {
        assert!(
            all_keys().all(|k| k != stem),
            "語幹だけの鍵が載っている: {stem}"
        );
    }
}

#[test]
fn keys_are_independent_of_other_lists() {
    assert_eq!(FEATURE_QUERY_KEYS.len(), 79);
    let ours: HashSet<&str> = all_keys().collect();
    let others = FEATURE_QUERY_KEYS
        .iter()
        .chain(COMPUTE_EXTENSION_KEYS.iter())
        .chain(OUT_OF_BOUNDS_ACCESS_KEYS.iter());
    for other in others {
        assert!(!ours.contains(other.0), "他の一覧と重なる鍵: {}", other.0);
    }
}
