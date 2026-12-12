//! 一覧表・台帳・期待との照らしを公開のパスだけで確かめる試験（TASK-1084）。
//!
//! 値は合成のものだけ。

use measure_detect::means_table::{
    CellState, Column, Expectation, Ledger, MeansTable, StateKind, TableRoute, check_expectations,
};

fn col(name: &str) -> Column {
    Column::ALL
        .into_iter()
        .find(|c| c.as_str() == name)
        .unwrap()
}

fn not_run(reason: &str, mutants: u64) -> CellState {
    CellState::NotRun {
        reason: reason.to_owned(),
        mutants,
    }
}

#[test]
fn not_applicable_pair_is_not_in_applied_columns() {
    // MAINT-13
    let mut t = MeansTable::new("m-a").unwrap();
    t.set(TableRoute::Vulkan, col("d3"), CellState::NotApplicable)
        .unwrap();
    t.set(
        TableRoute::Vulkan,
        col("d1"),
        CellState::Applied { mutants: 2 },
    )
    .unwrap();
    let json = t.render_json();
    assert!(json.contains(
        "{\"route\":\"vulkan\",\"column\":\"d3\",\"state\":\"not-applicable\",\"mutants\":null,\"reason\":null}"
    ));
    assert_eq!(t.applied_columns(TableRoute::Vulkan), vec![col("d1")]);
}

#[test]
fn not_run_pair_shows_reason_and_count() {
    // MAINT-17
    let mut t = MeansTable::new("m-a").unwrap();
    t.set(TableRoute::Cuda, col("d6"), not_run("r-x", 3))
        .unwrap();
    let json = t.render_json();
    assert!(json.contains(
        "{\"route\":\"cuda\",\"column\":\"d6\",\"state\":\"not-run\",\"mutants\":3,\"reason\":\"r-x\"}"
    ));
}

#[test]
fn not_applied_and_applied_differ_in_ledger_and_json() {
    // MAINT-34
    let a = MeansTable::new("m-a").unwrap();
    let mut b = MeansTable::new("m-b").unwrap();
    b.set(
        TableRoute::Metal,
        col("d2"),
        CellState::Applied { mutants: 7 },
    )
    .unwrap();
    let mut l = Ledger::new();
    l.push(a.clone()).unwrap();
    assert!(l.applied_columns(TableRoute::Metal).is_empty());
    l.push(b).unwrap();
    assert_eq!(l.applied_columns(TableRoute::Metal), vec![col("d2")]);
    assert!(a.render_json().contains(
        "{\"route\":\"metal\",\"column\":\"d2\",\"state\":\"not-applied\",\"mutants\":null,\"reason\":null}"
    ));
    assert!(l.render_json().contains(
        "{\"route\":\"metal\",\"column\":\"d2\",\"state\":\"applied\",\"mutants\":7,\"reason\":null}"
    ));
}

#[test]
fn ledger_reads_applied_columns_per_route() {
    let mut a = MeansTable::new("m-a").unwrap();
    a.set(
        TableRoute::Interop,
        col("d1"),
        CellState::Applied { mutants: 2 },
    )
    .unwrap();
    let mut b = MeansTable::new("m-b").unwrap();
    b.set(
        TableRoute::Interop,
        col("reach"),
        CellState::Applied { mutants: 3 },
    )
    .unwrap();
    b.set(
        TableRoute::Cuda,
        col("d1"),
        CellState::Applied { mutants: 3 },
    )
    .unwrap();
    let mut l = Ledger::new();
    l.push(a).unwrap();
    l.push(b).unwrap();
    assert_eq!(
        l.applied_columns(TableRoute::Interop),
        vec![col("d1"), col("reach")]
    );
    assert_eq!(l.applied_columns(TableRoute::Cuda), vec![col("d1")]);
    assert!(l.applied_columns(TableRoute::Metal).is_empty());
}

#[test]
fn expectations_match_and_mismatch() {
    let mut t = MeansTable::new("m-a").unwrap();
    t.set(
        TableRoute::Metal,
        col("d1"),
        CellState::Applied { mutants: 2 },
    )
    .unwrap();
    t.set(TableRoute::Cuda, col("d2"), not_run("r-x", 2))
        .unwrap();
    let good = [
        Expectation::new(TableRoute::Metal, col("d1"), StateKind::Applied, None).unwrap(),
        Expectation::new(TableRoute::Cuda, col("d2"), StateKind::NotRun, Some("r-x")).unwrap(),
    ];
    assert_eq!(check_expectations(&t, &good), Ok(vec![]));
    let bad = [
        Expectation::new(TableRoute::Metal, col("d1"), StateKind::NotApplied, None).unwrap(),
        Expectation::new(TableRoute::Cuda, col("d2"), StateKind::NotRun, Some("r-y")).unwrap(),
    ];
    let got = check_expectations(&t, &bad).unwrap();
    assert_eq!(got.len(), 2);
    assert!(!got[0].reason_differs);
    assert!(got[1].reason_differs);
}
