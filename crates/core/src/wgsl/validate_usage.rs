//! 入口点ごとの資源の使い方の検証（TASK-1619）。crate の中だけにある。
//!
//! 入口点から届く `var` と `discard` を見て、`@group`・`@binding` の重なり、
//! `var<immediate>` の 2 つ以上の使用、fragment 以外の段から届く `discard` を拒否する。
//! 失敗は固定の英語の句と位置で、入力の断片を載せない。panic せず、新しい再帰を持たない。

use std::collections::HashSet;

use super::acceptance::AddressSpace;
use super::ast::{Attribute, Declaration, TranslationUnit, VariableDecl};
use super::const_eval::ConstEvaluator;
use super::overrides::constant_integer;
use super::resolve::SemanticError;
use super::span::Span;
use super::typecheck::Checker;
use super::types::Type;
use super::validate::{Budget, EntryPoint};
use crate::binding::ShaderStageSet;

const DISCARD_STAGE: &str = "discard needs a fragment entry point";
pub(super) const MANY_IMMEDIATES: &str = "entry point uses more than one immediate variable";
const SAME_BINDING: &str = "entry point uses two resources with the same @group and @binding";
const BINDING_VALUE: &str = "resource binding value is unavailable";

/// 変数 1 件の、判定に使う事実。
struct VarFacts {
    immediate: bool,
    binding: Option<(u32, u32)>,
    span: Span,
}

/// 属性の値（整数 1 つ）。属性が無ければ `None`。
fn attribute_u32(
    checker: &Checker<'_>,
    evaluator: &ConstEvaluator<'_>,
    attributes: &[Attribute],
    source: &str,
    name: &str,
) -> Result<Option<u32>, SemanticError> {
    let Some(attribute) = attributes
        .iter()
        .find(|a| a.name.text(source) == Some(name))
    else {
        return Ok(None);
    };
    let Some(argument) = attribute.arguments.as_ref().and_then(|a| a.first()) else {
        return Ok(None);
    };
    let value = constant_integer(checker, evaluator, argument, BINDING_VALUE)?;
    u32::try_from(value)
        .map(Some)
        .map_err(|_| SemanticError::new(BINDING_VALUE, attribute.span))
}

/// 変数 1 件の `(@group, @binding)`。どちらかが無ければ `None`。
pub(super) fn variable_binding(
    checker: &Checker<'_>,
    evaluator: &ConstEvaluator<'_>,
    variable: &VariableDecl,
    source: &str,
) -> Result<Option<(u32, u32)>, SemanticError> {
    let group = attribute_u32(checker, evaluator, &variable.attributes, source, "group")?;
    let binding = attribute_u32(checker, evaluator, &variable.attributes, source, "binding")?;
    Ok(group.zip(binding))
}

/// 宣言ごとの変数の事実の表を作る。変数でない宣言は `None`。
fn variable_facts(
    checker: &Checker<'_>,
    unit: &TranslationUnit,
    source: &str,
    evaluator: &ConstEvaluator<'_>,
    budget: &Budget,
) -> Result<Vec<Option<VarFacts>>, SemanticError> {
    let mut table = Vec::with_capacity(unit.declarations.len());
    for (index, declaration) in unit.declarations.iter().enumerate() {
        let Declaration::Variable(variable) = declaration else {
            table.push(None);
            continue;
        };
        budget.tick(1, variable.span)?;
        let immediate = u32::try_from(index)
            .ok()
            .and_then(|n| checker.module_value(n))
            .is_some_and(|t| {
                matches!(
                    t.ty,
                    Type::Reference {
                        space: AddressSpace::Immediate,
                        ..
                    }
                )
            });
        let group = attribute_u32(checker, evaluator, &variable.attributes, source, "group")?;
        let binding = attribute_u32(checker, evaluator, &variable.attributes, source, "binding")?;
        table.push(Some(VarFacts {
            immediate,
            binding: group.zip(binding),
            span: variable.span,
        }));
    }
    Ok(table)
}

/// 入口点ごとの使い方を照らす。最初の 1 件で止める。
#[allow(clippy::too_many_arguments)]
pub(super) fn check_entry_usage(
    checker: &Checker<'_>,
    unit: &TranslationUnit,
    source: &str,
    evaluator: &ConstEvaluator<'_>,
    entries: &[EntryPoint],
    stages: &[ShaderStageSet],
    discards: &[(u32, Span)],
    budget: &Budget,
) -> Result<(), SemanticError> {
    for &(function, span) in discards {
        budget.tick(1, span)?;
        let Some(union) = usize::try_from(function)
            .ok()
            .and_then(|i| stages.get(i))
            .copied()
        else {
            return Err(SemanticError::new(BINDING_VALUE, span));
        };
        // どの入口点からも届かない関数は NONE で、段の制約を受けないので通す。
        if union != ShaderStageSet::NONE && !ShaderStageSet::FRAGMENT.contains(union) {
            return Err(SemanticError::new(DISCARD_STAGE, span));
        }
    }
    let facts = variable_facts(checker, unit, source, evaluator, budget)?;
    for entry in entries {
        let mut immediates: u32 = 0;
        let mut bindings: HashSet<(u32, u32)> = HashSet::new();
        for &index in &entry.variables {
            let Some(var) = usize::try_from(index)
                .ok()
                .and_then(|i| facts.get(i))
                .and_then(Option::as_ref)
            else {
                return Err(SemanticError::new(BINDING_VALUE, Span::new(0, 0)));
            };
            budget.tick(1, var.span)?;
            if var.immediate {
                immediates = immediates
                    .checked_add(1)
                    .ok_or_else(|| SemanticError::new(MANY_IMMEDIATES, var.span))?;
                if immediates > 1 {
                    return Err(SemanticError::new(MANY_IMMEDIATES, var.span));
                }
            }
            if let Some(key) = var.binding
                && !bindings.insert(key)
            {
                return Err(SemanticError::new(SAME_BINDING, var.span));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::check::check_source;
    use super::super::validate::{Budget, validate, validate_with};
    use crate::error::ContractError;

    /// 検査は通り、検証で拒否される。`(行, 列, 句)` を返す。
    fn reject(source: &str) -> (u32, u32, String) {
        let m = check_source(source).unwrap();
        let failure = validate(&m).expect_err("must be rejected");
        let ContractError::ArtifactRejected { kind, reason } = failure.to_contract_error() else {
            panic!("not a rejection");
        };
        assert_eq!(kind, "wgsl");
        assert!(reason.len() <= 128, "{reason}");
        assert!(!reason.contains("secret_name"), "{reason}");
        let mut parts = reason.splitn(3, ':');
        let line = parts.next().unwrap().parse().unwrap();
        let col = parts.next().unwrap().parse().unwrap();
        (line, col, parts.next().unwrap().trim().to_string())
    }

    fn accept(source: &str) {
        let m = check_source(source).unwrap();
        assert!(validate(&m).is_ok(), "{source}");
    }

    const TWO_BINDINGS: &str = "@group(0) @binding(0) var<uniform> a: vec4f;\n\
        @group(0) @binding(0) var<storage, read> secret_name: array<u32>;\n";

    // TASK-1619: 同じ入口点が同じ (group, binding) の資源を 2 つ使うと拒否する。
    #[test]
    fn binding_overlap_direct() {
        let src = format!(
            "{TWO_BINDINGS}@compute @workgroup_size(1) fn e() {{ _ = a; _ = secret_name[0]; }}"
        );
        let (line, col, reason) = reject(&src);
        assert_eq!((line, col), (2, 1));
        assert!(reason.contains("@group and @binding"), "{reason}");
    }

    // TASK-1619: 宣言の順を入れ替えても、同じ (group, binding) の重なりは拒否される。
    #[test]
    fn binding_overlap_declaration_order() {
        reject(
            "@group(0) @binding(0) var<storage, read> secret_name: array<u32>;\n\
            @group(0) @binding(0) var<uniform> a: vec4f;\n\
            @compute @workgroup_size(1) fn e() { _ = a; _ = secret_name[0]; }",
        );
        reject(
            "@binding(0) @group(0) var<uniform> a: vec4f;\n\
            @group(0) @binding(0) var<storage, read> secret_name: array<u32>;\n\
            @compute @workgroup_size(1) fn e() { _ = secret_name[0]; _ = a; }",
        );
    }

    // TASK-1619: 補助の関数を通した使用も数える。
    #[test]
    fn binding_overlap_via_helper() {
        let src = format!(
            "{TWO_BINDINGS}fn h() -> u32 {{ return secret_name[0]; }}\n\
            @compute @workgroup_size(1) fn e() {{ _ = a; _ = h(); }}"
        );
        assert_eq!(reject(&src).0, 2);
    }

    // TASK-1619: 綴りが違っても値が同じなら重なる。
    #[test]
    fn binding_overlap_by_value() {
        reject(
            "const b = 0u;\n\
            @group(0) @binding(b) var<uniform> a: vec4f;\n\
            @group(0) @binding(0) var t: texture_2d<f32>;\n\
            @fragment fn e() -> @location(0) vec4f { _ = a; _ = textureLoad(t, vec2u(0), 0); return vec4f(); }",
        );
    }

    // TASK-1619: 別の入口点・使われない資源・binding が違うものは通る。
    #[test]
    fn binding_overlap_accepts() {
        accept(&format!(
            "{TWO_BINDINGS}@compute @workgroup_size(1) fn e1() {{ _ = a; }}\n\
            @compute @workgroup_size(1) fn e2() {{ _ = secret_name[0]; }}"
        ));
        accept(&format!(
            "{TWO_BINDINGS}@compute @workgroup_size(1) fn e1() {{ _ = a; }}"
        ));
        accept(
            "@group(0) @binding(0) var<uniform> a: vec4f;\n\
            @group(0) @binding(1) var s: sampler;\n\
            @group(1) @binding(0) var<uniform> c: vec4f;\n\
            @compute @workgroup_size(1) fn e() { _ = a; _ = c; }",
        );
    }

    // TASK-1619: var<immediate> は入口点ごとに 1 つまで。
    #[test]
    fn immediate_limit() {
        let decl = "enable immediate_address_space;\nvar<immediate> p: u32;\nvar<immediate> secret_name: u32;\n";
        let (line, _, reason) = reject(&format!(
            "{decl}@compute @workgroup_size(1) fn e() {{ _ = p; _ = secret_name; }}"
        ));
        assert_eq!(line, 3);
        assert!(reason.contains("immediate"), "{reason}");
        reject(&format!(
            "{decl}fn h() -> u32 {{ return secret_name; }}\n\
            @compute @workgroup_size(1) fn e() {{ _ = p; _ = h(); }}"
        ));
        accept(&format!(
            "{decl}@compute @workgroup_size(1) fn e1() {{ _ = p; }}\n\
            @compute @workgroup_size(1) fn e2() {{ _ = secret_name; }}"
        ));
        accept(&format!(
            "{decl}@compute @workgroup_size(1) fn e() {{ _ = p; }}"
        ));
    }

    // TASK-1619: discard は fragment だけから届く関数でだけ通る。
    #[test]
    fn discard_stage() {
        accept("@fragment fn f() { discard; }");
        accept("fn h() { discard; }\n@fragment fn f() { h(); }\nfn unused() { discard; }");
        let (line, col, reason) = reject("@compute @workgroup_size(1) fn c() {\n    discard;\n}");
        assert_eq!((line, col), (2, 5));
        assert!(reason.contains("discard"), "{reason}");
        reject("@vertex fn v() -> @builtin(position) vec4f { discard; return vec4f(); }");
        reject(
            "fn h() { discard; }\n@fragment fn f() { h(); }\n\
            @compute @workgroup_size(1) fn c() { h(); }",
        );
    }

    // TASK-1619: 微分を許さない段からの呼び出しは拒否される。
    #[test]
    fn derivative_in_compute() {
        reject(
            "fn h() -> f32 { return dpdx(1.0f); }\n\
            @compute @workgroup_size(1) fn c() { _ = h(); }",
        );
    }

    // TASK-1619: 届く var だけが昇順で入る。
    #[test]
    fn variables_listed() {
        let m = check_source(
            "var<private> a: u32;\nvar<private> b: u32;\nvar<private> c: u32;\n\
            @compute @workgroup_size(1) fn e() { c = 1; a = 2; }",
        )
        .unwrap();
        let v = validate(&m).unwrap();
        assert_eq!(v.entries()[0].variables, vec![0, 2]);
    }

    // TASK-1619: 手数の上限は位置つきの固定の句で拒否する。
    #[test]
    fn step_limit() {
        let src = format!("{TWO_BINDINGS}@compute @workgroup_size(1) fn e() {{ _ = a; }}");
        let m = check_source(&src).unwrap();
        let mut failed = false;
        for n in 1..2000 {
            match validate_with(&m, &Budget::with_limit(n)) {
                Err(f) => {
                    let ContractError::ArtifactRejected { reason, .. } = f.to_contract_error()
                    else {
                        panic!()
                    };
                    assert!(reason.contains("too many validation steps"), "{reason}");
                    assert!(reason.chars().next().unwrap().is_ascii_digit(), "{reason}");
                    failed = true;
                }
                Ok(_) => {
                    assert!(failed);
                    return;
                }
            }
        }
        panic!("never passed");
    }
}
