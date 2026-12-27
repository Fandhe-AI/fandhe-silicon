//! 計数器と割り当ての報告を CUDA の device で照らす試験（TASK-204 のポインタ）。どの試験も ignore 属性付き。

use super::*;
use crate::resource_report_cases::{self as cases, Probe};

impl Probe for CudaDevice {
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
        self.lock().pool.entries
    }
    /// 解放のときに積んだゼロ化の完了を待つ。
    fn settle(&self) {
        self.stream.synchronize().expect("synchronize");
    }
}

fn open() -> CudaDevice {
    open_device(DeviceRequest {
        backend: BACKEND,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("CUDA device")
}

#[test]
#[ignore = "requires a CUDA device"]
fn allocate_free_reuse_and_destroy_are_counted() {
    cases::allocate_free_reuse_and_destroy(&open());
}

#[test]
#[ignore = "requires a CUDA device"]
fn rejected_calls_change_no_reading() {
    let d = open();
    cases::rejected_calls_change_nothing(&d, d.limits.max_buffer_bytes);
}

#[test]
#[ignore = "requires a CUDA device"]
fn overflowing_the_pool_returns_the_rest() {
    cases::overflowing_the_pool_returns_the_rest(&open(), POOL_MAX_ENTRIES);
}

/// ゼロ化の完了を確かめられないバッファを一覧から外して返すと、下位の解放として数えられる。
/// 確保の後の同期が失敗して `allocate` が誤りを返すときは、どの値も変わらない。
#[test]
#[ignore = "requires a CUDA device"]
fn a_dropped_zeroing_is_counted_and_a_failed_allocation_is_not() {
    use cudarc::driver::sys::CUresult::CUDA_ERROR_INVALID_VALUE;
    let d = open();
    let buffer = d.allocate(64, cases::usage()).expect("allocate");
    d.free(buffer);
    d.injection.arm("cuEventQuery", CUDA_ERROR_INVALID_VALUE);
    let next = d.allocate(64, cases::usage()).expect("allocate");
    assert_eq!(cases::totals(&d), (2, 1, 2, 1));
    cases::assert_consistent(&d);
    let before = (d.internal_counters(), d.allocator_report());
    d.injection.arm("synchronize", CUDA_ERROR_INVALID_VALUE);
    assert!(d.allocate(32, cases::usage()).is_err());
    assert_eq!((d.internal_counters(), d.allocator_report()), before);
    d.free(next);
}

/// GPU に返せずに手放したバッファは、割り当てから外れ、使用中 0 のブロックとして残る。
#[test]
#[ignore = "requires a CUDA device"]
fn a_block_that_could_not_be_returned_stays_in_the_report() {
    use cudarc::driver::sys::CUresult::CUDA_ERROR_INVALID_VALUE;
    let d = open();
    d.release_as_without_pools.store(true, Ordering::SeqCst);
    let buffer = d.allocate(64, cases::usage()).expect("allocate");
    d.injection
        .arm("release_synchronize", CUDA_ERROR_INVALID_VALUE);
    d.destroy(buffer);
    assert_eq!(d.leaked_buffers.load(Ordering::SeqCst), 1);
    assert_eq!(cases::totals(&d), (1, 1, 1, 0));
    let report = d.allocator_report();
    assert!(report.allocations().is_empty());
    let blocks: Vec<_> = report
        .blocks()
        .iter()
        .map(|b| (b.size(), b.used()))
        .collect();
    assert_eq!(blocks, [(64, 0)]);
    let backend = d.internal_counters().backend(cases::KIND);
    assert_eq!(backend.held_bytes(), 64);
}

/// 門で止めた投入が使うバッファの解放と破棄は、受け付けた時点で割り当てから外れ、ブロックは完了の後の回収まで残る。
#[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
#[test]
#[ignore = "requires a CUDA device"]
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
    d.settle();
    cases::reading_the_memory_report_reclaims_nothing(&d, 2);
    assert_eq!(d.wait_blocking(token, None), Ok(()));
    assert_eq!(cases::totals(&d), (2, 2, 2, 1));
    assert_eq!(d.lock().pool.entries, 1);
    cases::assert_consistent(&d);
}

#[test]
#[ignore = "requires a CUDA device"]
fn held_memory_follows_every_step() {
    let d = open();
    cases::held_memory_follows_every_step(&d, d.limits.max_buffer_bytes);
}

/// heap は総量を持つ 1 つだけ。予算と使用量は、値を読む手段をつないでいないので分からない。
#[test]
#[ignore = "requires a CUDA device"]
fn the_heap_is_listed_with_an_unknown_budget() {
    let d = open();
    let unknown = MemoryValue::QueryFailed;
    let size = MemoryValue::Bytes(d.stream.context().total_mem().expect("total_mem") as u64);
    let report = d.memory_report();
    assert_eq!(
        report.heaps(),
        [HeapReport::new(
            HeapKinds::DEVICE_LOCAL,
            size,
            unknown,
            unknown
        )]
    );
    assert_eq!(
        (report.total_budget(), report.total_usage()),
        (unknown, unknown)
    );
}

#[test]
#[ignore = "requires a CUDA device"]
fn unconnected_memory_operations_are_refused() {
    let d = open();
    cases::refuse_the_limit(&d, BACKEND);
    cases::refuse_the_release(&d, BACKEND);
    cases::refuse_the_events(&d, BACKEND);
}

#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a CUDA device"]
fn a_lost_device_keeps_only_its_own_amounts() {
    let d = open();
    cases::a_lost_device_keeps_only_its_own_amounts(&d, || {
        assert_eq!(d.simulate_device_lost(DeviceLostReason::Unknown), Ok(()));
    });
}

// TASK-1814 のポインタ。
#[test]
#[ignore = "requires a CUDA device"]
fn placed_allocations_are_refused() {
    let device = open();
    crate::placement_support::assert_placement_is_refused(&device, BACKEND);
}
