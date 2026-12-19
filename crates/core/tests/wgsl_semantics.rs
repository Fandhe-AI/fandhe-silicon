//! WGSL の意味の検査を外の crate から入力ごとに確かめる統合テスト（TASK-1618）。
//!
//! 公開の入口 `check_source`・`check_unit` だけを使い、診断・`reason`・位置を確かめる。feature `wgsl` が要る。

use std::fmt::Write as _;

use fandhe_silicon_core::compile_diagnostic::{DiagnosticSeverity, offset_of_line_column};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::wgsl::{check_source, check_unit, parse_source};

/// 失敗の共通の不変条件を照らし、`reason` の全文と、診断の範囲が指すソースの断片を返す。
fn rejected(source: &str) -> (String, &str) {
    let failure = match check_source(source) {
        Err(failure) => failure,
        Ok(_) => panic!("expected a semantic error: {source:?}"),
    };
    assert_eq!(failure.diagnostics().len(), 1, "{source:?}");
    let diagnostic = &failure.diagnostics()[0];
    assert_eq!(diagnostic.severity, DiagnosticSeverity::Error);
    let location = diagnostic.location.expect("location");
    assert_eq!(
        offset_of_line_column(source, location.line, location.column),
        Some(location.offset)
    );
    let start = usize::try_from(location.offset).expect("offset");
    let end = start + usize::try_from(location.length).expect("length");
    let spelled = source.get(start..end).expect("range");
    let unit = parse_source(source).expect("syntax");
    assert_eq!(
        check_unit(&unit, source).expect_err("same failure"),
        failure
    );
    match failure.to_contract_error() {
        ContractError::ArtifactRejected { kind, reason } => {
            assert_eq!(kind, "wgsl");
            (reason, spelled)
        }
        other => panic!("expected ArtifactRejected: {other:?}"),
    }
}

/// 表の行: (入力, `reason` の全文, 範囲が指す綴り)。食い違いは全部まとめて失敗にする。
fn assert_rejected(rows: &[(&str, &str, &str)]) {
    let mut bad = Vec::new();
    for &(source, reason, spelled) in rows {
        let got = rejected(source);
        if (got.0.as_str(), got.1) != (reason, spelled) {
            bad.push(format!(
                "{source:?}: got {got:?}, want {:?}",
                (reason, spelled)
            ));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

fn assert_accepted(sources: &[&str]) {
    for source in sources {
        if let Err(failure) = check_source(source) {
            panic!("{source:?}: {failure}");
        }
    }
}

// ART-177
#[test]
fn undefined_names_are_rejected() {
    assert_rejected(&[
        ("const a = missing;", "1:11: unknown identifier", "missing"),
        (
            "override a: i32 = 1 + missing;",
            "1:23: unknown identifier",
            "missing",
        ),
        (
            "fn f() {\n    let a = 1;\n    let b = a + missing;\n}",
            "3:17: unknown identifier",
            "missing",
        ),
        (
            "fn f() -> i32 {\n    return missing;\n}",
            "2:12: unknown identifier",
            "missing",
        ),
        (
            "@compute @workgroup_size(missing)\nfn f() {}",
            "1:26: unknown identifier",
            "missing",
        ),
        // 列は UTF-8 のバイトで数える。
        (
            "/* あ */ const a = missing;",
            "1:21: unknown identifier",
            "missing",
        ),
        ("var<private> v: Missing;", "1:17: unknown type", "Missing"),
        ("alias A = Missing;", "1:11: unknown type", "Missing"),
        (
            "struct S {\n    a: i32,\n    b: Missing,\n}",
            "3:8: unknown type",
            "Missing",
        ),
        ("fn f(a: Missing) {}", "1:9: unknown type", "Missing"),
        ("fn f() -> Missing {}", "1:11: unknown type", "Missing"),
        (
            "fn f() {\n    var a: Missing;\n}",
            "2:12: unknown type",
            "Missing",
        ),
        (
            "fn f() {\n    missing();\n}",
            "2:5: unknown function",
            "missing",
        ),
        (
            "fn f() {\n    let a = 1 + missing(2);\n}",
            "2:17: unknown function",
            "missing",
        ),
        ("const a = missing(1);", "1:11: unknown function", "missing"),
    ]);
    assert_accepted(&[
        "const a = 1;\nfn f() {\n    let b = a;\n}",
        "struct S {\n    a: i32,\n}\nalias A = S;\nfn f(p: A) -> i32 {\n    return p.a;\n}",
        "fn g(a: i32) -> i32 {\n    return a;\n}\nfn f() {\n    let a = g(1) + max(2, 3);\n}",
    ]);
}

// ART-177
#[test]
fn references_before_a_local_declaration_are_rejected() {
    assert_rejected(&[
        (
            "fn f() {\n    let a = b;\n    let b = 1;\n}",
            "2:13: unknown identifier",
            "b",
        ),
        (
            "fn f() {\n    let a = a;\n}",
            "2:13: unknown identifier",
            "a",
        ),
        (
            "fn f() {\n    a = 2;\n    var a = 1;\n}",
            "2:5: unknown identifier",
            "a",
        ),
        (
            "fn f() {\n    {\n        let a = 1;\n    }\n    let b = a;\n}",
            "5:13: unknown identifier",
            "a",
        ),
        (
            "fn f() {\n    for (var i = 0; i < 4; i++) {}\n    let a = i;\n}",
            "3:13: unknown identifier",
            "i",
        ),
        (
            "fn g(p: i32) {}\nfn f() {\n    let a = p;\n}",
            "3:13: unknown identifier",
            "p",
        ),
    ]);
    assert_accepted(&[
        "fn f() {\n    let b = 1;\n    let a = b;\n}",
        "const b = 1;\nfn f() {\n    let a = b;\n    let b = 2;\n}",
        "fn f() {\n    let a = b + g();\n}\nfn g() -> i32 {\n    return 1;\n}\nconst b = 1;",
    ]);
}

// ART-177
#[test]
fn declaration_cycles_are_rejected() {
    assert_rejected(&[
        (
            "const a = a;",
            "1:11: declaration refers to itself through a cycle",
            "a",
        ),
        (
            "const a = b;\nconst b = a;",
            "2:11: declaration refers to itself through a cycle",
            "a",
        ),
        (
            "const a = b;\nconst b = c;\nconst c = b;",
            "3:11: declaration refers to itself through a cycle",
            "b",
        ),
        (
            "override a: i32 = b;\noverride b: i32 = a;",
            "2:19: declaration refers to itself through a cycle",
            "a",
        ),
        (
            "alias A = B;\nalias B = A;",
            "2:11: declaration refers to itself through a cycle",
            "A",
        ),
        (
            "struct S {\n    s: S,\n}",
            "2:8: declaration refers to itself through a cycle",
            "S",
        ),
        (
            "struct S {\n    t: array<T, 2>,\n}\nstruct T {\n    s: S,\n}",
            "5:8: declaration refers to itself through a cycle",
            "S",
        ),
    ]);
    assert_accepted(&[
        "const a = b;\nconst b = c;\nconst c = 1;",
        "const d = b + c;\nconst b = a;\nconst c = a;\nconst a = 1;",
        "alias A = B;\nalias B = S;\nstruct S {\n    a: i32,\n}",
    ]);
}

// ART-177
#[test]
fn function_recursion_is_rejected() {
    assert_rejected(&[
        (
            "fn f() {\n    f();\n}",
            "2:5: function recursion is not allowed",
            "f",
        ),
        (
            "fn f() {\n    g();\n}\nfn g() {\n    f();\n}",
            "5:5: function recursion is not allowed",
            "f",
        ),
        (
            "fn f() -> i32 {\n    return g();\n}\nfn g() -> i32 {\n    return h();\n}\nfn h() -> i32 {\n    return g();\n}",
            "8:12: function recursion is not allowed",
            "g",
        ),
    ]);
    assert_accepted(&["fn f() {\n    g();\n    h();\n}\nfn g() {\n    h();\n}\nfn h() {}"]);
}

// ART-177
#[test]
fn duplicate_and_misused_names_are_rejected() {
    assert_rejected(&[
        (
            "const a = 1;\nfn a() {}",
            "2:4: module-scope name is already declared",
            "a",
        ),
        (
            "fn f(a: i32) {\n    let a = 1;\n}",
            "2:9: name is already declared in this scope",
            "a",
        ),
        (
            "struct S {\n    a: i32,\n    a: f32,\n}",
            "3:5: struct member name is already declared",
            "a",
        ),
        (
            "const a = 1;\nvar<private> v: a;",
            "2:17: name does not denote a type",
            "a",
        ),
        (
            "const a = 1;\nfn f() {\n    a();\n}",
            "3:5: name cannot be called",
            "a",
        ),
    ]);
    assert_accepted(&[
        "const a = 1;\nfn f(b: i32) {\n    let a = b;\n    {\n        let a = 2;\n    }\n}",
    ]);
}

/// 最初の宣言に、直前の番号を参照する宣言を `links` 本続ける。`backward` は参照元を先に並べる。
fn chain(links: u32, backward: bool, first: &str, next: fn(u32) -> String) -> String {
    let mut lines = vec![first.to_owned()];
    lines.extend((1..=links).map(next));
    if backward {
        lines.reverse();
    }
    let mut source = String::new();
    for line in lines {
        writeln!(source, "{line}").expect("write");
    }
    source
}

/// 連鎖の種類: 最初の宣言、番号 n の宣言、参照先が先のときの `reason`、参照元が先のときの `reason`。
type ChainKind = (&'static str, fn(u32) -> String, &'static str, &'static str);

// ART-177
#[test]
fn reference_chains_are_limited_to_128_links() {
    let kinds: [ChainKind; 5] = [
        (
            "const n000 = 1;",
            |n| format!("const n{n:03} = n{:03};", n - 1),
            "130:14: declaration reference chain is too deep",
            "129:14: declaration reference chain is too deep",
        ),
        (
            "override n000: i32 = 1;",
            |n| format!("override n{n:03}: i32 = n{:03};", n - 1),
            "130:22: declaration reference chain is too deep",
            "129:22: declaration reference chain is too deep",
        ),
        (
            "alias n000 = i32;",
            |n| format!("alias n{n:03} = n{:03};", n - 1),
            "130:14: declaration reference chain is too deep",
            "129:14: declaration reference chain is too deep",
        ),
        (
            "struct n000 { a: i32 }",
            |n| format!("struct n{n:03} {{ a: n{:03} }}", n - 1),
            "130:18: declaration reference chain is too deep",
            "129:18: declaration reference chain is too deep",
        ),
        (
            "fn n000() {}",
            |n| format!("fn n{n:03}() {{ n{:03}(); }}", n - 1),
            "130:13: declaration reference chain is too deep",
            "129:13: declaration reference chain is too deep",
        ),
    ];
    for (first, next, forward, backward) in kinds {
        assert_accepted(&[
            &chain(128, false, first, next),
            &chain(128, true, first, next),
        ]);
        assert_rejected(&[
            (&chain(129, false, first, next), forward, "n128"),
            (&chain(129, true, first, next), backward, "n000"),
        ]);
    }
}
