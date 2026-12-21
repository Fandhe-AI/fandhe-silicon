//! 検証の群をまたぐ試験（TASK-1619）。`check_source` の次に `validate` を通しで流す。

use super::check::check_source;
use super::parser::MAX_NESTING_DEPTH;
use super::resolve::MAX_REFERENCE_DEPTH;
use super::validate::{Budget, validate, validate_with};
use crate::error::ContractError;

const GROUP: &str = "@group(0) @binding(0) ";

/// `source` を検証し、拒否なら `(行, 列, 句)` を返す。診断は 1 件で、句は 128 バイト以下。
fn outcome(source: &str) -> Option<(u32, u32, String)> {
    let module = check_source(source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
    let failure = validate(&module).err()?;
    assert_eq!(failure.diagnostics().len(), 1, "{source}");
    let ContractError::ArtifactRejected { kind, reason } = failure.to_contract_error() else {
        panic!("not a rejection: {source}");
    };
    assert_eq!(kind, "wgsl");
    assert!(reason.len() <= 128, "{reason}");
    let mut parts = reason.splitn(3, ':');
    let line = parts.next().unwrap().parse().expect("line");
    let column = parts.next().unwrap().parse().expect("column");
    let phrase = parts.next().unwrap().trim().to_string();
    assert!(!failure.to_string().is_empty());
    Some((line, column, phrase))
}

fn reject(source: &str) -> (u32, u32, String) {
    outcome(source).unwrap_or_else(|| panic!("accepted: {source}"))
}

fn accept(source: &str) {
    if let Some(found) = outcome(source) {
        panic!("rejected: {source}\n{found:?}");
    }
}

/// 句が `phrase` と一致して拒否されることを確かめる。
fn reject_with(source: &str, phrase: &str) {
    assert_eq!(reject(source).2, phrase, "{source}");
}

/// `needle` の最初の出現の位置（行, 列）。
fn position(source: &str, needle: &str) -> (u32, u32) {
    let offset = source.find(needle).expect("needle");
    let before = &source[..offset];
    let line = before.matches('\n').count() as u32 + 1;
    let column = before.rsplit('\n').next().unwrap().chars().count() as u32 + 1;
    (line, column)
}

const NO_RETURN: &str = "function can reach its end without returning a value";

// TASK-1619: 値を返さずに終わりうる最後の文の形を、入れ子や組み合わせも含めて拒否する。
#[test]
fn missing_return_forms() {
    for body in [
        "",
        "var a = 1; a = 2;",
        "g();",
        "{}",
        "{ { g(); } }",
        "loop { if c { break; } return 1; }",
        "while c { return 1; }",
        "for (var i = 0; i < 2; i++) { return 1; }",
        "if c { return 1; }",
        "if c { return 1; } else if c { return 2; }",
        "if c { return 1; } else { g(); }",
        "switch 1 { case 1: { return 1; } default: { g(); } }",
        "switch 1 { default: { break; } }",
        "switch 1 { case 1: { return 1; } default: { break; } }",
        "loop { switch 1 { default: { break; } } break; }",
    ] {
        reject_with(
            &format!("fn g() {{}}\nfn f(c: bool) -> i32 {{ {body} }}"),
            NO_RETURN,
        );
    }
    // `discard` で終わる形も拒否する。
    reject_with(
        "@fragment fn f() -> @location(0) vec4f { discard; }",
        NO_RETURN,
    );
    // 入れ子の中の `if` の片側だけ返す形も拒否する。
    reject_with(
        "fn f(c: bool) -> i32 { if c { if c { return 1; } } else { return 2; } }",
        NO_RETURN,
    );
}

// TASK-1619: 値を返す経路が全部そろう形と、返さなくてよい形は受理する。
#[test]
fn return_boundaries() {
    accept("fn f(c: bool) -> i32 { if c { return 1; } else { return 2; } }");
    accept("fn f() -> i32 { switch 1 { case 1: { return 1; } default: { return 2; } } }");
    accept("fn f() -> i32 { { return 1; } }");
    accept("fn f() -> i32 { loop { } }");
    accept("fn f() { if true { return; } }");
    accept("fn f() {}");
}

// TASK-1619: 値を返さない経路の位置は関数の名前を指す。
#[test]
fn missing_return_position() {
    let source = "fn f() -> i32 {\n    var a = 1;\n}";
    let (line, column, _) = reject(source);
    assert_eq!((line, column), position(source, "f()"));
}

// TASK-1619: 共通の型へ変換した後の値の重複を、書き方や置き場が違っても拒否する。
#[test]
fn switch_duplicate_cases() {
    let dup = "duplicate case value in switch";
    reject_with(
        "fn f(x: u32) { switch x { case 1, 1u: {} default: {} } }",
        dup,
    );
    for source in [
        "fn f(x: u32) { switch x { case 1u: {} case 1: {} default: {} } }",
        "fn f(x: u32) { switch x { case 0x1: {} case 1: {} default: {} } }",
        "fn f(x: u32) { switch x { case 1, 2: {} case 3, 2u: {} default: {} } }",
        "fn f(x: i32) { switch x { case -1: {} case -1i: {} default: {} } }",
        "const k = 5;\nfn f(x: i32) { switch x { case 5: {} case k: {} default: {} } }",
        "const k = 5;\nconst j = 5;\nfn f(x: i32) { switch x { case k: {} case j: {} default: {} } }",
    ] {
        reject_with(source, dup);
    }
    accept("fn f(x: u32) { switch x { case 1: {} case 2: {} case 3, 4: {} default: {} } }");
    accept("fn f(x: i32) { switch x { case -1: {} case 1: {} default: {} } }");
    // 別の `switch` の中なら同じ値でよい。
    accept(
        "fn f(x: u32) { switch x { case 1: { switch x { case 1: {} default: {} } } default: {} } }",
    );
}

// TASK-1619: `default` が 0 個のものと 2 個以上のものを拒否する。
#[test]
fn switch_default_counts() {
    let none = reject("fn f(x: u32) { switch x { case 1: {} } }").2;
    let many = reject("fn f(x: u32) { switch x { default: {} default: {} } }").2;
    assert_ne!(none, many);
    let source = "fn f(x: u32) { switch x { case 1, 2: {} case 3: {} } }";
    assert_eq!(reject(source).2, none, "{source}");
    for source in [
        "fn f(x: u32) { switch x { case 1, default: {} default: {} } }",
        "fn f(x: u32) { switch x { default: {} case 1: {} default: {} } }",
        "fn f(x: u32) { switch x { case default: {} case 2, default: {} } }",
    ] {
        assert_eq!(reject(source).2, many, "{source}");
    }
    accept("fn f(x: u32) { switch x { case 1, default: {} } }");
    accept("fn f(x: u32) { switch x { default: {} } }");
    // 入れ子の `switch` は個別に数える。
    reject_with(
        "fn f(x: u32) { switch x { default: { switch x { case 1: {} } } } }",
        &none,
    );
}

// TASK-1619: `break`・`continue`・`return` の置き場。届かない関数の中も見る。
#[test]
fn control_placement() {
    let brk = reject("fn f() { break; }").2;
    let cont = reject("fn f() { continue; }").2;
    let leave = reject("fn f() { loop { break; continuing { return; } } }").2;
    assert_ne!(brk, cont);
    assert_ne!(brk, leave);
    for source in [
        "fn f() { if true { break; } }",
        "fn f() { { break; } }",
        "fn f() { loop { break; } break; }",
        "fn f() { for (;;) { break; } break; }",
        "fn f() { switch 1 { default: {} } break; }",
        "fn f() { loop { break; continuing { loop { break; } } } break; }",
    ] {
        assert_eq!(reject(source).2, brk, "{source}");
    }
    for source in [
        "fn f() { if true { continue; } }",
        "fn f() { switch 1 { default: { continue; } } }",
        "fn f() { loop { break; } continue; }",
    ] {
        assert_eq!(reject(source).2, cont, "{source}");
    }
    for source in [
        "fn f() { loop { break; continuing { break; } } }",
        "fn f() { loop { break; continuing { continue; } } }",
        "fn f() { loop { break; continuing { if true { return; } } } }",
        "fn f() -> i32 { loop { continuing { return 1; } } }",
    ] {
        assert_eq!(reject(source).2, leave, "{source}");
    }
    // `break if` は `continuing` の末尾で許す。
    accept("fn f(c: bool) { loop { continuing { break if c; } } }");
    accept("fn f() { while true { if true { continue; } break; } }");
    // どこからも呼ばれない関数も検査する。
    reject_with(
        "fn unused() { break; }\n@compute @workgroup_size(1) fn e() {}",
        &brk,
    );
    reject_with("fn unused() { continue; }\nfn g() { unused(); }", &cont);
}

// TASK-1619: 位置は置き場の違反の文を指す。
#[test]
fn control_placement_positions() {
    let source = "fn f() {\n    let a = 1;\n    break;\n}";
    let (line, column, _) = reject(source);
    assert_eq!((line, column), position(source, "break"));
    let source = "fn f() {\n    loop {\n        break;\n        continuing {\n            return;\n        }\n    }\n}";
    let (line, column, _) = reject(source);
    assert_eq!((line, column), position(source, "return"));
}

const OOB: &str = "constant index is out of bounds";

fn indexed(body: &str) -> String {
    let head = "var<private> g: array<u32, 4>;\nfn h(x: u32) {}\n";
    let sig = "fn f(p: ptr<function, array<u32, 4>>, q: array<u32, 4>, c: bool) {\n";
    let vars = "  var a: array<u32, 4>;\n  var v: vec3f;\n  var m: mat2x3f;\n  var s: S;\n";
    format!("{head}{sig}{vars}  {body}\n}}\nstruct S {{ a: array<u32, 3> }}")
}

// TASK-1619: 添字の置き場が違っても、負の添字と範囲外の添字を拒否する。
#[test]
fn constant_index_ranges() {
    for body in [
        "let x = a[-1];",
        "let x = a[4];",
        "let x = a[3 + 1];",
        "let x = v[3];",
        "let x = v[-1];",
        "let x = m[2];",
        "let x = m[0][3];",
        "let x = m[1][-1];",
        "let x = q[4];",
        "let x = (*p)[4];",
        "let x = p[4];",
        "let x = g[4];",
        "let x = s.a[3];",
        "let x = a[a[7]];",
        "let x = a[0] + a[9];",
        "h(a[4]);",
        "a[4] = 1u;",
        "var y = a[4];",
        "let y = &a[4];",
        "if c { let x = a[4]; }",
        "loop { let x = a[4]; break; }",
        "loop { break; continuing { let x = a[4]; } }",
        "switch 1 { case 1: { let x = a[4]; } default: {} }",
        "switch a[4] { default: {} }",
        "for (var k = 0u; k < a[4]; k++) {}",
        "while a[4] == 0u {}",
        "const k = 4;\n  let x = a[k];",
    ] {
        reject_with(&indexed(body), OOB);
    }
}

// TASK-1619: 範囲の端と実行時の値の添字は受理する。
#[test]
fn constant_index_boundaries() {
    accept(&indexed("let x = a[0] + a[3] + q[3] + g[3];"));
    accept(&indexed(
        "let x = v[2]; let y = m[1][2]; let z = (*p)[3]; let w = s.a[2];",
    ));
    accept(&indexed(
        "var i = 0; let x = a[i]; let y = a[u32(i) + 100u];",
    ));
    accept(&indexed("const k = 3; let x = a[k]; a[k] = 1u;"));
    accept("override o = 9;\nfn f() { var a: array<u32, 4>; let x = a[o]; }");
}

// TASK-1619: 実行時の長さと `override` の個数の配列は、負の添字だけを拒否する。
#[test]
fn open_ended_indices() {
    let storage = |i: &str| {
        format!("{GROUP}var<storage, read_write> s: array<u32>;\nfn f() {{ let x = s[{i}]; }}")
    };
    reject_with(&storage("-1"), OOB);
    accept(&storage("0"));
    accept(&storage("4000000"));
    let counted = |i: &str| {
        format!("override n = 4;\nvar<workgroup> w: array<u32, n>;\nfn f() {{ let x = w[{i}]; }}")
    };
    reject_with(&counted("-1"), OOB);
    accept(&counted("0"));
    accept(&counted("4000000"));
}

// TASK-1619: 添字の拒否の位置は添字の式を指し、句に入力の断片を載せない。
#[test]
fn index_position_and_spelling() {
    let source = "fn f() {\n  var secret_name: array<u32, 4>;\n  let x = secret_name[4];\n}";
    let (line, column, phrase) = reject(source);
    assert_eq!(line, 3);
    assert_eq!(column, position(source, "[4]").1);
    assert!(!phrase.contains("secret_name"));
}

// TASK-1619: 関数の型の群。
#[test]
fn function_type_rules() {
    let pointer = "pointer parameter has a disallowed address space";
    let parameter = "parameter type cannot be passed to a function";
    let ret = "return type is not constructible";
    let stage_io = "@location and @builtin need an entry point";
    reject_with(
        &format!(
            "{GROUP}var<storage, read_write> s: u32;\nfn f(p: ptr<storage, u32, read_write>) {{}}"
        ),
        pointer,
    );
    reject_with(
        "var<workgroup> w: u32;\nfn f(p: ptr<workgroup, u32>) {}",
        pointer,
    );
    reject_with("fn f(a: array<u32>) {}", parameter);
    reject_with("fn f() -> array<u32> { loop { } }", ret);
    reject_with("fn f(@location(0) a: u32) {}", stage_io);
    reject_with("fn f(@builtin(vertex_index) a: u32) {}", stage_io);
    reject_with("fn f() -> @location(0) u32 { return 1u; }", stage_io);
    accept("fn f(p: ptr<function, u32>, q: ptr<private, u32>) {}");
    accept("@fragment fn f(@location(0) a: vec4f) -> @location(0) vec4f { return a; }");
}

// TASK-1619: モジュールの `var` の群。
#[test]
fn module_var_rules() {
    let function_space = "module variable cannot be in the function address space";
    let type_space = "type is not allowed in this address space";
    let binding = "resource variable needs @group and @binding";
    let non_resource = "@group and @binding need a resource variable";
    let initializer = "initializer needs the private address space";
    let memory = "@coherent and @volatile need the storage address space";
    reject_with("var<function> x: u32;", function_space);
    reject_with("var<workgroup> w: array<u32>;", type_space);
    reject_with(&format!("{GROUP}var<uniform> u: array<u32>;"), type_space);
    reject_with("var<storage, read_write> s: array<u32>;", binding);
    reject_with("var<uniform> u: vec4f;", binding);
    reject_with(&format!("{GROUP}var<private> p: u32;"), non_resource);
    reject_with(&format!("{GROUP}var<workgroup> p: u32;"), non_resource);
    reject_with("var<workgroup> w: u32 = 1u;", initializer);
    reject_with(
        &format!("{GROUP}var<uniform> u: vec4f = vec4f();"),
        initializer,
    );
    reject_with("@coherent var<private> p: u32;", memory);
    reject_with("@volatile var<workgroup> w: u32;", memory);
    accept("var<private> p: u32 = 1u;");
    accept(&format!("{GROUP}var<uniform> u: vec4f;"));
    accept(&format!("{GROUP}var<storage, read_write> s: array<u32>;"));
    accept("var<workgroup> w: array<u32, 4>;");
}

// TASK-1619: 位置は `var` の宣言を指す。
#[test]
fn module_var_position() {
    let source = "fn g() {}\nvar<function> secret_name: u32;";
    let (line, column, phrase) = reject(source);
    assert_eq!(line, 2);
    assert!(column >= 1);
    assert!(!phrase.contains("secret_name"));
}

fn struct_phrase() -> String {
    match crate::wgsl::host_layout::HostLayout::structure(&[]) {
        Err(ContractError::ArtifactRejected { reason, .. }) => reason,
        other => panic!("unexpected {other:?}"),
    }
}

// TASK-1619: 構造体の `@align`・`@size` の規則。使われない構造体にも当てる。
#[test]
fn struct_attribute_rules() {
    let layout = struct_phrase();
    for (source, needle) in [
        ("struct S { @align(3) a: u32 }", "@align"),
        ("struct S { @align(0) a: u32 }", "@align"),
        ("struct S { @align(2) a: u32 }", "@align"),
        ("struct S { a: u32, @align(4) b: vec4f }", "@align"),
        ("struct S { @size(2) a: u32 }", "@size"),
        ("struct S { @size(8) a: vec4f }", "@size"),
        ("struct S { a: u32, @size(4) b: vec3f }", "@size"),
        ("struct S { @size(16) a: array<u32> }", "@size"),
        (
            "override n = 4;\nstruct S { @size(16) a: array<u32, n> }",
            "@size",
        ),
    ] {
        let (line, column, phrase) = reject(source);
        assert_eq!(phrase, layout, "{source}");
        assert_eq!((line, column), position(source, needle), "{source}");
    }
    accept("struct S { @align(16) a: u32, @size(32) b: u32 }");
    accept("struct S { @size(4) a: u32, @align(4) b: u32 }");
    accept("struct S { @size(8) a: u32 }");
}

// TASK-1619: 実行時の長さの配列は最後のメンバーだけ。構造体に包んだものも置けない。
#[test]
fn struct_shape_rules() {
    let layout = struct_phrase();
    for source in [
        "struct S { a: array<u32>, b: u32 }",
        "struct S { a: array<u32>, b: array<u32> }",
        "struct T { a: array<u32> }\nstruct S { t: T, b: u32 }",
    ] {
        assert_eq!(reject(source).2, layout, "{source}");
    }
    accept("struct S { a: u32, b: array<u32> }");
    accept("struct S { a: array<vec4f, 3>, b: array<u32, 7> }");
}

// TASK-1619: 大きさの溢れは位置つきの固定の句で拒否する。
#[test]
fn struct_size_overflow() {
    let layout = struct_phrase();
    let source =
        "struct S {\n  a: array<array<vec4f, 65535>, 65535>,\n  b: array<u32, 4294967295>,\n}";
    let (_, _, phrase) = reject(source);
    assert!(phrase.ends_with("layout"), "{phrase}");
    assert_ne!(phrase, layout);
    accept("struct S { a: array<vec4f, 65535> }");
}

// TASK-1619: `var<storage>` はホストと共有できる型だけを置ける。
#[test]
fn storage_layout_rules() {
    reject(&format!("{GROUP}var<storage, read_write> s: bool;"));
    reject(&format!(
        "{GROUP}var<storage, read_write> s: array<bool, 2>;"
    ));
    reject(&format!(
        "struct S {{ a: u32, b: bool }}\n{GROUP}var<storage, read_write> s: S;"
    ));
    reject(&format!("{GROUP}var<storage, read_write> s: vec2<bool>;"));
    accept(&format!("{GROUP}var<storage, read_write> s: array<u32>;"));
    accept(&format!(
        "struct S {{ a: u32, b: vec3f, c: array<u32> }}\n{GROUP}var<storage, read_write> s: S;"
    ));
    // ホストと共有しない場所の `bool` は構造体のメンバーにできる。
    accept("struct S { a: bool, b: u32 }\nvar<private> p: S;");
    accept("struct S { @size(4) a: bool, @align(1) b: bool }\nvar<private> p: S;");
    reject("struct S { @size(1) a: bool, @size(0) b: u32 }\nvar<private> p: S;");
    reject("struct S { @align(3) a: bool }\nvar<private> p: S;");
}

// TASK-1619: `var<uniform>` は配列の stride とメンバーの offset が 16 の倍数。
#[test]
fn uniform_layout_rules() {
    let stride = reject(&format!("{GROUP}var<uniform> u: array<u32, 4>;")).2;
    assert!(stride.ends_with("array: layout"), "{stride}");
    reject(&format!("{GROUP}var<uniform> u: array<vec2f, 4>;"));
    reject(&format!("{GROUP}var<uniform> u: array<f32, 4>;"));
    let offset = reject(&format!(
        "struct In {{ a: f32 }}\nstruct S {{ a: u32, b: In }}\n{GROUP}var<uniform> u: S;"
    ))
    .2;
    assert!(offset.ends_with("struct: layout"), "{offset}");
    accept(&format!("{GROUP}var<uniform> u: array<vec4f, 4>;"));
    accept(&format!(
        "struct S {{ a: vec3f, b: f32, c: vec4f }}\n{GROUP}var<uniform> u: S;"
    ));
    accept(&format!(
        "struct S {{ a: vec4f, @align(16) b: u32 }}\n{GROUP}var<uniform> u: S;"
    ));
    // 大きさが決まらない型は置けない。
    reject(&format!("{GROUP}var<uniform> u: array<u32>;"));
}

// TASK-1619: `var<immediate>` は大きさが決まりホストと共有できる 16 ビットでない型。
#[test]
fn immediate_layout_rules() {
    reject("enable f16;\nvar<immediate> p: f16;");
    reject("enable f16;\nvar<immediate> p: vec2<f16>;");
    reject("var<immediate> p: array<u32>;");
    reject("var<immediate> p: bool;");
    accept("var<immediate> p: vec4f;");
    accept("struct S { a: u32, b: vec2f }\nvar<immediate> p: S;");
}

// TASK-1619: レイアウトの違反の位置。`@size`・`@align` は属性、ほかは宣言。
#[test]
fn layout_positions() {
    let source = "struct S {\n  a: u32,\n  @size(2) b: u32,\n}";
    let (line, column, _) = reject(source);
    assert_eq!((line, column), position(source, "@size"));
    let source = "struct S { a: bool }\n\n@group(0) @binding(0) var<storage, read_write> s: S;";
    let (line, column, _) = reject(source);
    assert_eq!((line, column), position(source, "@group"));
}

// TASK-1619: 異なる群の誤りが重なっても、診断は 1 件で最初の誤りだけを返す。
#[test]
fn single_diagnostic_across_groups() {
    for source in [
        "fn f() -> i32 { }\nfn g() { break; }\nstruct S { @size(1) a: u32 }",
        "struct S { @align(3) a: u32 }\nfn g(x: array<u32>) { let y = x[0]; }\nfn h() { continue; }",
        "var<function> a: u32;\nfn f() { var q: array<u32, 2>; let x = q[5]; }",
        "fn f(x: u32) { switch x { case 1: {} } }\nfn g() { var q: array<u32, 2>; let x = q[5]; }",
    ] {
        assert!(outcome(source).is_some(), "{source}");
    }
}

// TASK-1619: 識別子の綴りは、拒否の句・Display・Debug のどれにも出ない。
#[test]
fn no_spelling_in_failures() {
    for source in [
        "fn secret_name() -> i32 { }",
        "fn secret_name() { break; }",
        "fn secret_name(x: u32) { switch x { case 1: {} } }",
        "fn f() { var secret_name: array<u32, 2>; let x = secret_name[3]; }",
        "struct secret_name { @size(1) a: u32 }",
        "var<function> secret_name: u32;",
        "fn secret_name(a: array<u32>) {}",
    ] {
        let module = check_source(source).unwrap();
        let failure = validate(&module).map(|_| ()).expect_err(source);
        let ContractError::ArtifactRejected { reason, .. } = failure.to_contract_error() else {
            panic!("not a rejection");
        };
        assert!(!reason.contains("secret_name"), "{source}: {reason}");
        assert!(!failure.to_string().contains("secret_name"), "{source}");
        assert!(!format!("{failure:?}").contains("secret_name"), "{source}");
    }
}

// TASK-1619: 手数の上限が小さいと、群ごとに固定の句で拒否し、panic しない。
#[test]
fn small_budget_rejects() {
    for source in [
        "fn f() -> i32 { if true { return 1; } else { return 2; } }",
        "fn f() { var a: array<u32, 4>; let x = a[1] + a[2]; }",
        "struct S { a: u32, b: vec4f }\nfn f(c: bool) { switch 1 { case 1: {} default: {} } }",
        "var<private> p: u32;\nfn f(q: ptr<function, u32>) {}",
    ] {
        let module = check_source(source).unwrap();
        assert!(
            validate_with(&module, &Budget::with_limit(1 << 20)).is_ok(),
            "{source}"
        );
        let failure = validate_with(&module, &Budget::with_limit(0))
            .map(|_| ())
            .expect_err(source);
        let ContractError::ArtifactRejected { reason, .. } = failure.to_contract_error() else {
            panic!("not a rejection");
        };
        assert!(
            reason.ends_with(": too many validation steps"),
            "{source}: {reason}"
        );
    }
}

// TASK-1619: 入れ子が上限いっぱいの入力が、既定のスレッドのまま検証まで通る。
#[test]
fn deepest_nesting_validates() {
    let build = |n: usize| format!("fn f() {{ {}{} }}", "{".repeat(n), "}".repeat(n));
    let deepest = (1..=MAX_NESTING_DEPTH + 4)
        .take_while(|&n| check_source(&build(n)).is_ok())
        .last()
        .expect("some depth is accepted");
    assert!(deepest >= MAX_NESTING_DEPTH - 4, "{deepest}");
    let module = check_source(&build(deepest)).unwrap();
    assert!(validate(&module).is_ok());
    let build_ret = |n: usize| {
        format!(
            "fn f(c: bool) -> i32 {{ {}return 1;{} }}",
            "if c { ".repeat(n),
            " } else { return 2; }".repeat(n)
        )
    };
    let deepest = (1..=MAX_NESTING_DEPTH + 4)
        .take_while(|&n| check_source(&build_ret(n)).is_ok())
        .last()
        .expect("some depth is accepted");
    let module = check_source(&build_ret(deepest)).unwrap();
    assert!(validate(&module).is_ok());
}

// TASK-1619: 実行時の `f32` から整数への変換は、検証も拒否しない。
#[test]
fn runtime_float_to_integer_is_accepted() {
    accept("fn f() { let f = 3e9f; let i = i32(f); }");
    accept("fn f(p: f32) -> u32 { return u32(p); }");
    accept("fn f(p: f32) -> i32 { var v = p * 1e10; return i32(v); }");
    accept("fn f(p: vec2f) -> vec2<i32> { return vec2<i32>(p); }");
    accept("var<private> g: f32;\nfn f() -> u32 { return u32(g); }");
}

// TASK-1619: 定数式の範囲外の変換は、検証の前の段で拒否される。
#[test]
fn constant_conversion_out_of_range_stops_before_validation() {
    assert!(check_source("const c = i32(3000000000);").is_err());
    assert!(check_source("fn f() { let i = u32(-1); }").is_err());
}

const TEX: &str =
    "@group(0) @binding(0) var t: texture_2d<f32>;\n@group(0) @binding(1) var s: sampler;\n";
const TWO_BINDINGS: &str = "@group(0) @binding(0) var<uniform> a: vec4f;\n\
@group(0) @binding(0) var<storage, read> b: array<u32>;\n";
const MESH_HEAD: &str = "enable wgpu_mesh_shader;\n\
var<task_payload> p: vec4f;\n\
struct V { @builtin(position) pos: vec4f, @location(0) a: vec4f }\n\
struct P { @builtin(triangle_indices) t: vec3u, @location(1) @per_primitive b: vec4f }\n\
struct Out { @builtin(vertex_count) vc: u32, @builtin(primitive_count) pc: u32, @builtin(vertices) v: array<V, 3>, @builtin(primitives) p: array<P, 1> }\n\
var<workgroup> o: Out;\n";

/// `source` の拒否を `(行, 列, 句)` で照らし、`reason` の前置きが 1 回だけであることも確かめる。
fn reject_at(source: &str, needle: &str, phrase: &str) {
    let (line, column, found) = reject(source);
    assert_eq!((line, column), position(source, needle), "{source}");
    assert_eq!(found, phrase, "{source}");
    let ContractError::ArtifactRejected { reason, .. } = failure_of(source).to_contract_error()
    else {
        panic!("not a rejection: {source}");
    };
    assert_eq!(
        reason.matches(&format!("{line}:{column}")).count(),
        1,
        "{reason}"
    );
}

fn failure_of(source: &str) -> super::validate::ValidationFailure {
    let module = check_source(source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
    validate(&module).map(|_| ()).expect_err(source)
}

// TASK-1619: 宣言の型の規則の拒否は、`reason` の全文と宣言の位置で固定する。
#[test]
fn declaration_rule_positions() {
    reject_at(
        "fn g() {}\nvar<private> v: f16;",
        "f16",
        "language rule not satisfied: f16: enable f16",
    );
    reject_at(
        "var<private> a: atomic<u32>;",
        "atomic",
        "language rule not satisfied: atomic<u32>: address space",
    );
    reject_at(
        "@group(0) @binding(0) var<storage, write> a: array<u32>;",
        "array<u32>",
        "language rule not satisfied: storage: access mode",
    );
    reject_at(
        "@group(0) @binding(0) var q: acceleration_structure;",
        "acceleration_structure",
        "language rule not satisfied: acceleration_structure: enable wgpu_ray_query or wgpu_ray_tracing_pipeline",
    );
    reject_at(
        "var<task_payload> t: u32;",
        "u32",
        "language rule not satisfied: task_payload: enable wgpu_mesh_shader",
    );
    reject_at(
        "fn f() {\n    let a = 1.0h;\n}",
        "1.0h",
        "language rule not satisfied: f16: enable f16",
    );
}

// TASK-1619: 入口点から届かない宣言と、入口点のあるモジュールの中の届かない宣言にも規則が当たる。
#[test]
fn rules_reach_unused_declarations() {
    let f16 = "language rule not satisfied: f16: enable f16";
    for (source, needle) in [
        ("fn unused() { let a = 1.0h; }", "1.0h"),
        ("struct S { a: f16 }", "f16"),
        ("alias A = vec2<f16>;", "vec2<f16>"),
        ("var<private> v: f16;", "f16"),
        ("fn unused(a: f16) {}", "f16"),
    ] {
        reject_at(source, needle, f16);
        let with_entry = format!("{source}\n@compute @workgroup_size(1) fn e() {{}}");
        reject_at(&with_entry, needle, f16);
        if source.starts_with("fn unused()") {
            let reached = format!("{source}\n@compute @workgroup_size(1) fn e() {{ unused(); }}");
            reject_at(&reached, needle, f16);
        }
    }
    accept("enable f16;\nfn unused() { let a = 1.0h; }\n@compute @workgroup_size(1) fn e() {}");
}

// TASK-1619: 補助の関数を fragment と compute の両方から呼ぶと、fragment だけの語は拒否される。
#[test]
fn builtin_rules_across_stages() {
    let helper = format!(
        "{TEX}fn h() -> vec4f {{\n    return textureSample(t, s, vec2f(0.0));\n}}\n\
@fragment fn f() -> @location(0) vec4f {{ return h(); }}\n"
    );
    accept(&helper);
    let both = format!("{helper}@compute @workgroup_size(1) fn c() {{ _ = h(); }}");
    reject_at(
        &both,
        "textureSample",
        "language rule not satisfied: textureSample: stage",
    );
    reject_at(
        "fn h() -> f32 { return dpdx(1.0); }\n@compute @workgroup_size(1) fn c() { _ = h(); }",
        "dpdx",
        "language rule not satisfied: dpdx: stage",
    );
    accept("fn h() -> f32 { return dpdx(1.0); }\n@fragment fn f() { _ = h(); }");
    // `arrayLength` は届く・届かないにかかわらず拒否する。
    let array_length = "@group(0) @binding(0) var<storage, read_write> a: array<u32>;\n\
fn h() -> u32 { return arrayLength(&a); }";
    let phrase = "language item not accepted: arrayLength";
    reject_at(array_length, "arrayLength", phrase);
    let reached = format!("{array_length}\n@compute @workgroup_size(1) fn c() {{ _ = h(); }}");
    reject_at(&reached, "arrayLength", phrase);
    // subgroup・quad の値の語は fragment から届くと拒否し、compute からは規則の違反にならない。
    reject_at(
        "fn h() -> u32 { return subgroupAdd(1u); }\n@fragment fn f() { _ = h(); }",
        "subgroupAdd",
        "language rule not satisfied: subgroupAdd: stage",
    );
    reject_at(
        "fn h() -> u32 { return quadSwapX(1u); }\n@fragment fn f() { _ = h(); }",
        "quadSwapX",
        "language rule not satisfied: quadSwapX: stage",
    );
    accept(
        "enable subgroups;\nfn h() -> u32 { return subgroupAdd(1u); }\n@compute @workgroup_size(1) fn c() { _ = h(); }",
    );
    // 組み込みの名前を覆う利用者の関数は表に当てない。
    accept(
        "fn dpdx(x: f32) -> f32 { return x; }\n@compute @workgroup_size(1) fn c() { _ = dpdx(1.0); }",
    );
}

// TASK-1619: 資源の重なり・`var<immediate>`・`discard` は、入口点ごとに届くものだけを数える。
#[test]
fn entry_usage_across_entries() {
    let overlap = "entry point uses two resources with the same @group and @binding";
    let via_helper = format!(
        "{TWO_BINDINGS}fn h() -> u32 {{ return b[0]; }}\n\
@compute @workgroup_size(1) fn e() {{ _ = a; _ = h(); }}"
    );
    reject_at(&via_helper, "@group(0) @binding(0) var<storage", overlap);
    accept(&format!(
        "{TWO_BINDINGS}fn h() -> u32 {{ return b[0]; }}\n\
@compute @workgroup_size(1) fn e1() {{ _ = a; }}\n@compute @workgroup_size(1) fn e2() {{ _ = h(); }}"
    ));
    let imm = "enable immediate_address_space;\nvar<immediate> p: u32;\nvar<immediate> q: u32;\n";
    let two = format!(
        "{imm}fn h() -> u32 {{ return q; }}\n@compute @workgroup_size(1) fn e() {{ _ = p; _ = h(); }}"
    );
    reject_at(
        &two,
        "var<immediate> q",
        "entry point uses more than one immediate variable",
    );
    accept(&format!(
        "{imm}fn h() -> u32 {{ return q; }}\n\
@compute @workgroup_size(1) fn e1() {{ _ = p; }}\n@compute @workgroup_size(1) fn e2() {{ _ = h(); }}"
    ));
    let discard = "fn h2() { h1(); }\nfn h1() {\n    discard;\n}\n@fragment fn f() { h2(); }\n";
    accept(discard);
    reject_at(
        &format!("{discard}@vertex fn v() -> @builtin(position) vec4f {{ h2(); return vec4f(); }}"),
        "discard",
        "discard needs a fragment entry point",
    );
}

// TASK-1619: compute・頂点・fragment の入出力の誤りを、代表ごとに `reason` の全文と位置で固定する。
#[test]
fn entry_io_positions() {
    reject_at(
        "@fragment fn f(secret_name: vec4f) {}",
        "secret_name",
        "entry point input or output needs @location or @builtin",
    );
    reject_at(
        "@fragment fn f() -> vec4f { return vec4f(); }",
        "vec4f {",
        "entry point input or output needs @location or @builtin",
    );
    reject_at(
        "@fragment fn f(@location(0) a: bool) {}",
        "@location(0) a: bool",
        "type cannot be an entry point input or output",
    );
    reject_at(
        "@fragment fn f(@location(0) a: f32, @location(0) b: f32) {}",
        "@location(0) b",
        "@location is repeated in entry point inputs or outputs",
    );
    reject_at(
        "@fragment fn f(@builtin(position) a: vec4f, @builtin(position) b: vec4f) {}",
        "@builtin(position) b",
        "@builtin is repeated in entry point inputs or outputs",
    );
    reject_at(
        "@compute @workgroup_size(1) fn c(@location(0) a: f32) {}",
        "@location",
        "@location is not allowed for this shader stage",
    );
    reject_at(
        "@compute @workgroup_size(1) fn c() -> @builtin(position) vec4f { return vec4f(); }",
        "@builtin(position)",
        "compute entry point cannot have a return value",
    );
    reject_at(
        "@vertex fn v(@builtin(position) p: vec4f) -> @builtin(position) vec4f { return p; }",
        "@builtin(position) p:",
        "language rule not satisfied: position: direction",
    );
    reject_at(
        "@fragment fn f(@location(0) @interpolate(bogus) a: f32) {}",
        "@interpolate(bogus)",
        "declaration type is unavailable",
    );
    reject_at(
        "enable dual_source_blending;\nstruct O { @location(0) @blend_src(0) a: vec4f }",
        "O {",
        "@blend_src needs both index 0 and 1",
    );
    reject_at(
        "enable wgpu_mesh_shader;\nstruct O { @builtin(position) p: vec4f, @location(0) @per_primitive v: f32 }\n@vertex fn v() -> O { return O(); }",
        "@per_primitive",
        "@per_primitive is not allowed here",
    );
}

// TASK-1619: task・mesh・レイの入口点の誤りを、代表ごとに句と位置で固定する。
#[test]
fn mesh_and_ray_positions() {
    reject_at(
        "@task @workgroup_size(1) fn t() -> @builtin(mesh_task_size) vec3u { return vec3u(); }",
        "@task",
        "mesh shader stage needs enable wgpu_mesh_shader",
    );
    reject_at(
        "enable wgpu_mesh_shader;\n@task @workgroup_size(1) fn t() -> @builtin(mesh_task_size) vec3u { return vec3u(); }",
        "t()",
        "task entry point needs @payload",
    );
    reject_at(
        "enable wgpu_mesh_shader;\nvar<task_payload> p: vec4f;\n@task @payload(p) @workgroup_size(1) fn t() {}",
        "t() {}",
        "task entry point must return @builtin(mesh_task_size) vec3<u32>",
    );
    reject_at(
        "enable wgpu_mesh_shader;\nvar<task_payload> p: vec4f;\n@compute @payload(p) @workgroup_size(1) fn c() {}",
        "vec4f;",
        "language rule not satisfied: task_payload: stage",
    );
    let mesh = |from: &str, to: &str| {
        format!("{MESH_HEAD}@mesh(o) @payload(p) @workgroup_size(1) fn m() {{}}").replace(from, to)
    };
    reject_at(
        &mesh("var<workgroup> o: Out;", "var<private> o: Out;"),
        "@mesh",
        "@mesh needs a workgroup variable",
    );
    reject_at(
        &mesh("array<V, 3>", "array<V>"),
        "var<workgroup>",
        "type is not allowed in this address space",
    );
    reject_at(
        &mesh("@location(0) a: vec4f }", "a: vec4f }"),
        "a: vec4f }",
        "struct member of an entry point input or output needs @location or @builtin",
    );
    reject_at(
        &mesh("fn m() {}", "fn m(@location(0) a: f32) {}"),
        "@location(0) a: f32",
        "@location is not allowed for this shader stage",
    );
    reject_at(
        &format!(
            "{MESH_HEAD}@mesh(o) @payload(p) @workgroup_size(1) fn m() -> u32 {{ return 0; }}"
        ),
        "u32 {",
        "mesh entry point cannot have a return value",
    );
    let ray = "enable wgpu_ray_tracing_pipeline;\n";
    reject_at(
        "var<incoming_ray_payload> ip: f32;",
        "f32",
        "language rule not satisfied: incoming_ray_payload: enable wgpu_ray_tracing_pipeline",
    );
    reject_at(
        &format!("{ray}var<incoming_ray_payload> ip: f32;\n@ray_generation fn r() {{ _ = ip; }}"),
        "f32;",
        "language rule not satisfied: incoming_ray_payload: stage",
    );
    reject_at(
        &format!("{ray}@ray_generation fn r(@location(0) a: f32) {{}}"),
        "@location",
        "@location is not allowed for this shader stage",
    );
    reject_at(
        &format!("{ray}var<private> g: f32;\n@miss @incoming_payload(g) fn r() {{}}"),
        "@incoming_payload(g)",
        "@incoming_payload needs an incoming_ray_payload variable",
    );
}

// TASK-1619: 2 つの群の誤りが重なると、宣言の順に依らず呼び出しの順の早い側の 1 件だけが返る。
#[test]
fn first_error_order_across_groups() {
    const ATOMIC: &str = "language rule not satisfied: atomic<u32>: address space";
    let no_return = "fn f() -> i32 {}\n";
    let layout = "struct S { @size(1) a: u32 }\n";
    let f16 = "var<private> v: f16;\n";
    let atomic = "var<private> a: atomic<u32>;\n";
    let dpdx = "@compute @workgroup_size(1) fn c() { _ = dpdx(1.0); }\n";
    let overlap = format!("{TWO_BINDINGS}@fragment fn e() {{ _ = a; _ = b[0]; }}\n");
    let io = "@fragment fn g(secret_name: vec4f) {}\n";
    // 制御の流れ < 宣言の受理の規則。
    reject_at(&format!("{no_return}{f16}"), "f()", NO_RETURN);
    reject_at(&format!("{f16}{no_return}"), "f()", NO_RETURN);
    // レイアウト < 宣言の受理の規則。
    let size = "language rule not satisfied: struct: layout";
    reject_at(&format!("{layout}{f16}"), "@size", size);
    reject_at(&format!("{f16}{layout}"), "@size", size);
    // 宣言の受理の規則 < 入口点の入出力。
    reject_at(&format!("{atomic}{io}"), "atomic", ATOMIC);
    reject_at(&format!("{io}{atomic}"), "atomic", ATOMIC);
    // 本体の組み込み関数 < 資源の使い方。
    let source = format!(
        "{TWO_BINDINGS}@compute @workgroup_size(1) fn c() {{ _ = a; _ = b[0]; _ = dpdx(1.0); }}"
    );
    reject_at(&source, "dpdx", "language rule not satisfied: dpdx: stage");
    let source =
        format!("{dpdx}{TWO_BINDINGS}@compute @workgroup_size(1) fn e() {{ _ = a; _ = b[0]; }}");
    reject_at(&source, "dpdx", "language rule not satisfied: dpdx: stage");
    // 資源の使い方 < 入口点の入出力。
    let usage = "entry point uses two resources with the same @group and @binding";
    let source = format!("{overlap}{io}");
    reject_at(&source, "@group(0) @binding(0) var<storage", usage);
    let source = format!("{io}{overlap}");
    reject_at(&source, "@group(0) @binding(0) var<storage", usage);
    // 添字の範囲 < 資源の使い方。
    let index = "fn h() { var q: array<u32, 2>; let x = q[5]; }\n";
    let source = format!("{TWO_BINDINGS}@fragment fn e() {{ _ = a; _ = b[0]; }}\n{index}");
    let (line, column, _) = reject(&source);
    assert_eq!((line, column), position(&source, "[5]"));
}

// TASK-1619: 受理の規則・入口点の群の拒否も、診断は 1 件で、位置の前置きと文言が一致し、綴りを載せない。
#[test]
fn rule_failures_have_one_diagnostic_and_no_spelling() {
    let mesh = format!("{MESH_HEAD}@mesh(o) @payload(p) @workgroup_size(1) fn m() {{}}")
        .replace("@location(0) a: vec4f }", "secret_name: vec4f }");
    let two = TWO_BINDINGS.replace("var<storage, read> b", "var<storage, read> secret_name");
    for source in [
        "struct secret_name { a: f16 }".to_string(),
        "var<private> secret_name: atomic<u32>;".to_string(),
        "fn secret_name() -> f32 { return dpdx(1.0); }\n@compute @workgroup_size(1) fn c() { _ = secret_name(); }".to_string(),
        format!("{two}@compute @workgroup_size(1) fn e() {{ _ = a; _ = secret_name[0]; }}"),
        "enable immediate_address_space;\nvar<immediate> p: u32;\nvar<immediate> secret_name: u32;\n@compute @workgroup_size(1) fn e() { _ = p; _ = secret_name; }".to_string(),
        "fn secret_name() { discard; }\n@compute @workgroup_size(1) fn c() { secret_name(); }".to_string(),
        "@fragment fn f(secret_name: vec4f) {}".to_string(),
        "@compute @workgroup_size(1) fn secret_name(@location(0) a: f32) {}".to_string(),
        mesh,
        "enable wgpu_ray_tracing_pipeline;\nvar<private> secret_name: f32;\n@miss @incoming_payload(secret_name) fn r() {}".to_string(),
    ] {
        let failure = failure_of(&source);
        let ContractError::ArtifactRejected { reason, .. } = failure.to_contract_error() else {
            panic!("not a rejection: {source}");
        };
        let [diagnostic] = failure.diagnostics() else {
            panic!("{source}: {:?}", failure.diagnostics());
        };
        let location = diagnostic.location.expect("location");
        let prefix = format!("{}:{}: ", location.line, location.column);
        assert_eq!(reason.strip_prefix(&prefix), Some(diagnostic.message.as_str()), "{source}");
        assert!(reason.len() <= 128, "{reason}");
        for text in [
            reason,
            failure.to_string(),
            format!("{failure:?}"),
            diagnostic.message.clone(),
        ] {
            assert!(!text.contains("secret_name"), "{source}: {text}");
        }
    }
}

// TASK-1619: 手数の上限が小さいと、群ごとに固定の句で位置つきに拒否し、panic せず、ある上限から受理する。
#[test]
fn small_budget_rejects_rule_groups() {
    let mesh = format!("{MESH_HEAD}@mesh(o) @payload(p) @workgroup_size(1) fn m() {{}}");
    for source in [
        "enable f16;\nvar<private> v: f16;\nfn f() { let a = vec2h(1h); }".to_string(),
        format!(
            "{TEX}fn h() -> vec4f {{ return textureSample(t, s, vec2f(0.0)); }}\n\
@fragment fn f() -> @location(0) vec4f {{ return h(); }}"
        ),
        format!("{TWO_BINDINGS}@compute @workgroup_size(1) fn e() {{ _ = a; }}"),
        "@fragment fn f(@location(0) a: vec4f) -> @location(0) vec4f { return a; }".to_string(),
        mesh,
    ] {
        let module = check_source(&source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
        let mut first_ok = None;
        for n in 0..20_000 {
            match validate_with(&module, &Budget::with_limit(n)) {
                Ok(_) => {
                    first_ok = Some(n);
                    break;
                }
                Err(failure) => {
                    let ContractError::ArtifactRejected { reason, .. } =
                        failure.to_contract_error()
                    else {
                        panic!("not a rejection: {source}");
                    };
                    assert!(
                        reason.ends_with(": too many validation steps"),
                        "{source}: {reason}"
                    );
                    let mut parts = reason.splitn(3, ':');
                    assert!(parts.next().unwrap().parse::<u32>().is_ok(), "{reason}");
                    assert!(parts.next().unwrap().parse::<u32>().is_ok(), "{reason}");
                }
            }
        }
        let first_ok = first_ok.unwrap_or_else(|| panic!("never accepted: {source}"));
        assert!(first_ok > 0, "{source}");
        assert!(
            validate_with(&module, &Budget::with_limit(first_ok + 1)).is_ok(),
            "{source}"
        );
    }
}

/// 受理される最大の `n`（`1..=limit` の範囲）。
fn deepest_accepted(limit: usize, build: impl Fn(usize) -> String) -> usize {
    (1..=limit)
        .take_while(|&n| check_source(&build(n)).is_ok())
        .last()
        .expect("some depth is accepted")
}

// TASK-1619: 深い型の鎖と呼び出しの鎖が、既定の試験のスレッドのまま受理の規則と資源の検証まで通る。
#[test]
fn deep_rule_inputs_validate() {
    let structs = |n: usize| {
        let mut source = String::from("struct S0 { a: u32 }\n");
        for i in 1..n {
            source.push_str(&format!("struct S{i} {{ a: S{} }}\n", i - 1));
        }
        source.push_str(&format!("var<private> v: S{};\n", n - 1));
        source
    };
    let deepest = deepest_accepted(MAX_REFERENCE_DEPTH + 4, structs);
    assert!(deepest >= MAX_REFERENCE_DEPTH - 4, "{deepest}");
    accept(&structs(deepest));
    let arrays = |n: usize| {
        format!(
            "var<private> v: {}u32{};\n",
            "array<".repeat(n),
            ", 1>".repeat(n)
        )
    };
    let deepest = deepest_accepted(MAX_NESTING_DEPTH + 4, arrays);
    assert!(deepest >= MAX_NESTING_DEPTH - 4, "{deepest}");
    accept(&arrays(deepest));
    let calls = |n: usize| {
        let mut source = String::from("fn h0() {\n    discard;\n}\n");
        for i in 1..n {
            source.push_str(&format!("fn h{i}() {{ h{}(); }}\n", i - 1));
        }
        source.push_str(&format!("@fragment fn f() {{ h{}(); }}\n", n - 1));
        source
    };
    let deepest = deepest_accepted(MAX_REFERENCE_DEPTH + 4, calls);
    assert!(deepest >= MAX_REFERENCE_DEPTH - 4, "{deepest}");
    let source = calls(deepest);
    accept(&source);
    let source = format!(
        "{source}@compute @workgroup_size(1) fn c() {{ h{}(); }}\n",
        deepest - 1
    );
    reject_at(&source, "discard", "discard needs a fragment entry point");
}

// ART-178
#[test]
fn runtime_indices_are_accepted() {
    for source in [
        "fn f(i: u32) -> f32 { var a: array<f32, 4>; return a[i]; }",
        "fn f(i: u32) -> f32 { var v = vec4f(); return v[i]; }",
        "fn f(i: u32, j: u32) -> f32 { var m: mat4x4f; return m[i][j]; }",
        "fn f(i: u32, j: u32) -> f32 { var m: mat3x3f; return m[i * 2u % 3u][j + 1u - 1u]; }",
        "fn f(i: u32) -> f32 { var a: array<f32, 4>; let p = &a; return (*p)[i]; }",
        "fn f(i: u32) -> f32 { var a: array<f32, 4>; let p = &a; return p[i]; }",
        "fn f(i: u32) { var a: array<u32, 4>; a[i] = 1u; a[i + 1u] += 2u; }",
        "fn f() -> f32 { var i = 2u; var a: array<f32, 4>; i = i + 1u; return a[i]; }",
        "struct S { a: array<f32, 8>, n: u32 }\nfn f(s: S, i: u32) -> f32 { return s.a[i]; }",
        "struct S { a: array<f32, 8> }\nfn f(i: u32) { var s: S; s.a[i] = 1.0; }",
        "var<private> a: array<u32, 4>;\nfn f(i: u32) -> u32 { return a[i]; }",
        "@group(0) @binding(0) var<storage, read_write> a: array<u32>;\nfn f(i: u32) { a[i] = a[i + 1u]; }",
        "@group(0) @binding(0) var<storage, read> a: array<u32>;\n@compute @workgroup_size(1) fn c(@builtin(global_invocation_id) g: vec3u) { _ = a[g.x]; }",
        "var<workgroup> w: array<u32, 4>;\nfn f(i: u32) { w[i] = 1u; }",
        "var<workgroup> w: array<u32, 4>;\nvar<workgroup> s: array<u32, 64>;\n\
        @compute @workgroup_size(64) fn c(@builtin(local_invocation_index) i: u32) { s[i] = w[i % 4u]; }",
    ] {
        accept(source);
    }
}

// ART-178
#[test]
fn runtime_division_by_zero_is_accepted() {
    for source in [
        "fn f(a: i32, d: i32) -> i32 { return a / d; }",
        "fn f(a: u32, d: u32) -> u32 { return a % d; }",
        "fn f(a: f32, d: f32) -> f32 { return a / d; }",
        "fn f(a: f32, d: f32) -> f32 { return a % d; }",
        "fn f(a: vec3f, d: vec3f) -> vec3f { return a / d; }",
        "fn f(a: vec2<i32>, d: i32) -> vec2<i32> { return a / d; }",
        "fn f(a: vec2<u32>, d: vec2<u32>) -> vec2<u32> { return a % d; }",
        "fn f(a: i32) -> i32 { var d = 0; d = d + a; return 1 / d; }",
        "fn f(a: i32) -> i32 { var d = 0; return a % d; }",
        "var<private> d: u32;\nfn f(a: u32) -> u32 { return a / d; }",
        "@group(0) @binding(0) var<uniform> d: u32;\nfn f(a: u32) -> u32 { return a % d; }",
        "fn f(a: u32, d: u32) -> u32 { var x = a; x /= d; x %= d; return x; }",
        "fn f(a: i32, d: i32) { var x = a; x /= d; x %= d; }",
        "@group(0) @binding(0) var<uniform> d: u32;\n\
        @compute @workgroup_size(1) fn c() { var x = 8u; x /= d; x %= d; }",
        "@fragment fn f(@location(0) @interpolate(flat) d: u32) -> @location(0) vec4f { return vec4f(f32(8u / d)); }",
    ] {
        accept(source);
    }
}

// ART-178
#[test]
fn unbounded_loops_are_accepted() {
    for source in [
        "fn f() { loop {} }",
        "fn f() { while true {} }",
        "fn f() { for (;;) {} }",
        "fn f() { loop { continuing {} } }",
        "fn f() { var i = 0u; loop { i++; } }",
        "fn f(n: u32) { var i = 0u; loop { i++; continuing { break if i >= n; } } }",
        "fn f(n: u32) { for (var i = 0u; i < n; i++) {} }",
        "fn f(n: u32) { var i = 0u; while i < n { i++; } }",
        "fn f() -> i32 { loop {} }",
        "fn f(c: bool) -> i32 { while c { } loop {} }",
        "@compute @workgroup_size(1) fn c() { loop {} }",
        "@fragment fn f() { for (;;) {} }",
    ] {
        accept(source);
    }
}

const MESH_PIPELINE: &str = "enable wgpu_mesh_shader;\n\
    var<task_payload> p: vec4f;\n\
    struct V { @builtin(position) pos: vec4f, @location(0) a: vec4f }\n\
    struct P { @builtin(triangle_indices) t: vec3u, @location(1) @per_primitive b: vec4f }\n\
    struct Out { @builtin(vertex_count) vc: u32, @builtin(primitive_count) pc: u32, @builtin(vertices) v: array<V, 3>, @builtin(primitives) p: array<P, 1> }\n\
    var<workgroup> o: Out;\n\
    @task @payload(p) @workgroup_size(1) fn t() -> @builtin(mesh_task_size) vec3u { return vec3u(); }\n\
    @mesh(o) @payload(p) @workgroup_size(1) fn m() {}\n\
    @fragment fn f(@location(0) a: vec4f, @location(1) @per_primitive b: vec4f) {}\n";

const COMPUTE_MODULE: &str = "\
struct Params { scale: vec3f, k: f32, base: vec4f }\n\
struct Item { a: f32, b: u32 }\n\
struct Tail { n: u32, data: array<u32> }\n\
@group(0) @binding(0) var<uniform> params: Params;\n\
@group(0) @binding(1) var<storage, read> items: array<Item>;\n\
@group(0) @binding(2) var<storage, read_write> tail: Tail;\n\
@group(0) @binding(3) var<storage, read_write> counter: atomic<u32>;\n\
@group(0) @binding(4) var tex: texture_2d<f32>;\n\
@group(0) @binding(5) var out_tex: texture_storage_2d<rgba8unorm, write>;\n\
var<workgroup> w: array<u32, 64>;\n\
var<private> acc: f32;\n\
fn helper(x: f32, d: f32) -> f32 { return sqrt(abs(x)) / d; }\n\
@compute @workgroup_size(64)\n\
fn main(@builtin(global_invocation_id) g: vec3u, @builtin(local_invocation_index) l: u32) {\n\
    var i = g.x;\n\
    loop {\n\
        if i >= tail.n { break; }\n\
        tail.data[i] = tail.data[i] + u32(items[i].a) / max(items[i].b, 1u);\n\
        w[l] = tail.data[i];\n\
        _ = atomicAdd(&counter, 1u);\n\
        acc = acc + helper(params.k, params.scale.x);\n\
        i += 64u;\n\
    }\n\
    let c = textureLoad(tex, vec2<i32>(i32(g.x), 0), 0);\n\
    _ = textureDimensions(tex);\n\
    textureStore(out_tex, vec2<i32>(i32(g.x), 0), c * params.base);\n\
}\n";

const RENDER_MODULE: &str = "\
struct VOut { @builtin(position) pos: vec4f, @location(0) uv: vec2f, @location(1) @interpolate(flat) id: u32 }\n\
@group(0) @binding(0) var tex: texture_2d<f32>;\n\
@group(0) @binding(1) var samp: sampler;\n\
@vertex fn vs(@builtin(vertex_index) vi: u32, @location(0) p: vec2f) -> VOut {\n\
    var o: VOut;\n\
    o.pos = vec4f(p, 0.0, 1.0);\n\
    o.uv = p * 0.5 + vec2f(0.5);\n\
    o.id = vi;\n\
    return o;\n\
}\n\
@fragment fn fs(v: VOut, @builtin(front_facing) ff: bool) -> @location(0) vec4f {\n\
    if v.id == 7u { discard; }\n\
    let c = textureSample(tex, samp, v.uv);\n\
    let g = dpdx(v.uv.x);\n\
    return select(c, vec4f(g), ff);\n\
}\n";

// TASK-1619: 制御の流れの有効な入力を通す。
#[test]
fn valid_control_flow_is_accepted() {
    for source in [
        "fn f(n: u32) { for (var i = 0u; i < n; i++) { for (var j = 0u; j < n; j++) { if j == 1u { continue; } if i == 2u { break; } } } }",
        "fn f(n: u32) { var i = 0u; loop { if i > n { break; } i++; continuing { break if i > 3u; } } }",
        "fn f(n: u32) { var i = 0u; loop { i++; continuing { break if i >= n; } } }",
        "fn f(x: u32) -> u32 { switch x { case 1u: { return 1u; } default: { return 0u; } case 2u, 3u: { return 2u; } } }",
        "fn f(x: u32) { switch x { case 1u: { } default: { } case 2u: { } } }",
        "fn f(x: i32, c: bool) -> i32 { if c { if x > 0 { return 1; } else { return 2; } } else { switch x { default: { return 3; } } } }",
        "fn f(c: bool) -> i32 { if c { return 1; } else if !c { return 2; } else { return 3; } }",
        "fn f(n: u32) { for (var i = 0u; i < n; i++) { switch i { case 0u: { continue; } default: { break; } } } }",
    ] {
        accept(source);
    }
}

// TASK-1619: 関数の型とモジュールの `var` の有効な入力を通す。
#[test]
fn valid_functions_and_module_vars_are_accepted() {
    for source in [
        "fn f(p: ptr<function, f32>) { *p = 1.0; }\nfn g() { var x = 0.0; f(&x); }",
        "var<private> v: f32;\nfn f(p: ptr<private, f32>) { *p = 2.0; }\nfn g() { f(&v); }",
        "struct S { a: f32, b: vec2f }\nfn f() -> S { return S(1.0, vec2f()); }",
        "@group(0) @binding(0) var<uniform> u: vec4f;\n@group(0) @binding(1) var<storage, read> s: array<u32>;\n@group(1) @binding(0) var<storage, read_write> r: array<u32>;\n\
        @compute @workgroup_size(1) fn c() { r[0] = s[0] + u32(u.x); }",
        "var<private> p: f32 = 1.5;\nvar<workgroup> w: array<u32, 8>;\n@compute @workgroup_size(1) fn c() { _ = p; _ = w[0]; }",
    ] {
        accept(source);
    }
}

// TASK-1619: レイアウトの規則を満たす有効な入力を通す。
#[test]
fn valid_layouts_are_accepted() {
    for source in [
        "struct S { a: vec3f, b: f32, c: vec4f }\n@group(0) @binding(0) var<uniform> u: S;\n@compute @workgroup_size(1) fn c() { _ = u; }",
        "struct S { @align(16) a: f32, @size(16) b: f32 }\n@group(0) @binding(0) var<uniform> u: S;\n@compute @workgroup_size(1) fn c() { _ = u; }",
        "struct S { a: array<vec4f, 4>, @align(16) b: f32 }\n@group(0) @binding(0) var<uniform> u: S;\n@compute @workgroup_size(1) fn c() { _ = u; }",
        "struct S { a: f32, b: vec3f }\n@group(0) @binding(0) var<storage, read> s: array<S>;\n@compute @workgroup_size(1) fn c() { _ = s[0]; }",
        "struct S { n: u32, d: array<vec4f> }\n@group(0) @binding(0) var<storage, read_write> s: S;\n@compute @workgroup_size(1) fn c() { s.d[0] = vec4f(); }",
    ] {
        accept(source);
    }
}

// TASK-1619: 型と空間の有効な入力を通す。
#[test]
fn valid_types_and_spaces_are_accepted() {
    for source in [
        "@group(0) @binding(0) var a: texture_2d<f32>;\n@group(0) @binding(1) var b: texture_cube<f32>;\n@group(0) @binding(2) var c: texture_depth_2d;\n\
        @group(0) @binding(3) var d: sampler;\n@group(0) @binding(4) var e: sampler_comparison;\n@group(0) @binding(5) var f: texture_storage_2d<rgba8unorm, read_write>;\n\
        @compute @workgroup_size(1) fn m() { _ = a; _ = b; _ = c; _ = d; _ = e; _ = f; }",
        "@group(0) @binding(0) var<storage, read_write> a: atomic<u32>;\nvar<workgroup> b: atomic<u32>;\n\
        @compute @workgroup_size(1) fn c() { atomicStore(&a, 1u); atomicStore(&b, 2u); }",
        "enable f16;\nvar<private> v: f16;\nfn f(x: f16) -> f16 { return x + v; }",
        "enable f16;\nvar<private> v: vec3<f16>;\nfn f() -> vec3<f16> { return v * 2h; }",
    ] {
        accept(source);
    }
}

// TASK-1619: 組み込み関数の有効な入力を通す。
#[test]
fn valid_builtin_calls_are_accepted() {
    for source in [
        "@compute @workgroup_size(1) fn c() { var x = 1.0; x = sin(x) + cos(x) + sqrt(x) + clamp(x, 0.0, 1.0) + max(x, 2.0) + pow(x, 2.0); }",
        "@group(0) @binding(0) var<storage, read_write> a: atomic<u32>;\n@compute @workgroup_size(1) fn c() { _ = atomicAdd(&a, 1u); _ = atomicLoad(&a); }",
        "@group(0) @binding(0) var t: texture_2d<f32>;\n@group(0) @binding(1) var o: texture_storage_2d<rgba8unorm, write>;\n\
        @compute @workgroup_size(1) fn c() { let d = textureDimensions(t); textureStore(o, vec2<i32>(0, 0), textureLoad(t, vec2<i32>(0, 0), 0)); _ = d; }",
        "@group(0) @binding(0) var t: texture_2d<f32>;\n@group(0) @binding(1) var s: sampler;\n\
        @fragment fn f(@location(0) uv: vec2f) -> @location(0) vec4f { return textureSample(t, s, uv) * dpdx(uv.x); }",
    ] {
        accept(source);
    }
}

// TASK-1619: 入口点の資源の使い方の有効な入力を通す。
#[test]
fn valid_resource_usage_is_accepted() {
    for source in [
        "@group(0) @binding(0) var<uniform> a: vec4f;\n@group(0) @binding(1) var<storage, read> b: array<u32>;\n\
        @compute @workgroup_size(1) fn c() { _ = a; _ = b[0]; }",
        "@group(0) @binding(0) var<uniform> a: vec4f;\n\
        @compute @workgroup_size(1) fn c() { _ = a; }\n@fragment fn f() { _ = a; }",
        "enable wgpu_immediates;\nstruct I { a: u32 }\nvar<immediate> i: I;\n\
        @compute @workgroup_size(1) fn c() { _ = i.a; }\n@fragment fn f() { _ = i.a; }",
        "fn h() { discard; }\n@fragment fn f() { h(); }",
    ] {
        accept(source);
    }
}

// TASK-1619: 入口点の入出力の有効な入力を通す。
#[test]
fn valid_entry_io_is_accepted() {
    for source in [
        "struct O { @builtin(position) p: vec4f, @location(0) @interpolate(flat) n: u32 }\n\
        @vertex fn v() -> O { return O(); }\n@fragment fn f(i: O) {}",
        "@fragment fn f(@builtin(front_facing) ff: bool) -> @location(0) vec4f { return vec4f(); }",
        "@compute @workgroup_size(4) fn c(@builtin(local_invocation_id) l: vec3u, @builtin(workgroup_id) w: vec3u, @builtin(num_workgroups) n: vec3u) {}",
        "enable dual_source_blending;\nstruct O { @location(0) @blend_src(0) a: vec4f, @location(0) @blend_src(1) b: vec4f }\n\
        @fragment fn f() -> O { return O(); }",
    ] {
        accept(source);
    }
}

// TASK-1619: mesh とレイの入口点の有効な入力を通す。
#[test]
fn valid_mesh_and_ray_entries_are_accepted() {
    accept(MESH_PIPELINE);
    accept(
        "enable wgpu_ray_tracing_pipeline;\nvar<incoming_ray_payload> ip: f32;\n\
        @ray_generation fn r(@builtin(ray_invocation_id) i: vec3u) {}\n\
        @miss @incoming_payload(ip) fn m(@builtin(world_ray_origin) o: vec3f) {}\n\
        @closest_hit @incoming_payload(ip) fn c(@builtin(instance_index) i: u32) {}",
    );
}

// TASK-1619: 群をまたぐ compute と描画の 1 モジュールを通す。
#[test]
fn valid_whole_modules_are_accepted() {
    accept(COMPUTE_MODULE);
    accept(RENDER_MODULE);
}
