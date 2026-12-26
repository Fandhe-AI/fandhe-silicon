//! compute の拡張の能力を問い合わせる鍵と、メモリの同期を表す語彙の型（TASK-2041）。
//!
//! 鍵は静的な定数（`FeatureId`）で 23 件ある。能力問合せの口（`capability` モジュール）へ渡して使う。
//! 鍵の一覧 `COMPUTE_EXTENSION_KEYS` は `feature_key::FEATURE_QUERY_KEYS` とは別で、重ならない。
//! 語彙の型は、スコープ（`MemoryScope`）・順序（`MemoryOrder`）・操作の種類（`SyncOperation`）の 3 つと、
//! 3 つを持つ組の型 `SyncCombination`。feature の条件なしで公開される。
//! device で決まる値は `ComputeExtensionValues`（起動の属性の種類の集合 `LaunchAttributeKinds` を含む）。
//! パイプラインと起動の構成で決まる値は `PipelineExtensionValues`。起動の構成の溢れは `checked_launch_totals` が見る。

use crate::capability::FeatureId;
use crate::error::ContractError;
use crate::execution::ThreadgroupMemory;

/// subgroup の幅を指定して起動できるかを問う鍵。
pub const SUBGROUP_SIZE_CONTROL: FeatureId = FeatureId("cap:SUBGROUP_SIZE_CONTROL");

/// 到着と待機を分けた barrier を使えるかを問う鍵。
pub const SPLIT_BARRIER: FeatureId = FeatureId("cap:SPLIT_BARRIER");

/// 通常の上限を超える動的な共有メモリを明示して使えるかを問う鍵。
pub const DYNAMIC_SHARED_MEMORY_OPT_IN: FeatureId = FeatureId("cap:DYNAMIC_SHARED_MEMORY_OPT_IN");

/// 共有メモリの配置を明示できるかを問う鍵。
pub const SHARED_MEMORY_LAYOUT_EXPLICIT: FeatureId = FeatureId("cap:SHARED_MEMORY_LAYOUT_EXPLICIT");

/// 共有メモリの配置で大きさを可変にできるかを問う鍵。
pub const SHARED_MEMORY_LAYOUT_VARIABLE_SIZE: FeatureId =
    FeatureId("cap:SHARED_MEMORY_LAYOUT_VARIABLE_SIZE");

/// workgroup を束ねた cluster の単位で実行できるかを問う鍵。
pub const WORKGROUP_CLUSTER: FeatureId = FeatureId("cap:WORKGROUP_CLUSTER");

/// cluster の起動を制御できるかを問う鍵。
pub const CLUSTER_LAUNCH_CONTROL: FeatureId = FeatureId("cap:CLUSTER_LAUNCH_CONTROL");

/// メモリ操作の完了を待つ非同期の barrier を使えるかを問う鍵。
pub const ASYNC_MEMORY_BARRIER: FeatureId = FeatureId("cap:ASYNC_MEMORY_BARRIER");

/// 非同期のメモリコピーを使えるかを問う鍵。
pub const ASYNC_MEMORY_COPY: FeatureId = FeatureId("cap:ASYNC_MEMORY_COPY");

/// 記述子を用いる大きな塊の非同期コピーを使えるかを問う鍵。
pub const ASYNC_MEMORY_BULK_COPY: FeatureId = FeatureId("cap:ASYNC_MEMORY_BULK_COPY");

/// cluster 内の別の共有メモリへ非同期に書けるかを問う鍵。
pub const ASYNC_MEMORY_CLUSTER_STORE: FeatureId = FeatureId("cap:ASYNC_MEMORY_CLUSTER_STORE");

/// 複数の対象へ同時に書く操作を使えるかを問う鍵。
pub const ASYNC_MEMORY_MULTICAST: FeatureId = FeatureId("cap:ASYNC_MEMORY_MULTICAST");

/// 先行する起動の完了を待たずに依存する起動を重ねられるかを問う鍵。
pub const DEPENDENT_LAUNCH: FeatureId = FeatureId("cap:DEPENDENT_LAUNCH");

/// 全 workgroup が同時に常駐する協調起動を使えるかを問う鍵。
pub const COOPERATIVE_LAUNCH: FeatureId = FeatureId("cap:COOPERATIVE_LAUNCH");

/// compute で導関数を使えるかを問う鍵。
pub const COMPUTE_DERIVATIVES: FeatureId = FeatureId("cap:COMPUTE_DERIVATIVES");

/// subgroup の範囲の時刻を読めるかを問う鍵。
pub const SHADER_CLOCK_SUBGROUP: FeatureId = FeatureId("cap:SHADER_CLOCK_SUBGROUP");

/// device の範囲の時刻を読めるかを問う鍵。
pub const SHADER_CLOCK_DEVICE: FeatureId = FeatureId("cap:SHADER_CLOCK_DEVICE");

/// GPU が生成した dispatch の列を実行できるかを問う鍵。
pub const DEVICE_GENERATED_DISPATCH: FeatureId = FeatureId("cap:DEVICE_GENERATED_DISPATCH");

/// GPU 上で仕事の連鎖を展開する仕組みを使えるかを問う鍵。
pub const WORK_GRAPHS: FeatureId = FeatureId("cap:WORK_GRAPHS");

/// device 側から起動できるかを問う鍵。
pub const DEVICE_SIDE_LAUNCH: FeatureId = FeatureId("cap:DEVICE_SIDE_LAUNCH");

/// コマンドの列を捕捉して再生できるかを問う鍵。
pub const COMMAND_CAPTURE_REPLAY: FeatureId = FeatureId("cap:COMMAND_CAPTURE_REPLAY");

/// 演算器の部分集合に限った実行の単位を作れるかを問う鍵。
pub const EXECUTION_CONTEXT_PARTITION: FeatureId = FeatureId("cap:EXECUTION_CONTEXT_PARTITION");

/// 実行の優先度を指定できるかを問う鍵。
pub const EXECUTION_CONTEXT_PRIORITY: FeatureId = FeatureId("cap:EXECUTION_CONTEXT_PRIORITY");

/// compute の拡張の鍵の一覧。長さ 23 で、上の定数の宣言の順。
///
/// # Examples
///
/// ```
/// use fandhe_silicon_core::compute_extension::{COMPUTE_EXTENSION_KEYS, SUBGROUP_SIZE_CONTROL};
///
/// assert_eq!(COMPUTE_EXTENSION_KEYS.len(), 23);
/// assert_eq!(COMPUTE_EXTENSION_KEYS[0], SUBGROUP_SIZE_CONTROL);
/// assert_eq!(COMPUTE_EXTENSION_KEYS[0].0, "cap:SUBGROUP_SIZE_CONTROL");
/// ```
pub const COMPUTE_EXTENSION_KEYS: &[FeatureId] = &[
    SUBGROUP_SIZE_CONTROL,
    SPLIT_BARRIER,
    DYNAMIC_SHARED_MEMORY_OPT_IN,
    SHARED_MEMORY_LAYOUT_EXPLICIT,
    SHARED_MEMORY_LAYOUT_VARIABLE_SIZE,
    WORKGROUP_CLUSTER,
    CLUSTER_LAUNCH_CONTROL,
    ASYNC_MEMORY_BARRIER,
    ASYNC_MEMORY_COPY,
    ASYNC_MEMORY_BULK_COPY,
    ASYNC_MEMORY_CLUSTER_STORE,
    ASYNC_MEMORY_MULTICAST,
    DEPENDENT_LAUNCH,
    COOPERATIVE_LAUNCH,
    COMPUTE_DERIVATIVES,
    SHADER_CLOCK_SUBGROUP,
    SHADER_CLOCK_DEVICE,
    DEVICE_GENERATED_DISPATCH,
    WORK_GRAPHS,
    DEVICE_SIDE_LAUNCH,
    COMMAND_CAPTURE_REPLAY,
    EXECUTION_CONTEXT_PARTITION,
    EXECUTION_CONTEXT_PRIORITY,
];

/// メモリ操作が及ぶ範囲。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MemoryScope {
    /// 1 つのスレッド。
    Thread,
    /// subgroup。
    Subgroup,
    /// workgroup。
    Workgroup,
    /// device 全体。
    Device,
}

/// メモリ操作の順序の強さ。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MemoryOrder {
    /// 順序を課さない。
    Relaxed,
    /// 取得の順序。
    Acquire,
    /// 解放の順序。
    Release,
    /// 取得と解放の両方。
    AcqRel,
}

/// 同期の操作の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SyncOperation {
    /// atomic の読み書き。
    AtomicAccess,
    /// fence と barrier。
    Barrier,
}

/// 操作の種類・スコープ・順序の 3 つを持つ組。
///
/// # Examples
///
/// ```
/// use fandhe_silicon_core::compute_extension::{
///     MemoryOrder, MemoryScope, SyncCombination, SyncOperation,
/// };
///
/// let a = SyncCombination {
///     operation: SyncOperation::Barrier,
///     scope: MemoryScope::Workgroup,
///     order: MemoryOrder::AcqRel,
/// };
/// assert_eq!(a, a);
/// assert_ne!(
///     a,
///     SyncCombination { scope: MemoryScope::Device, ..a }
/// );
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SyncCombination {
    /// 操作の種類。
    pub operation: SyncOperation,
    /// 及ぶ範囲。
    pub scope: MemoryScope,
    /// 順序の強さ。
    pub order: MemoryOrder,
}

/// 起動に付けられる属性の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LaunchAttributeKind {
    /// 協調起動。
    CooperativeLaunch,
    /// cluster の大きさ。
    ClusterSize,
    /// cluster の配置の選好。
    ClusterPlacementPreference,
    /// 依存する起動。
    DependentLaunch,
    /// 働きを持たない項目。
    NoEffect,
    /// アクセスの範囲。
    AccessRange,
    /// 同期の方針。
    SyncPolicy,
    /// メモリの同期を分ける区分。
    SyncPartition,
    /// キャッシュの常駐。
    CacheResidency,
}

/// 種類ごとのビットの位置。網羅の `match` で、種類の追加漏れをコンパイルで拾う。
const fn kind_bit(kind: LaunchAttributeKind) -> u32 {
    match kind {
        LaunchAttributeKind::CooperativeLaunch => 0,
        LaunchAttributeKind::ClusterSize => 1,
        LaunchAttributeKind::ClusterPlacementPreference => 2,
        LaunchAttributeKind::DependentLaunch => 3,
        LaunchAttributeKind::NoEffect => 4,
        LaunchAttributeKind::AccessRange => 5,
        LaunchAttributeKind::SyncPolicy => 6,
        LaunchAttributeKind::SyncPartition => 7,
        LaunchAttributeKind::CacheResidency => 8,
    }
}

/// 起動の属性の種類の集合。
///
/// # Examples
///
/// ```
/// use fandhe_silicon_core::compute_extension::{LaunchAttributeKind, LaunchAttributeKinds};
///
/// let empty = LaunchAttributeKinds::empty();
/// assert!(empty.is_empty());
/// let set = empty.with(LaunchAttributeKind::ClusterSize);
/// assert!(set.contains(LaunchAttributeKind::ClusterSize));
/// assert!(!set.contains(LaunchAttributeKind::SyncPolicy));
/// assert!(!set.is_empty());
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct LaunchAttributeKinds {
    bits: u32,
}

impl LaunchAttributeKinds {
    /// 空の集合。
    pub const fn empty() -> Self {
        Self { bits: 0 }
    }

    /// `kind` を加えた集合を返す。
    pub const fn with(self, kind: LaunchAttributeKind) -> Self {
        Self {
            bits: self.bits | (1 << kind_bit(kind)),
        }
    }

    /// `kind` を含むか。
    pub const fn contains(self, kind: LaunchAttributeKind) -> bool {
        self.bits & (1 << kind_bit(kind)) != 0
    }

    /// 空か。
    pub const fn is_empty(self) -> bool {
        self.bits == 0
    }

    /// 含む種類を `LaunchAttributeKind` の宣言の順に返す。
    pub fn iter(self) -> impl Iterator<Item = LaunchAttributeKind> {
        ALL_LAUNCH_ATTRIBUTE_KINDS
            .into_iter()
            .filter(move |kind| self.contains(*kind))
    }
}

/// 全部の種類。並びは `kind_bit` の順で、数は最後の種類から決まる。
const ALL_LAUNCH_ATTRIBUTE_KINDS: [LaunchAttributeKind;
    kind_bit(LaunchAttributeKind::CacheResidency) as usize + 1] = [
    LaunchAttributeKind::CooperativeLaunch,
    LaunchAttributeKind::ClusterSize,
    LaunchAttributeKind::ClusterPlacementPreference,
    LaunchAttributeKind::DependentLaunch,
    LaunchAttributeKind::NoEffect,
    LaunchAttributeKind::AccessRange,
    LaunchAttributeKind::SyncPolicy,
    LaunchAttributeKind::SyncPartition,
    LaunchAttributeKind::CacheResidency,
];

impl core::fmt::Debug for LaunchAttributeKinds {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_set().entries(self.iter()).finish()
    }
}

/// device で決まる、compute の拡張の値。
///
/// 値の検査はせず、渡された値をそのまま持つ。値が無い欄は `None`（`Some(0)` とは異なる）。
/// `Default` と `new` は全欄が値なしで、種類の集合は空。
///
/// # Examples
///
/// ```
/// use fandhe_silicon_core::compute_extension::{
///     ComputeExtensionValues, LaunchAttributeKind, LaunchAttributeKinds,
/// };
///
/// let none = ComputeExtensionValues::default();
/// assert_eq!(none, ComputeExtensionValues::new());
/// assert_eq!(none.max_opt_in_dynamic_shared_memory_bytes(), None);
/// assert_eq!(none.max_cluster_size(), None);
/// assert_eq!(none.clock_period_nanoseconds(), None);
/// assert!(none.launch_attribute_kinds().is_empty());
///
/// let v = none
///     .with_max_opt_in_dynamic_shared_memory_bytes(0)
///     .with_max_cluster_size(8)
///     .with_clock_period_nanoseconds(0.5)
///     .with_launch_attribute_kinds(
///         LaunchAttributeKinds::empty().with(LaunchAttributeKind::ClusterSize),
///     );
/// assert_ne!(v, none);
/// assert_eq!(v.max_opt_in_dynamic_shared_memory_bytes(), Some(0));
/// assert_eq!(v.max_cluster_size(), Some(8));
/// assert_eq!(v.clock_period_nanoseconds(), Some(0.5));
/// assert!(v.launch_attribute_kinds().contains(LaunchAttributeKind::ClusterSize));
/// ```
///
/// 外の crate は構造体式で作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::compute_extension::ComputeExtensionValues;
/// let _ = ComputeExtensionValues { ..Default::default() };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct ComputeExtensionValues {
    max_opt_in_dynamic_shared_memory_bytes: Option<u64>,
    max_cluster_size: Option<u32>,
    clock_period_nanoseconds: Option<f64>,
    launch_attribute_kinds: LaunchAttributeKinds,
}

impl ComputeExtensionValues {
    /// 全欄が値なしで、種類の集合が空の値。
    pub const fn new() -> Self {
        Self {
            max_opt_in_dynamic_shared_memory_bytes: None,
            max_cluster_size: None,
            clock_period_nanoseconds: None,
            launch_attribute_kinds: LaunchAttributeKinds::empty(),
        }
    }

    /// 明示して使える動的な共有メモリの最大のバイト数。
    pub const fn max_opt_in_dynamic_shared_memory_bytes(&self) -> Option<u64> {
        self.max_opt_in_dynamic_shared_memory_bytes
    }

    /// cluster の大きさの最大。
    pub const fn max_cluster_size(&self) -> Option<u32> {
        self.max_cluster_size
    }

    /// 時刻の 1 刻みのナノ秒（`QuerySetOps` の `timestamp_period` と同じ単位）。
    pub const fn clock_period_nanoseconds(&self) -> Option<f64> {
        self.clock_period_nanoseconds
    }

    /// 起動に付けられる属性の種類の集合。
    pub const fn launch_attribute_kinds(&self) -> LaunchAttributeKinds {
        self.launch_attribute_kinds
    }

    /// 動的な共有メモリの最大のバイト数を設定する。
    pub const fn with_max_opt_in_dynamic_shared_memory_bytes(mut self, bytes: u64) -> Self {
        self.max_opt_in_dynamic_shared_memory_bytes = Some(bytes);
        self
    }

    /// cluster の大きさの最大を設定する。
    pub const fn with_max_cluster_size(mut self, size: u32) -> Self {
        self.max_cluster_size = Some(size);
        self
    }

    /// 時刻の 1 刻みのナノ秒を設定する。
    pub const fn with_clock_period_nanoseconds(mut self, nanoseconds: f64) -> Self {
        self.clock_period_nanoseconds = Some(nanoseconds);
        self
    }

    /// 起動の属性の種類の集合を設定する。
    pub const fn with_launch_attribute_kinds(mut self, kinds: LaunchAttributeKinds) -> Self {
        self.launch_attribute_kinds = kinds;
        self
    }
}

/// パイプラインと起動の構成で決まる、compute の拡張の値。
///
/// 値の検査はせず、渡された値をそのまま持つ。値が無い欄は `None`（`Some(0)` とは異なる）。
/// `Default` と `new` は全欄が値なし。
///
/// # Examples
///
/// ```
/// use fandhe_silicon_core::compute_extension::PipelineExtensionValues;
///
/// let none = PipelineExtensionValues::default();
/// assert_eq!(none, PipelineExtensionValues::new());
/// assert_eq!(none.max_cooperative_groups(), None);
/// assert_eq!(none.max_cluster_size(), None);
///
/// let v = none.with_max_cooperative_groups(0).with_max_cluster_size(8);
/// assert_ne!(v, none);
/// assert_eq!(v.max_cooperative_groups(), Some(0));
/// assert_eq!(v.max_cluster_size(), Some(8));
/// ```
///
/// 外の crate は構造体式で作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::compute_extension::PipelineExtensionValues;
/// let _ = PipelineExtensionValues { ..Default::default() };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct PipelineExtensionValues {
    max_cooperative_groups: Option<u32>,
    max_cluster_size: Option<u32>,
}

impl PipelineExtensionValues {
    /// 全欄が値なしの値。
    pub const fn new() -> Self {
        Self {
            max_cooperative_groups: None,
            max_cluster_size: None,
        }
    }

    /// 協調起動で同時に常駐できる workgroup 数の最大。
    pub const fn max_cooperative_groups(&self) -> Option<u32> {
        self.max_cooperative_groups
    }

    /// そのパイプラインで使える cluster の大きさの最大。
    pub const fn max_cluster_size(&self) -> Option<u32> {
        self.max_cluster_size
    }

    /// 協調起動で同時に常駐できる workgroup 数の最大を設定する。
    pub const fn with_max_cooperative_groups(mut self, groups: u32) -> Self {
        self.max_cooperative_groups = Some(groups);
        self
    }

    /// cluster の大きさの最大を設定する。
    pub const fn with_max_cluster_size(mut self, size: u32) -> Self {
        self.max_cluster_size = Some(size);
        self
    }
}

/// 起動の構成の 2 つの合計を、溢れだけを見て求める。
///
/// 1 つめは 3 軸のスレッド数の積（`u64`）、2 つめは共有メモリの byte 数の合計（`u32`）。
/// 溢れたときは値を返さず `InvalidArgument` を返す（説明は入力の名前だけ）。
/// 0 の軸・番号の重複・整列・device の上限は照らさない。
///
/// # Examples
///
/// ```
/// use fandhe_silicon_core::compute_extension::checked_launch_totals;
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::execution::ThreadgroupMemory;
///
/// let mem = [ThreadgroupMemory::new(0, 16), ThreadgroupMemory::new(1, 32)];
/// assert_eq!(checked_launch_totals([4, 2, 1], &mem), Ok((8, 48)));
/// assert!(matches!(
///     checked_launch_totals([u32::MAX, u32::MAX, u32::MAX], &[]),
///     Err(ContractError::InvalidArgument(_))
/// ));
/// ```
pub fn checked_launch_totals(
    threads_per_threadgroup: [u32; 3],
    threadgroup_memory: &[ThreadgroupMemory],
) -> Result<(u64, u32), ContractError> {
    let threads = threads_per_threadgroup
        .iter()
        .try_fold(1u64, |acc, &axis| acc.checked_mul(u64::from(axis)))
        .ok_or_else(|| {
            ContractError::InvalidArgument("threads_per_threadgroup product overflows".to_string())
        })?;
    let memory = threadgroup_memory
        .iter()
        .try_fold(0u32, |acc, m| acc.checked_add(m.bytes))
        .ok_or_else(|| {
            ContractError::InvalidArgument("threadgroup_memory total overflows".to_string())
        })?;
    Ok((threads, memory))
}
