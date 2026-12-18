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

const BACKENDS: [BackendKind; 4] = [
    BackendKind::Metal,
    BackendKind::Vulkan,
    BackendKind::Cuda,
    BackendKind::Dx12Compute,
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
