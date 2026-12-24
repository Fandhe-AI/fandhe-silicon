//! 投入をしない dispatch（dry run）の入口。
//!
//! 通常の経路の操作を呼ぶだけで、背後実装の操作は足さない。対応づけ: TASK-2040（ポインタのみ）。

use super::{
    Binding, BindingLayout, ConstantBinding, OperandSpec, PipelineHandle, PipelineInput,
    ThreadgroupMemory,
};
use crate::device::Device;
use crate::error::ContractError;

/// [`dry_run_dispatch`] が返す値。
///
/// 束縛・定数・成果物の借用は持たない。
#[derive(Debug)]
#[non_exhaustive]
pub struct DryRunReport {
    /// 作ったパイプライン。通常の dispatch にそのまま渡せる。
    pub pipeline: PipelineHandle,
}

/// パイプラインを作り、dispatch を捨てる記録先に記録して、投入せずに返す。
///
/// 次の順に呼ぶ。`submit` は呼ばない。記録先は、成功でも失敗でも破棄する。
///
/// 1. `ComputeOps::create_pipeline_checked`
/// 2. `CommandQueue::create_encoder`
/// 3. `CommandQueue::dispatch_checked`
///
/// # Errors
///
/// - `device.compute()` が `None` なら `ContractError::Unsupported`（`op` は `dry_run_dispatch`）。ほかの操作は呼ばない。
/// - 1 か 3 の失敗は、その値のまま返す。3 が失敗したら、作ったパイプラインは返さない。
///
/// ```
/// use fandhe_silicon_core::device::Device;
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::execution::{
///     Binding, BindingLayout, OperandSpec, PipelineHandle, PipelineInput, dry_run_dispatch,
/// };
/// fn warm(
///     device: &dyn Device,
///     input: PipelineInput<'_>,
///     declared: &[OperandSpec<'_>],
///     bindings: &[Binding<'_>],
/// ) -> Result<PipelineHandle, ContractError> {
///     let layout = BindingLayout::new(declared.iter().map(|d| d.slot).collect());
///     dry_run_dispatch(device, input, &layout, declared, bindings, &[], [1; 3], [1; 3], &[])
///         .map(|report| report.pipeline)
/// }
/// ```
#[allow(clippy::too_many_arguments)]
pub fn dry_run_dispatch(
    device: &dyn Device,
    input: PipelineInput<'_>,
    layout: &BindingLayout,
    declared: &[OperandSpec<'_>],
    bindings: &[Binding<'_>],
    consts: &[ConstantBinding<'_>],
    dispatch_dims: [u32; 3],
    threads_per_threadgroup: [u32; 3],
    threadgroup_memory: &[ThreadgroupMemory],
) -> Result<DryRunReport, ContractError> {
    let compute = device.compute().ok_or_else(|| ContractError::Unsupported {
        op: "dry_run_dispatch",
        backend: device.backend(),
    })?;
    let pipeline = compute.create_pipeline_checked(input, layout, declared)?;
    let queue = device.queue();
    let mut encoder = queue.create_encoder();
    queue.dispatch_checked(
        &mut encoder,
        &pipeline,
        bindings,
        consts,
        declared,
        dispatch_dims,
        threads_per_threadgroup,
        threadgroup_memory,
    )?;
    Ok(DryRunReport { pipeline })
}
