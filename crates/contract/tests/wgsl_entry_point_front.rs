//! 契約の crate の feature `wgsl` 越しに compute の入口点の解決の公開の入口を呼ぶ統合テスト（TASK-1622）。
//!
//! 結果（`reason`・位置・返る値・エラーの値）が背後実装の feature の組に依らずバイトで同じことを、同じリテラルで確かめる。
//! device・背後実装・`create_pipeline` には触れない。
//! 外の crate から `ComputeEntry`・`OverrideEvaluation` を構造体式で作れないことは、core の `compile_fail` の doctest が確かめる。

use std::cell::Cell;

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    FunctionConstantValue, PipelineConstant, PipelineConstantKey, PipelineInput,
};
use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::wgsl::{
    REJECTION_KIND, check_entry_point_name, check_implicit_types, check_source,
    resolve_compute_entry, resolve_override_expressions, resolve_workgroup_size,
};

const ALL: [BackendKind; 5] = [
    BackendKind::Metal,
    BackendKind::Vulkan,
    BackendKind::Cuda,
    BackendKind::Dx12Compute,
    BackendKind::Gl,
];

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

/// エラーの種別と表示を 1 行にする。
fn show(error: &ContractError) -> String {
    format!("{}", error)
}

/// 表の 1 行分の呼び出しを順に行い、結果を 1 行の文字列にする。
fn record(src: &str, name: &str, constants: &[PipelineConstant<'_>], b: BackendKind) -> String {
    let m = match check_source(src) {
        Ok(m) => m,
        Err(f) => return format!("check:{}", show(&f.to_contract_error())),
    };
    let entry = match resolve_compute_entry(&m, name, b) {
        Ok(e) => e,
        Err(e) => return format!("entry:{}", show(&e)),
    };
    let size = match resolve_workgroup_size(&m, &entry, constants) {
        Ok(v) => format!("{v:?}"),
        Err(e) => show(&e),
    };
    let eval = match resolve_override_expressions(&m, &entry, constants) {
        Ok(v) => format!("{:?}/{}", v.workgroup_size(), v.overrides().len()),
        Err(e) => show(&e),
    };
    format!(
        "ok:{}/{}|size:{size}|eval:{eval}",
        entry.name(),
        entry.overrides().len()
    )
}

/// 能力の判定の結果と問合せの回数を 1 行にする。
fn judge(src: &str, level: CapabilityLevel) -> String {
    let m = check_source(src).expect("accepted");
    let caps = Caps {
        level,
        queries: Cell::new(0),
    };
    let result = match check_implicit_types(&m, &caps) {
        Ok(()) => "ok".to_string(),
        Err(e) => show(&e),
    };
    format!("{result}|q{}", caps.queries.get())
}

// ART-182
#[test]
fn entry_point_table_is_identical_across_feature_sets() {
    let two = "@compute @workgroup_size(1) fn a() {}\n@compute @workgroup_size(2, 3) fn b() {}";
    let helper = "fn helper() {}\n@compute @workgroup_size(1) fn a() {}";
    let vertex = "@vertex fn e() -> @builtin(position) vec4<f32> { return vec4<f32>(); }";
    let typed = "const a = 1u + 1i;\n@fragment fn e() {}";
    let ray = "enable wgpu_ray_tracing_pipeline;\nvar<incoming_ray_payload> p: i32;\n@miss @incoming_payload(p) fn e() {}";
    let other = "var<private> v: u32;\n@compute @workgroup_size(0) fn bad() {}\n@compute @workgroup_size(1) fn good() {}";
    let ovr = "override n: u32;\n@compute @workgroup_size(n) fn e() {}";
    let skip = "override n: u32;\noverride m: u32;\n@compute @workgroup_size(n) fn x() {}\n@compute @workgroup_size(m) fn y() {}";
    let arr = "override n: u32;\nvar<workgroup> t: array<u32, n>;\n@compute @workgroup_size(1) fn e() { t[0] = 1u; }";
    let rows: Vec<(&str, &str, Vec<PipelineConstant<'_>>)> = vec![
        (two, "b", vec![]),
        (two, "", vec![]),
        (two, "zzz", vec![]),
        ("fn f() {}", "f", vec![]),
        (helper, "helper", vec![]),
        (vertex, "e", vec![]),
        (typed, "e", vec![]),
        (ray, "e", vec![]),
        (two, "a\0", vec![]),
        (other, "good", vec![]),
        (ovr, "e", vec![named_u32("n", 16)]),
        (ovr, "e", vec![]),
        (ovr, "e", vec![named_u32("n", 0)]),
        (ovr, "e", vec![named_u32("n", 16385)]),
        (skip, "x", vec![named_u32("n", 4)]),
        (arr, "e", vec![named_u32("n", 0)]),
        (arr, "e", vec![named_u32("n", 4)]),
    ];
    let mut out = String::new();
    for (src, name, constants) in &rows {
        for b in ALL {
            out.push_str(&format!(
                "{b:?}|{name:?}|{}\n",
                record(src, name, constants, b)
            ));
        }
    }
    let f16 = "enable f16;\n@compute @workgroup_size(1) fn main() { let a = frexp(1.0h); }\n";
    for level in [CapabilityLevel::S0, CapabilityLevel::S2] {
        out.push_str(&format!("i16|{}\n", judge(f16, level)));
    }
    let hex: String = sha256_bytes(out.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let backends: Vec<&str> = [
        (cfg!(feature = "backend-vulkan"), "vulkan"),
        (cfg!(feature = "backend-cuda"), "cuda"),
        (cfg!(feature = "backend-metal"), "metal"),
    ]
    .iter()
    .filter(|(on, _)| *on)
    .map(|(_, n)| *n)
    .collect();
    let shown = if backends.is_empty() {
        "none".to_string()
    } else {
        backends.join(",")
    };
    println!("wgsl_entry_point_front backends={shown} digest={hex}");

    // digest とは別に、代表の値をリテラルで直接照らす。
    let m = check_source(two).expect("accepted");
    for b in ALL {
        let e = resolve_compute_entry(&m, "b", b).expect("entry");
        assert_eq!(e.name(), "b");
        assert_eq!(
            resolve_workgroup_size(&m, &e, &[]).expect("size"),
            [2, 3, 1]
        );
        let r = rejected(&resolve_compute_entry(&m, "zzz", b).unwrap_err());
        assert_eq!(r, "entry point not found");
        let v = check_source(vertex).expect("accepted");
        match resolve_compute_entry(&v, "e", b) {
            Err(ContractError::Unsupported { op, backend }) => {
                assert_eq!((op, backend), ("create_pipeline", BackendKind::Cuda));
                assert_eq!(b, BackendKind::Cuda);
            }
            Err(e) => {
                assert_ne!(b, BackendKind::Cuda);
                rejected(&e);
            }
            Ok(_) => panic!("vertex stage must not resolve"),
        }
        assert!(matches!(
            resolve_compute_entry(&m, "a\0", b),
            Err(ContractError::InvalidArgument(_))
        ));
        let o = check_source(ovr).expect("accepted");
        let e = resolve_compute_entry(&o, "e", b).expect("entry");
        let r = rejected(&resolve_workgroup_size(&o, &e, &[named_u32("n", 0)]).unwrap_err());
        assert!(r.ends_with("workgroup_size argument with override values is out of range"));
    }
    assert!(matches!(
        check_entry_point_name("a\0"),
        Err(ContractError::InvalidArgument(_))
    ));
    assert_eq!(
        hex,
        "1f8b6f6eb5078d218d72676ce7b77a95d62365498580011f0b79714d8104ca6e"
    );
}

// ART-182
#[test]
fn pipeline_input_entry_point_matches_direct_call() {
    let ok = "@compute @workgroup_size(4) fn main() {}";
    let bad = "const a = 1u + 1i;";
    for src in [ok, bad] {
        let input = PipelineInput::Wgsl {
            source: src,
            entry_point: "main",
        };
        let PipelineInput::Wgsl {
            source,
            entry_point,
        } = input
        else {
            panic!("expected Wgsl");
        };
        let via = check_source(source)
            .map(|m| resolve_compute_entry(&m, entry_point, BackendKind::Metal));
        let direct =
            check_source(src).map(|m| resolve_compute_entry(&m, "main", BackendKind::Metal));
        match (via, direct) {
            (Ok(Ok(x)), Ok(Ok(y))) => assert_eq!(x.name(), y.name()),
            (Err(x), Err(y)) => assert_eq!(x, y),
            _ => panic!("results differ for {src:?}"),
        }
    }
}

// ART-182
#[test]
fn messages_never_echo_input() {
    let source = "override zqxmarkera: u32;\nfn zqxmarkerb() {}\n@vertex fn zqxmarkerc() {}\n@compute @workgroup_size(zqxmarkera) fn zqxmarkerd() {}";
    let m = check_source(source).expect("accepted");
    let mut texts = Vec::new();
    for (name, b) in [
        ("zqxmarkere", BackendKind::Metal),
        ("zqxmarkerb", BackendKind::Metal),
        ("zqxmarkerc", BackendKind::Vulkan),
        ("zqxmarkerc", BackendKind::Cuda),
    ] {
        let e = resolve_compute_entry(&m, name, b).unwrap_err();
        texts.push(format!("{e} {e:?}"));
    }
    let entry = resolve_compute_entry(&m, "zqxmarkerd", BackendKind::Metal).expect("entry");
    for constants in [vec![], vec![named_u32("zqxmarkera", 0)]] {
        let e = resolve_override_expressions(&m, &entry, &constants).unwrap_err();
        texts.push(format!("{e} {e:?}"));
    }
    let done = resolve_override_expressions(&m, &entry, &[named_u32("zqxmarkera", 2)])
        .expect("evaluation");
    texts.push(format!("{entry:?} {done:?}"));
    for t in texts {
        assert!(!t.contains("zqxmarker"), "{t}");
    }
}
