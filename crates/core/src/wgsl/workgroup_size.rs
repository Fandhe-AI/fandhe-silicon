//! `@workgroup_size` の引数の検査（TASK-1622）。
//!
//! 定数の分: モジュールの `@compute`・`@task`・`@mesh` の全部の関数について、引数の型・段・値を照らす。
//! 代入した後の分: 選んだ入口点の引数を、`override` の値を代入して評価し、範囲を照らす。
//! 誤りは固定の英語の句と引数の位置で、識別子やソースの断片は載せない。再帰で宣言をたどらず、panic しない。

use super::WgslScalar;
use super::ast::{Declaration, Expression, FunctionDecl, TranslationUnit};
use super::check::{CheckedModule, OverrideIndex};
use super::const_eval::{ConstEvaluator, ConstValue, ScalarValue};
use super::entry::artifact_rejected;
use super::entry_point::ComputeEntry;
use super::override_values::{OverrideValue, resolve_overrides};
use super::resolve::SemanticError;
use super::typecheck::{Checker, LocalTypes, Stage};
use super::types::{Scalar, Type};
use crate::error::ContractError;
use crate::execution::PipelineConstant;

/// 1 次元あたりの上限（含む）。
const MAX_WORKGROUP_SIZE: i128 = 16_384;

const BAD_TYPE: &str = "workgroup_size argument must be an i32 or u32 integer";
const NOT_CONSTANT: &str = "workgroup_size argument must be a constant or override expression";
const OUT_OF_RANGE: &str = "workgroup_size argument is out of range";
const OUT_OF_RANGE_RESOLVED: &str = "workgroup_size argument with override values is out of range";
pub(super) const FOREIGN_ENTRY: &str = "entry point does not belong to this module";

/// 大きさを持つ段の関数なら `@workgroup_size` の引数。
fn workgroup_arguments<'f>(function: &'f FunctionDecl, source: &str) -> Option<&'f [Expression]> {
    let has_stage = function
        .attributes
        .iter()
        .any(|a| matches!(a.name.text(source), Some("compute" | "task" | "mesh")));
    if !has_stage {
        return None;
    }
    function
        .attributes
        .iter()
        .find(|a| a.name.text(source) == Some("workgroup_size"))
        .and_then(|a| a.arguments.as_deref())
}

fn integer_type(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Scalar(Scalar::AbstractInt | Scalar::Concrete(WgslScalar::I32 | WgslScalar::U32))
    )
}

fn rejected(message: &'static str, argument: &Expression, source: &str) -> ContractError {
    located(&SemanticError::new(message, argument.span), source)
}

fn located(error: &SemanticError, source: &str) -> ContractError {
    artifact_rejected(&error.to_diagnostic(source))
}

/// 型と段を照らし、`Runtime` の段を拒否する。通れば段を返す。
fn check_type_and_stage(
    checker: &Checker<'_>,
    argument: &Expression,
    source: &str,
) -> Result<Stage, ContractError> {
    let typed = checker
        .value(&LocalTypes::default(), argument)
        .map_err(|e| located(&e, source))?;
    if !integer_type(&typed.ty) {
        return Err(rejected(BAD_TYPE, argument, source));
    }
    if typed.stage == Stage::Runtime {
        return Err(rejected(NOT_CONSTANT, argument, source));
    }
    Ok(typed.stage)
}

/// 引数を評価して整数にする。評価できなければ `Err`（句は評価器の固定の句）。
fn evaluate_integer(
    evaluator: &ConstEvaluator<'_>,
    checker: &Checker<'_>,
    argument: &Expression,
    source: &str,
) -> Result<i128, ContractError> {
    let value = evaluator
        .constant(checker, &LocalTypes::default(), argument)
        .map_err(|e| located(&e, source))?;
    match value {
        ConstValue::Scalar(v) => v
            .as_int()
            .ok_or_else(|| rejected(NOT_CONSTANT, argument, source)),
        _ => Err(rejected(NOT_CONSTANT, argument, source)),
    }
}

fn in_range(value: i128) -> Option<u32> {
    if (1..=MAX_WORKGROUP_SIZE).contains(&value) {
        u32::try_from(value).ok()
    } else {
        None
    }
}

fn to_scalar(value: OverrideValue) -> ScalarValue {
    match value {
        OverrideValue::Bool(v) => ScalarValue::Bool(v),
        OverrideValue::I16(v) => ScalarValue::I16(v),
        OverrideValue::U16(v) => ScalarValue::U16(v),
        OverrideValue::I32(v) => ScalarValue::I32(v),
        OverrideValue::U32(v) => ScalarValue::U32(v),
        OverrideValue::F16(v) => ScalarValue::F16(v),
        OverrideValue::F32(v) => ScalarValue::F32(v),
        OverrideValue::F64(v) => ScalarValue::F64(v),
    }
}

/// モジュールの全部の `@workgroup_size` の引数について、型・段・定数の値を照らす。最初の 1 件で返す。
pub(super) fn check_constant_workgroup_sizes(module: &CheckedModule) -> Result<(), ContractError> {
    let (unit, source, resolution) = module.parts();
    let evaluator = ConstEvaluator::new(unit, source, resolution);
    let count = |c: &Checker<'_>, e: &Expression| evaluator.count(c, e);
    let checker =
        Checker::new(unit, source, resolution, &count).map_err(|e| located(&e, source))?;
    for declaration in &unit.declarations {
        let Declaration::Function(function) = declaration else {
            continue;
        };
        let Some(arguments) = workgroup_arguments(function, source) else {
            continue;
        };
        for argument in arguments {
            let stage = check_type_and_stage(&checker, argument, source)?;
            if stage == Stage::Const {
                let value = evaluate_integer(&evaluator, &checker, argument, source)?;
                if in_range(value).is_none() {
                    return Err(rejected(OUT_OF_RANGE, argument, source));
                }
            }
        }
    }
    Ok(())
}

/// 選んだ入口点の `@workgroup_size` を、`override` の値を代入して求める。省いた次元は 1。
///
/// `entry` は同じ `module` から得たものを渡す。照らす順は、`resolve_overrides` の誤り、引数の評価、範囲。
/// 各次元は 1 以上 16384 以下でなければならない。`override` を持たないモジュールでは `constants` は空でよい。
///
/// ```
/// use fandhe_silicon_core::capability::BackendKind;
/// use fandhe_silicon_core::wgsl::{check_source, resolve_compute_entry, resolve_workgroup_size};
/// let module = check_source("@compute @workgroup_size(8, 4) fn e() {}").unwrap();
/// let entry = resolve_compute_entry(&module, "e", BackendKind::Metal).unwrap();
/// assert_eq!(resolve_workgroup_size(&module, &entry, &[]).unwrap(), [8, 4, 1]);
/// ```
///
/// `override` の値を渡すと代入した後の値で返り、範囲の外は拒否される。
///
/// ```
/// use fandhe_silicon_core::capability::BackendKind;
/// use fandhe_silicon_core::execution::{FunctionConstantValue, PipelineConstant, PipelineConstantKey};
/// use fandhe_silicon_core::wgsl::{check_source, resolve_compute_entry, resolve_workgroup_size};
/// let module = check_source("override n: u32;\n@compute @workgroup_size(n) fn e() {}").unwrap();
/// let entry = resolve_compute_entry(&module, "e", BackendKind::Metal).unwrap();
/// let given = |v| [PipelineConstant {
///     key: PipelineConstantKey::Name("n"),
///     value: FunctionConstantValue::U32(v),
/// }];
/// assert_eq!(resolve_workgroup_size(&module, &entry, &given(16)).unwrap(), [16, 1, 1]);
/// assert!(resolve_workgroup_size(&module, &entry, &given(0)).is_err());
/// ```
pub fn resolve_workgroup_size(
    module: &CheckedModule,
    entry: &ComputeEntry,
    constants: &[PipelineConstant<'_>],
) -> Result<[u32; 3], ContractError> {
    let (unit, source, resolution) = module.parts();
    let arguments = entry_arguments(module, entry)?;
    let values = resolve_overrides(module, entry.overrides(), constants)?;

    let evaluator = ConstEvaluator::new(unit, source, resolution).with_override_values();
    let count = |c: &Checker<'_>, e: &Expression| evaluator.count(c, e);
    let checker =
        Checker::new(unit, source, resolution, &count).map_err(|e| located(&e, source))?;
    apply_override_values(unit, &evaluator, &values)?;
    resolved_size(&evaluator, &checker, arguments, source)
}

fn foreign() -> ContractError {
    ContractError::InvalidArgument(FOREIGN_ENTRY.to_string())
}

/// 入口点がこのモジュールの `@compute` の関数から作られたものか照合し、`@workgroup_size` の引数を返す。
///
/// 添字を引く前に所属を見る。違えば `InvalidArgument`。
pub(super) fn entry_arguments<'m>(
    module: &'m CheckedModule,
    entry: &ComputeEntry,
) -> Result<&'m [Expression], ContractError> {
    let (unit, source, _) = module.parts();
    if entry.module_id() != module.id() {
        return Err(foreign());
    }
    let slot = usize::try_from(entry.declaration()).map_err(|_| foreign())?;
    let Some(Declaration::Function(function)) = unit.declarations.get(slot) else {
        return Err(foreign());
    };
    // 同じ添字の別名の関数・`@compute` でない関数は別のモジュールの入口点として弾く。
    let is_compute = function
        .attributes
        .iter()
        .any(|a| a.name.text(source) == Some("compute"));
    if !is_compute || function.name.text(source) != Some(entry.name()) {
        return Err(foreign());
    }
    workgroup_arguments(function, source).ok_or_else(foreign)
}

/// 解決した `override` の値を、宣言の添字で評価器の表に置く。
pub(super) fn apply_override_values(
    unit: &TranslationUnit,
    evaluator: &ConstEvaluator<'_>,
    values: &[(OverrideIndex, OverrideValue)],
) -> Result<(), ContractError> {
    let slots = override_slots(unit);
    for (index, value) in values {
        let declaration = declaration_of(&slots, *index)?;
        evaluator.set_override_value(declaration, to_scalar(*value));
    }
    Ok(())
}

/// `override` の番号（宣言の順の序数）から引く、宣言の添字の表。
pub(super) fn override_slots(unit: &TranslationUnit) -> Vec<u32> {
    unit.declarations
        .iter()
        .zip(0u32..)
        .filter(|(d, _)| matches!(d, Declaration::Override(_)))
        .map(|(_, slot)| slot)
        .collect()
}

/// `override` の番号の宣言の添字。表に無ければ入口点の所属の誤りと同じ `InvalidArgument`。
pub(super) fn declaration_of(slots: &[u32], index: OverrideIndex) -> Result<u32, ContractError> {
    let ordinal = usize::try_from(index.get()).map_err(|_| foreign())?;
    slots.get(ordinal).copied().ok_or_else(foreign)
}

/// 値を置いた評価器で `@workgroup_size` の引数を評価し、範囲を照らす。省いた次元は 1。
pub(super) fn resolved_size(
    evaluator: &ConstEvaluator<'_>,
    checker: &Checker<'_>,
    arguments: &[Expression],
    source: &str,
) -> Result<[u32; 3], ContractError> {
    let mut result = [1u32; 3];
    for (out, argument) in result.iter_mut().zip(arguments) {
        check_type_and_stage(checker, argument, source)?;
        let value = evaluate_integer(evaluator, checker, argument, source)?;
        *out = in_range(value).ok_or_else(|| rejected(OUT_OF_RANGE_RESOLVED, argument, source))?;
    }
    Ok(result)
}

/// 位置つきの `ArtifactRejected` にする。
pub(super) fn located_error(error: &SemanticError, source: &str) -> ContractError {
    located(error, source)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::BackendKind;
    use crate::execution::{FunctionConstantValue, PipelineConstantKey};
    use crate::wgsl::{check_source, parser, resolve_compute_entry};

    const ALL: [BackendKind; 5] = [
        BackendKind::Metal,
        BackendKind::Vulkan,
        BackendKind::Cuda,
        BackendKind::Dx12Compute,
        BackendKind::Gl,
    ];

    fn module(source: &str) -> CheckedModule {
        check_source(source).unwrap_or_else(|e| panic!("{source}: {e}"))
    }

    fn reason(error: ContractError) -> String {
        match error {
            ContractError::ArtifactRejected { kind, reason } => {
                assert_eq!(kind, "wgsl");
                reason
            }
            other => panic!("{other:?}"),
        }
    }

    fn pick(m: &CheckedModule, name: &str) -> Result<ComputeEntry, ContractError> {
        resolve_compute_entry(m, name, BackendKind::Metal)
    }

    fn size(source: &str, name: &str) -> Result<[u32; 3], ContractError> {
        let m = module(source);
        let entry = pick(&m, name)?;
        resolve_workgroup_size(&m, &entry, &[])
    }

    fn named(name: &'static str, value: u32) -> PipelineConstant<'static> {
        PipelineConstant {
            key: PipelineConstantKey::Name(name),
            value: FunctionConstantValue::U32(value),
        }
    }

    // TASK-1622: 定数の引数は型が混じっても受理し、省いた次元は 1。
    #[test]
    fn accepts_constants() {
        let cases = [
            ("@compute @workgroup_size(8) fn e() {}", [8, 1, 1]),
            ("@compute @workgroup_size(8, 4u, 2i) fn e() {}", [8, 4, 2]),
            (
                "const k = 4;\n@compute @workgroup_size(k, k * 2) fn e() {}",
                [4, 8, 1],
            ),
            ("@compute @workgroup_size(16384) fn e() {}", [16384, 1, 1]),
            (
                "override n: u32 = 64;\n@compute @workgroup_size(n) fn e() {}",
                [64, 1, 1],
            ),
        ];
        for (source, expected) in cases {
            assert_eq!(size(source, "e").unwrap(), expected, "{source}");
        }
    }

    // TASK-1622: 型・範囲・段の拒否は名前の解決より先に返る。
    #[test]
    fn rejects_bad_constants_before_lookup() {
        let sources = [
            "@compute @workgroup_size(1.5) fn e() {}",
            "@compute @workgroup_size(2.0f) fn e() {}",
            "@compute @workgroup_size(true) fn e() {}",
            "enable wgpu_int16;\n@compute @workgroup_size(i16(1)) fn e() {}",
            "@compute @workgroup_size(0) fn e() {}",
            "@compute @workgroup_size(-1) fn e() {}",
            "@compute @workgroup_size(0u) fn e() {}",
            "@compute @workgroup_size(16385) fn e() {}",
            "var<private> v: u32;\n@compute @workgroup_size(v) fn e() {}",
        ];
        for source in sources {
            let m = module(source);
            for backend in ALL {
                for name in ["e", "missing"] {
                    let text = reason(resolve_compute_entry(&m, name, backend).unwrap_err());
                    assert!(text.contains("workgroup_size argument"), "{source}: {text}");
                }
            }
        }
    }

    // TASK-1622: 選ばない入口点・描画の段の不正な定数も見る。NUL が先。
    #[test]
    fn checks_every_entry_point() {
        let m =
            module("@compute @workgroup_size(0) fn a() {}\n@compute @workgroup_size(1) fn b() {}");
        let text = reason(resolve_compute_entry(&m, "b", BackendKind::Metal).unwrap_err());
        assert!(text.contains("out of range"), "{text}");

        let m = module(
            "enable wgpu_mesh_shader;\nvar<private> o: i32;\n@task @workgroup_size(0) fn e() {}",
        );
        for backend in ALL {
            let text = reason(resolve_compute_entry(&m, "e", backend).unwrap_err());
            assert!(text.contains("out of range"), "{text}");
        }
        let m = module("@compute @workgroup_size(0) fn a() {}");
        assert!(matches!(
            resolve_compute_entry(&m, "a\0", BackendKind::Metal),
            Err(ContractError::InvalidArgument(_))
        ));
    }

    // TASK-1622: override の引数の型は全部の入口点で見る。
    #[test]
    fn override_type_checked_everywhere() {
        let m = module(
            "override f: f32;\n@compute @workgroup_size(f) fn a() {}\n@compute @workgroup_size(1) fn b() {}",
        );
        let text = reason(resolve_compute_entry(&m, "b", BackendKind::Metal).unwrap_err());
        assert!(text.contains("i32 or u32"), "{text}");
    }

    // TASK-1622: 値の代入は選んだ入口点の分だけを使う。
    #[test]
    fn resolves_selected_entry_only() {
        let m = module(
            "override a: u32;\noverride b: u32;\n@compute @workgroup_size(a) fn x() {}\n@compute @workgroup_size(b) fn y() {}",
        );
        let y = pick(&m, "y").unwrap();
        assert_eq!(
            resolve_workgroup_size(&m, &y, &[named("b", 4)]).unwrap(),
            [4, 1, 1]
        );
        assert_eq!(
            resolve_workgroup_size(&m, &y, &[named("b", 4), named("a", 0)]).unwrap(),
            [4, 1, 1]
        );
        let x = pick(&m, "x").unwrap();
        let text = reason(resolve_workgroup_size(&m, &x, &[named("a", 0)]).unwrap_err());
        assert!(text.contains("override values"), "{text}");
    }

    // TASK-1622: 代入した後の範囲・欠け・重複・評価の失敗。
    #[test]
    fn resolved_range_and_order() {
        let m = module("override n: u32;\n@compute @workgroup_size(n) fn e() {}");
        let e = pick(&m, "e").unwrap();
        assert_eq!(
            resolve_workgroup_size(&m, &e, &[named("n", 16384)]).unwrap(),
            [16384, 1, 1]
        );
        assert!(resolve_workgroup_size(&m, &e, &[named("n", 16385)]).is_err());
        let missing = reason(resolve_workgroup_size(&m, &e, &[]).unwrap_err());
        assert!(!missing.contains("workgroup_size"), "{missing}");
        assert!(matches!(
            resolve_workgroup_size(&m, &e, &[named("n", 1), named("n", 2)]),
            Err(ContractError::InvalidArgument(_))
        ));

        let m = module("override n: i32;\n@compute @workgroup_size(n) fn e() {}");
        let e = pick(&m, "e").unwrap();
        let minus = [PipelineConstant {
            key: PipelineConstantKey::Name("n"),
            value: FunctionConstantValue::I32(-1),
        }];
        assert!(resolve_workgroup_size(&m, &e, &minus).is_err());

        let m = module("override n: u32;\n@compute @workgroup_size(16u / n) fn e() {}");
        let e = pick(&m, "e").unwrap();
        assert!(resolve_workgroup_size(&m, &e, &[named("n", 0)]).is_err());
        assert_eq!(
            resolve_workgroup_size(&m, &e, &[named("n", 4)]).unwrap(),
            [4, 1, 1]
        );
    }

    // TASK-1622: 句は短い ASCII で、名前を載せない。
    #[test]
    fn messages_do_not_leak() {
        for message in [
            BAD_TYPE,
            NOT_CONSTANT,
            OUT_OF_RANGE,
            OUT_OF_RANGE_RESOLVED,
            FOREIGN_ENTRY,
        ] {
            assert!(message.is_ascii() && message.len() <= 128);
        }
        let m = module(
            "override secret_name: u32;\n@compute @workgroup_size(secret_name) fn secret_fn() {}",
        );
        let e = pick(&m, "secret_fn").unwrap();
        let error = resolve_workgroup_size(&m, &e, &[named("secret_name", 0)]).unwrap_err();
        let shown = format!("{error:?} {error}");
        assert!(!shown.contains("secret_name") && !shown.contains("secret_fn"));
    }

    // TASK-1622: 別のモジュールの入口点を渡しても panic せず `Err`。
    #[test]
    fn foreign_entry_is_an_error() {
        let big = module(
            "const a = 1;\nconst b = 2;\nconst c = 3;\n@compute @workgroup_size(1) fn e() {}",
        );
        let entry = pick(&big, "e").unwrap();
        let small = module("const a = 1;");
        assert!(matches!(
            resolve_workgroup_size(&small, &entry, &[]),
            Err(ContractError::InvalidArgument(_))
        ));
        // 同じ添字に別名の compute 関数・task 関数があっても弾く。
        let alias = module(
            "const a = 1;\nconst b = 2;\nconst c = 3;\n@compute @workgroup_size(2) fn f() {}",
        );
        assert!(matches!(
            resolve_workgroup_size(&alias, &entry, &[]),
            Err(ContractError::InvalidArgument(_))
        ));
        let task = module(
            "enable wgpu_mesh_shader;\nconst a = 1;\nconst b = 2;\nconst c = 3;\n@task @workgroup_size(2) fn e() {}",
        );
        assert!(matches!(
            resolve_workgroup_size(&task, &entry, &[]),
            Err(ContractError::InvalidArgument(_))
        ));
        // 添字・名前・段が同じでも別のモジュールの入口点は弾く（大きさだけが違う）。
        let twin = module(
            "const a = 1;\nconst b = 2;\nconst c = 3;\n@compute @workgroup_size(2) fn e() {}",
        );
        assert!(matches!(
            resolve_workgroup_size(&twin, &entry, &[]),
            Err(ContractError::InvalidArgument(_))
        ));
        let konst = module("const a = 1;\nconst b = 2;\nconst c = 3;\nconst d = 4;");
        assert!(matches!(
            resolve_workgroup_size(&konst, &entry, &[]),
            Err(ContractError::InvalidArgument(_))
        ));
    }

    // TASK-1622: 構文の上限の内側の深い入力でスタックがあふれない。
    #[test]
    fn deep_inputs_do_not_overflow() {
        const NEST: usize = parser::MAX_NESTING_DEPTH - 2;
        let nested = format!("{}1{}", "(".repeat(NEST), ")".repeat(NEST));
        let constant = format!("@compute @workgroup_size({nested}) fn e() {{}}");
        let with_override = format!(
            "override n: u32 = 1;\n@compute @workgroup_size({}n{}) fn e() {{}}",
            "(".repeat(NEST),
            ")".repeat(NEST)
        );
        for source in [constant, with_override] {
            std::thread::Builder::new()
                .stack_size(1280 * 1024)
                .spawn(move || {
                    if let Ok(m) = check_source(&source)
                        && let Ok(e) = resolve_compute_entry(&m, "e", BackendKind::Metal)
                    {
                        let _ = resolve_workgroup_size(&m, &e, &[]);
                    }
                })
                .expect("spawn")
                .join()
                .expect("no panic");
        }
    }
}
