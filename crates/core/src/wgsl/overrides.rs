//! `override` の宣言の検査（TASK-1618）。
//!
//! 宣言の順に、型が bool・整数・浮動小数の具体のスカラーであること、
//! `@id` が 1 つだけで引数が 1 つの定数の整数式であり、0 から 65535 に収まり重ならないことを照らす。
//! 型は式の型検査が決めた型を引き、作り直さない。
//! 誤りは固定の英語の句と位置で、入力の断片は載せない。crate の中だけにあり、panic しない。

use std::collections::HashSet;

use super::WgslScalar;
use super::ast::{Attribute, Declaration, Expression, OverrideDecl, TranslationUnit};
use super::check::{OverrideIndex, OverrideInfo};
use super::const_eval::{ConstEvaluator, ConstValue};
use super::resolve::SemanticError;
use super::span::Span;
use super::typecheck::{Checker, LocalTypes, Stage};
use super::types::{Scalar, Type};

const BAD_TYPE: &str = "override type must be a bool, integer or floating-point scalar";
const ID_REPEATED: &str = "override id attribute is repeated";
const ID_ARGUMENTS: &str = "override id attribute needs one argument";
const ID_NOT_CONSTANT: &str = "override id must be a constant integer expression";
const ID_RANGE: &str = "override id is out of range";
const ID_USED: &str = "override id is already used";
const TOO_MANY: &str = "too many declarations";
const NO_TYPE: &str = "override type is not available";

fn err<T>(message: &'static str, span: Span) -> Result<T, SemanticError> {
    Err(SemanticError::new(message, span))
}

/// `override` の宣言を宣言の順に検査し、一覧を返す。最初の誤り 1 件で止める。
pub(crate) fn check(
    checker: &Checker<'_>,
    evaluator: &ConstEvaluator<'_>,
    unit: &TranslationUnit,
    source: &str,
) -> Result<Vec<OverrideInfo>, SemanticError> {
    let mut infos = Vec::new();
    let mut used = HashSet::new();
    for (slot, declaration) in unit.declarations.iter().enumerate() {
        let Declaration::Override(d) = declaration else {
            continue;
        };
        let number = u32::try_from(slot).map_err(|_| SemanticError::new(TOO_MANY, d.span))?;
        let scalar = scalar_type(checker, number, d)?;
        let id = override_id(checker, evaluator, d, source, &mut used)?;
        let index = u32::try_from(infos.len()).map_err(|_| SemanticError::new(TOO_MANY, d.span))?;
        infos.push(OverrideInfo::new(
            OverrideIndex::new(index),
            scalar,
            id,
            d.initializer.is_some(),
        ));
    }
    Ok(infos)
}

/// 宣言の型。具体のスカラー 8 型のどれかであること。
fn scalar_type(
    checker: &Checker<'_>,
    number: u32,
    d: &OverrideDecl,
) -> Result<WgslScalar, SemanticError> {
    let span =
        d.ty.as_ref()
            .map(|t| t.span)
            .or_else(|| d.initializer.as_ref().map(|e| e.span))
            .unwrap_or(d.span);
    let Some(typed) = checker.module_value(number) else {
        return err(NO_TYPE, span);
    };
    match &typed.ty {
        Type::Scalar(Scalar::Concrete(
            s @ (WgslScalar::Bool
            | WgslScalar::I16
            | WgslScalar::U16
            | WgslScalar::I32
            | WgslScalar::U32
            | WgslScalar::F16
            | WgslScalar::F32
            | WgslScalar::F64),
        )) => Ok(*s),
        _ => err(BAD_TYPE, span),
    }
}

/// 整数の定数式の値。受ける型は抽象の整数・i16・u16・i32・u32で、違えば `not_constant` で拒否する。
pub(super) fn constant_integer(
    checker: &Checker<'_>,
    evaluator: &ConstEvaluator<'_>,
    argument: &Expression,
    not_constant: &'static str,
) -> Result<i128, SemanticError> {
    let locals = LocalTypes::default();
    let typed = checker.value(&locals, argument)?;
    let integer = matches!(
        typed.ty,
        Type::Scalar(
            Scalar::AbstractInt
                | Scalar::Concrete(
                    WgslScalar::I16 | WgslScalar::U16 | WgslScalar::I32 | WgslScalar::U32
                )
        )
    );
    if !integer || typed.stage != Stage::Const {
        return err(not_constant, argument.span);
    }
    let ConstValue::Scalar(value) = evaluator.constant(checker, &locals, argument)? else {
        return err(not_constant, argument.span);
    };
    match value.as_int() {
        Some(n) => Ok(n),
        None => err(not_constant, argument.span),
    }
}

/// `@id` の番号。無ければ `None`。
fn override_id(
    checker: &Checker<'_>,
    evaluator: &ConstEvaluator<'_>,
    d: &OverrideDecl,
    source: &str,
    used: &mut HashSet<u16>,
) -> Result<Option<u32>, SemanticError> {
    let mut found: Option<&Attribute> = None;
    for attribute in &d.attributes {
        if attribute.name.text(source) != Some("id") {
            continue;
        }
        if found.is_some() {
            return err(ID_REPEATED, attribute.span);
        }
        found = Some(attribute);
    }
    let Some(attribute) = found else {
        return Ok(None);
    };
    let [argument] = attribute.arguments.as_deref().unwrap_or_default() else {
        return err(ID_ARGUMENTS, attribute.span);
    };
    let value = constant_integer(checker, evaluator, argument, ID_NOT_CONSTANT)?;
    let Some(id) = u16::try_from(value).ok() else {
        return err(ID_RANGE, argument.span);
    };
    if !used.insert(id) {
        return err(ID_USED, argument.span);
    }
    Ok(Some(u32::from(id)))
}

#[cfg(test)]
mod tests {
    use super::super::check_source;
    use super::*;

    fn message(source: &str) -> String {
        let failure = check_source(source).expect_err(source);
        failure.diagnostics()[0].message.clone()
    }

    // TASK-1618: `@id` の範囲は 0 から 65535。
    #[test]
    fn id_range() {
        assert!(check_source("@id(0) override a: i32;").is_ok());
        assert!(check_source("@id(65535) override a: i32;").is_ok());
        assert!(check_source("@id(65535u) override a: i32;").is_ok());
        assert_eq!(message("@id(65536) override a: i32;"), ID_RANGE);
        assert_eq!(message("@id(-1) override a: i32;"), ID_RANGE);
    }

    // TASK-1618: `@id` の形の誤り。
    #[test]
    fn id_shape() {
        assert_eq!(message("@id(1) @id(2) override a: i32;"), ID_REPEATED);
        assert_eq!(message("@id override a: i32;"), ID_ARGUMENTS);
        assert_eq!(message("@id() override a: i32;"), ID_ARGUMENTS);
        assert_eq!(message("@id(1, 2) override a: i32;"), ID_ARGUMENTS);
        assert_eq!(
            message("@id(1) override a: i32;\n@id(1) override b: i32;"),
            ID_USED
        );
        assert_eq!(message("@id(1.5) override a: i32;"), ID_NOT_CONSTANT);
        assert_eq!(message("@id(true) override a: i32;"), ID_NOT_CONSTANT);
        assert_eq!(
            message("override n: i32;\n@id(n) override a: i32;"),
            ID_NOT_CONSTANT
        );
    }

    // TASK-1618: `@id` は i16・u16 の定数式も受ける。
    #[test]
    fn id_accepts_sixteen_bit_integers() {
        let module = check_source(
            "enable wgpu_int16;\n@id(i16(1)) override a: i32;\n@id(u16(65535)) override b: i32;",
        )
        .unwrap();
        assert_eq!(module.overrides()[0].id(), Some(1));
        assert_eq!(module.overrides()[1].id(), Some(65535));
        assert_eq!(
            message("enable wgpu_int16;\n@id(i16(-1)) override a: i32;"),
            ID_RANGE
        );
        assert_eq!(message("@id(i64(1)) override a: i32;"), ID_NOT_CONSTANT);
    }

    // TASK-1618: 型は 8 つのスカラーだけ。
    #[test]
    fn declared_types() {
        for ty in ["bool", "i32", "u32", "f32", "f16", "f64", "i16", "u16"] {
            let enable = if ty == "f16" { "enable f16;\n" } else { "" };
            assert!(
                check_source(&format!("{enable}override a: {ty};")).is_ok(),
                "{ty}"
            );
        }
        for ty in [
            "vec2<f32>",
            "array<i32, 2>",
            "mat2x2<f32>",
            "i64",
            "u64",
            "atomic<u32>",
        ] {
            assert!(check_source(&format!("override a: {ty};")).is_err(), "{ty}");
        }
        assert_eq!(message("override a: vec2<f32>;"), BAD_TYPE);
    }

    // TASK-1618: 型の指定が無い宣言は具体化した型になり、初期値の型の違いは拒否される。
    #[test]
    fn inferred_and_mismatched_types() {
        let module = check_source("override a = 1;\noverride b = 1.0;\noverride c = 1u;").unwrap();
        let types: Vec<_> = module.overrides().iter().map(|o| o.scalar()).collect();
        assert_eq!(
            types,
            vec![WgslScalar::I32, WgslScalar::F32, WgslScalar::U32]
        );
        assert!(check_source("override a: i32 = 1.5;").is_err());
        assert!(check_source("override a: u32 = true;").is_err());
        assert!(check_source("override a: i32;").is_ok());
    }
}
