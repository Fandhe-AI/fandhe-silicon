//! 資源の種別と、確保・解放の出来事を数える計数器の型（TASK-1455）。
//!
//! 計数器は 2 層に分かれる。基盤の層（[`CoreCounters`]）は呼び手が自分の呼び出しで数える値を持ち、
//! 背後実装の層（[`BackendCounters`]）は下位への確保・返却の数と保持中の大きさを持つ。
//! どの算術も飽和で止まり、panic しない。feature の条件なしで公開される。

use crate::error::ContractError;

/// 資源の種別。値を足しても外の match が壊れないよう `#[non_exhaustive]` にしている。
///
/// ```
/// use fandhe_silicon_core::allocator_report::ResourceKind;
/// assert_eq!(ResourceKind::Buffer, ResourceKind::Buffer);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ResourceKind {
    /// バッファ。
    Buffer,
}

/// 基盤の層の計数器の写し。欄は非公開で、外から欄を並べては作れない。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::allocator_report::CoreCounters;
/// let _ = CoreCounters { created: 1, released: 0, pending_release: None };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoreCounters {
    created: u64,
    released: u64,
    pending_release: Option<u64>,
}

impl CoreCounters {
    const ZERO: Self = Self {
        created: 0,
        released: 0,
        pending_release: None,
    };

    /// 確保に成功した回数の累積。
    #[must_use]
    pub const fn created(&self) -> u64 {
        self.created
    }

    /// 解放を受け付けた回数の累積。
    #[must_use]
    pub const fn released(&self) -> u64 {
        self.released
    }

    /// 遅延解放の件数。置かれていないときは `None`。
    #[must_use]
    pub const fn pending_release(&self) -> Option<u64> {
        self.pending_release
    }

    /// 生きている件数（`created` から `released` を引いた値。下回るときは 0）。
    #[must_use]
    pub const fn live(&self) -> u64 {
        self.created.saturating_sub(self.released)
    }
}

/// 背後実装の層の計数器の写し。欄は非公開で、外から欄を並べては作れない。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::allocator_report::BackendCounters;
/// let _ = BackendCounters { lower_allocations: 1, lower_releases: 0, held_bytes: 0 };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackendCounters {
    lower_allocations: u64,
    lower_releases: u64,
    held_bytes: u64,
}

impl BackendCounters {
    const ZERO: Self = Self {
        lower_allocations: 0,
        lower_releases: 0,
        held_bytes: 0,
    };

    /// 下位へ新しく確保した回数の累積。
    #[must_use]
    pub const fn lower_allocations(&self) -> u64 {
        self.lower_allocations
    }

    /// 下位へ返した回数の累積。
    #[must_use]
    pub const fn lower_releases(&self) -> u64 {
        self.lower_releases
    }

    /// 下位から確保して保持している大きさの合計（バイト）。
    #[must_use]
    pub const fn held_bytes(&self) -> u64 {
        self.held_bytes
    }
}

/// 種別ごとの 2 層の計数器と、命名の失敗の数をまとめた値。
///
/// 外から作る口は [`InternalCounters::new`] と `Default` だけで、どちらも全部 0（遅延解放の件数は `None`）。
/// 値は `record_*` と `set_*` で変える。次の呼び出しは、呼び手がどの口も呼ばないことで表す。
///
/// - 誤りや失敗を返した確保
/// - 呼び出しの誤りで拒んだ呼び出し
/// - 別の device のハンドルや表に無いハンドルの解放
///
/// 命名をしない device では、命名の失敗の数は 0 のまま。
///
/// ```
/// use fandhe_silicon_core::allocator_report::{InternalCounters, ResourceKind};
/// let mut c = InternalCounters::new();
/// c.record_allocate(ResourceKind::Buffer, Some(256));
/// c.record_allocate(ResourceKind::Buffer, None);
/// c.record_free(ResourceKind::Buffer);
/// c.record_lower_release(ResourceKind::Buffer, 256);
/// let core = c.core(ResourceKind::Buffer);
/// assert_eq!((core.created(), core.released(), core.live()), (2, 1, 1));
/// let backend = c.backend(ResourceKind::Buffer);
/// assert_eq!(
///     (backend.lower_allocations(), backend.lower_releases(), backend.held_bytes()),
///     (1, 1, 0)
/// );
/// ```
///
/// 遅延解放の件数は、置かない限り `None` のまま。
///
/// ```
/// use fandhe_silicon_core::allocator_report::{InternalCounters, ResourceKind};
/// let mut c = InternalCounters::new();
/// c.record_allocate(ResourceKind::Buffer, None);
/// assert_eq!(c.core(ResourceKind::Buffer).pending_release(), None);
/// ```
///
/// 別に数えた値は、そのまま置ける。
///
/// ```
/// use fandhe_silicon_core::allocator_report::{InternalCounters, ResourceKind};
/// let mut c = InternalCounters::new();
/// c.set_core_totals(ResourceKind::Buffer, 5, 2);
/// assert_eq!(c.core(ResourceKind::Buffer).live(), 3);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InternalCounters {
    buffer_core: CoreCounters,
    buffer_backend: BackendCounters,
    naming_failures: u64,
}

impl Default for InternalCounters {
    fn default() -> Self {
        Self::new()
    }
}

impl InternalCounters {
    /// 全部 0 で、遅延解放の件数は `None` の値を作る。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            buffer_core: CoreCounters::ZERO,
            buffer_backend: BackendCounters::ZERO,
            naming_failures: 0,
        }
    }

    fn core_mut(&mut self, kind: ResourceKind) -> &mut CoreCounters {
        match kind {
            ResourceKind::Buffer => &mut self.buffer_core,
        }
    }

    fn backend_mut(&mut self, kind: ResourceKind) -> &mut BackendCounters {
        match kind {
            ResourceKind::Buffer => &mut self.buffer_backend,
        }
    }

    /// 種別の基盤の層の写しを返す。
    #[must_use]
    pub fn core(&self, kind: ResourceKind) -> CoreCounters {
        match kind {
            ResourceKind::Buffer => self.buffer_core,
        }
    }

    /// 種別の背後実装の層の写しを返す。
    #[must_use]
    pub fn backend(&self, kind: ResourceKind) -> BackendCounters {
        match kind {
            ResourceKind::Buffer => self.buffer_backend,
        }
    }

    /// 命名の呼び出しが失敗した回数の累積。
    #[must_use]
    pub const fn naming_failures(&self) -> u64 {
        self.naming_failures
    }

    /// 確保が `Ok` を返したときに 1 回呼ぶ。`created` を 1 増やす。
    ///
    /// `new_block_bytes` が `Some(b)`（下位へ新しく確保した）なら、`lower_allocations` を 1 増やし、
    /// `held_bytes` に `b` を足す（`u64::MAX` で止まる）。`None` なら背後実装の層は変えない。
    pub fn record_allocate(&mut self, kind: ResourceKind, new_block_bytes: Option<u64>) {
        let core = self.core_mut(kind);
        core.created = core.created.saturating_add(1);
        if let Some(bytes) = new_block_bytes {
            let backend = self.backend_mut(kind);
            backend.lower_allocations = backend.lower_allocations.saturating_add(1);
            backend.held_bytes = backend.held_bytes.saturating_add(bytes);
        }
    }

    /// 解放を受け付けたときに 1 回呼ぶ。`released` を 1 増やし、背後実装の層は変えない。
    pub fn record_free(&mut self, kind: ResourceKind) {
        let core = self.core_mut(kind);
        core.released = core.released.saturating_add(1);
    }

    /// 下位へ返したときだけ呼ぶ。`lower_releases` を 1 増やし、`held_bytes` から `bytes` を引く（0 で止まる）。
    pub fn record_lower_release(&mut self, kind: ResourceKind, bytes: u64) {
        let backend = self.backend_mut(kind);
        backend.lower_releases = backend.lower_releases.saturating_add(1);
        backend.held_bytes = backend.held_bytes.saturating_sub(bytes);
    }

    /// 遅延解放の件数を置く。置かないままなら `None`。
    pub fn set_pending_release(&mut self, kind: ResourceKind, count: Option<u64>) {
        self.core_mut(kind).pending_release = count;
    }

    /// 命名の呼び出しが失敗したときに 1 回呼ぶ。
    pub fn record_naming_failure(&mut self) {
        self.naming_failures = self.naming_failures.saturating_add(1);
    }

    /// 別に数えた `created` と `released` をそのまま置く。照らさず、遅延解放の件数は変えない。
    pub fn set_core_totals(&mut self, kind: ResourceKind, created: u64, released: u64) {
        let core = self.core_mut(kind);
        core.created = created;
        core.released = released;
    }

    /// 別に数えた背後実装の層の値をそのまま置く。照らさない。
    pub fn set_backend_totals(
        &mut self,
        kind: ResourceKind,
        lower_allocations: u64,
        lower_releases: u64,
        held_bytes: u64,
    ) {
        *self.backend_mut(kind) = BackendCounters {
            lower_allocations,
            lower_releases,
            held_bytes,
        };
    }

    /// 別に数えた命名の失敗の数をそのまま置く。
    pub fn set_naming_failures(&mut self, count: u64) {
        self.naming_failures = count;
    }
}

/// 1 つの割り当ての報告。欄は非公開で、位置・ハンドル・アドレス・内容の欄は持たない。
///
/// ```
/// use fandhe_silicon_core::allocator_report::AllocationReport;
/// let named = AllocationReport::new(64, 0).with_name("");
/// assert_eq!(named.name(), Some(""));
/// assert_eq!(AllocationReport::new(64, 0).name(), None);
/// let tagged = AllocationReport::new(64, 1).with_user_data(7);
/// assert_eq!((tagged.size(), tagged.user_data(), tagged.block()), (64, Some(7), 1));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllocationReport {
    name: Option<String>,
    size: u64,
    user_data: Option<u64>,
    block: usize,
}

impl AllocationReport {
    /// 大きさと、同じ報告のブロックの並びの位置から作る。名前と利用者データは無い。
    #[must_use]
    pub fn new(size: u64, block: usize) -> Self {
        Self {
            name: None,
            size,
            user_data: None,
            block,
        }
    }

    /// 名前を付ける。付け直すと最後に呼んだ値が残る。
    #[must_use]
    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// 利用者データを付ける。
    #[must_use]
    pub fn with_user_data(mut self, value: u64) -> Self {
        self.user_data = Some(value);
        self
    }

    /// 名前。付けていないと `None`、空の名前は `Some("")`。
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// 割り当ての大きさ（バイト）。
    #[must_use]
    pub const fn size(&self) -> u64 {
        self.size
    }

    /// 利用者データ。
    #[must_use]
    pub const fn user_data(&self) -> Option<u64> {
        self.user_data
    }

    /// 同じ報告のブロックの並びの位置。
    #[must_use]
    pub const fn block(&self) -> usize {
        self.block
    }
}

/// 1 つのブロックの報告。大きさと使用中の大きさだけを持つ。
///
/// ```
/// use fandhe_silicon_core::allocator_report::MemoryBlockReport;
/// let b = MemoryBlockReport::new(256, 64);
/// assert_eq!((b.size(), b.used()), (256, 64));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryBlockReport {
    size: u64,
    used: u64,
}

impl MemoryBlockReport {
    /// ブロックの大きさと使用中の大きさから作る。
    #[must_use]
    pub const fn new(size: u64, used: u64) -> Self {
        Self { size, used }
    }

    /// ブロックの大きさ（バイト）。
    #[must_use]
    pub const fn size(&self) -> u64 {
        self.size
    }

    /// 使用中の大きさ（バイト）。
    #[must_use]
    pub const fn used(&self) -> u64 {
        self.used
    }
}

/// 割り当てとブロックの報告。`new` は並びを照らさずに受けるので、
/// 返す前に [`check_allocator_report`] を呼ぶ。
///
/// ```
/// use fandhe_silicon_core::allocator_report::{
///     check_allocator_report, AllocationReport, AllocatorReport, MemoryBlockReport,
/// };
/// let report = AllocatorReport::new(
///     vec![
///         AllocationReport::new(64, 0),
///         AllocationReport::new(32, 0),
///         AllocationReport::new(128, 1),
///     ],
///     vec![MemoryBlockReport::new(256, 96), MemoryBlockReport::new(256, 128)],
/// );
/// assert!(check_allocator_report(&report).is_ok());
/// assert_eq!(report.allocated_bytes(), 224);
/// assert_eq!(report.used_bytes(), 224);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AllocatorReport {
    allocations: Vec<AllocationReport>,
    blocks: Vec<MemoryBlockReport>,
}

impl AllocatorReport {
    /// 割り当ての並びとブロックの並びから作る。どんな並びも受け、照らさない。
    #[must_use]
    pub fn new(allocations: Vec<AllocationReport>, blocks: Vec<MemoryBlockReport>) -> Self {
        Self {
            allocations,
            blocks,
        }
    }

    /// 割り当ての並び。
    #[must_use]
    pub fn allocations(&self) -> &[AllocationReport] {
        &self.allocations
    }

    /// ブロックの並び。
    #[must_use]
    pub fn blocks(&self) -> &[MemoryBlockReport] {
        &self.blocks
    }

    /// 割り当ての大きさの和。`u128` で取るのであふれない。
    #[must_use]
    pub fn allocated_bytes(&self) -> u128 {
        self.allocations.iter().map(|a| u128::from(a.size)).sum()
    }

    /// ブロックの使用中の大きさの和。`u128` で取るのであふれない。
    #[must_use]
    pub fn used_bytes(&self) -> u128 {
        self.blocks.iter().map(|b| u128::from(b.used)).sum()
    }
}

/// 報告の内側の食い違いを照らす。最初に見つけた 1 つを `InvalidArgument` で返す。
///
/// 順は、割り当てが範囲の外のブロックを指す、ブロックごとの使用中の大きさと割り当ての和の不一致、
/// 使用中の大きさがブロックの大きさを超える、全体の和の不一致。
///
/// ```
/// use fandhe_silicon_core::allocator_report::{
///     check_allocator_report, AllocationReport, AllocatorReport, MemoryBlockReport,
/// };
/// use fandhe_silicon_core::error::ContractError;
///
/// let outside = AllocatorReport::new(
///     vec![AllocationReport::new(8, 1)],
///     vec![MemoryBlockReport::new(16, 8)],
/// );
/// let r = check_allocator_report(&outside);
/// assert!(matches!(r, Err(ContractError::InvalidArgument(ref s))
///     if s.starts_with("allocation refers to a block outside the report")));
///
/// let mismatch = AllocatorReport::new(
///     vec![AllocationReport::new(8, 0)],
///     vec![MemoryBlockReport::new(16, 4)],
/// );
/// let r = check_allocator_report(&mismatch);
/// assert!(matches!(r, Err(ContractError::InvalidArgument(ref s))
///     if s.starts_with("block used size does not match its allocations")));
///
/// let exceeds = AllocatorReport::new(
///     vec![AllocationReport::new(8, 0)],
///     vec![MemoryBlockReport::new(4, 8)],
/// );
/// let r = check_allocator_report(&exceeds);
/// assert!(matches!(r, Err(ContractError::InvalidArgument(ref s))
///     if s.starts_with("block used size exceeds the block size")));
/// ```
///
/// # Errors
///
/// 上の順で最初に当たった不一致を `ContractError::InvalidArgument` で返す。
pub fn check_allocator_report(report: &AllocatorReport) -> Result<(), ContractError> {
    let block_count = report.blocks.len();
    for (index, alloc) in report.allocations.iter().enumerate() {
        if alloc.block >= block_count {
            return Err(ContractError::InvalidArgument(format!(
                "allocation refers to a block outside the report: allocation {index} -> block {} of {block_count}",
                alloc.block
            )));
        }
    }
    let mut sums = vec![0u128; block_count];
    for alloc in &report.allocations {
        if let Some(sum) = sums.get_mut(alloc.block) {
            *sum += u128::from(alloc.size);
        }
    }
    for (index, (block, sum)) in report.blocks.iter().zip(&sums).enumerate() {
        if u128::from(block.used) != *sum {
            return Err(ContractError::InvalidArgument(format!(
                "block used size does not match its allocations: block {index} used {} sum {sum}",
                block.used
            )));
        }
        if block.used > block.size {
            return Err(ContractError::InvalidArgument(format!(
                "block used size exceeds the block size: block {index} used {} size {}",
                block.used, block.size
            )));
        }
    }
    if report.allocated_bytes() != report.used_bytes() {
        return Err(ContractError::InvalidArgument(format!(
            "allocated bytes do not match the used bytes of the blocks: {} vs {}",
            report.allocated_bytes(),
            report.used_bytes()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const B: ResourceKind = ResourceKind::Buffer;

    #[test]
    fn created_saturates_at_u64_max() {
        let mut c = InternalCounters::new();
        c.set_core_totals(B, u64::MAX - 1, 0);
        c.record_allocate(B, None);
        c.record_allocate(B, None);
        assert_eq!(c.core(B).created(), u64::MAX);
    }

    #[test]
    fn held_bytes_saturates_both_ways() {
        let mut c = InternalCounters::new();
        c.record_allocate(B, Some(u64::MAX));
        c.record_allocate(B, Some(1));
        assert_eq!(c.backend(B).held_bytes(), u64::MAX);
        c.set_backend_totals(B, 1, 0, 10);
        c.record_lower_release(B, 11);
        assert_eq!(c.backend(B).held_bytes(), 0);
        assert_eq!(c.backend(B).lower_releases(), 1);
    }

    #[test]
    fn live_is_zero_when_released_exceeds_created() {
        let mut c = InternalCounters::new();
        c.record_free(B);
        assert_eq!(c.core(B).live(), 0);
        c.set_core_totals(B, 1, u64::MAX);
        assert_eq!(c.core(B).live(), 0);
    }

    #[test]
    fn pending_release_is_set_and_cleared() {
        let mut c = InternalCounters::new();
        c.set_pending_release(B, Some(3));
        assert_eq!(c.core(B).pending_release(), Some(3));
        c.set_pending_release(B, None);
        assert_eq!(c.core(B).pending_release(), None);
    }

    #[test]
    fn set_core_totals_keeps_pending_release() {
        let mut c = InternalCounters::new();
        c.set_pending_release(B, Some(7));
        c.set_core_totals(B, 4, 1);
        assert_eq!(c.core(B).pending_release(), Some(7));
        assert_eq!((c.core(B).created(), c.core(B).released()), (4, 1));
    }

    #[test]
    fn set_backend_totals_keeps_core_layer() {
        let mut c = InternalCounters::new();
        c.set_core_totals(B, 2, 1);
        c.set_pending_release(B, Some(1));
        let core_before = c.core(B);
        c.set_backend_totals(B, 5, 4, 100);
        assert_eq!(c.core(B), core_before);
        let b = c.backend(B);
        assert_eq!(
            (b.lower_allocations(), b.lower_releases(), b.held_bytes()),
            (5, 4, 100)
        );
    }

    #[test]
    fn naming_failures_count_and_set() {
        let mut c = InternalCounters::new();
        assert_eq!(c.naming_failures(), 0);
        c.record_naming_failure();
        c.record_naming_failure();
        assert_eq!(c.naming_failures(), 2);
        c.set_naming_failures(10);
        assert_eq!(c.naming_failures(), 10);
        c.set_naming_failures(u64::MAX);
        c.record_naming_failure();
        assert_eq!(c.naming_failures(), u64::MAX);
    }

    #[test]
    fn record_free_does_not_touch_backend_layer() {
        let mut c = InternalCounters::new();
        c.record_allocate(B, Some(64));
        let backend_before = c.backend(B);
        c.record_free(B);
        assert_eq!(c.backend(B), backend_before);
        assert_eq!(c.core(B).released(), 1);
    }

    #[test]
    fn report_sums_do_not_overflow() {
        let report = AllocatorReport::new(
            vec![
                AllocationReport::new(u64::MAX, 0),
                AllocationReport::new(u64::MAX, 0),
            ],
            vec![MemoryBlockReport::new(u64::MAX, u64::MAX)],
        );
        assert_eq!(report.allocated_bytes(), 2 * u128::from(u64::MAX));
        assert!(check_allocator_report(&report).is_err());
    }

    #[test]
    fn with_name_overwrites_and_empty_report_passes() {
        let a = AllocationReport::new(1, 0).with_name("a").with_name("b");
        assert_eq!(a.name(), Some("b"));
        assert!(check_allocator_report(&AllocatorReport::default()).is_ok());
    }
}
