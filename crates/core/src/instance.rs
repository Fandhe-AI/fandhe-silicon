//! instance を作るときの記述子の型（`InstanceDescriptor`）と、メモリ予算の閾値の型（`MemoryBudgetThresholds`）を持つ（TASK-2967）。
//! どちらも値を持つだけで、背後実装を呼ぶ動きは持たない。feature の条件なしで公開される。

use crate::backend_set::BackendSet;
use crate::instance_flags::InstanceFlags;

/// メモリ予算の閾値。単位は、予算に対する百分率。
///
/// 欄は `Option<u8>` で、代入した値がそのまま返る。`None` は、その欄の閾値で拒まないことを表す。既定は 2 欄とも `None`。
///
/// 外の crate は `default()` の後に欄へ代入して組み立てる。
///
/// ```
/// use fandhe_silicon_core::instance::MemoryBudgetThresholds;
///
/// let mut thresholds = MemoryBudgetThresholds::default();
/// assert_eq!(thresholds.for_resource_creation, None);
/// assert_eq!(thresholds.for_device_loss, None);
/// thresholds.for_resource_creation = Some(80);
/// assert_eq!(thresholds.for_resource_creation, Some(80));
/// ```
///
/// 構造体の式では作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::instance::MemoryBudgetThresholds;
///
/// let _thresholds = MemoryBudgetThresholds {
///     for_resource_creation: None,
///     for_device_loss: None,
/// };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub struct MemoryBudgetThresholds {
    /// 資源の作成に当てる閾値（予算に対する百分率）。`None` は拒まない。
    pub for_resource_creation: Option<u8>,
    /// device のロストに当てる閾値（予算に対する百分率）。`None` は拒まない。
    pub for_device_loss: Option<u8>,
}

/// instance を作るときに渡す記述子。
///
/// 外の crate は `default()` の後に欄へ代入して組み立てる。
///
/// ```
/// use fandhe_silicon_core::backend_set::BackendSet;
/// use fandhe_silicon_core::instance::{InstanceDescriptor, MemoryBudgetThresholds};
/// use fandhe_silicon_core::instance_flags::InstanceFlags;
///
/// let mut descriptor = InstanceDescriptor::default();
/// assert_eq!(descriptor.backends, BackendSet::all());
/// assert_eq!(descriptor.flags, InstanceFlags::empty());
/// assert_eq!(descriptor.memory_budget_thresholds, MemoryBudgetThresholds::default());
/// descriptor.backends = BackendSet::VULKAN;
/// assert_eq!(descriptor.backends, BackendSet::VULKAN);
/// ```
///
/// 構造体の式では作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::backend_set::BackendSet;
/// use fandhe_silicon_core::instance::{InstanceDescriptor, MemoryBudgetThresholds};
/// use fandhe_silicon_core::instance_flags::InstanceFlags;
///
/// let _descriptor = InstanceDescriptor {
///     backends: BackendSet::all(),
///     flags: InstanceFlags::empty(),
///     memory_budget_thresholds: MemoryBudgetThresholds::default(),
/// };
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct InstanceDescriptor {
    /// 使う背後実装の集合。既定は `BackendSet::all()`。
    pub backends: BackendSet,
    /// instance の旗。既定は空。
    pub flags: InstanceFlags,
    /// メモリ予算の閾値。既定は 2 欄とも `None`。
    pub memory_budget_thresholds: MemoryBudgetThresholds,
}

// `BackendSet` は `Default` を持たないため、derive にせず手で書く。
impl Default for InstanceDescriptor {
    fn default() -> Self {
        Self {
            backends: BackendSet::all(),
            flags: InstanceFlags::empty(),
            memory_budget_thresholds: MemoryBudgetThresholds::default(),
        }
    }
}
