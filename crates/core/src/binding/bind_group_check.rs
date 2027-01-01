//! 束縛の組の項目を、配置の宣言・バッファの長さ・上限に照らす純粋関数。
//!
//! 状態を持たず、入力を変えない。対応づけ: TASK-2001（ポインタのみ）。

use core::num::NonZeroU64;
use std::collections::{HashMap, HashSet};

use super::{
    BindGroupEntry, BindGroupLayout, BindingDeclaration, BindingResource, BindingType,
    BufferBinding, BufferBindingType,
};
use crate::error::ContractError;
use crate::memory::BufferHandle;

/// storage バッファの束縛の大きさの整列。バイト数。
pub const STORAGE_BINDING_SIZE_ALIGNMENT: u64 = 4;

/// [`validate_bind_group_buffers`] が照らす device の値。欄は全部要る。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BufferBindingLimits {
    /// uniform バッファの `offset` の整列。0 なら 0 の `offset` だけが通る。
    pub min_uniform_buffer_offset_alignment: u64,
    /// storage バッファの `offset` の整列。0 なら 0 の `offset` だけが通る。
    pub min_storage_buffer_offset_alignment: u64,
    /// uniform バッファの束縛の大きさの上限。
    pub max_uniform_buffer_binding_size: u64,
    /// storage バッファの束縛の大きさの上限。
    pub max_storage_buffer_binding_size: u64,
}

/// [`validate_bind_group_buffers`]・[`validate_bind_group_entries`] を通った項目 1 件の範囲。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedBufferBinding {
    /// 束縛の番号。
    pub binding: u32,
    /// 束縛の開始位置（バイト）。
    pub offset: u64,
    /// 束縛する大きさ（バイト）。`BufferBinding::size` が `None` なら、`offset` から末尾まで。
    pub size: NonZeroU64,
}

/// 束縛の組の項目を照らし、項目の順に、解決した範囲を返す。
///
/// `byte_len` は、バッファの実際の長さを返す。項目ごとに 1 回呼び、返した `Err` はそのまま返す。
/// [`BufferHandle::size`] は使わない。バッファの用途・device の識別子・可視性・シェーダーが要る大きさは照らさない。
///
/// 配置がバッファでない宣言か配列の宣言を持つと、どの項目の並びも通らない。
/// バッファでない資源の項目も通らない。
///
/// ```
/// use core::num::NonZeroU64;
/// use fandhe_silicon_core::binding::*;
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
/// let limits = BufferBindingLimits {
///     min_uniform_buffer_offset_alignment: 256,
///     min_storage_buffer_offset_alignment: 32,
///     max_uniform_buffer_binding_size: 65536,
///     max_storage_buffer_binding_size: 1 << 27,
/// };
/// let declarations = [BindingDeclaration::new(
///     3,
///     ShaderStageSet::COMPUTE,
///     BindingType::buffer(BufferBindingType::Storage { read_only: true }),
/// )];
/// let layout = BindGroupLayout::__backend_new(7, &BindGroupLayoutDescriptor::new(&declarations));
/// let buffer = BufferHandle::__backend_new(0, 1, 7, 96, BufferUsage::STORAGE);
/// let check = |offset| {
///     let resource = BindingResource::Buffer(BufferBinding::new(&buffer, offset, None));
///     validate_bind_group_buffers(&layout, &[BindGroupEntry::new(3, resource)], |_| Ok(96), &limits)
/// };
/// assert_eq!(check(32).unwrap()[0].size, NonZeroU64::new(64).unwrap());
/// assert!(matches!(check(96), Err(ContractError::InvalidArgument(_))));
/// ```
///
/// # Errors
///
/// 次のどれかに外れると `ContractError::InvalidArgument`。外れが 2 つ以上あるときに、どれを返すかは約束しない。
///
/// - 配置の宣言と項目の束縛の番号が、どちらも重ならず、1 対 1 に対応する。
/// - 宣言がバッファで、配列でない。
/// - 資源がバッファである。
/// - `offset` と大きさの和があふれず、`byte_len` の返した長さ以下。
/// - 解決した大きさが 0 でない。
/// - `offset` が、宣言の種類の整列の倍数。
/// - 解決した大きさが、宣言の種類の上限以下。storage では [`STORAGE_BINDING_SIZE_ALIGNMENT`] の倍数でもある。
/// - 宣言が大きさの下限を持つなら、解決した大きさが下限以上。
pub fn validate_bind_group_buffers<F>(
    layout: &BindGroupLayout,
    entries: &[BindGroupEntry<'_>],
    byte_len: F,
    limits: &BufferBindingLimits,
) -> Result<Vec<ResolvedBufferBinding>, ContractError>
where
    F: FnMut(&BufferHandle) -> Result<u64, ContractError>,
{
    check_entries(layout, entries, byte_len, Some(limits))
}

/// 束縛の組の項目を、device の上限を受けずに照らし、項目の順に、解決した範囲を返す。
///
/// `byte_len` の扱いは [`validate_bind_group_buffers`] と同じ。
/// `offset` の整列と、大きさの上限は照らさない。
///
/// ```
/// use core::num::NonZeroU64;
/// use fandhe_silicon_core::binding::*;
/// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
/// let declarations = [BindingDeclaration::new(
///     0,
///     ShaderStageSet::COMPUTE,
///     BindingType::buffer(BufferBindingType::Uniform),
/// )];
/// let layout = BindGroupLayout::__backend_new(7, &BindGroupLayoutDescriptor::new(&declarations));
/// let buffer = BufferHandle::__backend_new(0, 1, 7, 96, BufferUsage::UNIFORM);
/// let resource = BindingResource::Buffer(BufferBinding::new(&buffer, 3, None));
/// let entries = [BindGroupEntry::new(0, resource)];
/// let resolved = validate_bind_group_entries(&layout, &entries, |_| Ok(96)).unwrap();
/// assert_eq!(resolved[0].size, NonZeroU64::new(93).unwrap());
/// ```
///
/// # Errors
///
/// 次のどれかに外れると `ContractError::InvalidArgument`。外れが 2 つ以上あるときに、どれを返すかは約束しない。
///
/// - 配置の宣言と項目の束縛の番号が、どちらも重ならず、1 対 1 に対応する。
/// - 宣言がバッファで、配列でない。
/// - 資源がバッファである。
/// - `offset` と大きさの和があふれず、`byte_len` の返した長さ以下。
/// - 解決した大きさが 0 でない。
/// - storage では、解決した大きさが [`STORAGE_BINDING_SIZE_ALIGNMENT`] の倍数。
/// - 宣言が大きさの下限を持つなら、解決した大きさが下限以上。
pub fn validate_bind_group_entries<F>(
    layout: &BindGroupLayout,
    entries: &[BindGroupEntry<'_>],
    byte_len: F,
) -> Result<Vec<ResolvedBufferBinding>, ContractError>
where
    F: FnMut(&BufferHandle) -> Result<u64, ContractError>,
{
    check_entries(layout, entries, byte_len, None)
}

/// 2 つの照らしの本体。`limits` が `None` のとき、整列と上限を照らさない。
fn check_entries<F>(
    layout: &BindGroupLayout,
    entries: &[BindGroupEntry<'_>],
    mut byte_len: F,
    limits: Option<&BufferBindingLimits>,
) -> Result<Vec<ResolvedBufferBinding>, ContractError>
where
    F: FnMut(&BufferHandle) -> Result<u64, ContractError>,
{
    let declarations = match_entries(layout, entries)?;
    entries
        .iter()
        .map(|entry| {
            let BindingResource::Buffer(buffer) = &entry.resource else {
                return Err(refused(entry.binding, "is not given a buffer"));
            };
            let (kind, min_size) = single_buffer_declaration(declarations[&entry.binding])?;
            resolve(
                entry.binding,
                buffer,
                kind,
                min_size,
                byte_len(buffer.buffer)?,
                limits,
            )
        })
        .collect()
}

/// 宣言と項目の束縛の番号が 1 対 1 に対応することを照らし、番号から宣言への対応を返す。
pub(super) fn match_entries<'l>(
    layout: &'l BindGroupLayout,
    entries: &[BindGroupEntry<'_>],
) -> Result<HashMap<u32, &'l BindingDeclaration>, ContractError> {
    let mut declarations = HashMap::new();
    for declaration in layout.entries() {
        if declarations
            .insert(declaration.binding, declaration)
            .is_some()
        {
            return Err(refused(
                declaration.binding,
                "is declared more than once in the layout",
            ));
        }
    }
    let mut seen = HashSet::new();
    for entry in entries {
        if !declarations.contains_key(&entry.binding) {
            return Err(refused(entry.binding, "is not declared in the layout"));
        }
        if !seen.insert(entry.binding) {
            return Err(refused(entry.binding, "is given more than once"));
        }
    }
    if let Some(missing) = layout.entries().iter().find(|d| !seen.contains(&d.binding)) {
        return Err(refused(missing.binding, "has no entry"));
    }
    Ok(declarations)
}

/// 束縛の番号を頭に置いた `InvalidArgument` を作る。
pub(super) fn refused(binding: u32, reason: &str) -> ContractError {
    ContractError::InvalidArgument(format!("binding {binding} {reason}"))
}

/// 配列でないバッファの宣言から、バッファの種類と大きさの下限を取り出す。
fn single_buffer_declaration(
    declaration: &BindingDeclaration,
) -> Result<(&BufferBindingType, Option<NonZeroU64>), ContractError> {
    match &declaration.ty {
        BindingType::Buffer {
            ty,
            min_binding_size,
            ..
        } if declaration.count.is_none() => Ok((ty, *min_binding_size)),
        BindingType::Buffer { .. } => Err(refused(
            declaration.binding,
            "is declared as an array and cannot take a single buffer",
        )),
        _ => Err(refused(declaration.binding, "is not declared as a buffer")),
    }
}

/// 1 件の範囲を解決し、長さ・storage の大きさの倍数・宣言の大きさの下限に照らす。`limits` があれば整列と上限にも照らす。
pub(super) fn resolve(
    binding: u32,
    buffer: &BufferBinding<'_>,
    kind: &BufferBindingType,
    min_size: Option<NonZeroU64>,
    byte_len: u64,
    limits: Option<&BufferBindingLimits>,
) -> Result<ResolvedBufferBinding, ContractError> {
    let offset = buffer.offset;
    let rest = byte_len.checked_sub(offset).ok_or_else(|| {
        refused(
            binding,
            &format!("starts at {offset}, past the buffer length {byte_len}"),
        )
    })?;
    let size = match buffer.size {
        Some(size) => size,
        None => NonZeroU64::new(rest).ok_or_else(|| refused(binding, "has a size of zero"))?,
    };
    if size.get() > rest {
        return Err(refused(
            binding,
            &format!("needs {size} bytes from {offset}, but the buffer length is {byte_len}"),
        ));
    }
    if let Some(limits) = limits {
        check_limits(binding, offset, size, kind, limits)?;
    }
    let size_alignment = match kind {
        BufferBindingType::Uniform => 1,
        BufferBindingType::Storage { .. } => STORAGE_BINDING_SIZE_ALIGNMENT,
    };
    if !size.get().is_multiple_of(size_alignment) {
        return Err(refused(
            binding,
            &format!("has a size {size} that is not a multiple of {size_alignment}"),
        ));
    }
    if let Some(min_size) = min_size.filter(|min_size| size < *min_size) {
        return Err(refused(
            binding,
            &format!("has a size {size} that is smaller than the minimum {min_size}"),
        ));
    }
    Ok(ResolvedBufferBinding {
        binding,
        offset,
        size,
    })
}

/// `offset` の整列と大きさの上限を照らす。
fn check_limits(
    binding: u32,
    offset: u64,
    size: NonZeroU64,
    kind: &BufferBindingType,
    limits: &BufferBindingLimits,
) -> Result<(), ContractError> {
    let (alignment, max_size) = match kind {
        BufferBindingType::Uniform => (
            limits.min_uniform_buffer_offset_alignment,
            limits.max_uniform_buffer_binding_size,
        ),
        BufferBindingType::Storage { .. } => (
            limits.min_storage_buffer_offset_alignment,
            limits.max_storage_buffer_binding_size,
        ),
    };
    if !offset.is_multiple_of(alignment) {
        return Err(refused(
            binding,
            &format!("has an offset {offset} that is not a multiple of {alignment}"),
        ));
    }
    if size.get() > max_size {
        return Err(refused(
            binding,
            &format!("has a size {size} that exceeds the limit {max_size}"),
        ));
    }
    Ok(())
}
