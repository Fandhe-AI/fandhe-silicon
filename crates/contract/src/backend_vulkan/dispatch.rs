//! `dispatch_ex` の引数を記録の時点に照らす関数と、記録の型と、記録から束縛の書き込みを計画する関数。device に触らない。
//!
//! spec との対応: TASK-791（ポインタ表記）。

use std::collections::BTreeSet;

use ash::vk;
use fandhe_silicon_core::error::ContractError;

use super::RecordedBuffer;
use super::compute::RunKey;

/// 1 つの dispatch に渡せる定数の合計のバイト数の上限。
const MAX_CONSTANT_BYTES: usize = 128;
/// 定数 1 件の長さが守る倍数。
const CONSTANT_ALIGN: usize = 4;

/// slot の昇順に連結した定数。`len` より後ろは 0。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DispatchConstants {
    pub(super) bytes: [u8; MAX_CONSTANT_BYTES],
    pub(super) len: usize,
}

/// 照らしを通った dispatch 1 件。`buffers` は `(slot, バッファ, offset)` で slot の昇順。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DispatchRecord {
    /// 走らせる中身の鍵。パイプラインの識別子から引き直さない。
    pub(super) pipeline: RunKey,
    pub(super) buffers: Vec<(u32, RecordedBuffer, u64)>,
    pub(super) constants: DispatchConstants,
    pub(super) dims: [u32; 3],
    /// `(slot, 記述子の長さ)`。`offset` から末尾までより短く書く束縛だけが持つ（`dispatch_ex` が `check_kernel_facts` の返りを入れる）。
    pub(super) narrowed: Vec<(u32, u64)>,
}

/// 投入の時に dispatch 1 件が使うパイプライン・pipeline layout・記述子セット。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DispatchTarget {
    pub(super) pipeline: vk::Pipeline,
    pub(super) layout: vk::PipelineLayout,
    pub(super) set: vk::DescriptorSet,
}

/// 記述子セットの 1 つの番号へ書く内容。`range` は `offset` より後ろの残りの長さか、それより短い長さ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct BindingWrite<B> {
    pub(super) slot: u32,
    pub(super) buffer: B,
    pub(super) offset: u64,
    pub(super) range: u64,
}

/// 記録の束縛を、記録の並び（slot の昇順）のまま書き込みの列にする。
///
/// `lookup` は識別子から（バッファ, 長さ）を引く。引けないか、`offset` が長さ以上なら `InvalidArgument`。
/// `record.narrowed` に番号があれば、その長さを `range` にする。0 か、残りより長ければ `InvalidArgument`。
pub(super) fn binding_writes<B>(
    record: &DispatchRecord,
    lookup: impl Fn(u64) -> Option<(B, u64)>,
) -> Result<Vec<BindingWrite<B>>, ContractError> {
    record
        .buffers
        .iter()
        .map(|&(slot, recorded, offset)| {
            let (buffer, len) = lookup(recorded.buffer_id)
                .ok_or_else(|| ContractError::InvalidArgument("unknown buffer handle".into()))?;
            let range = len
                .checked_sub(offset)
                .filter(|range| *range > 0)
                .ok_or_else(|| {
                    invalid(format_args!(
                        "binding slot {slot} offset is not less than the buffer length"
                    ))
                })?;
            let range = match record.narrowed.iter().find(|(narrow, _)| *narrow == slot) {
                Some(&(_, narrow)) if narrow > 0 && narrow <= range => narrow,
                Some(_) => {
                    return Err(invalid(format_args!(
                        "binding slot {slot} is shorter than the checked length"
                    )));
                }
                None => range,
            };
            Ok(BindingWrite {
                slot,
                buffer,
                offset,
                range,
            })
        })
        .collect()
}

/// 束縛 1 件の引数。`buffer_len` は確保の長さ。
#[derive(Debug, Clone, Copy)]
pub(super) struct DispatchBufferArg {
    pub(super) slot: u32,
    pub(super) buffer: RecordedBuffer,
    pub(super) offset: u64,
    pub(super) buffer_len: u64,
}

/// 書き込む場所を決める番号の軸。`Unchecked` のほかは、記録の時点の照らし（`check_write_axes`）を求める。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WriteAxes {
    Unchecked,
    /// 呼び出しの x の番号だけで決まる。
    X,
    /// 呼び出しの x と y の番号で決まる。
    #[cfg(test)]
    XAndY,
}

/// 束縛の番号・定数の列・`dispatch_dims` から、カーネルがその束縛に要るバイト数を返す。求められなければ `None`。
pub(super) type RequiredBytes = fn(slot: u32, constants: &[u8], dims: [u32; 3]) -> Option<u64>;

/// 束縛の番号・定数の列・`dispatch_dims` から、カーネルがその束縛で読み書きするバイトの範囲
/// `[始まり, 終わり)` を、束縛の `offset` からの相対で返す。求められなければ `None`。
pub(super) type AccessRange = fn(slot: u32, constants: &[u8], dims: [u32; 3]) -> Option<(u64, u64)>;

/// カーネルがバッファのどこを読み書きするか。持つ行だけが、書かない範囲どうしと、書く範囲がほかと重ならない組で、
/// 1 つのバッファを 2 つの番号に受けられる。
///
/// この行の語の列は、storage buffer の変数の全部に `Aliased` の飾りを持つこと（Vulkan のメモリモデルでは、
/// 飾りの無い変数は重ならないと仮定してよい）。`written_slots` に無い番号は `NonWritable` を持ち、`Binding` の
/// 番号の集合は `storage_slots` と等しいこと（`every_row_with_ranges_declares_its_buffers_as_checked` が固定する）。
/// `range` は実際の読み書きを全部含むこと（`cmd_dispatch` の `// SAFETY:` が依る）。
#[derive(Debug, Clone, Copy)]
pub(super) struct AccessFacts {
    /// `storage_slots` のうち、書く番号。ここに無い番号は読むだけ。
    pub(super) written_slots: &'static [u32],
    pub(super) range: AccessRange,
}

/// カーネルが使う番号・定数のバイト数・`LocalSize`・共有メモリのバイト数と、書き込む場所と束縛の長さの照らし方。
#[derive(Debug, Clone, Copy)]
pub(super) struct KernelFacts {
    pub(super) storage_slots: &'static [u32],
    pub(super) constant_bytes: usize,
    pub(super) local_size: [u32; 3],
    pub(super) threadgroup_memory_bytes: u32,
    pub(super) write_axes: WriteAxes,
    /// `None` は、カーネルが束縛の長さを自分で照らすか、束縛を使わないか、`access` の範囲で照らすこと。
    /// どれでもないカーネルは必ず `Some` にする（`cmd_dispatch` の `// SAFETY:` が依る）。`access` も持つ行では、
    /// 範囲の終わりがここの要る長さ以上であることも照らす。
    pub(super) required_bytes: Option<RequiredBytes>,
    /// `None` は、触る範囲を出さないカーネル。`write_axes` が `Unchecked` でなければ、1 つのバッファを
    /// 2 つの番号に渡せない。
    pub(super) access: Option<AccessFacts>,
}

fn invalid(message: impl std::fmt::Display) -> ContractError {
    ContractError::InvalidArgument(format!("dispatch_ex: {message}"))
}

/// `dims` が 0 を含むか、軸ごとの `max` を超えれば `InvalidArgument`（0 を先に照らす）。
pub(super) fn check_dispatch_dims(dims: [u32; 3], max: [u32; 3]) -> Result<(), ContractError> {
    if dims.contains(&0) {
        return Err(ContractError::InvalidArgument(
            "dispatch_dims contains zero".into(),
        ));
    }
    if dims.iter().zip(max).any(|(dim, max)| *dim > max) {
        return Err(ContractError::InvalidArgument(
            "dispatch_dims exceeds the limit".into(),
        ));
    }
    Ok(())
}

/// 定数の長さの合計を返す。あふれるか上限を超えれば `InvalidArgument`。
pub(super) fn check_constant_total(
    lens: impl IntoIterator<Item = usize>,
) -> Result<usize, ContractError> {
    let total = lens
        .into_iter()
        .try_fold(0_usize, |total, len| total.checked_add(len))
        .ok_or_else(|| invalid("constants total overflows"))?;
    if total > MAX_CONSTANT_BYTES {
        return Err(invalid(format_args!(
            "constants total {total} bytes exceeds the limit of {MAX_CONSTANT_BYTES} bytes"
        )));
    }
    Ok(total)
}

/// slot と定数を照らし、束縛を slot の昇順に、定数を slot の昇順に連結した記録を返す。
///
/// slot の誤り（重なり・配置に無い・渡されない）、定数の空・長さ、合計の順に `InvalidArgument`。
/// `offset` と `dims` はここでは照らさない。
pub(super) fn check_dispatch_record(
    pipeline: RunKey,
    layout_slots: &[u32],
    bindings: &[DispatchBufferArg],
    consts: &[(u32, &[u8])],
    dims: [u32; 3],
) -> Result<DispatchRecord, ContractError> {
    let mut used = BTreeSet::new();
    for slot in bindings
        .iter()
        .map(|b| b.slot)
        .chain(consts.iter().map(|(slot, _)| *slot))
    {
        if !used.insert(slot) {
            return Err(invalid(format_args!("duplicate slot in dispatch: {slot}")));
        }
        if !layout_slots.contains(&slot) {
            return Err(invalid(format_args!(
                "slot {slot} is not in the binding layout"
            )));
        }
    }
    if let Some(slot) = layout_slots.iter().find(|slot| !used.contains(slot)) {
        return Err(invalid(format_args!(
            "slot {slot} of the binding layout is not provided"
        )));
    }
    for (slot, bytes) in consts {
        if bytes.is_empty() {
            return Err(invalid(format_args!("constant slot {slot} is empty")));
        }
        if !bytes.len().is_multiple_of(CONSTANT_ALIGN) {
            return Err(invalid(format_args!(
                "constant slot {slot} length is not a multiple of {CONSTANT_ALIGN}"
            )));
        }
    }
    let len = check_constant_total(consts.iter().map(|(_, bytes)| bytes.len()))?;

    let mut ordered = consts.to_vec();
    ordered.sort_by_key(|(slot, _)| *slot);
    let mut joined = [0_u8; MAX_CONSTANT_BYTES];
    let mut start = 0_usize;
    for (_, part) in ordered {
        let (end, dst) = start
            .checked_add(part.len())
            .and_then(|end| joined.get_mut(start..end).map(|dst| (end, dst)))
            .ok_or_else(|| invalid("constants total overflows"))?;
        dst.copy_from_slice(part);
        start = end;
    }

    let mut buffers: Vec<_> = bindings
        .iter()
        .map(|b| (b.slot, b.buffer, b.offset))
        .collect();
    buffers.sort_by_key(|(slot, _, _)| *slot);
    Ok(DispatchRecord {
        pipeline,
        buffers,
        constants: DispatchConstants { bytes: joined, len },
        dims,
        narrowed: Vec::new(),
    })
}

/// 全部の束縛の `offset` が長さ未満で、次に `alignment` の倍数であることを照らす。
///
/// `alignment` が 0 なら、どの `offset` も拒む。
pub(super) fn check_binding_offsets(
    bindings: &[DispatchBufferArg],
    alignment: u64,
) -> Result<(), ContractError> {
    if let Some(b) = bindings.iter().find(|b| b.offset >= b.buffer_len) {
        return Err(invalid(format_args!(
            "binding slot {} offset is not less than the buffer length",
            b.slot
        )));
    }
    if let Some(b) = bindings
        .iter()
        .find(|b| b.offset.checked_rem(alignment) != Some(0))
    {
        return Err(invalid(format_args!(
            "binding slot {} offset is not a multiple of {alignment}",
            b.slot
        )));
    }
    Ok(())
}

/// 記録と実行の形がカーネルの事実に合うことを照らし、`record.narrowed` に入れる長さの列（`narrowed_lengths`）を返す。
///
/// 番号の束縛、定数のバイト数（事実以上）、`LocalSize`、共有メモリの合計（事実と等しい）、書き込む場所の軸
/// （`check_write_axes`）、束縛の長さ（`check_required_bytes`）、触る範囲（`narrowed_lengths`）の順に
/// `InvalidArgument`。
/// 下位の dispatch でのデータ競合と範囲の外の読み書きを防ぐ前提。`bindings` は `record` を作った引数。
pub(super) fn check_kernel_facts(
    facts: &KernelFacts,
    record: &DispatchRecord,
    bindings: &[DispatchBufferArg],
    threads_per_threadgroup: [u32; 3],
    threadgroup_memory: &[u32],
) -> Result<Vec<(u32, u64)>, ContractError> {
    if let Some(slot) = facts
        .storage_slots
        .iter()
        .find(|slot| !record.buffers.iter().any(|(bound, _, _)| bound == *slot))
    {
        return Err(invalid(format_args!(
            "kernel storage buffer slot {slot} is not bound to a buffer"
        )));
    }
    if record.constants.len < facts.constant_bytes {
        return Err(invalid(format_args!(
            "constants total {} bytes is less than the {} bytes the kernel uses",
            record.constants.len, facts.constant_bytes
        )));
    }
    if threads_per_threadgroup != facts.local_size {
        return Err(invalid(
            "threads_per_threadgroup does not match the kernel local size",
        ));
    }
    let total = threadgroup_memory
        .iter()
        .try_fold(0_u32, |total, bytes| total.checked_add(*bytes))
        .ok_or_else(|| invalid("threadgroup memory total overflows"))?;
    if total != facts.threadgroup_memory_bytes {
        return Err(invalid(format_args!(
            "threadgroup memory total {total} bytes does not match the {} bytes the kernel uses",
            facts.threadgroup_memory_bytes
        )));
    }
    check_write_axes(facts, record)?;
    if let Some(required) = facts.required_bytes {
        check_required_bytes(required, facts.storage_slots, record, bindings)?;
    }
    narrowed_lengths(facts, record, bindings)
}

/// 触る範囲を持つカーネルの範囲を照らし、重なりも断って、番号ごとの記述子の長さ（`offset` から範囲の終わりまでの
/// バイト数）を返す。持たなければ空。
///
/// `storage_slots` の順に、範囲を求められない、束縛が無い、範囲が空、終わりが `offset` より後ろの長さを超える、
/// `required_bytes` の要る長さより終わりが小さい、のどれかで `InvalidArgument`。その後、1 つのバッファを指す
/// 2 つの番号で、少なくとも片方が書き、範囲が 1 バイトでも重なれば `InvalidArgument`。
///
/// `check_kernel_facts` だけが、`check_required_bytes` の後に呼ぶ。
fn narrowed_lengths(
    facts: &KernelFacts,
    record: &DispatchRecord,
    bindings: &[DispatchBufferArg],
) -> Result<Vec<(u32, u64)>, ContractError> {
    let Some(access) = facts.access else {
        return Ok(Vec::new());
    };
    let constants = record.constants.bytes.get(..record.constants.len);
    // `(slot, バッファ, 先頭からの始まり, 先頭からの終わり)`。
    let mut spans: Vec<(u32, RecordedBuffer, u64, u64)> = Vec::new();
    let mut lengths = Vec::new();
    for &slot in facts.storage_slots {
        let cannot = || {
            invalid(format_args!(
                "accessed range of binding slot {slot} cannot be computed"
            ))
        };
        let (start, end) = constants
            .and_then(|constants| (access.range)(slot, constants, record.dims))
            .ok_or_else(cannot)?;
        let bound = bindings
            .iter()
            .find(|b| b.slot == slot)
            .ok_or_else(cannot)?;
        if start >= end {
            return Err(invalid(format_args!(
                "accessed range of binding slot {slot} is empty"
            )));
        }
        let rest = bound.buffer_len.checked_sub(bound.offset);
        if !rest.is_some_and(|rest| end <= rest) {
            return Err(invalid(format_args!(
                "binding slot {slot} is shorter than the {end} bytes the kernel uses"
            )));
        }
        // 要る長さを求められない行は、`check_required_bytes` が先に断っている。
        let needed = facts
            .required_bytes
            .zip(constants)
            .and_then(|(required, constants)| required(slot, constants, record.dims));
        if let Some(needed) = needed.filter(|&needed| end < needed) {
            return Err(invalid(format_args!(
                "accessed range of binding slot {slot} ends before the {needed} bytes the kernel requires"
            )));
        }
        let from = bound.offset.checked_add(start).ok_or_else(cannot)?;
        let to = bound.offset.checked_add(end).ok_or_else(cannot)?;
        spans.push((slot, bound.buffer, from, to));
        lengths.push((slot, end));
    }
    let writes = |slot: &u32| access.written_slots.contains(slot);
    let mut rest = spans.iter();
    while let Some((slot, buffer, from, to)) = rest.next() {
        let clash = rest.clone().find(|(other, shared, start, end)| {
            shared == buffer && (writes(slot) || writes(other)) && from < end && start < to
        });
        if let Some((other, ..)) = clash {
            return Err(invalid(format_args!(
                "kernel storage buffer slots {slot} and {other} overlap in a shared buffer"
            )));
        }
    }
    Ok(lengths)
}

/// 書き込む場所を決める軸のほかの `dims` が 1 で、軸ごとの `dims` と `LocalSize` の積が `u32` に収まり、
/// カーネルの番号のバッファが互いに別であることを照らす。積が `u32` を超えると `GlobalInvocationId` が折り返し、
/// 同じ要素への書き込みが競合する。
///
/// 触る範囲を持たないカーネル（`access` が `None`）で `offset` を比べないのは、`binding_writes` がその束縛には
/// バッファの末尾までを書くため。範囲を持つカーネルのバッファの重なりは、`narrowed_lengths` が照らす。
fn check_write_axes(facts: &KernelFacts, record: &DispatchRecord) -> Result<(), ContractError> {
    let (axes, rest) = match facts.write_axes {
        WriteAxes::Unchecked => return Ok(()),
        WriteAxes::X => (1, "y and z"),
        #[cfg(test)]
        WriteAxes::XAndY => (2, "z"),
    };
    if record.dims.iter().skip(axes).any(|&dim| dim != 1) {
        return Err(invalid(format_args!(
            "dispatch_dims {rest} must be 1 for this kernel"
        )));
    }
    let sizes = record.dims.iter().zip(facts.local_size).zip(["x", "y"]);
    for ((dim, size), axis) in sizes.take(axes) {
        if dim.checked_mul(size).is_none() {
            return Err(invalid(format_args!(
                "dispatch_dims {axis} times the kernel local size {axis} must fit in u32 for this kernel"
            )));
        }
    }
    if facts.access.is_some() {
        return Ok(());
    }
    // `record.buffers` は slot の昇順なので、組は小さい番号から当たる。
    let mut used = record
        .buffers
        .iter()
        .filter(|(slot, _, _)| facts.storage_slots.contains(slot));
    while let Some((slot, buffer, _)) = used.next() {
        if let Some((other, _, _)) = used.clone().find(|(_, other, _)| other == buffer) {
            return Err(invalid(format_args!(
                "kernel storage buffer slots {slot} and {other} share a buffer"
            )));
        }
    }
    Ok(())
}

/// `storage_slots` の順に、束縛の `offset` より後ろの長さがカーネルの要るバイト数以上であることを照らす。
/// 要るバイト数を求められない、長さを引けない、束縛が無い場合も `InvalidArgument`。
fn check_required_bytes(
    required: RequiredBytes,
    storage_slots: &[u32],
    record: &DispatchRecord,
    bindings: &[DispatchBufferArg],
) -> Result<(), ContractError> {
    let constants = record.constants.bytes.get(..record.constants.len);
    for &slot in storage_slots {
        let needed = constants
            .and_then(|constants| required(slot, constants, record.dims))
            .ok_or_else(|| {
                invalid(format_args!(
                    "required length of binding slot {slot} cannot be computed"
                ))
            })?;
        let rest = bindings
            .iter()
            .find(|b| b.slot == slot)
            .and_then(|b| b.buffer_len.checked_sub(b.offset));
        if !rest.is_some_and(|rest| rest >= needed) {
            return Err(invalid(format_args!(
                "binding slot {slot} is shorter than the {needed} bytes the kernel uses"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> RunKey {
        let [key] = super::super::compute::run_keys();
        key
    }

    const A: RecordedBuffer = RecordedBuffer {
        buffer_id: 1,
        generation: 10,
    };
    const B: RecordedBuffer = RecordedBuffer {
        buffer_id: 2,
        generation: 20,
    };

    fn arg(slot: u32, buffer: RecordedBuffer, offset: u64, buffer_len: u64) -> DispatchBufferArg {
        DispatchBufferArg {
            slot,
            buffer,
            offset,
            buffer_len,
        }
    }

    fn rejected(message: &str) -> ContractError {
        ContractError::InvalidArgument(message.into())
    }

    fn record_of(
        layout: &[u32],
        bindings: &[DispatchBufferArg],
        consts: &[(u32, &[u8])],
    ) -> Result<DispatchRecord, ContractError> {
        check_dispatch_record(key(), layout, bindings, consts, [1, 1, 1])
    }

    fn constants_of(head: &[u8]) -> DispatchConstants {
        let mut bytes = [0; MAX_CONSTANT_BYTES];
        bytes[..head.len()].copy_from_slice(head);
        DispatchConstants {
            bytes,
            len: head.len(),
        }
    }

    #[test]
    fn slot_errors_are_reported_per_slot_then_missing() {
        let c: &[u8] = &[0; 4];
        let duplicate = rejected("dispatch_ex: duplicate slot in dispatch: 0");
        let unknown = rejected("dispatch_ex: slot 9 is not in the binding layout");
        let missing = rejected("dispatch_ex: slot 1 of the binding layout is not provided");
        let a = arg(0, A, 0, 16);
        assert_eq!(record_of(&[0], &[a, a], &[]), Err(duplicate.clone()));
        assert_eq!(
            record_of(&[0], &[], &[(0, c), (0, c)]),
            Err(duplicate.clone())
        );
        assert_eq!(record_of(&[0], &[a], &[(0, c)]), Err(duplicate.clone()));
        assert_eq!(
            record_of(&[0], &[arg(9, A, 0, 16)], &[]),
            Err(unknown.clone())
        );
        assert_eq!(record_of(&[0, 1], &[a], &[]), Err(missing));
        // 重なり・配置に無い、は渡された順に当たり、渡されないより先。
        assert_eq!(record_of(&[0, 1], &[a, a], &[(9, c)]), Err(duplicate));
        assert_eq!(
            record_of(&[0, 1], &[arg(9, A, 0, 16), a, a], &[]),
            Err(unknown.clone())
        );
        assert_eq!(record_of(&[0, 1], &[arg(9, A, 0, 16)], &[]), Err(unknown));
        // slot の誤りは定数の誤りより先。
        assert_eq!(
            record_of(&[0, 1], &[], &[(0, &[])]),
            Err(rejected(
                "dispatch_ex: slot 1 of the binding layout is not provided"
            ))
        );
    }

    #[test]
    fn each_constant_must_be_a_non_empty_multiple_of_four() {
        assert_eq!(
            record_of(&[3], &[], &[(3, &[])]),
            Err(rejected("dispatch_ex: constant slot 3 is empty"))
        );
        for len in 1..4 {
            assert_eq!(
                record_of(&[3], &[], &[(3, &[1; 4][..len])]),
                Err(rejected(
                    "dispatch_ex: constant slot 3 length is not a multiple of 4"
                ))
            );
        }
        assert_eq!(
            record_of(&[3], &[], &[(3, &[1; 4])]),
            Ok(DispatchRecord {
                pipeline: key(),
                buffers: vec![],
                constants: constants_of(&[1; 4]),
                dims: [1, 1, 1],
                narrowed: Vec::new(),
            })
        );
    }

    // COMP-28
    #[test]
    fn constant_total_is_limited_to_128_bytes() {
        let part = [1_u8; 132];
        for len in [124, 128] {
            assert_eq!(
                record_of(&[0], &[], &[(0, &part[..len])]).map(|r| r.constants),
                Ok(constants_of(&part[..len]))
            );
        }
        let over =
            rejected("dispatch_ex: constants total 132 bytes exceeds the limit of 128 bytes");
        assert_eq!(record_of(&[0], &[], &[(0, &part)]), Err(over.clone()));
        assert_eq!(
            record_of(&[0, 1], &[], &[(0, &part[..128]), (1, &part[..4])]),
            Err(over)
        );
        assert_eq!(check_constant_total([124, 4]), Ok(128));
        assert_eq!(
            check_constant_total([usize::MAX, 4]),
            Err(rejected("dispatch_ex: constants total overflows"))
        );
    }

    #[test]
    fn record_orders_buffers_and_constants_by_slot() {
        let record = check_dispatch_record(
            key(),
            &[0, 1, 2, 3],
            &[arg(2, B, 8, 16), arg(0, A, 4, 16)],
            &[(3, &[5, 6, 7, 8]), (1, &[1, 2, 3, 4])],
            [2, 3, 4],
        );
        assert_eq!(
            record,
            Ok(DispatchRecord {
                pipeline: key(),
                buffers: vec![(0, A, 4), (2, B, 8)],
                constants: constants_of(&[1, 2, 3, 4, 5, 6, 7, 8]),
                dims: [2, 3, 4],
                narrowed: Vec::new(),
            })
        );
        assert_eq!(
            record_of(&[0], &[arg(0, A, 0, 16)], &[]).map(|r| r.constants),
            Ok(constants_of(&[]))
        );
    }

    // COVL-74
    #[test]
    fn binding_offset_must_be_inside_the_buffer_and_aligned() {
        let check = |offset, alignment| check_binding_offsets(&[arg(5, A, offset, 64)], alignment);
        for offset in [0, 16, 48] {
            assert_eq!(check(offset, 16), Ok(()));
        }
        let outside =
            rejected("dispatch_ex: binding slot 5 offset is not less than the buffer length");
        for offset in [64, 65, u64::MAX] {
            assert_eq!(check(offset, 16), Err(outside.clone()));
        }
        assert_eq!(
            check(8, 16),
            Err(rejected(
                "dispatch_ex: binding slot 5 offset is not a multiple of 16"
            ))
        );
        assert_eq!(
            check(0, 0),
            Err(rejected(
                "dispatch_ex: binding slot 5 offset is not a multiple of 0"
            ))
        );
        // 長さの照らしは、先の束縛の整列より先に全部の束縛へかける。
        assert_eq!(
            check_binding_offsets(&[arg(1, A, 8, 64), arg(5, B, 64, 64)], 16),
            Err(outside)
        );
    }

    #[test]
    fn dispatch_dims_reject_zero_and_over_the_limit() {
        let max = [4, 5, 6];
        let zero = rejected("dispatch_dims contains zero");
        let over = rejected("dispatch_dims exceeds the limit");
        for axis in 0..3 {
            let mut dims = [1, 1, 1];
            dims[axis] = 0;
            assert_eq!(check_dispatch_dims(dims, max), Err(zero.clone()));
            dims[axis] = max[axis];
            assert_eq!(check_dispatch_dims(dims, max), Ok(()));
            dims[axis] = max[axis] + 1;
            assert_eq!(check_dispatch_dims(dims, max), Err(over.clone()));
        }
        assert_eq!(check_dispatch_dims([9, 0, 1], max), Err(zero));
    }

    #[test]
    fn binding_writes_cover_the_rest_of_each_buffer_in_slot_order() {
        let record = record_of(&[0, 3], &[arg(3, B, 16, 64), arg(0, A, 0, 32)], &[]).unwrap();
        let lookup = |len: u64| move |id: u64| Some((id * 10, len));
        let write = |slot, buffer, offset, range| BindingWrite {
            slot,
            buffer,
            offset,
            range,
        };
        assert_eq!(
            binding_writes(&record, lookup(64)),
            Ok(vec![write(0, 10, 0, 64), write(3, 20, 16, 48)])
        );
        assert_eq!(
            binding_writes(&record, lookup(17)),
            Ok(vec![write(0, 10, 0, 17), write(3, 20, 16, 1)])
        );
        let outside =
            rejected("dispatch_ex: binding slot 3 offset is not less than the buffer length");
        for len in [16, 15] {
            assert_eq!(binding_writes(&record, lookup(len)), Err(outside.clone()));
        }
        assert_eq!(
            binding_writes(&record, |_| None::<(u64, u64)>),
            Err(rejected("unknown buffer handle"))
        );
    }

    /// 触る範囲を持たないカーネルの照らし。通れば、返る長さの列が空であることも見る。
    fn check_unranged(
        facts: &KernelFacts,
        record: &DispatchRecord,
        bindings: &[DispatchBufferArg],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[u32],
    ) -> Result<(), ContractError> {
        check_kernel_facts(
            facts,
            record,
            bindings,
            threads_per_threadgroup,
            threadgroup_memory,
        )
        .map(|lengths| assert!(lengths.is_empty()))
    }

    // COMP-112
    #[test]
    fn kernel_facts_must_match_the_record() {
        const FACTS: KernelFacts = KernelFacts {
            storage_slots: &[0, 1],
            constant_bytes: 8,
            local_size: [4, 2, 3],
            threadgroup_memory_bytes: 64,
            write_axes: WriteAxes::Unchecked,
            required_bytes: None,
            access: None,
        };
        let record = |layout: &[u32], bindings: &[DispatchBufferArg], constant_len: usize| {
            let bytes = [1_u8; 12];
            record_of(layout, bindings, &[(2, &bytes[..constant_len])]).unwrap()
        };
        let both = [arg(0, A, 0, 16), arg(1, B, 0, 16)];
        for len in [8, 12] {
            let r = record(&[0, 1, 2], &both, len);
            assert_eq!(check_unranged(&FACTS, &r, &both, [4, 2, 3], &[64]), Ok(()));
            assert_eq!(
                check_unranged(&FACTS, &r, &both, [4, 2, 3], &[48, 16]),
                Ok(())
            );
        }

        let r = record(&[0, 2], &both[..1], 8);
        let unbound =
            rejected("dispatch_ex: kernel storage buffer slot 1 is not bound to a buffer");
        assert_eq!(
            check_unranged(&FACTS, &r, &both, [4, 2, 3], &[64]),
            Err(unbound.clone())
        );
        // 番号が定数の側に渡された場合。
        let c: &[u8] = &[0; 4];
        let r = record_of(&[0, 1], &both[..1], &[(1, c)]).unwrap();
        assert_eq!(
            check_unranged(&FACTS, &r, &both, [4, 2, 3], &[64]),
            Err(unbound)
        );

        let r = record(&[0, 1, 2], &both, 4);
        assert_eq!(
            check_unranged(&FACTS, &r, &both, [4, 2, 3], &[64]),
            Err(rejected(
                "dispatch_ex: constants total 4 bytes is less than the 8 bytes the kernel uses"
            ))
        );

        let r = record(&[0, 1, 2], &both, 8);
        for threads in [[1, 2, 3], [4, 1, 3], [4, 2, 1]] {
            assert_eq!(
                check_unranged(&FACTS, &r, &both, threads, &[64]),
                Err(rejected(
                    "dispatch_ex: threads_per_threadgroup does not match the kernel local size"
                ))
            );
        }
        assert_eq!(
            check_unranged(&FACTS, &r, &both, [4, 2, 3], &[48]),
            Err(rejected(
                "dispatch_ex: threadgroup memory total 48 bytes does not match the 64 bytes the kernel uses"
            ))
        );
        assert_eq!(
            check_unranged(&FACTS, &r, &both, [4, 2, 3], &[u32::MAX, 1]),
            Err(rejected("dispatch_ex: threadgroup memory total overflows"))
        );
    }

    const X_ONLY: KernelFacts = KernelFacts {
        storage_slots: &[0, 1],
        constant_bytes: 4,
        local_size: [4, 1, 1],
        threadgroup_memory_bytes: 0,
        write_axes: WriteAxes::X,
        required_bytes: None,
        access: None,
    };

    fn x_only_record(bindings: &[DispatchBufferArg], dims: [u32; 3]) -> DispatchRecord {
        let layout: Vec<u32> = bindings.iter().map(|b| b.slot).chain([9]).collect();
        check_dispatch_record(key(), &layout, bindings, &[(9, &[1; 4])], dims).unwrap()
    }

    fn check_x_only(facts: &KernelFacts, record: &DispatchRecord) -> Result<(), ContractError> {
        check_unranged(facts, record, &[], [4, 1, 1], &[])
    }

    #[test]
    fn x_only_kernels_reject_dispatch_dims_y_and_z_other_than_one() {
        let both = [arg(0, A, 0, 16), arg(1, B, 0, 16)];
        let over = rejected("dispatch_ex: dispatch_dims y and z must be 1 for this kernel");
        let other = KernelFacts {
            write_axes: WriteAxes::Unchecked,
            ..X_ONLY
        };
        assert_eq!(
            check_x_only(&X_ONLY, &x_only_record(&both, [3, 1, 1])),
            Ok(())
        );
        for dims in [[1, 2, 1], [1, 1, 2]] {
            let r = x_only_record(&both, dims);
            assert_eq!(check_x_only(&X_ONLY, &r), Err(over.clone()));
            assert_eq!(check_x_only(&other, &r), Ok(()));
        }
    }

    #[test]
    fn x_only_kernels_reject_an_x_invocation_total_that_does_not_fit_in_u32() {
        let both = [arg(0, A, 0, 16), arg(1, B, 0, 16)];
        let over = rejected(
            "dispatch_ex: dispatch_dims x times the kernel local size x must fit in u32 for this kernel",
        );
        let other = KernelFacts {
            write_axes: WriteAxes::Unchecked,
            ..X_ONLY
        };
        let largest = u32::MAX / X_ONLY.local_size[0];
        assert_eq!(
            check_x_only(&X_ONLY, &x_only_record(&both, [largest, 1, 1])),
            Ok(())
        );
        for x in [largest + 1, u32::MAX] {
            let r = x_only_record(&both, [x, 1, 1]);
            assert_eq!(check_x_only(&X_ONLY, &r), Err(over.clone()));
            assert_eq!(check_x_only(&other, &r), Ok(()));
        }
    }

    #[test]
    fn x_only_kernels_reject_one_buffer_on_two_kernel_slots() {
        let shared = rejected("dispatch_ex: kernel storage buffer slots 0 and 1 share a buffer");
        for offset in [0, 16] {
            let r = x_only_record(&[arg(1, A, offset, 64), arg(0, A, 0, 64)], [1, 1, 1]);
            assert_eq!(check_x_only(&X_ONLY, &r), Err(shared.clone()));
        }
        let other_generation = RecordedBuffer {
            generation: B.generation,
            ..A
        };
        let other_id = RecordedBuffer {
            buffer_id: B.buffer_id,
            ..A
        };
        for second in [other_generation, other_id] {
            let r = x_only_record(&[arg(0, A, 0, 16), arg(1, second, 0, 16)], [1, 1, 1]);
            assert_eq!(check_x_only(&X_ONLY, &r), Ok(()));
        }
        // slot 2 は `storage_slots` に無いので、比べる対象に入らない。
        let r = x_only_record(
            &[arg(0, A, 0, 16), arg(1, B, 0, 16), arg(2, A, 0, 16)],
            [1, 1, 1],
        );
        assert_eq!(check_x_only(&X_ONLY, &r), Ok(()));
    }

    #[test]
    fn earlier_kernel_facts_are_reported_before_the_x_only_checks() {
        let r = x_only_record(&[arg(0, A, 0, 16), arg(1, A, 0, 16)], [1, 2, 1]);
        assert_eq!(
            check_unranged(&X_ONLY, &r, &[], [1, 1, 1], &[]),
            Err(rejected(
                "dispatch_ex: threads_per_threadgroup does not match the kernel local size"
            ))
        );
        assert_eq!(
            check_unranged(&X_ONLY, &r, &[], [4, 1, 1], &[4]),
            Err(rejected(
                "dispatch_ex: threadgroup memory total 4 bytes does not match the 0 bytes the kernel uses"
            ))
        );
        let unbound = x_only_record(&[arg(0, A, 0, 16)], [1, 2, 1]);
        assert_eq!(
            check_x_only(&X_ONLY, &unbound),
            Err(rejected(
                "dispatch_ex: kernel storage buffer slot 1 is not bound to a buffer"
            ))
        );
        let short = KernelFacts {
            constant_bytes: 8,
            ..X_ONLY
        };
        assert_eq!(
            check_x_only(&short, &r),
            Err(rejected(
                "dispatch_ex: constants total 4 bytes is less than the 8 bytes the kernel uses"
            ))
        );
        // 2 つが重なるときは dims が先。
        assert_eq!(
            check_x_only(&X_ONLY, &r),
            Err(rejected(
                "dispatch_ex: dispatch_dims y and z must be 1 for this kernel"
            ))
        );
    }

    /// slot 0 は定数の先頭のバイト数、slot 1 は `dims` の x。slot 0 の定数が無ければ求められない。
    fn needed(slot: u32, constants: &[u8], dims: [u32; 3]) -> Option<u64> {
        match slot {
            0 => constants.first().map(|&bytes| u64::from(bytes)),
            1 => Some(u64::from(dims[0])),
            _ => None,
        }
    }

    const SIZED: KernelFacts = KernelFacts {
        constant_bytes: 0,
        required_bytes: Some(needed),
        ..X_ONLY
    };

    fn check_sized(
        facts: &KernelFacts,
        bindings: &[DispatchBufferArg],
        consts: &[(u32, &[u8])],
        x: u32,
    ) -> Result<(), ContractError> {
        let layout: Vec<u32> = bindings
            .iter()
            .map(|b| b.slot)
            .chain(consts.iter().map(|(slot, _)| *slot))
            .collect();
        let record =
            check_dispatch_record(key(), &layout, bindings, consts, [x, 1, 1]).expect("record");
        check_unranged(facts, &record, bindings, [4, 1, 1], &[])
    }

    fn short(slot: u32, needed: u64) -> ContractError {
        ContractError::InvalidArgument(format!(
            "dispatch_ex: binding slot {slot} is shorter than the {needed} bytes the kernel uses"
        ))
    }

    #[test]
    fn required_bytes_are_compared_with_the_length_after_the_offset() {
        let c: &[(u32, &[u8])] = &[(9, &[32, 0, 0, 0])];
        let check =
            |a_len, b: DispatchBufferArg| check_sized(&SIZED, &[arg(0, A, 0, a_len), b], c, 16);
        assert_eq!(check(32, arg(1, B, 0, 16)), Ok(()));
        assert_eq!(check(31, arg(1, B, 0, 16)), Err(short(0, 32)));
        assert_eq!(check(32, arg(1, B, 0, 15)), Err(short(1, 16)));
        assert_eq!(check(32, arg(1, B, 8, 24)), Ok(()));
        assert_eq!(check(32, arg(1, B, 8, 23)), Err(short(1, 16)));
        assert_eq!(check(32, arg(1, B, 24, 16)), Err(short(1, 16)));
    }

    #[test]
    fn a_required_length_that_cannot_be_computed_is_rejected() {
        let both = [arg(0, A, 0, 64), arg(1, B, 0, 64)];
        assert_eq!(
            check_sized(&SIZED, &both, &[], 1),
            Err(rejected(
                "dispatch_ex: required length of binding slot 0 cannot be computed"
            ))
        );
        let unchecked = KernelFacts {
            required_bytes: None,
            ..SIZED
        };
        assert_eq!(check_sized(&unchecked, &both, &[], 1), Ok(()));
        let short_buffers = [arg(0, A, 0, 1), arg(1, B, 0, 1)];
        assert_eq!(check_sized(&unchecked, &short_buffers, &[], 64), Ok(()));
    }

    #[test]
    fn other_kernel_facts_are_reported_before_the_required_bytes() {
        let c: &[(u32, &[u8])] = &[(9, &[32, 0, 0, 0])];
        assert_eq!(
            check_sized(&SIZED, &[arg(0, A, 0, 1), arg(1, A, 0, 1)], c, 16),
            Err(rejected(
                "dispatch_ex: kernel storage buffer slots 0 and 1 share a buffer"
            ))
        );
    }

    const X_AND_Y: KernelFacts = KernelFacts {
        local_size: [8, 4, 1],
        write_axes: WriteAxes::XAndY,
        ..X_ONLY
    };

    #[test]
    fn two_axis_kernels_require_z_of_one_both_products_and_distinct_buffers() {
        let check = |bindings: &[DispatchBufferArg], dims| {
            check_unranged(
                &X_AND_Y,
                &x_only_record(bindings, dims),
                &[],
                [8, 4, 1],
                &[],
            )
        };
        let both = [arg(0, A, 0, 16), arg(1, B, 0, 16)];
        assert_eq!(check(&both, [u32::MAX / 8, u32::MAX / 4, 1]), Ok(()));
        assert_eq!(check(&both, [1, 2, 1]), Ok(()));
        assert_eq!(
            check(&both, [1, 1, 2]),
            Err(rejected(
                "dispatch_ex: dispatch_dims z must be 1 for this kernel"
            ))
        );
        for (axis, dims) in [
            ("x", [u32::MAX / 8 + 1, 1, 1]),
            ("y", [1, u32::MAX / 4 + 1, 1]),
        ] {
            assert_eq!(
                check(&both, dims),
                Err(ContractError::InvalidArgument(format!(
                    "dispatch_ex: dispatch_dims {axis} times the kernel local size {axis} must fit in u32 for this kernel"
                )))
            );
        }
        assert_eq!(
            check(&[arg(0, A, 0, 16), arg(1, A, 0, 16)], [1, 1, 1]),
            Err(rejected(
                "dispatch_ex: kernel storage buffer slots 0 and 1 share a buffer"
            ))
        );
    }

    /// 定数の 1 語目と 2 語目を番号 0 の始まりと終わり、3 語目と 4 語目を番号 1 の始まりと終わりにする。
    /// 番号 2 は番号 1 と同じ語を使う。
    fn ranges(slot: u32, constants: &[u8], _dims: [u32; 3]) -> Option<(u64, u64)> {
        let at = if slot == 0 { 0 } else { 8 };
        let word = |at: usize| {
            constants
                .get(at..at + 4)
                .and_then(|b| b.try_into().ok())
                .map(|b| u64::from(u32::from_ne_bytes(b)))
        };
        Some((word(at)?, word(at + 4)?))
    }

    const fn with_ranges(written_slots: &'static [u32], range: AccessRange) -> KernelFacts {
        KernelFacts {
            access: Some(AccessFacts {
                written_slots,
                range,
            }),
            ..X_ONLY
        }
    }

    /// 番号 0 が読むだけ、番号 1 が書く。
    const RANGED: KernelFacts = with_ranges(&[1], ranges);

    /// `words` を定数にして、`dispatch_ex` と同じ順に照らして長さを入れる。通れば記録を返す。
    fn admit(
        facts: &KernelFacts,
        bindings: &[DispatchBufferArg],
        words: [u32; 4],
    ) -> Result<DispatchRecord, ContractError> {
        let bytes: Vec<u8> = words.iter().flat_map(|v| v.to_ne_bytes()).collect();
        let layout: Vec<u32> = bindings.iter().map(|b| b.slot).chain([9]).collect();
        let mut record = check_dispatch_record(key(), &layout, bindings, &[(9, &bytes)], [1, 1, 1])
            .expect("record");
        record.narrowed = check_kernel_facts(facts, &record, bindings, [4, 1, 1], &[])?;
        Ok(record)
    }

    fn overlap() -> ContractError {
        rejected("dispatch_ex: kernel storage buffer slots 0 and 1 overlap in a shared buffer")
    }

    #[test]
    fn a_written_range_must_not_share_a_byte_with_another_range() {
        let both = [arg(0, A, 0, 64), arg(1, A, 0, 64)];
        // 接する組と、離れた組は通る。順はどちらでもよい。
        for words in [[0, 16, 16, 32], [16, 32, 0, 16], [0, 4, 40, 64]] {
            assert!(admit(&RANGED, &both, words).is_ok(), "{words:?}");
        }
        // 1 バイトの重なり、含む、同じ。
        for words in [
            [0, 17, 16, 32],
            [16, 32, 0, 17],
            [0, 64, 8, 9],
            [8, 9, 0, 64],
            [4, 8, 4, 8],
        ] {
            assert_eq!(admit(&RANGED, &both, words), Err(overlap()), "{words:?}");
        }
        // 書くのが番号の小さい側でも同じ。
        let first = with_ranges(&[0], ranges);
        assert_eq!(admit(&first, &both, [0, 17, 16, 32]), Err(overlap()));
    }

    #[test]
    fn ranges_are_compared_from_the_start_of_the_buffer() {
        // 番号 0 は `[16 + 0, 16 + 16)`。
        let shifted = [arg(0, A, 16, 64), arg(1, A, 0, 64)];
        assert!(admit(&RANGED, &shifted, [0, 16, 0, 16]).is_ok());
        assert!(admit(&RANGED, &shifted, [0, 16, 32, 48]).is_ok());
        assert_eq!(admit(&RANGED, &shifted, [0, 16, 0, 17]), Err(overlap()));
        assert_eq!(admit(&RANGED, &shifted, [0, 16, 31, 48]), Err(overlap()));
        // 別のバッファは、位置が重なっても通る。
        let apart = [arg(0, A, 0, 64), arg(1, B, 0, 64)];
        assert!(admit(&RANGED, &apart, [0, 64, 0, 64]).is_ok());
    }

    #[test]
    fn read_only_ranges_may_overlap_each_other() {
        let read_only = with_ranges(&[], ranges);
        let both = [arg(0, A, 0, 64), arg(1, A, 0, 64)];
        assert!(admit(&read_only, &both, [0, 64, 0, 64]).is_ok());
        // 番号 2 だけが書く。番号 1 は別のバッファで、番号 2 は番号 0 と同じバッファの `offset` 32 にあるので、
        // 番号 0 の終わりを 33 にすると番号 2 と 1 バイト重なる。
        let three = KernelFacts {
            storage_slots: &[0, 1, 2],
            ..with_ranges(&[2], ranges)
        };
        let split = [arg(0, A, 0, 64), arg(1, B, 0, 64), arg(2, A, 32, 64)];
        assert!(admit(&three, &split, [0, 32, 0, 32]).is_ok());
        assert_eq!(
            admit(&three, &split, [0, 33, 0, 32]),
            Err(rejected(
                "dispatch_ex: kernel storage buffer slots 0 and 2 overlap in a shared buffer"
            ))
        );
        // 番号 0 は別のバッファで、後ろの番号 1 と 2 だけが重なる。
        let tail = [arg(0, B, 0, 64), arg(1, A, 0, 64), arg(2, A, 0, 64)];
        assert_eq!(
            admit(&three, &tail, [0, 32, 0, 32]),
            Err(rejected(
                "dispatch_ex: kernel storage buffer slots 1 and 2 overlap in a shared buffer"
            ))
        );
    }

    #[test]
    fn an_empty_or_too_long_range_is_rejected() {
        let both = [arg(0, A, 0, 64), arg(1, A, 32, 64)];
        for words in [[0, 0, 0, 16], [8, 8, 0, 16], [9, 8, 0, 16]] {
            assert_eq!(
                admit(&RANGED, &both, words),
                Err(rejected(
                    "dispatch_ex: accessed range of binding slot 0 is empty"
                )),
                "{words:?}"
            );
        }
        // 終わりは `offset` より後ろの長さまで。
        assert!(admit(&RANGED, &both, [0, 16, 0, 32]).is_ok());
        assert_eq!(admit(&RANGED, &both, [0, 16, 0, 33]), Err(short(1, 33)));
        // `offset` が末尾を超える束縛。
        let outside = [arg(0, A, 0, 64), arg(1, B, 65, 64)];
        assert_eq!(admit(&RANGED, &outside, [0, 16, 0, 1]), Err(short(1, 1)));
    }

    #[test]
    fn an_uncomputable_range_or_a_huge_end_is_rejected() {
        fn none(_: u32, _: &[u8], _: [u32; 3]) -> Option<(u64, u64)> {
            None
        }
        fn huge(_: u32, _: &[u8], _: [u32; 3]) -> Option<(u64, u64)> {
            Some((0, u64::MAX))
        }
        let cannot = rejected("dispatch_ex: accessed range of binding slot 0 cannot be computed");
        let both = [arg(0, A, 0, 64), arg(1, B, 0, 64)];
        assert_eq!(
            admit(&with_ranges(&[1], none), &both, [0; 4]),
            Err(cannot.clone())
        );
        assert_eq!(
            admit(&with_ranges(&[1], huge), &both, [0; 4]),
            Err(short(0, u64::MAX))
        );
        // 束縛の無い番号。
        let missing = KernelFacts {
            storage_slots: &[0, 3],
            ..RANGED
        };
        assert_eq!(
            narrowed_lengths(
                &missing,
                &admit(&RANGED, &both, [0, 4, 0, 4]).expect("record"),
                &both[1..]
            ),
            Err(cannot)
        );
    }

    #[test]
    fn a_range_must_reach_the_required_bytes() {
        fn sixteen(_: u32, _: &[u8], _: [u32; 3]) -> Option<u64> {
            Some(16)
        }
        let facts = KernelFacts {
            required_bytes: Some(sixteen),
            ..RANGED
        };
        let both = [arg(0, A, 0, 64), arg(1, B, 0, 64)];
        assert!(admit(&facts, &both, [0, 16, 0, 32]).is_ok());
        for (slot, words) in [(0, [0, 15, 0, 16]), (1, [0, 16, 0, 15])] {
            assert_eq!(
                admit(&facts, &both, words),
                Err(ContractError::InvalidArgument(format!(
                    "dispatch_ex: accessed range of binding slot {slot} ends before the 16 bytes the kernel requires"
                )))
            );
        }
    }

    #[test]
    fn a_ranged_record_writes_descriptors_only_up_to_the_checked_end() {
        let both = [arg(0, A, 0, 64), arg(1, A, 16, 64)];
        let record = admit(&RANGED, &both, [0, 16, 4, 20]).expect("admitted");
        assert_eq!(record.narrowed, [(0, 16), (1, 20)]);
        let writes = binding_writes(&record, |id| Some((id, 64_u64))).expect("writes");
        let ranges: Vec<_> = writes.iter().map(|w| (w.slot, w.offset, w.range)).collect();
        assert_eq!(ranges, [(0, 0, 16), (1, 16, 20)]);
        // 長さが残りより短いバッファを引いたら、書かない。
        assert_eq!(
            binding_writes(&record, |id| Some((id, 32_u64))),
            Err(rejected(
                "dispatch_ex: binding slot 1 is shorter than the checked length"
            ))
        );
        // 範囲を持たないカーネルは、末尾まで書く。
        let apart = [arg(0, A, 0, 64), arg(1, B, 16, 64)];
        let record = admit(&X_ONLY, &apart, [0; 4]).expect("admitted");
        assert!(record.narrowed.is_empty());
        let writes = binding_writes(&record, |id| Some((id, 64_u64))).expect("writes");
        let ranges: Vec<_> = writes.iter().map(|w| (w.slot, w.offset, w.range)).collect();
        assert_eq!(ranges, [(0, 0, 64), (1, 16, 48)]);
    }
}
