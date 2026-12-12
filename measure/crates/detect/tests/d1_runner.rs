//! `d1::run_tree`・`d1::run_d1` を見本の作業ツリーと偽の `cargo` で確かめる試験（TASK-1090）。

#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use measure_detect::d1::{D1Config, D1Run, D1Verdict, is_rebuild_target, judge, run_d1, run_tree};
use measure_detect::supervise::{D1Error, Ended};
use measure_detect::testout::TestStatus;

const LIB_OK: &str = "pub fn add(a: u32, b: u32) -> u32 {\n    a + b\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        assert_eq!(super::add(1, 2), 3);\n    }\n}\n";
const LIB_TYPE_ERROR: &str =
    "pub fn add(a: u32, b: u32) -> u32 {\n    let x: u32 = \"a\";\n    a + b + x\n}\n";

/// 試験ごとの作業ディレクトリ。作る前に消し、落とすときにも消す。
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let p = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("d1-runner-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// 依存の無い見本の package を作る。空の `[workspace]` で上位の workspace に取り込まれない。
fn sample(dir: &Path, lib: &str) {
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"d1-sample\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
    )
    .unwrap();
    fs::write(dir.join("src/lib.rs"), lib).unwrap();
    let st = Command::new(D1Config::default().cargo)
        .args(["generate-lockfile", "--offline"])
        .current_dir(dir)
        .env_remove("CARGO_TARGET_DIR")
        .status()
        .unwrap();
    assert!(st.success());
}

/// `/bin/sh` を `cargo` として使い、`dir/test` のスクリプトに引数を渡す設定。
fn fake_cfg(dir: &Path, script: &str) -> D1Config {
    fs::write(dir.join("test"), script).unwrap();
    D1Config {
        cargo: "/bin/sh".into(),
        ..D1Config::default()
    }
}

const PASSING_OUT: &str = "echo 'running 1 test'; echo 'test t1 ... ok'; echo; echo 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s'; exit 0";

#[test]
fn passing_sample_runs() {
    let d = Dir::new("pass");
    sample(&d.0, LIB_OK);
    let run = run_tree(&d.0, &D1Config::default()).unwrap();
    let D1Run::Ran(r) = run else {
        panic!("expected Ran");
    };
    assert_eq!(r.ended, Ended::Exited(0));
    assert!(r.signals.is_empty());
    assert!(!r.tests.complete.is_empty() && r.tests.complete.iter().all(|c| *c));
    assert!(
        r.tests
            .tests
            .iter()
            .any(|(k, st)| k.block == 0 && k.name.ends_with("adds") && *st == TestStatus::Ok)
    );
    assert!(d.0.join("target").is_dir());
}

#[test]
fn type_error_sample_is_rejected() {
    let d = Dir::new("typeerr");
    sample(&d.0, LIB_TYPE_ERROR);
    assert_eq!(
        run_tree(&d.0, &D1Config::default()),
        Ok(D1Run::TypeRejected)
    );
}

#[test]
fn run_d1_with_real_cargo() {
    let b = Dir::new("d1-base");
    let m = Dir::new("d1-mut");
    sample(&b.0, LIB_OK);
    sample(&m.0, LIB_OK.replace("a + b\n}", "a + b + 1\n}").as_str());
    let v = run_d1(&b.0, &m.0, &D1Config::default()).unwrap();
    assert!(matches!(v, D1Verdict::Positive(_)));
    assert!(!is_rebuild_target(&v));
    let t = Dir::new("d1-type");
    sample(&t.0, LIB_TYPE_ERROR);
    let v = run_d1(&b.0, &t.0, &D1Config::default()).unwrap();
    assert!(is_rebuild_target(&v));
}

#[test]
fn fake_build_failure_is_type_rejected() {
    let d = Dir::new("fake-exit1");
    let cfg = fake_cfg(&d.0, "case \"$*\" in *--no-run*) exit 1;; esac\nexit 0\n");
    assert_eq!(run_tree(&d.0, &cfg), Ok(D1Run::TypeRejected));
}

#[test]
fn fake_build_signal_is_error() {
    let d = Dir::new("fake-kill");
    let cfg = fake_cfg(
        &d.0,
        "case \"$*\" in *--no-run*) kill -KILL $$;; esac\nexit 0\n",
    );
    assert_eq!(run_tree(&d.0, &cfg), Err(D1Error::BuildAbnormal));
}

#[test]
fn fake_build_timeout_is_error() {
    let d = Dir::new("fake-sleep");
    let mut cfg = fake_cfg(&d.0, "case \"$*\" in *--no-run*) sleep 60;; esac\nexit 0\n");
    cfg.build_timeout = Duration::from_secs(1);
    let t = Instant::now();
    assert_eq!(run_tree(&d.0, &cfg), Err(D1Error::BuildTimedOut));
    assert!(t.elapsed() < Duration::from_secs(30));
}

#[test]
fn fake_call_shapes() {
    let d = Dir::new("fake-shape");
    let log = d.0.join("calls.log");
    let script = format!(
        "case \"$*\" in\n*--no-run*) echo \"build $*\" >> '{log}'; exit 0;;\nesac\n{rec}\n{PASSING_OUT}\n",
        log = log.display(),
        rec = format_args!(
            "echo \"test $* color=$CARGO_TERM_COLOR target=${{CARGO_TARGET_DIR:-}}\" >> '{}'",
            log.display()
        )
    );
    let mut cfg = fake_cfg(&d.0, &script);
    cfg.test_args = vec!["--workspace".into(), "--features".into(), "x".into()];
    let Ok(D1Run::Ran(r)) = run_tree(&d.0, &cfg) else {
        panic!("expected Ran");
    };
    assert_eq!(r.tests.tests.len(), 1);
    assert!(r.tests.tests.values().all(|s| *s == TestStatus::Ok));
    let calls = fs::read_to_string(&log).unwrap();
    let lines: Vec<&str> = calls.lines().collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(
        lines[0],
        "build --locked --target-dir target --no-run --workspace --features x"
    );
    assert_eq!(
        lines[1],
        "test --locked --target-dir target --no-fail-fast --workspace --features x color=never target="
    );
}

#[test]
fn run_d1_baseline_type_rejected_is_error() {
    let b = Dir::new("base-rejected");
    let m = Dir::new("base-rejected-mut");
    let cfg = fake_cfg(&b.0, "case \"$*\" in *--no-run*) exit 1;; esac\nexit 0\n");
    fs::write(m.0.join("test"), "exit 0\n").unwrap();
    assert_eq!(run_d1(&b.0, &m.0, &cfg), Err(D1Error::BaselineNotCompleted));
}

#[test]
fn judge_uses_run_tree_output() {
    let d = Dir::new("fake-judge");
    let cfg = fake_cfg(
        &d.0,
        &format!("case \"$*\" in *--no-run*) exit 0;; esac\n{PASSING_OUT}\n"),
    );
    let Ok(D1Run::Ran(b)) = run_tree(&d.0, &cfg) else {
        panic!("expected Ran");
    };
    assert_eq!(
        judge(&b, &D1Run::Ran(b.clone())).unwrap(),
        D1Verdict::Negative
    );
}
