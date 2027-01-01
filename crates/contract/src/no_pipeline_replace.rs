//! パイプラインの中身の差し替えの断り（TASK-1771 のポインタ）。
//!
//! Metal・Vulkan・CUDA の `ComputeOps` の上書きが、表にも下位の API にも触れずに呼ぶ。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;

/// `check_not_lost` の失敗を先に返し、通れば `Unsupported`。`Ok` は返さない。
pub(crate) fn refuse_pipeline_replace(
    backend: BackendKind,
    op: &'static str,
    check_not_lost: impl FnOnce() -> Result<(), ContractError>,
) -> Result<(), ContractError> {
    check_not_lost()?;
    Err(ContractError::Unsupported { op, backend })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_replacement_is_refused_after_the_loss_check() {
        let lost = ContractError::DeviceLost { generation: 3 };
        for backend in [BackendKind::Metal, BackendKind::Vulkan, BackendKind::Cuda] {
            for op in ["replace_pipeline", "replace_pipeline_checked"] {
                assert_eq!(
                    refuse_pipeline_replace(backend, op, || Ok(())),
                    Err(ContractError::Unsupported { op, backend })
                );
                assert_eq!(
                    refuse_pipeline_replace(backend, op, || Err(lost.clone())),
                    Err(lost.clone())
                );
            }
        }
    }
}
