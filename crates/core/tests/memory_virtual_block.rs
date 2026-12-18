//! 仮想 allocator の位置・戻しの順・誤りのときの不変を、
//! 外の crate から公開のパスで確かめる統合テスト（TASK-1799 の 7/8）。
//!
//! 期待はすべてリテラルで書き、製品の関数から作らない。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{VirtualAllocation, VirtualBlock, VirtualEnd, VirtualStrategy};

fn assert_invalid(e: &ContractError, prefix: &str) {
    assert!(
        matches!(e, ContractError::InvalidArgument(m) if m.starts_with(prefix)),
        "unexpected error: {e:?}"
    );
}

fn assert_failed(e: &ContractError, requested_bytes: u64) {
    assert_eq!(*e, ContractError::AllocationFailed { requested_bytes });
}

fn block(len: u64, strategy: VirtualStrategy) -> VirtualBlock {
    VirtualBlock::new(len, strategy).expect("new")
}

fn alloc(b: &mut VirtualBlock, size: u64, align: u64, end: VirtualEnd) -> VirtualAllocation {
    b.allocate(size, align, end).expect("allocate")
}

fn free(b: &mut VirtualBlock, a: VirtualAllocation) {
    b.free(a).map_err(|(e, _)| e).expect("free");
}

// MEM-141
#[test]
fn general_allocations_do_not_overlap() {
    let mut b = block(4096, VirtualStrategy::General);
    let specs = [(100, 1), (256, 256), (7, 8), (1024, 512), (33, 1)];
    let got: Vec<VirtualAllocation> = specs
        .iter()
        .map(|&(s, a)| alloc(&mut b, s, a, VirtualEnd::Lower))
        .collect();
    for (g, &(s, a)) in got.iter().zip(&specs) {
        assert_eq!(g.size(), s);
        assert_eq!(g.offset() % a, 0);
        assert!(g.offset() + g.size() <= 4096);
    }
    for (i, x) in got.iter().enumerate() {
        for y in &got[i + 1..] {
            assert!(
                x.offset() + x.size() <= y.offset() || y.offset() + y.size() <= x.offset(),
                "overlap: {x:?} {y:?}"
            );
        }
    }
    let offsets: Vec<u64> = got.iter().map(|g| g.offset()).collect();
    assert_eq!(offsets, [0, 256, 104, 512, 111]);
}

// MEM-141
#[test]
fn general_reuses_freed_ranges_and_merges() {
    let mut b = block(192, VirtualStrategy::General);
    let a0 = alloc(&mut b, 64, 1, VirtualEnd::Lower);
    let a1 = alloc(&mut b, 64, 1, VirtualEnd::Lower);
    let _a2 = alloc(&mut b, 64, 1, VirtualEnd::Lower);
    assert_eq!((a0.offset(), a1.offset()), (0, 64));
    free(&mut b, a1);
    let again = alloc(&mut b, 64, 1, VirtualEnd::Lower);
    assert_eq!(again.offset(), 64);
    free(&mut b, a0);
    free(&mut b, again);
    assert_eq!(alloc(&mut b, 128, 1, VirtualEnd::Lower).offset(), 0);
}

// MEM-141
#[test]
fn linear_lower_and_upper_do_not_overlap() {
    let mut b = block(256, VirtualStrategy::Linear);
    let l0 = alloc(&mut b, 64, 1, VirtualEnd::Lower);
    let u0 = alloc(&mut b, 64, 1, VirtualEnd::Upper);
    let l1 = alloc(&mut b, 128, 1, VirtualEnd::Lower);
    assert_eq!((l0.offset(), u0.offset(), l1.offset()), (0, 192, 64));
    for end in [VirtualEnd::Lower, VirtualEnd::Upper] {
        let e = b.allocate(1, 1, end).unwrap_err();
        assert_failed(&e, 1);
    }
}

// MEM-141
#[test]
fn linear_returns_the_last_on_each_end() {
    let mut b = block(256, VirtualStrategy::Linear);
    let l0 = alloc(&mut b, 64, 1, VirtualEnd::Lower);
    let l1 = alloc(&mut b, 64, 1, VirtualEnd::Lower);
    let u0 = alloc(&mut b, 64, 1, VirtualEnd::Upper);
    let u1 = alloc(&mut b, 64, 1, VirtualEnd::Upper);
    assert_eq!((l0.offset(), l1.offset()), (0, 64));
    assert_eq!((u0.offset(), u1.offset()), (192, 128));

    free(&mut b, l0);
    assert_failed(&b.allocate(64, 1, VirtualEnd::Lower).unwrap_err(), 64);
    free(&mut b, l1);
    let _wide = alloc(&mut b, 128, 1, VirtualEnd::Lower);
    assert_eq!(_wide.offset(), 0);

    free(&mut b, u0);
    assert_failed(&b.allocate(64, 1, VirtualEnd::Upper).unwrap_err(), 64);
    free(&mut b, u1);
    assert_eq!(alloc(&mut b, 64, 1, VirtualEnd::Upper).offset(), 192);
}

// MEM-141
#[test]
fn general_rejects_the_upper_end() {
    let mut b = block(256, VirtualStrategy::General);
    assert_eq!(alloc(&mut b, 64, 1, VirtualEnd::Lower).offset(), 0);
    let e = b.allocate(64, 1, VirtualEnd::Upper).unwrap_err();
    assert_invalid(&e, "upper end requires the linear strategy");
    assert_eq!(alloc(&mut b, 64, 1, VirtualEnd::Lower).offset(), 64);
}

/// 失敗の後も下端・指定の端のカーソルが動いていないことを確かめる。
fn assert_state_kept(b: &mut VirtualBlock, end: VirtualEnd) {
    if end == VirtualEnd::Upper {
        assert_eq!(alloc(b, 64, 1, VirtualEnd::Upper).offset(), 192);
    }
    assert_eq!(alloc(b, 64, 1, VirtualEnd::Lower).offset(), 64);
}

// MEM-141
#[test]
fn virtual_errors_keep_the_state() {
    let invalid: [(u64, u64, &str); 4] = [
        (0, 1, "allocation size must not be zero"),
        (8, 0, "alignment must be a nonzero power of two"),
        (8, 3, "alignment must be a nonzero power of two"),
        (u64::MAX, 2, "allocation range overflows"),
    ];
    let failing: [(u64, u64); 2] = [(257, 1), (u64::MAX, 1)];
    let cases = [
        (VirtualStrategy::General, vec![VirtualEnd::Lower]),
        (
            VirtualStrategy::Linear,
            vec![VirtualEnd::Lower, VirtualEnd::Upper],
        ),
    ];
    for (strategy, ends) in cases {
        for end in ends {
            for (size, align, prefix) in invalid {
                let mut b = block(256, strategy);
                assert_eq!(alloc(&mut b, 64, 1, VirtualEnd::Lower).offset(), 0);
                let e = b.allocate(size, align, end).unwrap_err();
                assert_invalid(&e, prefix);
                assert_state_kept(&mut b, end);
            }
            for (size, align) in failing {
                let mut b = block(256, strategy);
                assert_eq!(alloc(&mut b, 64, 1, VirtualEnd::Lower).offset(), 0);
                let e = b.allocate(size, align, end).unwrap_err();
                assert_failed(&e, size);
                assert_state_kept(&mut b, end);
            }
        }
        let e = VirtualBlock::new(0, strategy).unwrap_err();
        assert_invalid(&e, "range table size must not be zero");
    }

    let mut a = block(256, VirtualStrategy::General);
    let mut other = block(256, VirtualStrategy::General);
    let taken = alloc(&mut a, 64, 1, VirtualEnd::Lower);
    let (e, back) = other.free(taken).unwrap_err();
    assert_invalid(&e, "range belongs to another table");
    assert_eq!(alloc(&mut other, 64, 1, VirtualEnd::Lower).offset(), 0);
    free(&mut a, back);
    assert_eq!(alloc(&mut a, 64, 1, VirtualEnd::Lower).offset(), 0);
}
