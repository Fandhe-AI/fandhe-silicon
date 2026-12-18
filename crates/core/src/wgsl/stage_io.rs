//! 入口点の組み込み値と補間の受理の判定（TASK-1625）。feature `wgsl` の裏。
//!
//! 入力は値の名前・ステージ・向き・型と、`enable` の宣言の集合・能力。
//! 名前解決も型検査もせず、状態・ファイル・背後実装に触れない純粋関数で、panic しない。
//! 能力は、段・名前・宣言・ステージ・向き・型・各規則を全部通った後にだけ問い合わせる。

use super::acceptance::{
    EnabledExtensions, Rule, WgslScalar, capability_insufficient, missing_declaration,
    not_recognized, rule_violation,
};
use super::extensions::first_satisfied;
use crate::binding::ShaderStageSet;
use crate::capability::{Capabilities, FeatureId};
use crate::compile_diagnostic::DiagnosticLocation;
use crate::downlevel_key::DOWNLEVEL_MULTISAMPLED_SHADING;
use crate::error::ContractError;
use crate::feature_key::{
    FEATURE_CLIP_DISTANCES, FEATURE_EXPERIMENTAL_MESH_SHADER,
    FEATURE_EXPERIMENTAL_MESH_SHADER_POINTS, FEATURE_EXPERIMENTAL_RAY_TRACING_PIPELINES,
    FEATURE_MULTIVIEW, FEATURE_PRIMITIVE_INDEX, FEATURE_SHADER_BARYCENTRICS,
    FEATURE_SHADER_DRAW_INDEX, FEATURE_SHADER_PER_VERTEX, FEATURE_SUBGROUP,
};

const ENABLE_MESH: &str = "wgpu_mesh_shader";
const ENABLE_RAY_TRACING: &str = "wgpu_ray_tracing_pipeline";
const ENABLE_PER_VERTEX: &str = "wgpu_per_vertex";

/// 入出力の向き。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum StageIoDirection {
    /// 入力。
    Input,
    /// 出力。
    Output,
    /// mesh の頂点の出力。
    MeshVertexOutput,
    /// mesh のプリミティブの出力。
    MeshPrimitiveOutput,
    /// mesh の出力の変数。
    MeshOutputVariable,
}

/// スカラー・ベクトル・行列のどれか。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PlainType {
    /// スカラー。
    Scalar(WgslScalar),
    /// ベクトル。
    Vector {
        /// 成分の数。
        size: u32,
        /// 成分の型。
        scalar: WgslScalar,
    },
    /// 行列。
    Matrix {
        /// 列の数。
        columns: u32,
        /// 行の数。
        rows: u32,
        /// 成分の型。
        scalar: WgslScalar,
    },
}

/// 入出力の型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum StageIoType {
    /// スカラー・ベクトル・行列。
    Plain(PlainType),
    /// 配列。`count` が `None` のときは個数が定まらない。
    Array {
        /// 要素の型。
        element: PlainType,
        /// 個数。
        count: Option<u32>,
    },
    /// 上のどれでもない型。
    Other,
}

/// 組み込み値の使われ方。
///
/// `size` と `has_task_payload` は渡されなければ「不明」で、それを要る規則は拒む側に倒す。
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct BuiltinValueUse<'a> {
    name: &'a str,
    stage: ShaderStageSet,
    direction: StageIoDirection,
    ty: StageIoType,
    workgroup_size: Option<[u32; 3]>,
    has_task_payload: Option<bool>,
    location: Option<DiagnosticLocation>,
}

impl<'a> BuiltinValueUse<'a> {
    /// 値の名前・入口点の段 1 つ・向き・型から作る。
    pub const fn new(
        name: &'a str,
        stage: ShaderStageSet,
        direction: StageIoDirection,
        ty: StageIoType,
    ) -> Self {
        Self {
            name,
            stage,
            direction,
            ty,
            workgroup_size: None,
            has_task_payload: None,
            location: None,
        }
    }

    /// 入口点のワークグループの大きさを付ける。
    pub const fn with_workgroup_size(mut self, size: [u32; 3]) -> Self {
        self.workgroup_size = Some(size);
        self
    }

    /// mesh の入口点が task からの受け渡しを持つかを付ける。
    pub const fn with_task_payload(mut self, has: bool) -> Self {
        self.has_task_payload = Some(has);
        self
    }

    /// 拒否の文言の前に付ける位置を指定する。
    pub const fn at(mut self, location: DiagnosticLocation) -> Self {
        self.location = Some(location);
        self
    }
}

/// 型の照らし方。
#[derive(Clone, Copy)]
enum Shape {
    /// 型が一致すること。
    Exact(StageIoType),
    /// 個数 1〜8 の `f32` の配列。
    ClipArray,
    /// 型を見ない。
    Any,
}

/// 段に依る追加の規則。
#[derive(Clone, Copy)]
enum Extra {
    None,
    /// ワークグループの大きさが渡され、2 つ目と 3 つ目が 1 を超えないこと。
    FlatWorkgroup,
    /// task からの受け渡しが無いと分かっていること。
    NoTaskPayload,
}

/// 値が置ける段と、その段で許す向き。
#[derive(Clone, Copy)]
struct StageRule {
    stages: &'static [ShaderStageSet],
    directions: &'static [StageIoDirection],
    keys: &'static [FeatureId],
    extra: Extra,
}

impl StageRule {
    const fn new(
        stages: &'static [ShaderStageSet],
        directions: &'static [StageIoDirection],
    ) -> Self {
        Self {
            stages,
            directions,
            keys: &[],
            extra: Extra::None,
        }
    }

    const fn keys(mut self, keys: &'static [FeatureId]) -> Self {
        self.keys = keys;
        self
    }

    const fn extra(mut self, extra: Extra) -> Self {
        self.extra = extra;
        self
    }
}

/// 組み込み値の表の 1 行。
struct Row {
    name: &'static str,
    shape: Shape,
    declaration: Option<&'static str>,
    keys: &'static [FeatureId],
    stages: &'static [StageRule],
}

impl Row {
    const fn new(name: &'static str, shape: Shape, stages: &'static [StageRule]) -> Self {
        Self {
            name,
            shape,
            declaration: None,
            keys: &[],
            stages,
        }
    }

    const fn declared(mut self, declaration: &'static str) -> Self {
        self.declaration = Some(declaration);
        self
    }

    const fn keys(mut self, keys: &'static [FeatureId]) -> Self {
        self.keys = keys;
        self
    }
}

const COMPUTE_FAMILY: &[ShaderStageSet] = &[
    ShaderStageSet::COMPUTE,
    ShaderStageSet::TASK,
    ShaderStageSet::MESH,
];
const RAY_FOUR: &[ShaderStageSet] = &[
    ShaderStageSet::RAY_GENERATION,
    ShaderStageSet::ANY_HIT,
    ShaderStageSet::CLOSEST_HIT,
    ShaderStageSet::MISS,
];
const HIT_OR_MISS: &[ShaderStageSet] = &[
    ShaderStageSet::ANY_HIT,
    ShaderStageSet::CLOSEST_HIT,
    ShaderStageSet::MISS,
];
const ANY_CLOSEST: &[ShaderStageSet] = &[ShaderStageSet::ANY_HIT, ShaderStageSet::CLOSEST_HIT];

use StageIoDirection::{Input, MeshOutputVariable, MeshPrimitiveOutput, MeshVertexOutput, Output};

const IN: &[StageIoDirection] = &[Input];
const OUT: &[StageIoDirection] = &[Output];
const MESH_OUT: &[StageIoDirection] = &[MeshVertexOutput, MeshPrimitiveOutput];
const MESH_PRIM: &[StageIoDirection] = &[MeshPrimitiveOutput];
const MESH_VAR: &[StageIoDirection] = &[MeshOutputVariable];

const fn scalar(s: WgslScalar) -> Shape {
    Shape::Exact(StageIoType::Plain(PlainType::Scalar(s)))
}

const fn vector(size: u32, s: WgslScalar) -> Shape {
    Shape::Exact(StageIoType::Plain(PlainType::Vector { size, scalar: s }))
}

const U32: Shape = scalar(WgslScalar::U32);
const VEC3_U32: Shape = vector(3, WgslScalar::U32);
const VEC3_F32: Shape = vector(3, WgslScalar::F32);

const COMPUTE_IN: &[StageRule] = &[StageRule::new(COMPUTE_FAMILY, IN)];
const COMPUTE_SIZED: &[StageRule] =
    &[StageRule::new(COMPUTE_FAMILY, IN).extra(Extra::FlatWorkgroup)];
const SUBGROUP: &[FeatureId] = &[FEATURE_SUBGROUP];

/// compute 系の値。
static COMPUTE_VALUES: [Row; 9] = [
    Row::new("global_invocation_id", VEC3_U32, COMPUTE_IN),
    Row::new("local_invocation_id", VEC3_U32, COMPUTE_IN),
    Row::new("workgroup_id", VEC3_U32, COMPUTE_IN),
    Row::new("num_workgroups", VEC3_U32, COMPUTE_IN),
    Row::new("local_invocation_index", U32, COMPUTE_IN),
    Row::new("num_subgroups", U32, COMPUTE_IN).keys(SUBGROUP),
    Row::new("subgroup_id", U32, COMPUTE_SIZED).keys(SUBGROUP),
    Row::new(
        "subgroup_size",
        U32,
        &[
            StageRule::new(COMPUTE_FAMILY, IN),
            StageRule::new(RAY_FOUR, IN),
        ],
    )
    .keys(SUBGROUP),
    Row::new(
        "subgroup_invocation_id",
        U32,
        &[
            StageRule::new(COMPUTE_FAMILY, IN).extra(Extra::FlatWorkgroup),
            StageRule::new(RAY_FOUR, IN),
        ],
    )
    .keys(SUBGROUP),
];

/// 描画の段などの値。
static RENDER_VALUES: [Row; 13] = [
    Row::new(
        "position",
        vector(4, WgslScalar::F32),
        &[
            StageRule::new(&[ShaderStageSet::VERTEX], OUT),
            StageRule::new(&[ShaderStageSet::MESH], MESH_OUT),
            StageRule::new(&[ShaderStageSet::FRAGMENT], IN),
        ],
    ),
    Row::new(
        "vertex_index",
        U32,
        &[StageRule::new(&[ShaderStageSet::VERTEX], IN)],
    ),
    Row::new(
        "instance_index",
        U32,
        &[StageRule::new(
            &[
                ShaderStageSet::VERTEX,
                ShaderStageSet::ANY_HIT,
                ShaderStageSet::CLOSEST_HIT,
            ],
            IN,
        )],
    ),
    Row::new(
        "front_facing",
        scalar(WgslScalar::Bool),
        &[StageRule::new(&[ShaderStageSet::FRAGMENT], IN)],
    ),
    Row::new(
        "frag_depth",
        scalar(WgslScalar::F32),
        &[StageRule::new(&[ShaderStageSet::FRAGMENT], OUT)],
    ),
    Row::new(
        "sample_mask",
        U32,
        &[StageRule::new(
            &[ShaderStageSet::FRAGMENT],
            &[Input, Output],
        )],
    ),
    Row::new(
        "sample_index",
        U32,
        &[StageRule::new(&[ShaderStageSet::FRAGMENT], IN)],
    )
    .keys(&[DOWNLEVEL_MULTISAMPLED_SHADING]),
    Row::new(
        "view_index",
        U32,
        &[StageRule::new(
            &[
                ShaderStageSet::VERTEX,
                ShaderStageSet::FRAGMENT,
                ShaderStageSet::TASK,
                ShaderStageSet::MESH,
            ],
            IN,
        )],
    )
    .keys(&[FEATURE_MULTIVIEW]),
    Row::new(
        "primitive_index",
        U32,
        &[
            StageRule::new(&[ShaderStageSet::FRAGMENT], IN).keys(&[FEATURE_PRIMITIVE_INDEX]),
            StageRule::new(ANY_CLOSEST, IN),
            StageRule::new(&[ShaderStageSet::MESH], MESH_PRIM).keys(&[FEATURE_PRIMITIVE_INDEX]),
        ],
    )
    .declared("primitive_index"),
    Row::new(
        "draw_index",
        U32,
        &[
            StageRule::new(&[ShaderStageSet::VERTEX, ShaderStageSet::TASK], IN),
            StageRule::new(&[ShaderStageSet::MESH], IN).extra(Extra::NoTaskPayload),
        ],
    )
    .declared("draw_index")
    .keys(&[FEATURE_SHADER_DRAW_INDEX]),
    Row::new(
        "clip_distances",
        Shape::ClipArray,
        &[
            StageRule::new(&[ShaderStageSet::VERTEX], OUT),
            StageRule::new(&[ShaderStageSet::MESH], MESH_OUT),
        ],
    )
    .declared("clip_distances")
    .keys(&[FEATURE_CLIP_DISTANCES]),
    Row::new(
        "barycentric",
        VEC3_F32,
        &[StageRule::new(&[ShaderStageSet::FRAGMENT], IN)],
    )
    .keys(&[FEATURE_SHADER_BARYCENTRICS]),
    Row::new(
        "barycentric_no_perspective",
        VEC3_F32,
        &[StageRule::new(&[ShaderStageSet::FRAGMENT], IN)],
    )
    .keys(&[FEATURE_SHADER_BARYCENTRICS]),
];

const MESH_KEYS: &[FeatureId] = &[FEATURE_EXPERIMENTAL_MESH_SHADER];
const MESH_POINT_KEYS: &[FeatureId] = &[
    FEATURE_EXPERIMENTAL_MESH_SHADER,
    FEATURE_EXPERIMENTAL_MESH_SHADER_POINTS,
];
const MESH_PRIM_RULE: &[StageRule] = &[StageRule::new(&[ShaderStageSet::MESH], MESH_PRIM)];
const MESH_VAR_RULE: &[StageRule] = &[StageRule::new(&[ShaderStageSet::MESH], MESH_VAR)];

/// mesh shader の値。`vertices`・`primitives` は型を見ない。
static MESH_VALUES: [Row; 9] = [
    Row::new("cull_primitive", scalar(WgslScalar::Bool), MESH_PRIM_RULE)
        .declared(ENABLE_MESH)
        .keys(MESH_KEYS),
    Row::new("point_index", U32, MESH_PRIM_RULE)
        .declared(ENABLE_MESH)
        .keys(MESH_POINT_KEYS),
    Row::new("line_indices", vector(2, WgslScalar::U32), MESH_PRIM_RULE)
        .declared(ENABLE_MESH)
        .keys(MESH_KEYS),
    Row::new("triangle_indices", VEC3_U32, MESH_PRIM_RULE)
        .declared(ENABLE_MESH)
        .keys(MESH_KEYS),
    Row::new(
        "mesh_task_size",
        VEC3_U32,
        &[StageRule::new(&[ShaderStageSet::TASK], OUT)],
    )
    .declared(ENABLE_MESH)
    .keys(MESH_KEYS),
    Row::new("vertex_count", U32, MESH_VAR_RULE)
        .declared(ENABLE_MESH)
        .keys(MESH_KEYS),
    Row::new("primitive_count", U32, MESH_VAR_RULE)
        .declared(ENABLE_MESH)
        .keys(MESH_KEYS),
    Row::new("vertices", Shape::Any, MESH_VAR_RULE)
        .declared(ENABLE_MESH)
        .keys(MESH_KEYS),
    Row::new("primitives", Shape::Any, MESH_VAR_RULE)
        .declared(ENABLE_MESH)
        .keys(MESH_KEYS),
];

const RAY_KEYS: &[FeatureId] = &[FEATURE_EXPERIMENTAL_RAY_TRACING_PIPELINES];
const RAY_FOUR_RULE: &[StageRule] = &[StageRule::new(RAY_FOUR, IN)];
const HIT_MISS_RULE: &[StageRule] = &[StageRule::new(HIT_OR_MISS, IN)];
const HIT_RULE: &[StageRule] = &[StageRule::new(ANY_CLOSEST, IN)];

const fn ray(name: &'static str, shape: Shape, stages: &'static [StageRule]) -> Row {
    Row::new(name, shape, stages)
        .declared(ENABLE_RAY_TRACING)
        .keys(RAY_KEYS)
}

/// レイトレーシングの値。
static RAY_VALUES: [Row; 13] = [
    ray("ray_invocation_id", VEC3_U32, RAY_FOUR_RULE),
    ray("num_ray_invocations", VEC3_U32, RAY_FOUR_RULE),
    ray("world_ray_origin", VEC3_F32, HIT_MISS_RULE),
    ray("world_ray_direction", VEC3_F32, HIT_MISS_RULE),
    ray("ray_t_min", scalar(WgslScalar::F32), HIT_MISS_RULE),
    ray("ray_t_current_max", scalar(WgslScalar::F32), HIT_MISS_RULE),
    ray("instance_custom_data", U32, HIT_RULE),
    ray("geometry_index", U32, HIT_RULE),
    ray("hit_kind", U32, HIT_RULE),
    ray("object_ray_origin", VEC3_F32, HIT_RULE),
    ray("object_ray_direction", VEC3_F32, HIT_RULE),
    ray(
        "object_to_world",
        Shape::Exact(StageIoType::Plain(PlainType::Matrix {
            columns: 4,
            rows: 3,
            scalar: WgslScalar::F32,
        })),
        HIT_RULE,
    ),
    ray(
        "world_to_object",
        Shape::Exact(StageIoType::Plain(PlainType::Matrix {
            columns: 4,
            rows: 3,
            scalar: WgslScalar::F32,
        })),
        HIT_RULE,
    ),
];

/// 表の 4 群。
fn groups() -> [&'static [Row]; 4] {
    [&COMPUTE_VALUES, &RENDER_VALUES, &MESH_VALUES, &RAY_VALUES]
}

fn lookup(name: &str) -> Option<&'static Row> {
    groups()
        .into_iter()
        .flat_map(|g| g.iter())
        .find(|r| r.name == name)
}

fn type_matches(shape: Shape, ty: StageIoType) -> bool {
    match shape {
        Shape::Any => true,
        Shape::Exact(expected) => expected == ty,
        Shape::ClipArray => matches!(
            ty,
            StageIoType::Array {
                element: PlainType::Scalar(WgslScalar::F32),
                count: Some(1..=8),
            }
        ),
    }
}

/// 能力の鍵を 1 つずつ照らし、最初の不足を拒否にする。
fn check_keys<C: Capabilities + ?Sized>(
    word: &str,
    keys: &[FeatureId],
    caps: &C,
    location: Option<DiagnosticLocation>,
) -> Result<(), ContractError> {
    for key in keys {
        first_satisfied(std::slice::from_ref(key), caps)
            .map_err(|seen| capability_insufficient(word, &seen, location))?;
    }
    Ok(())
}

/// 組み込み値の使われ方を受理表に照らす。
///
/// 照らす順は、表に無い名前、入口点の段の数（1 つだけ。`stage`）、`enable` の宣言、
/// ステージ（`stage`）、向き（`direction`）、型（`type`）、ワークグループの大きさ
/// （`workgroup size`）と task からの受け渡し（`task payload`）、能力。
/// 最初に外れた 1 件だけを返す。能力は、それより前の規則を全部通った後にだけ問い合わせる。
/// `vertices`・`primitives` は型を見ない。`requires` の宣言は見ない。
///
/// ワークグループの大きさを要る値は、大きさが渡されないか、2 つ目か 3 つ目が 1 を超えると拒む。
/// task からの受け渡しを要る値は、受け渡しが無いと渡されないと拒む。
///
/// # Errors
///
/// 拒否は `ContractError::ArtifactRejected`（`kind` は `"wgsl"`）で返す。
/// `reason` は位置があれば `<行>:<列>: ` で始まる。
pub fn check_builtin_value<C: Capabilities + ?Sized>(
    value: &BuiltinValueUse<'_>,
    enabled: &EnabledExtensions,
    caps: &C,
) -> Result<(), ContractError> {
    let location = value.location;
    let Some(row) = lookup(value.name) else {
        return Err(not_recognized(value.name, location));
    };
    if value.stage.bits().count_ones() != 1 {
        return Err(rule_violation(row.name, Rule::Stage, location));
    }
    if let Some(declaration) = row.declaration
        && !enabled.contains(declaration)
    {
        return Err(missing_declaration(row.name, &[declaration], location));
    }
    let Some(stage) = row.stages.iter().find(|r| r.stages.contains(&value.stage)) else {
        return Err(rule_violation(row.name, Rule::Stage, location));
    };
    if !stage.directions.contains(&value.direction) {
        return Err(rule_violation(row.name, Rule::Direction, location));
    }
    if !type_matches(row.shape, value.ty) {
        return Err(rule_violation(row.name, Rule::Type, location));
    }
    match stage.extra {
        Extra::None => {}
        Extra::FlatWorkgroup => {
            let flat = matches!(value.workgroup_size, Some([_, y, z]) if y <= 1 && z <= 1);
            if !flat {
                return Err(rule_violation(row.name, Rule::WorkgroupSize, location));
            }
        }
        Extra::NoTaskPayload => {
            if value.has_task_payload != Some(false) {
                return Err(rule_violation(row.name, Rule::TaskPayload, location));
            }
        }
    }
    check_keys(row.name, row.keys, caps, location)?;
    check_keys(row.name, stage.keys, caps, location)
}

/// 補間の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Interpolation {
    /// `perspective`。
    Perspective,
    /// `linear`。
    Linear,
    /// `flat`。
    Flat,
    /// `per_vertex`。
    PerVertex,
}

impl Interpolation {
    /// WGSL の綴りから引く。大文字と小文字を区別する完全一致で、表に無い綴りは `None`。
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "perspective" => Self::Perspective,
            "linear" => Self::Linear,
            "flat" => Self::Flat,
            "per_vertex" => Self::PerVertex,
            _ => return None,
        })
    }

    #[cfg(test)]
    fn name(self) -> &'static str {
        match self {
            Self::Perspective => "perspective",
            Self::Linear => "linear",
            Self::Flat => "flat",
            Self::PerVertex => "per_vertex",
        }
    }
}

/// 補間のサンプリング。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum InterpolationSampling {
    /// `center`。
    Center,
    /// `centroid`。
    Centroid,
    /// `sample`。
    Sample,
    /// `first`。
    First,
    /// `either`。
    Either,
}

impl InterpolationSampling {
    /// WGSL の綴りから引く。大文字と小文字を区別する完全一致で、表に無い綴りは `None`。
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "center" => Self::Center,
            "centroid" => Self::Centroid,
            "sample" => Self::Sample,
            "first" => Self::First,
            "either" => Self::Either,
            _ => return None,
        })
    }

    #[cfg(test)]
    fn name(self) -> &'static str {
        match self {
            Self::Center => "center",
            Self::Centroid => "centroid",
            Self::Sample => "sample",
            Self::First => "first",
            Self::Either => "either",
        }
    }
}

/// 補間の使われ方。
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct InterpolationUse {
    stage: ShaderStageSet,
    direction: StageIoDirection,
    ty: StageIoType,
    interpolation: Option<Interpolation>,
    sampling: Option<InterpolationSampling>,
    location: Option<DiagnosticLocation>,
}

impl InterpolationUse {
    /// 入口点の段 1 つ・向き・型から作る。補間とサンプリングは持たない。
    pub const fn new(stage: ShaderStageSet, direction: StageIoDirection, ty: StageIoType) -> Self {
        Self {
            stage,
            direction,
            ty,
            interpolation: None,
            sampling: None,
            location: None,
        }
    }

    /// 補間の種類を付ける。
    pub const fn with_interpolation(mut self, interpolation: Interpolation) -> Self {
        self.interpolation = Some(interpolation);
        self
    }

    /// サンプリングを付ける。
    pub const fn with_sampling(mut self, sampling: InterpolationSampling) -> Self {
        self.sampling = Some(sampling);
        self
    }

    /// 拒否の文言の前に付ける位置を指定する。
    pub const fn at(mut self, location: DiagnosticLocation) -> Self {
        self.location = Some(location);
        self
    }
}

/// 拒否の文言の語。行は補間（なし・perspective・linear・flat・per_vertex）、列はサンプリング
/// （なし・center・centroid・sample・first・either）。
static WORDS: [[&str; 6]; 5] = [
    [
        "interpolate",
        "interpolate, center",
        "interpolate, centroid",
        "interpolate, sample",
        "interpolate, first",
        "interpolate, either",
    ],
    [
        "perspective",
        "perspective, center",
        "perspective, centroid",
        "perspective, sample",
        "perspective, first",
        "perspective, either",
    ],
    [
        "linear",
        "linear, center",
        "linear, centroid",
        "linear, sample",
        "linear, first",
        "linear, either",
    ],
    [
        "flat",
        "flat, center",
        "flat, centroid",
        "flat, sample",
        "flat, first",
        "flat, either",
    ],
    [
        "per_vertex",
        "per_vertex, center",
        "per_vertex, centroid",
        "per_vertex, sample",
        "per_vertex, first",
        "per_vertex, either",
    ],
];

fn interpolation_word(
    interpolation: Option<Interpolation>,
    sampling: Option<InterpolationSampling>,
) -> &'static str {
    let row = match interpolation {
        None => 0,
        Some(Interpolation::Perspective) => 1,
        Some(Interpolation::Linear) => 2,
        Some(Interpolation::Flat) => 3,
        Some(Interpolation::PerVertex) => 4,
    };
    let column = match sampling {
        None => 0,
        Some(InterpolationSampling::Center) => 1,
        Some(InterpolationSampling::Centroid) => 2,
        Some(InterpolationSampling::Sample) => 3,
        Some(InterpolationSampling::First) => 4,
        Some(InterpolationSampling::Either) => 5,
    };
    WORDS
        .get(row)
        .and_then(|r| r.get(column))
        .copied()
        .unwrap_or("interpolate")
}

/// 型の成分の数値型。スカラーとベクトルだけが持つ。
fn component(ty: StageIoType) -> Option<WgslScalar> {
    plain_component(match ty {
        StageIoType::Plain(plain) => plain,
        _ => return None,
    })
}

/// スカラーと、成分数が 2〜4 のベクトルの数値型。
fn plain_component(ty: PlainType) -> Option<WgslScalar> {
    match ty {
        PlainType::Scalar(scalar) => Some(scalar),
        PlainType::Vector {
            size: 2..=4,
            scalar,
        } => Some(scalar),
        _ => None,
    }
}

fn is_integer(scalar: WgslScalar) -> bool {
    matches!(
        scalar,
        WgslScalar::I32
            | WgslScalar::U32
            | WgslScalar::I16
            | WgslScalar::U16
            | WgslScalar::I64
            | WgslScalar::U64
    )
}

/// 補間の組が通るか。
fn pair_allowed(
    interpolation: Option<Interpolation>,
    sampling: Option<InterpolationSampling>,
) -> bool {
    use InterpolationSampling::{Center, Centroid, Either, First, Sample};
    match (interpolation, sampling) {
        (None, None) => true,
        (None, Some(_)) => false,
        (Some(Interpolation::Perspective | Interpolation::Linear), s) => {
            matches!(s, None | Some(Center | Centroid | Sample))
        }
        (Some(Interpolation::Flat), s) => matches!(s, None | Some(First | Either)),
        (Some(Interpolation::PerVertex), s) => s.is_none(),
    }
}

/// 補間の使われ方を受理表に照らす。
///
/// 照らす順は、入口点の段の数（1 つだけ。`stage`）、`per_vertex` の宣言、
/// `per_vertex` のステージ（fragment だけ。`stage`）と向き（入力だけ。`direction`）、
/// 型（`type`）、補間の組（`interpolation`）、能力。最初に外れた 1 件だけを返す。
/// 能力は、それより前の規則を全部通った後にだけ問い合わせる。
///
/// `per_vertex` は個数 3 の配列で、要素がスカラーか成分数 2〜4 のベクトル（成分は `bool` 以外）のものだけを通す。ほかの補間では、成分が `bool`・行列・配列・
/// それ以外の型なら拒む。頂点の出力・mesh の頂点とプリミティブの出力・fragment の入力では、
/// 成分が整数なら `flat` を要る（補間が無くても拒む）。それ以外の所では組と能力だけを照らす。
/// 補間が無くサンプリングだけがあるときも拒む。
///
/// # Errors
///
/// 拒否は `ContractError::ArtifactRejected`（`kind` は `"wgsl"`）で返す。
/// `reason` は位置があれば `<行>:<列>: ` で始まる。
pub fn check_interpolation<C: Capabilities + ?Sized>(
    value: &InterpolationUse,
    enabled: &EnabledExtensions,
    caps: &C,
) -> Result<(), ContractError> {
    let location = value.location;
    let word = interpolation_word(value.interpolation, value.sampling);
    if value.stage.bits().count_ones() != 1 {
        return Err(rule_violation(word, Rule::Stage, location));
    }
    let per_vertex = value.interpolation == Some(Interpolation::PerVertex);
    if per_vertex {
        if !enabled.contains(ENABLE_PER_VERTEX) {
            return Err(missing_declaration(word, &[ENABLE_PER_VERTEX], location));
        }
        if value.stage != ShaderStageSet::FRAGMENT {
            return Err(rule_violation(word, Rule::Stage, location));
        }
        if value.direction != Input {
            return Err(rule_violation(word, Rule::Direction, location));
        }
        let valid = matches!(
            value.ty,
            StageIoType::Array { element, count: Some(3) }
                if plain_component(element).is_some_and(|s| s != WgslScalar::Bool)
        );
        if !valid {
            return Err(rule_violation(word, Rule::Type, location));
        }
    } else if component(value.ty).is_none_or(|s| s == WgslScalar::Bool) {
        return Err(rule_violation(word, Rule::Type, location));
    }
    if !pair_allowed(value.interpolation, value.sampling) {
        return Err(rule_violation(word, Rule::Interpolation, location));
    }
    let needs_interpolation = match value.direction {
        Output => value.stage == ShaderStageSet::VERTEX,
        MeshVertexOutput | MeshPrimitiveOutput => value.stage == ShaderStageSet::MESH,
        Input => value.stage == ShaderStageSet::FRAGMENT,
        MeshOutputVariable => false,
    };
    if needs_interpolation
        && !per_vertex
        && component(value.ty).is_some_and(is_integer)
        && value.interpolation != Some(Interpolation::Flat)
    {
        return Err(rule_violation(word, Rule::Interpolation, location));
    }
    if matches!(
        value.interpolation,
        Some(Interpolation::Perspective | Interpolation::Linear)
    ) && value.sampling == Some(InterpolationSampling::Sample)
    {
        check_keys(word, &[DOWNLEVEL_MULTISAMPLED_SHADING], caps, location)?;
    }
    if per_vertex {
        check_keys(word, &[FEATURE_SHADER_PER_VERTEX], caps, location)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{CapabilityLevel, LimitsTable};
    use crate::texture_format::TextureFormat;
    use crate::texture_format_features::TextureFormatFeatures;
    use crate::wgsl::parse_source;
    use std::cell::Cell;

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: 0,
        max_dispatch_dims: [0, 0, 0],
        max_texture_size: 0,
    };

    /// 全部 `S2` を返し、`off` の鍵だけを外せる能力。問合せの回数を数える。
    struct Caps {
        off: Vec<FeatureId>,
        queries: Cell<u32>,
    }

    impl Caps {
        fn new() -> Self {
            Self {
                off: Vec::new(),
                queries: Cell::new(0),
            }
        }
    }

    impl Capabilities for Caps {
        fn query(&self, feature: FeatureId) -> CapabilityLevel {
            self.queries.set(self.queries.get() + 1);
            if self.off.contains(&feature) {
                CapabilityLevel::S0
            } else {
                CapabilityLevel::S2
            }
        }

        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }

        fn texture_format_features(&self, _: TextureFormat) -> TextureFormatFeatures {
            TextureFormatFeatures::capture_failed()
        }
    }

    fn reason(error: ContractError) -> String {
        match error {
            ContractError::ArtifactRejected { reason, .. } => reason,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn enabled(source: &str) -> EnabledExtensions {
        EnabledExtensions::from_unit(&parse_source(source).unwrap(), source)
    }

    fn u32_ty() -> StageIoType {
        StageIoType::Plain(PlainType::Scalar(WgslScalar::U32))
    }

    // TASK-1625
    #[test]
    fn value_table_has_forty_four_distinct_names() {
        let sizes: Vec<usize> = groups().iter().map(|g| g.len()).collect();
        assert_eq!(sizes, [9, 13, 9, 13]);
        let names: Vec<&str> = groups()
            .into_iter()
            .flat_map(|g| g.iter().map(|r| r.name))
            .collect();
        assert_eq!(names.len(), 44);
        for (i, name) in names.iter().enumerate() {
            assert!(!names[..i].contains(name), "{name}");
        }
    }

    // TASK-1625
    #[test]
    fn interpolation_names_round_trip() {
        for i in [
            Interpolation::Perspective,
            Interpolation::Linear,
            Interpolation::Flat,
            Interpolation::PerVertex,
        ] {
            assert_eq!(Interpolation::from_name(i.name()), Some(i));
        }
        for s in [
            InterpolationSampling::Center,
            InterpolationSampling::Centroid,
            InterpolationSampling::Sample,
            InterpolationSampling::First,
            InterpolationSampling::Either,
        ] {
            assert_eq!(InterpolationSampling::from_name(s.name()), Some(s));
        }
        for name in ["", "Flat", "PERSPECTIVE", "per-vertex", "center "] {
            assert_eq!(Interpolation::from_name(name), None, "{name:?}");
            assert_eq!(InterpolationSampling::from_name(name), None, "{name:?}");
        }
    }

    // TASK-1625
    #[test]
    fn stage_count_is_checked_before_capabilities() {
        let caps = Caps::new();
        let on = enabled("");
        for stage in [
            ShaderStageSet::NONE,
            ShaderStageSet::COMPUTE | ShaderStageSet::TASK,
        ] {
            let v = BuiltinValueUse::new(
                "local_invocation_index",
                stage,
                StageIoDirection::Input,
                u32_ty(),
            );
            let text = reason(check_builtin_value(&v, &on, &caps).unwrap_err());
            assert!(text.ends_with("local_invocation_index: stage"), "{text}");
        }
        assert_eq!(caps.queries.get(), 0);
    }

    // TASK-1625
    #[test]
    fn unknown_name_is_not_recognized() {
        let caps = Caps::new();
        let v = BuiltinValueUse::new(
            "no_such",
            ShaderStageSet::NONE,
            StageIoDirection::Input,
            u32_ty(),
        );
        let text = reason(check_builtin_value(&v, &enabled(""), &caps).unwrap_err());
        assert!(
            text.ends_with("language item not recognized: no_such"),
            "{text}"
        );
        assert_eq!(caps.queries.get(), 0);
    }

    // TASK-1625
    #[test]
    fn accepted_and_rejected_basics() {
        let caps = Caps::new();
        let on = enabled("");
        let ok = BuiltinValueUse::new(
            "vertex_index",
            ShaderStageSet::VERTEX,
            StageIoDirection::Input,
            u32_ty(),
        );
        assert!(check_builtin_value(&ok, &on, &caps).is_ok());
        let wrong_dir = BuiltinValueUse::new(
            "vertex_index",
            ShaderStageSet::VERTEX,
            StageIoDirection::Output,
            u32_ty(),
        );
        let text = reason(check_builtin_value(&wrong_dir, &on, &caps).unwrap_err());
        assert!(text.ends_with("vertex_index: direction"), "{text}");
        let sized = BuiltinValueUse::new(
            "subgroup_id",
            ShaderStageSet::COMPUTE,
            StageIoDirection::Input,
            u32_ty(),
        );
        let text = reason(check_builtin_value(&sized, &on, &caps).unwrap_err());
        assert!(text.ends_with("subgroup_id: workgroup size"), "{text}");
        assert!(check_builtin_value(&sized.with_workgroup_size([64, 1, 1]), &on, &caps).is_ok());
    }

    // TASK-1625
    #[test]
    fn per_vertex_needs_declaration_and_array_of_three() {
        let caps = Caps::new();
        let array = |n| StageIoType::Array {
            element: PlainType::Scalar(WgslScalar::F32),
            count: Some(n),
        };
        let base =
            InterpolationUse::new(ShaderStageSet::FRAGMENT, StageIoDirection::Input, array(3))
                .with_interpolation(Interpolation::PerVertex);
        let text = reason(check_interpolation(&base, &enabled(""), &caps).unwrap_err());
        assert!(
            text.ends_with("per_vertex: enable wgpu_per_vertex"),
            "{text}"
        );
        let on = enabled("enable wgpu_per_vertex;");
        assert!(check_interpolation(&base, &on, &caps).is_ok());
        let bad =
            InterpolationUse::new(ShaderStageSet::FRAGMENT, StageIoDirection::Input, array(2))
                .with_interpolation(Interpolation::PerVertex);
        let text = reason(check_interpolation(&bad, &on, &caps).unwrap_err());
        assert!(text.ends_with("per_vertex: type"), "{text}");
    }

    // TASK-1625
    #[test]
    fn rejection_reason_starts_with_line_and_column() {
        let caps = Caps::new();
        let on = enabled("");
        let at = DiagnosticLocation::new(3, 7, 20, 4);
        let v = BuiltinValueUse::new(
            "no_such",
            ShaderStageSet::NONE,
            StageIoDirection::Input,
            u32_ty(),
        )
        .at(at);
        let text = reason(check_builtin_value(&v, &on, &caps).unwrap_err());
        assert!(text.starts_with("3:7: "), "{text}");
        let i = InterpolationUse::new(ShaderStageSet::FRAGMENT, StageIoDirection::Input, u32_ty())
            .at(at);
        let text = reason(check_interpolation(&i, &on, &caps).unwrap_err());
        assert!(text.starts_with("3:7: "), "{text}");
    }

    // TASK-1625
    #[test]
    fn integer_fragment_input_needs_flat() {
        let caps = Caps::new();
        let on = enabled("");
        let base =
            InterpolationUse::new(ShaderStageSet::FRAGMENT, StageIoDirection::Input, u32_ty());
        let text = reason(check_interpolation(&base, &on, &caps).unwrap_err());
        assert!(text.ends_with("interpolate: interpolation"), "{text}");
        let flat = base.with_interpolation(Interpolation::Flat);
        assert!(check_interpolation(&flat, &on, &caps).is_ok());
    }

    fn caps_without(off: &[FeatureId]) -> Caps {
        Caps {
            off: off.to_vec(),
            queries: Cell::new(0),
        }
    }

    fn vec_ty(size: u32, scalar: WgslScalar) -> StageIoType {
        StageIoType::Plain(PlainType::Vector { size, scalar })
    }

    // TASK-1625
    #[test]
    fn missing_capability_rejects_builtin_values() {
        let on = enabled("enable primitive_index; enable wgpu_mesh_shader;");
        let cases = [
            (
                "primitive_index",
                ShaderStageSet::FRAGMENT,
                Input,
                FEATURE_PRIMITIVE_INDEX,
            ),
            (
                "primitive_index",
                ShaderStageSet::MESH,
                MeshPrimitiveOutput,
                FEATURE_PRIMITIVE_INDEX,
            ),
            (
                "point_index",
                ShaderStageSet::MESH,
                MeshPrimitiveOutput,
                FEATURE_EXPERIMENTAL_MESH_SHADER,
            ),
            (
                "point_index",
                ShaderStageSet::MESH,
                MeshPrimitiveOutput,
                FEATURE_EXPERIMENTAL_MESH_SHADER_POINTS,
            ),
            (
                "sample_index",
                ShaderStageSet::FRAGMENT,
                Input,
                DOWNLEVEL_MULTISAMPLED_SHADING,
            ),
        ];
        for (name, stage, direction, key) in cases {
            let v = BuiltinValueUse::new(name, stage, direction, u32_ty());
            assert!(
                check_builtin_value(&v, &on, &caps_without(&[])).is_ok(),
                "{name}"
            );
            let caps = caps_without(&[key]);
            let text = reason(check_builtin_value(&v, &on, &caps).unwrap_err());
            assert!(
                text.contains(&format!("language item not supported by device: {name}")),
                "{text}"
            );
            assert!(caps.queries.get() >= 1);
        }
        // 段の規則の能力は、段に当たる規則だけが問い合わせる。
        let v = BuiltinValueUse::new(
            "primitive_index",
            ShaderStageSet::CLOSEST_HIT,
            Input,
            u32_ty(),
        );
        assert!(check_builtin_value(&v, &on, &caps_without(&[FEATURE_PRIMITIVE_INDEX])).is_ok());
    }

    // TASK-1625
    #[test]
    fn point_index_asks_mesh_key_before_points_key() {
        let on = enabled("enable wgpu_mesh_shader;");
        let v = BuiltinValueUse::new(
            "point_index",
            ShaderStageSet::MESH,
            MeshPrimitiveOutput,
            u32_ty(),
        );
        let caps = caps_without(&[FEATURE_EXPERIMENTAL_MESH_SHADER]);
        assert!(check_builtin_value(&v, &on, &caps).is_err());
        assert_eq!(caps.queries.get(), 1);
        let caps = caps_without(&[FEATURE_EXPERIMENTAL_MESH_SHADER_POINTS]);
        assert!(check_builtin_value(&v, &on, &caps).is_err());
        assert_eq!(caps.queries.get(), 2);
    }

    // TASK-1625
    #[test]
    fn capability_is_not_queried_after_earlier_rejection() {
        let on = enabled("");
        let caps = caps_without(&[DOWNLEVEL_MULTISAMPLED_SHADING]);
        let v = BuiltinValueUse::new("sample_index", ShaderStageSet::FRAGMENT, Output, u32_ty());
        let text = reason(check_builtin_value(&v, &on, &caps).unwrap_err());
        assert!(text.ends_with("sample_index: direction"), "{text}");
        assert_eq!(caps.queries.get(), 0);
    }

    // TASK-1625
    #[test]
    fn builtin_value_rejection_paths() {
        let caps = Caps::new();
        let none = enabled("");
        let mesh = enabled("enable wgpu_mesh_shader;");
        let clip = enabled("enable clip_distances;");
        let ends = |v: &BuiltinValueUse<'_>, on: &EnabledExtensions, tail: &str| {
            let text = reason(check_builtin_value(v, on, &caps).unwrap_err());
            assert!(text.ends_with(tail), "{text}");
        };
        // 宣言の不足。
        let v = BuiltinValueUse::new("primitive_index", ShaderStageSet::FRAGMENT, Input, u32_ty());
        ends(&v, &none, "primitive_index: enable primitive_index");
        let v = BuiltinValueUse::new(
            "cull_primitive",
            ShaderStageSet::MESH,
            MeshPrimitiveOutput,
            scalar_ty(WgslScalar::Bool),
        );
        ends(&v, &none, "cull_primitive: enable wgpu_mesh_shader");
        // 型の不一致。
        let v = BuiltinValueUse::new(
            "vertex_index",
            ShaderStageSet::VERTEX,
            Input,
            scalar_ty(WgslScalar::I32),
        );
        ends(&v, &none, "vertex_index: type");
        let v = BuiltinValueUse::new(
            "triangle_indices",
            ShaderStageSet::MESH,
            MeshPrimitiveOutput,
            vec_ty(2, WgslScalar::U32),
        );
        ends(&v, &mesh, "triangle_indices: type");
        // clip_distances の配列の境界。
        let arr = |count| StageIoType::Array {
            element: PlainType::Scalar(WgslScalar::F32),
            count,
        };
        for count in [Some(1), Some(8)] {
            let v =
                BuiltinValueUse::new("clip_distances", ShaderStageSet::VERTEX, Output, arr(count));
            assert!(check_builtin_value(&v, &clip, &caps).is_ok(), "{count:?}");
        }
        for count in [Some(0), Some(9), None] {
            let v =
                BuiltinValueUse::new("clip_distances", ShaderStageSet::VERTEX, Output, arr(count));
            ends(&v, &clip, "clip_distances: type");
        }
        let v = BuiltinValueUse::new(
            "clip_distances",
            ShaderStageSet::VERTEX,
            Output,
            StageIoType::Array {
                element: PlainType::Scalar(WgslScalar::U32),
                count: Some(2),
            },
        );
        ends(&v, &clip, "clip_distances: type");
        // position と clip_distances は mesh の頂点とプリミティブの出力の両方で受ける。
        let v4 = vec_ty(4, WgslScalar::F32);
        let v = BuiltinValueUse::new("position", ShaderStageSet::MESH, MeshVertexOutput, v4);
        assert!(check_builtin_value(&v, &none, &caps).is_ok());
        let v = BuiltinValueUse::new("position", ShaderStageSet::MESH, MeshPrimitiveOutput, v4);
        assert!(check_builtin_value(&v, &none, &caps).is_ok());
        let v = BuiltinValueUse::new(
            "clip_distances",
            ShaderStageSet::MESH,
            MeshPrimitiveOutput,
            arr(Some(2)),
        );
        assert!(check_builtin_value(&v, &clip, &caps).is_ok());
        // task からの受け渡し。
        let draw = enabled("enable draw_index;");
        let v = BuiltinValueUse::new("draw_index", ShaderStageSet::MESH, Input, u32_ty());
        ends(&v, &draw, "draw_index: task payload");
        let v = v.with_task_payload(true);
        ends(&v, &draw, "draw_index: task payload");
        assert!(check_builtin_value(&v.with_task_payload(false), &draw, &caps).is_ok());
    }

    fn scalar_ty(s: WgslScalar) -> StageIoType {
        StageIoType::Plain(PlainType::Scalar(s))
    }

    // TASK-1625
    #[test]
    fn interpolation_rejection_paths_and_capabilities() {
        let none = enabled("");
        let caps = Caps::new();
        let f32_ty = scalar_ty(WgslScalar::F32);
        let frag_in = |ty| InterpolationUse::new(ShaderStageSet::FRAGMENT, Input, ty);
        // 補間なしのサンプリング・組の違反。
        let v = frag_in(f32_ty).with_sampling(InterpolationSampling::Center);
        let text = reason(check_interpolation(&v, &none, &caps).unwrap_err());
        assert!(
            text.ends_with("interpolate, center: interpolation"),
            "{text}"
        );
        let v = frag_in(f32_ty)
            .with_interpolation(Interpolation::Flat)
            .with_sampling(InterpolationSampling::Center);
        let text = reason(check_interpolation(&v, &none, &caps).unwrap_err());
        assert!(text.ends_with("flat, center: interpolation"), "{text}");
        let v = frag_in(f32_ty)
            .with_interpolation(Interpolation::Perspective)
            .with_sampling(InterpolationSampling::First);
        assert!(check_interpolation(&v, &none, &caps).is_err());
        // 型の違反。
        for ty in [
            scalar_ty(WgslScalar::Bool),
            vec_ty(5, WgslScalar::F32),
            vec_ty(1, WgslScalar::F32),
        ] {
            let v = frag_in(ty).with_interpolation(Interpolation::Perspective);
            let text = reason(check_interpolation(&v, &none, &caps).unwrap_err());
            assert!(text.ends_with("perspective: type"), "{text}");
        }
        // 頂点の出力の整数は flat を要る。mesh の出力は mesh の段だけが数える。
        let int_out = InterpolationUse::new(ShaderStageSet::VERTEX, Output, u32_ty());
        assert!(check_interpolation(&int_out, &none, &caps).is_err());
        let mesh_out = InterpolationUse::new(ShaderStageSet::MESH, MeshVertexOutput, u32_ty());
        assert!(check_interpolation(&mesh_out, &none, &caps).is_err());
        let not_mesh = InterpolationUse::new(ShaderStageSet::VERTEX, MeshVertexOutput, u32_ty());
        assert!(check_interpolation(&not_mesh, &none, &caps).is_ok());
        // sample の補間は能力を要る。
        let sample = frag_in(f32_ty)
            .with_interpolation(Interpolation::Perspective)
            .with_sampling(InterpolationSampling::Sample);
        assert!(check_interpolation(&sample, &none, &caps).is_ok());
        let off = caps_without(&[DOWNLEVEL_MULTISAMPLED_SHADING]);
        let text = reason(check_interpolation(&sample, &none, &off).unwrap_err());
        assert!(
            text.contains("language item not supported by device: perspective, sample"),
            "{text}"
        );
        // per_vertex の能力。
        let on = enabled("enable wgpu_per_vertex;");
        let arr = StageIoType::Array {
            element: PlainType::Vector {
                size: 4,
                scalar: WgslScalar::F32,
            },
            count: Some(3),
        };
        let pv = frag_in(arr).with_interpolation(Interpolation::PerVertex);
        assert!(check_interpolation(&pv, &on, &caps).is_ok());
        let off = caps_without(&[FEATURE_SHADER_PER_VERTEX]);
        let text = reason(check_interpolation(&pv, &on, &off).unwrap_err());
        assert!(
            text.contains("language item not supported by device: per_vertex"),
            "{text}"
        );
        // 宣言・型の違反は能力より先に拒む。
        let off = caps_without(&[FEATURE_SHADER_PER_VERTEX]);
        assert!(check_interpolation(&pv, &none, &off).is_err());
        assert_eq!(off.queries.get(), 0);
    }

    // TASK-1625
    #[test]
    fn per_vertex_element_type_is_checked() {
        let caps = Caps::new();
        let on = enabled("enable wgpu_per_vertex;");
        let of = |element| StageIoType::Array {
            element,
            count: Some(3),
        };
        let run = |element| {
            let v = InterpolationUse::new(ShaderStageSet::FRAGMENT, Input, of(element))
                .with_interpolation(Interpolation::PerVertex);
            check_interpolation(&v, &on, &caps)
        };
        assert!(run(PlainType::Scalar(WgslScalar::F32)).is_ok());
        assert!(
            run(PlainType::Vector {
                size: 2,
                scalar: WgslScalar::F32
            })
            .is_ok()
        );
        for bad in [
            PlainType::Scalar(WgslScalar::Bool),
            PlainType::Vector {
                size: 3,
                scalar: WgslScalar::Bool,
            },
            PlainType::Vector {
                size: 1,
                scalar: WgslScalar::F32,
            },
            PlainType::Vector {
                size: 5,
                scalar: WgslScalar::F32,
            },
            PlainType::Matrix {
                columns: 4,
                rows: 4,
                scalar: WgslScalar::F32,
            },
        ] {
            let text = reason(run(bad).unwrap_err());
            assert!(text.ends_with("per_vertex: type"), "{text}");
        }
    }
}
