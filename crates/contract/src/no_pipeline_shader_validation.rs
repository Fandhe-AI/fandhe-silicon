//! 扱えないパイプラインの検証の指定の断り（TASK-1570 のポインタ）。
//!
//! Vulkan・CUDA の `ComputeOps` の上書きは作成の前に呼び、Metal の上書きは `Enabled` でない指定で呼ぶ。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::PipelineShaderValidation;

/// `Default` なら `Ok` で、`check_not_lost` は呼ばない。
///
/// ほかの指定（後から増える値を含む）は、`check_not_lost` の失敗を先に返し、通れば `Unsupported`。
pub(crate) fn refuse_shader_validation(
    backend: BackendKind,
    op: &'static str,
    validation: PipelineShaderValidation,
    check_not_lost: impl FnOnce() -> Result<(), ContractError>,
) -> Result<(), ContractError> {
    if validation == PipelineShaderValidation::Default {
        return Ok(());
    }
    check_not_lost()?;
    Err(ContractError::Unsupported { op, backend })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BACKENDS: [BackendKind; 3] = [BackendKind::Metal, BackendKind::Vulkan, BackendKind::Cuda];
    const OPS: [&str; 2] = [
        "create_pipeline_with_validation",
        "create_pipeline_checked_with_validation",
    ];

    #[test]
    fn default_passes_without_checking_the_loss() {
        for backend in BACKENDS {
            for op in OPS {
                let got = refuse_shader_validation(
                    backend,
                    op,
                    PipelineShaderValidation::Default,
                    || panic!("not called"),
                );
                assert_eq!(got, Ok(()));
            }
        }
    }

    #[test]
    fn enabled_is_refused_after_the_loss_check() {
        let enabled = PipelineShaderValidation::Enabled;
        let lost = ContractError::DeviceLost { generation: 3 };
        for backend in BACKENDS {
            for op in OPS {
                assert_eq!(
                    refuse_shader_validation(backend, op, enabled, || Ok(())),
                    Err(ContractError::Unsupported { op, backend })
                );
                assert_eq!(
                    refuse_shader_validation(backend, op, enabled, || Err(lost.clone())),
                    Err(lost.clone())
                );
            }
        }
    }
}
