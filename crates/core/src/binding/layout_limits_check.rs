//! 配置の宣言の数と番号を、上限に照らす純粋関数。
//!
//! 状態を持たず、入力を変えない。対応づけ: TASK-2002（ポインタのみ）。

use super::{
    BindGroupLayoutDescriptor, BindingDeclaration, BindingType, BufferBindingType,
    PipelineLayoutDescriptor, visibility_check::STAGES,
};
use crate::error::ContractError;

/// [`validate_bind_group_layout_limits`] と [`validate_pipeline_layout_limits`] が照らす device の値。欄は全部要る。
///
/// 欄の名前は、[`value_key`](crate::value_key) の鍵の `limit:` に続く名前と同じ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BindingLayoutLimits {
    /// パイプラインの配置に並べるグループの数の上限。
    pub max_bind_groups: u64,
    /// 1 つのグループの宣言の数の上限。束縛の番号は、この値より小さくなければならない。
    pub max_bindings_per_bind_group: u64,
    /// 動的なオフセットを持つ uniform バッファの宣言の数の上限。
    pub max_dynamic_uniform_buffers_per_pipeline_layout: u64,
    /// 動的なオフセットを持つ storage バッファの宣言の数の上限。
    pub max_dynamic_storage_buffers_per_pipeline_layout: u64,
    /// 段ごとの、サンプラー以外の配列の要素の数の和の上限。
    pub max_binding_array_elements_per_shader_stage: u64,
    /// 段ごとの、サンプラーの配列の要素の数の和の上限。
    pub max_binding_array_sampler_elements_per_shader_stage: u64,
}

/// 束縛の組の配置の宣言を、上限に照らす。
///
/// 宣言の番号の重なり・能力・可視性は照らさない。
///
/// ```
/// use fandhe_silicon_core::binding::*;
/// use fandhe_silicon_core::error::ContractError;
/// let limits = BindingLayoutLimits {
///     max_bind_groups: 4,
///     max_bindings_per_bind_group: 8,
///     max_dynamic_uniform_buffers_per_pipeline_layout: 1,
///     max_dynamic_storage_buffers_per_pipeline_layout: 0,
///     max_binding_array_elements_per_shader_stage: 0,
///     max_binding_array_sampler_elements_per_shader_stage: 0,
/// };
/// let check = |binding, kind| {
///     let ty = BindingType::buffer_with_dynamic_offset(kind);
///     let declarations = [BindingDeclaration::new(binding, ShaderStageSet::COMPUTE, ty)];
///     validate_bind_group_layout_limits(&BindGroupLayoutDescriptor::new(&declarations), &limits)
/// };
/// assert_eq!(check(7, BufferBindingType::Uniform), Ok(()));
/// assert!(matches!(check(8, BufferBindingType::Uniform), Err(ContractError::InvalidArgument(_))));
/// assert!(check(7, BufferBindingType::Storage { read_only: true }).is_err());
/// ```
///
/// # Errors
///
/// 次のどれかに外れると `ContractError::InvalidArgument`。外れが 2 つ以上あるときに、どれを返すかは約束しない。
///
/// - 宣言の数が `max_bindings_per_bind_group` 以下で、どの束縛の番号もその値より小さい。
/// - 動的なオフセットを持つ宣言が、配列でない。
/// - 動的なオフセットを持つ宣言の数が、uniform・storage のそれぞれで上限以下。
/// - 段ごとに、その段から見える配列の要素の数の和が、サンプラーとそれ以外のそれぞれで上限以下。
pub fn validate_bind_group_layout_limits(
    desc: &BindGroupLayoutDescriptor<'_>,
    limits: &BindingLayoutLimits,
) -> Result<(), ContractError> {
    check_group(desc.entries, limits)?;
    let mut totals = Totals::default();
    totals.add(desc.entries)?;
    totals.check(limits)
}

/// パイプラインの配置に並べる配置の全部を、上限に照らす。
///
/// グループの数は、空きを含む並びの長さ。どのグループも [`validate_bind_group_layout_limits`] と同じ照らしに当て、
/// 動的なオフセットを持つ宣言の数と配列の要素の数は、全部のグループの和で比べる。
/// `immediate_size`・device の識別子・グループどうしの重なりは照らさない。
///
/// ```
/// use fandhe_silicon_core::binding::*;
/// use fandhe_silicon_core::error::ContractError;
/// let limits = BindingLayoutLimits {
///     max_bind_groups: 2,
///     max_bindings_per_bind_group: 8,
///     max_dynamic_uniform_buffers_per_pipeline_layout: 1,
///     max_dynamic_storage_buffers_per_pipeline_layout: 0,
///     max_binding_array_elements_per_shader_stage: 0,
///     max_binding_array_sampler_elements_per_shader_stage: 0,
/// };
/// let ty = BindingType::buffer_with_dynamic_offset(BufferBindingType::Uniform);
/// let declarations = [BindingDeclaration::new(0, ShaderStageSet::COMPUTE, ty)];
/// let layout = BindGroupLayout::__backend_new(7, &BindGroupLayoutDescriptor::new(&declarations));
/// let check = |groups: &[Option<&BindGroupLayout>]| {
///     validate_pipeline_layout_limits(&PipelineLayoutDescriptor::new(groups, 0), &limits)
/// };
/// assert_eq!(check(&[None, Some(&layout)]), Ok(()));
/// assert!(matches!(check(&[None, None, Some(&layout)]), Err(ContractError::InvalidArgument(_))));
/// assert!(check(&[Some(&layout), Some(&layout)]).is_err());
/// ```
///
/// # Errors
///
/// 次のどれかに外れると `ContractError::InvalidArgument`。外れが 2 つ以上あるときに、どれを返すかは約束しない。
///
/// - 並びの長さが `max_bind_groups` 以下。
/// - どのグループも、宣言の数・束縛の番号・配列の条件を満たす。
/// - 全部のグループの和が、動的なオフセットの数と、段ごとの配列の要素の数の上限以下。
pub fn validate_pipeline_layout_limits(
    desc: &PipelineLayoutDescriptor<'_>,
    limits: &BindingLayoutLimits,
) -> Result<(), ContractError> {
    let groups = desc.bind_group_layouts;
    at_most("bind groups", to_u64(groups.len())?, limits.max_bind_groups)?;
    let mut totals = Totals::default();
    for layout in groups.iter().copied().flatten() {
        check_group(layout.entries(), limits)?;
        totals.add(layout.entries())?;
    }
    totals.check(limits)
}

/// 1 つのグループの宣言の数・束縛の番号と、動的なオフセットを持つ配列が無いことを見る。
fn check_group(
    entries: &[BindingDeclaration],
    limits: &BindingLayoutLimits,
) -> Result<(), ContractError> {
    let max = limits.max_bindings_per_bind_group;
    at_most("bindings in a bind group", to_u64(entries.len())?, max)?;
    for entry in entries {
        if u64::from(entry.binding) >= max {
            return Err(ContractError::InvalidArgument(format!(
                "binding {} is not below the limit {max}",
                entry.binding
            )));
        }
        if entry.count.is_some() && dynamic_kind(entry).is_some() {
            return Err(ContractError::InvalidArgument(format!(
                "binding {} is an array and cannot have a dynamic offset",
                entry.binding
            )));
        }
    }
    Ok(())
}

/// 動的なオフセットを持つバッファの宣言なら、バッファの種類を返す。
pub(super) fn dynamic_kind(entry: &BindingDeclaration) -> Option<&BufferBindingType> {
    match &entry.ty {
        BindingType::Buffer {
            ty,
            has_dynamic_offset: true,
            ..
        } => Some(ty),
        _ => None,
    }
}

/// 上限と比べる数の和。
#[derive(Default)]
struct Totals {
    dynamic_uniform: u64,
    dynamic_storage: u64,
    /// 段ごとの（サンプラー以外の配列の要素の数, サンプラーの配列の要素の数）。並びは `STAGES`。
    arrays: [(u64, u64); STAGES.len()],
}

impl Totals {
    /// 宣言の並びの数を足す。
    fn add(&mut self, entries: &[BindingDeclaration]) -> Result<(), ContractError> {
        for entry in entries {
            match dynamic_kind(entry) {
                Some(BufferBindingType::Uniform) => add(&mut self.dynamic_uniform, 1)?,
                Some(BufferBindingType::Storage { .. }) => add(&mut self.dynamic_storage, 1)?,
                None => {}
            }
            let Some(count) = entry.count else { continue };
            for ((stage, _), (others, samplers)) in STAGES.iter().zip(&mut self.arrays) {
                if entry.visibility.contains(*stage) {
                    let sum = match entry.ty {
                        BindingType::Sampler { .. } => samplers,
                        _ => others,
                    };
                    add(sum, u64::from(count.get()))?;
                }
            }
        }
        Ok(())
    }

    /// 和を上限と比べる。
    fn check(&self, limits: &BindingLayoutLimits) -> Result<(), ContractError> {
        at_most(
            "uniform buffers with a dynamic offset",
            self.dynamic_uniform,
            limits.max_dynamic_uniform_buffers_per_pipeline_layout,
        )?;
        at_most(
            "storage buffers with a dynamic offset",
            self.dynamic_storage,
            limits.max_dynamic_storage_buffers_per_pipeline_layout,
        )?;
        for ((_, stage), (others, samplers)) in STAGES.iter().zip(&self.arrays) {
            at_most(
                &format!("binding array elements in {stage}"),
                *others,
                limits.max_binding_array_elements_per_shader_stage,
            )?;
            at_most(
                &format!("binding array samplers in {stage}"),
                *samplers,
                limits.max_binding_array_sampler_elements_per_shader_stage,
            )?;
        }
        Ok(())
    }
}

/// 桁あふれを検査して足す。
fn add(sum: &mut u64, value: u64) -> Result<(), ContractError> {
    *sum = sum
        .checked_add(value)
        .ok_or_else(|| ContractError::InvalidArgument("the binding count overflows".into()))?;
    Ok(())
}

/// 並びの長さを `u64` にする。
fn to_u64(len: usize) -> Result<u64, ContractError> {
    u64::try_from(len)
        .map_err(|_| ContractError::InvalidArgument("the binding count overflows".into()))
}

/// 数が上限以下であることを見る。
fn at_most(what: &str, value: u64, max: u64) -> Result<(), ContractError> {
    if value > max {
        return Err(ContractError::InvalidArgument(format!(
            "{value} {what} exceed the limit {max}"
        )));
    }
    Ok(())
}
