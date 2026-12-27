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
    cases::refuse_the_events(&d, BACKEND);
}

/// `lengths` のバッファを確保して全部 `free` し、0 で埋め終わるまで待つ。
fn free_and_settle(d: &CudaDevice, lengths: &[u64]) {
    for &length in lengths {
        let buffer = d.allocate(length, cases::usage()).expect("allocate");
        d.free(buffer);
    }
    d.settle();
}

/// （再利用の一覧の件数、再利用の回数、解放の保留の件数）。
fn steps(d: &CudaDevice) -> (usize, u64, Option<u64>) {
    let pending = d.pending_release_count();
    let buffers = d.lock();
    (buffers.pool.entries, buffers.pool.reuse_count, pending)
}

/// 手放しは一覧のバッファだけを返し、返した長さの和が答えになる。0 で埋め終えたことは手放しの中で確かめる。
#[test]
#[ignore = "requires a CUDA device"]
fn releasing_the_cache_returns_only_pooled_buffers() {
    let d = open();
    assert_eq!(d.release_cached_memory(), Ok(0));
    let kept = d.allocate(60, cases::usage()).expect("allocate");
    let freed = [16, 24].map(|length| d.allocate(length, cases::usage()).expect("allocate"));
    for buffer in freed {
        d.free(buffer);
    }
    d.settle();
    assert_eq!(steps(&d), (2, 0, Some(0)));
    assert_eq!(d.memory_report().held().cached_bytes(), 0);
    assert_eq!(d.release_cached_memory(), Ok(40));
    assert_eq!(steps(&d), (0, 0, Some(0)));
    assert_eq!(cases::totals(&d), (3, 2, 3, 2));
    let held = d.memory_report().held();
    assert_eq!((held.in_use_bytes(), held.cached_bytes()), (60, 0));
    assert_eq!(held.peak_bytes(), 100);
    cases::assert_consistent(&d);
    assert_eq!(d.release_cached_memory(), Ok(0));
    let next = d.allocate(16, cases::usage()).expect("after release");
    assert_eq!(cases::totals(&d), (4, 2, 4, 2));
    d.free(next);
    d.free(kept);
}

/// 完了を確かめられないバッファは GPU に返すが、答えには入れない。
#[test]
#[ignore = "requires a CUDA device"]
fn a_dropped_zeroing_is_not_part_of_the_released_amount() {
    use cudarc::driver::sys::CUresult::CUDA_ERROR_INVALID_VALUE;
    let d = open();
    let freed = [16, 24].map(|length| d.allocate(length, cases::usage()).expect("allocate"));
    for buffer in freed {
        d.free(buffer);
    }
    d.settle();
    d.injection.arm("cuEventQuery", CUDA_ERROR_INVALID_VALUE);
    assert_eq!(d.release_cached_memory(), Ok(24));
    assert_eq!(cases::totals(&d), (2, 2, 2, 2));
    assert_eq!(d.memory_report().held().in_use_bytes(), 0);
}

/// 返せたことを確かめられなければ、そこで止める。残りは一覧に置かれ、次の手放しで返る。
#[test]
#[ignore = "requires a CUDA device"]
fn an_unconfirmed_release_stops_and_keeps_the_rest() {
    use cudarc::driver::sys::CUresult::CUDA_ERROR_INVALID_VALUE;
    let d = open();
    d.release_as_without_pools.store(true, Ordering::SeqCst);
    let freed = [16, 24].map(|length| d.allocate(length, cases::usage()).expect("allocate"));
    for buffer in freed {
        d.free(buffer);
    }
    d.settle();
    d.injection
        .arm("release_synchronize", CUDA_ERROR_INVALID_VALUE);
    assert!(matches!(
        d.release_cached_memory(),
        Err(ContractError::BackendFailure {
            op: "release_cached_memory",
            ..
        })
    ));
    assert_eq!(steps(&d), (1, 0, Some(0)));
    assert_eq!(cases::totals(&d), (2, 2, 2, 0));
    let held = d.memory_report().held();
    assert_eq!((held.in_use_bytes(), held.cached_bytes()), (16, 24));
    assert_eq!(d.release_cached_memory(), Ok(24));
    assert_eq!(d.memory_report().held().in_use_bytes(), 16);
}

/// 0 で埋め終えたことを確かめられないバッファを返せたことも確かめられなければ、一覧のバッファを返さずに失敗する。
#[test]
#[ignore = "requires a CUDA device"]
fn an_unconfirmed_release_of_a_dropped_zeroing_fails_the_release() {
    use cudarc::driver::sys::CUresult::CUDA_ERROR_INVALID_VALUE;
    let d = open();
    d.release_as_without_pools.store(true, Ordering::SeqCst);
    let freed = [16, 24].map(|length| d.allocate(length, cases::usage()).expect("allocate"));
    for buffer in freed {
        d.free(buffer);
    }
    d.settle();
    d.injection.arm("cuEventQuery", CUDA_ERROR_INVALID_VALUE);
    d.injection
        .arm_next("release_synchronize", CUDA_ERROR_INVALID_VALUE);
    assert!(matches!(
        d.release_cached_memory(),
        Err(ContractError::BackendFailure {
            op: "release_cached_memory",
            ..
        })
    ));
    assert_eq!(steps(&d), (1, 0, Some(0)));
    assert_eq!(cases::totals(&d), (2, 2, 2, 0));
    let held = d.memory_report().held();
    assert_eq!((held.in_use_bytes(), held.cached_bytes()), (16, 24));
    assert_eq!(d.release_cached_memory(), Ok(24));
    assert_eq!(d.memory_report().held().in_use_bytes(), 16);
}

/// 問合せの解決の転送が残っていても、再利用の空きは返る。転送の終わりを確かめていない解決先は保留に残り、返らない。
#[test]
#[ignore = "requires a CUDA device"]
fn the_cache_is_released_while_a_resolve_transfer_remains() {
    use cudarc::driver::sys::CUresult::CUDA_ERROR_INVALID_VALUE;
    use fandhe_silicon_core::query_set::{QuerySetDescriptor, QuerySetOps, QueryType};
    let d = open();
    free_and_settle(&d, &[16, 24]);
    let set = d
        .create_query_set(&QuerySetDescriptor::new(QueryType::Timestamp, 1))
        .expect("query set");
    let dst = d
        .allocate(8, cases::usage() | BufferUsage::QUERY_RESOLVE)
        .expect("destination");
    let mut encoder = d.create_encoder();
    assert_eq!(d.write_timestamp(&mut encoder, &set, 0), Ok(()));
    let resolved = d.resolve_query_set(&mut encoder, &set, 0, 1, &dst, 0);
    assert_eq!(resolved, Ok(()));
    // 投入の中で完了を観測すると解決の転送がそこで走るので、失敗は投入の前に仕込む。
    d.injection.arm("memcpy_htod", CUDA_ERROR_INVALID_VALUE);
    let token = d.submit(encoder, &[]).expect("submit");
    d.settle();
    assert_eq!(d.poll(token), CompletionState::Lost);
    d.lock().unconfirmed_resolve_transfer = true;
    d.free(dst);
    assert_eq!(steps(&d), (2, 0, Some(1)));
    assert_eq!(d.release_cached_memory(), Ok(40));
    assert_eq!(steps(&d), (0, 0, Some(1)));
    assert_eq!(cases::totals(&d), (3, 3, 3, 2));
    let held = d.memory_report().held();
    assert_eq!((held.in_use_bytes(), held.cached_bytes()), (8, 0));
    d.lock().unconfirmed_resolve_transfer = false;
}

/// 手放しは、投入が使っているバッファと 0 で埋めている間のバッファを返さず、保留の件数も変えない。
#[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
#[test]
#[ignore = "requires a CUDA device"]
fn releasing_the_cache_leaves_unfinished_buffers() {
    let d = open();
    let used = d.allocate(64, cases::usage()).expect("allocate");
    let unused = d.allocate(32, cases::usage()).expect("allocate");
    let mut encoder = d.create_encoder();
    assert_eq!(d.clear_buffer(&mut encoder, &used, 0, 64), Ok(()));
    assert_eq!(d.arm_gate(), Ok(()));
    let token = d.submit(encoder, &[]).expect("submit");
    d.free(used);
    // 門の後ろに積まれるので、門を開けるまで 0 で埋め終わらない。
    d.free(unused);
    assert_eq!(steps(&d), (1, 0, Some(1)));
    assert_eq!(d.release_cached_memory(), Ok(0));
    // 途中で門の期限が切れていたら、上の照らしは終わっていないバッファを見ていない。
    assert_eq!(d.poll(token), CompletionState::Pending);
    assert_eq!(steps(&d), (1, 0, Some(1)));
    assert_eq!(d.memory_report().held().in_use_bytes(), 96);
    assert_eq!(d.open_gate(), Ok(()));
    // 回収せずに GPU の完了を待つ。回収できるバッファがあっても、手放しは回収しない。
    d.settle();
    assert_eq!(d.release_cached_memory(), Ok(32));
    assert_eq!(steps(&d), (0, 0, Some(1)));
    assert_eq!(d.wait_blocking(token, None), Ok(()));
    d.settle();
    assert_eq!(d.release_cached_memory(), Ok(64));
    assert_eq!(steps(&d), (0, 0, Some(0)));
    assert_eq!(d.memory_report().held().in_use_bytes(), 0);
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
