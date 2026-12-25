//! 束縛の組に渡す動的なオフセットを、配置・整列・バッファの長さに照らす純粋関数。
//!
//! 状態を持たず、入力を変えない。対応づけ: TASK-2002（ポインタのみ）。

use std::collections::{BTreeMap, HashMap};

use super::layout_limits_check::dynamic_kind;
use super::{BindGroupLayout, BufferBindingLimits, BufferBindingType, ResolvedBufferBinding};
use crate::error::ContractError;

/// 動的なオフセットを照らし、足した後の範囲を、`bindings` と同じ順に返す。
///
/// `offsets` は、配置の中で動的なオフセットを持つ宣言の、束縛の番号の昇順に並べる。
/// `bindings` は [`validate_bind_group_buffers`](super::validate_bind_group_buffers) が返した範囲。
/// 動的なオフセットを持たない範囲は、照らさずにそのまま返す。大きさはどれも変えない。
///
/// `byte_len` は、束縛の番号のバッファの実際の長さを返す。動的なオフセットを持つ宣言ごとに 1 回呼び、
/// 返した `Err` はそのまま返す。
///
/// ```
/// use core::num::NonZeroU64;
/// use fandhe_silicon_core::binding::*;
/// use fandhe_silicon_core::error::ContractError;
/// let limits = BufferBindingLimits {
///     min_uniform_buffer_offset_alignment: 256,
///     min_storage_buffer_offset_alignment: 32,
///     max_uniform_buffer_binding_size: 65536,
///     max_storage_buffer_binding_size: 1 << 27,
/// };
/// let ty = BindingType::buffer_with_dynamic_offset(BufferBindingType::Uniform);
/// let declarations = [BindingDeclaration::new(3, ShaderStageSet::COMPUTE, ty)];
/// let layout = BindGroupLayout::__backend_new(7, &BindGroupLayoutDescriptor::new(&declarations));
/// let size = NonZeroU64::new(64).unwrap();
/// let bindings = [ResolvedBufferBinding { binding: 3, offset: 256, size }];
/// let check = |offsets: &[u32]| {
///     validate_dynamic_offsets(&layout, &bindings, offsets, |_| Ok(576), &limits)
/// };
/// assert_eq!(check(&[256]).unwrap()[0].offset, 512);
/// assert!(matches!(check(&[512]), Err(ContractError::InvalidArgument(_))));
/// assert!(check(&[]).is_err());
/// ```
///
/// # Errors
///
/// 次のどれかに外れると `ContractError::InvalidArgument`。外れが 2 つ以上あるときに、どれを返すかは約束しない。
///
/// - `offsets` の数が、配置の中で動的なオフセットを持つ宣言の数と等しい。
/// - 配置の宣言と `bindings` の束縛の番号が、どちらも重ならない。動的なオフセットを持つ宣言は、配列でなく、`bindings` に範囲がある。
/// - 値が、宣言の種類の整列の倍数。整列が 0 なら 0 だけが通る。
/// - 範囲の開始位置・値・大きさの和があふれず、`byte_len` の返した長さ以下。
pub fn validate_dynamic_offsets<F>(
    layout: &BindGroupLayout,
    bindings: &[ResolvedBufferBinding],
    offsets: &[u32],
    mut byte_len: F,
    limits: &BufferBindingLimits,
) -> Result<Vec<ResolvedBufferBinding>, ContractError>
where
    F: FnMut(u32) -> Result<u64, ContractError>,
{
    // 番号の昇順に並べた、動的なオフセットを持つ宣言の種類。
    let mut declared = BTreeMap::new();
    for entry in layout.entries() {
        if declared
            .insert(entry.binding, dynamic_kind(entry))
            .is_some()
        {
            return Err(refused(
                entry.binding,
                "is declared more than once in the layout",
            ));
        }
        if entry.count.is_some() && dynamic_kind(entry).is_some() {
            return Err(refused(
                entry.binding,
                "is an array and cannot have a dynamic offset",
            ));
        }
    }
    let dynamic: Vec<(u32, &BufferBindingType)> = declared
        .into_iter()
        .filter_map(|(binding, kind)| kind.map(|kind| (binding, kind)))
        .collect();
    if dynamic.len() != offsets.len() {
        return Err(ContractError::InvalidArgument(format!(
            "the bind group takes {} dynamic offsets, but {} are given",
            dynamic.len(),
            offsets.len()
        )));
    }
    let mut positions = HashMap::new();
    for (position, resolved) in bindings.iter().enumerate() {
        if positions.insert(resolved.binding, position).is_some() {
            return Err(refused(resolved.binding, "is given more than once"));
        }
    }
    let mut moved = bindings.to_vec();
    for ((binding, kind), &value) in dynamic.into_iter().zip(offsets) {
        let position = *positions
            .get(&binding)
            .ok_or_else(|| refused(binding, "has a dynamic offset but no range"))?;
        let alignment = match kind {
            BufferBindingType::Uniform => limits.min_uniform_buffer_offset_alignment,
            BufferBindingType::Storage { .. } => limits.min_storage_buffer_offset_alignment,
        };
        let value = u64::from(value);
        if !value.is_multiple_of(alignment) {
            return Err(refused(
                binding,
                &format!("has a dynamic offset {value} that is not a multiple of {alignment}"),
            ));
        }
        let range = &mut moved[position];
        let len = byte_len(binding)?;
        let offset = range.offset.checked_add(value);
        let end = offset.and_then(|start| start.checked_add(range.size.get()));
        match (offset, end) {
            (Some(offset), Some(end)) if end <= len => range.offset = offset,
            _ => {
                return Err(refused(
                    binding,
                    &format!(
                        "needs {} bytes from {} plus the dynamic offset {value}, but the buffer length is {len}",
                        range.size, range.offset
                    ),
                ));
            }
        }
    }
    Ok(moved)
}

/// 束縛の番号を頭に置いた `InvalidArgument` を作る。
fn refused(binding: u32, reason: &str) -> ContractError {
    ContractError::InvalidArgument(format!("binding {binding} {reason}"))
}
