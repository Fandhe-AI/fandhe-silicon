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
}

/// 投入の時に dispatch 1 件が使うパイプライン・pipeline layout・記述子セット。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DispatchTarget {
    pub(super) pipeline: vk::Pipeline,
    pub(super) layout: vk::PipelineLayout,
    pub(super) set: vk::DescriptorSet,
}

/// 記述子セットの 1 つの番号へ書く内容。`range` は `offset` より後ろの残りの長さ。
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

/// カーネルが使う番号・定数のバイト数・`LocalSize`・共有メモリのバイト数と、書き込む場所の決まり方。
#[derive(Debug, Clone, Copy)]
pub(super) struct KernelFacts {
    pub(super) storage_slots: &'static [u32],
    pub(super) constant_bytes: usize,
    pub(super) local_size: [u32; 3],
    pub(super) threadgroup_memory_bytes: u32,
    /// 真なら、dispatch の y・z が 1 で、x と `LocalSize` の x の積が `u32` に収まり、`storage_slots` のバッファが
    /// 互いに別であることを記録の時点で求める。
    pub(super) writes_by_x_only: bool,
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

/// 記録と実行の形がカーネルの事実に合うことを照らす。
///
/// 番号の束縛、定数のバイト数（事実以上）、`LocalSize`、共有メモリの合計（事実と等しい）の順に `InvalidArgument`。
/// `writes_by_x_only` のカーネルは、続けて `dims` の y・z が 1 であること、`dims` の x と `LocalSize` の x の積が
/// `u32` に収まること、カーネルの番号に同じバッファが 2 回渡されていないことを照らす。下位の dispatch でのデータ競合を防ぐ前提。
pub(super) fn check_kernel_facts(
    facts: &KernelFacts,
    record: &DispatchRecord,
    threads_per_threadgroup: [u32; 3],
    threadgroup_memory: &[u32],
) -> Result<(), ContractError> {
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
    if facts.writes_by_x_only {
        check_x_only_writes(facts, record)?;
    }
    Ok(())
}

/// `dims` の y・z が 1 で、x と `LocalSize` の x の積が `u32` に収まり、カーネルの番号のバッファが互いに別である
/// ことを照らす。積が `u32` を超えると `GlobalInvocationId.x` が折り返し、同じ要素への書き込みが競合する。
///
/// `offset` を比べないのは、`binding_writes` がどの束縛にもバッファの末尾までを書くため。
fn check_x_only_writes(facts: &KernelFacts, record: &DispatchRecord) -> Result<(), ContractError> {
    let [_, y, z] = record.dims;
    if y != 1 || z != 1 {
        return Err(invalid("dispatch_dims y and z must be 1 for this kernel"));
    }
    if record.dims[0].checked_mul(facts.local_size[0]).is_none() {
        return Err(invalid(
            "dispatch_dims x times the kernel local size x must fit in u32 for this kernel",
        ));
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

    // COMP-112
    #[test]
    fn kernel_facts_must_match_the_record() {
        const FACTS: KernelFacts = KernelFacts {
            storage_slots: &[0, 1],
            constant_bytes: 8,
            local_size: [4, 2, 3],
            threadgroup_memory_bytes: 64,
            writes_by_x_only: false,
        };
        let record = |layout: &[u32], bindings: &[DispatchBufferArg], constant_len: usize| {
            let bytes = [1_u8; 12];
            record_of(layout, bindings, &[(2, &bytes[..constant_len])]).unwrap()
        };
        let both = [arg(0, A, 0, 16), arg(1, B, 0, 16)];
        for len in [8, 12] {
            let r = record(&[0, 1, 2], &both, len);
            assert_eq!(check_kernel_facts(&FACTS, &r, [4, 2, 3], &[64]), Ok(()));
            assert_eq!(check_kernel_facts(&FACTS, &r, [4, 2, 3], &[48, 16]), Ok(()));
        }

        let r = record(&[0, 2], &both[..1], 8);
        let unbound =
            rejected("dispatch_ex: kernel storage buffer slot 1 is not bound to a buffer");
        assert_eq!(
            check_kernel_facts(&FACTS, &r, [4, 2, 3], &[64]),
            Err(unbound.clone())
        );
        // 番号が定数の側に渡された場合。
        let c: &[u8] = &[0; 4];
        let r = record_of(&[0, 1], &both[..1], &[(1, c)]).unwrap();
        assert_eq!(
            check_kernel_facts(&FACTS, &r, [4, 2, 3], &[64]),
            Err(unbound)
        );

        let r = record(&[0, 1, 2], &both, 4);
        assert_eq!(
            check_kernel_facts(&FACTS, &r, [4, 2, 3], &[64]),
            Err(rejected(
                "dispatch_ex: constants total 4 bytes is less than the 8 bytes the kernel uses"
            ))
        );

        let r = record(&[0, 1, 2], &both, 8);
        for threads in [[1, 2, 3], [4, 1, 3], [4, 2, 1]] {
            assert_eq!(
                check_kernel_facts(&FACTS, &r, threads, &[64]),
                Err(rejected(
                    "dispatch_ex: threads_per_threadgroup does not match the kernel local size"
                ))
            );
        }
        assert_eq!(
            check_kernel_facts(&FACTS, &r, [4, 2, 3], &[48]),
            Err(rejected(
                "dispatch_ex: threadgroup memory total 48 bytes does not match the 64 bytes the kernel uses"
            ))
        );
        assert_eq!(
            check_kernel_facts(&FACTS, &r, [4, 2, 3], &[u32::MAX, 1]),
            Err(rejected("dispatch_ex: threadgroup memory total overflows"))
        );
    }

    const X_ONLY: KernelFacts = KernelFacts {
        storage_slots: &[0, 1],
        constant_bytes: 4,
        local_size: [4, 1, 1],
        threadgroup_memory_bytes: 0,
        writes_by_x_only: true,
    };

    fn x_only_record(bindings: &[DispatchBufferArg], dims: [u32; 3]) -> DispatchRecord {
        let layout: Vec<u32> = bindings.iter().map(|b| b.slot).chain([9]).collect();
        check_dispatch_record(key(), &layout, bindings, &[(9, &[1; 4])], dims).unwrap()
    }

    fn check_x_only(facts: &KernelFacts, record: &DispatchRecord) -> Result<(), ContractError> {
        check_kernel_facts(facts, record, [4, 1, 1], &[])
    }

    #[test]
    fn x_only_kernels_reject_dispatch_dims_y_and_z_other_than_one() {
        let both = [arg(0, A, 0, 16), arg(1, B, 0, 16)];
        let over = rejected("dispatch_ex: dispatch_dims y and z must be 1 for this kernel");
        let other = KernelFacts {
            writes_by_x_only: false,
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
            writes_by_x_only: false,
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
            check_kernel_facts(&X_ONLY, &r, [1, 1, 1], &[]),
            Err(rejected(
                "dispatch_ex: threads_per_threadgroup does not match the kernel local size"
            ))
        );
        assert_eq!(
            check_kernel_facts(&X_ONLY, &r, [4, 1, 1], &[4]),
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
}
