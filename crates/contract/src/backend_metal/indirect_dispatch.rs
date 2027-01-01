//! グループの数をバッファから読む dispatch の、記録の値と記録の時点の照らし（TASK-777 のポインタ）。
//!
//! 呼び出し元は `MetalDevice` の `record_dispatch` と、投入の時の `prepare_groups`。Objective-C の型を持たず、device に触らない。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    Binding, DispatchIndirectArgs, PipelineHandle, validate_indirect_args_range,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, UsageRole, validate_usage_for_role};

use super::RecordedBuffer;

/// エラーに載せる操作の名前。
const OP: &str = "dispatch_indirect_ex";

/// 記録した dispatch のグループの数の持ち方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DispatchGrid {
    /// 記録の時点に決まった値。
    Direct([u32; 3]),
    /// GPU が dispatch の開始の直前に読むバッファと開始位置（バイト）。
    Indirect { buffer: RecordedBuffer, offset: u64 },
}

impl DispatchGrid {
    /// グループの数を読むバッファ。
    pub(super) fn buffer(&self) -> Option<RecordedBuffer> {
        match self {
            Self::Direct(_) => None,
            Self::Indirect { buffer, .. } => Some(*buffer),
        }
    }
}

/// `record_dispatch` に渡す、グループの数の与え方。
#[derive(Clone, Copy)]
pub(super) enum DispatchSize<'a> {
    Direct([u32; 3]),
    Indirect {
        buffer: &'a BufferHandle,
        offset: u64,
    },
}

impl<'a> DispatchSize<'a> {
    /// グループの数を読むバッファ。
    pub(super) fn buffer(&self) -> Option<&'a BufferHandle> {
        match self {
            Self::Direct(_) => None,
            Self::Indirect { buffer, .. } => Some(buffer),
        }
    }

    /// `check_dispatch_args` に渡す `dispatch_dims`。
    ///
    /// バッファから読む数は記録の時点には決まらないので、0 と上限の検査に当たらない `[1, 1, 1]` を渡す。
    pub(super) fn dims_to_check(&self) -> [u32; 3] {
        match self {
            Self::Direct(dims) => *dims,
            Self::Indirect { .. } => [1, 1, 1],
        }
    }

    /// 記録に持たせる値。
    pub(super) fn recorded(&self) -> DispatchGrid {
        match self {
            Self::Direct(dims) => DispatchGrid::Direct(*dims),
            Self::Indirect { buffer, offset } => DispatchGrid::Indirect {
                buffer: RecordedBuffer {
                    buffer_id: buffer.__backend_id(),
                    generation: buffer.__backend_generation(),
                },
                offset: *offset,
            },
        }
    }
}

/// 表を引く前の照らし。グループの数を直接渡す dispatch では何も照らさない。
///
/// 順は、`max_dispatch_dims` のどの次元も `u32::MAX` か（違えば `Unsupported`）、パイプライン・束縛・`indirect` がこの device の
/// ものか（違えば `DeviceMismatch`）、開始位置が 4 の倍数か、12 バイトが `indirect.size()` に収まるか（どちらも `InvalidArgument`）。
/// GPU が読む数は CPU からは上限と比べられないので、`u32` の値が超えられる上限の device では記録しない。
pub(super) fn check_indirect_front(
    device_id: u64,
    max_dispatch_dims: [u32; 3],
    pipeline: &PipelineHandle,
    bindings: &[Binding<'_>],
    size: &DispatchSize<'_>,
) -> Result<(), ContractError> {
    let DispatchSize::Indirect { buffer, offset } = size else {
        return Ok(());
    };
    if max_dispatch_dims != [u32::MAX; 3] {
        return Err(ContractError::Unsupported {
            op: OP,
            backend: BackendKind::Metal,
        });
    }
    let mut buffers = bindings.iter().map(|b| b.buffer).chain([*buffer]);
    if pipeline.__backend_device_id() != device_id
        || buffers.any(|buffer| buffer.__backend_device_id() != device_id)
    {
        return Err(ContractError::DeviceMismatch);
    }
    prefixed(validate_indirect_args_range(
        *offset,
        DispatchIndirectArgs::SIZE,
        buffer.size(),
    ))
}

/// 確保のときの用途の記録に `INDIRECT` が無ければ `InvalidArgument`。
pub(super) fn check_indirect_usage(usage: BufferUsage) -> Result<(), ContractError> {
    prefixed(validate_usage_for_role(usage, UsageRole::IndirectArguments))
}

/// 投入の前に `indirect` が解放されていたときの値。
pub(super) fn freed_before_submit() -> ContractError {
    ContractError::InvalidArgument("the indirect arguments buffer was freed before submit".into())
}

/// `InvalidArgument` の文に操作の名前を前置する。ほかの値は変えない。
fn prefixed(result: Result<(), ContractError>) -> Result<(), ContractError> {
    result.map_err(|e| match e {
        ContractError::InvalidArgument(msg) => {
            ContractError::InvalidArgument(format!("{OP}: {msg}"))
        }
        other => other,
    })
}

#[cfg(test)]
mod tests {
    use super::super::{
        DispatchRecord, RecordSegment, RecordedBinding, check_recorded_buffers,
        check_submission_resolves, only_buffer_copies_and_clears, touched_buffer_ids,
    };
    use super::*;
    use fandhe_silicon_core::query_set::ResolveLedger;

    const GENERATION: u64 = 7;
    const DEVICE: u64 = 4;
    const NO_LIMIT: [u32; 3] = [u32::MAX; 3];

    /// slot 0 に `bound`、グループの数に `groups` を使う記録。
    fn record(bound: u64, groups: u64, generation: u64) -> DispatchRecord {
        DispatchRecord {
            pipeline: 1,
            #[cfg(feature = "hot-reload")]
            artifact: super::super::pipeline_artifacts::artifact_numbers::<1>()[0],
            bindings: vec![RecordedBinding {
                slot: 0,
                buffer_id: bound,
                generation: GENERATION,
                offset: 0,
                passed: true,
            }],
            constants: Vec::new(),
            grid: DispatchGrid::Indirect {
                buffer: RecordedBuffer {
                    buffer_id: groups,
                    generation,
                },
                offset: 16,
            },
            threads_per_threadgroup: [1, 1, 1],
            threadgroup_memory: Vec::new(),
        }
    }

    fn submission(record: DispatchRecord) -> Vec<Vec<RecordSegment>> {
        vec![vec![RecordSegment::Compute(vec![record])]]
    }

    fn handle(device: u64, size: u64) -> BufferHandle {
        BufferHandle::__backend_new(GENERATION, 1, device, size, BufferUsage::INDIRECT)
    }

    fn message(result: Result<(), ContractError>) -> String {
        match result {
            Err(ContractError::InvalidArgument(msg)) => msg,
            other => panic!("expected InvalidArgument, got {other:?}"),
        }
    }

    /// グループの数のバッファは、束縛の後に、触るバッファに数える。束縛と同じバッファは 1 回だけ。
    #[test]
    fn the_groups_buffer_counts_as_touched() {
        let touched =
            |bound, groups| touched_buffer_ids(&submission(record(bound, groups, GENERATION)));
        assert_eq!(touched(1, 2), [1, 2]);
        assert_eq!(touched(3, 3), [3]);
    }

    /// 解放済み・表の世代違い・device の世代違いのグループの数のバッファは、束縛の照らしの後に、別の文で拒む。
    #[test]
    fn a_freed_or_stale_groups_buffer_is_rejected_after_the_bindings() {
        let check = |record, current| {
            let lookup = |id| (id <= 3).then_some(GENERATION);
            check_recorded_buffers(&[vec![record]], lookup, current)
        };
        assert_eq!(check(record(1, 2, GENERATION), GENERATION), Ok(()));
        let freed = "the indirect arguments buffer was freed before submit";
        assert_eq!(message(check(record(1, 9, GENERATION), GENERATION)), freed);
        assert_eq!(
            message(check(record(1, 2, GENERATION - 1), GENERATION)),
            freed
        );
        let bound = "a bound buffer was freed before submit (binding slot 0)";
        assert_eq!(message(check(record(9, 9, GENERATION), GENERATION)), bound);
        let mut unbound = record(1, 2, GENERATION);
        unbound.bindings.clear();
        assert_eq!(message(check(unbound, GENERATION + 1)), freed);
    }

    /// 解決の完了を確かめていないバッファからは、グループの数を読ませない。
    #[test]
    fn an_unconfirmed_resolve_destination_is_rejected_as_the_groups_buffer() {
        let groups = submission(record(1, 2, GENERATION));
        let mut ledger = ResolveLedger::new();
        assert_eq!(check_submission_resolves(&groups, &ledger), Ok(vec![]));
        ledger.register_resolve(2, 1);
        message(check_submission_resolves(&groups, &ledger).map(|_| ()));
    }

    /// 製品のビルドの投入の門は、グループの数をバッファから読む dispatch を通さない。
    #[test]
    fn the_product_gate_does_not_pass_an_indirect_dispatch() {
        let groups = submission(record(1, 2, GENERATION));
        assert!(!only_buffer_copies_and_clears(&groups));
    }

    /// 上限のある device、別の device、整列、範囲の順に当たる。末尾ちょうどの 12 バイトは通る。
    #[test]
    fn the_front_checks_the_limit_the_devices_the_alignment_then_the_range() {
        let (own, foreign) = (handle(DEVICE, 32), handle(8, 32));
        let check = |max, pipeline, bound: &BufferHandle, buffer: &BufferHandle, offset| {
            check_indirect_front(
                DEVICE,
                max,
                &PipelineHandle::__backend_new(1, pipeline),
                &[Binding::new(0, bound, 0)],
                &DispatchSize::Indirect { buffer, offset },
            )
        };
        for axis in 0..3 {
            let mut max = NO_LIMIT;
            max[axis] -= 1;
            assert_eq!(
                check(max, 8, &foreign, &foreign, 3),
                Err(ContractError::Unsupported {
                    op: OP,
                    backend: BackendKind::Metal,
                })
            );
        }
        for (pipeline, bound, buffer) in [
            (8, &own, &own),
            (DEVICE, &foreign, &own),
            (DEVICE, &own, &foreign),
        ] {
            assert_eq!(
                check(NO_LIMIT, pipeline, bound, buffer, 3),
                Err(ContractError::DeviceMismatch)
            );
        }
        let at = |buffer: &BufferHandle, offset| check(NO_LIMIT, DEVICE, &own, buffer, offset);
        for offset in [0, 4, 20] {
            assert_eq!(at(&own, offset), Ok(()), "{offset}");
        }
        for offset in [1, 21, 22, 23, u64::MAX] {
            assert_eq!(
                message(at(&own, offset)),
                format!("{OP}: indirect args offset ({offset}) is not a multiple of 4")
            );
        }
        for offset in [24, 32, u64::MAX - 3] {
            let msg = message(at(&own, offset));
            assert!(msg.starts_with(&format!("{OP}: buffer range end")), "{msg}");
        }
        let msg = message(at(&handle(DEVICE, 11), 0));
        assert!(msg.contains("exceeds allocation length"), "{msg}");
    }

    /// 数を直接渡す dispatch は表を引く前の照らしに当たらず、値はそのまま検査と記録に渡る。
    #[test]
    fn a_direct_dispatch_keeps_its_groups_and_skips_the_front() {
        let size = DispatchSize::Direct([0, 5, 7]);
        let foreign = PipelineHandle::__backend_new(1, DEVICE + 1);
        assert_eq!(
            check_indirect_front(DEVICE, [4, 4, 4], &foreign, &[], &size),
            Ok(())
        );
        assert_eq!(size.dims_to_check(), [0, 5, 7]);
        assert_eq!(size.recorded(), DispatchGrid::Direct([0, 5, 7]));
        assert!(size.buffer().is_none());
        assert_eq!(size.recorded().buffer(), None);
    }

    /// バッファから読む数は、引数の値の検査では 1 と見なし、記録にはバッファの識別子・世代と開始位置を持たせる。
    #[test]
    fn an_indirect_size_records_the_buffer_and_checks_one_group() {
        let buffer = handle(DEVICE, 32);
        let size = DispatchSize::Indirect {
            buffer: &buffer,
            offset: 20,
        };
        assert_eq!(size.dims_to_check(), [1, 1, 1]);
        assert!(size.buffer().is_some_and(|b| std::ptr::eq(b, &buffer)));
        let recorded = RecordedBuffer {
            buffer_id: buffer.__backend_id(),
            generation: GENERATION,
        };
        assert_eq!(size.recorded().buffer(), Some(recorded));
        assert_eq!(
            size.recorded(),
            DispatchGrid::Indirect {
                buffer: recorded,
                offset: 20,
            }
        );
    }

    /// グループの数のバッファには `INDIRECT` の用途が要る。
    #[test]
    fn the_groups_buffer_needs_the_indirect_usage() {
        assert_eq!(check_indirect_usage(BufferUsage::INDIRECT), Ok(()));
        let msg = message(check_indirect_usage(BufferUsage::STORAGE));
        assert!(msg.starts_with(OP) && msg.contains("INDIRECT"), "{msg}");
    }
}
