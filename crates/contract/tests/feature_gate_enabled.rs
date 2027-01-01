//! `native-blocking-wait` を有効にした構成で core の 2 アイテムが見えること、
//! `ext-interop` を有効にした構成で core の `ExternalInterop` が見えることの確認。
//! `api-validation` を有効にした構成で core の `ValidationLayer` が見えること、
//! `shader-validation` を有効にした構成で core の指定の型と 2 つの作成の口が見えること、
//! `hot-reload` を有効にした構成で core の差し替えの 3 つの操作と鍵が見えること、
//! `cpu-ops` を有効にした構成で契約の crate の `cpu_ops` の型が見えることも確かめる。
//! 無効側は `src/cfg_gate_doctest.rs` の doctest（`compile_fail`）が受け持つ。
//! spec との対応: TASK-233 の 2/4・3/4・5/7・6/7、TASK-2457、BUILD-11〜13（ポインタ表記）。

#[cfg(feature = "native-blocking-wait")]
#[test]
fn native_blocking_wait_gate_is_visible() {
    use fandhe_silicon_core::execution::{CommandQueue, SubmitToken};
    use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    fn probe(
        ops: &dyn MemoryOps,
        buffer: &BufferHandle,
        queue: &dyn CommandQueue,
        token: SubmitToken,
    ) {
        let _ = ops.download_blocking(buffer, 0, 4);
        let _ = queue.wait_blocking(token, None);
    }
    let _: fn(&dyn MemoryOps, &BufferHandle, &dyn CommandQueue, SubmitToken) = probe;
}

#[cfg(feature = "ext-interop")]
#[test]
fn ext_interop_gate_is_visible() {
    use fandhe_silicon_core::interop::ExternalInterop;
    fn probe(_: &dyn ExternalInterop) {}
    let _: fn(&dyn ExternalInterop) = probe;
}

#[cfg(feature = "api-validation")]
#[test]
fn api_validation_gate_is_visible() {
    use fandhe_silicon_core::device::Device;
    use fandhe_silicon_core::validation_layer::ValidationLayer;
    fn probe(_: &dyn Device) {}
    let _: fn(&dyn Device) = probe;
    let _: fn(Box<dyn Device>) -> ValidationLayer = ValidationLayer::new;
}

#[cfg(feature = "shader-validation")]
#[test]
fn shader_validation_gate_is_visible() {
    use fandhe_silicon_core::error::ContractError;
    use fandhe_silicon_core::execution::{
        BindingLayout, ComputeOps, OperandSpec, PipelineHandle, PipelineInput,
        PipelineShaderValidation,
    };
    fn probe(
        ops: &dyn ComputeOps,
        input: PipelineInput<'_>,
        checked: PipelineInput<'_>,
        layout: &BindingLayout,
        declared: &[OperandSpec<'_>],
    ) -> [Result<PipelineHandle, ContractError>; 2] {
        let enabled = PipelineShaderValidation::Enabled;
        [
            ops.create_pipeline_with_validation(input, layout, enabled),
            ops.create_pipeline_checked_with_validation(checked, layout, declared, enabled),
        ]
    }
    let _ = probe;
}

#[cfg(feature = "hot-reload")]
#[test]
fn hot_reload_gate_is_visible() {
    use fandhe_silicon_core::error::ContractError;
    use fandhe_silicon_core::execution::{ComputeOps, OperandSpec, PipelineHandle, PipelineInput};
    use fandhe_silicon_core::pipeline_replace_key::PIPELINE_REPLACE;
    fn probe(
        ops: &dyn ComputeOps,
        pipeline: &mut PipelineHandle,
        input: PipelineInput<'_>,
        checked: PipelineInput<'_>,
        declared: &[OperandSpec<'_>],
    ) -> ([Result<(), ContractError>; 2], Option<u64>) {
        (
            [
                ops.replace_pipeline(pipeline, input),
                ops.replace_pipeline_checked(pipeline, checked, declared),
            ],
            ops.pending_pipeline_release_count(),
        )
    }
    let _ = probe;
    let _ = PIPELINE_REPLACE;
}

#[cfg(feature = "cpu-ops")]
#[test]
fn cpu_ops_gate_is_visible() {
    use fandhe_silicon_contract::cpu_ops::{
        CpuOps, DefaultCpuOps, ReferenceCpuOps, UnaryElementwiseOp,
    };
    fn probe(_: &dyn CpuOps) {}
    let _: fn(&dyn CpuOps) = probe;
    probe(&DefaultCpuOps);
    probe(&ReferenceCpuOps);
    let _ = UnaryElementwiseOp::Relu;
    let _ = UnaryElementwiseOp::AddScalar(1.0);
}
