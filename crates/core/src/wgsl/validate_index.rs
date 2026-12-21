//! 検証の段の定数の添字の範囲の検査（TASK-1619）。crate の中だけにある。
//!
//! 検査を通した関数の本体で、値が検証の時点で決まる添字を、基底の長さに照らす。
//! 負の値と、長さの決まる基底の長さ以上の値を拒否する。判定は値と長さを受ける純粋な関数で、
//! 後の段が `override` を代入した後の長さでも呼べる。失敗は固定の英語の句と位置で、入力の断片を載せない。
//! 式の木は明示の作業列でたどり、新しい再帰を持たない。panic しない。

use super::ast::{Accessor, Expression, ExpressionKind, TemplateList};
use super::const_eval::{ConstEvaluator, ConstValue, size_len};
use super::resolve::SemanticError;
use super::span::Span;
use super::typecheck::{Checker, LocalTypes, Stage};
use super::typecheck_stmt::Seen;
use super::types::{ArrayCount, Type};
use super::validate::Budget;
use super::validate_layout::OverrideCounts;

const OUT_OF_BOUNDS: &str = "constant index is out of bounds";
const NO_VALUE: &str = "constant index has no value";

/// 添字を当てる先の長さ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IndexBound {
    /// 検証の時点で決まる長さ。
    Known(u64),
    /// 個数が `override` の配列。値は `override` の識別の番号。
    Override(u32),
    /// 長さの決まらないもの。
    Unbounded,
}

/// 添字の値 `value` を長さ `bound` に照らす。負、または決まった長さ以上なら `span` の位置で拒否する。
pub(super) fn check_constant_index(
    value: i128,
    bound: &IndexBound,
    span: Span,
) -> Result<(), SemanticError> {
    let out = match bound {
        IndexBound::Known(length) => value < 0 || value >= i128::from(*length),
        IndexBound::Override(_) | IndexBound::Unbounded => value < 0,
    };
    if out {
        Err(SemanticError::new(OUT_OF_BOUNDS, span))
    } else {
        Ok(())
    }
}

/// 添字を当てる基底の中の型から長さを引く。添字を当てられない型は `None`。
pub(super) fn index_bound(inner: &Type) -> Option<IndexBound> {
    let known = |n: usize| IndexBound::Known(u64::try_from(n).unwrap_or(u64::MAX));
    Some(match inner {
        Type::Array { count, .. } => match count {
            ArrayCount::Fixed(n) => IndexBound::Known(u64::from(*n)),
            ArrayCount::Override(d) => IndexBound::Override(*d),
            ArrayCount::Runtime => IndexBound::Unbounded,
        },
        Type::BindingArray { count, .. } => {
            count.map_or(IndexBound::Unbounded, |n| IndexBound::Known(u64::from(n)))
        }
        Type::Vector { size, .. } => known(size_len(*size)),
        Type::Matrix { columns, .. } => known(size_len(*columns)),
        _ => return None,
    })
}

fn push_template<'x>(list: Option<&'x TemplateList>, out: &mut Vec<&'x Expression>) {
    if let Some(list) = list {
        out.extend(list.arguments.iter());
    }
}

/// 通知 1 件の中の式すべてで、定数の添字を長さに照らす。
pub(super) fn check_indices<'x>(
    checker: &Checker<'_>,
    locals: &LocalTypes,
    seen: &Seen<'x>,
    evaluator: &ConstEvaluator<'_>,
    budget: &Budget,
) -> Result<(), SemanticError> {
    scan_indices(checker, locals, seen, evaluator, None, budget)
}

/// `override` を代入した後の値で、添字を長さに照らす。
///
/// 添字の段が `override` の式も評価し、値が無ければ見ない。個数が `override` の配列は `counts` の個数で照らす。
pub(super) fn check_indices_with_counts<'x>(
    checker: &Checker<'_>,
    locals: &LocalTypes,
    seen: &Seen<'x>,
    evaluator: &ConstEvaluator<'_>,
    counts: OverrideCounts<'_>,
    budget: &Budget,
) -> Result<(), SemanticError> {
    scan_indices(checker, locals, seen, evaluator, Some(counts), budget)
}

/// 作業列で式をたどり、添字を判定する共通の走査。`counts` が `Some` のときは代入した後の照合。
fn scan_indices<'x>(
    checker: &Checker<'_>,
    locals: &LocalTypes,
    seen: &Seen<'x>,
    evaluator: &ConstEvaluator<'_>,
    counts: Option<OverrideCounts<'_>>,
    budget: &Budget,
) -> Result<(), SemanticError> {
    let mut pending: Vec<&'x Expression> = Vec::new();
    match *seen {
        Seen::Expression(e) => pending.push(e),
        Seen::Call(call) => {
            pending.extend(call.arguments.iter());
            push_template(call.callee.template_list.as_ref(), &mut pending);
        }
        Seen::Type(spec) => push_template(spec.template_list.as_ref(), &mut pending),
        Seen::Write { .. } => {}
    }
    while let Some(e) = pending.pop() {
        budget.tick(1, e.span)?;
        match &e.kind {
            ExpressionKind::Literal(_) => {}
            ExpressionKind::Identifier(i) => push_template(i.template_list.as_ref(), &mut pending),
            ExpressionKind::Call(call) => {
                pending.extend(call.arguments.iter());
                push_template(call.callee.template_list.as_ref(), &mut pending);
            }
            ExpressionKind::Paren(inner) => pending.push(inner),
            ExpressionKind::Unary(u) => pending.push(&u.operand),
            ExpressionKind::Binary(b) => {
                pending.push(&b.first);
                pending.extend(b.rest.iter().map(|r| &r.operand));
            }
            ExpressionKind::Postfix(p) => {
                pending.push(&p.base);
                let mut indices = 0u64;
                for accessor in &p.accessors {
                    if let Accessor::Index { index, .. } = accessor {
                        pending.push(index);
                        indices = indices.saturating_add(1);
                    }
                }
                if indices == 0 {
                    continue;
                }
                // 基底と添字を型づけし直す手間を数える。
                budget.tick(indices, e.span)?;
                checker.for_each_index(locals, p, &mut |inner, index, span| {
                    check_one(checker, locals, evaluator, counts, inner, index, span)
                })?;
            }
        }
    }
    Ok(())
}

/// 添字 1 件を判定する。定数の段でなければ見ない。
fn check_one(
    checker: &Checker<'_>,
    locals: &LocalTypes,
    evaluator: &ConstEvaluator<'_>,
    counts: Option<OverrideCounts<'_>>,
    inner: &Type,
    index: &Expression,
    span: Span,
) -> Result<(), SemanticError> {
    let stage = checker.value(locals, index)?.stage;
    let after_override = counts.is_some() && stage == Stage::Override;
    if stage != Stage::Const && !after_override {
        return Ok(());
    }
    let value = match evaluator.evaluate(checker, locals, index)? {
        Some(ConstValue::Scalar(v)) => v.as_int(),
        _ => None,
    };
    let value = match value {
        Some(v) => v,
        None if after_override => return Ok(()),
        None => return Err(SemanticError::new(NO_VALUE, index.span)),
    };
    let bound = match (index_bound(inner), counts) {
        (Some(IndexBound::Override(d)), Some(counts)) => {
            Some(counts(d).map_or(IndexBound::Override(d), |n| IndexBound::Known(u64::from(n))))
        }
        (bound, _) => bound,
    };
    match bound {
        Some(bound) => check_constant_index(value, &bound, span),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::check::check_source;
    use super::super::parser::MAX_NESTING_DEPTH;
    use super::super::types::VectorSize;
    use super::super::validate::{Budget, validate, validate_with};
    use super::*;
    use crate::error::ContractError;

    fn span() -> Span {
        Span::new(0, 1)
    }

    // TASK-1619: 決まった長さは、負と長さ以上を拒否する。
    #[test]
    fn known_bound() {
        let b = IndexBound::Known(4);
        for v in [-1, 4, 5, i128::MAX] {
            assert!(check_constant_index(v, &b, span()).is_err(), "{v}");
        }
        for v in [0, 3] {
            assert!(check_constant_index(v, &b, span()).is_ok(), "{v}");
        }
    }

    // TASK-1619: 決まらない長さは、負だけを拒否する。
    #[test]
    fn open_bounds() {
        for b in [IndexBound::Override(0), IndexBound::Unbounded] {
            assert!(check_constant_index(-1, &b, span()).is_err());
            assert!(check_constant_index(0, &b, span()).is_ok());
            assert!(check_constant_index(i128::from(u32::MAX), &b, span()).is_ok());
        }
    }

    // TASK-1619: 基底の中の型から長さを引く。
    #[test]
    fn bounds_of_types() {
        let scalar = Type::Scalar(super::super::types::Scalar::AbstractInt);
        let array = |count| Type::Array {
            element: Box::new(scalar.clone()),
            count,
        };
        assert_eq!(
            index_bound(&array(ArrayCount::Fixed(4))),
            Some(IndexBound::Known(4))
        );
        assert_eq!(
            index_bound(&array(ArrayCount::Override(7))),
            Some(IndexBound::Override(7))
        );
        assert_eq!(
            index_bound(&array(ArrayCount::Runtime)),
            Some(IndexBound::Unbounded)
        );
        let binding = |count| Type::BindingArray {
            element: Box::new(scalar.clone()),
            count,
        };
        assert_eq!(index_bound(&binding(Some(3))), Some(IndexBound::Known(3)));
        assert_eq!(index_bound(&binding(None)), Some(IndexBound::Unbounded));
        for (size, n) in [
            (VectorSize::Two, 2),
            (VectorSize::Three, 3),
            (VectorSize::Four, 4),
        ] {
            let v = Type::Vector {
                size,
                scalar: super::super::types::Scalar::AbstractInt,
            };
            assert_eq!(index_bound(&v), Some(IndexBound::Known(n)));
        }
        let m = Type::Matrix {
            columns: VectorSize::Two,
            rows: VectorSize::Three,
            scalar: super::super::types::Scalar::AbstractInt,
        };
        assert_eq!(index_bound(&m), Some(IndexBound::Known(2)));
        assert_eq!(index_bound(&scalar), None);
    }

    fn reject_reason(source: &str) -> Option<String> {
        let m = check_source(source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
        match validate(&m) {
            Ok(_) => None,
            Err(f) => match f.to_contract_error() {
                ContractError::ArtifactRejected { kind, reason } => {
                    assert_eq!(kind, "wgsl");
                    assert!(reason.len() <= 128, "{reason}");
                    Some(reason)
                }
                other => panic!("unexpected {other:?}"),
            },
        }
    }

    fn rejected(source: &str) {
        let reason = reject_reason(source).unwrap_or_else(|| panic!("accepted: {source}"));
        assert!(reason.ends_with(OUT_OF_BOUNDS), "{source}\n{reason}");
    }

    fn accepted(source: &str) {
        if let Some(r) = reject_reason(source) {
            panic!("rejected: {source}\n{r}");
        }
    }

    fn in_fn(body: &str) -> String {
        format!(
            "var<private> g: array<u32, 4>;\nfn h(x: u32) {{}}
fn f(p: ptr<function, array<u32, 4>>, q: array<u32, 4>) {{\n  var a: array<u32, 4>;\n  var v: vec3f;\n  var m: mat2x2f;\n  var i = 0;\n  {body}\n}}"
        )
    }

    // TASK-1619: 実行時の値・参照・ポインタ・仮引数への範囲外の添字を拒否する。
    #[test]
    fn rejects_bases() {
        for body in [
            "let x = a[4];",
            "let x = a[-1];",
            "let x = v[3];",
            "let x = m[2];",
            "let l = a; let x = l[4];",
            "let x = q[4];",
            "let x = (*p)[4];",
            "let x = p[4];",
            "let x = &a[4];",
            "let x = g[4];",
            "let x = m[0][3];",
        ] {
            rejected(&in_fn(body));
        }
    }

    // TASK-1619: 文の置き場ごと。
    #[test]
    fn rejects_places() {
        for body in [
            "a[4] = 1u;",
            "h(a[4]);",
            "let x = a[a[9]];",
            "var y = a[4];",
            "if a[4] == 0u { }",
            "for (var k = a[4]; k < 1u; k++) { }",
            "switch a[4] { default { } }",
            "const k = 4; let x = a[k];",
            "let x = a[2 + 2];",
        ] {
            rejected(&in_fn(body));
        }
        rejected("fn r(a: array<u32, 4>) -> u32 { return a[4]; }");
        // 入口点から届かない関数の中も見る。
        rejected(&in_fn("let x = a[7];"));
    }

    // TASK-1619: 長さの決まらない基底は負だけを拒否する。
    #[test]
    fn open_ended_bases() {
        let storage = |idx: &str| {
            format!(
                "@group(0) @binding(0) var<storage, read_write> s: array<u32>;\nfn f() {{ let x = s[{idx}]; }}"
            )
        };
        rejected(&storage("-1"));
        accepted(&storage("100"));
        let over = |idx: &str| {
            format!(
                "override n = 4;\nvar<workgroup> w: array<u32, n>;\nfn f() {{ let x = w[{idx}]; }}"
            )
        };
        rejected(&over("-1"));
        accepted(&over("100"));
    }

    // TASK-1619: 端の値・実行時の添字・override の段の添字は通す。
    #[test]
    fn accepts_valid() {
        accepted(&in_fn(
            "let x = a[0] + a[3] + q[3]; let y = v[2]; let z = m[1]; let w = (*p)[3];",
        ));
        accepted(&in_fn("let x = a[i]; let y = v[u32(i)];"));
        accepted("override o = 9;\nfn f() { var a: array<u32, 4>; let x = a[o]; }");
        accepted(&in_fn("a[3] = 1u; let l = &a[2];"));
    }

    // TASK-1619: モジュール宣言の初期値の定数添字も見る。
    #[test]
    fn module_initializers() {
        let head = "override n = 1.0;\n";
        rejected(&format!("{head}override o = vec2f(n, 2.0)[3];"));
        rejected(&format!("{head}var<private> p = vec2f(n, 2.0)[3];"));
        accepted(&format!(
            "{head}override o = vec2f(n, 2.0)[1];\nvar<private> p = vec2f(n, 2.0)[0];"
        ));
    }

    // TASK-1619: 句は位置つきで固定、入力の断片を含まない。
    #[test]
    fn reason_shape() {
        let source = "fn f() {\n  var secret_name: array<u32, 4>;\n  let x = secret_name[4];\n}";
        let reason = reject_reason(source).unwrap();
        assert!(reason.starts_with("3:"), "{reason}");
        let column = source.lines().nth(2).unwrap().find('[').unwrap() + 1;
        assert!(reason.starts_with(&format!("3:{column}: ")), "{reason}");
        assert!(reason.len() <= 128);
        assert!(!reason.contains("secret_name"));
    }

    // TASK-1619: 手数の上限を超えると固定の句で拒否する。
    #[test]
    fn budget_rejects() {
        let m = check_source(&in_fn("let x = a[1] + a[2];")).unwrap();
        assert!(validate_with(&m, &Budget::with_limit(1 << 20)).is_ok());
        let failure = validate_with(&m, &Budget::with_limit(20)).unwrap_err();
        let ContractError::ArtifactRejected { reason, .. } = failure.to_contract_error() else {
            panic!("not a rejection");
        };
        assert!(reason.ends_with(": too many validation steps"), "{reason}");
    }

    const STACK_BYTES: usize = 1280 * 1024;
    const NEST: usize = MAX_NESTING_DEPTH - 2;

    fn on_small_stack(source: String) -> bool {
        std::thread::Builder::new()
            .stack_size(STACK_BYTES)
            .spawn(move || {
                let m = check_source(&source);
                m.map(|m| validate(&m).is_ok()).unwrap_or(false)
            })
            .expect("spawn")
            .join()
            .expect("no panic")
    }

    // TASK-1619: 深い入力でもスタックを溢れさせずに結果が出る。
    #[test]
    fn deep_inputs() {
        let depth = MAX_NESTING_DEPTH / 2 - 4;
        let nested = format!(
            "var a: array<u32, 4>;\n  let x = {}0{};",
            "a[".repeat(depth),
            "]".repeat(depth)
        );
        let src = format!("fn f() {{\n  {nested}\n}}");
        assert!(on_small_stack(src.clone()));
        assert!(reject_reason(&src).is_none());
        let mut deep = String::from("fn f() { var a: array<u32, 4>; ");
        for _ in 0..NEST / 2 {
            deep.push_str("if true { ");
        }
        deep.push_str("let x = a[4];");
        for _ in 0..NEST / 2 {
            deep.push_str(" }");
        }
        deep.push_str(" }");
        assert!(!on_small_stack(deep));
    }
}
