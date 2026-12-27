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
    cases::refuse_limit_release_and_events(&new_device(), BACKEND);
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
