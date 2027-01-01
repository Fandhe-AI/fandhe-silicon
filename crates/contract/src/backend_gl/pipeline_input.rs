//! パイプラインの入力の種類を照らす子モジュール（TASK-2656 のポインタ）。
//!
//! GL の背後実装が受けるソースは WGSL だけで、ほかの種類は GL を呼ばずに失敗として返す。この子は GL の物を
//! 作らず、ソースも写さない（借りた文字列をそのまま返す）。呼ぶのは device の子の `compute_shaders`・`compute_pipelines` で、公開の作る操作は呼ばない。

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "no product code creates a GL pipeline yet")
)]

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::PipelineInput;

/// 受け付けた WGSL の入力。借用は、作る操作の呼び出しの間だけ使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct WgslSource<'a> {
    pub(super) source: &'a str,
    pub(super) entry_point: &'a str,
}

/// `input` を照らし、WGSL ならソースと入口の名前を返す。`op` は失敗に載せる作る操作の名前。
///
/// ほかの言語の成果物は `ArtifactRejected { kind: "unsupported-input", .. }`。`WgslWithOptions` は、
/// 検査の指定に応える手段が無いので、指定を捨てて受けずに `Unsupported` にする。`PipelineInput` は
/// `#[non_exhaustive]` なので、知らない種類も `Unsupported` にする（fail-closed）。
pub(super) fn accept_pipeline_input<'a>(
    op: &'static str,
    input: &PipelineInput<'a>,
) -> Result<WgslSource<'a>, ContractError> {
    let unsupported = || ContractError::Unsupported {
        op,
        backend: BackendKind::Gl,
    };
    let rejected = |variant: &str| ContractError::ArtifactRejected {
        kind: "unsupported-input",
        reason: format!(
            "pipeline input {variant} is not accepted by the GL backend; the accepted input is Wgsl"
        ),
    };
    match *input {
        PipelineInput::Wgsl {
            source,
            entry_point,
        } => Ok(WgslSource {
            source,
            entry_point,
        }),
        PipelineInput::Msl { .. } => Err(rejected("Msl")),
        PipelineInput::MslSpecialized { .. } => Err(rejected("MslSpecialized")),
        PipelineInput::MslWithOptions { .. } => Err(rejected("MslWithOptions")),
        PipelineInput::MslSpecializedWithOptions { .. } => {
            Err(rejected("MslSpecializedWithOptions"))
        }
        PipelineInput::SpirV { .. } => Err(rejected("SpirV")),
        PipelineInput::Dxil { .. } => Err(rejected("Dxil")),
        PipelineInput::CudaC { .. } => Err(rejected("CudaC")),
        PipelineInput::CudaCWithOptions { .. } => Err(rejected("CudaCWithOptions")),
        PipelineInput::Ptx { .. } => Err(rejected("Ptx")),
        PipelineInput::Metallib { .. } => Err(rejected("Metallib")),
        _ => Err(unsupported()),
    }
}

#[cfg(test)]
mod tests {
    use fandhe_silicon_core::execution::{CudaCOptions, MslFloatFunctions, MslMathMode};
    use fandhe_silicon_core::shader_runtime_checks::WgslOptions;

    use super::*;

    const SOURCE: &str = "source";
    const ENTRY: &str = "entry";

    // 受ける種類は WGSL だけで、ソースと入口の名前は写さず借りたまま返す。
    #[test]
    fn wgsl_is_accepted_as_borrowed_text() {
        let input = PipelineInput::Wgsl {
            source: SOURCE,
            entry_point: ENTRY,
        };
        let accepted = accept_pipeline_input("create_pipeline", &input).unwrap();
        assert_eq!(accepted.source.as_ptr(), SOURCE.as_ptr());
        assert_eq!(accepted.entry_point, ENTRY);
    }

    // GL-323
    // GL-349
    #[test]
    fn artifacts_of_other_kinds_are_rejected_by_name() {
        let (source, entry_point) = (SOURCE, ENTRY);
        let math_mode = MslMathMode::Safe;
        let inputs = [
            (
                "Msl",
                PipelineInput::Msl {
                    source,
                    entry_point,
                },
            ),
            (
                "MslSpecialized",
                PipelineInput::MslSpecialized {
                    source,
                    entry_point,
                    function_constants: &[],
                },
            ),
            (
                "MslWithOptions",
                PipelineInput::MslWithOptions {
                    source,
                    entry_point,
                    math_mode,
                },
            ),
            (
                "MslSpecializedWithOptions",
                PipelineInput::MslSpecializedWithOptions {
                    source,
                    entry_point,
                    function_constants: &[],
                    math_mode,
                    float_functions: MslFloatFunctions::Fast,
                },
            ),
            (
                "SpirV",
                PipelineInput::SpirV {
                    words: &[],
                    entry_point,
                },
            ),
            (
                "Dxil",
                PipelineInput::Dxil {
                    bytes: &[],
                    entry_point,
                },
            ),
            (
                "Metallib",
                PipelineInput::Metallib {
                    bytes: &[],
                    entry_point,
                },
            ),
            (
                "CudaC",
                PipelineInput::CudaC {
                    source,
                    entry_point,
                },
            ),
            (
                "CudaCWithOptions",
                PipelineInput::CudaCWithOptions {
                    source,
                    entry_point,
                    options: CudaCOptions::new(),
                },
            ),
            (
                "Ptx",
                PipelineInput::Ptx {
                    source,
                    entry_point,
                },
            ),
        ];
        for (variant, input) in inputs {
            let failure = accept_pipeline_input("create_pipeline", &input).unwrap_err();
            let ContractError::ArtifactRejected { kind, reason } = failure else {
                panic!("{variant}: {failure:?}");
            };
            assert_eq!(kind, "unsupported-input", "{variant}");
            assert!(reason.contains(&format!("input {variant} is")), "{reason}");
        }
    }

    #[test]
    fn wgsl_with_runtime_check_options_is_unsupported_under_the_calling_operation() {
        let input = PipelineInput::WgslWithOptions {
            source: SOURCE,
            entry_point: ENTRY,
            options: WgslOptions::new(),
        };
        for op in ["create_pipeline", "create_render_pipeline"] {
            let failure = accept_pipeline_input(op, &input).unwrap_err();
            assert!(
                matches!(
                    failure,
                    ContractError::Unsupported { op: named, backend: BackendKind::Gl } if named == op
                ),
                "{failure:?}"
            );
        }
    }
}
