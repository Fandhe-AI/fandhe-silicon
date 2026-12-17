//! `enable` の名前と機能の鍵の表、受け付ける `requires` の名前の集合、
//! `binding_array` の変数の分類（TASK-1623）。
//!
//! 表の引きと構文木の走査だけを持つ。能力の問合せも受理の判定もしない。

use std::collections::HashMap;

use super::ast::{
    Declaration, ExpressionKind, TemplateList, TranslationUnit, TypeSpecifier, VariableDecl,
};
use super::span::Span;
use crate::capability::FeatureId;
use crate::feature_key::{
    FEATURE_ACCELERATION_STRUCTURE_BINDING_ARRAY, FEATURE_BUFFER_BINDING_ARRAY,
    FEATURE_CLIP_DISTANCES, FEATURE_DUAL_SOURCE_BLENDING, FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX,
    FEATURE_EXPERIMENTAL_MESH_SHADER, FEATURE_EXPERIMENTAL_RAY_HIT_VERTEX_RETURN,
    FEATURE_EXPERIMENTAL_RAY_QUERY, FEATURE_EXPERIMENTAL_RAY_TRACING_PIPELINES,
    FEATURE_PRIMITIVE_INDEX, FEATURE_SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING,
    FEATURE_SHADER_DRAW_INDEX, FEATURE_SHADER_F16, FEATURE_SHADER_I16, FEATURE_SHADER_PER_VERTEX,
    FEATURE_STORAGE_RESOURCE_BINDING_ARRAY, FEATURE_STORAGE_TEXTURE_ARRAY_NON_UNIFORM_INDEXING,
    FEATURE_SUBGROUP, FEATURE_TEXTURE_BINDING_ARRAY, FEATURE_UNIFORM_BUFFER_BINDING_ARRAYS,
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

/// `binding_array` の要素の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BindingArrayElement {
    /// 標本のテクスチャ・深度のテクスチャ・サンプラー。
    SampledTexture,
    /// ストレージテクスチャ。
    StorageTexture,
    /// `var<uniform>` のバッファ。
    UniformBuffer,
    /// `var<storage>` のバッファ。
    StorageBuffer,
    /// 加速構造。
    AccelerationStructure,
}

impl BindingArrayElement {
    /// この種類の配列が要る機能の鍵（固定の順）。
    ///
    /// ```
    /// use fandhe_silicon_core::feature_key::FEATURE_BUFFER_BINDING_ARRAY;
    /// use fandhe_silicon_core::wgsl::BindingArrayElement;
    ///
    /// assert_eq!(
    ///     BindingArrayElement::UniformBuffer.required_features(),
    ///     &[FEATURE_BUFFER_BINDING_ARRAY][..]
    /// );
    /// ```
    pub fn required_features(self) -> &'static [FeatureId] {
        match self {
            Self::SampledTexture => &[FEATURE_TEXTURE_BINDING_ARRAY],
            Self::StorageTexture => &[
                FEATURE_TEXTURE_BINDING_ARRAY,
                FEATURE_STORAGE_RESOURCE_BINDING_ARRAY,
            ],
            Self::UniformBuffer => &[FEATURE_BUFFER_BINDING_ARRAY],
            Self::StorageBuffer => &[
                FEATURE_BUFFER_BINDING_ARRAY,
                FEATURE_STORAGE_RESOURCE_BINDING_ARRAY,
            ],
            Self::AccelerationStructure => &[FEATURE_ACCELERATION_STRUCTURE_BINDING_ARRAY],
        }
    }
}

/// module 段の `binding_array` 型の変数 1 つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct BindingArrayVariable {
    /// 変数の名前の範囲。
    pub name: Span,
    /// 要素の種類。決められないときは `None`。
    pub element: Option<BindingArrayElement>,
}

/// 名前と、その名前に付いたテンプレート引数。
type NamedType<'a> = (&'a str, Option<&'a TemplateList>);

/// `alias` を辿る道具。行き先は名前ごとに 1 回だけ求めて覚える。
struct TypeNames<'a> {
    source: &'a str,
    /// 名前 → 先の型（`alias`）。`struct` は `None`。最初の宣言だけを残す。
    declared: HashMap<&'a str, Option<&'a TypeSpecifier>>,
    resolved: HashMap<&'a str, Option<NamedType<'a>>>,
}

impl<'a> TypeNames<'a> {
    fn new(unit: &'a TranslationUnit, source: &'a str) -> Self {
        let mut declared = HashMap::new();
        for declaration in &unit.declarations {
            match declaration {
                Declaration::Alias(alias) => {
                    if let Some(name) = alias.name.text(source) {
                        declared.entry(name).or_insert(Some(&alias.ty));
                    }
                }
                Declaration::Struct(decl) => {
                    if let Some(name) = decl.name.text(source) {
                        declared.entry(name).or_insert(None);
                    }
                }
                _ => {}
            }
        }
        Self {
            source,
            declared,
            resolved: HashMap::new(),
        }
    }

    /// `alias` を辿った先の組み込みか未知の名前。`struct`・輪・綴りの引けない型は `None`。
    fn resolve(
        &mut self,
        name: &'a str,
        arguments: Option<&'a TemplateList>,
    ) -> Option<NamedType<'a>> {
        let mut current: NamedType<'a> = (name, arguments);
        let mut visited = Vec::new();
        let end = loop {
            if let Some(known) = self.resolved.get(current.0) {
                break *known;
            }
            match self.declared.get(current.0) {
                None => break Some(current),
                Some(None) => break None,
                Some(Some(ty)) => {
                    // 途中の印。同じ名前にもう一度来たら輪として止まる。
                    self.resolved.insert(current.0, None);
                    visited.push(current.0);
                    match ty.name.text(self.source) {
                        Some(next) => current = (next, ty.template_list.as_ref()),
                        None => break None,
                    }
                }
            }
        };
        for name in visited {
            self.resolved.insert(name, end);
        }
        end
    }

    fn classify(&mut self, decl: &'a VariableDecl) -> Option<BindingArrayVariable> {
        let ty = decl.ty.as_ref()?;
        let name = ty.name.text(self.source)?;
        let (end, arguments) = self.resolve(name, ty.template_list.as_ref())?;
        if end != "binding_array" {
            return None;
        }
        let element = match decl.template_list.as_ref() {
            Some(list) => address_space_element(list, self.source),
            None => self.element_of_type(arguments),
        };
        Some(BindingArrayVariable {
            name: decl.name.span,
            element,
        })
    }

    fn element_of_type(
        &mut self,
        arguments: Option<&'a TemplateList>,
    ) -> Option<BindingArrayElement> {
        let first = arguments?.arguments.first()?;
        let ExpressionKind::Identifier(ident) = &first.kind else {
            return None;
        };
        let name = ident.name.text(self.source)?;
        let (end, _) = self.resolve(name, ident.template_list.as_ref())?;
        builtin_element(end)
    }
}

/// `var<…>` の 1 つ目の引数から決める。`uniform` と `storage` 以外は `None`。
fn address_space_element(list: &TemplateList, source: &str) -> Option<BindingArrayElement> {
    let first = list.arguments.first()?;
    let ExpressionKind::Identifier(ident) = &first.kind else {
        return None;
    };
    match ident.name.text(source)? {
        "uniform" => Some(BindingArrayElement::UniformBuffer),
        "storage" => Some(BindingArrayElement::StorageBuffer),
        _ => None,
    }
}

/// 組み込みの型の名前から要素の種類を決める。
fn builtin_element(name: &str) -> Option<BindingArrayElement> {
    match name {
        "texture_1d"
        | "texture_2d"
        | "texture_2d_array"
        | "texture_3d"
        | "texture_cube"
        | "texture_cube_array"
        | "texture_multisampled_2d"
        | "texture_depth_2d"
        | "texture_depth_2d_array"
        | "texture_depth_cube"
        | "texture_depth_cube_array"
        | "texture_depth_multisampled_2d"
        | "sampler"
        | "sampler_comparison" => Some(BindingArrayElement::SampledTexture),
        "texture_storage_1d"
        | "texture_storage_2d"
        | "texture_storage_2d_array"
        | "texture_storage_3d" => Some(BindingArrayElement::StorageTexture),
        "acceleration_structure" => Some(BindingArrayElement::AccelerationStructure),
        _ => None,
    }
}

/// module 段の `var` のうち型が `binding_array` のものを、ソースの順で返す。
///
/// - `alias` を辿る。利用者の `alias`・`struct` は組み込みの名前より先に引く
/// - `var<uniform>`・`var<storage…>` は要素の型を見ず、バッファの種類にする
/// - `var<…>` が無いときは要素の型で決める。決められない変数も `element: None` で返す
/// - 関数の中の `var`・引数・`struct` のメンバーは見ない
/// - `source` は `unit` を作ったときのものを渡す。違っても panic せず、綴りの引けない変数は
///   返さないか `element: None` にする
///
/// ```
/// use fandhe_silicon_core::wgsl::parser::parse;
/// use fandhe_silicon_core::wgsl::{BindingArrayElement, binding_array_variables};
///
/// let source = "@group(0) @binding(0) var t: binding_array<texture_2d<f32>, 4>;";
/// let unit = parse(source).unwrap();
/// let vars = binding_array_variables(&unit, source);
/// assert_eq!(vars.len(), 1);
/// assert_eq!(vars[0].element, Some(BindingArrayElement::SampledTexture));
/// ```
pub fn binding_array_variables(unit: &TranslationUnit, source: &str) -> Vec<BindingArrayVariable> {
    let mut names = TypeNames::new(unit, source);
    unit.declarations
        .iter()
        .filter_map(|declaration| match declaration {
            Declaration::Variable(decl) => names.classify(decl),
            _ => None,
        })
        .collect()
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

    use crate::wgsl::parser::parse;
    use BindingArrayElement::{
        AccelerationStructure, SampledTexture, StorageBuffer, StorageTexture, UniformBuffer,
    };

    fn classify(source: &str) -> Vec<(String, Option<BindingArrayElement>)> {
        let unit = parse(source).expect("parse");
        binding_array_variables(&unit, source)
            .into_iter()
            .map(|v| {
                let start = v.name.offset as usize;
                let end = start + v.name.length as usize;
                (source[start..end].to_string(), v.element)
            })
            .collect()
    }

    fn one(source: &str) -> Option<BindingArrayElement> {
        let found = classify(source);
        assert_eq!(found.len(), 1, "{source}");
        found[0].1
    }

    // TASK-1623: 組み込みの名前 19 個を要素に置く。
    #[test]
    fn binding_array_builtin_name_table() {
        let table: [(&str, BindingArrayElement); 19] = [
            ("texture_1d<f32>", SampledTexture),
            ("texture_2d<f32>", SampledTexture),
            ("texture_2d_array<f32>", SampledTexture),
            ("texture_3d<f32>", SampledTexture),
            ("texture_cube<f32>", SampledTexture),
            ("texture_cube_array<f32>", SampledTexture),
            ("texture_multisampled_2d<f32>", SampledTexture),
            ("texture_depth_2d", SampledTexture),
            ("texture_depth_2d_array", SampledTexture),
            ("texture_depth_cube", SampledTexture),
            ("texture_depth_cube_array", SampledTexture),
            ("texture_depth_multisampled_2d", SampledTexture),
            ("sampler", SampledTexture),
            ("sampler_comparison", SampledTexture),
            ("texture_storage_1d<rgba8unorm, write>", StorageTexture),
            ("texture_storage_2d<rgba8unorm, write>", StorageTexture),
            (
                "texture_storage_2d_array<rgba8unorm, write>",
                StorageTexture,
            ),
            ("texture_storage_3d<rgba8unorm, write>", StorageTexture),
            ("acceleration_structure", AccelerationStructure),
        ];
        for (element, expected) in table {
            let source = format!("var x: binding_array<{element}, 4>;");
            assert_eq!(one(&source), Some(expected), "{element}");
        }
    }

    // TASK-1623: アドレス空間が先に決め、要素の型は見ない。
    #[test]
    fn binding_array_buffers_by_address_space() {
        let prefix = "struct S { a: f32 }\nalias E = S;\n";
        for element in ["S", "f32", "E"] {
            for (space, expected) in [
                ("uniform", UniformBuffer),
                ("storage", StorageBuffer),
                ("storage, read_write", StorageBuffer),
            ] {
                let source = format!("{prefix}var<{space}> x: binding_array<{element}, 2>;");
                assert_eq!(one(&source), Some(expected), "{space} {element}");
            }
        }
    }

    // TASK-1623: alias を辿る（変数の型・要素・後ろに宣言した形）。
    #[test]
    fn binding_array_follows_alias() {
        let cases = [
            "alias E = texture_2d<f32>; var x: binding_array<E, 2>;",
            "alias C = texture_2d<f32>; alias B = C; alias E = B; var x: binding_array<E, 2>;",
            "alias A = binding_array<texture_2d<f32>, 2>; var x: A;",
            "alias A = binding_array<E, 2>; alias E = texture_2d<f32>; var x: A;",
            "var x: A; alias A = binding_array<E, 2>; alias E = texture_2d<f32>;",
        ];
        for source in cases {
            assert_eq!(one(source), Some(SampledTexture), "{source}");
        }
    }

    // TASK-1623: 利用者の宣言が組み込みの名前を隠す。
    #[test]
    fn binding_array_user_names_hide_builtins() {
        assert_eq!(
            one("struct sampler { a: f32 }\nvar x: binding_array<sampler, 2>;"),
            None
        );
        assert!(
            classify("struct binding_array { a: f32 }\nvar<private> x: binding_array;").is_empty()
        );
        assert_eq!(
            one("alias sampler = texture_2d<f32>; var x: binding_array<sampler, 2>;"),
            Some(SampledTexture)
        );
    }

    // TASK-1623: 決められない要素は None で返す。
    #[test]
    fn binding_array_undecidable_elements() {
        let cases = [
            "struct S { a: f32 }\nvar x: binding_array<S, 2>;",
            "var x: binding_array<unknown_type, 2>;",
            "var x: binding_array<texture_external, 2>;",
            "var x: binding_array;",
            "var x: binding_array<4>;",
            "var<private> x: binding_array<texture_2d<f32>, 2>;",
            "var<workgroup> x: binding_array<texture_2d<f32>, 2>;",
        ];
        for source in cases {
            assert_eq!(one(source), None, "{source}");
        }
    }

    // TASK-1623: alias の輪。
    #[test]
    fn binding_array_alias_cycles() {
        assert!(classify("alias A = A; var x: A;").is_empty());
        assert!(classify("alias A = B; alias B = A; var x: A;").is_empty());
        assert_eq!(one("alias A = A; var x: binding_array<A, 2>;"), None);
        assert_eq!(
            one("alias A = B; alias B = A; var x: binding_array<A, 2>;"),
            None
        );
    }

    // TASK-1623: 見ないもの。
    #[test]
    fn binding_array_ignored_places() {
        let source = [
            "var a: f32;",
            "var b;",
            "struct S { m: binding_array<sampler, 2> }",
            "fn f(p: binding_array<sampler, 2>) { var<function> l: binding_array<sampler, 2>; }",
        ]
        .join("\n");
        let source = source.as_str();
        assert!(classify(source).is_empty());
    }

    // TASK-1623: 名前の範囲とソースの順。
    #[test]
    fn binding_array_names_and_order() {
        let source = [
            "var<uniform> u: binding_array<f32, 2>;",
            "var s: binding_array<sampler, 2>;",
            "var<storage> b: binding_array<f32, 2>;",
            "var a: binding_array<acceleration_structure, 2>;",
        ]
        .join("\n");
        let source = source.as_str();
        assert_eq!(
            classify(source),
            vec![
                ("u".to_string(), Some(UniformBuffer)),
                ("s".to_string(), Some(SampledTexture)),
                ("b".to_string(), Some(StorageBuffer)),
                ("a".to_string(), Some(AccelerationStructure)),
            ]
        );
    }

    // TASK-1623: 長い鎖と多くの変数でも再帰せず戻る。
    #[test]
    fn binding_array_large_input() {
        let mut source = String::from("alias A0 = binding_array<sampler, 2>;\n");
        for i in 1..10_000 {
            source.push_str(&format!("alias A{i} = A{};\n", i - 1));
        }
        for i in 0..1_000 {
            source.push_str(&format!("var v{i}: A9999;\n"));
        }
        let found = classify(&source);
        assert_eq!(found.len(), 1_000);
        assert!(found.iter().all(|(_, e)| *e == Some(SampledTexture)));
    }

    // TASK-1623: 別のソースを渡しても panic しない。
    #[test]
    fn binding_array_foreign_source_does_not_panic() {
        let source =
            "var x: binding_array<texture_2d<f32>, 2>; var<uniform> y: binding_array<f32, 2>;";
        let unit = parse(source).expect("parse");
        for other in ["", "ab", "あいう", "var"] {
            let _ = binding_array_variables(&unit, other);
        }
    }

    // TASK-1623: 種類ごとの要る機能と順。
    #[test]
    fn binding_array_required_features_literals() {
        let keys = |e: BindingArrayElement| -> Vec<&'static str> {
            e.required_features().iter().map(|k| k.0).collect()
        };
        assert_eq!(keys(SampledTexture), ["feature:TEXTURE_BINDING_ARRAY"]);
        assert_eq!(
            keys(StorageTexture),
            [
                "feature:TEXTURE_BINDING_ARRAY",
                "feature:STORAGE_RESOURCE_BINDING_ARRAY"
            ]
        );
        assert_eq!(keys(UniformBuffer), ["feature:BUFFER_BINDING_ARRAY"]);
        assert_eq!(
            keys(StorageBuffer),
            [
                "feature:BUFFER_BINDING_ARRAY",
                "feature:STORAGE_RESOURCE_BINDING_ARRAY"
            ]
        );
        assert_eq!(
            keys(AccelerationStructure),
            ["feature:ACCELERATION_STRUCTURE_BINDING_ARRAY"]
        );
    }
}
