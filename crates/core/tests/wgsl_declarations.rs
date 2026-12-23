//! 入口点の組み込み値と補間の受理と拒否を、公開のパスだけで確かめる（TASK-1625）。
//!
//! 値 44 個の段と向きの組、宣言と能力の鍵を 1 つずつ欠いた拒否、拒否の `reason` の全文、
//! 型、補間の組 30 通り、整数の `flat`、`per_vertex`、表に無い名前と段の数を照らす。
//! 期待の語・機能名・文言はこのファイルにリテラルで書き、実装の表を呼んで作らない。
//!
//! 要る feature は `wgsl` と `test-support`。

use std::sync::Arc;

use fandhe_silicon_core::binding::ShaderStageSet;
use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, CapabilityQuery, FeatureId};
use fandhe_silicon_core::capability_rule::{CapabilityTable, Step, StepLog};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::wgsl::StageIoDirection::{
    Input, MeshOutputVariable, MeshPrimitiveOutput, MeshVertexOutput, Output,
};
use fandhe_silicon_core::wgsl::{
    BuiltinValueUse, EnabledExtensions, Interpolation, InterpolationSampling, InterpolationUse,
    PlainType, StageIoDirection, StageIoType, WgslScalar, check_builtin_value, check_interpolation,
    parse_source,
};

type Outcome = Result<(), String>;
type Probe = (Outcome, Vec<&'static str>);

const ALL_STAGES: [ShaderStageSet; 9] = [
    ShaderStageSet::VERTEX,
    ShaderStageSet::FRAGMENT,
    ShaderStageSet::COMPUTE,
    ShaderStageSet::TASK,
    ShaderStageSet::MESH,
    ShaderStageSet::RAY_GENERATION,
    ShaderStageSet::ANY_HIT,
    ShaderStageSet::CLOSEST_HIT,
    ShaderStageSet::MISS,
];

const ALL_DIRECTIONS: [StageIoDirection; 5] = [
    Input,
    Output,
    MeshVertexOutput,
    MeshPrimitiveOutput,
    MeshOutputVariable,
];

const ALL_ENABLES: [&str; 6] = [
    "primitive_index",
    "draw_index",
    "clip_distances",
    "wgpu_mesh_shader",
    "wgpu_ray_tracing_pipeline",
    "wgpu_per_vertex",
];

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
const VERTEX: &[ShaderStageSet] = &[ShaderStageSet::VERTEX];
const FRAGMENT: &[ShaderStageSet] = &[ShaderStageSet::FRAGMENT];
const TASK: &[ShaderStageSet] = &[ShaderStageSet::TASK];
const MESH: &[ShaderStageSet] = &[ShaderStageSet::MESH];

const IN: &[StageIoDirection] = &[Input];
const OUT: &[StageIoDirection] = &[Output];
const IN_OUT: &[StageIoDirection] = &[Input, Output];
const MESH_OUT_BOTH: &[StageIoDirection] = &[MeshVertexOutput, MeshPrimitiveOutput];
const MESH_PRIM: &[StageIoDirection] = &[MeshPrimitiveOutput];
const MESH_VAR: &[StageIoDirection] = &[MeshOutputVariable];

const KEY_SUBGROUP: &str = "feature:SUBGROUP";
const KEY_MULTIVIEW: &str = "feature:MULTIVIEW";
const KEY_PRIMITIVE_INDEX: &str = "feature:PRIMITIVE_INDEX";
const KEY_DRAW_INDEX: &str = "feature:SHADER_DRAW_INDEX";
const KEY_CLIP: &str = "feature:CLIP_DISTANCES";
const KEY_BARYCENTRICS: &str = "feature:SHADER_BARYCENTRICS";
const KEY_MESH: &str = "feature:EXPERIMENTAL_MESH_SHADER";
const KEY_MESH_POINTS: &str = "feature:EXPERIMENTAL_MESH_SHADER_POINTS";
const KEY_RAY: &str = "feature:EXPERIMENTAL_RAY_TRACING_PIPELINES";
const KEY_PER_VERTEX: &str = "feature:SHADER_PER_VERTEX";
const KEY_MSAA: &str = "downlevel:MULTISAMPLED_SHADING";

const BACKENDS: [BackendKind; 5] = [
    BackendKind::Metal,
    BackendKind::Vulkan,
    BackendKind::Cuda,
    BackendKind::Dx12Compute,
    BackendKind::Gl,
];

const fn scalar(s: WgslScalar) -> StageIoType {
    StageIoType::Plain(PlainType::Scalar(s))
}

const fn vector(size: u32, s: WgslScalar) -> StageIoType {
    StageIoType::Plain(PlainType::Vector { size, scalar: s })
}

const fn matrix(columns: u32, rows: u32, s: WgslScalar) -> StageIoType {
    StageIoType::Plain(PlainType::Matrix {
        columns,
        rows,
        scalar: s,
    })
}

const fn array(element: PlainType, count: Option<u32>) -> StageIoType {
    StageIoType::Array { element, count }
}

const F32: PlainType = PlainType::Scalar(WgslScalar::F32);

const U32_T: StageIoType = scalar(WgslScalar::U32);
const F32_T: StageIoType = scalar(WgslScalar::F32);
const BOOL_T: StageIoType = scalar(WgslScalar::Bool);
const VEC3_U32: StageIoType = vector(3, WgslScalar::U32);
const VEC3_F32: StageIoType = vector(3, WgslScalar::F32);
const VEC4_F32: StageIoType = vector(4, WgslScalar::F32);

/// 値の置ける段と、そこで許す向き・追加の鍵・追加の規則。
#[derive(Clone, Copy)]
struct Place {
    stages: &'static [ShaderStageSet],
    directions: &'static [StageIoDirection],
    keys: &'static [&'static str],
    sized: bool,
    no_payload: bool,
}

const fn place(
    stages: &'static [ShaderStageSet],
    directions: &'static [StageIoDirection],
) -> Place {
    Place {
        stages,
        directions,
        keys: &[],
        sized: false,
        no_payload: false,
    }
}

impl Place {
    const fn keys(mut self, keys: &'static [&'static str]) -> Self {
        self.keys = keys;
        self
    }

    const fn sized(mut self) -> Self {
        self.sized = true;
        self
    }

    const fn no_payload(mut self) -> Self {
        self.no_payload = true;
        self
    }
}

#[derive(Clone, Copy)]
enum Shape {
    Exact(StageIoType),
    /// 個数 1〜8 の `f32` の配列。
    Clip,
    /// 型を見ない。
    Any,
}

struct Value {
    name: &'static str,
    shape: Shape,
    enable: Option<&'static str>,
    keys: &'static [&'static str],
    places: &'static [Place],
}

const fn value(name: &'static str, shape: Shape, places: &'static [Place]) -> Value {
    Value {
        name,
        shape,
        enable: None,
        keys: &[],
        places,
    }
}

impl Value {
    const fn enable(mut self, name: &'static str) -> Self {
        self.enable = Some(name);
        self
    }

    const fn keys(mut self, keys: &'static [&'static str]) -> Self {
        self.keys = keys;
        self
    }
}

const fn exact(ty: StageIoType) -> Shape {
    Shape::Exact(ty)
}

static COMPUTE_VALUES: [Value; 9] = [
    value(
        "global_invocation_id",
        exact(VEC3_U32),
        &[place(COMPUTE_FAMILY, IN)],
    ),
    value(
        "local_invocation_id",
        exact(VEC3_U32),
        &[place(COMPUTE_FAMILY, IN)],
    ),
    value(
        "workgroup_id",
        exact(VEC3_U32),
        &[place(COMPUTE_FAMILY, IN)],
    ),
    value(
        "num_workgroups",
        exact(VEC3_U32),
        &[place(COMPUTE_FAMILY, IN)],
    ),
    value(
        "local_invocation_index",
        exact(U32_T),
        &[place(COMPUTE_FAMILY, IN)],
    ),
    value("num_subgroups", exact(U32_T), &[place(COMPUTE_FAMILY, IN)]).keys(&[KEY_SUBGROUP]),
    value(
        "subgroup_id",
        exact(U32_T),
        &[place(COMPUTE_FAMILY, IN).sized()],
    )
    .keys(&[KEY_SUBGROUP]),
    value(
        "subgroup_size",
        exact(U32_T),
        &[place(COMPUTE_FAMILY, IN), place(RAY_FOUR, IN)],
    )
    .keys(&[KEY_SUBGROUP]),
    value(
        "subgroup_invocation_id",
        exact(U32_T),
        &[place(COMPUTE_FAMILY, IN).sized(), place(RAY_FOUR, IN)],
    )
    .keys(&[KEY_SUBGROUP]),
];

static RENDER_VALUES: [Value; 13] = [
    value(
        "position",
        exact(VEC4_F32),
        &[
            place(VERTEX, OUT),
            place(MESH, MESH_OUT_BOTH),
            place(FRAGMENT, IN),
        ],
    ),
    value("vertex_index", exact(U32_T), &[place(VERTEX, IN)]),
    value(
        "instance_index",
        exact(U32_T),
        &[place(
            &[
                ShaderStageSet::VERTEX,
                ShaderStageSet::ANY_HIT,
                ShaderStageSet::CLOSEST_HIT,
            ],
            IN,
        )],
    ),
    value("front_facing", exact(BOOL_T), &[place(FRAGMENT, IN)]),
    value("frag_depth", exact(F32_T), &[place(FRAGMENT, OUT)]),
    value("sample_mask", exact(U32_T), &[place(FRAGMENT, IN_OUT)]),
    value("sample_index", exact(U32_T), &[place(FRAGMENT, IN)]).keys(&[KEY_MSAA]),
    value(
        "view_index",
        exact(U32_T),
        &[place(
            &[
                ShaderStageSet::VERTEX,
                ShaderStageSet::FRAGMENT,
                ShaderStageSet::TASK,
                ShaderStageSet::MESH,
            ],
            IN,
        )],
    )
    .keys(&[KEY_MULTIVIEW]),
    value(
        "primitive_index",
        exact(U32_T),
        &[
            place(FRAGMENT, IN).keys(&[KEY_PRIMITIVE_INDEX]),
            place(ANY_CLOSEST, IN),
            place(MESH, MESH_PRIM).keys(&[KEY_PRIMITIVE_INDEX]),
        ],
    )
    .enable("primitive_index"),
    value(
        "draw_index",
        exact(U32_T),
        &[
            place(&[ShaderStageSet::VERTEX, ShaderStageSet::TASK], IN),
            place(MESH, IN).no_payload(),
        ],
    )
    .enable("draw_index")
    .keys(&[KEY_DRAW_INDEX]),
    value(
        "clip_distances",
        Shape::Clip,
        &[place(VERTEX, OUT), place(MESH, MESH_OUT_BOTH)],
    )
    .enable("clip_distances")
    .keys(&[KEY_CLIP]),
    value("barycentric", exact(VEC3_F32), &[place(FRAGMENT, IN)]).keys(&[KEY_BARYCENTRICS]),
    value(
        "barycentric_no_perspective",
        exact(VEC3_F32),
        &[place(FRAGMENT, IN)],
    )
    .keys(&[KEY_BARYCENTRICS]),
];

static MESH_VALUES: [Value; 9] = [
    value("cull_primitive", exact(BOOL_T), &[place(MESH, MESH_PRIM)])
        .enable("wgpu_mesh_shader")
        .keys(&[KEY_MESH]),
    value("point_index", exact(U32_T), &[place(MESH, MESH_PRIM)])
        .enable("wgpu_mesh_shader")
        .keys(&[KEY_MESH, KEY_MESH_POINTS]),
    value(
        "line_indices",
        exact(vector(2, WgslScalar::U32)),
        &[place(MESH, MESH_PRIM)],
    )
    .enable("wgpu_mesh_shader")
    .keys(&[KEY_MESH]),
    value(
        "triangle_indices",
        exact(VEC3_U32),
        &[place(MESH, MESH_PRIM)],
    )
    .enable("wgpu_mesh_shader")
    .keys(&[KEY_MESH]),
    value("mesh_task_size", exact(VEC3_U32), &[place(TASK, OUT)])
        .enable("wgpu_mesh_shader")
        .keys(&[KEY_MESH]),
    value("vertex_count", exact(U32_T), &[place(MESH, MESH_VAR)])
        .enable("wgpu_mesh_shader")
        .keys(&[KEY_MESH]),
    value("primitive_count", exact(U32_T), &[place(MESH, MESH_VAR)])
        .enable("wgpu_mesh_shader")
        .keys(&[KEY_MESH]),
    value("vertices", Shape::Any, &[place(MESH, MESH_VAR)])
        .enable("wgpu_mesh_shader")
        .keys(&[KEY_MESH]),
    value("primitives", Shape::Any, &[place(MESH, MESH_VAR)])
        .enable("wgpu_mesh_shader")
        .keys(&[KEY_MESH]),
];

const MAT4X3_F32: StageIoType = matrix(4, 3, WgslScalar::F32);

static RAY_VALUES: [Value; 13] = [
    ray("ray_invocation_id", VEC3_U32, RAY_FOUR_PLACE),
    ray("num_ray_invocations", VEC3_U32, RAY_FOUR_PLACE),
    ray("world_ray_origin", VEC3_F32, HIT_OR_MISS_PLACE),
    ray("world_ray_direction", VEC3_F32, HIT_OR_MISS_PLACE),
    ray("ray_t_min", F32_T, HIT_OR_MISS_PLACE),
    ray("ray_t_current_max", F32_T, HIT_OR_MISS_PLACE),
    ray("instance_custom_data", U32_T, ANY_CLOSEST_PLACE),
    ray("geometry_index", U32_T, ANY_CLOSEST_PLACE),
    ray("hit_kind", U32_T, ANY_CLOSEST_PLACE),
    ray("object_ray_origin", VEC3_F32, ANY_CLOSEST_PLACE),
    ray("object_ray_direction", VEC3_F32, ANY_CLOSEST_PLACE),
    ray("object_to_world", MAT4X3_F32, ANY_CLOSEST_PLACE),
    ray("world_to_object", MAT4X3_F32, ANY_CLOSEST_PLACE),
];

/// どの値も入力だけで、`wgpu_ray_tracing_pipeline` の宣言と同名の機能の鍵を要る。
const RAY_FOUR_PLACE: &[Place] = &[place(RAY_FOUR, IN)];
const HIT_OR_MISS_PLACE: &[Place] = &[place(HIT_OR_MISS, IN)];
const ANY_CLOSEST_PLACE: &[Place] = &[place(ANY_CLOSEST, IN)];

const fn ray(name: &'static str, ty: StageIoType, places: &'static [Place]) -> Value {
    value(name, exact(ty), places)
        .enable("wgpu_ray_tracing_pipeline")
        .keys(&[KEY_RAY])
}

fn groups() -> [&'static [Value]; 4] {
    [&COMPUTE_VALUES, &RENDER_VALUES, &MESH_VALUES, &RAY_VALUES]
}

fn level(level: CapabilityLevel) -> CapabilityQuery {
    CapabilityQuery {
        level,
        unsupported_reason: None,
        evidence: None,
    }
}

fn reason_query(reason: UnsupportedReason) -> CapabilityQuery {
    CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(reason),
        evidence: None,
    }
}

/// 全部 `S2` で、`off` の鍵だけ `S0` の表。
fn table_off(off: &[&'static str]) -> CapabilityTable {
    let mut table = CapabilityTable::new().with_default(level(CapabilityLevel::S2));
    for key in off {
        table = table.with(FeatureId(key), level(CapabilityLevel::S0));
    }
    table
}

fn table_s2() -> CapabilityTable {
    table_off(&[])
}

/// `feature:` だけを外した鍵の名前（拒否の文言に載る形）。
fn short(key: &str) -> &str {
    key.strip_prefix("feature:").unwrap_or(key)
}

fn declared(names: &[&str]) -> EnabledExtensions {
    let source: String = names
        .iter()
        .map(|name| format!("enable {name};\n"))
        .collect();
    let unit = parse_source(&source).expect("source parses");
    EnabledExtensions::from_unit(&unit, &source)
}

fn without(name: &str) -> Vec<&'static str> {
    ALL_ENABLES.iter().copied().filter(|n| *n != name).collect()
}

fn rule(word: &str, name: &str) -> Outcome {
    Err(format!("language rule not satisfied: {word}: {name}"))
}

fn needs_enable(word: &str, name: &str) -> Outcome {
    Err(format!(
        "language rule not satisfied: {word}: enable {name}"
    ))
}

fn lacks(word: &str, key: &str, text: &str) -> Outcome {
    Err(format!(
        "language item not supported by device: {word}: {}={text}",
        short(key)
    ))
}

fn unrecognized(tail: &str) -> Outcome {
    Err(format!("language item not recognized: {tail}"))
}

fn flatten(result: Result<(), ContractError>) -> Outcome {
    match result {
        Ok(()) => Ok(()),
        Err(ContractError::ArtifactRejected { kind, reason }) => {
            assert_eq!(kind, "wgsl");
            Err(reason)
        }
        Err(other) => panic!("{other:?}"),
    }
}

fn read_keys(log: &StepLog) -> Vec<&'static str> {
    log.steps()
        .into_iter()
        .map(|step| match step {
            Step::ReadFeature(feature) => feature.0,
            other => panic!("{other:?}"),
        })
        .collect()
}

fn run_value(
    call: &BuiltinValueUse<'_>,
    enabled: &EnabledExtensions,
    table: CapabilityTable,
) -> Probe {
    let log = Arc::new(StepLog::new());
    let table = table.with_log(Arc::clone(&log));
    let result = flatten(check_builtin_value(call, enabled, &table));
    (result, read_keys(&log))
}

fn run_interp(
    call: &InterpolationUse,
    enabled: &EnabledExtensions,
    table: CapabilityTable,
) -> Probe {
    let log = Arc::new(StepLog::new());
    let table = table.with_log(Arc::clone(&log));
    let result = flatten(check_interpolation(call, enabled, &table));
    (result, read_keys(&log))
}

fn type_ok(shape: Shape, ty: StageIoType) -> bool {
    match shape {
        Shape::Any => true,
        Shape::Exact(expected) => expected == ty,
        Shape::Clip => matches!(
            ty,
            StageIoType::Array {
                element: F32,
                count: Some(1..=8)
            }
        ),
    }
}

fn good_type(value: &Value) -> StageIoType {
    match value.shape {
        Shape::Exact(ty) => ty,
        Shape::Clip => array(F32, Some(2)),
        Shape::Any => StageIoType::Other,
    }
}

/// 表のとおりの期待。結果と、引く鍵の並びを返す。
fn expected(
    value: &Value,
    stage: ShaderStageSet,
    direction: StageIoDirection,
    ty: StageIoType,
    (size, payload): (Option<[u32; 3]>, Option<bool>),
    enables: &[&str],
    off: &[&str],
) -> Probe {
    let word = value.name;
    if let Some(name) = value.enable
        && !enables.contains(&name)
    {
        return (needs_enable(word, name), vec![]);
    }
    let Some(place) = value.places.iter().find(|p| p.stages.contains(&stage)) else {
        return (rule(word, "stage"), vec![]);
    };
    if !place.directions.contains(&direction) {
        return (rule(word, "direction"), vec![]);
    }
    if !type_ok(value.shape, ty) {
        return (rule(word, "type"), vec![]);
    }
    if place.sized && !matches!(size, Some([_, y, z]) if y <= 1 && z <= 1) {
        return (rule(word, "workgroup size"), vec![]);
    }
    if place.no_payload && payload != Some(false) {
        return (rule(word, "task payload"), vec![]);
    }
    let mut read = Vec::new();
    for key in value.keys.iter().chain(place.keys) {
        read.push(*key);
        if off.contains(key) {
            return (lacks(word, key, "S0"), read);
        }
    }
    (Ok(()), read)
}

fn build<'a>(
    value: &'a Value,
    stage: ShaderStageSet,
    direction: StageIoDirection,
    ty: StageIoType,
    size: Option<[u32; 3]>,
    payload: Option<bool>,
) -> BuiltinValueUse<'a> {
    let mut call = BuiltinValueUse::new(value.name, stage, direction, ty);
    if let Some(size) = size {
        call = call.with_workgroup_size(size);
    }
    if let Some(payload) = payload {
        call = call.with_task_payload(payload);
    }
    call
}

const SIZES_ALL: [Option<[u32; 3]>; 4] = [Some([8, 1, 1]), Some([8, 2, 1]), Some([8, 1, 2]), None];
const PAYLOADS_ALL: [Option<bool>; 3] = [None, Some(true), Some(false)];

/// 値 × 段 9 個 × 向き 5 個 × 大きさ × 受け渡しを、期待の表と照らす。
/// 通る組では、鍵を 1 つずつ `S0` にした表でも照らす。
fn sweep(
    values: &[Value],
    enables: &[&str],
    sizes: &[Option<[u32; 3]>],
    payloads: &[Option<bool>],
) {
    let enabled = declared(enables);
    for value in values {
        let ty = good_type(value);
        for stage in ALL_STAGES {
            for direction in ALL_DIRECTIONS {
                for size in sizes {
                    for payload in payloads {
                        let call = build(value, stage, direction, ty, *size, *payload);
                        let mut offs: Vec<Vec<&'static str>> = vec![vec![]];
                        if let Some(p) = value.places.iter().find(|p| p.stages.contains(&stage)) {
                            offs.extend(value.keys.iter().chain(p.keys).map(|k| vec![*k]));
                        }
                        for off in offs {
                            let got = run_value(&call, &enabled, table_off(&off));
                            let want = expected(
                                value,
                                stage,
                                direction,
                                ty,
                                (*size, *payload),
                                enables,
                                &off,
                            );
                            assert_eq!(
                                got, want,
                                "{} {stage:?} {direction:?} {size:?} {payload:?} off={off:?}",
                                value.name
                            );
                        }
                    }
                }
            }
        }
    }
}

/// 全部の宣言がある集合と、宣言を 1 つずつ欠いた集合で流す。
fn sweep_with_each_missing_declaration(values: &[Value]) {
    sweep(values, &ALL_ENABLES, &SIZES_ALL, &PAYLOADS_ALL);
    for name in ALL_ENABLES {
        sweep(values, &without(name), &[Some([8, 1, 1])], &[Some(false)]);
    }
}

fn probe_ok(call: &BuiltinValueUse<'_>, enables: &[&str], keys: &[&str]) {
    let (got, read) = run_value(call, &declared(enables), table_s2());
    assert_eq!(got, Ok(()), "{call:?}");
    assert_eq!(read, keys, "{call:?}");
}

fn probe_err(
    call: &BuiltinValueUse<'_>,
    enables: &[&str],
    table: CapabilityTable,
    want: Outcome,
    keys: &[&str],
) {
    let (got, read) = run_value(call, &declared(enables), table);
    assert_eq!(got, want, "{call:?}");
    assert_eq!(read, keys, "{call:?}");
}

fn use_of(
    name: &str,
    stage: ShaderStageSet,
    direction: StageIoDirection,
    ty: StageIoType,
) -> BuiltinValueUse<'_> {
    BuiltinValueUse::new(name, stage, direction, ty)
}

// TASK-1625（ART-125）: compute 系と subgroup の 9 値は、段・向き・大きさを表のとおりに照らす。
#[test]
fn compute_and_subgroup_values_follow_stage_direction_and_size() {
    sweep_with_each_missing_declaration(&COMPUTE_VALUES);
    for name in ["subgroup_id", "subgroup_invocation_id"] {
        for stage in COMPUTE_FAMILY {
            let call = use_of(name, *stage, Input, U32_T);
            probe_ok(&call.with_workgroup_size([8, 1, 1]), &[], &[KEY_SUBGROUP]);
            for size in [[8, 2, 1], [8, 1, 2]] {
                let call = call.with_workgroup_size(size);
                probe_err(&call, &[], table_s2(), rule(name, "workgroup size"), &[]);
            }
            probe_err(&call, &[], table_s2(), rule(name, "workgroup size"), &[]);
        }
    }
    for name in ["subgroup_size", "subgroup_invocation_id"] {
        for stage in RAY_FOUR {
            probe_ok(&use_of(name, *stage, Input, U32_T), &[], &[KEY_SUBGROUP]);
        }
        for stage in [ShaderStageSet::VERTEX, ShaderStageSet::FRAGMENT] {
            let call = use_of(name, stage, Input, U32_T);
            probe_err(&call, &[], table_s2(), rule(name, "stage"), &[]);
        }
    }
    let call = use_of("subgroup_size", ShaderStageSet::COMPUTE, Input, U32_T);
    probe_ok(&call.with_workgroup_size([8, 2, 1]), &[], &[KEY_SUBGROUP]);
    probe_ok(&call, &[], &[KEY_SUBGROUP]);
    probe_err(
        &call,
        &[],
        table_off(&[KEY_SUBGROUP]),
        lacks("subgroup_size", KEY_SUBGROUP, "S0"),
        &[KEY_SUBGROUP],
    );
    let s1 = CapabilityTable::new()
        .with_default(level(CapabilityLevel::S2))
        .with(FeatureId(KEY_SUBGROUP), level(CapabilityLevel::S1));
    probe_err(
        &call,
        &[],
        s1,
        lacks("subgroup_size", KEY_SUBGROUP, "S1"),
        &[KEY_SUBGROUP],
    );
    let call = use_of(
        "local_invocation_index",
        ShaderStageSet::COMPUTE,
        Input,
        U32_T,
    );
    probe_err(&call, &[], table_off(&[KEY_SUBGROUP]), Ok(()), &[]);
    let call = use_of(
        "global_invocation_id",
        ShaderStageSet::MESH,
        Input,
        VEC3_U32,
    );
    probe_err(&call, &[], table_off(&[KEY_SUBGROUP]), Ok(()), &[]);
}

// TASK-1625（ART-126）: 頂点と fragment の 13 値は、段・向き・宣言・鍵を表のとおりに照らす。
#[test]
fn vertex_and_fragment_values_follow_stage_direction_declaration_and_keys() {
    sweep_with_each_missing_declaration(&RENDER_VALUES);
    // position と clip_distances は mesh の頂点とプリミティブの出力の両方で受ける。
    for direction in [MeshVertexOutput, MeshPrimitiveOutput] {
        probe_ok(
            &use_of("position", ShaderStageSet::MESH, direction, VEC4_F32),
            &[],
            &[],
        );
        let clip = use_of(
            "clip_distances",
            ShaderStageSet::MESH,
            direction,
            array(F32, Some(2)),
        );
        probe_ok(&clip, &["clip_distances"], &[KEY_CLIP]);
    }
    let call = use_of(
        "position",
        ShaderStageSet::MESH,
        MeshOutputVariable,
        VEC4_F32,
    );
    probe_err(&call, &[], table_s2(), rule("position", "direction"), &[]);
    // primitive_index の mesh は、プリミティブの出力だけで鍵を引く。
    let on = ["primitive_index"];
    let call = use_of(
        "primitive_index",
        ShaderStageSet::MESH,
        MeshVertexOutput,
        U32_T,
    );
    probe_err(
        &call,
        &on,
        table_s2(),
        rule("primitive_index", "direction"),
        &[],
    );
    let call = use_of(
        "primitive_index",
        ShaderStageSet::MESH,
        MeshPrimitiveOutput,
        U32_T,
    );
    probe_ok(&call, &on, &[KEY_PRIMITIVE_INDEX]);
    let off = table_off(&[KEY_PRIMITIVE_INDEX]);
    probe_err(
        &call,
        &on,
        off,
        lacks("primitive_index", KEY_PRIMITIVE_INDEX, "S0"),
        &[KEY_PRIMITIVE_INDEX],
    );
    for stage in [ShaderStageSet::ANY_HIT, ShaderStageSet::CLOSEST_HIT] {
        let call = use_of("primitive_index", stage, Input, U32_T);
        probe_err(&call, &on, table_off(&[KEY_PRIMITIVE_INDEX]), Ok(()), &[]);
    }
    let call = use_of("primitive_index", ShaderStageSet::FRAGMENT, Input, U32_T);
    let off = table_off(&[KEY_PRIMITIVE_INDEX]);
    probe_err(
        &call,
        &on,
        off,
        lacks("primitive_index", KEY_PRIMITIVE_INDEX, "S0"),
        &[KEY_PRIMITIVE_INDEX],
    );
    // 宣言は、ステージが合わなくても先に照らす。
    for (name, enable) in [
        ("primitive_index", "primitive_index"),
        ("draw_index", "draw_index"),
        ("clip_distances", "clip_distances"),
    ] {
        for stage in [ShaderStageSet::FRAGMENT, ShaderStageSet::COMPUTE] {
            let call = use_of(name, stage, Input, U32_T);
            probe_err(&call, &[], table_s2(), needs_enable(name, enable), &[]);
        }
    }
    let call = use_of("sample_index", ShaderStageSet::FRAGMENT, Input, U32_T);
    probe_err(
        &call,
        &[],
        table_off(&[KEY_MSAA]),
        lacks("sample_index", KEY_MSAA, "S0"),
        &[KEY_MSAA],
    );
    // clip_distances の個数は 1〜8 だけを通す。
    let clip_on = ["clip_distances"];
    for (count, ok) in [
        (Some(0), false),
        (Some(1), true),
        (Some(8), true),
        (Some(9), false),
        (None, false),
    ] {
        let call = use_of(
            "clip_distances",
            ShaderStageSet::VERTEX,
            Output,
            array(F32, count),
        );
        if ok {
            probe_ok(&call, &clip_on, &[KEY_CLIP]);
        } else {
            probe_err(
                &call,
                &clip_on,
                table_s2(),
                rule("clip_distances", "type"),
                &[],
            );
        }
    }
    let ints = array(PlainType::Scalar(WgslScalar::U32), Some(2));
    let call = use_of("clip_distances", ShaderStageSet::VERTEX, Output, ints);
    probe_err(
        &call,
        &clip_on,
        table_s2(),
        rule("clip_distances", "type"),
        &[],
    );
    // draw_index の mesh は、task からの受け渡しが無いと分かっているときだけ通す。
    let draw_on = ["draw_index"];
    let call = use_of("draw_index", ShaderStageSet::MESH, Input, U32_T);
    probe_err(
        &call,
        &draw_on,
        table_s2(),
        rule("draw_index", "task payload"),
        &[],
    );
    let with = call.with_task_payload(true);
    probe_err(
        &with,
        &draw_on,
        table_s2(),
        rule("draw_index", "task payload"),
        &[],
    );
    probe_ok(&call.with_task_payload(false), &draw_on, &[KEY_DRAW_INDEX]);
}

// TASK-1625（ART-127）: mesh と task の 9 値は、段・向き・宣言・鍵を表のとおりに照らす。
#[test]
fn mesh_and_task_values_follow_stage_direction_declaration_and_keys() {
    sweep_with_each_missing_declaration(&MESH_VALUES);
    let on = ["wgpu_mesh_shader"];
    let call = use_of(
        "point_index",
        ShaderStageSet::MESH,
        MeshPrimitiveOutput,
        U32_T,
    );
    probe_ok(&call, &on, &[KEY_MESH, KEY_MESH_POINTS]);
    let mesh_off = table_off(&[KEY_MESH]);
    probe_err(
        &call,
        &on,
        mesh_off,
        lacks("point_index", KEY_MESH, "S0"),
        &[KEY_MESH],
    );
    let points_off = table_off(&[KEY_MESH_POINTS]);
    let want = lacks("point_index", KEY_MESH_POINTS, "S0");
    probe_err(&call, &on, points_off, want, &[KEY_MESH, KEY_MESH_POINTS]);
    for value in &MESH_VALUES {
        let (stage, direction) = (value.places[0].stages[0], value.places[0].directions[0]);
        let call = use_of(value.name, stage, direction, good_type(value));
        probe_err(
            &call,
            &[],
            table_s2(),
            needs_enable(value.name, "wgpu_mesh_shader"),
            &[],
        );
        probe_err(
            &call,
            &on,
            table_off(&[KEY_MESH]),
            lacks(value.name, KEY_MESH, "S0"),
            &[KEY_MESH],
        );
    }
    // vertices と primitives は型を見ない。
    for name in ["vertices", "primitives"] {
        for ty in [
            StageIoType::Other,
            F32_T,
            BOOL_T,
            MAT4X3_F32,
            array(F32, None),
        ] {
            probe_ok(
                &use_of(name, ShaderStageSet::MESH, MeshOutputVariable, ty),
                &on,
                &[KEY_MESH],
            );
        }
    }
    let call = use_of("mesh_task_size", ShaderStageSet::MESH, Output, VEC3_U32);
    probe_err(&call, &on, table_s2(), rule("mesh_task_size", "stage"), &[]);
    let call = use_of("mesh_task_size", ShaderStageSet::TASK, Input, VEC3_U32);
    probe_err(
        &call,
        &on,
        table_s2(),
        rule("mesh_task_size", "direction"),
        &[],
    );
}

// TASK-1625（ART-128）: レイの 13 値は、段・宣言・鍵を表のとおりに照らし、理由の名前だけを載せる。
#[test]
fn ray_values_follow_stage_declaration_and_keys() {
    sweep_with_each_missing_declaration(&RAY_VALUES);
    let on = ["wgpu_ray_tracing_pipeline"];
    for value in &RAY_VALUES {
        let stage = value.places[0].stages[0];
        let call = use_of(value.name, stage, Input, good_type(value));
        probe_ok(&call, &on, &[KEY_RAY]);
        probe_err(
            &call,
            &[],
            table_s2(),
            needs_enable(value.name, "wgpu_ray_tracing_pipeline"),
            &[],
        );
        let plain = CapabilityTable::new()
            .with_default(level(CapabilityLevel::S2))
            .with(FeatureId(KEY_RAY), level(CapabilityLevel::Unsupported));
        probe_err(
            &call,
            &on,
            plain,
            lacks(value.name, KEY_RAY, "Unsupported"),
            &[KEY_RAY],
        );
        for backend in BACKENDS {
            let table = CapabilityTable::new()
                .with_default(level(CapabilityLevel::S2))
                .with(
                    FeatureId(KEY_RAY),
                    reason_query(UnsupportedReason::ProvidedBySameGpu { backend }),
                );
            let want = lacks(value.name, KEY_RAY, "Unsupported(ProvidedBySameGpu)");
            let (got, read) = run_value(&call, &declared(&on), table);
            assert_eq!(got, want, "{} {backend:?}", value.name);
            assert_eq!(read, [KEY_RAY], "{} {backend:?}", value.name);
            assert!(
                !got.unwrap_err().contains(&format!("{backend:?}")),
                "{} {backend:?}",
                value.name
            );
        }
    }
    let call = use_of(
        "world_ray_origin",
        ShaderStageSet::RAY_GENERATION,
        Input,
        VEC3_F32,
    );
    probe_err(
        &call,
        &on,
        table_s2(),
        rule("world_ray_origin", "stage"),
        &[],
    );
    let call = use_of("hit_kind", ShaderStageSet::MISS, Input, U32_T);
    probe_err(&call, &on, table_s2(), rule("hit_kind", "stage"), &[]);
    let call = use_of("ray_invocation_id", ShaderStageSet::MISS, Output, VEC3_U32);
    probe_err(
        &call,
        &on,
        table_s2(),
        rule("ray_invocation_id", "direction"),
        &[],
    );
}

const WRONG_TYPES: [StageIoType; 15] = [
    U32_T,
    F32_T,
    scalar(WgslScalar::I32),
    BOOL_T,
    vector(2, WgslScalar::F32),
    VEC3_F32,
    VEC3_U32,
    VEC4_F32,
    vector(4, WgslScalar::U32),
    matrix(4, 4, WgslScalar::F32),
    matrix(3, 4, WgslScalar::F32),
    MAT4X3_F32,
    array(F32, Some(2)),
    array(F32, None),
    StageIoType::Other,
];

// TASK-1625（ART-125・ART-126・ART-127・ART-128）: 型が表と違う値は、`vertices` と `primitives` を除いて拒む。
#[test]
fn values_reject_other_types_except_vertices_and_primitives() {
    let enabled = declared(&ALL_ENABLES);
    for group in groups() {
        for value in group {
            if matches!(value.shape, Shape::Any) {
                continue;
            }
            for place in value.places {
                let size = place.sized.then_some([8, 1, 1]);
                let payload = place.no_payload.then_some(false);
                for ty in WRONG_TYPES
                    .into_iter()
                    .filter(|ty| !type_ok(value.shape, *ty))
                {
                    let call = build(
                        value,
                        place.stages[0],
                        place.directions[0],
                        ty,
                        size,
                        payload,
                    );
                    let (got, read) = run_value(&call, &enabled, table_s2());
                    assert_eq!(got, rule(value.name, "type"), "{} {ty:?}", value.name);
                    assert_eq!(read, Vec::<&str>::new(), "{} {ty:?}", value.name);
                }
            }
        }
    }
    let on = ["wgpu_ray_tracing_pipeline"];
    for name in ["object_to_world", "world_to_object"] {
        let call = use_of(name, ShaderStageSet::ANY_HIT, Input, MAT4X3_F32);
        probe_ok(&call, &on, &[KEY_RAY]);
        let call = use_of(
            name,
            ShaderStageSet::ANY_HIT,
            Input,
            matrix(3, 4, WgslScalar::F32),
        );
        probe_err(&call, &on, table_s2(), rule(name, "type"), &[]);
    }
}

const WORD_ROWS: [&str; 5] = ["interpolate", "perspective", "linear", "flat", "per_vertex"];
const WORD_COLUMNS: [&str; 6] = ["", "center", "centroid", "sample", "first", "either"];

const INTERPOLATIONS: [Option<Interpolation>; 5] = [
    None,
    Some(Interpolation::Perspective),
    Some(Interpolation::Linear),
    Some(Interpolation::Flat),
    Some(Interpolation::PerVertex),
];

const SAMPLINGS: [Option<InterpolationSampling>; 6] = [
    None,
    Some(InterpolationSampling::Center),
    Some(InterpolationSampling::Centroid),
    Some(InterpolationSampling::Sample),
    Some(InterpolationSampling::First),
    Some(InterpolationSampling::Either),
];

#[derive(Clone, Copy)]
enum Pair {
    /// 通る。
    Ok,
    /// 組が違う。
    Bad,
    /// 多重サンプルの機能を要る。
    Msaa,
    /// `per_vertex` の機能を要る。
    PerVertex,
}

use Pair::{Bad, Msaa, Ok as Fine, PerVertex};

/// 行は補間（なし・perspective・linear・flat・per_vertex）、列はサンプリング（なし・center・centroid・sample・first・either）。
const PAIRS: [[Pair; 6]; 5] = [
    [Fine, Bad, Bad, Bad, Bad, Bad],
    [Fine, Fine, Fine, Msaa, Bad, Bad],
    [Fine, Fine, Fine, Msaa, Bad, Bad],
    [Fine, Bad, Bad, Bad, Fine, Fine],
    [PerVertex, Bad, Bad, Bad, Bad, Bad],
];

fn word_of(row: usize, column: usize) -> String {
    if column == 0 {
        WORD_ROWS[row].to_string()
    } else {
        format!("{}, {}", WORD_ROWS[row], WORD_COLUMNS[column])
    }
}

fn interp(
    stage: ShaderStageSet,
    direction: StageIoDirection,
    ty: StageIoType,
    interpolation: Option<Interpolation>,
    sampling: Option<InterpolationSampling>,
) -> InterpolationUse {
    let mut call = InterpolationUse::new(stage, direction, ty);
    if let Some(interpolation) = interpolation {
        call = call.with_interpolation(interpolation);
    }
    if let Some(sampling) = sampling {
        call = call.with_sampling(sampling);
    }
    call
}

fn interp_rule(word: &str, name: &str) -> Outcome {
    rule(word, name)
}

// TASK-1625（ART-131）: 補間 4 個と「なし」× サンプリング 5 個と「なし」の 30 通りを表のとおりに照らす。
#[test]
fn interpolation_pairs_follow_the_table() {
    let enabled = declared(&["wgpu_per_vertex"]);
    let per_vertex_ty = array(F32, Some(3));
    for (row, interpolation) in INTERPOLATIONS.iter().enumerate() {
        for (column, sampling) in SAMPLINGS.iter().enumerate() {
            let ty = if row == 4 { per_vertex_ty } else { VEC4_F32 };
            let call = interp(
                ShaderStageSet::FRAGMENT,
                Input,
                ty,
                *interpolation,
                *sampling,
            );
            let word = word_of(row, column);
            let note = word.clone();
            let (s2, s2_read) = run_interp(&call, &enabled, table_s2());
            let off = table_off(&[KEY_MSAA, KEY_PER_VERTEX]);
            let (s0, s0_read) = run_interp(&call, &enabled, off);
            match PAIRS[row][column] {
                Pair::Ok => {
                    assert_eq!((s2, s2_read), (Ok(()), vec![]), "{note}");
                    assert_eq!((s0, s0_read), (Ok(()), vec![]), "{note}");
                }
                Pair::Bad => {
                    assert_eq!(
                        (s2, s2_read),
                        (interp_rule(&word, "interpolation"), vec![]),
                        "{note}"
                    );
                    assert_eq!(
                        (s0, s0_read),
                        (interp_rule(&word, "interpolation"), vec![]),
                        "{note}"
                    );
                }
                Pair::Msaa => {
                    assert_eq!((s2, s2_read), (Ok(()), vec![KEY_MSAA]), "{note}");
                    let want = (lacks(&word, KEY_MSAA, "S0"), vec![KEY_MSAA]);
                    assert_eq!((s0, s0_read), want, "{note}");
                }
                Pair::PerVertex => {
                    assert_eq!((s2, s2_read), (Ok(()), vec![KEY_PER_VERTEX]), "{note}");
                    let want = (lacks(&word, KEY_PER_VERTEX, "S0"), vec![KEY_PER_VERTEX]);
                    assert_eq!((s0, s0_read), want, "{note}");
                }
            }
        }
    }
}

const INTEGER_TYPES: [StageIoType; 4] = [
    U32_T,
    scalar(WgslScalar::I32),
    VEC3_U32,
    vector(2, WgslScalar::I32),
];

const FLOAT_TYPES: [StageIoType; 3] = [F32_T, vector(2, WgslScalar::F32), VEC4_F32];

// TASK-1625（ART-131）: 整数の成分は、補間を要る 4 か所で `flat` だけを通し、浮動小数は補間なしでも通す。
#[test]
fn integer_components_need_flat_where_interpolation_is_required() {
    let enabled = declared(&[]);
    let required = [
        (ShaderStageSet::VERTEX, Output),
        (ShaderStageSet::MESH, MeshVertexOutput),
        (ShaderStageSet::MESH, MeshPrimitiveOutput),
        (ShaderStageSet::FRAGMENT, Input),
    ];
    let elsewhere = [
        (ShaderStageSet::VERTEX, Input),
        (ShaderStageSet::FRAGMENT, Output),
        (ShaderStageSet::COMPUTE, Input),
        (ShaderStageSet::MESH, MeshOutputVariable),
    ];
    for (stage, direction) in required {
        for ty in INTEGER_TYPES {
            for (row, interpolation) in INTERPOLATIONS.iter().enumerate().take(4) {
                for (column, sampling) in SAMPLINGS.iter().enumerate() {
                    let call = interp(stage, direction, ty, *interpolation, *sampling);
                    let (got, _) = run_interp(&call, &enabled, table_s2());
                    let word = word_of(row, column);
                    let want = if row == 3 && matches!(column, 0 | 4 | 5) {
                        Ok(())
                    } else {
                        interp_rule(&word, "interpolation")
                    };
                    assert_eq!(got, want, "{stage:?} {direction:?} {ty:?} {word}");
                }
            }
        }
        for ty in FLOAT_TYPES {
            let call = interp(stage, direction, ty, None, None);
            assert_eq!(run_interp(&call, &enabled, table_s2()).0, Ok(()), "{ty:?}");
            let call = interp(
                stage,
                direction,
                ty,
                Some(Interpolation::Perspective),
                Some(InterpolationSampling::Center),
            );
            assert_eq!(run_interp(&call, &enabled, table_s2()).0, Ok(()), "{ty:?}");
        }
    }
    for (stage, direction) in elsewhere {
        for ty in INTEGER_TYPES.into_iter().chain(FLOAT_TYPES) {
            for (row, interpolation) in INTERPOLATIONS.iter().enumerate().take(4) {
                for (column, sampling) in SAMPLINGS.iter().enumerate() {
                    let call = interp(stage, direction, ty, *interpolation, *sampling);
                    let (got, read) = run_interp(&call, &enabled, table_s2());
                    let word = word_of(row, column);
                    let want = match PAIRS[row][column] {
                        Pair::Bad => interp_rule(&word, "interpolation"),
                        _ => Ok(()),
                    };
                    assert_eq!(got, want, "{stage:?} {direction:?} {ty:?} {word}");
                    let msaa = matches!(PAIRS[row][column], Pair::Msaa);
                    assert_eq!(read, if msaa { vec![KEY_MSAA] } else { vec![] }, "{word}");
                }
            }
        }
    }
    // 成分が数値でない型は、補間の書き方に依らず `type` で拒む。
    let bad_types = [
        BOOL_T,
        vector(4, WgslScalar::Bool),
        matrix(4, 4, WgslScalar::F32),
        array(F32, Some(3)),
        array(F32, None),
        StageIoType::Other,
    ];
    for ty in bad_types {
        for (row, interpolation) in INTERPOLATIONS.iter().enumerate().take(4) {
            let call = interp(ShaderStageSet::FRAGMENT, Input, ty, *interpolation, None);
            let (got, read) = run_interp(&call, &enabled, table_s2());
            assert_eq!(got, rule(WORD_ROWS[row], "type"), "{ty:?} {row}");
            assert_eq!(read, Vec::<&str>::new(), "{ty:?} {row}");
        }
    }
}

// TASK-1625（ART-131）: `per_vertex` は宣言・ステージ・向き・型・機能を順に照らす。
#[test]
fn per_vertex_follows_declaration_stage_direction_type_and_key() {
    let on = declared(&["wgpu_per_vertex"]);
    let ty = array(F32, Some(3));
    let pv = Some(Interpolation::PerVertex);
    let call = interp(ShaderStageSet::VERTEX, Output, ty, pv, None);
    assert_eq!(
        run_interp(&call, &on, table_s2()),
        (rule("per_vertex", "stage"), vec![])
    );
    for stage in ALL_STAGES
        .into_iter()
        .filter(|s| *s != ShaderStageSet::FRAGMENT)
    {
        let call = interp(stage, Input, ty, pv, None);
        assert_eq!(
            run_interp(&call, &on, table_s2()),
            (rule("per_vertex", "stage"), vec![])
        );
    }
    for direction in ALL_DIRECTIONS.into_iter().filter(|d| *d != Input) {
        let call = interp(ShaderStageSet::FRAGMENT, direction, ty, pv, None);
        assert_eq!(
            run_interp(&call, &on, table_s2()),
            (rule("per_vertex", "direction"), vec![])
        );
    }
    let bad_types = [
        array(F32, Some(2)),
        array(F32, Some(4)),
        array(F32, None),
        F32_T,
        VEC4_F32,
        StageIoType::Other,
        array(PlainType::Scalar(WgslScalar::Bool), Some(3)),
    ];
    for ty in bad_types {
        let call = interp(ShaderStageSet::FRAGMENT, Input, ty, pv, None);
        assert_eq!(
            run_interp(&call, &on, table_s2()),
            (rule("per_vertex", "type"), vec![]),
            "{ty:?}"
        );
    }
    let off = declared(&[]);
    for stage in [ShaderStageSet::FRAGMENT, ShaderStageSet::VERTEX] {
        let call = interp(stage, Input, ty, pv, None);
        let want = (needs_enable("per_vertex", "wgpu_per_vertex"), vec![]);
        assert_eq!(run_interp(&call, &off, table_s2()), want);
    }
    for element in [
        F32,
        PlainType::Vector {
            size: 4,
            scalar: WgslScalar::F32,
        },
    ] {
        let call = interp(
            ShaderStageSet::FRAGMENT,
            Input,
            array(element, Some(3)),
            pv,
            None,
        );
        assert_eq!(
            run_interp(&call, &on, table_s2()),
            (Ok(()), vec![KEY_PER_VERTEX])
        );
    }
    let call = interp(ShaderStageSet::FRAGMENT, Input, ty, pv, None);
    let want = (
        lacks("per_vertex", KEY_PER_VERTEX, "S0"),
        vec![KEY_PER_VERTEX],
    );
    assert_eq!(run_interp(&call, &on, table_off(&[KEY_PER_VERTEX])), want);
}

// TASK-1625: 表に無い名前と段の数の違いは、能力を問い合わせずに拒む。
#[test]
fn unknown_names_and_stage_counts_are_rejected_without_queries() {
    let all = declared(&ALL_ENABLES);
    let long = "a".repeat(65);
    let edge = "a".repeat(64);
    let cases = [
        ("no_such", "no_such".to_string()),
        ("", String::new()),
        ("Position", "Position".to_string()),
        ("a b", "3 bytes".to_string()),
        (long.as_str(), "65 bytes".to_string()),
        (edge.as_str(), edge.clone()),
        ("位置", "6 bytes".to_string()),
    ];
    for (name, tail) in cases {
        let call = use_of(name, ShaderStageSet::VERTEX, Output, VEC4_F32);
        let got = run_value(&call, &all, table_s2());
        assert_eq!(got, (unrecognized(&tail), vec![]), "{name:?}");
    }
    let two = [
        ShaderStageSet::NONE,
        ShaderStageSet::VERTEX | ShaderStageSet::FRAGMENT,
        ShaderStageSet::COMPUTE | ShaderStageSet::TASK,
    ];
    let none = declared(&[]);
    for group in groups() {
        for value in group {
            for stages in two {
                let call = use_of(value.name, stages, Input, good_type(value));
                let got = run_value(&call, &none, table_s2());
                assert_eq!(
                    got,
                    (rule(value.name, "stage"), vec![]),
                    "{} {stages:?}",
                    value.name
                );
            }
        }
    }
    for stages in two {
        let call = interp(stages, Input, VEC4_F32, None, None);
        assert_eq!(
            run_interp(&call, &all, table_s2()),
            (rule("interpolate", "stage"), vec![])
        );
        let call = interp(
            stages,
            Input,
            VEC4_F32,
            Some(Interpolation::Perspective),
            None,
        );
        assert_eq!(
            run_interp(&call, &all, table_s2()),
            (rule("perspective", "stage"), vec![])
        );
        let call = interp(
            stages,
            Input,
            array(F32, Some(3)),
            Some(Interpolation::PerVertex),
            None,
        );
        assert_eq!(
            run_interp(&call, &none, table_s2()),
            (rule("per_vertex", "stage"), vec![])
        );
    }
}

// 型・アドレス空間・テクスチャ型の受理（TASK-1625 の 6/8）。
// 期待の語・鍵・段階の文言はリテラルで書き、実装の表を呼んで作らない。

use std::cell::Cell;

use fandhe_silicon_core::capability::{Capabilities, LimitsTable};
use fandhe_silicon_core::texture::StorageTextureAccess;
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_features::{TextureFormatFeature, TextureFormatFeatures};
use fandhe_silicon_core::wgsl::{
    AccessMode, AddressSpace, check_address_space, check_opaque_type, check_scalar_type,
    check_storage_texture_type, check_texture_type, storage_texel_format,
};

static TY_LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

const TY_VWS: &str = "feature:VERTEX_WRITABLE_STORAGE";
const TY_FWS: &str = "downlevel:FRAGMENT_WRITABLE_STORAGE";
const TY_RAY_QUERY: &str = "feature:EXPERIMENTAL_RAY_QUERY";
const TY_RAY_PIPELINE: &str = "feature:EXPERIMENTAL_RAY_TRACING_PIPELINES";
const TY_RAY_VERTEX: &str = "feature:EXPERIMENTAL_RAY_HIT_VERTEX_RETURN";
const TY_16BIT: &str = "feature:TEXTURE_FORMAT_16BIT_NORM";
const TY_BGRA: &str = "feature:BGRA8UNORM_STORAGE";
const TY_INT64_ATOMIC: &str = "feature:TEXTURE_INT64_ATOMIC";
const TY_ATOMIC: &str = "feature:TEXTURE_ATOMIC";

fn ty_run(
    table: CapabilityTable,
    call: impl FnOnce(&CapabilityTable) -> Result<(), ContractError>,
) -> Probe {
    let log = Arc::new(StepLog::new());
    let table = table.with_log(Arc::clone(&log));
    let result = flatten(call(&table));
    (result, read_keys(&log))
}

/// 段階 15 通り（`S0`〜`S6`・`Unsupported` の理由 3 つ・`ProvidedBySameGpu` の背後実装 5 つ）。
/// 各組は（問合せの値、拒否の文言に載る段階、通るか）。
fn ty_levels() -> Vec<(CapabilityQuery, String, bool)> {
    let mut all = Vec::new();
    for (l, text, pass) in [
        (CapabilityLevel::S0, "S0", false),
        (CapabilityLevel::S1, "S1", false),
        (CapabilityLevel::S2, "S2", true),
        (CapabilityLevel::S3, "S3", true),
        (CapabilityLevel::S4, "S4", true),
        (CapabilityLevel::S5, "S5", true),
        (CapabilityLevel::S6, "S6", true),
    ] {
        all.push((level(l), text.to_string(), pass));
    }
    for (reason, text) in [
        (UnsupportedReason::NoApi, "Unsupported(NoApi)"),
        (UnsupportedReason::NotSupported, "Unsupported(NotSupported)"),
        (
            UnsupportedReason::UnknownFeature,
            "Unsupported(UnknownFeature)",
        ),
    ] {
        all.push((reason_query(reason), text.to_string(), false));
    }
    for backend in BACKENDS {
        all.push((
            reason_query(UnsupportedReason::ProvidedBySameGpu { backend }),
            "Unsupported(ProvidedBySameGpu)".to_string(),
            false,
        ));
    }
    all
}

fn ty_union(members: &[ShaderStageSet]) -> ShaderStageSet {
    members
        .iter()
        .fold(ShaderStageSet::NONE, |all, one| all | *one)
}

/// 9 つの単独、いくつかの和、空の集合。
fn ty_stage_sets() -> Vec<Vec<ShaderStageSet>> {
    use ShaderStageSet as S;
    let mut sets: Vec<Vec<ShaderStageSet>> = ALL_STAGES.iter().map(|s| vec![*s]).collect();
    sets.extend([
        vec![S::VERTEX, S::FRAGMENT],
        vec![S::COMPUTE, S::TASK, S::MESH],
        vec![S::TASK, S::MESH],
        vec![S::ANY_HIT, S::CLOSEST_HIT],
        vec![S::RAY_GENERATION, S::MISS],
        vec![S::RAY_GENERATION, S::CLOSEST_HIT, S::MISS],
        vec![S::COMPUTE, S::VERTEX],
        vec![],
    ]);
    sets
}

const TY_STORAGE: [AccessMode; 3] = [AccessMode::Read, AccessMode::Write, AccessMode::ReadWrite];

fn ty_spaces() -> Vec<AddressSpace> {
    let mut spaces = vec![
        AddressSpace::Function,
        AddressSpace::Private,
        AddressSpace::Workgroup,
        AddressSpace::Uniform,
    ];
    spaces.extend(TY_STORAGE.map(AddressSpace::Storage));
    spaces.extend([
        AddressSpace::Immediate,
        AddressSpace::TaskPayload,
        AddressSpace::RayPayload,
        AddressSpace::IncomingRayPayload,
    ]);
    spaces
}

type ScalarRow = (
    WgslScalar,
    &'static str,
    Option<&'static str>,
    Option<&'static str>,
);

const TY_SCALARS: [ScalarRow; 10] = [
    (WgslScalar::Bool, "bool", None, None),
    (WgslScalar::I32, "i32", None, None),
    (WgslScalar::U32, "u32", None, None),
    (WgslScalar::F32, "f32", None, None),
    (
        WgslScalar::F16,
        "f16",
        Some("f16"),
        Some("feature:SHADER_F16"),
    ),
    (
        WgslScalar::I16,
        "i16",
        Some("wgpu_int16"),
        Some("feature:SHADER_I16"),
    ),
    (
        WgslScalar::U16,
        "u16",
        Some("wgpu_int16"),
        Some("feature:SHADER_I16"),
    ),
    (WgslScalar::F64, "f64", None, Some("feature:SHADER_F64")),
    (WgslScalar::I64, "i64", None, Some("feature:SHADER_INT64")),
    (WgslScalar::U64, "u64", None, Some("feature:SHADER_INT64")),
];

fn ty_scalar_space_rejects(word: &str, space: Option<AddressSpace>) -> bool {
    match word {
        "bool" => matches!(
            space,
            Some(AddressSpace::Uniform | AddressSpace::Storage(_) | AddressSpace::Immediate)
        ),
        "f16" | "i16" | "u16" => matches!(space, Some(AddressSpace::Immediate)),
        _ => false,
    }
}

// TASK-1625（ART-129）: 数値型は宣言、空間、能力の順に照らし、能力は要る型だけが段階 15 通りで読む
#[test]
fn scalar_types_follow_declaration_space_and_capability_order() {
    let mut spaces: Vec<Option<AddressSpace>> = vec![None];
    spaces.extend(ty_spaces().into_iter().map(Some));
    assert_eq!(spaces.len(), 12);
    let levels = ty_levels();
    assert_eq!(levels.len(), 15);
    for (scalar, word, decl, key) in TY_SCALARS {
        for space in &spaces {
            for declared_on in [false, true] {
                let names: Vec<&str> = match decl {
                    Some(d) if declared_on => vec![d],
                    _ => vec![],
                };
                let enabled = declared(&names);
                for (query, text, pass) in &levels {
                    let table = match key {
                        Some(k) => table_off(&[]).with(FeatureId(k), *query),
                        None => CapabilityTable::new().with_default(level(CapabilityLevel::S0)),
                    };
                    let got = ty_run(table, |t| {
                        check_scalar_type(scalar, *space, &enabled, None, t)
                    });
                    let want: Probe = if let Some(d) = decl
                        && !declared_on
                    {
                        (needs_enable(word, d), vec![])
                    } else if ty_scalar_space_rejects(word, *space) {
                        (rule(word, "address space"), vec![])
                    } else if let Some(k) = key {
                        if *pass {
                            (Ok(()), vec![k])
                        } else {
                            (lacks(word, k, text), vec![k])
                        }
                    } else {
                        (Ok(()), vec![])
                    };
                    assert_eq!(got, want, "{word} {space:?} declared={declared_on} {text}");
                    if let (Err(reason), true) = (&got.0, !pass) {
                        for backend in BACKENDS {
                            assert!(!reason.contains(&format!("{backend:?}")), "{reason}");
                        }
                    }
                }
            }
        }
    }
}

const TY_OPAQUE: [&str; 4] = [
    "sampler",
    "sampler_comparison",
    "acceleration_structure",
    "ray_query",
];
const TY_RAY_DECLS: [&str; 3] = [
    "wgpu_ray_query",
    "wgpu_ray_tracing_pipeline",
    "wgpu_ray_query_vertex_return",
];

fn ty_opaque_expected(name: &str, vertex_return: bool, decls: &[&str], off: &[&str]) -> Probe {
    let word = if vertex_return {
        format!("{name}<vertex_return>")
    } else {
        name.to_string()
    };
    let has = |d: &str| decls.contains(&d);
    let ray = name == "acceleration_structure" || name == "ray_query";
    if name == "acceleration_structure" && !(has(TY_RAY_DECLS[0]) || has(TY_RAY_DECLS[1])) {
        let tail = "wgpu_ray_query or wgpu_ray_tracing_pipeline";
        return (needs_enable(&word, tail), vec![]);
    }
    if name == "ray_query" && !has(TY_RAY_DECLS[0]) {
        return (needs_enable(&word, TY_RAY_DECLS[0]), vec![]);
    }
    if ray && vertex_return && !has(TY_RAY_DECLS[2]) {
        return (needs_enable(&word, TY_RAY_DECLS[2]), vec![]);
    }
    if !ray && vertex_return {
        return (rule(&word, "operand"), vec![]);
    }
    let mut reads = Vec::new();
    if name == "acceleration_structure" {
        reads.push(TY_RAY_QUERY);
        if off.contains(&TY_RAY_QUERY) {
            reads.push(TY_RAY_PIPELINE);
            if off.contains(&TY_RAY_PIPELINE) {
                let seen = "EXPERIMENTAL_RAY_QUERY=S0, EXPERIMENTAL_RAY_TRACING_PIPELINES=S0";
                let text = format!("language item not supported by device: {word}: {seen}");
                return (Err(text), reads);
            }
        }
    }
    if name == "ray_query" {
        reads.push(TY_RAY_QUERY);
        if off.contains(&TY_RAY_QUERY) {
            return (lacks(&word, TY_RAY_QUERY, "S0"), reads);
        }
    }
    if ray && vertex_return {
        reads.push(TY_RAY_VERTEX);
        if off.contains(&TY_RAY_VERTEX) {
            return (lacks(&word, TY_RAY_VERTEX, "S0"), reads);
        }
    }
    (Ok(()), reads)
}

// TASK-1625（ART-129）: 名前だけの型は宣言 8 通りと能力 6 通りで、宣言、型の規則、能力の順に照らす
#[test]
fn opaque_types_follow_declaration_and_capability() {
    let offs: [&[&str]; 6] = [
        &[],
        &[TY_RAY_QUERY],
        &[TY_RAY_PIPELINE],
        &[TY_RAY_QUERY, TY_RAY_PIPELINE],
        &[TY_RAY_VERTEX],
        &[TY_RAY_QUERY, TY_RAY_PIPELINE, TY_RAY_VERTEX],
    ];
    for name in TY_OPAQUE {
        for vertex_return in [false, true] {
            for mask in 0..8usize {
                let decls: Vec<&str> = (0..3)
                    .filter(|i| mask & (1 << i) != 0)
                    .map(|i| TY_RAY_DECLS[i])
                    .collect();
                let enabled = declared(&decls);
                for off in offs {
                    let got = ty_run(table_off(off), |t| {
                        check_opaque_type(name, vertex_return, &enabled, None, t)
                    });
                    let want = ty_opaque_expected(name, vertex_return, &decls, off);
                    assert_eq!(got, want, "{name} vr={vertex_return} {decls:?} {off:?}");
                }
            }
        }
    }
    let none = declared(&[]);
    let got = ty_run(table_s2(), |t| {
        check_opaque_type("acceleration_structure", false, &none, None, t)
    });
    assert_eq!(
        got,
        (
            needs_enable(
                "acceleration_structure",
                "wgpu_ray_query or wgpu_ray_tracing_pipeline"
            ),
            vec![]
        )
    );
    let one = declared(&["wgpu_ray_tracing_pipeline"]);
    let off = table_off(&[TY_RAY_QUERY, TY_RAY_PIPELINE]);
    let got = ty_run(off, |t| {
        check_opaque_type("acceleration_structure", false, &one, None, t)
    });
    assert_eq!(
        got,
        (
            Err(concat!(
                "language item not supported by device: acceleration_structure: ",
                "EXPERIMENTAL_RAY_QUERY=S0, EXPERIMENTAL_RAY_TRACING_PIPELINES=S0"
            )
            .to_string()),
            vec![TY_RAY_QUERY, TY_RAY_PIPELINE]
        )
    );
    let off = table_off(&[TY_RAY_QUERY]);
    let got = ty_run(off, |t| {
        check_opaque_type("acceleration_structure", false, &one, None, t)
    });
    assert_eq!(got, (Ok(()), vec![TY_RAY_QUERY, TY_RAY_PIPELINE]));
    let all = declared(&TY_RAY_DECLS);
    let got = ty_run(table_s2(), |t| {
        check_opaque_type("ray_query", true, &all, None, t)
    });
    assert_eq!(got, (Ok(()), vec![TY_RAY_QUERY, TY_RAY_VERTEX]));
    let got = ty_run(table_s2(), |t| {
        check_opaque_type("sampler_comparison", true, &all, None, t)
    });
    assert_eq!(
        got,
        (rule("sampler_comparison<vertex_return>", "operand"), vec![])
    );
}

// TASK-1625（ART-129）: 表に無い型の名前は鍵を引かずに表に無い名前として拒み、載せられない名前はバイト数にする
#[test]
fn opaque_unknown_names_are_rejected_without_reads() {
    let long = "a".repeat(65);
    let edge = "a".repeat(64);
    let cases = [
        ("no_such", "no_such".to_string()),
        ("", String::new()),
        ("Sampler", "Sampler".to_string()),
        ("a b", "3 bytes".to_string()),
        (long.as_str(), "65 bytes".to_string()),
        (edge.as_str(), edge.clone()),
        ("位置", "6 bytes".to_string()),
    ];
    let all = declared(&TY_RAY_DECLS);
    for (name, tail) in cases {
        for vertex_return in [false, true] {
            let got = ty_run(table_s2(), |t| {
                check_opaque_type(name, vertex_return, &all, None, t)
            });
            assert_eq!(got, (unrecognized(&tail), vec![]), "{name:?}");
        }
    }
}

struct SpaceRow {
    space: AddressSpace,
    word: &'static str,
    decl: Option<&'static str>,
    stages: Option<&'static [ShaderStageSet]>,
    key: Option<&'static str>,
}

const TY_ANY_STAGE: Option<&[ShaderStageSet]> = None;

fn ty_space_rows() -> Vec<SpaceRow> {
    let row = |space, word, decl, stages, key| SpaceRow {
        space,
        word,
        decl,
        stages,
        key,
    };
    vec![
        row(AddressSpace::Function, "function", None, TY_ANY_STAGE, None),
        row(AddressSpace::Private, "private", None, TY_ANY_STAGE, None),
        row(
            AddressSpace::Workgroup,
            "workgroup",
            None,
            Some(COMPUTE_FAMILY),
            None,
        ),
        row(AddressSpace::Uniform, "uniform", None, TY_ANY_STAGE, None),
        row(
            AddressSpace::Storage(AccessMode::Read),
            "storage",
            None,
            TY_ANY_STAGE,
            None,
        ),
        row(
            AddressSpace::Storage(AccessMode::Write),
            "storage",
            None,
            TY_ANY_STAGE,
            None,
        ),
        row(
            AddressSpace::Storage(AccessMode::ReadWrite),
            "storage",
            None,
            TY_ANY_STAGE,
            None,
        ),
        row(
            AddressSpace::Immediate,
            "immediate",
            None,
            TY_ANY_STAGE,
            Some("feature:IMMEDIATES"),
        ),
        row(
            AddressSpace::TaskPayload,
            "task_payload",
            Some("wgpu_mesh_shader"),
            Some(&[ShaderStageSet::TASK, ShaderStageSet::MESH]),
            Some("feature:EXPERIMENTAL_MESH_SHADER"),
        ),
        row(
            AddressSpace::RayPayload,
            "ray_payload",
            Some("wgpu_ray_tracing_pipeline"),
            Some(&[
                ShaderStageSet::RAY_GENERATION,
                ShaderStageSet::CLOSEST_HIT,
                ShaderStageSet::MISS,
            ]),
            Some(TY_RAY_PIPELINE),
        ),
        row(
            AddressSpace::IncomingRayPayload,
            "incoming_ray_payload",
            Some("wgpu_ray_tracing_pipeline"),
            Some(&[
                ShaderStageSet::ANY_HIT,
                ShaderStageSet::CLOSEST_HIT,
                ShaderStageSet::MISS,
            ]),
            Some(TY_RAY_PIPELINE),
        ),
    ]
}

fn ty_space_expected(
    row: &SpaceRow,
    members: &[ShaderStageSet],
    writes: bool,
    declared_on: bool,
    off: &[&str],
) -> Probe {
    let word = row.word;
    if let Some(d) = row.decl
        && !declared_on
    {
        return (needs_enable(word, d), vec![]);
    }
    if let Some(allowed) = row.stages
        && members.iter().any(|m| !allowed.contains(m))
    {
        return (rule(word, "stage"), vec![]);
    }
    let rejects = match row.space {
        AddressSpace::Storage(AccessMode::Write) => true,
        AddressSpace::Uniform
        | AddressSpace::Storage(AccessMode::Read)
        | AddressSpace::Immediate => writes,
        AddressSpace::TaskPayload => writes && members.contains(&ShaderStageSet::MESH),
        _ => false,
    };
    if rejects {
        return (rule(word, "access mode"), vec![]);
    }
    let mut keys: Vec<&str> = row.key.into_iter().collect();
    if row.space == AddressSpace::Storage(AccessMode::ReadWrite) {
        if members.contains(&ShaderStageSet::VERTEX) {
            keys.push(TY_VWS);
        }
        if members.contains(&ShaderStageSet::FRAGMENT) {
            keys.push(TY_FWS);
        }
    }
    let mut reads = Vec::new();
    for key in keys {
        reads.push(key);
        if off.contains(&key) {
            return (lacks(word, key, "S0"), reads);
        }
    }
    (Ok(()), reads)
}

fn ty_space_sweep(rows: &[SpaceRow]) {
    for row in rows {
        let mut offs: Vec<Vec<&'static str>> = vec![vec![], vec![TY_VWS], vec![TY_FWS]];
        offs.push(vec![TY_VWS, TY_FWS]);
        if let Some(k) = row.key {
            offs.push(vec![k]);
        }
        for members in ty_stage_sets() {
            let stages = ty_union(&members);
            for writes in [false, true] {
                for declared_on in [false, true] {
                    let names: Vec<&str> = match row.decl {
                        Some(d) if declared_on => vec![d],
                        _ => vec![],
                    };
                    let enabled = declared(&names);
                    for off in &offs {
                        let got = ty_run(table_off(off), |t| {
                            check_address_space(row.space, stages, writes, &enabled, None, t)
                        });
                        let want = ty_space_expected(row, &members, writes, declared_on, off);
                        assert_eq!(
                            got, want,
                            "{:?} {members:?} writes={writes} declared={declared_on} {off:?}",
                            row.space
                        );
                    }
                }
            }
        }
    }
}

// TASK-1625（ART-130）: 空間は宣言、段、書き込み、能力の順に照らし、段の和と空の集合を含めて表のとおりに通す
#[test]
fn address_spaces_follow_declaration_stage_access_and_capability() {
    let rows = ty_space_rows();
    assert_eq!(rows.len(), 11);
    let others: Vec<SpaceRow> = rows
        .into_iter()
        .filter(|r| r.space != AddressSpace::Storage(AccessMode::ReadWrite))
        .collect();
    ty_space_sweep(&others);
    let enabled = declared(&["wgpu_mesh_shader"]);
    let run = |members: &[ShaderStageSet], writes| {
        ty_run(table_s2(), |t| {
            check_address_space(
                AddressSpace::TaskPayload,
                ty_union(members),
                writes,
                &enabled,
                None,
                t,
            )
        })
    };
    let reads = vec!["feature:EXPERIMENTAL_MESH_SHADER"];
    assert_eq!(run(&[ShaderStageSet::TASK], true), (Ok(()), reads.clone()));
    assert_eq!(
        run(&[ShaderStageSet::MESH], true),
        (rule("task_payload", "access mode"), vec![])
    );
    assert_eq!(
        run(&[ShaderStageSet::TASK, ShaderStageSet::MESH], true),
        (rule("task_payload", "access mode"), vec![])
    );
    assert_eq!(run(&[ShaderStageSet::MESH], false), (Ok(()), reads));
    assert_eq!(
        run(&[ShaderStageSet::VERTEX], false),
        (rule("task_payload", "stage"), vec![])
    );
}

// TASK-1625（ART-130）: 書き込める storage は頂点と fragment の段だけが鍵を引き、書き込みの有無に依らない
#[test]
fn writable_storage_reads_keys_only_for_vertex_and_fragment() {
    let rows = ty_space_rows();
    let rw: Vec<SpaceRow> = rows
        .into_iter()
        .filter(|r| r.space == AddressSpace::Storage(AccessMode::ReadWrite))
        .collect();
    assert_eq!(rw.len(), 1);
    ty_space_sweep(&rw);
    let both_off = [TY_VWS, TY_FWS];
    let rw_space = AddressSpace::Storage(AccessMode::ReadWrite);
    let none = declared(&[]);
    let probe = |space, members: &[ShaderStageSet], writes, off: &[&'static str]| {
        ty_run(table_off(off), |t| {
            check_address_space(space, ty_union(members), writes, &none, None, t)
        })
    };
    for writes in [false, true] {
        for stage in [
            ShaderStageSet::COMPUTE,
            ShaderStageSet::TASK,
            ShaderStageSet::MESH,
            ShaderStageSet::RAY_GENERATION,
            ShaderStageSet::ANY_HIT,
            ShaderStageSet::CLOSEST_HIT,
            ShaderStageSet::MISS,
        ] {
            assert_eq!(
                probe(rw_space, &[stage], writes, &both_off),
                (Ok(()), vec![])
            );
        }
        assert_eq!(
            probe(
                rw_space,
                &[ShaderStageSet::VERTEX, ShaderStageSet::FRAGMENT],
                writes,
                &both_off
            ),
            (lacks("storage", TY_VWS, "S0"), vec![TY_VWS])
        );
        assert_eq!(
            probe(
                rw_space,
                &[ShaderStageSet::VERTEX, ShaderStageSet::FRAGMENT],
                writes,
                &[TY_FWS]
            ),
            (lacks("storage", TY_FWS, "S0"), vec![TY_VWS, TY_FWS])
        );
        assert_eq!(
            probe(rw_space, &[ShaderStageSet::FRAGMENT], writes, &both_off),
            (
                Err(concat!(
                    "language item not supported by device: storage: ",
                    "downlevel:FRAGMENT_WRITABLE_STORAGE=S0"
                )
                .to_string()),
                vec![TY_FWS]
            )
        );
    }
    let read = AddressSpace::Storage(AccessMode::Read);
    assert_eq!(
        probe(
            read,
            &[ShaderStageSet::VERTEX, ShaderStageSet::FRAGMENT],
            false,
            &both_off
        ),
        (Ok(()), vec![])
    );
    let write = AddressSpace::Storage(AccessMode::Write);
    for stage in ALL_STAGES {
        assert_eq!(
            probe(write, &[stage], false, &both_off),
            (rule("storage", "access mode"), vec![])
        );
    }
}

type TyFormatRow = (&'static str, TextureFormat);

const TY_FORMATS: [TyFormatRow; 41] = [
    ("r8unorm", TextureFormat::R8Unorm),
    ("r8snorm", TextureFormat::R8Snorm),
    ("r8uint", TextureFormat::R8Uint),
    ("r8sint", TextureFormat::R8Sint),
    ("r16unorm", TextureFormat::R16Unorm),
    ("r16snorm", TextureFormat::R16Snorm),
    ("r16uint", TextureFormat::R16Uint),
    ("r16sint", TextureFormat::R16Sint),
    ("r16float", TextureFormat::R16Float),
    ("rg8unorm", TextureFormat::Rg8Unorm),
    ("rg8snorm", TextureFormat::Rg8Snorm),
    ("rg8uint", TextureFormat::Rg8Uint),
    ("rg8sint", TextureFormat::Rg8Sint),
    ("r32uint", TextureFormat::R32Uint),
    ("r32sint", TextureFormat::R32Sint),
    ("r32float", TextureFormat::R32Float),
    ("rg16unorm", TextureFormat::Rg16Unorm),
    ("rg16snorm", TextureFormat::Rg16Snorm),
    ("rg16uint", TextureFormat::Rg16Uint),
    ("rg16sint", TextureFormat::Rg16Sint),
    ("rg16float", TextureFormat::Rg16Float),
    ("rgba8unorm", TextureFormat::Rgba8Unorm),
    ("rgba8snorm", TextureFormat::Rgba8Snorm),
    ("rgba8uint", TextureFormat::Rgba8Uint),
    ("rgba8sint", TextureFormat::Rgba8Sint),
    ("rgb10a2uint", TextureFormat::Rgb10a2Uint),
    ("rgb10a2unorm", TextureFormat::Rgb10a2Unorm),
    ("rg11b10ufloat", TextureFormat::Rg11b10Ufloat),
    ("r64uint", TextureFormat::R64Uint),
    ("rg32uint", TextureFormat::Rg32Uint),
    ("rg32sint", TextureFormat::Rg32Sint),
    ("rg32float", TextureFormat::Rg32Float),
    ("rgba16unorm", TextureFormat::Rgba16Unorm),
    ("rgba16snorm", TextureFormat::Rgba16Snorm),
    ("rgba16uint", TextureFormat::Rgba16Uint),
    ("rgba16sint", TextureFormat::Rgba16Sint),
    ("rgba16float", TextureFormat::Rgba16Float),
    ("rgba32uint", TextureFormat::Rgba32Uint),
    ("rgba32sint", TextureFormat::Rgba32Sint),
    ("rgba32float", TextureFormat::Rgba32Float),
    ("bgra8unorm", TextureFormat::Bgra8Unorm),
];

const TY_TEXTURES: [(&str, Option<&str>); 13] = [
    ("texture_1d", None),
    ("texture_2d", None),
    ("texture_2d_array", None),
    ("texture_3d", None),
    ("texture_cube", None),
    ("texture_multisampled_2d", None),
    ("texture_depth_2d", None),
    ("texture_depth_2d_array", None),
    ("texture_depth_cube", None),
    ("texture_depth_multisampled_2d", None),
    ("texture_cube_array", Some("downlevel:CUBE_ARRAY_TEXTURES")),
    (
        "texture_depth_cube_array",
        Some("downlevel:CUBE_ARRAY_TEXTURES"),
    ),
    ("texture_external", Some("feature:EXTERNAL_TEXTURE")),
];

const TY_STORAGE_TEXTURES: [&str; 4] = [
    "texture_storage_1d",
    "texture_storage_2d",
    "texture_storage_2d_array",
    "texture_storage_3d",
];

// TASK-1625（ART-132）: テクスチャ型は 13 個を表のとおり通し、storage の 4 個は operand、表に無い名前は鍵を引かずに拒む
#[test]
fn texture_types_follow_the_table() {
    for (name, key) in TY_TEXTURES {
        let ok = ty_run(table_s2(), |t| check_texture_type(name, None, t));
        assert_eq!(ok, (Ok(()), key.into_iter().collect()), "{name}");
        let off: Vec<&'static str> = key.into_iter().collect();
        let got = ty_run(table_off(&off), |t| check_texture_type(name, None, t));
        let want: Probe = match key {
            Some(k) => (lacks(name, k, "S0"), vec![k]),
            None => (Ok(()), vec![]),
        };
        assert_eq!(got, want, "{name}");
        let other = ty_run(table_s2(), |t| {
            check_storage_texture_type(
                name,
                TextureFormat::Rgba8Unorm,
                StorageTextureAccess::WriteOnly,
                ShaderStageSet::COMPUTE,
                None,
                t,
            )
        });
        assert_eq!(other, (unrecognized(name), vec![]), "{name}");
    }
    for name in TY_STORAGE_TEXTURES {
        let got = ty_run(table_s2(), |t| check_texture_type(name, None, t));
        assert_eq!(got, (rule(name, "operand"), vec![]), "{name}");
    }
    for name in [
        "texture_4d",
        "",
        "Texture_2d",
        "texture_storage_cube",
        "位置",
    ] {
        let tail = if name == "位置" { "6 bytes" } else { name };
        let got = ty_run(table_s2(), |t| check_texture_type(name, None, t));
        assert_eq!(got, (unrecognized(tail), vec![]), "{name:?}");
    }
}

// TASK-1625（ART-132）: storage の形式の綴りは 41 個だけが完全一致で形式へ写り、ほかは None
#[test]
fn storage_texel_formats_map_exactly_forty_one_names() {
    for (name, format) in TY_FORMATS {
        assert_eq!(storage_texel_format(name), Some(format), "{name}");
    }
    for (i, (name, _)) in TY_FORMATS.iter().enumerate() {
        assert!(!TY_FORMATS[..i].iter().any(|(n, _)| n == name), "{name}");
    }
    for name in [
        "rgba8unorm-srgb",
        "RGBA8UNORM",
        "depth32float",
        "",
        "rgba8unorm ",
        "bgra8unorm-srgb",
    ] {
        assert_eq!(storage_texel_format(name), None, "{name:?}");
    }
}

const TY_ACCESSES: [(StorageTextureAccess, &str, &str, TextureFormatFeature); 4] = [
    (
        StorageTextureAccess::ReadOnly,
        "read",
        "StorageReadOnly",
        TextureFormatFeature::StorageReadOnly,
    ),
    (
        StorageTextureAccess::WriteOnly,
        "write",
        "StorageWriteOnly",
        TextureFormatFeature::StorageWriteOnly,
    ),
    (
        StorageTextureAccess::ReadWrite,
        "read_write",
        "StorageReadWrite",
        TextureFormatFeature::StorageReadWrite,
    ),
    (
        StorageTextureAccess::Atomic,
        "atomic",
        "StorageAtomic",
        TextureFormatFeature::StorageAtomic,
    ),
];

type Weak = Option<(TextureFormatFeature, Option<CapabilityQuery>)>;

/// 形式ごとの値を返す device。`weak` の要素だけを省くか別の値にし、呼ばれた回数を数える。
struct FormatDevice {
    table: CapabilityTable,
    weak: Weak,
    calls: Cell<usize>,
}

impl Capabilities for FormatDevice {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.table.query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        &TY_LIMITS
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        self.table.query_ex(feature)
    }

    fn texture_format_features(&self, _: TextureFormat) -> TextureFormatFeatures {
        self.calls.set(self.calls.get() + 1);
        let s2 = level(CapabilityLevel::S2);
        let mut elements = vec![(TextureFormatFeature::UsageStorageBinding, s2)];
        for (_, _, _, element) in TY_ACCESSES {
            match self.weak {
                Some((weak, replaced)) if weak == element => {
                    if let Some(query) = replaced {
                        elements.push((element, query));
                    }
                }
                _ => elements.push((element, s2)),
            }
        }
        TextureFormatFeatures::new(s2, &elements).expect("valid elements")
    }
}

/// 結果、読んだ鍵の並び、形式ごとの値を引いた回数。
fn ty_fmt_run(
    off: &[&'static str],
    weak: Weak,
    call: impl FnOnce(&FormatDevice) -> Result<(), ContractError>,
) -> (Probe, usize) {
    let log = Arc::new(StepLog::new());
    let device = FormatDevice {
        table: table_off(off).with_log(Arc::clone(&log)),
        weak,
        calls: Cell::new(0),
    };
    let result = flatten(call(&device));
    ((result, read_keys(&log)), device.calls.get())
}

fn ty_format_key(format: TextureFormat) -> Option<&'static str> {
    match format {
        TextureFormat::R16Unorm
        | TextureFormat::R16Snorm
        | TextureFormat::Rg16Unorm
        | TextureFormat::Rg16Snorm
        | TextureFormat::Rgba16Unorm
        | TextureFormat::Rgba16Snorm => Some(TY_16BIT),
        TextureFormat::Bgra8Unorm => Some(TY_BGRA),
        TextureFormat::R64Uint => Some(TY_INT64_ATOMIC),
        _ => None,
    }
}

/// 形式とアクセスが要る鍵（計算段で、照らす順）。
fn ty_required(format: TextureFormat, access: StorageTextureAccess) -> Vec<&'static str> {
    let mut keys: Vec<&'static str> = ty_format_key(format).into_iter().collect();
    if access == StorageTextureAccess::Atomic && format != TextureFormat::R64Uint {
        keys.push(TY_ATOMIC);
    }
    keys
}

fn ty_storage_call(
    d: &impl Capabilities,
    format: TextureFormat,
    access: StorageTextureAccess,
    stages: ShaderStageSet,
) -> Result<(), ContractError> {
    check_storage_texture_type("texture_storage_2d", format, access, stages, None, d)
}

fn ty_storage_named_call(
    type_name: &str,
    d: &impl Capabilities,
    format: TextureFormat,
    access: StorageTextureAccess,
) -> Result<(), ContractError> {
    check_storage_texture_type(type_name, format, access, ShaderStageSet::COMPUTE, None, d)
}

fn ty_storage_word(name: &str, access: &str) -> String {
    format!("texture_storage_2d<{name}, {access}>")
}

fn ty_element_missing(word: &str, element: &str, text: &str) -> Outcome {
    Err(format!(
        "language item not supported by device: {word}: {element}={text}"
    ))
}

// TASK-1625（ART-132）: 形式 41 個とアクセス 4 個は、全部の要素が S2 なら通り、要る鍵と要素を 1 つずつ欠くと欠けたものを返す
#[test]
fn storage_textures_follow_format_access_and_elements() {
    assert_eq!(TY_FORMATS.len(), 41);
    for (name, format) in TY_FORMATS {
        for (access, access_name, element_name, element) in TY_ACCESSES {
            let word = ty_storage_word(name, access_name);
            let required = ty_required(format, access);
            let compute = ShaderStageSet::COMPUTE;
            let got = ty_fmt_run(&[], None, |d| ty_storage_call(d, format, access, compute));
            assert_eq!(got, ((Ok(()), required.clone()), 1), "{word}");
            for (i, key) in required.iter().enumerate() {
                let got = ty_fmt_run(&[key], None, |d| {
                    ty_storage_call(d, format, access, compute)
                });
                let want = ((lacks(&word, key, "S0"), required[..=i].to_vec()), 0);
                assert_eq!(got, want, "{word} {key}");
            }
            for replaced in [None, Some(level(CapabilityLevel::S1))] {
                let text = if replaced.is_some() {
                    "S1"
                } else {
                    "Unsupported(UnknownFeature)"
                };
                let got = ty_fmt_run(&[], Some((element, replaced)), |d| {
                    ty_storage_call(d, format, access, compute)
                });
                let want = (
                    (
                        ty_element_missing(&word, element_name, text),
                        required.clone(),
                    ),
                    1,
                );
                assert_eq!(got, want, "{word} {text}");
                for (other, _, _, other_element) in TY_ACCESSES {
                    if other == access {
                        continue;
                    }
                    let got = ty_fmt_run(&[], Some((other_element, replaced)), |d| {
                        ty_storage_call(d, format, access, compute)
                    });
                    assert_eq!(
                        got,
                        ((Ok(()), required.clone()), 1),
                        "{word} {other_element:?}"
                    );
                }
            }
        }
    }
    let word = ty_storage_word("r64uint", "atomic");
    let got = ty_fmt_run(&[TY_ATOMIC], None, |d| {
        ty_storage_call(
            d,
            TextureFormat::R64Uint,
            StorageTextureAccess::Atomic,
            ShaderStageSet::COMPUTE,
        )
    });
    assert_eq!(got, ((Ok(()), vec![TY_INT64_ATOMIC]), 1), "{word}");
    for format in [TextureFormat::Rgba8UnormSrgb, TextureFormat::Depth32Float] {
        let got = ty_fmt_run(&[], None, |d| {
            ty_storage_call(
                d,
                format,
                StorageTextureAccess::WriteOnly,
                ShaderStageSet::COMPUTE,
            )
        });
        assert_eq!(
            got,
            ((rule("texture_storage_2d", "operand"), vec![]), 0),
            "{format:?}"
        );
    }
}

// TASK-1625（ART-132）: storage texture の書き込みの鍵は ReadOnly 以外が頂点と fragment で引き、形式とアクセスの鍵が先に返る
#[test]
fn storage_texture_write_keys_follow_stage_and_access() {
    let offs: [&[&'static str]; 4] = [&[], &[TY_VWS], &[TY_FWS], &[TY_VWS, TY_FWS]];
    let format = TextureFormat::Rgba8Unorm;
    for (access, access_name, _, _) in TY_ACCESSES {
        let word = ty_storage_word("rgba8unorm", access_name);
        for members in ty_stage_sets() {
            let stages = ty_union(&members);
            for off in offs {
                let got = ty_fmt_run(off, None, |d| ty_storage_call(d, format, access, stages));
                let mut keys: Vec<&'static str> = Vec::new();
                if access == StorageTextureAccess::Atomic {
                    keys.push(TY_ATOMIC);
                }
                if access != StorageTextureAccess::ReadOnly {
                    if members.contains(&ShaderStageSet::VERTEX) {
                        keys.push(TY_VWS);
                    }
                    if members.contains(&ShaderStageSet::FRAGMENT) {
                        keys.push(TY_FWS);
                    }
                }
                let mut reads = Vec::new();
                let mut want = None;
                for key in keys {
                    reads.push(key);
                    if off.contains(&key) {
                        want = Some(((lacks(&word, key, "S0"), reads.clone()), 0));
                        break;
                    }
                }
                let want = want.unwrap_or(((Ok(()), reads), 1));
                assert_eq!(got, want, "{word} {members:?} {off:?}");
            }
        }
    }
    let both = [TY_VWS, TY_FWS];
    let vertex = ShaderStageSet::VERTEX;
    let word = ty_storage_word("r16unorm", "write");
    let got = ty_fmt_run(&[TY_16BIT, TY_VWS], None, |d| {
        ty_storage_call(
            d,
            TextureFormat::R16Unorm,
            StorageTextureAccess::WriteOnly,
            vertex,
        )
    });
    assert_eq!(got, ((lacks(&word, TY_16BIT, "S0"), vec![TY_16BIT]), 0));
    let word = ty_storage_word("rgba8unorm", "atomic");
    let got = ty_fmt_run(&[TY_ATOMIC, TY_VWS], None, |d| {
        ty_storage_call(d, format, StorageTextureAccess::Atomic, vertex)
    });
    assert_eq!(got, ((lacks(&word, TY_ATOMIC, "S0"), vec![TY_ATOMIC]), 0));
    let word = ty_storage_word("rgba8unorm", "write");
    let weak = Some((TextureFormatFeature::StorageWriteOnly, None));
    let got = ty_fmt_run(&both, weak, |d| {
        ty_storage_call(d, format, StorageTextureAccess::WriteOnly, vertex)
    });
    assert_eq!(got, ((lacks(&word, TY_VWS, "S0"), vec![TY_VWS]), 0));
    let got = ty_fmt_run(&both, None, |d| {
        ty_storage_call(d, format, StorageTextureAccess::ReadOnly, vertex)
    });
    assert_eq!(got, ((Ok(()), vec![]), 1));
}

// TASK-1625（ART-132）: 形式ごとの値を返さない device は、どの形式とアクセスの組も要素の欠けで拒み、形式の鍵を 1 回だけ読む
#[test]
fn devices_without_format_elements_reject_every_pair() {
    for (name, format) in TY_FORMATS {
        for (access, access_name, element_name, _) in TY_ACCESSES {
            let word = ty_storage_word(name, access_name);
            let got = ty_run(table_s2(), |t| {
                ty_storage_call(t, format, access, ShaderStageSet::COMPUTE)
            });
            let texformat = format!("texformat:{format:?}");
            let mut reads = ty_required(format, access);
            reads.push(texformat.as_str());
            let want_reads: Vec<&str> = reads;
            assert_eq!(
                got.0,
                ty_element_missing(&word, element_name, "Unsupported(UnknownFeature)")
            );
            assert_eq!(got.1, want_reads, "{word}");
        }
    }
}

// TASK-1625（ART-132）: 形式ごとの値は規則を全部通った後に 1 回だけ引き、表に無い名前と operand の拒否では引かない
#[test]
fn format_elements_are_read_once_and_only_after_the_rules() {
    let compute = ShaderStageSet::COMPUTE;
    let format = TextureFormat::Rgba8Unorm;
    let access = StorageTextureAccess::ReadWrite;
    let got = ty_fmt_run(&[], None, |d| {
        check_storage_texture_type("texture_2d", format, access, compute, None, d)
    });
    assert_eq!(got, ((unrecognized("texture_2d"), vec![]), 0));
    let got = ty_fmt_run(&[], None, |d| {
        check_storage_texture_type("", format, access, compute, None, d)
    });
    assert_eq!(got, ((unrecognized(""), vec![]), 0));
    let got = ty_fmt_run(&[], None, |d| {
        ty_storage_call(d, TextureFormat::Rgba8UnormSrgb, access, compute)
    });
    assert_eq!(got, ((rule("texture_storage_2d", "operand"), vec![]), 0));
    let got = ty_fmt_run(&[], None, |d| ty_storage_call(d, format, access, compute));
    assert_eq!(got, ((Ok(()), vec![]), 1));
    let weak = Some((TextureFormatFeature::StorageReadWrite, None));
    let got = ty_fmt_run(&[], weak, |d| ty_storage_call(d, format, access, compute));
    assert_eq!(got.1, 1);
    assert!(got.0.0.is_err());
}

// TASK-1625（ART-132）: 4 種の storage texture 名はどれも同じ規則で受理され、拒否の語に名前が反映される
#[test]
fn every_storage_texture_name_is_accepted_and_named_in_errors() {
    let format = TextureFormat::Rgba8Unorm;
    let access = StorageTextureAccess::WriteOnly;
    for type_name in TY_STORAGE_TEXTURES {
        let got = ty_fmt_run(&[], None, |d| {
            ty_storage_named_call(type_name, d, format, access)
        });
        assert_eq!(got, ((Ok(()), vec![]), 1), "{type_name}");
        let got = ty_fmt_run(&[], None, |d| {
            ty_storage_named_call(type_name, d, TextureFormat::Rgba8UnormSrgb, access)
        });
        assert_eq!(
            got,
            ((rule(type_name, "operand"), vec![]), 0),
            "{type_name}"
        );
        let key = ty_format_key(TextureFormat::Bgra8Unorm).expect("bgra8unorm は鍵が要る");
        let got = ty_fmt_run(&[key], None, |d| {
            ty_storage_named_call(type_name, d, TextureFormat::Bgra8Unorm, access)
        });
        let word = format!("{type_name}<bgra8unorm, write>");
        assert_eq!(got.0.0, lacks(&word, key, "S0"), "{type_name}");
    }
}

// メモリレイアウトの組み立てとアドレス空間への照らし（TASK-1625 の 7/8）。
// 期待の整列・大きさ・語・文言はリテラルで書き、実装の表を呼んで作らない。

use fandhe_silicon_core::wgsl::{HostLayout, StructMember, check_host_layout};

const HL_READ: AddressSpace = AddressSpace::Storage(AccessMode::Read);
const HL_READ_WRITE: AddressSpace = AddressSpace::Storage(AccessMode::ReadWrite);

const HL_NUMERIC: [WgslScalar; 9] = [
    WgslScalar::F16,
    WgslScalar::I16,
    WgslScalar::U16,
    WgslScalar::I32,
    WgslScalar::U32,
    WgslScalar::F32,
    WgslScalar::F64,
    WgslScalar::I64,
    WgslScalar::U64,
];

fn hl_scalar(s: WgslScalar) -> HostLayout {
    HostLayout::scalar(s).expect("scalar")
}

fn hl_vector(n: u32, s: WgslScalar) -> HostLayout {
    HostLayout::vector(n, s).expect("vector")
}

fn hl_matrix(c: u32, r: u32, s: WgslScalar) -> HostLayout {
    HostLayout::matrix(c, r, s).expect("matrix")
}

fn hl_array(l: &HostLayout, count: Option<u32>) -> HostLayout {
    HostLayout::array(l, count).expect("array")
}

fn hl_struct(members: &[StructMember]) -> HostLayout {
    HostLayout::structure(members).expect("struct")
}

fn hl_member(l: HostLayout) -> StructMember {
    StructMember::new(l)
}

fn hl_dims(l: &HostLayout) -> (u32, Option<u32>) {
    (l.align(), l.size())
}

fn hl_err(r: Result<HostLayout, ContractError>) -> Outcome {
    match r {
        Ok(l) => panic!("expected an error: {l:?}"),
        Err(e) => flatten(Err(e)),
    }
}

fn hl_check(l: &HostLayout, space: AddressSpace) -> Outcome {
    flatten(check_host_layout(l, space))
}

// TASK-1625（ART-129）: 数値型は幅がそのまま整列と大きさになる
#[test]
fn layout_scalars_have_width_alignment_and_size() {
    for (s, w) in [
        (WgslScalar::F16, 2),
        (WgslScalar::I16, 2),
        (WgslScalar::U16, 2),
        (WgslScalar::I32, 4),
        (WgslScalar::U32, 4),
        (WgslScalar::F32, 4),
        (WgslScalar::F64, 8),
        (WgslScalar::I64, 8),
        (WgslScalar::U64, 8),
    ] {
        assert_eq!(hl_dims(&hl_scalar(s)), (w, Some(w)));
    }
}

// TASK-1625（ART-129）: ベクトルは成分数と幅で整列と大きさが決まり、成分数 2〜4 の外は拒む
#[test]
fn layout_vectors_follow_component_count_and_width() {
    for s in HL_NUMERIC {
        let (n2, n3, n4) = match s {
            WgslScalar::F16 | WgslScalar::I16 | WgslScalar::U16 => ((4, 4), (8, 6), (8, 8)),
            WgslScalar::F64 | WgslScalar::I64 | WgslScalar::U64 => ((16, 16), (32, 24), (32, 32)),
            _ => ((8, 8), (16, 12), (16, 16)),
        };
        assert_eq!(hl_dims(&hl_vector(2, s)), (n2.0, Some(n2.1)));
        assert_eq!(hl_dims(&hl_vector(3, s)), (n3.0, Some(n3.1)));
        assert_eq!(hl_dims(&hl_vector(4, s)), (n4.0, Some(n4.1)));
        for n in [0, 1, 5] {
            assert_eq!(hl_err(HostLayout::vector(n, s)), rule("vector", "layout"));
        }
    }
}

// TASK-1625（ART-129）: 行列は列ベクトルの並びで、列数・行数 2〜4 と浮動小数点だけを通す
#[test]
fn layout_matrices_follow_column_vectors() {
    // (成分, 行数, 整列, 列ごとの大きさ)
    for (s, rows, align, per_column) in [
        (WgslScalar::F32, 2, 8, 8),
        (WgslScalar::F32, 3, 16, 16),
        (WgslScalar::F32, 4, 16, 16),
        (WgslScalar::F16, 2, 4, 4),
        (WgslScalar::F16, 3, 8, 8),
        (WgslScalar::F16, 4, 8, 8),
        (WgslScalar::F64, 2, 16, 16),
        (WgslScalar::F64, 3, 32, 32),
        (WgslScalar::F64, 4, 32, 32),
    ] {
        for columns in 2..=4 {
            assert_eq!(
                hl_dims(&hl_matrix(columns, rows, s)),
                (align, Some(columns * per_column)),
                "{columns}x{rows} {s:?}"
            );
        }
    }
    assert_eq!(hl_dims(&hl_matrix(2, 2, WgslScalar::F32)), (8, Some(16)));
    assert_eq!(hl_dims(&hl_matrix(3, 3, WgslScalar::F32)), (16, Some(48)));
    assert_eq!(hl_dims(&hl_matrix(4, 3, WgslScalar::F32)), (16, Some(64)));
    for (c, r) in [(1, 2), (2, 1), (5, 2), (2, 5), (0, 0), (1, 1), (5, 5)] {
        assert_eq!(
            hl_err(HostLayout::matrix(c, r, WgslScalar::F32)),
            rule("matrix", "layout")
        );
    }
    for s in [
        WgslScalar::I32,
        WgslScalar::U32,
        WgslScalar::I16,
        WgslScalar::U16,
        WgslScalar::I64,
        WgslScalar::U64,
        WgslScalar::Bool,
    ] {
        assert_eq!(hl_err(HostLayout::matrix(2, 2, s)), rule("matrix", "type"));
    }
    assert_eq!(
        hl_err(HostLayout::matrix(5, 5, WgslScalar::I32)),
        rule("matrix", "type")
    );
}

// TASK-1625（ART-129）: 配列は要素の stride で大きさが決まり、uniform は 16 バイトの stride を求める
#[test]
fn layout_arrays_use_element_stride() {
    let a = hl_array(&hl_scalar(WgslScalar::F32), Some(4));
    assert_eq!(hl_dims(&a), (4, Some(16)));
    assert_eq!(hl_check(&a, HL_READ), Ok(()));
    assert_eq!(hl_check(&a, AddressSpace::Uniform), rule("array", "layout"));
    let v4 = hl_array(&hl_vector(4, WgslScalar::F32), Some(4));
    assert_eq!(hl_dims(&v4), (16, Some(64)));
    assert_eq!(hl_check(&v4, HL_READ), Ok(()));
    assert_eq!(hl_check(&v4, AddressSpace::Uniform), Ok(()));
    let v3 = hl_array(&hl_vector(3, WgslScalar::F32), Some(2));
    assert_eq!(hl_dims(&v3), (16, Some(32)));
}

// TASK-1625（ART-129）: 構造体のメンバーは整列した offset に置かれ、全体は最大の整列へ切り上がる
#[test]
fn layout_structs_place_members_at_aligned_offsets() {
    let f = hl_scalar(WgslScalar::F32);
    let v2 = hl_vector(2, WgslScalar::F32);
    let v3 = hl_vector(3, WgslScalar::F32);
    assert_eq!(
        hl_dims(&hl_struct(&[hl_member(v3), hl_member(f)])),
        (16, Some(16))
    );
    assert_eq!(
        hl_dims(&hl_struct(&[hl_member(f), hl_member(v3)])),
        (16, Some(32))
    );
    assert_eq!(
        hl_dims(&hl_struct(&[hl_member(f), hl_member(v2)])),
        (8, Some(16))
    );
}

// TASK-1625（ART-129）: uniform は入れ子の構造体の前後に 16 バイトの間隔を求め、storage は求めない
#[test]
fn layout_uniform_nested_structs_need_sixteen_byte_spacing() {
    let f = hl_scalar(WgslScalar::F32);
    let inner = hl_struct(&[hl_member(f)]);
    let after = hl_struct(&[hl_member(f), hl_member(inner)]);
    assert_eq!(hl_check(&after, HL_READ), Ok(()));
    assert_eq!(
        hl_check(&after, AddressSpace::Uniform),
        rule("struct", "layout")
    );
    let aligned_inner = hl_struct(&[StructMember::new(f).with_align(16)]);
    let fixed = hl_struct(&[hl_member(f), hl_member(aligned_inner)]);
    assert_eq!(hl_check(&fixed, AddressSpace::Uniform), Ok(()));

    let before = hl_struct(&[hl_member(inner), hl_member(f)]);
    assert_eq!(hl_check(&before, HL_READ), Ok(()));
    assert_eq!(
        hl_check(&before, AddressSpace::Uniform),
        rule("struct", "layout")
    );
    let spaced = hl_struct(&[hl_member(inner), StructMember::new(f).with_align(16)]);
    assert_eq!(hl_check(&spaced, AddressSpace::Uniform), Ok(()));
}

// TASK-1625（ART-129）: 幅の狭い配列は入れ子のどの段にあっても uniform で拒み、語はいちばん外の種類になる
#[test]
fn layout_uniform_rejects_nested_narrow_arrays() {
    let narrow = hl_array(&hl_scalar(WgslScalar::F32), Some(4));
    let holder = hl_struct(&[hl_member(narrow)]);
    assert_eq!(hl_check(&holder, HL_READ), Ok(()));
    assert_eq!(
        hl_check(&holder, AddressSpace::Uniform),
        rule("struct", "layout")
    );
    let many = hl_array(&holder, Some(2));
    assert_eq!(hl_check(&many, HL_READ), Ok(()));
    assert_eq!(
        hl_check(&many, AddressSpace::Uniform),
        rule("array", "layout")
    );
    let outer = hl_struct(&[hl_member(many)]);
    assert_eq!(hl_check(&outer, HL_READ), Ok(()));
    assert_eq!(
        hl_check(&outer, AddressSpace::Uniform),
        rule("struct", "layout")
    );
}

// TASK-1625（ART-129）: `@align` は 2 の冪で元の整列以上、`@size` は元の大きさ以上（2 の冪でなくてよい）だけを通し、次の offset に効く
#[test]
fn layout_member_attributes_are_checked_and_applied() {
    let f = hl_scalar(WgslScalar::F32);
    let v4 = hl_vector(4, WgslScalar::F32);
    for a in [0, 3, 6] {
        assert_eq!(
            hl_err(HostLayout::structure(&[StructMember::new(f).with_align(a)])),
            rule("struct", "layout")
        );
    }
    assert_eq!(
        hl_err(HostLayout::structure(
            &[StructMember::new(v4).with_align(8)]
        )),
        rule("struct", "layout")
    );
    assert_eq!(
        hl_err(HostLayout::structure(&[StructMember::new(v4).with_size(8)])),
        rule("struct", "layout")
    );
    assert_eq!(
        hl_err(HostLayout::structure(&[StructMember::new(f).with_size(2)])),
        rule("struct", "layout")
    );
    let padded = hl_struct(&[StructMember::new(f).with_size(32), hl_member(f)]);
    assert_eq!(hl_dims(&padded), (4, Some(36)));
    let padded_v4 = hl_struct(&[StructMember::new(f).with_size(32), hl_member(v4)]);
    assert_eq!(hl_dims(&padded_v4), (16, Some(48)));
    let aligned = hl_struct(&[hl_member(f), StructMember::new(f).with_align(16)]);
    assert_eq!(hl_dims(&aligned), (16, Some(32)));
    let same = hl_struct(&[StructMember::new(f).with_align(4).with_size(4)]);
    assert_eq!(hl_dims(&same), (4, Some(4)));
}

// TASK-1625（ART-129）: 実行時の長さは storage の構造体の最後の配列だけが持て、uniform と immediate は拒む
#[test]
fn layout_runtime_sized_arrays_only_end_storage_structs() {
    let f = hl_scalar(WgslScalar::F32);
    let u = hl_scalar(WgslScalar::U32);
    let runtime = hl_array(&f, None);
    assert_eq!(hl_dims(&runtime), (4, None));
    let tail = hl_struct(&[hl_member(u), hl_member(runtime)]);
    assert_eq!(hl_dims(&tail), (4, None));
    assert_eq!(hl_check(&tail, HL_READ), Ok(()));
    assert_eq!(hl_check(&tail, HL_READ_WRITE), Ok(()));
    for space in [AddressSpace::Uniform, AddressSpace::Immediate] {
        assert_eq!(hl_check(&tail, space), rule("struct", "layout"));
        assert_eq!(hl_check(&runtime, space), rule("array", "layout"));
    }
    assert_eq!(
        hl_err(HostLayout::structure(&[hl_member(runtime), hl_member(u)])),
        rule("struct", "layout")
    );
    assert_eq!(
        hl_err(HostLayout::structure(&[
            StructMember::new(runtime).with_size(16)
        ])),
        rule("struct", "layout")
    );
    assert_eq!(
        hl_err(HostLayout::array(&runtime, Some(2))),
        rule("array", "layout")
    );
    assert_eq!(
        hl_err(HostLayout::array(&runtime, None)),
        rule("array", "layout")
    );
    assert_eq!(
        hl_err(HostLayout::array(&tail, Some(2))),
        rule("array", "layout")
    );
    assert_eq!(
        hl_err(HostLayout::array(&tail, None)),
        rule("array", "layout")
    );
    assert_eq!(
        hl_err(HostLayout::structure(&[hl_member(tail)])),
        rule("struct", "layout")
    );
    assert_eq!(
        hl_err(HostLayout::structure(&[hl_member(u), hl_member(tail)])),
        rule("struct", "layout")
    );
}

// TASK-1625（ART-129）: 個数 0・空の構造体・大きさの溢れと上限超えは panic せずに拒む
#[test]
fn layout_bounds_reject_without_panicking() {
    let f = hl_scalar(WgslScalar::F32);
    let v4 = hl_vector(4, WgslScalar::F32);
    assert_eq!(
        hl_err(HostLayout::array(&f, Some(0))),
        rule("array", "layout")
    );
    assert_eq!(hl_err(HostLayout::structure(&[])), rule("struct", "layout"));
    let max = hl_array(&v4, Some(0x07ff_ffff));
    assert_eq!(hl_dims(&max), (16, Some(0x7fff_fff0)));
    assert_eq!(
        hl_err(HostLayout::array(&v4, Some(0x0800_0000))),
        rule("array", "layout")
    );
    assert_eq!(
        hl_err(HostLayout::array(&v4, Some(u32::MAX))),
        rule("array", "layout")
    );
    assert_eq!(
        hl_err(HostLayout::array(&max, Some(2))),
        rule("array", "layout")
    );
    assert_eq!(
        hl_err(HostLayout::structure(&[hl_member(max), hl_member(max)])),
        rule("struct", "layout")
    );
    assert_eq!(
        hl_err(HostLayout::structure(&[
            StructMember::new(f).with_size(u32::MAX)
        ])),
        rule("struct", "layout")
    );
    assert_eq!(
        hl_err(HostLayout::structure(&[
            StructMember::new(f).with_align(1 << 31)
        ])),
        rule("struct", "layout")
    );
    assert_eq!(
        hl_err(HostLayout::structure(&[
            hl_member(f),
            StructMember::new(f).with_align(1 << 30)
        ])),
        rule("struct", "layout")
    );
}

// TASK-1625（ART-129）: bool はホストと共有できず、型の規則が成分数の規則より先に拒む
#[test]
fn layout_bool_is_rejected_as_type() {
    assert_eq!(
        hl_err(HostLayout::scalar(WgslScalar::Bool)),
        rule("scalar", "type")
    );
    for n in [2, 3, 4, 5] {
        assert_eq!(
            hl_err(HostLayout::vector(n, WgslScalar::Bool)),
            rule("vector", "type")
        );
    }
}

// TASK-1625（ART-129）: 空間、アクセス、レイアウトの順に照らし、拒否の語は空間の綴りになる
#[test]
fn layout_spaces_check_space_then_access_then_layout() {
    let f = hl_scalar(WgslScalar::F32);
    for space in [
        AddressSpace::Uniform,
        AddressSpace::Immediate,
        HL_READ,
        HL_READ_WRITE,
    ] {
        assert_eq!(hl_check(&f, space), Ok(()));
    }
    for (space, word) in [
        (AddressSpace::Function, "function"),
        (AddressSpace::Private, "private"),
        (AddressSpace::Workgroup, "workgroup"),
        (AddressSpace::TaskPayload, "task_payload"),
        (AddressSpace::RayPayload, "ray_payload"),
        (AddressSpace::IncomingRayPayload, "incoming_ray_payload"),
    ] {
        assert_eq!(hl_check(&f, space), rule(word, "address space"));
    }
    let write = AddressSpace::Storage(AccessMode::Write);
    assert_eq!(hl_check(&f, write), rule("storage", "access mode"));
    let runtime = hl_struct(&[hl_member(hl_array(&f, None))]);
    assert_eq!(
        hl_check(&runtime, AddressSpace::Function),
        rule("function", "address space")
    );
    assert_eq!(hl_check(&runtime, write), rule("storage", "access mode"));
}

// TASK-1625（ART-129）: 1 万段の入れ子でも組み立てと照らしが返る
#[test]
fn layout_deep_nesting_returns() {
    let mut s = hl_scalar(WgslScalar::F32);
    for _ in 0..10_000 {
        s = hl_struct(&[hl_member(s)]);
    }
    assert_eq!(hl_dims(&s), (4, Some(4)));
    assert_eq!(hl_check(&s, HL_READ), Ok(()));
    assert_eq!(hl_check(&s, AddressSpace::Uniform), Ok(()));
    let mut a = hl_scalar(WgslScalar::F32);
    for _ in 0..10_000 {
        a = hl_array(&a, Some(1));
    }
    assert_eq!(hl_dims(&a), (4, Some(4)));
    assert_eq!(hl_check(&a, HL_READ), Ok(()));
}
