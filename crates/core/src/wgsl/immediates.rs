//! 入口点が使う `var<immediate>` の大きさと、配置の大きさの照らし（TASK-2042）。

use super::acceptance::AddressSpace;
use super::ast::{Declaration, TranslationUnit};
use super::entry::REJECTION_KIND;
use super::resolve::SemanticError;
use super::typecheck::Checker;
use super::types::Type;
use super::validate::Budget;
use super::validate_layout::{LayoutFailure, Mode, OverrideCounts, StructLayout, layout_of};
use super::validate_usage::MANY_IMMEDIATES;
use crate::error::ContractError;

const SIZE_UNAVAILABLE: &str = "immediate variable size is unavailable";

/// 宣言の添字の列 `reached` にある `var<immediate>` の型の大きさ（バイト）。無ければ 0。
///
/// 大きさは間と末尾の詰め物を含む。大きさを求められない型と、2 つ目の `var<immediate>` は `Err`。
pub(super) fn required_immediate_size(
    checker: &Checker<'_>,
    unit: &TranslationUnit,
    reached: &[u32],
    structs: &[Option<StructLayout>],
    counts: OverrideCounts<'_>,
    budget: &Budget,
) -> Result<u32, LayoutFailure> {
    let mut found = None;
    for &declaration in reached {
        let Some(Declaration::Variable(variable)) = usize::try_from(declaration)
            .ok()
            .and_then(|i| unit.declarations.get(i))
        else {
            continue;
        };
        budget.tick(1, variable.span)?;
        let Some(Type::Reference {
            space: AddressSpace::Immediate,
            store,
        }) = checker.module_value(declaration).map(|t| &t.ty)
        else {
            continue;
        };
        if found.is_some() {
            return Err(SemanticError::new(MANY_IMMEDIATES, variable.span).into());
        }
        let size = layout_of(store, structs, counts, Mode::Host, budget, variable.span)?
            .and_then(|layout| layout.size())
            .ok_or_else(|| SemanticError::new(SIZE_UNAVAILABLE, variable.span))?;
        found = Some(size);
    }
    Ok(found.unwrap_or(0))
}

/// 入口点の必要量 `required` を、パイプラインの配置の大きさ `immediate_size` に照らす（バイト）。
///
/// - 戻り値: `immediate_size` が `required` 以上なら `Ok`
/// - エラー: 足りなければ `ArtifactRejected`（`kind` は `wgsl`）。理由は 2 つの数だけを載せる
/// - 大きさの 4 の倍数と上限は照らさない（[`validate_immediate_size`](crate::binding::validate_immediate_size)）
///
/// ```
/// use fandhe_silicon_core::wgsl::check_immediate_size;
/// assert!(check_immediate_size(16, 16).is_ok());
/// assert!(check_immediate_size(16, 12).is_err());
/// ```
pub fn check_immediate_size(required: u32, immediate_size: u32) -> Result<(), ContractError> {
    if immediate_size >= required {
        return Ok(());
    }
    Err(ContractError::ArtifactRejected {
        kind: REJECTION_KIND,
        reason: format!(
            "immediate size {immediate_size} is smaller than the required {required} bytes"
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::super::check::check_source;
    use super::super::const_eval::ConstEvaluator;
    use super::super::validate_compute::{
        ValidatedCompute, validate_compute, validate_compute_for_slots,
    };
    use super::super::validate_layout::struct_layouts;
    use super::*;
    use crate::capability::{
        BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, FeatureId, LimitsTable,
    };
    use crate::limit_value::{LimitValue, LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY};
    use crate::value_key::ValueKey;

    struct Caps;

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: u64::MAX,
        max_dispatch_dims: [u32::MAX; 3],
        max_texture_size: u32::MAX,
    };

    impl Capabilities for Caps {
        fn query(&self, _feature: FeatureId) -> CapabilityLevel {
            CapabilityLevel::S2
        }

        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }

        fn query_value(&self, _key: ValueKey) -> LimitValueQuery {
            LimitValueQuery::with_value(
                CapabilityLevel::S2,
                Some(CapabilityEvidence::RuntimeApi),
                LimitValue::Integer(1024),
            )
            .unwrap_or(UNLISTED_LIMIT_VALUE_QUERY)
        }
    }

    /// `head` の宣言と、`body` を実行する入口点 `e`。
    fn shader(head: &str, body: &str) -> String {
        format!("{head}\n@compute @workgroup_size(1) fn e() {{ {body} }}")
    }

    fn run(source: &str, entry: &str) -> ValidatedCompute {
        validate_compute(source, entry, &[], &[], &Caps, BackendKind::Vulkan).unwrap()
    }

    // TASK-2042: 必要量は型の大きさ全体で、間と末尾の詰め物を含む。
    #[test]
    fn counts_whole_type_size() {
        for (head, size) in [
            ("var<immediate> a: u32;", 4),
            ("var<immediate> a: vec3f;", 12),
            ("struct S { a: vec3f, b: u32 }\nvar<immediate> a: S;", 16),
            ("struct S { a: u32, b: vec4f }\nvar<immediate> a: S;", 32),
            ("struct S { a: vec4f, b: u32 }\nvar<immediate> a: S;", 32),
            ("const N = 3;\nvar<immediate> a: array<vec4f, N>;", 48),
        ] {
            let source = shader(head, "let p = &a;");
            assert_eq!(run(&source, "e").immediate_size(), size, "{source}");
        }
    }

    // TASK-2042: 届く変数だけを数える。関数ごしも届き、入口点ごとに別。
    #[test]
    fn counts_only_reached_variables() {
        assert_eq!(run(&shader("", ""), "e").immediate_size(), 0);
        let unreached = shader("var<immediate> a: vec4f;\nfn f() { _ = a; }", "");
        assert_eq!(run(&unreached, "e").immediate_size(), 0);
        let through = shader("var<immediate> a: vec4f;\nfn f() { _ = a; }", "f();");
        assert_eq!(run(&through, "e").immediate_size(), 16);
        let two = "var<immediate> a: u32;\nvar<immediate> b: vec4f;\n\
            @compute @workgroup_size(1) fn x() { _ = a; }\n\
            @compute @workgroup_size(1) fn y() { _ = b; }";
        assert_eq!(run(two, "x").immediate_size(), 4);
        assert_eq!(run(two, "y").immediate_size(), 16);
    }

    // TASK-2042: 大きさを求められない型は、0 にせず断る。
    #[test]
    fn rejects_type_without_layout() {
        for head in [
            "enable wgpu_ray_query;\nvar<immediate> secret: RayDesc;",
            "enable wgpu_ray_query;\nstruct S { r: RayDesc }\nvar<immediate> secret: S;",
        ] {
            let source = shader(head, "let p = &secret;");
            let failure =
                validate_compute(&source, "e", &[], &[], &Caps, BackendKind::Vulkan).unwrap_err();
            let ContractError::ArtifactRejected { kind, reason } = failure.to_contract_error()
            else {
                panic!("{source}");
            };
            assert_eq!(kind, REJECTION_KIND);
            assert!(reason.contains(SIZE_UNAVAILABLE), "{reason}");
            assert!(!reason.contains("secret"), "{reason}");
        }
    }

    /// 前の段を飛ばして、宣言を全部届くものとして必要量を求める。失敗は句で返す。
    fn required_of(source: &str) -> Result<u32, String> {
        let module = check_source(source).unwrap();
        let (unit, source, resolution) = module.parts();
        let evaluator = ConstEvaluator::new(unit, source, resolution).with_override_values();
        let count = |c: &Checker<'_>, e: &super::super::ast::Expression| evaluator.count(c, e);
        let checker = Checker::new(unit, source, resolution, &count).unwrap();
        let budget = Budget::with_limit(1024);
        let counts = |_| None;
        let structs = struct_layouts(
            &checker, unit, source, resolution, &evaluator, &counts, &budget,
        )
        .ok()
        .unwrap();
        let reached: Vec<u32> = (0..u32::try_from(unit.declarations.len()).unwrap()).collect();
        required_immediate_size(&checker, unit, &reached, &structs, &counts, &budget).map_err(
            |failure| match failure {
                LayoutFailure::Semantic(e) => e.to_diagnostic(source).message,
                LayoutFailure::Rule { error, .. } => error.to_string(),
            },
        )
    }

    // TASK-2042: 実行時の長さと 2 つ目の変数は断る。
    #[test]
    fn rejects_runtime_size_and_second_variable() {
        assert_eq!(required_of("var<immediate> a: vec4f;"), Ok(16));
        let runtime = required_of("var<immediate> a: array<u32>;").unwrap_err();
        assert!(runtime.contains(SIZE_UNAVAILABLE), "{runtime}");
        let two = required_of("var<immediate> a: u32;\nvar<immediate> b: u32;").unwrap_err();
        assert!(two.contains(MANY_IMMEDIATES), "{two}");
    }

    // TASK-2042: 配置の大きさは、必要量ちょうど以上なら通る。
    #[test]
    fn checks_layout_size() {
        for (required, size) in [(16, 16), (0, 0), (0, 16), (u32::MAX, u32::MAX)] {
            assert_eq!(check_immediate_size(required, size), Ok(()));
        }
        for (required, size) in [(16, 15), (4, 0), (u32::MAX, u32::MAX - 1)] {
            assert_eq!(
                check_immediate_size(required, size),
                Err(ContractError::ArtifactRejected {
                    kind: REJECTION_KIND,
                    reason: format!(
                        "immediate size {size} is smaller than the required {required} bytes"
                    ),
                })
            );
        }
    }

    // TASK-2042: 背後実装の入口は、届く `var<immediate>` を受けない。
    #[test]
    fn slots_entry_keeps_refusing_immediates() {
        let reached = shader("var<immediate> a: u32;", "_ = a;");
        let unreached = shader("var<immediate> a: u32;", "");
        for backend in [BackendKind::Metal, BackendKind::Vulkan, BackendKind::Cuda] {
            let failure =
                validate_compute_for_slots(&reached, "e", &[], &[], &Caps, backend).unwrap_err();
            assert_eq!(
                failure.to_contract_error(),
                ContractError::Unsupported {
                    op: "create_pipeline",
                    backend
                }
            );
            assert!(failure.diagnostics().is_empty());
            let ok = validate_compute_for_slots(&unreached, "e", &[], &[], &Caps, backend).unwrap();
            assert_eq!(ok.immediate_size(), 0);
        }
    }
}
