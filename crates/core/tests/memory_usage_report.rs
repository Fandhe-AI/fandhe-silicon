//! device のメモリの報告の型と、使用量の上限の照らしの試験（TASK-1827 のポインタ）。
//!
//! device には触らない。値の 3 つの区別・heap の和・上限の境界とあふれを照らす。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{
    HeapKinds, HeapReport, HeldMemory, MemoryEvent, MemoryEventKind, MemoryReport, MemoryValue,
    check_memory_budget, check_memory_limit,
};

use MemoryValue::{Bytes, QueryFailed, Unsupported};

fn report(values: &[(MemoryValue, MemoryValue)]) -> MemoryReport {
    let heaps = values.iter().map(|(budget, usage)| {
        HeapReport::new(HeapKinds::DEVICE_LOCAL, Bytes(1 << 30), *budget, *usage)
    });
    MemoryReport::new(heaps.collect(), HeldMemory::new(3, 4, 9, Some(20)), 5)
}

#[test]
fn every_amount_is_read_from_its_own_field() {
    let r = report(&[(Bytes(70), Bytes(11))]);
    assert_eq!(r.max_buffer_bytes(), 5);
    assert_eq!(r.total_budget(), Bytes(70));
    assert_eq!(r.total_usage(), Bytes(11));
    let held = r.held();
    assert_eq!(
        (held.in_use_bytes(), held.cached_bytes(), held.peak_bytes()),
        (3, 4, 9)
    );
    assert_eq!(held.limit(), Some(20));
    let heap = r.heaps()[0];
    assert_eq!(heap.size(), Bytes(1 << 30));
    assert_eq!((heap.budget(), heap.usage()), (Bytes(70), Bytes(11)));
    assert_eq!(heap.kinds(), HeapKinds::DEVICE_LOCAL);
    let event = MemoryEvent::new(MemoryEventKind::Released, 64, 7, 2);
    assert_eq!(event.kind(), MemoryEventKind::Released);
    assert_eq!((event.size(), event.object(), event.heap()), (64, 7, 2));
}

/// 分からない値は対応していない値に勝ち、どちらも読めた値に勝つ。並びの順には依らない。
#[test]
fn totals_keep_the_three_answers_apart() {
    let cases = [
        (vec![Bytes(1), Bytes(2)], Bytes(3)),
        (vec![Bytes(0)], Bytes(0)),
        (vec![Bytes(1), Unsupported], Unsupported),
        (vec![Unsupported, Bytes(1)], Unsupported),
        (vec![Bytes(1), QueryFailed, Unsupported], QueryFailed),
        (vec![Unsupported, QueryFailed], QueryFailed),
        (vec![Unsupported], Unsupported),
        (vec![], QueryFailed),
        (vec![Bytes(u64::MAX), Bytes(1)], QueryFailed),
        (vec![Unsupported, Bytes(u64::MAX), Bytes(1)], QueryFailed),
        (vec![Bytes(u64::MAX), Bytes(1), Unsupported], QueryFailed),
        (vec![Bytes(u64::MAX), Bytes(0)], Bytes(u64::MAX)),
    ];
    for (values, expected) in cases {
        let budgets: Vec<_> = values.iter().map(|v| (*v, Bytes(1))).collect();
        assert_eq!(report(&budgets).total_budget(), expected, "{values:?}");
        let usages: Vec<_> = values.iter().map(|v| (Bytes(1), *v)).collect();
        assert_eq!(report(&usages).total_usage(), expected, "{values:?}");
    }
}

#[test]
fn heap_kinds_combine_and_are_distinct() {
    let all = [
        HeapKinds::DEVICE_LOCAL,
        HeapKinds::HOST_VISIBLE,
        HeapKinds::HOST_COHERENT,
        HeapKinds::HOST_CACHED,
    ];
    for (i, a) in all.iter().enumerate() {
        assert!(!HeapKinds::empty().contains(*a));
        for (j, b) in all.iter().enumerate() {
            assert_eq!(a.contains(*b), i == j);
            assert!((*a | *b).contains(*a) && (*a | *b).contains(*b));
        }
    }
}

/// 上限とちょうど等しい和は通り、1 バイトでも超えると、確保の長さを載せて断る。
#[test]
fn the_limit_is_inclusive_and_overflow_is_refused() {
    let refused = Err(ContractError::AllocationFailed { requested_bytes: 7 });
    let cases = [
        (0, 7, None, Ok(())),
        (u64::MAX, 7, None, Ok(())),
        (3, 7, Some(10), Ok(())),
        (4, 7, Some(10), refused.clone()),
        (10, 0, Some(10), Ok(())),
        (11, 0, Some(10), refused.clone()),
        (0, 7, Some(0), refused.clone()),
        (u64::MAX, 7, Some(u64::MAX), refused),
    ];
    for (held, growth, limit, expected) in cases {
        assert_eq!(
            check_memory_limit(held, growth, limit, 7),
            expected,
            "{held} + {growth} within {limit:?}"
        );
    }
}

/// 予算の照らしは、ちょうどの和を通し、超える和とあふれを断る。
#[test]
fn the_budget_refuses_only_what_exceeds_it() {
    let check = |budget, usage, growth| {
        let (budget, usage) = (Bytes(budget), Bytes(usage));
        check_memory_budget(budget, usage, growth, 9, "op", BackendKind::Metal)
    };
    let over = Err(ContractError::AllocationFailed { requested_bytes: 9 });
    assert_eq!(check(64, 60, 4), Ok(()));
    assert_eq!(check(64, 60, 5), over);
    // 使用量がすでに超えていれば、量が増えない確保も断る。
    assert_eq!(check(64, 65, 0), over);
    assert_eq!(check(u64::MAX, u64::MAX, 1), over);
}

/// 読めない値は通さない。読み取りの失敗は、非対応より先に返す。
#[test]
fn the_budget_fails_closed_on_an_unread_value() {
    let check = |budget, usage| check_memory_budget(budget, usage, 0, 1, "op", BackendKind::Metal);
    for (budget, usage) in [
        (QueryFailed, Bytes(0)),
        (Bytes(1), QueryFailed),
        (QueryFailed, Unsupported),
        (Unsupported, QueryFailed),
    ] {
        assert!(
            matches!(
                check(budget, usage),
                Err(ContractError::BackendFailure { op: "op", .. })
            ),
            "{budget:?} {usage:?}"
        );
    }
    for (budget, usage) in [(Unsupported, Bytes(0)), (Bytes(1), Unsupported)] {
        assert_eq!(
            check(budget, usage),
            Err(ContractError::Unsupported {
                op: "op",
                backend: BackendKind::Metal
            })
        );
    }
}
