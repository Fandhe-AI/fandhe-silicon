//! 無害な変異体の分類の列から偽陽性率の件数・下限・上限・ラベルを出す純粋関数の置き場。
//!
//! 浮動小数を使わず、整数の交差の積で閾値と比べる。計算があふれたときは panic せず
//! `DetectError::Overflow` を返す。
//!
//! spec との対応: `docs/spec/05-tasks.md` の TASK-1083（ポインタのみ）。

use std::collections::BTreeMap;

use crate::DetectError;
use crate::harmless::HarmlessClass;
use crate::rate::{
    Bounds, Fraction, REASON_BETWEEN_BOUNDS, REASON_EMPTY_DENOMINATOR, RateLabel, bounds,
};

/// 偽陽性率の閾値。定数で、呼び手は読めるが変えられない。判定の関数は必ずこれを読む。
pub const FALSE_POSITIVE_THRESHOLD: Fraction = Fraction {
    numerator: 1,
    denominator: 20,
};

/// 下限・上限から閾値との比較でラベルを出す。
///
/// 上限が閾値以下なら `Ok`、下限が閾値を超えれば `Ng`、ほかは判定不能。
/// 上限がちょうど閾値なら `Ok` で、下限がちょうど閾値でも `Ng` にならない。
/// [`crate::rate::label`] とは比べる向きが違う。
///
/// 分母が 0 の `Bounds` は `ZeroDenominator`、積があふれたら `Overflow` を返す。
pub fn false_positive_label(bounds: &Bounds) -> Result<RateLabel, DetectError> {
    if bounds.lower.denominator == 0 || bounds.upper.denominator == 0 {
        return Err(DetectError::ZeroDenominator);
    }
    if at_most(bounds.upper, FALSE_POSITIVE_THRESHOLD)? {
        return Ok(RateLabel::Ok);
    }
    if greater(bounds.lower, FALSE_POSITIVE_THRESHOLD)? {
        return Ok(RateLabel::Ng);
    }
    Ok(RateLabel::Indeterminate {
        reason: REASON_BETWEEN_BOUNDS,
    })
}

/// 交差の積の両辺。
fn cross(x: Fraction, t: Fraction) -> Result<(u64, u64), DetectError> {
    let l = x
        .numerator
        .checked_mul(t.denominator)
        .ok_or(DetectError::Overflow)?;
    let r = t
        .numerator
        .checked_mul(x.denominator)
        .ok_or(DetectError::Overflow)?;
    Ok((l, r))
}

/// `x <= t` を交差の積で比べる。
fn at_most(x: Fraction, t: Fraction) -> Result<bool, DetectError> {
    let (l, r) = cross(x, t)?;
    Ok(l <= r)
}

/// `x > t` を交差の積で比べる。
fn greater(x: Fraction, t: Fraction) -> Result<bool, DetectError> {
    let (l, r) = cross(x, t)?;
    Ok(l > r)
}

/// 偽陽性率の集計結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FalsePositiveResult {
    /// 誤検出の件数。
    pub false_positive: u64,
    /// 陰性の件数。
    pub negative: u64,
    /// 判定不能の件数。
    pub indeterminate: u64,
    /// 流していない件数を理由の昇順に並べたもの（分母に入れない）。
    pub not_run: Vec<(String, u64)>,
    /// 下限・上限。分母が 0 より大きいときだけ `Some`。
    pub bounds: Option<Bounds>,
    /// 偽陽性率のラベル。
    pub label: RateLabel,
}

fn inc(n: &mut u64) -> Result<(), DetectError> {
    *n = n.checked_add(1).ok_or(DetectError::Overflow)?;
    Ok(())
}

/// 分類の列から偽陽性率の下限・上限とラベルを出す。
///
/// 分母は誤検出・陰性・判定不能の和で、流していないは入れず件数だけ返す。
/// 分母が 0 のときは `Err` にせず、`bounds` を `None`、ラベルを理由 `REASON_EMPTY_DENOMINATOR` の判定不能で返す。
/// セルの最小件数の規則は当てない。
///
/// spec との対応: `MAINT-28`（ポインタのみ）。
pub fn judge_false_positive(classes: &[HarmlessClass]) -> Result<FalsePositiveResult, DetectError> {
    let (mut f, mut n, mut u) = (0u64, 0u64, 0u64);
    let mut not_run: BTreeMap<String, u64> = BTreeMap::new();
    for c in classes {
        match c {
            HarmlessClass::FalsePositive => inc(&mut f)?,
            HarmlessClass::Negative => inc(&mut n)?,
            HarmlessClass::Indeterminate => inc(&mut u)?,
            HarmlessClass::NotRun { reason } => inc(not_run.entry(reason.clone()).or_insert(0))?,
        }
    }
    let not_run: Vec<(String, u64)> = not_run.into_iter().collect();
    let denominator = f
        .checked_add(n)
        .and_then(|v| v.checked_add(u))
        .ok_or(DetectError::Overflow)?;
    if denominator == 0 {
        return Ok(FalsePositiveResult {
            false_positive: f,
            negative: n,
            indeterminate: u,
            not_run,
            bounds: None,
            label: RateLabel::Indeterminate {
                reason: REASON_EMPTY_DENOMINATOR,
            },
        });
    }
    let b = bounds(f, n, u)?;
    let label = false_positive_label(&b)?;
    Ok(FalsePositiveResult {
        false_positive: f,
        negative: n,
        indeterminate: u,
        not_run,
        bounds: Some(b),
        label,
    })
}

/// 誤検出・陰性・判定不能の件数から偽陽性率の下限・上限とラベルを出す。規則は [`judge_false_positive`] と同じ。
///
/// 分母が 0 のときは `Err` にせず、`bounds` を `None`、理由 `REASON_EMPTY_DENOMINATOR` の判定不能で返す。
/// 流していないは空で返す。分母があふれたら `Overflow` を返す。
pub fn judge_false_positive_counts(
    false_positive: u64,
    negative: u64,
    indeterminate: u64,
) -> Result<FalsePositiveResult, DetectError> {
    let denominator = false_positive
        .checked_add(negative)
        .and_then(|v| v.checked_add(indeterminate))
        .ok_or(DetectError::Overflow)?;
    if denominator == 0 {
        return Ok(FalsePositiveResult {
            false_positive,
            negative,
            indeterminate,
            not_run: Vec::new(),
            bounds: None,
            label: RateLabel::Indeterminate {
                reason: REASON_EMPTY_DENOMINATOR,
            },
        });
    }
    let b = bounds(false_positive, negative, indeterminate)?;
    let label = false_positive_label(&b)?;
    Ok(FalsePositiveResult {
        false_positive,
        negative,
        indeterminate,
        not_run: Vec::new(),
        bounds: Some(b),
        label,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rate;

    const MAX: u64 = u64::MAX;

    fn frac(numerator: u64, denominator: u64) -> Fraction {
        Fraction {
            numerator,
            denominator,
        }
    }

    fn lab(f: u64, n: u64, u: u64) -> RateLabel {
        false_positive_label(&bounds(f, n, u).unwrap()).unwrap()
    }

    fn between() -> RateLabel {
        RateLabel::Indeterminate {
            reason: REASON_BETWEEN_BOUNDS,
        }
    }

    fn nr(r: &str) -> HarmlessClass {
        HarmlessClass::NotRun { reason: r.into() }
    }

    #[test]
    fn threshold_is_fixed() {
        assert_eq!(FALSE_POSITIVE_THRESHOLD, frac(1, 20));
    }

    #[test]
    fn upper_exactly_threshold_is_ok() {
        for (f, n, u) in [(1, 19, 0), (0, 19, 1), (5, 95, 0), (0, 95, 5)] {
            assert_eq!(lab(f, n, u), RateLabel::Ok, "{f} {n} {u}");
        }
    }

    #[test]
    fn lower_exactly_threshold_is_not_ng() {
        assert_eq!(lab(1, 18, 1), between());
        assert_eq!(lab(5, 90, 5), between());
    }

    #[test]
    fn lower_above_threshold_is_ng() {
        assert_eq!(lab(2, 18, 0), RateLabel::Ng);
        assert_eq!(lab(6, 94, 0), RateLabel::Ng);
    }

    #[test]
    fn upper_above_lower_zero_is_indeterminate() {
        assert_eq!(lab(0, 18, 2), between());
        assert_eq!(lab(0, 94, 6), between());
    }

    #[test]
    fn direction_differs_from_rate_label() {
        let b = bounds(1, 19, 0).unwrap();
        assert_eq!(false_positive_label(&b).unwrap(), RateLabel::Ok);
        assert_eq!(rate::label(&b).unwrap(), RateLabel::Ng);
    }

    #[test]
    fn label_overflow_upper() {
        let b = Bounds {
            lower: frac(0, MAX),
            upper: frac(MAX, MAX),
        };
        assert_eq!(false_positive_label(&b), Err(DetectError::Overflow));
    }

    #[test]
    fn label_overflow_lower() {
        let b = Bounds {
            lower: frac(MAX / 20 + 1, 20),
            upper: frac(2, 20),
        };
        assert_eq!(false_positive_label(&b), Err(DetectError::Overflow));
    }

    #[test]
    fn label_zero_denominator() {
        for b in [
            Bounds {
                lower: frac(0, 0),
                upper: frac(0, 20),
            },
            Bounds {
                lower: frac(0, 20),
                upper: frac(0, 0),
            },
        ] {
            assert_eq!(false_positive_label(&b), Err(DetectError::ZeroDenominator));
        }
    }

    #[test]
    fn judge_counts_and_not_run_sorted() {
        use HarmlessClass::*;
        let classes = [
            FalsePositive,
            Negative,
            Negative,
            Negative,
            Indeterminate,
            nr("b"),
            nr("a"),
            nr("b"),
        ];
        let r = judge_false_positive(&classes).unwrap();
        assert_eq!((r.false_positive, r.negative, r.indeterminate), (1, 3, 1));
        assert_eq!(r.not_run, vec![("a".to_string(), 1), ("b".to_string(), 2)]);
        assert_eq!(
            r.bounds,
            Some(Bounds {
                lower: frac(1, 5),
                upper: frac(2, 5)
            })
        );
        assert_eq!(r.label, RateLabel::Ng);
    }

    #[test]
    fn judge_single_negative_is_ok() {
        let r = judge_false_positive(&[HarmlessClass::Negative]).unwrap();
        assert_eq!(
            r.bounds,
            Some(Bounds {
                lower: frac(0, 1),
                upper: frac(0, 1)
            })
        );
        assert_eq!(r.label, RateLabel::Ok);
    }

    #[test]
    fn judge_upper_exactly_threshold_via_classes() {
        let mut classes = vec![HarmlessClass::Negative; 19];
        classes.push(HarmlessClass::Indeterminate);
        let r = judge_false_positive(&classes).unwrap();
        assert_eq!(
            r.bounds,
            Some(Bounds {
                lower: frac(0, 20),
                upper: frac(1, 20)
            })
        );
        assert_eq!(r.label, RateLabel::Ok);
    }

    #[test]
    fn judge_empty_is_indeterminate_without_bounds() {
        let r = judge_false_positive(&[]).unwrap();
        assert_eq!((r.false_positive, r.negative, r.indeterminate), (0, 0, 0));
        assert!(r.not_run.is_empty());
        assert_eq!(r.bounds, None);
        assert_eq!(
            r.label,
            RateLabel::Indeterminate {
                reason: REASON_EMPTY_DENOMINATOR
            }
        );
    }

    #[test]
    fn judge_not_run_only_is_indeterminate_without_bounds() {
        let r = judge_false_positive(&[nr("a"), nr("a")]).unwrap();
        assert_eq!(r.not_run, vec![("a".to_string(), 2)]);
        assert_eq!(r.bounds, None);
        assert_eq!(
            r.label,
            RateLabel::Indeterminate {
                reason: REASON_EMPTY_DENOMINATOR
            }
        );
    }

    #[test]
    fn counts_match_class_list() {
        for (f, n, u) in [(0, 20, 0), (1, 19, 0), (1, 18, 0), (0, 18, 2), (0, 0, 0)] {
            let mut v = vec![HarmlessClass::FalsePositive; f];
            v.extend(vec![HarmlessClass::Negative; n]);
            v.extend(vec![HarmlessClass::Indeterminate; u]);
            assert_eq!(
                judge_false_positive(&v),
                judge_false_positive_counts(f as u64, n as u64, u as u64)
            );
        }
    }

    #[test]
    fn counts_overflow_and_empty() {
        assert_eq!(
            judge_false_positive_counts(u64::MAX, 1, 0),
            Err(DetectError::Overflow)
        );
        let r = judge_false_positive_counts(0, 0, 0).unwrap();
        assert_eq!(r.bounds, None);
        assert_eq!(
            r.label,
            RateLabel::Indeterminate {
                reason: REASON_EMPTY_DENOMINATOR
            }
        );
    }
}
