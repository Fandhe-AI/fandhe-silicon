//! セルの集計結果を経路ごとに合算して検出率の下限・上限とラベルを出し、
//! 3 経路のラベルから全経路で未達に当たるかを出す純粋関数の置き場。
//!
//! 浮動小数を使わない。件数の計算があふれたときは panic せず `DetectError::Overflow` を返す。
//!
//! spec との対応: `docs/spec/05-tasks.md` の TASK-1083（ポインタのみ）。

use crate::DetectError;
use crate::rate::{Bounds, CellResult, REASON_EMPTY_DENOMINATOR, RateLabel, bounds, label};

/// 合算の単位の経路。どのセルをどの経路に入れるかは呼び手が決める。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Route {
    /// Metal の経路。
    Metal,
    /// Vulkan の経路。
    Vulkan,
    /// CUDA の経路。
    Cuda,
}

impl Route {
    /// 全経路。Metal・Vulkan・CUDA の順。
    pub const ALL: [Self; 3] = [Self::Metal, Self::Vulkan, Self::Cuda];
}

/// 経路 1 つの合算結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RouteResult {
    /// 経路。
    pub route: Route,
    /// 検出の件数の合計。
    pub detected: u64,
    /// 見逃しの件数の合計。
    pub missed: u64,
    /// 判定不能の件数の合計。
    pub indeterminate: u64,
    /// 下限・上限。分母が 0 より大きいときだけ `Some`。
    pub bounds: Option<Bounds>,
    /// 経路のラベル。
    pub label: RateLabel,
}

/// セルの集計結果を経路ごとに合算して下限・上限とラベルを出す。
///
/// 検出・見逃し・判定不能の件数を、セルのラベルに関わらず足す。
/// 型で拒否・等価・流していないは足さない。
/// セルの最小件数と未接続の規則は当てない。
/// 分母が 0 なら `Err` にせず、`bounds` は `None`、ラベルは `Indeterminate` を返す。
/// 件数や積があふれたら `Overflow` を返す。
pub fn judge_route(route: Route, cells: &[CellResult]) -> Result<RouteResult, DetectError> {
    let (mut detected, mut missed, mut indeterminate) = (0u64, 0u64, 0u64);
    for c in cells {
        detected = detected
            .checked_add(c.detected)
            .ok_or(DetectError::Overflow)?;
        missed = missed.checked_add(c.missed).ok_or(DetectError::Overflow)?;
        indeterminate = indeterminate
            .checked_add(c.indeterminate)
            .ok_or(DetectError::Overflow)?;
    }
    let denominator = detected
        .checked_add(missed)
        .and_then(|v| v.checked_add(indeterminate))
        .ok_or(DetectError::Overflow)?;
    let (bounds, label) = if denominator == 0 {
        (
            None,
            RateLabel::Indeterminate {
                reason: REASON_EMPTY_DENOMINATOR,
            },
        )
    } else {
        let b = bounds(detected, missed, indeterminate)?;
        let l = label(&b)?;
        (Some(b), l)
    };
    Ok(RouteResult {
        route,
        detected,
        missed,
        indeterminate,
        bounds,
        label,
    })
}

/// 全経路で未達に当たるかの結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllRoutes {
    /// 3 経路すべてが `Ng`。
    Hits,
    /// どれかの経路が `Ok`。
    DoesNotHit,
    /// 上のどちらでもない。
    Indeterminate,
}

/// 3 経路のラベルから全経路で未達に当たるかを出す。
///
/// 3 つすべてが `Ng` なら `Hits`、どれかが `Ok` なら `DoesNotHit`、ほかは `Indeterminate`。
/// 並びの位置は結果に影響しない。
/// 経路が重複していれば `DuplicateResult`、`Route::ALL` のどれかが欠けていれば `MissingResult` を返す。
///
/// spec との対応: `MAINT-29`（ポインタのみ）。
pub fn all_routes(results: &[RouteResult; 3]) -> Result<AllRoutes, DetectError> {
    for route in Route::ALL {
        if results.iter().filter(|r| r.route == route).count() > 1 {
            return Err(DetectError::DuplicateResult);
        }
    }
    for route in Route::ALL {
        if !results.iter().any(|r| r.route == route) {
            return Err(DetectError::MissingResult);
        }
    }
    Ok(classify_labels(results))
}

fn classify_labels(results: &[RouteResult; 3]) -> AllRoutes {
    if results.iter().all(|r| r.label == RateLabel::Ng) {
        AllRoutes::Hits
    } else if results.iter().any(|r| r.label == RateLabel::Ok) {
        AllRoutes::DoesNotHit
    } else {
        AllRoutes::Indeterminate
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classify::MutantClass;
    use crate::rate::{
        Fraction, REASON_BETWEEN_BOUNDS, REASON_FEWER_THAN_MIN, REASON_NOT_CONNECTED, judge_cell,
    };

    fn cell(d: u64, m: u64, u: u64, label: RateLabel) -> CellResult {
        CellResult {
            detected: d,
            missed: m,
            indeterminate: u,
            type_rejected: 0,
            equivalent: 0,
            not_run: Vec::new(),
            bounds: None,
            label,
        }
    }

    fn frac(n: u64, d: u64) -> Fraction {
        Fraction {
            numerator: n,
            denominator: d,
        }
    }

    fn rr(route: Route, label: RateLabel) -> RouteResult {
        RouteResult {
            route,
            detected: 0,
            missed: 0,
            indeterminate: 0,
            bounds: None,
            label,
        }
    }

    fn between() -> RateLabel {
        RateLabel::Indeterminate {
            reason: REASON_BETWEEN_BOUNDS,
        }
    }

    #[test]
    fn all_has_fixed_order() {
        assert_eq!(Route::ALL, [Route::Metal, Route::Vulkan, Route::Cuda]);
    }

    #[test]
    fn sums_multiple_cells() {
        let l = RateLabel::Ok;
        let cells = [cell(3, 1, 0, l), cell(4, 0, 1, l), cell(2, 2, 2, l)];
        let r = judge_route(Route::Vulkan, &cells).unwrap();
        assert_eq!(r.route, Route::Vulkan);
        assert_eq!((r.detected, r.missed, r.indeterminate), (9, 3, 3));
        let b = r.bounds.unwrap();
        assert_eq!(b.lower, frac(9, 15));
        assert_eq!(b.upper, frac(12, 15));
    }

    #[test]
    fn sums_regardless_of_cell_label() {
        let labels = [
            RateLabel::Ok,
            RateLabel::Ng,
            RateLabel::Indeterminate {
                reason: REASON_FEWER_THAN_MIN,
            },
            RateLabel::Indeterminate {
                reason: REASON_NOT_CONNECTED,
            },
        ];
        let expected = judge_route(Route::Metal, &[cell(5, 3, 1, RateLabel::Ok)]).unwrap();
        for l in labels {
            let r = judge_route(Route::Metal, &[cell(5, 3, 1, l)]).unwrap();
            assert_eq!(r, expected);
        }
    }

    #[test]
    fn lower_exactly_threshold_is_ok() {
        let l = RateLabel::Ok;
        let r = judge_route(Route::Metal, &[cell(4, 0, 0, l), cell(5, 1, 0, l)]).unwrap();
        assert_eq!((r.detected, r.missed), (9, 1));
        assert_eq!(r.label, RateLabel::Ok);
        let r = judge_route(Route::Metal, &[cell(90, 10, 0, l)]).unwrap();
        assert_eq!(r.label, RateLabel::Ok);
    }

    #[test]
    fn upper_below_threshold_is_ng() {
        let l = RateLabel::Ok;
        let r = judge_route(Route::Metal, &[cell(4, 1, 0, l), cell(4, 1, 0, l)]).unwrap();
        assert_eq!((r.detected, r.missed), (8, 2));
        assert_eq!(r.label, RateLabel::Ng);
        let r = judge_route(Route::Metal, &[cell(89, 11, 0, l)]).unwrap();
        assert_eq!(r.label, RateLabel::Ng);
    }

    #[test]
    fn straddle_is_indeterminate() {
        let r = judge_route(Route::Cuda, &[cell(8, 1, 1, RateLabel::Ok)]).unwrap();
        assert_eq!(r.label, between());
    }

    #[test]
    fn small_cell_not_subject_to_min() {
        let classes = vec![MutantClass::Detected; 5];
        let c = judge_cell(&classes, true).unwrap();
        assert_eq!(
            c.label,
            RateLabel::Indeterminate {
                reason: REASON_FEWER_THAN_MIN
            }
        );
        let r = judge_route(Route::Metal, &[c]).unwrap();
        assert_eq!(r.label, RateLabel::Ok);
        let b = r.bounds.unwrap();
        assert_eq!(b.lower, frac(5, 5));
        assert_eq!(b.upper, frac(5, 5));
    }

    #[test]
    fn disconnected_cell_not_subject_to_rule() {
        let classes = vec![MutantClass::Detected; 10];
        let c = judge_cell(&classes, false).unwrap();
        assert_eq!(
            c.label,
            RateLabel::Indeterminate {
                reason: REASON_NOT_CONNECTED
            }
        );
        let r = judge_route(Route::Metal, &[c]).unwrap();
        assert_eq!(r.label, RateLabel::Ok);
    }

    #[test]
    fn empty_is_indeterminate() {
        let want = RateLabel::Indeterminate {
            reason: REASON_EMPTY_DENOMINATOR,
        };
        for cells in [vec![], vec![cell(0, 0, 0, RateLabel::Ok)]] {
            let r = judge_route(Route::Metal, &cells).unwrap();
            assert_eq!(r.bounds, None);
            assert_eq!(r.label, want);
            assert_eq!((r.detected, r.missed, r.indeterminate), (0, 0, 0));
        }
    }

    #[test]
    fn overflow_is_err() {
        let l = RateLabel::Ok;
        let add = judge_route(Route::Metal, &[cell(u64::MAX, 0, 0, l), cell(1, 0, 0, l)]);
        assert_eq!(add, Err(DetectError::Overflow));
        let den = judge_route(Route::Metal, &[cell(u64::MAX, 1, 0, l)]);
        assert_eq!(den, Err(DetectError::Overflow));
        let prod = judge_route(Route::Metal, &[cell(u64::MAX, 0, 0, l)]);
        assert_eq!(prod, Err(DetectError::Overflow));
    }

    #[test]
    fn all_routes_cases() {
        let ng = |r| rr(r, RateLabel::Ng);
        let ok = |r| rr(r, RateLabel::Ok);
        let un = |r| rr(r, between());
        let [m, v, c] = Route::ALL;
        assert_eq!(all_routes(&[ng(m), ng(v), ng(c)]), Ok(AllRoutes::Hits));
        assert_eq!(
            all_routes(&[ok(m), ok(v), ok(c)]),
            Ok(AllRoutes::DoesNotHit)
        );
        for r in [
            [ok(m), ng(v), ng(c)],
            [ng(m), ok(v), ng(c)],
            [ng(m), ng(v), ok(c)],
            [ok(m), un(v), un(c)],
            [un(m), un(v), ok(c)],
        ] {
            assert_eq!(all_routes(&r), Ok(AllRoutes::DoesNotHit));
        }
        for r in [
            [ng(m), ng(v), un(c)],
            [un(m), ng(v), ng(c)],
            [un(m), un(v), un(c)],
        ] {
            assert_eq!(all_routes(&r), Ok(AllRoutes::Indeterminate));
        }
    }

    #[test]
    fn all_routes_rejects_bad_route_sets() {
        let ng = |r| rr(r, RateLabel::Ng);
        let [m, v, c] = Route::ALL;
        assert_eq!(
            all_routes(&[ng(m), ng(m), ng(m)]),
            Err(DetectError::DuplicateResult)
        );
        assert_eq!(
            all_routes(&[ng(m), ng(v), ng(v)]),
            Err(DetectError::DuplicateResult)
        );
        let ok_m = rr(m, RateLabel::Ok);
        assert_eq!(
            all_routes(&[ok_m, ng(m), ng(v)]),
            Err(DetectError::DuplicateResult)
        );
        // 並びを入れ替えても揃っていれば通る
        assert_eq!(all_routes(&[ng(c), ng(m), ng(v)]), Ok(AllRoutes::Hits));
    }

    #[test]
    fn excluded_columns_do_not_affect_route() {
        let base = cell(5, 3, 1, RateLabel::Ok);
        let noisy = CellResult {
            type_rejected: 7,
            equivalent: 11,
            not_run: vec![("x".to_string(), 9)],
            ..base.clone()
        };
        let a = judge_route(Route::Metal, &[base]).unwrap();
        let b = judge_route(Route::Metal, &[noisy]).unwrap();
        assert_eq!(a, b);
    }
}
