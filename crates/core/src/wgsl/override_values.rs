//! `override` の値の解決（TASK-1618）。
//!
//! 検査を通したモジュールと、値を求める `override` の集合、渡された定数から、
//! 集合に入る `override` とその初期値が参照する `override` の値を宣言の順に返す。
//! 渡された値は評価せずにそのまま使い、それ以外は初期値を `override` の値で置き換えて定数式と同じ規則で評価する。
//! 失敗は最初の 1 件で止める。ソースの識別子と定数の名前は失敗の文言に載せない。
//! 照らす順: 渡し方（`InvalidArgument`）、鍵と型の照合、値の欠け、初期値の評価（どれも `ArtifactRejected`）。

use std::collections::{HashMap, HashSet};

use super::WgslScalar;
use super::ast::{Declaration, Expression, OverrideDecl, TranslationUnit};
use super::check::{CheckedModule, OverrideIndex, OverrideInfo};
use super::const_eval::{ConstEvaluator, ScalarValue};
use super::entry::artifact_rejected;
use super::resolve::Resolution;
use super::span::Span;
use super::typecheck::Checker;
use crate::compile_diagnostic::{CompileDiagnostic, DiagnosticSeverity};
use crate::error::ContractError;
use crate::execution::{FunctionConstantValue, PipelineConstant, PipelineConstantKey};

/// 解決した `override` の値。型は宣言の型と同じ。
///
/// `F16` は IEEE 754 のビット列。
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum OverrideValue {
    /// `bool`。
    Bool(bool),
    /// `i16`。
    I16(i16),
    /// `u16`。
    U16(u16),
    /// `i32`。
    I32(i32),
    /// `u32`。
    U32(u32),
    /// `f16`（IEEE 754 のビット列）。
    F16(u16),
    /// `f32`。
    F32(f32),
    /// `f64`。
    F64(f64),
}

impl OverrideValue {
    fn from_constant(value: FunctionConstantValue) -> Self {
        match value {
            FunctionConstantValue::Bool(v) => Self::Bool(v),
            FunctionConstantValue::U32(v) => Self::U32(v),
            FunctionConstantValue::I32(v) => Self::I32(v),
            FunctionConstantValue::F32(v) => Self::F32(v),
        }
    }

    fn to_scalar(self) -> ScalarValue {
        match self {
            Self::Bool(v) => ScalarValue::Bool(v),
            Self::I16(v) => ScalarValue::I16(v),
            Self::U16(v) => ScalarValue::U16(v),
            Self::I32(v) => ScalarValue::I32(v),
            Self::U32(v) => ScalarValue::U32(v),
            Self::F16(v) => ScalarValue::F16(v),
            Self::F32(v) => ScalarValue::F32(v),
            Self::F64(v) => ScalarValue::F64(v),
        }
    }

    fn from_scalar(value: ScalarValue) -> Option<Self> {
        Some(match value {
            ScalarValue::Bool(v) => Self::Bool(v),
            ScalarValue::I16(v) => Self::I16(v),
            ScalarValue::U16(v) => Self::U16(v),
            ScalarValue::I32(v) => Self::I32(v),
            ScalarValue::U32(v) => Self::U32(v),
            ScalarValue::F16(v) => Self::F16(v),
            ScalarValue::F32(v) => Self::F32(v),
            ScalarValue::F64(v) => Self::F64(v),
            _ => return None,
        })
    }
}

const NOT_EVALUATED: &str = "initializer has no value";

/// 値を求める `override` の集合 `set` と渡された定数 `constants` から、`override` の値を求める。
///
/// 返す列は宣言の順で、集合に入る `override` と、値を渡されていないものの初期値が推移的に参照する
/// `override` を含む。集合の重複は 1 件になる。値を渡した `override` の初期値は評価せず、参照先も加えない。
/// 集合に入らない `override` は、値も初期値も無くて構わない。
///
/// 照らす順は次のとおりで、最初の 1 件で返す。
/// 1. 集合の番号が `override` の数以上、同じ鍵の 2 回目、有限でない `F32`（`InvalidArgument`）。
/// 2. 見つからない鍵（`@id` を持つ `override` を名前で指したものを含む）、宣言の型との不一致（`ArtifactRejected`）。
/// 3. 値も初期値も無い `override`（`ArtifactRejected`）。
/// 4. 初期値の評価の失敗（`ArtifactRejected`）。
///
/// 値を渡せる型は `bool`・`u32`・`i32`・`f32` で、型は完全に一致しなければならない。
///
/// ```
/// use fandhe_silicon_core::execution::{FunctionConstantValue, PipelineConstant, PipelineConstantKey};
/// use fandhe_silicon_core::wgsl::{OverrideValue, check_source, resolve_overrides};
/// let module = check_source("@id(3) override n: u32;\noverride m = 2.5;").unwrap();
/// let set = [module.overrides()[0].index(), module.overrides()[1].index()];
/// let given = [PipelineConstant {
///     key: PipelineConstantKey::Id(3),
///     value: FunctionConstantValue::U32(8),
/// }];
/// let values = resolve_overrides(&module, &set, &given).unwrap();
/// assert!(matches!(values[0].1, OverrideValue::U32(8)));
/// assert!(matches!(values[1].1, OverrideValue::F32(v) if v == 2.5));
/// ```
///
/// 値も初期値も無い `override` は拒否される。
///
/// ```
/// use fandhe_silicon_core::wgsl::{check_source, resolve_overrides};
/// let module = check_source("override n: u32;").unwrap();
/// let set = [module.overrides()[0].index()];
/// assert!(resolve_overrides(&module, &set, &[]).is_err());
/// ```
pub fn resolve_overrides(
    module: &CheckedModule,
    set: &[OverrideIndex],
    constants: &[PipelineConstant<'_>],
) -> Result<Vec<(OverrideIndex, OverrideValue)>, ContractError> {
    let infos = module.overrides();
    let (unit, source, resolution) = module.parts();
    check_arguments(infos.len(), set, constants)?;
    let layout = Layout::new(unit, source, resolution);
    let provided = match_constants(infos, &layout, constants)?;
    let included = closure(&layout, &provided, set);
    check_missing(infos, &layout, &provided, &included)?;
    let mut values: Vec<Option<OverrideValue>> = provided
        .iter()
        .map(|p| p.map(OverrideValue::from_constant))
        .collect();
    let needed = included
        .iter()
        .zip(&values)
        .any(|(included, value)| *included && value.is_none());
    if needed {
        evaluate(&layout, infos, &included, &mut values)?;
    }
    let mut result = Vec::new();
    for (ordinal, (included, value)) in included.iter().zip(&values).enumerate() {
        if let (true, Some(value)) = (included, value) {
            let index = u32::try_from(ordinal).map_err(|_| internal())?;
            result.push((OverrideIndex::new(index), *value));
        }
    }
    Ok(result)
}

/// `override` の宣言の並び（宣言の順の序数で引く）と、参照先を序数にした表。
struct Layout<'m> {
    unit: &'m TranslationUnit,
    source: &'m str,
    resolution: &'m Resolution,
    /// 序数ごとの、モジュールの宣言の添字と宣言。
    slots: Vec<(u32, &'m OverrideDecl)>,
    /// 序数ごとの、初期値が直接参照する `override` の序数。
    references: Vec<Vec<usize>>,
}

impl<'m> Layout<'m> {
    fn new(unit: &'m TranslationUnit, source: &'m str, resolution: &'m Resolution) -> Self {
        let mut slots = Vec::new();
        let mut ordinal_of = HashMap::new();
        for (slot, declaration) in unit.declarations.iter().enumerate() {
            if let (Declaration::Override(d), Ok(slot)) = (declaration, u32::try_from(slot)) {
                ordinal_of.insert(slot, slots.len());
                slots.push((slot, d));
            }
        }
        let references = slots
            .iter()
            .map(|(slot, _)| {
                resolution
                    .references(*slot)
                    .iter()
                    .filter_map(|target| ordinal_of.get(target).copied())
                    .collect()
            })
            .collect();
        Self {
            unit,
            source,
            resolution,
            slots,
            references,
        }
    }

    fn decl(&self, ordinal: usize) -> Option<&'m OverrideDecl> {
        self.slots.get(ordinal).map(|(_, d)| *d)
    }

    fn references_of(&self, ordinal: usize) -> &[usize] {
        self.references.get(ordinal).map_or(&[], Vec::as_slice)
    }
}

fn internal() -> ContractError {
    rejected(None, None, "override table is inconsistent".to_string())
}

/// 位置つきなら `<行>:<列>: <文言>`、位置が無ければ文言だけの `ArtifactRejected`。
fn rejected(source: Option<&str>, span: Option<Span>, message: String) -> ContractError {
    let diagnostic = CompileDiagnostic::new(DiagnosticSeverity::Error, message);
    let diagnostic = match span.zip(source).and_then(|(span, s)| span.location(s)) {
        Some(location) => diagnostic.with_location(location),
        None => diagnostic,
    };
    artifact_rejected(&diagnostic)
}

fn id_suffix(id: Option<u32>) -> String {
    id.map_or_else(String::new, |n| format!(" (id {n})"))
}

fn key_id(key: PipelineConstantKey<'_>) -> Option<u32> {
    match key {
        PipelineConstantKey::Id(n) => Some(n),
        PipelineConstantKey::Name(_) => None,
    }
}

/// 照らす順 1: 集合の番号の範囲、鍵の重複、有限でない値。
fn check_arguments(
    count: usize,
    set: &[OverrideIndex],
    constants: &[PipelineConstant<'_>],
) -> Result<(), ContractError> {
    for (i, entry) in set.iter().enumerate() {
        if usize::try_from(entry.get()).map_or(true, |n| n >= count) {
            return Err(ContractError::InvalidArgument(format!(
                "override set entry {i} is out of range"
            )));
        }
    }
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    for (i, constant) in constants.iter().enumerate() {
        let id = key_id(constant.key);
        let fresh = match constant.key {
            PipelineConstantKey::Id(n) => ids.insert(n),
            PipelineConstantKey::Name(name) => names.insert(name),
        };
        let suffix = id_suffix(id);
        if !fresh {
            return Err(ContractError::InvalidArgument(format!(
                "constant {i}{suffix} repeats an earlier key"
            )));
        }
        if matches!(constant.value, FunctionConstantValue::F32(v) if !v.is_finite()) {
            return Err(ContractError::InvalidArgument(format!(
                "constant {i}{suffix} is not finite"
            )));
        }
    }
    Ok(())
}

fn constant_type_name(value: FunctionConstantValue) -> &'static str {
    match value {
        FunctionConstantValue::Bool(_) => WgslScalar::Bool.name(),
        FunctionConstantValue::U32(_) => WgslScalar::U32.name(),
        FunctionConstantValue::I32(_) => WgslScalar::I32.name(),
        FunctionConstantValue::F32(_) => WgslScalar::F32.name(),
    }
}

fn type_matches(value: FunctionConstantValue, scalar: WgslScalar) -> bool {
    matches!(
        (value, scalar),
        (FunctionConstantValue::Bool(_), WgslScalar::Bool)
            | (FunctionConstantValue::U32(_), WgslScalar::U32)
            | (FunctionConstantValue::I32(_), WgslScalar::I32)
            | (FunctionConstantValue::F32(_), WgslScalar::F32)
    )
}

/// 照らす順 2: 鍵を `override` の序数に引き当て、型の一致を照らす。序数ごとの渡された値を返す。
fn match_constants(
    infos: &[OverrideInfo],
    layout: &Layout<'_>,
    constants: &[PipelineConstant<'_>],
) -> Result<Vec<Option<FunctionConstantValue>>, ContractError> {
    let mut by_id = HashMap::new();
    let mut by_name = HashMap::new();
    for (ordinal, info) in infos.iter().enumerate() {
        match info.id() {
            Some(id) => {
                by_id.insert(id, ordinal);
            }
            None => {
                if let Some(name) = layout
                    .decl(ordinal)
                    .and_then(|d| d.name.text(layout.source))
                {
                    by_name.insert(name, ordinal);
                }
            }
        }
    }
    let mut provided = vec![None; infos.len()];
    for (i, constant) in constants.iter().enumerate() {
        let suffix = id_suffix(key_id(constant.key));
        let found = match constant.key {
            PipelineConstantKey::Id(n) => by_id.get(&n),
            PipelineConstantKey::Name(name) => by_name.get(name),
        };
        let Some((ordinal, info)) = found.and_then(|o| Some((*o, infos.get(*o)?))) else {
            return Err(rejected(
                None,
                None,
                format!("constant {i}{suffix} does not match any override"),
            ));
        };
        if !type_matches(constant.value, info.scalar()) {
            return Err(rejected(
                None,
                None,
                format!(
                    "constant {i}{suffix} has type {} but the override has type {}",
                    constant_type_name(constant.value),
                    info.scalar().name()
                ),
            ));
        }
        if let Some(slot) = provided.get_mut(ordinal) {
            *slot = Some(constant.value);
        }
    }
    Ok(provided)
}

/// 値を求める `override` の閉包。値を渡されたものからは先へ広げない。
fn closure(
    layout: &Layout<'_>,
    provided: &[Option<FunctionConstantValue>],
    set: &[OverrideIndex],
) -> Vec<bool> {
    let mut included = vec![false; layout.slots.len()];
    let mut stack: Vec<usize> = set
        .iter()
        .filter_map(|i| usize::try_from(i.get()).ok())
        .collect();
    while let Some(ordinal) = stack.pop() {
        let Some(flag) = included.get_mut(ordinal) else {
            continue;
        };
        if std::mem::replace(flag, true) {
            continue;
        }
        if provided.get(ordinal).is_some_and(Option::is_some) {
            continue;
        }
        stack.extend_from_slice(layout.references_of(ordinal));
    }
    included
}

/// 照らす順 3: 閉包に入り、値も初期値も無い `override`。
fn check_missing(
    infos: &[OverrideInfo],
    layout: &Layout<'_>,
    provided: &[Option<FunctionConstantValue>],
    included: &[bool],
) -> Result<(), ContractError> {
    for (ordinal, info) in infos.iter().enumerate() {
        let wanted = included.get(ordinal).copied().unwrap_or(false);
        let given = provided.get(ordinal).is_some_and(Option::is_some);
        if wanted && !given && !info.has_default() {
            return Err(rejected(
                Some(layout.source),
                layout.decl(ordinal).map(|d| d.span),
                format!(
                    "override{} has no value and no default",
                    id_suffix(info.id())
                ),
            ));
        }
    }
    Ok(())
}

/// 照らす順 4: 値の無い `override` の初期値を、参照先が先の順に評価する。
fn evaluate(
    layout: &Layout<'_>,
    infos: &[OverrideInfo],
    included: &[bool],
    values: &mut [Option<OverrideValue>],
) -> Result<(), ContractError> {
    let source = layout.source;
    let to_error = |e: super::resolve::SemanticError| {
        rejected(Some(source), Some(Span::new(0, 0)), e.message().to_string())
    };
    let evaluator =
        ConstEvaluator::new(layout.unit, source, layout.resolution).with_override_values();
    let count = |c: &Checker<'_>, e: &Expression| evaluator.count(c, e);
    let checker = Checker::new(layout.unit, source, layout.resolution, &count).map_err(to_error)?;
    for (ordinal, value) in values.iter().enumerate() {
        if let (Some(value), Some((slot, _))) = (value, layout.slots.get(ordinal)) {
            evaluator.set_override_value(*slot, value.to_scalar());
        }
    }
    // 0: 評価の前、1: 評価の途中、2: 値がある。
    let mut state: Vec<u8> = values
        .iter()
        .map(|v| if v.is_some() { 2 } else { 0 })
        .collect();
    for start in 0..layout.slots.len() {
        if !included.get(start).copied().unwrap_or(false) || state.get(start) != Some(&0) {
            continue;
        }
        let mut stack = vec![(start, 0usize)];
        if let Some(s) = state.get_mut(start) {
            *s = 1;
        }
        while let Some(&(ordinal, position)) = stack.last() {
            let Some(&reference) = layout.references_of(ordinal).get(position) else {
                let value = evaluate_one(
                    layout,
                    &checker,
                    &evaluator,
                    ordinal,
                    infos.get(ordinal).and_then(OverrideInfo::id),
                )?;
                evaluator.set_override_value(
                    layout.slots.get(ordinal).map_or(0, |(slot, _)| *slot),
                    value.to_scalar(),
                );
                if let Some(v) = values.get_mut(ordinal) {
                    *v = Some(value);
                }
                if let Some(s) = state.get_mut(ordinal) {
                    *s = 2;
                }
                stack.pop();
                continue;
            };
            if let Some(top) = stack.last_mut() {
                top.1 += 1;
            }
            match state.get(reference) {
                Some(0) => {
                    if let Some(s) = state.get_mut(reference) {
                        *s = 1;
                    }
                    stack.push((reference, 0));
                }
                Some(2) => {}
                _ => return Err(internal()),
            }
        }
    }
    Ok(())
}

/// `override` 1 件の初期値を評価する。失敗は、その `override` の宣言の位置で返す。
fn evaluate_one(
    layout: &Layout<'_>,
    checker: &Checker<'_>,
    evaluator: &ConstEvaluator<'_>,
    ordinal: usize,
    id: Option<u32>,
) -> Result<OverrideValue, ContractError> {
    let source = layout.source;
    let Some((slot, decl)) = layout.slots.get(ordinal) else {
        return Err(internal());
    };
    let failed = |message: &str| {
        rejected(
            Some(source),
            Some(decl.span),
            format!("override{} initializer failed: {message}", id_suffix(id)),
        )
    };
    let (Some(initializer), Some(typed)) = (&decl.initializer, checker.module_value(*slot)) else {
        return Err(failed(NOT_EVALUATED));
    };
    let scalar = evaluator
        .override_initializer(checker, initializer, &typed.ty.concretize())
        .map_err(|e| failed(e.message()))?;
    OverrideValue::from_scalar(scalar).ok_or_else(|| failed(NOT_EVALUATED))
}

#[cfg(test)]
mod tests {
    use super::super::check_source;
    use super::*;

    type Given<'a> = (PipelineConstantKey<'a>, FunctionConstantValue);

    fn flat(v: OverrideValue) -> String {
        match v {
            OverrideValue::Bool(v) => format!("bool:{v}"),
            OverrideValue::I16(v) => format!("i16:{v}"),
            OverrideValue::U16(v) => format!("u16:{v}"),
            OverrideValue::I32(v) => format!("i32:{v}"),
            OverrideValue::U32(v) => format!("u32:{v}"),
            OverrideValue::F16(v) => format!("f16:{v:#06x}"),
            OverrideValue::F32(v) => format!("f32:{v}"),
            OverrideValue::F64(v) => format!("f64:{v}"),
        }
    }

    fn run(source: &str, set: &[u32], given: &[Given<'_>]) -> Result<Vec<String>, String> {
        let module = check_source(source).expect(source);
        let set: Vec<_> = set.iter().map(|n| OverrideIndex::new(*n)).collect();
        let constants: Vec<_> = given
            .iter()
            .map(|(key, value)| PipelineConstant {
                key: *key,
                value: *value,
            })
            .collect();
        match resolve_overrides(&module, &set, &constants) {
            Ok(v) => Ok(v
                .into_iter()
                .map(|(i, v)| format!("{}={}", i.get(), flat(v)))
                .collect()),
            Err(ContractError::InvalidArgument(s)) => Err(format!("invalid: {s}")),
            Err(ContractError::ArtifactRejected { kind, reason }) => {
                assert_eq!(kind, "wgsl");
                assert!(reason.len() <= 128, "{reason}");
                Err(reason)
            }
            Err(other) => panic!("{other:?}"),
        }
    }

    fn all(source: &str, given: &[Given<'_>]) -> Result<Vec<String>, String> {
        let n = check_source(source).unwrap().overrides().len() as u32;
        run(source, &(0..n).collect::<Vec<_>>(), given)
    }

    fn id(n: u32) -> PipelineConstantKey<'static> {
        PipelineConstantKey::Id(n)
    }
    fn name(s: &str) -> PipelineConstantKey<'_> {
        PipelineConstantKey::Name(s)
    }

    // TASK-1618: 渡し方の検査が先に当たる。
    #[test]
    fn arguments_are_checked_first() {
        let src = "override a: u32;";
        assert_eq!(
            run(src, &[1], &[]).unwrap_err(),
            "invalid: override set entry 0 is out of range"
        );
        assert_eq!(
            run(src, &[0, 0, 5], &[]).unwrap_err(),
            "invalid: override set entry 2 is out of range"
        );
        let nan = FunctionConstantValue::F32(f32::NAN);
        assert_eq!(
            run(src, &[0], &[(name("zz"), nan)]).unwrap_err(),
            "invalid: constant 0 is not finite"
        );
        let one = FunctionConstantValue::U32(1);
        assert_eq!(
            run(src, &[0], &[(name("a"), one), (name("a"), one)]).unwrap_err(),
            "invalid: constant 1 repeats an earlier key"
        );
        assert_eq!(
            run(src, &[0], &[(id(4), one), (id(4), nan)]).unwrap_err(),
            "invalid: constant 1 (id 4) repeats an earlier key"
        );
        assert_eq!(
            run(
                src,
                &[0],
                &[(id(4), FunctionConstantValue::F32(f32::INFINITY))]
            )
            .unwrap_err(),
            "invalid: constant 0 (id 4) is not finite"
        );
        // 番号と名前は別の鍵。
        assert!(run(src, &[0], &[(id(0), one), (name("a"), one)]).is_err());
    }

    // TASK-1618: 鍵の引き当てと型の完全一致。
    #[test]
    fn keys_and_types_are_matched() {
        let src = "@id(7) override a: u32 = 1;\noverride b: f32 = 1.0;\noverride c: i16 = 1;";
        let one = FunctionConstantValue::U32(1);
        assert_eq!(
            run(src, &[0], &[(id(8), one)]).unwrap_err(),
            "constant 0 (id 8) does not match any override"
        );
        assert_eq!(
            run(src, &[0], &[(name("a"), one)]).unwrap_err(),
            "constant 0 does not match any override"
        );
        assert_eq!(
            run(src, &[0], &[(id(7), FunctionConstantValue::I32(1))]).unwrap_err(),
            "constant 0 (id 7) has type i32 but the override has type u32"
        );
        assert_eq!(
            run(src, &[0], &[(name("c"), one)]).unwrap_err(),
            "constant 0 has type u32 but the override has type i16"
        );
        // 集合に入らない override への型の違いも拒否する。
        assert_eq!(
            run(src, &[0], &[(name("b"), one)]).unwrap_err(),
            "constant 0 has type u32 but the override has type f32"
        );
        let got = all(
            src,
            &[
                (id(7), FunctionConstantValue::U32(9)),
                (name("b"), FunctionConstantValue::F32(0.5)),
            ],
        );
        assert_eq!(got.unwrap(), ["0=u32:9", "1=f32:0.5", "2=i16:1"]);
    }

    // TASK-1618: 値の欠けは閉包の中だけ、宣言の位置で拒否する。
    #[test]
    fn missing_values_are_limited_to_the_closure() {
        let src = "override a: u32;\noverride b: u32 = a;\n@id(2) override c: i32;";
        assert_eq!(
            run(src, &[1], &[]).unwrap_err(),
            "1:1: override has no value and no default"
        );
        let a = FunctionConstantValue::U32(4);
        assert_eq!(
            run(src, &[1], &[(name("a"), a)]).unwrap(),
            ["0=u32:4", "1=u32:4"]
        );
        // 値を渡した override の参照先は広げない。
        let src2 = "override a: u32;\noverride b: u32 = a;";
        assert_eq!(run(src2, &[1], &[(name("b"), a)]).unwrap(), ["1=u32:4"]);
        assert_eq!(run(src, &[], &[]).unwrap(), Vec::<String>::new());
        assert_eq!(
            run(src, &[2], &[]).unwrap_err(),
            "3:1: override (id 2) has no value and no default"
        );
        // 後ろで宣言した参照先も引ける。
        assert_eq!(
            run("override a: u32 = b;\noverride b: u32 = 3;", &[0], &[]).unwrap(),
            ["0=u32:3", "1=u32:3"]
        );
    }

    // TASK-1618: 8 つの型の既定値。
    #[test]
    fn defaults_cover_every_type() {
        let src = "enable f16;\noverride a: bool = true;\noverride b: i16 = -2;\noverride c: u16 = 3;\noverride d: i32 = -4;\noverride e: u32 = 5;\noverride f: f16 = 1.0;\noverride g: f32 = 1.5;\noverride h: f64 = 2.5;";
        assert_eq!(
            all(src, &[]).unwrap(),
            [
                "0=bool:true",
                "1=i16:-2",
                "2=u16:3",
                "3=i32:-4",
                "4=u32:5",
                "5=f16:0x3c00",
                "6=f32:1.5",
                "7=f64:2.5",
            ]
        );
    }

    // TASK-1618: 初期値は渡された値で置き換えて評価する。
    #[test]
    fn initializers_use_the_given_values() {
        let src = "override a: i32 = 10;\noverride b = a * 2 + 1;\noverride c: f32 = f32(b) / 4.0;";
        assert_eq!(
            all(src, &[]).unwrap(),
            ["0=i32:10", "1=i32:21", "2=f32:5.25"]
        );
        let given = [(name("a"), FunctionConstantValue::I32(3))];
        assert_eq!(
            all(src, &given).unwrap(),
            ["0=i32:3", "1=i32:7", "2=f32:1.75"]
        );
        // 先に宣言した override が後ろの失敗に依るとき、失敗した側の位置を返す。
        let src = "override a: i32 = b;\noverride b: i32 = 1 / (c - c);\noverride c: i32 = 4;";
        assert_eq!(
            all(src, &[]).unwrap_err(),
            "2:1: override initializer failed: division by zero in a constant expression"
        );
    }

    // TASK-1618: 評価の失敗。
    #[test]
    fn evaluation_failures() {
        let zero = [(name("o"), FunctionConstantValue::I32(0))];
        assert_eq!(
            all("override o: i32;\noverride p = 1 / o;", &zero).unwrap_err(),
            "2:1: override initializer failed: division by zero in a constant expression"
        );
        let big = [(name("o"), FunctionConstantValue::F32(3.0e38))];
        assert!(all("override o: f32;\noverride p = o * 10.0;", &big).is_err());
        let over_f16 = [(name("o"), FunctionConstantValue::F32(1.0e10))];
        assert!(
            all(
                "override o: f32;\noverride p = quantizeToF16(o);",
                &over_f16
            )
            .is_err()
        );
        assert_eq!(
            all(
                "override o: u32;\noverride p = extractBits(o, 0u, 1u);",
                &[(name("o"), FunctionConstantValue::U32(1))]
            )
            .unwrap_err(),
            "2:1: override initializer failed: expression is not a constant expression"
        );
    }

    // TASK-1618: 短絡・添字・組み込み関数は型検査が選んだ型で評価する。
    #[test]
    fn typed_evaluation() {
        let t = [(name("o"), FunctionConstantValue::Bool(true))];
        let f = [(name("o"), FunctionConstantValue::Bool(false))];
        let sc = "override o: bool;\noverride u: i32;\noverride p = o || (1 / u == 0);";
        let tz = [t[0], (name("u"), FunctionConstantValue::I32(0))];
        assert_eq!(
            all(sc, &tz).unwrap(),
            ["0=bool:true", "1=i32:0", "2=bool:true"]
        );
        assert!(all(sc, &[f[0], tz[1]]).is_err());
        let sc = "override o: bool;\noverride p = o && true;";
        assert_eq!(all(sc, &f).unwrap(), ["0=bool:false", "1=bool:false"]);
        let ix = [(name("o"), FunctionConstantValue::I32(1))];
        let src = "override o: i32;\noverride p = vec2(1, 2)[o];";
        assert_eq!(all(src, &ix).unwrap(), ["0=i32:1", "1=i32:2"]);
        let out = [(name("o"), FunctionConstantValue::I32(2))];
        assert_eq!(
            all(src, &out).unwrap_err(),
            "2:1: override initializer failed: index is out of range in a constant expression"
        );
        let src = "override o: bool;\noverride p = select(2147483647, 2, o) + 1;";
        assert_eq!(all(src, &t).unwrap(), ["0=bool:true", "1=i32:3"]);
        // i32 として計算するので、あふれは符号つきの 32 ビットで巻き戻る。
        assert_eq!(all(src, &f).unwrap(), ["0=bool:false", "1=i32:-2147483648"]);
        let src = "override o: i32;\noverride p = ldexp(1.0, o);";
        assert_eq!(
            all(src, &[(name("o"), FunctionConstantValue::I32(3))]).unwrap(),
            ["0=i32:3", "1=f32:8"]
        );
    }

    // TASK-1618: 名前と鍵の綴りは失敗にも表示にも出ない。
    #[test]
    fn spellings_are_not_echoed() {
        let src =
            "override secret_name: i32;\noverride other: i32 = 1 / (secret_name - secret_name);";
        let one = FunctionConstantValue::I32(1);
        for result in [
            all(src, &[(name("unknown_key"), one)]),
            all(src, &[(name("secret_name"), one)]),
            all(src, &[]),
        ] {
            let text = result.unwrap_err();
            assert!(
                !text.contains("secret_name") && !text.contains("unknown_key"),
                "{text}"
            );
        }
        let module = check_source(src).unwrap();
        assert!(!format!("{module:?}").contains("secret_name"));
        assert!(format!("{module:?}").starts_with("CheckedModule"));
    }

    // TASK-1618: 参照の連鎖が上限ちょうどでも評価できる。
    #[test]
    fn long_reference_chain() {
        let mut src = String::from("override o0: i32 = 1;\n");
        for i in 1..100 {
            src.push_str(&format!("override o{i}: i32 = o{} + 1;\n", i - 1));
        }
        let got = run(&src, &[99], &[]).unwrap();
        assert_eq!(got.len(), 100);
        assert_eq!(got.last().unwrap(), "99=i32:100");
    }
}
