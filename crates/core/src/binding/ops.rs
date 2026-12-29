//! 束縛の組と 2 つの配置を作る操作の集まりの trait `BindingOps`。
//!
//! `binding` モジュールから再公開される。`Device::bindings` が返す口の型で、記述子を参照で受けて値を返す
//! （TASK-152 のポインタ）。

use super::{
    BindGroup, BindGroupDescriptor, BindGroupLayout, BindGroupLayoutDescriptor, PipelineLayout,
    PipelineLayoutDescriptor,
};
use crate::error::ContractError;

/// device から届く、束縛の組・束縛の組の配置・パイプラインの配置を作る操作の集まり。
///
/// 返す値は純粋なデータ。組は配置と資源を借りるので、借りた物より長くは使えない。
///
/// ```
/// use fandhe_silicon_core::binding::*;
/// use fandhe_silicon_core::error::ContractError;
/// struct T;
/// impl BindingOps for T {
///     fn create_bind_group_layout(
///         &self,
///         desc: &BindGroupLayoutDescriptor<'_>,
///     ) -> Result<BindGroupLayout, ContractError> {
///         Ok(BindGroupLayout::__backend_new(7, desc))
///     }
///     fn create_pipeline_layout(
///         &self,
///         desc: &PipelineLayoutDescriptor<'_>,
///     ) -> Result<PipelineLayout, ContractError> {
///         Ok(PipelineLayout::__backend_new(7, desc))
///     }
///     fn create_bind_group<'a>(
///         &self,
///         desc: &BindGroupDescriptor<'a>,
///     ) -> Result<BindGroup<'a>, ContractError> {
///         Ok(BindGroup::__backend_new(7, desc.layout, desc.entries))
///     }
/// }
/// let ops: &dyn BindingOps = &T;
/// let layout = ops.create_bind_group_layout(&BindGroupLayoutDescriptor::new(&[]))?;
/// let group = ops.create_bind_group(&BindGroupDescriptor::new(&layout, &[]))?;
/// assert!(group.entries().is_empty());
/// # Ok::<(), ContractError>(())
/// ```
///
/// 作った組は、配置より長く生きられない。
///
/// ```compile_fail,E0597
/// use fandhe_silicon_core::binding::*;
/// use fandhe_silicon_core::error::ContractError;
/// fn f(ops: &dyn BindingOps) -> Result<(), ContractError> {
///     let group;
///     {
///         let layout = ops.create_bind_group_layout(&BindGroupLayoutDescriptor::new(&[]))?;
///         group = ops.create_bind_group(&BindGroupDescriptor::new(&layout, &[]))?;
///     }
///     let _ = group.entries();
///     Ok(())
/// }
/// ```
///
/// method を持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// use fandhe_silicon_core::binding::BindingOps;
/// struct T;
/// impl BindingOps for T {}
/// ```
pub trait BindingOps {
    /// 宣言の並びと旗から、束縛の組の配置を作る。
    fn create_bind_group_layout(
        &self,
        desc: &BindGroupLayoutDescriptor<'_>,
    ) -> Result<BindGroupLayout, ContractError>;

    /// グループ番号ごとの束縛の組の配置から、パイプラインの配置を作る。
    fn create_pipeline_layout(
        &self,
        desc: &PipelineLayoutDescriptor<'_>,
    ) -> Result<PipelineLayout, ContractError>;

    /// 配置と項目の並びから、束縛の組を作る。
    fn create_bind_group<'a>(
        &self,
        desc: &BindGroupDescriptor<'a>,
    ) -> Result<BindGroup<'a>, ContractError>;
}
