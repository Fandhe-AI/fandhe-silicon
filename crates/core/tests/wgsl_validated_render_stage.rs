//! 検証を通った描画の入口点の型（TASK-2975）を、公開の入口だけで確かめる統合試験。feature `wgsl` が要る。
//!
//! 能力の値は試験の中のスタブで、device・背後実装・GPU は使わない。

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    FunctionConstantValue, PipelineConstant, PipelineConstantKey,
};
use fandhe_silicon_core::wgsl::{
    RenderStage, ValidatedRenderStage, ValidationFailure, WgslBinding, validate_compute,
    validate_render_stage,
};

const ALL: [BackendKind; 5] = [
    BackendKind::Metal,
    BackendKind::Vulkan,
    BackendKind::Cuda,
    BackendKind::Dx12Compute,
    BackendKind::Gl,
];

/// 全部の機能を同じ水準で答えるスタブ。上限の値は答えない。
struct Caps(CapabilityLevel);

const FULL: Caps = Caps(CapabilityLevel::S2);
const WEAK: Caps = Caps(CapabilityLevel::S1);

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: u64::MAX,
    max_dispatch_dims: [u32::MAX; 3],
    max_texture_size: u32::MAX,
};

impl Capabilities for Caps {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        self.0
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

const VERTEX: &str =
    "@vertex fn zqvert() -> @builtin(position) vec4<f32> { return vec4<f32>(); }\n";
const FRAGMENT: &str = "@fragment fn zqfrag() {}\n";
const COMPUTE: &str = "@compute @workgroup_size(1) fn zqcomp() {}\n";
const MESH: &str = "enable wgpu_mesh_shader;\n\
    struct V { @builtin(position) p: vec4f }\n\
    struct P { @builtin(triangle_indices) t: vec3u }\n\
    struct O { @builtin(vertices) v: array<V, 3>, @builtin(vertex_count) vc: u32,\n\
    @builtin(primitives) p: array<P, 1>, @builtin(primitive_count) pc: u32, }\n\
    var<workgroup> o: O;\n\
    @mesh(o) @workgroup_size(1) fn zqmesh() {}\n";

/// 条件を 1 件ずつ差し替えられる呼び出し。
struct Request<'a> {
    source: &'a str,
    stage: RenderStage,
    entry: Option<&'a str>,
    bindings: &'a [WgslBinding],
    constants: &'a [PipelineConstant<'a>],
    caps: &'a Caps,
    backend: BackendKind,
}

impl<'a> Request<'a> {
    fn new(source: &'a str, stage: RenderStage) -> Self {
        Self {
            source,
            stage,
            entry: None,
            bindings: &[],
            constants: &[],
            caps: &FULL,
            backend: BackendKind::Vulkan,
        }
    }

    fn run(&self) -> Result<ValidatedRenderStage, ValidationFailure> {
        validate_render_stage(
            self.source,
            self.stage,
            self.entry,
            self.bindings,
            self.constants,
            self.caps,
            self.backend,
        )
    }

    fn accept(&self) -> ValidatedRenderStage {
        self.run()
            .unwrap_or_else(|e| panic!("{}: {e}", self.source))
    }

    fn reject(&self) -> ValidationFailure {
        match self.run() {
            Ok(_) => panic!("accepted: {}", self.source),
            Err(failure) => failure,
        }
    }

    /// `wgsl` の `ArtifactRejected` で断られることを照らし、失敗を返す。
    fn artifact_rejected(&self) -> ValidationFailure {
        let failure = self.reject();
        assert!(
            matches!(
                failure.to_contract_error(),
                ContractError::ArtifactRejected { kind: "wgsl", .. }
            ),
            "{}: {failure:?}",
            self.source
        );
        failure
    }
}

/// 失敗の 1 件目の診断の、行と列。
fn location(failure: &ValidationFailure) -> (u32, u32) {
    let location = failure.diagnostics()[0].location.expect("location");
    (location.line, location.column)
}

/// `marker` の最初の出現の、行と列。
fn position_of(source: &str, marker: &str) -> (u32, u32) {
    let offset = source.find(marker).expect("marker");
    let before = &source[..offset];
    let line = before.matches('\n').count() + 1;
    let column = offset - before.rfind('\n').map_or(0, |i| i + 1) + 1;
    (line.try_into().unwrap(), column.try_into().unwrap())
}

fn constant(name: &'static str, value: u32) -> [PipelineConstant<'static>; 1] {
    [PipelineConstant {
        key: PipelineConstantKey::Name(name),
        value: FunctionConstantValue::U32(value),
    }]
}

// TASK-2975: 頂点とフラグメントは通り、名前と段が読める。指定なしは 1 件だけの入口点を選ぶ。
#[test]
fn accepts_vertex_and_fragment() {
    let source = format!("{VERTEX}{FRAGMENT}{COMPUTE}");
    for (stage, name) in [
        (RenderStage::Vertex, "zqvert"),
        (RenderStage::Fragment, "zqfrag"),
    ] {
        for entry in [None, Some(name)] {
            let mut request = Request::new(&source, stage);
            request.entry = entry;
            let done = request.accept();
            assert_eq!((done.entry_point(), done.stage()), (name, stage));
            let copy = done.clone();
            assert_eq!((copy.entry_point(), copy.stage()), (name, stage));
        }
    }
}

// TASK-2975: 名前の NUL は、ソースを読む前に返す。
#[test]
fn nul_in_the_name_comes_before_the_source() {
    let mut request = Request::new("fn {{{", RenderStage::Vertex);
    request.entry = Some("a\0b");
    assert!(matches!(
        request.reject().to_contract_error(),
        ContractError::InvalidArgument { .. }
    ));
    request.entry = Some("ab");
    request.artifact_rejected();
}

// TASK-2975: 無い名前・空の名前・段の無い関数・指定なしの 0 件と 2 件は断る。
#[test]
fn rejects_unselectable_entry() {
    let source = format!("{VERTEX}fn helper() {{}}\n");
    let mut request = Request::new(&source, RenderStage::Vertex);
    for name in ["missing", "", "helper"] {
        request.entry = Some(name);
        request.artifact_rejected();
    }
    assert_eq!(location(&request.reject()), position_of(&source, "helper"));
    Request::new(&source, RenderStage::Fragment).artifact_rejected();
    let two = format!("{FRAGMENT}@fragment fn other() {{}}\n");
    let mut request = Request::new(&two, RenderStage::Fragment);
    request.artifact_rejected();
    request.entry = Some("other");
    assert_eq!(request.accept().entry_point(), "other");
}

// TASK-2975: 段の違う入口点は、関数の名前の位置で断る。
#[test]
fn rejects_stage_mismatch_at_the_name() {
    let source = format!("{MESH}{VERTEX}{FRAGMENT}{COMPUTE}");
    for (stage, name) in [
        (RenderStage::Vertex, "zqfrag"),
        (RenderStage::Vertex, "zqcomp"),
        (RenderStage::Vertex, "zqmesh"),
        (RenderStage::Fragment, "zqvert"),
        (RenderStage::Fragment, "zqcomp"),
        (RenderStage::Fragment, "zqmesh"),
        (RenderStage::Mesh, "zqvert"),
    ] {
        let mut request = Request::new(&source, stage);
        request.entry = Some(name);
        let failure = request.artifact_rejected();
        assert_eq!(location(&failure), position_of(&source, name), "{name}");
    }
}

// TASK-2975: mesh の段は、どの背後実装でも診断の無い Unsupported。
#[test]
fn mesh_is_unsupported_on_every_backend() {
    for backend in ALL {
        let mut request = Request::new(MESH, RenderStage::Mesh);
        request.backend = backend;
        let failure = request.reject();
        assert_eq!(
            failure.to_contract_error(),
            ContractError::Unsupported {
                op: "create_pipeline",
                backend
            }
        );
        assert!(failure.diagnostics().is_empty());
    }
}

// TASK-2975: CUDA の描画の段は、compute の検証が返す値と同じ。規則の拒否が先に返る。
#[test]
fn cuda_is_unsupported_like_the_compute_validation() {
    let source = format!("{VERTEX}{FRAGMENT}");
    for (stage, name) in [
        (RenderStage::Vertex, "zqvert"),
        (RenderStage::Fragment, "zqfrag"),
    ] {
        let mut request = Request::new(&source, stage);
        request.backend = BackendKind::Cuda;
        let failure = request.reject();
        let compute = validate_compute(&source, name, &[], &[], &FULL, BackendKind::Cuda)
            .map(|_| ())
            .unwrap_err();
        assert_eq!(failure.to_contract_error(), compute.to_contract_error());
        assert!(matches!(
            failure.to_contract_error(),
            ContractError::Unsupported { .. }
        ));
        assert!(failure.diagnostics().is_empty());
    }
    let broken = format!("{VERTEX}@fragment fn f(x: vec4f) {{}}\n");
    let mut request = Request::new(&broken, RenderStage::Vertex);
    request.backend = BackendKind::Cuda;
    request.artifact_rejected();
}

// TASK-2975: 添字は override を代入した後の値で、届く関数だけを照らす。
#[test]
fn index_is_checked_after_substitution() {
    let source = "override i: u32;\nvar<private> a: array<f32, 4>;\n\
        fn dead() { _ = a[i + 4u]; }\n\
        @fragment fn f() { _ = a[i]; }\n";
    let mut request = Request::new(source, RenderStage::Fragment);
    let inside = constant("i", 3);
    request.constants = &inside;
    request.accept();
    let outside = constant("i", 4);
    request.constants = &outside;
    request.artifact_rejected();
}

// TASK-2975: 代入した値で評価できない式は断る。
#[test]
fn expressions_are_evaluated_after_substitution() {
    let source = "override d: u32;\n@fragment fn f() { let x = 4u / d; }\n";
    let mut request = Request::new(source, RenderStage::Fragment);
    let one = constant("d", 1);
    request.constants = &one;
    request.accept();
    let zero = constant("d", 0);
    request.constants = &zero;
    request.artifact_rejected();
}

// TASK-2975: 届く override の値が無ければ断り、ほかの入口点だけが使うものは要らない。
#[test]
fn only_reached_overrides_need_values() {
    let source = "override k: f32;\nvar<private> g: f32;\n\
        @fragment fn uses() { g = k; }\n@fragment fn plain() {}\n";
    let mut request = Request::new(source, RenderStage::Fragment);
    request.entry = Some("uses");
    request.artifact_rejected();
    request.entry = Some("plain");
    request.accept();
}

// TASK-2975: 届く束縛は集合に要る。余分・重複・並び・届かない var は効かない。
#[test]
fn bindings_of_reached_variables_must_be_listed() {
    let source = "@group(0) @binding(0) var<uniform> a: vec4f;\n\
        @group(1) @binding(2) var<uniform> b: vec4f;\n\
        @group(3) @binding(3) var<uniform> unused: vec4f;\n\
        @fragment fn f() { _ = a; _ = b; }\n";
    let mut request = Request::new(source, RenderStage::Fragment);
    let full = [
        WgslBinding::new(7, 7),
        WgslBinding::new(1, 2),
        WgslBinding::new(0, 0),
        WgslBinding::new(0, 0),
    ];
    request.bindings = &full;
    request.accept();
    let short = [WgslBinding::new(0, 0)];
    request.bindings = &short;
    let failure = request.artifact_rejected();
    assert_eq!(location(&failure).0, position_of(source, "b: vec4f").0);
}

// TASK-2975: 能力が足りなければ断り、足りれば通る。
#[test]
fn capabilities_are_checked() {
    let source = "enable f16;\n@fragment fn f() { let x = 1.0h; }\n";
    let mut request = Request::new(source, RenderStage::Fragment);
    request.accept();
    request.caps = &WEAK;
    request.artifact_rejected();
}

// TASK-2975: 描画は workgroup の上限を照らさない。同じ能力で compute は断られる。
#[test]
fn workgroup_limits_apply_to_compute_only() {
    let source = format!("{FRAGMENT}{COMPUTE}");
    Request::new(&source, RenderStage::Fragment).accept();
    assert!(validate_compute(&source, "zqcomp", &[], &[], &FULL, BackendKind::Vulkan).is_err());
}

// TASK-2975: 規則・束縛・能力の違反が重なると、先の 1 件だけが返る。
#[test]
fn failures_are_returned_in_order() {
    let binding = "enable f16;\n\
        @group(0) @binding(0) var<uniform> a: vec4f;\n\
        @fragment fn f() { _ = a; let x = 1.0h; }\n";
    let rule = format!("{binding}@fragment fn broken(x: vec4f) {{}}\n");
    let bound = [WgslBinding::new(0, 0)];
    let request = |source| {
        let mut request = Request::new(source, RenderStage::Fragment);
        request.entry = Some("f");
        request.caps = &WEAK;
        request
    };
    let first = request(rule.as_str()).artifact_rejected();
    assert_eq!(first.diagnostics().len(), 1);
    assert_eq!(location(&first).0, position_of(&rule, "x: vec4f").0);
    let second = request(binding).artifact_rejected();
    assert_eq!(location(&second).0, position_of(binding, "a: vec4f").0);
    let mut last = request(binding);
    last.bindings = &bound;
    let third = last.artifact_rejected();
    assert_ne!(location(&third).0, location(&second).0);
}

// TASK-2975: 大きさを求められない immediate の型は、届くときだけ断る。
#[test]
fn immediate_without_size_is_rejected_when_reached() {
    let head = "enable wgpu_ray_query;\nvar<immediate> secret: RayDesc;\n";
    let reached = format!("{head}@fragment fn f() {{ let p = &secret; }}\n");
    Request::new(&reached, RenderStage::Fragment).artifact_rejected();
    let unreached = format!("{head}@fragment fn f() {{}}\n");
    Request::new(&unreached, RenderStage::Fragment).accept();
}

// TASK-2975: 失敗の文と成功の値の Debug に、名前やソースの綴りが載らない。
#[test]
fn output_carries_no_spelling_from_the_input() {
    let source = "override zq_over: u32;\n\
        @group(0) @binding(0) var<uniform> zq_var: vec4f;\n\
        var<private> zq_out: u32;\n\
        @fragment fn zq_entry() { _ = zq_var; zq_out = zq_over; }\n\
        @vertex fn zq_other() -> @builtin(position) vec4f { return vec4f(); }\n\
        fn zq_helper() {}\n";
    let quiet = |text: String| assert!(!text.contains("zq"), "{text}");
    let failed = |failure: ValidationFailure| {
        quiet(format!("{failure}"));
        quiet(format!("{failure:?}"));
        quiet(format!("{:?}", failure.to_contract_error()));
        for diagnostic in failure.diagnostics() {
            quiet(diagnostic.message.clone());
        }
    };
    let mut request = Request::new(source, RenderStage::Fragment);
    for name in ["zq_missing", "zq_helper", "zq_other"] {
        request.entry = Some(name);
        failed(request.artifact_rejected());
    }
    request.entry = Some("zq_entry");
    failed(request.artifact_rejected());
    let value = constant("zq_over", 1);
    request.constants = &value;
    failed(request.artifact_rejected());
    let bound = [WgslBinding::new(0, 0)];
    request.bindings = &bound;
    quiet(format!("{:?}", request.accept()));
}

// TASK-2975: 手数の上限を超える入力は断り、深い式でスタックを溢れさせない。
#[test]
fn untrusted_input_is_bounded() {
    let body = "x = 1u;\n".repeat(600_000);
    let long = format!("fn g() {{ var x = 0u; {body} }}\n@fragment fn f() {{ g(); }}");
    Request::new(&long, RenderStage::Fragment).artifact_rejected();
    let depth = fandhe_silicon_core::wgsl::parser::MAX_NESTING_DEPTH - 8;
    let deep = format!(
        "fn g() -> u32 {{ return {}1u{}; }}\n@fragment fn f() {{}}",
        "(".repeat(depth),
        ")".repeat(depth)
    );
    Request::new(&deep, RenderStage::Fragment).accept();
}
