//! 計数器と割り当ての報告を Metal の device で照らす試験（TASK-204 のポインタ）。どの試験も ignore 属性付き。

use super::*;
use crate::resource_report_cases::{self as cases, Probe};
use fandhe_silicon_core::memory::{HeapKinds, MemoryValue};

/// 試験の device の確保の上限。
const LIMIT: u64 = 1 << 20;

impl Probe for MetalDevice {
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
        self.test_pool_len()
    }
    /// 使っていないバッファのゼロ化は `free` の中で終わるので、待つ物は無い。
    fn settle(&self) {}
}

fn new_device() -> MetalDevice {
    let device = MTLCreateSystemDefaultDevice().expect("default device");
    let queue = device.newCommandQueue().expect("queue");
    MetalDevice::new(
        __backend_next_device_id().expect("id"),
        take_next(&NEXT_GENERATION).expect("generation"),
        String::new(),
        LimitsTable {
            max_buffer_bytes: LIMIT,
            max_dispatch_dims: [u32::MAX; 3],
            max_texture_size: MAX_TEXTURE_SIZE,
        },
        device,
        queue,
    )
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn allocate_free_reuse_and_destroy_are_counted() {
    cases::allocate_free_reuse_and_destroy(&new_device());
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn rejected_calls_change_no_reading() {
    cases::rejected_calls_change_nothing(&new_device(), LIMIT);
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn overflowing_the_pool_returns_the_rest() {
    cases::overflowing_the_pool_returns_the_rest(&new_device(), super::super::POOL_MAX_ENTRIES);
}

/// 門で止めた投入が使うバッファの解放と破棄は、受け付けた時点で割り当てから外れ、ブロックは完了の後の回収まで残る。
#[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_deferred_release_keeps_its_block_until_reclaim() {
    use fandhe_silicon_core::fault::{HookFault, inject};
    let device = new_device();
    let freed = device.allocate(64, cases::usage()).expect("allocate");
    let destroyed = device.allocate(64, cases::usage()).expect("allocate");
    let mut encoder = device.create_encoder();
    for buffer in [&freed, &destroyed] {
        assert_eq!(device.clear_buffer(&mut encoder, buffer, 0, 64), Ok(()));
    }
    assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
    let token = device.submit(encoder, &[]).expect("submit");
    device.free(freed);
    MemoryOps::destroy(&device, destroyed);
    let core = device.internal_counters().core(cases::KIND);
    assert_eq!(core.pending_release(), Some(2));
    assert_eq!(cases::totals(&device), (2, 2, 2, 0));
    assert!(device.allocator_report().allocations().is_empty());
    assert_eq!(device.allocator_report().blocks().len(), 2);
    cases::assert_consistent(&device);
    assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
    let limit = std::time::Duration::from_secs(5);
    // 回収せずに GPU の完了を待ち、回収できる投入がある状態で報告を読む。
    let finished = || {
        let subs = device.lock_submissions();
        let group = subs.pending.get(&token.sequence).expect("in the table");
        device.group_state_settled(group) != GroupState::Pending
    };
    let started = std::time::Instant::now();
    while !finished() {
        assert!(started.elapsed() < limit, "the submission did not end");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    cases::reading_the_memory_report_reclaims_nothing(&device, 2);
    assert_eq!(device.wait_blocking(token, Some(limit)), Ok(()));
    // 待ちが完了を見て戻った時点では回収が済んでいるとは限らないので、回収の点を 1 回通す。
    assert_eq!(device.poll(token), CompletionState::Complete);
    assert_eq!(cases::totals(&device), (2, 2, 2, 1));
    assert_eq!(device.test_pool_len(), 1);
    cases::assert_consistent(&device);
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn held_memory_follows_every_step() {
    cases::held_memory_follows_every_step(&new_device(), LIMIT);
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn unconnected_memory_operations_are_refused() {
    cases::refuse_the_events(&new_device(), BACKEND);
}

#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_lost_device_keeps_only_its_own_amounts() {
    let device = new_device();
    cases::a_lost_device_keeps_only_its_own_amounts(&device, || {
        assert_eq!(
            device.simulate_device_lost(DeviceLostReason::Unknown),
            Ok(())
        );
    });
}

/// heap の値は下位の値のままで、使用量は確保した分を下回らない。確保の上限・予算・使用量の上限は別の欄。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_heap_is_read_from_the_device() {
    let device = new_device();
    let kept = device.allocate(LIMIT, cases::usage()).expect("allocate");
    let report = device.memory_report();
    let [heap] = report.heaps() else {
        panic!("expected one heap: {report:?}");
    };
    println!("metal_heap={heap:?}");
    let budget = device.device.recommendedMaxWorkingSetSize();
    assert_eq!(heap.budget(), MemoryValue::Bytes(budget));
    assert!(heap.usage().bytes().expect("usage") >= LIMIT);
    assert!(heap.kinds().contains(HeapKinds::DEVICE_LOCAL));
    let unified = device.device.hasUnifiedMemory();
    assert_eq!(heap.kinds().contains(HeapKinds::HOST_VISIBLE), unified);
    let physical = NSProcessInfo::processInfo().physicalMemory();
    let size = unified.then_some(physical);
    assert_eq!(heap.size().bytes(), size);
    assert_eq!(report.total_budget(), heap.budget());
    assert_eq!(report.max_buffer_bytes(), LIMIT);
    assert_ne!(budget, LIMIT);
    assert_eq!(report.held().limit(), None);
    device.free(kept);
}

/// 一時資源の確保を何も変えずに断ることを照らすために読む値。
fn transient_readings(
    device: &MetalDevice,
) -> (
    (u64, u64, usize, usize),
    InternalCounters,
    AllocatorReport,
    fandhe_silicon_core::memory::HeldMemory,
) {
    (
        steps(device),
        device.internal_counters(),
        device.allocator_report(),
        device.memory_report().held(),
    )
}

/// `length` の一時資源の確保が使用量の上限で断られ、件数・計数器・報告のどれも変わらない。
fn transient_refused_by_the_limit(device: &MetalDevice, length: u64, usage: BufferUsage) {
    let before = transient_readings(device);
    let expected = ContractError::AllocationFailed {
        requested_bytes: length,
    };
    assert_eq!(
        device.allocate_transient(length, usage).err(),
        Some(expected)
    );
    assert_eq!(transient_readings(device), before);
}

/// 一時資源は領域の全長で数える。領域を足すときは上限を全長で照らし、空きに置くときは増えない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_memory_limit_counts_a_transient_region_whole() {
    use super::transient_heap::REGION_BYTES;
    let device = new_device();
    let in_use = || device.memory_report().held().in_use_bytes();
    let transient = |length| {
        device
            .allocate_transient(length, cases::usage())
            .expect("transient")
    };
    assert_eq!(device.set_memory_limit(Some(REGION_BYTES - 1)), Ok(()));
    transient_refused_by_the_limit(&device, 64, cases::usage());
    assert_eq!(in_use(), 0);
    // ちょうどは通る。2 つ目は空きに置くので増えない。
    assert_eq!(device.set_memory_limit(Some(REGION_BYTES)), Ok(()));
    let first = transient(64);
    let second = transient(64);
    assert_eq!(in_use(), REGION_BYTES);
    // ふつうの確保と、ふつうの確保に回る一時資源は、長さの分だけ増える。
    refused_by_the_limit(&device, 1);
    let exportable = cases::usage() | BufferUsage::EXPORTABLE;
    transient_refused_by_the_limit(&device, 1, exportable);
    assert_eq!(device.set_memory_limit(Some(REGION_BYTES + 8)), Ok(()));
    transient_refused_by_the_limit(&device, 9, exportable);
    let ordinary = device
        .allocate_transient(8, exportable)
        .expect("exactly the limit");
    assert_eq!(in_use(), REGION_BYTES + 8);
    // 上限をいまの量より下げた後は、空きに置ける確保も断る。長さの検査は上限より先。
    assert_eq!(device.set_memory_limit(Some(REGION_BYTES - 1)), Ok(()));
    transient_refused_by_the_limit(&device, 64, cases::usage());
    for length in [0, LIMIT + 1] {
        assert!(matches!(
            device.allocate_transient(length, cases::usage()),
            Err(ContractError::InvalidArgument(_))
        ));
    }
    // `free` は再利用の一覧に残して持っている量が減らないので、下位へ返す `destroy` で手放す。
    MemoryOps::destroy(&device, ordinary);
    // 1 つ目の領域に入らなくなるまで置く。2 つ目の領域は、全長の分の空きが上限に無ければ足さない。
    assert_eq!(device.set_memory_limit(Some(2 * REGION_BYTES - 1)), Ok(()));
    let mut held = vec![first, second];
    let refused = loop {
        assert!(held.len() < 64, "the region never filled up");
        match device.allocate_transient(LIMIT, cases::usage()) {
            Ok(handle) => held.push(handle),
            Err(error) => break error,
        }
    };
    assert_eq!(
        refused,
        ContractError::AllocationFailed {
            requested_bytes: LIMIT
        }
    );
    assert_eq!(device.allocator_report().blocks().len(), 1);
    transient_refused_by_the_limit(&device, LIMIT, cases::usage());
    assert_eq!(device.set_memory_limit(Some(2 * REGION_BYTES)), Ok(()));
    held.push(transient(LIMIT));
    assert_eq!(in_use(), 2 * REGION_BYTES);
    for buffer in held {
        device.free(buffer);
    }
}

/// 使った投入が終わった一時資源が保留に残っていても、断る確保と長さの検査は回収しない。
#[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_refused_transient_allocation_does_not_reclaim() {
    use super::transient_heap::REGION_BYTES;
    use fandhe_silicon_core::fault::{HookFault, inject};
    let device = new_device();
    let freed = device
        .allocate_transient(64, cases::usage())
        .expect("transient");
    let mut encoder = device.create_encoder();
    assert_eq!(device.clear_buffer(&mut encoder, &freed, 0, 64), Ok(()));
    assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
    let token = device.submit(encoder, &[]).expect("submit");
    device.free(freed);
    assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
    // 投入の完了だけを待ち、回収の点は通さない。
    let group = device
        .lock_submissions()
        .pending
        .get(&token.sequence)
        .cloned();
    for command_buffer in group.expect("submitted group") {
        command_buffer.waitUntilCompleted();
    }
    assert_eq!(device.test_pending_release_count(), 1);
    assert_eq!(device.set_memory_limit(Some(REGION_BYTES - 1)), Ok(()));
    transient_refused_by_the_limit(&device, 64, cases::usage());
    assert!(
        device
            .allocate_transient(LIMIT + 1, cases::usage())
            .is_err()
    );
    assert_eq!(device.test_pending_release_count(), 1);
    // 照らしを通った確保は回収する。
    assert_eq!(device.set_memory_limit(Some(REGION_BYTES)), Ok(()));
    let next = device
        .allocate_transient(64, cases::usage())
        .expect("transient");
    assert_eq!(device.test_pending_release_count(), 0);
    device.free(next);
}

/// （確保の API の呼び出しの回数、再利用の回数、再利用の一覧の件数、解放の保留の件数）。
fn steps(device: &MetalDevice) -> (u64, u64, usize, usize) {
    (
        device.test_native_allocation_calls(),
        device.test_pool_reuse_count(),
        device.test_pool_len(),
        device.test_pending_release_count(),
    )
}

/// `length` の確保が使用量の上限で断られ、件数・計数器・報告のどれも変わらない。
fn refused_by_the_limit(device: &MetalDevice, length: u64) {
    let read = || {
        let counters = device.internal_counters();
        (steps(device), counters, device.memory_report().held())
    };
    let before = read();
    let expected = ContractError::AllocationFailed {
        requested_bytes: length,
    };
    assert_eq!(
        device.allocate(length, cases::usage()).err(),
        Some(expected)
    );
    assert_eq!(read(), before);
}

/// 上限を超える確保は何も変えずに断られ、ちょうどの確保と、空きの再利用は通る。上限を下げても何も手放さない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_memory_limit_refuses_only_what_exceeds_it() {
    let device = new_device();
    let kept = device.allocate(60, cases::usage()).expect("allocate");
    let pooled = device.allocate(40, cases::usage()).expect("allocate");
    device.free(pooled);
    assert_eq!(device.set_memory_limit(Some(104)), Ok(()));
    assert_eq!(device.memory_report().held().limit(), Some(104));
    refused_by_the_limit(&device, 5);
    let exact = device.allocate(4, cases::usage()).expect("exact");
    let reused = device.allocate(40, cases::usage()).expect("reuse");
    assert_eq!(steps(&device), (3, 1, 0, 0));
    device.free(reused);

    assert_eq!(device.set_memory_limit(Some(1)), Ok(()));
    let held = device.memory_report().held();
    assert_eq!((held.in_use_bytes(), held.cached_bytes()), (64, 40));
    refused_by_the_limit(&device, 40);
    // 確保の長さの検査は、使用量の上限より先。
    for length in [0, LIMIT + 1] {
        assert!(matches!(
            device.allocate(length, cases::usage()),
            Err(ContractError::InvalidArgument(_))
        ));
    }
    assert_eq!(device.set_memory_limit(None), Ok(()));
    let after = device.allocate(256, cases::usage()).expect("no limit");
    for buffer in [kept, exact, after] {
        device.free(buffer);
    }
}

/// 使った投入が終わったバッファが保留に残っていても、断る確保と長さの検査は回収しない。
#[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_refused_allocation_does_not_reclaim() {
    use fandhe_silicon_core::fault::{HookFault, inject};
    let device = new_device();
    let freed = device.allocate(64, cases::usage()).expect("allocate");
    let mut encoder = device.create_encoder();
    assert_eq!(device.clear_buffer(&mut encoder, &freed, 0, 64), Ok(()));
    assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
    let token = device.submit(encoder, &[]).expect("submit");
    device.free(freed);
    assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
    // 投入の完了だけを待ち、回収の点は通さない。
    let group = device
        .lock_submissions()
        .pending
        .get(&token.sequence)
        .cloned();
    for command_buffer in group.expect("submitted group") {
        command_buffer.waitUntilCompleted();
    }
    assert_eq!(steps(&device), (1, 0, 0, 1));
    assert_eq!(device.set_memory_limit(Some(100)), Ok(()));
    refused_by_the_limit(&device, 65);
    assert!(device.allocate(LIMIT + 1, cases::usage()).is_err());
    assert_eq!(steps(&device), (1, 0, 0, 1));
    // 照らしを通った確保は回収する。
    let next = device.allocate(32, cases::usage()).expect("allocate");
    assert_eq!(steps(&device), (2, 0, 1, 0));
    device.free(next);
}

/// 手放しは一覧のバッファだけを返し、返した長さの和が答えになる。上限で断られた確保は、手放した後に通る。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn releasing_the_cache_returns_only_pooled_buffers() {
    let device = new_device();
    assert_eq!(device.release_cached_memory(), Ok(0));
    let kept = device.allocate(60, cases::usage()).expect("allocate");
    for length in [16, 24] {
        let buffer = device.allocate(length, cases::usage()).expect("allocate");
        device.free(buffer);
    }
    assert_eq!(steps(&device), (3, 0, 2, 0));
    assert_eq!(device.set_memory_limit(Some(100)), Ok(()));
    refused_by_the_limit(&device, 40);
    assert_eq!(device.release_cached_memory(), Ok(40));
    assert_eq!(steps(&device), (3, 0, 0, 0));
    assert_eq!(cases::totals(&device), (3, 2, 3, 2));
    let held = device.memory_report().held();
    assert_eq!((held.in_use_bytes(), held.cached_bytes()), (60, 0));
    assert_eq!(held.peak_bytes(), 100);
    cases::assert_consistent(&device);
    let next = device.allocate(40, cases::usage()).expect("after release");
    assert_eq!(steps(&device), (4, 0, 0, 0));
    device.free(next);
    device.free(kept);
}

/// 手放しは、投入が使っているバッファを返さず、保留の件数も変えない。
#[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn releasing_the_cache_leaves_deferred_releases() {
    use fandhe_silicon_core::fault::{HookFault, inject};
    let device = new_device();
    let freed = device.allocate(64, cases::usage()).expect("allocate");
    let mut encoder = device.create_encoder();
    assert_eq!(device.clear_buffer(&mut encoder, &freed, 0, 64), Ok(()));
    assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
    let token = device.submit(encoder, &[]).expect("submit");
    device.free(freed);
    assert_eq!(device.release_cached_memory(), Ok(0));
    assert_eq!(steps(&device), (1, 0, 0, 1));
    assert_eq!(device.memory_report().held().in_use_bytes(), 64);
    assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
    // 投入の完了だけを待ち、回収できる投入がある状態で手放しても回収しないことを照らす。
    let group = device
        .lock_submissions()
        .pending
        .get(&token.sequence)
        .cloned();
    for command_buffer in group.expect("submitted group") {
        command_buffer.waitUntilCompleted();
    }
    assert_eq!(device.release_cached_memory(), Ok(0));
    assert_eq!(steps(&device), (1, 0, 0, 1));
    let limit = std::time::Duration::from_secs(5);
    assert_eq!(device.wait_blocking(token, Some(limit)), Ok(()));
    assert_eq!(device.poll(token), CompletionState::Complete);
    assert_eq!(device.release_cached_memory(), Ok(64));
    assert_eq!(device.memory_report().held().in_use_bytes(), 0);
}

// TASK-1814 のポインタ。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn placed_allocations_are_refused() {
    let device = new_device();
    crate::placement_support::assert_placement_is_refused(&device, BACKEND);
}

/// 期待は、試験が別に読んだ `hasUnifiedMemory` から作る。捕捉の失敗では、統合メモリかだけが分からなくなる。
// TASK-1814 のポインタ。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_unified_memory_keys_answer_what_is_known() {
    use fandhe_silicon_core::capability::CapabilityLevel;
    use fandhe_silicon_core::memory::{MANAGED_MEMORY_KEYS, UNIFIED_MEMORY};
    let mut device = new_device();
    let unified = MTLCreateSystemDefaultDevice()
        .expect("default device")
        .hasUnifiedMemory();
    println!("unified memory: {unified}");
    let expected = if unified {
        CapabilityLevel::S2
    } else {
        CapabilityLevel::Unsupported
    };
    assert_eq!(device.query(UNIFIED_MEMORY), expected);
    device.capabilities = None;
    assert_eq!(device.query(UNIFIED_MEMORY), CapabilityLevel::S0);
    for &key in MANAGED_MEMORY_KEYS {
        assert_eq!(device.query(key), CapabilityLevel::Unsupported);
    }
}
