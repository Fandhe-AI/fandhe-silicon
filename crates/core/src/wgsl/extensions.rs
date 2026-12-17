//! `enable` の名前と機能の鍵の表、受け付ける `requires` の名前の集合（TASK-1623）。
//!
//! 純粋な表の引きだけを持つ。能力の問合せも受理の判定もしない。

use crate::capability::FeatureId;
use crate::feature_key::{
    FEATURE_ACCELERATION_STRUCTURE_BINDING_ARRAY, FEATURE_BUFFER_BINDING_ARRAY,
    FEATURE_CLIP_DISTANCES, FEATURE_DUAL_SOURCE_BLENDING, FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX,
    FEATURE_EXPERIMENTAL_MESH_SHADER, FEATURE_EXPERIMENTAL_RAY_HIT_VERTEX_RETURN,
    FEATURE_EXPERIMENTAL_RAY_QUERY, FEATURE_EXPERIMENTAL_RAY_TRACING_PIPELINES,
    FEATURE_PRIMITIVE_INDEX, FEATURE_SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING,
    FEATURE_SHADER_DRAW_INDEX, FEATURE_SHADER_F16, FEATURE_SHADER_I16, FEATURE_SHADER_PER_VERTEX,
    FEATURE_STORAGE_TEXTURE_ARRAY_NON_UNIFORM_INDEXING, FEATURE_SUBGROUP,
    FEATURE_TEXTURE_BINDING_ARRAY, FEATURE_UNIFORM_BUFFER_BINDING_ARRAYS,
};

/// 受け付ける `requires` の名前（3 件）。
pub const REQUIRES_NAMES: [&str; 3] = [
    "readonly_and_readwrite_storage_textures",
    "packed_4x8_integer_dot_product",
    "pointer_composite_access",
];

/// `enable` の名前に対応する機能の鍵を返す。
///
/// 大文字と小文字を区別する完全一致で、表に無い名前は `None`。
/// `wgpu_binding_array` は 6 件、ほかは 1 件の鍵を返す。
/// 能力の問合せも受理の判定もしない。
///
/// ```
/// use fandhe_silicon_core::feature_key::FEATURE_SHADER_F16;
/// use fandhe_silicon_core::wgsl::enable_features;
///
/// assert_eq!(enable_features("f16"), Some(&[FEATURE_SHADER_F16][..]));
/// assert_eq!(enable_features("no_such_name"), None);
/// ```
pub fn enable_features(name: &str) -> Option<&'static [FeatureId]> {
    let features: &'static [FeatureId] = match name {
        "f16" => &[FEATURE_SHADER_F16],
        "clip_distances" => &[FEATURE_CLIP_DISTANCES],
        "dual_source_blending" => &[FEATURE_DUAL_SOURCE_BLENDING],
        "wgpu_mesh_shader" => &[FEATURE_EXPERIMENTAL_MESH_SHADER],
        "wgpu_ray_query" => &[FEATURE_EXPERIMENTAL_RAY_QUERY],
        "wgpu_ray_query_vertex_return" => &[FEATURE_EXPERIMENTAL_RAY_HIT_VERTEX_RETURN],
        "wgpu_ray_tracing_pipeline" => &[FEATURE_EXPERIMENTAL_RAY_TRACING_PIPELINES],
        "wgpu_cooperative_matrix" => &[FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX],
        "draw_index" => &[FEATURE_SHADER_DRAW_INDEX],
        "primitive_index" => &[FEATURE_PRIMITIVE_INDEX],
        "wgpu_per_vertex" => &[FEATURE_SHADER_PER_VERTEX],
        "wgpu_int16" => &[FEATURE_SHADER_I16],
        "subgroups" => &[FEATURE_SUBGROUP],
        "wgpu_binding_array" => &[
            FEATURE_TEXTURE_BINDING_ARRAY,
            FEATURE_BUFFER_BINDING_ARRAY,
            FEATURE_SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING,
            FEATURE_UNIFORM_BUFFER_BINDING_ARRAYS,
            FEATURE_STORAGE_TEXTURE_ARRAY_NON_UNIFORM_INDEXING,
            FEATURE_ACCELERATION_STRUCTURE_BINDING_ARRAY,
        ],
        _ => return None,
    };
    Some(features)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(name: &str) -> Option<Vec<&'static str>> {
        enable_features(name).map(|f| f.iter().map(|k| k.0).collect())
    }

    // TASK-1623: 14 の名前と鍵を 1 つずつ照らす。
    #[test]
    fn enable_table_matches_literals() {
        let table: [(&str, &[&str]); 14] = [
            ("f16", &["feature:SHADER_F16"]),
            ("clip_distances", &["feature:CLIP_DISTANCES"]),
            ("dual_source_blending", &["feature:DUAL_SOURCE_BLENDING"]),
            ("wgpu_mesh_shader", &["feature:EXPERIMENTAL_MESH_SHADER"]),
            ("wgpu_ray_query", &["feature:EXPERIMENTAL_RAY_QUERY"]),
            (
                "wgpu_ray_query_vertex_return",
                &["feature:EXPERIMENTAL_RAY_HIT_VERTEX_RETURN"],
            ),
            (
                "wgpu_ray_tracing_pipeline",
                &["feature:EXPERIMENTAL_RAY_TRACING_PIPELINES"],
            ),
            (
                "wgpu_cooperative_matrix",
                &["feature:EXPERIMENTAL_COOPERATIVE_MATRIX"],
            ),
            ("draw_index", &["feature:SHADER_DRAW_INDEX"]),
            ("primitive_index", &["feature:PRIMITIVE_INDEX"]),
            ("wgpu_per_vertex", &["feature:SHADER_PER_VERTEX"]),
            ("wgpu_int16", &["feature:SHADER_I16"]),
            ("subgroups", &["feature:SUBGROUP"]),
            (
                "wgpu_binding_array",
                &[
                    "feature:TEXTURE_BINDING_ARRAY",
                    "feature:BUFFER_BINDING_ARRAY",
                    "feature:SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING",
                    "feature:UNIFORM_BUFFER_BINDING_ARRAYS",
                    "feature:STORAGE_TEXTURE_ARRAY_NON_UNIFORM_INDEXING",
                    "feature:ACCELERATION_STRUCTURE_BINDING_ARRAY",
                ],
            ),
        ];
        for (name, expected) in table {
            assert_eq!(keys(name).as_deref(), Some(expected), "{name}");
        }
    }

    // TASK-1623: 表に無い名前は None。
    #[test]
    fn unknown_names_are_none() {
        for name in ["F16", "", "f16 ", "subgroup"] {
            assert_eq!(enable_features(name), None, "{name:?}");
        }
    }

    // TASK-1623: requires の集合の中身と順。
    #[test]
    fn requires_names_literal() {
        assert_eq!(
            REQUIRES_NAMES,
            [
                "readonly_and_readwrite_storage_textures",
                "packed_4x8_integer_dot_product",
                "pointer_composite_access",
            ]
        );
    }

    // TASK-1623: requires の名前は enable の表に無い。
    #[test]
    fn requires_names_not_enable_names() {
        let enable_names = [
            "f16",
            "clip_distances",
            "dual_source_blending",
            "wgpu_mesh_shader",
            "wgpu_ray_query",
            "wgpu_ray_query_vertex_return",
            "wgpu_ray_tracing_pipeline",
            "wgpu_cooperative_matrix",
            "draw_index",
            "primitive_index",
            "wgpu_per_vertex",
            "wgpu_int16",
            "subgroups",
            "wgpu_binding_array",
        ];
        for name in REQUIRES_NAMES {
            assert_eq!(enable_features(name), None, "{name}");
            assert!(!enable_names.contains(&name), "{name}");
        }
    }
}
