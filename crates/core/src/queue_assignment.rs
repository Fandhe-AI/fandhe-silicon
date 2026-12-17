//! 列の割り当て方針と本数の上限の型、番号を求める状態を持たない関数（TASK-1880）。
//!
//! 鍵の元の番号は呼び手が引数で渡す。この module は採番も計数もしない。
//! feature の条件なしで公開される。

use core::num::NonZeroU64;

/// 本数の上限の既定値。
const DEFAULT_MAX_LANES: NonZeroU64 = NonZeroU64::MIN.saturating_add(127);

/// 列の割り当て方針。
///
/// ```
/// use fandhe_silicon_core::queue_assignment::QueueAssignmentPolicy;
/// assert_eq!(QueueAssignmentPolicy::default(), QueueAssignmentPolicy::PerTask);
/// assert_ne!(QueueAssignmentPolicy::PerThread, QueueAssignmentPolicy::Single);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum QueueAssignmentPolicy {
    /// 列を作ったスレッドの番号を鍵にする。
    PerThread,
    /// 列を作った順の番号を鍵にする（既定）。
    #[default]
    PerTask,
    /// 鍵を常に 0 にする。
    Single,
}

/// 鍵を選ぶ入力。同じ型の引数の取り違えを防ぐ。
///
/// ```
/// use fandhe_silicon_core::queue_assignment::QueueAssignmentInputs;
/// let i = QueueAssignmentInputs { creation_index: 1, thread_index: 2 };
/// assert_eq!((i.creation_index, i.thread_index), (1, 2));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct QueueAssignmentInputs {
    /// 列を作った順の番号。
    pub creation_index: u64,
    /// 列を作ったスレッドの番号。
    pub thread_index: u64,
}

impl QueueAssignmentPolicy {
    /// 方針に応じて 1 つの鍵を選ぶ。`PerTask` は `creation_index`、`PerThread` は `thread_index`、`Single` は 0。
    ///
    /// ```
    /// use fandhe_silicon_core::queue_assignment::{QueueAssignmentInputs, QueueAssignmentPolicy};
    /// let inputs = QueueAssignmentInputs { creation_index: 7, thread_index: 3 };
    /// assert_eq!(QueueAssignmentPolicy::PerTask.key(inputs), 7);
    /// assert_eq!(QueueAssignmentPolicy::PerThread.key(inputs), 3);
    /// assert_eq!(QueueAssignmentPolicy::Single.key(inputs), 0);
    /// ```
    #[must_use]
    pub fn key(self, inputs: QueueAssignmentInputs) -> u64 {
        match self {
            Self::PerThread => inputs.thread_index,
            Self::PerTask => inputs.creation_index,
            Self::Single => 0,
        }
    }
}

/// 割り当ての設定。方針と本数の上限（0 は型で表せない）を持つ。
///
/// ```
/// use fandhe_silicon_core::queue_assignment::{QueueAssignment, QueueAssignmentPolicy};
/// let d = QueueAssignment::default();
/// assert_eq!(d.policy, QueueAssignmentPolicy::PerTask);
/// assert_eq!(d.max_lanes.get(), 128);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct QueueAssignment {
    /// 割り当て方針。
    pub policy: QueueAssignmentPolicy,
    /// 本数の上限。
    pub max_lanes: NonZeroU64,
}

impl Default for QueueAssignment {
    fn default() -> Self {
        Self {
            policy: QueueAssignmentPolicy::PerTask,
            max_lanes: DEFAULT_MAX_LANES,
        }
    }
}

impl QueueAssignment {
    /// 下位の数。上限と `available` の小さい方。`available` が `None`（数の制限が無い）なら上限。
    ///
    /// ```
    /// use core::num::NonZeroU64;
    /// use fandhe_silicon_core::queue_assignment::QueueAssignment;
    /// let c = QueueAssignment::default();
    /// assert_eq!(c.lane_count(None).get(), 128);
    /// assert_eq!(c.lane_count(NonZeroU64::new(4)).get(), 4);
    /// assert_eq!(c.lane_count(NonZeroU64::new(1000)).get(), 128);
    /// ```
    #[must_use]
    pub fn lane_count(self, available: Option<NonZeroU64>) -> NonZeroU64 {
        available.map_or(self.max_lanes, |n| n.min(self.max_lanes))
    }
}

/// 鍵を下位の数で割った余りを返す。戻り値は常に `count` より小さい。
///
/// ```
/// use core::num::NonZeroU64;
/// use fandhe_silicon_core::queue_assignment::lane_index;
/// let n = NonZeroU64::MIN.saturating_add(127);
/// assert_eq!(lane_index(129, n), 1);
/// assert_eq!(lane_index(u64::MAX, n), 127);
/// ```
#[must_use]
pub fn lane_index(key: u64, count: NonZeroU64) -> u64 {
    key % count
}
