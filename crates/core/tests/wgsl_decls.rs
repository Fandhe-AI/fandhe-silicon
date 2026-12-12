//! WGSL の宣言・属性・指示の受理を外の crate から入力ごとに確かめる統合テスト（TASK-1617）。
//!
//! feature `wgsl` が要る。機材は要らない。

use fandhe_silicon_core::wgsl::ast::{
    Attribute, Declaration, Directive, ExpressionKind, FunctionDecl, Literal, TranslationUnit,
};
use fandhe_silicon_core::wgsl::lexer::NumberKind;
use fandhe_silicon_core::wgsl::parse_source;
use fandhe_silicon_core::wgsl::parser;
use fandhe_silicon_core::wgsl::span::Span;

/// 受理して構文木を返す。公開の 2 つの入口が同じ木を返すことも確かめる。
fn unit(src: &str) -> TranslationUnit {
    let u = parse_source(src).expect("parse_source should succeed");
    assert_eq!(parser::parse(src).expect("parse should succeed"), u);
    u
}

fn sp(span: Span, src: &str) -> &str {
    let start = span.offset as usize;
    &src[start..start + span.length as usize]
}

fn names<'a>(attrs: &[Attribute], src: &'a str) -> Vec<&'a str> {
    attrs
        .iter()
        .map(|a| a.name.text(src).expect("attribute name"))
        .collect()
}

fn func(src: &str) -> FunctionDecl {
    let mut u = unit(src);
    assert_eq!(u.declarations.len(), 1);
    match u.declarations.remove(0) {
        Declaration::Function(f) => f,
        other => panic!("expected function, got {other:?}"),
    }
}

fn one_decl(src: &str) -> Declaration {
    let mut u = unit(src);
    assert_eq!(u.declarations.len(), 1);
    u.declarations.remove(0)
}

fn ext_names<'a>(d: &Directive, src: &'a str) -> Vec<&'a str> {
    let (Directive::Enable(l) | Directive::Requires(l)) = d else {
        panic!("expected enable/requires, got {d:?}");
    };
    l.names.iter().map(|n| n.text(src).unwrap()).collect()
}

// TASK-1617（ART-177）: `enable` の指示は拡張名の並びを持ち、末尾の `,` を許す。
#[test]
fn enable_directive() {
    let src = "enable f16;";
    let u = unit(src);
    assert!(u.declarations.is_empty());
    assert_eq!(u.directives.len(), 1);
    assert!(matches!(u.directives[0], Directive::Enable(_)));
    assert_eq!(ext_names(&u.directives[0], src), ["f16"]);
    let Directive::Enable(l) = &u.directives[0] else {
        unreachable!()
    };
    assert_eq!(sp(l.span, src), "enable f16;");

    let src = "enable f16, clip_distances,;";
    let u = unit(src);
    assert_eq!(ext_names(&u.directives[0], src), ["f16", "clip_distances"]);
    assert!(u.declarations.is_empty());
}

// TASK-1617（ART-177）: `requires` の指示は名前の並びを持つ。
#[test]
fn requires_directive() {
    let src = "requires readonly_and_readwrite_storage_textures;";
    let u = unit(src);
    assert!(matches!(u.directives[0], Directive::Requires(_)));
    assert_eq!(
        ext_names(&u.directives[0], src),
        ["readonly_and_readwrite_storage_textures"]
    );

    let src = "requires a, b, c;";
    let u = unit(src);
    assert_eq!(ext_names(&u.directives[0], src), ["a", "b", "c"]);
}

// TASK-1617（ART-177）: 指示は書いた順に並び、その後に宣言が続く。指示の後の空の `;` は木に出ない。
#[test]
fn directives_then_declarations() {
    let src = "enable f16;\nrequires pointer_composite_access;\ndiagnostic(off, derivative_uniformity);\n;\nfn f() {}";
    let u = unit(src);
    assert_eq!(u.directives.len(), 3);
    assert!(matches!(u.directives[0], Directive::Enable(_)));
    assert!(matches!(u.directives[1], Directive::Requires(_)));
    let Directive::Diagnostic(d) = &u.directives[2] else {
        panic!("expected diagnostic");
    };
    assert_eq!(d.severity.text(src), Some("off"));
    assert_eq!(d.rule.text(src), Some("derivative_uniformity"));
    assert!(d.rule_member.is_none());
    assert_eq!(u.declarations.len(), 1);
    assert!(matches!(u.declarations[0], Declaration::Function(_)));

    let src = "diagnostic(warning, foo.bar);";
    let u = unit(src);
    let Directive::Diagnostic(d) = &u.directives[0] else {
        panic!("expected diagnostic");
    };
    assert_eq!(d.severity.text(src), Some("warning"));
    assert_eq!(d.rule.text(src), Some("foo"));
    assert_eq!(
        d.rule_member.as_ref().and_then(|m| m.text(src)),
        Some("bar")
    );
}

// TASK-1617（ART-177）: シェーダー段の属性は引数なし（`mesh` と `workgroup_size` は引数つき）で関数に付く。
#[test]
fn shader_stage_attributes() {
    let cases: [(&str, &[&str]); 5] = [
        (
            "@compute @workgroup_size(64) fn main() {}",
            &["compute", "workgroup_size"],
        ),
        ("@vertex fn vs() {}", &["vertex"]),
        ("@fragment fn fs() {}", &["fragment"]),
        (
            "@task @workgroup_size(1) fn ts() {}",
            &["task", "workgroup_size"],
        ),
        (
            "@mesh(mesh_out) @workgroup_size(32) fn ms() {}",
            &["mesh", "workgroup_size"],
        ),
    ];
    for (src, expected) in cases {
        let f = func(src);
        assert_eq!(names(&f.attributes, src), expected, "{src}");
        assert_eq!(f.span.offset, 0, "{src}");
        assert_eq!(sp(f.span, src), src, "{src}");
    }

    let src = "@compute @workgroup_size(64) fn main() {}";
    let f = func(src);
    assert!(f.attributes[0].arguments.is_none());
    assert_eq!(sp(f.attributes[0].span, src), "@compute");
    let args = f.attributes[1].arguments.as_ref().expect("arguments");
    assert_eq!(args.len(), 1);
    assert!(matches!(
        args[0].kind,
        ExpressionKind::Literal(Literal::Number(NumberKind::AbstractInt))
    ));
    assert_eq!(sp(f.attributes[1].span, src), "@workgroup_size(64)");

    let src = "@mesh(mesh_out) @workgroup_size(32) fn ms() {}";
    let f = func(src);
    let args = f.attributes[0].arguments.as_ref().expect("arguments");
    assert_eq!(args.len(), 1);
    assert_eq!(args[0].text(src), Some("mesh_out"));
    assert_eq!(sp(f.attributes[0].span, src), "@mesh(mesh_out)");
}

// TASK-1617（ART-177）: 入出力の属性は仮引数と戻り値に載る。
#[test]
fn io_attributes_on_parameters_and_returns() {
    let src = "@vertex fn vs(@builtin(vertex_index) i: u32, @location(0) @interpolate(flat) c: u32) -> @builtin(position) vec4<f32> { return v; }";
    let f = func(src);
    assert_eq!(f.parameters.len(), 2);
    let p0 = &f.parameters[0];
    assert_eq!(names(&p0.attributes, src), ["builtin"]);
    assert_eq!(p0.name.text(src), Some("i"));
    assert_eq!(p0.ty.text(src), Some("u32"));
    let args = p0.attributes[0].arguments.as_ref().unwrap();
    assert_eq!(args[0].text(src), Some("vertex_index"));
    let p1 = &f.parameters[1];
    assert_eq!(names(&p1.attributes, src), ["location", "interpolate"]);
    let args = p1.attributes[1].arguments.as_ref().unwrap();
    assert_eq!(args[0].text(src), Some("flat"));

    let r = f.return_type.as_ref().expect("return type");
    assert_eq!(names(&r.attributes, src), ["builtin"]);
    assert_eq!(r.ty.text(src), Some("vec4<f32>"));
    assert_eq!(f.attributes.len(), 1);
}

// TASK-1617（ART-177）: 構造体のメンバーにも入出力の属性が付き、末尾の `,` はあってもなくてもよい。
#[test]
fn attributes_on_struct_members() {
    let src = "struct Out { @builtin(position) p: vec4<f32>, @location(0) @interpolate(perspective, centroid) uv: vec2<f32>, }";
    let Declaration::Struct(s) = one_decl(src) else {
        panic!("expected struct");
    };
    assert_eq!(s.name.text(src), Some("Out"));
    assert_eq!(s.members.len(), 2);
    assert_eq!(names(&s.members[0].attributes, src), ["builtin"]);
    assert_eq!(s.members[0].name.text(src), Some("p"));
    assert_eq!(s.members[0].ty.text(src), Some("vec4<f32>"));
    assert_eq!(
        names(&s.members[1].attributes, src),
        ["location", "interpolate"]
    );
    let args = s.members[1].attributes[1].arguments.as_ref().unwrap();
    assert_eq!(args.len(), 2);
    assert_eq!(args[1].text(src), Some("centroid"));

    let src = "struct FragOut { @location(0) @blend_src(0) a: vec4<f32>, @location(0) @blend_src(1) b: vec4<f32> }";
    let Declaration::Struct(s) = one_decl(src) else {
        panic!("expected struct");
    };
    assert_eq!(s.members.len(), 2);
    for m in &s.members {
        assert_eq!(names(&m.attributes, src), ["location", "blend_src"]);
    }
}

// TASK-1617（ART-177）: 10 種の属性を、それぞれ付けられる場所に付けて受理する。
#[test]
fn ten_attribute_kinds() {
    // (入力, 属性を持つノードの種類, 期待の名前)
    let fns: [(&str, &str); 5] = [
        ("@compute fn f() {}", "compute"),
        ("@vertex fn f() {}", "vertex"),
        ("@fragment fn f() {}", "fragment"),
        ("@task fn f() {}", "task"),
        ("@mesh(m) fn f() {}", "mesh"),
    ];
    for (src, want) in fns {
        let f = func(src);
        assert_eq!(names(&f.attributes, src), [want], "{src}");
    }
    let src = "@compute @workgroup_size(1) fn f() {}";
    assert_eq!(
        names(&func(src).attributes, src),
        ["compute", "workgroup_size"]
    );

    let src = "fn f(@builtin(position) a: vec4<f32>) {}";
    assert_eq!(names(&func(src).parameters[0].attributes, src), ["builtin"]);
    let src = "fn f(@location(1) a: f32) {}";
    assert_eq!(
        names(&func(src).parameters[0].attributes, src),
        ["location"]
    );
    let src = "fn f(@interpolate(linear) a: f32) {}";
    assert_eq!(
        names(&func(src).parameters[0].attributes, src),
        ["interpolate"]
    );

    let src = "struct S { @blend_src(1) a: f32 }";
    let Declaration::Struct(s) = one_decl(src) else {
        panic!("expected struct");
    };
    assert_eq!(names(&s.members[0].attributes, src), ["blend_src"]);
}

// TASK-1617（ART-177）: 属性の引数は式で、二項演算・括弧・呼び出し・末尾の `,` を含められる。
#[test]
fn attribute_arguments_hold_expressions() {
    let src = "const W = 8; @compute @workgroup_size(W * 2, (W + 1) / 3, min(4, 8)) fn main() {}";
    let u = unit(src);
    let Declaration::Function(f) = &u.declarations[1] else {
        panic!("expected function");
    };
    let args = f.attributes[1].arguments.as_ref().unwrap();
    assert_eq!(args.len(), 3);
    assert!(matches!(args[0].kind, ExpressionKind::Binary(_)));
    assert_eq!(args[0].text(src), Some("W * 2"));
    let ExpressionKind::Binary(b) = &args[1].kind else {
        panic!("expected binary");
    };
    assert!(matches!(b.first.kind, ExpressionKind::Paren(_)));
    assert_eq!(args[1].text(src), Some("(W + 1) / 3"));
    assert!(matches!(args[2].kind, ExpressionKind::Call(_)));
    assert_eq!(args[2].text(src), Some("min(4, 8)"));

    let src = "@location(A + 1) var<in> foo: f32;";
    let Declaration::Variable(v) = one_decl(src) else {
        panic!("expected var");
    };
    let args = v.attributes[0].arguments.as_ref().unwrap();
    assert!(matches!(args[0].kind, ExpressionKind::Binary(_)));

    let src = "@id(1000 + 1) override k: u32;";
    let Declaration::Override(o) = one_decl(src) else {
        panic!("expected override");
    };
    let args = o.attributes[0].arguments.as_ref().unwrap();
    assert!(matches!(args[0].kind, ExpressionKind::Binary(_)));

    let src = "@compute @workgroup_size(8, 8,) fn main() {}";
    let f = func(src);
    assert_eq!(f.attributes[1].arguments.as_ref().unwrap().len(), 2);
}

// TASK-1617（ART-177）: `struct` はメンバーの名前と型を持つ。
#[test]
fn struct_declarations() {
    let src = "struct S { a: f32, b: vec3<f32>, c: array<u32, 4>, }";
    let Declaration::Struct(s) = one_decl(src) else {
        panic!("expected struct");
    };
    assert_eq!(s.name.text(src), Some("S"));
    let got: Vec<_> = s
        .members
        .iter()
        .map(|m| (m.name.text(src).unwrap(), m.ty.text(src).unwrap()))
        .collect();
    assert_eq!(
        got,
        [("a", "f32"), ("b", "vec3<f32>"), ("c", "array<u32, 4>")]
    );
    assert_eq!(sp(s.span, src), src);

    let src = "struct E { a: i32 }";
    let Declaration::Struct(s) = one_decl(src) else {
        panic!("expected struct");
    };
    assert_eq!(s.members.len(), 1);
}

// TASK-1617（ART-177）: `alias` は名前と型を持ち、型のテンプレート引数は木に残る。
#[test]
fn alias_declarations() {
    let src = "alias V = vec4<f32>;";
    let Declaration::Alias(a) = one_decl(src) else {
        panic!("expected alias");
    };
    assert_eq!(a.name.text(src), Some("V"));
    assert_eq!(a.ty.text(src), Some("vec4<f32>"));
    assert!(a.ty.template_list.is_some());
    assert_eq!(sp(a.span, src), src);

    let src = "alias I = i32;";
    let Declaration::Alias(a) = one_decl(src) else {
        panic!("expected alias");
    };
    assert!(a.ty.template_list.is_none());
}

// TASK-1617（ART-177）: `const` は型の有無にかかわらず初期値を持つ。
#[test]
fn const_declarations() {
    let src = "const N: u32 = 4u;";
    let Declaration::Const(c) = one_decl(src) else {
        panic!("expected const");
    };
    assert_eq!(c.name.text(src), Some("N"));
    assert_eq!(c.ty.as_ref().and_then(|t| t.text(src)), Some("u32"));
    assert!(matches!(
        c.initializer.kind,
        ExpressionKind::Literal(Literal::Number(NumberKind::U32))
    ));

    let src = "const M = N * 2;";
    let Declaration::Const(c) = one_decl(src) else {
        panic!("expected const");
    };
    assert!(c.ty.is_none());
    assert!(matches!(c.initializer.kind, ExpressionKind::Binary(_)));
    assert_eq!(c.initializer.text(src), Some("N * 2"));
}

// TASK-1617（ART-177）: `override` は属性・型・初期値をそれぞれ省ける。
#[test]
fn override_declarations() {
    let src = "@id(0) override scale: f32 = 1.0;";
    let Declaration::Override(o) = one_decl(src) else {
        panic!("expected override");
    };
    assert_eq!(names(&o.attributes, src), ["id"]);
    assert_eq!(o.name.text(src), Some("scale"));
    assert_eq!(o.ty.as_ref().and_then(|t| t.text(src)), Some("f32"));
    assert!(matches!(
        o.initializer.as_ref().map(|e| &e.kind),
        Some(ExpressionKind::Literal(Literal::Number(
            NumberKind::AbstractFloat
        )))
    ));

    let src = "override count: u32;";
    let Declaration::Override(o) = one_decl(src) else {
        panic!("expected override");
    };
    assert!(o.attributes.is_empty());
    assert!(o.initializer.is_none());

    let src = "override k = 2;";
    let Declaration::Override(o) = one_decl(src) else {
        panic!("expected override");
    };
    assert!(o.ty.is_none());
    assert!(o.initializer.is_some());
}

// TASK-1617（ART-177）: `var` はテンプレート引数（アドレス空間・アクセス）・属性・型・初期値を持つ。
#[test]
fn var_declarations() {
    let src = "@group(0) @binding(1) var<storage, read_write> buf: array<f32>;";
    let Declaration::Variable(v) = one_decl(src) else {
        panic!("expected var");
    };
    assert_eq!(names(&v.attributes, src), ["group", "binding"]);
    let tl = v.template_list.as_ref().expect("template list");
    let args: Vec<_> = tl.arguments.iter().map(|a| a.text(src).unwrap()).collect();
    assert_eq!(args, ["storage", "read_write"]);
    assert_eq!(v.name.text(src), Some("buf"));
    assert_eq!(v.ty.as_ref().and_then(|t| t.text(src)), Some("array<f32>"));
    assert!(v.initializer.is_none());

    let src = "var<private> x: i32 = 1;";
    let Declaration::Variable(v) = one_decl(src) else {
        panic!("expected var");
    };
    assert!(v.initializer.is_some());

    let src = "var<workgroup> tile: array<f32, 64>;";
    let Declaration::Variable(v) = one_decl(src) else {
        panic!("expected var");
    };
    assert_eq!(
        v.ty.as_ref().and_then(|t| t.text(src)),
        Some("array<f32, 64>")
    );

    let src = "var<uniform> u: U;";
    let Declaration::Variable(v) = one_decl(src) else {
        panic!("expected var");
    };
    assert_eq!(v.template_list.as_ref().unwrap().arguments.len(), 1);

    let src = "var g: f32;";
    let Declaration::Variable(v) = one_decl(src) else {
        panic!("expected var");
    };
    assert!(v.template_list.is_none());
}

// TASK-1617（ART-177）: `fn` は仮引数・戻り値・本体を持ち、仮引数の末尾の `,` を許す。
#[test]
fn function_declarations() {
    let src = "fn add(a: f32, b: f32,) -> f32 { return a + b; }";
    let f = func(src);
    assert_eq!(f.name.text(src), Some("add"));
    assert_eq!(f.parameters.len(), 2);
    assert_eq!(f.parameters[1].name.text(src), Some("b"));
    assert_eq!(f.return_type.as_ref().unwrap().ty.text(src), Some("f32"));
    assert_eq!(f.body.text(src), Some("{ return a + b; }"));
    assert_eq!(f.body.statements.len(), 1);

    let src = "fn f() {}";
    let f = func(src);
    assert!(f.parameters.is_empty());
    assert!(f.return_type.is_none());
    assert_eq!(f.body.text(src), Some("{}"));
    assert!(f.body.statements.is_empty());
}

// TASK-1617（ART-177）: `const_assert` は括弧の有無にかかわらず式を 1 つ持つ。
#[test]
fn const_assert_declarations() {
    let src = "const_assert N > 0;";
    let Declaration::ConstAssert(c) = one_decl(src) else {
        panic!("expected const_assert");
    };
    assert!(matches!(c.expression.kind, ExpressionKind::Binary(_)));
    assert_eq!(c.expression.text(src), Some("N > 0"));

    let src = "const_assert(N * 2 == 8);";
    let Declaration::ConstAssert(c) = one_decl(src) else {
        panic!("expected const_assert");
    };
    assert!(matches!(c.expression.kind, ExpressionKind::Paren(_)));
    assert_eq!(sp(c.span, src), src);
}

// TASK-1617（ART-177）: 7 種の宣言と指示・コメント・空の `;` を混ぜたソースが、書いた順の木になる。
#[test]
fn module_with_all_declarations() {
    let src = "\
// header
enable f16;
requires pointer_composite_access;

/* block */ alias V = vec4<f32>;;
const N: u32 = 4u;
@id(0) override scale: f32 = 1.0;
struct S { a: f32, }
;
@group(0) @binding(0) var<storage, read_write> buf: array<f32>;
const_assert N > 0;
@compute @workgroup_size(N) fn main() {}
";
    let u = unit(src);
    assert_eq!(u.directives.len(), 2);
    assert!(matches!(u.directives[0], Directive::Enable(_)));
    assert!(matches!(u.directives[1], Directive::Requires(_)));
    assert_eq!(u.declarations.len(), 7);
    let want: [(&str, &str); 7] = [
        ("alias", "alias V = vec4<f32>;"),
        ("const", "const N: u32 = 4u;"),
        ("override", "@id(0) override scale: f32 = 1.0;"),
        ("struct", "struct S { a: f32, }"),
        (
            "var",
            "@group(0) @binding(0) var<storage, read_write> buf: array<f32>;",
        ),
        ("const_assert", "const_assert N > 0;"),
        ("fn", "@compute @workgroup_size(N) fn main() {}"),
    ];
    for (d, (kind, text)) in u.declarations.iter().zip(want) {
        let (k, span) = match d {
            Declaration::Alias(x) => ("alias", x.span),
            Declaration::Const(x) => ("const", x.span),
            Declaration::Override(x) => ("override", x.span),
            Declaration::Struct(x) => ("struct", x.span),
            Declaration::Variable(x) => ("var", x.span),
            Declaration::ConstAssert(x) => ("const_assert", x.span),
            Declaration::Function(x) => ("fn", x.span),
            _ => panic!("unexpected declaration kind"),
        };
        assert_eq!(k, kind);
        assert_eq!(sp(span, src), text);
    }
}

// TASK-1617（ART-177）: 宣言の前後の空の `;` だけが並ぶソースは宣言 1 個になる。
#[test]
fn empty_semicolons_are_dropped() {
    let u = unit(";;const a = 1;;");
    assert!(u.directives.is_empty());
    assert_eq!(u.declarations.len(), 1);
    assert!(matches!(u.declarations[0], Declaration::Const(_)));
}
