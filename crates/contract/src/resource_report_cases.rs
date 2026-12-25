//! 計数器と割り当ての報告の device の要る試験の、背後実装によらない本体（TASK-204 のポインタ）。
//!
//! 背後実装ごとの試験は [`Probe`] を実装して本体を呼ぶ。device は試験ごとに新しく作った物を渡す。

use fandhe_silicon_core::allocator_report::{
    AllocatorReport, InternalCounters, ResourceKind, check_allocator_report,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MemoryOps};

/// 数える資源の種別。
pub(crate) const KIND: ResourceKind = ResourceKind::Buffer;

/// 本体が device に触る口。
pub(crate) trait Probe {
    /// メモリ操作の口。
    fn memory(&self) -> &dyn MemoryOps;
    /// 計数器の写し。
    fn counters(&self) -> InternalCounters;
    /// 割り当ての報告。
    fn report(&self) -> AllocatorReport;
    /// 再利用の一覧にあるバッファの数。
    fn pooled(&self) -> usize;
    /// 解放したバッファを、次の確保が再利用できる状態にする。
    fn settle(&self);
}

/// 確保の用途。
pub(crate) fn usage() -> BufferUsage {
    BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
}

/// （作成、解放、下位の確保、下位の解放）。
pub(crate) fn totals(probe: &dyn Probe) -> (u64, u64, u64, u64) {
    let counters = probe.counters();
    let (core, backend) = (counters.core(KIND), counters.backend(KIND));
    (
        core.created(),
        core.released(),
        backend.lower_allocations(),
        backend.lower_releases(),
    )
}

/// 計数器・報告・再利用の一覧・解放の保留の数が、互いに合うことを照らす。
pub(crate) fn assert_consistent(probe: &dyn Probe) {
    let (counters, report) = (probe.counters(), probe.report());
    let (core, backend) = (counters.core(KIND), counters.backend(KIND));
    assert_eq!(check_allocator_report(&report), Ok(()));
    assert_eq!(core.live(), report.allocations().len() as u64);
    assert_eq!(
        backend.lower_allocations() - backend.lower_releases(),
        report.blocks().len() as u64
    );
    let sizes: u64 = report.blocks().iter().map(|block| block.size()).sum();
    assert_eq!(backend.held_bytes(), sizes);
    assert_eq!(
        core.pending_release(),
        probe.memory().pending_release_count()
    );
    let pending = core.pending_release().expect("pending count") as usize;
    assert_eq!(
        report.blocks().len(),
        report.allocations().len() + probe.pooled() + pending
    );
    assert_eq!(counters.naming_failures(), 0);
}

/// 報告の割り当ての大きさを小さい順に並べたもの。
pub(crate) fn sizes(probe: &dyn Probe) -> Vec<u64> {
    let mut sizes: Vec<u64> = probe
        .report()
        .allocations()
        .iter()
        .map(|a| a.size())
        .collect();
    sizes.sort_unstable();
    sizes
}

/// 確保・解放・再利用・破棄のそれぞれで、決まった値だけが変わる。
pub(crate) fn allocate_free_reuse_and_destroy(probe: &dyn Probe) {
    let memory = probe.memory();
    assert_eq!(totals(probe), (0, 0, 0, 0));
    assert_eq!(probe.report(), AllocatorReport::default());
    assert_consistent(probe);

    let a = memory.allocate(64, usage()).expect("allocate");
    let b = memory.allocate(4096, usage()).expect("allocate");
    assert_eq!(totals(probe), (2, 0, 2, 0));
    assert_eq!(sizes(probe), [64, 4096]);
    assert_consistent(probe);
    for allocation in probe.report().allocations() {
        assert_eq!((allocation.name(), allocation.user_data()), (None, None));
    }

    let held = probe.counters().backend(KIND).held_bytes();
    memory.free(a);
    assert_eq!(totals(probe), (2, 1, 2, 0));
    assert_eq!(sizes(probe), [4096]);
    assert_eq!(probe.counters().backend(KIND).held_bytes(), held);
    assert_consistent(probe);

    probe.settle();
    let again = memory.allocate(64, usage()).expect("allocate");
    assert_eq!(totals(probe), (3, 1, 2, 0));
    assert_eq!(sizes(probe), [64, 4096]);
    assert_consistent(probe);

    memory.destroy(again);
    assert_eq!(totals(probe), (3, 2, 2, 1));
    assert_eq!(probe.report().blocks().len(), 1);
    assert_consistent(probe);
    memory.destroy(b);
    assert_eq!(totals(probe), (3, 3, 2, 2));
    assert_eq!(probe.report(), AllocatorReport::default());
    assert_eq!(probe.counters().backend(KIND).held_bytes(), 0);
    assert_consistent(probe);
}

/// 拒まれた確保と、別の device・表に無い・解放済みのハンドルの解放と破棄は、どの値も変えない。
///
/// 保留中の解放が無い状態で確かめる。
/// `limit` は device の確保の上限。
pub(crate) fn rejected_calls_change_nothing(probe: &dyn Probe, limit: u64) {
    let memory = probe.memory();
    let own = memory.allocate(64, usage()).expect("allocate");
    let gone = memory.allocate(64, usage()).expect("allocate");
    let forged = |from: &BufferHandle, id: u64, device: u64| {
        BufferHandle::__backend_new(
            from.__backend_generation(),
            id,
            device,
            from.size(),
            from.usage(),
        )
    };
    let (id, device) = (own.__backend_id(), own.__backend_device_id());
    let gone_id = gone.__backend_id();
    memory.free(gone);
    let before = (probe.counters(), probe.report());
    for length in [0, limit.saturating_add(1)] {
        assert!(matches!(
            memory.allocate(length, usage()),
            Err(ContractError::InvalidArgument(_))
        ));
    }
    let bad = [
        (id, device ^ u64::MAX),
        (u64::MAX, device),
        (gone_id, device),
    ];
    for (id, device) in bad {
        memory.free(forged(&own, id, device));
        memory.destroy(forged(&own, id, device));
        assert_eq!((probe.counters(), probe.report()), before);
    }
    assert_consistent(probe);
    memory.free(own);
    assert_consistent(probe);
}

/// 再利用の一覧の上限を超えて解放した分だけが、下位の解放として数えられる。`capacity` は一覧の件数の上限。
pub(crate) fn overflowing_the_pool_returns_the_rest(probe: &dyn Probe, capacity: usize) {
    let memory = probe.memory();
    let handles: Vec<BufferHandle> = (0..capacity + 3)
        .map(|_| memory.allocate(32, usage()).expect("allocate"))
        .collect();
    let all = handles.len() as u64;
    for handle in handles {
        memory.free(handle);
        assert_consistent(probe);
    }
    assert_eq!(probe.pooled(), capacity);
    assert_eq!(totals(probe), (all, all, all, 3));
    let report = probe.report();
    assert!(report.allocations().is_empty());
    assert_eq!(report.blocks().len(), capacity);
    assert!(report.blocks().iter().all(|block| block.used() == 0));
}
