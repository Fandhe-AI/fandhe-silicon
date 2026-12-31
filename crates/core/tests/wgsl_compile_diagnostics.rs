//! 公開の入口 `compile_diagnostics` だけを使う統合試験（TASK-1621）。feature `wgsl` が要る。
//!
//! 能力の値は試験の中のスタブで、device・背後実装・GPU は使わない。
//! 試験で決める固有の名前（識別子・入口点名・`override` 名）は全部 `zqx` で始める。

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::compile_diagnostic::{CompileDiagnostic, DiagnosticSeverity};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    FunctionConstantValue, PipelineConstant, PipelineConstantKey,
};
use fandhe_silicon_core::feature_key::{
    FEATURE_SHADER_F16, FEATURE_SHADER_I16, FEATURE_TEXTURE_BINDING_ARRAY,
};
use fandhe_silicon_core::limit_value::{LimitValue, LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY};
use fandhe_silicon_core::value_key::{
    LIMIT_MAX_COMPUTE_INVOCATIONS_PER_WORKGROUP, LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X,
    LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Y, LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Z, ValueKey,
};
use fandhe_silicon_core::wgsl::{
    WgslBinding, artifact_rejected, compile_diagnostics, compile_diagnostics_for_slots,
    validate_compute, validate_compute_for_slots,
};

const BACKENDS: [BackendKind; 3] = [BackendKind::Metal, BackendKind::Vulkan, BackendKind::Cuda];

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: u64::MAX,
    max_dispatch_dims: [u32::MAX; 3],
    max_texture_size: u32::MAX,
};

/// 段階と、4 つの上限の値（`None` は鍵なし）を設定できる試験用の能力。
#[derive(Clone, Copy)]
struct Caps {
    level: CapabilityLevel,
    values: [Option<LimitValue>; 4],
}

impl Caps {
    fn limits(x: u64, y: u64, z: u64, inv: u64) -> Self {
        Self {
            level: CapabilityLevel::S2,
            values: [
                Some(LimitValue::Integer(x)),
                Some(LimitValue::Integer(y)),
                Some(LimitValue::Integer(z)),
                Some(LimitValue::Integer(inv)),
            ],
        }
    }

    fn standard() -> Self {
        Self::limits(256, 256, 64, 256)
    }
}

impl Capabilities for Caps {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        self.level
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }

    fn query_value(&self, key: ValueKey) -> LimitValueQuery {
        let slot = if key == LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X {
            0
        } else if key == LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Y {
            1
        } else if key == LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Z {
            2
        } else if key == LIMIT_MAX_COMPUTE_INVOCATIONS_PER_WORKGROUP {
            3
        } else {
            return UNLISTED_LIMIT_VALUE_QUERY;
        };
        match self.values[slot] {
            Some(v) => LimitValueQuery::with_value(
                CapabilityLevel::S2,
                Some(CapabilityEvidence::RuntimeApi),
                v,
            )
            .unwrap_or(UNLISTED_LIMIT_VALUE_QUERY),
            None => UNLISTED_LIMIT_VALUE_QUERY,
        }
    }
}

/// 表の 1 行。`fragment` は、行が狙う段の文言の一部。
struct Row {
    source: String,
    entry: &'static str,
    bindings: Vec<WgslBinding>,
    constants: Vec<(&'static str, FunctionConstantValue)>,
    caps: Caps,
    fragment: &'static str,
}

fn row(source: &str, fragment: &'static str) -> Row {
    Row {
        source: source.to_string(),
        entry: "zqxmain",
        bindings: vec![],
        constants: vec![],
        caps: Caps::standard(),
        fragment,
    }
}

fn consts(r: &Row) -> Vec<PipelineConstant<'_>> {
    r.constants
        .iter()
        .map(|(n, v)| PipelineConstant {
            key: PipelineConstantKey::Name(n),
            value: *v,
        })
        .collect()
}

fn run(r: &Row, backend: BackendKind) -> Result<Vec<CompileDiagnostic>, ContractError> {
    compile_diagnostics(
        &r.source,
        r.entry,
        &r.bindings,
        &consts(r),
        &r.caps,
        backend,
    )
}

fn direct_error(r: &Row, backend: BackendKind) -> fandhe_silicon_core::wgsl::ValidationFailure {
    match validate_compute(
        &r.source,
        r.entry,
        &r.bindings,
        &consts(r),
        &r.caps,
        backend,
    ) {
        Ok(_) => panic!("validate_compute accepted: {}", r.source),
        Err(f) => f,
    }
}

fn u32c(v: u32) -> FunctionConstantValue {
    FunctionConstantValue::U32(v)
}

const BUF: &str = "@group(0) @binding(0) var<storage, read_write> zqxbuf: array<u32>;\n";

fn accepted_rows() -> Vec<Row> {
    let mut bound = row(
        &format!("{BUF}@compute @workgroup_size(1) fn zqxmain() {{ zqxbuf[0] = 1u; }}"),
        "",
    );
    bound.bindings = vec![WgslBinding::new(0, 0)];
    let mut over = row(
        "override zqxval: u32;\n@compute @workgroup_size(zqxval) fn zqxmain() {}",
        "",
    );
    over.constants = vec![("zqxval", u32c(4))];
    vec![
        row("@compute @workgroup_size(4) fn zqxmain() {}", ""),
        bound,
        over,
    ]
}

fn rejected_rows() -> Vec<Row> {
    let compute = |body: &str| format!("@compute @workgroup_size(1) fn zqxmain() {{ {body} }}");
    let mut rows = vec![
        row("fn zqxmain( {", "expected identifier"),
        row(&compute("_ = zqxnope;"), "unknown identifier"),
        row(
            &compute("let zqxv = 1u + 1i;"),
            "operand types are not accepted by the binary operator",
        ),
        row(&compute("if 1u { }"), "expression must be a bool scalar"),
        row(
            "@compute @workgroup_size(4) fn zqxmain(@builtin(local_invocation_index) zqxi: u32) { if zqxi == 1u { workgroupBarrier(); } }",
            "uniformity requirement is not met",
        ),
        row(
            "var<workgroup> zqxarr: array<u32, 2>;\n@compute @workgroup_size(1) fn zqxmain() { zqxarr[3] = 1u; }",
            "constant index is out of bounds",
        ),
    ];
    let mut missing = row(
        "@compute @workgroup_size(1) fn zqxmain() {}",
        "entry point not found",
    );
    missing.entry = "zqxmissing";
    rows.push(missing);
    let mut plain = row("fn zqxplain() {}", "function has no stage attribute");
    plain.entry = "zqxplain";
    rows.push(plain);

    let ovr = "override zqxval: u32;\n@compute @workgroup_size(zqxval) fn zqxmain() {}";
    let mut stray = row(ovr, "does not match any override");
    stray.constants = vec![("zqxval", u32c(4)), ("zqxother", u32c(1))];
    rows.push(stray);
    let mut wrong = row(ovr, "has type");
    wrong.constants = vec![("zqxval", FunctionConstantValue::Bool(true))];
    rows.push(wrong);
    rows.push(row(ovr, "has no value and no default"));

    let mut unbound = row(
        &format!("{BUF}@compute @workgroup_size(1) fn zqxmain() {{ zqxbuf[0] = 1u; }}"),
        "resource binding is not in the provided set",
    );
    unbound.bindings = vec![WgslBinding::new(0, 7)];
    rows.push(unbound);

    let mut big = row(
        "@compute @workgroup_size(9) fn zqxmain() {}",
        "workgroup size exceeds the device limit",
    );
    big.caps = Caps::limits(8, 4, 2, 32);
    rows.push(big);
    let mut unreadable = row(
        "@compute @workgroup_size(1) fn zqxmain() {}",
        "device limit value is unavailable",
    );
    unreadable.caps.values[0] = None;
    rows.push(unreadable);

    let mut gated = row(
        "enable f16;\nvar<private> zqxh: f16;\n@compute @workgroup_size(1) fn zqxmain() { _ = zqxh; }",
        "enable extension not supported by device",
    );
    gated.caps.level = CapabilityLevel::S1;
    rows.push(gated);
    rows
}

const FRAG: &str = "@fragment fn zqxfrag() -> @location(0) vec4<f32> { return vec4<f32>(); }";

fn render_row() -> Row {
    let mut r = row(FRAG, "not compute");
    r.entry = "zqxfrag";
    r
}

fn unwrap_list(r: Result<Vec<CompileDiagnostic>, ContractError>) -> Vec<CompileDiagnostic> {
    match r {
        Ok(v) => v,
        Err(e) => panic!("expected Ok: {e:?}"),
    }
}

// ART-177
#[test]
fn accepted_sources_give_empty_list() {
    for r in accepted_rows() {
        for b in BACKENDS {
            assert_eq!(run(&r, b), Ok(vec![]), "{b:?}: {}", r.source);
        }
    }
}

// ART-177
#[test]
fn rejections_are_single_error_equal_to_validation() {
    for r in rejected_rows() {
        for b in BACKENDS {
            let list = unwrap_list(run(&r, b));
            assert_eq!(list.len(), 1, "{b:?}: {}", r.source);
            assert_eq!(list[0].severity, DiagnosticSeverity::Error);
            assert!(
                list[0].message.contains(r.fragment),
                "{b:?}: {:?} lacks {:?}",
                list[0].message,
                r.fragment
            );
            assert_eq!(list, direct_error(&r, b).diagnostics(), "{b:?}");
        }
    }
}

// ART-177
#[test]
fn rejection_list_agrees_with_artifact_rejected_value() {
    let mut located = 0;
    let mut unlocated = 0;
    for r in rejected_rows() {
        for b in BACKENDS {
            let list = unwrap_list(run(&r, b));
            if list[0].location.is_some() {
                located += 1;
            } else {
                unlocated += 1;
            }
            assert_eq!(
                artifact_rejected(&list[0]),
                direct_error(&r, b).to_contract_error(),
                "{b:?}: {}",
                r.source
            );
        }
    }
    assert!(located > 0 && unlocated > 0);
}

// ART-177
#[test]
fn results_are_identical_across_backends() {
    let rows: Vec<Row> = accepted_rows().into_iter().chain(rejected_rows()).collect();
    for r in rows {
        let shown: Vec<String> = BACKENDS
            .iter()
            .map(|b| format!("{:?}", run(&r, *b)))
            .collect();
        assert_eq!(shown[0], shown[1], "{}", r.source);
        assert_eq!(shown[0], shown[2], "{}", r.source);
    }
}

// ART-177
#[test]
fn invalid_arguments_are_errors_not_lists() {
    let mut nul = row("@compute @workgroup_size(1) fn zqxmain() {}", "");
    nul.entry = "zqx\0main";
    let ovr = "override zqxval: u32 = 1;\n@compute @workgroup_size(zqxval) fn zqxmain() {}";
    let mut dup = row(ovr, "");
    dup.constants = vec![("zqxval", u32c(1)), ("zqxval", u32c(2))];
    let mut nan = row(ovr, "");
    nan.constants = vec![("zqxval", FunctionConstantValue::F32(f32::NAN))];
    for r in [nul, dup, nan] {
        for b in BACKENDS {
            assert!(
                matches!(run(&r, b), Err(ContractError::InvalidArgument(_))),
                "{b:?}: {:?}",
                run(&r, b)
            );
        }
    }
}

// ART-177
#[test]
fn render_stage_name_is_list_except_on_cuda() {
    let r = render_row();
    for b in [BackendKind::Metal, BackendKind::Vulkan] {
        let list = unwrap_list(run(&r, b));
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].severity, DiagnosticSeverity::Error);
        assert!(list[0].message.contains(r.fragment), "{}", list[0].message);
        assert_eq!(list, direct_error(&r, b).diagnostics());
    }
    assert_eq!(
        format!("{:?}", run(&r, BackendKind::Metal)),
        format!("{:?}", run(&r, BackendKind::Vulkan))
    );
    assert!(matches!(
        run(&r, BackendKind::Cuda),
        Err(ContractError::Unsupported { .. })
    ));
}

// ART-177
#[test]
fn messages_are_short_ascii_and_do_not_echo_names() {
    let mut rows = rejected_rows();
    rows.push(render_row());
    let mut nul = row("@compute @workgroup_size(1) fn zqxmain() {}", "");
    nul.entry = "zqx\0main";
    rows.push(nul);
    for r in rows {
        for b in BACKENDS {
            let result = run(&r, b);
            assert!(!format!("{result:?}").contains("zqx"), "{b:?}: {result:?}");
            match &result {
                Ok(list) => {
                    for d in list {
                        assert!(d.message.is_ascii() && d.message.len() <= 128, "{d:?}");
                        let value = artifact_rejected(d);
                        let shown = value.to_string();
                        assert!(!shown.contains("zqx"), "{shown}");
                        match value {
                            ContractError::ArtifactRejected { reason, .. } => {
                                assert!(reason.is_ascii() && reason.len() <= 128, "{reason}");
                            }
                            other => panic!("unexpected: {other:?}"),
                        }
                    }
                }
                Err(e) => assert!(!e.to_string().contains("zqx"), "{e}"),
            }
        }
    }
}

fn run_for_slots(
    source: &str,
    entry: &str,
    backend: BackendKind,
) -> Result<Vec<CompileDiagnostic>, ContractError> {
    compile_diagnostics_for_slots(source, entry, &[0], &[], &Caps::standard(), backend)
}

const UNIFORM: &str = "@group(0) @binding(0) var<uniform> zqxu: vec4f;\n\
    @compute @workgroup_size(1) fn zqxmain() { _ = zqxu; }";

// TASK-496: 通る入力は空、拒否は検証の診断と同じ 1 件、NUL は `Err`。
#[test]
fn slot_diagnostics_list_and_argument_error() {
    let ok = format!("{BUF}@compute @workgroup_size(1) fn zqxmain() {{ zqxbuf[0] = 1u; }}");
    let missing = ok.replace("@binding(0)", "@binding(7)");
    for b in BACKENDS {
        assert_eq!(run_for_slots(&ok, "zqxmain", b), Ok(vec![]));
        for source in [missing.as_str(), "fn zqxmain( {"] {
            let list = unwrap_list(run_for_slots(source, "zqxmain", b));
            assert_eq!(list.len(), 1);
            let direct =
                validate_compute_for_slots(source, "zqxmain", &[0], &[], &Caps::standard(), b)
                    .unwrap_err();
            assert_eq!(list, direct.diagnostics());
        }
        assert!(matches!(
            run_for_slots(&ok, "zqx\0main", b),
            Err(ContractError::InvalidArgument(_))
        ));
    }
}

// TASK-496: 受けない束縛と CUDA の描画の段の名前は、`op` が `compile_diagnostics` の `Err`。
#[test]
fn slot_diagnostics_unsupported_names_the_diagnostics_op() {
    let unsupported = |backend| {
        Err(ContractError::Unsupported {
            op: "compile_diagnostics",
            backend,
        })
    };
    for b in BACKENDS {
        assert_eq!(run_for_slots(UNIFORM, "zqxmain", b), unsupported(b));
    }
    assert_eq!(
        run_for_slots(FRAG, "zqxfrag", BackendKind::Cuda),
        unsupported(BackendKind::Cuda)
    );
}

// TASK-496: `compile_diagnostics` の CUDA の描画の段の名前は `create_pipeline` のまま。
#[test]
fn set_diagnostics_keeps_the_pipeline_op() {
    assert_eq!(
        run(&render_row(), BackendKind::Cuda),
        Err(ContractError::Unsupported {
            op: "create_pipeline",
            backend: BackendKind::Cuda,
        })
    );
}

/// `short` の機能だけ `S1`、ほかは `S2` を返す能力。上限は [`Caps::standard`] と同じ。
struct Short(&'static [FeatureId]);

impl Capabilities for Short {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        if self.0.contains(&feature) {
            CapabilityLevel::S1
        } else {
            CapabilityLevel::S2
        }
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }

    fn query_value(&self, key: ValueKey) -> LimitValueQuery {
        Caps::standard().query_value(key)
    }
}

/// 拒否が診断 1 件で、`needle` の始まる行と列を `location` に持ち、`message` に前置きを持たないこと。
/// 診断を `artifact_rejected` に当てた値は、検証の拒否の値と全文で一致する。
fn assert_located(
    backends: &[BackendKind],
    source: &str,
    short: &'static [FeatureId],
    needle: &str,
    place: (u32, u32),
    message: &str,
) {
    let offset = source.find(needle).unwrap();
    for &b in backends {
        let caps = Short(short);
        let list = unwrap_list(compile_diagnostics(source, "zqxmain", &[], &[], &caps, b));
        let direct = validate_compute(source, "zqxmain", &[], &[], &caps, b).unwrap_err();
        assert_eq!(list.len(), 1, "{b:?}: {source}");
        assert_eq!(list, direct.diagnostics(), "{b:?}: {source}");
        let location = list[0].location.expect(source);
        assert_eq!((location.line, location.column), place, "{source}");
        assert_eq!(location.offset as usize, offset, "{source}");
        assert_eq!(list[0].message, message, "{source}");
        assert_eq!(
            direct.to_contract_error(),
            ContractError::ArtifactRejected {
                kind: "wgsl",
                reason: format!("{}:{}: {message}", place.0, place.1),
            },
            "{source}"
        );
        assert_eq!(artifact_rejected(&list[0]), direct.to_contract_error());
    }
}

// TASK-1639: 受理の段の言語拡張の拒否は、`enable`・`requires`・`binding_array` の変数のどれも位置を持つ。
#[test]
fn language_extension_rejections_are_located() {
    assert_located(
        &BACKENDS,
        "enable f16;\n@compute @workgroup_size(1) fn zqxmain() {}",
        &[FEATURE_SHADER_F16],
        "f16",
        (1, 8),
        "enable extension not supported by device: f16: SHADER_F16=S1",
    );
    assert_located(
        &BACKENDS,
        "requires zqxnope;\n@compute @workgroup_size(1) fn zqxmain() {}",
        &[],
        "zqxnope",
        (1, 10),
        "requires name not in the supported set: zqxnope",
    );
    // 入口点から届かない変数は、束縛の段を通って受理の段で断る。
    assert_located(
        &BACKENDS,
        "enable wgpu_binding_array;\n\
        @group(0) @binding(0) var zqxarr: binding_array<texture_2d<f32>, 4>;\n\
        @compute @workgroup_size(1) fn zqxmain() {}",
        &[FEATURE_TEXTURE_BINDING_ARRAY],
        "zqxarr",
        (2, 27),
        "enable extension not supported by device: wgpu_binding_array: TEXTURE_BINDING_ARRAY=S1",
    );
}

// TASK-1639: 暗に入る型の拒否と、段の合わない入口点の拒否も位置を持つ。
#[test]
fn implicit_type_and_entry_stage_rejections_are_located() {
    assert_located(
        &BACKENDS,
        "enable f16;\n@compute @workgroup_size(1) fn zqxmain() { let zqxa = frexp(1.0h); }",
        &[FEATURE_SHADER_I16],
        "frexp",
        (2, 55),
        "language item not supported by device: i16: SHADER_I16=S1",
    );
    assert_located(
        &BACKENDS,
        "fn zqxmain() {}",
        &[],
        "zqxmain",
        (1, 4),
        "entry point not found: function has no stage attribute",
    );
    assert_located(
        // CUDA は描画の段を扱わないので、この入力は `Unsupported` になる。
        &[BackendKind::Metal, BackendKind::Vulkan],
        "@fragment fn zqxmain() {}",
        &[],
        "zqxmain",
        (1, 14),
        "entry point is a fragment stage, not compute",
    );
}

// TASK-1639: 位置を持たない拒否。入口点が見つからない拒否と `constants` の鍵・型の照合の拒否のほかは、
// 行と列が `message` の先頭に残る。
#[test]
fn unlocated_rejections_have_no_location() {
    let ovr = "override zqxval: u32;\n@compute @workgroup_size(zqxval) fn zqxmain() {}";
    let other = row(
        "@compute @workgroup_size(0) fn zqxother() {}\n@compute @workgroup_size(1) fn zqxmain() {}",
        "",
    );
    let mut zero = row(
        "override zqxval: u32;\n@compute @workgroup_size(1) fn zqxmain() { let a = 1u / zqxval; }",
        "",
    );
    zero.constants = vec![("zqxval", u32c(0))];
    let mut resolved = row(ovr, "");
    resolved.constants = vec![("zqxval", u32c(0))];
    let mut unmatched = row(ovr, "");
    unmatched.constants = vec![("zqxother", u32c(1))];
    let mut mistyped = row(ovr, "");
    mistyped.constants = vec![("zqxval", FunctionConstantValue::I32(1))];
    let table = [
        (
            row("@compute @workgroup_size(1) fn zqxother() {}", ""),
            "entry point not found",
        ),
        (other, "1:26: workgroup_size argument is out of range"),
        (row(ovr, ""), "1:1: override has no value and no default"),
        (zero, "2:55: division by zero in a constant expression"),
        (
            resolved,
            "2:26: workgroup_size argument with override values is out of range",
        ),
        (unmatched, "constant 0 does not match any override"),
        (
            mistyped,
            "constant 0 has type i32 but the override has type u32",
        ),
    ];
    for (r, message) in table {
        for b in BACKENDS {
            let list = unwrap_list(run(&r, b));
            assert_eq!(list.len(), 1, "{b:?}: {}", r.source);
            assert_eq!(list[0].location, None, "{b:?}: {}", r.source);
            assert_eq!(list[0].message, message, "{b:?}: {}", r.source);
        }
    }
    // CUDA の描画の段は `Unsupported` で、診断にも位置が無い。
    let failure = direct_error(&render_row(), BackendKind::Cuda);
    assert!(matches!(
        failure.to_contract_error(),
        ContractError::Unsupported { .. }
    ));
    assert_eq!(failure.diagnostics().len(), 1);
    assert_eq!(failure.diagnostics()[0].location, None);
    // 名前の NUL は `InvalidArgument` で、診断にも位置が無い。
    let mut nul = row("@compute @workgroup_size(1) fn zqxmain() {}", "");
    nul.entry = "zqx\0";
    let failure = direct_error(&nul, BackendKind::Metal);
    assert!(matches!(
        failure.to_contract_error(),
        ContractError::InvalidArgument(_)
    ));
    assert_eq!(failure.diagnostics().len(), 1);
    assert_eq!(failure.diagnostics()[0].location, None);
}
