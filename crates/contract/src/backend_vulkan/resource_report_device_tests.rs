//! 計数器と割り当ての報告を Vulkan の device で照らす試験（TASK-204 のポインタ）。どの試験も ignore 属性付き。

use super::*;
use crate::resource_report_cases::{self as cases, Probe};

impl Probe for VulkanDevice {
    fn memory(&self) -> &dyn MemoryOps {
        self
    }
    fn counters(&self) -> InternalCounters {
        self.internal_counters()
    }
    fn report(&self) -> AllocatorReport {
        self.allocator_report()
    }
    fn pooled(&self) -> usize {
        self.lock().pool.len()
    }
    /// 使っていないバッファのゼロ化は `free` の中で終わるので、待つ物は無い。
    fn settle(&self) {}
}

fn open() -> VulkanDevice {
    open_device(&DeviceRequest {
        backend: BackendKind::Vulkan,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("open_device")
}

#[test]
#[ignore = "requires a Vulkan device"]
fn allocate_free_reuse_and_destroy_are_counted() {
    cases::allocate_free_reuse_and_destroy(&open());
}

#[test]
#[ignore = "requires a Vulkan device"]
fn rejected_calls_change_no_reading() {
    let d = open();
    cases::rejected_calls_change_nothing(&d, d.limits.max_buffer_bytes);
}

#[test]
#[ignore = "requires a Vulkan device"]
fn overflowing_the_pool_returns_the_rest() {
    cases::overflowing_the_pool_returns_the_rest(&open(), POOL_MAX_ENTRIES);
}

#[test]
#[ignore = "requires a Vulkan device"]
fn held_memory_follows_every_step() {
    let d = open();
    cases::held_memory_follows_every_step(&d, d.limits.max_buffer_bytes);
}

/// heap の並びと大きさと device local の旗は下位の値のまま。予算と使用量は、値を読む手段をつないでいないので分からない。
#[test]
#[ignore = "requires a Vulkan device"]
fn heaps_are_listed_with_unknown_budgets() {
    let d = open();
    let report = d.memory_report();
    let sizes: Vec<_> = report.heaps().iter().map(|h| h.size().bytes()).collect();
    let expected: Vec<_> = d.heap_sizes.iter().copied().map(Some).collect();
    assert_eq!(sizes, expected);
    assert!(!sizes.is_empty());
    let kinds: Vec<_> = report.heaps().iter().map(HeapReport::kinds).collect();
    assert!(kinds.iter().any(|k| k.contains(HeapKinds::DEVICE_LOCAL)));
    assert!(kinds.iter().any(|k| k.contains(HeapKinds::HOST_VISIBLE)));
    for heap in report.heaps() {
        assert_eq!(
            (heap.budget(), heap.usage()),
            (MemoryValue::QueryFailed, MemoryValue::QueryFailed)
        );
    }
    assert_eq!(report.total_budget(), MemoryValue::QueryFailed);
    assert_eq!(report.total_usage(), MemoryValue::QueryFailed);
}

/// 扱わない操作は `Unsupported` で、報告を変えない。
#[test]
#[ignore = "requires a Vulkan device"]
fn unconnected_memory_operations_are_refused() {
    let d = open();
    cases::refuse_the_limit(&d, BACKEND);
    cases::refuse_the_release(&d, BACKEND);
    cases::refuse_the_events(&d, BACKEND);
}

/// ブロックの大きさは確保のときに下位に求めた大きさ、割り当ての大きさは確保の長さ。
///
/// 2 つの大きさが同じになる device でも取り違えが分かるように、確保の後で表の側の値だけを変えてから読む。
#[test]
#[ignore = "requires a Vulkan device"]
fn a_block_is_as_large_as_the_requested_memory() {
    let d = open();
    let handle = d.allocate(65, cases::usage()).expect("allocate");
    let mut requested = Vec::new();
    for entry in d.lock().map.values_mut() {
        requested.push(entry.raw.memory_bytes);
        entry.raw.memory_bytes = u64::MAX;
    }
    let report = d.allocator_report();
    let blocks: Vec<_> = report
        .blocks()
        .iter()
        .map(|b| (b.size(), b.used()))
        .collect();
    assert_eq!(blocks, [(requested[0], 65)]);
    assert!(requested[0] >= 65);
    d.free(handle);
}

/// 確保の数の上限に届いて一覧を全部返すときも、返したブロックが 1 つずつ数えられる。
#[test]
#[ignore = "requires a Vulkan device"]
fn releasing_the_pool_for_the_count_limit_is_counted() {
    let mut d = open();
    d.max_memory_allocation_count = 3;
    let kept = d.allocate(64, cases::usage()).expect("allocate");
    let first = d.allocate(128, cases::usage()).expect("allocate");
    let second = d.allocate(256, cases::usage()).expect("allocate");
    d.free(first);
    d.free(second);
    assert_eq!(cases::totals(&d), (3, 2, 3, 0));
    let next = d.allocate(512, cases::usage()).expect("allocate");
    assert_eq!(cases::totals(&d), (4, 2, 4, 2));
    assert_eq!(cases::sizes(&d), [64, 512]);
    cases::assert_consistent(&d);
    d.free(kept);
    d.free(next);
}

/// 門で止めた投入が使うバッファの解放と破棄は、受け付けた時点で割り当てから外れ、ブロックは完了の後の回収まで残る。
#[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
#[test]
#[ignore = "requires a Vulkan device"]
fn a_deferred_release_keeps_its_block_until_reclaim() {
    let d = open();
    let freed = d.allocate(64, cases::usage()).expect("allocate");
    let destroyed = d.allocate(64, cases::usage()).expect("allocate");
    let mut encoder = d.create_encoder();
    for buffer in [&freed, &destroyed] {
        assert_eq!(d.clear_buffer(&mut encoder, buffer, 0, 64), Ok(()));
    }
    assert_eq!(d.arm_gate(), Ok(()));
    let token = d.submit(encoder, &[]).expect("submit");
    d.free(freed);
    d.destroy(destroyed);
    let core = d.internal_counters().core(cases::KIND);
    assert_eq!(core.pending_release(), Some(2));
    assert_eq!(cases::totals(&d), (2, 2, 2, 0));
    assert!(d.allocator_report().allocations().is_empty());
    assert_eq!(d.allocator_report().blocks().len(), 2);
    cases::assert_consistent(&d);
    assert_eq!(d.open_gate(), Ok(()));
    // 回収せずに GPU の完了を待ち、回収できる投入がある状態で報告を読む。
    let finished = || {
        let state = d.lock_submit();
        let group = state.submissions.pending.get(&token.sequence);
        d.classify(group.expect("in the table")) == GroupState::Completed
    };
    let started = std::time::Instant::now();
    while !finished() {
        assert!(started.elapsed() < Duration::from_secs(10), "not finished");
        std::thread::sleep(Duration::from_millis(1));
    }
    cases::reading_the_memory_report_reclaims_nothing(&d, 2);
    assert_eq!(
        d.wait_blocking(token, Some(Duration::from_secs(10))),
        Ok(())
    );
    assert_eq!(cases::totals(&d), (2, 2, 2, 1));
    assert_eq!(d.lock().pool.len(), 1);
    cases::assert_consistent(&d);
}

/// 模擬のロストの後も、ロストの前の値を読め、ロストの前のバッファの解放が数えられる。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a Vulkan device"]
fn the_readings_go_on_after_a_simulated_loss() {
    let d = open();
    let handle = d.allocate(64, cases::usage()).expect("allocate");
    let before = (d.internal_counters(), d.allocator_report());
    assert_eq!(d.simulate_device_lost(DeviceLostReason::Unknown), Ok(()));
    assert!(d.allocate(64, cases::usage()).is_err());
    assert_eq!((d.internal_counters(), d.allocator_report()), before);
    d.free(handle);
    assert_eq!(cases::totals(&d), (1, 1, 1, 0));
    cases::assert_consistent(&d);
}

#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a Vulkan device"]
fn a_lost_device_keeps_only_its_own_amounts() {
    let d = open();
    cases::a_lost_device_keeps_only_its_own_amounts(&d, || {
        assert_eq!(d.simulate_device_lost(DeviceLostReason::Unknown), Ok(()));
    });
}

// TASK-1814 のポインタ。
#[test]
#[ignore = "requires a Vulkan device"]
fn placed_allocations_are_refused() {
    let device = open();
    crate::placement_support::assert_placement_is_refused(&device, BACKEND);
}

// TASK-1814 のポインタ。
#[test]
#[ignore = "requires a Vulkan device"]
fn the_unified_memory_keys_answer_what_is_known() {
    use fandhe_silicon_core::capability::CapabilityLevel;
    use fandhe_silicon_core::memory::{MANAGED_MEMORY_KEYS, UNIFIED_MEMORY};
    let device = open();
    assert_eq!(device.query(UNIFIED_MEMORY), CapabilityLevel::S0);
    for &key in MANAGED_MEMORY_KEYS {
        assert_eq!(device.query(key), CapabilityLevel::Unsupported);
    }
}

// TASK-1817 のポインタ。
#[test]
#[ignore = "requires a Vulkan device"]
fn heap_operations_are_unsupported() {
    let device = open();
    crate::placement_support::assert_heap_is_refused(&device, BACKEND);
}
