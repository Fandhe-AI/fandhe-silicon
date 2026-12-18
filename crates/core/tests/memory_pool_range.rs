//! 範囲の表の方針ごとの確保の位置・戻し方・整列・誤りのときの不変を、
//! 外の crate から公開のパスで確かめる統合テスト（TASK-1799 の 5/8）。
//!
//! 期待はすべてリテラルで書き、製品の関数から作らない。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{PoolRange, PoolRangeTable, PoolStrategy};

const ALL: [PoolStrategy; 4] = [
    PoolStrategy::Linear,
    PoolStrategy::Stack,
    PoolStrategy::Ring,
    PoolStrategy::LongLived,
];

/// 範囲を `release` → `reclaim` → `finish_zeroing` で空きへ戻す。
fn give_back(table: &mut PoolRangeTable, range: PoolRange) {
    let released = table.release(range).expect("release");
    let zeroing = table.reclaim(released).expect("reclaim");
    table.finish_zeroing(zeroing).expect("finish_zeroing");
}

fn assert_invalid(e: &ContractError, prefix: &str) {
    assert!(
        matches!(e, ContractError::InvalidArgument(m) if m.starts_with(prefix)),
        "unexpected error: {e:?}"
    );
}

fn alloc(table: &mut PoolRangeTable, size: u64) -> PoolRange {
    table.allocate(size, 1).expect("allocate")
}

// MEM-137
#[test]
fn linear_returns_the_whole_pool_after_all_ranges() {
    let mut t = PoolRangeTable::new(256, PoolStrategy::Linear).unwrap();
    let a = alloc(&mut t, 64);
    let b = alloc(&mut t, 64);
    assert_eq!((a.offset(), b.offset()), (0, 64));
    give_back(&mut t, a);
    let c = alloc(&mut t, 64);
    assert_eq!(c.offset(), 128);
    give_back(&mut t, b);
    give_back(&mut t, c);
    assert_eq!(alloc(&mut t, 64).offset(), 0);
}

// MEM-137
#[test]
fn stack_returns_from_the_top() {
    let mut t = PoolRangeTable::new(192, PoolStrategy::Stack).unwrap();
    let a = alloc(&mut t, 64);
    let b = alloc(&mut t, 64);
    let c = alloc(&mut t, 64);
    assert_eq!((a.offset(), b.offset(), c.offset()), (0, 64, 128));
    give_back(&mut t, b);
    assert_eq!(
        t.allocate(64, 1).expect_err("must fail"),
        ContractError::AllocationFailed {
            requested_bytes: 64
        }
    );
    give_back(&mut t, c);
    assert_eq!(alloc(&mut t, 128).offset(), 64);
}

// MEM-137
#[test]
fn ring_wraps_and_returns_the_oldest_first() {
    let mut t = PoolRangeTable::new(192, PoolStrategy::Ring).unwrap();
    let a = alloc(&mut t, 64);
    let b = alloc(&mut t, 64);
    let _c = alloc(&mut t, 64);
    assert_eq!((a.offset(), b.offset()), (0, 64));
    give_back(&mut t, b);
    assert_eq!(
        t.allocate(64, 1).expect_err("must fail"),
        ContractError::AllocationFailed {
            requested_bytes: 64
        }
    );
    give_back(&mut t, a);
    assert_eq!(alloc(&mut t, 64).offset(), 0);
    assert_eq!(alloc(&mut t, 64).offset(), 64);
    assert_eq!(
        t.allocate(64, 1).expect_err("must fail"),
        ContractError::AllocationFailed {
            requested_bytes: 64
        }
    );
}

// MEM-137
#[test]
fn long_lived_reuses_in_any_order_and_merges() {
    let mut t = PoolRangeTable::new(192, PoolStrategy::LongLived).unwrap();
    let a = alloc(&mut t, 64);
    let b = alloc(&mut t, 64);
    let c = alloc(&mut t, 64);
    assert_eq!((a.offset(), b.offset(), c.offset()), (0, 64, 128));
    give_back(&mut t, b);
    let d = alloc(&mut t, 64);
    assert_eq!(d.offset(), 64);
    give_back(&mut t, a);
    give_back(&mut t, d);
    assert_eq!(alloc(&mut t, 128).offset(), 0);
}

// MEM-137
#[test]
fn allocations_are_aligned() {
    for strategy in ALL {
        let mut t = PoolRangeTable::new(256, strategy).unwrap();
        let x = t.allocate(10, 1).unwrap();
        let y = t
            .allocate(1, 16)
            .unwrap_or_else(|e| panic!("{strategy:?}: {e:?}"));
        assert_eq!(x.offset(), 0, "{strategy:?}");
        assert_eq!(y.offset(), 16, "{strategy:?}");
        let z = t.allocate(1, 64).unwrap();
        assert_eq!(z.offset(), 64, "{strategy:?}");
    }
}

// MEM-137
#[test]
fn allocation_errors_keep_the_table() {
    let invalid: [(u64, u64, &str); 5] = [
        (0, 1, "allocation size must not be zero"),
        (64, 0, "alignment must be a nonzero power of two"),
        (64, 3, "alignment must be a nonzero power of two"),
        (u64::MAX, 2, "allocation range overflows"),
        // size 0 かつ alignment 0 でも、size の検査が alignment より先に拒否する
        (0, 0, "allocation size must not be zero"),
    ];
    let failed: [u64; 2] = [257, u64::MAX];
    for strategy in ALL {
        for (size, align, prefix) in invalid {
            let mut t = PoolRangeTable::new(256, strategy).unwrap();
            assert_eq!(alloc(&mut t, 64).offset(), 0, "{strategy:?}");
            let e = t.allocate(size, align).expect_err("must fail");
            assert_invalid(&e, prefix);
            assert_eq!(
                alloc(&mut t, 64).offset(),
                64,
                "{strategy:?} {size} {align}"
            );
        }
        for size in failed {
            let mut t = PoolRangeTable::new(256, strategy).unwrap();
            assert_eq!(alloc(&mut t, 64).offset(), 0, "{strategy:?}");
            assert_eq!(
                t.allocate(size, 1).expect_err("must fail"),
                ContractError::AllocationFailed {
                    requested_bytes: size
                },
                "{strategy:?}"
            );
            assert_eq!(alloc(&mut t, 64).offset(), 64, "{strategy:?} {size}");
        }
        let e = PoolRangeTable::new(0, strategy).expect_err("must fail");
        assert_invalid(&e, "range table size must not be zero");
    }
}
