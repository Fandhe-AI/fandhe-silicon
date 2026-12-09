//! コマンド `detect-aggregate` を実際に起動して、出力の 1 行・終了コード・標準エラーを確かめる試験（TASK-1083）。
//!
//! 値は合成のものだけ。ファイル・環境変数は触らない。

use std::process::{Command, Output};

use measure_detect::aggregate::{CellEntry, aggregate};
use measure_detect::false_positive::judge_false_positive_counts;
use measure_detect::rate::judge_cell_counts;
use measure_detect::rate::{REASON_EMPTY_DENOMINATOR, REASON_FEWER_THAN_MIN, REASON_NOT_CONNECTED};
use measure_detect::report::render_json;
use measure_detect::route::Route;

fn cmd(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_detect-aggregate"))
        .args(args)
        .output()
        .expect("spawn detect-aggregate")
}

fn ok_line(args: &[&str]) -> String {
    let o = cmd(args);
    assert_eq!(o.status.code(), Some(0), "args={args:?}");
    assert!(o.stderr.is_empty());
    let s = String::from_utf8(o.stdout).unwrap();
    assert!(s.ends_with('\n'));
    assert_eq!(s.matches('\n').count(), 1);
    s
}

fn has(s: &str, success: &str, report: &str, all: &str) {
    assert!(s.contains(&format!("\"success\":\"{success}\"")), "{s}");
    assert!(s.contains(&format!("\"report\":\"{report}\"")), "{s}");
    assert!(s.contains(&format!("\"all_routes\":\"{all}\"")), "{s}");
}

const THREE_OK: [&str; 6] = [
    "--cell",
    "metal:c1:10,0,0",
    "--cell",
    "vulkan:c1:10,0,0",
    "--cell",
    "cuda:c1:10,0,0",
];

fn with(base: &[&'static str], extra: &[&'static str]) -> Vec<&'static str> {
    base.iter().chain(extra).copied().collect()
}

#[test]
fn ok_full_line() {
    let s = ok_line(&with(&THREE_OK, &["--fp", "0,20,0"]));
    has(&s, "ok", "none", "does-not-hit");
    let cells = ["metal", "vulkan", "cuda"].map(|r| CellEntry {
        route: match r {
            "metal" => Route::Metal,
            "vulkan" => Route::Vulkan,
            _ => Route::Cuda,
        },
        class: "c1".to_string(),
        result: judge_cell_counts(10, 0, 0, true).unwrap(),
    });
    let fp = judge_false_positive_counts(0, 20, 0).unwrap();
    let want = render_json(&aggregate(cells.to_vec(), fp).unwrap());
    assert_eq!(s, format!("{want}\n"));
}

#[test]
fn all_routes_shortfall() {
    let s = ok_line(&[
        "--cell",
        "metal:c1:0,10,0",
        "--cell",
        "vulkan:c1:0,10,0",
        "--cell",
        "cuda:c1:0,10,0",
        "--fp",
        "0,20,0",
    ]);
    has(&s, "ng", "all-routes-shortfall", "hits");
}

#[test]
fn partial_shortfall() {
    let s = ok_line(&with(
        &THREE_OK,
        &["--cell", "metal:c2:0,10,0", "--fp", "0,20,0"],
    ));
    has(&s, "ng", "partial-shortfall", "does-not-hit");
}

#[test]
fn reading_undetermined() {
    let s = ok_line(&[
        "--cell",
        "metal:c1:0,10,0",
        "--cell",
        "vulkan:c1:0,10,0",
        "--fp",
        "0,20,0",
    ]);
    has(&s, "ng", "reading-undetermined", "indeterminate");
}

#[test]
fn unresolved_by_false_positive() {
    let s = ok_line(&with(&THREE_OK, &["--fp", "0,18,2"]));
    has(&s, "unresolved", "none", "does-not-hit");
}

#[test]
fn disconnected_cell_is_indeterminate() {
    let s = ok_line(&with(
        &THREE_OK,
        &["--cell-disconnected", "vulkan:c2", "--fp", "0,20,0"],
    ));
    assert!(s.contains("\"class\":\"c2\""));
    assert!(s.contains(&format!("\"reason\":\"{REASON_NOT_CONNECTED}\"")));
    has(&s, "unresolved", "none", "does-not-hit");
}

#[test]
fn zero_inputs_exit_zero() {
    let s = ok_line(&["--fp", "0,0,0"]);
    assert!(s.contains("\"lower\":null,\"upper\":null"));
    assert!(s.contains(&format!("\"reason\":\"{REASON_EMPTY_DENOMINATOR}\"")));
    has(&s, "unresolved", "none", "indeterminate");
    let s = ok_line(&["--cell", "metal:c1:0,0,0", "--fp", "0,0,0"]);
    assert!(s.contains(&format!("\"reason\":\"{REASON_FEWER_THAN_MIN}\"")));
    has(&s, "unresolved", "none", "indeterminate");
}

#[test]
fn input_violations_exit_one() {
    let max = "18446744073709551615";
    let big_cell = format!("metal:c1:{max},1,0");
    let big_fp = format!("{max},1,0");
    let cases: Vec<Vec<&str>> = vec![
        vec![
            "--cell",
            "metal:c1:10,0,0",
            "--cell",
            "metal:c1:0,10,0",
            "--fp",
            "0,20,0",
        ],
        vec![
            "--cell",
            "metal:c1:10,0,0",
            "--cell-disconnected",
            "metal:c1",
            "--fp",
            "0,20,0",
        ],
        vec!["--cell", &big_cell, "--fp", "0,20,0"],
        vec!["--fp", &big_fp],
    ];
    for args in cases {
        let o = cmd(&args);
        assert_eq!(o.status.code(), Some(1), "args={args:?}");
        assert!(o.stdout.is_empty());
        assert!(!o.stderr.is_empty());
    }
}

#[test]
fn misuse_exits_two() {
    let long = format!("metal:{}:1,2,3", "a".repeat(33));
    let cases: Vec<Vec<&str>> = vec![
        vec![],
        vec!["--fp"],
        vec!["--fp", "0,20"],
        vec!["--fp", "0,20,0,0"],
        vec!["--fp", "0,20,0", "--fp", "0,20,0"],
        vec!["--cell", "metal:c1:1,2,3"],
        vec!["--cell", "gpu:c1:1,2,3", "--fp", "0,20,0"],
        vec!["--cell", "metal::1,2,3", "--fp", "0,20,0"],
        vec!["--cell", &long, "--fp", "0,20,0"],
        vec!["--cell", "metal:c.1:1,2,3", "--fp", "0,20,0"],
        vec!["--cell", "metal:c1:+1,2,3", "--fp", "0,20,0"],
        vec!["--cell", "metal:c1:1.5,2,3", "--fp", "0,20,0"],
        vec!["--cell", "metal:c1:,2,3", "--fp", "0,20,0"],
        vec![
            "--cell",
            "metal:c1:18446744073709551616,2,3",
            "--fp",
            "0,20,0",
        ],
        vec!["--cell-disconnected", "metal:c1:1,2,3", "--fp", "0,20,0"],
        vec!["--bogus"],
        vec!["x"],
        vec!["--help", "--fp", "0,20,0"],
    ];
    for args in cases {
        let o = cmd(&args);
        assert_eq!(o.status.code(), Some(2), "args={args:?}");
        assert!(o.stdout.is_empty(), "args={args:?}");
    }
}

#[test]
fn misuse_wins_over_input_violation() {
    let o = cmd(&[
        "--cell",
        "metal:c1:10,0,0",
        "--cell",
        "metal:c1:0,10,0",
        "--fp",
        "0,20",
    ]);
    assert_eq!(o.status.code(), Some(2));
}

#[test]
fn stderr_does_not_echo_input_values() {
    let cases: Vec<Vec<&str>> = vec![
        vec![
            "--cell",
            "metal:qzx:10,0,0",
            "--cell",
            "metal:qzx:0,10,0",
            "--fp",
            "0,20,0",
        ],
        vec!["--cell", "metal:qzx:98765,x,0", "--fp", "0,20,0"],
        vec!["--fp", "98765,1.5,0"],
        vec!["--zzqq"],
    ];
    for args in cases {
        let o = cmd(&args);
        assert!(!o.stderr.is_empty());
        let e = String::from_utf8_lossy(&o.stderr);
        for w in ["qzx", "98765", "zzqq"] {
            assert!(!e.contains(w), "args={args:?} stderr={e}");
        }
    }
}

#[test]
fn help_exits_zero() {
    for a in ["--help", "-h"] {
        let o = cmd(&[a]);
        assert_eq!(o.status.code(), Some(0));
        assert!(String::from_utf8_lossy(&o.stdout).contains("usage:"));
    }
}

#[cfg(unix)]
#[test]
fn non_unicode_arg_exits_two_without_echo() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    let bad = OsString::from_vec(vec![0xff, 0xfe, 0x80]);
    let runs: Vec<Vec<OsString>> = vec![
        vec![bad.clone()],
        vec!["--fp".into(), bad.clone()],
        vec!["--cell".into(), bad.clone()],
    ];
    for args in runs {
        let o = Command::new(env!("CARGO_BIN_EXE_detect-aggregate"))
            .args(&args)
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(2));
        assert!(o.stdout.is_empty());
        assert!(!o.stderr.windows(3).any(|w| w == [0xff, 0xfe, 0x80]));
        assert!(!String::from_utf8_lossy(&o.stderr).contains("panicked"));
    }
}
