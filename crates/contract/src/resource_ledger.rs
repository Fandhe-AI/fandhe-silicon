//! バッファの確保と解放の数え上げと、下位の確保（ブロック）の台帳（TASK-204 のポインタ）。
//!
//! 背後実装が、バッファの表と同じ錠の中で出来事ごとに 1 回ずつ呼ぶ。下位の API は呼ばず、`unsafe` を持たない。
//! 数えるのはバッファだけで、テクスチャ・描画先・問合せの組は数えない。

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(test)]
use fandhe_silicon_core::allocator_report::{
    AllocationReport, AllocatorReport, InternalCounters, MemoryBlockReport, ResourceKind,
};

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
    /// `allocate` が `Ok` を返すと決まったときに 1 回呼ぶ。再利用の一覧から取り出した確保でも呼ぶ。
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
    #[cfg(test)]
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
/// 鍵は背後実装が確保ごとに払い出す番号（slot）、値は下位に求めた大きさ（バイト）。
#[derive(Debug, Default)]
pub(crate) struct BlockLedger {
    blocks: BTreeMap<u64, u64>,
}

impl BlockLedger {
    /// 下位へ新しく確保したブロックを足し、下位の確保の数と保持中の大きさを数える。
    pub(crate) fn record_new(&mut self, counts: &ResourceCounts, slot: u64, bytes: u64) {
        self.blocks.insert(slot, bytes);
        apply(&counts.lower_allocations, |now| now.saturating_add(1));
        apply(&counts.held_bytes, |now| now.saturating_add(bytes));
    }

    /// 下位へ返したブロックを外し、下位の解放の数と保持中の大きさを数える。台帳に無い番号は何も変えない。
    pub(crate) fn record_returned(&mut self, counts: &ResourceCounts, slot: u64) {
        if let Some(bytes) = self.blocks.remove(&slot) {
            apply(&counts.lower_releases, |now| now.saturating_add(1));
            apply(&counts.held_bytes, |now| now.saturating_sub(bytes));
        }
    }

    /// 生きているバッファの（slot、確保の長さ）の並びと台帳から報告を作る。
    ///
    /// ブロックは番号の小さい順で、割り当ては渡した順。台帳に無い番号のバッファ（呼び出し元から取り込んだ物）は載せない。
    #[cfg(test)]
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
            .map(|(size, used)| MemoryBlockReport::new(*size, used))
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
        ledger.record_new(&counts, 1, 256);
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
        ledger.record_new(&counts, 1, 64);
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
        ledger.record_new(&counts, 1, 2);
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
        ledger.record_new(&counts, 7, 256);
        ledger.record_new(&counts, 3, 64);
        ledger.record_new(&counts, 5, 128);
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
}
