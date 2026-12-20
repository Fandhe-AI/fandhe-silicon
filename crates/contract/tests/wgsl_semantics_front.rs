//! 契約の crate の feature `wgsl` 越しに WGSL の意味の検査の入口を呼ぶ統合テスト（TASK-1618）。
//!
//! 結果（診断・`reason`）が背後実装の feature の組に依らずバイトで同じことを、同じリテラルで確かめる。
//! device・背後実装・`create_pipeline` には触れない。

use fandhe_silicon_core::compile_diagnostic::DiagnosticSeverity;
use fandhe_silicon_core::error::{ContractError, FailureClass};
use fandhe_silicon_core::execution::PipelineInput;
use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::wgsl::{
    REJECTION_KIND, SemanticFailure, artifact_rejected, check_source, check_unit, parse_source,
};

/// 表の行: 入力・文言・行・列・offset・長さ。
type Row = (&'static str, &'static str, u32, u32, u32, u32);

const BINARY: &str = "operand types are not accepted by the binary operator";

fn rows() -> Vec<Row> {
    vec![
        ("const a = 1u + 1i;", BINARY, 1, 14, 13, 1),
        ("/* あ */ const a = 1u + 1i;", BINARY, 1, 24, 23, 1),
        (
            "const a: f32 = 1u;",
            "initializer type does not match the declared type",
            1,
            16,
            15,
            2,
        ),
        (
            "fn f(a: u32) {\n    let b = -a;\n}",
            "operand type is not accepted by the unary operator",
            2,
            13,
            27,
            1,
        ),
        (
            "fn f() {\n    let a = 1;\n    a = 2;\n}",
            "assignment target is not a reference",
            3,
            5,
            28,
            1,
        ),
        (
            "fn f() -> f32 {\n    return 1u;\n}",
            "returned value does not convert to the return type",
            2,
            12,
            27,
            2,
        ),
        (
            "fn g(a: i32) {}\nfn f() {\n    g(1, 2);\n}",
            "wrong number of arguments for function",
            3,
            5,
            29,
            7,
        ),
        (
            "fn g(a: i32, b: f32) {}\nfn f() {\n    g(1, 2u);\n}",
            "argument type does not match the parameter",
            3,
            10,
            42,
            2,
        ),
        (
            "fn f(a: f32) {\n    let b = max(a, 1u);\n}",
            "argument type is not accepted by builtin function",
            2,
            20,
            34,
            2,
        ),
        (
            "fn f() {\n    if 1 {}\n}",
            "expression must be a bool scalar",
            2,
            8,
            16,
            1,
        ),
        (
            "const_assert false;",
            "const assertion failed",
            1,
            14,
            13,
            5,
        ),
    ]
}

fn failure(src: &str) -> SemanticFailure {
    match check_source(src) {
        Err(f) => f,
        Ok(_) => panic!("expected a semantic error: {src:?}"),
    }
}

fn reason_of(e: ContractError) -> String {
    match e {
        ContractError::ArtifactRejected { kind, reason } => {
            assert_eq!(kind, REJECTION_KIND);
            assert_eq!(kind, "wgsl");
            reason
        }
        _ => panic!("expected ArtifactRejected"),
    }
}

// ART-177
#[test]
fn type_error_table_is_identical_across_feature_sets() {
    let mut record = String::new();
    for (src, msg, line, col, off, len) in rows() {
        let f = failure(src);
        assert_eq!(f.diagnostics().len(), 1, "{src:?}");
        let d = &f.diagnostics()[0];
        assert_eq!(d.severity, DiagnosticSeverity::Error);
        let loc = d.location.expect("location");
        assert_eq!(
            (
                d.message.as_str(),
                loc.line,
                loc.column,
                loc.offset,
                loc.length
            ),
            (msg, line, col, off, len),
            "{src:?}"
        );
        let unit = parse_source(src).expect("syntax");
        assert_eq!(check_unit(&unit, src).expect_err("same failure"), f);
        let want = format!("{line}:{col}: {msg}");
        let via_diag = artifact_rejected(d);
        let via_failure = f.to_contract_error();
        assert_eq!(via_diag, via_failure);
        assert_eq!(via_diag.failure_class(), FailureClass::Initialization);
        assert_eq!(
            via_diag.to_string(),
            format!("artifact rejected (wgsl): {want}")
        );
        assert_eq!(reason_of(via_diag), want);
        assert_eq!(reason_of(via_failure), want);
        record.push_str(&format!("{want}|{off}|{len}\n"));
    }
    let hex: String = sha256_bytes(record.as_bytes())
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
    println!("wgsl_semantics_front backends={shown} digest={hex}");
    assert_eq!(
        hex,
        "d5de76ae27fb2777ef34a6003cfd9a404c0024d5f6e63df473876131e8bfc8bb"
    );
}

// ART-177
#[test]
fn pipeline_input_source_matches_direct_call() {
    let ok = "override a: u32 = 1;";
    let bad = "const a = 1u + 1i;";
    for src in [ok, bad] {
        let input = PipelineInput::Wgsl {
            source: src,
            entry_point: "main",
        };
        let PipelineInput::Wgsl { source, .. } = input else {
            panic!("expected Wgsl");
        };
        match (check_source(source), check_source(src)) {
            (Ok(x), Ok(y)) => {
                assert_eq!(x.overrides().len(), 1);
                assert_eq!(y.overrides().len(), 1);
            }
            (Err(x), Err(y)) => assert_eq!(x, y),
            _ => panic!("results differ for {src:?}"),
        }
    }
}

// ART-177
#[test]
fn accepts_well_typed_modules() {
    let src = "override a: u32 = 4;\n@id(7) override b: f32;\nfn g(x: i32) -> i32 { return x + 1; }\n@compute @workgroup_size(1) fn main() { let y = g(1) + 2; var z = max(1.0, 2.0); z += 1.0; }";
    let m = check_source(src).expect("accepted");
    let o = m.overrides();
    assert_eq!(o.len(), 2);
    assert_eq!((o[0].id(), o[0].has_default()), (None, true));
    assert_eq!((o[1].id(), o[1].has_default()), (Some(7), false));
}

// ART-177
#[test]
fn messages_never_echo_input() {
    for src in [
        "fn f(zqxmarkerone: u32) -> bool { return -zqxmarkerone == 1u; }",
        "fn zqxmarkertwo(a: i32) {}\nfn f() { zqxmarkertwo(1, 2); }",
        "const zqxmarkerthree: f32 = 1u;",
    ] {
        let f = failure(src);
        let d = &f.diagnostics()[0];
        assert!(d.message.len() <= 128);
        let ce = f.to_contract_error();
        let texts = [
            d.message.clone(),
            reason_of(ce.clone()),
            ce.to_string(),
            format!("{ce:?}"),
            f.to_string(),
            format!("{f:?}"),
        ];
        for t in texts {
            assert!(!t.contains("zqxmarker"), "{t}");
        }
    }
}
