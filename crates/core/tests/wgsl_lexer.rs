//! WGSL の字句解析 `wgsl::lexer::tokenize` を外の crate から入力ごとに確かめる統合テスト（TASK-1617）。
//!
//! feature `wgsl` が要る。機材は要らない。

use fandhe_silicon_core::compile_diagnostic::DiagnosticSeverity;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::wgsl::error::SyntaxError;
use fandhe_silicon_core::wgsl::lexer::{NumberKind, Symbol, Token, TokenKind, tokenize};
use fandhe_silicon_core::wgsl::parse_source;
use fandhe_silicon_core::wgsl::span::{Span, line_column_of_offset};

fn toks(src: &str) -> Vec<Token> {
    tokenize(src).expect("tokenize should succeed")
}

fn all(src: &str) -> Vec<TokenKind> {
    toks(src).iter().map(|t| t.kind).collect()
}

fn sig(src: &str) -> Vec<(TokenKind, u32, u32)> {
    toks(src)
        .iter()
        .filter(|t| !t.is_trivia())
        .map(|t| (t.kind, t.span.offset, t.span.length))
        .collect()
}

fn err(src: &str) -> SyntaxError {
    tokenize(src).expect_err("tokenize should fail")
}

type Loc = (u32, u32, u32, u32);

fn loc(src: &str) -> Loc {
    let l = err(src)
        .to_diagnostic(src)
        .location
        .expect("location should exist");
    (l.line, l.column, l.offset, l.length)
}

fn tiles(src: &str, tokens: &[Token]) {
    let mut next = 0u32;
    let mut joined = String::new();
    for t in tokens {
        assert_eq!(t.span.offset, next, "gap before {t:?}");
        next = t.span.end().expect("end");
        joined.push_str(t.text(src).expect("text"));
    }
    assert_eq!(usize::try_from(next).unwrap(), src.len());
    assert_eq!(joined, src);
}

const INT: TokenKind = TokenKind::Number(NumberKind::AbstractInt);
const FLT: TokenKind = TokenKind::Number(NumberKind::AbstractFloat);

fn sym(s: Symbol) -> TokenKind {
    TokenKind::Symbol(s)
}

fn num_kind(src: &str) -> (NumberKind, u32) {
    let v = toks(src);
    assert_eq!(v.len(), 1, "{src}");
    match v[0].kind {
        TokenKind::Number(k) => (k, v[0].span.length),
        ref other => panic!("{src}: {other:?}"),
    }
}

// TASK-1617（ART-177）: 空白 11 文字と空白でない文字の扱い
#[test]
fn blankspace_characters() {
    for c in [
        '\u{20}', '\u{9}', '\u{A}', '\u{B}', '\u{C}', '\u{D}', '\u{85}', '\u{200E}', '\u{200F}',
        '\u{2028}', '\u{2029}',
    ] {
        let s = c.to_string();
        let v = toks(&s);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].kind, TokenKind::Blankspace);
        assert_eq!(
            v[0].span,
            Span::new(0, u32::try_from(c.len_utf8()).unwrap())
        );
    }
    let mixed = " \t\r\n\u{2028}";
    assert_eq!(all(mixed), vec![TokenKind::Blankspace]);
    let cases: &[(&str, u32, u32)] = &[
        ("a\u{A0}", 1, 2),
        ("a\u{3000}", 1, 3),
        ("a\u{2003}", 1, 3),
        ("\u{FEFF}", 0, 3),
        ("a\u{200B}b", 1, 3),
    ];
    for &(src, off, len) in cases {
        let e = err(src);
        assert_eq!(e.message(), "unexpected character", "{src:?}");
        assert_eq!(e.span(), Span::new(off, len), "{src:?}");
    }
    assert_eq!(sig("\u{85}x"), vec![(TokenKind::Identifier, 2, 1)]);
}

// TASK-1617（ART-177）: 行コメントは改行の手前までで閉じる
#[test]
fn line_comments() {
    for nl in [
        '\n', '\u{B}', '\u{C}', '\r', '\u{85}', '\u{2028}', '\u{2029}',
    ] {
        let src = format!("//x{nl}y");
        assert_eq!(
            all(&src),
            vec![
                TokenKind::LineComment,
                TokenKind::Blankspace,
                TokenKind::Identifier
            ],
            "{nl:?}"
        );
        assert_eq!(toks(&src)[0].span, Span::new(0, 3));
    }
    assert_eq!(all("//"), vec![TokenKind::LineComment]);
    assert_eq!(sig("// /* \nx"), vec![(TokenKind::Identifier, 7, 1)]);
    assert_eq!(all("// 末尾"), vec![TokenKind::LineComment]);
}

// TASK-1617（ART-177）: ブロックコメントは入れ子を数える
#[test]
fn block_comments_nest() {
    for src in ["/**/", "/* a /* b */ c */", "/*/ */", "/* // \n */"] {
        assert_eq!(all(src), vec![TokenKind::BlockComment], "{src:?}");
        assert_eq!(
            toks(src)[0].span,
            Span::new(0, u32::try_from(src.len()).unwrap())
        );
    }
    assert_eq!(sig("/* // \n */x"), vec![(TokenKind::Identifier, 10, 1)]);
    assert_eq!(
        sig("a/**/b"),
        vec![(TokenKind::Identifier, 0, 1), (TokenKind::Identifier, 5, 1)]
    );
    assert_eq!(
        all("a/**/b"),
        vec![
            TokenKind::Identifier,
            TokenKind::BlockComment,
            TokenKind::Identifier
        ]
    );
    assert_eq!(
        sig("*/"),
        vec![(sym(Symbol::Star), 0, 1), (sym(Symbol::ForwardSlash), 1, 1)]
    );
    let deep = format!("{}{}", "/*".repeat(50_000), "*/".repeat(50_000));
    assert_eq!(all(&deep), vec![TokenKind::BlockComment]);
}

// TASK-1617（ART-177）: 閉じないブロックコメントは先頭の 2 バイトを指す
#[test]
fn unterminated_block_comment() {
    let cases: &[(&str, Loc)] = &[
        ("/*", (1, 1, 0, 2)),
        ("x /* a /* b */", (1, 3, 2, 2)),
        ("a\n  /* \u{1F642}", (2, 3, 4, 2)),
    ];
    for &(src, expected) in cases {
        assert_eq!(err(src).message(), "unterminated block comment", "{src:?}");
        assert_eq!(loc(src), expected, "{src:?}");
    }
    for src in ["/* a", "/*/"] {
        assert_eq!(err(src).message(), "unterminated block comment", "{src:?}");
        assert_eq!(err(src).span(), Span::new(0, 2), "{src:?}");
    }
}

// TASK-1617（ART-177）: 識別子・キーワードの綴り・Unicode・下線
#[test]
fn identifiers() {
    for src in [
        "abc", "_x", "x1", "A_b", "_1", "_x__", "fn", "var", "let", "struct", "enable", "requires",
        "true", "array",
    ] {
        assert_eq!(all(src), vec![TokenKind::Identifier], "{src}");
        assert_eq!(toks(src)[0].span.length, u32::try_from(src.len()).unwrap());
    }
    assert_eq!(sig("_x__"), vec![(TokenKind::Identifier, 0, 4)]);
    assert_eq!(all("_"), vec![sym(Symbol::Underscore)]);
    assert_eq!(
        sig("_ _"),
        vec![
            (sym(Symbol::Underscore), 0, 1),
            (sym(Symbol::Underscore), 2, 1)
        ]
    );
    for src in ["変数", "café", "Δx", "cafe\u{301}", "a\u{B7}b"] {
        let v = toks(src);
        assert_eq!(v.len(), 1, "{src:?}");
        assert_eq!(v[0].kind, TokenKind::Identifier);
        assert_eq!(v[0].text(src), Some(src));
    }
    let src = "ab\n変数 c";
    assert_eq!(
        sig(src),
        vec![
            (TokenKind::Identifier, 0, 2),
            (TokenKind::Identifier, 3, 6),
            (TokenKind::Identifier, 10, 1)
        ]
    );
    assert_eq!(toks(src)[2].text(src), Some("変数"));
    assert_eq!(err("a\u{1F642}").message(), "unexpected character");
    assert_eq!(loc("a\u{1F642}"), (1, 2, 1, 4));
    assert_eq!(err("a\u{B2}").message(), "unexpected character");
    assert_eq!(err("a\u{B2}").span(), Span::new(1, 2));
}

// TASK-1617（ART-177）: 下線 2 つで始まる識別子は拒否する
#[test]
fn double_underscore_prefix() {
    for (src, off, len) in [("__", 0, 2), ("__x", 0, 3), ("a __b", 2, 3)] {
        let e = err(src);
        assert_eq!(
            e.message(),
            "identifier must not start with two underscores"
        );
        assert_eq!(e.span(), Span::new(off, len), "{src}");
    }
}

// TASK-1617（ART-177）: 整数のリテラルの種類
#[test]
fn integer_literals() {
    let cases: &[(&str, NumberKind, u32)] = &[
        ("0", NumberKind::AbstractInt, 1),
        ("123", NumberKind::AbstractInt, 3),
        ("99999999999999999999", NumberKind::AbstractInt, 20),
        ("0x0", NumberKind::AbstractInt, 3),
        ("0x1F", NumberKind::AbstractInt, 4),
        ("0XaB", NumberKind::AbstractInt, 4),
        ("0i", NumberKind::I32, 2),
        ("12i", NumberKind::I32, 3),
        ("0x1i", NumberKind::I32, 4),
        ("0x1fi", NumberKind::I32, 5),
        ("0u", NumberKind::U32, 2),
        ("4294967295u", NumberKind::U32, 11),
        ("0xFu", NumberKind::U32, 4),
        ("0xFFFFFFFFu", NumberKind::U32, 11),
    ];
    for &(src, k, len) in cases {
        assert_eq!(num_kind(src), (k, len), "{src}");
    }
}

// TASK-1617（ART-177）: 浮動小数点のリテラルの種類
#[test]
fn float_literals() {
    let f32s = [
        "0f", "12f", "1.0f", "1.f", "1.5f", "1E+3f", "1e5f", "0x.8p3f",
    ];
    let f16s = [
        "0h", "1h", "01h", "0.0h", ".5h", "1.5e-3h", "1e5h", "0x1.p-2h", "0x1P+4h",
    ];
    let abs = [
        "1.", "1.5", ".5", "1e3", "1e-0", "01.5", "0x1.8p3", "0x1p4", "0x1.8", "0x1.8f",
    ];
    for src in f32s {
        assert_eq!(
            num_kind(src),
            (NumberKind::F32, u32::try_from(src.len()).unwrap()),
            "{src}"
        );
    }
    for src in f16s {
        assert_eq!(
            num_kind(src),
            (NumberKind::F16, u32::try_from(src.len()).unwrap()),
            "{src}"
        );
    }
    for src in abs {
        assert_eq!(
            num_kind(src),
            (NumberKind::AbstractFloat, u32::try_from(src.len()).unwrap()),
            "{src}"
        );
    }
    assert_eq!(num_kind("0x1.8f"), (NumberKind::AbstractFloat, 6));
}

// TASK-1617（ART-177）: 不正な数値は塊の全体を指す
#[test]
fn invalid_numeric_literals() {
    for src in [
        "01", "00", "0x", "1e", "1e+", "0x1p", "1.0u", "1.0i", "1e3u", "0x1h", "0x1p1u", "0xp1",
        "0x_1", "1_0", "1_000", "2x", "1a", "1.2.3", "1..2", "1.x", "0x.", "0xg", "1é",
    ] {
        let e = err(src);
        assert_eq!(e.message(), "invalid numeric literal", "{src}");
        assert_eq!(
            e.span(),
            Span::new(0, u32::try_from(src.len()).unwrap()),
            "{src}"
        );
    }
    assert_eq!(loc("let a = 01;"), (1, 9, 8, 2));
    assert_eq!(loc("x\n 1e+ y"), (2, 2, 3, 3));
}

// TASK-1617（ART-177）: 数値と記号が隣り合う切り方
#[test]
fn numbers_next_to_symbols() {
    assert_eq!(
        sig("1-2"),
        vec![(INT, 0, 1), (sym(Symbol::Minus), 1, 1), (INT, 2, 1)]
    );
    assert_eq!(sig("1e-2"), vec![(FLT, 0, 4)]);
    assert_eq!(sig("-1"), vec![(sym(Symbol::Minus), 0, 1), (INT, 1, 1)]);
    assert_eq!(
        sig("arr[0]"),
        vec![
            (TokenKind::Identifier, 0, 3),
            (sym(Symbol::BracketLeft), 3, 1),
            (INT, 4, 1),
            (sym(Symbol::BracketRight), 5, 1)
        ]
    );
    assert_eq!(
        sig("f32(1)"),
        vec![
            (TokenKind::Identifier, 0, 3),
            (sym(Symbol::ParenLeft), 3, 1),
            (INT, 4, 1),
            (sym(Symbol::ParenRight), 5, 1)
        ]
    );
    let id = TokenKind::Identifier;
    let dot = sym(Symbol::Period);
    let kinds: Vec<TokenKind> = sig("a.b.c").iter().map(|t| t.0).collect();
    assert_eq!(kinds, vec![id, dot, id, dot, id]);
    assert_eq!(sig("v.xyzw"), vec![(id, 0, 1), (dot, 1, 1), (id, 2, 4)]);
    assert_eq!(sig("0x1e+5").len(), 3);
}

// TASK-1617（ART-177）: 記号は最長一致で切る
#[test]
fn symbols_longest_match() {
    let cases: &[(&str, Symbol)] = &[
        ("&", Symbol::And),
        ("&&", Symbol::AndAnd),
        ("->", Symbol::Arrow),
        ("@", Symbol::At),
        ("/", Symbol::ForwardSlash),
        ("!", Symbol::Bang),
        ("[", Symbol::BracketLeft),
        ("]", Symbol::BracketRight),
        ("{", Symbol::BraceLeft),
        ("}", Symbol::BraceRight),
        (":", Symbol::Colon),
        (",", Symbol::Comma),
        ("=", Symbol::Equal),
        ("==", Symbol::EqualEqual),
        ("!=", Symbol::NotEqual),
        (">", Symbol::GreaterThan),
        (">=", Symbol::GreaterThanEqual),
        (">>", Symbol::ShiftRight),
        ("<", Symbol::LessThan),
        ("<=", Symbol::LessThanEqual),
        ("<<", Symbol::ShiftLeft),
        ("%", Symbol::Modulo),
        ("-", Symbol::Minus),
        ("--", Symbol::MinusMinus),
        (".", Symbol::Period),
        ("+", Symbol::Plus),
        ("++", Symbol::PlusPlus),
        ("|", Symbol::Or),
        ("||", Symbol::OrOr),
        ("(", Symbol::ParenLeft),
        (")", Symbol::ParenRight),
        (";", Symbol::Semicolon),
        ("*", Symbol::Star),
        ("~", Symbol::Tilde),
        ("^", Symbol::Xor),
        ("_", Symbol::Underscore),
        ("+=", Symbol::PlusEqual),
        ("-=", Symbol::MinusEqual),
        ("*=", Symbol::TimesEqual),
        ("/=", Symbol::DivisionEqual),
        ("%=", Symbol::ModuloEqual),
        ("&=", Symbol::AndEqual),
        ("|=", Symbol::OrEqual),
        ("^=", Symbol::XorEqual),
        (">>=", Symbol::ShiftRightAssign),
        ("<<=", Symbol::ShiftLeftAssign),
    ];
    for &(src, s) in cases {
        assert_eq!(all(src), vec![sym(s)], "{src}");
    }
    let id = TokenKind::Identifier;
    assert_eq!(
        sig("a---b"),
        vec![
            (id, 0, 1),
            (sym(Symbol::MinusMinus), 1, 2),
            (sym(Symbol::Minus), 3, 1),
            (id, 4, 1)
        ]
    );
    assert_eq!(
        sig("a+++b"),
        vec![
            (id, 0, 1),
            (sym(Symbol::PlusPlus), 1, 2),
            (sym(Symbol::Plus), 3, 1),
            (id, 4, 1)
        ]
    );
    assert_eq!(
        sig("a!==b"),
        vec![
            (id, 0, 1),
            (sym(Symbol::NotEqual), 1, 2),
            (sym(Symbol::Equal), 3, 1),
            (id, 4, 1)
        ]
    );
    assert_eq!(
        sig("a=>b"),
        vec![
            (id, 0, 1),
            (sym(Symbol::Equal), 1, 1),
            (sym(Symbol::GreaterThan), 2, 1),
            (id, 3, 1)
        ]
    );
    assert_eq!(
        sig("1 <<< 2"),
        vec![
            (INT, 0, 1),
            (sym(Symbol::ShiftLeft), 2, 2),
            (sym(Symbol::LessThan), 4, 1),
            (INT, 6, 1)
        ]
    );
    assert_eq!(
        sig("x>>=1"),
        vec![
            (id, 0, 1),
            (sym(Symbol::ShiftRightAssign), 1, 3),
            (INT, 4, 1)
        ]
    );
    assert_eq!(
        sig("x<<=1"),
        vec![
            (id, 0, 1),
            (sym(Symbol::ShiftLeftAssign), 1, 3),
            (INT, 4, 1)
        ]
    );
    assert_eq!(sig("@compute"), vec![(sym(Symbol::At), 0, 1), (id, 1, 7)]);
    assert_eq!(
        sig("a->b"),
        vec![(id, 0, 1), (sym(Symbol::Arrow), 1, 2), (id, 3, 1)]
    );
}

// TASK-1617（ART-177）: 字句の規則にない文字は 1 文字を指して拒否する
#[test]
fn unexpected_characters() {
    for src in ["#", "`", "'", "\"s\"", "\\", "?", "$"] {
        assert_eq!(err(src).message(), "unexpected character", "{src}");
        assert_eq!(loc(src), (1, 1, 0, 1), "{src}");
    }
}

fn template_marks(src: &str) -> Vec<(char, u32)> {
    sig(src)
        .iter()
        .filter_map(|&(k, off, _)| match k {
            TokenKind::Symbol(Symbol::TemplateArgsStart) => Some(('[', off)),
            TokenKind::Symbol(Symbol::TemplateArgsEnd) => Some((']', off)),
            _ => None,
        })
        .collect()
}

// TASK-1617（ART-177）: テンプレート引数の開始・終了の印
#[test]
fn template_argument_marks() {
    assert_eq!(
        template_marks("ptr<function, i32>"),
        vec![('[', 3), (']', 17)]
    );
    assert_eq!(template_marks("array<i32, 4>"), vec![('[', 5), (']', 12)]);
    assert_eq!(template_marks("f<T>(x)"), vec![('[', 1), (']', 3)]);
    assert_eq!(template_marks("a < b > (c)"), vec![('[', 2), (']', 6)]);

    let nested = sig("array<vec4<f32>>");
    let ends: Vec<_> = nested
        .iter()
        .filter(|t| t.0 == sym(Symbol::TemplateArgsEnd))
        .collect();
    assert_eq!(ends.len(), 2);
    assert!(ends.iter().all(|t| t.2 == 1));
    assert_eq!(template_marks("array<vec4<f32>>").len(), 4);

    assert_eq!(template_marks("var<storage, read_write>").len(), 2);
    assert_eq!(template_marks("vec4 /*c*/ <f32>").len(), 2);
    let v = sig("a<b>=c");
    assert_eq!(template_marks("a<b>=c").len(), 2);
    assert_eq!(v[3].0, sym(Symbol::TemplateArgsEnd));
    assert_eq!(v[4].0, sym(Symbol::Equal));

    for src in [
        "a < b || c > d",
        "a << b",
        "a <= b",
        "1 < 2 > 3",
        "a[b<c]>d",
    ] {
        assert_eq!(template_marks(src), vec![], "{src}");
    }
    assert!(sig("a << b").iter().any(|t| t.0 == sym(Symbol::ShiftLeft)));
    assert!(
        sig("a <= b")
            .iter()
            .any(|t| t.0 == sym(Symbol::LessThanEqual))
    );
    assert!(
        sig("a < b || c > d")
            .iter()
            .any(|t| t.0 == sym(Symbol::LessThan))
    );
    assert!(
        sig("a < b || c > d")
            .iter()
            .any(|t| t.0 == sym(Symbol::GreaterThan))
    );
}

// TASK-1617（ART-177）: 字句は先頭から終わりまで隙間なく並ぶ
#[test]
fn tokens_tile_source() {
    let src = "// 説明 \u{1F642}\n@compute @workgroup_size(8)\nfn 主(a: array<vec4<f32>, 4>) -> f32 {\r\n  /* x /* y */ */ return 1.5e3f + 0x1p4;\n}\n";
    tiles(src, &toks(src));
    assert!(toks(src).len() > 30);
}

// TASK-1617（ART-177）: 誤りと字句の位置は UTF-8 のバイトで数える
#[test]
fn positions_multiline_wide_and_emoji() {
    assert_eq!(loc("// \u{1F642}\n/* \u{1F642} */ $"), (2, 12, 19, 1));
    assert_eq!(loc("a\r\n$"), (2, 1, 3, 1));
    assert_eq!(loc("a\r$"), (1, 3, 2, 1));
    assert_eq!(loc("// x\u{2028}$"), (1, 8, 7, 1));
    let e = err("a\r\n$");
    let d = e.to_diagnostic("a\r\n$");
    assert_eq!(d.severity, DiagnosticSeverity::Error);
    assert_eq!(d.message, e.message());

    let src = "ab\n変数 c";
    let t = toks(src);
    let c = t.last().unwrap();
    let l = c.span.location(src).unwrap();
    assert_eq!((l.line, l.column, l.offset, l.length), (2, 8, 10, 1));
    assert_eq!(line_column_of_offset(src, 10), Some((2, 8)));
    assert_eq!(line_column_of_offset(src, 4), None);
}

// TASK-1617（ART-177）: 字句の誤りは入口の関数をそのまま通る
#[test]
fn lexical_errors_through_parse_source() {
    let cases: &[(&str, Loc, &str)] = &[
        (
            "fn f() { let a = 01; }",
            (1, 18, 17, 2),
            "1:18: invalid numeric literal",
        ),
        ("/*", (1, 1, 0, 2), "1:1: unterminated block comment"),
        (
            "__x",
            (1, 1, 0, 3),
            "1:1: identifier must not start with two underscores",
        ),
        (
            "fn f() {}\n// ok\n  @ $",
            (3, 5, 20, 1),
            "3:5: unexpected character",
        ),
    ];
    for &(src, expected, reason) in cases {
        let f = parse_source(src).expect_err(src);
        assert_eq!(f.diagnostics().len(), 1, "{src}");
        let d = &f.diagnostics()[0];
        let l = d.location.expect("location");
        assert_eq!((l.line, l.column, l.offset, l.length), expected, "{src}");
        assert_eq!(d.message, err(src).message(), "{src}");
        assert_eq!(loc(src), expected, "{src}");
        match f.to_contract_error() {
            ContractError::ArtifactRejected { kind, reason: r } => {
                assert_eq!(kind, "wgsl");
                assert_eq!(r, reason);
            }
            other => panic!("{src}: {other:?}"),
        }
    }
}
