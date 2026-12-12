//! WGSL の型・式・文の受理を外の crate から入力ごとに確かめる統合テスト（TASK-1617）。
//!
//! feature `wgsl` が要る。機材は要らない。

use fandhe_silicon_core::wgsl::ast::{
    Accessor, AssignmentOperator, BinaryOperator, CaseSelector, Declaration, Expression,
    ExpressionKind, Literal, Statement, StatementKind, TemplateElaboratedIdent, TranslationUnit,
    TypeSpecifier, UnaryOperator,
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

fn show_ident(t: &TemplateElaboratedIdent, src: &str) -> String {
    let mut s = t.name.text(src).expect("name").to_string();
    if let Some(l) = &t.template_list {
        let args: Vec<String> = l.arguments.iter().map(|a| show(a, src)).collect();
        s.push('<');
        s.push_str(&args.join(", "));
        s.push('>');
    }
    s
}

fn unary_sym(op: UnaryOperator) -> &'static str {
    match op {
        UnaryOperator::Negation => "-",
        UnaryOperator::LogicalNot => "!",
        UnaryOperator::Complement => "~",
        UnaryOperator::Indirection => "*",
        UnaryOperator::AddressOf => "&",
        _ => panic!("unknown unary operator"),
    }
}

fn binary_sym(op: BinaryOperator) -> &'static str {
    match op {
        BinaryOperator::ShortCircuitOr => "||",
        BinaryOperator::ShortCircuitAnd => "&&",
        BinaryOperator::Or => "|",
        BinaryOperator::And => "&",
        BinaryOperator::Xor => "^",
        BinaryOperator::Equal => "==",
        BinaryOperator::NotEqual => "!=",
        BinaryOperator::LessThan => "<",
        BinaryOperator::LessThanEqual => "<=",
        BinaryOperator::GreaterThan => ">",
        BinaryOperator::GreaterThanEqual => ">=",
        BinaryOperator::ShiftLeft => "<<",
        BinaryOperator::ShiftRight => ">>",
        BinaryOperator::Add => "+",
        BinaryOperator::Subtract => "-",
        BinaryOperator::Multiply => "*",
        BinaryOperator::Divide => "/",
        BinaryOperator::Modulo => "%",
        _ => panic!("unknown binary operator"),
    }
}

/// 式の木を括弧つきの文字列にする。
fn show(e: &Expression, src: &str) -> String {
    match &e.kind {
        ExpressionKind::Literal(_) => e.text(src).expect("literal").to_string(),
        ExpressionKind::Identifier(t) => show_ident(t, src),
        ExpressionKind::Call(c) => {
            let args: Vec<String> = c.arguments.iter().map(|a| show(a, src)).collect();
            format!("call({}; {})", show_ident(&c.callee, src), args.join(", "))
        }
        ExpressionKind::Paren(inner) => format!("({})", show(inner, src)),
        ExpressionKind::Unary(u) => {
            let ops: String = u.operators.iter().map(|o| unary_sym(o.operator)).collect();
            format!("un[{ops}]({})", show(&u.operand, src))
        }
        ExpressionKind::Postfix(p) => {
            let mut s = format!("post({}", show(&p.base, src));
            for a in &p.accessors {
                match a {
                    Accessor::Index { index, .. } => {
                        s.push_str(&format!(" [{}]", show(index, src)))
                    }
                    Accessor::Member(m) => s.push_str(&format!(" .{}", m.text(src).unwrap())),
                    _ => panic!("unknown accessor"),
                }
            }
            s.push(')');
            s
        }
        ExpressionKind::Binary(b) => {
            let mut s = format!("bin({}", show(&b.first, src));
            for r in &b.rest {
                s.push_str(&format!(
                    " {} {}",
                    binary_sym(r.operator),
                    show(&r.operand, src)
                ));
            }
            s.push(')');
            s
        }
        _ => panic!("unknown expression kind"),
    }
}

/// `const x = <e>;` の初期値の式を取り出して文字列にする。
fn shown(e: &str) -> String {
    let src = format!("const x = {e};");
    let u = unit(&src);
    match &u.declarations[0] {
        Declaration::Const(c) => show(&c.initializer, &src),
        other => panic!("expected const, got {other:?}"),
    }
}

fn expr_of(src: &str) -> Expression {
    let u = unit(src);
    match &u.declarations[0] {
        Declaration::Const(c) => c.initializer.clone(),
        other => panic!("expected const, got {other:?}"),
    }
}

/// `fn f() { <body> }` の本体の文の列を取り出す。
fn stmts(body: &str) -> (String, Vec<Statement>) {
    let src = format!("fn f() {{ {body} }}");
    let u = unit(&src);
    match &u.declarations[0] {
        Declaration::Function(f) => (src.clone(), f.body.statements.clone()),
        other => panic!("expected function, got {other:?}"),
    }
}

fn one_stmt(body: &str) -> (String, Statement) {
    let (src, mut s) = stmts(body);
    assert_eq!(s.len(), 1, "statement count of {body}");
    (src, s.remove(0))
}

fn ty_of(src: &str) -> TypeSpecifier {
    let u = unit(src);
    match &u.declarations[0] {
        Declaration::Variable(v) => v.ty.clone().expect("type"),
        Declaration::Alias(a) => a.ty.clone(),
        other => panic!("unexpected {other:?}"),
    }
}

fn arg_idents(t: &TypeSpecifier, src: &str) -> Vec<String> {
    let l = t.template_list.as_ref().expect("template list");
    l.arguments.iter().map(|a| show(a, src)).collect()
}

// TASK-1617（ART-177）: テンプレート引数が入れ子の型を読み、型全体の綴りが範囲に一致する。
#[test]
fn types_with_nested_template_arguments() {
    let src = "var<private> a: array<vec4<f32>, 4>;";
    let t = ty_of(src);
    assert_eq!(t.name.text(src), Some("array"));
    assert_eq!(t.text(src), Some("array<vec4<f32>, 4>"));
    assert_eq!(arg_idents(&t, src), ["vec4<f32>", "4"]);
    let l = t.template_list.as_ref().unwrap();
    assert!(matches!(
        l.arguments[1].kind,
        ExpressionKind::Literal(Literal::Number(NumberKind::AbstractInt))
    ));
    let ExpressionKind::Identifier(inner) = &l.arguments[0].kind else {
        panic!("expected identifier")
    };
    assert!(inner.template_list.is_some());
}

// TASK-1617（ART-177）: ポインタ型とアトミック型のテンプレート引数を読む。
#[test]
fn pointer_and_atomic_types() {
    let src = "fn f(p: ptr<function, i32>) {}";
    let u = unit(src);
    let Declaration::Function(f) = &u.declarations[0] else {
        panic!()
    };
    let t = &f.parameters[0].ty;
    assert_eq!(t.name.text(src), Some("ptr"));
    assert_eq!(arg_idents(t, src), ["function", "i32"]);

    let src = "var<workgroup> c: atomic<u32>;";
    let t = ty_of(src);
    assert_eq!(t.text(src), Some("atomic<u32>"));
    assert_eq!(arg_idents(&t, src), ["u32"]);

    let src = "struct S { n: atomic<u32> }";
    let u = unit(src);
    let Declaration::Struct(s) = &u.declarations[0] else {
        panic!()
    };
    assert_eq!(s.members[0].ty.text(src), Some("atomic<u32>"));
}

// TASK-1617（ART-177）: 入れ子のテンプレートを閉じる `>>` を 2 つの閉じとして読む。
#[test]
fn nested_template_closed_by_double_angle() {
    let src = "var<private> a: array<vec4<f32>>;";
    let t = ty_of(src);
    assert_eq!(t.text(src), Some("array<vec4<f32>>"));
    assert_eq!(arg_idents(&t, src), ["vec4<f32>"]);

    let src = "alias A = array<array<vec2<i32>, 2>, 3>;";
    let t = ty_of(src);
    assert_eq!(t.text(src), Some("array<array<vec2<i32>, 2>, 3>"));
    assert_eq!(arg_idents(&t, src), ["array<vec2<i32>, 2>", "3"]);
}

// TASK-1617（ART-177）: `let` の型と構築式の呼ぶ先のテンプレート引数が同じ形になる。
#[test]
fn types_in_let_var_and_constructor() {
    let (src, s) = one_stmt("let x: vec3<f32> = vec3<f32>(1.0);");
    let StatementKind::Let(l) = &s.kind else {
        panic!("expected let")
    };
    let t = l.ty.as_ref().expect("type");
    assert_eq!(t.text(&src), Some("vec3<f32>"));
    assert_eq!(arg_idents(t, &src), ["f32"]);
    assert_eq!(show(&l.initializer, &src), "call(vec3<f32>; 1.0)");

    let (src, s) = one_stmt("var v: mat2x2<f32>;");
    let StatementKind::Variable(v) = &s.kind else {
        panic!("expected var")
    };
    assert_eq!(v.ty.as_ref().unwrap().text(&src), Some("mat2x2<f32>"));
}

// TASK-1617（ART-177）: 二項演算子の優先順位と左結合を木の形で確かめる。
#[test]
fn precedence_and_associativity() {
    assert_eq!(shown("a"), "a");
    assert_eq!(shown("a + b * c - d"), "bin(a + bin(b * c) - d)");
    assert_eq!(shown("a - b - c"), "bin(a - b - c)");
    assert_eq!(shown("a * b / c % d"), "bin(a * b / c % d)");
    assert_eq!(shown("(a + b) * c"), "bin((bin(a + b)) * c)");
    assert_eq!(shown("-a * b"), "bin(un[-](a) * b)");
    assert_eq!(shown("!a && b"), "bin(un[!](a) && b)");
    assert_eq!(shown("a == b"), "bin(a == b)");
    assert_eq!(shown("a != b"), "bin(a != b)");
    assert_eq!(shown("a <= b"), "bin(a <= b)");
    assert_eq!(shown("a >= b"), "bin(a >= b)");
    assert_eq!(shown("a << 2u"), "bin(a << 2u)");
    assert_eq!(shown("a >> b"), "bin(a >> b)");
    assert_eq!(shown("a | b | c"), "bin(a | b | c)");
    assert_eq!(shown("a & b"), "bin(a & b)");
    assert_eq!(shown("a ^ b"), "bin(a ^ b)");
    assert_eq!(shown("a || b || c"), "bin(a || b || c)");
    assert_eq!(shown("a && b && c"), "bin(a && b && c)");
    assert_eq!(shown("a < b + c"), "bin(a < bin(b + c))");
}

// TASK-1617（ART-177）: 前置の演算子の並びと後置の指定の並びがソースの順に残る。
#[test]
fn unary_and_postfix_chains() {
    assert_eq!(shown("-~!a"), "un[-~!](a)");
    assert_eq!(shown("*&a"), "un[*&](a)");
    assert_eq!(shown("a[i].x[0].yz"), "post(a [i] .x [0] .yz)");
    assert_eq!(shown("-a[0]"), "un[-](post(a [0]))");
    assert_eq!(shown("f(x).y"), "post(call(f; x) .y)");

    let src = "const x = a[i].x[0].yz;";
    let e = expr_of(src);
    let ExpressionKind::Postfix(p) = &e.kind else {
        panic!("expected postfix")
    };
    assert_eq!(p.accessors.len(), 4);
    let Accessor::Index { span, .. } = &p.accessors[0] else {
        panic!()
    };
    assert_eq!(sp(*span, src), "[i]");
    let Accessor::Member(m) = &p.accessors[1] else {
        panic!()
    };
    assert_eq!(m.text(src), Some("x"));
    let Accessor::Member(m) = &p.accessors[3] else {
        panic!()
    };
    assert_eq!(m.text(src), Some("yz"));

    let src = "const x = -~!a;";
    let ExpressionKind::Unary(u) = &expr_of(src).kind else {
        panic!("expected unary")
    };
    let ops: Vec<_> = u.operators.iter().map(|o| o.operator).collect();
    assert_eq!(
        ops,
        [
            UnaryOperator::Negation,
            UnaryOperator::Complement,
            UnaryOperator::LogicalNot
        ]
    );
    assert_eq!(sp(u.operators[1].operator_span, src), "~");
}

// TASK-1617（ART-177）: 呼び出しの引数・末尾の `,`・入れ子と、リテラルの種類を読む。
#[test]
fn calls_and_literals() {
    assert_eq!(shown("f()"), "call(f; )");
    assert_eq!(shown("f(a, b,)"), "call(f; a, b)");
    assert_eq!(shown("f(g(x), 1)"), "call(f; call(g; x), 1)");
    assert_eq!(
        shown("vec4<f32>(1.0, 2.0, 3.0, 4.0)"),
        "call(vec4<f32>; 1.0, 2.0, 3.0, 4.0)"
    );
    assert_eq!(shown("bitcast<u32>(x)"), "call(bitcast<u32>; x)");

    let cases: [(&str, Literal); 9] = [
        ("true", Literal::Bool(true)),
        ("false", Literal::Bool(false)),
        ("1", Literal::Number(NumberKind::AbstractInt)),
        ("1i", Literal::Number(NumberKind::I32)),
        ("1u", Literal::Number(NumberKind::U32)),
        ("1.0", Literal::Number(NumberKind::AbstractFloat)),
        ("1.0f", Literal::Number(NumberKind::F32)),
        ("1.0h", Literal::Number(NumberKind::F16)),
        ("0x10", Literal::Number(NumberKind::AbstractInt)),
    ];
    for (text, want) in cases {
        let src = format!("const x = {text};");
        let e = expr_of(&src);
        assert_eq!(e.kind, ExpressionKind::Literal(want), "literal {text}");
        assert_eq!(e.text(&src), Some(text));
    }
}

// TASK-1617（ART-177）: `<` をテンプレート引数の開きとして読む 2 通りと、比較として読む入力を区別する。
#[test]
fn template_arguments_versus_comparison() {
    assert_eq!(shown("f<T>(x)"), "call(f<T>; x)");
    assert_eq!(shown("a < b > (c)"), "call(a<b>; c)");
    assert_eq!(shown("a < b || c > d"), "bin(bin(a < b) || bin(c > d))");
    assert_eq!(shown("(a < b) > c"), "bin((bin(a < b)) > c)");
    assert_eq!(shown("a < b"), "bin(a < b)");
    assert_eq!(shown("a < b && c >= d"), "bin(bin(a < b) && bin(c >= d))");
}

// TASK-1617（ART-177）: 式の範囲の綴りが式全体になる。
#[test]
fn expression_spans() {
    for text in [
        "a + b * c",
        "f(a, b)",
        "a[i].x",
        "-a",
        "(a + b)",
        "vec2<f32>(1.0)",
    ] {
        let src = format!("const x = {text};");
        let e = expr_of(&src);
        assert_eq!(e.text(&src), Some(text));
        assert_eq!(sp(e.span, &src), text);
    }
    let src = "const x = a + f(b);";
    let ExpressionKind::Binary(b) = &expr_of(src).kind else {
        panic!()
    };
    assert_eq!(sp(b.rest[0].operator_span, src), "+");
    assert_eq!(sp(b.rest[0].operand.span, src), "f(b)");
}

// TASK-1617（ART-177）: `for` の 3 欄がそれぞれ文・式・文として読まれ、省略できる。
#[test]
fn for_statements() {
    let (src, s) = one_stmt("for (var i = 0; i < 4; i++) { s += i; }");
    let StatementKind::For(f) = &s.kind else {
        panic!("expected for")
    };
    assert!(matches!(
        f.initializer.as_ref().unwrap().kind,
        StatementKind::Variable(_)
    ));
    assert_eq!(show(f.condition.as_ref().unwrap(), &src), "bin(i < 4)");
    assert!(matches!(
        f.update.as_ref().unwrap().kind,
        StatementKind::Increment(_)
    ));
    assert_eq!(f.body.statements.len(), 1);
    let StatementKind::Assignment(a) = &f.body.statements[0].kind else {
        panic!()
    };
    assert_eq!(a.operator, AssignmentOperator::Add);

    let (_, s) = one_stmt("for (;;) { break; }");
    let StatementKind::For(f) = &s.kind else {
        panic!()
    };
    assert!(f.initializer.is_none() && f.condition.is_none() && f.update.is_none());
    assert!(matches!(f.body.statements[0].kind, StatementKind::Break));

    let (_, s) = one_stmt("for (i = 0; i < n; i += 1) {}");
    let StatementKind::For(f) = &s.kind else {
        panic!()
    };
    assert!(matches!(
        f.initializer.as_ref().unwrap().kind,
        StatementKind::Assignment(_)
    ));
    assert!(matches!(
        f.update.as_ref().unwrap().kind,
        StatementKind::Assignment(_)
    ));
    assert!(f.body.statements.is_empty());

    let (_, s) = one_stmt("for (let j = 0u;; f()) {}");
    let StatementKind::For(f) = &s.kind else {
        panic!()
    };
    assert!(matches!(
        f.initializer.as_ref().unwrap().kind,
        StatementKind::Let(_)
    ));
    assert!(f.condition.is_none());
    assert!(matches!(
        f.update.as_ref().unwrap().kind,
        StatementKind::Call(_)
    ));
}

// TASK-1617（ART-177）: `while` の条件は括弧の有無に依らず式として読まれる。
#[test]
fn while_statements() {
    let (src, s) = one_stmt("while i < 4 { i++; }");
    let StatementKind::While(w) = &s.kind else {
        panic!("expected while")
    };
    assert_eq!(show(&w.condition, &src), "bin(i < 4)");
    assert_eq!(w.body.statements.len(), 1);
    assert!(matches!(
        w.body.statements[0].kind,
        StatementKind::Increment(_)
    ));

    let (src, s) = one_stmt("while (x) {}");
    let StatementKind::While(w) = &s.kind else {
        panic!()
    };
    assert_eq!(show(&w.condition, &src), "(x)");
    assert!(w.body.statements.is_empty());
}

// TASK-1617（ART-177）: `switch` の節の選択子・`default`・`:` の有無・末尾の `,` を読む。
#[test]
fn switch_statements() {
    let (src, s) = one_stmt("switch x { case 1, 2: {} case 3 {} case 4, default {} default: {} }");
    let StatementKind::Switch(sw) = &s.kind else {
        panic!("expected switch")
    };
    assert_eq!(show(&sw.selector, &src), "x");
    assert_eq!(sw.clauses.len(), 4);
    let counts: Vec<usize> = sw.clauses.iter().map(|c| c.selectors.len()).collect();
    assert_eq!(counts, [2, 1, 2, 1]);
    for sel in &sw.clauses[0].selectors {
        assert!(matches!(sel, CaseSelector::Expression(_)));
    }
    assert!(matches!(
        sw.clauses[2].selectors[0],
        CaseSelector::Expression(_)
    ));
    assert!(matches!(
        sw.clauses[2].selectors[1],
        CaseSelector::Default(_)
    ));
    let CaseSelector::Default(d) = &sw.clauses[3].selectors[0] else {
        panic!()
    };
    assert_eq!(sp(*d, &src), "default");

    let (_, s) = one_stmt("switch (x) { case 1, 2,: { break; } default { return; } }");
    let StatementKind::Switch(sw) = &s.kind else {
        panic!()
    };
    assert_eq!(sw.clauses[0].selectors.len(), 2);
    assert_eq!(sw.clauses[0].body.statements.len(), 1);
    assert!(matches!(
        sw.clauses[1].selectors[0],
        CaseSelector::Default(_)
    ));
}

// TASK-1617（ART-177）: `loop` の `continuing` と `break if` を本体から分けて読む。
#[test]
fn loop_continuing_break_if() {
    let (src, s) = one_stmt("loop { i++; continuing { j++; break if i >= 4; } }");
    let StatementKind::Loop(l) = &s.kind else {
        panic!("expected loop")
    };
    assert_eq!(l.body.statements.len(), 1);
    let c = l.continuing.as_ref().expect("continuing");
    assert_eq!(c.body.statements.len(), 1);
    assert_eq!(show(c.break_if.as_ref().unwrap(), &src), "bin(i >= 4)");

    let (_, s) = one_stmt("loop { break; }");
    let StatementKind::Loop(l) = &s.kind else {
        panic!()
    };
    assert!(l.continuing.is_none());
    assert_eq!(l.body.statements.len(), 1);

    let (_, s) = one_stmt("loop { continuing { j++; } }");
    let StatementKind::Loop(l) = &s.kind else {
        panic!()
    };
    assert!(l.body.statements.is_empty());
    assert!(l.continuing.as_ref().unwrap().break_if.is_none());
}

// TASK-1617（ART-177）: 代入と複合代入 10 種の演算子と、左辺の形を読む。
#[test]
fn assignments_and_compound_assignments() {
    let ops: [(&str, AssignmentOperator); 11] = [
        ("=", AssignmentOperator::Assign),
        ("+=", AssignmentOperator::Add),
        ("-=", AssignmentOperator::Subtract),
        ("*=", AssignmentOperator::Multiply),
        ("/=", AssignmentOperator::Divide),
        ("%=", AssignmentOperator::Modulo),
        ("&=", AssignmentOperator::And),
        ("|=", AssignmentOperator::Or),
        ("^=", AssignmentOperator::Xor),
        ("<<=", AssignmentOperator::ShiftLeft),
        (">>=", AssignmentOperator::ShiftRight),
    ];
    for (text, want) in ops {
        let (src, s) = one_stmt(&format!("a {text} 1;"));
        let StatementKind::Assignment(a) = &s.kind else {
            panic!("expected assignment for {text}")
        };
        assert_eq!(a.operator, want, "operator {text}");
        assert_eq!(sp(a.operator_span, &src), text);
        assert_eq!(show(a.target.as_ref().unwrap(), &src), "a");
        assert_eq!(show(&a.value, &src), "1");
    }

    let (src, s) = one_stmt("*p = 1;");
    let StatementKind::Assignment(a) = &s.kind else {
        panic!()
    };
    assert_eq!(show(a.target.as_ref().unwrap(), &src), "un[*](p)");
    let (src, s) = one_stmt("a[i].x = 2;");
    let StatementKind::Assignment(a) = &s.kind else {
        panic!()
    };
    assert_eq!(show(a.target.as_ref().unwrap(), &src), "post(a [i] .x)");
    let (src, s) = one_stmt("(a) = 3;");
    let StatementKind::Assignment(a) = &s.kind else {
        panic!()
    };
    assert_eq!(show(a.target.as_ref().unwrap(), &src), "(a)");

    let (src, s) = one_stmt("_ = f();");
    let StatementKind::Assignment(a) = &s.kind else {
        panic!()
    };
    assert!(a.target.is_none());
    assert_eq!(a.operator, AssignmentOperator::Assign);
    assert_eq!(show(&a.value, &src), "call(f; )");
}

// TASK-1617（ART-177）: 増減・宣言・制御・呼び出し・複文・`if` の鎖を文の種類ごとに読む。
#[test]
fn increments_and_other_statements() {
    let (_, s) = one_stmt("i++;");
    assert!(matches!(s.kind, StatementKind::Increment(_)));
    let (src, s) = one_stmt("a[0]--;");
    let StatementKind::Decrement(e) = &s.kind else {
        panic!("expected decrement")
    };
    assert_eq!(show(e, &src), "post(a [0])");

    let (_, v) = stmts(concat!(
        "let a = 1; var b = 2; const c = 3; const_assert a < 4; ",
        "return; discard; break; f(1); {} loop { continue; }"
    ));
    assert_eq!(v.len(), 10);
    assert!(matches!(v[0].kind, StatementKind::Let(_)));
    assert!(matches!(v[1].kind, StatementKind::Variable(_)));
    assert!(matches!(v[2].kind, StatementKind::Const(_)));
    assert!(matches!(v[3].kind, StatementKind::ConstAssert(_)));
    assert!(matches!(v[4].kind, StatementKind::Return(None)));
    assert!(matches!(v[5].kind, StatementKind::Discard));
    assert!(matches!(v[6].kind, StatementKind::Break));
    assert!(matches!(v[7].kind, StatementKind::Call(_)));
    assert!(matches!(v[8].kind, StatementKind::Block(_)));
    let StatementKind::Loop(l) = &v[9].kind else {
        panic!()
    };
    assert!(matches!(l.body.statements[0].kind, StatementKind::Continue));

    let (src, s) = one_stmt("return x + 1;");
    let StatementKind::Return(Some(e)) = &s.kind else {
        panic!("expected return value")
    };
    assert_eq!(show(e, &src), "bin(x + 1)");

    let (src, s) = one_stmt("if a {} else if b {} else {}");
    let StatementKind::If(i) = &s.kind else {
        panic!("expected if")
    };
    assert_eq!(show(&i.condition, &src), "a");
    assert_eq!(i.else_ifs.len(), 1);
    assert_eq!(show(&i.else_ifs[0].condition, &src), "b");
    assert!(i.otherwise.is_some());

    let (_, s) = one_stmt("if (a) { return; }");
    let StatementKind::If(i) = &s.kind else {
        panic!()
    };
    assert!(i.else_ifs.is_empty() && i.otherwise.is_none());
    assert_eq!(i.body.statements.len(), 1);
}

// TASK-1617（ART-177）: 文の範囲の綴りが文全体になる。
#[test]
fn statement_spans() {
    for text in ["i++;", "a += 1;", "return x;", "let a = 1;", "break;"] {
        let (src, s) = one_stmt(text);
        assert_eq!(sp(s.span, &src), text);
    }
}

// TASK-1617（ART-177）: 複数の制御構文と複合代入を含む compute のエントリ関数を受理する。
#[test]
fn compute_shader_module() {
    let src = "\
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    var acc = 0u;
    for (var i = 0u; i < 4u; i++) {
        acc += gid.x * i;
    }
    switch acc {
        case 0u: { acc = 1u; }
        default: { acc <<= 1u; }
    }
    var k = 0u;
    loop {
        k++;
        continuing {
            break if k >= 8u;
        }
    }
    while acc > 100u { acc -= 1u; }
    if acc == 0u { return; } else { acc ^= k; }
}
";
    let u = unit(src);
    let Declaration::Function(f) = &u.declarations[0] else {
        panic!("expected function")
    };
    let kinds: Vec<&str> = f
        .body
        .statements
        .iter()
        .map(|s| match &s.kind {
            StatementKind::Variable(_) => "var",
            StatementKind::For(_) => "for",
            StatementKind::Switch(_) => "switch",
            StatementKind::Loop(_) => "loop",
            StatementKind::While(_) => "while",
            StatementKind::If(_) => "if",
            _ => "other",
        })
        .collect();
    assert_eq!(
        kinds,
        ["var", "for", "switch", "var", "loop", "while", "if"]
    );
    assert_eq!(f.parameters[0].ty.text(src), Some("vec3<u32>"));
}
