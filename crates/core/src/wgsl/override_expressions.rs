//! 選んだ入口点から届く `override` を使う式の評価（TASK-1622）。
//!
//! `override` の値を代入したうえで、`@workgroup_size`・届く `workgroup` 変数の配列の個数・
//! 届く `private` 変数の初期値・届く関数の本体の式を、定数式と同じ規則で評価する。
//! 失敗は固定の英語の句と位置で、識別子・渡した名前・ソースの断片は載せない。
//! 型は作業列でたどり再帰しない。評価の手数の上限は入口点 1 つの評価の全体で 1 つ。

use std::collections::HashSet;

use super::ast::{Declaration, Expression};
use super::check::{CheckedModule, OverrideIndex};
use super::const_eval::ConstEvaluator;
use super::entry_point::ComputeEntry;
use super::override_values::{OverrideValue, resolve_overrides};
use super::reachable::{overrides_in, reachable_declarations};
use super::render_entry::RenderEntry;
use super::resolve::SemanticError;
use super::span::Span;
use super::typecheck::{Checker, LocalTypes};
use super::typecheck_stmt::check_reached_bodies;
use super::types::{ArrayCount, Type};
use super::workgroup_size::{
    apply_override_values, declaration_of, entry_arguments, located_error, override_slots,
    resolved_size,
};
use crate::error::ContractError;
use crate::execution::PipelineConstant;

const COUNT_RESOLVED: &str = "array count with override values must be at least one";

/// `override` の値を代入して評価した結果。
///
/// 外から構造体式では作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::wgsl::OverrideEvaluation;
/// let _ = OverrideEvaluation { workgroup_size: [1, 1, 1] };
/// ```
#[derive(Clone)]
#[non_exhaustive]
pub struct OverrideEvaluation {
    workgroup_size: [u32; 3],
    values: Vec<(OverrideIndex, OverrideValue)>,
    /// `override` の宣言の添字ごとの、配列の個数として使える値（1 以上で `u32` に収まる整数）。
    counts: Vec<(u32, Option<u32>)>,
}

impl OverrideEvaluation {
    /// 代入した後の `@workgroup_size`。省いた次元は 1。
    pub fn workgroup_size(&self) -> [u32; 3] {
        self.workgroup_size
    }

    /// 入口点から届く `override` の値。`resolve_overrides` と同じ並び。
    pub fn overrides(&self) -> &[(OverrideIndex, OverrideValue)] {
        &self.values
    }

    /// `override`（宣言の添字）を配列の個数に使うときの個数。値が無い・整数でない・1 未満なら `None`。
    pub(crate) fn array_count(&self, declaration: u32) -> Option<u32> {
        self.counts
            .iter()
            .find(|(slot, _)| *slot == declaration)
            .and_then(|(_, count)| *count)
    }
}

impl std::fmt::Debug for OverrideEvaluation {
    /// 代入した後の大きさだけを出す。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OverrideEvaluation")
            .field("workgroup_size", &self.workgroup_size)
            .finish_non_exhaustive()
    }
}

fn count_of(value: OverrideValue) -> Option<u32> {
    match value {
        OverrideValue::I32(v) => u32::try_from(v).ok(),
        OverrideValue::U32(v) => Some(v),
        _ => None,
    }
    .filter(|n| *n >= 1)
}

/// 選んだ入口点から届く式を、`override` の値を代入して評価する。最初の 1 件の誤りで返す。
///
/// 照らす順は、入口点の所属（`InvalidArgument`）、`resolve_overrides` の誤り、代入した後の
/// `@workgroup_size`、届く宣言（宣言の順）、届く関数の本体。誤りは `ArtifactRejected`。
/// 0 での除算・あふれ・範囲外の変換（浮動小数から整数への変換は境界の値に寄せる）・1 未満の配列の個数が拒否される。
/// 届かない宣言と、値を渡した `override` の初期値は評価しない。
///
/// ```
/// use fandhe_silicon_core::capability::BackendKind;
/// use fandhe_silicon_core::execution::{FunctionConstantValue, PipelineConstant, PipelineConstantKey};
/// use fandhe_silicon_core::wgsl::{check_source, resolve_compute_entry, resolve_override_expressions};
/// let module = check_source(
///     "override n: u32;\nvar<workgroup> t: array<u32, n>;\n@compute @workgroup_size(n) fn e() { t[0] = 1u; }",
/// )
/// .unwrap();
/// let entry = resolve_compute_entry(&module, "e", BackendKind::Metal).unwrap();
/// let given = |v| [PipelineConstant {
///     key: PipelineConstantKey::Name("n"),
///     value: FunctionConstantValue::U32(v),
/// }];
/// let done = resolve_override_expressions(&module, &entry, &given(8)).unwrap();
/// assert_eq!(done.workgroup_size(), [8, 1, 1]);
/// assert!(resolve_override_expressions(&module, &entry, &given(0)).is_err());
/// ```
pub fn resolve_override_expressions(
    module: &CheckedModule,
    entry: &ComputeEntry,
    constants: &[PipelineConstant<'_>],
) -> Result<OverrideEvaluation, ContractError> {
    let arguments = entry_arguments(module, entry)?;
    evaluate_entry(
        module,
        entry.declaration(),
        entry.overrides(),
        arguments,
        constants,
    )
}

/// 描画の入口点の [`resolve_override_expressions`]。`entry` は `module` から選んだものを渡す。
///
/// `@workgroup_size` の引数は無く、結果の大きさは `[1, 1, 1]`。
pub(super) fn resolve_render_override_expressions(
    module: &CheckedModule,
    entry: &RenderEntry,
    constants: &[PipelineConstant<'_>],
) -> Result<OverrideEvaluation, ContractError> {
    let reached = reachable_declarations(module, entry.declaration());
    let overrides = overrides_in(module, &reached);
    evaluate_entry(module, entry.declaration(), &overrides, &[], constants)
}

/// 入口点の宣言の添字と、届く `override` の一覧から評価する。`arguments` は `@workgroup_size` の引数。
fn evaluate_entry(
    module: &CheckedModule,
    declaration: u32,
    overrides: &[OverrideIndex],
    arguments: &[Expression],
    constants: &[PipelineConstant<'_>],
) -> Result<OverrideEvaluation, ContractError> {
    let (unit, source, resolution) = module.parts();
    let values = resolve_overrides(module, overrides, constants)?;

    let evaluator = ConstEvaluator::new(unit, source, resolution).with_override_values();
    let count = |c: &Checker<'_>, e: &Expression| evaluator.count(c, e);
    let checker =
        Checker::new(unit, source, resolution, &count).map_err(|e| located_error(&e, source))?;
    apply_override_values(unit, &evaluator, &values)?;
    let workgroup_size = resolved_size(&evaluator, &checker, arguments, source)?;

    let slots = override_slots(unit);
    let mut counts = Vec::with_capacity(values.len());
    for (index, value) in &values {
        counts.push((declaration_of(&slots, *index)?, count_of(*value)));
    }
    let evaluation = OverrideEvaluation {
        workgroup_size,
        values,
        counts,
    };

    let reached = reachable_declarations(module, declaration);
    let located = |e: SemanticError| located_error(&e, source);
    for &number in &reached {
        let Some(declaration) = usize::try_from(number)
            .ok()
            .and_then(|i| unit.declarations.get(i))
        else {
            continue;
        };
        match declaration {
            Declaration::Variable(d) => {
                if let Some(e) = &d.initializer
                    && let Some(value) = evaluator
                        .evaluate(&checker, &LocalTypes::default(), e)
                        .map_err(located)?
                {
                    let target = checker.module_value(number).map(|typed| match &typed.ty {
                        Type::Reference { store, .. } => (**store).clone(),
                        ty => ty.clone(),
                    });
                    if let Some(target) = target {
                        evaluator
                            .convert(value, &target.concretize(), e.span)
                            .map_err(located)?;
                    }
                }
                if let Some(typed) = checker.module_value(number) {
                    check_counts(&evaluation, &checker, &typed.ty, d.name.span, source)?;
                }
            }
            Declaration::Function(f) => {
                for ty in checker.function_params(number).unwrap_or_default() {
                    check_counts(&evaluation, &checker, ty, f.name.span, source)?;
                }
                if let Some(Some(ty)) = checker.function_return(number) {
                    check_counts(&evaluation, &checker, &ty, f.name.span, source)?;
                }
            }
            _ => {}
        }
    }
    check_reached_bodies(&checker, unit, resolution, &evaluator, &reached).map_err(located)?;
    Ok(evaluation)
}

/// 型の中の `override` の個数が、代入した値で 1 以上の整数になることを照らす。
fn check_counts(
    evaluation: &OverrideEvaluation,
    checker: &Checker<'_>,
    ty: &Type,
    span: Span,
    source: &str,
) -> Result<(), ContractError> {
    let mut pending = vec![ty];
    let mut seen_structs = HashSet::new();
    while let Some(current) = pending.pop() {
        match current {
            Type::Array { element, count } => {
                if let ArrayCount::Override(declaration) = count
                    && evaluation.array_count(*declaration).is_none()
                {
                    return Err(located_error(
                        &SemanticError::new(COUNT_RESOLVED, span),
                        source,
                    ));
                }
                pending.push(element);
            }
            Type::BindingArray { element, .. } => pending.push(element),
            Type::Pointer { store, .. } | Type::Reference { store, .. } => pending.push(store),
            Type::Struct(number) if seen_structs.insert(*number) => {
                pending.extend(checker.struct_member_types(*number).into_iter().flatten());
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::BackendKind;
    use crate::execution::{FunctionConstantValue, PipelineConstantKey};
    use crate::wgsl::{check_source, parser, resolve_compute_entry};

    fn module(source: &str) -> CheckedModule {
        check_source(source).unwrap_or_else(|e| panic!("{source}: {e}"))
    }

    fn named(name: &'static str, value: u32) -> PipelineConstant<'static> {
        PipelineConstant {
            key: PipelineConstantKey::Name(name),
            value: FunctionConstantValue::U32(value),
        }
    }

    fn signed(name: &'static str, value: i32) -> PipelineConstant<'static> {
        PipelineConstant {
            key: PipelineConstantKey::Name(name),
            value: FunctionConstantValue::I32(value),
        }
    }

    fn run(
        source: &str,
        entry: &str,
        constants: &[PipelineConstant<'_>],
    ) -> Result<OverrideEvaluation, ContractError> {
        let m = module(source);
        let e = resolve_compute_entry(&m, entry, BackendKind::Metal).unwrap();
        resolve_override_expressions(&m, &e, constants)
    }

    fn reason(error: ContractError) -> String {
        match error {
            ContractError::ArtifactRejected { kind, reason } => {
                assert_eq!(kind, "wgsl");
                assert!(reason.is_ascii() && reason.len() <= 128, "{reason}");
                reason
            }
            other => panic!("{other:?}"),
        }
    }

    // 受理されるソースの全部入り。
    const FULL: &str = "override n: u32;\noverride k: u32 = 2;\n\
        var<workgroup> t: array<u32, n>;\n\
        var<private> p: u32 = n * 2u;\n\
        @compute @workgroup_size(n, k)\n\
        fn e() { let x = n + 1u; t[0] = x + p; }";

    // TASK-1622: 個数・private の初期値・本体の式をもつソースが通り、値が返る。
    #[test]
    fn accepts_all_positions() {
        let done = run(FULL, "e", &[named("n", 4)]).unwrap();
        assert_eq!(done.workgroup_size(), [4, 2, 1]);
        assert_eq!(done.overrides().len(), 2);
        assert_eq!(done.array_count(0), Some(4));
        assert!(format!("{done:?}").contains("workgroup_size"));
    }

    // TASK-1622: override を持たないモジュールは定数なしで通る。
    #[test]
    fn accepts_without_overrides() {
        let done = run(
            "@compute @workgroup_size(3) fn e() { let a = 1u + 2u; }",
            "e",
            &[],
        )
        .unwrap();
        assert_eq!(done.workgroup_size(), [3, 1, 1]);
        assert!(done.overrides().is_empty());
    }

    fn real(name: &'static str, value: f32) -> PipelineConstant<'static> {
        PipelineConstant {
            key: PipelineConstantKey::Name(name),
            value: FunctionConstantValue::F32(value),
        }
    }

    // TASK-1622: 本体の評価の失敗（0 での除算・剰余・範囲外の変換）。
    #[test]
    fn rejects_body_failures() {
        for body in ["let x = 4u / n;", "let x = 4u % n;"] {
            let source =
                format!("override n: u32;\n@compute @workgroup_size(1) fn e() {{ {body} }}");
            assert!(run(&source, "e", &[named("n", 2)]).is_ok(), "{body}");
            let text = reason(run(&source, "e", &[named("n", 0)]).unwrap_err());
            assert!(text.contains("zero"), "{text}");
        }
        let source = "override f: f32;\n@compute @workgroup_size(1) fn e() { let x = i32(quantizeToF16(f)); }";
        assert!(run(source, "e", &[real("f", 1.0e10)]).is_err());
        assert!(run(source, "e", &[real("f", 7.0)]).is_ok());
    }

    // TASK-1622: private の初期値の範囲外の変換・0 での除算。
    #[test]
    fn rejects_private_initializer() {
        let source = "override f: f32;\nvar<private> p: i32 = i32(quantizeToF16(f));\n@compute @workgroup_size(1) fn e() { p = 1; }";
        assert!(run(source, "e", &[real("f", 3.0)]).is_ok());
        assert!(run(source, "e", &[real("f", 1.0e10)]).is_err());
        let source = "override n: u32;\nvar<private> p: u32 = 8u / n;\n@compute @workgroup_size(1) fn e() { p = 1u; }";
        assert!(run(source, "e", &[named("n", 0)]).is_err());
    }

    // TASK-1622: 個数は 1 以上。
    #[test]
    fn rejects_bad_counts() {
        let source = "override n: u32;\nvar<workgroup> t: array<u32, n>;\n@compute @workgroup_size(1) fn e() { t[0] = 1u; }";
        let text = reason(run(source, "e", &[named("n", 0)]).unwrap_err());
        assert_eq!(text.split_once(": ").map(|x| x.1), Some(COUNT_RESOLVED));
        let source = "override n: i32;\nvar<workgroup> t: array<u32, n>;\n@compute @workgroup_size(1) fn e() { t[0] = 1u; }";
        assert!(run(source, "e", &[signed("n", -3)]).is_err());
        assert_eq!(
            run(source, "e", &[signed("n", 5)]).unwrap().array_count(0),
            Some(5)
        );
    }

    // TASK-1622: 個数は構造体のメンバー・入れ子の配列・ポインタの仮引数の中でも見る。
    #[test]
    fn checks_counts_in_nested_types() {
        for source in [
            "struct S { a: array<u32, n> }\nvar<workgroup> t: S;\n@compute @workgroup_size(1) fn e() { let p = &t; }",
            "struct S { a: array<u32, n> }\nstruct R { s: S, r: S }\nvar<workgroup> t: R;\n@compute @workgroup_size(1) fn e() { let p = &t; }",
            "var<workgroup> t: array<array<u32, n>, 2>;\n@compute @workgroup_size(1) fn e() { let p = &t; }",
            "fn f(p: ptr<workgroup, array<u32, n>>) {}\nvar<workgroup> t: array<u32, n>;\n@compute @workgroup_size(1) fn e() { f(&t); }",
        ] {
            let source = format!("override n: u32;\n{source}");
            assert!(run(&source, "e", &[named("n", 3)]).is_ok(), "{source}");
            assert!(run(&source, "e", &[named("n", 0)]).is_err(), "{source}");
        }
    }

    // TASK-1622: 関数の戻り値の型の個数も見る。
    #[test]
    fn checks_counts_in_return_types() {
        let source = "override n: u32;\nfn f() -> array<u32, n> { loop {} }\n@compute @workgroup_size(1) fn e() { f(); }";
        assert!(run(source, "e", &[named("n", 3)]).is_ok());
        assert!(run(source, "e", &[named("n", 0)]).is_err());
    }

    // TASK-1622: 届く範囲だけを見る。
    #[test]
    fn evaluates_reached_only() {
        let source = "override n: u32;\noverride m: u32;\n\
            fn only_b() { let x = 4u / m; }\n\
            @compute @workgroup_size(1) fn a() { let y = 2u / n; }\n\
            @compute @workgroup_size(1) fn b() { only_b(); }";
        assert!(run(source, "a", &[named("n", 1)]).is_ok());
        assert!(run(source, "b", &[named("m", 0)]).is_err());
        assert!(run(source, "b", &[named("m", 2)]).is_ok());
        let unreached = "override n: u32;\nfn dead() { let x = 4u / n; }\n@compute @workgroup_size(1) fn e() {}";
        assert!(run(unreached, "e", &[named("n", 0)]).is_ok());
    }

    // TASK-1622: 値を渡した override の初期値は評価しない。
    #[test]
    fn skips_initializer_of_given_override() {
        let source =
            "override b: u32;\noverride a: u32 = b;\n@compute @workgroup_size(a) fn e() {}";
        assert_eq!(
            run(source, "e", &[named("a", 3)]).unwrap().workgroup_size(),
            [3, 1, 1]
        );
        assert!(run(source, "e", &[]).is_err());
    }

    // TASK-1622: 照らす順。
    #[test]
    fn checks_in_order() {
        let source = "override n: u32;\noverride m: u32;\n\
            @compute @workgroup_size(n) fn e() { let x = 1u / m; }";
        let missing = reason(run(source, "e", &[named("n", 1)]).unwrap_err());
        assert!(!missing.contains("division"), "{missing}");
        let range = reason(run(source, "e", &[named("n", 0), named("m", 0)]).unwrap_err());
        assert!(range.contains("workgroup_size"), "{range}");
        let other = module(source);
        let entry = resolve_compute_entry(&other, "e", BackendKind::Metal).unwrap();
        let foreign = module(source);
        assert!(matches!(
            resolve_override_expressions(&foreign, &entry, &[]),
            Err(ContractError::InvalidArgument(_))
        ));
    }

    // TASK-1622: 手数の上限は入口点 1 つの評価の全体で 1 つ。
    #[test]
    fn rejects_too_many_steps() {
        let statement = "{ let a = n + n + n + n + n + n + n + n; }\n";
        let build = |count: usize| {
            format!(
                "override n: u32 = 1;\n@compute @workgroup_size(n) fn e() {{\n{}}}",
                statement.repeat(count)
            )
        };
        assert!(run_checked(&build(100)).is_ok());
        let text = reason(run_checked(&build(100_000)).unwrap_err());
        assert!(text.contains("too many steps"), "{text}");
    }

    fn run_checked(source: &str) -> Result<OverrideEvaluation, ContractError> {
        match check_source(source) {
            Ok(m) => {
                let e = resolve_compute_entry(&m, "e", BackendKind::Metal)?;
                resolve_override_expressions(&m, &e, &[])
            }
            Err(f) => Err(f.to_contract_error()),
        }
    }

    // TASK-1622: 深い入れ子でもスタックがあふれない。
    #[test]
    fn deep_nesting_does_not_overflow() {
        let depth = parser::MAX_NESTING_DEPTH - 2;
        for wrap in [
            format!("{}n{}", "(".repeat(depth), ")".repeat(depth)),
            format!("{}n{}", "1u + (".repeat(depth), ")".repeat(depth)),
        ] {
            let source = format!(
                "override n: u32 = 1;\n@compute @workgroup_size(1) fn e() {{ let x = {wrap}; }}"
            );
            std::thread::Builder::new()
                .stack_size(1280 * 1024)
                .spawn(move || {
                    let _ = run_checked(&source);
                })
                .unwrap()
                .join()
                .unwrap();
        }
    }

    // TASK-1622: 句に識別子と渡した名前が載らない。
    #[test]
    fn messages_do_not_carry_names() {
        let source = "override secret_name: u32;\nvar<workgroup> hidden_table: array<u32, secret_name>;\n@compute @workgroup_size(1) fn entry_fn() { hidden_table[0] = 1u; }";
        let m = module(source);
        let e = resolve_compute_entry(&m, "entry_fn", BackendKind::Metal).unwrap();
        let text =
            reason(resolve_override_expressions(&m, &e, &[named("secret_name", 0)]).unwrap_err());
        for word in ["secret_name", "hidden_table", "entry_fn"] {
            assert!(!text.contains(word), "{text}");
        }
        assert!(!format!("{e:?}").contains("entry_fn"));
    }
}
