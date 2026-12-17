//! 経路・操作の識別子・使えない理由の型。
//!
//! 下-2 の入口が「どの経路で実行するか」「どの操作か」「使えないときの理由」を
//! 表すための値で、`opt_in` の印と合わせて経路の選択と報告に使われる。

use fandhe_silicon_core::error::UnsupportedReason;

/// 操作を実行する経路。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Route {
    /// device の機能をそのまま使う経路。
    Native,
    /// GPU 上の代わりの実行の経路。
    GpuEmulated,
    /// CPU での代わりの実行の経路。
    Cpu,
}

/// 経路を選ぶ対象の操作の識別子。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OpId {
    /// f16 の融合積和。
    F16Fma,
    /// u32 の subgroup 総和。
    SubgroupSumU32,
    /// f32 の subgroup 総和。
    SubgroupSumF32,
    /// アトミックな加算。
    AtomicAdd,
    /// 整数の内積。計算の経路を持たない。
    IntegerDotProduct,
    /// 加算のほかの atomic。計算の経路を持たない。
    AtomicOutsideAdd,
    /// 外部の共有メモリとの相互運用。計算の経路を持たない。
    ExternalInteropSharedMemory,
    /// ハードウェアのレイトレーシング。計算の経路を持たない。
    HardwareRayTracing,
    /// 統合メモリの共有。計算の経路を持たない。
    UnifiedMemorySharing,
    /// f32 の小さな行列積（`c = a × b`）。
    SmallMatmulF32,
    /// f16 の小さな行列積（`c = a × b`。a・b は f16、c は f32）。
    SmallMatmulF16,
}

impl OpId {
    /// 小さな行列積の 2 値か。
    pub(crate) const fn is_small_matmul(self) -> bool {
        matches!(self, OpId::SmallMatmulF32 | OpId::SmallMatmulF16)
    }
}

/// 3 つの入口 `external_interop_shared_memory`・`hardware_ray_tracing`・`unified_memory_sharing` の識別子を、この順に持つ。
pub const SEMANTICS_NOT_PRESERVABLE: &[OpId] = &[
    OpId::ExternalInteropSharedMemory,
    OpId::HardwareRayTracing,
    OpId::UnifiedMemorySharing,
];

/// 経路が使えない理由。FB-23。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum UnavailableReason {
    /// 能力の問合せが非対応を返した。理由があればそのまま持つ。
    CapabilityUnsupported(Option<UnsupportedReason>),
    /// 能力の問合せが結果を返せなかった。
    CapabilityUnknown,
    /// 代わりの実行を許す印が渡されていない。
    OptInNotGiven,
    /// 代わりの実行では意味を保てない。
    SemanticsNotPreservable,
    /// f32 の非正規化数の扱いが分からない。
    F32DenormalBehaviorUnknown,
    /// 下-2 が計算の経路を持たない操作である。
    OutsideVocabulary,
    /// 小さな行列積で、使える形の組が分からないため `Native` を候補に入れなかった。
    NativeShapesUnknown,
    /// `Exec::force_unsupported` で指定した操作で、`Native` を候補に入れなかった。
    #[cfg(feature = "fault-injection")]
    ForcedUnsupported,
}

#[cfg(test)]
mod tests {
    use super::{OpId, Route};

    #[test]
    fn routes_are_distinct() {
        let all = [Route::Native, Route::GpuEmulated, Route::Cpu];
        for (i, a) in all.iter().enumerate() {
            for (j, b) in all.iter().enumerate() {
                assert_eq!(i == j, a == b);
            }
        }
    }

    #[test]
    fn op_ids_are_distinct() {
        let all = [
            OpId::F16Fma,
            OpId::SubgroupSumU32,
            OpId::SubgroupSumF32,
            OpId::AtomicAdd,
            OpId::IntegerDotProduct,
            OpId::AtomicOutsideAdd,
            OpId::ExternalInteropSharedMemory,
            OpId::HardwareRayTracing,
            OpId::UnifiedMemorySharing,
            OpId::SmallMatmulF32,
            OpId::SmallMatmulF16,
        ];
        for (i, a) in all.iter().enumerate() {
            for (j, b) in all.iter().enumerate() {
                assert_eq!(i == j, a == b);
            }
        }
    }
}

#[cfg(all(test, feature = "fault-injection"))]
mod forced_tests {
    use super::UnavailableReason;
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::error::UnsupportedReason;

    #[test]
    fn forced_reason_is_distinct() {
        let others = [
            UnavailableReason::CapabilityUnsupported(None),
            UnavailableReason::CapabilityUnsupported(Some(UnsupportedReason::NoApi)),
            UnavailableReason::CapabilityUnsupported(Some(UnsupportedReason::NotSupported)),
            UnavailableReason::CapabilityUnsupported(Some(UnsupportedReason::UnknownFeature)),
            UnavailableReason::CapabilityUnsupported(Some(UnsupportedReason::ProvidedBySameGpu {
                backend: BackendKind::Vulkan,
            })),
            UnavailableReason::CapabilityUnknown,
            UnavailableReason::OptInNotGiven,
            UnavailableReason::SemanticsNotPreservable,
            UnavailableReason::F32DenormalBehaviorUnknown,
            UnavailableReason::OutsideVocabulary,
        ];
        for other in others {
            assert_ne!(UnavailableReason::ForcedUnsupported, other);
        }
    }
}
