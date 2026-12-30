//! パイプラインごとにシェーダーの検証を指定して作る（TASK-1570 のポインタ）。
//!
//! 検証は記述子で指定し、環境変数は読まず、書かない。pipeline cache と binary archive は使わない。
//! 記述子の指定だけで有効になるとは限らないので、作った状態は 1 回だけ読み戻し、有効でなければ表に置かずに捨てる。

use objc2_metal::MTLShaderValidation;

use super::super::{
    VALIDATION_ENABLED_VALUE, check_pipeline_validation_available, check_validation_read_back,
};
use super::*;

const _: () = assert!(MTLShaderValidation::Enabled.0 == VALIDATION_ENABLED_VALUE);

/// `function` を持ち、検証を有効にした記述子。
fn validated_descriptor(
    function: &ProtocolObject<dyn MTLFunction>,
) -> Retained<MTLComputePipelineDescriptor> {
    let descriptor = MTLComputePipelineDescriptor::new();
    descriptor.setComputeFunction(Some(function));
    descriptor.setShaderValidation(MTLShaderValidation::Enabled);
    descriptor
}

/// 作った直後の状態の検証の値を読み戻して照らす。
///
/// 呼び出し側は、能力の照らしを通った device で、このスレッドが作ったばかりで、まだほかへ渡していない
/// 状態を渡し、1 つの状態に 1 回だけ呼ぶ。
fn check_created_state(
    op: &'static str,
    state: &ProtocolObject<dyn MTLComputePipelineState>,
) -> Result<(), ContractError> {
    // SAFETY: この読み出しはスレッド安全と限らない。`state` は作った直後に、作ったスレッドで、表に置くなど
    // ほかへ渡す前に 1 回だけ読むので、同時に触るスレッドは無い。selector は、呼び出し元が能力の照らし
    // （macOS 15 以降）を通っているので存在する。
    let read = unsafe { state.shaderValidation() };
    check_validation_read_back(op, read.0)
}

impl MetalDevice {
    /// `create_pipeline_with_validation` の `Enabled` の本体。
    pub(super) fn create_validated_pipeline(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        const OP: &str = "create_pipeline_with_validation";
        self.check_not_lost()?;
        check_pipeline_validation_available(OP, self.capabilities.as_ref())?;
        self.create_pipeline_by(input, layout, PipelineOrigin::Caller, |function| {
            let state = self
                .device
                .newComputePipelineStateWithDescriptor_options_reflection_error(
                    &validated_descriptor(function),
                    MTLPipelineOption::None,
                    None,
                )
                .map_err(|e| ContractError::ArtifactRejected {
                    kind: "compute-pipeline",
                    reason: format!("pipeline state creation failed: {}", describe(&e)),
                })?;
            check_created_state(OP, &state)?;
            Ok(state)
        })
    }

    /// `create_pipeline_checked_with_validation` の `Enabled` の本体。
    pub(super) fn create_validated_pipeline_checked(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        declared: &[OperandSpec<'_>],
    ) -> Result<PipelineHandle, ContractError> {
        const OP: &str = "create_pipeline_checked_with_validation";
        self.check_not_lost()?;
        check_pipeline_validation_available(OP, self.capabilities.as_ref())?;
        self.create_pipeline_checked_by(input, layout, declared, |function| {
            self.reflect_descriptor(&validated_descriptor(function), |state| {
                check_created_state(OP, state)
            })
        })
    }
}
