//! 組み込み関数の結果に暗に入る型の能力の判定（TASK-1622）。
//!
//! `frexp` の f16 の版の結果はメンバー `exp` が i16 になるので、ソースに `i16` の綴りが無くても i16 の能力が要る。
//! 検査済みのモジュールの全体を型づけしながらたどり、該当する呼び出しがあれば `SHADER_I16` を引く。
//! 純粋関数で、入口点の選択に依らず、`enable` の宣言は見ない。panic せず、新しい再帰を持たない。

use std::cell::Cell;

use super::WgslScalar;
use super::acceptance::capability_insufficient;
use super::ast::{
    Accessor, Attribute, CallExpression, Declaration, Expression, ExpressionKind, TemplateList,
    TypeSpecifier,
};
use super::check::CheckedModule;
use super::const_eval::ConstEvaluator;
use super::extensions::first_satisfied;
use super::resolve::{Binding, Resolution, SemanticError};
use super::span::Span;
use super::typecheck::{Checker, LocalTypes};
use super::typecheck_stmt::{Seen, observe_bodies};
use super::types::{NamedType, Scalar, Type};
use super::validate::ValidationFailure;
use crate::capability::Capabilities;
use crate::error::ContractError;
use crate::feature_key::FEATURE_SHADER_I16;

/// 組み込み関数 `frexp` の綴り。
const FREXP: &str = "frexp";

/// `frexp` の f16 の版の結果が暗に要る i16 の能力を判定する。
///
/// 入口点を選んだ後に呼ぶ。入口点から届かない関数の中も見る。
/// 該当する呼び出しが無ければ能力を問い合わせずに `Ok`。あれば `SHADER_I16` を 1 回だけ引き、
/// 足りなければソースで最も前の該当する呼び出しの位置つきの `ArtifactRejected` を返す。
/// 型を引けない式があるときも拒否する（`@workgroup_size` の引数など、検査の通過後も型を見ていない所がある）。
///
/// ```
/// # use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
/// # static LIMITS: LimitsTable = LimitsTable {
/// #     max_buffer_bytes: 0,
/// #     max_dispatch_dims: [0, 0, 0],
/// #     max_texture_size: 0,
/// # };
/// # struct Caps(CapabilityLevel);
/// # impl Capabilities for Caps {
/// #     fn query(&self, _: FeatureId) -> CapabilityLevel {
/// #         self.0
/// #     }
/// #     fn limits(&self) -> &LimitsTable {
/// #         &LIMITS
/// #     }
/// # }
/// use fandhe_silicon_core::wgsl::{check_implicit_types, check_source};
/// let module = check_source("enable f16;\nfn f() { let a = frexp(1.0h); }").unwrap();
/// assert!(check_implicit_types(&module, &Caps(CapabilityLevel::S0)).is_err());
/// assert!(check_implicit_types(&module, &Caps(CapabilityLevel::S2)).is_ok());
/// ```
pub fn check_implicit_types<C: Capabilities + ?Sized>(
    module: &CheckedModule,
    caps: &C,
) -> Result<(), ContractError> {
    check_implicit_types_located(module, caps).map_err(|failure| failure.to_contract_error())
}

/// [`check_implicit_types`] の本体。拒否は診断に位置を持つ。
///
/// compute の検証の受理の段（`validate_compute::check_acceptance`）が、位置を落とさずに運ぶために呼ぶ。
pub(super) fn check_implicit_types_located<C: Capabilities + ?Sized>(
    module: &CheckedModule,
    caps: &C,
) -> Result<(), ValidationFailure> {
    let (unit, source, resolution) = module.parts();
    let scan = Scan {
        source,
        resolution,
        earliest: Cell::new(None),
    };
    scan.run(unit)
        .map_err(|e| ValidationFailure::semantic(e, source))?;
    let Some(span) = scan.earliest.get() else {
        return Ok(());
    };
    first_satisfied(&[FEATURE_SHADER_I16], caps).map_err(|seen| {
        let location = span.location(source);
        let error = capability_insufficient(WgslScalar::I16.name(), &seen, location);
        ValidationFailure::rejection(error, location)
    })
}

/// 走査の状態。該当する呼び出しのうちソースで最も前の範囲を残す。
struct Scan<'s> {
    source: &'s str,
    resolution: &'s Resolution,
    earliest: Cell<Option<Span>>,
}

impl Scan<'_> {
    /// 関数の本体と `const_assert` を型づけの流れでたどり、残りのモジュールの宣言を自分でたどる。
    fn run(&self, unit: &super::ast::TranslationUnit) -> Result<(), SemanticError> {
        let evaluator = ConstEvaluator::new(unit, self.source, self.resolution);
        let count = |c: &Checker<'_>, e: &Expression| evaluator.count(c, e);
        let checker = Checker::new(unit, self.source, self.resolution, &count)?;
        let observer = |c: &Checker<'_>, l: &LocalTypes, s: Seen<'_>| self.seen(c, l, s);
        observe_bodies(&checker, unit, self.resolution, &observer)?;
        let mut roots: Vec<&Expression> = Vec::new();
        for declaration in &unit.declarations {
            collect_declaration(declaration, &mut roots);
        }
        self.drain(&checker, &LocalTypes::default(), roots)
    }

    /// 型づけを終えた 1 件の通知から、中の式をすべてたどる。
    fn seen(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        seen: Seen<'_>,
    ) -> Result<(), SemanticError> {
        let mut pending: Vec<&Expression> = Vec::new();
        match seen {
            Seen::Expression(e) => pending.push(e),
            Seen::Call(call) => self.call(checker, locals, call, &mut pending)?,
            Seen::Type(spec) => push_type(spec, &mut pending),
            Seen::Write { .. } => {}
        }
        self.drain(checker, locals, pending)
    }

    /// 積んだ式の部分式を、明示の作業列で尽きるまでたどる。
    fn drain(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        mut pending: Vec<&Expression>,
    ) -> Result<(), SemanticError> {
        while let Some(e) = pending.pop() {
            match &e.kind {
                ExpressionKind::Literal(_) => {}
                ExpressionKind::Identifier(i) => {
                    push_template(i.template_list.as_ref(), &mut pending)
                }
                ExpressionKind::Call(call) => self.call(checker, locals, call, &mut pending)?,
                ExpressionKind::Paren(inner) => pending.push(inner),
                ExpressionKind::Unary(u) => pending.push(&u.operand),
                ExpressionKind::Postfix(p) => {
                    pending.push(&p.base);
                    for accessor in &p.accessors {
                        if let Accessor::Index { index, .. } = accessor {
                            pending.push(index);
                        }
                    }
                }
                ExpressionKind::Binary(b) => {
                    pending.push(&b.first);
                    pending.extend(b.rest.iter().map(|r| &r.operand));
                }
            }
        }
        Ok(())
    }

    /// 呼び出しが `frexp` の f16 の版なら範囲を残し、引数とテンプレート引数を積む。
    fn call<'x>(
        &self,
        checker: &Checker<'_>,
        locals: &LocalTypes,
        call: &'x CallExpression,
        pending: &mut Vec<&'x Expression>,
    ) -> Result<(), SemanticError> {
        let builtin = matches!(
            self.resolution.binding(&call.callee.name),
            Some(Binding::BuiltinFunction)
        );
        if builtin && call.callee.name.text(self.source) == Some(FREXP) {
            let typed = checker.call_typed(locals, call)?;
            if let Some(Type::Named(NamedType::FrexpResult {
                scalar: Scalar::Concrete(WgslScalar::F16),
                ..
            })) = typed.result.map(|t| t.ty)
            {
                self.note(call.span);
            }
        }
        pending.extend(call.arguments.iter());
        push_template(call.callee.template_list.as_ref(), pending);
        Ok(())
    }

    /// 範囲の offset が最小のものを残す。
    fn note(&self, span: Span) {
        let keep = self
            .earliest
            .get()
            .is_none_or(|current| span.offset < current.offset);
        if keep {
            self.earliest.set(Some(span));
        }
    }
}

fn push_template<'x>(list: Option<&'x TemplateList>, out: &mut Vec<&'x Expression>) {
    if let Some(list) = list {
        out.extend(list.arguments.iter());
    }
}

fn push_type<'x>(spec: &'x TypeSpecifier, out: &mut Vec<&'x Expression>) {
    push_template(spec.template_list.as_ref(), out);
}

fn push_attributes<'x>(attributes: &'x [Attribute], out: &mut Vec<&'x Expression>) {
    for attribute in attributes {
        if let Some(arguments) = &attribute.arguments {
            out.extend(arguments.iter());
        }
    }
}

/// 型づけの流れでは通らないモジュールの宣言の式（型・初期値・属性の引数）を積む。関数の本体は含めない。
fn collect_declaration<'x>(declaration: &'x Declaration, out: &mut Vec<&'x Expression>) {
    match declaration {
        Declaration::Variable(d) => {
            push_attributes(&d.attributes, out);
            push_template(d.template_list.as_ref(), out);
            if let Some(ty) = &d.ty {
                push_type(ty, out);
            }
            out.extend(d.initializer.iter());
        }
        Declaration::Override(d) => {
            push_attributes(&d.attributes, out);
            if let Some(ty) = &d.ty {
                push_type(ty, out);
            }
            out.extend(d.initializer.iter());
        }
        Declaration::Const(d) => {
            if let Some(ty) = &d.ty {
                push_type(ty, out);
            }
            out.push(&d.initializer);
        }
        Declaration::Alias(d) => push_type(&d.ty, out),
        Declaration::Struct(d) => {
            for member in &d.members {
                push_attributes(&member.attributes, out);
                push_type(&member.ty, out);
            }
        }
        Declaration::Function(f) => {
            push_attributes(&f.attributes, out);
            for parameter in &f.parameters {
                push_attributes(&parameter.attributes, out);
                push_type(&parameter.ty, out);
            }
            if let Some(ret) = &f.return_type {
                push_attributes(&ret.attributes, out);
                push_type(&ret.ty, out);
            }
        }
        Declaration::ConstAssert(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{CapabilityLevel, FeatureId, LimitsTable};
    use crate::wgsl::{check_source, parser};

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: 0,
        max_dispatch_dims: [0, 0, 0],
        max_texture_size: 0,
    };

    /// 段階を選べて、問合せの回数を数える能力。
    struct Caps {
        level: CapabilityLevel,
        queries: Cell<u32>,
    }

    impl Caps {
        fn new(level: CapabilityLevel) -> Self {
            Self {
                level,
                queries: Cell::new(0),
            }
        }
    }

    impl Capabilities for Caps {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            self.queries.set(self.queries.get() + 1);
            self.level
        }

        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
    }

    fn judge(source: &str, level: CapabilityLevel) -> (Result<(), ContractError>, u32) {
        let module = check_source(source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
        let caps = Caps::new(level);
        let result = check_implicit_types(&module, &caps);
        (result, caps.queries.get())
    }

    fn reason(error: ContractError) -> String {
        match error {
            ContractError::ArtifactRejected { kind, reason } => {
                assert_eq!(kind, "wgsl");
                assert!(reason.len() <= 128, "{reason}");
                reason
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    /// 最初の `frexp(` の行と列（1 始まり）。
    fn first_call(source: &str) -> (usize, usize) {
        let offset = source.find("frexp(").expect("marker");
        let before = &source[..offset];
        let line = before.matches('\n').count() + 1;
        let column = offset - before.rfind('\n').map_or(0, |i| i + 1) + 1;
        (line, column)
    }

    /// 能力なしで、最初の `frexp(` の位置で拒否され、能力ありなら受理される。
    fn assert_rejected(source: &str) {
        let (result, queries) = judge(source, CapabilityLevel::S0);
        let (line, column) = first_call(source);
        let text = reason(result.expect_err(source));
        let prefix = format!("{line}:{column}: language item not supported by device: i16: ");
        assert!(text.starts_with(&prefix), "{source}\n{text}");
        assert!(text.contains("SHADER_I16="), "{text}");
        assert_eq!(queries, 1, "{source}");
        assert!(judge(source, CapabilityLevel::S2).0.is_ok(), "{source}");
    }

    fn in_main(body: &str) -> String {
        format!("enable f16;\n@compute @workgroup_size(1) fn main() {{ {body} }}\n")
    }

    // TASK-1622: 拒否は句・鍵・位置まで決まり、`enable wgpu_int16` の有無を見ない。
    #[test]
    fn rejects_without_the_capability_and_accepts_with_it() {
        let source = in_main("let a = frexp(1.0h);");
        let (result, _) = judge(&source, CapabilityLevel::S0);
        let text = reason(result.unwrap_err());
        assert_eq!(
            text,
            "2:49: language item not supported by device: i16: SHADER_I16=S0"
        );
        assert!(judge(&source, CapabilityLevel::S2).0.is_ok());
        let with_enable = format!("enable wgpu_int16;\n{source}");
        let (result, _) = judge(&with_enable, CapabilityLevel::S0);
        assert!(reason(result.unwrap_err()).contains("language item not supported by device: i16"));
        assert!(judge(&with_enable, CapabilityLevel::S2).0.is_ok());
    }

    // TASK-1622: ベクトルの版、`.fract` だけを使う場合、結果を使わない場合。
    #[test]
    fn vector_member_access_and_discarded_results_are_rejected() {
        assert_rejected(&in_main("let a = frexp(vec3<f16>(1.0h));"));
        assert_rejected(&in_main("let a = frexp(1.0h).fract;"));
        assert_rejected(&in_main("_ = frexp(1.0h);"));
    }

    // TASK-1622: 入口点から届かない関数の中も見る。
    #[test]
    fn unreachable_functions_are_scanned() {
        let source = "enable f16;\nfn unused() { let a = frexp(1.0h); }\n\
            @compute @workgroup_size(1) fn main() {}\n";
        assert_rejected(source);
    }

    // TASK-1622: 対象でない呼び出しは能力を問い合わせない。
    #[test]
    fn other_calls_do_not_query() {
        for body in [
            "let a = frexp(1.0);",
            "let a = frexp(1.0f);",
            "let a = modf(1.0h);",
            "let a = 1.0h;",
        ] {
            let (result, queries) = judge(&in_main(body), CapabilityLevel::S0);
            assert!(result.is_ok(), "{body}");
            assert_eq!(queries, 0, "{body}");
        }
        let (result, queries) = judge("fn f() {}", CapabilityLevel::S0);
        assert!(result.is_ok());
        assert_eq!(queries, 0);
    }

    // TASK-1622: 利用者が宣言した同名の関数は対象でない。
    #[test]
    fn user_declared_function_is_not_the_builtin() {
        let source = "enable f16;\nfn frexp(a: f16) -> f16 { return a; }\n\
            fn g() { let b = frexp(1.0h); }\n";
        let (result, queries) = judge(source, CapabilityLevel::S0);
        assert!(result.is_ok());
        assert_eq!(queries, 0);
    }

    // TASK-1622: 関数の中の文と式の位置。内側で宣言した変数を引数にする形を含む。
    #[test]
    fn statement_positions_are_scanned() {
        let bodies = [
            "frexp(1.0h);",
            "let a = frexp(1.0h);",
            "var a = frexp(1.0h);",
            "const a = frexp(1.0h);",
            "var v: f16; v = frexp(1.0h).fract;",
            "var v: f16; v += frexp(1.0h).fract;",
            "if frexp(1.0h).fract > 0.0h { }",
            "if true { } else if frexp(1.0h).fract > 0.0h { }",
            "switch i32(frexp(1.0h).fract) { default { } }",
            "switch 1 { case i32(frexp(1.0h).fract) { } default { } }",
            "while frexp(1.0h).fract > 0.0h { }",
            "for (var x = frexp(1.0h).fract; x > 0.0h; ) { }",
            "for (var x = 1.0h; frexp(x).fract > 0.0h; ) { }",
            "for (var x = 1.0h; x > 0.0h; x += frexp(x).fract) { }",
            "loop { continuing { let t = 1.0h; break if frexp(t).fract > 0.0h; } }",
            "const_assert frexp(1.0h).fract > 0.0h;",
            "var arr: array<i32, 4>; let a = arr[i32(frexp(1.0h).fract)];",
            "let a = max(frexp(1.0h).fract, 0.0h);",
            "let a: array<i32, i32(frexp(1.0h).fract) + 1> = array<i32, 1>();",
        ];
        for body in bodies {
            if check_source(&in_main(body)).is_err() {
                panic!("source rejected by check_source: {body}");
            }
            assert_rejected(&in_main(body));
        }
        let source = "enable f16;\nfn g() -> f16 { return frexp(1.0h).fract; }\n";
        assert_rejected(source);
    }

    // TASK-1622: モジュールの宣言の式と属性の引数。
    #[test]
    fn module_positions_are_scanned() {
        let decls = [
            "const c = frexp(1.0h).fract;",
            "override o: f16 = frexp(1.0h).fract;",
            "var<private> p: f16 = frexp(1.0h).fract;",
            "var<private> a: array<f32, i32(frexp(1.0h).fract) + 1>;",
            "@compute @workgroup_size(u32(frexp(1.0h).fract * 2.0h)) fn main() {}",
            "struct S { @size(u32(frexp(1.0h).fract * 16.0h)) a: f32 }",
            "const_assert frexp(1.0h).fract > 0.0h;",
        ];
        for decl in decls {
            let source = format!("enable f16;\n{decl}\n");
            if check_source(&source).is_err() {
                panic!("source rejected by check_source: {decl}");
            }
            assert_rejected(&source);
        }
    }

    // TASK-1622: 該当が複数なら、ソースで前の方の位置を使い、能力は 1 回だけ引く。
    #[test]
    fn earliest_call_is_reported() {
        let source = "enable f16;\nfn f() { let a = frexp(2.0h); let b = frexp(1.0h); }\n\
            const c = frexp(1.0h).fract;\n";
        assert_rejected(source);
        let source = "enable f16;\nconst c = frexp(1.0h).fract;\nfn f() { let a = frexp(2.0h); }\n";
        assert_rejected(source);
    }

    // TASK-1622: 型を引けない引数は panic せず拒否する。
    #[test]
    fn untypable_arguments_are_rejected() {
        let source = "@compute @workgroup_size(frexp(true).exp) fn main() {}\n";
        let (result, _) = judge(source, CapabilityLevel::S2);
        reason(result.unwrap_err());
    }

    // TASK-1622: 失敗の句にソースの識別子を載せない。
    #[test]
    fn rejection_does_not_leak_identifiers() {
        let source = in_main("let secret_name = frexp(1.0h);");
        let (result, _) = judge(&source, CapabilityLevel::S0);
        assert!(!reason(result.unwrap_err()).contains("secret_name"));
    }

    const STACK_BYTES: usize = 1280 * 1024;
    const NEST: usize = parser::MAX_NESTING_DEPTH - 2;

    fn rejects_on_small_stack(source: String) {
        std::thread::Builder::new()
            .stack_size(STACK_BYTES)
            .spawn(move || {
                let (result, _) = judge(&source, CapabilityLevel::S0);
                assert!(result.is_err());
            })
            .expect("spawn")
            .join()
            .expect("no panic");
    }

    // TASK-1622: 構文の上限の内側の深い入力でスタックがあふれない。
    #[test]
    fn deep_inputs_do_not_overflow() {
        let call = format!("{}1.0h{}", "frexp(".repeat(NEST), ").fract".repeat(NEST));
        rejects_on_small_stack(in_main(&format!("let a = {call};")));
        let blocks = format!(
            "{}let a = frexp(1.0h);{}",
            "if true { ".repeat(NEST - 1),
            " }".repeat(NEST - 1)
        );
        rejects_on_small_stack(in_main(&blocks));
    }
}
