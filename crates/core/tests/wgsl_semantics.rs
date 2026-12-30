//! WGSL の意味の検査を外の crate から入力ごとに確かめる統合テスト（TASK-1618）。
//!
//! 公開の入口 `check_source`・`check_unit`・`resolve_overrides` だけを使い、診断・`reason`・位置を確かめる。feature `wgsl` が要る。

use std::fmt::Write as _;

use fandhe_silicon_core::compile_diagnostic::{DiagnosticSeverity, offset_of_line_column};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    FunctionConstantValue, PipelineConstant, PipelineConstantKey,
};
use fandhe_silicon_core::wgsl::{
    OverrideValue, WgslScalar, check_source, check_unit, parse_source, resolve_overrides,
};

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
        "let p = &gs.a; *p = 1.0; *p += 1.0;",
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
            "let p = &ro; (*p).a = 1.0;",
            "9:14: assignment target cannot be written",
            "(*p).a",
        ),
        (
            "let p = &ro.a; *p = 1.0;",
            "9:16: assignment target cannot be written",
            "*p",
        ),
        (
            "let p = &ro.a; *p += 1.0;",
            "9:16: target must be both readable and writable",
            "*p",
        ),
        (
            "let p: ptr<storage, f32, read_write> = &ro.a; *p = 1.0;",
            "9:40: initializer type does not match the declared type",
            "&ro.a",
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

/// `const a = <式>;` の値を、等しい比較が通り等しくない比較が偽になることで照らす。
fn assert_constants(rows: &[(&str, &str)]) {
    for (expression, value) in rows {
        let source = |operator: &str| {
            format!("const a = {expression};\nconst_assert all(a {operator} {value});")
        };
        assert_accepted(&[&source("==")]);
        let (reason, _) = rejected(&source("!="));
        assert_eq!(reason, "2:14: const assertion failed", "{expression}");
    }
}

/// 表の行: (`const a = <式>;` の式, 誤りの式の中のバイト位置, 文言, 範囲が指す綴り)。
fn assert_constant_errors(rows: &[(&str, usize, &str, &str)]) {
    for &(expression, offset, message, spelled) in rows {
        let source = format!("const a = {expression};");
        let reason = format!("1:{}: {message}", offset + 11);
        assert_rejected(&[(&source, &reason, spelled)]);
    }
}

/// `const` の値を、その値を初期値に持つ `override` の値として読む。
fn constant_as(ty: &str, expression: &str) -> OverrideValue {
    let source = format!("const a = {expression};\noverride o: {ty} = a;");
    let module = check_source(&source).expect(&source);
    let set = [module.overrides()[0].index()];
    let values = resolve_overrides(&module, &set, &[]).expect(&source);
    assert_eq!(values.len(), 1, "{source}");
    values[0].1
}

fn f32_bits(expression: &str) -> u32 {
    match constant_as("f32", expression) {
        OverrideValue::F32(value) => value.to_bits(),
        other => panic!("{expression}: {other:?}"),
    }
}

fn f16_bits(expression: &str) -> u16 {
    match constant_as("f16", expression) {
        OverrideValue::F16(bits) => bits,
        other => panic!("{expression}: {other:?}"),
    }
}

// ART-177
#[test]
fn abstract_constants_concretize_to_the_context_type() {
    for (value, ty) in [
        ("1", "i32"),
        ("1.5", "f32"),
        ("1 + 0.5", "f32"),
        ("vec2(1, 2)", "vec2<i32>"),
        ("vec2(1, 2.5)", "vec2<f32>"),
        ("1u + 1", "u32"),
        ("1 + 1.5h", "f16"),
    ] {
        let source = |ty: &str| {
            format!("const a = {value};\nfn f() {{\n    let b = a;\n    let c: {ty} = b;\n}}")
        };
        assert_accepted(&[&source(ty)]);
        assert_rejected(&[(
            &source("bool"),
            "4:19: initializer type does not match the declared type",
            "b",
        )]);
    }
    assert_accepted(&[
        "const a = 1;\nconst b: i32 = a;\nconst c: u32 = a;\nconst d: f32 = a;\nconst e: f16 = a;",
        "const a = 3000000000;\nconst b: u32 = a;",
        "const a = vec2(1, 2);\nconst b: vec2<u32> = a;\nconst c: vec2<f32> = a;",
    ]);
    assert_rejected(&[
        (
            "const a = 1.0;\nconst b: i32 = a;",
            "2:16: initializer type does not match the declared type",
            "a",
        ),
        (
            "const a: i32 = 1;\nconst b: u32 = a;",
            "2:16: initializer type does not match the declared type",
            "a",
        ),
        (
            "fn f() {\n    let a = 3000000000;\n}",
            "2:13: value is out of range for the conversion target",
            "3000000000",
        ),
        (
            "fn f() {\n    var a = 1e39;\n}",
            "2:13: value is out of range for the conversion target",
            "1e39",
        ),
        (
            "const a: u32 = -1;",
            "1:1: value is out of range for the conversion target",
            "const a: u32 = -1;",
        ),
        (
            "const a: vec2<u32> = vec2(1, -1);",
            "1:1: value is out of range for the conversion target",
            "const a: vec2<u32> = vec2(1, -1);",
        ),
    ]);
    assert!(matches!(constant_as("i32", "7"), OverrideValue::I32(7)));
    assert!(matches!(constant_as("u32", "7"), OverrideValue::U32(7)));
    assert_eq!(f32_bits("7"), 0x40E0_0000);
    assert_eq!(f16_bits("7"), 0x4700);
    assert_eq!(f32_bits("0.1 + 0.2"), 0x3E99_999A);
}

// ART-177
#[test]
fn integer_and_logical_constants_have_exact_values() {
    assert_constants(&[
        ("1 + 2 * 3", "7"),
        ("(1 + 2) * 3", "9"),
        ("7 / 2", "3"),
        ("-7 / 2", "-3"),
        ("-7 % 3", "-1"),
        ("7u % 4u", "3u"),
        ("2147483647i + 1i", "-2147483647i - 1i"),
        ("0u - 1u", "4294967295u"),
        ("65537u * 65537u", "131073u"),
        ("6 & 3", "2"),
        ("6 | 3", "7"),
        ("6 ^ 3", "5"),
        ("~0u", "4294967295u"),
        ("~5i", "-6i"),
        ("1u << 31u", "2147483648u"),
        ("1 << 62", "4611686018427387904"),
        ("-8i >> 1u", "-4i"),
        ("0xF0u >> 4u", "15u"),
        ("i32(-1.9f)", "-1i"),
        ("u32(1.9f)", "1u"),
        ("i32(2147483520.0f)", "2147483520i"),
        ("i32(-2147483648.0f)", "-2147483647i - 1i"),
        ("u32(4294967040.0f)", "4294967040u"),
        ("u32(-1i)", "4294967295u"),
        ("i32(2147483648u)", "-2147483647i - 1i"),
        ("u32(true)", "1u"),
        ("bool(2)", "true"),
        ("bool(0.0f)", "false"),
        ("3 > 2 && 2 >= 2", "true"),
        ("1 == 2 || 1 != 1", "false"),
        ("false && 1 / 0 == 0", "false"),
        ("true || 1 / 0 == 0", "true"),
        ("vec3(1, 2, 3) + 1", "vec3(2, 3, 4)"),
        ("vec3(1, 2, 3).zx", "vec2(3, 1)"),
        ("vec3(1, 2, 3)[1]", "2"),
        ("array(4u, 5u, 6u)[2]", "6u"),
        ("mat2x2<f32>(1, 2, 3, 4)[1]", "vec2<f32>(3, 4)"),
        (
            "mat2x2<f32>(1, 2, 3, 4) * vec2<f32>(1, 1)",
            "vec2<f32>(4, 6)",
        ),
        (
            "vec2<f32>(1, 1) * mat2x2<f32>(1, 2, 3, 4)",
            "vec2<f32>(3, 7)",
        ),
        ("max(2, 5) - min(2, 5)", "3"),
        ("clamp(9, 1, 3)", "3"),
        ("countOneBits(7u)", "3u"),
        ("reverseBits(1u)", "2147483648u"),
        ("dot(vec2(1, 2), vec2(3, 4))", "11"),
        ("dot4I8Packed(0xFFFFFFFFu, 0x01010101u)", "-4i"),
        ("dot4U8Packed(0xFFFFFFFFu, 0x01010101u)", "1020u"),
        ("select(1, 2, true)", "2"),
    ]);
    assert_accepted(&[
        "const b = a + 1;\nconst a = 2;\nconst_assert b * a == 6;",
        "struct S {\n    a: i32,\n    b: f32,\n}\nconst s = S(1, 2);\nconst_assert s.a == 1 && s.b == 2 && S().b == 0;",
        "const n = 3;\nvar<private> a: array<i32, n * 2>;\nfn f() {\n    let b: array<i32, 6> = a;\n}",
    ]);
}

// ART-177
#[test]
fn float_constants_are_rounded_at_every_operation() {
    let f32_rows = [
        ("0.1f + 0.2f", 0x3E99_999A),
        ("1.0f / 3.0f", 0x3EAA_AAAB),
        ("sqrt(2.0f)", 0x3FB5_04F3),
        // 積を丸めてから引くと 0 になる。
        (
            "1.000244140625f * 1.000244140625f - 1.00048828125f",
            0x0000_0000,
        ),
        ("16777216.0f + 1.0f + 1.0f", 0x4B80_0000),
        ("f32(16777217i)", 0x4B80_0000),
        ("f32(16777219u)", 0x4B80_0002),
        ("f32(1.0h / 3.0h)", 0x3EAA_A000),
        ("quantizeToF16(0.1f)", 0x3DCC_C000),
        ("quantizeToF16(1.0f / 3.0f)", 0x3EAA_A000),
        ("quantizeToF16(-65504.0f)", 0xC77F_E000),
    ];
    for (expression, bits) in f32_rows {
        assert_eq!(f32_bits(expression), bits, "{expression}");
    }
    let f16_rows = [
        ("0.1h + 0.2h", 0x34CC),
        ("1.0h - 0.1h", 0x3B33),
        ("0.1h * 3.0h", 0x34CC),
        ("1.0h / 3.0h", 0x3555),
        ("7.0h % 2.5h", 0x4000),
        // ちょうど中間の値は偶数の側へ丸める。
        ("2048.0h + 1.0h", 0x6800),
        ("2048.0h + 3.0h", 0x6802),
        ("65504.0h + 8.0h", 0x7BFF),
        ("sqrt(2.0h)", 0x3DA8),
        ("sqrt(3.0h)", 0x3EEE),
        ("f16(0.1f)", 0x2E66),
        ("f16(2051i)", 0x6802),
        ("f16(65504.0f)", 0x7BFF),
    ];
    for (expression, bits) in f16_rows {
        assert_eq!(f16_bits(expression), bits, "{expression}");
    }
}

// ART-177
#[test]
fn integer_overflow_and_division_by_zero_are_rejected() {
    const OVERFLOW: &str = "constant expression overflows";
    const DIVISION: &str = "division by zero in a constant expression";
    const REMAINDER: &str = "remainder by zero in a constant expression";
    const LEFT_SHIFT: &str = "left shift overflows in a constant expression";
    const SHIFT_AMOUNT: &str = "shift amount is out of range in a constant expression";
    const LITERAL: &str = "numeric literal is out of range for its type";
    assert_constant_errors(&[
        ("9223372036854775807 + 1", 20, OVERFLOW, "+"),
        ("-9223372036854775807 - 2", 21, OVERFLOW, "-"),
        ("4611686018427387904 * 2", 20, OVERFLOW, "*"),
        ("-(-9223372036854775807 - 1)", 0, OVERFLOW, "-"),
        ("(-2147483647i - 1i) / -1i", 20, OVERFLOW, "/"),
        ("(-2147483647i - 1i) % -1i", 20, OVERFLOW, "%"),
        ("9223372036854775808", 0, LITERAL, "9223372036854775808"),
        ("2147483648i", 0, LITERAL, "2147483648i"),
        ("4294967296u", 0, LITERAL, "4294967296u"),
        ("1 << 63", 2, LEFT_SHIFT, "<<"),
        ("1i << 31u", 3, LEFT_SHIFT, "<<"),
        ("0xFFFFFFFFu << 1u", 12, LEFT_SHIFT, "<<"),
        ("1u << 32u", 3, SHIFT_AMOUNT, "<<"),
        ("1u >> 32u", 3, SHIFT_AMOUNT, ">>"),
        ("1 / 0", 2, DIVISION, "/"),
        ("1i / 0i", 3, DIVISION, "/"),
        ("1u / 0u", 3, DIVISION, "/"),
        ("vec2(1, 2) / vec2(1, 0)", 11, DIVISION, "/"),
        ("1 + 2 * (3 / 0)", 11, DIVISION, "/"),
        ("true && 1 / 0 == 0", 10, DIVISION, "/"),
        ("1 % 0", 2, REMAINDER, "%"),
        ("1i % 0i", 3, REMAINDER, "%"),
        ("1u % 0u", 3, REMAINDER, "%"),
        ("vec2<i32>(1, 2) % 0", 16, REMAINDER, "%"),
    ]);
    assert_rejected(&[
        (
            "fn f() {\n    const a = 1 / 0;\n}",
            "2:17: division by zero in a constant expression",
            "/",
        ),
        (
            "fn f(a: i32) {\n    let b = a + 1 / 0;\n}",
            "2:19: division by zero in a constant expression",
            "/",
        ),
        (
            "var<private> a = 1 / 0;",
            "1:20: division by zero in a constant expression",
            "/",
        ),
        (
            "override a: i32 = 1 / 0;",
            "1:21: division by zero in a constant expression",
            "/",
        ),
        (
            "const_assert 1 / 0 == 0;",
            "1:16: division by zero in a constant expression",
            "/",
        ),
        (
            "const a = 1 / 0;\nconst b = 1 % 0;",
            "1:13: division by zero in a constant expression",
            "/",
        ),
    ]);
}

// ART-177
#[test]
fn non_finite_results_are_rejected() {
    const NOT_FINITE: &str = "floating-point result is not finite";
    const LITERAL: &str = "numeric literal is out of range for its type";
    assert_constant_errors(&[
        ("1.0 / 0.0", 4, NOT_FINITE, "/"),
        ("0.0 / 0.0", 4, NOT_FINITE, "/"),
        ("1.0f / 0.0f", 5, NOT_FINITE, "/"),
        ("1.0h / 0.0h", 5, NOT_FINITE, "/"),
        ("1.0 % 0.0", 4, NOT_FINITE, "%"),
        ("1e308 * 10.0", 6, NOT_FINITE, "*"),
        ("3e38f * 10.0f", 6, NOT_FINITE, "*"),
        ("3e38f + 3e38f", 6, NOT_FINITE, "+"),
        ("-3e38f - 3e38f", 7, NOT_FINITE, "-"),
        ("65504.0h + 16.0h", 9, NOT_FINITE, "+"),
        ("256.0h * 256.0h", 7, NOT_FINITE, "*"),
        ("vec2<f32>(3e38, 1.0) * 10.0", 21, NOT_FINITE, "*"),
        ("sqrt(-1.0)", 0, NOT_FINITE, "sqrt(-1.0)"),
        ("sqrt(-1.0f)", 0, NOT_FINITE, "sqrt(-1.0f)"),
        ("sqrt(-1.0h)", 0, NOT_FINITE, "sqrt(-1.0h)"),
        ("1e309", 0, LITERAL, "1e309"),
        ("1e39f", 0, LITERAL, "1e39f"),
        ("65520.0h", 0, LITERAL, "65520.0h"),
    ]);
}

// ART-177
#[test]
fn conversions_out_of_range_are_rejected() {
    // 範囲が指すのは変換の呼び出しの全体。
    for expression in [
        "i32(3000000000)",
        "u32(-1)",
        "f32(1e39)",
        "f16(65520.0f)",
        "f16(-65520.0f)",
        "f16(100000i)",
        "quantizeToF16(65520.0)",
        "quantizeToF16(-65520.0f)",
        "quantizeToF16(vec2<f32>(1.0, 1e5))",
    ] {
        assert_constant_errors(&[(
            expression,
            0,
            "value is out of range for the conversion target",
            expression,
        )]);
    }
    // 実行されない枝の中の定数式も照らす。
    assert_rejected(&[(
        "fn f() {\n    if false {\n        let a = i32(3000000000);\n    }\n}",
        "3:17: value is out of range for the conversion target",
        "i32(3000000000)",
    )]);
}

// ART-177
#[test]
fn float_to_integer_conversions_clamp_to_the_bounds() {
    assert_constants(&[
        ("i32(3e9f)", "2147483520i"),
        ("i32(-3e9f)", "-2147483647i - 1i"),
        ("i32(2147483648.0f)", "2147483520i"),
        ("i32(-2147483904.0f)", "-2147483647i - 1i"),
        ("u32(4294967296.0f)", "4294967040u"),
        ("u32(-1.0f)", "0u"),
        ("i32(3e9)", "2147483647i"),
        ("u32(-1.0)", "0u"),
        ("u32(1e20)", "4294967295u"),
        ("vec2<i32>(vec2<f32>(1.0, 3e9))", "vec2(1i, 2147483520i)"),
    ]);
}

// ART-177
#[test]
fn eleven_functions_are_evaluated_in_constant_expressions() {
    assert_constants(&[
        ("modf(1.5).fract", "0.5"),
        ("modf(vec2(1.5, 2.25)).whole", "vec2(1.0, 2.0)"),
        ("frexp(8.0).fract", "0.5"),
        ("frexp(8.0).exp", "4i"),
        ("ldexp(1.0f, 3)", "8.0f"),
        (
            "faceForward(vec2(1.0, 2.0), vec2(1.0, 0.0), vec2(1.0, 0.0))",
            "vec2(-1.0, -2.0)",
        ),
        ("reflect(vec2(1.0, -1.0), vec2(0.0, 1.0))", "vec2(1.0, 1.0)"),
        (
            "refract(vec2(0.0, -1.0), vec2(0.0, 1.0), 1.0)",
            "vec2(0.0, -1.0)",
        ),
        ("mix(0.0, 10.0, 0.25)", "2.5"),
        ("smoothstep(0.0, 1.0, 0.5)", "0.5"),
        (
            "transpose(mat2x3<f32>(1, 2, 3, 4, 5, 6))[1]",
            "vec2<f32>(2, 5)",
        ),
        ("determinant(mat2x2<f32>(1, 2, 3, 4))", "-2.0f"),
        ("quantizeToF16(1.5)", "1.5f"),
    ]);
}

// ART-177
#[test]
fn inexact_functions_are_accepted_with_their_types() {
    for call in [
        "acos(0.5f)",
        "acosh(1.5f)",
        "asin(0.5f)",
        "asinh(0.5f)",
        "atan(0.5f)",
        "atan2(1.0f, 2.0f)",
        "atanh(0.5f)",
        "cos(0.5f)",
        "cosh(0.5f)",
        "exp(0.5f)",
        "exp2(0.5f)",
        "fma(1.0f, 2.0f, 3.0f)",
        "inverseSqrt(2.0f)",
        "log(1.5f)",
        "log2(1.5f)",
        "pow(2.0f, 3.0f)",
        "sin(0.5f)",
        "sinh(0.5f)",
        "tan(0.5f)",
        "tanh(0.5f)",
    ] {
        let source = |ty: &str| format!("const a = {call};\nconst b: {ty} = a;");
        assert_accepted(&[&source("f32")]);
        assert_rejected(&[(
            &source("f16"),
            "2:16: initializer type does not match the declared type",
            "a",
        )]);
    }
}

// ART-177
#[test]
fn eighteen_functions_are_rejected_where_a_constant_is_required() {
    const MESSAGE: &str = "expression is not a constant expression";
    for call in [
        "extractBits(7u, 1u, 2u)",
        "insertBits(0u, 3u, 1u, 2u)",
        "pack4xI8(vec4<i32>(1, 2, 3, 4))",
        "pack4xU8(vec4<u32>(1, 2, 3, 4))",
        "pack4xI8Clamp(vec4<i32>(1, 2, 3, 4))",
        "pack4xU8Clamp(vec4<u32>(1, 2, 3, 4))",
        "unpack4xI8(1u)",
        "unpack4xU8(1u)",
        "pack4x8snorm(vec4<f32>())",
        "pack4x8unorm(vec4<f32>())",
        "pack2x16snorm(vec2<f32>())",
        "pack2x16unorm(vec2<f32>())",
        "pack2x16float(vec2<f32>())",
        "unpack4x8snorm(1u)",
        "unpack4x8unorm(1u)",
        "unpack2x16snorm(1u)",
        "unpack2x16unorm(1u)",
        "unpack2x16float(1u)",
    ] {
        let comparison = format!("all({call} == {call})");
        assert_rejected(&[
            (
                &format!("const a = {call};"),
                &format!("1:11: {MESSAGE}"),
                call,
            ),
            (
                &format!("fn f() {{\n    const a = {call};\n}}"),
                &format!("2:15: {MESSAGE}"),
                call,
            ),
            (
                &format!("const_assert {comparison};"),
                &format!("1:14: {MESSAGE}"),
                &comparison,
            ),
        ]);
        assert_accepted(&[&format!("fn f() {{\n    let a = {call};\n}}")]);
    }
    for call in ["extractBits(7u, 1u, 2u)", "pack2x16unorm(vec2<f32>(1, 0))"] {
        assert_rejected(&[
            (
                &format!("var<private> a: array<u32, {call}>;"),
                &format!("1:28: {MESSAGE}"),
                call,
            ),
            (
                &format!("@group(0) @binding({call}) var<uniform> a: u32;"),
                &format!("1:20: {MESSAGE}"),
                call,
            ),
        ]);
    }
}

// ART-177
#[test]
fn constant_values_are_limited_to_65536_elements() {
    let message = "constant value has too many elements";
    assert_accepted(&[
        "const a = array<i32, 65536>();",
        "const a = array<vec4<f32>, 16384>();",
        "struct S { a: array<i32, 65535>, b: i32 }\nconst a = S();",
        // 値を作らない型の要素の数には当てない。
        "var<private> a: array<i32, 65537>;",
    ]);
    assert_rejected(&[
        (
            "const a = array<i32, 65537>();",
            &format!("1:11: {message}"),
            "array<i32, 65537>()",
        ),
        (
            "const a = array<vec4<f32>, 16385>();",
            &format!("1:11: {message}"),
            "array<vec4<f32>, 16385>()",
        ),
        (
            "struct S { a: array<i32, 65536>, b: i32 }\nconst a = S();",
            &format!("2:11: {message}"),
            "S()",
        ),
        (
            "const a = array<array<array<i32, 4294967295>, 4294967295>, 4294967295>();",
            &format!("1:11: {message}"),
            "array<array<array<i32, 4294967295>, 4294967295>, 4294967295>()",
        ),
    ]);
}

// ART-177
#[test]
fn constant_reference_chains_are_evaluated_up_to_128_links() {
    let source = |links: u32| {
        let mut source = chain(links, false, "const n000 = 1;", |n| {
            format!("const n{n:03} = n{:03} + 1;", n - 1)
        });
        writeln!(source, "const_assert n{links:03} == {};", links + 1).expect("write");
        source
    };
    // `const_assert` からの参照も 1 段に数える。
    assert_accepted(&[&source(127)]);
    assert_rejected(&[(
        &source(128),
        "130:14: declaration reference chain is too deep",
        "n128",
    )]);
}

// ART-177
#[test]
fn long_constant_evaluations_are_rejected_without_a_panic() {
    let mut source = "const a = array<i32, 65536>();\n".to_owned();
    for n in 0..256 {
        writeln!(source, "const b{n} = a[{n}];").expect("write");
    }
    // 手数の数え方に依る位置は照らさない。
    let (reason, _) = rejected(&source);
    let (_, message) = reason.split_once(": ").expect("position");
    assert_eq!(message, "constant evaluation takes too many steps");
}

/// 受理した宣言の `override` を (番号, 型, `@id`, 既定値の有無) の列で返す。
fn declared(source: &str) -> Vec<(usize, WgslScalar, Option<u32>, bool)> {
    let module = check_source(source).unwrap_or_else(|e| panic!("{source:?}: {e}"));
    module
        .overrides()
        .iter()
        .enumerate()
        .map(|(i, o)| {
            assert_eq!(o.index().get() as usize, i, "{source:?}: index");
            (i, o.scalar(), o.id(), o.has_default())
        })
        .collect()
}

// ART-134
#[test]
fn override_declarations_are_checked() {
    assert_rejected(&[
        (
            "@id(65536) override a: i32;",
            "1:5: override id is out of range",
            "65536",
        ),
        (
            "@id(-1) override a: i32;",
            "1:5: override id is out of range",
            "-1",
        ),
        (
            "@id(7) override a: i32;\n@id(7) override b: i32;",
            "2:5: override id is already used",
            "7",
        ),
        (
            "@id(1) @id(2) override a: i32;",
            "1:8: override id attribute is repeated",
            "@id(2)",
        ),
        (
            "@id override a: i32;",
            "1:1: override id attribute needs one argument",
            "@id",
        ),
        (
            "@id(1.5) override a: i32;",
            "1:5: override id must be a constant integer expression",
            "1.5",
        ),
        (
            "override n: i32;\n@id(n) override a: i32;",
            "2:5: override id must be a constant integer expression",
            "n",
        ),
        (
            "override a = vec2(1, 2);",
            "1:14: override type must be a bool, integer or floating-point scalar",
            "vec2(1, 2)",
        ),
        (
            "override a: i32 = 1.5;",
            "1:19: initializer type does not match the declared type",
            "1.5",
        ),
        (
            "override a: u32 = true;",
            "1:19: initializer type does not match the declared type",
            "true",
        ),
        (
            "override a: u32 = 1i;",
            "1:19: initializer type does not match the declared type",
            "1i",
        ),
        (
            "override a: f32 = 1u;",
            "1:19: initializer type does not match the declared type",
            "1u",
        ),
        (
            "override a: bool = 1;",
            "1:20: initializer type does not match the declared type",
            "1",
        ),
        (
            "override a: u32 = -1;",
            "1:19: value is out of range for the conversion target",
            "-1",
        ),
        (
            "override a: i32 = 2147483648;",
            "1:19: value is out of range for the conversion target",
            "2147483648",
        ),
    ]);
    for ty in [
        "vec2<f32>",
        "i64",
        "u64",
        "mat2x2<f32>",
        "array<i32, 2>",
        "atomic<u32>",
        "sampler",
    ] {
        assert_rejected(&[(
            &format!("override a: {ty};"),
            "1:13: override type must be a bool, integer or floating-point scalar",
            ty,
        )]);
    }

    use WgslScalar as S;
    assert_eq!(
        declared("@id(65535) override a: i32;"),
        [(0, S::I32, Some(65535), false)]
    );
    assert_eq!(
        declared("const k = 4;\n@id(k + 1) override a: i32;"),
        [(0, S::I32, Some(5), false)]
    );
    assert_eq!(
        declared("enable wgpu_int16;\n@id(i16(1)) override a: i32;"),
        [(0, S::I32, Some(1), false)]
    );
    assert_eq!(
        declared("enable wgpu_int16;\n@id(u16(65535)) override a: i32;"),
        [(0, S::I32, Some(65535), false)]
    );
    let eight = "enable f16;\nenable wgpu_int16;\noverride a: bool;\noverride b: i16;\noverride c: u16;\noverride d: i32;\noverride e: u32;\noverride f: f16;\noverride g: f32;\noverride h: f64;";
    let types: Vec<_> = declared(eight)
        .into_iter()
        .map(|d| (d.1, d.2, d.3))
        .collect();
    assert_eq!(
        types,
        [
            (S::Bool, None, false),
            (S::I16, None, false),
            (S::U16, None, false),
            (S::I32, None, false),
            (S::U32, None, false),
            (S::F16, None, false),
            (S::F32, None, false),
            (S::F64, None, false),
        ]
    );
    for (initializer, want) in [
        ("true", S::Bool),
        ("1", S::I32),
        ("1.5", S::F32),
        ("1u", S::U32),
        ("1i", S::I32),
        ("1f", S::F32),
    ] {
        assert_eq!(
            declared(&format!("override a = {initializer};")),
            [(0, want, None, true)],
            "{initializer}"
        );
    }
    assert_eq!(
        declared("enable f16;\noverride a = 1h;"),
        [(0, S::F16, None, true)]
    );
    assert_eq!(declared("override a: f32 = 1;"), [(0, S::F32, None, true)]);
}

fn by_name(key: &str, value: FunctionConstantValue) -> PipelineConstant<'_> {
    PipelineConstant {
        key: PipelineConstantKey::Name(key),
        value,
    }
}

fn by_id(id: u32, value: FunctionConstantValue) -> PipelineConstant<'static> {
    PipelineConstant {
        key: PipelineConstantKey::Id(id),
        value,
    }
}

/// 解決した値を「型 値」の綴りにする。浮動小数はビット列の 16 進。
fn show(value: OverrideValue) -> String {
    match value {
        OverrideValue::Bool(v) => format!("bool {v}"),
        OverrideValue::I16(v) => format!("i16 {v}"),
        OverrideValue::U16(v) => format!("u16 {v}"),
        OverrideValue::I32(v) => format!("i32 {v}"),
        OverrideValue::U32(v) => format!("u32 {v}"),
        OverrideValue::F16(bits) => format!("f16 {bits:04x}"),
        OverrideValue::F32(v) => format!("f32 {:08x}", v.to_bits()),
        OverrideValue::F64(v) => format!("f64 {:016x}", v.to_bits()),
        other => panic!("{other:?}"),
    }
}

/// `set` の番号は宣言の順。範囲外の番号は `foreign` の `override` から取る。
/// 成功は (番号, 値の綴り) の列、失敗は (渡し方の失敗か, 文言)。
fn resolve(
    source: &str,
    set: &[usize],
    constants: &[PipelineConstant<'_>],
) -> Result<Vec<(usize, String)>, (bool, String)> {
    let foreign = check_source(
        "override a: i32;\noverride b: i32;\noverride c: i32;\noverride d: i32;\noverride e: i32;",
    )
    .expect("foreign");
    let module = check_source(source).expect(source);
    let own = module.overrides().len();
    let indices: Vec<_> = set
        .iter()
        .map(|&i| {
            if i < own {
                module.overrides()[i].index()
            } else {
                foreign.overrides()[i].index()
            }
        })
        .collect();
    match resolve_overrides(&module, &indices, constants) {
        Ok(values) => Ok(values
            .into_iter()
            .map(|(index, value)| {
                let at = module
                    .overrides()
                    .iter()
                    .position(|o| o.index() == index)
                    .expect("known index");
                (at, show(value))
            })
            .collect()),
        Err(ContractError::InvalidArgument(reason)) => Err((true, reason)),
        Err(ContractError::ArtifactRejected { kind, reason }) => {
            assert_eq!(kind, "wgsl");
            Err((false, reason))
        }
        Err(other) => panic!("{other:?}"),
    }
}

fn assert_resolve_errors(source: &str, rows: &[(&[usize], Vec<PipelineConstant<'_>>, bool, &str)]) {
    let mut bad = Vec::new();
    for (set, constants, is_argument, want) in rows {
        let got = resolve(source, set, constants);
        if got != Err((*is_argument, (*want).to_owned())) {
            bad.push(format!("{set:?} {constants:?}: got {got:?}, want {want:?}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

const S1: &str = "enable f16;\n@id(7) override a: u32 = 1;\noverride b: f32;\noverride c: f16 = 1.5;\noverride d: u32 = a / 0u;";
const S2: &str =
    "@id(2) override a: i32;\noverride b: i32 = a + 1;\noverride c: i32 = b * 2;\noverride d: f32;";

// ART-134
#[test]
fn override_arguments_are_checked_first() {
    use FunctionConstantValue as V;
    let nan = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
    let mut rows: Vec<(&[usize], Vec<PipelineConstant<'_>>, bool, &str)> = vec![
        (
            &[0, 4],
            vec![],
            true,
            "override set entry 1 is out of range",
        ),
        (
            &[0],
            vec![by_id(7, V::U32(1)), by_id(7, V::U32(2))],
            true,
            "constant 1 (id 7) repeats an earlier key",
        ),
        (
            &[0],
            vec![by_name("b", V::F32(1.0)), by_name("b", V::F32(1.0))],
            true,
            "constant 1 repeats an earlier key",
        ),
        (
            &[0, 4],
            vec![by_name("zz", V::U32(1))],
            true,
            "override set entry 1 is out of range",
        ),
        (
            &[0],
            vec![by_name("zz", V::U32(1)), by_name("b", V::F32(f32::NAN))],
            true,
            "constant 1 is not finite",
        ),
    ];
    for value in nan {
        rows.push((
            &[0],
            vec![by_name("b", V::F32(value))],
            true,
            "constant 0 is not finite",
        ));
        rows.push((
            &[0],
            vec![by_id(7, V::F32(value))],
            true,
            "constant 0 (id 7) is not finite",
        ));
    }
    assert_resolve_errors(S1, &rows);
}

// ART-134
#[test]
fn override_keys_and_types_must_match() {
    use FunctionConstantValue as V;
    let rows: Vec<(&[usize], Vec<PipelineConstant<'_>>, bool, &str)> = vec![
        (
            &[0],
            vec![by_name("a", V::U32(1))],
            false,
            "constant 0 does not match any override",
        ),
        (
            &[0],
            vec![by_name("zz", V::U32(1))],
            false,
            "constant 0 does not match any override",
        ),
        (
            &[0],
            vec![by_id(8, V::U32(1))],
            false,
            "constant 0 (id 8) does not match any override",
        ),
        (
            &[0],
            vec![by_id(7, V::I32(1))],
            false,
            "constant 0 (id 7) has type i32 but the override has type u32",
        ),
        (
            &[0],
            vec![by_name("c", V::F32(1.0))],
            false,
            "constant 0 has type f32 but the override has type f16",
        ),
        (
            &[0],
            vec![by_name("b", V::Bool(true))],
            false,
            "constant 0 has type bool but the override has type f32",
        ),
        (
            &[1],
            vec![by_name("zz", V::U32(1))],
            false,
            "constant 0 does not match any override",
        ),
    ];
    assert_resolve_errors(S1, &rows);
    let wide = "enable wgpu_int16;\nenable f16;\noverride x: i16 = 1;\noverride y: u16 = 1;\noverride z: f64 = 1;";
    let rows: Vec<(&[usize], Vec<PipelineConstant<'_>>, bool, &str)> = vec![
        (
            &[0, 1, 2],
            vec![by_name("x", V::I32(1))],
            false,
            "constant 0 has type i32 but the override has type i16",
        ),
        (
            &[0, 1, 2],
            vec![by_name("y", V::U32(1))],
            false,
            "constant 0 has type u32 but the override has type u16",
        ),
        (
            &[0, 1, 2],
            vec![by_name("z", V::F32(1.0))],
            false,
            "constant 0 has type f32 but the override has type f64",
        ),
    ];
    assert_resolve_errors(wide, &rows);
}

fn ok(values: &[(usize, &str)]) -> Result<Vec<(usize, String)>, (bool, String)> {
    Ok(values.iter().map(|&(i, v)| (i, v.to_owned())).collect())
}

// ART-134
#[test]
fn missing_override_values_are_limited_to_what_is_needed() {
    use FunctionConstantValue as V;
    assert_resolve_errors(
        S1,
        &[(
            &[1],
            vec![],
            false,
            "3:1: override has no value and no default",
        )],
    );
    assert_resolve_errors(
        S2,
        &[(
            &[2],
            vec![],
            false,
            "1:1: override (id 2) has no value and no default",
        )],
    );
    assert_eq!(
        resolve(S2, &[2], &[by_id(2, V::I32(4))]),
        ok(&[(0, "i32 4"), (1, "i32 5"), (2, "i32 10")])
    );
    assert_eq!(
        resolve(S2, &[2], &[by_name("b", V::I32(4))]),
        ok(&[(1, "i32 4"), (2, "i32 8")])
    );
    assert_eq!(
        resolve(S2, &[1], &[by_name("b", V::I32(4))]),
        ok(&[(1, "i32 4")])
    );
    assert_eq!(
        resolve(S2, &[2], &[by_name("c", V::I32(0))]),
        ok(&[(2, "i32 0")])
    );
    assert_eq!(resolve(S1, &[], &[]), ok(&[]));
    assert_eq!(resolve(S1, &[0], &[]), ok(&[(0, "u32 1")]));
    assert_eq!(resolve(S1, &[0, 0, 0], &[]), ok(&[(0, "u32 1")]));
    assert_eq!(
        resolve(S1, &[2, 0], &[]),
        ok(&[(0, "u32 1"), (2, "f16 3e00")])
    );
}

// ART-134
#[test]
fn override_initializers_are_evaluated_last() {
    use FunctionConstantValue as V;
    assert_resolve_errors(
        S1,
        &[
            (
                &[3],
                vec![],
                false,
                "5:1: override initializer failed: division by zero in a constant expression",
            ),
            (
                &[1, 3],
                vec![],
                false,
                "3:1: override has no value and no default",
            ),
        ],
    );
    assert_eq!(
        resolve(S1, &[3], &[by_name("d", V::U32(5))]),
        ok(&[(3, "u32 5")])
    );
    assert_eq!(
        resolve(S1, &[0], &[by_name("d", V::U32(5)), by_id(7, V::U32(9))]),
        ok(&[(0, "u32 9")])
    );
}

// ART-134
#[test]
fn override_defaults_are_returned_for_every_type() {
    let ints = "enable f16;\noverride a: bool = true;\noverride b: i16 = -2;\noverride c: u16 = 65535;\noverride d: i32 = -4;\noverride e: u32 = 4294967295;";
    assert_eq!(
        resolve(ints, &[0, 1, 2, 3, 4], &[]),
        ok(&[
            (0, "bool true"),
            (1, "i16 -2"),
            (2, "u16 65535"),
            (3, "i32 -4"),
            (4, "u32 4294967295"),
        ])
    );
    let floats =
        "enable f16;\noverride f: f16 = 1.5;\noverride g: f32 = 0.1;\noverride h: f64 = 0.1;";
    let want_f32 = format!("f32 {:08x}", 0.1f32.to_bits());
    let want_f64 = format!("f64 {:016x}", 0.1f64.to_bits());
    assert_eq!(
        resolve(floats, &[0, 1, 2], &[]),
        ok(&[(0, "f16 3e00"), (1, &want_f32), (2, &want_f64)])
    );
}

// ART-177
#[test]
fn attribute_shapes_are_checked() {
    assert_rejected(&[
        (
            "@nope var<private> x: i32;",
            "1:1: unknown attribute",
            "@nope",
        ),
        ("@nope fn f() {}", "1:1: unknown attribute", "@nope"),
        ("@nope override a: i32;", "1:1: unknown attribute", "@nope"),
        ("fn f(@nope a: i32) {}", "1:6: unknown attribute", "@nope"),
        (
            "fn f() -> @nope i32 {\n    return 1;\n}",
            "1:11: unknown attribute",
            "@nope",
        ),
        (
            "struct S {\n    @nope a: i32,\n}",
            "2:5: unknown attribute",
            "@nope",
        ),
        (
            "@location(0) var<private> x: i32;",
            "1:1: attribute is not allowed here",
            "@location(0)",
        ),
        (
            "struct S {\n    @group(0) a: i32,\n}",
            "2:5: attribute is not allowed here",
            "@group(0)",
        ),
        (
            "fn f(@size(4) a: i32) {}",
            "1:6: attribute is not allowed here",
            "@size(4)",
        ),
        (
            "fn f() -> @align(4) i32 {\n    return 1;\n}",
            "1:11: attribute is not allowed here",
            "@align(4)",
        ),
        (
            "@group(0) var<uniform> u: vec4<f32>;",
            "1:1: group and binding attributes must be used together",
            "@group(0)",
        ),
        (
            "@binding(0) var<uniform> u: vec4<f32>;",
            "1:1: group and binding attributes must be used together",
            "@binding(0)",
        ),
        (
            "@group(0) @binding(0) fn f() {}",
            "1:1: group and binding attributes are only allowed on variables",
            "@group(0)",
        ),
        (
            "struct S {\n    @blend_src(0) a: f32,\n}",
            "2:5: attribute combination is not valid for an interface value",
            "@blend_src(0)",
        ),
        (
            "fn f(@blend_src(0) a: f32) {}",
            "1:6: attribute combination is not valid for an interface value",
            "@blend_src(0)",
        ),
        (
            "struct S {\n    @location(0) @builtin(position) a: vec4<f32>,\n}",
            "2:18: attribute combination is not valid for an interface value",
            "@builtin(position)",
        ),
        (
            "struct S {\n    @location(0) @location(1) a: f32,\n}",
            "2:18: attribute is repeated",
            "@location(1)",
        ),
        (
            "@group(0) @group(1) @binding(0) var<uniform> u: vec4<f32>;",
            "1:11: attribute is repeated",
            "@group(1)",
        ),
        (
            "@compute @vertex @workgroup_size(1) fn f() {}",
            "1:10: only one shader stage attribute is allowed",
            "@vertex",
        ),
        (
            "@group @binding(0) var<uniform> u: vec4<f32>;",
            "1:1: attribute needs one argument",
            "@group",
        ),
        (
            "@group() @binding(0) var<uniform> u: vec4<f32>;",
            "1:1: attribute needs one argument",
            "@group()",
        ),
        (
            "struct S {\n    @location a: f32,\n}",
            "2:5: attribute needs one argument",
            "@location",
        ),
        (
            "struct S {\n    @size a: f32,\n}",
            "2:5: attribute needs one argument",
            "@size",
        ),
        (
            "@compute @workgroup_size fn f() {}",
            "1:10: attribute needs one to three arguments",
            "@workgroup_size",
        ),
        (
            "@compute() @workgroup_size(1) fn f() {}",
            "1:1: attribute takes no arguments",
            "@compute()",
        ),
        (
            "@compute fn f() {}",
            "1:1: this shader stage needs a workgroup_size attribute",
            "@compute",
        ),
        (
            "@nope var<private> x: i32;\nconst a = missing;",
            "1:1: unknown attribute",
            "@nope",
        ),
    ]);
    assert_accepted(&[
        "@compute @workgroup_size(1, 2, 3) fn f(@builtin(global_invocation_id) g: vec3<u32>) {}",
        "@vertex fn f(@location(0) p: vec4<f32>) -> @builtin(position) vec4<f32> {\n    return p;\n}",
        "enable dual_source_blending;\nstruct I {\n    @builtin(position) @invariant p: vec4<f32>,\n    @location(0) @interpolate(flat) n: u32,\n}\nstruct O {\n    @location(0) @blend_src(0) a: vec4<f32>,\n    @location(0) @blend_src(1) b: vec4<f32>,\n}\n@fragment fn f(i: I) -> O {\n    return O(i.p, i.p);\n}",
        "struct S {\n    @size(16) @align(16) a: f32,\n}\n@group(0) @binding(0) var<storage, read_write> s: S;",
    ]);
}

// ART-177
#[test]
fn statement_attributes_are_rejected() {
    let message = "attributes are not allowed on statements";
    for (source, position, spelled) in [
        ("fn f() {\n    @nope {}\n}", "2:5", "@nope"),
        (
            "fn f() {\n    @diagnostic(off, derivative_uniformity) if true {}\n}",
            "2:5",
            "@diagnostic(off, derivative_uniformity)",
        ),
        ("fn f() {\n    if true @nope {}\n}", "2:13", "@nope"),
        (
            "fn f() {\n    loop {\n        @nope { break; }\n    }\n}",
            "3:9",
            "@nope",
        ),
        ("fn f() @nope {}", "1:8", "@nope"),
        (
            "fn f() {\n    switch 1 @nope { default {} }\n}",
            "2:14",
            "@nope",
        ),
    ] {
        assert_rejected(&[(source, &format!("{position}: {message}"), spelled)]);
    }
}

/// 3 行目に `form`（`V` が値の位置）を置く。前の 2 行は `override` と `const`。
fn with_attribute_value(form: &str, value: &str) -> String {
    format!(
        "override o: u32 = 16;\nconst k = 16;\n{}",
        form.replacen('V', value, 1)
    )
}

// ART-177
#[test]
fn attribute_values_are_checked() {
    // (3 行目の形, 引数の列, 4294967296 を範囲外として照らすか)
    let forms: [(&str, u32, bool); 7] = [
        ("@group(V) @binding(0) var<uniform> u: vec4<f32>;", 8, true),
        ("@group(0) @binding(V) var<uniform> u: vec4<f32>;", 20, true),
        ("struct S { @location(V) a: f32 }", 22, true),
        ("fn f() -> @location(V) f32 { return 1.0; }", 21, true),
        ("struct S { @location(0) @blend_src(V) a: f32 }", 36, false),
        ("struct S { @size(V) a: f32 }", 18, false),
        ("struct S { @align(V) a: f32 }", 19, false),
    ];
    for (form, column, wide) in forms {
        let mut cases = vec![
            ("-1", "attribute argument is out of range"),
            (
                "1.5",
                "attribute argument must be a constant integer expression",
            ),
            (
                "true",
                "attribute argument must be a constant integer expression",
            ),
            (
                "o",
                "attribute argument must be a constant integer expression",
            ),
            (
                "o + 1",
                "attribute argument must be a constant integer expression",
            ),
        ];
        if wide {
            cases.push(("4294967296", "attribute argument is out of range"));
        }
        for (value, message) in cases {
            let source = with_attribute_value(form, value);
            assert_rejected(&[(&source, &format!("3:{column}: {message}"), value)]);
        }
    }
    let mut accepted = Vec::new();
    for value in ["0", "4294967295", "k"] {
        for form in &forms[..4] {
            accepted.push(with_attribute_value(form.0, value));
        }
    }
    accepted.push(with_attribute_value(forms[4].0, "0"));
    accepted.push(with_attribute_value(forms[5].0, "k"));
    accepted.push(with_attribute_value(forms[6].0, "k"));
    let refs: Vec<&str> = accepted.iter().map(String::as_str).collect();
    assert_accepted(&refs);
}
