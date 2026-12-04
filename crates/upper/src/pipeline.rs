//! 上の層の compute のパイプライン（`lib.rs` から `pub use` される）。
//!
//! 契約の `ComputeOps::create_pipeline_checked`（`fandhe-silicon-core`）で作った印と、dispatch のたびに
//! 契約へ渡す引数を持つ。`pass.rs` の `ComputePassReady::dispatch_workgroups` が読む。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    BindingLayout, ComputeOps, OperandSpec, PipelineHandle, PipelineInput, ThreadgroupMemory,
};

/// compute のパイプライン。持つのは契約の `PipelineHandle` と、作成で受けた dispatch の引数だけ。
///
/// 引数の宣言は借用で持つので、宣言の列はパイプラインより長く生きる。
#[derive(Debug)]
pub struct ComputePipeline<'a> {
    pub(crate) handle: PipelineHandle,
    pub(crate) declared: &'a [OperandSpec<'a>],
    pub(crate) threads_per_threadgroup: [u32; 3],
    pub(crate) threadgroup_memory: Vec<ThreadgroupMemory>,
}

impl<'a> ComputePipeline<'a> {
    /// 契約の `create_pipeline_checked(input, layout, declared)` を 1 回呼ぶ。`Err` は値のまま返す。
    ///
    /// `threads_per_threadgroup`・`threadgroup_memory` は照らさずに持ち、dispatch のたびに契約へ渡す。
    pub fn create_checked(
        compute: &dyn ComputeOps,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        declared: &'a [OperandSpec<'a>],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: Vec<ThreadgroupMemory>,
    ) -> Result<Self, ContractError> {
        let handle = compute.create_pipeline_checked(input, layout, declared)?;
        Ok(Self {
            handle,
            declared,
            threads_per_threadgroup,
            threadgroup_memory,
        })
    }
}
