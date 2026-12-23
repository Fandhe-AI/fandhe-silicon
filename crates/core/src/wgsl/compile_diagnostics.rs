//! WGSL の検証の結果を診断の一覧として返す入口（TASK-1621）。

use super::validate::ValidationFailure;
use super::validate_compute::{WgslBinding, validate_compute, validate_compute_for_slots};
use crate::capability::{BackendKind, Capabilities};
use crate::compile_diagnostic::CompileDiagnostic;
use crate::error::ContractError;
use crate::execution::PipelineConstant;

/// 信頼しない WGSL のソースを compute の入口点 1 つ分だけ検証し、診断の一覧を返す。
///
/// [`validate_compute`] を同じ引数で 1 回だけ呼ぶ。
///
/// - 通れば `Ok` の空の一覧（警告・情報の診断は作らない）。
/// - 検証が拒否したときは `Ok` で、検証が返した診断の一覧（重大度 `Error` の 1 件。位置は特定できる場合だけ付き、存在しない入口点名などでは `location` が `None` になり得る）。
/// - 名前に NUL があれば `Err(InvalidArgument)`、CUDA で描画の段の名前を指せば `Err(Unsupported)`。
///
/// `backend` を替えても、CUDA で描画の段の名前を指したときを除き結果は同じ。
///
/// ```
/// use fandhe_silicon_core::capability::{
///     BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, FeatureId, LimitsTable,
/// };
/// use fandhe_silicon_core::compile_diagnostic::DiagnosticSeverity;
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::limit_value::{LimitValue, LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY};
/// use fandhe_silicon_core::value_key::ValueKey;
/// use fandhe_silicon_core::wgsl::{compile_diagnostics, validate_compute};
/// # struct Caps;
/// # static LIMITS: LimitsTable = LimitsTable {
/// #     max_buffer_bytes: u64::MAX,
/// #     max_dispatch_dims: [u32::MAX; 3],
/// #     max_texture_size: u32::MAX,
/// # };
/// # impl Capabilities for Caps {
/// #     fn query(&self, _: FeatureId) -> CapabilityLevel { CapabilityLevel::S2 }
/// #     fn limits(&self) -> &LimitsTable { &LIMITS }
/// #     fn query_value(&self, _: ValueKey) -> LimitValueQuery {
/// #         LimitValueQuery::with_value(
/// #             CapabilityLevel::S2,
/// #             Some(CapabilityEvidence::RuntimeApi),
/// #             LimitValue::Integer(1024),
/// #         )
/// #         .unwrap_or(UNLISTED_LIMIT_VALUE_QUERY)
/// #     }
/// # }
/// let run = |source: &str, entry: &str| {
///     compile_diagnostics(source, entry, &[], &[], &Caps, BackendKind::Vulkan)
/// };
/// // 通るソースは空の一覧。
/// let ok = "@compute @workgroup_size(4) fn e() {}";
/// assert!(run(ok, "e").unwrap().is_empty());
/// // 構文の誤りは `Ok` の 1 件で、検証が返す診断と同じ。
/// let list = run("fn f() {", "e").unwrap();
/// assert_eq!(list.len(), 1);
/// assert_eq!(list[0].severity, DiagnosticSeverity::Error);
/// let direct = validate_compute("fn f() {", "e", &[], &[], &Caps, BackendKind::Vulkan)
///     .unwrap_err();
/// assert_eq!(list, direct.diagnostics());
/// assert!(list[0].location.is_some());
/// // 名前に NUL があれば `Err`。
/// assert!(matches!(run(ok, "e\0"), Err(ContractError::InvalidArgument(_))));
/// ```
pub fn compile_diagnostics<C: Capabilities + ?Sized>(
    source: &str,
    entry_point: &str,
    bindings: &[WgslBinding],
    constants: &[PipelineConstant<'_>],
    capabilities: &C,
    backend: BackendKind,
) -> Result<Vec<CompileDiagnostic>, ContractError> {
    match validate_compute(
        source,
        entry_point,
        bindings,
        constants,
        capabilities,
        backend,
    ) {
        Ok(_) => Ok(Vec::new()),
        Err(failure) => split(failure),
    }
}

/// バッファの番号の並び `slots` に照らす検証の結果を、診断の一覧として返す。
///
/// [`validate_compute_for_slots`] を同じ引数で 1 回だけ呼ぶ。通れば `Ok` の空の一覧、
/// `ArtifactRejected` は `Ok` の 1 件、ほかは `Err`。`Unsupported` の `op` は `compile_diagnostics`。
///
/// ```
/// use fandhe_silicon_core::capability::{BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable};
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::wgsl::compile_diagnostics_for_slots;
/// # struct Open;
/// # static LIMITS: LimitsTable = LimitsTable {
/// #     max_buffer_bytes: u64::MAX,
/// #     max_dispatch_dims: [u32::MAX; 3],
/// #     max_texture_size: u32::MAX,
/// # };
/// # impl Capabilities for Open {
/// #     fn query(&self, _: FeatureId) -> CapabilityLevel { CapabilityLevel::S2 }
/// #     fn limits(&self) -> &LimitsTable { &LIMITS }
/// # }
/// let run = |source: &str| {
///     compile_diagnostics_for_slots(source, "main", &[0], &[], &Open, BackendKind::Metal)
/// };
/// assert_eq!(run("fn main( {").unwrap().len(), 1);
/// let uniform = "@group(0) @binding(0) var<uniform> a: vec4f;\n\
///     @compute @workgroup_size(1) fn main() { _ = a; }";
/// assert!(matches!(
///     run(uniform),
///     Err(ContractError::Unsupported { op: "compile_diagnostics", .. })
/// ));
/// ```
pub fn compile_diagnostics_for_slots<C: Capabilities + ?Sized>(
    source: &str,
    entry_point: &str,
    slots: &[u32],
    constants: &[PipelineConstant<'_>],
    capabilities: &C,
    backend: BackendKind,
) -> Result<Vec<CompileDiagnostic>, ContractError> {
    match validate_compute_for_slots(source, entry_point, slots, constants, capabilities, backend) {
        Ok(_) => Ok(Vec::new()),
        Err(failure) => split(failure).map_err(|error| match error {
            ContractError::Unsupported { backend, .. } => ContractError::Unsupported {
                op: "compile_diagnostics",
                backend,
            },
            other => other,
        }),
    }
}

/// 拒否は診断の一覧、それ以外の失敗は操作の失敗として分ける。
fn split(failure: ValidationFailure) -> Result<Vec<CompileDiagnostic>, ContractError> {
    match failure.to_contract_error() {
        ContractError::ArtifactRejected { .. } => Ok(failure.into_diagnostics()),
        other => Err(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{CapabilityEvidence, CapabilityLevel, FeatureId, LimitsTable};
    use crate::compile_diagnostic::DiagnosticSeverity;
    use crate::limit_value::{LimitValue, LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY};
    use crate::value_key::ValueKey;
    use crate::wgsl::artifact_rejected;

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

    const BACKENDS: [BackendKind; 5] = [
        BackendKind::Metal,
        BackendKind::Vulkan,
        BackendKind::Cuda,
        BackendKind::Dx12Compute,
        BackendKind::Gl,
    ];
    const OK: &str = "@compute @workgroup_size(4) fn e() {}";

    fn run(
        source: &str,
        entry: &str,
        backend: BackendKind,
    ) -> Result<Vec<CompileDiagnostic>, ContractError> {
        compile_diagnostics(source, entry, &[], &[], &Caps, backend)
    }

    // TASK-1621: 通るソースは 全 backend で空の一覧。
    #[test]
    fn accepted_source_is_empty() {
        for backend in BACKENDS {
            assert_eq!(run(OK, "e", backend).unwrap(), vec![]);
        }
    }

    // TASK-1621: 拒否は `Ok` の 1 件で、検証の診断と拒否の値に一致する。
    #[test]
    fn rejection_is_one_diagnostic() {
        for (source, entry) in [("fn f() {", "e"), (OK, "missing")] {
            for backend in BACKENDS {
                let list = run(source, entry, backend).unwrap();
                let direct = validate_compute(source, entry, &[], &[], &Caps, backend).unwrap_err();
                assert_eq!(list.len(), 1);
                assert_eq!(list[0].severity, DiagnosticSeverity::Error);
                assert_eq!(list.as_slice(), direct.diagnostics());
                assert_eq!(artifact_rejected(&list[0]), direct.to_contract_error());
            }
        }
    }

    // TASK-1621: NUL を含む名前は `InvalidArgument`。
    #[test]
    fn nul_name_is_invalid_argument() {
        for backend in BACKENDS {
            assert!(matches!(
                run(OK, "e\0", backend),
                Err(ContractError::InvalidArgument(_))
            ));
        }
    }

    // TASK-1621: 描画の段の名前は CUDA だけが提供しない。
    #[test]
    fn render_entry_name_by_backend() {
        let source = "@fragment fn e() -> @location(0) vec4<f32> { return vec4<f32>(); }";
        assert_eq!(run(source, "e", BackendKind::Metal).unwrap().len(), 1);
        assert_eq!(run(source, "e", BackendKind::Vulkan).unwrap().len(), 1);
        assert!(matches!(
            run(source, "e", BackendKind::Cuda),
            Err(ContractError::Unsupported { .. })
        ));
    }

    // TASK-1621: 5 つの backend（Dx12Compute・Gl を含む）で結果が同じ。
    #[test]
    fn same_across_backends() {
        for (source, entry) in [(OK, "e"), ("fn f() {", "e"), (OK, "missing"), (OK, "e\0")] {
            let shown: Vec<String> = BACKENDS
                .iter()
                .map(|b| format!("{:?}", run(source, entry, *b)))
                .collect();
            for other in &shown[1..] {
                assert_eq!(&shown[0], other);
            }
        }
    }

    // TASK-1621: 拒否以外の失敗は一覧にせず、そのまま `Err`。
    #[test]
    fn other_failure_stays_error() {
        let failure =
            ValidationFailure::rejection(ContractError::InvalidArgument("x".into()), None);
        assert!(matches!(
            split(failure),
            Err(ContractError::InvalidArgument(_))
        ));
    }
}
