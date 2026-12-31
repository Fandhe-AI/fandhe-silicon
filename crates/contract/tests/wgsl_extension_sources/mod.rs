//! `enable` の 14 の名前と `requires` の名前ごとの WGSL の一覧と、能力の不足の文言の組み立て（TASK-1639）。
//!
//! `tests/wgsl_extension_acceptance.rs` と `tests/backend_metal_wgsl_extensions.rs` が
//! `mod wgsl_extension_sources;` で取り込む。
//! どのソースも compute の入口点 [`ENTRY`] を持つ。束縛が入口点から届くのは [`REACHED_BINDING_ARRAY_SOURCES`] だけ。

use fandhe_silicon_core::capability::{CapabilityLevel, CapabilityQuery, FeatureId};
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::wgsl::BindingArrayElement;

/// どのソースも持つ compute の入口点の名前。
pub const ENTRY: &str = "k";

/// `enable` の名前 1 つ分。
pub struct EnableSource {
    /// 1 行目の `enable` に書く名前。
    pub name: &'static str,
    /// `usage` が 2 行目以降の `enable` に書く、ほかの名前。
    pub also: &'static [&'static str],
    /// 1 行目の後ろに続く、名前の型・組み込み・段を使う本文。
    usage: &'static str,
}

const NOOP: &str = "@compute @workgroup_size(1) fn k() {}";

impl EnableSource {
    /// 宣言と、何もしない入口点だけのソース。
    pub fn declaration(&self) -> String {
        format!("enable {};\n{NOOP}", self.name)
    }

    /// 宣言した名前の型・組み込み・段を使うソース。
    pub fn usage(&self) -> String {
        let also: String = self.also.iter().map(|n| format!("enable {n};\n")).collect();
        format!("enable {};\n{also}{}", self.name, self.usage)
    }
}

/// `enable` の 14 の名前。
pub const ENABLE_SOURCES: [EnableSource; 14] = [
    EnableSource {
        name: "f16",
        also: &[],
        usage: "var<private> h: f16;\n\
            @compute @workgroup_size(1) fn k() { h = h + 1.5h; }",
    },
    EnableSource {
        name: "clip_distances",
        also: &[],
        usage: "struct O { @builtin(position) p: vec4f, @builtin(clip_distances) c: array<f32, 2> }\n\
            @vertex fn v() -> O { return O(); }\n\
            @compute @workgroup_size(1) fn k() {}",
    },
    EnableSource {
        name: "dual_source_blending",
        also: &[],
        usage: "struct O { @location(0) @blend_src(0) a: vec4f, @location(0) @blend_src(1) b: vec4f }\n\
            @fragment fn f() -> O { return O(); }\n\
            @compute @workgroup_size(1) fn k() {}",
    },
    EnableSource {
        name: "wgpu_mesh_shader",
        also: &[],
        usage: "var<task_payload> p: vec4f;\n\
            struct V { @builtin(position) pos: vec4f }\n\
            struct P { @builtin(triangle_indices) t: vec3u }\n\
            struct O { @builtin(vertex_count) vc: u32, @builtin(primitive_count) pc: u32, @builtin(vertices) v: array<V, 3>, @builtin(primitives) p: array<P, 1> }\n\
            var<workgroup> o: O;\n\
            @task @payload(p) @workgroup_size(1) fn t() -> @builtin(mesh_task_size) vec3u { return vec3u(); }\n\
            @mesh(o) @payload(p) @workgroup_size(1) fn m() {}\n\
            @compute @workgroup_size(1) fn k() {}",
    },
    EnableSource {
        name: "wgpu_ray_query",
        also: &[],
        usage: "@group(0) @binding(0) var a: acceleration_structure;\n\
            fn q(r: ptr<function, ray_query>) { var d: RayDesc; rayQueryInitialize(r, a, d); _ = rayQueryProceed(r); }\n\
            @compute @workgroup_size(1) fn k() {}",
    },
    EnableSource {
        name: "wgpu_ray_query_vertex_return",
        also: &["wgpu_ray_query"],
        usage: "fn q(r: ptr<function, ray_query<vertex_return>>) { _ = getCommittedHitVertexPositions(r); }\n\
            @compute @workgroup_size(1) fn k() {}",
    },
    EnableSource {
        name: "wgpu_ray_tracing_pipeline",
        also: &[],
        usage: "var<incoming_ray_payload> ip: f32;\n\
            @ray_generation fn r(@builtin(ray_invocation_id) i: vec3u) {}\n\
            @miss @incoming_payload(ip) fn m(@builtin(world_ray_origin) o: vec3f) {}\n\
            @compute @workgroup_size(1) fn k() {}",
    },
    EnableSource {
        name: "wgpu_cooperative_matrix",
        also: &[],
        usage: "var<workgroup> a: coop_mat8x8<f32, A>;\n\
            var<workgroup> b: coop_mat8x8<f32, B>;\n\
            var<workgroup> c: coop_mat8x8<f32, C>;\n\
            @compute @workgroup_size(1) fn k() { _ = coopMultiplyAdd(a, b, c); }",
    },
    EnableSource {
        name: "draw_index",
        also: &[],
        usage: "@vertex fn v(@builtin(draw_index) i: u32) -> @builtin(position) vec4f { return vec4f(f32(i)); }\n\
            @compute @workgroup_size(1) fn k() {}",
    },
    EnableSource {
        name: "primitive_index",
        also: &[],
        usage: "@fragment fn f(@builtin(primitive_index) i: u32) -> @location(0) vec4f { return vec4f(f32(i)); }\n\
            @compute @workgroup_size(1) fn k() {}",
    },
    EnableSource {
        name: "wgpu_per_vertex",
        also: &[],
        usage: "@fragment fn f(@location(0) @interpolate(per_vertex) a: array<vec4f, 3>) -> @location(0) vec4f { return a[0]; }\n\
            @compute @workgroup_size(1) fn k() {}",
    },
    EnableSource {
        name: "wgpu_int16",
        also: &[],
        usage: "var<private> h: i16;\n\
            @compute @workgroup_size(1) fn k() { h = h + i16(1); }",
    },
    EnableSource {
        name: "subgroups",
        also: &[],
        usage: "@compute @workgroup_size(1) fn k(@builtin(subgroup_size) s: u32) { _ = s; }",
    },
    EnableSource {
        name: "wgpu_binding_array",
        also: &[],
        usage: "@group(0) @binding(0) var t: binding_array<texture_2d<f32>, 4>;\n\
            @compute @workgroup_size(1) fn k() {}",
    },
];

/// 入口点から届かない `binding_array` の変数 1 つを、種類ごとに持つソース。
///
/// 変数の名前は、どれも `t`。`var<uniform>` と `var<storage, read>` の行の要素は構造体にする
/// （検証がこの 2 つの空間の `binding_array` に受けるのは、構造体の要素だけ）。
pub const BINDING_ARRAY_SOURCES: [(BindingArrayElement, &str); 5] = [
    (
        BindingArrayElement::SampledTexture,
        "enable wgpu_binding_array;\n\
        @group(0) @binding(0) var t: binding_array<texture_2d<f32>, 4>;\n\
        @compute @workgroup_size(1) fn k() {}",
    ),
    (
        BindingArrayElement::StorageTexture,
        "enable wgpu_binding_array;\n\
        @group(0) @binding(0) var t: binding_array<texture_storage_2d<rgba8unorm, write>, 4>;\n\
        @compute @workgroup_size(1) fn k() {}",
    ),
    (
        BindingArrayElement::UniformBuffer,
        "enable wgpu_binding_array;\n\
        struct S { v: vec4f }\n\
        @group(0) @binding(0) var<uniform> t: binding_array<S, 4>;\n\
        @compute @workgroup_size(1) fn k() {}",
    ),
    (
        BindingArrayElement::StorageBuffer,
        "enable wgpu_binding_array;\n\
        struct S { v: vec4f }\n\
        @group(0) @binding(0) var<storage, read> t: binding_array<S, 4>;\n\
        @compute @workgroup_size(1) fn k() {}",
    ),
    (
        BindingArrayElement::AccelerationStructure,
        "enable wgpu_binding_array;\nenable wgpu_ray_query;\n\
        @group(0) @binding(0) var t: binding_array<acceleration_structure, 4>;\n\
        @compute @workgroup_size(1) fn k() {}",
    ),
];

/// 入口点から届く `binding_array` の変数 `t` 1 つを、種類ごとに持つソース。
///
/// 加速構造の行は持たない。
pub const REACHED_BINDING_ARRAY_SOURCES: [(BindingArrayElement, &str); 4] = [
    (
        BindingArrayElement::SampledTexture,
        "enable wgpu_binding_array;\n\
        @group(0) @binding(0) var t: binding_array<texture_2d<f32>, 4>;\n\
        @compute @workgroup_size(1) fn k() { _ = textureLoad(t[0], vec2u(0), 0); }",
    ),
    (
        BindingArrayElement::StorageTexture,
        "enable wgpu_binding_array;\n\
        @group(0) @binding(0) var t: binding_array<texture_storage_2d<rgba8unorm, write>, 4>;\n\
        @compute @workgroup_size(1) fn k() { textureStore(t[0], vec2u(0), vec4f()); }",
    ),
    (
        BindingArrayElement::UniformBuffer,
        "enable wgpu_binding_array;\n\
        struct S { v: vec4f }\n\
        @group(0) @binding(0) var<uniform> t: binding_array<S, 4>;\n\
        @compute @workgroup_size(1) fn k() { _ = t[0].v; }",
    ),
    (
        BindingArrayElement::StorageBuffer,
        "enable wgpu_binding_array;\n\
        struct S { v: vec4f }\n\
        @group(0) @binding(0) var<storage, read> t: binding_array<S, 4>;\n\
        @compute @workgroup_size(1) fn k() { _ = t[0].v; }",
    ),
];

/// [`BINDING_ARRAY_SOURCES`] などの変数 `t` の行と、名前の列（どちらも 1 始まり）。
pub fn binding_array_position(source: &str) -> (usize, usize) {
    source
        .lines()
        .enumerate()
        .find_map(|(i, text)| Some((i + 1, text.find(" t: ")? + 2)))
        .expect("a variable named t")
}

/// 受理される `requires` の名前。
pub const REQUIRES_ACCEPTED: [&str; 3] = [
    "readonly_and_readwrite_storage_textures",
    "packed_4x8_integer_dot_product",
    "pointer_composite_access",
];

/// 拒否される `requires` の名前。
pub const REQUIRES_REFUSED: [&str; 2] = ["unrestricted_pointer_parameters", "no_such_feature"];

/// `requires` の名前 1 つと、何もしない入口点だけのソース。
pub fn requires_source(name: &str) -> String {
    format!("requires {name};\n{NOOP}")
}

/// `enable` の名前 `name` が能力の不足で拒否されるときの `reason` の全文。
/// `position` は文言の先頭の行と列。
///
/// `seen` は、名前の機能と問合せの値の組を、照らす順に並べたもの。
pub fn insufficient_reason(
    position: (usize, usize),
    name: &str,
    seen: &[(FeatureId, CapabilityQuery)],
) -> String {
    let (line, column) = position;
    let shown: Vec<String> = seen
        .iter()
        .map(|(feature, query)| {
            let feature = feature.0.strip_prefix("feature:").expect("feature key");
            format!("{feature}={}", level_text(query))
        })
        .collect();
    format!(
        "{line}:{column}: enable extension not supported by device: {name}: {}",
        shown.join(", ")
    )
}

/// `S2` に届かない問合せの値の、文言の中の綴り。
fn level_text(query: &CapabilityQuery) -> &'static str {
    match (query.level, query.unsupported_reason) {
        (CapabilityLevel::S0, _) => "S0",
        (CapabilityLevel::S1, _) => "S1",
        (CapabilityLevel::Unsupported, None) => "Unsupported",
        (CapabilityLevel::Unsupported, Some(reason)) => match reason {
            UnsupportedReason::NoApi => "Unsupported(NoApi)",
            UnsupportedReason::NotSupported => "Unsupported(NotSupported)",
            UnsupportedReason::UnknownFeature => "Unsupported(UnknownFeature)",
            UnsupportedReason::ProvidedBySameGpu { .. } => "Unsupported(ProvidedBySameGpu)",
            UnsupportedReason::RequiresBackend { .. } => "Unsupported(RequiresBackend)",
            UnsupportedReason::ProvidedByAlternative { .. } => "Unsupported(ProvidedByAlternative)",
            UnsupportedReason::Undocumented => "Unsupported(Undocumented)",
            other => panic!("unexpected reason: {other:?}"),
        },
        (level, _) => panic!("level is sufficient: {level:?}"),
    }
}
