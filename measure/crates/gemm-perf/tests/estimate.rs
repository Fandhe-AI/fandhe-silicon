//! 空打ちの結果からの見積もりの試験（TASK-1065 のポインタ）。子と probe は偽のスクリプトで、
//! device には触れない。
#![cfg(unix)]

mod common;
// 用意の一部は `tests/session.rs` だけが使う。
#[allow(dead_code)]
#[path = "common/fixture.rs"]
mod fixture;

use std::fs;
use std::path::PathBuf;

use fandhe_silicon_core::parity::gemm_inputs::GemmGateRow;
use fandhe_silicon_core::parity::gemm_perf::PerfCounts;
use fixture::{ARM_NAMES, Fixture, ROW, cell_id, serial};
use measure_gemm_perf::error::ToolError;
use measure_gemm_perf::plan::{PlanKind, PlanSpec, build_plan};

/// `run_session` が書いた回の、子の時間と投入の時間を手書きの値に置き換える。
///
/// 子の時間は 1,000,000,001 ns、計測の投入の和の最大は 500,000,000 ns。cold と warmup には
/// それより大きい値を置く。
fn fix_times(f: &Fixture) {
    let children: Vec<String> = ARM_NAMES
        .into_iter()
        .enumerate()
        .map(|(index, arm)| {
            format!(
                r#"{{"index":{index},"run_id":"t-{}-r1","started_utc":"2000-01-01T00:00:00Z","ended_utc":"2000-01-01T00:00:01Z","wall_ns":1000000001}}"#,
                cell_id(arm)
            )
        })
        .collect();
    let snapshot = r#"{"utc":null,"power_source":null,"low_power_mode":null,"thermal_warning":null,"loadavg":null}"#;
    fs::write(
        f.perf(&format!("rows/{ROW}.json")),
        format!(
            r#"{{"schema":"gemm-perf-row/1","row":"{ROW}","before":{snapshot},"after":{snapshot},"children":[{}]}}"#,
            children.join(",")
        ),
    )
    .unwrap();
    for arm in ARM_NAMES {
        let path = f.perf(&format!("raw/t-{}-r1.json", cell_id(arm)));
        let line = fs::read_to_string(&path).unwrap();
        let start = line.find("\"submissions\":").unwrap();
        let end = line.find(",\"readback_ns\"").unwrap();
        let submissions = concat!(
            "\"submissions\":[[900000000,0,null],[800000000,0,null],[700000000,0,null],",
            "[10,10,null],[300000000,200000000,null],[400000000,0,null]]",
        );
        fs::write(
            &path,
            format!("{}{submissions}{}", &line[..start], &line[end..]),
        )
        .unwrap();
    }
}

fn target(f: &Fixture, kind: PlanKind, measured: usize, limit_secs: u64) -> PathBuf {
    let row = GemmGateRow::ALL
        .into_iter()
        .find(|r| r.name() == ROW)
        .unwrap();
    let plan = build_plan(PlanSpec {
        kind,
        counts: PerfCounts::new(1, 2, measured).unwrap(),
        min_taken_runs: 5,
        thermal_wait_secs: 0,
        limits: vec![(row, limit_secs)],
        rows: vec![row],
    })
    .unwrap();
    let path = f.dir.join("target.json");
    fs::write(&path, plan.to_json()).unwrap();
    path
}

fn estimate(f: &Fixture, plan: &std::path::Path) -> (Result<(), ToolError>, String) {
    let args = [
        "estimate".into(),
        "--session-dir".into(),
        f.config.session_dir.clone().into_os_string(),
        "--plan".into(),
        plan.as_os_str().to_owned(),
    ];
    let mut out = Vec::new();
    let result = measure_gemm_perf::run(&args, &mut out);
    (result, String::from_utf8(out).unwrap())
}

#[test]
fn estimate_uses_the_largest_measured_sample() {
    let _guard = serial();
    let f = Fixture::new("estimate", PlanKind::Rehearsal);
    f.run().0.unwrap();
    let plan = target(&f, PlanKind::Perf, 20, 60);
    // `run_session` が書いた回をそのまま読める。
    estimate(&f, &plan).0.unwrap();
    fix_times(&f);
    // 子 1 つは 1,000,000,001 + (23 - 6) × 500,000,000 ns。24 個の和を切り上げる。
    let (result, out) = estimate(&f, &plan);
    result.unwrap();
    assert_eq!(out, format!("row={ROW} secs=229\ntotal secs=229\n"));
}

#[test]
fn estimate_over_the_limit_fails() {
    let _guard = serial();
    let f = Fixture::new("over", PlanKind::Rehearsal);
    f.run().0.unwrap();
    fix_times(&f);
    estimate(&f, &target(&f, PlanKind::Perf, 20, 10)).0.unwrap();
    let (result, out) = estimate(&f, &target(&f, PlanKind::Perf, 20, 9));
    assert!(matches!(result, Err(ToolError::Session(_))));
    assert_eq!(
        out,
        format!("row={ROW} secs=229\nover_limit row={ROW}\ntotal secs=229\n")
    );
}

#[test]
fn estimate_rejects_unusable_inputs() {
    let _guard = serial();
    let f = Fixture::new("unusable", PlanKind::Rehearsal);
    f.run().0.unwrap();
    let rejected = |plan: &std::path::Path| {
        let (result, out) = estimate(&f, plan);
        assert!(out.is_empty());
        result.unwrap_err()
    };
    let rehearsal = target(&f, PlanKind::Rehearsal, 20, 60);
    assert!(matches!(rejected(&rehearsal), ToolError::Plan(_)));
    let fewer = target(&f, PlanKind::Perf, 1, 60);
    assert!(matches!(rejected(&fewer), ToolError::Plan(_)));
    let good = target(&f, PlanKind::Perf, 20, 60);
    fs::remove_file(f.perf(&format!("raw/t-{}-r1.json", cell_id("g5")))).unwrap();
    assert!(matches!(rejected(&good), ToolError::Io(_)));
    fs::remove_file(f.perf("finished.json")).unwrap();
    assert!(matches!(rejected(&good), ToolError::Session(_)));
}

#[test]
fn estimate_needs_a_rehearsal_session() {
    let _guard = serial();
    let f = Fixture::new("not-rehearsal", PlanKind::Perf);
    f.run().0.unwrap();
    let (result, out) = estimate(&f, &target(&f, PlanKind::Perf, 20, 60));
    assert!(matches!(result, Err(ToolError::Plan(_))));
    assert!(out.is_empty());
}
