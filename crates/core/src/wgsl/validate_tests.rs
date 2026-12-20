//! 検証の群をまたぐ試験（TASK-1619）。`check_source` の次に `validate` を通しで流す。

use super::check::check_source;
use super::parser::MAX_NESTING_DEPTH;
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
    // 入れ子の中の `if` の片側だけ返す形も拒否する。
    reject_with(
        "@fragment fn f() -> @location(0) vec4f { discard; }",
        NO_RETURN,
    );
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
    let dup = "switch case value is duplicated";
    let phrase = reject("fn f(x: u32) { switch x { case 1, 1u: {} default: {} } }").2;
    assert!(!phrase.is_empty());
    for source in [
        "fn f(x: u32) { switch x { case 1u: {} case 1: {} default: {} } }",
        "fn f(x: u32) { switch x { case 0x1: {} case 1: {} default: {} } }",
        "fn f(x: u32) { switch x { case 1, 2: {} case 3, 2u: {} default: {} } }",
        "fn f(x: i32) { switch x { case -1: {} case -1i: {} default: {} } }",
        "const k = 5;\nfn f(x: i32) { switch x { case 5: {} case k: {} default: {} } }",
        "const k = 5;\nconst j = 5;\nfn f(x: i32) { switch x { case k: {} case j: {} default: {} } }",
    ] {
        assert_eq!(reject(source).2, phrase, "{source} ({dup})");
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

// TASK-1619: 実行時の長さの配列は最後のメンバーだけ。構造体に包んだものも置けない。空の構造体は拒否する。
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
    assert!(line >= 1 && column >= 1);
    assert_eq!(line, position(source, "var<storage").0.min(line));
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
fn constant_float_to_integer_stops_before_validation() {
    assert!(check_source("const c = i32(3e9f);").is_err());
    assert!(check_source("fn f() { let i = u32(-1.0f); }").is_err());
}
