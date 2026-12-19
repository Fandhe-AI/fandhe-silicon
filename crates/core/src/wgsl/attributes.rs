//! 属性の名前・場所・引数の形・繰り返し・組の検査（TASK-1618）。
//!
//! `check_shape` は名前解決の前に宣言の順で走り、式は評価せず、名前は引かない。
//! `check_values` は型検査の後に走り、引数の値を定数式として求める。どちらも最初の誤り 1 件で止める。
//! `parse_source` の受理は変えず、`check_source`・`check_unit` だけが拒否する。
//! `override` の `@id` は知っている名前として通し、数と繰り返しは `overrides.rs` が照らす。
//! 誤りは固定の英語の句と属性の位置で、入力の断片は載せない。crate の中だけにあり、panic しない。

use std::collections::HashSet;

use super::ast::{
    Accessor, Attribute, Block, Declaration, Expression, ExpressionKind, FunctionDecl, Ident,
    Statement, StatementKind, TranslationUnit,
};
use super::const_eval::ConstEvaluator;
use super::overrides::constant_integer;
use super::resolve::SemanticError;
use super::typecheck::Checker;

const UNKNOWN: &str = "unknown attribute";
const NOT_HERE: &str = "attribute is not allowed here";
const ARGS_NONE: &str = "attribute takes no arguments";
const ARGS_ONE: &str = "attribute needs one argument";
const ARGS_RANGE: &str = "attribute needs one to three arguments";
const ARGS_IDENT: &str = "attribute needs one identifier argument";
const ARGS_IDENTS: &str = "attribute needs one or two identifier arguments";
const ARGS_WORD: &str = "attribute argument is not an accepted keyword";
const ARGS_DIAGNOSTIC: &str = "diagnostic attribute needs a severity and a rule name";
const REPEATED: &str = "attribute is repeated";
const STAGE_REPEATED: &str = "only one shader stage attribute is allowed";
const GROUP_BINDING_PAIR: &str = "group and binding attributes must be used together";
const GROUP_BINDING_KIND: &str = "group and binding attributes are only allowed on variables";
const MUST_USE_VOID: &str = "must_use attribute needs a return type";
const NEEDS_WORKGROUP_SIZE: &str = "this shader stage needs a workgroup_size attribute";
const NEEDS_PAYLOAD: &str = "this shader stage needs an incoming_payload attribute";
const IO_COMBINATION: &str = "attribute combination is not valid for an interface value";
const STATEMENT: &str = "attributes are not allowed on statements";
const VALUE_NOT_CONSTANT: &str = "attribute argument must be a constant integer expression";
const VALUE_RANGE: &str = "attribute argument is out of range";

/// 引数の形。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// 引数を取らない（`()` も拒否）。
    Nothing,
    /// 式 1 つ。
    Expression,
    /// 式 1〜3 つ。
    Size,
    /// 識別子 1 つ。
    Identifier,
    /// 識別子 1 つで、決まった語だけ。
    DepthTest,
    /// 識別子 1〜2 つ。
    Interpolate,
    /// 重大度と規則の名前。
    Diagnostic,
}

/// 名前を付けられる場所の区分。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    /// モジュールの `var`・`override`・`fn`。
    Module,
    /// 仮引数・戻り値・メンバー。
    Interface,
    /// メンバーだけ。
    MemberOnly,
}

/// 属性の持ち主。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Owner {
    Var,
    Override,
    Function,
    Parameter,
    Return,
    Member,
}

impl Owner {
    fn accepts(self, group: Group) -> bool {
        match self {
            Self::Var | Self::Override | Self::Function => group == Group::Module,
            Self::Parameter | Self::Return => group == Group::Interface,
            Self::Member => group != Group::Module,
        }
    }

    fn is_module(self) -> bool {
        matches!(self, Self::Var | Self::Override | Self::Function)
    }
}

/// 名前から引数の形と置ける区分を引く。知らない名前は `None`。
fn lookup(name: &str) -> Option<(Shape, Group)> {
    Some(match name {
        "vertex" | "fragment" | "compute" | "task" | "ray_generation" | "any_hit"
        | "closest_hit" | "miss" | "must_use" | "coherent" | "volatile" => {
            (Shape::Nothing, Group::Module)
        }
        "group" | "binding" | "id" => (Shape::Expression, Group::Module),
        "workgroup_size" => (Shape::Size, Group::Module),
        "mesh" | "payload" | "incoming_payload" => (Shape::Identifier, Group::Module),
        "early_depth_test" => (Shape::DepthTest, Group::Module),
        "diagnostic" => (Shape::Diagnostic, Group::Module),
        "invariant" | "per_primitive" => (Shape::Nothing, Group::Interface),
        "location" | "blend_src" => (Shape::Expression, Group::Interface),
        "builtin" => (Shape::Identifier, Group::Interface),
        "interpolate" => (Shape::Interpolate, Group::Interface),
        "size" | "align" => (Shape::Expression, Group::MemberOnly),
        _ => return None,
    })
}

/// 同じ宣言の中で合わせて 1 つまでの、段を表す語。
fn is_stage(name: &str) -> bool {
    matches!(
        name,
        "vertex"
            | "fragment"
            | "compute"
            | "task"
            | "mesh"
            | "ray_generation"
            | "any_hit"
            | "closest_hit"
            | "miss"
    )
}

fn err<T>(message: &'static str, attribute: &Attribute) -> Result<T, SemanticError> {
    Err(SemanticError::new(message, attribute.span))
}

/// 属性の名前・場所・引数の形・繰り返し・組を宣言の順に検査する。最初の誤り 1 件で `Err` を返す。
pub(crate) fn check_shape(unit: &TranslationUnit, source: &str) -> Result<(), SemanticError> {
    for declaration in &unit.declarations {
        match declaration {
            Declaration::Variable(d) => {
                let seen = check_owner(&d.attributes, Owner::Var, source)?;
                check_module_pairs(&seen, Owner::Var, false)?;
            }
            Declaration::Override(d) => {
                let seen = check_owner(&d.attributes, Owner::Override, source)?;
                check_module_pairs(&seen, Owner::Override, false)?;
            }
            Declaration::Function(f) => check_function(f, source)?,
            Declaration::Struct(s) => {
                for member in &s.members {
                    let seen = check_owner(&member.attributes, Owner::Member, source)?;
                    check_interface_pairs(&seen, source)?;
                }
            }
            Declaration::Const(_) | Declaration::Alias(_) | Declaration::ConstAssert(_) => {}
        }
    }
    Ok(())
}

fn check_function(f: &FunctionDecl, source: &str) -> Result<(), SemanticError> {
    let seen = check_owner(&f.attributes, Owner::Function, source)?;
    check_module_pairs(&seen, Owner::Function, f.return_type.is_some())?;
    for parameter in &f.parameters {
        let seen = check_owner(&parameter.attributes, Owner::Parameter, source)?;
        check_interface_pairs(&seen, source)?;
    }
    if let Some(return_type) = &f.return_type {
        let seen = check_owner(&return_type.attributes, Owner::Return, source)?;
        check_interface_pairs(&seen, source)?;
    }
    check_block(&f.body)
}

/// 1 つの持ち主の属性を、ソースの順に名前と場所、引数の形、繰り返しの順で照らす。
/// 組の検査に使う、名前と属性の並びを返す。
fn check_owner<'a>(
    attributes: &'a [Attribute],
    owner: Owner,
    source: &'a str,
) -> Result<Vec<(&'a str, &'a Attribute)>, SemanticError> {
    let mut seen: Vec<(&str, &Attribute)> = Vec::with_capacity(attributes.len());
    let mut names: HashSet<&str> = HashSet::new();
    let mut stage = false;
    let mut rules: HashSet<(&str, Option<&str>)> = HashSet::new();
    for attribute in attributes {
        let Some(name) = attribute.name.text(source) else {
            return err(UNKNOWN, attribute);
        };
        let Some((shape, group)) = lookup(name) else {
            return err(UNKNOWN, attribute);
        };
        if !owner.accepts(group) || !kind_accepts(owner, name) {
            return err(NOT_HERE, attribute);
        }
        seen.push((name, attribute));
        if owner == Owner::Override && name == "id" {
            continue;
        }
        let rule = check_arguments(attribute, shape, source)?;
        if is_stage(name) {
            if stage {
                return err(STAGE_REPEATED, attribute);
            }
            stage = true;
        } else if name == "diagnostic" {
            if !rules.insert(rule.unwrap_or(("", None))) {
                return err(REPEATED, attribute);
            }
        } else if !matches!(name, "coherent" | "volatile") && !names.insert(name) {
            return err(REPEATED, attribute);
        }
    }
    Ok(seen)
}

/// 宣言の種類に限られる名前（`must_use`・`diagnostic` は `fn` だけ）。
fn kind_accepts(owner: Owner, name: &str) -> bool {
    !matches!(owner, Owner::Var | Owner::Override) || !matches!(name, "must_use" | "diagnostic")
}

/// 識別子 1 つだけの式（テンプレート引数なし）。
fn plain_identifier(expression: &Expression) -> Option<&Ident> {
    match &expression.kind {
        ExpressionKind::Identifier(t) if t.template_list.is_none() => Some(&t.name),
        _ => None,
    }
}

/// 引数の形を照らす。`diagnostic` は規則の名前の組（重なりの判定用）を返す。
fn check_arguments<'a>(
    attribute: &'a Attribute,
    shape: Shape,
    source: &'a str,
) -> Result<Option<(&'a str, Option<&'a str>)>, SemanticError> {
    let arguments = attribute.arguments.as_deref();
    let count = arguments.map(<[Expression]>::len);
    match shape {
        Shape::Nothing => {
            if arguments.is_some() {
                return err(ARGS_NONE, attribute);
            }
        }
        Shape::Expression => {
            if count != Some(1) {
                return err(ARGS_ONE, attribute);
            }
        }
        Shape::Size => {
            if !matches!(count, Some(1..=3)) {
                return err(ARGS_RANGE, attribute);
            }
        }
        Shape::Identifier | Shape::DepthTest => {
            let [argument] = arguments.unwrap_or_default() else {
                return err(ARGS_IDENT, attribute);
            };
            let Some(ident) = plain_identifier(argument) else {
                return err(ARGS_IDENT, attribute);
            };
            if shape == Shape::DepthTest
                && !matches!(
                    ident.text(source),
                    Some("force" | "greater_equal" | "less_equal" | "unchanged")
                )
            {
                return err(ARGS_WORD, attribute);
            }
        }
        Shape::Interpolate => {
            let list = arguments.unwrap_or_default();
            if !matches!(list.len(), 1 | 2) || !list.iter().all(|a| plain_identifier(a).is_some()) {
                return err(ARGS_IDENTS, attribute);
            }
        }
        Shape::Diagnostic => return check_diagnostic(attribute, source).map(Some),
    }
    Ok(None)
}

/// `diagnostic` の引数。重大度は 4 語のどれか、規則は識別子か `a.b`。
fn check_diagnostic<'a>(
    attribute: &'a Attribute,
    source: &'a str,
) -> Result<(&'a str, Option<&'a str>), SemanticError> {
    let [severity, rule] = attribute.arguments.as_deref().unwrap_or_default() else {
        return err(ARGS_DIAGNOSTIC, attribute);
    };
    let Some(severity) = plain_identifier(severity) else {
        return err(ARGS_DIAGNOSTIC, attribute);
    };
    if !matches!(
        severity.text(source),
        Some("error" | "warning" | "info" | "off")
    ) {
        return err(ARGS_WORD, attribute);
    }
    let parts = match &rule.kind {
        ExpressionKind::Postfix(p) => match (plain_identifier(&p.base), p.accessors.as_slice()) {
            (Some(base), [Accessor::Member(member)]) => Some((base, Some(member))),
            _ => None,
        },
        _ => plain_identifier(rule).map(|base| (base, None)),
    };
    let Some((base, member)) = parts else {
        return err(ARGS_DIAGNOSTIC, attribute);
    };
    let Some(base) = base.text(source) else {
        return err(ARGS_DIAGNOSTIC, attribute);
    };
    let member = match member {
        Some(m) => match m.text(source) {
            Some(text) => Some(text),
            None => return err(ARGS_DIAGNOSTIC, attribute),
        },
        None => None,
    };
    Ok((base, member))
}

fn find<'a>(seen: &[(&str, &'a Attribute)], name: &str) -> Option<&'a Attribute> {
    seen.iter().find(|(n, _)| *n == name).map(|(_, a)| *a)
}

/// モジュールの宣言の組。`group` と `binding` は両方か無しで `var` だけ、`fn` の段の要る属性、`must_use` の戻り値。
fn check_module_pairs(
    seen: &[(&str, &Attribute)],
    owner: Owner,
    has_return: bool,
) -> Result<(), SemanticError> {
    debug_assert!(owner.is_module());
    match (find(seen, "group"), find(seen, "binding")) {
        (Some(a), None) | (None, Some(a)) => return err(GROUP_BINDING_PAIR, a),
        (Some(group), Some(_)) if owner != Owner::Var => {
            return err(GROUP_BINDING_KIND, group);
        }
        _ => {}
    }
    if owner != Owner::Function {
        return Ok(());
    }
    for (name, attribute) in seen {
        match *name {
            "compute" | "task" | "mesh" if find(seen, "workgroup_size").is_none() => {
                return err(NEEDS_WORKGROUP_SIZE, attribute);
            }
            "any_hit" | "closest_hit" | "miss" if find(seen, "incoming_payload").is_none() => {
                return err(NEEDS_PAYLOAD, attribute);
            }
            "must_use" if !has_return => return err(MUST_USE_VOID, attribute),
            _ => {}
        }
    }
    Ok(())
}

/// 仮引数・戻り値・メンバーの組。4 つの形のどれかだけを受理する。
fn check_interface_pairs(seen: &[(&str, &Attribute)], source: &str) -> Result<(), SemanticError> {
    let io: Vec<(&str, &Attribute)> = seen
        .iter()
        .copied()
        .filter(|(n, _)| {
            matches!(
                *n,
                "location"
                    | "builtin"
                    | "invariant"
                    | "interpolate"
                    | "blend_src"
                    | "per_primitive"
            )
        })
        .collect();
    let Some((_, first)) = io.first() else {
        return Ok(());
    };
    let first_of = |pick: &dyn Fn(&str) -> bool| io.iter().find(|(n, _)| pick(n)).map(|(_, a)| *a);
    if find(&io, "location").is_some() {
        return match first_of(&|n| matches!(n, "builtin" | "invariant")) {
            Some(a) => err(IO_COMBINATION, a),
            None => Ok(()),
        };
    }
    let Some(builtin) = find(&io, "builtin") else {
        return err(IO_COMBINATION, first);
    };
    let position = matches!(
        builtin
            .arguments
            .as_deref()
            .and_then(|a| a.first())
            .and_then(plain_identifier)
            .and_then(|i| i.text(source)),
        Some("position")
    );
    match first_of(&|n| {
        matches!(n, "interpolate" | "blend_src" | "per_primitive")
            || (n == "invariant" && !position)
    }) {
        Some(a) => err(IO_COMBINATION, a),
        None => Ok(()),
    }
}

/// 値を検査する属性の名前。持ち主ごとに、値を求める順に並べる。
const VARIABLE_VALUES: &[&str] = &["group", "binding"];
const MEMBER_VALUES: &[&str] = &["size", "align", "blend_src", "location"];
const INTERFACE_VALUES: &[&str] = &["blend_src", "location"];

/// `@group`・`@binding`・`@location`・`@blend_src`・`@size`・`@align` の引数の値を宣言の順に検査する。
/// 最初の誤り 1 件で `Err` を返す。値は捨てる。
pub(crate) fn check_values(
    checker: &Checker<'_>,
    evaluator: &ConstEvaluator<'_>,
    unit: &TranslationUnit,
    source: &str,
) -> Result<(), SemanticError> {
    let check = |attributes: &[Attribute], names: &[&str]| {
        check_owner_values(checker, evaluator, attributes, names, source)
    };
    for declaration in &unit.declarations {
        match declaration {
            Declaration::Variable(d) => check(&d.attributes, VARIABLE_VALUES)?,
            Declaration::Function(f) => {
                for parameter in &f.parameters {
                    check(&parameter.attributes, INTERFACE_VALUES)?;
                }
                if let Some(return_type) = &f.return_type {
                    check(&return_type.attributes, INTERFACE_VALUES)?;
                }
            }
            Declaration::Struct(s) => {
                for member in &s.members {
                    check(&member.attributes, MEMBER_VALUES)?;
                }
            }
            Declaration::Override(_)
            | Declaration::Const(_)
            | Declaration::Alias(_)
            | Declaration::ConstAssert(_) => {}
        }
    }
    Ok(())
}

/// 1 つの持ち主の属性のうち `names` の順に、引数を整数の定数式として求めて u32 の範囲を照らす。
fn check_owner_values(
    checker: &Checker<'_>,
    evaluator: &ConstEvaluator<'_>,
    attributes: &[Attribute],
    names: &[&str],
    source: &str,
) -> Result<(), SemanticError> {
    for name in names {
        let Some(attribute) = attributes
            .iter()
            .find(|a| a.name.text(source) == Some(*name))
        else {
            continue;
        };
        let [argument] = attribute.arguments.as_deref().unwrap_or_default() else {
            return err(ARGS_ONE, attribute);
        };
        let value = constant_integer(checker, evaluator, argument, VALUE_NOT_CONSTANT)?;
        if u32::try_from(value).is_err() {
            return Err(SemanticError::new(VALUE_RANGE, argument.span));
        }
    }
    Ok(())
}

/// 文・複文・本体の `{` の前・`switch` の `{` の前の属性を、入れ子の中も含めて拒否する。
fn check_block(block: &Block) -> Result<(), SemanticError> {
    reject_statement_attributes(&block.attributes)?;
    block.statements.iter().try_for_each(check_statement)
}

fn reject_statement_attributes(attributes: &[Attribute]) -> Result<(), SemanticError> {
    match attributes.first() {
        Some(first) => err(STATEMENT, first),
        None => Ok(()),
    }
}

fn check_statement(statement: &Statement) -> Result<(), SemanticError> {
    match &statement.kind {
        StatementKind::Block(b) => check_block(b),
        StatementKind::If(s) => {
            reject_statement_attributes(&s.attributes)?;
            check_block(&s.body)?;
            for clause in &s.else_ifs {
                check_block(&clause.body)?;
            }
            s.otherwise.as_ref().map_or(Ok(()), check_block)
        }
        StatementKind::Switch(s) => {
            reject_statement_attributes(&s.attributes)?;
            reject_statement_attributes(&s.body_attributes)?;
            s.clauses.iter().try_for_each(|c| check_block(&c.body))
        }
        StatementKind::Loop(s) => {
            reject_statement_attributes(&s.attributes)?;
            check_block(&s.body)?;
            s.continuing
                .as_ref()
                .map_or(Ok(()), |c| check_block(&c.body))
        }
        StatementKind::For(s) => {
            reject_statement_attributes(&s.attributes)?;
            if let Some(initializer) = &s.initializer {
                check_statement(initializer)?;
            }
            if let Some(update) = &s.update {
                check_statement(update)?;
            }
            check_block(&s.body)
        }
        StatementKind::While(s) => {
            reject_statement_attributes(&s.attributes)?;
            check_block(&s.body)
        }
        StatementKind::Variable(d) => reject_statement_attributes(&d.attributes),
        StatementKind::Return(_)
        | StatementKind::Call(_)
        | StatementKind::Let(_)
        | StatementKind::Const(_)
        | StatementKind::ConstAssert(_)
        | StatementKind::Assignment(_)
        | StatementKind::Increment(_)
        | StatementKind::Decrement(_)
        | StatementKind::Break
        | StatementKind::Continue
        | StatementKind::Discard => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{check_source, parse_source};
    use super::*;

    /// 拒否の文言と、`at` の最初の出現位置から始まる範囲を確かめる。
    fn reject(source: &str, at: &str, message: &str) {
        let failure = check_source(source).expect_err(source);
        let d = &failure.diagnostics()[0];
        assert_eq!(d.message, message, "{source}");
        let offset = u32::try_from(source.find(at).expect(at)).unwrap();
        let location = d.location.as_ref().expect(source);
        assert_eq!(location.offset, offset, "{source}");
        assert!(
            parse_source(source).is_ok(),
            "parse_source must still accept: {source}"
        );
    }

    fn accept(source: &str) {
        if let Err(e) = check_source(source) {
            panic!("{source}: {:?}", e.diagnostics());
        }
    }

    // TASK-1618: 知らない名前と、付けられない場所。
    #[test]
    fn names_and_places() {
        reject("@nope var<private> x: i32;", "@nope", UNKNOWN);
        reject("@nope fn f() {}", "@nope", UNKNOWN);
        reject("fn f(@nope a: i32) {}", "@nope", UNKNOWN);
        reject("fn f() -> @nope i32 { return 1; }", "@nope", UNKNOWN);
        reject("struct S { @nope a: i32 }", "@nope", UNKNOWN);
        reject("@location(0) var<private> x: i32;", "@location", NOT_HERE);
        reject("@size(4) var<private> x: i32;", "@size", NOT_HERE);
        reject(
            "@builtin(position) var<private> x: i32;",
            "@builtin",
            NOT_HERE,
        );
        reject("struct S { @group(0) a: i32 }", "@group", NOT_HERE);
        reject("struct S { @id(0) a: i32 }", "@id", NOT_HERE);
        reject("struct S { @compute a: i32 }", "@compute", NOT_HERE);
        reject(
            "struct S { @diagnostic(off, derivative_uniformity) a: i32 }",
            "@diagnostic",
            NOT_HERE,
        );
        reject("fn f(@size(4) a: i32) {}", "@size", NOT_HERE);
        reject("fn f(@align(4) a: i32) {}", "@align", NOT_HERE);
        reject("fn f(@group(0) a: i32) {}", "@group", NOT_HERE);
        reject("fn f() -> @size(4) i32 { return 1; }", "@size", NOT_HERE);
    }

    // TASK-1618: `group` と `binding` は組で、`var` だけ。
    #[test]
    fn group_and_binding_pair() {
        reject(
            "@group(0) var<private> x: i32;",
            "@group",
            GROUP_BINDING_PAIR,
        );
        reject(
            "@binding(0) var<private> x: i32;",
            "@binding",
            GROUP_BINDING_PAIR,
        );
        reject("@group(0) fn f() {}", "@group", GROUP_BINDING_PAIR);
        reject(
            "@binding(0) override a: i32;",
            "@binding",
            GROUP_BINDING_PAIR,
        );
        reject(
            "@group(0) @binding(0) fn f() {}",
            "@group",
            GROUP_BINDING_KIND,
        );
        reject(
            "@group(0) @binding(0) override a: i32;",
            "@group",
            GROUP_BINDING_KIND,
        );
        accept("@group(0) @binding(0) var<uniform> u: vec4<f32>;");
        accept("@binding(1) @group(0) var<uniform> u: vec4<f32>;");
    }

    // TASK-1618: 仮引数・戻り値・メンバーの組は 4 つの形だけ。
    #[test]
    fn interface_combinations() {
        for bad in [
            "@blend_src(0)",
            "@interpolate(flat)",
            "@invariant",
            "@per_primitive",
            "@location(0) @builtin(position)",
            "@location(0) @invariant",
            "@builtin(vertex_index) @invariant",
            "@builtin(position) @interpolate(flat)",
        ] {
            let source = format!("struct S {{ {bad} a: f32 }}");
            let failure = check_source(&source).expect_err(&source);
            assert_eq!(failure.diagnostics()[0].message, IO_COMBINATION, "{bad}");
            let source = format!("fn f({bad} a: f32) {{}}");
            assert!(check_source(&source).is_err(), "{source}");
            let source = format!("fn f() -> {bad} f32 {{ return 1.0; }}");
            assert!(check_source(&source).is_err(), "{source}");
        }
        for good in [
            "@location(0)",
            "@location(0) @interpolate(flat)",
            "@builtin(position)",
            "@builtin(position) @invariant",
            "@invariant @builtin(position)",
            "",
        ] {
            accept(&format!("struct S {{ {good} a: f32 }}"));
            accept(&format!("fn f({good} a: f32) {{}}"));
            accept(&format!("fn f() -> {good} f32 {{ return 1.0; }}"));
        }
        reject(
            "struct S { @location(0) @builtin(position) a: f32 }",
            "@builtin",
            IO_COMBINATION,
        );
        reject(
            "struct S { @builtin(position) @interpolate(flat) a: f32 }",
            "@interpolate",
            IO_COMBINATION,
        );
        reject(
            "struct S { @builtin(vertex_index) @invariant a: u32 }",
            "@invariant",
            IO_COMBINATION,
        );
    }

    // TASK-1618: 同じ名前の繰り返しと、段の語の合計。
    #[test]
    fn repetition() {
        reject(
            "@group(0) @group(0) @binding(0) var<uniform> u: vec4<f32>;",
            "@group(0) @binding",
            REPEATED,
        );
        reject(
            "struct S { @location(0) @location(1) a: f32 }",
            "@location(1)",
            REPEATED,
        );
        reject(
            "struct S { @size(4) @size(4) a: f32 }",
            "@size(4) a",
            REPEATED,
        );
        reject("@compute @compute fn f() {}", "@compute fn", STAGE_REPEATED);
        reject("@compute @vertex fn f() {}", "@vertex", STAGE_REPEATED);
        reject(
            "@workgroup_size(1) @workgroup_size(1) fn f() {}",
            "@workgroup_size(1) fn",
            REPEATED,
        );
        reject(
            "@must_use @must_use fn f() -> i32 { return 1; }",
            "@must_use fn",
            REPEATED,
        );
        reject("@id(0) @id(1) var<private> x: i32;", "@id(1)", REPEATED);
        accept("@coherent @coherent var<storage, read_write> a: array<u32>;");
        accept("@volatile @volatile var<storage, read_write> a: array<u32>;");
        accept("@id(0) var<private> x: i32;");
    }

    // TASK-1618: `override` の `@id` の数と繰り返しはこの検査では見ない。
    #[test]
    fn override_id_is_left_to_its_own_check() {
        for source in [
            "@id(1) @id(2) override a: i32;",
            "@id override a: i32;",
            "@id() override a: i32;",
            "@id(1, 2) override a: i32;",
        ] {
            let failure = check_source(source).expect_err(source);
            assert!(failure.diagnostics()[0].message.starts_with("override id"));
        }
    }

    // TASK-1618: 引数の形。
    #[test]
    fn argument_shapes() {
        for (source, at, message) in [
            (
                "@group @binding(0) var<private> x: i32;",
                "@group",
                ARGS_ONE,
            ),
            (
                "@group() @binding(0) var<private> x: i32;",
                "@group",
                ARGS_ONE,
            ),
            (
                "@group(0, 1) @binding(0) var<private> x: i32;",
                "@group",
                ARGS_ONE,
            ),
            (
                "@workgroup_size() @compute fn f() {}",
                "@workgroup_size",
                ARGS_RANGE,
            ),
            (
                "@workgroup_size(1, 1, 1, 1) @compute fn f() {}",
                "@workgroup_size",
                ARGS_RANGE,
            ),
            (
                "@compute() @workgroup_size(1) fn f() {}",
                "@compute",
                ARGS_NONE,
            ),
            (
                "@must_use() fn f() -> i32 { return 1; }",
                "@must_use",
                ARGS_NONE,
            ),
            ("fn f(@builtin(1) a: u32) {}", "@builtin", ARGS_IDENT),
            ("fn f(@builtin a: u32) {}", "@builtin", ARGS_IDENT),
            (
                "fn f(@builtin((position)) a: u32) {}",
                "@builtin",
                ARGS_IDENT,
            ),
            (
                "struct S { @location(0) @interpolate(flat, either, flat) a: f32 }",
                "@interpolate",
                ARGS_IDENTS,
            ),
            (
                "struct S { @location(0) @interpolate() a: f32 }",
                "@interpolate",
                ARGS_IDENTS,
            ),
            (
                "@early_depth_test(other) fn f() {}",
                "@early_depth_test",
                ARGS_WORD,
            ),
            (
                "@early_depth_test fn f() {}",
                "@early_depth_test",
                ARGS_IDENT,
            ),
            (
                "@diagnostic(nope, derivative_uniformity) fn f() {}",
                "@diagnostic",
                ARGS_WORD,
            ),
            ("@diagnostic(off) fn f() {}", "@diagnostic", ARGS_DIAGNOSTIC),
            (
                "@diagnostic(off, a.b.c) fn f() {}",
                "@diagnostic",
                ARGS_DIAGNOSTIC,
            ),
            (
                "@diagnostic(off, a[0]) fn f() {}",
                "@diagnostic",
                ARGS_DIAGNOSTIC,
            ),
        ] {
            reject(source, at, message);
        }
        for source in [
            "@group(0,) @binding(0) var<uniform> u: vec4<f32>;",
            "@compute @workgroup_size(1) fn f() {}",
            "@compute @workgroup_size(1, 2, 3) fn f() {}",
            "@compute @workgroup_size(1, 2, 3,) fn f() {}",
            "@early_depth_test(force) @fragment fn f() {}",
            "struct S { @location(0) @interpolate(flat, either) a: f32 }",
            "@diagnostic(off, derivative_uniformity) fn f() {}",
            "@diagnostic(warning, wgsl.rule) fn f() {}",
        ] {
            accept(source);
        }
    }

    // TASK-1618: 段ごとの必須の属性と `must_use` の戻り値。
    #[test]
    fn stage_requirements() {
        reject("@compute fn f() {}", "@compute", NEEDS_WORKGROUP_SIZE);
        reject("@task fn f() {}", "@task", NEEDS_WORKGROUP_SIZE);
        reject("@any_hit fn f() {}", "@any_hit", NEEDS_PAYLOAD);
        reject("@closest_hit fn f() {}", "@closest_hit", NEEDS_PAYLOAD);
        reject("@miss fn f() {}", "@miss", NEEDS_PAYLOAD);
        accept("@vertex fn f() {}");
        accept("@fragment fn f() {}");
        reject("@must_use var<private> x: i32;", "@must_use", NOT_HERE);
        reject("@must_use override a: i32;", "@must_use", NOT_HERE);
        reject("@must_use fn f() {}", "@must_use", MUST_USE_VOID);
        accept("@must_use fn f() -> i32 { return 1; }");
    }

    // TASK-1618: `diagnostic` は規則が違えば繰り返せる。
    #[test]
    fn diagnostic_rules() {
        accept("@diagnostic(off, derivative_uniformity) @diagnostic(off, other_rule) fn f() {}");
        reject(
            "@diagnostic(off, derivative_uniformity) @diagnostic(warning, derivative_uniformity) fn f() {}",
            "@diagnostic(warning",
            REPEATED,
        );
        reject(
            "@diagnostic(off, derivative_uniformity) var<private> x: i32;",
            "@diagnostic",
            NOT_HERE,
        );
        reject(
            "@diagnostic(off, derivative_uniformity) override a: i32;",
            "@diagnostic",
            NOT_HERE,
        );
    }

    // TASK-1618: 名前と宣言の種類が合わない組でも、挙げた形は受理する。
    #[test]
    fn tolerated_combinations() {
        accept("@id(0) var<private> x: i32;");
        accept("@vertex override a: i32;");
        accept("@coherent fn f() {}");
    }

    // TASK-1618: 文の属性は入れ子の中も含めて拒否する。
    #[test]
    fn statement_attributes() {
        for (body, at) in [
            (
                "@diagnostic(off, derivative_uniformity) if true {}",
                "@diagnostic",
            ),
            ("@nope {}", "@nope"),
            ("if true @nope {}", "@nope"),
            ("if true {} else @nope {}", "@nope"),
            ("if true {} else if false @nope {}", "@nope"),
            ("loop @nope { break; }", "@nope"),
            ("loop { continuing @nope { } }", "@nope"),
            ("switch 1 @nope { default {} }", "@nope"),
            ("switch 1 { default @nope {} }", "@nope"),
            ("while true @nope {}", "@nope"),
            ("for (;;) @nope {}", "@nope"),
            ("{ { @nope {} } }", "@nope"),
        ] {
            let source = format!("fn f() {{ {body} }}");
            let failure = check_source(&source).expect_err(&source);
            assert_eq!(failure.diagnostics()[0].message, STATEMENT, "{body}");
            let offset = u32::try_from(source.find(at).unwrap()).unwrap();
            assert_eq!(
                failure.diagnostics()[0].location.as_ref().unwrap().offset,
                offset
            );
        }
        reject(
            "fn f() @diagnostic(off, derivative_uniformity) {}",
            "@diagnostic",
            STATEMENT,
        );
        accept("fn f() { if true {} else if false {} else {} loop { break; } }");
    }

    // TASK-1618: 段の順。属性の誤りは名前解決より先で、構文の誤りは属性の誤りより先。
    #[test]
    fn stage_order() {
        reject(
            "@nope var<private> x: i32;\nconst a = missing;",
            "@nope",
            UNKNOWN,
        );
        let failure = check_source("@nope var<private> x: i32 = ;").unwrap_err();
        assert_ne!(failure.diagnostics()[0].message, UNKNOWN);
    }

    // TASK-1618: 知らない綴りは診断にも Display にも Debug にも出ない。文言は短い ASCII。
    #[test]
    fn messages_do_not_carry_input() {
        let failure = check_source("@secret_name_xyz var<private> x: i32;").unwrap_err();
        let shown = format!("{failure} {failure:?} {:?}", failure.to_contract_error());
        assert!(!shown.contains("secret_name_xyz"));
        for message in [
            UNKNOWN,
            NOT_HERE,
            ARGS_NONE,
            ARGS_ONE,
            ARGS_RANGE,
            ARGS_IDENT,
            ARGS_IDENTS,
            ARGS_WORD,
            ARGS_DIAGNOSTIC,
            REPEATED,
            STAGE_REPEATED,
            GROUP_BINDING_PAIR,
            GROUP_BINDING_KIND,
            MUST_USE_VOID,
            NEEDS_WORKGROUP_SIZE,
            NEEDS_PAYLOAD,
            IO_COMBINATION,
            STATEMENT,
        ] {
            assert!(message.is_ascii() && message.len() <= 128, "{message}");
        }
    }

    // TASK-1618: 別のソースを渡されて綴りが引けないときは panic せず拒否する。
    #[test]
    fn unreadable_spelling_is_rejected() {
        let unit = parse_source("@vertex fn f() {}").unwrap();
        assert!(check_shape(&unit, "").is_err());
        assert!(check_shape(&unit, "@vertex fn f() {}").is_ok());
    }

    // TASK-1618: 引数の値は 0 以上 4294967295 以下の整数の定数式を受ける。
    #[test]
    fn argument_values_accept() {
        accept("@group(0) @binding(0) var<private> x: i32;");
        accept("@group(0u) @binding(1i) var<private> x: i32;");
        accept("@group(4294967295) @binding(4294967295u) var<private> x: i32;");
        accept("@group(0) @binding(k) var<private> x: i32;\nconst k = 1;");
        for value in [
            "2147483648",
            "3000000000",
            "4294967295",
            "4294967295u",
            "1 + 2",
            "u32(1.5)",
            "1i",
        ] {
            accept(&format!("@group(0) @binding({value}) var<private> x: i32;"));
        }
        for ty in ["i16", "u16"] {
            accept(&format!(
                "enable wgpu_int16;\n@group(0) @binding({ty}(1)) var<private> x: i32;"
            ));
        }
        accept("fn f(@location(0) a: f32, @location(k) b: f32) {}\nconst k = 1;");
        accept("fn f() -> @location(0) f32 { return 1; }");
        accept("struct S { @size(16) @align(16) a: f32, @size(k) b: f32 }\nconst k = 16;");
        accept("enable dual_source_blending;\nstruct S { @location(0) @blend_src(1) a: f32 }");
        accept("@id(-1) var<private> x: i32;");
    }

    // TASK-1618: 負の値・整数でない値・`override` の参照は、引数の式の位置で拒否する。
    #[test]
    fn argument_values_reject() {
        let decls = "override o: u32 = 1;\nvar<private> p: u32;\n";
        let bad = [
            "-1",
            "-1i",
            "1 - 2",
            "1.5",
            "1.0",
            "1f",
            "true",
            "vec2(0, 1)",
            "i64(1)",
            "u64(1)",
            "o",
            "o + 1",
            "p",
        ];
        for attribute in ["group", "binding"] {
            for value in bad {
                let other = if attribute == "group" {
                    "@binding(0)"
                } else {
                    "@group(0)"
                };
                let source = format!("{decls}@{attribute}({value}) {other} var<private> x: i32;");
                let failure = check_source(&source).expect_err(&source);
                let message = failure.diagnostics()[0].message.clone();
                assert!(
                    message == VALUE_NOT_CONSTANT || message == VALUE_RANGE,
                    "{source}: {message}"
                );
                let offset = source.find(&format!("@{attribute}(")).unwrap() + attribute.len() + 2;
                let location = failure.diagnostics()[0].location.as_ref().unwrap();
                assert_eq!(location.offset, u32::try_from(offset).unwrap(), "{source}");
            }
        }
        reject(
            "@group(-1) @binding(0) var<private> x: i32;",
            "-1",
            VALUE_RANGE,
        );
        reject(
            "@group(0) @binding(4294967296) var<private> x: i32;",
            "4294967296",
            VALUE_RANGE,
        );
        reject(
            "@group(1.5) @binding(0) var<private> x: i32;",
            "1.5",
            VALUE_NOT_CONSTANT,
        );
        reject(
            "override o: u32 = 1;\n@group(o) @binding(0) var<private> x: i32;",
            "o)",
            VALUE_NOT_CONSTANT,
        );
        reject(
            "@group(1 / 0) @binding(0) var<private> x: i32;",
            "/ 0",
            "division by zero in a constant expression",
        );
    }

    // TASK-1618: `@location` は仮引数・戻り値・メンバーのどれでも値を照らす。
    #[test]
    fn interface_values_reject() {
        let o = "override o: u32 = 1;\n";
        for value in ["-1", "1.5", "o"] {
            for source in [
                format!("{o}fn f(@location({value}) a: f32) {{}}"),
                format!("{o}fn f() -> @location({value}) f32 {{ return 1; }}"),
                format!("{o}struct S {{ @location({value}) a: f32 }}"),
            ] {
                let failure = check_source(&source).expect_err(&source);
                let message = &failure.diagnostics()[0].message;
                assert!(
                    message == VALUE_NOT_CONSTANT || message == VALUE_RANGE,
                    "{source}"
                );
            }
        }
        let blend = "enable dual_source_blending;\n";
        for value in ["-1", "1.5", "o"] {
            let source = format!(
                "{blend}{}struct S {{ @location(0) @blend_src({value}) a: f32 }}",
                "override o: u32 = 1;\n"
            );
            assert!(check_source(&source).is_err(), "{source}");
        }
        for attribute in ["size", "align"] {
            for value in ["-16", "16.0", "o"] {
                let source = format!("{o}struct S {{ @{attribute}({value}) a: f32 }}");
                assert!(check_source(&source).is_err(), "{source}");
            }
        }
    }

    // TASK-1618: 使われない宣言も照らし、宣言の中の順は名前の順に固定する。
    #[test]
    fn unused_declarations_and_order() {
        reject("fn f(@location(-1) a: f32) {}", "-1", VALUE_RANGE);
        reject("struct S { @location(-1) a: f32 }", "-1", VALUE_RANGE);
        reject(
            "@group(0) @binding(-1) var<private> x: i32;",
            "-1",
            VALUE_RANGE,
        );
        let source = "@binding(-1) @group(-1) var<private> x: i32;";
        let failure = check_source(source).expect_err(source);
        let offset = source.find("@group(").unwrap() + "@group(".len();
        let location = failure.diagnostics()[0].location.as_ref().unwrap();
        assert_eq!(location.offset, u32::try_from(offset).unwrap());
        let source = "struct S { @location(-1) @size(1.5) a: f32 }";
        let failure = check_source(source).expect_err(source);
        assert_eq!(failure.diagnostics()[0].message, VALUE_NOT_CONSTANT);
    }

    // TASK-1618: 新しい文言は固定の英語の句。
    #[test]
    fn value_messages_are_short_ascii() {
        for message in [VALUE_NOT_CONSTANT, VALUE_RANGE] {
            assert!(message.is_ascii() && message.len() <= 128);
        }
    }
}
