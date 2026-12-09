//! 無害な変異体 1 件の入力から分類を出す純粋関数。
//!
//! 呼び手は無害な変異体ごとに [`HarmlessInput`] を作り、[`classify_harmless`] で [`HarmlessClass`] を得る。
//! 不整合な入力（空・重複・欠け・余分）は黙って分類せず [`DetectError`] で返す。
//!
//! spec との対応: `docs/spec/05-tasks.md` の TASK-1083（ポインタのみ）。

use crate::DetectError;
use crate::classify::{Pair, PairResult, check_pairs};

/// 無害な変異体 1 件の入力。拒否・等価の形は持たない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HarmlessInput {
    /// 流した。
    Ran {
        /// 数える組。
        counted: Vec<Pair>,
        /// 組ごとの結果。数える組の外の組の結果は受け付けない。
        results: Vec<(Pair, PairResult)>,
    },
    /// 流していない。
    NotRun {
        /// 流していない理由の名前。
        reason: String,
    },
}

/// 無害な変異体 1 件の分類。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HarmlessClass {
    /// 誤検出（どれかの組が陽性）。
    FalsePositive,
    /// 陰性（すべての組が陰性）。
    Negative,
    /// 判定不能。
    Indeterminate,
    /// 流していない。
    NotRun {
        /// 流していない理由の名前。
        reason: String,
    },
}

impl HarmlessClass {
    /// 分母に入る分類（`FalsePositive`・`Negative`・`Indeterminate`）なら真。
    pub fn in_denominator(&self) -> bool {
        matches!(
            self,
            Self::FalsePositive | Self::Negative | Self::Indeterminate
        )
    }
}

/// 入力 1 件を分類する。`Ran` の検査の順は [`crate::classify::classify`] と同じ。
///
/// どれかの組が陽性なら `FalsePositive`、そうでなくどれかが完走しないなら `Indeterminate`、
/// すべて陰性なら `Negative`。spec との対応: `MAINT-28`（ポインタのみ）。
pub fn classify_harmless(input: &HarmlessInput) -> Result<HarmlessClass, DetectError> {
    let (counted, results) = match input {
        HarmlessInput::NotRun { reason } => {
            return Ok(HarmlessClass::NotRun {
                reason: reason.clone(),
            });
        }
        HarmlessInput::Ran { counted, results } => (counted, results),
    };
    check_pairs(counted, results)?;
    let any = |want: PairResult| results.iter().any(|(_, r)| *r == want);
    Ok(if any(PairResult::Positive) {
        HarmlessClass::FalsePositive
    } else if any(PairResult::NotCompleted) {
        HarmlessClass::Indeterminate
    } else {
        HarmlessClass::Negative
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classify::{Means, MutantInput, classify};

    fn pair(means: Means, group: &str) -> Pair {
        Pair {
            means,
            group: group.to_string(),
        }
    }

    fn two() -> Vec<Pair> {
        vec![pair(Means::D1, "g1"), pair(Means::D2, "g2")]
    }

    fn ran(counted: Vec<Pair>, results: Vec<(Pair, PairResult)>) -> HarmlessInput {
        HarmlessInput::Ran { counted, results }
    }

    fn with(c: &[Pair], a: PairResult, b: PairResult) -> HarmlessInput {
        ran(c.to_vec(), vec![(c[0].clone(), a), (c[1].clone(), b)])
    }

    #[test]
    fn positive_is_false_positive() {
        let c = two();
        assert_eq!(
            classify_harmless(&with(&c, PairResult::Positive, PairResult::Negative)),
            Ok(HarmlessClass::FalsePositive)
        );
    }

    #[test]
    fn positive_wins_over_not_completed() {
        let c = two();
        assert_eq!(
            classify_harmless(&with(&c, PairResult::Positive, PairResult::NotCompleted)),
            Ok(HarmlessClass::FalsePositive)
        );
    }

    #[test]
    fn negative_and_not_completed_is_indeterminate() {
        let c = two();
        assert_eq!(
            classify_harmless(&with(&c, PairResult::Negative, PairResult::NotCompleted)),
            Ok(HarmlessClass::Indeterminate)
        );
    }

    #[test]
    fn all_negative_is_negative() {
        let c = two();
        assert_eq!(
            classify_harmless(&with(&c, PairResult::Negative, PairResult::Negative)),
            Ok(HarmlessClass::Negative)
        );
    }

    #[test]
    fn not_run_passes_through() {
        assert_eq!(
            classify_harmless(&HarmlessInput::NotRun { reason: "r".into() }),
            Ok(HarmlessClass::NotRun { reason: "r".into() })
        );
    }

    /// 不整合な入力は `classify` と同じ variant で拒否される。
    fn assert_same_err(counted: Vec<Pair>, results: Vec<(Pair, PairResult)>, want: DetectError) {
        let h = classify_harmless(&ran(counted.clone(), results.clone()));
        let m = classify(&MutantInput::Ran { counted, results });
        assert_eq!(h, Err(want.clone()));
        assert_eq!(m, Err(want));
    }

    #[test]
    fn empty_counted_is_error() {
        assert_same_err(vec![], vec![], DetectError::EmptyCounted);
    }

    #[test]
    fn duplicate_counted_is_error() {
        let p = pair(Means::D1, "g1");
        assert_same_err(
            vec![p.clone(), p.clone()],
            vec![(p, PairResult::Negative)],
            DetectError::DuplicateCounted,
        );
    }

    #[test]
    fn missing_result_is_error() {
        let c = two();
        assert_same_err(
            c.clone(),
            vec![(c[0].clone(), PairResult::Negative)],
            DetectError::MissingResult,
        );
    }

    #[test]
    fn unexpected_result_is_error() {
        let c = two();
        let extra = pair(Means::D3, "g3");
        assert_same_err(
            c.clone(),
            vec![
                (c[0].clone(), PairResult::Negative),
                (c[1].clone(), PairResult::Negative),
                (extra, PairResult::Positive),
            ],
            DetectError::UnexpectedResult,
        );
    }

    #[test]
    fn duplicate_result_is_error() {
        let c = two();
        assert_same_err(
            c.clone(),
            vec![
                (c[0].clone(), PairResult::Negative),
                (c[0].clone(), PairResult::Negative),
            ],
            DetectError::DuplicateResult,
        );
    }

    #[test]
    fn result_of_removed_pair_is_error() {
        let c = two();
        let input = ran(
            vec![c[0].clone()],
            vec![
                (c[0].clone(), PairResult::Negative),
                (c[1].clone(), PairResult::Positive),
            ],
        );
        assert_eq!(
            classify_harmless(&input),
            Err(DetectError::UnexpectedResult)
        );
    }

    #[test]
    fn in_denominator_for_four_classes() {
        assert!(HarmlessClass::FalsePositive.in_denominator());
        assert!(HarmlessClass::Negative.in_denominator());
        assert!(HarmlessClass::Indeterminate.in_denominator());
        assert!(!HarmlessClass::NotRun { reason: "r".into() }.in_denominator());
    }
}
