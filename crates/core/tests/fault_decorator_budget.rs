//! デコレータの偽の予算の差し込みの確認（TASK-1827 のポインタ。実際の確保は行わない）。

use std::cell::Cell;

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};
use fandhe_silicon_core::memory::{
    AllocationDescriptor, BufferUsage, HeapKinds, HeapReport, HeldMemory, MemoryPlacement,
    MemoryReport, MemoryValue,
};

#[derive(Default)]
struct Fake {
    calls: Cell<u32>,
}

fn desc(within_budget: bool) -> AllocationDescriptor {
    AllocationDescriptor::new(8, BufferUsage::STORAGE, MemoryPlacement::CpuVisible)
        .with_within_budget(within_budget)
}

fn run(
    script: FaultScript,
    usage: MemoryValue,
    budgeted: bool,
) -> (Result<(), ContractError>, u32) {
    let decorator = FaultInjecting::new(Fake::default(), script);
    let result = decorator.allocate_placed_with(
        &desc(budgeted),
        |_| {
            let heap = HeapReport::new(
                HeapKinds::DEVICE_LOCAL,
                MemoryValue::Bytes(64),
                MemoryValue::Bytes(64),
                usage,
            );
            MemoryReport::new(vec![heap], HeldMemory::new(0, 0, 0, None), 64)
        },
        |inner, passed| {
            inner.calls.set(inner.calls.get() + 1);
            assert_eq!(passed, &desc(budgeted));
            Ok(())
        },
    );
    (result, decorator.inner().calls.get())
}

#[test]
fn a_fake_budget_refuses_only_budgeted_allocations_over_it() {
    let script = || FaultScript::SimulatedBudget { budget_bytes: 16 };
    let refused = (
        Err(ContractError::AllocationFailed { requested_bytes: 8 }),
        0,
    );
    let passed = (Ok(()), 1);
    assert_eq!(run(script(), MemoryValue::Bytes(8), true), passed);
    assert_eq!(run(script(), MemoryValue::Bytes(9), true), refused);
    assert_eq!(run(script(), MemoryValue::Bytes(u64::MAX), true), refused);
    assert_eq!(run(script(), MemoryValue::Bytes(9), false), passed);
    // 使用量を読めないときは内側へ渡す。内側が自分の値で照らす。
    assert_eq!(run(script(), MemoryValue::QueryFailed, true), passed);
}

#[test]
fn the_other_scripts_keep_their_meaning_for_placed_allocations() {
    let refused = (
        Err(ContractError::AllocationFailed { requested_bytes: 8 }),
        0,
    );
    for budgeted in [false, true] {
        assert_eq!(
            run(
                FaultScript::AllocationFails,
                MemoryValue::Bytes(0),
                budgeted
            ),
            refused
        );
        assert_eq!(
            run(
                FaultScript::PassThrough,
                MemoryValue::Bytes(u64::MAX),
                budgeted
            ),
            (Ok(()), 1)
        );
    }
}
