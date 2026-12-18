//! device に依らない仮想 allocator（TASK-1799 のポインタ）。
//!
//! 大きさだけを持つ区画から範囲の位置を計算する純粋な値で、メモリは確保しない。
//! 内部に錠を持たず、操作は `&mut self` で行う。

use std::sync::atomic::{AtomicU64, Ordering};

use super::range_set::{RangeSet, ReturnOrder};
use crate::error::ContractError;

/// 仮想 allocator の方針。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VirtualStrategy {
    /// 任意の順で戻せる。位置の低い空きから合うものを取る。
    General,
    /// 下端と上端から積む。各端で最後に取った範囲から戻る。
    Linear,
}

/// 範囲を取る端。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VirtualEnd {
    /// 下端（位置の低い側）から取る。
    Lower,
    /// 上端（位置の高い側）から取る。`Linear` だけが受ける。
    Upper,
}

static NEXT_BLOCK_ID: AtomicU64 = AtomicU64::new(1);

/// 仮想 allocator の区画。
///
/// ```
/// use fandhe_silicon_core::memory::{VirtualBlock, VirtualEnd, VirtualStrategy};
///
/// let mut block = VirtualBlock::new(256, VirtualStrategy::General)?;
/// let first = block.allocate(64, 16, VirtualEnd::Lower)?;
/// let second = block.allocate(64, 16, VirtualEnd::Lower)?;
/// assert_eq!((first.offset(), second.offset()), (0, 64));
/// block.free(first).map_err(|(e, _)| e)?;
/// assert_eq!(block.allocate(64, 16, VirtualEnd::Lower)?.offset(), 0);
/// # Ok::<(), fandhe_silicon_core::error::ContractError>(())
/// ```
///
/// 線形の方針では上端からも取れる。
///
/// ```
/// use fandhe_silicon_core::memory::{VirtualBlock, VirtualEnd, VirtualStrategy};
///
/// let mut block = VirtualBlock::new(256, VirtualStrategy::Linear)?;
/// let lower = block.allocate(64, 1, VirtualEnd::Lower)?;
/// let upper = block.allocate(64, 1, VirtualEnd::Upper)?;
/// assert_eq!((lower.offset(), upper.offset()), (0, 192));
/// # Ok::<(), fandhe_silicon_core::error::ContractError>(())
/// ```
#[derive(Debug)]
pub struct VirtualBlock {
    id: u64,
    byte_len: u64,
    strategy: VirtualStrategy,
    set: RangeSet,
}

impl VirtualBlock {
    /// 区画を作る。`byte_len` が 0 なら `InvalidArgument`。
    pub fn new(byte_len: u64, strategy: VirtualStrategy) -> Result<Self, ContractError> {
        if byte_len == 0 {
            return Err(ContractError::InvalidArgument(
                "range table size must not be zero".to_string(),
            ));
        }
        let order = match strategy {
            VirtualStrategy::General => ReturnOrder::FirstFit,
            VirtualStrategy::Linear => ReturnOrder::Stack,
        };
        Ok(Self {
            id: NEXT_BLOCK_ID.fetch_add(1, Ordering::Relaxed),
            byte_len,
            strategy,
            set: RangeSet::new(byte_len, order),
        })
    }

    /// 区画の大きさ。
    #[must_use]
    pub fn byte_len(&self) -> u64 {
        self.byte_len
    }

    /// 区画の方針。
    #[must_use]
    pub fn strategy(&self) -> VirtualStrategy {
        self.strategy
    }

    /// 範囲を 1 つ取る。誤りのときは状態を変えない。
    ///
    /// `General` で `Upper` を渡すと `InvalidArgument`。入る場所が無ければ `AllocationFailed`。
    pub fn allocate(
        &mut self,
        byte_len: u64,
        alignment: u64,
        end: VirtualEnd,
    ) -> Result<VirtualAllocation, ContractError> {
        let (id, offset) = match end {
            VirtualEnd::Lower => self.set.allocate(byte_len, alignment)?,
            VirtualEnd::Upper => self.set.allocate_upper(byte_len, alignment)?,
        };
        Ok(VirtualAllocation {
            block: self.id,
            id,
            offset,
            size: byte_len,
        })
    }

    /// 範囲を戻す。別の区画の値は `InvalidArgument` で、状態を変えず値を一緒に返す。
    ///
    /// `General` は直ちに空きに戻る。`Linear` は各端で最後に取った範囲から順がそろった分だけ戻る。
    pub fn free(
        &mut self,
        allocation: VirtualAllocation,
    ) -> Result<(), (ContractError, VirtualAllocation)> {
        if allocation.block != self.id {
            return Err((foreign(), allocation));
        }
        match self.set.free(allocation.id) {
            Ok(()) => Ok(()),
            Err(e) => Err((e, allocation)),
        }
    }
}

fn foreign() -> ContractError {
    ContractError::InvalidArgument("range belongs to another table".to_string())
}

/// 仮想 allocator から取った範囲。複製できない。
///
/// ```compile_fail,E0599
/// use fandhe_silicon_core::memory::{VirtualBlock, VirtualEnd, VirtualStrategy};
///
/// let mut block = VirtualBlock::new(64, VirtualStrategy::General).unwrap();
/// let allocation = block.allocate(16, 1, VirtualEnd::Lower).unwrap();
/// let _copy = allocation.clone();
/// ```
///
/// 位置と大きさは読める。
///
/// ```
/// use fandhe_silicon_core::memory::{VirtualBlock, VirtualEnd, VirtualStrategy};
///
/// let mut block = VirtualBlock::new(64, VirtualStrategy::General)?;
/// let allocation = block.allocate(16, 1, VirtualEnd::Lower)?;
/// assert_eq!((allocation.offset(), allocation.size()), (0, 16));
/// # Ok::<(), fandhe_silicon_core::error::ContractError>(())
/// ```
#[derive(Debug)]
pub struct VirtualAllocation {
    block: u64,
    id: u64,
    offset: u64,
    size: u64,
}

impl VirtualAllocation {
    /// 区画の中の位置。
    #[must_use]
    pub fn offset(&self) -> u64 {
        self.offset
    }

    /// 範囲の大きさ。
    #[must_use]
    pub fn size(&self) -> u64 {
        self.size
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn general_rejects_upper_without_changing_state() {
        let mut block = VirtualBlock::new(256, VirtualStrategy::General).unwrap();
        let err = block.allocate(64, 1, VirtualEnd::Upper).unwrap_err();
        assert!(matches!(err, ContractError::InvalidArgument(_)));
        assert_eq!(
            block.allocate(64, 1, VirtualEnd::Lower).unwrap().offset(),
            0
        );
    }

    #[test]
    fn free_of_another_block_is_rejected_and_returned() {
        let mut a = VirtualBlock::new(256, VirtualStrategy::General).unwrap();
        let mut b = VirtualBlock::new(256, VirtualStrategy::General).unwrap();
        let allocation = a.allocate(64, 1, VirtualEnd::Lower).unwrap();
        let (err, allocation) = b.free(allocation).unwrap_err();
        assert!(matches!(err, ContractError::InvalidArgument(_)));
        a.free(allocation).map_err(|(e, _)| e).unwrap();
        assert_eq!(a.allocate(64, 1, VirtualEnd::Lower).unwrap().offset(), 0);
    }

    fn lin(len: u64) -> VirtualBlock {
        VirtualBlock::new(len, VirtualStrategy::Linear).unwrap()
    }

    fn failed(r: Result<VirtualAllocation, ContractError>) -> bool {
        matches!(r, Err(ContractError::AllocationFailed { .. }))
    }

    #[test]
    fn linear_ends_do_not_cross() {
        let mut block = lin(128);
        let _lower = block.allocate(64, 1, VirtualEnd::Lower).unwrap();
        let _upper = block.allocate(48, 1, VirtualEnd::Upper).unwrap();
        assert!(failed(block.allocate(17, 1, VirtualEnd::Lower)));
        assert!(failed(block.allocate(17, 1, VirtualEnd::Upper)));
        let last = block.allocate(16, 1, VirtualEnd::Lower).unwrap();
        assert_eq!(last.offset(), 64);
    }

    #[test]
    fn linear_lower_free_waits_for_order() {
        let mut block = lin(128);
        let a = block.allocate(64, 1, VirtualEnd::Lower).unwrap();
        let b = block.allocate(64, 1, VirtualEnd::Lower).unwrap();
        block.free(a).map_err(|(e, _)| e).unwrap();
        assert!(failed(block.allocate(64, 1, VirtualEnd::Lower)));
        block.free(b).map_err(|(e, _)| e).unwrap();
        assert_eq!(
            block.allocate(128, 1, VirtualEnd::Lower).unwrap().offset(),
            0
        );
    }

    #[test]
    fn linear_upper_free_waits_for_order() {
        let mut block = lin(128);
        let outer = block.allocate(32, 1, VirtualEnd::Upper).unwrap();
        let inner = block.allocate(32, 1, VirtualEnd::Upper).unwrap();
        assert_eq!((outer.offset(), inner.offset()), (96, 64));
        block.free(outer).map_err(|(e, _)| e).unwrap();
        assert!(failed(block.allocate(65, 1, VirtualEnd::Lower)));
        block.free(inner).map_err(|(e, _)| e).unwrap();
        assert_eq!(
            block.allocate(128, 1, VirtualEnd::Lower).unwrap().offset(),
            0
        );
    }

    #[test]
    fn linear_upper_free_in_stack_order_returns_at_once() {
        let mut block = lin(128);
        let outer = block.allocate(32, 1, VirtualEnd::Upper).unwrap();
        let inner = block.allocate(32, 1, VirtualEnd::Upper).unwrap();
        block.free(inner).map_err(|(e, _)| e).unwrap();
        assert_eq!(
            block.allocate(32, 1, VirtualEnd::Upper).unwrap().offset(),
            64
        );
        assert_eq!(outer.offset(), 96);
    }

    #[test]
    fn general_free_merges_neighbors() {
        let mut block = VirtualBlock::new(192, VirtualStrategy::General).unwrap();
        let a = block.allocate(64, 1, VirtualEnd::Lower).unwrap();
        let b = block.allocate(64, 1, VirtualEnd::Lower).unwrap();
        let _c = block.allocate(64, 1, VirtualEnd::Lower).unwrap();
        block.free(b).map_err(|(e, _)| e).unwrap();
        block.free(a).map_err(|(e, _)| e).unwrap();
        assert_eq!(
            block.allocate(128, 1, VirtualEnd::Lower).unwrap().offset(),
            0
        );
    }

    #[test]
    fn upper_offset_is_aligned_down() {
        let mut block = lin(100);
        let upper = block.allocate(10, 16, VirtualEnd::Upper).unwrap();
        assert_eq!(upper.offset(), 80);
        assert_eq!(upper.size(), 10);
    }

    #[test]
    fn invalid_arguments_are_rejected_on_both_ends() {
        let mut block = lin(64);
        for end in [VirtualEnd::Lower, VirtualEnd::Upper] {
            for (len, align) in [(0, 1), (8, 0), (8, 3)] {
                let err = block.allocate(len, align, end).unwrap_err();
                assert!(matches!(err, ContractError::InvalidArgument(_)));
            }
        }
        assert!(matches!(
            VirtualBlock::new(0, VirtualStrategy::General),
            Err(ContractError::InvalidArgument(_))
        ));
        assert_eq!(
            block.allocate(64, 1, VirtualEnd::Lower).unwrap().offset(),
            0
        );
    }
}
