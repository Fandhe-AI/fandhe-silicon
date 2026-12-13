//! 一覧の件数・無害な要素の審査の記録・`observations` の ID を期待と照らす。
//!
//! `check` は検査済みの一覧について、経路と分類の組ごとの要素の件数と全体の件数を呼び手が渡す期待と照らし、
//! 分類が `harmless` の要素の `review_recorded` と、`observations` の ID が `entries` に無いことも照らす。
//! 期待の値は引数で受け、本 module は持たない。ファイル・環境変数・時計を使わない。
//!
//! spec との対応: `docs/spec/05-tasks.md` の TASK-1085（ポインタのみ）。

use std::collections::{BTreeMap, BTreeSet};

use crate::manifest::{Classification, Manifest, ManifestError, ManifestRoute};

/// 経路と分類の組に対する期待の件数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpectedCount {
    /// 経路。
    pub route: ManifestRoute,
    /// 分類。
    pub classification: Classification,
    /// 期待の件数。
    pub count: u64,
}

/// 照らしの違反 1 件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Violation {
    /// 経路と分類の組の件数が期待と違う。
    CountMismatch {
        /// 経路。
        route: ManifestRoute,
        /// 分類。
        classification: Classification,
        /// 期待の件数。
        expected: u64,
        /// 一覧の件数。
        actual: u64,
    },
    /// 全体の件数が期待と違う。
    TotalMismatch {
        /// 期待の件数。
        expected: u64,
        /// 一覧の件数。
        actual: u64,
    },
    /// `harmless` の要素に審査の記録が無い。
    HarmlessNotReviewed {
        /// 要素の `id`。
        id: String,
    },
    /// `observations` の ID が `entries` にも現れている。
    ObservationInEntries {
        /// その ID。
        id: String,
    },
}

impl Violation {
    /// 種類の識別子。
    pub fn kind_str(&self) -> &'static str {
        match self {
            Self::CountMismatch { .. } => "count-mismatch",
            Self::TotalMismatch { .. } => "total-mismatch",
            Self::HarmlessNotReviewed { .. } => "harmless-not-reviewed",
            Self::ObservationInEntries { .. } => "observation-in-entries",
        }
    }
}

/// 一覧を期待と照らして違反を返す。
///
/// 先に `Manifest::validate` を当てる。期待に無い組は 0 件として照らす。
/// 出力は `CountMismatch`（経路・分類の宣言の順）、`TotalMismatch`、`HarmlessNotReviewed`（`id` の昇順）、
/// `ObservationInEntries`（`id` の昇順）の順。違反が無ければ空。
/// `expected_total` が `None` なら全体の件数は照らさない。
///
/// `Err` は `validate` の失敗、同じ組の期待の重複（`DuplicateExpectation`）、件数のあふれ（`Overflow`）。
pub fn check(
    m: &Manifest,
    expected: &[ExpectedCount],
    expected_total: Option<u64>,
) -> Result<Vec<Violation>, ManifestError> {
    m.validate()?;
    let mut want: BTreeMap<(ManifestRoute, Classification), u64> = BTreeMap::new();
    for e in expected {
        if want.insert((e.route, e.classification), e.count).is_some() {
            return Err(ManifestError::DuplicateExpectation);
        }
    }
    let mut have: BTreeMap<(ManifestRoute, Classification), u64> = BTreeMap::new();
    for e in &m.entries {
        let n = have.entry((e.route, e.classification)).or_insert(0);
        *n = n.checked_add(1).ok_or(ManifestError::Overflow)?;
    }
    let mut out = Vec::new();
    for route in ManifestRoute::ALL {
        for classification in Classification::ALL {
            let key = (route, classification);
            let expected = want.get(&key).copied().unwrap_or(0);
            let actual = have.get(&key).copied().unwrap_or(0);
            if expected != actual {
                out.push(Violation::CountMismatch {
                    route,
                    classification,
                    expected,
                    actual,
                });
            }
        }
    }
    if let Some(expected) = expected_total {
        let actual = u64::try_from(m.entries.len()).map_err(|_| ManifestError::Overflow)?;
        if expected != actual {
            out.push(Violation::TotalMismatch { expected, actual });
        }
    }
    let unreviewed: BTreeSet<&str> = m
        .entries
        .iter()
        .filter(|e| e.classification == Classification::Harmless && !e.review_recorded)
        .map(|e| e.id.as_str())
        .collect();
    out.extend(
        unreviewed
            .into_iter()
            .map(|id| Violation::HarmlessNotReviewed { id: id.to_string() }),
    );
    let ids: BTreeSet<&str> = m.entries.iter().map(|e| e.id.as_str()).collect();
    let observed: BTreeSet<&str> = m.observations.iter().map(String::as_str).collect();
    out.extend(
        observed
            .intersection(&ids)
            .map(|id| Violation::ObservationInEntries { id: id.to_string() }),
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{Entry, FileHash};

    const H0: &str = "0000000000000000000000000000000000000000000000000000000000000000";
    const H1: &str = "1111111111111111111111111111111111111111111111111111111111111111";

    fn entry(id: &str, route: ManifestRoute, classification: Classification) -> Entry {
        Entry {
            id: id.into(),
            class: "cls-a".into(),
            route,
            feature: "feat-x".into(),
            classification,
            diff_sha256: H0.into(),
            detail_sha256: H1.into(),
            review_recorded: true,
            deviation: None,
        }
    }

    fn manifest(entries: Vec<Entry>, observations: Vec<&str>) -> Manifest {
        Manifest {
            schema: "sch-1".into(),
            inherited_from: None,
            target_commit: "a".repeat(40),
            files: vec![FileHash {
                path: "a/x.txt".into(),
                sha256: H0.into(),
            }],
            addendum_ref: None,
            observations: observations.into_iter().map(String::from).collect(),
            entries,
        }
    }

    fn ec(route: ManifestRoute, classification: Classification, count: u64) -> ExpectedCount {
        ExpectedCount {
            route,
            classification,
            count,
        }
    }

    const MV: (ManifestRoute, Classification) = (ManifestRoute::Metal, Classification::Valid);

    fn base() -> Manifest {
        manifest(
            vec![
                entry("m-01", MV.0, MV.1),
                entry("m-02", MV.0, MV.1),
                entry("m-03", ManifestRoute::Cuda, Classification::Harmless),
            ],
            vec![],
        )
    }

    fn base_expected() -> Vec<ExpectedCount> {
        vec![
            ec(MV.0, MV.1, 2),
            ec(ManifestRoute::Cuda, Classification::Harmless, 1),
        ]
    }

    #[test]
    fn matching_manifest_is_empty() {
        assert_eq!(check(&base(), &base_expected(), Some(3)), Ok(vec![]));
        assert_eq!(check(&base(), &base_expected(), None), Ok(vec![]));
    }

    #[test]
    fn count_mismatch_more_and_fewer() {
        let mut exp = base_expected();
        exp[0].count = 1;
        assert_eq!(
            check(&base(), &exp, None),
            Ok(vec![Violation::CountMismatch {
                route: MV.0,
                classification: MV.1,
                expected: 1,
                actual: 2
            }])
        );
        exp[0].count = 5;
        assert_eq!(
            check(&base(), &exp, None),
            Ok(vec![Violation::CountMismatch {
                route: MV.0,
                classification: MV.1,
                expected: 5,
                actual: 2
            }])
        );
    }

    #[test]
    fn unlisted_pair_is_expected_zero() {
        let exp = vec![ec(MV.0, MV.1, 2)];
        assert_eq!(
            check(&base(), &exp, None),
            Ok(vec![Violation::CountMismatch {
                route: ManifestRoute::Cuda,
                classification: Classification::Harmless,
                expected: 0,
                actual: 1
            }])
        );
    }

    #[test]
    fn total_mismatch_only_when_given() {
        assert_eq!(
            check(&base(), &base_expected(), Some(4)),
            Ok(vec![Violation::TotalMismatch {
                expected: 4,
                actual: 3
            }])
        );
        assert_eq!(check(&base(), &base_expected(), None), Ok(vec![]));
    }

    #[test]
    fn empty_manifest_and_empty_expected() {
        let m = manifest(vec![], vec![]);
        assert_eq!(check(&m, &[], Some(0)), Ok(vec![]));
    }

    #[test]
    fn equivalent_can_be_checked_against_zero() {
        let m = manifest(
            vec![entry(
                "m-01",
                ManifestRoute::Vulkan,
                Classification::Equivalent,
            )],
            vec![],
        );
        assert_eq!(
            check(&m, &[], None),
            Ok(vec![Violation::CountMismatch {
                route: ManifestRoute::Vulkan,
                classification: Classification::Equivalent,
                expected: 0,
                actual: 1
            }])
        );
        assert_eq!(check(&base(), &base_expected(), None), Ok(vec![]));
    }

    #[test]
    fn harmless_not_reviewed_sorted_by_id() {
        let mut entries = vec![
            entry("m-09", ManifestRoute::Metal, Classification::Harmless),
            entry("m-02", ManifestRoute::Metal, Classification::Harmless),
            entry("m-05", ManifestRoute::Metal, Classification::Harmless),
        ];
        entries[0].review_recorded = false;
        entries[1].review_recorded = false;
        let m = manifest(entries, vec![]);
        let exp = vec![ec(ManifestRoute::Metal, Classification::Harmless, 3)];
        let want = vec![
            Violation::HarmlessNotReviewed { id: "m-02".into() },
            Violation::HarmlessNotReviewed { id: "m-09".into() },
        ];
        assert_eq!(check(&m, &exp, None), Ok(want.clone()));
        let mut r = m.clone();
        r.entries.reverse();
        assert_eq!(check(&r, &exp, None), Ok(want));
    }

    #[test]
    fn review_flag_only_matters_for_harmless() {
        let mut v = entry("m-01", MV.0, Classification::Valid);
        v.review_recorded = false;
        let mut u = entry("m-02", MV.0, Classification::Unknown);
        u.review_recorded = false;
        let m = manifest(vec![v, u], vec![]);
        let exp = vec![
            ec(MV.0, Classification::Valid, 1),
            ec(MV.0, Classification::Unknown, 1),
        ];
        assert_eq!(check(&m, &exp, None), Ok(vec![]));
    }

    #[test]
    fn observation_in_entries_sorted() {
        let m = manifest(
            vec![
                entry("m-01", MV.0, MV.1),
                entry("m-02", MV.0, MV.1),
                entry("m-03", MV.0, MV.1),
            ],
            vec!["m-03", "obs-1", "m-01"],
        );
        let exp = vec![ec(MV.0, MV.1, 3)];
        assert_eq!(
            check(&m, &exp, None),
            Ok(vec![
                Violation::ObservationInEntries { id: "m-01".into() },
                Violation::ObservationInEntries { id: "m-03".into() },
            ])
        );
    }

    #[test]
    fn violations_are_ordered_by_kind() {
        let mut h = entry("m-03", ManifestRoute::Cuda, Classification::Harmless);
        h.review_recorded = false;
        let m = manifest(vec![entry("m-01", MV.0, MV.1), h], vec!["m-01"]);
        let exp = vec![ec(MV.0, MV.1, 2)];
        assert_eq!(
            check(&m, &exp, Some(5)),
            Ok(vec![
                Violation::CountMismatch {
                    route: MV.0,
                    classification: MV.1,
                    expected: 2,
                    actual: 1
                },
                Violation::CountMismatch {
                    route: ManifestRoute::Cuda,
                    classification: Classification::Harmless,
                    expected: 0,
                    actual: 1
                },
                Violation::TotalMismatch {
                    expected: 5,
                    actual: 2
                },
                Violation::HarmlessNotReviewed { id: "m-03".into() },
                Violation::ObservationInEntries { id: "m-01".into() },
            ])
        );
    }

    #[test]
    fn duplicate_expectation_is_err() {
        for second in [2, 7] {
            let mut exp = base_expected();
            exp.push(ec(MV.0, MV.1, second));
            assert_eq!(
                check(&base(), &exp, None),
                Err(ManifestError::DuplicateExpectation)
            );
        }
    }

    #[test]
    fn invalid_manifest_is_err_before_expectation() {
        let mut m = base();
        m.entries[0].id = "bad id".into();
        let mut exp = base_expected();
        exp.push(ec(MV.0, MV.1, 2));
        let r = check(&m, &exp, None);
        assert!(matches!(r, Err(ManifestError::InvalidValue(_))), "{r:?}");
    }

    #[test]
    fn kind_str_and_display() {
        let v = [
            Violation::CountMismatch {
                route: MV.0,
                classification: MV.1,
                expected: 0,
                actual: 1,
            },
            Violation::TotalMismatch {
                expected: 0,
                actual: 1,
            },
            Violation::HarmlessNotReviewed { id: "x".into() },
            Violation::ObservationInEntries { id: "x".into() },
        ];
        let k: Vec<&str> = v.iter().map(Violation::kind_str).collect();
        assert_eq!(
            k,
            [
                "count-mismatch",
                "total-mismatch",
                "harmless-not-reviewed",
                "observation-in-entries"
            ]
        );
        assert_eq!(
            ManifestError::DuplicateExpectation.to_string(),
            "duplicate expectation"
        );
        assert_eq!(ManifestError::Overflow.to_string(), "arithmetic overflow");
    }
}
