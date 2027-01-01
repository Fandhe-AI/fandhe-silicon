//! dispatch のグループの数の持ち方と、グループの数をバッファから読む dispatch の照らし・読み戻し（TASK-807・TASK-2070 のポインタ）。
//!
//! 呼び出し元は、記録の時点の `dispatch_indirect_ex`・`record_dispatch` と、投入の時の `issue_event`・`launch_transfers`。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    Binding, DispatchIndirectArgs, IndirectDispatchDecision, PipelineHandle,
    indirect_dispatch_decision, validate_indirect_args_range,
};
use fandhe_silicon_core::launch_attributes::LaunchAttributes;
use fandhe_silicon_core::memory::BufferHandle;

use super::{BACKEND, BufferMemory, CudaDevice, RecordedBuffer, transfer_range};

/// 拒否の文に前置する操作の名前。
pub(super) const OP: &str = "dispatch_indirect_ex";

/// 記録した dispatch のグループの数の持ち方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LaunchGrid {
    /// 記録の時点に決まった値。
    Direct([u32; 3]),
    /// スレッドの総数 `threads` と、それを軸ごとに切り上げたグループの数。カーネルには `threads` を渡す。
    Threads { groups: [u32; 3], threads: [u32; 3] },
    /// 投入の中で、この件を積む直前に読むバッファと開始位置（バイト）。
    Indirect { buffer: RecordedBuffer, offset: u64 },
}

impl LaunchGrid {
    /// グループの数を読むバッファ。
    pub(super) fn buffer(&self) -> Option<RecordedBuffer> {
        match self {
            Self::Direct(_) | Self::Threads { .. } => None,
            Self::Indirect { buffer, .. } => Some(*buffer),
        }
    }
}

impl From<[u32; 3]> for LaunchGrid {
    fn from(grid: [u32; 3]) -> Self {
        Self::Direct(grid)
    }
}

/// `record_dispatch` に渡す、グループの数の与え方。起動の属性は、数を直接渡すときだけ付けられる。
#[derive(Clone, Copy)]
pub(super) enum DispatchSize<'a> {
    Direct {
        dims: [u32; 3],
        attributes: &'a LaunchAttributes,
    },
    /// スレッドの総数と、それを軸ごとに切り上げたグループの数。
    Threads { groups: [u32; 3], threads: [u32; 3] },
    Indirect {
        buffer: &'a BufferHandle,
        offset: u64,
    },
}

impl DispatchSize<'_> {
    /// 記録に持たせる値。
    pub(super) fn recorded(&self) -> LaunchGrid {
        match self {
            Self::Direct { dims, .. } => LaunchGrid::Direct(*dims),
            Self::Threads { groups, threads } => LaunchGrid::Threads {
                groups: *groups,
                threads: *threads,
            },
            Self::Indirect { buffer, offset } => LaunchGrid::Indirect {
                buffer: RecordedBuffer {
                    buffer_id: buffer.__backend_id(),
                    generation: buffer.__backend_generation(),
                },
                offset: *offset,
            },
        }
    }
}

/// `InvalidArgument` の文に操作の名前を前置する。ほかの値は変えない。
pub(super) fn prefixed<T>(result: Result<T, ContractError>) -> Result<T, ContractError> {
    result.map_err(|e| match e {
        ContractError::InvalidArgument(msg) => {
            ContractError::InvalidArgument(format!("{OP}: {msg}"))
        }
        other => other,
    })
}

/// 表を引く前の照らし。device に触らない。
///
/// パイプライン・束縛・`indirect` のどれかが別の device のものなら `DeviceMismatch`。その後で、開始位置の整列と、
/// 12 バイトが `indirect.size()` に収まるかを照らす。
pub(super) fn check_indirect_dispatch_front(
    device_id: u64,
    pipeline: &PipelineHandle,
    bindings: &[Binding<'_>],
    indirect: &BufferHandle,
    offset: u64,
) -> Result<(), ContractError> {
    let mut buffers = bindings.iter().map(|b| b.buffer).chain([indirect]);
    if pipeline.__backend_device_id() != device_id
        || buffers.any(|buffer| buffer.__backend_device_id() != device_id)
    {
        return Err(ContractError::DeviceMismatch);
    }
    prefixed(validate_indirect_args_range(
        offset,
        DispatchIndirectArgs::SIZE,
        indirect.size(),
    ))
}

/// 積む途中で stream の同期を待つ件があるか。門を積む位置を決める。
#[cfg(any(test, feature = "fault-injection"))]
pub(super) fn waits_for_groups(jobs: &[super::TransferJob]) -> bool {
    jobs.iter().any(|job| {
        matches!(
            job,
            super::TransferJob::Dispatch(dispatch) if matches!(dispatch.grid, LaunchGrid::Indirect { .. })
        )
    })
}

/// 読んだバイト列を起動するグループの数に直す。0 か上限を超える次元があれば `None`（起動しない）。
fn groups_to_launch(
    bytes: &[u8],
    max_dispatch_dims: [u32; 3],
) -> Result<Option<[u32; 3]>, ContractError> {
    let bytes = bytes
        .try_into()
        .map_err(|_| ContractError::BackendFailure {
            op: "memcpy_dtoh",
            backend: BACKEND,
            detail: "the indirect arguments have an unexpected length".into(),
        })?;
    let DispatchIndirectArgs { x, y, z } = DispatchIndirectArgs::from_bytes(bytes);
    Ok(
        match indirect_dispatch_decision([x, y, z], max_dispatch_dims) {
            IndirectDispatchDecision::Run(groups) => Some(groups),
            IndirectDispatchDecision::Skip(_) => None,
        },
    )
}

impl CudaDevice {
    /// ここまでに stream に積んだ仕事の完了を待ち、`offset` からのグループの数を読む。起動しない数なら `None`。
    ///
    /// 呼ぶ側が持つ表の錠の中で呼ぶ。`transfer_into` は device の表の錠を取らない。
    pub(super) fn read_groups(
        &self,
        slice: &BufferMemory,
        offset: u64,
    ) -> Result<Option<[u32; 3]>, ContractError> {
        let (start, end) = transfer_range(offset, DispatchIndirectArgs::SIZE, slice.len() as u64)?;
        let bytes = self.transfer_into(slice, start, end, vec![0; end - start])?;
        groups_to_launch(&bytes, self.limits.max_dispatch_dims)
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;
    use fandhe_silicon_core::query_set::ResolveLedger;

    const GENERATION: u64 = 7;
    const MAX: [u32; 3] = [2_147_483_647, 65_535, 65_535];

    fn recorded(buffer_id: u64) -> RecordedBuffer {
        RecordedBuffer {
            buffer_id,
            generation: GENERATION,
        }
    }

    /// slot 0 に `bound`、グループの数に `groups` を使う記録。
    fn record(bound: u64, groups: u64) -> TransferRecord {
        let binding = DispatchBufferArg {
            slot: 0,
            buffer: recorded(bound),
            offset: 0,
            buffer_len: 64,
        };
        let grid = LaunchGrid::Indirect {
            buffer: recorded(groups),
            offset: 16,
        };
        let record = check_dispatch_record(
            super::super::run_key(5),
            &[0],
            None,
            &[binding],
            &[],
            grid,
            [8, 1, 1],
            &[],
        )
        .unwrap();
        TransferRecord::Dispatch(record)
    }

    /// 1〜3 の識別子だけが生きている表。
    fn plan(records: &[TransferRecord]) -> Result<Vec<TransferJob>, ContractError> {
        plan_transfers(
            records,
            |id| (1..=3).contains(&id).then_some((GENERATION, 64)),
            GENERATION,
        )
    }

    fn message<T: std::fmt::Debug>(result: Result<T, ContractError>) -> String {
        match result {
            Err(ContractError::InvalidArgument(msg)) => msg,
            other => panic!("expected InvalidArgument, got {other:?}"),
        }
    }

    /// グループの数のバッファは、記録と件の触るバッファに数える。束縛と同じバッファでもよい。
    #[test]
    fn the_groups_buffer_counts_as_touched() {
        for (bound, groups) in [(1, 2), (3, 3)] {
            let record = record(bound, groups);
            assert_eq!(record.buffers(), [recorded(bound), recorded(groups)]);
            let jobs = plan(&[record]).unwrap();
            assert_eq!(jobs[0].buffer_ids(), [bound, groups]);
        }
    }

    /// 投入の前に解放されたグループの数のバッファは、束縛の解放済みの後に、別の文で拒む。
    #[test]
    fn a_freed_groups_buffer_is_rejected_after_the_bindings() {
        assert_eq!(
            message(plan(&[record(1, 9)])),
            "the indirect arguments buffer was freed before submit"
        );
        assert_eq!(
            message(plan(&[record(9, 9)])),
            "a bound buffer was freed before submit (binding slot 0)"
        );
    }

    /// 閉じた門は、グループの数をバッファから読む dispatch にも当たる。
    #[test]
    fn a_closed_gate_rejects_an_indirect_dispatch() {
        let jobs = plan(&[record(1, 2)]).unwrap();
        assert_eq!(
            check_dispatch_gate(&jobs, false),
            Err(ContractError::Unsupported {
                op: "submit",
                backend: BACKEND,
            })
        );
        assert_eq!(check_dispatch_gate(&jobs, true), Ok(()));
    }

    /// 解決の完了を確かめていないバッファからは、グループの数を読ませない。
    #[test]
    fn an_unconfirmed_resolve_destination_is_rejected_as_the_groups_buffer() {
        let jobs = plan(&[record(1, 2)]).unwrap();
        let mut ledger = ResolveLedger::new();
        assert_eq!(query::check_submission_resolves(&jobs, &ledger), Ok(()));
        ledger.register_resolve(2, 1);
        message(query::check_submission_resolves(&jobs, &ledger));
    }

    /// 門を後ろに積むのは、グループの数をバッファから読む dispatch がある列だけ。
    #[test]
    fn only_an_indirect_dispatch_waits_for_its_groups() {
        let clear = TransferRecord::Clear {
            buffer: recorded(1),
            offset: 0,
            size: 4,
        };
        let direct = check_dispatch_record(
            super::super::run_key(5),
            &[],
            None,
            &[],
            &[],
            [1, 1, 1],
            [1, 1, 1],
            &[],
        );
        let direct = TransferRecord::Dispatch(direct.unwrap());
        let without = plan(&[clear.clone(), direct]).unwrap();
        assert!(!waits_for_groups(&without));
        assert!(!waits_for_groups(&[]));
        assert!(waits_for_groups(&plan(&[clear, record(1, 2)]).unwrap()));
    }

    /// 上限ちょうどまでは読んだ数で起動し、0 か上限を 1 でも超える次元があれば起動しない。長さの違う列は失敗。
    #[test]
    fn zero_or_too_many_groups_launch_nothing() {
        let read = |x, y, z| groups_to_launch(&DispatchIndirectArgs { x, y, z }.to_bytes(), MAX);
        assert_eq!(read(3, 5, 7), Ok(Some([3, 5, 7])));
        assert_eq!(read(MAX[0], MAX[1], MAX[2]), Ok(Some(MAX)));
        for [x, y, z] in [
            [0, 1, 1],
            [1, 0, 1],
            [1, 1, 0],
            [MAX[0] + 1, 1, 1],
            [1, MAX[1] + 1, 1],
            [1, 1, MAX[2] + 1],
            [0, u32::MAX, 1],
        ] {
            assert_eq!(read(x, y, z), Ok(None), "{x} {y} {z}");
        }
        assert!(matches!(
            groups_to_launch(&[0; 11], MAX),
            Err(ContractError::BackendFailure { .. })
        ));
    }

    /// 別の device の拒否は、整列・範囲より先。整列は範囲より先。末尾ちょうどの 12 バイトは通る。
    #[test]
    fn the_front_checks_the_devices_then_the_alignment_then_the_range() {
        let buffer = |device, size| {
            BufferHandle::__backend_new(GENERATION, 1, device, size, BufferUsage::INDIRECT)
        };
        let (own, foreign) = (buffer(4, 32), buffer(8, 32));
        let check = |pipeline: u64, bound: &BufferHandle, groups: &BufferHandle, offset| {
            check_indirect_dispatch_front(
                4,
                &PipelineHandle::__backend_new(1, pipeline),
                &[Binding::new(0, bound, 0)],
                groups,
                offset,
            )
        };
        for (pipeline, bound, groups) in [(8, &own, &own), (4, &foreign, &own), (4, &own, &foreign)]
        {
            assert_eq!(
                check(pipeline, bound, groups, 3),
                Err(ContractError::DeviceMismatch)
            );
        }
        for offset in [0, 4, 20] {
            assert_eq!(check(4, &own, &own, offset), Ok(()), "{offset}");
        }
        for offset in [1, 21, 22, 23, u64::MAX] {
            assert_eq!(
                message(check(4, &own, &own, offset)),
                format!("{OP}: indirect args offset ({offset}) is not a multiple of 4")
            );
        }
        for offset in [24, 32, u64::MAX - 3] {
            let msg = message(check(4, &own, &own, offset));
            assert!(msg.starts_with(&format!("{OP}: buffer range end")), "{msg}");
        }
        let msg = message(check(4, &own, &buffer(4, 11), 0));
        assert!(msg.contains("exceeds allocation length"), "{msg}");
    }
}
