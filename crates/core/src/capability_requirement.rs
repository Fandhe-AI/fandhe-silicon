//! 能力の要求の型と、要求を能力の問合せの値に当てる共通の純粋関数（TASK-2961 のポインタ）。
//!
//! 呼び出しが機能を名指しして要る段階を `Requirement` の列で表す。列は、引数の値から表で引いた分
//! （`requirements_from_table`）と、呼び出し側の宣言を `merge_requirements` で 1 つにまとめて作る。
//! まとめた列は `check_requirements` で同じ device の能力の問合せに当て、満たさない最初の 1 件を
//! `ContractError::CapabilityInsufficient` で返す。段階の比較は `satisfies` が行う。
//! 宣言の誤り（`InvalidArgument`）と能力の不足（`CapabilityInsufficient`）は別の関数が返すので、
//! 呼び出し側はその間にほかの検査を挟める。
//! 試験用の device（`stub_device`）の作る操作と記録の操作がこの関数を呼ぶ。feature の条件は無い。

use crate::capability::{Capabilities, CapabilityLevel, FeatureId};
use crate::error::ContractError;

/// 機能 1 つと、その機能に要る段階の組。
///
/// 宣言として渡す `required` は `S1`〜`S6` のどれか。`S0`・`Unsupported` の宣言は
/// `merge_requirements` が `InvalidArgument` で拒む。
///
/// ```
/// use fandhe_silicon_core::capability::{CapabilityLevel, FeatureId};
/// use fandhe_silicon_core::capability_requirement::Requirement;
/// let r = Requirement { feature: FeatureId("feature:example"), required: CapabilityLevel::S2 };
/// assert_eq!(r.required, CapabilityLevel::S2);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Requirement {
    /// 要る機能。
    pub feature: FeatureId,
    /// 要る段階。
    pub required: CapabilityLevel,
}

/// `S1`〜`S6` を 1〜6 に写す。`S0`・`Unsupported` は順の外なので `None`。
///
/// 明示の `match` で決める。
/// 段階が足されたらここがコンパイルエラーになり、更新を強制する。
fn rank(level: CapabilityLevel) -> Option<u8> {
    match level {
        CapabilityLevel::S1 => Some(1),
        CapabilityLevel::S2 => Some(2),
        CapabilityLevel::S3 => Some(3),
        CapabilityLevel::S4 => Some(4),
        CapabilityLevel::S5 => Some(5),
        CapabilityLevel::S6 => Some(6),
        CapabilityLevel::S0 | CapabilityLevel::Unsupported => None,
    }
}

/// `actual` が `required` を満たすか。
///
/// 両方が `S1`〜`S6` で、`S1` から `S6` への順で `actual` が `required` 以上のときだけ `true`。
/// `actual` が `S0`・`Unsupported` のときと、`required` が `S0`・`Unsupported` のときは `false`。
///
/// ```
/// use fandhe_silicon_core::capability::CapabilityLevel::{S0, S1, S2, Unsupported};
/// use fandhe_silicon_core::capability_requirement::satisfies;
/// assert!(satisfies(S2, S1));
/// assert!(!satisfies(S1, S2));
/// assert!(!satisfies(S0, S1));
/// assert!(!satisfies(Unsupported, S1));
/// ```
#[must_use]
pub fn satisfies(actual: CapabilityLevel, required: CapabilityLevel) -> bool {
    match (rank(actual), rank(required)) {
        (Some(a), Some(r)) => a >= r,
        _ => false,
    }
}

/// 引数の値から要求を引く表の 1 行。`applies` が `true` を返す値に `requirement` を当てる。
///
/// `K` は、操作の引数から表を引くために取り出した値の型。行の並びが、引いた要求の並びになる。
pub struct RequirementRow<K: 'static> {
    /// この行を当てる値か。
    pub applies: fn(&K) -> bool,
    /// 当てる要求。
    pub requirement: Requirement,
}

impl<K: 'static> Clone for RequirementRow<K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K: 'static> Copy for RequirementRow<K> {}

impl<K: 'static> core::fmt::Debug for RequirementRow<K> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("RequirementRow")
            .field("requirement", &self.requirement)
            .finish_non_exhaustive()
    }
}

/// 表を上から順に見て、`key` に当たる行の要求を、表の並びのまま返す。当たる行が無ければ空。
///
/// ```
/// use fandhe_silicon_core::capability::{CapabilityLevel, FeatureId};
/// use fandhe_silicon_core::capability_requirement::{Requirement, RequirementRow, requirements_from_table};
/// static ROWS: [RequirementRow<u32>; 2] = [
///     RequirementRow {
///         applies: |n| *n > 1,
///         requirement: Requirement { feature: FeatureId("feature:a"), required: CapabilityLevel::S2 },
///     },
///     RequirementRow {
///         applies: |n| *n > 4,
///         requirement: Requirement { feature: FeatureId("feature:b"), required: CapabilityLevel::S1 },
///     },
/// ];
/// assert_eq!(requirements_from_table(&ROWS, &1).len(), 0);
/// assert_eq!(requirements_from_table(&ROWS, &2)[0].feature, FeatureId("feature:a"));
/// assert_eq!(requirements_from_table(&ROWS, &8).len(), 2);
/// ```
#[must_use]
pub fn requirements_from_table<K: 'static>(
    table: &[RequirementRow<K>],
    key: &K,
) -> Vec<Requirement> {
    table
        .iter()
        .filter(|row| (row.applies)(key))
        .map(|row| row.requirement)
        .collect()
}

/// 引数から引いた要求（`derived`）と宣言（`declared`）を 1 つの列にまとめる。
///
/// 先に `declared` を前から照らし、`required` が `S0`・`Unsupported` の宣言があれば、最初のその宣言で
/// `InvalidArgument` を返す。通れば `derived` の並び、続けて `declared` の並びで要求を積む。
/// 同じ機能は最初に出た位置の 1 件にまとめ、段階は高いほうにする。どちらも空なら空の列を返す。
///
/// ```
/// use fandhe_silicon_core::capability::{CapabilityLevel, FeatureId};
/// use fandhe_silicon_core::capability_requirement::{Requirement, merge_requirements};
/// use fandhe_silicon_core::error::ContractError;
/// let a = FeatureId("feature:a");
/// let merged = merge_requirements(
///     &[Requirement { feature: a, required: CapabilityLevel::S1 }],
///     &[Requirement { feature: a, required: CapabilityLevel::S3 }],
/// );
/// assert_eq!(merged, Ok(vec![Requirement { feature: a, required: CapabilityLevel::S3 }]));
/// let bad = merge_requirements(&[], &[Requirement { feature: a, required: CapabilityLevel::S0 }]);
/// assert!(matches!(bad, Err(ContractError::InvalidArgument(_))));
/// ```
///
/// # Errors
///
/// `declared` に `required` が `S0`・`Unsupported` の要求があれば `ContractError::InvalidArgument`。
pub fn merge_requirements(
    derived: &[Requirement],
    declared: &[Requirement],
) -> Result<Vec<Requirement>, ContractError> {
    if let Some(bad) = declared.iter().find(|r| rank(r.required).is_none()) {
        return Err(ContractError::InvalidArgument(format!(
            "declared requirement level must be S1 to S6: feature={}",
            bad.feature.0
        )));
    }
    let mut merged: Vec<Requirement> = Vec::new();
    for r in derived.iter().chain(declared.iter()) {
        match merged.iter_mut().find(|m| m.feature == r.feature) {
            Some(m) => {
                if rank(r.required).unwrap_or(0) > rank(m.required).unwrap_or(0) {
                    m.required = r.required;
                }
            }
            None => merged.push(*r),
        }
    }
    Ok(merged)
}

/// 要求の列を前から `caps` の `query` に当て、満たさない最初の 1 件で `CapabilityInsufficient` を返す。
///
/// 要求 1 件につき `query` を 1 回呼び、満たさない要求で止める。`actual` には `query` の値をそのまま載せる。
/// 値が `S0` のときも `actual: S0` で返す。列が空なら `query` を呼ばずに `Ok(())` を返す。
///
/// ```
/// use fandhe_silicon_core::capability::{
///     Capabilities, CapabilityLevel, FeatureId, LimitsTable,
/// };
/// use fandhe_silicon_core::capability_requirement::{Requirement, check_requirements};
/// use fandhe_silicon_core::error::ContractError;
/// static LIMITS: LimitsTable = LimitsTable {
///     max_buffer_bytes: 0,
///     max_dispatch_dims: [0, 0, 0],
///     max_texture_size: 0,
/// };
/// struct Dev;
/// impl Capabilities for Dev {
///     fn query(&self, _: FeatureId) -> CapabilityLevel {
///         CapabilityLevel::S2
///     }
///     fn limits(&self) -> &LimitsTable {
///         &LIMITS
///     }
/// }
/// let f = FeatureId("feature:a");
/// assert_eq!(check_requirements(&Dev, &[Requirement { feature: f, required: CapabilityLevel::S2 }]), Ok(()));
/// assert_eq!(
///     check_requirements(&Dev, &[Requirement { feature: f, required: CapabilityLevel::S3 }]),
///     Err(ContractError::CapabilityInsufficient {
///         feature: f,
///         required: CapabilityLevel::S3,
///         actual: CapabilityLevel::S2,
///     })
/// );
/// ```
///
/// # Errors
///
/// 満たさない要求があれば、最初のその要求の `ContractError::CapabilityInsufficient`。
pub fn check_requirements<C: Capabilities + ?Sized>(
    caps: &C,
    requirements: &[Requirement],
) -> Result<(), ContractError> {
    for r in requirements {
        let actual = caps.query(r.feature);
        if !satisfies(actual, r.required) {
            return Err(ContractError::CapabilityInsufficient {
                feature: r.feature,
                required: r.required,
                actual,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::LimitsTable;
    use std::cell::{Cell, RefCell};

    use CapabilityLevel::{S0, S1, S2, S3, S4, S5, S6, Unsupported};

    const ALL: [CapabilityLevel; 8] = [S0, S1, S2, S3, S4, S5, S6, Unsupported];
    const A: FeatureId = FeatureId("feature:test-a");
    const B: FeatureId = FeatureId("feature:test-b");
    const C: FeatureId = FeatureId("feature:test-c");

    fn req(feature: FeatureId, required: CapabilityLevel) -> Requirement {
        Requirement { feature, required }
    }

    /// 機能ごとの段階を表で返し、`query` を呼んだ機能を順に記録する。
    struct Table {
        rows: Vec<(FeatureId, CapabilityLevel)>,
        calls: RefCell<Vec<FeatureId>>,
    }

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: 0,
        max_dispatch_dims: [0, 0, 0],
        max_texture_size: 0,
    };

    impl Table {
        fn new(rows: &[(FeatureId, CapabilityLevel)]) -> Self {
            Self {
                rows: rows.to_vec(),
                calls: RefCell::new(Vec::new()),
            }
        }
    }

    impl Capabilities for Table {
        fn query(&self, feature: FeatureId) -> CapabilityLevel {
            self.calls.borrow_mut().push(feature);
            self.rows
                .iter()
                .find(|(f, _)| *f == feature)
                .map(|(_, l)| *l)
                .unwrap_or(Unsupported)
        }

        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
    }

    #[test]
    fn satisfies_follows_the_order_for_every_pair() {
        for actual in ALL {
            for required in ALL {
                let expected = match (rank(actual), rank(required)) {
                    (Some(a), Some(r)) => a >= r,
                    _ => false,
                };
                assert_eq!(
                    satisfies(actual, required),
                    expected,
                    "{actual:?} {required:?}"
                );
            }
        }
        assert!(satisfies(S6, S1));
        assert!(satisfies(S1, S1));
        assert!(!satisfies(S1, S6));
    }

    #[test]
    fn s0_and_unsupported_satisfy_nothing_and_are_satisfied_by_nothing() {
        for other in ALL {
            assert!(!satisfies(S0, other));
            assert!(!satisfies(Unsupported, other));
            assert!(!satisfies(other, S0));
            assert!(!satisfies(other, Unsupported));
        }
    }

    #[test]
    fn rank_orders_s1_to_s6() {
        let ranks: Vec<Option<u8>> = ALL.iter().map(|l| rank(*l)).collect();
        assert_eq!(
            ranks,
            vec![
                None,
                Some(1),
                Some(2),
                Some(3),
                Some(4),
                Some(5),
                Some(6),
                None
            ]
        );
    }

    #[test]
    fn declared_s0_or_unsupported_is_invalid_argument() {
        for bad in [S0, Unsupported] {
            let r = merge_requirements(&[], &[req(A, S1), req(B, bad)]);
            assert_eq!(
                r,
                Err(ContractError::InvalidArgument(format!(
                    "declared requirement level must be S1 to S6: feature={}",
                    B.0
                )))
            );
        }
    }

    #[test]
    fn declared_s1_to_s6_are_accepted() {
        for level in [S1, S2, S3, S4, S5, S6] {
            assert_eq!(
                merge_requirements(&[], &[req(A, level)]),
                Ok(vec![req(A, level)])
            );
        }
    }

    #[test]
    fn first_invalid_declaration_is_named() {
        let r = merge_requirements(&[], &[req(A, S0), req(B, Unsupported)]);
        assert_eq!(
            r,
            Err(ContractError::InvalidArgument(format!(
                "declared requirement level must be S1 to S6: feature={}",
                A.0
            )))
        );
    }

    #[test]
    fn merge_keeps_derived_then_declared_order() {
        let r = merge_requirements(&[req(A, S2), req(B, S1)], &[req(C, S1)]);
        assert_eq!(r, Ok(vec![req(A, S2), req(B, S1), req(C, S1)]));
    }

    #[test]
    fn merge_folds_the_same_feature_into_the_first_position_with_the_higher_level() {
        let r = merge_requirements(&[req(A, S1), req(B, S2)], &[req(C, S1), req(A, S4)]);
        assert_eq!(r, Ok(vec![req(A, S4), req(B, S2), req(C, S1)]));
        let r = merge_requirements(&[req(A, S3)], &[req(A, S1)]);
        assert_eq!(r, Ok(vec![req(A, S3)]));
        let r = merge_requirements(&[], &[req(B, S2), req(B, S5), req(B, S1)]);
        assert_eq!(r, Ok(vec![req(B, S5)]));
    }

    #[test]
    fn merge_of_empty_lists_is_empty() {
        assert_eq!(merge_requirements(&[], &[]), Ok(vec![]));
    }

    #[test]
    fn empty_list_passes_without_query() {
        let t = Table::new(&[]);
        assert_eq!(check_requirements(&t, &[]), Ok(()));
        assert!(t.calls.borrow().is_empty());
    }

    #[test]
    fn satisfied_list_passes_and_queries_each_once_in_order() {
        let t = Table::new(&[(A, S2), (B, S3)]);
        assert_eq!(check_requirements(&t, &[req(A, S2), req(B, S1)]), Ok(()));
        assert_eq!(*t.calls.borrow(), vec![A, B]);
    }

    #[test]
    fn lower_level_names_feature_required_and_actual() {
        let t = Table::new(&[(A, S1)]);
        assert_eq!(
            check_requirements(&t, &[req(A, S2)]),
            Err(ContractError::CapabilityInsufficient {
                feature: A,
                required: S2,
                actual: S1,
            })
        );
    }

    #[test]
    fn s0_query_gives_actual_s0() {
        let t = Table::new(&[(A, S0)]);
        assert_eq!(
            check_requirements(&t, &[req(A, S1)]),
            Err(ContractError::CapabilityInsufficient {
                feature: A,
                required: S1,
                actual: S0,
            })
        );
    }

    #[test]
    fn unsupported_query_gives_actual_unsupported() {
        let t = Table::new(&[]);
        assert_eq!(
            check_requirements(&t, &[req(C, S1)]),
            Err(ContractError::CapabilityInsufficient {
                feature: C,
                required: S1,
                actual: Unsupported,
            })
        );
    }

    #[test]
    fn first_shortage_is_returned_and_later_ones_are_not_queried() {
        let t = Table::new(&[(A, S3), (B, S0), (C, S1)]);
        let r = check_requirements(&t, &[req(A, S2), req(B, S1), req(C, S2)]);
        assert_eq!(
            r,
            Err(ContractError::CapabilityInsufficient {
                feature: B,
                required: S1,
                actual: S0,
            })
        );
        assert_eq!(*t.calls.borrow(), vec![A, B]);
    }

    #[test]
    fn same_list_gives_the_same_result_again() {
        let t = Table::new(&[(A, S1)]);
        let list = [req(A, S2)];
        assert_eq!(check_requirements(&t, &list), check_requirements(&t, &list));
    }

    #[test]
    fn table_rows_are_taken_in_table_order() {
        static ROWS: [RequirementRow<u32>; 3] = [
            RequirementRow {
                applies: |n| *n % 2 == 0,
                requirement: Requirement {
                    feature: B,
                    required: S2,
                },
            },
            RequirementRow {
                applies: |n| *n > 10,
                requirement: Requirement {
                    feature: A,
                    required: S1,
                },
            },
            RequirementRow {
                applies: |_| false,
                requirement: Requirement {
                    feature: C,
                    required: S1,
                },
            },
        ];
        assert_eq!(requirements_from_table(&ROWS, &3), vec![]);
        assert_eq!(requirements_from_table(&ROWS, &4), vec![req(B, S2)]);
        assert_eq!(requirements_from_table(&ROWS, &11), vec![req(A, S1)]);
        assert_eq!(
            requirements_from_table(&ROWS, &12),
            vec![req(B, S2), req(A, S1)]
        );
        let empty: [RequirementRow<u32>; 0] = [];
        assert_eq!(requirements_from_table(&empty, &12), vec![]);
    }

    #[test]
    fn table_predicate_is_called_once_per_row() {
        thread_local! {
            static SEEN: Cell<u32> = const { Cell::new(0) };
        }
        fn count(_: &u8) -> bool {
            SEEN.with(|s| s.set(s.get() + 1));
            true
        }
        let rows = [
            RequirementRow {
                applies: count,
                requirement: req(A, S1),
            },
            RequirementRow {
                applies: count,
                requirement: req(B, S1),
            },
        ];
        SEEN.with(|s| s.set(0));
        assert_eq!(
            requirements_from_table(&rows, &0),
            vec![req(A, S1), req(B, S1)]
        );
        assert_eq!(SEEN.with(Cell::get), 2);
    }

    #[test]
    fn derived_and_declared_flow_through_merge_and_check() {
        static ROWS: [RequirementRow<bool>; 1] = [RequirementRow {
            applies: |b| *b,
            requirement: Requirement {
                feature: A,
                required: S2,
            },
        }];
        let derived = requirements_from_table(&ROWS, &true);
        let merged = merge_requirements(&derived, &[req(B, S1)]).unwrap();
        let t = Table::new(&[(A, S1), (B, S1)]);
        assert_eq!(
            check_requirements(&t, &merged),
            Err(ContractError::CapabilityInsufficient {
                feature: A,
                required: S2,
                actual: S1,
            })
        );
    }

    #[test]
    fn row_debug_shows_the_requirement() {
        let row = RequirementRow::<u8> {
            applies: |_| true,
            requirement: req(A, S1),
        };
        let copy = row;
        assert_eq!(copy.requirement, row.requirement);
        assert!(format!("{row:?}").contains("feature:test-a"));
    }
}
