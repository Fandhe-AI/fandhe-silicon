//! 子の起動・環境の絞り・時間の上限・probe の読みの試験（TASK-1065 のポインタ）。
//!
//! 書いた直後のスクリプトの起動が並列の起動とぶつからないよう、全部の試験を直列にする。
#![cfg(unix)]

mod common;

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use common::work_dir;
use measure_gemm_perf::error::ToolError;
use measure_gemm_perf::launch::{ChildEnd, ChildRun, ChildSpec, child_env, read_probe, run_child};
use measure_perf::evidence::PowerSource;

/// 止まらない想定の子に使う、緩い上限。
const AMPLE: Duration = Duration::from_secs(60);
/// 止める想定の子に使う上限。
const SHORT: Duration = Duration::from_millis(200);

const GOOD_PROBE_BODY: &str = r#"printf '{"utc":"%s","power_source":"ac","low_power_mode":false,"thermal_warning":false,"loadavg":[1.5,0.25,12.0],"unavailable":[]}\n' "$(/bin/date -u +%Y-%m-%dT%H:%M:%SZ)""#;

static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

fn spec(program: &str, args: &[&str], env: Vec<(&'static str, OsString)>) -> ChildSpec {
    ChildSpec {
        program: PathBuf::from(program),
        args: args.iter().map(OsString::from).collect(),
        env,
    }
}

fn shell(script: &str) -> ChildSpec {
    spec("/bin/sh", &["-c", script], child_env(|_| None, &[]))
}

/// 子を流し、終わり方と標準出力を返す。
fn run(spec: &ChildSpec, limit: Duration, dir: &Path) -> (Result<ChildRun, ToolError>, String) {
    let out = dir.join("out");
    let result = run_child(
        spec,
        limit,
        File::create(&out).unwrap(),
        File::create(dir.join("err")).unwrap(),
    );
    (result, fs::read_to_string(out).unwrap())
}

fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(&path)
        .unwrap()
        .write_all(format!("#!/bin/sh\n{body}\n").as_bytes())
        .unwrap();
    path
}

#[test]
fn child_sees_only_the_allowed_environment() {
    let _guard = serial();
    let dir = work_dir("env");
    let lookup = |name: &str| Some(OsString::from(format!("value-of-{name}")));
    let env = child_env(lookup, &[("FANDHE_OWN", OsString::from("own"))]);
    let (result, out) = run(&spec("/usr/bin/env", &[], env), AMPLE, &dir);
    assert_eq!(result.unwrap().end, ChildEnd::Success);
    let seen: BTreeSet<&str> = out.lines().collect();
    let expected = BTreeSet::from([
        "PATH=value-of-PATH",
        "HOME=value-of-HOME",
        "TMPDIR=value-of-TMPDIR",
        "DEVELOPER_DIR=value-of-DEVELOPER_DIR",
        "MTL_DEBUG_LAYER=0",
        "FANDHE_OWN=own",
    ]);
    assert_eq!(seen, expected);
}

#[test]
fn debug_layer_is_passed_as_zero() {
    let _guard = serial();
    let dir = work_dir("layer");
    let env = child_env(|_| None, &[]);
    assert_eq!(env, vec![("MTL_DEBUG_LAYER", OsString::from("0"))]);
    let (result, out) = run(&spec("/usr/bin/env", &[], env), AMPLE, &dir);
    assert_eq!(result.unwrap().end, ChildEnd::Success);
    assert_eq!(out, "MTL_DEBUG_LAYER=0\n");
}

#[test]
fn own_mtl_variables_are_rejected() {
    let _guard = serial();
    let dir = work_dir("mtl");
    let marker = dir.join("started");
    let rejected: [(&str, &str); 5] = [
        ("MTL_SHADER_VALIDATION", "0"),
        ("MTL_DEBUG_LAYER", "1"),
        ("MTL_DEBUG_LAYER", "0"),
        ("MTLANY", "0"),
        ("PATH", "/bin"),
    ];
    for (name, value) in rejected {
        let own = [
            ("PATH", OsString::from("/bin")),
            (name, OsString::from(value)),
        ];
        let mut child = shell(r#": > "$0""#);
        child.args.push(marker.clone().into_os_string());
        child.env = child_env(|_| None, &own);
        let (result, _) = run(&child, AMPLE, &dir);
        assert!(matches!(result, Err(ToolError::Launch(_))), "{name}");
        assert!(!marker.exists(), "{name}");
    }
    let mut child = shell(":");
    child.env = vec![("MTL_DEBUG_LAYER", OsString::from("1"))];
    let (result, _) = run(&child, AMPLE, &dir);
    assert!(matches!(result, Err(ToolError::Launch(_))));
}

#[test]
fn relative_program_is_rejected() {
    let _guard = serial();
    let dir = work_dir("relative");
    let (result, _) = run(&spec("sh", &["-c", ":"], Vec::new()), AMPLE, &dir);
    assert!(matches!(result, Err(ToolError::Launch(_))));
}

#[test]
fn non_zero_exit_is_a_failure() {
    let _guard = serial();
    let dir = work_dir("exit");
    for script in ["exit 3", "kill -9 $$"] {
        let (result, _) = run(&shell(script), AMPLE, &dir);
        assert_eq!(result.unwrap().end, ChildEnd::Failure, "{script}");
    }
    let (result, out) = run(&shell("printf ok"), AMPLE, &dir);
    let child = result.unwrap();
    assert_eq!(child.end, ChildEnd::Success);
    assert_eq!(out, "ok");
    assert!(child.wall_ns > 0);
}

#[test]
fn child_is_stopped_at_the_limit() {
    let _guard = serial();
    let dir = work_dir("limit");
    let (result, _) = run(&spec("/bin/sleep", &["30"], Vec::new()), SHORT, &dir);
    let child = result.unwrap();
    assert_eq!(child.end, ChildEnd::TimedOut);
    let wall = Duration::from_nanos(child.wall_ns);
    assert!(wall >= SHORT);
    assert!(wall < Duration::from_secs(20));
}

#[test]
fn probe_output_becomes_a_snapshot() {
    let _guard = serial();
    let dir = work_dir("probe");
    let script = write_script(&dir, "probe.sh", GOOD_PROBE_BODY);
    // 同じ作業の場所で繰り返し読める。
    for _ in 0..2 {
        let snapshot = read_probe(&script, AMPLE, &dir).unwrap();
        assert_eq!(snapshot.power_source, Some(PowerSource::Ac));
        assert_eq!(snapshot.low_power_mode, Some(false));
        assert_eq!(snapshot.thermal_warning, Some(false));
    }
    assert!(dir.join("probe-0.stdout").is_file());
    assert!(dir.join("probe-1.stderr").is_file());
}

#[test]
fn failing_probe_is_an_error() {
    let _guard = serial();
    let dir = work_dir("probe-fail");
    let exit = format!("{GOOD_PROBE_BODY}\nexit 1");
    // 中身は正しい JSON のまま、後ろの空白で大きさだけを超える。
    let large = format!("{GOOD_PROBE_BODY}\nprintf '%70000s' ''");
    let cases = [
        ("exit.sh", exit.as_str(), AMPLE),
        ("large.sh", large.as_str(), AMPLE),
        ("text.sh", "printf 'not json'", AMPLE),
        ("slow.sh", "exec /bin/sleep 30", SHORT),
    ];
    for (name, body, limit) in cases {
        let script = write_script(&dir, name, body);
        let result = read_probe(&script, limit, &dir);
        assert!(matches!(result, Err(ToolError::Session(_))), "{name}");
    }
    for script in [dir.join("absent.sh"), PathBuf::from("probe.sh")] {
        let result = read_probe(&script, AMPLE, &dir);
        assert!(matches!(result, Err(ToolError::Session(_))));
    }
    let result = read_probe(&dir.join("exit.sh"), AMPLE, &dir.join("no-such-dir"));
    assert!(matches!(result, Err(ToolError::Io(_))));
}
