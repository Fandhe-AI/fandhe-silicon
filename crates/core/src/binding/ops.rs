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
/// 返す値は純粋なデータ。組の寿命は記述子の `'a` なので、配置・資源・項目の並び・名前より長くは使えない。
///
/// 組が生きている間は、借りたバッファを `MemoryOps::free` に渡せない。device のロストは組を作った後にも起きるので、
/// 組を使う側は使う時点で照らし直す。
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
/// 名前と項目の並びが組より長く生きる書き方は通る。
///
/// ```
/// use fandhe_silicon_core::binding::*;
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
/// fn f(ops: &dyn BindingOps) -> Result<(), ContractError> {
///     let layout = ops.create_bind_group_layout(&BindGroupLayoutDescriptor::new(&[]))?;
///     let h = BufferHandle::__backend_new(0, 1, 7, 64, BufferUsage::STORAGE);
///     let name = String::from("group");
///     let entries = [BindGroupEntry::new(0, BindingResource::Buffer(BufferBinding::new(&h, 0, None)))];
///     let group;
///     {
///         let mut desc = BindGroupDescriptor::new(&layout, &entries);
///         desc.label = Some(&name);
///         group = ops.create_bind_group(&desc)?;
///     }
///     let _ = group.entries();
///     Ok(())
/// }
/// ```
///
/// 作った組は、名前より長く生きられない。
///
/// ```compile_fail,E0597
/// use fandhe_silicon_core::binding::*;
/// use fandhe_silicon_core::error::ContractError;
/// fn f(ops: &dyn BindingOps) -> Result<(), ContractError> {
///     let layout = ops.create_bind_group_layout(&BindGroupLayoutDescriptor::new(&[]))?;
///     let group;
///     {
///         let name = String::from("group");
///         let mut desc = BindGroupDescriptor::new(&layout, &[]);
///         desc.label = Some(&name);
///         group = ops.create_bind_group(&desc)?;
///     }
///     let _ = group.entries();
///     Ok(())
/// }
/// ```
///
/// 作った組は、項目の並びより長く生きられない。
///
/// ```compile_fail,E0597
/// use fandhe_silicon_core::binding::*;
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
/// fn f(ops: &dyn BindingOps) -> Result<(), ContractError> {
///     let layout = ops.create_bind_group_layout(&BindGroupLayoutDescriptor::new(&[]))?;
///     let h = BufferHandle::__backend_new(0, 1, 7, 64, BufferUsage::STORAGE);
///     let group;
///     {
///         let entries = [BindGroupEntry::new(0, BindingResource::Buffer(BufferBinding::new(&h, 0, None)))];
///         group = ops.create_bind_group(&BindGroupDescriptor::new(&layout, &entries))?;
///     }
///     let _ = group.entries();
///     Ok(())
/// }
/// ```
///
/// 組が借りたバッファは、組が生きている間は解放へ渡せない。
///
/// ```compile_fail,E0505
/// use fandhe_silicon_core::binding::*;
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
/// fn f(ops: &dyn BindingOps, memory: &dyn MemoryOps, h: BufferHandle) -> Result<(), ContractError> {
///     let layout = ops.create_bind_group_layout(&BindGroupLayoutDescriptor::new(&[]))?;
///     let entries = [BindGroupEntry::new(0, BindingResource::Buffer(BufferBinding::new(&h, 0, None)))];
///     let group = ops.create_bind_group(&BindGroupDescriptor::new(&layout, &entries))?;
///     memory.free(h);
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
