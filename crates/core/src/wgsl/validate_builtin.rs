//! 組み込み関数の呼び出し 1 件を受理の規則へ渡す（TASK-1619）。crate の中だけにある。
//!
//! 語の綴りから引数の種別を作り、`check_builtin_function` を規則だけの能力で呼ぶ。
//! 一様な制御流の確かめが要る語は、一様性の解析が要件を照らす語だけ受理し、ほかは拒否にする。失敗は規則の関数の句か固定の英語の句で、入力の断片を載せない。

use super::acceptance::EnabledExtensions;
use super::builtin_function::{
    BuiltinAcceptance, BuiltinCall, BuiltinOperand, check_builtin_function,
};
use super::resolve::SemanticError;
use super::span::Span;
use super::types::{NamedType, Scalar, TextureClass, Type};
use super::validate_accept::RuleFailure;
use super::validate_uniformity::covered;
use crate::binding::ShaderStageSet;
use crate::capability::Capabilities;

const UNIFORM_FLOW: &str = "call requires uniform control flow";

/// 先頭の引数の型から、語に合う引数の種別を作る。想定の形でなければ `None`（規則の関数が拒否する）。
fn operand(word: &str, first: Option<&Type>, result_used: bool) -> Option<BuiltinOperand> {
    let first = first?;
    match word {
        "dpdx" | "dpdxCoarse" | "dpdxFine" | "dpdy" | "dpdyCoarse" | "dpdyFine" | "fwidth"
        | "fwidthCoarse" | "fwidthFine" => match first {
            Type::Scalar(Scalar::Concrete(s))
            | Type::Vector {
                scalar: Scalar::Concrete(s),
                ..
            } => Some(BuiltinOperand::Scalar(*s)),
            _ => None,
        },
        "workgroupUniformLoad" => match first {
            Type::Pointer { space, .. } => Some(BuiltinOperand::Pointer { space: *space }),
            _ => None,
        },
        "atomicLoad"
        | "atomicStore"
        | "atomicAdd"
        | "atomicSub"
        | "atomicMax"
        | "atomicMin"
        | "atomicAnd"
        | "atomicOr"
        | "atomicXor"
        | "atomicExchange"
        | "atomicCompareExchangeWeak" => match first {
            Type::Pointer { space, store } => match &**store {
                Type::Atomic(scalar) => Some(BuiltinOperand::AtomicPointer {
                    scalar: *scalar,
                    space: *space,
                    result_used,
                }),
                _ => None,
            },
            _ => None,
        },
        "textureStore" | "textureAtomicMax" | "textureAtomicMin" | "textureAtomicAdd"
        | "textureAtomicAnd" | "textureAtomicOr" | "textureAtomicXor" => match first {
            Type::Named(NamedType::Texture {
                class: TextureClass::Storage { format, access },
                ..
            }) => Some(BuiltinOperand::StorageTexture {
                format: *format,
                access: *access,
            }),
            _ => None,
        },
        _ => None,
    }
}

/// 組み込み関数の呼び出し 1 件を照らす。
///
/// `parameters` は選ばれた形の仮引数の型、`result_used` は戻り値を使う位置か、
/// `constant` は構文の上で定数式になる位置か。
///
/// 一様な制御流を要する語を受理するのは、同じ検証の中で一様性の解析が必ず走る経路だけ（`validate_with`）。
#[allow(clippy::too_many_arguments)]
pub(super) fn check_call<C: Capabilities + ?Sized>(
    enabled: &EnabledExtensions,
    caps: &C,
    word: &str,
    stages: ShaderStageSet,
    parameters: Option<&[Type]>,
    result_used: bool,
    constant: bool,
    span: Span,
) -> Result<(), RuleFailure> {
    let mut call = BuiltinCall::new(word, stages);
    if let Some(kind) = operand(word, parameters.and_then(<[Type]>::first), result_used) {
        call = call.with_operand(kind);
    }
    if constant {
        call = call.in_const_expression();
    }
    match check_builtin_function(&call, enabled, caps) {
        Ok(BuiltinAcceptance::Accepted) => Ok(()),
        Ok(BuiltinAcceptance::RequiresUniformControlFlow) if covered(word) => Ok(()),
        Ok(_) => Err(SemanticError::new(UNIFORM_FLOW, span).into()),
        Err(error) => Err(RuleFailure::Rule { error, span }),
    }
}

#[cfg(test)]
mod tests {
    use super::super::check::check_source;
    use super::super::validate::validate;
    use crate::error::ContractError;

    fn reason(source: &str) -> Option<String> {
        let m = check_source(source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
        match validate(&m) {
            Ok(_) => None,
            Err(f) => match f.to_contract_error() {
                ContractError::ArtifactRejected { kind, reason } => {
                    assert_eq!(kind, "wgsl");
                    assert!(reason.len() <= 128, "{reason}");
                    assert!(!reason.contains("secret_name"), "{reason}");
                    Some(reason)
                }
                other => panic!("unexpected {other:?}"),
            },
        }
    }

    fn rejects(source: &str) {
        let r = reason(source).unwrap_or_else(|| panic!("accepted: {source}"));
        let (head, _) = r.split_once(": ").unwrap_or(("", ""));
        assert!(head.contains(':'), "no position: {r}");
    }

    fn accepts(source: &str) {
        if let Some(r) = reason(source) {
            panic!("rejected: {source}\n{r}");
        }
    }

    const TEX: &str = "@group(0) @binding(0) var t: texture_2d<f32>;\n\
@group(0) @binding(1) var s: sampler;\n";

    // TASK-1619: 段の規則は、呼び出しを含む関数が届く入口点の段で決まる。
    #[test]
    fn stage_rules() {
        rejects(&format!(
            "{TEX}@compute @workgroup_size(1) fn c() {{ let v = textureSample(t, s, vec2f(0.0)); }}"
        ));
        rejects("@compute @workgroup_size(1) fn c() { let v = dpdx(1.0); }");
        let helper = format!(
            "{TEX}fn h() -> vec4f {{ return textureSample(t, s, vec2f(0.0)); }}\n\
@fragment fn f() -> @location(0) vec4f {{ return h(); }}\n"
        );
        accepts(&helper);
        rejects(&format!(
            "{helper}@compute @workgroup_size(1) fn c() {{ let v = h(); }}"
        ));
        accepts(&format!(
            "{TEX}fn h() -> vec4f {{ return textureSample(t, s, vec2f(0.0)); }}"
        ));
        accepts("@fragment fn f() -> @location(0) vec4f { return vec4f(dpdx(1.0)); }");
        accepts("@vertex fn v() -> @builtin(position) vec4f { return vec4f(sin(1.0)); }");
    }

    // TASK-1619: どの組でも拒む語は、届かない関数でも拒否する。一様な流れの barrier は受理する。
    #[test]
    fn unconditional_rules() {
        rejects(
            "@group(0) @binding(0) var<storage, read_write> a: array<u32>;\n\
fn h() -> u32 { return arrayLength(&a); }",
        );
        rejects(
            "@group(0) @binding(0) var<storage, read_write> a: array<u32>;\n\
@compute @workgroup_size(1) fn c() { let n = arrayLength(&a); }",
        );
        accepts("@compute @workgroup_size(1) fn c() { workgroupBarrier(); }");
    }

    // TASK-1619: 位置の前置きは 1 回だけ付き、句は固定。
    #[test]
    fn rejection_position() {
        let r = reason("@compute @workgroup_size(1) fn c() {\n  let v = dpdx(1.0);\n}")
            .unwrap_or_default();
        assert!(r.starts_with("2:11: "), "{r}");
        assert_eq!(r.matches("2:11").count(), 1, "{r}");
    }

    // TASK-1619: 組み込みの名前を覆う利用者の関数と、モジュールの定数は表に当てない。
    #[test]
    fn user_functions_and_module_constants() {
        accepts(
            "fn dpdx(x: f32) -> f32 { return x; }\n\
@compute @workgroup_size(1) fn c() { let v = dpdx(1.0); }",
        );
        accepts("const c = sin(1.0);");
    }

    // TASK-1619: atomic・storage texture の引数の種別は先頭の引数の型から決まる。
    #[test]
    fn operand_rules() {
        accepts(
            "var<workgroup> w: atomic<u32>;\n\
@group(0) @binding(0) var<storage, read_write> a: atomic<u32>;\n\
@compute @workgroup_size(1) fn c() {\n  atomicAdd(&w, 1u);\n  let r = atomicAdd(&a, 1u);\n}",
        );
        accepts(
            "@group(0) @binding(0) var t: texture_storage_2d<rgba8unorm, write>;\n\
@compute @workgroup_size(1) fn c() { textureStore(t, vec2u(0u), vec4f(1.0)); }",
        );
        accepts(&format!(
            "{TEX}@compute @workgroup_size(1) fn c() {{ let v = textureLoad(t, vec2u(0u), 0); }}"
        ));
    }
}
