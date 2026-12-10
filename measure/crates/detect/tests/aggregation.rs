//! 分類から成功基準・報告の種類・1 行の JSON までの連鎖を、公開のパスだけで確かめる試験（TASK-1083）。
//!
//! 値は合成のものだけ。

use measure_detect::aggregate::{Aggregate, CellEntry, ReportKind, Success, aggregate};
use measure_detect::classify::{Means, MutantInput, Pair, PairResult, classify};
use measure_detect::false_positive::{FalsePositiveResult, judge_false_positive};
use measure_detect::harmless::{HarmlessInput, classify_harmless};
use measure_detect::rate::{Fraction, RateLabel, judge_cell};
use measure_detect::report::render_json;
use measure_detect::route::{AllRoutes, Route};

fn pair() -> Pair {
    Pair {
        means: Means::D1,
        group: "g1".to_string(),
    }
}

/// 変異体 `detected` 件が検出、`missed` 件が見逃しのセルを分類から作る。
fn cell(route: Route, class: &str, detected: usize, missed: usize) -> CellEntry {
    let mut classes = Vec::new();
    let mk = |r: PairResult| MutantInput::Ran {
        counted: vec![pair()],
        results: vec![(pair(), r)],
    };
    for _ in 0..detected {
        classes.push(classify(&mk(PairResult::Positive)).unwrap());
    }
    for _ in 0..missed {
        classes.push(classify(&mk(PairResult::Negative)).unwrap());
    }
    CellEntry {
        route,
        class: class.to_string(),
        result: judge_cell(&classes, true).unwrap(),
    }
}

/// 無害な変異体を誤検出・陰性・判定不能の件数から作って偽陽性率を出す。
fn fp(f: usize, n: usize, u: usize) -> FalsePositiveResult {
    let mk = |r: PairResult| HarmlessInput::Ran {
        counted: vec![pair()],
        results: vec![(pair(), r)],
    };
    let mut classes = Vec::new();
    for (count, r) in [
        (f, PairResult::Positive),
        (n, PairResult::Negative),
        (u, PairResult::NotCompleted),
    ] {
        for _ in 0..count {
            classes.push(classify_harmless(&mk(r)).unwrap());
        }
    }
    judge_false_positive(&classes).unwrap()
}

fn run(cells: Vec<CellEntry>, fp: FalsePositiveResult) -> (Aggregate, String) {
    let a = aggregate(cells, fp).unwrap();
    let j = render_json(&a);
    (a, j)
}

fn check(
    a: &Aggregate,
    j: &str,
    s: (Success, &str),
    r: (ReportKind, &str),
    all: (AllRoutes, &str),
) {
    assert_eq!(a.success, s.0);
    assert_eq!(a.report, r.0);
    assert_eq!(a.all_routes, all.0);
    assert!(j.contains(&format!("\"success\":\"{}\"", s.1)));
    assert!(j.contains(&format!("\"report\":\"{}\"", r.1)));
    assert!(j.contains(&format!("\"all_routes\":\"{}\"", all.1)));
    assert!(!j.contains('\n'));
}

const HITS: (AllRoutes, &str) = (AllRoutes::Hits, "hits");
const NOT_HIT: (AllRoutes, &str) = (AllRoutes::DoesNotHit, "does-not-hit");

fn three(detected: usize, missed: usize) -> Vec<CellEntry> {
    Route::ALL
        .iter()
        .map(|r| cell(*r, "c1", detected, missed))
        .collect()
}

#[test]
fn chain_all_routes_shortfall() {
    let (a, j) = run(three(0, 10), fp(0, 20, 0));
    check(
        &a,
        &j,
        (Success::Ng, "ng"),
        (ReportKind::AllRoutesShortfall, "all-routes-shortfall"),
        HITS,
    );
}

#[test]
fn chain_partial_shortfall_by_cell() {
    let mut cells = three(10, 0);
    cells.push(cell(Route::Metal, "c2", 0, 10));
    let (a, j) = run(cells, fp(0, 20, 0));
    check(
        &a,
        &j,
        (Success::Ng, "ng"),
        (ReportKind::PartialShortfall, "partial-shortfall"),
        NOT_HIT,
    );
}

#[test]
fn chain_partial_shortfall_by_false_positive() {
    let (a, j) = run(three(10, 0), fp(2, 18, 0));
    check(
        &a,
        &j,
        (Success::Ng, "ng"),
        (ReportKind::PartialShortfall, "partial-shortfall"),
        NOT_HIT,
    );
}

#[test]
fn chain_reading_undetermined() {
    let cells = vec![
        cell(Route::Metal, "c1", 0, 10),
        cell(Route::Vulkan, "c1", 0, 10),
    ];
    let (a, j) = run(cells, fp(0, 20, 0));
    check(
        &a,
        &j,
        (Success::Ng, "ng"),
        (ReportKind::ReadingUndetermined, "reading-undetermined"),
        (AllRoutes::Indeterminate, "indeterminate"),
    );
}

#[test]
fn chain_ok() {
    let (a, j) = run(three(10, 0), fp(0, 20, 0));
    check(
        &a,
        &j,
        (Success::Ok, "ok"),
        (ReportKind::None, "none"),
        NOT_HIT,
    );
}

#[test]
fn chain_unresolved() {
    let (a, j) = run(three(10, 0), fp(0, 18, 2));
    check(
        &a,
        &j,
        (Success::Unresolved, "unresolved"),
        (ReportKind::None, "none"),
        NOT_HIT,
    );
}

fn one_twentieth() -> Fraction {
    Fraction {
        numerator: 1,
        denominator: 20,
    }
}

#[test]
fn false_positive_exactly_threshold_is_ok() {
    let r = fp(1, 19, 0);
    assert_eq!(r.label, RateLabel::Ok);
    let b = r.bounds.unwrap();
    assert_eq!((b.lower, b.upper), (one_twentieth(), one_twentieth()));
}

#[test]
fn false_positive_just_above_threshold_is_ng() {
    assert_eq!(fp(1, 18, 0).label, RateLabel::Ng);
}

#[test]
fn false_positive_just_below_threshold_is_ok() {
    assert_eq!(fp(1, 20, 0).label, RateLabel::Ok);
}
