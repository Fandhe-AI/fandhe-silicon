//! 資源の種別と、確保・解放の出来事を数える計数器の型（TASK-1455）。
//!
//! 計数器は 2 層に分かれる。基盤の層（[`CoreCounters`]）は呼び手が自分の呼び出しで数える値を持ち、
//! 背後実装の層（[`BackendCounters`]）は下位への確保・返却の数と保持中の大きさを持つ。
//! どの算術も飽和で止まり、panic しない。feature の条件なしで公開される。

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
}
