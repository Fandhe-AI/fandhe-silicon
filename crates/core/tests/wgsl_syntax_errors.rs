//! WGSL の構文の誤りを外の crate から入力ごとに確かめる統合テスト（TASK-1617）。
//!
//! 診断・`Err`・文言・位置・入力の断片が出ないこと・入れ子の上限を確かめる。feature `wgsl` が要る。

use fandhe_silicon_core::compile_diagnostic::{DiagnosticSeverity, offset_of_line_column};
use fandhe_silicon_core::error::{ContractError, FailureClass};
use fandhe_silicon_core::wgsl::parser::MAX_NESTING_DEPTH;
use fandhe_silicon_core::wgsl::span::Span;
use fandhe_silicon_core::wgsl::{REJECTION_KIND, SyntaxFailure, artifact_rejected, parse_source};

/// 誤りの組: 文言・行・列・offset・長さ。
type Found = (&'static str, u32, u32, u32, u32);

fn failure(src: &str) -> SyntaxFailure {
    match parse_source(src) {
        Err(f) => f,
        Ok(_) => panic!("expected a syntax error: {src:?}"),
    }
}

/// 構文の誤りの共通の不変条件を照らし、文言と位置の組を返す。
fn check(src: &str) -> Found {
    let f = failure(src);
    assert_eq!(f.diagnostics().len(), 1);
    let d = &f.diagnostics()[0];
    assert_eq!(d.severity, DiagnosticSeverity::Error);
    let loc = d.location.expect("location");
    let message = f.error().message();
    assert_eq!(d.message, message);
    assert!(message.len() <= 128);
    assert_eq!(
        offset_of_line_column(src, loc.line, loc.column),
        Some(loc.offset)
    );
    let end = u64::from(loc.offset) + u64::from(loc.length);
    assert!(end <= src.len() as u64);
    assert_eq!(f.error().span(), Span::new(loc.offset, loc.length));
    let reason = format!("{}:{}: {message}", loc.line, loc.column);
    match f.to_contract_error() {
        ContractError::ArtifactRejected { kind, reason: r } => {
            assert_eq!(kind, REJECTION_KIND);
            assert_eq!(kind, "wgsl");
            assert_eq!(r, reason);
        }
        _ => panic!("expected ArtifactRejected"),
    }
    let ce = f.to_contract_error();
    assert_eq!(ce, artifact_rejected(d));
    assert_eq!(ce.failure_class(), FailureClass::Initialization);
    assert_eq!(
        ce.to_string(),
        format!("artifact rejected (wgsl): {reason}")
    );
    assert_eq!(f.to_string(), format!("wgsl syntax error: {message}"));
    (message, loc.line, loc.column, loc.offset, loc.length)
}

/// 表の行: (入力, 文言, offset, 長さ)。
type Row = (&'static str, &'static str, u32, u32);

/// 表を照らす。食い違いは全部まとめて失敗にする。
fn run_table(rows: &[Row]) {
    let mut bad = Vec::new();
    for &(src, msg, off, len) in rows {
        let (m, _, _, o, l) = check(src);
        if (m, o, l) != (msg, off, len) {
            bad.push(format!(
                "{src:?}: got {:?}, want {:?}",
                (m, o, l),
                (msg, off, len)
            ));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

fn lexical_rows() -> Vec<Row> {
    vec![
        ("const a = 1 # 2;", "unexpected character", 12, 1),
        ("const a = 1; /* open", "unterminated block comment", 13, 2),
        (
            "const a = 1; /* a /* b */ c",
            "unterminated block comment",
            13,
            2,
        ),
        ("const a = 0x;", "invalid numeric literal", 10, 2),
        ("const a = 1.5e;", "invalid numeric literal", 10, 4),
        (
            "const __a = 1;",
            "identifier must not start with two underscores",
            6,
            3,
        ),
        (
            "const a = __b;",
            "identifier must not start with two underscores",
            10,
            3,
        ),
    ]
}

fn declaration_rows() -> Vec<Row> {
    vec![
        ("diagnostic(error foo);", "expected ','", 17, 3),
        (
            "const a = 1; enable f16;",
            "directive after declaration",
            13,
            6,
        ),
        (
            "const a = 1; requires x;",
            "directive after declaration",
            13,
            8,
        ),
        ("fn f() {} 5", "expected declaration", 10, 1),
        ("}", "expected declaration", 0, 1),
        ("@size(4)", "unexpected end of source", 8, 0),
        ("fn f(a) {}", "expected ':'", 6, 1),
        ("fn f(a: i32 b: i32) {}", "expected ')'", 12, 1),
        ("fn f( {}", "expected identifier", 6, 1),
        ("fn f {}", "expected '('", 5, 1),
        ("fn f() -> {}", "expected type", 10, 1),
        ("const a: = 1;", "expected type", 9, 1),
        ("const = 1;", "expected identifier", 6, 1),
        ("const a 1;", "expected '='", 8, 1),
        ("const a = 1", "expected ';'", 11, 0),
        ("const a = 1 const b = 2;", "expected ';'", 12, 5),
        ("struct S { a: i32 b: i32 }", "expected '}'", 18, 1),
        ("struct S { a: i32,", "expected identifier", 18, 0),
        ("struct S a: i32 }", "expected '{'", 9, 1),
        ("var<private x: i32;", "expected identifier", 3, 1),
        ("alias A i32;", "expected '='", 8, 3),
        ("fn f() {", "unexpected end of source", 8, 0),
        ("fn f(", "expected identifier", 5, 0),
    ]
}

fn expression_rows() -> Vec<Row> {
    vec![
        ("const x = 1 +;", "expected expression", 13, 1),
        ("const x = a[;", "expected expression", 12, 1),
        ("const x = a[1;", "expected ']'", 13, 1),
        ("const x = a[1", "expected ']'", 13, 0),
        ("const x = a.", "expected identifier", 12, 0),
        ("const x = -", "expected expression", 11, 0),
        ("const x = (", "expected expression", 11, 0),
        ("const x = (1;", "expected ')'", 12, 1),
        ("const x = f(1 2);", "expected ')'", 14, 1),
        ("const x = vec2<f32>(1;", "expected ')'", 21, 1),
    ]
}

fn statement_rows() -> Vec<Row> {
    vec![
        ("fn f() { return 1 }", "expected ';'", 18, 1),
        ("fn f() { else {} }", "unexpected token", 9, 4),
        ("fn f() { case 1: {} }", "unexpected token", 9, 4),
        ("fn f() { continuing {} }", "unexpected token", 9, 10),
        (
            "fn f() { @a return; }",
            "attributes are not allowed here",
            12,
            6,
        ),
        ("fn f() { ; ] }", "expected statement", 11, 1),
        ("fn f() { a }", "expected assignment operator", 11, 1),
        ("fn f() { _ += 1; }", "expected '='", 11, 2),
        ("fn f() { a<b>; }", "expected '('", 13, 1),
        (
            "fn f() { switch a { } }",
            "expected 'case' or 'default'",
            20,
            1,
        ),
        (
            "fn f() { loop { continuing {} a(); } }",
            "expected '}'",
            30,
            1,
        ),
        ("fn f() { break if a; }", "expected ';'", 15, 2),
        (
            "fn f() { for (a b) { } }",
            "expected assignment operator",
            16,
            1,
        ),
        ("fn f() { for (;;a=1;) { } }", "expected ')'", 19, 1),
        (
            "fn f() { for (;; let a = 1) { } }",
            "expected statement",
            17,
            3,
        ),
        ("fn f() { let a; }", "expected '='", 14, 1),
        ("fn f() { let a = ; }", "expected expression", 17, 1),
    ]
}

// TASK-1617（ART-177）: 字句の誤り
#[test]
fn lexical_errors() {
    run_table(&lexical_rows());
}

// TASK-1617（ART-177）: 指示と宣言の誤り
#[test]
fn directive_and_declaration_errors() {
    run_table(&declaration_rows());
}

// TASK-1617（ART-177）: 式の誤り
#[test]
fn expression_errors() {
    run_table(&expression_rows());
}

// TASK-1617（ART-177）: 文の誤り
#[test]
fn statement_errors() {
    run_table(&statement_rows());
}

// TASK-1617（ART-177）: 表が届く文言を全部使う（`expected '<'` と `source too large` は入口から届かない）
#[test]
fn table_covers_every_reachable_message() {
    let used: std::collections::BTreeSet<&str> = [
        lexical_rows(),
        declaration_rows(),
        expression_rows(),
        statement_rows(),
    ]
    .concat()
    .iter()
    .map(|r| r.1)
    .chain(["nesting too deep"]) // 入れ子の試験が確かめる
    .collect();
    let want: std::collections::BTreeSet<&str> = [
        "attributes are not allowed here",
        "directive after declaration",
        "expected '('",
        "expected ')'",
        "expected ','",
        "expected ':'",
        "expected ';'",
        "expected '='",
        "expected ']'",
        "expected 'case' or 'default'",
        "expected '{'",
        "expected '}'",
        "expected assignment operator",
        "expected declaration",
        "expected expression",
        "expected identifier",
        "expected statement",
        "expected type",
        "identifier must not start with two underscores",
        "invalid numeric literal",
        "nesting too deep",
        "unexpected character",
        "unexpected end of source",
        "unexpected token",
        "unterminated block comment",
    ]
    .into_iter()
    .collect();
    let missing: Vec<_> = want.difference(&used).collect();
    let extra: Vec<_> = used.difference(&want).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "missing {missing:?} extra {extra:?}"
    );
}

// TASK-1617（ART-177）: 2 行目以降と多バイトの文字の後の位置（列・offset はバイトで数え、行は `\n` だけで分ける）
#[test]
fn positions_after_multibyte_and_line_breaks() {
    let rows: [(&str, Found); 6] = [
        (
            "const a = 1;\r\nconst b = ;",
            ("expected expression", 2, 11, 24, 1),
        ),
        (
            "// あい\nconst b = ;",
            ("expected expression", 2, 11, 20, 1),
        ),
        (
            "/* \u{1F600} */\nconst a = ;",
            ("expected expression", 2, 11, 21, 1),
        ),
        ("const あい = ;", ("expected expression", 1, 16, 15, 1)),
        ("\n\n\nconst a = 1 const", ("expected ';'", 4, 13, 15, 5)),
        (
            "const a = \u{1F600};",
            ("unexpected character", 1, 11, 10, 4),
        ),
    ];
    for (src, want) in rows {
        assert_eq!(check(src), want, "{src:?}");
    }
}

// TASK-1617（ART-177）: ソースの終わりでの誤りは offset がソースの長さで、長さは 0
#[test]
fn errors_at_end_of_source() {
    let bases = [
        ("fn f() {", "unexpected end of source"),
        ("const a = 1", "expected ';'"),
        ("fn f() { let a = ", "expected expression"),
        ("struct S {", "expected identifier"),
    ];
    for (base, msg) in bases {
        for tail in [
            "", " ", "\n", "\n\n  ", " // c", "\n// c\n", " /* c */", "\r\n",
        ] {
            let src = format!("{base}{tail}");
            let (m, line, column, offset, length) = check(&src);
            assert_eq!((m, length), (msg, 0), "{src:?}");
            assert_eq!(offset as usize, src.len(), "{src:?}");
            let newlines = src.matches('\n').count() as u32;
            let last = src.rfind('\n').map_or(0, |i| i + 1);
            assert_eq!(
                (line, column),
                (newlines + 1, (src.len() - last) as u32 + 1),
                "{src:?}"
            );
        }
    }
}

const MARK_IDENT: &str = "zqxmarkerident";
const MARK_DIGITS: &str = "918273645546372819";

fn assert_no_echo(src: &str) {
    let f = failure(src);
    let ce = f.to_contract_error();
    let texts = [
        f.error().message().to_string(),
        f.diagnostics()[0].message.clone(),
        f.to_string(),
        ce.to_string(),
        format!("{ce:?}"),
        format!("{f:?}"),
    ];
    for t in texts {
        assert!(
            !t.contains("zqxmarker") && !t.contains(MARK_DIGITS),
            "{src:?}: {t}"
        );
    }
}

// TASK-1617（ART-177）: 診断・理由・表示に入力の断片が出ない
#[test]
fn messages_never_echo_input() {
    let m = MARK_IDENT;
    let d = MARK_DIGITS;
    let inputs = [
        format!("const a = 1 {m};"),
        format!("fn {m}() {{}} {m}"),
        format!("const __{m} = 1;"),
        format!("const a = 0{d}z;"),
        format!("const a = 1; /* {m}"),
        format!("fn f() {{ @{m} return; }}"),
        format!("const a = 1; enable {m};"),
        format!("const a = 1 {d} {m}"),
        format!("fn f(a {m}) {{}}"),
        format!("const a = # {m};"),
        format!("diagnostic(error {m});"),
        format!("fn f() {{ {m} }}"),
        format!("const {m} = 0x{d}q;"),
        format!("struct S {{ {m}: {m} {m} }}"),
    ];
    for src in &inputs {
        assert_no_echo(src);
    }
}

fn open_only(open: &str, n: usize) -> (String, u32) {
    let prefix = "const x = ";
    let at = prefix.len() + open.len() * n - 1;
    (format!("{prefix}{}", open.repeat(n + 1)), at as u32)
}

// TASK-1617（ART-177）: 入れ子の上限を超えた開きを 1 文字の範囲で指し、十万段でも診断で返る
#[test]
fn nesting_limit_points_at_the_opening_token() {
    let n = MAX_NESTING_DEPTH;
    for (open, tok_len) in [("(", 1u32), ("f(", 1), ("a[", 1)] {
        let (src, _) = open_only(open, n);
        let (m, _, _, off, len) = check(&src);
        let want = 10 + (open.len() * n) as u32 + (open.len() as u32 - 1);
        assert_eq!((m, off, len), ("nesting too deep", want, tok_len), "{open}");
        let huge = format!("const x = {}", open.repeat(100_000));
        assert_eq!(check(&huge).0, "nesting too deep", "{open}");
    }
    let body = format!("fn f() {}", "{".repeat(n + 1));
    assert_eq!(
        check(&body),
        ("nesting too deep", 1, 8 + n as u32, 7 + n as u32, 1)
    );
    let huge = format!("fn f() {}", "{".repeat(100_000));
    assert_eq!(check(&huge).0, "nesting too deep");
}

// TASK-1617（ART-177）: 閉じのある入れ子も上限の 1 つ上で拒み、上限ちょうどは受理する
#[test]
fn nesting_limit_boundary_with_closers() {
    let n = MAX_NESTING_DEPTH;
    for (open, close, leaf) in [
        ("(", ")", "1"),
        ("f(", ")", "1"),
        ("a[", "]", "1"),
        ("t<", ">", "a"),
    ] {
        let build = |k: usize| format!("const x = {}{leaf}{};", open.repeat(k), close.repeat(k));
        assert!(parse_source(&build(n)).is_ok(), "{open}");
        assert_eq!(check(&build(n + 1)).0, "nesting too deep", "{open}");
        assert_eq!(check(&build(100_000)).0, "nesting too deep", "{open}");
    }
    let braces = |k: usize| format!("fn f() {}{}", "{".repeat(k), "}".repeat(k));
    assert!(parse_source(&braces(n)).is_ok());
    assert_eq!(check(&braces(n + 1)).0, "nesting too deep");
}

struct Lcg(u64);

impl Lcg {
    fn next(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % bound
    }
}

// TASK-1617（ART-177）: 固定の種の断片の並びでパニックせず、拒否は不変条件を満たし断片が出ない
#[test]
fn seeded_fragments_never_panic() {
    let frags = [
        "fn",
        "f",
        "(",
        ")",
        "{",
        "}",
        "[",
        "]",
        "<",
        ">",
        ";",
        ",",
        ":",
        "=",
        "+=",
        "->",
        "@",
        "@size",
        "const",
        "var",
        "let",
        "struct",
        "alias",
        "enable",
        "return",
        "if",
        "else",
        "for",
        "loop",
        "switch",
        "case",
        "default",
        "break",
        "continuing",
        "1",
        "0x",
        "1.5e",
        "0918273645546372819",
        "zqxmarkerident",
        "__zqxmarkerident",
        "/*",
        "*/",
        "//",
        "\n",
        " ",
        "あ",
        "\u{1F600}",
        "#",
        "i32",
        "vec2<f32>",
        "a",
        ".",
        "_",
        "\"",
    ];
    let mut rng = Lcg(0x5eed_1617);
    let (mut ok, mut err) = (0, 0);
    for _ in 0..6000 {
        let n = rng.next(12);
        let src: String = (0..n)
            .map(|_| frags[rng.next(frags.len())])
            .collect::<Vec<_>>()
            .join(if rng.next(2) == 0 { " " } else { "" });
        match parse_source(&src) {
            Ok(_) => ok += 1,
            Err(_) => {
                err += 1;
                check(&src);
                assert_no_echo(&src);
            }
        }
    }
    assert!(ok >= 10 && err >= 1000, "ok={ok} err={err}");
}
