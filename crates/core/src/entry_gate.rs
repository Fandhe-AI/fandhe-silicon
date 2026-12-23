//! 確かめの結果を問合せの値へ写す型と、操作の入口の有無を照らす純粋関数（TASK-2740 のポインタ）。
//!
//! `ProbeOutcome` は、有無の確かめの結果 4 種を `CapabilityQuery` へ写す。
//! 取得の失敗（`S0`）と確かめた非対応（`Unsupported`）は別の値になる。
//! `check_entry_present` は、操作の入口の鍵の問合せが `Unsupported` のときだけ
//! `ContractError::Unsupported` を返す。
//! `admit_entry` は、ロスト・入口の有無・引数と形・能力の順を 1 か所で固定する。
//! この module は feature の条件なしで公開される。

use crate::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
};
use crate::capability_requirement::{Requirement, check_requirements, satisfies};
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

/// 操作の入口で、検査を決まった順に行い、最初の 1 件のエラーを返す。
///
/// 順は次のとおりで、エラーが出た段より後は呼ばない。
///
/// 1. `lost` が `Some(generation)` なら `DeviceLost { generation }`。問合せも `check_arguments` も呼ばない
/// 2. 入口の鍵の問合せが `Unsupported` なら `Unsupported { op, backend }`。`check_arguments` は呼ばない
/// 3. `check_arguments` が `Err` ならそのまま返す
/// 4. 2 で引いた値が `entry.required` を `satisfies` で満たさなければ、`S0` を含めて
///    `CapabilityInsufficient`（`actual` は引いた値）
/// 5. `check_arguments` が返した要求を `check_requirements` で 1 件ずつ照らす
///
/// 入口の鍵の問合せは 1 回で、入口の有無と段階の比較に同じ値を使う。
/// 返った要求は `check_requirements` が 1 件ずつ問い合わせるので、
/// 入口と同じ鍵を要求に入れれば、その分の問合せが別に起きる。
/// `check_arguments` は多くて 1 回呼ばれる。`required` が `S0`・`Unsupported` の入口は、
/// 使える device でも拒む。
/// 下位の API の呼び出し・資源の作成・記録は、`Ok(())` の後に呼び手が行う。
///
/// # Errors
///
/// 上の順で最初に当たる `DeviceLost`・`Unsupported`・`check_arguments` の `Err`
/// （`DeviceMismatch`・`InvalidArgument` など）・`CapabilityInsufficient`。
///
/// ```
/// use fandhe_silicon_core::capability::{
///     BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
/// };
/// use fandhe_silicon_core::entry_gate::{OperationEntry, admit_entry};
/// use fandhe_silicon_core::error::ContractError;
///
/// static LIMITS: LimitsTable = LimitsTable {
///     max_buffer_bytes: 0,
///     max_dispatch_dims: [0, 0, 0],
///     max_texture_size: 0,
/// };
///
/// struct Level2;
/// impl Capabilities for Level2 {
///     fn query(&self, _: FeatureId) -> CapabilityLevel {
///         CapabilityLevel::S2
///     }
///     fn limits(&self) -> &LimitsTable {
///         &LIMITS
///     }
/// }
///
/// fn gate(backend: BackendKind, lost: Option<u64>) -> Result<(), ContractError> {
///     let entry = OperationEntry {
///         op: "example_op",
///         feature: FeatureId("feature:example"),
///         required: CapabilityLevel::S2,
///     };
///     admit_entry(lost, &Level2, backend, &entry, || Ok(Vec::new()))
/// }
///
/// assert_eq!(gate(BackendKind::Metal, None), Ok(()));
/// assert_eq!(
///     gate(BackendKind::Metal, Some(3)),
///     Err(ContractError::DeviceLost { generation: 3 })
/// );
/// ```
pub fn admit_entry<C, F>(
    lost: Option<u64>,
    caps: &C,
    backend: BackendKind,
    entry: &OperationEntry,
    check_arguments: F,
) -> Result<(), ContractError>
where
    C: Capabilities + ?Sized,
    F: FnOnce() -> Result<Vec<Requirement>, ContractError>,
{
    if let Some(generation) = lost {
        return Err(ContractError::DeviceLost { generation });
    }
    let actual = caps.query(entry.feature);
    if actual == CapabilityLevel::Unsupported {
        return Err(ContractError::Unsupported {
            op: entry.op,
            backend,
        });
    }
    let requirements = check_arguments()?;
    if !satisfies(actual, entry.required) {
        return Err(ContractError::CapabilityInsufficient {
            feature: entry.feature,
            required: entry.required,
            actual,
        });
    }
    check_requirements(caps, &requirements)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{
        LimitsTable, NATIVE_PORT_AVAILABLE, NATIVE_PORT_NO_API, NATIVE_PORT_NOT_BUILT,
    };
    use crate::capability_table::{FeatureRow, UNLISTED_FEATURE_QUERY, query_from_table};
    use std::cell::{Cell, RefCell};

    use CapabilityLevel::{S0, S1, S2, S3, S4, S5, S6, Unsupported};

    const ALL: [CapabilityLevel; 8] = [S0, S1, S2, S3, S4, S5, S6, Unsupported];
    const BACKENDS: [BackendKind; 5] = [
        BackendKind::Metal,
        BackendKind::Vulkan,
        BackendKind::Cuda,
        BackendKind::Dx12Compute,
        BackendKind::Gl,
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

    /// 鍵ごとに段階を返し、`query` の鍵を順に記録する。`query_ex` は呼ばれたら失敗させる。
    struct PerKey {
        rows: Vec<(FeatureId, CapabilityLevel)>,
        calls: RefCell<Vec<FeatureId>>,
    }

    impl PerKey {
        fn new(rows: &[(FeatureId, CapabilityLevel)]) -> Self {
            Self {
                rows: rows.to_vec(),
                calls: RefCell::new(Vec::new()),
            }
        }
    }

    impl Capabilities for PerKey {
        fn query(&self, feature: FeatureId) -> CapabilityLevel {
            self.calls.borrow_mut().push(feature);
            self.rows
                .iter()
                .find(|(k, _)| *k == feature)
                .map_or(Unsupported, |(_, l)| *l)
        }

        fn query_ex(&self, _: FeatureId) -> CapabilityQuery {
            panic!("query_ex must not be called");
        }

        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
    }

    const R1: FeatureId = FeatureId("feature:test-req1");
    const R2: FeatureId = FeatureId("feature:test-req2");

    fn req(feature: FeatureId, required: CapabilityLevel) -> Requirement {
        Requirement { feature, required }
    }

    fn admit(
        lost: Option<u64>,
        caps: &PerKey,
        required: CapabilityLevel,
        runs: &Cell<u32>,
        result: Result<Vec<Requirement>, ContractError>,
    ) -> Result<(), ContractError> {
        admit_entry(lost, caps, BackendKind::Metal, &entry(required), || {
            runs.set(runs.get() + 1);
            result
        })
    }

    #[test]
    fn admit_lost_comes_first() {
        for level in [Unsupported, S0, S2] {
            let caps = PerKey::new(&[(KEY, level)]);
            let runs = Cell::new(0);
            assert_eq!(
                admit(Some(7), &caps, S2, &runs, Ok(vec![req(R1, S2)])),
                Err(ContractError::DeviceLost { generation: 7 })
            );
            assert!(caps.calls.borrow().is_empty());
            assert_eq!(runs.get(), 0);
        }
    }

    #[test]
    fn admit_unsupported_skips_arguments() {
        for backend in BACKENDS {
            let caps = PerKey::new(&[(KEY, Unsupported)]);
            let runs = Cell::new(0);
            let r = admit_entry(None, &caps, backend, &entry(S2), || {
                runs.set(runs.get() + 1);
                Err(ContractError::DeviceMismatch)
            });
            assert_eq!(
                r,
                Err(ContractError::Unsupported {
                    op: "test_op",
                    backend
                })
            );
            assert_eq!(*caps.calls.borrow(), vec![KEY]);
            assert_eq!(runs.get(), 0);
        }
    }

    #[test]
    fn admit_argument_error_precedes_level() {
        for level in [S0, S1] {
            for err in [
                ContractError::InvalidArgument("bad".to_string()),
                ContractError::DeviceMismatch,
            ] {
                let caps = PerKey::new(&[(KEY, level)]);
                let runs = Cell::new(0);
                assert_eq!(admit(None, &caps, S2, &runs, Err(err.clone())), Err(err));
                assert_eq!(runs.get(), 1);
            }
        }
    }

    #[test]
    fn admit_s0_is_insufficient() {
        let caps = PerKey::new(&[(KEY, S0), (R1, S2)]);
        let runs = Cell::new(0);
        assert_eq!(
            admit(None, &caps, S2, &runs, Ok(vec![req(R1, S2)])),
            Err(ContractError::CapabilityInsufficient {
                feature: KEY,
                required: S2,
                actual: S0
            })
        );
        assert_eq!(*caps.calls.borrow(), vec![KEY]);
    }

    #[test]
    fn admit_level_follows_satisfies() {
        for actual in ALL.into_iter().filter(|l| *l != Unsupported) {
            for required in ALL {
                let caps = PerKey::new(&[(KEY, actual)]);
                let runs = Cell::new(0);
                let r = admit(None, &caps, required, &runs, Ok(Vec::new()));
                if satisfies(actual, required) {
                    assert_eq!(r, Ok(()));
                } else {
                    assert_eq!(
                        r,
                        Err(ContractError::CapabilityInsufficient {
                            feature: KEY,
                            required,
                            actual
                        })
                    );
                }
            }
        }
        let run = |actual, required| {
            let caps = PerKey::new(&[(KEY, actual)]);
            admit(None, &caps, required, &Cell::new(0), Ok(Vec::new()))
        };
        assert_eq!(run(S1, S1), Ok(()));
        assert!(run(S1, S2).is_err());
        assert!(run(S6, S0).is_err());
        assert!(run(S6, Unsupported).is_err());
    }

    #[test]
    fn admit_requirement_shortage_names_the_requirement() {
        for short in [S0, S1, Unsupported] {
            let caps = PerKey::new(&[(KEY, S2), (R1, short), (R2, S0)]);
            let runs = Cell::new(0);
            assert_eq!(
                admit(None, &caps, S2, &runs, Ok(vec![req(R1, S2), req(R2, S2)])),
                Err(ContractError::CapabilityInsufficient {
                    feature: R1,
                    required: S2,
                    actual: short
                })
            );
            assert_eq!(*caps.calls.borrow(), vec![KEY, R1]);
        }
    }

    #[test]
    fn admit_passes_and_queries_in_order() {
        let caps = PerKey::new(&[(KEY, S2), (R1, S3), (R2, S2)]);
        assert_eq!(
            admit(
                None,
                &caps,
                S2,
                &Cell::new(0),
                Ok(vec![req(R1, S2), req(R2, S2)])
            ),
            Ok(())
        );
        assert_eq!(*caps.calls.borrow(), vec![KEY, R1, R2]);
        let caps = PerKey::new(&[(KEY, S2)]);
        assert_eq!(
            admit(None, &caps, S2, &Cell::new(0), Ok(Vec::new())),
            Ok(())
        );
        assert_eq!(*caps.calls.borrow(), vec![KEY]);
    }

    #[test]
    fn admit_order_by_removing_one_cause_at_a_time() {
        let bad_args = || Err(ContractError::InvalidArgument("bad".to_string()));
        let ok_args = || Ok(vec![req(R1, S2)]);
        // 全部の原因がある。
        let caps = PerKey::new(&[(KEY, Unsupported), (R1, S0)]);
        assert_eq!(
            admit(Some(1), &caps, S2, &Cell::new(0), bad_args()),
            Err(ContractError::DeviceLost { generation: 1 })
        );
        // ロストを外す。
        assert_eq!(
            admit(None, &caps, S2, &Cell::new(0), bad_args()),
            Err(ContractError::Unsupported {
                op: "test_op",
                backend: BackendKind::Metal
            })
        );
        // 入口を使える段階にし、段階は足りないままにする。
        let caps = PerKey::new(&[(KEY, S0), (R1, S0)]);
        assert_eq!(
            admit(None, &caps, S2, &Cell::new(0), bad_args()),
            Err(ContractError::InvalidArgument("bad".to_string()))
        );
        // 引数を直す。
        assert_eq!(
            admit(None, &caps, S2, &Cell::new(0), ok_args()),
            Err(ContractError::CapabilityInsufficient {
                feature: KEY,
                required: S2,
                actual: S0
            })
        );
        // 入口の段階を直し、要求の不足だけを残す。
        let caps = PerKey::new(&[(KEY, S2), (R1, S0)]);
        assert_eq!(
            admit(None, &caps, S2, &Cell::new(0), ok_args()),
            Err(ContractError::CapabilityInsufficient {
                feature: R1,
                required: S2,
                actual: S0
            })
        );
        // 要求を満たす。
        let caps = PerKey::new(&[(KEY, S2), (R1, S2)]);
        assert_eq!(admit(None, &caps, S2, &Cell::new(0), ok_args()), Ok(()));
    }

    #[test]
    fn admit_works_through_a_trait_object() {
        let caps = PerKey::new(&[(KEY, S2)]);
        let dynamic: &dyn Capabilities = &caps;
        assert_eq!(
            admit_entry(None, dynamic, BackendKind::Vulkan, &entry(S2), || {
                Ok(Vec::new())
            }),
            Ok(())
        );
    }
}
