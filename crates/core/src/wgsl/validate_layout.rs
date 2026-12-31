//! 検証の段のメモリレイアウトの検査（TASK-1619）。crate の中だけにある。
//!
//! 全部の構造体のメンバーの `@align`・`@size`・実行時の長さの置き場・大きさの上限を、
//! 参照先が先の順に 1 回ずつ照らし、モジュールの `var` を空間ごとのレイアウトの規則に照らす。
//! 整列・大きさ・offset の計算は [`HostLayout`] に任せ、ここは型の木から部品へつなぐ。
//! 個数が `override` の配列は個数を引く口で受け、値が無ければ 1 で組み立てる。
//! 失敗は固定の英語の句と位置で、入力の断片を載せない。panic せず、新しい再帰を持たない。

use super::acceptance::{AccessMode, AddressSpace, Rule, WgslScalar, rule_violation};
use super::ast::{Attribute, Declaration, StructDecl, TranslationUnit};
use super::const_eval::ConstEvaluator;
use super::host_layout::{HostLayout, StructMember, check_host_layout, member_offsets};
use super::overrides::constant_integer;
use super::resolve::{Resolution, SemanticError};
use super::span::Span;
use super::typecheck::Checker;
use super::types::{ArrayCount, Scalar, Type, VectorSize};
use super::validate::Budget;
use crate::error::ContractError;

const ATTRIBUTE_VALUE: &str = "layout attribute value is unavailable";
const UNAVAILABLE: &str = "declaration type is unavailable";

/// レイアウトの検査の失敗。
#[derive(Debug)]
pub(super) enum LayoutFailure {
    /// 手数の超過・値の取得の誤り。
    Semantic(SemanticError),
    /// 規則の違反。拒否は位置の前置きを持たず、`span` で位置を付ける。
    Rule { error: ContractError, span: Span },
}

impl From<SemanticError> for LayoutFailure {
    fn from(error: SemanticError) -> Self {
        Self::Semantic(error)
    }
}

fn rule(error: ContractError, span: Span) -> LayoutFailure {
    LayoutFailure::Rule { error, span }
}

fn struct_rejection(span: Span) -> LayoutFailure {
    rule(rule_violation("struct", Rule::Layout, None), span)
}

/// 個数が `override` の配列の個数を引く口。引数は `override` の識別の番号。値が無ければ `None`。
pub(super) type OverrideCounts<'a> = &'a dyn Fn(u32) -> Option<u32>;

/// 型の組み立ての場面。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    /// 空間を問わない。`bool` は整列 1・大きさ 1 で数える。
    Any,
    /// ホストと共有する空間。`bool` は拒否する。
    Host,
}

/// 構造体 1 つの結果。宣言の添字で引く表の 1 項目。
#[derive(Debug, Clone, Copy)]
pub(super) struct StructLayout {
    layout: Option<HostLayout>,
    has_bool: bool,
    /// 実行時の長さの配列を（入れ子の構造体も含めて）持つか。`layout` が `None` でも保つ。
    has_runtime: bool,
}

/// メンバー 1 件の材料。
#[derive(Debug, Clone, Copy)]
pub(super) struct MemberInput {
    /// 大きさを決められない型（組み立てを持たない型）なら `None`。
    pub(super) layout: Option<HostLayout>,
    /// 型が実行時の長さの配列（入れ子の構造体の中を含む）を持つ。`layout` が `None` でも保つ。
    pub(super) runtime: bool,
    /// メンバーの型が構造体そのもの。
    pub(super) struct_type: bool,
    /// 配列の連なりのどこかに `override` の個数がある。
    pub(super) override_count: bool,
    /// `@size` の値と属性の範囲。
    pub(super) size: Option<(u32, Span)>,
    /// `@align` の値と属性の範囲。
    pub(super) align: Option<(u32, Span)>,
    /// メンバーの宣言の範囲。
    pub(super) span: Span,
}

fn dim(size: VectorSize) -> u32 {
    match size {
        VectorSize::Two => 2,
        VectorSize::Three => 3,
        VectorSize::Four => 4,
    }
}

/// 配列でない葉の組み立て。
fn leaf_layout(
    ty: &Type,
    structs: &[Option<StructLayout>],
    mode: Mode,
) -> Result<Option<HostLayout>, ContractError> {
    match ty {
        Type::Scalar(Scalar::Concrete(WgslScalar::Bool)) if mode == Mode::Any => {
            Ok(Some(HostLayout::unshared_bool()))
        }
        Type::Scalar(Scalar::Concrete(w)) | Type::Atomic(w) => HostLayout::scalar(*w).map(Some),
        Type::Vector {
            size,
            scalar: Scalar::Concrete(w),
        } => {
            if *w == WgslScalar::Bool && mode == Mode::Any {
                return Ok(Some(HostLayout::unshared_bool_vector(dim(*size))));
            }
            HostLayout::vector(dim(*size), *w).map(Some)
        }
        Type::Matrix {
            columns,
            rows,
            scalar: Scalar::Concrete(w),
        } => HostLayout::matrix(dim(*columns), dim(*rows), *w).map(Some),
        Type::Struct(n) => {
            let entry = usize::try_from(*n)
                .ok()
                .and_then(|i| structs.get(i))
                .copied()
                .flatten();
            match entry {
                Some(s) if mode == Mode::Host && s.has_bool => {
                    HostLayout::scalar(WgslScalar::Bool).map(|_| s.layout)
                }
                Some(s) => Ok(s.layout),
                None => Ok(None),
            }
        }
        _ => Ok(None),
    }
}

/// 型から [`HostLayout`] を組み立てる。組み立てを持たない型は `None`（拒否もしない）。
///
/// 個数が `override` の配列は `counts` で引いた個数、値が無ければ 1 で組み立てる。
/// 1 は最小の個数なので、個数に依って増える拒否は値を渡す呼び出しだけで起きる。
/// 配列の入れ子はループで、構造体は表で引く。
pub(super) fn layout_of(
    ty: &Type,
    structs: &[Option<StructLayout>],
    counts: OverrideCounts<'_>,
    mode: Mode,
    budget: &Budget,
    span: Span,
) -> Result<Option<HostLayout>, LayoutFailure> {
    let mut chain: Vec<Option<u32>> = Vec::new();
    let mut current = ty;
    while let Type::Array { element, count } = current {
        budget.tick(1, span)?;
        chain.push(match count {
            ArrayCount::Fixed(n) => Some(*n),
            ArrayCount::Override(id) => Some(counts(*id).unwrap_or(1)),
            ArrayCount::Runtime => None,
        });
        current = element;
    }
    budget.tick(1, span)?;
    let Some(mut acc) = leaf_layout(current, structs, mode).map_err(|e| rule(e, span))? else {
        return Ok(None);
    };
    for count in chain.iter().rev() {
        budget.tick(1, span)?;
        acc = HostLayout::array(&acc, *count).map_err(|e| rule(e, span))?;
    }
    Ok(Some(acc))
}

/// 型の葉が `bool`（ベクトルを含む）か、`bool` を持つ構造体か。
fn has_bool(ty: &Type, structs: &[Option<StructLayout>]) -> bool {
    let mut current = ty;
    while let Type::Array { element, .. } = current {
        current = element;
    }
    match current {
        Type::Scalar(Scalar::Concrete(WgslScalar::Bool))
        | Type::Vector {
            scalar: Scalar::Concrete(WgslScalar::Bool),
            ..
        } => true,
        Type::Struct(n) => usize::try_from(*n)
            .ok()
            .and_then(|i| structs.get(i))
            .copied()
            .flatten()
            .is_some_and(|s| s.has_bool),
        _ => false,
    }
}

/// 型が実行時の長さの配列を持つか（配列の連なり・構造体の表を引く）。
fn has_runtime(ty: &Type, structs: &[Option<StructLayout>]) -> bool {
    let mut current = ty;
    while let Type::Array { element, count } = current {
        if matches!(count, ArrayCount::Runtime) {
            return true;
        }
        current = element;
    }
    match current {
        Type::Struct(n) => usize::try_from(*n)
            .ok()
            .and_then(|i| structs.get(i))
            .copied()
            .flatten()
            .is_some_and(|s| s.has_runtime),
        _ => false,
    }
}

/// 配列の連なりのどこかに `override` の個数があるか。
pub(super) fn has_override_count(ty: &Type) -> bool {
    let mut current = ty;
    while let Type::Array { element, count } = current {
        if matches!(count, ArrayCount::Override(_)) {
            return true;
        }
        current = element;
    }
    false
}

/// メンバーの並びを照らし、構造体の [`HostLayout`] を返す。純粋な判定。
///
/// 照らす順は、メンバーごとに、実行時の長さの置き場・`@size`・`@align`。最初の 1 件で止める。
/// 全部のメンバーの組み立てがあるときだけ構造体の大きさを求め、溢れは溢れさせたメンバーの位置で拒否する。
pub(super) fn check_struct_members(
    members: &[MemberInput],
    budget: &Budget,
) -> Result<Option<HostLayout>, LayoutFailure> {
    let total = members.len();
    for (index, member) in members.iter().enumerate() {
        budget.tick(1, member.span)?;
        let last = index + 1 == total;
        let unsized_member =
            member.runtime || member.layout.is_some_and(|base| base.size().is_none());
        if unsized_member && (!last || member.struct_type) {
            return Err(struct_rejection(member.span));
        }
        if let Some((size, span)) = member.size {
            // 組み立てを持たない型・大きさの決まらない型には `@size` を付けられない。
            let bad = member.override_count
                || unsized_member
                || member.layout.is_none_or(|base| {
                    HostLayout::structure(&[StructMember::new(base).with_size(size)]).is_err()
                });
            if bad {
                return Err(struct_rejection(span));
            }
        }
        if let Some((align, span)) = member.align {
            // 型が分からないときも、2 の冪と上限は最小の整列（1）の型に対して照らす。
            let base = member.layout.unwrap_or(HostLayout::unshared_bool());
            if HostLayout::structure(&[StructMember::new(base).with_align(align)]).is_err() {
                return Err(struct_rejection(span));
            }
        }
    }
    // 組み立てのあるメンバーだけを積算する（組み立てのないメンバーは大きさを足さないので、溢れは本物）。
    let known: Vec<(StructMember, Span)> = members
        .iter()
        .filter_map(|m| struct_member(m).map(|member| (member, m.span)))
        .collect();
    if known.is_empty() && !members.is_empty() {
        return Ok(None);
    }
    let all: Vec<StructMember> = known.iter().map(|(m, _)| *m).collect();
    match HostLayout::structure(&all) {
        Ok(layout) => Ok((known.len() == members.len()).then_some(layout)),
        Err(error) => {
            // 失敗する最短の先頭からの件数を二分探索で求め、その最後のメンバーの位置で拒否する。
            let (mut low, mut high) = (1usize, all.len().max(1));
            while low < high {
                let mid = low + (high - low) / 2;
                let span = known.get(mid - 1).map_or(Span::new(0, 0), |m| m.1);
                budget.tick(u64::try_from(mid).unwrap_or(u64::MAX), span)?;
                match all.get(..mid) {
                    Some(prefix) if HostLayout::structure(prefix).is_err() => high = mid,
                    _ => low = mid + 1,
                }
            }
            let span = known
                .get(low.saturating_sub(1))
                .map_or(Span::new(0, 0), |m| m.1);
            Err(rule(error, span))
        }
    }
}

/// メンバーの材料から `@size`・`@align` を付けた [`StructMember`]。組み立てが無ければ `None`。
fn struct_member(input: &MemberInput) -> Option<StructMember> {
    input.layout.map(|base| {
        let member = StructMember::new(base);
        let member = input.size.map_or(member, |(s, _)| member.with_size(s));
        input.align.map_or(member, |(a, _)| member.with_align(a))
    })
}

fn find<'a>(attributes: &'a [Attribute], source: &str, name: &str) -> Option<&'a Attribute> {
    attributes
        .iter()
        .find(|a| a.name.text(source) == Some(name))
}

/// `@size`・`@align` の値と属性の範囲。属性が無ければ `None`。
fn attribute_value(
    checker: &Checker<'_>,
    evaluator: &ConstEvaluator<'_>,
    attributes: &[Attribute],
    source: &str,
    name: &str,
) -> Result<Option<(u32, Span)>, SemanticError> {
    let Some(attribute) = find(attributes, source, name) else {
        return Ok(None);
    };
    let Some(argument) = attribute.arguments.as_ref().and_then(|a| a.first()) else {
        return Ok(None);
    };
    let value = constant_integer(checker, evaluator, argument, ATTRIBUTE_VALUE)?;
    let value =
        u32::try_from(value).map_err(|_| SemanticError::new(ATTRIBUTE_VALUE, attribute.span))?;
    Ok(Some((value, attribute.span)))
}

/// 全部の構造体の表を、参照先が先の順に 1 回ずつ作る。使われない構造体も照らす。
pub(super) fn struct_layouts(
    checker: &Checker<'_>,
    unit: &TranslationUnit,
    source: &str,
    resolution: &Resolution,
    evaluator: &ConstEvaluator<'_>,
    counts: OverrideCounts<'_>,
    budget: &Budget,
) -> Result<Vec<Option<StructLayout>>, LayoutFailure> {
    let mut table: Vec<Option<StructLayout>> = vec![None; unit.declarations.len()];
    for &index in resolution.order() {
        let Some(slot) = usize::try_from(index).ok() else {
            continue;
        };
        let Some(Declaration::Struct(decl)) = unit.declarations.get(slot) else {
            continue;
        };
        let Some(types) = checker.struct_member_types(index) else {
            continue;
        };
        let types: Vec<&Type> = types.collect();
        let shares_bool = types.iter().any(|ty| has_bool(ty, &table));
        let runtime = types.iter().any(|ty| has_runtime(ty, &table));
        let context = MemberContext {
            checker,
            source,
            evaluator,
            counts,
            budget,
        };
        let inputs = member_inputs(context, decl, &types, &table)?;
        let layout = check_struct_members(&inputs, budget)?;
        if let Some(entry) = table.get_mut(slot) {
            *entry = Some(StructLayout {
                layout,
                has_bool: shares_bool,
                has_runtime: runtime,
            });
        }
    }
    Ok(table)
}

/// 構造体のメンバーの材料を作るときの参照の組。
#[derive(Clone, Copy)]
pub(super) struct MemberContext<'a, 'c> {
    pub(super) checker: &'a Checker<'c>,
    pub(super) source: &'a str,
    pub(super) evaluator: &'a ConstEvaluator<'a>,
    pub(super) counts: OverrideCounts<'a>,
    pub(super) budget: &'a Budget,
}

/// メンバーの材料。`table` は参照先の構造体を含む表。
fn member_inputs(
    context: MemberContext<'_, '_>,
    decl: &StructDecl,
    types: &[&Type],
    table: &[Option<StructLayout>],
) -> Result<Vec<MemberInput>, LayoutFailure> {
    let MemberContext {
        checker,
        source,
        evaluator,
        counts,
        budget,
    } = context;
    let mut inputs = Vec::with_capacity(types.len());
    for (member, ty) in decl.members.iter().zip(types) {
        budget.tick(1, member.span)?;
        inputs.push(MemberInput {
            runtime: has_runtime(ty, table),
            layout: layout_of(ty, table, counts, Mode::Any, budget, member.span)?,
            struct_type: matches!(ty, Type::Struct(_)),
            override_count: has_override_count(ty),
            size: attribute_value(checker, evaluator, &member.attributes, source, "size")?,
            align: attribute_value(checker, evaluator, &member.attributes, source, "align")?,
            span: member.span,
        });
    }
    Ok(inputs)
}

/// 構造体（宣言 `decl`、型 `types`）のメンバーの offset。組み立てを持たない型のメンバーがあれば `None`。
pub(super) fn struct_offsets(
    context: MemberContext<'_, '_>,
    decl: &StructDecl,
    types: &[&Type],
    table: &[Option<StructLayout>],
) -> Result<Option<Vec<u32>>, LayoutFailure> {
    let inputs = member_inputs(context, decl, types, table)?;
    let members: Vec<StructMember> = inputs.iter().filter_map(struct_member).collect();
    if members.len() != inputs.len() {
        return Ok(None);
    }
    member_offsets(&members)
        .map(Some)
        .map_err(|e| rule(e, decl.span))
}

/// モジュールの `var` を空間のレイアウトの規則に照らす。宣言の順。
pub(super) fn check_variable_layouts(
    checker: &Checker<'_>,
    unit: &TranslationUnit,
    structs: &[Option<StructLayout>],
    counts: OverrideCounts<'_>,
    budget: &Budget,
) -> Result<(), LayoutFailure> {
    variable_layouts(checker, unit, structs, counts, None, budget)
}

/// 届く `var`（宣言の添字の昇順の一覧）だけを空間のレイアウトの規則に照らす。
pub(super) fn check_reached_variable_layouts(
    checker: &Checker<'_>,
    unit: &TranslationUnit,
    structs: &[Option<StructLayout>],
    counts: OverrideCounts<'_>,
    reached: &[u32],
    budget: &Budget,
) -> Result<(), LayoutFailure> {
    variable_layouts(checker, unit, structs, counts, Some(reached), budget)
}

/// `only` があれば、その宣言の添字だけを照らす。`binding_array` は要素 1 つの `var` として照らす。
fn variable_layouts(
    checker: &Checker<'_>,
    unit: &TranslationUnit,
    structs: &[Option<StructLayout>],
    counts: OverrideCounts<'_>,
    only: Option<&[u32]>,
    budget: &Budget,
) -> Result<(), LayoutFailure> {
    for (slot, declaration) in unit.declarations.iter().enumerate() {
        let Declaration::Variable(decl) = declaration else {
            continue;
        };
        if let Some(list) = only
            && !u32::try_from(slot).is_ok_and(|n| list.binary_search(&n).is_ok())
        {
            continue;
        }
        budget.tick(1, decl.span)?;
        let index = u32::try_from(slot)
            .map_err(|_| SemanticError::new(super::validate::TOO_MANY_STEPS, decl.span))?;
        let Some(typed) = checker.module_value(index) else {
            return Err(SemanticError::new(UNAVAILABLE, decl.span).into());
        };
        let Type::Reference { space, store } = &typed.ty else {
            continue;
        };
        let (mode, checked) = match space {
            AddressSpace::Storage(_) => (
                Mode::Host,
                Some(AddressSpace::Storage(AccessMode::ReadWrite)),
            ),
            AddressSpace::Uniform | AddressSpace::Immediate => (Mode::Host, Some(*space)),
            AddressSpace::Workgroup => (Mode::Any, None),
            _ => continue,
        };
        let shared = match &**store {
            Type::BindingArray { element, .. } => &**element,
            other => other,
        };
        let Some(layout) = layout_of(shared, structs, counts, mode, budget, decl.span)? else {
            continue;
        };
        if let Some(target) = checked {
            check_host_layout(&layout, target).map_err(|e| rule(e, decl.span))?;
        }
    }
    Ok(())
}

/// 入口。構造体の表、`var` の順に照らす。最初の 1 件で止める。
pub(super) fn check_layouts(
    checker: &Checker<'_>,
    unit: &TranslationUnit,
    source: &str,
    resolution: &Resolution,
    evaluator: &ConstEvaluator<'_>,
    counts: OverrideCounts<'_>,
    budget: &Budget,
) -> Result<(), LayoutFailure> {
    let structs = struct_layouts(checker, unit, source, resolution, evaluator, counts, budget)?;
    check_variable_layouts(checker, unit, &structs, counts, budget)
}

#[cfg(test)]
mod tests {
    use super::super::check::check_source;
    use super::super::parser::MAX_NESTING_DEPTH;
    use super::super::validate::{Budget, validate, validate_with};
    use super::*;

    const GROUP: &str = "@group(0) @binding(0) ";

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

    /// 拒否の句（位置を除く）と、前置きの行:列を返す。
    fn rejected(source: &str) -> (String, String) {
        let reason = reject_reason(source).unwrap_or_else(|| panic!("accepted: {source}"));
        let (place, phrase) = reason
            .split_once(": ")
            .unwrap_or_else(|| panic!("no place: {reason}"));
        (place.to_string(), phrase.to_string())
    }

    fn accepted(source: &str) {
        if let Some(r) = reject_reason(source) {
            panic!("rejected: {source}\n{r}");
        }
    }

    fn phrase_of(e: ContractError) -> String {
        match e {
            ContractError::ArtifactRejected { reason, .. } => reason,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn struct_layout_phrase() -> String {
        phrase_of(HostLayout::structure(&[]).unwrap_err())
    }

    fn at(source: &str, needle: &str) -> String {
        let offset = source.find(needle).unwrap();
        let (line, column) =
            super::super::span::line_column_of_offset(source, u32::try_from(offset).unwrap())
                .unwrap();
        format!("{line}:{column}")
    }

    // TASK-1619: `@align` は 2 の冪で、型の整列以上。
    #[test]
    fn align_rules() {
        for src in [
            "struct S { @align(3) a: f32 }",
            "struct S { @align(2) a: f32 }",
        ] {
            let (place, phrase) = rejected(src);
            assert_eq!(place, at(src, "@align"));
            assert_eq!(phrase, struct_layout_phrase());
        }
        accepted("struct S { @align(16) a: f32, b: f32 }");
    }

    // TASK-1619: `@size` は型の大きさ以上で、大きさの決まる型にだけ付く。
    #[test]
    fn size_rules() {
        for src in [
            "struct S { @size(2) a: f32 }",
            "struct S { a: u32, @size(16) b: array<f32> }",
            "override n: u32 = 4;\nstruct S { @size(64) a: array<f32, n> }",
        ] {
            let (place, phrase) = rejected(src);
            assert_eq!(place, at(src, "@size"), "{src}");
            assert_eq!(phrase, struct_layout_phrase());
        }
        accepted("struct S { @size(32) a: vec3f }");
    }

    // TASK-1619: 実行時の長さの配列は最後のメンバーだけ・構造体で包まない。
    #[test]
    fn runtime_array_placement() {
        let src = "struct S { a: array<f32>, b: f32 }";
        let (place, _) = rejected(src);
        assert_eq!(place, at(src, "a: array"));
        let src = "struct T { a: u32, b: array<f32> }\nstruct S { t: T }";
        let (place, phrase) = rejected(src);
        assert_eq!(place, at(src, "t: T"));
        assert_eq!(phrase, struct_layout_phrase());
        accepted("struct S { a: u32, b: array<f32> }");
    }

    // TASK-1619: 大きさの溢れ。
    #[test]
    fn size_overflow() {
        rejected("struct S { a: array<vec4f, 200000000> }");
        let src = "struct S { a: array<vec4f, 100000000>, b: array<vec4f, 100000000> }";
        let (place, phrase) = rejected(src);
        assert_eq!(place, at(src, "b:"));
        assert_eq!(phrase, struct_layout_phrase());
        rejected("var<workgroup> w: array<vec4f, 200000000>;");
        accepted("override n: u32 = 4;\nvar<workgroup> w: array<f32, n>;");
    }

    // TASK-1619: 使われない構造体も照らす。
    #[test]
    fn unused_struct_is_checked() {
        rejected("struct S { @align(3) a: f32 }");
    }

    // TASK-1619: `bool` は共有しない型では 1・1、共有する空間では拒否する。
    #[test]
    fn bool_rules() {
        accepted("struct S { @align(1) @size(1) b: bool, x: u32 }\nvar<private> p: S;");
        accepted("struct S { @size(4) b: bool }");
        rejected("struct S { @size(0) b: bool }");
        let src = format!("struct S {{ b: bool }}\n{GROUP}var<storage, read_write> s: S;");
        let (place, phrase) = rejected(&src);
        assert_eq!(place, at(&src, "@group"));
        assert!(phrase.ends_with("scalar: type"), "{phrase}");
        let src = format!("{GROUP}var<uniform> u: bool;");
        let (place, phrase) = rejected(&src);
        assert_eq!(place, "1:1");
        assert!(phrase.ends_with("scalar: type"), "{phrase}");
    }

    // TASK-1619: `bool` のベクトルも共有しない型では整列 1 で属性と上限を照らす。
    #[test]
    fn bool_vector_rules() {
        accepted("struct S { @align(1) @size(2) b: vec2<bool> }");
        accepted("struct S { @size(8) b: vec2<bool> }");
        for src in [
            "struct S { @align(3) b: vec2<bool> }",
            "struct S { @size(0) b: vec2<bool> }",
            "struct S { @size(1) b: vec2<bool> }",
        ] {
            let (place, phrase) = rejected(src);
            assert_eq!(place, at(src, "@"), "{src}");
            assert_eq!(phrase, struct_layout_phrase());
        }
        let src =
            "struct S { a: array<vec4f, 100000000>, b: array<vec4f, 100000000>, c: vec2<bool> }";
        let (place, _) = rejected(src);
        assert_eq!(place, at(src, "b:"));
        rejected("struct S { a: array<vec2<bool>, 4000000000> }");
    }

    // TASK-1619: 組み立てを持たない型が混ざっても、実行時の長さの入れ子・属性・溢れを照らす。
    #[test]
    fn unknown_layout_members() {
        let budget = Budget::with_limit(1 << 20);
        let f32_ = HostLayout::scalar(WgslScalar::F32).unwrap();
        let unknown = || {
            let mut m = input(f32_);
            m.layout = None;
            m
        };
        let mut rt = unknown();
        rt.runtime = true;
        rt.struct_type = true;
        assert!(check_struct_members(&[rt], &budget).is_err());
        let mut a = unknown();
        a.align = Some((3, Span::new(2, 3)));
        assert!(check_struct_members(&[a], &budget).is_err());
        let mut a = unknown();
        a.align = Some((8, Span::new(2, 3)));
        assert!(check_struct_members(&[a], &budget).unwrap().is_none());
        let mut s = unknown();
        s.size = Some((8, Span::new(2, 3)));
        assert!(check_struct_members(&[s], &budget).is_err());
        let big = HostLayout::array(
            &HostLayout::vector(4, WgslScalar::F32).unwrap(),
            Some(100_000_000),
        )
        .unwrap();
        assert!(check_struct_members(&[input(big), unknown(), input(big)], &budget).is_err());
        assert!(
            check_struct_members(&[input(f32_), unknown()], &budget)
                .unwrap()
                .is_none()
        );
    }

    // TASK-1619: uniform の規則。
    #[test]
    fn uniform_rules() {
        let src = format!("{GROUP}var<uniform> u: array<f32, 4>;");
        let (_, phrase) = rejected(&src);
        assert!(phrase.ends_with("array: layout"), "{phrase}");
        let src = format!(
            "struct In {{ a: f32 }}\nstruct S {{ a: u32, b: In }}\n{GROUP}var<uniform> u: S;"
        );
        let (_, phrase) = rejected(&src);
        assert!(phrase.ends_with("struct: layout"), "{phrase}");
        accepted(&format!("{GROUP}var<uniform> u: array<vec4f, 4>;"));
        accepted(&format!("{GROUP}var<uniform> u: vec4f;"));
    }

    // TASK-1619: immediate。
    #[test]
    fn immediate_rules() {
        accepted("var<immediate> i: u32;");
    }

    fn input(layout: HostLayout) -> MemberInput {
        MemberInput {
            layout: Some(layout),
            runtime: false,
            struct_type: false,
            override_count: false,
            size: None,
            align: None,
            span: Span::new(0, 1),
        }
    }

    fn failure_phrase(r: Result<Option<HostLayout>, LayoutFailure>) -> String {
        match r {
            Err(LayoutFailure::Rule { error, .. }) => phrase_of(error),
            other => panic!("unexpected {other:?}"),
        }
    }

    // TASK-1619: 純粋な判定は数を直接受ける。
    #[test]
    fn pure_member_checks() {
        let budget = Budget::with_limit(1 << 20);
        let f32_ = HostLayout::scalar(WgslScalar::F32).unwrap();
        let mut a = input(f32_);
        a.align = Some((3, Span::new(2, 3)));
        assert_eq!(
            failure_phrase(check_struct_members(&[a], &budget)),
            struct_layout_phrase()
        );
        let mut s = input(f32_);
        s.size = Some((2, Span::new(2, 3)));
        assert!(check_struct_members(&[s], &budget).is_err());
        let mut o = input(f32_);
        o.size = Some((64, Span::new(2, 3)));
        o.override_count = true;
        assert!(check_struct_members(&[o], &budget).is_err());
        let mut ok = input(f32_);
        ok.size = Some((8, Span::new(2, 3)));
        ok.align = Some((8, Span::new(2, 3)));
        let layout = check_struct_members(&[ok], &budget).unwrap().unwrap();
        assert_eq!((layout.align(), layout.size()), (8, Some(8)));
        let mut unknown = input(f32_);
        unknown.layout = None;
        assert!(
            check_struct_members(&[unknown, input(f32_)], &budget)
                .unwrap()
                .is_none()
        );
    }

    // TASK-1619: 個数が `override` の配列は引いた個数で組み立てる。
    #[test]
    fn override_counts() {
        let budget = Budget::with_limit(1 << 20);
        let ty = Type::Array {
            element: Box::new(Type::Scalar(Scalar::Concrete(WgslScalar::F32))),
            count: ArrayCount::Override(7),
        };
        let call = |counts: OverrideCounts<'_>| {
            layout_of(&ty, &[], counts, Mode::Any, &budget, Span::new(0, 1))
        };
        assert_eq!(call(&|_| None).unwrap().unwrap().size(), Some(4));
        assert_eq!(
            call(&|id| (id == 7).then_some(4)).unwrap().unwrap().size(),
            Some(16)
        );
        assert!(call(&|_| Some(u32::MAX)).is_err());
    }

    // TASK-1619: 位置は行:列で、名前を載せない。
    #[test]
    fn reason_shape() {
        let src = "\nstruct secret_name {\n  @align(3) secret_member: f32,\n}";
        let reason = reject_reason(src).unwrap();
        assert!(reason.starts_with("3:3: "), "{reason}");
        assert!(!reason.contains("secret"));
    }

    // TASK-1619: 手数の上限。
    #[test]
    fn budget_rejects() {
        let m = check_source("struct S { a: f32 }").unwrap();
        let failure = validate_with(&m, &Budget::with_limit(0)).unwrap_err();
        let ContractError::ArtifactRejected { reason, .. } = failure.to_contract_error() else {
            panic!("not a rejection");
        };
        assert!(reason.ends_with(": too many validation steps"), "{reason}");
        assert!(validate_with(&m, &Budget::with_limit(1 << 20)).is_ok());
    }

    fn on_small_stack(source: String) -> bool {
        std::thread::Builder::new()
            .stack_size(1280 * 1024)
            .spawn(move || {
                check_source(&source)
                    .map(|m| validate(&m).is_ok())
                    .unwrap_or(false)
            })
            .expect("spawn")
            .join()
            .expect("no panic")
    }

    // TASK-1619: 深い入力でもスタックを溢れさせない。
    #[test]
    fn deep_inputs() {
        let depth = MAX_NESTING_DEPTH / 2 - 4;
        let ty = format!("{}u32{}", "array<".repeat(depth), ", 2>".repeat(depth));
        // 深い配列は大きさが溢れるので、受理か拒否のどちらでも panic しないことだけを確かめる。
        let _ = on_small_stack(format!("var<workgroup> w: {ty};"));
        let mut chain = String::from("struct S0 { a: u32 }\n");
        for i in 1..100 {
            chain.push_str(&format!("struct S{i} {{ a: S{} }}\n", i - 1));
        }
        chain.push_str("var<private> p: S99;");
        assert!(on_small_stack(chain));
    }
}
