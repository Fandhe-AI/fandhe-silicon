//! 確かめの結果を問合せの値へ写す型と、操作の入口の有無を照らす純粋関数（TASK-2740 のポインタ）。
//!
//! `ProbeOutcome` は、有無の確かめの結果 4 種を `CapabilityQuery` へ写す。
//! 取得の失敗（`S0`）と確かめた非対応（`Unsupported`）は別の値になる。
//! `check_entry_present` は、操作の入口の鍵の問合せが `Unsupported` のときだけ
//! `ContractError::Unsupported` を返す。
//! この module は feature の条件なしで公開される。

use crate::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
};
use crate::error::{ContractError, UnsupportedReason};

/// 有無の確かめの結果。`to_query` で能力の問合せの値に写す。
///
/// ```
/// use fandhe_silicon_core::capability::CapabilityLevel;
/// use fandhe_silicon_core::entry_gate::ProbeOutcome;
///
/// assert_eq!(ProbeOutcome::Available.to_query().level, CapabilityLevel::S2);
/// assert_eq!(ProbeOutcome::Failed.to_query().level, CapabilityLevel::S0);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProbeOutcome {
    /// 実行時の API で使えると確かめた。
    Available,
    /// 実行時の API に口が無いと確かめた。
    NoApi,
    /// 口はあるが対応しないと確かめた。
    NotSupported,
    /// 確かめ自体が失敗した。
    Failed,
}

impl ProbeOutcome {
    /// 結果を問合せの値へ写す。
    ///
    /// | 結果 | 段階 | 理由 | 根拠 |
    /// | ---- | ---- | ---- | ---- |
    /// | `Available` | `S2` | なし | `RuntimeApi` |
    /// | `NoApi` | `Unsupported` | `NoApi` | なし |
    /// | `NotSupported` | `Unsupported` | `NotSupported` | なし |
    /// | `Failed` | `S0` | なし | なし |
    #[must_use]
    pub fn to_query(self) -> CapabilityQuery {
        match self {
            Self::Available => CapabilityQuery {
                level: CapabilityLevel::S2,
                unsupported_reason: None,
                evidence: Some(CapabilityEvidence::RuntimeApi),
            },
            Self::NoApi => CapabilityQuery {
                level: CapabilityLevel::Unsupported,
                unsupported_reason: Some(UnsupportedReason::NoApi),
                evidence: None,
            },
            Self::NotSupported => CapabilityQuery {
                level: CapabilityLevel::Unsupported,
                unsupported_reason: Some(UnsupportedReason::NotSupported),
                evidence: None,
            },
            Self::Failed => CapabilityQuery {
                level: CapabilityLevel::S0,
                unsupported_reason: None,
                evidence: None,
            },
        }
    }
}

/// 操作の入口 1 つ。
///
/// ```
/// use fandhe_silicon_core::capability::{CapabilityLevel, FeatureId};
/// use fandhe_silicon_core::entry_gate::OperationEntry;
///
/// let entry = OperationEntry {
///     op: "example_op",
///     feature: FeatureId("feature:example"),
///     required: CapabilityLevel::S2,
/// };
/// assert_eq!(entry.op, "example_op");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OperationEntry {
    /// 操作の名前。`ContractError::Unsupported` の `op` に載る。
    pub op: &'static str,
    /// 入口の有無を引く鍵。
    pub feature: FeatureId,
    /// 呼び手が渡す、その鍵で使える最低の段階。`check_entry_present` は見ない。
    pub required: CapabilityLevel,
}

/// 入口の鍵の問合せが `Unsupported` なら `ContractError::Unsupported { op, backend }` を返す。
///
/// `caps.query(entry.feature)` を 1 回だけ呼ぶ。`S0` を含むほかの値は `Ok(())` を返す。
/// `Ok` は使えることを意味しない。`entry.required` との比較は呼び手が行う。
///
/// # Errors
///
/// 問合せが `Unsupported` のとき `ContractError::Unsupported`。
///
/// ```
/// use fandhe_silicon_core::capability::{BackendKind, Capabilities};
/// use fandhe_silicon_core::entry_gate::{OperationEntry, check_entry_present};
/// use fandhe_silicon_core::error::ContractError;
///
/// fn gate(
///     caps: &dyn Capabilities,
///     backend: BackendKind,
///     entry: &OperationEntry,
/// ) -> Result<(), ContractError> {
///     check_entry_present(caps, backend, entry)
/// }
/// ```
pub fn check_entry_present<C: Capabilities + ?Sized>(
    caps: &C,
    backend: BackendKind,
    entry: &OperationEntry,
) -> Result<(), ContractError> {
    match caps.query(entry.feature) {
        CapabilityLevel::Unsupported => Err(ContractError::Unsupported {
            op: entry.op,
            backend,
        }),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{
        LimitsTable, NATIVE_PORT_AVAILABLE, NATIVE_PORT_NO_API, NATIVE_PORT_NOT_BUILT,
    };
    use crate::capability_table::{FeatureRow, UNLISTED_FEATURE_QUERY, query_from_table};
    use std::cell::RefCell;

    use CapabilityLevel::{S0, S1, S2, S3, S4, S5, S6, Unsupported};

    const ALL: [CapabilityLevel; 8] = [S0, S1, S2, S3, S4, S5, S6, Unsupported];
    const BACKENDS: [BackendKind; 4] = [
        BackendKind::Metal,
        BackendKind::Vulkan,
        BackendKind::Cuda,
        BackendKind::Dx12Compute,
    ];
    const KEY: FeatureId = FeatureId("feature:test-entry");

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: 0,
        max_dispatch_dims: [0, 0, 0],
        max_texture_size: 0,
    };

    /// 鍵に関わらず同じ段階を返し、`query` の呼び出しを記録する。`query_ex` は呼ばれたら失敗させる。
    struct Fixed {
        level: CapabilityLevel,
        calls: RefCell<Vec<FeatureId>>,
    }

    impl Fixed {
        fn new(level: CapabilityLevel) -> Self {
            Self {
                level,
                calls: RefCell::new(Vec::new()),
            }
        }
    }

    impl Capabilities for Fixed {
        fn query(&self, feature: FeatureId) -> CapabilityLevel {
            self.calls.borrow_mut().push(feature);
            self.level
        }

        fn query_ex(&self, _: FeatureId) -> CapabilityQuery {
            panic!("query_ex must not be called");
        }

        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
    }

    fn entry(required: CapabilityLevel) -> OperationEntry {
        OperationEntry {
            op: "test_op",
            feature: KEY,
            required,
        }
    }

    #[test]
    fn to_query_maps_each_outcome() {
        assert_eq!(
            ProbeOutcome::Available.to_query(),
            CapabilityQuery {
                level: S2,
                unsupported_reason: None,
                evidence: Some(CapabilityEvidence::RuntimeApi),
            }
        );
        assert_eq!(
            ProbeOutcome::NoApi.to_query(),
            CapabilityQuery {
                level: Unsupported,
                unsupported_reason: Some(UnsupportedReason::NoApi),
                evidence: None,
            }
        );
        assert_eq!(
            ProbeOutcome::NotSupported.to_query(),
            CapabilityQuery {
                level: Unsupported,
                unsupported_reason: Some(UnsupportedReason::NotSupported),
                evidence: None,
            }
        );
        assert_eq!(
            ProbeOutcome::Failed.to_query(),
            CapabilityQuery {
                level: S0,
                unsupported_reason: None,
                evidence: None,
            }
        );
    }

    #[test]
    fn failed_is_distinct_from_unsupported() {
        let failed = ProbeOutcome::Failed.to_query();
        assert_eq!(failed.level, S0);
        assert_ne!(failed.level, Unsupported);
        assert_ne!(failed, ProbeOutcome::NoApi.to_query());
        assert_ne!(failed, ProbeOutcome::NotSupported.to_query());
    }

    #[test]
    fn to_query_equals_native_port_values() {
        assert_eq!(ProbeOutcome::Available.to_query(), NATIVE_PORT_AVAILABLE);
        assert_eq!(ProbeOutcome::NoApi.to_query(), NATIVE_PORT_NO_API);
        assert_eq!(ProbeOutcome::NotSupported.to_query(), NATIVE_PORT_NOT_BUILT);
    }

    #[test]
    fn unsupported_carries_op_and_backend() {
        for backend in BACKENDS {
            let caps = Fixed::new(Unsupported);
            assert_eq!(
                check_entry_present(&caps, backend, &entry(S2)),
                Err(ContractError::Unsupported {
                    op: "test_op",
                    backend
                })
            );
        }
    }

    #[test]
    fn every_other_level_is_ok() {
        for level in ALL.into_iter().filter(|l| *l != Unsupported) {
            let caps = Fixed::new(level);
            assert_eq!(
                check_entry_present(&caps, BackendKind::Metal, &entry(S2)),
                Ok(())
            );
        }
    }

    #[test]
    fn query_is_called_once_with_the_entry_key() {
        for level in [S2, Unsupported] {
            let caps = Fixed::new(level);
            let _ = check_entry_present(&caps, BackendKind::Vulkan, &entry(S1));
            assert_eq!(*caps.calls.borrow(), vec![KEY]);
        }
    }

    #[test]
    fn required_does_not_change_the_result() {
        for level in ALL {
            let expected = Fixed::new(level);
            let base = check_entry_present(&expected, BackendKind::Cuda, &entry(S0));
            for required in ALL {
                let caps = Fixed::new(level);
                assert_eq!(
                    check_entry_present(&caps, BackendKind::Cuda, &entry(required)),
                    base
                );
            }
        }
        let caps = Fixed::new(S1);
        assert_eq!(
            check_entry_present(&caps, BackendKind::Cuda, &entry(S6)),
            Ok(())
        );
    }

    #[test]
    fn unlisted_key_is_unsupported() {
        static TABLE: [FeatureRow<()>; 0] = [];
        struct Listed;
        impl Capabilities for Listed {
            fn query(&self, feature: FeatureId) -> CapabilityLevel {
                query_from_table(&TABLE, feature, |_| ProbeOutcome::Available.to_query()).level
            }
            fn limits(&self) -> &LimitsTable {
                &LIMITS
            }
        }
        assert_eq!(Listed.query(KEY), UNLISTED_FEATURE_QUERY.level);
        assert_eq!(
            check_entry_present(&Listed, BackendKind::Metal, &entry(S2)),
            Err(ContractError::Unsupported {
                op: "test_op",
                backend: BackendKind::Metal
            })
        );
    }

    #[test]
    fn works_through_a_trait_object() {
        let caps = Fixed::new(Unsupported);
        let dynamic: &dyn Capabilities = &caps;
        assert_eq!(
            check_entry_present(dynamic, BackendKind::Dx12Compute, &entry(S2)),
            Err(ContractError::Unsupported {
                op: "test_op",
                backend: BackendKind::Dx12Compute
            })
        );
    }
}
