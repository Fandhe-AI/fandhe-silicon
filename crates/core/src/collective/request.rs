//! 集合通信 1 回分の要求の型と、1 つの参加者の要求だけで決まる検査（TASK-1802）。

use super::CollectiveParticipant;
use crate::error::ContractError;
use crate::execution::DType;
use crate::memory::{BufferHandle, validate_buffer_range};

/// 位置と大きさの単位のバイト数。
const ALIGNMENT: u64 = 4;

/// 要素ごとに合わせる演算。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReduceOp {
    /// 和。整数は 2 の補数で折り返す。
    Sum,
    /// 和を参加者の数で割った値。
    Mean,
    /// 最大。
    Max,
    /// 最小。
    Min,
}

/// 参加者が渡すバッファの範囲（バイト）。
#[derive(Debug, Clone, Copy)]
pub struct CollectiveRange<'a> {
    /// 対象のバッファ。
    pub buffer: &'a BufferHandle,
    /// 先頭の位置。4 の倍数。
    pub offset: u64,
    /// 大きさ。0 でない 4 の倍数。
    pub size: u64,
}

/// 1 つの参加者の要求。
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum CollectiveRequest<'a> {
    /// 全部の参加者の範囲を要素ごとに合わせ、結果で全部の範囲を書き換える。
    AllReduce {
        /// 入力で、結果の書き込み先。
        range: CollectiveRange<'a>,
        /// 要素の型。
        dtype: DType,
        /// 合わせる演算。
        op: ReduceOp,
    },
    /// 全部の参加者の入力を rank の順に並べ、全部の出力へ書く。
    AllGather {
        /// 入力。
        input: CollectiveRange<'a>,
        /// 出力。大きさは入力 × 参加者の数。
        output: CollectiveRange<'a>,
    },
    /// 全部の参加者の入力の和を等分し、rank の順の区間を各出力へ書く。
    ReduceScatter {
        /// 入力。
        input: CollectiveRange<'a>,
        /// 出力。大きさは入力 ÷ 参加者の数。
        output: CollectiveRange<'a>,
        /// 要素の型。
        dtype: DType,
    },
    /// `source` の範囲の内容で、ほかの参加者の範囲を書き換える。
    CopyFromRank {
        /// `source` では読む範囲、ほかの rank では書き換える範囲。
        range: CollectiveRange<'a>,
        /// 送り元の rank。
        source: u32,
    },
    /// 範囲の内容を `to` へ送る。相手の `Receive` と、2 つの rank の組の中で投入の順にそろう。
    Send {
        /// 読む範囲。
        range: CollectiveRange<'a>,
        /// 送り先の rank。
        to: u32,
    },
    /// `from` が送る内容で範囲を書き換える。
    Receive {
        /// 書き換える範囲。大きさは送る側と同じ。
        range: CollectiveRange<'a>,
        /// 送り元の rank。
        from: u32,
    },
}

/// 背後実装の記録にあるバッファの事実。
#[doc(hidden)]
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct __BackendCollectiveBuffer {
    /// 確保した大きさ（バイト）。
    pub byte_len: u64,
    /// group の中で、同じ実体を指すときだけ等しい値。
    pub allocation: (u64, u64),
}

/// 検査を通った要求の種類。
#[derive(Debug, Clone, Copy)]
pub(super) enum Call {
    /// 全部の参加者でそろえる。
    Group(Shape),
    /// 送り元と送り先の 2 つでそろえる。
    Pair { peer: u32, size: u64, sends: bool },
}

/// 参加者の間でそろっていなければならない値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shape {
    AllReduce {
        size: u64,
        dtype: DType,
        op: ReduceOp,
    },
    AllGather {
        size: u64,
    },
    ReduceScatter {
        size: u64,
        dtype: DType,
    },
    CopyFromRank {
        size: u64,
        source: u32,
    },
}

impl Shape {
    pub(super) fn op_name(self) -> &'static str {
        match self {
            Self::AllReduce { .. } => "all_reduce",
            Self::AllGather { .. } => "all_gather",
            Self::ReduceScatter { .. } => "reduce_scatter",
            Self::CopyFromRank { .. } => "copy_from_rank",
        }
    }
}

/// 実体の中の半開区間。
#[derive(Debug, Clone, Copy)]
pub(super) struct Extent {
    allocation: (u64, u64),
    start: u64,
    end: u64,
}

impl Extent {
    pub(super) fn overlaps(&self, other: &Self) -> bool {
        self.allocation == other.allocation && self.start < other.end && other.start < self.end
    }
}

/// 検査を通った要求。
pub(super) struct Checked<'a> {
    pub(super) call: Call,
    pub(super) buffers: Vec<&'a BufferHandle>,
    pub(super) extents: Vec<Extent>,
}

pub(super) fn invalid(reason: impl core::fmt::Display) -> ContractError {
    ContractError::InvalidArgument(format!("collective request: {reason}"))
}

/// `resolve` は、参加者の device の記録でハンドルを引く。
pub(super) fn check<'a>(
    participant: &CollectiveParticipant<'_, '_>,
    request: &CollectiveRequest<'a>,
    resolve: &dyn Fn(&BufferHandle) -> Result<__BackendCollectiveBuffer, ContractError>,
) -> Result<Checked<'a>, ContractError> {
    let count = u64::from(participant.group_size());
    let (call, ranges) = match *request {
        CollectiveRequest::AllReduce { range, dtype, op } => {
            check_dtype(dtype, op)?;
            let size = range.size;
            (
                Call::Group(Shape::AllReduce { size, dtype, op }),
                vec![range],
            )
        }
        CollectiveRequest::AllGather { input, output } => {
            check_size(&input)?;
            if input.size.checked_mul(count) != Some(output.size) {
                return Err(invalid("output size is not input size times group size"));
            }
            let size = input.size;
            (Call::Group(Shape::AllGather { size }), vec![input, output])
        }
        CollectiveRequest::ReduceScatter {
            input,
            output,
            dtype,
        } => {
            check_dtype(dtype, ReduceOp::Sum)?;
            check_size(&input)?;
            if !(input.size / dtype.byte_size()).is_multiple_of(count) {
                return Err(invalid("element count is not divisible by group size"));
            }
            if input.size / count != output.size {
                return Err(invalid(
                    "output size is not input size divided by group size",
                ));
            }
            let size = input.size;
            (
                Call::Group(Shape::ReduceScatter { size, dtype }),
                vec![input, output],
            )
        }
        CollectiveRequest::CopyFromRank { range, source } => {
            if source >= participant.group_size() {
                return Err(invalid("source rank is not less than group size"));
            }
            let size = range.size;
            (
                Call::Group(Shape::CopyFromRank { size, source }),
                vec![range],
            )
        }
        CollectiveRequest::Send { range, to } => {
            (pair(participant, to, &range, true)?, vec![range])
        }
        CollectiveRequest::Receive { range, from } => {
            (pair(participant, from, &range, false)?, vec![range])
        }
    };
    let extents = ranges
        .iter()
        .map(|range| resolve_range(range, resolve))
        .collect::<Result<Vec<_>, _>>()?;
    if let [input, output] = extents.as_slice()
        && input.overlaps(output)
    {
        return Err(invalid("input and output ranges overlap"));
    }
    Ok(Checked {
        call,
        buffers: ranges.iter().map(|range| range.buffer).collect(),
        extents,
    })
}

fn pair(
    participant: &CollectiveParticipant<'_, '_>,
    peer: u32,
    range: &CollectiveRange<'_>,
    sends: bool,
) -> Result<Call, ContractError> {
    if peer >= participant.group_size() {
        return Err(invalid("peer rank is not less than group size"));
    }
    if peer == participant.rank() {
        return Err(invalid("peer rank is the caller's own rank"));
    }
    Ok(Call::Pair {
        peer,
        size: range.size,
        sends,
    })
}

fn check_dtype(dtype: DType, op: ReduceOp) -> Result<(), ContractError> {
    let accepted = match dtype {
        DType::F32 | DType::F16 => true,
        DType::U32 | DType::I32 => op != ReduceOp::Mean,
        DType::Bool => false,
    };
    if accepted {
        Ok(())
    } else {
        Err(invalid(format_args!("{op:?} does not accept {dtype:?}")))
    }
}

fn check_size(range: &CollectiveRange<'_>) -> Result<(), ContractError> {
    if range.size == 0 {
        return Err(invalid("range size must not be zero"));
    }
    if !range.size.is_multiple_of(ALIGNMENT) || !range.offset.is_multiple_of(ALIGNMENT) {
        return Err(invalid("range offset and size must be multiples of 4"));
    }
    Ok(())
}

fn resolve_range(
    range: &CollectiveRange<'_>,
    resolve: &dyn Fn(&BufferHandle) -> Result<__BackendCollectiveBuffer, ContractError>,
) -> Result<Extent, ContractError> {
    check_size(range)?;
    let buffer = resolve(range.buffer)?;
    validate_buffer_range(range.offset, range.size, buffer.byte_len)?;
    Ok(Extent {
        allocation: buffer.allocation,
        start: range.offset,
        // 上の検査が和のあふれを拒んでいる。
        end: range.offset + range.size,
    })
}
