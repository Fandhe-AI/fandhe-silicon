//! compute の入口点の解決を外の crate から公開の入口だけで確かめる統合テスト（TASK-1622）。
//!
//! 入口点の選択・届く `override` の集合・`@workgroup_size` の値・代入した後の式の評価・暗に入る型の能力の判定を、
//! 入力ごとに `reason`・位置・返る値で照らす。feature `wgsl` が要る。device は使わない。

use std::cell::Cell;

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    FunctionConstantValue, PipelineConstant, PipelineConstantKey,
};
use fandhe_silicon_core::wgsl::{
    CheckedModule, ComputeEntry, check_entry_point_name, check_implicit_types, check_source,
    resolve_compute_entry, resolve_override_expressions, resolve_overrides, resolve_workgroup_size,
};

const ALL: [BackendKind; 4] = [
    BackendKind::Metal,
    BackendKind::Vulkan,
    BackendKind::Cuda,
    BackendKind::Dx12Compute,
];

/// 検査を通るソースから検査済みのモジュールを作る。
fn module(source: &str) -> CheckedModule {
    check_source(source).unwrap_or_else(|e| panic!("{source}: {e}"))
}

/// `ArtifactRejected` の共通の不変条件（種別・ASCII・128 バイト以下）を照らして `reason` を返す。
fn rejected(error: ContractError) -> String {
    match error {
        ContractError::ArtifactRejected { kind, reason } => {
            assert_eq!(kind, "wgsl");
            assert!(reason.is_ascii() && reason.len() <= 128, "{reason}");
            reason
        }
        other => panic!("expected ArtifactRejected: {other:?}"),
    }
}

/// `marker` の最初の出現の行・列から作る `"<行>:<列>: "` の接頭辞。
fn located_at(source: &str, marker: &str) -> String {
    let offset = source.find(marker).expect("marker");
    let before = &source[..offset];
    let line = before.matches('\n').count() + 1;
    let column = offset - before.rfind('\n').map_or(0, |i| i + 1) + 1;
    format!("{line}:{column}: ")
}

fn named_u32(name: &str, value: u32) -> PipelineConstant<'_> {
    PipelineConstant {
        key: PipelineConstantKey::Name(name),
        value: FunctionConstantValue::U32(value),
    }
}

fn named_i32(name: &str, value: i32) -> PipelineConstant<'_> {
    PipelineConstant {
        key: PipelineConstantKey::Name(name),
        value: FunctionConstantValue::I32(value),
    }
}

fn named_f32(name: &str, value: f32) -> PipelineConstant<'_> {
    PipelineConstant {
        key: PipelineConstantKey::Name(name),
        value: FunctionConstantValue::F32(value),
    }
}

fn pick(module: &CheckedModule, name: &str) -> ComputeEntry {
    resolve_compute_entry(module, name, BackendKind::Metal)
        .unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

/// 入口点を選んで、代入した後の `@workgroup_size` を求める。
fn size(
    source: &str,
    name: &str,
    constants: &[PipelineConstant<'_>],
) -> Result<[u32; 3], ContractError> {
    let m = module(source);
    let entry = resolve_compute_entry(&m, name, BackendKind::Metal)?;
    resolve_workgroup_size(&m, &entry, constants)
}

/// 入口点を選んで、代入した後の式を評価する。
fn evaluate(
    source: &str,
    name: &str,
    constants: &[PipelineConstant<'_>],
) -> Result<fandhe_silicon_core::wgsl::OverrideEvaluation, ContractError> {
    let m = module(source);
    let entry = resolve_compute_entry(&m, name, BackendKind::Metal)?;
    resolve_override_expressions(&m, &entry, constants)
}

// ART-182
#[test]
fn only_the_named_compute_entry_is_selected() {
    let m = module(concat!(
        "override a: u32;\noverride b: u32;\nconst k = 1;\n",
        "@compute @workgroup_size(a) fn x() {}\n",
        "@compute @workgroup_size(b) fn y() {}\n",
    ));
    let indices: Vec<_> = m.overrides().iter().map(|o| o.index()).collect();
    for backend in ALL {
        let x = resolve_compute_entry(&m, "x", backend).unwrap();
        let y = resolve_compute_entry(&m, "y", backend).unwrap();
        assert_eq!(x.name(), "x");
        assert_eq!(y.name(), "y");
        assert_eq!(x.overrides(), &indices[0..1]);
        assert_eq!(y.overrides(), &indices[1..2]);
    }
}

// ART-182
#[test]
fn missing_entry_names_are_rejected_without_location() {
    let single = module("@compute @workgroup_size(1) fn a() {}");
    let none = module("fn f() {}");
    let konst = module("const a = 1;\n@compute @workgroup_size(1) fn m() {}");
    let mut bad = Vec::new();
    for backend in ALL {
        for (m, name) in [
            (&single, ""),
            (&single, "zzz"),
            (&none, ""),
            (&none, "f_"),
            (&konst, "a"),
        ] {
            let reason = rejected(resolve_compute_entry(m, name, backend).unwrap_err());
            if reason != "entry point not found" {
                bad.push(format!("{name:?}: {reason}"));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

// ART-182
#[test]
fn function_without_stage_is_rejected_at_its_name() {
    let source = "\nfn helper() {}\n@compute @workgroup_size(1) fn a() {}";
    let m = module(source);
    for backend in ALL {
        let reason = rejected(resolve_compute_entry(&m, "helper", backend).unwrap_err());
        assert_eq!(
            reason,
            format!(
                "{}entry point not found: function has no stage attribute",
                located_at(source, "helper")
            )
        );
    }
}

// ART-182
#[test]
fn render_stages_are_unsupported_only_where_the_backend_says_so() {
    let cases = [
        (
            "@vertex fn e() -> @builtin(position) vec4<f32> { return vec4<f32>(); }",
            "vertex",
        ),
        ("@fragment fn e() {}", "fragment"),
        ("@task @workgroup_size(1) fn e() {}", "task"),
        ("@mesh(o) @workgroup_size(1) fn e() {}", "mesh"),
    ];
    for (entry, stage) in cases {
        let source = format!("enable wgpu_mesh_shader;\nvar<private> o: i32;\n{entry}");
        let m = module(&source);
        for backend in ALL {
            let error = resolve_compute_entry(&m, "e", backend).unwrap_err();
            if backend == BackendKind::Cuda {
                match error {
                    ContractError::Unsupported { op, backend } => {
                        assert_eq!(op, "create_pipeline");
                        assert_eq!(backend, BackendKind::Cuda);
                    }
                    other => panic!("{stage}: {other:?}"),
                }
            } else {
                let reason = rejected(error);
                assert!(
                    reason.starts_with(&located_at(&source, "fn e(")[..0]),
                    "{reason}"
                );
                let prefix = located_at(&source, "e()");
                assert!(reason.starts_with(&prefix), "{stage}: {reason}");
                assert!(reason.contains(stage), "{stage}: {reason}");
            }
        }
    }
}

// ART-182
#[test]
fn ray_stages_are_rejected_on_every_backend() {
    let cases = [
        ("@ray_generation", "ray_generation"),
        ("@any_hit @incoming_payload(p)", "any_hit"),
        ("@closest_hit @incoming_payload(p)", "closest_hit"),
        ("@miss @incoming_payload(p)", "miss"),
    ];
    for (attributes, stage) in cases {
        let source = format!(
            "enable wgpu_ray_tracing_pipeline;\nvar<incoming_ray_payload> p: i32;\n{attributes} fn e() {{}}"
        );
        let m = module(&source);
        for backend in ALL {
            let reason = rejected(resolve_compute_entry(&m, "e", backend).unwrap_err());
            assert!(reason.starts_with(&located_at(&source, "e()")), "{reason}");
            assert!(reason.contains(stage), "{stage}: {reason}");
        }
    }
}

// ART-182
#[test]
fn nul_in_the_name_is_an_invalid_argument_first() {
    assert!(matches!(
        check_entry_point_name("a\0"),
        Err(ContractError::InvalidArgument(_))
    ));
    assert!(check_entry_point_name("").is_ok());
    // 名前の誤りに加えて定数の `@workgroup_size` も範囲外のモジュールでも、名前の誤りが先に返る。
    let m = module("@compute @workgroup_size(0) fn a() {}");
    for backend in ALL {
        assert!(matches!(
            resolve_compute_entry(&m, "a\0", backend),
            Err(ContractError::InvalidArgument(_))
        ));
    }
}

// ART-182
#[test]
fn constant_workgroup_size_errors_precede_name_resolution() {
    let cases = [
        ("(0)", "workgroup_size argument is out of range"),
        ("(16385)", "workgroup_size argument is out of range"),
        ("(-1)", "workgroup_size argument is out of range"),
        (
            "(1.5)",
            "workgroup_size argument must be an i32 or u32 integer",
        ),
        (
            "(v)",
            "workgroup_size argument must be a constant or override expression",
        ),
    ];
    let mut bad = Vec::new();
    for (arguments, expected) in cases {
        let source = format!(
            "var<private> v: u32;\n@compute @workgroup_size{arguments} fn bad() {{}}\n@compute @workgroup_size(1) fn good() {{}}\n"
        );
        let m = module(&source);
        for name in ["good", "missing", "bad"] {
            let reason = rejected(resolve_compute_entry(&m, name, BackendKind::Metal).unwrap_err());
            let position = located_at(
                &source,
                &format!("{}) fn bad", &arguments[1..arguments.len() - 1]),
            );
            if reason != format!("{position}{expected}") {
                bad.push(format!("{arguments} {name}: {reason}"));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

// ART-182
#[test]
fn constant_workgroup_size_boundaries() {
    let cases = [
        ("@compute @workgroup_size(1) fn e() {}", [1, 1, 1]),
        ("@compute @workgroup_size(16384) fn e() {}", [16384, 1, 1]),
        ("@compute @workgroup_size(8, 4) fn e() {}", [8, 4, 1]),
        ("@compute @workgroup_size(8, 4u, 2i) fn e() {}", [8, 4, 2]),
        ("@compute @workgroup_size(1i, 2, 3u) fn e() {}", [1, 2, 3]),
    ];
    let mut bad = Vec::new();
    for (source, expected) in cases {
        match size(source, "e", &[]) {
            Ok(got) if got == expected => {}
            other => bad.push(format!("{source}: {other:?}")),
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

// ART-182
#[test]
fn override_errors_follow_name_resolution_in_order() {
    let source = "override n: u32;\n@compute @workgroup_size(n) fn e() {}\n@compute @workgroup_size(1) fn other() {}";
    let m = module(source);
    let e = pick(&m, "e");
    // 名前の解決が先で、次に値の欠け、その後に代入した後の範囲。
    assert!(resolve_compute_entry(&m, "nope", BackendKind::Metal).is_err());
    let missing = rejected(resolve_workgroup_size(&m, &e, &[]).unwrap_err());
    assert!(!missing.contains("workgroup_size"), "{missing}");
    let wrong_type = [named_f32("n", 1.0)];
    let typed = rejected(resolve_workgroup_size(&m, &e, &wrong_type).unwrap_err());
    assert!(!typed.contains("workgroup_size"), "{typed}");
    for value in [0, 16385] {
        let range = rejected(resolve_workgroup_size(&m, &e, &[named_u32("n", value)]).unwrap_err());
        assert_eq!(
            range.split_once(": ").map(|x| x.1),
            Some("workgroup_size argument with override values is out of range")
        );
    }
}

// ART-178
#[test]
fn override_in_one_entry_does_not_affect_another() {
    let source = concat!(
        "override a: u32;\noverride b: u32;\n",
        "@compute @workgroup_size(a) fn x() {}\n",
        "@compute @workgroup_size(b) fn y() {}\n",
        "@compute @workgroup_size(1) fn z() {}\n",
    );
    let m = module(source);
    let x = pick(&m, "x");
    let z = pick(&m, "z");
    assert!(z.overrides().is_empty());
    assert_eq!(x.overrides().len(), 1);
    assert_eq!(
        resolve_workgroup_size(&m, &x, &[named_u32("a", 4)]).unwrap(),
        [4, 1, 1]
    );
    assert!(resolve_override_expressions(&m, &x, &[named_u32("a", 4)]).is_ok());
    assert_eq!(resolve_workgroup_size(&m, &z, &[]).unwrap(), [1, 1, 1]);
    assert!(resolve_workgroup_size(&m, &x, &[]).is_err());
    assert!(resolve_override_expressions(&m, &x, &[]).is_err());
}

// ART-178
#[test]
fn reached_overrides_do_not_follow_initializers() {
    let m = module("override b: u32;\noverride a: u32 = b;\n@compute @workgroup_size(a) fn e() {}");
    let e = pick(&m, "e");
    assert_eq!(e.overrides().len(), 1);
    assert_eq!(e.overrides()[0], m.overrides()[1].index());
    // 値を渡した `a` の初期値の参照先 `b` の欠けは拒否されない。
    let values = resolve_overrides(&m, e.overrides(), &[named_u32("a", 3)]).unwrap();
    assert_eq!(values.len(), 1);
    assert!(resolve_overrides(&m, e.overrides(), &[]).is_err());
}

// ART-178
#[test]
fn overrides_are_reached_through_declarations_and_calls() {
    let cases = [
        "override n: u32 = 1;\nalias T = array<u32, n>;\nvar<workgroup> a: T;\n@compute @workgroup_size(1) fn e() { _ = a[0]; }",
        "override n: u32 = 1;\nalias T = array<u32, n>;\nvar<workgroup> a: T;\n@compute @workgroup_size(1) fn e() { _ = a[0]; }",
        "override n: u32 = 1;\nvar<workgroup> a: array<u32, n>;\n@compute @workgroup_size(1) fn e() { _ = a[0]; }",
        "override n: u32 = 1;\nfn f() -> u32 { return n; }\nfn g() -> u32 { return f(); }\n@compute @workgroup_size(1) fn e() { _ = g(); }",
        "override n: u32 = 1;\nvar<private> p: u32 = n;\n@compute @workgroup_size(1) fn e() { _ = p; }",
    ];
    let mut bad = Vec::new();
    for source in cases {
        let m = module(source);
        if pick(&m, "e").overrides().len() != 1 {
            bad.push(source);
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
    let unreached = module(
        "override n: u32 = 1;\nfn dead() -> u32 { return n; }\n@compute @workgroup_size(1) fn e() {}",
    );
    assert!(pick(&unreached, "e").overrides().is_empty());
}

// ART-178
#[test]
fn workgroup_size_with_override_values() {
    let source = "override n: u32;\n@compute @workgroup_size(n) fn e() {}";
    assert_eq!(
        size(source, "e", &[named_u32("n", 16)]).unwrap(),
        [16, 1, 1]
    );
    assert_eq!(
        size(source, "e", &[named_u32("n", 16384)]).unwrap(),
        [16384, 1, 1]
    );
    for value in [0, 16385] {
        let reason = rejected(size(source, "e", &[named_u32("n", value)]).unwrap_err());
        assert!(reason.contains("out of range"), "{reason}");
    }
    let signed = "override n: i32;\n@compute @workgroup_size(n) fn e() {}";
    assert!(size(signed, "e", &[named_i32("n", -1)]).is_err());
    let plain = module("@compute @workgroup_size(3, 2) fn e() {}");
    let entry = pick(&plain, "e");
    assert_eq!(
        resolve_workgroup_size(&plain, &entry, &[]).unwrap(),
        [3, 2, 1]
    );
}

// ART-178
#[test]
fn expressions_over_reached_declarations_are_evaluated() {
    let tail = "@compute @workgroup_size(1) fn e()";
    let cases = [
        // (ソース, 受理する値, 拒否する値)
        (
            format!("override n: u32;\nvar<workgroup> t: array<u32, n>;\n{tail} {{ t[0] = 1u; }}"),
            named_u32("n", 4),
            named_u32("n", 0),
        ),
        (
            format!("override n: i32;\nvar<workgroup> t: array<u32, n>;\n{tail} {{ t[0] = 1u; }}"),
            named_i32("n", 4),
            named_i32("n", -3),
        ),
        (
            format!("override n: u32;\nvar<private> p: u32 = 8u / n;\n{tail} {{ p = 1u; }}"),
            named_u32("n", 2),
            named_u32("n", 0),
        ),
        (
            format!("override f: f32;\nvar<private> p: i32 = i32(f);\n{tail} {{ p = 1; }}"),
            named_f32("f", 3.0),
            named_f32("f", 1.0e10),
        ),
        (
            format!("override n: u32;\n{tail} {{ let x = 4u / n; }}"),
            named_u32("n", 2),
            named_u32("n", 0),
        ),
        (
            format!("override n: u32;\n{tail} {{ let x = 4u % n; }}"),
            named_u32("n", 2),
            named_u32("n", 0),
        ),
    ];
    let mut bad = Vec::new();
    for (source, good, evil) in &cases {
        if evaluate(source, "e", &[*good]).is_err() {
            bad.push(format!("accept {source}"));
        }
        match evaluate(source, "e", &[*evil]) {
            Err(ContractError::ArtifactRejected { kind: "wgsl", .. }) => {}
            other => bad.push(format!("reject {source}: {:?}", other.map(|_| ()))),
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

// ART-178
#[test]
fn unreached_and_given_overrides_are_not_evaluated() {
    let unreached = "override n: u32;\nfn dead() { let x = 4u / n; }\nvar<private> q: u32 = 8u / n;\n@compute @workgroup_size(1) fn e() {}";
    assert!(evaluate(unreached, "e", &[named_u32("n", 0)]).is_ok());
    let other_entry = "override n: u32;\noverride m: u32;\nfn only_b() { let x = 4u / m; }\n\
        @compute @workgroup_size(1) fn a() { let y = 2u / n; }\n\
        @compute @workgroup_size(1) fn b() { only_b(); }";
    assert!(evaluate(other_entry, "a", &[named_u32("n", 1)]).is_ok());
    assert!(evaluate(other_entry, "b", &[named_u32("m", 0)]).is_err());
    let given = "override b: u32;\noverride a: u32 = b;\n@compute @workgroup_size(a) fn e() {}";
    let done = evaluate(given, "e", &[named_u32("a", 3)]).unwrap();
    assert_eq!(done.workgroup_size(), [3, 1, 1]);
}

// ART-178
#[test]
fn evaluation_matches_resolved_overrides() {
    let source = "@id(7) override n: u32;\noverride k: u32 = 2u;\n\
        var<workgroup> t: array<u32, n>;\n\
        @compute @workgroup_size(n, k) fn e() { t[0] = k; }";
    let m = module(source);
    let entry = pick(&m, "e");
    let constants = [PipelineConstant {
        key: PipelineConstantKey::Id(7),
        value: FunctionConstantValue::U32(8),
    }];
    let expected = resolve_overrides(&m, entry.overrides(), &constants).unwrap();
    let done = resolve_override_expressions(&m, &entry, &constants).unwrap();
    assert_eq!(done.workgroup_size(), [8, 2, 1]);
    assert_eq!(done.overrides().len(), expected.len());
    for (got, want) in done.overrides().iter().zip(&expected) {
        assert_eq!(got.0, want.0);
        assert_eq!(format!("{:?}", got.1), format!("{:?}", want.1));
    }
    // 値の欠けは拒否される。
    assert!(resolve_override_expressions(&m, &entry, &[]).is_err());
    // 代入した後の範囲の誤りは、届く宣言の評価より先に返る。
    let zero = [PipelineConstant {
        key: PipelineConstantKey::Id(7),
        value: FunctionConstantValue::U32(0),
    }];
    let range = rejected(resolve_override_expressions(&m, &entry, &zero).unwrap_err());
    assert!(range.contains("workgroup_size"), "{range}");
}

/// 能力の問合せの回数を数える試験用の能力。
struct Caps {
    level: CapabilityLevel,
    queries: Cell<u32>,
}

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

impl Capabilities for Caps {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        self.queries.set(self.queries.get() + 1);
        self.level
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

/// 入口点を選んだ後に暗に入る型の能力を判定し、結果と問合せの回数を返す。
fn judge(source: &str, level: CapabilityLevel) -> (Result<(), ContractError>, u32) {
    let m = module(source);
    let _entry = resolve_compute_entry(&m, "main", BackendKind::Metal)
        .unwrap_or_else(|e| panic!("{source}: {e:?}"));
    let caps = Caps {
        level,
        queries: Cell::new(0),
    };
    let result = check_implicit_types(&m, &caps);
    (result, caps.queries.get())
}

fn in_main(body: &str) -> String {
    format!("enable f16;\n@compute @workgroup_size(1) fn main() {{ {body} }}\n")
}

// ART-178
#[test]
fn implicit_i16_needs_the_capability() {
    let source = in_main("let a = frexp(1.0h);");
    let (result, queries) = judge(&source, CapabilityLevel::S0);
    let prefix = located_at(&source, "frexp(");
    assert_eq!(
        rejected(result.unwrap_err()),
        format!("{prefix}language item not supported by device: i16: SHADER_I16=S0")
    );
    assert_eq!(queries, 1);
    assert!(judge(&source, CapabilityLevel::S2).0.is_ok());
    // `enable wgpu_int16` の有無で結果は変わらない。
    let with_enable = format!("enable wgpu_int16;\n{source}");
    assert!(judge(&with_enable, CapabilityLevel::S0).0.is_err());
    assert!(judge(&with_enable, CapabilityLevel::S2).0.is_ok());
}

// ART-178
#[test]
fn implicit_i16_forms_and_unreached_functions_are_rejected() {
    let sources = [
        in_main("let a = frexp(vec3<f16>(1.0h));"),
        in_main("let a = frexp(1.0h).fract;"),
        in_main("_ = frexp(1.0h);"),
        "enable f16;\nfn unused() { let a = frexp(1.0h); }\n@compute @workgroup_size(1) fn main() {}\n"
            .to_string(),
    ];
    let mut bad = Vec::new();
    for source in &sources {
        let (result, queries) = judge(source, CapabilityLevel::S0);
        if result.is_ok() || queries != 1 {
            bad.push(source.clone());
        }
        if judge(source, CapabilityLevel::S2).0.is_err() {
            bad.push(source.clone());
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

// ART-178
#[test]
fn other_calls_do_not_query_the_capability() {
    let mut bad = Vec::new();
    for body in [
        "let a = frexp(1.0);",
        "let a = frexp(1.0f);",
        "let a = modf(1.0h);",
        "let a = 1.0h;",
    ] {
        let (result, queries) = judge(&in_main(body), CapabilityLevel::S0);
        if result.is_err() || queries != 0 {
            bad.push(body);
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

// ART-182
#[test]
fn entry_from_another_module_is_an_invalid_argument() {
    let a = module("const a = 1;\nconst b = 2;\n@compute @workgroup_size(1) fn e() {}");
    let entry = pick(&a, "e");
    let twin = module("const a = 1;\nconst b = 2;\n@compute @workgroup_size(2) fn e() {}");
    let smaller = module("const a = 1;");
    for other in [&twin, &smaller] {
        assert!(matches!(
            resolve_workgroup_size(other, &entry, &[]),
            Err(ContractError::InvalidArgument(_))
        ));
        assert!(matches!(
            resolve_override_expressions(other, &entry, &[]),
            Err(ContractError::InvalidArgument(_))
        ));
    }
}

// ART-182
#[test]
fn failures_do_not_carry_names_from_the_input() {
    let source = "override secret_name: u32;\nvar<workgroup> hidden_table: array<u32, secret_name>;\n\
        @compute @workgroup_size(1) fn secret_fn() { hidden_table[0] = 1u; }\nfn other_fn() {}\n";
    let m = module(source);
    let entry = pick(&m, "secret_fn");
    assert!(!format!("{entry:?}").contains("secret_fn"));
    let mut texts = Vec::new();
    texts.push(format!(
        "{:?}",
        resolve_compute_entry(&m, "nope_name", BackendKind::Metal)
    ));
    texts.push(rejected(
        resolve_compute_entry(&m, "other_fn", BackendKind::Metal).unwrap_err(),
    ));
    let error =
        resolve_override_expressions(&m, &entry, &[named_u32("secret_name", 0)]).unwrap_err();
    texts.push(format!("{error:?} {error}"));
    let done = resolve_override_expressions(&m, &entry, &[named_u32("secret_name", 2)]).unwrap();
    texts.push(format!("{done:?}"));
    let mut bad = Vec::new();
    for text in &texts {
        for word in [
            "secret_name",
            "secret_fn",
            "hidden_table",
            "other_fn",
            "nope_name",
        ] {
            if text.contains(word) {
                bad.push(format!("{word} in {text}"));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
