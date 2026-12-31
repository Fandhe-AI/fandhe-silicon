//! 起動に付ける属性の組と、属性を受ける背後実装が共通に使う検査（TASK-2066 のポインタ）。
//!
//! 組は `CommandQueue::dispatch_with_attributes` に渡す。背後実装は、記録の前に
//! `check_launch_attribute_kinds`（使えるか）、`check_cluster_size`・`check_cooperative_groups`（値）の順に照らす。
//! どれも device に触らない純粋な関数で、能力は引数の `Capabilities` にだけ問い合わせる。

use crate::capability::{BackendKind, Capabilities, CapabilityLevel, FeatureId};
use crate::capability_requirement::{Requirement, check_requirements};
use crate::compute_extension::{
    COOPERATIVE_LAUNCH, DEPENDENT_LAUNCH, DYNAMIC_SHARED_MEMORY_OPT_IN, LaunchAttributeKind,
    LaunchAttributeKinds, SUBGROUP_SIZE_CONTROL, WORKGROUP_CLUSTER,
};
use crate::error::ContractError;

/// 1 回の起動に付ける属性の組。値の検査はせず、渡された値をそのまま持つ。
///
/// `new`・`Default` は何も指定しない組で、`dispatch_with_attributes` に渡すと `dispatch_ex` と同じ記録になる。
///
/// ```
/// use fandhe_silicon_core::compute_extension::LaunchAttributeKind;
/// use fandhe_silicon_core::launch_attributes::LaunchAttributes;
///
/// let none = LaunchAttributes::new();
/// assert_eq!(none, LaunchAttributes::default());
/// assert!(none.kinds().is_empty());
///
/// let both = none.with_cluster_size([2, 1, 1]).with_cooperative();
/// assert_eq!(both.cluster_size(), Some([2, 1, 1]));
/// assert!(both.is_cooperative());
/// assert!(both.kinds().contains(LaunchAttributeKind::ClusterSize));
/// assert!(both.kinds().contains(LaunchAttributeKind::CooperativeLaunch));
/// ```
///
/// 外の crate は構造体式で作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::launch_attributes::LaunchAttributes;
/// let _ = LaunchAttributes { ..Default::default() };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct LaunchAttributes {
    cluster_size: Option<[u32; 3]>,
    cooperative: bool,
}

impl LaunchAttributes {
    /// 何も指定しない組。
    pub const fn new() -> Self {
        Self {
            cluster_size: None,
            cooperative: false,
        }
    }

    /// cluster 1 つに入るグループの数を軸ごとに指定する。
    pub const fn with_cluster_size(mut self, groups: [u32; 3]) -> Self {
        self.cluster_size = Some(groups);
        self
    }

    /// 全部のグループを同時に常駐させる起動を指定する。
    pub const fn with_cooperative(mut self) -> Self {
        self.cooperative = true;
        self
    }

    /// 指定された cluster の大きさ。
    pub const fn cluster_size(&self) -> Option<[u32; 3]> {
        self.cluster_size
    }

    /// 協調起動が指定されたか。
    pub const fn is_cooperative(&self) -> bool {
        self.cooperative
    }

    /// 指定された属性の種類の集合。何も指定しない組では空。
    pub const fn kinds(&self) -> LaunchAttributeKinds {
        let mut kinds = LaunchAttributeKinds::empty();
        if self.cooperative {
            kinds = kinds.with(LaunchAttributeKind::CooperativeLaunch);
        }
        if self.cluster_size.is_some() {
            kinds = kinds.with(LaunchAttributeKind::ClusterSize);
        }
        kinds
    }
}

/// 属性の種類が要る能力の鍵。同じ意味の鍵が無い種類は `None`。
///
/// ```
/// use fandhe_silicon_core::compute_extension::{LaunchAttributeKind, WORKGROUP_CLUSTER};
/// use fandhe_silicon_core::launch_attributes::launch_attribute_feature;
///
/// assert_eq!(
///     launch_attribute_feature(LaunchAttributeKind::ClusterSize),
///     Some(WORKGROUP_CLUSTER)
/// );
/// assert_eq!(launch_attribute_feature(LaunchAttributeKind::SyncPolicy), None);
/// ```
pub const fn launch_attribute_feature(kind: LaunchAttributeKind) -> Option<FeatureId> {
    match kind {
        LaunchAttributeKind::CooperativeLaunch => Some(COOPERATIVE_LAUNCH),
        LaunchAttributeKind::ClusterSize | LaunchAttributeKind::ClusterPlacementPreference => {
            Some(WORKGROUP_CLUSTER)
        }
        LaunchAttributeKind::DependentLaunch => Some(DEPENDENT_LAUNCH),
        LaunchAttributeKind::NoEffect
        | LaunchAttributeKind::AccessRange
        | LaunchAttributeKind::SyncPolicy
        | LaunchAttributeKind::SyncPartition
        | LaunchAttributeKind::CacheResidency => None,
    }
}

/// 動的な共有メモリの上限の宣言が、この device で使えるかを照らす。
///
/// # Errors
///
/// `DYNAMIC_SHARED_MEMORY_OPT_IN` の問合せの段階が `S1` に届かなければ `CapabilityInsufficient`。
pub fn check_group_memory_opt_in<C: Capabilities + ?Sized>(caps: &C) -> Result<(), ContractError> {
    let requirement = Requirement {
        feature: DYNAMIC_SHARED_MEMORY_OPT_IN,
        required: CapabilityLevel::S1,
    };
    check_requirements(caps, &[requirement])
}

/// subgroup の幅の指定が、この device で使えるかを照らす。幅の値は受けず、照らさない。
///
/// # Errors
///
/// `SUBGROUP_SIZE_CONTROL` の問合せの段階が `S1` に届かなければ `CapabilityInsufficient`。
pub fn check_subgroup_size_control<C: Capabilities + ?Sized>(
    caps: &C,
) -> Result<(), ContractError> {
    let requirement = Requirement {
        feature: SUBGROUP_SIZE_CONTROL,
        required: CapabilityLevel::S1,
    };
    check_requirements(caps, &[requirement])
}

/// 要求された属性の種類が、この device で使えるかを照らす。
///
/// `requested` を `LaunchAttributeKind` の宣言の順に見て、最初に当たった 1 件を返す。鍵のある種類は、鍵の問合せの段階が
/// `S1` に届かなければ `CapabilityInsufficient`（`required` は `S1`）。鍵の無い種類と、鍵は使えるが `accepted` に無い種類は、
/// `op` と `backend` を載せた `Unsupported`。`accepted` には、device の値が返す種類の集合を渡す。
///
/// # Errors
///
/// 使えない種類があれば、上の値。
pub fn check_launch_attribute_kinds<C: Capabilities + ?Sized>(
    caps: &C,
    op: &'static str,
    backend: BackendKind,
    requested: LaunchAttributeKinds,
    accepted: LaunchAttributeKinds,
) -> Result<(), ContractError> {
    for kind in requested.iter() {
        if let Some(feature) = launch_attribute_feature(kind) {
            let requirement = Requirement {
                feature,
                required: CapabilityLevel::S1,
            };
            check_requirements(caps, &[requirement])?;
        }
        if !accepted.contains(kind) {
            return Err(ContractError::Unsupported { op, backend });
        }
    }
    Ok(())
}

/// cluster の大きさを、グループ数と 1 cluster の上限に照らす。
///
/// 照らす順は、0 の軸、グループ数がその軸の倍数か、3 軸の積が `max_cluster_size` 以下か。積の溢れは上限の超過と同じに扱う。
///
/// ```
/// use fandhe_silicon_core::launch_attributes::check_cluster_size;
///
/// assert!(check_cluster_size([8, 2, 1], [4, 2, 1], 8).is_ok());
/// assert!(check_cluster_size([6, 2, 1], [4, 2, 1], 8).is_err());
/// assert!(check_cluster_size([16, 1, 1], [16, 1, 1], 8).is_err());
/// ```
///
/// # Errors
///
/// 当たったものがあれば `ContractError::InvalidArgument`。
pub fn check_cluster_size(
    dispatch_dims: [u32; 3],
    cluster_size: [u32; 3],
    max_cluster_size: u32,
) -> Result<(), ContractError> {
    let invalid = |message: &str| Err(ContractError::InvalidArgument(message.into()));
    if cluster_size.contains(&0) {
        return invalid("cluster size contains zero");
    }
    if dispatch_dims
        .iter()
        .zip(cluster_size)
        .any(|(groups, cluster)| groups % cluster != 0)
    {
        return invalid("dispatch_dims is not a multiple of the cluster size");
    }
    match checked_product(cluster_size) {
        Some(total) if total <= u64::from(max_cluster_size) => Ok(()),
        _ => invalid("cluster size exceeds the limit"),
    }
}

/// 協調起動のグループの総数を、同時に常駐できる数の上限に照らす。積の溢れは上限の超過と同じに扱う。
///
/// ```
/// use fandhe_silicon_core::launch_attributes::check_cooperative_groups;
///
/// assert!(check_cooperative_groups([4, 2, 1], 8).is_ok());
/// assert!(check_cooperative_groups([9, 1, 1], 8).is_err());
/// ```
///
/// # Errors
///
/// 総数が上限を超えれば `ContractError::InvalidArgument`。
pub fn check_cooperative_groups(
    dispatch_dims: [u32; 3],
    max_cooperative_groups: u32,
) -> Result<(), ContractError> {
    match checked_product(dispatch_dims) {
        Some(total) if total <= u64::from(max_cooperative_groups) => Ok(()),
        _ => Err(ContractError::InvalidArgument(
            "cooperative group count exceeds the limit".into(),
        )),
    }
}

/// 3 軸の積。溢れは `None`。
fn checked_product(dims: [u32; 3]) -> Option<u64> {
    dims.iter()
        .try_fold(1_u64, |total, dim| total.checked_mul(u64::from(*dim)))
}
