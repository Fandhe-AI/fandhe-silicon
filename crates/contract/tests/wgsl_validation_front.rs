//! 契約の crate の feature `wgsl` 越しに compute の検証の公開の入口を呼ぶ統合テスト（TASK-1619）。
//!
//! 結果（`reason`・位置・返る値・エラーの値）が背後実装の feature の組に依らずバイトで同じことを、同じリテラルで確かめる。
//! device・背後実装・`create_pipeline` には触れない。

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    FunctionConstantValue, PipelineConstant, PipelineConstantKey, PipelineInput,
};
use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::limit_value::{LimitValue, LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY};
use fandhe_silicon_core::value_key::{
    LIMIT_MAX_COMPUTE_INVOCATIONS_PER_WORKGROUP, LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X,
    LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Y, LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Z, ValueKey,
};
use fandhe_silicon_core::wgsl::{REJECTION_KIND, WgslBinding, validate_compute};

const ALL: [BackendKind; 5] = [
    BackendKind::Metal,
    BackendKind::Vulkan,
    BackendKind::Cuda,
    BackendKind::Dx12Compute,
    BackendKind::Gl,
];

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
            .unwrap(),
            None => UNLISTED_LIMIT_VALUE_QUERY,
        }
    }
}

const B0: WgslBinding = WgslBinding::new(0, 0);
const B1: WgslBinding = WgslBinding::new(0, 1);

fn named_u32(name: &str, value: u32) -> PipelineConstant<'_> {
    PipelineConstant {
        key: PipelineConstantKey::Name(name),
        value: FunctionConstantValue::U32(value),
    }
}

/// `ArtifactRejected` の共通の不変条件を照らして `reason` を返す。
fn rejected(error: &ContractError) -> String {
    match error {
        ContractError::ArtifactRejected { kind, reason } => {
            assert_eq!(*kind, "wgsl");
            assert_eq!(*kind, REJECTION_KIND);
            assert!(reason.is_ascii() && reason.len() <= 128, "{reason}");
            reason.clone()
        }
        other => panic!("expected ArtifactRejected: {other:?}"),
    }
}

/// 呼び出しの結果を 1 行の文字列にする。
fn run(
    source: &str,
    entry: &str,
    bindings: &[WgslBinding],
    constants: &[PipelineConstant<'_>],
    caps: &Caps,
    backend: BackendKind,
) -> String {
    match validate_compute(source, entry, bindings, constants, caps, backend) {
        Ok(v) => format!("ok {} {:?}", v.entry_point(), v.workgroup_size()),
        Err(f) => {
            let error = f.to_contract_error();
            let text = match &error {
                ContractError::ArtifactRejected { .. } => rejected(&error),
                ContractError::InvalidArgument(_) => "invalid-argument".to_string(),
                ContractError::Unsupported { .. } => "unsupported".to_string(),
                other => panic!("unexpected error: {other:?}"),
            };
            assert_eq!(f.diagnostics().len(), 1);
            text
        }
    }
}

/// 表の 1 行。`expect` は全部の `BackendKind` の期待で、`cuda` があれば `BackendKind::Cuda` だけそれを期待する。
struct Row {
    source: String,
    entry: &'static str,
    bindings: Vec<WgslBinding>,
    constants: Vec<(&'static str, u32)>,
    caps: Caps,
    expect: &'static str,
    cuda: Option<&'static str>,
}

fn row(source: &str, expect: &'static str) -> Row {
    Row {
        source: source.to_string(),
        entry: "main",
        bindings: vec![B0, B1],
        constants: vec![],
        caps: Caps::standard(),
        expect,
        cuda: None,
    }
}

/// 全行を 5 つの背後実装で流し、食い違いを集めて返す。記録の文字列も返す。
fn play(rows: &[Row]) -> (String, Vec<String>) {
    let mut record = String::new();
    let mut bad = Vec::new();
    for (i, r) in rows.iter().enumerate() {
        let constants: Vec<PipelineConstant<'_>> =
            r.constants.iter().map(|(n, v)| named_u32(n, *v)).collect();
        for b in ALL {
            let got = run(&r.source, r.entry, &r.bindings, &constants, &r.caps, b);
            let want = match (b, r.cuda) {
                (BackendKind::Cuda, Some(c)) => c,
                _ => r.expect,
            };
            if got != want {
                let head: String = r
                    .source
                    .replace('\n', " ")
                    .chars()
                    .rev()
                    .take(70)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect();
                bad.push(format!("#{i} {b:?} want={want:?} got={got:?} | {head}"));
            }
            record.push_str(&format!("{b:?}|{}|{got}\n", r.entry));
        }
    }
    (record, bad)
}

fn hex(record: &str) -> String {
    sha256_bytes(record.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn backends_shown() -> String {
    let on: Vec<&str> = [
        (cfg!(feature = "backend-vulkan"), "vulkan"),
        (cfg!(feature = "backend-cuda"), "cuda"),
        (cfg!(feature = "backend-metal"), "metal"),
    ]
    .iter()
    .filter(|(on, _)| *on)
    .map(|(_, n)| *n)
    .collect();
    if on.is_empty() {
        "none".to_string()
    } else {
        on.join(",")
    }
}

fn compute(body: &str) -> String {
    format!("@compute @workgroup_size(1) fn main() {{ {body} }}")
}

fn structural_rows() -> Vec<Row> {
    let chain: String = (0..300).fold(String::from("const c0 = 1;\n"), |mut s, i| {
        s.push_str(&format!("const c{} = c{i};\n", i + 1));
        s
    }) + &compute("_ = c300;");
    let res = "@group(0) @binding(0) var<storage, read_write> a: array<u32>;\n\
        @group(1) @binding(2) var<uniform> b: vec4f;\n\
        @group(3) @binding(3) var<uniform> unused: vec4f;\n";
    let both = format!("{res}{}", compute("a[0] = 1u; _ = b;"));
    let two = "@compute @workgroup_size(1) fn main() {}\n@fragment fn frag() {}\nfn plain() {}";
    let mut rows = vec![
        row("fn main( {", "1:10: expected identifier"),
        row(&compute("_ = nope;"), "1:45: unknown identifier"),
        row(
            &format!("const a = 1;\nconst a = 2;\n{}", compute("")),
            "2:7: module-scope name is already declared",
        ),
        row(
            &format!("const a = b;\nconst b = a;\n{}", compute("")),
            "2:11: declaration refers to itself through a cycle",
        ),
        row(
            &format!("fn f() {{ f(); }}\n{}", compute("f();")),
            "1:10: function recursion is not allowed",
        ),
        row(&chain, "130:14: declaration reference chain is too deep"),
        row(
            &compute("let a = 1u + 1i;"),
            "1:52: operand types are not accepted by the binary operator",
        ),
        row(
            &format!("fn f() -> u32 {{ return 1i; }}\n{}", compute("_ = f();")),
            "1:24: returned value does not convert to the return type",
        ),
        row(
            &compute("if 1u { }"),
            "1:44: expression must be a bool scalar",
        ),
        row(&both, "ok main [1, 1, 1]"),
        row(two, "ok main [1, 1, 1]"),
    ];
    rows[9].bindings = vec![B0, WgslBinding::new(1, 2)];
    let mut extra = row(&both, "ok main [1, 1, 1]");
    extra.bindings = vec![WgslBinding::new(1, 2), B0, B0, WgslBinding::new(9, 9)];
    rows.push(extra);
    let mut short = row(&both, "2:1: resource binding is not in the provided set");
    short.bindings = vec![B0];
    rows.push(short);
    let by_name = [
        ("missing", "entry point not found"),
        ("", "entry point not found"),
        (
            "plain",
            "3:4: entry point not found: function has no stage attribute",
        ),
        ("ma\0in", "invalid-argument"),
    ];
    for (name, want) in by_name {
        let mut r = row(two, want);
        r.entry = name;
        r.bindings = vec![];
        rows.push(r);
    }
    let mut render = row(two, "2:14: entry point is a fragment stage, not compute");
    render.entry = "frag";
    render.bindings = vec![];
    render.cuda = Some("unsupported");
    rows.push(render);
    rows
}

fn limit_rows() -> Vec<Row> {
    let size = |s: &str| format!("@compute @workgroup_size({s}) fn main() {{}}");
    let mut rows = Vec::new();
    let mut add = |s: &str, caps: Caps, expect: &'static str| {
        let mut r = row(&size(s), expect);
        r.bindings = vec![];
        r.caps = caps;
        rows.push(r);
    };
    let small = Caps::limits(8, 4, 2, 32);
    add("8, 4, 1", small, "ok main [8, 4, 1]");
    add("9", small, "1:10: workgroup size exceeds the device limit");
    add(
        "1, 5",
        small,
        "1:10: workgroup size exceeds the device limit",
    );
    add(
        "1, 1, 3",
        small,
        "1:10: workgroup size exceeds the device limit",
    );
    add(
        "8, 4, 2",
        Caps::limits(8, 4, 2, 63),
        "1:10: workgroup size exceeds the device limit",
    );
    add("8, 4, 2", Caps::limits(8, 4, 2, 64), "ok main [8, 4, 2]");
    for slot in 0..4 {
        let mut none = Caps::standard();
        none.values[slot] = None;
        add("1", none, "1:10: device limit value is unavailable");
        let mut shape = Caps::standard();
        shape.values[slot] = Some(LimitValue::Float(1.0));
        add("1", shape, "1:10: device limit value is unavailable");
    }
    let mut open = Caps::standard();
    open.values = [Some(LimitValue::Unlimited); 4];
    add("16384, 16384, 16384", open, "ok main [16384, 16384, 16384]");
    add("1000", open, "ok main [1000, 1, 1]");
    let mut low = Caps::standard();
    low.level = CapabilityLevel::S1;
    let f16 = "enable f16;\nvar<private> h: f16;\n@compute @workgroup_size(1) fn main() { _ = h; }";
    let mut gate = row(f16, "ok main [1, 1, 1]");
    gate.bindings = vec![];
    rows.push(gate);
    let mut gate = row(
        f16,
        "1:8: enable extension not supported by device: f16: SHADER_F16=S1",
    );
    gate.bindings = vec![];
    gate.caps = low;
    rows.push(gate);
    let ovr = "override n: u32 = 1;\n@compute @workgroup_size(n) fn main() {}";
    for (n, want) in [
        (256, "ok main [256, 1, 1]"),
        (257, "2:10: workgroup size exceeds the device limit"),
    ] {
        let mut r = row(ovr, want);
        r.bindings = vec![];
        r.constants = vec![("n", n)];
        rows.push(r);
    }
    let arr = "override n: u32;\nvar<workgroup> a: array<u32, n>;\n\
        @compute @workgroup_size(1) fn main() { a[3] = 1u; }";
    for (n, want) in [
        (3, "3:42: constant index is out of bounds"),
        (4, "ok main [1, 1, 1]"),
    ] {
        let mut r = row(arr, want);
        r.bindings = vec![];
        r.constants = vec![("n", n)];
        rows.push(r);
    }
    rows
}

fn accepted_rows() -> Vec<Row> {
    let mut rows = vec![
        row(
            "@group(0) @binding(0) var<storage, read_write> a: array<u32>;\n\
            @compute @workgroup_size(1) fn main(@builtin(local_invocation_index) i: u32) { a[i] = a[i + 1000u] / a[i]; }",
            "ok main [1, 1, 1]",
        ),
        row(
            &compute("var i = 0u; loop { i = i + 1u; if i > 100u { break; } }"),
            "ok main [1, 1, 1]",
        ),
        row(
            &compute("var i = 0u; while i < 4u { i = i + 1u; }"),
            "ok main [1, 1, 1]",
        ),
    ];
    for r in &mut rows {
        r.bindings = vec![B0];
    }
    rows
}

const DECLS: &str = "enable wgpu_cooperative_matrix;\n\
    enable subgroups;\n\
    @group(0) @binding(0) var<uniform> u: u32;\n\
    @group(0) @binding(1) var<storage, read_write> s: u32;\n\
    var<workgroup> w: u32;\n\
    var<workgroup> arr: array<u32, 4>;\n\
    var<workgroup> at: atomic<u32>;\n\
    var<workgroup> a: coop_mat8x8<f32, A>;\n\
    var<workgroup> b: coop_mat8x8<f32, B>;\n\
    var<workgroup> c: coop_mat8x8<f32, C>;\n";
const MAIN: &str = "@compute @workgroup_size(1) fn main(@builtin(local_invocation_index) lid: u32, @builtin(workgroup_id) wgid: vec3u)";
const COOP: &str = "coopMultiplyAdd(a, b, c);";

fn program(extra: &str, body: &str) -> String {
    format!("{DECLS}{extra}\n{MAIN} {{\n{body}\n}}")
}

fn uniformity_rows() -> Vec<Row> {
    let st = "struct In { @builtin(workgroup_id) wgid: vec3u, @builtin(local_invocation_index) lid: u32 }\n";
    let both_params = format!(
        "{DECLS}{st}@compute @workgroup_size(1) fn main(inputs: In) {{ if inputs.wgid.x == 1 {{ workgroupBarrier(); }} }}"
    );
    let split = format!(
        "{DECLS}@compute @workgroup_size(1) fn main(@builtin(workgroup_id) wgid: vec3u, @builtin(local_invocation_index) lid: u32) {{ if wgid.x == 1 {{ workgroupBarrier(); }} }}"
    );
    let cases: Vec<(String, &'static str)> = vec![
        (
            program("", "var x: u32; x = s; if x > 0 { workgroupBarrier(); }"),
            "13:31: uniformity requirement is not met",
        ),
        (
            program(
                "",
                "var x: u32; x = s; x = u; if x > 0 { storageBarrier(); }",
            ),
            "ok main [1, 1, 1]",
        ),
        (both_params, "12:75: uniformity requirement is not met"),
        (split, "ok main [1, 1, 1]"),
        (
            program(
                "",
                "for (var i = 0u; i < 10; i++) { workgroupBarrier(); if (lid + i) > 7 { break; } }",
            ),
            "13:33: uniformity requirement is not met",
        ),
        (
            program(
                "fn f(x: u32) -> u32 { return x + 1; }",
                "if f(lid) > 0 { workgroupBarrier(); }",
            ),
            "13:17: uniformity requirement is not met",
        ),
        (
            program("", "if lid > 0 { s = 1; } workgroupBarrier();"),
            "ok main [1, 1, 1]",
        ),
        (
            program("", "if lid > 0 { return; } workgroupBarrier();"),
            "13:24: uniformity requirement is not met",
        ),
        (
            program(
                "",
                "for (var i = 0u; i < 10; i++) { if (lid + i) > 7 { break; } } workgroupBarrier();",
            ),
            "ok main [1, 1, 1]",
        ),
        (
            program(
                "fn f(x: u32) { if x > 0 { return; } }",
                "f(lid); workgroupBarrier();",
            ),
            "ok main [1, 1, 1]",
        ),
        (
            program("fn g() { workgroupBarrier(); }", "if lid > 0 { g(); }"),
            "11:10: uniformity requirement is not met",
        ),
        (
            program(
                "fn h() -> bool { workgroupBarrier(); return true; }",
                "if lid > 0 && h() { s = 1; }",
            ),
            "11:18: uniformity requirement is not met",
        ),
        (
            program(
                "",
                "let v = workgroupUniformLoad(&w); if v > 0 { workgroupBarrier(); }",
            ),
            "ok main [1, 1, 1]",
        ),
        (
            program("", "let v = workgroupUniformLoad(&arr[lid]);"),
            "13:9: uniformity requirement is not met",
        ),
        (
            program("", "if w > 0 { workgroupBarrier(); }"),
            "13:12: uniformity requirement is not met",
        ),
        (
            program("", "if atomicLoad(&at) > 0 { workgroupBarrier(); }"),
            "13:26: uniformity requirement is not met",
        ),
        (
            program(
                "",
                "var x = 0u; if lid > 0 { x = 1u; } if x > 0 { workgroupBarrier(); }",
            ),
            "13:47: uniformity requirement is not met",
        ),
        (
            program(
                "",
                "var a: array<u32, 4>; a[lid % 4] = 1; if a[0] > 0 { workgroupBarrier(); }",
            ),
            "13:53: uniformity requirement is not met",
        ),
        (
            format!(
                "diagnostic(off, derivative_uniformity);\n{}",
                program("", "var x: u32; x = s; if x > 0 { workgroupBarrier(); }")
            ),
            "14:31: uniformity requirement is not met",
        ),
        (
            program("", &format!("if u > 0 {{ {COOP} }}")),
            "ok main [1, 1, 1]",
        ),
        (
            program("", &format!("var x = u; if x > 0 {{ {COOP} }}")),
            "13:23: uniformity requirement is not met",
        ),
        (
            program("", "var x = u; if x > 0 { workgroupBarrier(); }"),
            "ok main [1, 1, 1]",
        ),
        (
            program("", &format!("loop {{ if lid > 3 {{ break; }} {COOP} }}")),
            "13:30: uniformity requirement is not met",
        ),
        (
            program("", "if subgroupAdd(lid) > 0 { workgroupBarrier(); }"),
            "13:27: uniformity requirement is not met",
        ),
        (
            program("", "if lid > 0 { s = subgroupAdd(1u); }"),
            "ok main [1, 1, 1]",
        ),
        (
            program(
                "fn f(p: ptr<function, u32>) { *p = 1; }",
                "var x = 0u; if lid > 0 { f(&x); } if x > 0 { workgroupBarrier(); }",
            ),
            "13:46: uniformity requirement is not met",
        ),
        (
            program(
                "fn f(p: ptr<function, u32>) { if *p > 0 { workgroupBarrier(); } *p = 0; }",
                "var x = lid; f(&x);",
            ),
            "11:43: uniformity requirement is not met",
        ),
        (
            program(
                "fn f(p: ptr<function, u32>) -> u32 { return *p; }",
                "var x = lid; if f(&x) > 0 { workgroupBarrier(); }",
            ),
            "13:29: uniformity requirement is not met",
        ),
        (
            program(
                "fn f(p: ptr<function, u32>) { *p = s; }",
                "var x = 0u; f(&x); if x > 0 { workgroupBarrier(); }",
            ),
            "13:31: uniformity requirement is not met",
        ),
        (
            program(
                "",
                "var x = 0u; loop { x = s; continuing { break if u > 0; } } if x > 0 { workgroupBarrier(); }",
            ),
            "13:71: uniformity requirement is not met",
        ),
    ];
    cases.into_iter().map(|(s, e)| row(&s, e)).collect()
}

// ART-178
#[test]
fn validation_table_is_identical_across_feature_sets() {
    let mut rows = structural_rows();
    rows.extend(limit_rows());
    rows.extend(accepted_rows());
    rows.extend(uniformity_rows());
    let (record, bad) = play(&rows);
    println!(
        "wgsl_validation_front backends={} digest={}",
        backends_shown(),
        hex(&record)
    );
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    assert_eq!(
        hex(&record),
        "0a3576f4a364c98659535e3d750876ead626c1345d1c5ad1b01cd0046598af2b"
    );

    // digest とは別に、代表の値をリテラルで直接照らす。
    let caps = Caps::standard();
    for b in ALL {
        let ok = validate_compute(&compute(""), "main", &[], &[], &caps, b).unwrap();
        assert_eq!((ok.entry_point(), ok.workgroup_size()), ("main", [1, 1, 1]));
        let bad = validate_compute("fn main( {", "main", &[], &[], &caps, b).unwrap_err();
        assert_eq!(
            rejected(&bad.to_contract_error()),
            "1:10: expected identifier"
        );
    }
}

// ART-178
#[test]
fn failure_accessors_agree() {
    let caps = Caps::standard();
    let source = program("", "var x: u32; x = s; if x > 0 { workgroupBarrier(); }");
    let failure =
        validate_compute(&source, "main", &[B0, B1], &[], &caps, BackendKind::Vulkan).unwrap_err();
    let reason = rejected(&failure.to_contract_error());
    assert_eq!(reason, "13:31: uniformity requirement is not met");
    assert_eq!(failure.diagnostics().len(), 1);
    assert_eq!(
        failure.diagnostics()[0].message,
        "uniformity requirement is not met"
    );
    let location = failure.diagnostics()[0].location.expect("location");
    assert_eq!(
        format!("{}:{}: ", location.line, location.column),
        "13:31: "
    );
    assert_eq!(
        failure.to_string(),
        "wgsl validation error: uniformity requirement is not met"
    );
    let copy = failure.diagnostics().to_vec();
    assert_eq!(failure.into_diagnostics(), copy);
}

// ART-178
#[test]
fn input_spelling_is_not_echoed() {
    let caps = Caps::standard();
    let sources = [
        "var<private> zqxmarkera: u32;\n@compute @workgroup_size(1) fn zqxmarkerb() { _ = zqxmarkerc; }",
        "const zqxmarkera = 1;\nconst zqxmarkera = 2;\n@compute @workgroup_size(1) fn zqxmarkerb() {}",
        "@group(0) @binding(0) var<uniform> zqxmarkera: vec4f;\n@compute @workgroup_size(1) fn zqxmarkerb() { _ = zqxmarkera; }",
        "@compute @workgroup_size(1) fn zqxmarkerb() { if zqxmarkera { } }",
    ];
    for source in sources {
        for entry in ["zqxmarkerb", "zqxmarkerz"] {
            let failure =
                validate_compute(source, entry, &[], &[], &caps, BackendKind::Metal).unwrap_err();
            let error = failure.to_contract_error();
            for text in [
                format!("{error}"),
                format!("{error:?}"),
                format!("{failure}"),
                format!("{:?}", failure.diagnostics()),
            ] {
                assert!(!text.contains("zqxmarker"), "{text}");
            }
        }
    }
    let ok = validate_compute(
        "@compute @workgroup_size(2) fn zqxmarkerb() {}",
        "zqxmarkerb",
        &[],
        &[],
        &caps,
        BackendKind::Metal,
    )
    .unwrap();
    assert!(!format!("{ok:?}").contains("zqxmarker"));
}

// ART-178
#[test]
fn pipeline_input_matches_direct_call() {
    let caps = Caps::standard();
    for src in [compute(""), "fn main( {".to_string(), compute("_ = nope;")] {
        let input = PipelineInput::Wgsl {
            source: &src,
            entry_point: "main",
        };
        let PipelineInput::Wgsl {
            source,
            entry_point,
        } = input
        else {
            panic!("expected Wgsl");
        };
        let via = run(source, entry_point, &[], &[], &caps, BackendKind::Vulkan);
        let direct = run(&src, "main", &[], &[], &caps, BackendKind::Vulkan);
        assert_eq!(via, direct);
    }
}
