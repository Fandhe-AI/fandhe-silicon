//! 束縛の番号の重なり・immediate データの大きさ・束縛の組の配置の互換を照らす純粋関数。
//!
//! 状態を持たず、入力を変えない。対応づけ: TASK-2003（ポインタのみ）。

use std::collections::HashSet;

use super::{BindGroupLayout, BindingDeclaration, PipelineLayout};
use crate::error::ContractError;

/// 1 つのグループの宣言に、同じ束縛の番号が 2 つ以上ないことを照らす。
///
/// 番号の上限・種類・可視性・能力は照らさない。別のグループの宣言とは比べない。
///
/// ```
/// use fandhe_silicon_core::binding::*;
/// use fandhe_silicon_core::error::ContractError;
/// let ty = BindingType::buffer(BufferBindingType::Uniform);
/// let declare = |n| BindingDeclaration::new(n, ShaderStageSet::COMPUTE, ty.clone());
/// assert_eq!(validate_bind_group_layout_bindings(&[declare(1), declare(0)]), Ok(()));
/// let result = validate_bind_group_layout_bindings(&[declare(1), declare(1)]);
/// assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
/// ```
///
/// # Errors
///
/// 同じ番号が 2 度現れると `ContractError::InvalidArgument`。
pub fn validate_bind_group_layout_bindings(
    entries: &[BindingDeclaration],
) -> Result<(), ContractError> {
    let mut seen = HashSet::new();
    for entry in entries {
        if !seen.insert(entry.binding) {
            return Err(ContractError::InvalidArgument(format!(
                "binding {} is declared more than once in the layout",
                entry.binding
            )));
        }
    }
    Ok(())
}

/// immediate データの大きさ（バイト）を、4 の倍数であることと上限に照らす。
///
/// 上限は呼び手が渡し、能力は問い合わせない。上限の鍵は
/// [`value_key::LIMIT_MAX_IMMEDIATE_SIZE`](crate::value_key::LIMIT_MAX_IMMEDIATE_SIZE)。
/// 上限が分からない呼び手は 0 を渡す（0 の大きさだけが通る）。
///
/// ```
/// use fandhe_silicon_core::binding::validate_immediate_size;
/// use fandhe_silicon_core::error::ContractError;
/// assert_eq!(validate_immediate_size(64, 64), Ok(()));
/// assert_eq!(validate_immediate_size(0, 0), Ok(()));
/// let result = validate_immediate_size(68, 64);
/// assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
/// ```
///
/// # Errors
///
/// 次のどれかに外れると `ContractError::InvalidArgument`。両方に外れるときに、どちらを返すかは約束しない。
///
/// - `immediate_size` が 4 の倍数。
/// - `immediate_size` が `max_immediate_size` 以下。
pub fn validate_immediate_size(
    immediate_size: u32,
    max_immediate_size: u64,
) -> Result<(), ContractError> {
    if !immediate_size.is_multiple_of(4) {
        return Err(ContractError::InvalidArgument(format!(
            "immediate_size {immediate_size} is not a multiple of 4"
        )));
    }
    if u64::from(immediate_size) > max_immediate_size {
        return Err(ContractError::InvalidArgument(format!(
            "immediate_size {immediate_size} exceeds the limit {max_immediate_size}"
        )));
    }
    Ok(())
}

/// パイプラインの配置が使う全部のグループで、設定した束縛の組の配置が互換であることを照らす。
///
/// `bound` の添字はグループ番号。互換は [`BindGroupLayout`] の `==`（宣言の並びの順・旗・device の識別子を含む）。
/// `layout` が空きのグループ・`bound` の余り・`immediate_size`・`layout` の device の識別子は照らさない。
///
/// ```
/// use fandhe_silicon_core::binding::*;
/// use fandhe_silicon_core::error::ContractError;
/// let group = BindGroupLayout::__backend_new(7, &BindGroupLayoutDescriptor::new(&[]));
/// let groups = [None, Some(&group)];
/// let layout = PipelineLayout::__backend_new(7, &PipelineLayoutDescriptor::new(&groups, 0));
/// assert_eq!(validate_bind_group_compatibility(&layout, &[None, Some(&group)]), Ok(()));
/// let result = validate_bind_group_compatibility(&layout, &[Some(&group)]);
/// assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
/// ```
///
/// # Errors
///
/// 使うグループのどれかで、`bound` が短い・`None`・配置が等しくないと `ContractError::InvalidArgument`。
/// 文言には、外れたグループの番号が全部入る。
pub fn validate_bind_group_compatibility(
    layout: &PipelineLayout,
    bound: &[Option<&BindGroupLayout>],
) -> Result<(), ContractError> {
    let mismatched: Vec<usize> = layout
        .bind_group_layouts()
        .iter()
        .enumerate()
        .filter_map(|(group, expected)| {
            let expected = expected.as_ref()?;
            (bound.get(group).copied().flatten() != Some(expected)).then_some(group)
        })
        .collect();
    if !mismatched.is_empty() {
        return Err(ContractError::InvalidArgument(format!(
            "bind groups {mismatched:?} are missing or do not match the pipeline layout"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binding::{
        BindGroupLayoutDescriptor, BindGroupLayoutFlags, BindingType, BufferBindingType,
        PipelineLayoutDescriptor, ShaderStageSet,
    };

    fn declare(binding: u32) -> BindingDeclaration {
        let ty = BindingType::buffer(BufferBindingType::Uniform);
        BindingDeclaration::new(binding, ShaderStageSet::COMPUTE, ty)
    }

    fn group(device: u64, entries: &[BindingDeclaration]) -> BindGroupLayout {
        BindGroupLayout::__backend_new(device, &BindGroupLayoutDescriptor::new(entries))
    }

    fn pipeline(groups: &[Option<&BindGroupLayout>], immediate_size: u32) -> PipelineLayout {
        let desc = PipelineLayoutDescriptor::new(groups, immediate_size);
        PipelineLayout::__backend_new(7, &desc)
    }

    fn message(result: Result<(), ContractError>) -> String {
        match result {
            Err(ContractError::InvalidArgument(message)) => message,
            other => panic!("expected InvalidArgument, got {other:?}"),
        }
    }

    #[test]
    fn distinct_binding_numbers_pass() {
        assert_eq!(validate_bind_group_layout_bindings(&[]), Ok(()));
        let entries = [declare(3), declare(0), declare(u32::MAX)];
        assert_eq!(validate_bind_group_layout_bindings(&entries), Ok(()));
        // 別の配置の同じ番号は比べない。
        assert_eq!(validate_bind_group_layout_bindings(&[declare(0)]), Ok(()));
        assert_eq!(validate_bind_group_layout_bindings(&[declare(0)]), Ok(()));
    }

    #[test]
    fn repeated_binding_numbers_are_refused() {
        let other = BindingDeclaration::new(
            0,
            ShaderStageSet::VERTEX,
            BindingType::buffer(BufferBindingType::Storage { read_only: true }),
        );
        for entries in [
            vec![declare(0), declare(0)],
            vec![declare(0), declare(1), declare(0)],
            vec![declare(0), other],
        ] {
            let message = message(validate_bind_group_layout_bindings(&entries));
            assert_eq!(
                message,
                "binding 0 is declared more than once in the layout"
            );
        }
    }

    #[test]
    fn immediate_sizes_within_the_limit_pass() {
        for (size, max) in [(0, 64), (4, 64), (64, 64), (0, 0), (64, u64::MAX)] {
            assert_eq!(validate_immediate_size(size, max), Ok(()), "{size} {max}");
        }
    }

    #[test]
    fn immediate_sizes_outside_the_conditions_are_refused() {
        for (size, max, expected) in [
            (68, 64, "immediate_size 68 exceeds the limit 64"),
            (6, 64, "immediate_size 6 is not a multiple of 4"),
            (4, 0, "immediate_size 4 exceeds the limit 0"),
        ] {
            assert_eq!(message(validate_immediate_size(size, max)), expected);
        }
        // 両方の条件に外れる入力は、拒否だけを確かめる。
        for (size, max) in [(u32::MAX, 64), (2, 0)] {
            message(validate_immediate_size(size, max));
        }
    }

    #[test]
    fn matching_bind_groups_pass() {
        let first = group(7, &[declare(0)]);
        let second = group(7, &[declare(1)]);
        let layout = pipeline(&[Some(&first), None, Some(&second)], 0);
        let bound = [Some(&first), None, Some(&second)];
        assert_eq!(validate_bind_group_compatibility(&layout, &bound), Ok(()));
        // 空きのグループに設定した組と、余りは見ない。
        let bound = [Some(&first), Some(&second), Some(&second), Some(&first)];
        assert_eq!(validate_bind_group_compatibility(&layout, &bound), Ok(()));
        let empty = pipeline(&[], 0);
        assert_eq!(validate_bind_group_compatibility(&empty, &[]), Ok(()));
    }

    #[test]
    fn immediate_size_does_not_affect_compatibility() {
        let first = group(7, &[declare(0)]);
        for immediate_size in [0, 16] {
            let layout = pipeline(&[Some(&first)], immediate_size);
            assert_eq!(
                validate_bind_group_compatibility(&layout, &[Some(&first)]),
                Ok(())
            );
        }
    }

    #[test]
    fn pipeline_layout_device_does_not_affect_compatibility() {
        // `pipeline` の device は 7。組の側だけ 8 でそろえる。
        let first = group(8, &[declare(0)]);
        let layout = pipeline(&[Some(&first)], 0);
        assert_eq!(
            validate_bind_group_compatibility(&layout, &[Some(&first)]),
            Ok(())
        );
    }

    #[test]
    fn missing_or_different_bind_groups_are_refused() {
        let expected = group(7, &[declare(0), declare(1)]);
        let layout = pipeline(&[Some(&expected)], 0);
        let one_field = group(7, &[declare(0), declare(2)]);
        let reordered = group(7, &[declare(1), declare(0)]);
        let other_device = group(8, &[declare(0), declare(1)]);
        let flagged = BindGroupLayout::__backend_new(
            7,
            &BindGroupLayoutDescriptor::new(&[declare(0), declare(1)])
                .with_flags(BindGroupLayoutFlags::NON_UNIFORM_INDEXING),
        );
        let cases: [&[Option<&BindGroupLayout>]; 6] = [
            &[],
            &[None],
            &[Some(&one_field)],
            &[Some(&reordered)],
            &[Some(&other_device)],
            &[Some(&flagged)],
        ];
        for bound in cases {
            let message = message(validate_bind_group_compatibility(&layout, bound));
            assert_eq!(
                message,
                "bind groups [0] are missing or do not match the pipeline layout"
            );
        }
    }

    #[test]
    fn every_mismatched_group_is_reported() {
        let first = group(7, &[declare(0)]);
        let second = group(7, &[declare(1)]);
        let layout = pipeline(&[Some(&first), Some(&first), Some(&second)], 0);
        let bound = [None, Some(&first), Some(&first)];
        assert_eq!(
            message(validate_bind_group_compatibility(&layout, &bound)),
            "bind groups [0, 2] are missing or do not match the pipeline layout"
        );
        let bound = [Some(&first), Some(&first), Some(&first)];
        assert_eq!(
            message(validate_bind_group_compatibility(&layout, &bound)),
            "bind groups [2] are missing or do not match the pipeline layout"
        );
    }
}
