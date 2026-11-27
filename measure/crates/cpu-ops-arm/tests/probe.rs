//! 測定の直前・直後の probe（TASK-2962 のポインタ）の公開テスト。
//!
//! probe は偽のスクリプトに差し替える（実機の `scripts/metal-session.sh` は流さない）。
//! 成功のときは記録の環境の断面の欄が probe の値になること、失敗（終了コードが 0 でない・出力が上限を超える・
//! 時間切れ・壊れた JSON・値が取れない・時刻が測定を挟まない）のときは記録を 1 つも書かずに失敗することを確かめる。

mod common;

use common::{GOOD_PROBE_BODY, args, good_probe, json_count, work_dir, write_script};
use measure_cpu_ops_arm::probe::{PROBE_MAX_BYTES, run_probe, run_probe_within};
use measure_cpu_ops_arm::*;
use measure_perf::jsonread;
use measure_perf::probe::ProbeError;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const SMALL: [&str; 6] = ["--cold", "0", "--warmup", "0", "--measured", "1"];

/// 偽の probe を使う設定（出力先は作業ディレクトリの `out/`）。
fn config(dir: &Path, probe: &Path) -> (Config, PathBuf) {
    let out = dir.join("out");
    fs::create_dir(&out).unwrap();
    let probe = probe.to_str().unwrap().to_owned();
    let o = out.to_str().unwrap().to_owned();
    let mut a = vec![
        "--run-id",
        "probe-test",
        "--probe-script",
        &probe,
        "--out-dir",
        &o,
    ];
    a.extend(SMALL);
    (parse_args(&args(&a)).unwrap(), out)
}

/// 失敗の試験: 偽の probe を差して流し、エラーと、記録が 1 つも書かれていないことを返す。
fn failure(tag: &str, body: &str) -> ArmError {
    let dir = work_dir(tag);
    let probe = write_script(&dir, "probe.sh", body);
    let (cfg, out) = config(&dir, &probe);
    let mut stdout = Vec::new();
    let err = run(&cfg, &mut stdout).expect_err("the run must fail");
    assert_eq!(json_count(&out), 0, "{tag}: no record may be written");
    assert_eq!(fs::read_dir(&out).unwrap().count(), 0, "{tag}: no file");
    // 失敗の文言に、probe の中身・パスを含めない。
    let text = err.to_string();
    assert!(!text.contains(dir.to_str().unwrap()), "{tag}: {text}");
    assert!(!text.contains("12.0"), "{tag}: {text}");
    err
}

#[test]
fn snapshot_fields_come_from_the_probe_on_success() {
    let dir = work_dir("ok");
    let probe = good_probe(&dir);
    let (cfg, out) = config(&dir, &probe);
    let mut stdout = Vec::new();
    run(&cfg, &mut stdout).unwrap();
    assert_eq!(json_count(&out), 10);
    for entry in fs::read_dir(&out).unwrap() {
        let bytes = fs::read(entry.unwrap().path()).unwrap();
        let v = jsonread::parse(&bytes).unwrap();
        let env = v.get("environment").expect("environment");
        for side in ["before", "after"] {
            let snap = env.get(side).unwrap_or_else(|| panic!("{side}"));
            assert_eq!(
                snap.get("power_source").and_then(|x| x.as_str()),
                Some("ac"),
                "{side}"
            );
            assert_eq!(
                snap.get("low_power_mode"),
                Some(&jsonread::Value::Bool(false))
            );
            assert_eq!(
                snap.get("thermal_warning"),
                Some(&jsonread::Value::Bool(false))
            );
            assert!(
                snap.get("loadavg").is_some_and(|x| x.as_array().is_some()),
                "{side}"
            );
            // 時刻は probe の `date` の値（測定を挟む）で、null でない。
            assert!(snap.get("utc").and_then(|x| x.as_str()).is_some(), "{side}");
        }
        let before = env
            .get("before")
            .and_then(|s| s.get("utc"))
            .and_then(|x| x.as_str());
        let after = env
            .get("after")
            .and_then(|s| s.get("utc"))
            .and_then(|x| x.as_str());
        let started = v.get("started_utc").and_then(|x| x.as_str());
        let ended = v.get("ended_utc").and_then(|x| x.as_str());
        // 固定長の文字列なので、文字列順が時刻順になる。
        assert!(before <= started && started <= ended && ended <= after);
    }
}

#[test]
fn a_nonzero_exit_fails_without_records() {
    assert_eq!(failure("exit1", "exit 1"), ArmError::Probe);
}

#[test]
fn a_nonzero_exit_after_valid_output_fails_without_records() {
    let body = format!("{GOOD_PROBE_BODY}\nexit 1");
    assert_eq!(failure("exit1-valid", &body), ArmError::Probe);
}

#[test]
fn a_failing_after_probe_fails_without_records() {
    // 1 回目（直前）は成功し、2 回目（直後）から失敗する。
    let dir = work_dir("second");
    let marker = dir.join("marker");
    let body = format!(
        "if [ -e '{m}' ]; then exit 1; fi\n: > '{m}'\n{GOOD_PROBE_BODY}",
        m = marker.to_str().unwrap()
    );
    let probe = write_script(&dir, "probe.sh", &body);
    let (cfg, out) = config(&dir, &probe);
    let mut stdout = Vec::new();
    assert_eq!(run(&cfg, &mut stdout), Err(ArmError::Probe));
    assert!(marker.exists(), "the before probe ran");
    assert_eq!(fs::read_dir(&out).unwrap().count(), 0);
}

#[test]
fn oversized_output_fails_without_records() {
    let body = format!("/usr/bin/head -c {} /dev/zero", PROBE_MAX_BYTES + 1);
    assert_eq!(failure("big", &body), ArmError::Probe);
}

#[test]
fn broken_json_fails_without_records() {
    assert_eq!(
        failure("json", "echo not-json"),
        ArmError::Snapshot(ProbeError::Json)
    );
}

#[test]
fn unavailable_values_fail_without_records() {
    let body = r#"echo '{"utc":"2000-01-01T00:00:00Z","power_source":null,"low_power_mode":false,"thermal_warning":false,"loadavg":[1.5,0.25,12.0],"unavailable":["power_source"]}'"#;
    assert_eq!(
        failure("unavail", body),
        ArmError::Snapshot(ProbeError::Unavailable)
    );
}

#[test]
fn probe_times_that_do_not_bracket_the_measurement_fail_without_records() {
    // 直前の probe の時刻が測定の開始より後。
    let late = GOOD_PROBE_BODY.replace(
        r#""$(/bin/date -u +%Y-%m-%dT%H:%M:%SZ)""#,
        r#""2099-01-01T00:00:00Z""#,
    );
    assert_eq!(failure("late", &late), ArmError::ProbeTime);
    // 直後の probe の時刻が測定の終了より前。
    let early = GOOD_PROBE_BODY.replace(
        r#""$(/bin/date -u +%Y-%m-%dT%H:%M:%SZ)""#,
        r#""2000-01-01T00:00:00Z""#,
    );
    assert_eq!(failure("early", &early), ArmError::ProbeTime);
}

#[test]
fn a_missing_script_fails_without_records() {
    let dir = work_dir("missing");
    let (cfg, out) = config(&dir, &dir.join("no-such-probe.sh"));
    let mut stdout = Vec::new();
    assert_eq!(run(&cfg, &mut stdout), Err(ArmError::Probe));
    assert_eq!(fs::read_dir(&out).unwrap().count(), 0);
}

#[test]
fn run_probe_returns_stdout_and_passes_the_probe_argument() {
    let dir = work_dir("arg");
    // 引数が `probe` 1 つだけのときだけ出力する。
    let script = write_script(
        &dir,
        "arg.sh",
        r#"if [ "$#" -eq 1 ] && [ "$1" = probe ]; then echo hello; else exit 3; fi"#,
    );
    assert_eq!(run_probe(&script).unwrap(), b"hello\n");
}

#[test]
fn a_probe_past_the_deadline_is_stopped_and_fails() {
    let dir = work_dir("slow");
    let script = write_script(&dir, "slow.sh", "exec /bin/sleep 30");
    let start = Instant::now();
    assert_eq!(
        run_probe_within(&script, Duration::from_millis(300)),
        Err(ArmError::Probe)
    );
    assert!(start.elapsed() < Duration::from_secs(10));
}
