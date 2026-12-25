//! 計画の順・書式・必須の引数の試験（TASK-1065 のポインタ）。device には触れない。

mod common;

use std::ffi::OsStr;
use std::path::Path;
use std::process::{Command, Output};

use common::work_dir;
use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::parity::gemm_inputs::GemmGateRow;
use fandhe_silicon_core::parity::gemm_perf::PerfCounts;
use measure_gemm_perf::error::ToolError;
use measure_gemm_perf::plan::{
    ARMS, Plan, PlanKind, PlanSpec, PlannedProcess, build_plan, laps, process_order,
};

fn spec(kind: PlanKind, rows: &[GemmGateRow]) -> PlanSpec {
    PlanSpec {
        kind,
        counts: PerfCounts::new(1, 2, 3).unwrap(),
        min_taken_runs: 4,
        thermal_wait_secs: 0,
        limits: rows.iter().map(|&r| (r, 7)).collect(),
        rows: rows.to_vec(),
    }
}

fn is_plan_error<T>(result: Result<T, ToolError>) -> bool {
    matches!(result, Err(ToolError::Plan(_)))
}

fn hex(bytes: &[u8]) -> String {
    sha256_bytes(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
fn perf_order_is_the_arms_then_reversed_for_every_lap() {
    let row = GemmGateRow::Sq512;
    let order = process_order(PlanKind::Perf, &[row]).unwrap();
    let lap: Vec<_> = ARMS.iter().chain(ARMS.iter().rev()).copied().collect();
    assert_eq!(order.len(), lap.len() * laps().unwrap() as usize);
    for (i, p) in order.iter().enumerate() {
        assert_eq!(p.index as usize, i);
        assert_eq!(p.lap as usize, i / lap.len() + 1);
        assert_eq!(p.cell.arm(), lap[i % lap.len()]);
        assert_eq!(p.cell.row(), row);
        assert!(p.cell.is_supplementary());
    }
    assert_eq!(process_order(PlanKind::Remeasure, &[row]).unwrap(), order);
}

#[test]
fn perf_plan_has_one_hundred_twenty_processes() {
    let plan = build_plan(spec(PlanKind::Perf, &GemmGateRow::ALL)).unwrap();
    assert_eq!(plan.processes().len(), 120);
}

#[test]
fn every_arm_has_six_runs_per_row() {
    let order = process_order(PlanKind::Perf, &GemmGateRow::ALL).unwrap();
    for row in GemmGateRow::ALL {
        for arm in ARMS {
            let runs: Vec<u32> = order
                .iter()
                .filter(|p| p.row == row && p.cell.arm() == arm)
                .map(|p| p.arm_run)
                .collect();
            assert_eq!(runs, [1, 2, 3, 4, 5, 6]);
        }
    }
}

#[test]
fn rows_follow_the_population_order_regardless_of_input_order() {
    let mut reversed = GemmGateRow::ALL;
    reversed.reverse();
    let plan = build_plan(spec(PlanKind::Perf, &reversed)).unwrap();
    assert_eq!(plan.rows(), GemmGateRow::ALL);
    let limit_rows: Vec<_> = plan.limits().iter().map(|l| l.0).collect();
    assert_eq!(limit_rows, GemmGateRow::ALL);
    let mut seen: Vec<_> = plan.processes().iter().map(|p| p.row).collect();
    seen.dedup();
    assert_eq!(seen, GemmGateRow::ALL);
}

#[test]
fn rehearsal_runs_every_cell_once() {
    let order = process_order(PlanKind::Rehearsal, &GemmGateRow::ALL).unwrap();
    assert_eq!(order.len(), ARMS.len() * GemmGateRow::ALL.len());
    let mut ids: Vec<String> = order.iter().map(|p| p.cell.id()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), order.len());
    assert!(
        order
            .iter()
            .all(|p: &PlannedProcess| p.lap == 1 && p.arm_run == 1)
    );
}

#[test]
fn plan_json_is_deterministic_and_round_trips() {
    let plan = build_plan(spec(PlanKind::Perf, &GemmGateRow::ALL)).unwrap();
    let json = plan.to_json();
    let again = build_plan(spec(PlanKind::Perf, &GemmGateRow::ALL)).unwrap();
    assert_eq!(again.to_json(), json);
    assert!(!json.contains(['\n', ' ']));
    assert!(json.starts_with(
        r#"{"schema":"gemm-perf-plan/1","kind":"perf","counts":{"cold":1,"warmup":2,"measured":3},"min_taken_runs":4,"thermal_wait_secs":0,"limits":[{"row":"sq512","secs":7},"#
    ));
    assert_eq!(Plan::parse(json.as_bytes()).unwrap(), plan);
    assert_eq!(Plan::parse(format!("{json}\n").as_bytes()).unwrap(), plan);
    assert_eq!(plan.sha256_hex(), hex(json.as_bytes()));
}

#[test]
fn edited_plan_is_rejected() {
    let plan = build_plan(spec(PlanKind::Perf, &[GemmGateRow::Sq512])).unwrap();
    let json = plan.to_json();
    let edits = [
        // 先頭の 2 プロセスのセルを入れ替える。
        json.replacen("g1-sq512-f16acc", "swap", 1)
            .replacen("g2-sq512-f16acc", "g1-sq512-f16acc", 1)
            .replacen("swap", "g2-sq512-f16acc", 1),
        json.replacen(r#""measured":3"#, r#""measured":0"#, 1),
        json.replacen(r#""kind":"perf""#, r#""kind":"rehearsal""#, 1),
        json.replacen('{', r#"{"extra":1,"#, 1),
        json.replacen(':', ": ", 1),
        format!("{json}\n\n"),
    ];
    for edited in edits {
        assert_ne!(edited, json);
        assert!(is_plan_error(Plan::parse(edited.as_bytes())), "{edited}");
    }
}

#[test]
fn missing_or_extra_limit_is_rejected() {
    let rows = [GemmGateRow::Sq512, GemmGateRow::Sq2048];
    let with = |limits: Vec<(GemmGateRow, u64)>| {
        build_plan(PlanSpec {
            limits,
            ..spec(PlanKind::Perf, &rows)
        })
    };
    let [a, b] = rows;
    assert!(with(vec![(b, 7), (a, 7)]).is_ok());
    assert!(is_plan_error(with(vec![(a, 7)])));
    assert!(is_plan_error(with(vec![
        (a, 7),
        (b, 7),
        (GemmGateRow::Sq4096, 7)
    ])));
    assert!(is_plan_error(with(vec![(a, 7), (a, 7)])));
    assert!(is_plan_error(with(vec![(a, 7), (b, 0)])));
    for min_taken_runs in [0, 7] {
        assert!(is_plan_error(build_plan(PlanSpec {
            min_taken_runs,
            ..spec(PlanKind::Perf, &rows)
        })));
    }
}

#[test]
fn duplicate_rows_are_rejected() {
    let twice = [GemmGateRow::Sq512, GemmGateRow::Sq512];
    assert!(is_plan_error(process_order(PlanKind::Perf, &twice)));
    assert!(is_plan_error(process_order(PlanKind::Perf, &[])));
    assert!(is_plan_error(build_plan(spec(PlanKind::Perf, &twice))));
}

/// 全部の必須の引数（名と値の組）。
const ARGUMENTS: [[&str; 2]; 8] = [
    ["--kind", "perf"],
    ["--cold", "1"],
    ["--warmup", "0"],
    ["--measured", "3"],
    ["--min-taken-runs", "4"],
    ["--thermal-wait-secs", "0"],
    ["--limit-secs", "sq512=7"],
    ["--rows", "sq512"],
];

fn run_plan(arguments: &[[&str; 2]], out: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gemm-perf"))
        .arg("plan")
        .args(arguments.iter().flatten())
        .arg("--out")
        .arg(out)
        .output()
        .unwrap()
}

#[test]
fn counts_have_no_default() {
    let dir = work_dir("no-default");
    let complete = dir.join("complete.json");
    let output = run_plan(&ARGUMENTS, &complete);
    assert_eq!(output.status.code(), Some(0));
    let written = std::fs::read(&complete).unwrap();
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("plan_sha256={} processes=24\n", hex(&written))
    );
    for skipped in 0..ARGUMENTS.len() {
        let mut arguments = ARGUMENTS.to_vec();
        let removed = arguments.remove(skipped)[0];
        let out = dir.join(format!("without-{skipped}.json"));
        let output = run_plan(&arguments, &out);
        assert_eq!(output.status.code(), Some(2), "{removed}");
        assert!(!out.exists(), "{removed}");
    }
    for bad in ["+3", "03", "", "3 ", "99999999999999999999"] {
        let mut arguments = ARGUMENTS;
        arguments[3][1] = bad;
        let out = dir.join("bad.json");
        assert_eq!(run_plan(&arguments, &out).status.code(), Some(2), "{bad}");
        assert!(!out.exists());
    }
}

#[test]
fn existing_plan_is_not_overwritten() {
    let out = work_dir("existing-plan").join("plan.json");
    std::fs::write(&out, "kept").unwrap();
    let output = run_plan(&ARGUMENTS, &out);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "kept");
}

/// 副命令と引数をそのまま渡して bin を起動する。
fn run_raw(arguments: &[&OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gemm-perf"))
        .args(arguments)
        .output()
        .unwrap()
}

#[test]
fn bin_failure_prints_one_fixed_line_without_values_or_paths() {
    let dir = work_dir("stderr");
    let out = dir.join("zzq9-plan.json");
    let check = |output: Output, code: i32, expected: &str| {
        assert_eq!(output.status.code(), Some(code), "{expected}");
        assert!(output.stdout.is_empty(), "{expected}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(stderr, format!("error: {expected}\n"));
        assert_eq!(stderr.lines().count(), 1);
        assert!(!stderr.contains("zzq9"), "{stderr}");
        assert!(!stderr.contains(dir.to_str().unwrap()), "{stderr}");
    };

    // 全部そろった引数から 1 か所だけを変える。
    let changed = |name: &str, value: &'static str| {
        let mut arguments = ARGUMENTS;
        arguments.iter_mut().find(|a| a[0] == name).unwrap()[1] = value;
        run_plan(&arguments, &out)
    };
    let added = |extra: [&'static str; 2]| {
        let mut arguments = ARGUMENTS.to_vec();
        arguments.push(extra);
        run_plan(&arguments, &out)
    };
    check(added(["--zzq9", "1"]), 2, "usage: unknown argument");
    check(added(["--cold", "1"]), 2, "usage: duplicate argument");
    check(changed("--kind", "zzq9"), 2, "usage: unknown plan kind");
    check(
        changed("--limit-secs", "zzq9"),
        2,
        "usage: a limit must be <row>=<secs>",
    );

    // 引数の値の誤りも終了コード 2。
    for min_taken_runs in ["0", "7"] {
        check(
            changed("--min-taken-runs", min_taken_runs),
            2,
            "usage: min taken runs is out of range",
        );
    }
    let limits = "usage: limits do not match the rows";
    check(changed("--limit-secs", "sq512=0"), 2, limits);
    check(changed("--limit-secs", "sq2048=7"), 2, limits);
    check(changed("--rows", "sq512,sq2048"), 2, limits);
    check(added(["--limit-secs", "sq512=7"]), 2, limits);
    check(
        changed("--rows", "sq512,sq512"),
        2,
        "usage: rows must be non-empty and unique",
    );

    let mut raw: Vec<&OsStr> = vec!["plan".as_ref()];
    raw.extend(ARGUMENTS.iter().flatten().map(OsStr::new));
    raw.push("--out".as_ref());
    check(run_raw(&raw), 2, "usage: missing value");
    check(
        run_raw(&["zzq9".as_ref()]),
        2,
        "usage: expected plan, reference, run, estimate, record or judge",
    );
    assert!(!out.exists());

    std::fs::write(&out, "kept").unwrap();
    check(
        run_plan(&ARGUMENTS, &out),
        1,
        "io: cannot create the plan file",
    );
}
