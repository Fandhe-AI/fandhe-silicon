//! 操作の口の群の型と、群の問合せの値を背後実装の種類で分ける純粋関数（TASK-2741 のポインタ）。
//!
//! 背後実装の能力の問合せが `query_entry_group` を呼ぶ。群を提供しない種類には
//! `ProbeOutcome::NoApi` の値を返し、提供する種類には呼び手の確かめの値をそのまま返す。
//! 口の側はこの module を見ず、`entry_gate::admit_entry` で問合せの値を照らす。
//! この module は feature の条件なしで公開される。

use crate::capability::{BackendKind, CapabilityQuery};
use crate::entry_gate::ProbeOutcome;

/// 操作の口の群。群を提供する背後実装の種類は `provider` で引く。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum EntryGroup {
    /// MPS のカーネルと型の口。
    Mps,
    /// MPSGraph のグラフと実行の口。
    MpsGraph,
    /// Metal 4 の機械学習の口。
    MetalMl,
    /// Vulkan の `VK_ARM_*` 拡張の口。
    VulkanArm,
    /// DirectML の口。
    DirectMl,
    /// cuBLAS の口。
    CuBlas,
    /// cuDNN の口。
    CuDnn,
    /// cuSPARSE の口。
    CuSparse,
    /// cuFFT の口。
    CuFft,
    /// cuRAND の口。
    CuRand,
    /// cuSOLVER の口。
    CuSolver,
}

/// `EntryGroup` の全部の値。群を漏れなく回すときに使う。
pub const ENTRY_GROUPS: &[EntryGroup] = &[
    EntryGroup::Mps,
    EntryGroup::MpsGraph,
    EntryGroup::MetalMl,
    EntryGroup::VulkanArm,
    EntryGroup::DirectMl,
    EntryGroup::CuBlas,
    EntryGroup::CuDnn,
    EntryGroup::CuSparse,
    EntryGroup::CuFft,
    EntryGroup::CuRand,
    EntryGroup::CuSolver,
];

impl EntryGroup {
    /// 群を提供する背後実装の種類。
    #[must_use]
    pub const fn provider(self) -> BackendKind {
        // `_` の腕を置かない。群を足したときに、対応の書き忘れをコンパイルで止める。
        match self {
            Self::Mps | Self::MpsGraph | Self::MetalMl => BackendKind::Metal,
            Self::VulkanArm => BackendKind::Vulkan,
            Self::DirectMl => BackendKind::Dx12Compute,
            Self::CuBlas
            | Self::CuDnn
            | Self::CuSparse
            | Self::CuFft
            | Self::CuRand
            | Self::CuSolver => BackendKind::Cuda,
        }
    }
}

/// 群の問合せの値を返す。
///
/// `backend` が `group.provider()` と違えば、`provided` を呼ばずに `ProbeOutcome::NoApi` の値
/// （段階 `Unsupported`・理由 `NoApi`・根拠なし）を返す。
/// 同じなら `provided` を 1 回だけ呼び、返った値を変えずに返す。
///
/// 能力の取得に失敗した device は、種類に依らず `S0` を返す。呼び手は、この関数を呼ぶ前に
/// その値を返す。
///
/// ```
/// use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel};
/// use fandhe_silicon_core::entry_gate::ProbeOutcome;
/// use fandhe_silicon_core::entry_group::{EntryGroup, query_entry_group};
///
/// let group = EntryGroup::CuBlas;
/// let here = query_entry_group(group, group.provider(), || {
///     ProbeOutcome::Available.to_query()
/// });
/// assert_eq!(here.level, CapabilityLevel::S2);
/// let elsewhere = query_entry_group(group, BackendKind::Metal, || {
///     ProbeOutcome::Available.to_query()
/// });
/// assert_eq!(elsewhere.level, CapabilityLevel::Unsupported);
/// ```
#[must_use]
pub fn query_entry_group(
    group: EntryGroup,
    backend: BackendKind,
    provided: impl FnOnce() -> CapabilityQuery,
) -> CapabilityQuery {
    if backend != group.provider() {
        return ProbeOutcome::NoApi.to_query();
    }
    provided()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::CapabilityLevel;
    use crate::error::UnsupportedReason;
    use std::cell::Cell;

    const BACKENDS: [BackendKind; 5] = [
        BackendKind::Metal,
        BackendKind::Vulkan,
        BackendKind::Cuda,
        BackendKind::Dx12Compute,
        BackendKind::Gl,
    ];

    /// 群と、提供する背後実装の種類の期待値。製品の `match` とは別に持つ。
    const PROVIDERS: [(EntryGroup, BackendKind); 11] = [
        (EntryGroup::Mps, BackendKind::Metal),
        (EntryGroup::MpsGraph, BackendKind::Metal),
        (EntryGroup::MetalMl, BackendKind::Metal),
        (EntryGroup::VulkanArm, BackendKind::Vulkan),
        (EntryGroup::DirectMl, BackendKind::Dx12Compute),
        (EntryGroup::CuBlas, BackendKind::Cuda),
        (EntryGroup::CuDnn, BackendKind::Cuda),
        (EntryGroup::CuSparse, BackendKind::Cuda),
        (EntryGroup::CuFft, BackendKind::Cuda),
        (EntryGroup::CuRand, BackendKind::Cuda),
        (EntryGroup::CuSolver, BackendKind::Cuda),
    ];

    /// 1 つの並びから、群の一覧の期待値と、`_` の腕の無い `match` の両方を作る。
    /// variant を足すと、この並びに足すまで試験がコンパイルできず、足せば `ENTRY_GROUPS` との比べに入る。
    macro_rules! every_group {
        ($($variant:ident),+ $(,)?) => {
            const EVERY_GROUP: &[EntryGroup] = &[$(EntryGroup::$variant),+];

            const _: fn(EntryGroup) = |group| match group {
                $(EntryGroup::$variant => {})+
            };
        };
    }

    every_group!(
        Mps, MpsGraph, MetalMl, VulkanArm, DirectMl, CuBlas, CuDnn, CuSparse, CuFft, CuRand,
        CuSolver,
    );

    #[test]
    fn group_list_has_each_group_once() {
        assert_eq!(ENTRY_GROUPS, EVERY_GROUP);
        assert_eq!(ENTRY_GROUPS.len(), 11);
        for (group, _) in PROVIDERS {
            assert_eq!(ENTRY_GROUPS.iter().filter(|g| **g == group).count(), 1);
        }
    }

    #[test]
    fn provider_matches_the_table() {
        for (group, backend) in PROVIDERS {
            assert_eq!(group.provider(), backend, "{group:?}");
        }
    }

    #[test]
    fn other_backends_get_no_api_without_calling_provided() {
        let mut rejected = 0;
        for (group, provider) in PROVIDERS {
            for backend in BACKENDS.into_iter().filter(|b| *b != provider) {
                let query = query_entry_group(group, backend, || panic!("provided was called"));
                assert_eq!(
                    query,
                    CapabilityQuery {
                        level: CapabilityLevel::Unsupported,
                        unsupported_reason: Some(UnsupportedReason::NoApi),
                        evidence: None,
                    }
                );
                rejected += 1;
            }
        }
        assert_eq!(rejected, PROVIDERS.len() * (BACKENDS.len() - 1));
    }

    #[test]
    fn provider_backend_gets_the_provided_value_unchanged() {
        for (group, provider) in PROVIDERS {
            for outcome in [
                ProbeOutcome::Failed,
                ProbeOutcome::NotSupported,
                ProbeOutcome::Available,
            ] {
                let calls = Cell::new(0);
                let query = query_entry_group(group, provider, || {
                    calls.set(calls.get() + 1);
                    outcome.to_query()
                });
                assert_eq!(query, outcome.to_query(), "{group:?}");
                assert_eq!(calls.get(), 1);
            }
        }
    }
}
