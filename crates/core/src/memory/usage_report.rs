//! device のメモリの使用量・予算・上限の報告の型、メモリの出来事の型、上限の照らしの純粋関数（TASK-1827 のポインタ）。
//!
//! 背後実装が値を組み立てて `MemoryReport` で返す。ここは下位の API を呼ばず、確保もしない。

use core::ops::BitOr;

use crate::capability::BackendKind;
use crate::error::ContractError;

/// 下位の API から読む 1 つの値。読めないときを 0 で表さない。
///
/// ```
/// use fandhe_silicon_core::memory::MemoryValue;
/// assert_eq!(MemoryValue::Bytes(64).bytes(), Some(64));
/// assert_eq!(MemoryValue::Unsupported.bytes(), None);
/// assert_eq!(MemoryValue::QueryFailed.bytes(), None);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MemoryValue {
    /// 読めた値（バイト）。
    Bytes(u64),
    /// この device では値を読む手段が無いと確かめてある。
    Unsupported,
    /// 値が分からない。下位の API への問合せが失敗したとき、device を失った後、
    /// 値を読む手段をつないでいない背後実装のときに返す。対応していないという答えではない。
    QueryFailed,
}

impl MemoryValue {
    /// 読めた値だけを `Some` で返す。
    #[must_use]
    pub const fn bytes(self) -> Option<u64> {
        match self {
            Self::Bytes(value) => Some(value),
            Self::Unsupported | Self::QueryFailed => None,
        }
    }
}

/// メモリの heap の種類の旗の組。定数と `|` で組み立てる。
///
/// ```
/// use fandhe_silicon_core::memory::HeapKinds;
/// let kinds = HeapKinds::DEVICE_LOCAL | HeapKinds::HOST_VISIBLE;
/// assert!(kinds.contains(HeapKinds::DEVICE_LOCAL));
/// assert!(!kinds.contains(HeapKinds::HOST_CACHED));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HeapKinds(u32);

impl HeapKinds {
    /// device の側にある。
    pub const DEVICE_LOCAL: Self = Self(1 << 0);
    /// CPU から対応付けて読み書きできるメモリを取れる。
    pub const HOST_VISIBLE: Self = Self(1 << 1);
    /// CPU の書き込みが、明示の書き出しなしで device から見えるメモリを取れる。
    pub const HOST_COHERENT: Self = Self(1 << 2);
    /// CPU の側でキャッシュされるメモリを取れる。
    pub const HOST_CACHED: Self = Self(1 << 3);

    /// どの旗も立っていない値。
    #[must_use]
    pub const fn empty() -> Self {
        Self(0)
    }

    /// `other` の旗を全部含むとき `true`。
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl BitOr for HeapKinds {
    type Output = Self;

    /// 2 つの旗の組の和集合を返す。
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

/// device のメモリの heap 1 つの報告。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeapReport {
    kinds: HeapKinds,
    size: MemoryValue,
    budget: MemoryValue,
    usage: MemoryValue,
}

impl HeapReport {
    /// 種類と、大きさ・予算・使用量から作る。
    #[must_use]
    pub const fn new(
        kinds: HeapKinds,
        size: MemoryValue,
        budget: MemoryValue,
        usage: MemoryValue,
    ) -> Self {
        Self {
            kinds,
            size,
            budget,
            usage,
        }
    }

    /// 種類の旗の組。
    #[must_use]
    pub const fn kinds(&self) -> HeapKinds {
        self.kinds
    }

    /// heap の大きさ。
    #[must_use]
    pub const fn size(&self) -> MemoryValue {
        self.size
    }

    /// このプロセスが heap から使ってよい量の目安。1 回の確保の上限ではない。
    #[must_use]
    pub const fn budget(&self) -> MemoryValue {
        self.budget
    }

    /// heap の使用量。基盤の外の確保を含みうる。
    #[must_use]
    pub const fn usage(&self) -> MemoryValue {
        self.usage
    }
}

/// 基盤が自分で数える量（バイト）と、いまの使用量の上限。
///
/// 数えるのはバッファだけで、呼び出し元が確保に渡した長さの和。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HeldMemory {
    in_use_bytes: u64,
    cached_bytes: u64,
    peak_bytes: u64,
    limit: Option<u64>,
}

impl HeldMemory {
    /// 使用中・再利用の空き・最大・上限から作る。値は照らさない。
    #[must_use]
    pub const fn new(
        in_use_bytes: u64,
        cached_bytes: u64,
        peak_bytes: u64,
        limit: Option<u64>,
    ) -> Self {
        Self {
            in_use_bytes,
            cached_bytes,
            peak_bytes,
            limit,
        }
    }

    /// 再利用の空きを除いた量。手放しを待つバッファと、0 で埋めている間のバッファを含む。
    #[must_use]
    pub const fn in_use_bytes(&self) -> u64 {
        self.in_use_bytes
    }

    /// すぐに再利用できる空きの量。
    #[must_use]
    pub const fn cached_bytes(&self) -> u64 {
        self.cached_bytes
    }

    /// 使用中と空きの和の最大。最後に戻した時点から数える。
    #[must_use]
    pub const fn peak_bytes(&self) -> u64 {
        self.peak_bytes
    }

    /// 使用量の上限。`None` は上限なし。
    #[must_use]
    pub const fn limit(&self) -> Option<u64> {
        self.limit
    }
}

/// device のメモリの報告。
///
/// 1 回の確保の上限（`max_buffer_bytes`）、予算（`total_budget`）、使用量の上限（`held().limit()`）は別の値。
///
/// ```
/// use fandhe_silicon_core::memory::{HeapKinds, HeapReport, HeldMemory, MemoryReport, MemoryValue};
/// let heap = |budget| {
///     HeapReport::new(HeapKinds::DEVICE_LOCAL, MemoryValue::Bytes(100), budget, MemoryValue::Bytes(1))
/// };
/// let report = MemoryReport::new(
///     vec![heap(MemoryValue::Bytes(80)), heap(MemoryValue::QueryFailed)],
///     HeldMemory::default(),
///     16,
/// );
/// assert_eq!(report.total_usage(), MemoryValue::Bytes(2));
/// assert_eq!(report.total_budget(), MemoryValue::QueryFailed);
/// assert_eq!(report.max_buffer_bytes(), 16);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryReport {
    heaps: Vec<HeapReport>,
    held: HeldMemory,
    max_buffer_bytes: u64,
}

impl MemoryReport {
    /// heap の並び・基盤が数えた量・1 回の確保の上限から作る。
    #[must_use]
    pub fn new(heaps: Vec<HeapReport>, held: HeldMemory, max_buffer_bytes: u64) -> Self {
        Self {
            heaps,
            held,
            max_buffer_bytes,
        }
    }

    /// heap の報告の並び。heap の番号は並びの位置。一覧を読めない device では空。
    #[must_use]
    pub fn heaps(&self) -> &[HeapReport] {
        &self.heaps
    }

    /// 基盤が数えた量。どの背後実装でも値を返す。
    #[must_use]
    pub const fn held(&self) -> HeldMemory {
        self.held
    }

    /// 1 回の確保の上限（バイト）。
    #[must_use]
    pub const fn max_buffer_bytes(&self) -> u64 {
        self.max_buffer_bytes
    }

    /// 予算の、全部の heap の和。
    ///
    /// 1 つでも `QueryFailed` があれば `QueryFailed`、無くて `Unsupported` があれば `Unsupported`。
    /// heap の並びが空のときは `QueryFailed`。読めた値の和が `u64` に入らないときも、
    /// `Unsupported` の有無に依らず `QueryFailed`。
    #[must_use]
    pub fn total_budget(&self) -> MemoryValue {
        total(self.heaps.iter().map(HeapReport::budget))
    }

    /// 使用量の、全部の heap の和。
    ///
    /// 1 つでも `QueryFailed` があれば `QueryFailed`、無くて `Unsupported` があれば `Unsupported`。
    /// heap の並びが空のときは `QueryFailed`。読めた値の和が `u64` に入らないときも、
    /// `Unsupported` の有無に依らず `QueryFailed`。
    #[must_use]
    pub fn total_usage(&self) -> MemoryValue {
        total(self.heaps.iter().map(HeapReport::usage))
    }
}

/// 値の和。`QueryFailed` が 1 つでもあれば `QueryFailed`、無くて `Unsupported` があれば `Unsupported`。
///
/// 並びが空のときと、和が `u64` に入らないときは、表せる値が無いので `QueryFailed`。
fn total(values: impl IntoIterator<Item = MemoryValue>) -> MemoryValue {
    let mut sum = None;
    let mut unsupported = false;
    for value in values {
        match value {
            MemoryValue::QueryFailed => return MemoryValue::QueryFailed,
            MemoryValue::Unsupported => unsupported = true,
            MemoryValue::Bytes(bytes) => match sum.unwrap_or(0_u64).checked_add(bytes) {
                Some(next) => sum = Some(next),
                None => return MemoryValue::QueryFailed,
            },
        }
    }
    match sum {
        _ if unsupported => MemoryValue::Unsupported,
        Some(sum) => MemoryValue::Bytes(sum),
        None => MemoryValue::QueryFailed,
    }
}

/// 下位の API が知らせたメモリの出来事の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MemoryEventKind {
    /// 確保した。
    Allocated,
    /// 解放した。
    Released,
    /// 外のメモリを取り込んだ。
    Imported,
    /// 取り込みを解いた。
    ImportReleased,
    /// 確保に失敗した。
    AllocationFailed,
}

/// 下位の API が知らせたメモリの出来事 1 件。下位のハンドル・アドレス・メモリの内容は持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryEvent {
    kind: MemoryEventKind,
    size: u64,
    object: u64,
    heap: usize,
}

impl MemoryEvent {
    /// 種類・大きさ・下位の識別子・heap の番号から作る。
    #[must_use]
    pub const fn new(kind: MemoryEventKind, size: u64, object: u64, heap: usize) -> Self {
        Self {
            kind,
            size,
            object,
            heap,
        }
    }

    /// 出来事の種類。
    #[must_use]
    pub const fn kind(&self) -> MemoryEventKind {
        self.kind
    }

    /// 大きさ（バイト）。
    #[must_use]
    pub const fn size(&self) -> u64 {
        self.size
    }

    /// 同じメモリの出来事を組にするための識別子。意味を持たない数で、下位の API には渡せない。
    #[must_use]
    pub const fn object(&self) -> u64 {
        self.object
    }

    /// [`MemoryReport::heaps`] の並びの位置。
    #[must_use]
    pub const fn heap(&self) -> usize {
        self.heap
    }
}

/// 溜めから取り出した出来事と、溜めに入らずに捨てた件数。
///
/// ```
/// use fandhe_silicon_core::memory::{MemoryEvent, MemoryEventKind, MemoryEvents};
/// let events = MemoryEvents::new(vec![MemoryEvent::new(MemoryEventKind::Allocated, 64, 7, 0)], 2);
/// assert_eq!((events.events().len(), events.dropped()), (1, 2));
/// assert_eq!(events.events()[0].object(), 7);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MemoryEvents {
    events: Vec<MemoryEvent>,
    dropped: u64,
}

impl MemoryEvents {
    /// 出来事の並び（古い順）と、捨てた件数から作る。
    #[must_use]
    pub fn new(events: Vec<MemoryEvent>, dropped: u64) -> Self {
        Self { events, dropped }
    }

    /// 出来事の並び。古い順。
    #[must_use]
    pub fn events(&self) -> &[MemoryEvent] {
        &self.events
    }

    /// 溜めに入らずに捨てた件数。
    #[must_use]
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }
}

/// 確保で増える量を足しても heap の予算を超えないかを照らす純粋関数。予算を指定した確保が、確保の前に呼ぶ。
///
/// `budget`・`usage` は確保が入る heap の値、`growth` はこの確保で増える量（再利用の空きを使うなら 0）、
/// `requested_bytes` は誤りに載せる確保の長さ。予算とちょうど等しい和は通す。使用量が予算を超えていれば、
/// `growth` が 0 でも通さない。`op`・`backend` は誤りに載せる値。
///
/// # Errors
///
/// 次の順に照らす。
///
/// - `budget` か `usage` が `QueryFailed` なら `BackendFailure`
/// - どちらかが `Unsupported` なら `Unsupported`
/// - 和が予算を超えるか、和が `u64` に入らなければ `AllocationFailed`
///
/// ```
/// use fandhe_silicon_core::capability::BackendKind;
/// use fandhe_silicon_core::memory::{MemoryValue, check_memory_budget};
///
/// let check = |usage, growth| {
///     let budget = MemoryValue::Bytes(64);
///     check_memory_budget(budget, usage, growth, 8, "allocate_placed", BackendKind::Metal)
/// };
/// assert!(check(MemoryValue::Bytes(60), 4).is_ok());
/// assert!(check(MemoryValue::Bytes(60), 5).is_err());
/// assert!(check(MemoryValue::QueryFailed, 0).is_err());
/// ```
pub fn check_memory_budget(
    budget: MemoryValue,
    usage: MemoryValue,
    growth: u64,
    requested_bytes: u64,
    op: &'static str,
    backend: BackendKind,
) -> Result<(), ContractError> {
    match (budget, usage) {
        (MemoryValue::Bytes(budget), MemoryValue::Bytes(usage)) => {
            match usage.checked_add(growth) {
                Some(sum) if sum <= budget => Ok(()),
                _ => Err(ContractError::AllocationFailed { requested_bytes }),
            }
        }
        (MemoryValue::QueryFailed, _) | (_, MemoryValue::QueryFailed) => {
            Err(ContractError::BackendFailure {
                op,
                backend,
                detail: "the memory budget or usage could not be read".into(),
            })
        }
        (MemoryValue::Unsupported, _) | (_, MemoryValue::Unsupported) => {
            Err(ContractError::Unsupported { op, backend })
        }
    }
}

/// 確保で増える量を足しても使用量の上限を超えないかを照らす純粋関数。
///
/// `held` は基盤が持つ量（使用中と再利用の空きの和）、`growth` はこの確保で増える量
/// （再利用の空きを使うなら 0）、`requested_bytes` は誤りに載せる確保の長さ。
/// 上限とちょうど等しい和は通す。上限が `held` より小さいと、`growth` が 0 でも通さない。
/// `limit` が `None` なら何も照らさない。
///
/// # Errors
///
/// 和が上限を超えるときと、和が `u64` に入らないときは `AllocationFailed`。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::memory::check_memory_limit;
/// assert_eq!(check_memory_limit(60, 4, Some(64), 4), Ok(()));
/// assert_eq!(
///     check_memory_limit(60, 5, Some(64), 5),
///     Err(ContractError::AllocationFailed { requested_bytes: 5 })
/// );
/// ```
pub fn check_memory_limit(
    held: u64,
    growth: u64,
    limit: Option<u64>,
    requested_bytes: u64,
) -> Result<(), ContractError> {
    let Some(limit) = limit else {
        return Ok(());
    };
    match held.checked_add(growth) {
        Some(sum) if sum <= limit => Ok(()),
        _ => Err(ContractError::AllocationFailed { requested_bytes }),
    }
}
