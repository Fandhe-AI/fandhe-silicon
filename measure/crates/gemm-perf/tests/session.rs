//! 回の流れの試験（TASK-1065 のポインタ）。子と probe は偽のスクリプトで、device には触れない。
#![cfg(unix)]

mod common;
#[path = "common/fixture.rs"]
mod fixture;

use std::fs;
use std::process::Command;
use std::time::{Duration, Instant};

use fixture::{ARM_NAMES, Fixture, ROW, cell_id, hex, probe_output, serial};
use measure_gemm_perf::error::ToolError;
use measure_gemm_perf::plan::{Plan, PlanKind};
use measure_gemm_perf::session::{SessionSummary, run_session};
use measure_perf::jsonread;

/// 止まった回: 固定の語と番号の `stopped.json` があり、`finished.json` が無く、子は `started` 個。
fn assert_stopped(f: &Fixture, reason: &str, index: u32, started: usize) {
    let (result, _) = f.run();
    assert!(matches!(result, Err(ToolError::Session(_))), "{reason}");
    assert_eq!(
        fs::read_to_string(f.perf("stopped.json")).unwrap(),
        format!(r#"{{"schema":"gemm-perf-stopped/1","reason":"{reason}","index":{index}}}"#)
    );
    assert!(!f.perf("finished.json").exists(), "{reason}");
    assert_eq!(f.calls().len(), started, "{reason}");
}

/// 子も probe も起動せずに失敗する。
fn assert_nothing_started(f: &Fixture) -> ToolError {
    let (result, out) = f.run();
    let error = result.unwrap_err();
    assert!(out.is_empty());
    assert!(f.calls().is_empty());
    assert_eq!(f.probes(), 0);
    error
}

#[test]
fn children_run_in_the_planned_order() {
    let _guard = serial();
    let f = Fixture::new("order", PlanKind::Perf);
    let (result, out) = f.run();
    assert_eq!(
        result,
        Ok(SessionSummary {
            children: 24,
            rows: 1
        })
    );
    let plan = Plan::parse(&fs::read(&f.config.plan).unwrap()).unwrap();
    let planned: Vec<String> = plan.processes().iter().map(|p| p.cell.id()).collect();
    let calls = f.calls();
    let started: Vec<&str> = calls.iter().map(|c| c.split(' ').next().unwrap()).collect();
    assert_eq!(started, planned);
    let rows = fs::read_to_string(f.perf(&format!("rows/{ROW}.json"))).unwrap();
    assert!(rows.starts_with(r#"{"schema":"gemm-perf-row/1","#));
    for p in plan.processes() {
        let id = format!("t-{}-r{}", p.cell.id(), p.arm_run);
        for name in ["raw", "stdout", "stderr"] {
            let ext = if name == "raw" { "json" } else { "txt" };
            assert!(f.perf(&format!("{name}/{id}.{ext}")).is_file(), "{id}");
        }
        assert!(rows.contains(&format!(r#""index":{},"run_id":"{id}""#, p.index)));
        assert!(out.contains(&format!("index={} run_id={id} wall_ns=", p.index)));
    }
    assert_eq!(
        fs::read(f.perf("plan.json")).unwrap(),
        fs::read(&f.config.plan).unwrap()
    );
    assert_eq!(
        fs::read_to_string(f.perf("finished.json")).unwrap(),
        r#"{"schema":"gemm-perf-finished/1","children":24,"rows":1}"#
    );
    assert!(!f.perf("stopped.json").exists());
    assert_eq!(f.probes(), 2);
}

#[test]
fn each_arm_gets_its_own_program_and_kernel_settings() {
    let _guard = serial();
    let f = Fixture::new("arms", PlanKind::Rehearsal);
    f.run().0.unwrap();
    let flags = "--nocapture --test-threads=1";
    let expected: Vec<String> = [
        ("g1", "wgpu.sh", "perf_external_cell"),
        ("g2", "wgpu.sh", "perf_external_cell"),
        ("g5", "metal.sh", "perf_metal_cell"),
        ("g7", "metal.sh", "perf_metal_cell"),
    ]
    .iter()
    .map(|(arm, program, test)| {
        format!(
            "{} {program} --ignored --exact {test} {flags}",
            cell_id(arm)
        )
    })
    .collect();
    assert_eq!(f.calls(), expected);

    let wgsl = (&f.config.wgsl_source, hex(&f.config.wgsl_sha256));
    let msl = (&f.config.msl_source, hex(&f.config.msl_sha256));
    let kernels = [Some(&wgsl), Some(&wgsl), Some(&msl), None];
    for (arm, kernel) in ARM_NAMES.into_iter().zip(kernels) {
        let id = cell_id(arm);
        let env = fs::read_to_string(f.dir.join(format!("env-{id}"))).unwrap();
        let has = |line: String| assert!(env.lines().any(|l| l == line), "{arm}: {line}");
        has(format!("FANDHE_SILICON_GEMM_PERF_CELL={id}"));
        has("FANDHE_SILICON_GEMM_PERF_COUNTS=1,2,3".to_owned());
        has(format!(
            "FANDHE_SILICON_GEMM_PERF_REFERENCE={}",
            f.dir.join(format!("reference/{ROW}.f32le")).display()
        ));
        has(format!(
            "FANDHE_SILICON_GEMM_PERF_OUTPUT={}",
            f.perf(&format!("raw/t-{id}-r1.json")).display()
        ));
        has("MTL_DEBUG_LAYER=0".to_owned());
        assert!(env.contains("FANDHE_SILICON_GEMM_PERF_REFERENCE_SHA256="));
        let kernel_lines = env
            .lines()
            .filter(|l| l.starts_with("FANDHE_SILICON_KERNEL_"))
            .count();
        match kernel {
            Some((source, sha256)) => {
                has(format!("FANDHE_SILICON_KERNEL_SOURCE={}", source.display()));
                has(format!("FANDHE_SILICON_KERNEL_SHA256={sha256}"));
                assert_eq!(kernel_lines, if arm == "g5" { 3 } else { 2 }, "{arm}");
            }
            None => assert_eq!(kernel_lines, 0, "{arm}"),
        }
        assert_eq!(
            env.contains("FANDHE_SILICON_KERNEL_ENTRY=entry_name"),
            arm == "g5"
        );
    }
}

#[test]
fn nothing_starts_when_a_gate_cell_is_missing() {
    let _guard = serial();
    let f = Fixture::new("gate", PlanKind::Rehearsal);
    let log = fs::read_to_string(&f.config.gate_log).unwrap();
    let kept = &log[..log.find(&format!("cell={}", cell_id("g7"))).unwrap()];
    fs::write(&f.config.gate_log, kept).unwrap();
    assert!(matches!(assert_nothing_started(&f), ToolError::Gate(_)));
    assert!(!f.perf("").exists());
}

#[test]
fn nothing_starts_when_an_artifact_digest_differs() {
    let _guard = serial();
    let mut f = Fixture::new("artifact", PlanKind::Rehearsal);
    let good = f.config.clone();
    for target in 0..5 {
        f.config = good.clone();
        let digest = match target {
            0 => &mut f.config.plan_sha256,
            1 => &mut f.config.wgpu_program_sha256,
            2 => &mut f.config.metal_program_sha256,
            3 => &mut f.config.wgsl_sha256,
            _ => &mut f.config.msl_sha256,
        };
        digest[0] ^= 1;
        assert!(
            matches!(assert_nothing_started(&f), ToolError::Session(_)),
            "{target}"
        );
        assert!(!f.perf("").exists(), "{target}");
    }
}

#[test]
fn nothing_starts_when_a_reference_digest_differs() {
    let _guard = serial();
    let f = Fixture::new("reference", PlanKind::Rehearsal);
    let path = f.dir.join(format!("reference/{ROW}.f32le"));
    let mut bytes = fs::read(&path).unwrap();
    bytes[0] ^= 1;
    fs::write(&path, bytes).unwrap();
    assert!(matches!(
        assert_nothing_started(&f),
        ToolError::Reference(_)
    ));
    assert!(!f.perf("").exists());
}

#[test]
fn nothing_starts_when_the_perf_directory_exists() {
    let _guard = serial();
    let f = Fixture::new("exists", PlanKind::Rehearsal);
    fs::create_dir(f.perf("")).unwrap();
    assert!(matches!(assert_nothing_started(&f), ToolError::Session(_)));
    assert_eq!(fs::read_dir(f.perf("")).unwrap().count(), 0);
}

#[test]
fn nothing_starts_when_the_runs_directory_is_missing() {
    let _guard = serial();
    let f = Fixture::new("no-runs", PlanKind::Rehearsal);
    fs::remove_dir(f.config.session_dir.join("runs")).unwrap();
    assert!(matches!(assert_nothing_started(&f), ToolError::Session(_)));
    assert!(!f.perf("").exists());
}

#[test]
fn nothing_starts_when_a_path_or_run_id_is_invalid() {
    let _guard = serial();
    let mut f = Fixture::new("invalid", PlanKind::Rehearsal);
    let plan = f.config.plan.clone();
    f.config.plan = "plan.json".into();
    assert!(matches!(assert_nothing_started(&f), ToolError::Usage(_)));
    assert!(!f.perf("").exists());
    f.config.plan = plan;
    f.config.run_prefix = "a/b".to_owned();
    assert!(matches!(assert_nothing_started(&f), ToolError::Session(_)));
    assert!(f.perf("plan.json").is_file());
    assert!(!f.perf("stopped.json").exists());
    // `perf/` が残るので、前置きを直しても同じ回のディレクトリは使えない。
    f.config.run_prefix = "t".to_owned();
    assert!(matches!(assert_nothing_started(&f), ToolError::Session(_)));
}

#[test]
fn probe_failure_waits_once_then_stops() {
    let _guard = serial();
    let mut f = Fixture::new("probe-fail", PlanKind::Rehearsal);
    f.set_plan(PlanKind::Rehearsal, 60, 1);
    f.set_probe("exit 1");
    let clock = Instant::now();
    assert_stopped(&f, "probe", 0, 0);
    assert!(clock.elapsed() >= Duration::from_secs(1));
    assert_eq!(f.probes(), 2);
}

#[test]
fn probe_recovery_continues() {
    let _guard = serial();
    let mut f = Fixture::new("probe-recover", PlanKind::Rehearsal);
    let good = probe_output("ac", false, false);
    f.set_probe(&format!(
        "if [ ! -e \"$d/failed\" ]; then : > \"$d/failed\"; exit 1; fi\n{good}"
    ));
    f.run().0.unwrap();
    assert_eq!(f.calls().len(), 4);
    assert_eq!(f.probes(), 3);
}

#[test]
fn battery_power_stops_without_waiting() {
    let _guard = serial();
    let cases = [
        ("battery", false, false, "power"),
        ("ac", true, false, "low-power-mode"),
        ("ac", false, true, "thermal"),
    ];
    for (power, low_power, thermal, reason) in cases {
        let mut f = Fixture::new("condition", PlanKind::Rehearsal);
        f.set_probe(&probe_output(power, low_power, thermal));
        assert_stopped(&f, reason, 0, 0);
        assert_eq!(f.probes(), 1, "{reason}");
    }
}

#[test]
fn a_bad_snapshot_after_the_row_stops_without_retrying() {
    let _guard = serial();
    let mut f = Fixture::new("after", PlanKind::Rehearsal);
    let good = probe_output("ac", false, false);
    f.set_probe(&format!(
        "if [ -e \"$d/second\" ]; then exit 1; fi\n: > \"$d/second\"\n{good}"
    ));
    assert_stopped(&f, "probe", 3, 4);
    assert_eq!(f.probes(), 2);
    assert!(!f.perf(&format!("rows/{ROW}.json")).exists());
}

#[test]
fn a_bad_condition_after_the_row_stops_the_session() {
    let _guard = serial();
    let cases = [
        ("battery", false, false, "power"),
        ("ac", true, false, "low-power-mode"),
        ("ac", false, true, "thermal"),
    ];
    let good = probe_output("ac", false, false);
    for (power, low_power, thermal, reason) in cases {
        let mut f = Fixture::new("after-condition", PlanKind::Rehearsal);
        let bad = probe_output(power, low_power, thermal);
        f.set_probe(&format!(
            "if [ -e \"$d/second\" ]; then {bad}; exit 0; fi\n: > \"$d/second\"\n{good}"
        ));
        assert_stopped(&f, reason, 3, 4);
        assert_eq!(f.probes(), 2, "{reason}");
        assert!(!f.perf(&format!("rows/{ROW}.json")).exists(), "{reason}");
    }
}

/// `g2` のときだけ `action` を流す子。
fn on_second_arm(f: &mut Fixture, action: &str) {
    f.set_programs(&format!("case \"$cell\" in g2-*) {action} ;; esac"));
}

#[test]
fn failed_child_stops_the_session() {
    let _guard = serial();
    let mut f = Fixture::new("failed", PlanKind::Rehearsal);
    on_second_arm(&mut f, "exit 3");
    assert_stopped(&f, "child-failed", 1, 2);
}

#[test]
fn timed_out_child_stops_the_session() {
    let _guard = serial();
    let mut f = Fixture::new("timeout", PlanKind::Rehearsal);
    f.set_plan(PlanKind::Rehearsal, 1, 0);
    on_second_arm(&mut f, "exec /bin/sleep 30");
    assert_stopped(&f, "child-timed-out", 1, 2);
}

#[test]
fn missing_output_stops_the_session() {
    let _guard = serial();
    let mut f = Fixture::new("missing", PlanKind::Rehearsal);
    on_second_arm(&mut f, "exit 0");
    assert_stopped(&f, "output-missing", 1, 2);
}

#[test]
fn mismatched_output_stops_the_session() {
    let _guard = serial();
    let g1 = cell_id("g1");
    let g7 = cell_id("g7");
    let edits = [
        ("\"schema\":", "\"schema_\":"),
        (g1.as_str(), g7.as_str()),
        ("\"warmup\":2,\"measured\":3", "\"warmup\":3,\"measured\":2"),
        ("\"reference_sha256\":\"", "\"reference_sha256\":\"0"),
        ("\"compared\":", "\"compared\":1"),
    ];
    for (from, to) in edits {
        let f = Fixture::new("output", PlanKind::Rehearsal);
        f.edit_line("g1", from, to);
        assert_stopped(&f, "output-invalid", 0, 1);
    }
}

#[test]
fn oversized_or_non_file_output_stops_the_session() {
    let _guard = serial();
    let mut f = Fixture::new("output-kind", PlanKind::Rehearsal);
    on_second_arm(
        &mut f,
        "/bin/mkdir \"$FANDHE_SILICON_GEMM_PERF_OUTPUT\"; exit 0",
    );
    assert_stopped(&f, "output-invalid", 1, 2);

    let f = Fixture::new("output-size", PlanKind::Rehearsal);
    let padded = format!("{{{}", " ".repeat(jsonread::MAX_BYTES));
    let head = "{\"schema\":";
    f.edit_line("g1", head, &format!("{padded}{}", &head[1..]));
    assert_stopped(&f, "output-invalid", 0, 1);
    // 作業ディレクトリは残るので、大きいファイルだけ消す。
    fs::remove_file(f.dir.join(format!("lines/{}.json", cell_id("g1")))).unwrap();
    fs::remove_file(f.perf(&format!("raw/t-{}-r1.json", cell_id("g1")))).unwrap();
}

#[test]
fn an_existing_output_or_row_file_stops_with_io() {
    let _guard = serial();
    let mut f = Fixture::new("io-stdout", PlanKind::Rehearsal);
    let next = format!("perf/stdout/t-{}-r1.txt", cell_id("g2"));
    f.set_programs(&format!(
        "case \"$cell\" in g1-*) : > \"$d/session/{next}\" ;; esac"
    ));
    assert_stopped(&f, "io", 1, 1);

    let mut f = Fixture::new("io-row", PlanKind::Rehearsal);
    f.set_programs(&format!(
        "case \"$cell\" in g7-*) : > \"$d/session/perf/rows/{ROW}.json\" ;; esac"
    ));
    assert_stopped(&f, "io", 3, 4);
}

#[test]
fn a_failing_standard_output_stops_with_io() {
    let _guard = serial();
    let f = Fixture::new("io-out", PlanKind::Rehearsal);
    // 長さ 0 の書き先は、最初の 1 行で失敗する。
    let mut empty: [u8; 0] = [];
    let result = run_session(&f.config, |_| None, &mut empty.as_mut_slice());
    assert!(matches!(result, Err(ToolError::Session(_))));
    assert_eq!(
        fs::read_to_string(f.perf("stopped.json")).unwrap(),
        r#"{"schema":"gemm-perf-stopped/1","reason":"io","index":0}"#
    );
    assert!(!f.perf("finished.json").exists());
    assert_eq!(f.calls().len(), 1);
}

#[test]
fn kernel_digest_mismatch_stops_the_session() {
    let _guard = serial();
    let f = Fixture::new("kernel", PlanKind::Rehearsal);
    f.edit_line("g2", &hex(&f.config.wgsl_sha256), &hex(&[0x44; 32]));
    assert_stopped(&f, "kernel-digest", 1, 2);
}

#[test]
fn tolerance_miss_does_not_stop_the_session() {
    let _guard = serial();
    let f = Fixture::new("tolerance", PlanKind::Rehearsal);
    f.edit_line("g1", "\"exceeded\":0", "\"exceeded\":2");
    f.edit_line("g2", "\"non_finite\":0", "\"non_finite\":2");
    f.run().0.unwrap();
    assert!(f.perf("finished.json").is_file());
}

#[test]
fn gpu_time_on_a_wgpu_arm_is_rejected() {
    let _guard = serial();
    let f = Fixture::new("gpu-wgpu", PlanKind::Rehearsal);
    f.edit_line("g1", ",null]", ",5]");
    assert_stopped(&f, "output-invalid", 0, 1);
    let f = Fixture::new("gpu-metal", PlanKind::Rehearsal);
    f.edit_line("g5", ",5]", ",null]");
    assert_stopped(&f, "output-invalid", 2, 3);
}

#[test]
fn changed_program_is_found_at_the_end() {
    let _guard = serial();
    let mut f = Fixture::new("changed", PlanKind::Rehearsal);
    // 実行中のスクリプト自身ではなく、もう一方の実行ファイルを書き換える。
    f.set_programs("case \"$cell\" in g7-*) echo '# changed' >> \"$d/wgpu.sh\" ;; esac");
    assert_stopped(&f, "artifact-changed", 3, 4);
}

#[test]
fn changed_plan_is_found_at_the_end() {
    let _guard = serial();
    let mut f = Fixture::new("changed-plan", PlanKind::Rehearsal);
    f.set_programs("case \"$cell\" in g7-*) echo >> \"$d/plan.json\" ;; esac");
    assert_stopped(&f, "artifact-changed", 3, 4);
}

#[test]
fn stdout_has_no_paths_or_values() {
    let _guard = serial();
    let f = Fixture::new("stdout", PlanKind::Rehearsal);
    let (result, out) = f.run();
    result.unwrap();
    assert_eq!(out.lines().count(), 4);
    for (index, (line, arm)) in out.lines().zip(ARM_NAMES).enumerate() {
        let prefix = format!("index={index} run_id=t-{}-r1 wall_ns=", cell_id(arm));
        let wall = line.strip_prefix(&prefix).unwrap();
        assert!(wall.bytes().all(|b| b.is_ascii_digit()), "{line}");
    }
}

#[test]
fn bin_run_argument_errors_exit_with_two() {
    let _guard = serial();
    let f = Fixture::new("bin", PlanKind::Rehearsal);
    let c = &f.config;
    let path = |p: &std::path::Path| p.display().to_string();
    let arguments = [
        ("--session-dir", path(&c.session_dir)),
        ("--plan", path(&c.plan)),
        ("--plan-sha256", hex(&c.plan_sha256)),
        ("--reference-dir", path(&c.reference_dir)),
        ("--gate-log", path(&c.gate_log)),
        ("--wgpu-program", path(&c.wgpu_program)),
        ("--wgpu-program-sha256", hex(&c.wgpu_program_sha256)),
        ("--metal-program", path(&c.metal_program)),
        ("--metal-program-sha256", hex(&c.metal_program_sha256)),
        ("--wgsl-source", path(&c.wgsl_source)),
        ("--wgsl-sha256", hex(&c.wgsl_sha256)),
        ("--msl-source", path(&c.msl_source)),
        ("--msl-sha256", hex(&c.msl_sha256)),
        ("--msl-entry", c.msl_entry.clone()),
        ("--probe-script", path(&c.probe_script)),
        ("--probe-limit-secs", c.probe_limit_secs.to_string()),
        ("--run-prefix", c.run_prefix.clone()),
    ];
    let run = |skip: Option<usize>| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_gemm-perf"));
        command.arg("run");
        for (i, (name, value)) in arguments.iter().enumerate() {
            if Some(i) != skip {
                command.args([*name, value.as_str()]);
            }
        }
        command.output().unwrap()
    };
    for skip in 0..arguments.len() {
        assert_eq!(run(Some(skip)).status.code(), Some(2), "{skip}");
    }
    assert!(!f.perf("").exists());
    assert!(f.calls().is_empty());
    let output = run(None);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(f.calls().len(), 4);
}
