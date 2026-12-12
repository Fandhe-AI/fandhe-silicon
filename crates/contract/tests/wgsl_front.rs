//! 契約の crate の feature `wgsl` 越しに WGSL の解析の入口と写しを呼ぶ統合テスト（TASK-1617）。
//!
//! 結果（診断・`reason`）が背後実装の feature の組に依らずバイトで同じことを、同じリテラルで確かめる。
//! device・背後実装・`create_pipeline` には触れない。

use fandhe_silicon_core::compile_diagnostic::DiagnosticSeverity;
use fandhe_silicon_core::error::{ContractError, FailureClass};
use fandhe_silicon_core::execution::PipelineInput;
use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::wgsl::parser::MAX_NESTING_DEPTH;
use fandhe_silicon_core::wgsl::{REJECTION_KIND, SyntaxFailure, artifact_rejected, parse_source};

/// 表の行: 入力・文言・行・列・offset・長さ。
type Row = (String, &'static str, u32, u32, u32, u32);

fn rows() -> Vec<Row> {
    let deep = format!("fn f() {}", "{".repeat(MAX_NESTING_DEPTH + 1));
    vec![
        (
            "const a = 1 # 2;".into(),
            "unexpected character",
            1,
            13,
            12,
            1,
        ),
        (
            "const a = 1; /* open".into(),
            "unterminated block comment",
            1,
            14,
            13,
            2,
        ),
        ("fn f() { return 1 }".into(), "expected ';'", 1, 19, 18, 1),
        ("fn f() {".into(), "unexpected end of source", 1, 9, 8, 0),
        (
            "const a = 1;\nfn f() { _ += 1; }".into(),
            "expected '='",
            2,
            12,
            24,
            2,
        ),
        (
            "// é😀\r\nconst a = 1 # 2;".into(),
            "unexpected character",
            2,
            13,
            23,
            1,
        ),
        (
            deep,
            "nesting too deep",
            1,
            8 + MAX_NESTING_DEPTH as u32,
            7 + MAX_NESTING_DEPTH as u32,
            1,
        ),
    ]
}

fn failure(src: &str) -> SyntaxFailure {
    match parse_source(src) {
        Err(f) => f,
        Ok(_) => panic!("expected a syntax error: {src:?}"),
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

// TASK-1617（ART-177）: 誤りの表の文言・位置・reason の全文が組に依らず同じ。
#[test]
fn error_table_is_identical_across_feature_sets() {
    let mut record = String::new();
    for (src, msg, line, col, off, len) in rows() {
        let f = failure(&src);
        assert_eq!(f.diagnostics().len(), 1);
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
    println!("wgsl_front backends={shown} digest={hex}");
    assert_eq!(
        hex,
        "1e8eb3e9d9e1398e820cda2c172766755475500499235d422ebea25728889b6b"
    );
}

// TASK-1617（ART-177）: PipelineInput::Wgsl の source を通しても直接渡した結果と同じ。
#[test]
fn pipeline_input_source_matches_direct_call() {
    for src in ["const a = 1;", "const a = 1 # 2;"] {
        let input = PipelineInput::Wgsl {
            source: src,
            entry_point: "main",
        };
        let PipelineInput::Wgsl { source, .. } = input else {
            panic!("expected Wgsl");
        };
        let a = parse_source(source);
        let b = parse_source(src);
        match (a, b) {
            (Ok(x), Ok(y)) => assert_eq!(x.declarations.len(), y.declarations.len()),
            (Err(x), Err(y)) => {
                assert_eq!(x.to_contract_error(), y.to_contract_error());
                assert_eq!(x.diagnostics(), y.diagnostics());
            }
            _ => panic!("results differ for {src:?}"),
        }
    }
}

// TASK-1617（ART-177）: 指示・宣言・文を含む入力は受理される。
#[test]
fn accepts_directives_and_declarations() {
    let src = "enable f16;\n@compute @workgroup_size(1) fn main() { var x = 1; x += 2; }";
    let tu = parse_source(src).expect("accepted");
    assert_eq!(tu.directives.len(), 1);
    assert_eq!(tu.declarations.len(), 1);
}

// TASK-1617（ART-177）: 診断・reason・表示・Debug に入力の断片が出ない。
#[test]
fn messages_never_echo_input() {
    for src in [
        "const zqxmarkerone = 1 # 2;",
        "fn zqxmarkertwo() { return 1 }",
        "const a = 0xzqxmarkerthree;",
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
        ];
        for t in texts {
            assert!(!t.contains("zqxmarker"), "{t}");
        }
    }
}
