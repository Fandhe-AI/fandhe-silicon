//! 割り当ての報告と照らしを外の crate から公開のパスだけで確かめる試験（TASK-1455。feature なしで動く）。

use fandhe_silicon_core::allocator_report::{
    AllocationReport, AllocatorReport, MemoryBlockReport, check_allocator_report,
};
use fandhe_silicon_core::error::ContractError;

const OUTSIDE: &str = "allocation refers to a block outside the report";
const MISMATCH: &str = "block used size does not match its allocations";
const EXCEEDS: &str = "block used size exceeds the block size";

const VALUES: [u64; 4] = [0, 1, 2, u64::MAX];
const BLOCK_INDEXES: [usize; 3] = [0, 1, 2];

/// 長さ 0〜2 の並びを、要素の候補の全部の組で作る。
fn sequences<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    let mut out = vec![Vec::new()];
    for a in items {
        out.push(vec![a.clone()]);
        for b in items {
            out.push(vec![a.clone(), b.clone()]);
        }
    }
    out
}

/// 製品の関数を使わず `u128` で素朴に照らす模型。期待する文言の頭を返す。
fn model(allocs: &[(u64, usize)], blocks: &[(u64, u64)]) -> Option<&'static str> {
    if allocs.iter().any(|&(_, block)| block >= blocks.len()) {
        return Some(OUTSIDE);
    }
    for (i, &(_, used)) in blocks.iter().enumerate() {
        let sum: u128 = allocs
            .iter()
            .filter(|&&(_, block)| block == i)
            .map(|&(size, _)| u128::from(size))
            .sum();
        if u128::from(used) != sum {
            return Some(MISMATCH);
        }
    }
    if blocks.iter().any(|&(size, used)| used > size) {
        return Some(EXCEEDS);
    }
    None
}

fn build(allocs: &[(u64, usize)], blocks: &[(u64, u64)]) -> AllocatorReport {
    AllocatorReport::new(
        allocs
            .iter()
            .map(|&(size, block)| AllocationReport::new(size, block))
            .collect(),
        blocks
            .iter()
            .map(|&(size, used)| MemoryBlockReport::new(size, used))
            .collect(),
    )
}

// DEV-311
#[test]
fn every_small_report_is_checked_like_a_model() {
    let pairs: Vec<(u64, u64)> = VALUES
        .iter()
        .flat_map(|&s| VALUES.iter().map(move |&u| (s, u)))
        .collect();
    let allocs: Vec<(u64, usize)> = VALUES
        .iter()
        .flat_map(|&s| BLOCK_INDEXES.iter().map(move |&b| (s, b)))
        .collect();
    let block_seqs = sequences(&pairs);
    let alloc_seqs = sequences(&allocs);
    let mut count = 0_u32;
    for blocks in &block_seqs {
        for allocations in &alloc_seqs {
            let report = build(allocations, blocks);
            let result = check_allocator_report(&report);
            match model(allocations, blocks) {
                Some(head) => assert!(
                    matches!(result, Err(ContractError::InvalidArgument(ref s)) if s.starts_with(head)),
                    "expected {head:?}: allocations={allocations:?} blocks={blocks:?} got {result:?}"
                ),
                None => {
                    assert!(
                        result.is_ok(),
                        "expected Ok: allocations={allocations:?} blocks={blocks:?} got {result:?}"
                    );
                    assert_eq!(report.allocated_bytes(), report.used_bytes());
                }
            }
            count += 1;
        }
    }
    assert_eq!(count, 42_861);
}

// DEV-311
#[test]
fn sums_do_not_overflow() {
    let report = AllocatorReport::new(
        vec![AllocationReport::new(u64::MAX, 0); 3],
        vec![MemoryBlockReport::new(u64::MAX, u64::MAX)],
    );
    assert_eq!(report.allocated_bytes(), 3 * u128::from(u64::MAX));
    assert_eq!(report.used_bytes(), u128::from(u64::MAX));
    assert!(matches!(
        check_allocator_report(&report),
        Err(ContractError::InvalidArgument(ref s)) if s.starts_with(MISMATCH)
    ));
}

// DEV-309
#[test]
fn allocation_fields_are_kept() {
    let base = AllocationReport::new(1, 0);
    assert_eq!(base.name(), None);
    assert_eq!(base.user_data(), None);
    assert_eq!(base.clone().with_name("").name(), Some(""));
    assert_eq!(base.clone().with_name("a").name(), Some("a"));
    assert_eq!(base.clone().with_name("a").with_name("b").name(), Some("b"));
    assert_eq!(base.clone().with_user_data(0).user_data(), Some(0));
    assert_eq!(
        base.clone().with_user_data(u64::MAX).user_data(),
        Some(u64::MAX)
    );
    let both = AllocationReport::new(7, 2).with_name("x").with_user_data(9);
    assert_eq!((both.size(), both.block()), (7, 2));
    assert_ne!(base, base.clone().with_name(""));
}

// DEV-310
#[test]
fn freeing_reduces_the_used_size() {
    let before = AllocatorReport::new(
        vec![AllocationReport::new(64, 0), AllocationReport::new(32, 0)],
        vec![MemoryBlockReport::new(128, 96)],
    );
    assert!(check_allocator_report(&before).is_ok());

    let after = AllocatorReport::new(
        vec![AllocationReport::new(64, 0)],
        vec![MemoryBlockReport::new(128, 64)],
    );
    assert!(check_allocator_report(&after).is_ok());
    assert_eq!(before.used_bytes() - after.used_bytes(), 32);

    let stale = AllocatorReport::new(
        vec![AllocationReport::new(64, 0)],
        vec![MemoryBlockReport::new(128, 96)],
    );
    assert!(matches!(
        check_allocator_report(&stale),
        Err(ContractError::InvalidArgument(ref s)) if s.starts_with(MISMATCH)
    ));
}
