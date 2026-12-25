//! 見本の作業ツリーと変異体で `d1::run_d1`・`run_tree`・`judge` の判定を確かめる試験（MAINT-6）。

#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use measure_detect::classify::PairResult;
use measure_detect::d1::{
    D1Config, D1Run, D1Verdict, NotCompletedReason, PositiveReason, is_rebuild_target, judge,
    run_d1, run_tree, to_pair_result,
};
use measure_detect::supervise::D1Error;

const TEST_BODY: &str = "assert_eq!(super::add(1, 2), 3);";
const PLAIN_OK: &str = "fn main() {}\n";

fn lib(op: char, body: &str) -> String {
    format!(
        "pub fn add(a: u32, b: u32) -> u32 {{\n    a {op} b\n}}\n\n#[cfg(test)]\nmod tests {{\n    #[test]\n    fn adds() {{\n        {body}\n    }}\n}}\n"
    )
}

/// 試験ごとの作業ディレクトリ。作る前に消し、落とすときにも消す。
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let p = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("d1-samples-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn tree(&self, name: &str, lib_rs: &str, plain: &str) -> PathBuf {
        let dir = self.0.join(name);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::create_dir_all(dir.join("tests")).unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"d1-sample\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[[test]]\nname = \"plain\"\npath = \"tests/plain.rs\"\nharness = false\n\n[workspace]\n",
        )
        .unwrap();
        fs::write(dir.join("src/lib.rs"), lib_rs).unwrap();
        fs::write(dir.join("tests/plain.rs"), plain).unwrap();
        let st = Command::new(D1Config::default().cargo)
            .args(["generate-lockfile", "--offline"])
            .current_dir(&dir)
            .env_remove("CARGO_TARGET_DIR")
            .status()
            .unwrap();
        assert!(st.success());
        dir
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn verdict(name: &str, mutant_lib: &str, mutant_plain: &str) -> D1Verdict {
    let d = Dir::new(name);
    let base = d.tree("base", &lib('+', TEST_BODY), PLAIN_OK);
    let m = d.tree("mutant", mutant_lib, mutant_plain);
    run_d1(&base, &m, &D1Config::default()).unwrap()
}

#[test]
fn identical_is_negative() {
    let v = verdict("same", &lib('+', TEST_BODY), PLAIN_OK);
    assert_eq!(v, D1Verdict::Negative);
    assert_eq!(to_pair_result(&v), Some(PairResult::Negative));
    assert!(!is_rebuild_target(&v));
}

#[test]
fn failing_test_is_positive() {
    let v = verdict("fail", &lib('-', TEST_BODY), PLAIN_OK);
    assert_eq!(v, D1Verdict::Positive(PositiveReason::TestFailed));
    assert_eq!(to_pair_result(&v), Some(PairResult::Positive));
}

#[test]
fn abort_is_positive_signal() {
    let v = verdict("abort", &lib('+', "std::process::abort();"), PLAIN_OK);
    assert_eq!(v, D1Verdict::Positive(PositiveReason::Signal));
}

#[test]
fn infinite_loop_is_positive_timed_out() {
    let d = Dir::new("loop");
    let base = d.tree("base", &lib('+', TEST_BODY), PLAIN_OK);
    let body = "loop { std::thread::sleep(std::time::Duration::from_secs(1)); }";
    let m = d.tree("mutant", &lib('+', body), PLAIN_OK);
    let b = match run_tree(&base, &D1Config::default()).unwrap() {
        D1Run::Ran(b) => b,
        D1Run::TypeRejected => panic!("baseline rejected"),
    };
    // 変異体は先にビルドしておき、短い打ち切りが試験の run だけに掛かるようにする。
    let st = Command::new(D1Config::default().cargo)
        .args(["test", "--locked", "--target-dir", "target", "--no-run"])
        .current_dir(&m)
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("CARGO_BUILD_TARGET_DIR")
        .status()
        .unwrap();
    assert!(st.success());
    let cfg = D1Config {
        timeout: Duration::from_secs(2),
        ..D1Config::default()
    };
    let start = Instant::now();
    let run = run_tree(&m, &cfg).unwrap();
    assert!(start.elapsed() < Duration::from_secs(2 + 15));
    assert_eq!(
        judge(&b, &run).unwrap(),
        D1Verdict::Positive(PositiveReason::TimedOut)
    );
}

#[test]
fn type_error_is_rebuild_target() {
    let bad = "pub fn add(a: u32, b: u32) -> u32 {\n    let x: u32 = \"a\";\n    a + b + x\n}\n";
    let v = verdict("type", bad, PLAIN_OK);
    assert_eq!(v, D1Verdict::TypeRejected);
    assert!(is_rebuild_target(&v));
    assert_eq!(to_pair_result(&v), None);
}

#[test]
fn plain_target_exit_is_not_completed() {
    let v = verdict(
        "plain-exit",
        &lib('+', TEST_BODY),
        "fn main() { std::process::exit(3); }\n",
    );
    assert_eq!(
        v,
        D1Verdict::NotCompleted(NotCompletedReason::ExitedWithoutFailure)
    );
    assert_eq!(to_pair_result(&v), Some(PairResult::NotCompleted));
}

#[test]
fn exit_inside_test_is_not_completed_incomplete() {
    let v = verdict("test-exit", &lib('+', "std::process::exit(3);"), PLAIN_OK);
    assert_eq!(v, D1Verdict::NotCompleted(NotCompletedReason::Incomplete));
    assert_eq!(to_pair_result(&v), Some(PairResult::NotCompleted));
}

#[test]
fn failing_baseline_is_error() {
    let d = Dir::new("bad-base");
    let base = d.tree("base", &lib('-', TEST_BODY), PLAIN_OK);
    let m = d.tree("mutant", &lib('+', TEST_BODY), PLAIN_OK);
    assert_eq!(
        run_d1(&base, &m, &D1Config::default()),
        Err(D1Error::BaselineNotCompleted)
    );
}
