//! コマンド `detect-means-table` を実際に起動して、出力の 1 行・終了コード・標準エラーを確かめる試験（TASK-1084）。
//!
//! 値は合成のものだけ。ファイル・環境変数は触らない。

use std::process::{Command, Output};

use measure_detect::means_table::{CellState, Column, MeansTable, TableRoute};

fn cmd(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_detect-means-table"))
        .args(args)
        .output()
        .expect("spawn detect-means-table")
}

fn code(args: &[&str]) -> Option<i32> {
    cmd(args).status.code()
}

fn col(name: &str) -> Column {
    Column::ALL
        .into_iter()
        .find(|c| c.as_str() == name)
        .unwrap()
}

#[test]
fn four_states_line_matches_library() {
    let o = cmd(&[
        "--id",
        "m-a",
        "--cell",
        "metal:d1:applied:2",
        "--cell",
        "vulkan:d2:not-applicable",
        "--cell",
        "cuda:d6:not-run:r-x:3",
        "--cell",
        "interop:reach:not-applied",
    ]);
    assert_eq!(o.status.code(), Some(0));
    assert!(o.stderr.is_empty());
    let mut t = MeansTable::new("m-a").unwrap();
    t.set(
        TableRoute::Metal,
        col("d1"),
        CellState::Applied { mutants: 2 },
    )
    .unwrap();
    t.set(TableRoute::Vulkan, col("d2"), CellState::NotApplicable)
        .unwrap();
    t.set(
        TableRoute::Cuda,
        col("d6"),
        CellState::NotRun {
            reason: "r-x".to_owned(),
            mutants: 3,
        },
    )
    .unwrap();
    assert_eq!(
        String::from_utf8(o.stdout).unwrap(),
        format!("{}\n", t.render_json())
    );
}

#[test]
fn expectations_that_match_exit_zero() {
    let o = cmd(&[
        "--id",
        "m-a",
        "--cell",
        "cuda:d6:not-run:r-x:3",
        "--expect",
        "cuda:d6:not-run:r-x",
        "--expect",
        "metal:d1:not-applied",
    ]);
    assert_eq!(o.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(o.stdout).unwrap().matches('\n').count(),
        1
    );
}

#[test]
fn mismatch_exits_one_with_pair_line() {
    let o = cmd(&[
        "--id",
        "m-a",
        "--cell",
        "metal:d1:applied:2",
        "--expect",
        "metal:d1:not-applied",
    ]);
    assert_eq!(o.status.code(), Some(1));
    assert!(o.stdout.is_empty());
    assert!(
        String::from_utf8(o.stderr)
            .unwrap()
            .lines()
            .any(|l| l == "mismatch: metal:d1")
    );
}

#[test]
fn duplicates_and_zero_counts_exit_one() {
    for args in [
        vec![
            "--id",
            "m-a",
            "--cell",
            "metal:d1:applied:2",
            "--cell",
            "metal:d1:not-applied",
        ],
        vec![
            "--id",
            "m-a",
            "--expect",
            "metal:d1:applied",
            "--expect",
            "metal:d1:not-applied",
        ],
        vec!["--id", "m-a", "--cell", "metal:d1:applied:0"],
        vec!["--id", "m-a", "--cell", "metal:d1:not-run:r-x:0"],
    ] {
        let o = cmd(&args);
        assert_eq!(o.status.code(), Some(1), "args={args:?}");
        assert!(o.stdout.is_empty());
    }
}

#[test]
fn misuse_exits_two() {
    let cases: Vec<Vec<&str>> = vec![
        vec![],
        vec!["--bogus", "x"],
        vec!["--id"],
        vec!["--id", "m-a", "extra"],
        vec!["--id", "m-a", "--id", "m-b"],
        vec!["--id", "a b"],
        vec!["--id", ""],
        vec!["--id", "m-a", "--cell", "nope:d1:not-applied"],
        vec!["--id", "m-a", "--cell", "metal:d10:not-applied"],
        vec!["--id", "m-a", "--cell", "metal:d1:unknown"],
        vec!["--id", "m-a", "--cell", "metal:d1"],
        vec!["--id", "m-a", "--cell", "metal:d1:applied"],
        vec!["--id", "m-a", "--cell", "metal:d1:not-applied:1"],
        vec!["--id", "m-a", "--cell", "metal:d1:not-run:r-x"],
        vec!["--id", "m-a", "--cell", "metal:d1:applied:+2"],
        vec!["--id", "m-a", "--cell", "metal:d1:applied:"],
        vec!["--id", "m-a", "--cell", "metal:d1:applied:1.5"],
        vec![
            "--id",
            "m-a",
            "--cell",
            "metal:d1:applied:18446744073709551616",
        ],
        vec!["--id", "m-a", "--cell", "metal:d1:not-run:R-x:2"],
        vec!["--id", "m-a", "--expect", "metal:d1:applied:3"],
        vec!["--id", "m-a", "--expect", "metal:d1:applied:r-x"],
        vec!["--id", "m-a", "--expect", "metal:d1:unknown"],
        vec!["--id", "m-a", "--expect", "metal:d1:not-run:R-x"],
        vec!["--id", "m-a", "--expect", "metal:d1"],
    ];
    for args in cases {
        let o = cmd(&args);
        assert_eq!(o.status.code(), Some(2), "args={args:?}");
        assert!(o.stdout.is_empty(), "args={args:?}");
    }
}

#[test]
fn misuse_wins_over_input_violation() {
    assert_eq!(
        code(&[
            "--id",
            "m-a",
            "--cell",
            "metal:d1:applied:0",
            "--cell",
            "metal:d1:unknown",
        ]),
        Some(2)
    );
}

#[test]
fn stderr_does_not_echo_input_values() {
    let runs: Vec<Vec<&str>> = vec![
        vec!["--id", "idsecret", "--cell", "metal:d1:not-run:rsecret:0"],
        vec!["--id", "idsecret", "--cell", "metal:d1:not-run:Rsecret:1"],
        vec![
            "--id",
            "idsecret",
            "--cell",
            "metal:d1:applied:2",
            "--expect",
            "metal:d1:not-run:rsecret",
        ],
        vec![
            "--id",
            "idsecret",
            "--cell",
            "metal:d1:applied:0",
            "--cell",
            "metal:d1:applied:0",
        ],
        vec!["--id", "id secret"],
    ];
    for args in runs {
        let o = cmd(&args);
        let err = String::from_utf8_lossy(&o.stderr).to_string();
        assert!(!err.contains("idsecret"), "{err}");
        assert!(!err.contains("rsecret"), "{err}");
        assert!(!err.contains("Rsecret"), "{err}");
        assert!(!err.contains("id secret"), "{err}");
    }
}

#[test]
fn help_exits_zero() {
    for a in ["--help", "-h"] {
        let o = cmd(&[a]);
        assert_eq!(o.status.code(), Some(0));
        assert!(String::from_utf8(o.stdout).unwrap().starts_with("usage:"));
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
        vec!["--id".into(), bad.clone()],
        vec!["--id".into(), "m-a".into(), "--cell".into(), bad.clone()],
    ];
    for args in runs {
        let o = Command::new(env!("CARGO_BIN_EXE_detect-means-table"))
            .args(&args)
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(2));
        assert!(o.stdout.is_empty());
        assert!(!o.stderr.windows(3).any(|w| w == [0xff, 0xfe, 0x80]));
        assert!(!String::from_utf8_lossy(&o.stderr).contains("panicked"));
    }
}
