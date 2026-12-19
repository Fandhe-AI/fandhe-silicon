//! WGSL の意味の検査を外の crate から入力ごとに確かめる統合テスト（TASK-1618）。
//!
//! 公開の入口 `check_source`・`check_unit`・`resolve_overrides` だけを使い、診断・`reason`・位置を確かめる。feature `wgsl` が要る。

use std::fmt::Write as _;

use fandhe_silicon_core::compile_diagnostic::{DiagnosticSeverity, offset_of_line_column};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    FunctionConstantValue, PipelineConstant, PipelineConstantKey,
};
use fandhe_silicon_core::wgsl::{check_source, check_unit, parse_source, resolve_overrides};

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

// ART-177
#[test]
fn operand_and_initializer_types_are_checked() {
    assert_rejected(&[
        (
            "const a = 1u + 1i;",
            "1:14: operand types are not accepted by the binary operator",
            "+",
        ),
        // 列は UTF-8 のバイトで数える。
        (
            "/* あ */ const a = 1u + 1i;",
            "1:24: operand types are not accepted by the binary operator",
            "+",
        ),
        (
            "const a = true + false;",
            "1:16: operand types are not accepted by the binary operator",
            "+",
        ),
        (
            "fn f(a: f32, b: i32) {\n    let c = a * b;\n}",
            "2:15: operand types are not accepted by the binary operator",
            "*",
        ),
        (
            "fn f(a: vec2<f32>, b: vec3<f32>) {\n    let c = a + b;\n}",
            "2:15: operand types are not accepted by the binary operator",
            "+",
        ),
        (
            "fn f(a: mat3x2<f32>, b: vec2<f32>) {\n    let c = a * b;\n}",
            "2:15: operand types are not accepted by the binary operator",
            "*",
        ),
        (
            "fn f(a: u32, b: i32) -> bool {\n    return a == b;\n}",
            "2:14: operand types are not accepted by the binary operator",
            "==",
        ),
        (
            "fn f(a: i32) -> bool {\n    return a && true;\n}",
            "2:14: operand types are not accepted by the binary operator",
            "&&",
        ),
        (
            "fn f(a: u32, b: i32) {\n    let c = a << b;\n}",
            "2:15: operand types are not accepted by the binary operator",
            "<<",
        ),
        (
            "fn f(a: u32) {\n    let b = -a;\n}",
            "2:13: operand type is not accepted by the unary operator",
            "-",
        ),
        (
            "fn f(a: i32) {\n    let b = !a;\n}",
            "2:13: operand type is not accepted by the unary operator",
            "!",
        ),
        (
            "const a: f32 = 1u;",
            "1:16: initializer type does not match the declared type",
            "1u",
        ),
        (
            "fn f() {\n    let a: u32 = 1i;\n}",
            "2:18: initializer type does not match the declared type",
            "1i",
        ),
        (
            "fn f() {\n    var a: i32 = 1.5;\n}",
            "2:18: initializer type does not match the declared type",
            "1.5",
        ),
    ]);
    assert_accepted(&[
        "const a = 1u + 1;\nconst b: f32 = 1;",
        "fn f(a: mat3x2<f32>, b: vec3<f32>) -> vec2<f32> {\n    return a * b;\n}",
        "fn f(a: u32, b: bool) -> bool {\n    let c: u32 = a << 2;\n    return c == a && !b;\n}",
    ]);
}

// ART-177
#[test]
fn assignment_targets_are_checked() {
    assert_rejected(&[
        (
            "fn f() {\n    let a = 1;\n    a = 2;\n}",
            "3:5: assignment target is not a reference",
            "a",
        ),
        (
            "fn f(a: i32) {\n    a = 2;\n}",
            "2:5: assignment target is not a reference",
            "a",
        ),
        (
            "const a = 1;\nfn f() {\n    a = 2;\n}",
            "3:5: assignment target is not a reference",
            "a",
        ),
        (
            "fn f() {\n    let a = 1;\n    a += 2;\n}",
            "3:5: assignment target is not a reference",
            "a",
        ),
        (
            "fn f() {\n    let a = 1;\n    a++;\n}",
            "3:5: assignment target is not a reference",
            "a",
        ),
        (
            "fn f(v: vec2<f32>) {\n    v.x = 1.0;\n}",
            "2:5: assignment target is not a reference",
            "v.x",
        ),
        (
            "fn f() {\n    var v = vec2<f32>();\n    v.xy = vec2<f32>();\n}",
            "3:5: assignment target is not a reference",
            "v.xy",
        ),
        (
            "@group(0) @binding(0) var<storage, read> s: array<u32>;\nfn f() {\n    s[0] = 1u;\n}",
            "3:5: assignment target cannot be written",
            "s[0]",
        ),
        (
            "fn f() {\n    var a = 1;\n    a = 1u;\n}",
            "3:9: assigned value does not convert to the target type",
            "1u",
        ),
        (
            "fn f() {\n    var a = 1;\n    a += 1.5;\n}",
            "3:7: operand types are not accepted by the compound assignment",
            "+=",
        ),
    ]);
    assert_accepted(&[
        "fn f() {\n    var a = 1;\n    a = 2;\n    a += 3;\n    a++;\n}",
        "fn f() {\n    var v = vec2<f32>();\n    v.x = 1.0;\n    v[1] = 2;\n}",
    ]);
}

// ART-177
#[test]
fn return_types_are_checked() {
    assert_rejected(&[
        (
            "fn f() -> f32 {\n    return 1u;\n}",
            "2:12: returned value does not convert to the return type",
            "1u",
        ),
        (
            "fn f() -> u32 {\n    return 1.5;\n}",
            "2:12: returned value does not convert to the return type",
            "1.5",
        ),
        (
            "fn f() -> vec2<f32> {\n    return vec3<f32>();\n}",
            "2:12: returned value does not convert to the return type",
            "vec3<f32>()",
        ),
        (
            "fn f() -> f32 {\n    return;\n}",
            "2:5: return needs a value",
            "return;",
        ),
        (
            "fn f() {\n    return 1;\n}",
            "2:12: function does not return a value",
            "1",
        ),
    ]);
    assert_accepted(&[
        "fn f() -> f32 {\n    return 1;\n}",
        "fn f() {\n    return;\n}",
    ]);
}

// ART-177
#[test]
fn call_arguments_are_checked() {
    assert_rejected(&[
        (
            "fn g(a: i32) {}\nfn f() {\n    g();\n}",
            "3:5: wrong number of arguments for function",
            "g()",
        ),
        (
            "fn g(a: i32) {}\nfn f() {\n    g(1, 2);\n}",
            "3:5: wrong number of arguments for function",
            "g(1, 2)",
        ),
        (
            "fn g(a: i32, b: f32) {}\nfn f() {\n    g(1, 2u);\n}",
            "3:10: argument type does not match the parameter",
            "2u",
        ),
        (
            "fn f(a: f32) {\n    let b = max(a);\n}",
            "2:13: wrong number of arguments for builtin function",
            "max(a)",
        ),
        (
            "fn f(a: f32) {\n    let b = max(a, 1u);\n}",
            "2:20: argument type is not accepted by builtin function",
            "1u",
        ),
        (
            "fn f(a: u32) {\n    let b = sqrt(a);\n}",
            "2:18: argument type is not accepted by builtin function",
            "a",
        ),
        (
            "const a = vec2<f32>(1, 2, 3);",
            "1:11: arguments are not accepted by the type constructor",
            "vec2<f32>(1, 2, 3)",
        ),
        (
            "const a = vec2<f32>(1, 2u);",
            "1:11: arguments are not accepted by the type constructor",
            "vec2<f32>(1, 2u)",
        ),
        (
            "fn g() {}\nfn f() {\n    let a = g();\n}",
            "3:13: call does not produce a value",
            "g()",
        ),
    ]);
    assert_accepted(&[
        "fn g(a: i32, b: f32) {}\nfn f(a: f32) {\n    g(1, 2);\n    let b = max(a, 1);\n    let c = vec2<f32>(1, 2);\n}",
    ]);
}

// ART-177
#[test]
fn conditions_must_be_bool() {
    assert_rejected(&[
        (
            "fn f() {\n    if 1 {}\n}",
            "2:8: expression must be a bool scalar",
            "1",
        ),
        (
            "fn f(a: i32) {\n    if a {}\n}",
            "2:8: expression must be a bool scalar",
            "a",
        ),
        (
            "fn f(a: vec2<bool>) {\n    if a {}\n}",
            "2:8: expression must be a bool scalar",
            "a",
        ),
        (
            "fn f() {\n    if true {} else if 1u {}\n}",
            "2:24: expression must be a bool scalar",
            "1u",
        ),
        (
            "fn f(a: f32) {\n    while a {}\n}",
            "2:11: expression must be a bool scalar",
            "a",
        ),
        (
            "fn f() {\n    for (var i = 0; i; i++) {}\n}",
            "2:21: expression must be a bool scalar",
            "i",
        ),
        (
            "fn f() {\n    loop {\n        continuing {\n            break if 1;\n        }\n    }\n}",
            "4:22: expression must be a bool scalar",
            "1",
        ),
    ]);
    assert_accepted(&[
        "fn f(a: i32, b: bool) {\n    if a > 1 {} else if b {}\n    while b {}\n    for (var i = 0; i < a; i++) {}\n}",
    ]);
}

// ART-177
#[test]
fn const_asserts_are_checked() {
    assert_rejected(&[
        (
            "const_assert false;",
            "1:14: const assertion failed",
            "false",
        ),
        (
            "const a = 1;\nconst_assert a > 1;",
            "2:14: const assertion failed",
            "a > 1",
        ),
        (
            "fn f() {\n    const_assert 1 == 2;\n}",
            "2:18: const assertion failed",
            "1 == 2",
        ),
        (
            "const_assert 1;",
            "1:14: expression must be a bool scalar",
            "1",
        ),
        (
            "override a = 1;\nconst_assert a == 1;",
            "2:14: expression must be a constant expression",
            "a == 1",
        ),
        (
            "fn f(a: i32) {\n    const_assert a == 1;\n}",
            "2:18: expression must be a constant expression",
            "a == 1",
        ),
    ]);
    assert_accepted(&["const a = 2;\nconst_assert a > 1;\nfn f() {\n    const_assert a == 2;\n}"]);
}

/// ポインタの試験の先頭。1 行目は指示の行で、指示が無いときは空行にして行の番号をそろえる。
fn with_pointer_declarations(directive: &str, function: &str) -> String {
    let declarations = [
        "struct S { a: f32, v: vec3<f32>, n: array<i32, 3>, m: mat3x2<f32> }",
        "var<private> gs: S;",
        "var<private> gv: vec4<f32>;",
        "@group(0) @binding(0) var<storage, read_write> sb: array<u32>;",
        "@group(0) @binding(1) var<storage, read> ro: S;",
        "var<workgroup> wg: array<vec2<u32>, 2>;",
    ];
    format!("{directive}\n{}\n{function}", declarations.join("\n"))
}

const POINTER_DIRECTIVES: [&str; 2] = ["", "requires pointer_composite_access;"];

// ART-111
#[test]
fn pointer_members_and_elements_have_the_pointee_types() {
    // (仮引数, 本体の先頭の宣言, ポインタ `p` への式, 式の型)
    let rows = [
        ("p: ptr<function, S>", "", "p.a", "f32"),
        ("p: ptr<function, S>", "", "p.v", "vec3<f32>"),
        ("p: ptr<function, S>", "", "p.n", "array<i32, 3>"),
        ("p: ptr<function, S>", "", "p.m", "mat3x2<f32>"),
        ("p: ptr<function, S>", "", "p.v.zx", "vec2<f32>"),
        ("p: ptr<function, S>", "", "p.n[1]", "i32"),
        ("p: ptr<function, S>", "", "p.m[1].y", "f32"),
        ("p: ptr<function, vec4<f32>>", "", "p.x", "f32"),
        ("p: ptr<function, vec4<f32>>", "", "p.wzyx", "vec4<f32>"),
        ("p: ptr<function, vec4<f32>>", "", "p.rg", "vec2<f32>"),
        ("p: ptr<function, vec4<f32>>", "", "p[2]", "f32"),
        ("p: ptr<function, array<i32, 3>>, i: u32", "", "p[i]", "i32"),
        (
            "p: ptr<function, mat3x2<f32>>, i: i32",
            "",
            "p[i]",
            "vec2<f32>",
        ),
        ("", "let p = &gs;", "p.v", "vec3<f32>"),
        ("", "let p = &gs.n;", "p[0]", "i32"),
        ("", "let p = &gv;", "p.yx", "vec2<f32>"),
        ("", "let p = &sb;", "p[1]", "u32"),
        ("", "let p = &ro;", "p.n[2]", "i32"),
        ("", "let p = &wg;", "p[1].y", "u32"),
        (
            "",
            "var b = vec2<bool>(); let p = &b;",
            "p.yx",
            "vec2<bool>",
        ),
    ];
    for (params, before, access, ty) in rows {
        let explicit = access.replacen('p', "(*p)", 1);
        for directive in POINTER_DIRECTIVES {
            for expression in [access, explicit.as_str()] {
                // 具体の型は変換されないので、型を書いた `let` は同じ型だけを受ける。
                let typed = |ty: &str| {
                    let function =
                        format!("fn f({params}) {{\n{before}\nlet r: {ty} = {expression};\n}}");
                    with_pointer_declarations(directive, &function)
                };
                assert_accepted(&[&typed(ty)]);
                let other = typed("vec4<i32>");
                assert_eq!(
                    rejected(&other),
                    (
                        "10:20: initializer type does not match the declared type".to_owned(),
                        expression
                    ),
                    "{other}"
                );
            }
        }
    }
}

// ART-111
#[test]
fn pointer_access_rules_do_not_depend_on_the_directive() {
    let accepted = [
        "let p = &gs; p.a = 1.0; p.v.x += 1.0; p.n[1] = 2; p.n[0]++;",
        "let p = &gv; p.x = 1.0; p[1] = 2.0;",
        "let p = &sb; p[1] = 1u;",
        "let p = &gs; let q = &p.v; q.x = 1.0;",
    ];
    let failing = [
        (
            "let p = &gs; let r = p.b;",
            "9:24: type has no such member",
            "b",
        ),
        (
            "let p = &gv; let r = p.xg;",
            "9:24: invalid vector component selection",
            "xg",
        ),
        (
            "let p = &gv; let r = p[1.5];",
            "9:24: index must be an integer scalar",
            "1.5",
        ),
        (
            "let p = &gs; let r = p[0];",
            "9:23: type cannot be indexed",
            "[0]",
        ),
        (
            "let p = &gs; p.a = 1u;",
            "9:20: assigned value does not convert to the target type",
            "1u",
        ),
        (
            "let p = &ro; p.a = 1.0;",
            "9:14: assignment target cannot be written",
            "p.a",
        ),
        (
            "let p = &gv; p.xy = vec2<f32>();",
            "9:14: assignment target is not a reference",
            "p.xy",
        ),
        (
            "let p = &gv; let q = &p.x;",
            "9:22: address of a vector component is not allowed",
            "&",
        ),
    ];
    for directive in POINTER_DIRECTIVES {
        let source =
            |body: &str| with_pointer_declarations(directive, &format!("fn f() {{\n{body}\n}}"));
        for body in accepted {
            assert_accepted(&[&source(body)]);
        }
        for (body, reason, spelled) in failing {
            assert_rejected(&[(&source(body), reason, spelled)]);
        }
    }
}

const MARKER: &str = "zqxmarkerident";

/// 入力の綴りが出ず、文言が 128 バイト以下の ASCII であることを照らす。
fn assert_no_echo(context: &str, messages: &[&str], texts: &[String]) {
    for message in messages {
        assert!(
            message.len() <= 128 && message.is_ascii(),
            "{context}: {message}"
        );
    }
    for text in texts {
        assert!(!text.contains("zqxmarker"), "{context}: {text}");
    }
}

// ART-177
#[test]
fn check_failures_never_echo_identifiers() {
    let m = MARKER;
    let rows = [
        (format!("const a = {m};"), "1:11: unknown identifier"),
        (
            format!("const {m} = 1u;\nconst a = {m} + 1i;"),
            "2:26: operand types are not accepted by the binary operator",
        ),
        (
            format!("fn f({m}: i32) {{ {m} = 1; }}"),
            "1:29: assignment target is not a reference",
        ),
        (
            format!("fn f({m}: i32) -> u32 {{ return {m}; }}"),
            "1:43: returned value does not convert to the return type",
        ),
        (
            format!("fn {m}(a: i32) {{}}\nfn f() {{ {m}(); }}"),
            "2:10: wrong number of arguments for function",
        ),
        (
            format!("fn f({m}: i32) {{ if {m} {{}} }}"),
            "1:32: expression must be a bool scalar",
        ),
        (
            format!("const {m} = 1;\nconst_assert {m} == 2;"),
            "2:14: const assertion failed",
        ),
        (
            format!("struct S {{ a: i32 }}\nfn f(s: S) {{ let b = s.{m}; }}"),
            "2:24: type has no such member",
        ),
        (
            format!("override {m}: vec2<f32>;"),
            "1:26: override type must be a bool, integer or floating-point scalar",
        ),
    ];
    for (source, want) in &rows {
        let (reason, _) = rejected(source);
        assert_eq!(reason, *want, "{source}");
        let failure = check_source(source).expect_err(source);
        let error = failure.to_contract_error();
        assert_no_echo(
            source,
            &[&failure.diagnostics()[0].message],
            &[
                reason,
                failure.to_string(),
                format!("{failure:?}"),
                error.to_string(),
                format!("{error:?}"),
            ],
        );
    }
}

// ART-177
#[test]
fn override_failures_never_echo_names() {
    let name = |key, value| PipelineConstant {
        key: PipelineConstantKey::Name(key),
        value,
    };
    let one = FunctionConstantValue::U32(1);
    let plain = format!("override {MARKER}: u32;");
    let with_id = format!("@id(3) override {MARKER}: u32;");
    let zero = format!("override {MARKER}: u32;\noverride b = 1u / {MARKER};");
    // (ソース, 渡す定数, 渡し方の失敗か, 文言)
    let rows = [
        (
            &plain,
            vec![],
            false,
            "1:1: override has no value and no default",
        ),
        (
            &with_id,
            vec![name(MARKER, one)],
            false,
            "constant 0 does not match any override",
        ),
        (
            &plain,
            vec![name("zqxmarkerother", one)],
            false,
            "constant 0 does not match any override",
        ),
        (
            &plain,
            vec![name(MARKER, FunctionConstantValue::I32(1))],
            false,
            "constant 0 has type i32 but the override has type u32",
        ),
        (
            &plain,
            vec![name(MARKER, one), name(MARKER, one)],
            true,
            "constant 1 repeats an earlier key",
        ),
        (
            &plain,
            vec![name(MARKER, FunctionConstantValue::F32(f32::NAN))],
            true,
            "constant 0 is not finite",
        ),
        (
            &zero,
            vec![name(MARKER, FunctionConstantValue::U32(0))],
            false,
            "2:1: override initializer failed: division by zero in a constant expression",
        ),
    ];
    for (source, constants, is_argument, want) in &rows {
        let module = check_source(source).expect(source);
        let set: Vec<_> = module.overrides().iter().map(|o| o.index()).collect();
        let error = resolve_overrides(&module, &set, constants).expect_err(want);
        let (argument, reason) = match &error {
            ContractError::InvalidArgument(reason) => (true, reason),
            ContractError::ArtifactRejected { kind, reason } => {
                assert_eq!(*kind, "wgsl");
                (false, reason)
            }
            other => panic!("{other:?}"),
        };
        assert_eq!((argument, reason.as_str()), (*is_argument, *want));
        assert_no_echo(
            want,
            &[reason],
            &[
                error.to_string(),
                format!("{error:?}"),
                format!("{module:?}"),
            ],
        );
    }
}
