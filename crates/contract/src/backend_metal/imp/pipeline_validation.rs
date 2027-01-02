//! パイプラインごとにシェーダーの検証を指定して作る（TASK-1570 のポインタ）。
//!
//! 検証は記述子で指定し、環境変数は読まず、書かない。pipeline cache と binary archive は使わない。
//! 記述子の指定だけでは有効にならないので、device を開くときに小さなパイプラインを 1 回作って読み戻し、
//! 使えるかを決める。指定した作成でも状態は 1 回だけ読み戻し、有効でなければ表に置かずに捨てる。

use objc2_metal::MTLShaderValidation;

use super::super::{
    VALIDATION_ENABLED_VALUE, check_pipeline_validation_available, check_validation_read_back,
    metal_pipeline_validation_query,
};
use super::*;

/// device を開くときに試すパイプラインのソースと関数名。
const PROBE_SOURCE: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void fandhe_probe_validation(device uint* out [[buffer(0)]]) { out[0] = 1; }\n";
const PROBE_ENTRY: &str = "fandhe_probe_validation";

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
/// 呼び出し側は、OS の版と GPU family の規則（`PIPELINE_VALIDATION_RULE`）を通った device で、このスレッドが
/// 作ったばかりで、まだほかへ渡していない状態を渡し、1 つの状態に 1 回だけ呼ぶ。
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
    /// 検証を有効にした指定が、このプロセスのこの device で効くかを試す。`new` から 1 回だけ呼ぶ。
    ///
    /// 規則を満たさない device では何も作らずに偽。コンパイル・作成の失敗と、関数が無いときも偽で、
    /// device を開くことは失敗にせず、喪失にも数えない。試した物は表にも件数にも載せず、戻る前に手放す。
    pub(super) fn probe_pipeline_validation(&self) -> bool {
        if metal_pipeline_validation_query(self.capabilities.as_ref()).level != CapabilityLevel::S2
        {
            return false;
        }
        let Ok(library) = self
            .device
            .newLibraryWithSource_options_error(&NSString::from_str(PROBE_SOURCE), None)
        else {
            return false;
        };
        let Some(function) = library.newFunctionWithName(&NSString::from_str(PROBE_ENTRY)) else {
            return false;
        };
        let Ok(state) = self
            .device
            .newComputePipelineStateWithDescriptor_options_reflection_error(
                &validated_descriptor(&function),
                MTLPipelineOption::None,
                None,
            )
        else {
            return false;
        };
        check_created_state("request", &state).is_ok()
    }

    /// `create_pipeline_with_validation` の `Enabled` の本体。
    pub(super) fn create_validated_pipeline(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        const OP: &str = "create_pipeline_with_validation";
        self.check_not_lost()?;
        check_pipeline_validation_available(
            OP,
            self.capabilities.as_ref(),
            self.pipeline_validation_enabled,
        )?;
        let handle =
            self.create_pipeline_by(input, layout, PipelineOrigin::Caller, true, |function| {
                self.create_read_back_state(OP, &validated_descriptor(function))
            })?;
        Ok(self.note_validated(handle))
    }

    /// `descriptor` から状態を作り、検証の値を読み戻して照らす。
    ///
    /// 呼び出し側は `check_pipeline_validation_available` を通した後に、`validated_descriptor` の記述子を渡す。
    fn create_read_back_state(
        &self,
        op: &'static str,
        descriptor: &MTLComputePipelineDescriptor,
    ) -> Result<Retained<ProtocolObject<dyn MTLComputePipelineState>>, ContractError> {
        let state = self
            .device
            .newComputePipelineStateWithDescriptor_options_reflection_error(
                descriptor,
                MTLPipelineOption::None,
                None,
            )
            .map_err(|e| ContractError::ArtifactRejected {
                kind: "compute-pipeline",
                reason: format!(
                    "pipeline state creation failed: {}",
                    describe_artifact_error(&e)
                ),
            })?;
        check_created_state(op, &state)?;
        Ok(state)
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
        check_pipeline_validation_available(
            OP,
            self.capabilities.as_ref(),
            self.pipeline_validation_enabled,
        )?;
        let handle =
            self.create_pipeline_checked_by(input, layout, declared, true, |function| {
                self.reflect_descriptor(&validated_descriptor(function), |state| {
                    check_created_state(OP, state)
                })
            })?;
        Ok(self.note_validated(handle))
    }

    /// 中身の差し替えの前に呼ぶ、検証を指定できるかの照らし。
    #[cfg(feature = "hot-reload")]
    pub(super) fn check_validation_available(&self, op: &'static str) -> Result<(), ContractError> {
        check_pipeline_validation_available(
            op,
            self.capabilities.as_ref(),
            self.pipeline_validation_enabled,
        )
    }

    /// 中身の差し替えの、検証を有効にした状態の作成。`check_validation_available` を通した後に呼ぶ。
    #[cfg(feature = "hot-reload")]
    pub(super) fn validated_state(
        &self,
        op: &'static str,
        function: &ProtocolObject<dyn MTLFunction>,
    ) -> Result<Retained<ProtocolObject<dyn MTLComputePipelineState>>, ContractError> {
        self.create_read_back_state(op, &validated_descriptor(function))
    }

    /// `validated_state` に reflection を足す。`check_validation_available` を通した後に呼ぶ。
    #[cfg(feature = "hot-reload")]
    pub(super) fn reflect_validated(
        &self,
        op: &'static str,
        function: &ProtocolObject<dyn MTLFunction>,
    ) -> Result<
        (
            Retained<ProtocolObject<dyn MTLComputePipelineState>>,
            PipelineReflection,
        ),
        ContractError,
    > {
        self.reflect_descriptor(&validated_descriptor(function), |state| {
            check_created_state(op, state)
        })
    }

    /// 作ったパイプラインを、投入の完了の後にログを読む物として覚える。handle を返す前に呼ぶ。
    ///
    /// feature `hot-reload` のビルドでは何もしない。印は `register_pipeline_entry` が登録と一緒に置く。
    fn note_validated(&self, handle: PipelineHandle) -> PipelineHandle {
        #[cfg(not(feature = "hot-reload"))]
        self.lock_pipelines()
            .validated
            .insert(handle.__backend_id());
        handle
    }
}

// 検証を打ち消したパイプラインの、device の要る試験（TASK-1570 のポインタ）。
#[cfg(all(test, feature = "native-blocking-wait"))]
mod disabled_tests;
