//! バッファの確保と解放の数え上げと、下位の確保（ブロック）の台帳（TASK-204 のポインタ）。
//!
//! 背後実装が、バッファの表と同じ錠の中で出来事ごとに 1 回ずつ呼ぶ。下位の API は呼ばず、`unsafe` を持たない。
//! 数えるのはバッファだけで、テクスチャ・描画先・問合せの組は数えない。

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use fandhe_silicon_core::allocator_report::{
    AllocationReport, AllocatorReport, InternalCounters, MemoryBlockReport, ResourceKind,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{HeldMemory, check_memory_limit};

/// バッファの出来事の累積。足し算は `u64::MAX` で、引き算は 0 で止まる。
#[derive(Debug, Default)]
pub(crate) struct ResourceCounts {
    created: AtomicU64,
    released: AtomicU64,
    lower_allocations: AtomicU64,
    lower_releases: AtomicU64,
    held_bytes: AtomicU64,
}

/// `value` に `step` を当てた値を置く。
fn apply(value: &AtomicU64, step: impl Fn(u64) -> u64) {
    value.update(Ordering::Relaxed, Ordering::Relaxed, step);
}

impl ResourceCounts {
    /// `allocate`・`allocate_transient` が `Ok` を返すと決まったときに 1 回呼ぶ。再利用の一覧から取り出した確保でも呼ぶ。
    pub(crate) fn record_allocated(&self) {
        apply(&self.created, |now| now.saturating_add(1));
    }

    /// 表にあるハンドルの解放か破棄を受け付けたときに 1 回呼ぶ。手放しを遅らせるときも、受け付けた時点で呼ぶ。
    pub(crate) fn record_freed(&self) {
        apply(&self.released, |now| now.saturating_add(1));
    }

    /// 値の写し。`pending_release` は `MemoryOps::pending_release_count` が返す値を渡す。
    ///
    /// 失敗を返す命名の呼び出しをする背後実装は無いので、命名の失敗の数は 0 のまま。
    pub(crate) fn snapshot(&self, pending_release: Option<u64>) -> InternalCounters {
        let read = |value: &AtomicU64| value.load(Ordering::Relaxed);
        let mut counters = InternalCounters::new();
        counters.set_core_totals(
            ResourceKind::Buffer,
            read(&self.created),
            read(&self.released),
        );
        counters.set_backend_totals(
            ResourceKind::Buffer,
            read(&self.lower_allocations),
            read(&self.lower_releases),
            read(&self.held_bytes),
        );
        counters.set_pending_release(ResourceKind::Buffer, pending_release);
        counters
    }
}

/// 下位の API で確保して、まだ返していないブロックの台帳。バッファの表の錠の中に置く。
///
/// 鍵は背後実装が確保ごとに払い出す番号（slot）。
/// 台帳にあるブロックの確保の長さの和と、その最大も持つ。
#[derive(Debug, Default)]
pub(crate) struct BlockLedger {
    blocks: BTreeMap<u64, Block>,
    requested_total: u64,
    peak: u64,
    /// 使用量の上限。
    limit: Option<u64>,
    /// 終わっていない確保が押さえている長さの和。報告の量には入らない。
    reserved: u64,
}

/// 使用量の上限。上限を扱う背後実装だけが呼ぶ。
#[cfg_attr(
    not(any(
        all(feature = "backend-metal", target_os = "macos"),
        feature = "backend-cuda"
    )),
    allow(dead_code)
)]
impl BlockLedger {
    /// 上限を置き換える。いまの和より小さくてもよい。
    pub(crate) fn set_limit(&mut self, limit: Option<u64>) {
        self.limit = limit;
    }

    /// 長さ `requested` の確保で `growth` だけ増えても上限を超えないかを照らす。何も変えない。
    /// 押さえている長さも、持っている量に数える。
    pub(crate) fn check_limit(&self, growth: u64, requested: u64) -> Result<(), ContractError> {
        let held = self.requested_total.saturating_add(self.reserved);
        check_memory_limit(held, growth, self.limit, requested)
    }
}

/// 照らしの後で表の錠を放す背後実装だけが呼ぶ。
#[cfg_attr(
    not(any(
        all(feature = "backend-metal", target_os = "macos"),
        feature = "backend-cuda"
    )),
    allow(dead_code)
)]
impl BlockLedger {
    /// 長さ `requested` の確保で `length` だけ増えても上限を超えないかを照らし、通れば `length` を押さえる。
    /// 錠を放している間の別の確保は、押さえた分を引いた残りで照らされる。
    ///
    /// `Ok` を返したら、確保の成否に依らず [`Self::unreserve`] を同じ長さで 1 回呼ぶ。
    pub(crate) fn reserve(&mut self, length: u64, requested: u64) -> Result<(), ContractError> {
        self.check_limit(length, requested)?;
        self.reserved = self.reserved.saturating_add(length);
        Ok(())
    }

    /// 押さえた長さを戻す。成功した確保は、同じ錠の中で [`Self::record_new`] を呼んで数える。
    pub(crate) fn unreserve(&mut self, length: u64) {
        self.reserved = self.reserved.saturating_sub(length);
    }
}

/// 照らしを通って押さえた長さ。下位の確保の間は表の錠を放すので、その間の別の確保は、この分を引いた残りで
/// 照らされる。
///
/// [`Self::settle`] せずに落とすと、長さを戻す。戻すときに `state` の錠を取る。[`Self::hold`] が錠を受け取って放すので、
/// 押さえたときの錠を持ったまま落とすことは無い。
#[cfg_attr(
    not(all(feature = "backend-metal", target_os = "macos")),
    allow(dead_code)
)]
pub(crate) struct Reservation<'a, S> {
    state: &'a Mutex<S>,
    ledger: fn(&mut S) -> &mut BlockLedger,
    length: u64,
}

#[cfg_attr(
    not(all(feature = "backend-metal", target_os = "macos")),
    allow(dead_code)
)]
impl<'a, S> Reservation<'a, S> {
    /// `held`（`state` の錠）の中の台帳で照らして押さえ、錠を放す。超えるときは台帳を変えずに `AllocationFailed`。
    pub(crate) fn hold(
        mut held: MutexGuard<'a, S>,
        state: &'a Mutex<S>,
        ledger: fn(&mut S) -> &mut BlockLedger,
        length: u64,
        requested: u64,
    ) -> Result<Self, ContractError> {
        ledger(&mut held).reserve(length, requested)?;
        drop(held);
        Ok(Self {
            state,
            ledger,
            length,
        })
    }

    /// 錠を取り、押さえた長さを戻して、錠を返す。下位の確保ができた呼び出し元が、返った錠の中で
    /// [`BlockLedger::record_new`] を呼んで数える。
    pub(crate) fn settle(mut self) -> MutexGuard<'a, S> {
        let mut held = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        (self.ledger)(&mut held).unreserve(std::mem::take(&mut self.length));
        held
    }
}

impl<S> Drop for Reservation<'_, S> {
    fn drop(&mut self) {
        if self.length != 0 {
            let mut held = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            (self.ledger)(&mut held).unreserve(self.length);
        }
    }
}

/// ブロック 1 つの大きさ（バイト）。
#[derive(Debug, Clone, Copy)]
struct Block {
    /// 下位に求めた大きさ。
    size: u64,
    /// `allocate` が受けた長さ。`size` は下位の決まりで丸めた値になりうる。
    /// 一時資源の領域のように割り当てが複数載るブロックでは、ブロックの全長。
    requested: u64,
}

impl BlockLedger {
    /// 下位へ新しく確保したブロックを足し、下位の確保の数と保持中の大きさを数える。
    ///
    /// `bytes` は下位に求めた大きさ、`requested` は `allocate` が受けた長さ（複数の割り当てが載る領域では全長）。
    pub(crate) fn record_new(
        &mut self,
        counts: &ResourceCounts,
        slot: u64,
        bytes: u64,
        requested: u64,
    ) {
        let block = Block {
            size: bytes,
            requested,
        };
        self.blocks.insert(slot, block);
        self.requested_total = self.requested_total.saturating_add(requested);
        self.peak = self.peak.max(self.requested_total);
        apply(&counts.lower_allocations, |now| now.saturating_add(1));
        apply(&counts.held_bytes, |now| now.saturating_add(bytes));
    }

    /// 下位へ返したブロックを外し、下位の解放の数と保持中の大きさを数える。台帳に無い番号は何も変えない。
    pub(crate) fn record_returned(&mut self, counts: &ResourceCounts, slot: u64) {
        if let Some(block) = self.blocks.remove(&slot) {
            self.requested_total = self.requested_total.saturating_sub(block.requested);
            apply(&counts.lower_releases, |now| now.saturating_add(1));
            apply(&counts.held_bytes, |now| now.saturating_sub(block.size));
        }
    }

    /// 確保の長さの和で表した量。`cached` は、台帳にあるうち再利用の一覧からすぐに取り出せる分の和。
    pub(crate) fn held_memory(&self, cached: u64) -> HeldMemory {
        let in_use = self.requested_total.saturating_sub(cached);
        HeldMemory::new(in_use, cached, self.peak, self.limit)
    }

    /// 最大を、いまの和に戻す。
    pub(crate) fn reset_peak(&mut self) {
        self.peak = self.requested_total;
    }

    /// 生きているバッファの（ブロックの番号、確保の長さ）の並びと台帳から報告を作る。番号は slot で、一時資源では領域の番号。
    ///
    /// ブロックは番号の小さい順で、割り当ては渡した順。台帳に無い番号のバッファ（呼び出し元から取り込んだ物）は載せない。
    pub(crate) fn report(&self, live: impl IntoIterator<Item = (u64, u64)>) -> AllocatorReport {
        let position: BTreeMap<u64, usize> = self
            .blocks
            .keys()
            .enumerate()
            .map(|(index, slot)| (*slot, index))
            .collect();
        let mut used = vec![0_u64; self.blocks.len()];
        let mut allocations = Vec::new();
        for (slot, byte_len) in live {
            let Some(&index) = position.get(&slot) else {
                continue;
            };
            used[index] = used[index].saturating_add(byte_len);
            allocations.push(AllocationReport::new(byte_len, index));
        }
        let blocks = self
            .blocks
            .values()
            .zip(used)
            .map(|(block, used)| MemoryBlockReport::new(block.size, used))
            .collect();
        AllocatorReport::new(allocations, blocks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fandhe_silicon_core::allocator_report::check_allocator_report;

    const B: ResourceKind = ResourceKind::Buffer;

    /// （作成、解放、下位の確保、下位の解放、保持中の大きさ）。
    fn totals(counts: &ResourceCounts) -> (u64, u64, u64, u64, u64) {
        let c = counts.snapshot(None);
        let (core, backend) = (c.core(B), c.backend(B));
        (
            core.created(),
            core.released(),
            backend.lower_allocations(),
            backend.lower_releases(),
            backend.held_bytes(),
        )
    }

    #[test]
    fn each_event_changes_only_its_own_totals() {
        let counts = ResourceCounts::default();
        let mut ledger = BlockLedger::default();
        assert_eq!(totals(&counts), (0, 0, 0, 0, 0));
        ledger.record_new(&counts, 1, 256, 256);
        assert_eq!(totals(&counts), (0, 0, 1, 0, 256));
        counts.record_allocated();
        assert_eq!(totals(&counts), (1, 0, 1, 0, 256));
        counts.record_freed();
        assert_eq!(totals(&counts), (1, 1, 1, 0, 256));
        ledger.record_returned(&counts, 1);
        assert_eq!(totals(&counts), (1, 1, 1, 1, 0));
    }

    /// 台帳に無い番号と、返し終えた番号をもう一度返しても、値は変わらない。
    #[test]
    fn returning_an_unknown_block_changes_nothing() {
        let counts = ResourceCounts::default();
        let mut ledger = BlockLedger::default();
        ledger.record_new(&counts, 1, 64, 64);
        ledger.record_returned(&counts, 2);
        assert_eq!(totals(&counts), (0, 0, 1, 0, 64));
        ledger.record_returned(&counts, 1);
        ledger.record_returned(&counts, 1);
        assert_eq!(totals(&counts), (0, 0, 1, 1, 0));
    }

    #[test]
    fn totals_stop_at_the_ends() {
        let counts = ResourceCounts::default();
        counts.created.store(u64::MAX, Ordering::Relaxed);
        counts.released.store(u64::MAX, Ordering::Relaxed);
        counts.lower_allocations.store(u64::MAX, Ordering::Relaxed);
        counts.lower_releases.store(u64::MAX, Ordering::Relaxed);
        counts.held_bytes.store(u64::MAX - 1, Ordering::Relaxed);
        let mut ledger = BlockLedger::default();
        counts.record_allocated();
        counts.record_freed();
        ledger.record_new(&counts, 1, 2, 2);
        assert_eq!(
            totals(&counts),
            (u64::MAX, u64::MAX, u64::MAX, u64::MAX, u64::MAX)
        );
        counts.held_bytes.store(1, Ordering::Relaxed);
        ledger.record_returned(&counts, 1);
        assert_eq!(totals(&counts), (u64::MAX, u64::MAX, u64::MAX, u64::MAX, 0));
    }

    #[test]
    fn the_pending_count_is_passed_through() {
        let counts = ResourceCounts::default();
        for value in [None, Some(0), Some(3)] {
            assert_eq!(counts.snapshot(value).core(B).pending_release(), value);
            assert_eq!(counts.snapshot(value).naming_failures(), 0);
        }
    }

    /// 使われていないブロックも使用中 0 で載り、台帳に無い番号のバッファは載らない。
    #[test]
    fn the_report_lists_every_block_and_only_known_allocations() {
        let counts = ResourceCounts::default();
        let mut ledger = BlockLedger::default();
        ledger.record_new(&counts, 7, 256, 256);
        ledger.record_new(&counts, 3, 64, 64);
        ledger.record_new(&counts, 5, 128, 128);
        let report = ledger.report([(7, 200), (9, 1), (3, 64)]);
        assert_eq!(check_allocator_report(&report), Ok(()));
        let blocks: Vec<_> = report
            .blocks()
            .iter()
            .map(|b| (b.size(), b.used()))
            .collect();
        assert_eq!(blocks, [(64, 64), (128, 0), (256, 200)]);
        let allocations: Vec<_> = report
            .allocations()
            .iter()
            .map(|a| (a.size(), a.block(), a.name(), a.user_data()))
            .collect();
        assert_eq!(allocations, [(200, 2, None, None), (64, 0, None, None)]);
        assert!(ledger.report([]).allocations().is_empty());
        assert_eq!(
            BlockLedger::default().report([]),
            AllocatorReport::default()
        );
    }

    /// 1 つのブロックに載る複数の割り当ては、渡した順に全部載り、ブロックの使用中はその合計になる。
    /// 持っている量は、割り当ての有無に依らずブロックの全長で数える。
    #[test]
    fn allocations_in_one_block_are_listed_and_summed() {
        let counts = ResourceCounts::default();
        let mut ledger = BlockLedger::default();
        ledger.record_new(&counts, 4, 1024, 1024);
        ledger.record_new(&counts, 6, 64, 64);
        let report = ledger.report([(4, 100), (6, 64), (4, 1), (4, 300)]);
        assert_eq!(check_allocator_report(&report), Ok(()));
        let blocks: Vec<_> = report
            .blocks()
            .iter()
            .map(|b| (b.size(), b.used()))
            .collect();
        assert_eq!(blocks, [(1024, 401), (64, 64)]);
        let allocations: Vec<_> = report
            .allocations()
            .iter()
            .map(|a| (a.size(), a.block()))
            .collect();
        assert_eq!(allocations, [(100, 0), (64, 1), (1, 0), (300, 0)]);
        assert_eq!(ledger.held_memory(0), HeldMemory::new(1088, 0, 1088, None));
    }

    /// 和と最大は確保の長さで数え、下位に求めた大きさでは数えない。最大は返しても下がらず、戻すといまの和になる。
    #[test]
    fn the_peak_follows_requested_lengths_until_reset() {
        let counts = ResourceCounts::default();
        let mut ledger = BlockLedger::default();
        assert_eq!(ledger.held_memory(0), HeldMemory::default());
        ledger.record_new(&counts, 1, 256, 100);
        ledger.record_new(&counts, 2, 256, 30);
        assert_eq!(ledger.held_memory(0), HeldMemory::new(130, 0, 130, None));
        assert_eq!(ledger.held_memory(30), HeldMemory::new(100, 30, 130, None));
        ledger.record_returned(&counts, 1);
        ledger.record_returned(&counts, 1);
        assert_eq!(ledger.held_memory(30), HeldMemory::new(0, 30, 130, None));
        ledger.reset_peak();
        assert_eq!(ledger.held_memory(30), HeldMemory::new(0, 30, 30, None));
        ledger.record_new(&counts, 3, 64, 1);
        assert_eq!(ledger.held_memory(0), HeldMemory::new(31, 0, 31, None));
    }

    /// 上限は確保の長さの和で照らし、断っても、下げても、量は変わらない。
    #[test]
    fn the_limit_is_checked_against_requested_lengths() {
        let refused = |requested_bytes| Err(ContractError::AllocationFailed { requested_bytes });
        let counts = ResourceCounts::default();
        let mut ledger = BlockLedger::default();
        assert_eq!(ledger.check_limit(u64::MAX, u64::MAX), Ok(()));
        ledger.set_limit(Some(100));
        ledger.record_new(&counts, 1, 256, 60);
        assert_eq!(ledger.check_limit(40, 40), Ok(()));
        assert_eq!(ledger.check_limit(41, 41), refused(41));
        ledger.set_limit(Some(59));
        assert_eq!(ledger.check_limit(0, 60), refused(60));
        assert_eq!(ledger.held_memory(0), HeldMemory::new(60, 0, 60, Some(59)));
        ledger.set_limit(None);
        assert_eq!(ledger.check_limit(1, 1), Ok(()));
    }

    /// 押さえた長さは上限の照らしだけに数え、報告の量には入らない。断った長さは押さえない。
    #[test]
    fn a_reserved_length_counts_only_toward_the_limit() {
        let refused = |requested_bytes| Err(ContractError::AllocationFailed { requested_bytes });
        let counts = ResourceCounts::default();
        let mut ledger = BlockLedger::default();
        ledger.set_limit(Some(100));
        assert_eq!(ledger.reserve(60, 60), Ok(()));
        assert_eq!(ledger.held_memory(0), HeldMemory::new(0, 0, 0, Some(100)));
        assert_eq!(ledger.reserve(41, 8), refused(8));
        assert_eq!(ledger.check_limit(41, 41), refused(41));
        assert_eq!(ledger.reserve(40, 8), Ok(()));
        ledger.unreserve(60);
        ledger.record_new(&counts, 1, 64, 60);
        assert_eq!(ledger.check_limit(1, 1), refused(1));
        ledger.unreserve(40);
        assert_eq!(ledger.check_limit(40, 40), Ok(()));
        assert_eq!(ledger.check_limit(41, 41), refused(41));
        assert_eq!(ledger.held_memory(0), HeldMemory::new(60, 0, 60, Some(100)));
    }

    fn itself(ledger: &mut BlockLedger) -> &mut BlockLedger {
        ledger
    }

    fn hold(state: &Mutex<BlockLedger>) -> Result<Reservation<'_, BlockLedger>, ContractError> {
        Reservation::hold(state.lock().expect("lock"), state, itself, 64, 64)
    }

    fn limited(limit: u64) -> Mutex<BlockLedger> {
        let mut ledger = BlockLedger::default();
        ledger.set_limit(Some(limit));
        Mutex::new(ledger)
    }

    /// 全スレッドが照らしを終えるまで、どれも記録しない。和は上限を超えない。
    #[test]
    fn concurrent_reservations_never_exceed_the_limit() {
        const THREADS: u64 = 8;
        let counts = ResourceCounts::default();
        let state = limited(5 * 64);
        let checked = std::sync::Barrier::new(8);
        let passed: usize = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..THREADS)
                .map(|slot| {
                    let (counts, state, checked) = (&counts, &state, &checked);
                    scope.spawn(move || {
                        let held = hold(state);
                        checked.wait();
                        match held {
                            Ok(reservation) => {
                                reservation.settle().record_new(counts, slot, 64, 64);
                                1
                            }
                            Err(_) => 0,
                        }
                    })
                })
                .collect();
            workers.into_iter().map(|w| w.join().expect("join")).sum()
        });
        assert_eq!(passed, 5);
        let ledger = state.lock().expect("lock");
        assert_eq!(
            ledger.held_memory(0),
            HeldMemory::new(320, 0, 320, Some(320))
        );
    }

    /// 下位の確保が `?` や panic で抜けると、押さえた長さは戻る。
    #[test]
    fn an_abandoned_reservation_gives_its_length_back() {
        let state = limited(64);
        let fails = || -> Result<(), ContractError> {
            let _reservation = hold(&state)?;
            Err(ContractError::AllocationFailed { requested_bytes: 1 })
        };
        assert!(fails().is_err());
        let panics = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _reservation = hold(&state).expect("room");
            panic!("lower allocation");
        }));
        assert!(panics.is_err());
        assert!(hold(&state).is_ok());
    }

    /// 記録した後は、長さを 1 回だけ数える。
    #[test]
    fn a_settled_reservation_is_counted_once() {
        let counts = ResourceCounts::default();
        let state = limited(128);
        hold(&state)
            .expect("room")
            .settle()
            .record_new(&counts, 1, 64, 64);
        let ledger = state.lock().expect("lock");
        assert_eq!(ledger.check_limit(64, 64), Ok(()));
        assert!(ledger.check_limit(65, 65).is_err());
    }
}
