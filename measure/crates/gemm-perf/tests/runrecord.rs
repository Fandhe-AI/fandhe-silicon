//! run の記録の書き出しの試験（TASK-1065 のポインタ）。子と probe は偽のスクリプトで、
//! device には触れない。
#![cfg(unix)]

mod common;
// 用意の一部は `tests/session.rs` だけが使う。
#[allow(dead_code)]
#[path = "common/fixture.rs"]
mod fixture;

use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;

use fandhe_silicon_core::hash::sha256_bytes;
use fixture::{Fixture, ROW, cell_id, hex, serial};
use measure_gemm_perf::error::ToolError;
use measure_gemm_perf::plan::PlanKind;
use measure_gemm_perf::runrecord::{RecordConfig, write_run_records};
use measure_perf::jsonread::{self, Value};

fn finished_session(tag: &str) -> (Fixture, RecordConfig) {
    let f = Fixture::new(tag, PlanKind::Perf);
    f.run().0.unwrap();
    let (wgpu, metal) = (f.dir.join("wgpu.lock"), f.dir.join("metal.lock"));
    fs::write(&wgpu, "first lock\n").unwrap();
    fs::write(&metal, "second lock\n").unwrap();
    let config = RecordConfig {
        session_dir: f.config.session_dir.clone(),
        session_ref: "session-a".to_owned(),
        gpu: "fake gpu".to_owned(),
        cpu: "fake cpu".to_owned(),
        os_version: "1.2.3".to_owned(),
        rustc_version: "1.2.3".to_owned(),
        repo_commit: "a".repeat(40),
        xcode_version: "1.2".to_owned(),
        metal_toolchain: "1.2".to_owned(),
        wgpu_lockfile: wgpu,
        metal_lockfile: metal,
        wgpu_version: "1.2.3".to_owned(),
        wgpu_basis: "basis-a".to_owned(),
    };
    (f, config)
}

fn runs(f: &Fixture) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir(f.config.session_dir.join("runs"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    paths.sort();
    paths
}

fn record(f: &Fixture, arm: &str) -> Value {
    let path = f
        .config
        .session_dir
        .join(format!("runs/t-{}-r1.json", cell_id(arm)));
    jsonread::parse(&fs::read(path).unwrap()).unwrap()
}

fn has_hole(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Str(s) => s == "_unavailable",
        Value::Array(items) => items.iter().any(has_hole),
        Value::Object(entries) => entries.iter().any(|(_, v)| has_hole(v)),
        _ => false,
    }
}

fn at<'a>(value: &'a Value, path: &[&str]) -> &'a Value {
    path.iter().fold(value, |v, key| v.get(key).unwrap())
}

#[test]
fn records_have_no_unavailable_fields() {
    let _guard = serial();
    let (f, config) = finished_session("record-fields");
    assert_eq!(write_run_records(&config), Ok(24));
    let paths = runs(&f);
    assert_eq!(paths.len(), 24);
    for path in paths {
        let record = jsonread::parse(&fs::read(path).unwrap()).unwrap();
        assert!(!has_hole(at(&record, &["evidence"])));
        assert!(!has_hole(at(&record, &["environment"])));
        assert_eq!(at(&record, &["session_ref"]).as_str(), Some("session-a"));
        for (path, wanted) in [
            (&["label"][..], "pending"),
            (&["machine_combination"], "metal-mac-mini"),
            (&["environment", "os_name"], "macos"),
            (&["environment", "build_profile"], "release"),
            (&["environment", "validation_layers"], "disabled"),
        ] {
            assert_eq!(at(&record, path).as_str(), Some(wanted), "{path:?}");
        }
        let tasks = at(&record, &["task_ids"]).as_array().unwrap();
        assert_eq!(tasks, [Value::Str("TASK-1065".to_owned())]);
        assert!(
            at(&record, &["behavior_ids"])
                .as_array()
                .unwrap()
                .is_empty()
        );
        // 投入は cold 1・warmup 2・計測 3。
        for key in ["submission_count", "dispatch_count"] {
            assert_eq!(at(&record, &["body", key]).as_u64(), Some(6), "{key}");
        }
    }
    let table = |arm: &str, key: &str| match at(&record(&f, arm), &["evidence", key]) {
        Value::Object(entries) => entries.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>(),
        _ => panic!("not a table"),
    };
    for arm in ["g1", "g2", "g5"] {
        assert_eq!(table(arm, "kernel_sha256"), ["source"]);
        assert!(table(arm, "artifact_sha256").is_empty());
    }
    assert!(table("g7", "kernel_sha256").is_empty());
    assert_eq!(table("g7", "artifact_sha256"), ["metallib"]);
    assert_eq!(table("g7", "input_sha256"), ["a", "b"]);
}

#[test]
fn wgpu_arms_have_no_gpu_statistics() {
    let _guard = serial();
    let (f, config) = finished_session("record-gpu");
    write_run_records(&config).unwrap();
    for (arm, timed) in [("g1", false), ("g2", false), ("g5", true), ("g7", true)] {
        let record = record(&f, arm);
        let stats = at(&record, &["body", "stats", "gpu_ns"]);
        assert_eq!(*stats != Value::Null, timed, "{arm}");
        let measured = at(&record, &["body", "cpu_ns", "measured"]);
        let values: Vec<u64> = measured
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap())
            .collect();
        // 偽の腕の投入は 100 から 1 ずつ増え、cold 1・warmup 2 の後が計測。
        assert_eq!(values, [103, 104, 105], "{arm}");
    }
}

#[test]
fn wgpu_baseline_is_only_on_the_wgpu_arms() {
    let _guard = serial();
    let (f, config) = finished_session("record-baseline");
    write_run_records(&config).unwrap();
    for (arm, wgpu) in [("g1", true), ("g2", true), ("g5", false), ("g7", false)] {
        let record = record(&f, arm);
        assert_eq!(record.get("wgpu_baseline").is_some(), wgpu, "{arm}");
        let features = at(&record, &["environment", "feature_set"])
            .as_array()
            .unwrap()
            .len();
        assert_eq!(features, usize::from(!wgpu), "{arm}");
        let lock: &[u8] = if wgpu {
            b"first lock\n"
        } else {
            b"second lock\n"
        };
        assert_eq!(
            at(&record, &["environment", "cargo_lock_sha256"]).as_str(),
            Some(hex(&sha256_bytes(lock)).as_str()),
            "{arm}"
        );
        if wgpu {
            assert_eq!(
                at(&record, &["wgpu_baseline", "lockfile_sha256"]),
                at(&record, &["environment", "cargo_lock_sha256"])
            );
        }
    }
}

#[test]
fn records_are_not_written_for_an_unfinished_session() {
    let _guard = serial();
    let (f, config) = finished_session("record-unfinished");
    fs::remove_file(f.perf("finished.json")).unwrap();
    assert!(matches!(
        write_run_records(&config),
        Err(ToolError::Record(_))
    ));
    assert!(runs(&f).is_empty());
}

#[test]
fn existing_records_are_not_overwritten() {
    let _guard = serial();
    let (f, config) = finished_session("record-existing");
    let kept = f
        .config
        .session_dir
        .join(format!("runs/t-{}-r6.json", cell_id("g7")));
    fs::write(&kept, "kept").unwrap();
    assert!(matches!(
        write_run_records(&config),
        Err(ToolError::Record(_))
    ));
    assert_eq!(runs(&f), std::slice::from_ref(&kept));
    assert_eq!(fs::read_to_string(kept).unwrap(), "kept");
}

#[test]
fn missing_results_and_incomplete_snapshots_are_rejected() {
    let _guard = serial();
    let (f, config) = finished_session("record-holes");
    let row = f.perf(&format!("rows/{ROW}.json"));
    let text = fs::read_to_string(&row).unwrap();
    let edited = text.replacen(r#""loadavg":[1.500,0.250,0.500]"#, r#""loadavg":null"#, 1);
    assert_ne!(edited, text);
    fs::write(&row, edited).unwrap();
    assert!(matches!(
        write_run_records(&config),
        Err(ToolError::Record(_))
    ));
    fs::write(&row, text).unwrap();
    fs::remove_file(f.perf(&format!("raw/t-{}-r2.json", cell_id("g2")))).unwrap();
    assert!(matches!(
        write_run_records(&config),
        Err(ToolError::Record(_))
    ));
    assert!(runs(&f).is_empty());
}

#[test]
fn record_command_checks_its_arguments_before_writing() {
    let _guard = serial();
    let (f, config) = finished_session("record-args");
    let mut args: Vec<OsString> = vec!["record".into()];
    for (name, value) in [
        ("--session-dir", config.session_dir.clone().into_os_string()),
        ("--session-ref", "session-a".into()),
        ("--gpu", "fake gpu".into()),
        ("--cpu", "fake cpu".into()),
        ("--os-version", "1.2.3".into()),
        ("--rustc-version", "1.2.3".into()),
        ("--repo-commit", config.repo_commit.clone().into()),
        ("--xcode-version", "1.2".into()),
        ("--metal-toolchain", "1.2".into()),
        ("--wgpu-lockfile", config.wgpu_lockfile.clone().into()),
        ("--metal-lockfile", config.metal_lockfile.clone().into()),
        ("--wgpu-version", "1.2.3".into()),
        ("--wgpu-basis", "basis-a".into()),
    ] {
        args.push(name.into());
        args.push(value);
    }
    let run = |args: &[OsString]| {
        let mut out = Vec::new();
        let result = measure_gemm_perf::run(args, &mut out);
        (result, String::from_utf8(out).unwrap())
    };
    let (result, out) = run(&args[..args.len() - 2]);
    assert_eq!(result.unwrap_err().exit_code(), 2);
    assert!(out.is_empty());
    let relative = RecordConfig {
        metal_lockfile: "metal.lock".into(),
        ..config.clone()
    };
    assert!(matches!(
        write_run_records(&relative),
        Err(ToolError::Usage(_))
    ));
    let bad = RecordConfig {
        repo_commit: "short".to_owned(),
        ..config
    };
    assert!(matches!(write_run_records(&bad), Err(ToolError::Usage(_))));
    assert!(runs(&f).is_empty());
    let (result, out) = run(&args);
    result.unwrap();
    assert_eq!(out, "records=24\n");
}
