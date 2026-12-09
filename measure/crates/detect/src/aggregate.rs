//! セル・経路・偽陽性率の結果から成功基準と報告の種類を出す純粋関数の置き場。
//!
//! 浮動小数を使わない。経路の合算があふれたときは panic せず `DetectError::Overflow` を返す。
//!
//! spec との対応: `docs/spec/05-tasks.md` の TASK-1083（ポインタのみ）。

use crate::DetectError;
use crate::false_positive::FalsePositiveResult;
use crate::rate::{CellResult, RateLabel};
use crate::route::{AllRoutes, Route, RouteResult, all_routes, judge_route};

/// 経路とクラスの名前を付けたセル 1 つの結果。クラスは自由な文字列。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellEntry {
    /// 経路。
    pub route: Route,
    /// クラスの名前。
    pub class: String,
    /// セルの集計結果。
    pub result: CellResult,
}

/// 成功基準の判定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Success {
    /// 満たす。
    Ok,
    /// 満たさない。
    Ng,
    /// 判定できない。
    Unresolved,
}

/// 報告の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportKind {
    /// 報告の対象なし。
    None,
    /// 一部の未達。
    PartialShortfall,
    /// 全経路で未達。
    AllRoutesShortfall,
    /// 読みが定まらない未達。
    ReadingUndetermined,
}

/// 集約の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Aggregate {
    /// 成功基準。
    pub success: Success,
    /// 報告の種類。
    pub report: ReportKind,
    /// 全経路で未達に当たるかの結果。
    pub all_routes: AllRoutes,
    /// 経路ごとの合算。`Route::ALL` の順。
    pub routes: [RouteResult; 3],
    /// セルの結果。経路（`Route::ALL` の順）、クラスの昇順に並べる。
    pub cells: Vec<CellEntry>,
    /// 偽陽性率の結果。
    pub false_positive: FalsePositiveResult,
}

/// セルと偽陽性率の結果から成功基準と報告の種類を出す。
///
/// 判定は上から最初に当たったものを採る。
/// 全経路で未達なら `Ng`・`AllRoutesShortfall`。
/// `Ng` のセルまたは `Ng` の偽陽性率があれば `Ng` で、報告は全経路の結果が
/// `DoesNotHit` なら `PartialShortfall`、`Indeterminate` なら `ReadingUndetermined`。
/// セルが 1 つ以上・全セルと偽陽性率が `Ok`・3 経路すべてにセルがあれば `Ok`・`None`。
/// ほかは `Unresolved`・`None`。
/// 同じ経路とクラスのセルが 2 つ以上あれば `DuplicateCell`、合算があふれたら `Overflow` を返す。
///
/// spec との対応: `MAINT-30`（ポインタのみ）。
pub fn aggregate(
    mut cells: Vec<CellEntry>,
    false_positive: FalsePositiveResult,
) -> Result<Aggregate, DetectError> {
    cells.sort_by(|a, b| (a.route, &a.class).cmp(&(b.route, &b.class)));
    if cells
        .windows(2)
        .any(|w| w[0].route == w[1].route && w[0].class == w[1].class)
    {
        return Err(DetectError::DuplicateCell);
    }
    let [m, v, c] = Route::ALL.map(|route| {
        let results: Vec<CellResult> = cells
            .iter()
            .filter(|e| e.route == route)
            .map(|e| e.result.clone())
            .collect();
        judge_route(route, &results)
    });
    let routes = [m?, v?, c?];
    let all = all_routes(&routes)?;

    let any_cell_ng = cells.iter().any(|e| e.result.label == RateLabel::Ng);
    let (success, report) = if all == AllRoutes::Hits {
        (Success::Ng, ReportKind::AllRoutesShortfall)
    } else if any_cell_ng || false_positive.label == RateLabel::Ng {
        let report = if all == AllRoutes::DoesNotHit {
            ReportKind::PartialShortfall
        } else {
            ReportKind::ReadingUndetermined
        };
        (Success::Ng, report)
    } else if !cells.is_empty()
        && cells.iter().all(|e| e.result.label == RateLabel::Ok)
        && false_positive.label == RateLabel::Ok
        && Route::ALL
            .iter()
            .all(|r| cells.iter().any(|e| e.route == *r))
    {
        (Success::Ok, ReportKind::None)
    } else {
        (Success::Unresolved, ReportKind::None)
    };
    Ok(Aggregate {
        success,
        report,
        all_routes: all,
        routes,
        cells,
        false_positive,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classify::MutantClass;
    use crate::false_positive::judge_false_positive;
    use crate::harmless::HarmlessClass;
    use crate::rate::{REASON_FEWER_THAN_MIN, judge_cell};

    fn cr(d: u64, m: u64, u: u64, label: RateLabel) -> CellResult {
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

    fn ent(route: Route, class: &str, r: CellResult) -> CellEntry {
        CellEntry {
            route,
            class: class.to_string(),
            result: r,
        }
    }

    fn ok_cell() -> CellResult {
        cr(10, 0, 0, RateLabel::Ok)
    }

    fn ng_cell() -> CellResult {
        cr(0, 10, 0, RateLabel::Ng)
    }

    fn fp(f: usize, n: usize, u: usize) -> FalsePositiveResult {
        let mut v = vec![HarmlessClass::FalsePositive; f];
        v.extend(vec![HarmlessClass::Negative; n]);
        v.extend(vec![HarmlessClass::Indeterminate; u]);
        judge_false_positive(&v).unwrap()
    }

    fn fp_ok() -> FalsePositiveResult {
        let r = fp(0, 20, 0);
        assert_eq!(r.label, RateLabel::Ok);
        r
    }

    fn all_routes_cells(r: CellResult) -> Vec<CellEntry> {
        Route::ALL
            .iter()
            .map(|&x| ent(x, "c1", r.clone()))
            .collect()
    }

    #[test]
    fn all_routes_ng() {
        let a = aggregate(all_routes_cells(ng_cell()), fp_ok()).unwrap();
        assert_eq!(a.success, Success::Ng);
        assert_eq!(a.report, ReportKind::AllRoutesShortfall);
        assert_eq!(a.all_routes, AllRoutes::Hits);
    }

    #[test]
    fn all_routes_ng_without_ng_cell() {
        let classes = vec![MutantClass::Missed; 5];
        let small = judge_cell(&classes, true).unwrap();
        assert_eq!(
            small.label,
            RateLabel::Indeterminate {
                reason: REASON_FEWER_THAN_MIN
            }
        );
        let a = aggregate(all_routes_cells(small), fp_ok()).unwrap();
        assert_eq!(a.all_routes, AllRoutes::Hits);
        assert_eq!(a.success, Success::Ng);
        assert_eq!(a.report, ReportKind::AllRoutesShortfall);
    }

    #[test]
    fn ng_cell_with_ok_route_is_partial() {
        let mut cells = all_routes_cells(ok_cell());
        cells.push(ent(Route::Metal, "c2", ng_cell()));
        let a = aggregate(cells, fp_ok()).unwrap();
        assert_eq!(a.all_routes, AllRoutes::DoesNotHit);
        assert_eq!(a.success, Success::Ng);
        assert_eq!(a.report, ReportKind::PartialShortfall);
    }

    #[test]
    fn ng_false_positive_is_partial() {
        let bad = fp(20, 0, 0);
        assert_eq!(bad.label, RateLabel::Ng);
        let a = aggregate(all_routes_cells(ok_cell()), bad).unwrap();
        assert_eq!(a.success, Success::Ng);
        assert_eq!(a.report, ReportKind::PartialShortfall);
    }

    #[test]
    fn ng_cell_with_undetermined_reading() {
        let cells = vec![
            ent(Route::Metal, "c1", ng_cell()),
            ent(Route::Vulkan, "c1", ng_cell()),
        ];
        let a = aggregate(cells, fp_ok()).unwrap();
        assert_eq!(a.all_routes, AllRoutes::Indeterminate);
        assert_eq!(a.success, Success::Ng);
        assert_eq!(a.report, ReportKind::ReadingUndetermined);
    }

    #[test]
    fn all_ok_is_ok() {
        let a = aggregate(all_routes_cells(ok_cell()), fp_ok()).unwrap();
        assert_eq!(a.success, Success::Ok);
        assert_eq!(a.report, ReportKind::None);
    }

    #[test]
    fn unresolved_cases() {
        let undetermined = fp(0, 0, 0);
        let a = aggregate(all_routes_cells(ok_cell()), undetermined).unwrap();
        assert_eq!(a.success, Success::Unresolved);
        assert_eq!(a.report, ReportKind::None);

        let mut cells = all_routes_cells(ok_cell());
        cells.retain(|e| e.route != Route::Cuda);
        let a = aggregate(cells, fp_ok()).unwrap();
        assert_eq!(a.success, Success::Unresolved);

        let a = aggregate(Vec::new(), fp_ok()).unwrap();
        assert_eq!(a.success, Success::Unresolved);
        assert_eq!(a.report, ReportKind::None);
    }

    #[test]
    fn indeterminate_cell_is_unresolved() {
        let mut cells = all_routes_cells(ok_cell());
        let label = RateLabel::Indeterminate {
            reason: REASON_FEWER_THAN_MIN,
        };
        cells.push(ent(Route::Metal, "c2", cr(5, 0, 0, label)));
        let a = aggregate(cells, fp_ok()).unwrap();
        assert_eq!(a.success, Success::Unresolved);
        assert_eq!(a.cells[1].result.label, label);
    }

    #[test]
    fn duplicate_cell_is_err() {
        let cells = vec![
            ent(Route::Metal, "c1", ok_cell()),
            ent(Route::Metal, "c1", ok_cell()),
        ];
        assert_eq!(aggregate(cells, fp_ok()), Err(DetectError::DuplicateCell));
        let cells = vec![
            ent(Route::Metal, "c1", ok_cell()),
            ent(Route::Vulkan, "c1", ok_cell()),
            ent(Route::Metal, "c2", ok_cell()),
        ];
        assert!(aggregate(cells, fp_ok()).is_ok());
    }

    #[test]
    fn input_order_does_not_matter() {
        let a = vec![
            ent(Route::Cuda, "c1", ok_cell()),
            ent(Route::Metal, "c2", ok_cell()),
            ent(Route::Metal, "c1", ng_cell()),
            ent(Route::Vulkan, "c1", ok_cell()),
        ];
        let mut b = a.clone();
        b.reverse();
        let ra = aggregate(a, fp_ok()).unwrap();
        let rb = aggregate(b, fp_ok()).unwrap();
        assert_eq!(ra, rb);
        let keys: Vec<(Route, &str)> = ra
            .cells
            .iter()
            .map(|e| (e.route, e.class.as_str()))
            .collect();
        assert_eq!(
            keys,
            vec![
                (Route::Metal, "c1"),
                (Route::Metal, "c2"),
                (Route::Vulkan, "c1"),
                (Route::Cuda, "c1")
            ]
        );
    }

    #[test]
    fn overflow_is_err() {
        let cells = vec![
            ent(Route::Metal, "c1", cr(u64::MAX, 0, 0, RateLabel::Ok)),
            ent(Route::Metal, "c2", cr(1, 0, 0, RateLabel::Ok)),
        ];
        assert_eq!(aggregate(cells, fp_ok()), Err(DetectError::Overflow));
    }

    #[test]
    fn duplicate_cell_display_is_not_empty() {
        assert!(!DetectError::DuplicateCell.to_string().is_empty());
    }
}
