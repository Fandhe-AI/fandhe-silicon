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

/// `length` の確保が使用量の上限で断られ、件数・下位の確保の回数・計数器・報告のどれも変わらない。
fn refused_by_the_limit(
    d: &CudaDevice,
    length: u64,
    allocate: impl Fn(u64) -> Result<BufferHandle, ContractError>,
) {
    let read = || {
        let calls = d.native_allocation_calls.load(Ordering::SeqCst);
        let report = (d.allocator_report(), d.memory_report().held());
        (steps(d), calls, d.internal_counters(), report)
    };
    let before = read();
    let expected = ContractError::AllocationFailed {
        requested_bytes: length,
    };
    assert_eq!(allocate(length).err(), Some(expected));
    assert_eq!(read(), before);
}

/// 上限を超える確保は何も変えずに断られ、ちょうどの確保と、空きの再利用は通る。上限を下げても何も手放さない。
#[test]
#[ignore = "requires a CUDA device"]
fn the_memory_limit_refuses_only_what_exceeds_it() {
    let d = open();
    let plain = |length| d.allocate(length, cases::usage());
    let kept = plain(60).expect("allocate");
    free_and_settle(&d, &[40]);
    assert_eq!(d.set_memory_limit(Some(104)), Ok(()));
    assert_eq!(d.memory_report().held().limit(), Some(104));
    refused_by_the_limit(&d, 5, plain);
    // 0 で埋め終えたことを確かめていないので、同じ長さでも空きに数えない。
    refused_by_the_limit(&d, 40, plain);
    let exact = plain(4).expect("exactly the limit");
    let other_usage = cases::usage() | BufferUsage::INDIRECT;
    refused_by_the_limit(&d, 40, |length| d.allocate(length, other_usage));
    let reused = plain(40).expect("reuse");
    assert_eq!(steps(&d), (0, 1, Some(0)));
    assert_eq!(cases::totals(&d), (4, 1, 3, 0));
    d.free(reused);
    d.settle();

    assert_eq!(d.set_memory_limit(Some(1)), Ok(()));
    assert_eq!(steps(&d), (1, 1, Some(0)));
    refused_by_the_limit(&d, 40, plain);
    // 確保の長さの検査は、使用量の上限より先。
    for length in [0, u64::MAX] {
        assert!(matches!(
            plain(length),
            Err(ContractError::InvalidArgument(_))
        ));
    }
    // 手放せば、その分だけ確保できる。
    assert_eq!(d.set_memory_limit(Some(104)), Ok(()));
    refused_by_the_limit(&d, 16, plain);
    assert_eq!(d.release_cached_memory(), Ok(40));
    let after = plain(16).expect("after release");
    assert_eq!(d.set_memory_limit(None), Ok(()));
    let large = plain(256).expect("no limit");
    for buffer in [kept, exact, after, large] {
        d.free(buffer);
    }
}

/// 一時資源は領域の全長で数える。領域を足すときは上限を全長で照らし、空きに置くときは増えない。
#[test]
#[ignore = "requires a CUDA device"]
fn the_memory_limit_counts_a_transient_region_whole() {
    use super::transient_memory::REGION_BYTES;
    let d = open();
    let in_use = || d.memory_report().held().in_use_bytes();
    let transient = |length| d.allocate_transient(length, cases::usage());
    let exportable =
        |length| d.allocate_transient(length, cases::usage() | BufferUsage::EXPORTABLE);
    assert_eq!(d.set_memory_limit(Some(REGION_BYTES - 1)), Ok(()));
    refused_by_the_limit(&d, 64, transient);
    assert_eq!(in_use(), 0);
    // ちょうどは通る。2 つ目は空きに置くので増えない。
    assert_eq!(d.set_memory_limit(Some(REGION_BYTES)), Ok(()));
    let first = transient(64).expect("exactly the limit");
    let second = transient(64).expect("room in the region");
    assert_eq!(in_use(), REGION_BYTES);
    // ふつうの確保に回る一時資源は、長さの分だけ増える。
    refused_by_the_limit(&d, 1, exportable);
    assert_eq!(d.set_memory_limit(Some(REGION_BYTES + 8)), Ok(()));
    let ordinary = exportable(8).expect("exactly the limit");
    assert_eq!(in_use(), REGION_BYTES + 8);
    // 2 つ目の領域は、全長の分の空きが上限に無ければ足さない。
    refused_by_the_limit(&d, REGION_BYTES, transient);
    // 上限をいまの量より下げた後は、空きに置ける確保も断る。
    assert_eq!(d.set_memory_limit(Some(REGION_BYTES - 1)), Ok(()));
    refused_by_the_limit(&d, 64, transient);
    assert_eq!(d.set_memory_limit(Some(2 * REGION_BYTES + 8)), Ok(()));
    let whole = transient(REGION_BYTES).expect("a second region");
    assert_eq!(in_use(), 2 * REGION_BYTES + 8);
    for buffer in [first, second, ordinary, whole] {
        d.free(buffer);
    }
}

/// 使った投入が終わったバッファが保留に残っていても、断る確保は回収しない。
#[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
#[test]
#[ignore = "requires a CUDA device"]
fn a_refused_allocation_does_not_reclaim() {
    let d = open();
    let freed = d.allocate(64, cases::usage()).expect("allocate");
    let mut encoder = d.create_encoder();
    assert_eq!(d.clear_buffer(&mut encoder, &freed, 0, 64), Ok(()));
    assert_eq!(d.arm_gate(), Ok(()));
    d.submit(encoder, &[]).expect("submit");
    d.free(freed);
    assert_eq!(d.open_gate(), Ok(()));
    // 投入の完了だけを待ち、回収の点は通さない。
    d.settle();
    assert_eq!(steps(&d), (0, 0, Some(1)));
    assert_eq!(d.set_memory_limit(Some(100)), Ok(()));
    let plain = |length| d.allocate(length, cases::usage());
    refused_by_the_limit(&d, 65, plain);
    refused_by_the_limit(&d, 64, |length| {
        d.allocate_transient(length, cases::usage())
    });
    assert_eq!(steps(&d), (0, 0, Some(1)));
    // 照らしを通った確保は回収する。
    let next = plain(32).expect("allocate");
    assert_eq!(steps(&d), (1, 0, Some(0)));
    d.free(next);
}

/// 確保の仕方と長さ。
#[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
type Request = (
    fn(&CudaDevice, u64) -> Result<BufferHandle, ContractError>,
    u64,
);

/// 確保が入口で押さえる物の 1 とおり。16 バイトのバッファが 1 つある device で使う。
#[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
struct Entrance {
    /// 確保の前に再利用の空きを用意する。
    prepare: fn(&CudaDevice),
    /// 用意した後の再利用の空き。
    cached: u64,
    /// `outer` がちょうど通る上限。
    limit: u64,
    outer: Request,
    /// `outer` が終わる前に割り込むと、上限を超える確保。
    inner: Request,
}

/// 増える長さ・再利用の一覧の 1 件・空の領域の場所・足す領域の全長。
#[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
fn entrances() -> [Entrance; 4] {
    use super::transient_memory::REGION_BYTES;
    let ordinary = |d: &CudaDevice, length| d.allocate(length, cases::usage());
    let transient = |d: &CudaDevice, length| d.allocate_transient(length, cases::usage());
    let entrance = |prepare, cached, limit, outer, inner| Entrance {
        prepare,
        cached,
        limit,
        outer,
        inner,
    };
    [
        entrance(|_| {}, 0, 16 + 64, (ordinary, 64), (ordinary, 1)),
        entrance(
            |d| {
                free_and_settle(d, &[40]);
                d.settle_pool();
            },
            40,
            16 + 40,
            (ordinary, 40),
            (ordinary, 40),
        ),
        entrance(
            |d| {
                let place = d.allocate_transient(64, cases::usage()).expect("transient");
                d.free(place);
                d.settle();
                d.settle_pool();
            },
            REGION_BYTES,
            16 + REGION_BYTES,
            (transient, REGION_BYTES),
            (transient, 64),
        ),
        entrance(|_| {}, 0, 16 + REGION_BYTES, (transient, 64), (ordinary, 1)),
    ]
}

/// `entrance` を用意し、次の確保の入口が呼ぶ callback を仕込んで、上限を置く。
#[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
fn call_inside_the_next_allocation(
    entrance: &Entrance,
    call: impl FnOnce(&CudaDevice) + Send + 'static,
) -> Arc<CudaDevice> {
    let d = Arc::new(open());
    let used = d.allocate(16, cases::usage()).expect("allocate");
    (entrance.prepare)(&d);
    let mut encoder = d.create_encoder();
    assert_eq!(d.clear_buffer(&mut encoder, &used, 0, 16), Ok(()));
    assert_eq!(d.arm_gate(), Ok(()));
    let token = d.submit(encoder, &[]).expect("submit");
    let called = Arc::new(AtomicU64::new(0));
    let (device, count) = (Arc::clone(&d), Arc::clone(&called));
    d.on_complete(
        token,
        Box::new(move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            call(&device);
        }),
    );
    // 門の期限が切れて登録の中で呼ばれていたら、割り込みは起きない。
    assert_eq!(called.load(Ordering::SeqCst), 0);
    assert_eq!(d.open_gate(), Ok(()));
    d.settle();
    let held = d.memory_report().held();
    assert_eq!(
        (held.in_use_bytes(), held.cached_bytes()),
        (16, entrance.cached)
    );
    assert_eq!(d.set_memory_limit(Some(entrance.limit)), Ok(()));
    d
}

/// 確保の入口が呼ぶ callback の中の確保は、外側が押さえた分を引いた残りで照らされて断られ、外側は通る。
/// 押さえた空きは、callback の中の手放しでも返らない。
#[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
#[test]
#[ignore = "requires a CUDA device"]
fn an_allocation_inside_a_callback_is_refused_at_its_own_entrance() {
    for entrance in entrances() {
        let interrupted = Arc::new(AtomicU64::new(0));
        let count = Arc::clone(&interrupted);
        let (inner, length) = entrance.inner;
        let d = call_inside_the_next_allocation(&entrance, move |d| {
            refused_by_the_limit(d, length, |length| inner(d, length));
            assert_eq!(d.release_cached_memory(), Ok(0));
            count.fetch_add(1, Ordering::SeqCst);
        });
        let (outer, length) = entrance.outer;
        let buffer = outer(&d, length).expect("exactly the limit");
        assert_eq!(interrupted.load(Ordering::SeqCst), 1);
        let held = d.memory_report().held();
        assert_eq!(
            (held.in_use_bytes(), held.cached_bytes()),
            (entrance.limit, 0)
        );
        d.free(buffer);
    }
}

/// callback の panic で確保が抜けても、押さえた物は戻り、同じ確保がちょうど通る。
#[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
#[test]
#[ignore = "requires a CUDA device"]
fn a_panicking_callback_gives_the_hold_back() {
    for entrance in entrances() {
        let d = call_inside_the_next_allocation(&entrance, |_| panic!("callback"));
        let (outer, length) = entrance.outer;
        let unwound = catch_unwind(AssertUnwindSafe(|| outer(&d, length)));
        assert!(unwound.is_err());
        let buffer = outer(&d, length).expect("exactly the limit");
        assert_eq!(d.memory_report().held().in_use_bytes(), entrance.limit);
        d.free(buffer);
    }
}

/// 下位の確保が失敗しても、押さえた長さは残らない。
#[test]
#[ignore = "requires a CUDA device"]
fn a_failed_allocation_gives_its_length_back_to_the_limit() {
    use cudarc::driver::sys::CUresult::CUDA_ERROR_OUT_OF_MEMORY;
    let d = open();
    assert_eq!(d.set_memory_limit(Some(64)), Ok(()));
    d.injection.arm("alloc_zeros", CUDA_ERROR_OUT_OF_MEMORY);
    assert!(d.allocate(64, cases::usage()).is_err());
    let next = d.allocate(64, cases::usage()).expect("exactly the limit");
    assert_eq!(d.memory_report().held().in_use_bytes(), 64);
    d.free(next);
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

// TASK-1816 のポインタ。
#[test]
#[ignore = "requires a CUDA device"]
fn a_gpu_only_allocation_is_accepted_and_a_tile_only_one_is_refused() {
    use fandhe_silicon_core::capability::CapabilityLevel;
    use fandhe_silicon_core::memory::{
        AllocationDescriptor, MEMORY_PLACEMENT, MemoryAdvice, MemoryLocation, MemoryPlacement,
    };
    let device = open();
    assert_ne!(device.query(MEMORY_PLACEMENT), CapabilityLevel::Unsupported);
    let of = |placement| AllocationDescriptor::new(64, BufferUsage::STORAGE, placement);
    let buffer = device
        .allocate_placed(&of(MemoryPlacement::GpuOnly))
        .expect("gpu only");
    assert_eq!(buffer.size(), 64);
    assert!(matches!(
        device.is_write_combined(&buffer),
        Err(ContractError::InvalidArgument(_))
    ));
    let tile_only = of(MemoryPlacement::TileOnly);
    assert_eq!(
        device.allocate_placed(&tile_only).map(drop),
        Err(ContractError::Unsupported {
            op: "allocate_placed",
            backend: BACKEND,
        })
    );
    // 組の誤りは、置き場を扱うかより先に断る。
    let bad_pair = of(MemoryPlacement::TileOnly).with_write_combined(true);
    assert!(matches!(
        device.allocate_placed(&bad_pair),
        Err(ContractError::InvalidArgument(_))
    ));
    // `Unified` でないバッファは、移す・助言するを `InvalidArgument` で断る。捨てる 2 つは扱わない。
    for result in [
        device.prefetch_buffer(&buffer, 0, 4, MemoryLocation::Device),
        device.advise_buffer(&buffer, 0, 4, MemoryAdvice::ReadMostly),
    ] {
        assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
    }
    for (result, op) in [
        (device.discard_buffer(&buffer, 0, 4), "discard_buffer"),
        (
            device.discard_and_prefetch_buffer(&buffer, 0, 4, MemoryLocation::Host),
            "discard_and_prefetch_buffer",
        ),
    ] {
        assert_eq!(
            result,
            Err(ContractError::Unsupported {
                op,
                backend: BACKEND,
            })
        );
    }
    device.free(buffer);
}

// TASK-1816 のポインタ。
#[cfg(feature = "native-blocking-wait")]
#[test]
#[ignore = "requires a CUDA device with managed memory"]
fn a_unified_allocation_is_zeroed_readable_and_never_pooled() {
    use fandhe_silicon_core::memory::{AllocationDescriptor, MemoryPlacement};
    let device = open();
    let usage = BufferUsage::UPLOAD | BufferUsage::DOWNLOAD | BufferUsage::STORAGE;
    let desc = AllocationDescriptor::new(4096, usage, MemoryPlacement::Unified);
    let buffer = device.allocate_placed(&desc).expect("unified");
    assert_eq!(device.is_write_combined(&buffer), Ok(false));
    assert_eq!(
        device.download_blocking(&buffer, 0, 4096),
        Ok(vec![0; 4096])
    );
    device.upload(&buffer, 4, &[7, 8, 9, 10]).expect("upload");
    assert_eq!(
        device.download_blocking(&buffer, 0, 12),
        Ok(vec![0, 0, 0, 0, 7, 8, 9, 10, 0, 0, 0, 0])
    );
    let pooled = device.lock().pool.entries;
    device.free(buffer);
    assert_eq!(device.lock().pool.entries, pooled);
    // 解放は印の完了の後。同期してから回収の点を通す。
    device.stream.synchronize().expect("synchronize");
    device.release_cached_memory().expect("release");
    assert_eq!(device.pending_release_count(), Some(0));
}

// TASK-1816 のポインタ。
/// `Unified` のバッファを、`Unified` どうしと device のメモリとの間のコピー・クリア・破棄に通す。device のメモリは
/// `allocate` で取る（`GpuOnly` の置き場は、コピーに要る `UPLOAD`・`DOWNLOAD` の用途を受けない）。
#[cfg(feature = "native-blocking-wait")]
#[test]
#[ignore = "requires a CUDA device with managed memory"]
fn a_unified_buffer_is_copied_cleared_and_destroyed() {
    use fandhe_silicon_core::memory::{AllocationDescriptor, MemoryPlacement};
    let d = open();
    let desc = AllocationDescriptor::new(64, cases::usage(), MemoryPlacement::Unified);
    let [src, peer, dst] = [(); 3].map(|()| d.allocate_placed(&desc).expect("unified"));
    let device_only = d.allocate(64, cases::usage()).expect("allocate");
    d.upload(&src, 0, &[5; 64]).expect("upload");
    let mut e = d.create_encoder();
    for (from, to) in [(&src, &peer), (&peer, &device_only), (&device_only, &dst)] {
        assert_eq!(d.copy_buffer_to_buffer(&mut e, from, 0, to, 0, 64), Ok(()));
    }
    assert_eq!(d.clear_buffer(&mut e, &src, 0, 32), Ok(()));
    let token = d.submit(e, &[]).expect("submit");
    assert_eq!(d.wait_blocking(token, None), Ok(()));
    assert_eq!(d.download_blocking(&peer, 0, 64), Ok(vec![5; 64]));
    assert_eq!(d.download_blocking(&dst, 0, 64), Ok(vec![5; 64]));
    let mut cleared = vec![0; 32];
    cleared.resize(64, 5);
    assert_eq!(d.download_blocking(&src, 0, 64), Ok(cleared));

    let returned = || d.returned_buffers.load(Ordering::SeqCst);
    let (before, pooled) = (returned(), d.lock().pool.entries);
    d.destroy(src);
    d.destroy(peer);
    d.destroy(dst);
    assert_eq!(d.lock().pool.entries, pooled);
    // 解放は印の完了の後。同期してから回収の点を通す。
    d.stream.synchronize().expect("synchronize");
    d.release_cached_memory().expect("release");
    assert_eq!(d.pending_release_count(), Some(0));
    assert_eq!(returned() - before, 3);
    d.destroy(device_only);
}

// TASK-1816 のポインタ。
/// カーネルが `Unified` のバッファを読み書きした値を CPU の参照と照らす。2 回目の投入では、完了を待たずに 2 本を `free` し、
/// その後にも投入が未完了に見えたときだけ、まだ手放していないことを照らす。未完了の間に `free` できたかは決まらないので、
/// 見えた状態を出力して記録に残す。
#[cfg(feature = "native-blocking-wait")]
#[test]
#[ignore = "requires a CUDA device with managed memory"]
fn a_kernel_reads_and_writes_unified_buffers_with_a_free_right_after_the_submit() {
    use super::dispatch_device_tests::{SCALE, pipeline, read_floats, within};
    use fandhe_silicon_core::memory::{AllocationDescriptor, MemoryPlacement};
    const LEN: u32 = 1024;
    within(|| {
        let d = open();
        let p = pipeline(&d, SCALE, "scale", vec![0, 1, 2, 3, 4]);
        let usage = BufferUsage::UPLOAD | BufferUsage::DOWNLOAD | BufferUsage::STORAGE;
        let desc = AllocationDescriptor::new(u64::from(LEN) * 4, usage, MemoryPlacement::Unified);
        let [inp, mid, out] = [(); 3].map(|()| d.allocate_placed(&desc).expect("unified"));
        let input: Vec<f32> = (0..LEN).map(|i| i as f32).collect();
        let bytes: Vec<u8> = input.iter().flat_map(|v| v.to_ne_bytes()).collect();
        d.upload(&inp, 0, &bytes).expect("upload");
        // `to[i] = from[i] * 2 + 1` を全部の要素に当てる。
        let scale = |e: &mut CommandEncoder, from: &BufferHandle, to: &BufferHandle| {
            d.dispatch_ex(
                e,
                &p,
                &[Binding::new(0, to, 0), Binding::new(1, from, 0)],
                &[
                    ConstantBinding::new(2, &2.0_f32.to_ne_bytes()),
                    ConstantBinding::new(3, &1.0_f32.to_ne_bytes()),
                    ConstantBinding::new(4, &LEN.to_ne_bytes()),
                ],
                [LEN / 32, 1, 1],
                [32, 1, 1],
                &[],
            )
            .expect("dispatch_ex");
        };
        let mut e = d.create_encoder();
        scale(&mut e, &inp, &out);
        let token = d.submit(e, &[]).expect("submit");
        d.wait_blocking(token, None).expect("wait");
        let once: Vec<f32> = input.iter().map(|v| v * 2.0 + 1.0).collect();
        assert_eq!(read_floats(&d, &out), once);

        let returned = || d.returned_buffers.load(Ordering::SeqCst);
        let before = returned();
        let mut e = d.create_encoder();
        scale(&mut e, &inp, &mid);
        scale(&mut e, &mid, &out);
        let token = d.submit(e, &[]).expect("submit");
        d.free(inp);
        d.free(mid);
        // 状態は最後に読む。ここで未完了なら、先に読んだ 2 つの時点でも未完了だった。
        let (gone, held) = (returned() - before, d.pending_release_count());
        let state = d.poll(token);
        println!("submission after free: {state:?}");
        match state {
            CompletionState::Pending => assert_eq!((gone, held), (0, Some(2))),
            other => assert_eq!(other, CompletionState::Complete),
        }
        d.wait_blocking(token, None).expect("wait");
        let twice: Vec<f32> = once.iter().map(|v| v * 2.0 + 1.0).collect();
        assert_eq!(read_floats(&d, &out), twice);
        d.free(out);
        // 解放は印の完了の後。同期してから回収の点を通す。
        assert_eq!(d.poll(token), CompletionState::Complete);
        d.stream.synchronize().expect("synchronize");
        d.release_cached_memory().expect("release");
        assert_eq!(d.pending_release_count(), Some(0));
        assert_eq!(returned() - before, 3);
    });
}

// TASK-1816 のポインタ。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a CUDA device"]
fn a_lost_device_refuses_placed_allocations() {
    use fandhe_silicon_core::memory::{AllocationDescriptor, MemoryPlacement};
    let device = open();
    let desc = AllocationDescriptor::new(64, BufferUsage::STORAGE, MemoryPlacement::GpuOnly);
    let buffer = device.allocate_placed(&desc).expect("allocate");
    assert_eq!(
        device.simulate_device_lost(DeviceLostReason::Unknown),
        Ok(())
    );
    // 組の誤りよりも先に断る。
    let cpu_visible =
        AllocationDescriptor::new(64, BufferUsage::STORAGE, MemoryPlacement::CpuVisible);
    for desc in [desc, desc.with_write_combined(true), cpu_visible] {
        assert!(matches!(
            device.allocate_placed(&desc),
            Err(ContractError::DeviceLost { .. })
        ));
    }
    assert!(matches!(
        device.is_write_combined(&buffer),
        Err(ContractError::DeviceLost { .. })
    ));
    crate::placement_support::assert_managed_memory_ops(&device, &buffer, |_| {
        ContractError::DeviceLost {
            generation: device.current_generation(),
        }
    });
    device.destroy(buffer);
}

// TASK-1816 のポインタ。
#[test]
#[ignore = "requires a CUDA device"]
fn a_budgeted_allocation_is_refused_without_changing_anything() {
    use fandhe_silicon_core::memory::{AllocationDescriptor, MemoryPlacement};
    let device = open();
    let desc = AllocationDescriptor::new(64, BufferUsage::STORAGE, MemoryPlacement::GpuOnly);
    let budgeted = desc.with_within_budget(true);
    // 上限を 1 本分にして、断った確保が押さえた長さを戻すことも見る。
    device.set_memory_limit(Some(64)).expect("limit");
    // 空きが再利用の一覧にある状態と、無い状態の両方で断る。
    for pooled in [false, true] {
        if pooled {
            let buffer = device.allocate_placed(&desc).expect("allocate");
            device.free(buffer);
            device.stream.synchronize().expect("synchronize");
            // 0 埋めの完了を照らして、空きを使える側に移す。
            assert!(device.settle_pool());
        }
        // `memory_report` も同じ錠を取るので、件数は別の文で読んで錠を放す。
        let entries = device.lock().pool.entries;
        let before = (entries, device.memory_report());
        // すぐに取り出せる空きが、狙ったとおりに在るか無いか。
        let ready = if pooled { 64 } else { 0 };
        assert_eq!(before.1.held().cached_bytes(), ready);
        assert!(matches!(
            device.allocate_placed(&budgeted),
            Err(ContractError::BackendFailure { .. })
        ));
        let entries = device.lock().pool.entries;
        assert_eq!((entries, device.memory_report()), before);
    }
    // 断った後も、指定の無い確保は通る。
    let buffer = device.allocate_placed(&desc).expect("allocate");
    device.free(buffer);
}

// TASK-1814 のポインタ。
#[test]
#[ignore = "requires a CUDA device"]
fn the_unified_memory_keys_answer_what_is_known() {
    use cudarc::driver::sys::CUdevice_attribute as Attr;
    use fandhe_silicon_core::capability::CapabilityLevel;
    use fandhe_silicon_core::memory::{MANAGED_MEMORY_KEYS, UNIFIED_MEMORY};
    let device = open();
    // 属性は、device とは別に開いた context で読み直す。
    let ctx = cudarc::driver::CudaContext::new(0).expect("context");
    let read = |attr| ctx.attribute(attr).expect("attribute");
    let integrated = read(Attr::CU_DEVICE_ATTRIBUTE_INTEGRATED);
    let unified = match integrated {
        0 => CapabilityLevel::Unsupported,
        1 => CapabilityLevel::S2,
        _ => CapabilityLevel::S0,
    };
    assert_eq!(device.query(UNIFIED_MEMORY), unified);
    let concurrent = read(Attr::CU_DEVICE_ATTRIBUTE_CONCURRENT_MANAGED_ACCESS);
    let pageable = read(Attr::CU_DEVICE_ATTRIBUTE_PAGEABLE_MEMORY_ACCESS);
    let tables = read(Attr::CU_DEVICE_ATTRIBUTE_PAGEABLE_MEMORY_ACCESS_USES_HOST_PAGE_TABLES);
    // `MANAGED_MEMORY_KEYS` の中の位置（明示だけ・ソフトウェア・ハードウェア・制限あり）。決まらなければ `None`。
    let expected = match (concurrent, pageable, tables) {
        (0, _, _) => Some(3),
        (1, 0, _) => Some(0),
        (1, 1, 0) => Some(1),
        (1, 1, 1) => Some(2),
        _ => None,
    };
    for (index, &key) in MANAGED_MEMORY_KEYS.iter().enumerate() {
        let level = device.query(key);
        assert_eq!(device.query_ex(key).level, level);
        let want = match expected {
            None => CapabilityLevel::S0,
            Some(at) if at == index => CapabilityLevel::S2,
            Some(_) => CapabilityLevel::Unsupported,
        };
        assert_eq!(level, want, "{index}");
    }
    // 実行した device がどの区分かを、記録に残せるように出す。
    println!("integrated={integrated} concurrent={concurrent}");
    println!("pageable={pageable} host_page_tables={tables}");
}

// TASK-1816 のポインタ。
#[cfg(feature = "native-blocking-wait")]
#[test]
#[ignore = "requires a CUDA device with managed memory"]
fn prefetch_and_advise_keep_the_contents_and_discard_stays_unsupported() {
    use cudarc::driver::sys::CUdevice_attribute as Attr;
    use fandhe_silicon_core::memory::{
        AllocationDescriptor, MemoryAdvice, MemoryLocation, MemoryPlacement,
    };
    let device = open();
    let ctx = cudarc::driver::CudaContext::new(0).expect("context");
    let concurrent = ctx
        .attribute(Attr::CU_DEVICE_ATTRIBUTE_CONCURRENT_MANAGED_ACCESS)
        .expect("attribute")
        == 1;
    let usage = BufferUsage::UPLOAD | BufferUsage::DOWNLOAD | BufferUsage::STORAGE;
    let desc = AllocationDescriptor::new(8192, usage, MemoryPlacement::Unified);
    let buffer = device.allocate_placed(&desc).expect("unified");
    device.upload(&buffer, 0, &[5; 8192]).expect("upload");
    for to in [MemoryLocation::Device, MemoryLocation::Host] {
        let got = device.prefetch_buffer(&buffer, 4096, 4096, to);
        let want = if concurrent {
            Ok(())
        } else {
            Err(ContractError::Unsupported {
                op: "prefetch_buffer",
                backend: BACKEND,
            })
        };
        assert_eq!(got, want, "{to:?}");
        // 長さ 0 は、同時に使える device では何も積まずに `Ok`。使えない device は長さ 0 でも断る。
        assert_eq!(device.prefetch_buffer(&buffer, 8192, 0, to), want, "{to:?}");
    }
    assert_eq!(
        device.advise_buffer(&buffer, 8192, 0, MemoryAdvice::ReadMostly),
        Ok(())
    );
    for advice in [
        MemoryAdvice::ReadMostly,
        MemoryAdvice::PreferredLocation(MemoryLocation::Device),
        MemoryAdvice::PreferredLocation(MemoryLocation::Host),
        MemoryAdvice::AccessedByDevice,
    ] {
        // 助言を受けない device は `BackendFailure` を返しうるので、返しは出力して記録に残す。
        let got = device.advise_buffer(&buffer, 0, 8192, advice);
        println!("{advice:?}: {got:?}");
        assert!(
            matches!(got, Ok(()) | Err(ContractError::BackendFailure { .. })),
            "{advice:?}: {got:?}"
        );
    }
    assert_eq!(
        device.download_blocking(&buffer, 0, 8192),
        Ok(vec![5; 8192])
    );
    assert!(matches!(
        device.prefetch_buffer(&buffer, 4096, 4097, MemoryLocation::Device),
        Err(ContractError::InvalidArgument(_))
    ));
    assert_eq!(
        device.discard_buffer(&buffer, 0, 8192),
        Err(ContractError::Unsupported {
            op: "discard_buffer",
            backend: BACKEND,
        })
    );
    let plain = device.allocate(64, BufferUsage::STORAGE).expect("allocate");
    assert!(matches!(
        device.advise_buffer(&plain, 0, 64, MemoryAdvice::ReadMostly),
        Err(ContractError::InvalidArgument(_))
    ));
    device.free(plain);
    device.free(buffer);
}

// TASK-1817 のポインタ。
#[test]
#[ignore = "requires a CUDA device"]
fn heap_operations_are_unsupported() {
    let device = open();
    crate::placement_support::assert_heap_is_refused(&device, BACKEND);
}
