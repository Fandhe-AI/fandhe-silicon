//! GPU の時計の分解能の bin `gpu-resolution` の、device に触れない部分の試験（TASK-2950・Issue #8400 のポインタ）。
//!
//! 引数の解析・分解能の算出・記録の組み立て・probe の失敗で記録を書かないこと・全投入が同じ値のときの失敗・
//! 書いた記録が `scripts/perf-record-check.sh --session` で判定に使えると判定されることを、合成の値で確かめる。
//! 時刻の値は固定で、実機の値は使わない。書き込みは一時ディレクトリだけで、作ったディレクトリは消さずに残す
//! （後片づけはシステムの一時ディレクトリの管理に任せる。`test_dir` の module の説明）。
//! device を使う 1 本は `#[ignore]` 付きで、通常の実行では流れない。`bash` と `python3` が無ければ失敗させる（skip しない）。

use crate::gpu::{
    BuildFault, BuildInfo, GPU_MEASURED, GPU_WARMUP, GpuConfig, GpuError, LIBRARY_VERSIONS,
    PROBE_MAX_BYTES, ProbeTimeFault, RunValues, build_record, cargo_lock_sha256,
    check_launch_total, check_probes_bracket, confirm_machine_named, embedded_build_profile,
    parse_gpu_args, profile_from, reject_extra_rustflags, reject_profile_overrides,
    reject_unpinned_build, report_gpu_error, resolution_of, run_main, run_probe,
    run_probe_with_grace, run_steps, run_with, target_features_from, validation_layers_from,
};
use crate::process::{CleanupFault, FailureStage, RunFailure};
use crate::test_dir::TempDir;
use fandhe_silicon_core::hash::sha256_bytes;
use measure_clock_resolution::{ResolutionError, runs};
use measure_metal_gemm_arm::ArmError;
use measure_metal_gemm_arm::single_add::{LaunchTime, SingleAddGpuTimes};
use measure_perf::evidence::ValidationLayers;
use measure_perf::probe::{ProbeError, env_snapshot_from_probe};
use measure_perf::record::{BuildProfile, Machine, OsName, UtcTime};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const SESSION_ID: &str = "synthetic-session";
const RUN_ID: &str = "synthetic-run";

/// 回の記録の機材。記録を書く側と同じ列挙子の綴りを使う。
const MACHINE: &str = Machine::MacMini.name();

/// 回の窓（2000-01-01T00:02:00Z〜00:03:00Z）の中の壁時計の開始。
const WALL_START: u64 = 946_684_920;

/// 合成の probe の出力。
fn probe_json(utc: &str) -> Vec<u8> {
    format!(
        "{{\"utc\":\"{utc}\",\"power_source\":\"ac\",\"low_power_mode\":false,\"thermal_warning\":false,\
\"loadavg\":[0.5,1.0,2.25],\"reference\":{{\"sleep_minutes\":0}},\"unavailable\":[],\
\"not_probed\":[\"resident_process_stopped\",\"gui_login_state\"]}}"
    )
    .into_bytes()
}

/// 呼び出しの回数で時刻を変える probe の出力。1 回目は測定の開始（`WALL_START`）と同じ秒、2 回目以降は終了より後。
fn next_probe(calls: &Cell<u32>) -> Vec<u8> {
    calls.set(calls.get() + 1);
    probe_json(if calls.get() == 1 {
        "2000-01-01T00:02:00Z"
    } else {
        "2000-01-01T00:02:30Z"
    })
}

fn bracketing_probes() -> impl FnMut() -> Result<Vec<u8>, GpuError> {
    let calls = Cell::new(0_u32);
    move || Ok(next_probe(&calls))
}

fn args(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

/// 全部の引数がそろった列。`out_dir` は呼び手が渡す。
fn full_args(out_dir: &str) -> Vec<String> {
    args(&[
        "--run-id",
        RUN_ID,
        "--session-ref",
        SESSION_ID,
        "--repo-commit",
        &"0".repeat(40),
        "--out-dir",
        out_dir,
        "--probe-script",
        "probe.sh",
        "--kernel-source",
        "kernel.metal",
        "--cpu",
        "Example CPU",
        "--os-version",
        "0.0.0",
        "--rustc-version",
        "0.0.1",
        "--xcode-version",
        "0.0.2",
        "--metal-toolchain",
        "0.0.3",
    ])
}

fn config_in(out_dir: &Path) -> GpuConfig {
    parse_gpu_args(&full_args(out_dir.to_str().unwrap())).unwrap()
}

fn build_info() -> BuildInfo {
    BuildInfo {
        os_name: OsName::Macos,
        // 合成の試験は固定の設定を使う（profile の上書きがある試験のビルドでも、対象の処理まで届く）。
        // 埋めた設定そのものは `the_current_build_info_carries_the_embedded_settings` などの専用の試験が確かめる。
        build_profile: BuildProfile::Dev,
        target_features: target_features_from(env!("CLOCK_RESOLUTION_TARGET_FEATURES")).unwrap(),
        validation_layers: ValidationLayers::Disabled,
        cargo_lock_sha256: cargo_lock_sha256().unwrap(),
    }
}

/// 20 回の warmup と 1000 回の計測の合成の時刻。GPU 時間は `base` から 42 ns 刻みの周期の値（異なる値が複数ある）。
fn synthetic_times(distinct: bool) -> SingleAddGpuTimes {
    let launch = |i: usize| LaunchTime {
        cpu_ns: 1_000 + u64::try_from(i).unwrap(),
        gpu_ns: if distinct {
            1_000 + 42 * u64::try_from(i % 3).unwrap()
        } else {
            1_000
        },
    };
    let total = GPU_WARMUP + GPU_MEASURED;
    SingleAddGpuTimes {
        warmup: (0..GPU_WARMUP).map(launch).collect(),
        measured: (GPU_WARMUP..total).map(launch).collect(),
        max_total_threads_per_threadgroup: 1024,
        device_name: "Example GPU".to_owned(),
        final_value: f32::from(u16::try_from(total).unwrap()),
    }
}

/// 試験用の固定の代わり。cwd は変えず（試験は 1 プロセスの複数スレッドなので、プロセスの cwd を変えてはいけない）、
/// 書き込み先に設定の実パスを返す。実物の固定は、子として起動した試験の bin で確かめる。
fn base_of(config: &GpuConfig) -> impl FnOnce() -> Result<PathBuf, GpuError> {
    let dir = config.out_dir.clone();
    move || Ok(dir)
}

/// `run_steps` 用の、cwd を変えない固定の代わり。経路が保持した記述子と同じディレクトリを指すことだけ確かめる。
fn test_pin(dir: &crate::outdir::SecuredDir) -> Result<PathBuf, GpuError> {
    dir.check_path_identity().map_err(GpuError::OutputDir)?;
    Ok(dir.real().to_path_buf())
}

fn clock(secs: &Cell<u64>) -> impl FnMut() -> Result<Duration, GpuError> + '_ {
    move || {
        let t = secs.get();
        secs.set(t + 10);
        Ok(Duration::from_secs(t))
    }
}

/// 既定の経路を通す `run_with` の呼び出し。probe は前後で同じ出力、測定は合成の時刻。
fn run_default(
    config: &GpuConfig,
    out: &mut Vec<u8>,
    distinct: bool,
) -> (Result<(), GpuError>, usize, bool) {
    run_default_with(config, out, distinct, &build_info())
}

/// [`run_default`] のビルドの欄を差し替えられる版。
fn run_default_with(
    config: &GpuConfig,
    out: &mut Vec<u8>,
    distinct: bool,
    build: &BuildInfo,
) -> (Result<(), GpuError>, usize, bool) {
    let probes = Cell::new(0_usize);
    let measured = Cell::new(false);
    let secs = Cell::new(WALL_START);
    let result = run_with(
        config,
        build,
        out,
        || {
            probes.set(probes.get() + 1);
            Ok(probe_json(if probes.get() == 1 {
                "2000-01-01T00:02:00Z"
            } else {
                "2000-01-01T00:02:30Z"
            }))
        },
        || {
            measured.set(true);
            Ok(synthetic_times(distinct))
        },
        clock(&secs),
        base_of(config),
    );
    (result, probes.get(), measured.get())
}

#[test]
fn arguments_require_every_field_and_reject_bad_input() {
    let ok = parse_gpu_args(&full_args("out")).unwrap();
    assert_eq!(ok.base.run_id.as_str(), RUN_ID);
    assert_eq!(ok.out_dir, PathBuf::from("out"));
    assert_eq!(ok.probe_script, PathBuf::from("probe.sh"));
    assert_eq!(ok.kernel_source, PathBuf::from("kernel.metal"));

    let full = full_args("out");
    // 値を持つ引数 1 つずつを外す。`--session-ref` だけは任意で、無ければ回に属さない。
    for i in (0..full.len()).step_by(2) {
        let mut cut = full.clone();
        cut.drain(i..i + 2);
        let got = parse_gpu_args(&cut);
        if full[i] == "--session-ref" {
            assert!(got.is_ok(), "{}", full[i]);
        } else {
            assert!(matches!(got, Err(GpuError::Usage(_))), "{}", full[i]);
            assert_eq!(got.unwrap_err().exit_code(), 2);
        }
    }
    let mut unknown = full.clone();
    unknown.extend(args(&["--extra", "x"]));
    assert_eq!(
        parse_gpu_args(&unknown),
        Err(GpuError::Usage("unknown argument"))
    );
    let mut dup = full.clone();
    dup.extend(args(&["--cpu", "Other CPU"]));
    assert_eq!(
        parse_gpu_args(&dup),
        Err(GpuError::Usage("duplicate argument"))
    );
    let mut missing_value = full.clone();
    missing_value.push("--cpu".to_owned());
    assert!(matches!(
        parse_gpu_args(&missing_value),
        Err(GpuError::Usage(_))
    ));
    let mut bad_version = full.clone();
    let at = bad_version
        .iter()
        .position(|a| a == "--os-version")
        .unwrap();
    bad_version[at + 1] = "not a version".to_owned();
    assert_eq!(
        parse_gpu_args(&bad_version),
        Err(GpuError::Usage("invalid value"))
    );
}

#[test]
fn resolution_is_the_smallest_gap_between_distinct_values() {
    let times = synthetic_times(true);
    let r = resolution_of(&times).unwrap();
    assert_eq!(r.readings(), 1000);
    assert_eq!(r.resolution_ns(), 42);
    assert_eq!(r.differences(), &[42, 42]);
    assert_eq!(runs(r.differences()).collect::<Vec<_>>(), vec![(42, 2)]);

    // 異なる値の間の差だけを数える（重複は 1 つにまとめる）。
    let mut uneven = synthetic_times(true);
    uneven.measured[0].gpu_ns = 1_000 + 42 + 83;
    let r = resolution_of(&uneven).unwrap();
    assert_eq!(r.resolution_ns(), 41);
    assert_eq!(r.differences(), &[41, 42, 42]);
}

#[test]
fn identical_gpu_times_have_no_resolution() {
    assert_eq!(
        resolution_of(&synthetic_times(false)).unwrap_err(),
        GpuError::Resolution(ResolutionError::NoDistinctPair)
    );
}

#[test]
fn the_record_carries_the_fixed_fields() {
    let config = config_in(Path::new("out"));
    let before = env_snapshot_from_probe(&probe_json("2000-01-01T00:02:00Z")).unwrap();
    let after = env_snapshot_from_probe(&probe_json("2000-01-01T00:02:30Z")).unwrap();
    let times = synthetic_times(true);
    let run = RunValues {
        started: UtcTime::parse("2000-01-01T00:02:10Z").unwrap(),
        ended: UtcTime::parse("2000-01-01T00:02:20Z").unwrap(),
        before,
        after,
        times: &times,
    };
    let json = build_record(&config, &build_info(), &run)
        .unwrap()
        .to_json()
        .unwrap();
    let lock_hash = hex(&sha256_bytes(
        &std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock")).unwrap(),
    ));
    let one = hex(&sha256_bytes(&1.0_f32.to_le_bytes()));
    let zero = hex(&sha256_bytes(&0.0_f32.to_le_bytes()));
    let output = hex(&sha256_bytes(&1020.0_f32.to_le_bytes()));
    for expected in [
        "\"task_ids\":[\"TASK-2950\"]".to_owned(),
        "\"label\":\"pending\"".to_owned(),
        "\"adapter_backend\":\"metal\"".to_owned(),
        "\"adapter_name\":\"Example GPU\"".to_owned(),
        "\"gpu\":\"Example GPU\"".to_owned(),
        "\"cpu\":\"Example CPU\"".to_owned(),
        "\"artifact_sha256\":{}".to_owned(),
        format!("\"input_sha256\":{{\"addend\":\"{one}\",\"initial\":\"{zero}\"}}"),
        format!("\"output_sha256\":\"{output}\""),
        format!("\"cargo_lock_sha256\":\"{lock_hash}\""),
        "\"feature_set\":[]".to_owned(),
        "\"shader_compile_options\":[]".to_owned(),
        "\"library_versions\":{\"objc2\":\"0.6.5\",\"objc2-core-graphics\":\"0.3.2\",\"objc2-metal\":\"0.3.2\"}"
            .to_owned(),
        "\"validation_layers\":\"disabled\"".to_owned(),
        "\"xcode_version\":\"0.0.2\"".to_owned(),
        "\"metal_toolchain\":\"0.0.3\"".to_owned(),
        "\"sample_counts\":{\"cold\":0,\"warmup\":20,\"measured\":1000}".to_owned(),
        "\"submission_count\":1020".to_owned(),
        "\"utc\":\"2000-01-01T00:02:30Z\"".to_owned(),
    ] {
        assert!(json.contains(&expected), "missing: {expected}");
    }
    assert!(json.contains("\"kernel_sha256\":{\"ew_add_f32\":\""));
    assert_eq!(cargo_lock_sha256().unwrap().as_str(), lock_hash);
}

#[test]
fn the_record_is_refused_when_the_run_disagrees_with_the_launch_count() {
    let config = config_in(Path::new("out"));
    let snap = env_snapshot_from_probe(&probe_json("2000-01-01T00:02:00Z")).unwrap();
    let make = |times: &SingleAddGpuTimes| {
        build_record(
            &config,
            &build_info(),
            &RunValues {
                started: UtcTime::parse("2000-01-01T00:02:10Z").unwrap(),
                ended: UtcTime::parse("2000-01-01T00:02:20Z").unwrap(),
                before: snap.clone(),
                after: snap.clone(),
                times,
            },
        )
        .map(|_| ())
    };
    let mut wrong_final = synthetic_times(true);
    wrong_final.final_value = 1019.0;
    assert_eq!(make(&wrong_final), Err(GpuError::Value));
    let mut odd_name = synthetic_times(true);
    odd_name.device_name = "bad/name".to_owned();
    assert_eq!(make(&odd_name), Err(GpuError::Value));
    let mut short = synthetic_times(true);
    short.measured.clear();
    short.final_value = 20.0;
    assert!(make(&short).is_err());
}

#[test]
fn the_library_versions_match_the_pinned_manifest() {
    let manifest = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../metal-gemm-arm/Cargo.toml"),
    )
    .unwrap();
    for (lib, version) in LIBRARY_VERSIONS {
        let expected = format!("{lib} = {{ version = \"={version}\"");
        assert!(manifest.contains(&expected), "{lib}");
    }
}

#[test]
fn a_successful_run_writes_one_record_and_one_summary_line() {
    let dir = TempDir::new("ok");
    let config = config_in(&dir.0);
    let mut out = Vec::new();
    let (result, probes, measured) = run_default(&config, &mut out, true);
    assert_eq!(result, Ok(()));
    assert_eq!(probes, 2);
    assert!(measured);
    let record = std::fs::read_to_string(dir.0.join(format!("{RUN_ID}.json"))).unwrap();
    assert!(record.ends_with('\n'));
    assert_eq!(record.matches('\n').count(), 1);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "{\"task_id\":\"TASK-2950\",\"run_id\":\"synthetic-run\",\"session_ref\":\"synthetic-session\",\
\"started_utc\":\"2000-01-01T00:02:00Z\",\"ended_utc\":\"2000-01-01T00:02:10Z\",\
\"repo_commit\":\"0000000000000000000000000000000000000000\",\"clock\":\"gpu-command-buffer\",\
\"readings\":1000,\"resolution_ns\":42,\"differences\":[[42,2]]}\n"
    );
    // 2 回目は既存のファイルを上書きせず、測らずに失敗する。
    let mut again = Vec::new();
    let (result, probes, measured) = run_default(&config, &mut again, true);
    assert_eq!(result, Err(GpuError::FileExists));
    assert_eq!((probes, measured), (0, false));
    assert!(again.is_empty());
}

#[cfg(unix)]
#[test]
fn an_output_directory_that_cannot_be_searched_stops_before_any_probe() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("nosearch");
    let out_dir = dir.0.join("closed");
    std::fs::create_dir_all(&out_dir).unwrap();
    std::fs::set_permissions(&out_dir, std::fs::Permissions::from_mode(0o600)).unwrap();
    // 権限が効かない環境（root など）では、この検査の前提が成り立たない。前提が成り立つときだけ検査する。
    let effective = matches!(
        std::fs::symlink_metadata(out_dir.join("probe-target")),
        Err(ref e) if e.kind() == std::io::ErrorKind::PermissionDenied
    );
    let result = if effective {
        let config = config_in(&out_dir);
        Some(run_default(&config, &mut Vec::new(), true))
    } else {
        eprintln!("skipped: directory permissions are not enforced in this environment");
        None
    };
    // 後始末のために権限を戻す。
    std::fs::set_permissions(&out_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    if let Some((result, probes, measured)) = result {
        assert_eq!(result, Err(GpuError::Precheck));
        assert_eq!((probes, measured), (0, false));
        assert_eq!(
            GpuError::Precheck.to_string(),
            "cannot check the record file"
        );
    }
}

#[test]
fn a_missing_output_directory_stops_before_any_probe() {
    let dir = TempDir::new("nodir");
    let config = config_in(&dir.0.join("absent"));
    let (result, probes, measured) = run_default(&config, &mut Vec::new(), true);
    assert_eq!(result, Err(GpuError::MissingDirectory));
    assert_eq!((probes, measured), (0, false));
}

#[test]
fn identical_gpu_times_fail_without_writing_a_record_or_a_line() {
    let dir = TempDir::new("same");
    let config = config_in(&dir.0);
    let mut out = Vec::new();
    let (result, probes, measured) = run_default(&config, &mut out, false);
    assert_eq!(
        result,
        Err(GpuError::Resolution(ResolutionError::NoDistinctPair))
    );
    assert_eq!((probes, measured), (2, true));
    assert!(out.is_empty());
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 0);
}

/// `fail_at` 番目（1 始まり）の probe が失敗する実行。記録も出力も残らず、前の probe の失敗では測らない。
fn run_with_failing_probe(fail_at: usize, tag: &str) -> (Result<(), GpuError>, bool, usize, bool) {
    let dir = TempDir::new(tag);
    let config = config_in(&dir.0);
    let probes = Cell::new(0_usize);
    let measured = Cell::new(false);
    let secs = Cell::new(WALL_START);
    let mut out = Vec::new();
    let result = run_with(
        &config,
        &build_info(),
        &mut out,
        || {
            probes.set(probes.get() + 1);
            if probes.get() == fail_at {
                Err(GpuError::Probe(RunFailure(FailureStage::ExitStatus, None)))
            } else {
                Ok(probe_json("2000-01-01T00:02:00Z"))
            }
        },
        || {
            measured.set(true);
            Ok(synthetic_times(true))
        },
        clock(&secs),
        base_of(&config),
    );
    let files = std::fs::read_dir(&dir.0).unwrap().count();
    (result, measured.get(), files, out.is_empty())
}

#[test]
fn a_failing_probe_before_stops_the_measurement_and_writes_nothing() {
    let (result, measured, files, out_empty) = run_with_failing_probe(1, "pre");
    assert_eq!(
        result,
        Err(GpuError::Probe(RunFailure(FailureStage::ExitStatus, None)))
    );
    assert!(!measured);
    assert_eq!(files, 0);
    assert!(out_empty);
}

#[test]
fn a_failing_probe_after_writes_nothing() {
    let (result, measured, files, out_empty) = run_with_failing_probe(2, "post");
    assert_eq!(
        result,
        Err(GpuError::Probe(RunFailure(FailureStage::ExitStatus, None)))
    );
    assert!(measured);
    assert_eq!(files, 0);
    assert!(out_empty);
}

#[test]
fn an_unusable_snapshot_or_measurement_or_clock_writes_nothing() {
    let dir = TempDir::new("bad");
    let config = config_in(&dir.0);
    let secs = Cell::new(WALL_START);
    let unavailable =
        b"{\"utc\":\"2000-01-01T00:02:00Z\",\"power_source\":\"ac\",\"low_power_mode\":false,\
\"thermal_warning\":false,\"loadavg\":[0.5,1.0,2.25],\"unavailable\":[\"thermal_warning\"]}"
            .to_vec();
    let result = run_with(
        &config,
        &build_info(),
        &mut Vec::new(),
        || Ok(unavailable.clone()),
        || Ok(synthetic_times(true)),
        clock(&secs),
        base_of(&config),
    );
    assert_eq!(result, Err(GpuError::Snapshot(ProbeError::Unavailable)));

    let result = run_with(
        &config,
        &build_info(),
        &mut Vec::new(),
        || Ok(probe_json("2000-01-01T00:02:00Z")),
        || Err(ArmError::SubmitFailed),
        clock(&secs),
        base_of(&config),
    );
    assert_eq!(result, Err(GpuError::Measure(ArmError::SubmitFailed)));

    // 壁時計が秒未満で戻ったとき。
    let ticks = Cell::new(0_u32);
    let result = run_with(
        &config,
        &build_info(),
        &mut Vec::new(),
        || Ok(probe_json("2000-01-01T00:02:00Z")),
        || Ok(synthetic_times(true)),
        || {
            let n = ticks.get();
            ticks.set(n + 1);
            Ok(Duration::new(
                WALL_START,
                if n == 0 { 900_000_000 } else { 100_000_000 },
            ))
        },
        base_of(&config),
    );
    assert_eq!(result, Err(GpuError::InvalidTime));
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 0);
}

#[test]
fn a_failing_stdout_is_an_output_error_after_the_record_is_written() {
    struct Failing;
    impl std::io::Write for Failing {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("write"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let dir = TempDir::new("stdout");
    let config = config_in(&dir.0);
    let secs = Cell::new(WALL_START);
    let result = run_with(
        &config,
        &build_info(),
        &mut Failing,
        bracketing_probes(),
        || Ok(synthetic_times(true)),
        clock(&secs),
        base_of(&config),
    );
    assert_eq!(result, Err(GpuError::Output));
    assert_eq!(GpuError::Output.exit_code(), 1);
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// 合成の回に `build` で書いた記録を渡し、`perf-record-check.sh --session` の終了コードと標準出力を返す。
fn session_verdict(tag: &str, build: &BuildInfo) -> (Option<i32>, String) {
    let _serial = crate::process_tests::real_process_guard();
    let dir = TempDir::new(tag);
    let runs_dir = dir.0.join("runs");
    // 検査は記録を置くディレクトリを自分と root 以外が書き換えられると止めるので、umask によらず作るときから `0o700`。
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&runs_dir)
            .unwrap();
    }
    let config = config_in(&runs_dir);
    let mut out = Vec::new();
    // probe の時刻は回の窓の中に置く。
    let (result, _, _) = run_default_with(&config, &mut out, true, build);
    assert_eq!(result, Ok(()));
    let session = dir.0.join("session.json");
    // 検査は採否に使う記録のファイルも自分と root 以外が書き換えられると止めるので、新しく作るときから `0o600`
    // （umask によらず、作った後に権限を変えない）。
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let body = format!(
            "{{\"schema_version\":\"1\",\"session\":\"{SESSION_ID}\",\"machine\":\"{MACHINE}\",\
\"asked_utc\":\"2000-01-01T00:00:00Z\",\"answered_utc\":\"2000-01-01T00:01:00Z\",\
\"started_utc\":\"2000-01-01T00:01:30Z\",\"ended_utc\":\"2000-01-01T00:04:00Z\",\"owner_answer\":1,\
\"run_ids\":[\"{RUN_ID}\"],\"interrupted\":false,\"low_power_mode\":false,\
\"resident_process_stopped\":\"not-stopped\",\"gui_login_state\":\"logged-out\"}}\n"
        );
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&session)
            .unwrap()
            .write_all(body.as_bytes())
            .unwrap();
    }
    let record = runs_dir.join(format!("{RUN_ID}.json"));
    let output = Command::new("bash")
        .arg(repo_root().join("scripts/perf-record-check.sh"))
        .arg("--session")
        .arg(&session)
        .arg(&record)
        .output()
        .unwrap();
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

#[test]
fn the_written_record_is_eligible_in_a_synthetic_session() {
    let (code, stdout) = session_verdict("session", &build_info());
    assert_eq!(code, Some(0), "stdout: {stdout}");
    assert_eq!(stdout, "session: eligible\nrun 1: eligible\n");
}

#[test]
fn a_record_written_with_the_validation_layers_enabled_is_excluded_from_the_session() {
    let mut build = build_info();
    build.validation_layers = ValidationLayers::Enabled;
    let (code, stdout) = session_verdict("session-validation", &build);
    assert_eq!(code, Some(1), "stdout: {stdout}");
    assert_eq!(
        stdout,
        "session: eligible\nrun 1: excluded: validation-layers-enabled\n"
    );
}

#[cfg(unix)]
mod probe_process {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// 一時ディレクトリに実行できる偽のスクリプトを書く。
    fn script(dir: &TempDir, body: &str) -> PathBuf {
        let path = dir.0.join("probe.sh");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
    fn the_probe_runs_with_the_probe_argument_and_returns_its_stdout() {
        let _serial = crate::process_tests::real_process_guard();
        let dir = TempDir::new("p-ok");
        let path = script(&dir, "[ \"$1\" = probe ] || exit 3\nprintf '{\"k\":1}'");
        assert_eq!(run_probe(&path), Ok(b"{\"k\":1}".to_vec()));
    }

    #[test]
    fn a_probe_that_exits_nonzero_is_a_failure_even_with_output() {
        let _serial = crate::process_tests::real_process_guard();
        let dir = TempDir::new("p-exit1");
        let path = script(&dir, "printf '{}'\nexit 1");
        assert_eq!(
            run_probe(&path),
            Err(GpuError::Probe(RunFailure(FailureStage::ExitStatus, None)))
        );
    }

    #[test]
    fn a_probe_with_oversized_output_or_no_such_file_is_a_failure() {
        let _serial = crate::process_tests::real_process_guard();
        let dir = TempDir::new("p-big");
        let path = script(&dir, &format!("head -c {} /dev/zero", PROBE_MAX_BYTES + 1));
        // 出力が上限を超える probe は、読み取りの上限か書き込み側の終了のどちらかで落ちる（段は 1 つに決まらない）。
        assert!(matches!(run_probe(&path), Err(GpuError::Probe(_))));
        assert_eq!(
            run_probe(&dir.0.join("absent.sh")),
            Err(GpuError::Probe(RunFailure(FailureStage::ExitStatus, None)))
        );
    }

    /// 偽のスクリプトを時間切れまで流し、スクリプトが書いた pid の列を返す。
    ///
    /// `body_for` は pid を書き出すファイルのパス（`names` と同じ順）を受けてスクリプトの本体を返す。
    /// 負荷が高いとスクリプトが書く前に時間切れになりうるので、pid が 1 つも出なかった実行（スクリプトが
    /// 始まっていない）だけを最大 3 回やり直す。出た pid が止まっていないことの確認は呼び手が行う。
    fn run_until_started(
        tag: &str,
        names: &[&str],
        body_for: impl Fn(&[PathBuf]) -> String,
    ) -> Vec<String> {
        for attempt in 0..3 {
            let dir = TempDir::new(&format!("{tag}-{attempt}"));
            let files: Vec<PathBuf> = names.iter().map(|n| dir.0.join(n)).collect();
            let path = script(&dir, &body_for(&files));
            let started = std::time::Instant::now();
            // 期限切れ。残りの短い待ちで `ps` が間に合わないと、観測できない段で止まる（どちらも期限による失敗）。
            assert!(
                matches!(
                    run_probe_with_grace(&path, Duration::from_secs(2), Duration::from_millis(100)),
                    Err(GpuError::Probe(RunFailure(
                        FailureStage::Expired | FailureStage::Unobservable,
                        _
                    )))
                ),
                "a probe that never ends must fail at the deadline"
            );
            assert!(started.elapsed() < Duration::from_secs(20));
            let pids: Vec<String> = files
                .iter()
                .filter_map(|f| std::fs::read_to_string(f).ok())
                .map(|t| t.trim().to_owned())
                .filter(|t| !t.is_empty())
                .collect();
            if pids.len() == files.len() {
                return pids;
            }
        }
        panic!("the probe script never started");
    }

    /// 試験の一時ディレクトリの中のファイルの名前（スクリプトにはこの相対名だけを書く）。
    fn file_name(path: &Path) -> &str {
        path.file_name()
            .and_then(|n| n.to_str())
            .expect("fixed ASCII name")
    }

    /// 短い上限で `body` の偽のスクリプトを流し、時間切れの失敗と、子が残らないことを確かめる。
    fn assert_times_out_and_leaves_no_child(tag: &str, body: &str) {
        let pids = run_until_started(tag, &["pid"], |files| {
            // パスはスクリプトに埋め込まず、スクリプトのディレクトリからの相対名で書く。
            format!(
                "d=$(dirname \"$0\")\necho $$ > \"$d/{}\"\n{body}",
                file_name(&files[0])
            )
        });
        assert!(stopped(&pids[0]), "the probe child is still running");
    }

    #[test]
    fn a_probe_that_never_prints_or_ends_times_out_and_is_killed() {
        let _serial = crate::process_tests::real_process_guard();
        assert_times_out_and_leaves_no_child("p-hang", "exec sleep 30");
    }

    #[test]
    fn a_probe_that_closes_stdout_but_never_ends_times_out_and_is_killed() {
        let _serial = crate::process_tests::real_process_guard();
        assert_times_out_and_leaves_no_child("p-closed", "exec 1>&-\nexec sleep 30");
    }

    /// `pid` の process が動いていない（無い、または回収待ちの `Z`）ことを、短い期限の中で繰り返し確かめる。
    ///
    /// `ps -o stat=` で無い、または `Z` で始まる（回収待ち）なら止まっている。動いている間は繰り返す。`ps` が観測に
    /// 失敗したときは、無いことと取り違えずに試験を落とす（`process_tests::real::ps_stat`）。
    fn stopped(pid: &str) -> bool {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            // 観測の失敗は `ps_stat` が試験を落とす（無いことと取り違えない）。
            if crate::process_tests::real::ps_stat(pid).is_none_or(|stat| stat.starts_with('Z')) {
                return true;
            }
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// 孫を持つ偽のスクリプトを短い上限で流し、直下の子も孫も残らないことを確かめる。
    fn assert_descendant_is_gone(tag: &str, prelude: &str) {
        // 孫の pid、続けて自分の pid の順に書く（自分の pid が出ていれば孫の pid も出ている）。
        let pids = run_until_started(tag, &["grand", "pid"], |files| {
            format!(
                "d=$(dirname \"$0\")\n{prelude}\nsleep 30 &\necho $! > \"$d/{}\"\necho $$ > \"$d/{}\"\nwhile :; do sleep 1; done",
                file_name(&files[0]),
                file_name(&files[1])
            )
        });
        for pid in &pids {
            assert!(stopped(pid), "a process of the probe is still running");
        }
    }

    #[test]
    fn a_timed_out_probe_leaves_no_grandchild() {
        let _serial = crate::process_tests::real_process_guard();
        assert_descendant_is_gone("p-grand", "");
    }

    #[test]
    fn a_probe_group_that_ignores_term_is_killed_after_the_grace() {
        let _serial = crate::process_tests::real_process_guard();
        assert_descendant_is_gone("p-ignore-term", "trap '' TERM");
    }

    #[test]
    fn a_probe_that_finishes_after_its_deadline_is_a_failure() {
        let _serial = crate::process_tests::real_process_guard();
        let dir = TempDir::new("p-late");
        let path = script(&dir, "sleep 1\nprintf '{}'");
        assert!(
            matches!(
                run_probe_with_grace(&path, Duration::from_millis(200), Duration::from_millis(50)),
                Err(GpuError::Probe(RunFailure(
                    FailureStage::Expired | FailureStage::Unobservable,
                    _
                )))
            ),
            "a probe that ends after its deadline must fail"
        );
    }

    #[test]
    fn a_failing_probe_script_leaves_no_record_through_run_with() {
        let _serial = crate::process_tests::real_process_guard();
        let dir = TempDir::new("p-run");
        let bad = script(&dir, "printf '{\"unavailable\":[\"x\"]}'\nexit 1");
        let out_dir = dir.0.join("out");
        std::fs::create_dir_all(&out_dir).unwrap();
        let config = config_in(&out_dir);
        let measured = Cell::new(false);
        let secs = Cell::new(WALL_START);
        let result = run_with(
            &config,
            &build_info(),
            &mut Vec::new(),
            || run_probe(&bad),
            || {
                measured.set(true);
                Ok(synthetic_times(true))
            },
            clock(&secs),
            base_of(&config),
        );
        assert_eq!(
            result,
            Err(GpuError::Probe(RunFailure(FailureStage::ExitStatus, None)))
        );
        assert!(!measured.get());
        assert_eq!(std::fs::read_dir(&out_dir).unwrap().count(), 0);
    }
}

#[test]
fn run_main_exits_2_for_usage_errors_with_an_empty_stdout() {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_main(["--run-id".into(), "r1".into()], &mut out, &mut err);
    assert_eq!(code, 2);
    assert!(out.is_empty());
    assert_eq!(
        String::from_utf8(err).unwrap(),
        "error: usage: --repo-commit is required\n"
    );
}

#[cfg(unix)]
#[test]
fn run_main_rejects_a_non_utf8_argument_with_exit_code_2() {
    use std::os::unix::ffi::OsStringExt;
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_main(
        [std::ffi::OsString::from_vec(vec![0xff])],
        &mut out,
        &mut err,
    );
    assert_eq!(code, 2);
    assert!(out.is_empty());
    assert_eq!(
        String::from_utf8(err).unwrap(),
        "error: usage: invalid value\n"
    );
}

#[cfg(not(target_os = "macos"))]
#[test]
fn run_main_fails_with_exit_code_1_outside_macos() {
    let dir = TempDir::new("nonmac");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let argv: Vec<std::ffi::OsString> = full_args(dir.0.to_str().unwrap())
        .into_iter()
        .map(Into::into)
        .collect();
    assert_eq!(run_main(argv, &mut out, &mut err), 1);
    assert!(out.is_empty());
    assert_eq!(
        String::from_utf8(err).unwrap(),
        "error: measurement is supported on macOS only\n"
    );
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 0);
}

/// 実の device で測り、記録を 1 つ書く。固定の sha256 に合うソースと実在の probe のスクリプトが要る。
///
/// ハーネスの中では測らず、環境変数 `GPU_RESOLUTION_BIN` が指す、印を付けてビルドした
/// `gpu-resolution` を子として起動する。`--repo-commit` はそのビルド元の commit（このリポジトリの `HEAD`）を渡す。
#[cfg(target_os = "macos")]
#[test]
#[ignore = "needs a device, the pinned kernel source, the probe script and GPU_RESOLUTION_BIN; run only in a dedicated device session"]
fn the_device_run_writes_one_record() {
    // `git` と bin の 2 つの子の起動を、ほかの子を起動する試験と直列にする（`--include-ignored` で一緒に流れても、
    // パイプの書き込み端がほかの試験の子へ漏れない）。
    let _serial = crate::process_tests::real_process_guard();
    let bin = std::env::var_os("GPU_RESOLUTION_BIN")
        .filter(|v| !v.is_empty())
        .expect("GPU_RESOLUTION_BIN must name the gpu-resolution built with the build mark");
    let source = std::env::var_os("FANDHE_SILICON_ELEMENTWISE_SOURCE")
        .filter(|v| !v.is_empty())
        .expect("kernel source path env is not set");
    let head = Command::new("git")
        .arg("-C")
        .arg(repo_root())
        .args(["rev-parse", "--verify", "HEAD"])
        .output()
        .expect("git must run");
    assert!(head.status.success(), "cannot read HEAD");
    let head = String::from_utf8(head.stdout).unwrap().trim().to_owned();
    let dir = TempDir::new("device");
    let mut argv = full_args(dir.0.to_str().unwrap());
    let set = |argv: &mut Vec<String>, key: &str, value: String| {
        let at = argv.iter().position(|a| a == key).unwrap();
        argv[at + 1] = value;
    };
    set(
        &mut argv,
        "--probe-script",
        repo_root()
            .join("scripts/metal-session.sh")
            .to_str()
            .unwrap()
            .to_owned(),
    );
    set(
        &mut argv,
        "--kernel-source",
        source.to_str().unwrap().to_owned(),
    );
    set(&mut argv, "--repo-commit", head);
    let output = Command::new(bin).args(&argv).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(dir.0.join(format!("{RUN_ID}.json")).is_file());
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn a_validation_variable_that_is_present_enables_the_layers_whatever_its_value() {
    use std::ffi::OsString;
    let with = |present: &'static [(&'static str, &'static str)]| {
        validation_layers_from(move |name| {
            present
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| OsString::from(v))
        })
    };
    assert_eq!(with(&[]), ValidationLayers::Disabled);
    assert_eq!(with(&[("MTL_DEBUG_LAYER", "1")]), ValidationLayers::Enabled);
    assert_eq!(
        with(&[("MTL_SHADER_VALIDATION", "0")]),
        ValidationLayers::Enabled
    );
    assert_eq!(with(&[("MTL_DEBUG_LAYER", "")]), ValidationLayers::Enabled);
    assert_eq!(
        with(&[("MTL_DEBUG_LAYER", "1"), ("MTL_SHADER_VALIDATION", "1")]),
        ValidationLayers::Enabled
    );
    assert_eq!(with(&[("OTHER", "1")]), ValidationLayers::Disabled);
}

#[test]
fn the_machine_name_must_equal_the_expected_name_exactly() {
    let json = |name: &str| {
        format!("{{\"SPHardwareDataType\":[{{\"machine_name\":\"{name}\",\"other\":1}}]}}")
            .into_bytes()
    };
    let check = |bytes: Vec<u8>| confirm_machine_named(|| Ok(bytes), "Example Machine");
    assert_eq!(check(json("Example Machine")), Ok(()));
    for wrong in ["Example machine", "Example Machine ", "Example", ""] {
        assert_eq!(check(json(wrong)), Err(GpuError::Machine), "{wrong:?}");
    }
}

#[test]
fn an_unreadable_machine_output_is_refused() {
    let check = |bytes: &[u8]| confirm_machine_named(|| Ok(bytes.to_vec()), "Example Machine");
    for bad in [
        &b""[..],
        b"not json",
        b"{}",
        b"{\"SPHardwareDataType\":[]}",
        b"{\"SPHardwareDataType\":{}}",
        b"{\"SPHardwareDataType\":[{}]}",
        b"{\"SPHardwareDataType\":[{\"machine_name\":null}]}",
        b"{\"SPHardwareDataType\":[{\"machine_name\":7}]}",
    ] {
        assert_eq!(check(bad), Err(GpuError::Machine));
    }
    // 読めない出力は文言に中身を含まない。
    assert_eq!(
        GpuError::Machine.to_string(),
        "machine name could not be confirmed"
    );
    // コマンドの失敗はそのまま返る。
    assert_eq!(
        confirm_machine_named(|| Err(GpuError::Machine), "Example Machine"),
        Err(GpuError::Machine)
    );
}

#[test]
fn the_profile_is_recorded_only_for_the_two_standard_builds() {
    assert_eq!(
        profile_from("debug", "debug", "0", true),
        Ok(BuildProfile::Dev)
    );
    assert_eq!(
        profile_from("release", "release", "3", false),
        Ok(BuildProfile::Release)
    );
    let rejected = [
        // 標準でない組。
        ("debug", "debug", "0", false),
        ("release", "release", "3", true),
        ("", "debug", "0", true),
        ("bench", "release", "3", false),
        // 最適化の水準が違う（`CARGO_PROFILE_RELEASE_OPT_LEVEL=2` など）。
        ("release", "release", "2", false),
        ("debug", "debug", "1", true),
        ("debug", "debug", "", true),
        // カスタムプロファイル・形が想定と違う `OUT_DIR`（ディレクトリ名が空）。
        ("release", "", "3", false),
        ("debug", "", "0", true),
        ("debug", "custom", "0", true),
        // `PROFILE` とディレクトリ名の食い違い。
        ("release", "debug", "3", false),
    ];
    for (profile, dir, opt, assertions) in rejected {
        assert_eq!(
            profile_from(profile, dir, opt, assertions),
            Err(GpuError::Build(BuildFault::Profile)),
            "{profile:?} {dir:?} {opt:?} {assertions}"
        );
    }
}

#[test]
fn the_profile_directory_is_taken_from_the_end_of_the_out_dir() {
    use crate::build_inputs::{embedded_profile_dir, profile_dir_from_out_dir};
    let debug_out = "/t/target/debug/build/pkg-1a2b/out";
    assert_eq!(profile_dir_from_out_dir(debug_out), Some("debug"));
    assert_eq!(
        profile_dir_from_out_dir("/t/target/aarch64-apple-darwin/custom/build/p-1/out"),
        Some("custom")
    );
    // cargo の新しい配置（`build/<pkg>/<hash>/out`）。
    assert_eq!(
        profile_dir_from_out_dir("/t/target/release/build/pkg/0123abcd/out"),
        Some("release")
    );
    assert_eq!(
        profile_dir_from_out_dir("/t/target/release/other/pkg/0123abcd/out"),
        None
    );
    assert_eq!(profile_dir_from_out_dir("/out"), None);
    assert_eq!(profile_dir_from_out_dir("build/pkg/out"), None);
    // 埋めるのは `debug`・`release` のときだけ。ほかは空。
    assert_eq!(embedded_profile_dir(debug_out), "debug");
    assert_eq!(
        embedded_profile_dir("/t/target/x86_64-unknown-linux-gnu/release/build/p/out"),
        "release"
    );
    for other in [
        "/t/target/custom/build/pkg/out",
        "/t/target/debug/build/pkg/other",
        "/t/target/debug/notbuild/pkg/out",
        "out",
        "",
    ] {
        assert_eq!(embedded_profile_dir(other), "", "{other:?}");
    }
}

#[test]
fn environment_values_are_embedded_only_when_they_fit_the_allowed_characters() {
    use crate::build_inputs::{only_allowed, target_features_value};
    assert_eq!(only_allowed("release"), "release");
    assert_eq!(only_allowed("s"), "s");
    for bad in ["", "a b", "a\nb", "a=b", "a;b", "é", "a/b", "a\"b"] {
        assert_eq!(only_allowed(bad), "", "{bad:?}");
    }
    assert_eq!(target_features_value(""), "");
    assert_eq!(
        target_features_value("neon,aes,v8.4a,rustc_x+y-z"),
        "neon,aes,v8.4a,rustc_x+y-z"
    );
    // 収まらない値は、feature なしとして通らない印（記録の形に合わない）にする。
    for bad in ["neon\nx", "a b", "a=b", "é"] {
        let marked = target_features_value(bad);
        assert_eq!(
            target_features_from(&marked),
            Err(GpuError::Value),
            "{bad:?}"
        );
    }
}

#[test]
fn target_features_are_sorted_deduplicated_and_validated() {
    let names = |s: &str| {
        target_features_from(s).map(|v| v.iter().map(|t| t.as_str().to_owned()).collect::<Vec<_>>())
    };
    assert_eq!(names(""), Ok(Vec::new()));
    assert_eq!(
        names("sha2,aes,neon,aes"),
        Ok(vec!["aes".to_owned(), "neon".to_owned(), "sha2".to_owned()])
    );
    for bad in ["neon,", ",neon", "a b", "_x", "a/b"] {
        assert_eq!(names(bad), Err(GpuError::Value), "{bad:?}");
    }
}

/// このテストのビルドが埋めた値は、埋めた形のまま記録の値になる（手元の target の feature の名前がすべて通る）。
///
/// プロファイルは、このテスト自体のビルドの条件で結果が決まる。標準の dev・release で上書きが無ければ受け、
/// そうでなければ拒む（`CARGO_PROFILE_DEV_DEBUG=0` などで流したときも、拒むことを確かめるだけで失敗にしない）。
/// 標準だけを受ける規則そのものは、固定の入力の試験（`profile_from`・`reject_profile_overrides`）が確かめる。
#[test]
fn the_embedded_build_settings_are_recordable() {
    let features = target_features_from(env!("CLOCK_RESOLUTION_TARGET_FEATURES")).unwrap();
    let names: Vec<_> = features.iter().map(|t| t.as_str().to_owned()).collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);
    let standard = env!("CLOCK_RESOLUTION_PROFILE_OVERRIDES").is_empty()
        && matches!(
            (
                env!("CLOCK_RESOLUTION_PROFILE"),
                env!("CLOCK_RESOLUTION_PROFILE_DIR"),
                env!("CLOCK_RESOLUTION_OPT_LEVEL"),
                cfg!(debug_assertions),
            ),
            ("debug", "debug", "0", true) | ("release", "release", "3", false)
        );
    assert_eq!(embedded_build_profile().is_ok(), standard);
}

#[test]
fn the_current_build_info_carries_the_embedded_settings() {
    // 印の無いビルド（通常の試験のビルド）では作れない。印のあるビルドでは埋めた設定がそのまま入る。
    let current = match BuildInfo::current(env!("CLOCK_RESOLUTION_PINNED_BUILD")) {
        Ok(current) => current,
        Err(e) => {
            // `Err` を許すのは、埋めた印が空のときだけ。40 桁の SHA が埋まっているのに `Err` なら失敗にする。
            assert_eq!(e, GpuError::Build(BuildFault::Unpinned));
            assert_eq!(
                env!("CLOCK_RESOLUTION_PINNED_BUILD"),
                "",
                "a pinned build must produce a BuildInfo"
            );
            return;
        }
    };
    assert_eq!(
        current.target_features,
        target_features_from(env!("CLOCK_RESOLUTION_TARGET_FEATURES")).unwrap()
    );
    assert_eq!(current.build_profile, embedded_build_profile().unwrap());
}

#[test]
fn the_launch_total_is_bounded_by_the_exactly_countable_limit() {
    let limit = 1_usize << 24;
    assert_eq!(check_launch_total(limit, 16_777_216.0), Ok(()));
    assert_eq!(
        check_launch_total(limit + 1, 16_777_217.0),
        Err(GpuError::Value)
    );
    assert_eq!(check_launch_total(1020, 1020.0), Ok(()));
    assert_eq!(check_launch_total(1020, 1019.0), Err(GpuError::Value));
    assert_eq!(check_launch_total(0, 0.0), Ok(()));
    assert_eq!(check_launch_total(70_000, 70_000.0), Ok(()));
}

#[test]
fn empty_path_arguments_are_usage_errors() {
    for key in ["--out-dir", "--probe-script", "--kernel-source"] {
        let mut argv = full_args("out");
        let at = argv.iter().position(|a| a == key).unwrap();
        argv[at + 1] = String::new();
        let err = parse_gpu_args(&argv).unwrap_err();
        assert!(matches!(err, GpuError::Usage(_)), "{key}");
        assert_eq!(err.exit_code(), 2);
    }
}

#[test]
fn a_failing_stdout_after_the_record_keeps_the_record_and_blocks_a_rerun() {
    struct Failing;
    impl std::io::Write for Failing {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("write"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let dir = TempDir::new("stdout-keep");
    let config = config_in(&dir.0);
    let secs = Cell::new(WALL_START);
    let first = run_with(
        &config,
        &build_info(),
        &mut Failing,
        bracketing_probes(),
        || Ok(synthetic_times(true)),
        clock(&secs),
        base_of(&config),
    );
    assert_eq!(first, Err(GpuError::Output));
    assert!(dir.0.join(format!("{RUN_ID}.json")).is_file());
    let (second, probes, measured) = run_default(&config, &mut Vec::new(), true);
    assert_eq!(second, Err(GpuError::FileExists));
    assert_eq!((probes, measured), (0, false));
}

#[test]
fn an_option_value_starting_with_a_dash_is_a_usage_error() {
    let set = |key: &str, value: &str| {
        let mut argv = full_args("out");
        let at = argv.iter().position(|a| a == key).unwrap();
        argv[at + 1] = value.to_owned();
        parse_gpu_args(&argv)
    };
    // 値が欠けて次のオプションを値として取った形。
    for key in [
        "--run-id",
        "--session-ref",
        "--repo-commit",
        "--out-dir",
        "--probe-script",
        "--kernel-source",
        "--cpu",
        "--os-version",
        "--rustc-version",
        "--xcode-version",
        "--metal-toolchain",
    ] {
        let err = set(key, "--extra").unwrap_err();
        assert!(matches!(err, GpuError::Usage(_)), "{key}");
        assert_eq!(err.exit_code(), 2);
    }
    // `./` を付けた `-` 始まりのパスは通る。
    let ok = set("--out-dir", "./-dir").unwrap();
    assert_eq!(ok.out_dir, PathBuf::from("./-dir"));
    assert!(set("--probe-script", "./-probe.sh").is_ok());
    assert!(set("--kernel-source", "./-kernel.metal").is_ok());
}

#[test]
fn the_deadline_is_checked_before_the_child_is_polled() {
    use crate::process::must_terminate_before_poll;
    use std::time::Instant;
    let deadline = Instant::now();
    assert!(must_terminate_before_poll(deadline, deadline));
    assert!(must_terminate_before_poll(
        deadline + Duration::from_millis(1),
        deadline
    ));
    assert!(!must_terminate_before_poll(
        deadline,
        deadline + Duration::from_millis(1)
    ));
}

#[test]
fn a_profile_override_in_the_environment_is_refused() {
    assert_eq!(reject_profile_overrides(""), Ok(()));
    assert_eq!(
        reject_profile_overrides("CARGO_PROFILE_RELEASE_LTO"),
        Err(GpuError::Build(BuildFault::ProfileOverride))
    );
    assert_eq!(
        reject_profile_overrides("CARGO_PROFILE_DEV_OPT_LEVEL,CARGO_PROFILE_RELEASE_PANIC"),
        Err(GpuError::Build(BuildFault::ProfileOverride))
    );
}

#[test]
fn a_build_with_extra_rustflags_is_refused() {
    assert_eq!(reject_extra_rustflags(""), Ok(()));
    assert_eq!(
        reject_extra_rustflags("1"),
        Err(GpuError::Build(BuildFault::ExtraRustflags))
    );
}

#[test]
fn each_build_fault_has_its_own_fixed_message_and_exit_code_one() {
    let cases = [
        (BuildFault::Unpinned, "the build has no pin mark"),
        (
            BuildFault::CommitMismatch,
            "the pinned commit differs from --repo-commit",
        ),
        (BuildFault::ExtraRustflags, "extra rustc flags were set"),
        (
            BuildFault::ProfileOverride,
            "profile overrides were set in the environment",
        ),
        (
            BuildFault::Profile,
            "the build profile is neither the standard dev nor release",
        ),
    ];
    for (fault, text) in cases {
        let error = GpuError::Build(fault);
        assert_eq!(
            error.to_string(),
            format!("build cannot be recorded: {text}")
        );
        assert_eq!(error.exit_code(), 1);
    }
}

/// 外へ出る処理の呼び出しを 1 つの列に記録する `run_steps` の呼び出し。
///
/// `run_steps` は出力先の安全確認で実物の子（`id`・`ls`・包み）を起動するので、実物の子を起動する試験の錠を取る。
fn run_steps_logged(config: &GpuConfig) -> (Result<(), GpuError>, Vec<&'static str>) {
    let _serial = crate::process_tests::real_process_guard();
    let log = std::cell::RefCell::new(Vec::new());
    let probe_calls = Cell::new(0_u32);
    let secs = Cell::new(WALL_START);
    let result = run_steps(
        config,
        &mut Vec::new(),
        || {
            log.borrow_mut().push("build");
            Ok(build_info())
        },
        || {
            log.borrow_mut().push("load-source");
            Ok(String::new())
        },
        || {
            log.borrow_mut().push("confirm-machine");
            Ok(())
        },
        || {
            log.borrow_mut().push("probe");
            Ok(next_probe(&probe_calls))
        },
        |_: &String| {
            log.borrow_mut().push("measure");
            Ok(synthetic_times(true))
        },
        clock(&secs),
        test_pin,
    );
    (result, log.into_inner())
}

#[test]
fn an_existing_record_stops_before_the_source_the_machine_check_or_any_probe() {
    let dir = TempDir::new("order");
    let config = config_in(&dir.0);
    std::fs::write(dir.0.join(format!("{RUN_ID}.json")), b"existing").unwrap();
    let (result, log) = run_steps_logged(&config);
    assert_eq!(result, Err(GpuError::FileExists));
    assert!(log.is_empty(), "{log:?}");
    // 既存のファイルは触らない。
    assert_eq!(
        std::fs::read(dir.0.join(format!("{RUN_ID}.json"))).unwrap(),
        b"existing"
    );
}

#[test]
fn a_missing_output_directory_stops_before_the_source_the_machine_check_or_any_probe() {
    let dir = TempDir::new("order-nodir");
    let config = config_in(&dir.0.join("absent"));
    let (result, log) = run_steps_logged(&config);
    assert_eq!(result, Err(GpuError::MissingDirectory));
    assert!(log.is_empty(), "{log:?}");
}

#[test]
fn the_steps_run_in_the_fixed_order_when_the_precheck_passes() {
    let dir = TempDir::new("order-ok");
    let config = config_in(&dir.0);
    let (result, log) = run_steps_logged(&config);
    assert_eq!(result, Ok(()));
    assert_eq!(
        log,
        [
            "build",
            "load-source",
            "confirm-machine",
            "probe",
            "measure",
            "probe"
        ]
    );
}

#[test]
fn a_build_without_the_pin_or_from_another_commit_is_refused() {
    let sha = "0123456789abcdef0123456789abcdef01234567";
    assert_eq!(reject_unpinned_build(sha, sha), Ok(()));
    // 印が空・形が違う印は印が無い扱い、印が `--repo-commit` と食い違えば commit の食い違いとして、別々の理由で拒む。
    for (pinned, commit, fault) in [
        ("", sha, BuildFault::Unpinned),
        ("", "", BuildFault::Unpinned),
        ("1", sha, BuildFault::Unpinned),
        ("1", "1", BuildFault::Unpinned),
        (
            sha,
            "fedcba9876543210fedcba9876543210fedcba98",
            BuildFault::CommitMismatch,
        ),
        (sha, "", BuildFault::CommitMismatch),
    ] {
        assert_eq!(
            reject_unpinned_build(pinned, commit),
            Err(GpuError::Build(fault)),
            "{pinned:?} {commit:?}"
        );
    }
}

#[test]
fn the_pin_is_embedded_only_when_it_is_a_40_digit_lowercase_hex() {
    use crate::build_inputs::pinned_commit_value;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    assert_eq!(pinned_commit_value(sha), sha);
    for bad in [
        "",
        "1",
        "0123456789ABCDEF0123456789abcdef01234567",
        "0123456789abcdef0123456789abcdef0123456",
        "0123456789abcdef0123456789abcdef012345678",
        "0123456789abcdef0123456789abcdef0123456g",
        "0123456789abcdef0123456789abcdef01234567\n",
        "0123456789abcdef0123456789abcdef0123456 ",
    ] {
        assert_eq!(pinned_commit_value(bad), "", "{bad:?}");
    }
}

#[test]
fn the_build_step_fails_without_the_pin_before_the_source_the_machine_check_or_any_probe() {
    let _serial = crate::process_tests::real_process_guard();
    // 手順の本体は、ビルドの段の失敗でソースの読み込み・機種の確認・probe を呼ばない。
    let dir = TempDir::new("order-unpinned");
    let config = config_in(&dir.0);
    let log = std::cell::RefCell::new(Vec::new());
    let probe_calls = Cell::new(0_u32);
    let secs = Cell::new(WALL_START);
    let result = run_steps(
        &config,
        &mut Vec::new(),
        || {
            log.borrow_mut().push("build");
            reject_unpinned_build("", &"0".repeat(40)).map(|()| build_info())
        },
        || {
            log.borrow_mut().push("load-source");
            Ok(String::new())
        },
        || {
            log.borrow_mut().push("confirm-machine");
            Ok(())
        },
        || {
            log.borrow_mut().push("probe");
            Ok(next_probe(&probe_calls))
        },
        |_: &String| {
            log.borrow_mut().push("measure");
            Ok(synthetic_times(true))
        },
        clock(&secs),
        test_pin,
    );
    assert_eq!(result, Err(GpuError::Build(BuildFault::Unpinned)));
    assert_eq!(*log.borrow(), ["build"]);
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 0);
}

/// 前後の probe の時刻と測定の開始・終了（`WALL_START` から 10 秒）を与えて `run_with` を流す。
/// 返すのは結果・書かれた記録（`.json` で終わる名前）の数。公開で残す一時のファイルは数えない。
fn run_with_probe_times(tag: &str, before: &str, after: &str) -> (Result<(), GpuError>, usize) {
    let dir = TempDir::new(tag);
    let config = config_in(&dir.0);
    let secs = Cell::new(WALL_START);
    let calls = Cell::new(0_u32);
    let result = run_with(
        &config,
        &build_info(),
        &mut Vec::new(),
        || {
            calls.set(calls.get() + 1);
            Ok(probe_json(if calls.get() == 1 { before } else { after }))
        },
        || Ok(synthetic_times(true)),
        clock(&secs),
        base_of(&config),
    );
    let records = std::fs::read_dir(&dir.0)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".json")
        })
        .count();
    (result, records)
}

#[test]
fn a_before_probe_later_than_the_start_writes_no_record() {
    // 測定の開始は 00:02:00、終了は 00:02:10。前の probe が 00:02:01 なら開始より後。
    let (result, files) = run_with_probe_times(
        "bracket-before",
        "2000-01-01T00:02:01Z",
        "2000-01-01T00:02:30Z",
    );
    assert_eq!(
        result,
        Err(GpuError::ProbeTime(ProbeTimeFault::BeforeAfterStart))
    );
    assert_eq!(files, 0);
    assert_eq!(result.unwrap_err().exit_code(), 1);
}

#[test]
fn an_after_probe_earlier_than_the_end_writes_no_record() {
    let (result, files) = run_with_probe_times(
        "bracket-after",
        "2000-01-01T00:02:00Z",
        "2000-01-01T00:02:09Z",
    );
    assert_eq!(
        result,
        Err(GpuError::ProbeTime(ProbeTimeFault::AfterBeforeEnd))
    );
    assert_eq!(files, 0);
}

#[test]
fn probe_times_equal_to_the_start_and_the_end_pass() {
    let (result, files) = run_with_probe_times(
        "bracket-equal",
        "2000-01-01T00:02:00Z",
        "2000-01-01T00:02:10Z",
    );
    assert_eq!(result, Ok(()));
    assert_eq!(files, 1);
}

#[test]
fn a_missing_probe_time_cannot_bracket_the_measurement() {
    let t = |s: &str| UtcTime::parse(s).unwrap();
    let (start, end) = (t("2000-01-01T00:02:00Z"), t("2000-01-01T00:02:10Z"));
    assert_eq!(
        check_probes_bracket(None, &start, &end, Some(&end)),
        Err(GpuError::ProbeTime(ProbeTimeFault::Missing))
    );
    assert_eq!(
        check_probes_bracket(Some(&start), &start, &end, None),
        Err(GpuError::ProbeTime(ProbeTimeFault::Missing))
    );
    assert_eq!(
        check_probes_bracket(Some(&start), &start, &end, Some(&end)),
        Ok(())
    );
}

/// 書き込みも flush も失敗する `err`。
struct BrokenErr;
impl std::io::Write for BrokenErr {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("write"))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Err(std::io::Error::other("flush"))
    }
}

/// 子の起動・待ちの段を持つ失敗を、`run_main` の `err` への書き出しの経路（`report_failed_stage` と `report_error`）に通す。
fn report_through_run_main_path(error: &GpuError, err: &mut impl std::io::Write) -> u8 {
    report_gpu_error(err, error)
}

#[test]
fn the_failed_stage_line_reaches_err_before_the_error_line() {
    let mut err = Vec::new();
    let code = report_through_run_main_path(
        &GpuError::Probe(RunFailure(FailureStage::Expired, None)),
        &mut err,
    );
    assert_eq!(code, 1);
    assert_eq!(
        String::from_utf8(err).unwrap(),
        "process stage: Expired\nerror: probe did not succeed\n"
    );
    let mut err = Vec::new();
    let code = report_through_run_main_path(
        &GpuError::MachineCommand(RunFailure(FailureStage::Spawn, None)),
        &mut err,
    );
    assert_eq!(code, 1);
    assert_eq!(
        String::from_utf8(err).unwrap(),
        "process stage: Spawn\nerror: machine name could not be confirmed\n"
    );
    // 止める段の後始末で確かめられなかったことがあれば、元の段の行の後に後始末の行を出す（段は元のまま）。
    for (cleanup, name) in [
        (CleanupFault::GroupKill, "GroupKill"),
        (CleanupFault::Reap, "Reap"),
        (CleanupFault::GroupKillAndReap, "GroupKillAndReap"),
        (CleanupFault::GroupStop, "GroupStop"),
        (CleanupFault::GroupStopAndReap, "GroupStopAndReap"),
    ] {
        let mut err = Vec::new();
        let error = GpuError::Probe(RunFailure(FailureStage::Expired, Some(cleanup)));
        assert_eq!(report_through_run_main_path(&error, &mut err), 1);
        assert_eq!(
            String::from_utf8(err).unwrap(),
            format!(
                "process stage: Expired\nprocess cleanup: {name}\nerror: probe did not succeed\n"
            )
        );
    }
    // 段の無い失敗は段の行を出さない。
    let mut err = Vec::new();
    assert_eq!(report_through_run_main_path(&GpuError::Source, &mut err), 1);
    let text = String::from_utf8(err).unwrap();
    assert!(!text.contains("process stage"));
    assert!(!text.contains("process cleanup"));
}

#[test]
fn a_failing_err_does_not_change_the_exit_code_or_panic() {
    assert_eq!(
        report_through_run_main_path(
            &GpuError::Probe(RunFailure(FailureStage::GroupStop, None)),
            &mut BrokenErr
        ),
        1
    );
    assert_eq!(
        report_through_run_main_path(&GpuError::Usage("x"), &mut BrokenErr),
        2
    );
}

/// 中断した実行が残した一時のファイルは、事前確認に引っかからず、次の実行を妨げず、消されない（今の実行の分も消さない）。
#[test]
fn a_temporary_file_left_by_an_interrupted_write_does_not_block_the_same_run_id() {
    let dir = TempDir::new("stale-temp");
    let config = config_in(&dir.0);
    let stale = dir.0.join(".tstale");
    std::fs::write(&stale, b"half").unwrap();
    let (result, _, measured) = run_default(&config, &mut Vec::new(), true);
    assert_eq!(result, Ok(()));
    assert!(measured);
    assert!(dir.0.join(format!("{RUN_ID}.json")).is_file());
    assert_eq!(std::fs::read(&stale).unwrap(), b"half");
    // 記録は 1 つだけ。一時のファイルの名前は `.t` で始まり `.json` で終わらない。今の実行の一時のファイルも消さずに残る
    // （記録と同じ inode のハードリンク。消すのは実行者）。
    let mut names: Vec<String> = std::fs::read_dir(&dir.0)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let records: Vec<&String> = names.iter().filter(|n| n.ends_with(".json")).collect();
    assert_eq!(records, [&format!("{RUN_ID}.json")]);
    let temps: Vec<&String> = names.iter().filter(|n| n.starts_with(".t")).collect();
    assert_eq!(temps.len(), 2, "{names:?}");
    assert!(temps.contains(&&".tstale".to_owned()));
    assert_eq!(names.len(), 3, "{names:?}");
}

/// 自分と root 以外が書き込める出力先は、どの手順も流さず何も作らずに拒む（終了コード 1）。
#[test]
fn an_unsafe_output_directory_is_refused_before_any_step_and_nothing_is_written() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("unsafe-out");
    std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o777)).unwrap();
    let config = config_in(&dir.0);
    let (result, log) = run_steps_logged(&config);
    let error = result.unwrap_err();
    assert!(
        matches!(&error, GpuError::OutputDir(f) if f.reason == crate::outdir::DirReason::Writable),
        "{error:?}"
    );
    assert_eq!(error.exit_code(), 1);
    assert!(
        error
            .to_string()
            .starts_with("output directory is not safe: writable by others")
    );
    assert!(log.is_empty(), "{log:?}");
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 0);
}

/// 出力先は実パスにされ、実パスの出力先に記録が書かれる（シンボリックリンク越しの指定でも）。
#[test]
fn a_symlinked_output_directory_is_written_through_its_real_path() {
    use std::os::unix::fs::symlink;
    let target = TempDir::new("real-out");
    let holder = TempDir::new("link-out");
    let link = holder.0.join("via");
    symlink(&target.0, &link).unwrap();
    let config = config_in(&link);
    let (result, log) = run_steps_logged(&config);
    assert_eq!(result, Ok(()));
    assert!(!log.is_empty());
    assert!(target.0.join(format!("{RUN_ID}.json")).is_file());
}

/// 一時のファイルを作れない失敗は、記録が既にあるという誤り（`FileExists`）にならず、記録の失敗になる。
#[test]
fn a_temporary_file_failure_is_a_record_failure_not_an_existing_record() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("temp-fail");
    std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o500)).unwrap();
    // 権限を無視する実行者（root など）では、書き込めない前提が成り立たないので流さない。
    let probe_dir = dir.0.join("probe-write");
    if std::fs::create_dir(&probe_dir).is_ok() {
        std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o700)).unwrap();
        return;
    }
    let config = config_in(&dir.0);
    let (result, _, measured) = run_default(&config, &mut Vec::new(), true);
    std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(measured);
    assert_eq!(
        result,
        Err(GpuError::Record(measure_perf::record::RecordError::Io(
            std::io::ErrorKind::PermissionDenied
        )))
    );
    assert_ne!(result, Err(GpuError::FileExists));
    assert!(!dir.0.join(format!("{RUN_ID}.json")).exists());
}

/// 試験の本体を、子として起動し直したこの試験の bin の中で流す（外側は結果だけ確かめる）。
///
/// 出力先の固定はプロセス全体の cwd を変えるので、1 プロセスの複数スレッドで流れる試験の中では行わない。内側は
/// `--test-threads=1` の別プロセスで、cwd を変えても他の試験に影響しない（SIGINT の試験と同じ形）。
///
/// 内側は本体を最後まで流した後に、試験の名前を含む完了の印の 1 行を標準出力に書く（`--nocapture` で外側へ届く）。
/// 外側は終了ステータスに加えて、その印が出たことを確かめる（名前のずれで 0 件の実行のまま成功にしない）。
fn in_child_process(test: &str, body: impl FnOnce()) {
    const MARKER: &str = "FANDHE_GPU_PIN_INNER";
    let done = format!("{MARKER}_DONE gpu_tests::{test}");
    if std::env::var_os(MARKER).is_some() {
        body();
        // libtest は `test <名前> ... ` を改行なしで先に出すので、印を独立した行にするため改行から書く。
        println!("\n{done}");
        return;
    }
    let _serial = crate::process_tests::real_process_guard();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("gpu_tests::{test}"),
            "--test-threads=1",
            "--nocapture",
        ])
        .env(MARKER, "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "the inner test failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        stdout.lines().any(|line| line == done),
        "the inner test did not run to the end:\n{stdout}"
    );
}

/// 出力先を固定した後に、経路を改名してリンクに差し替えても、記録は検査したディレクトリにだけでき、おとりには何も起きない。
#[test]
fn a_path_swapped_after_the_pin_does_not_redirect_the_record() {
    in_child_process(
        "a_path_swapped_after_the_pin_does_not_redirect_the_record",
        || {
            use std::os::unix::fs::PermissionsExt;
            let base = TempDir::new("pin-after");
            let out = base.0.join("out");
            std::fs::create_dir(&out).unwrap();
            std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o700)).unwrap();
            let held = crate::outdir::hold_out_dir(&out).unwrap();
            held.pin().unwrap();
            assert_eq!(
                std::fs::canonicalize(std::env::current_dir().unwrap()).unwrap(),
                std::fs::canonicalize(&out).unwrap()
            );
            // 固定の後に、経路を改名してリンクに差し替える。
            let decoy = base.0.join("decoy");
            std::fs::create_dir(&decoy).unwrap();
            let moved = base.0.join("moved");
            std::fs::rename(&out, &moved).unwrap();
            std::os::unix::fs::symlink(&decoy, &out).unwrap();
            crate::publish::publish_new(Path::new("."), std::ffi::OsStr::new("rec.json"), b"rec")
                .unwrap();
            assert_eq!(std::fs::read(moved.join("rec.json")).unwrap(), b"rec");
            assert_eq!(std::fs::read_dir(&decoy).unwrap().count(), 0);
            assert!(
                std::fs::symlink_metadata(&out)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
            // 検査したディレクトリには、記録と、記録と同じ inode の一時のファイル（消さずに残す）だけがある。
            assert_eq!(std::fs::read_dir(&moved).unwrap().count(), 2);
        },
    );
}

/// 固定の前に経路を差し替えたら、身元の食い違いで何も書かずに失敗する（cwd も変えない）。
#[test]
fn a_path_swapped_before_the_pin_fails_without_writing_or_changing_the_directory() {
    use std::os::unix::fs::PermissionsExt;
    let _serial = crate::process_tests::real_process_guard();
    let base = TempDir::new("pin-before");
    let out = base.0.join("out");
    std::fs::create_dir(&out).unwrap();
    std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o700)).unwrap();
    let decoy = base.0.join("decoy");
    std::fs::create_dir(&decoy).unwrap();
    let moved = base.0.join("moved");
    let config = config_in(&out);
    let cwd_before = std::env::current_dir().unwrap();
    let result = run_steps(
        &config,
        &mut Vec::new(),
        || Ok(build_info()),
        || Ok(String::new()),
        || Ok(()),
        bracketing_probes(),
        |_: &String| {
            // 測定の最中（固定の前）に、経路を差し替える。
            std::fs::rename(&out, &moved).unwrap();
            std::os::unix::fs::symlink(&decoy, &out).unwrap();
            Ok(synthetic_times(true))
        },
        clock(&Cell::new(WALL_START)),
        crate::gpu::pin_real,
    );
    let error = result.unwrap_err();
    assert!(
        matches!(&error, GpuError::OutputDir(f) if f.reason == crate::outdir::DirReason::Identity),
        "{error:?}"
    );
    assert_eq!(error.exit_code(), 1);
    assert_eq!(std::env::current_dir().unwrap(), cwd_before);
    assert_eq!(std::fs::read_dir(&decoy).unwrap().count(), 0);
    assert_eq!(std::fs::read_dir(&moved).unwrap().count(), 0);
}

/// 相対の `--out-dir` と相対の probe・ソースのパスで、本番の固定を使って最後まで通る。
/// 相対のパスは固定より前に使い終わり、子（probe）の cwd は出力先になっていない。
#[test]
fn relative_paths_run_to_the_end_with_the_real_pin_and_children_keep_the_original_directory() {
    in_child_process(
        "relative_paths_run_to_the_end_with_the_real_pin_and_children_keep_the_original_directory",
        || {
            use std::os::unix::fs::PermissionsExt;
            let base = TempDir::new("pin-relative");
            std::env::set_current_dir(&base.0).unwrap();
            std::fs::create_dir("out").unwrap();
            std::fs::set_permissions("out", std::fs::Permissions::from_mode(0o700)).unwrap();
            std::fs::write("kernel.metal", b"kernel").unwrap();
            let first = String::from_utf8(probe_json("2000-01-01T00:02:00Z")).unwrap();
            let later = String::from_utf8(probe_json("2000-01-01T00:02:30Z")).unwrap();
            std::fs::write(
                "probe.sh",
                format!(
                    "#!/bin/sh\nd=$(dirname \"$0\")\npwd -P > \"$d/cwd.txt\"\nif [ -e \"$d/seen\" ]; then printf '%s' '{later}'; else : > \"$d/seen\"; printf '%s' '{first}'; fi\n"
                ),
            )
            .unwrap();
            std::fs::set_permissions("probe.sh", std::fs::Permissions::from_mode(0o755)).unwrap();
            // `full_args` は相対の `probe.sh`・`kernel.metal` を持つ。出力先も相対の `out`。
            let config = parse_gpu_args(&full_args("out")).unwrap();
            let result = run_steps(
                &config,
                &mut Vec::new(),
                || Ok(build_info()),
                || std::fs::read_to_string(&config.kernel_source).map_err(|_| GpuError::Source),
                || Ok(()),
                || run_probe(&config.probe_script),
                |_: &String| Ok(synthetic_times(true)),
                clock(&Cell::new(WALL_START)),
                crate::gpu::pin_real,
            );
            assert_eq!(result, Ok(()));
            let real_base = std::fs::canonicalize(&base.0).unwrap();
            let real_out = real_base.join("out");
            // 記録は検査したディレクトリにでき、cwd はそこに固定されている。
            assert!(real_out.join(format!("{RUN_ID}.json")).is_file());
            assert_eq!(std::fs::canonicalize(".").unwrap(), real_out);
            // 出力先には、記録と、記録と同じ inode の一時のファイル（消さずに残す）だけがある。
            assert_eq!(std::fs::read_dir(&real_out).unwrap().count(), 2);
            // probe の cwd は出力先ではない（固定より前に起動した）。
            let probe_cwd = std::fs::read_to_string(real_base.join("cwd.txt")).unwrap();
            assert_eq!(Path::new(probe_cwd.trim()), real_base);
            assert_ne!(Path::new(probe_cwd.trim()), real_out);
        },
    );
}

#[test]
fn the_validation_layer_names_match_the_common_crate() {
    // 通常の経路は試験専用の feature に頼らず bin の定数を使うので、共通の crate の定数と値が一致することをここで照らす。
    assert_eq!(
        crate::gpu::DEBUG_LAYER_ENV,
        fandhe_silicon_core::parity::gemm_gate::DEBUG_LAYER_ENV
    );
    assert_eq!(
        crate::gpu::SHADER_VALIDATION_ENV,
        fandhe_silicon_core::parity::gemm_gate::SHADER_VALIDATION_ENV
    );
}

/// カーネルのソースの読み込み（`measure_metal_gemm_arm::source`）に FIFO のパスを渡しても、開く前の検査で拒み、
/// `open` を呼ばずに `Unreadable` を返す（書き手が現れるまで止まる `open` を避ける）。
///
/// 実物の FIFO は、試験の一時ディレクトリ（`TempDir`。置き場を確かめてから作成時から `0o700` で作る）の中だけに作る。
#[test]
fn a_fifo_given_as_the_kernel_source_is_rejected_without_blocking() {
    use measure_metal_gemm_arm::source::{
        GEMM_SOURCE_SHA256, SourceError, load_source, load_source_against,
    };
    use std::sync::mpsc;

    let dir = TempDir::new("source-fifo");
    let path = dir.0.join("fifo");
    let made = {
        let _serial = crate::process_tests::real_process_guard();
        std::process::Command::new("mkfifo")
            .arg(&path)
            .status()
            .unwrap()
    };
    assert!(made.success(), "mkfifo must work for this test");
    let (tx, rx) = mpsc::channel();
    let target = path.clone();
    std::thread::spawn(move || {
        let against = load_source_against(&target, &GEMM_SOURCE_SHA256);
        let plain = load_source(&target);
        let _ = tx.send((against, plain));
    });
    let (against, plain) = rx
        .recv_timeout(Duration::from_secs(10))
        .expect("opening a FIFO must not block");
    assert_eq!(against, Err(SourceError::Unreadable));
    assert_eq!(plain, Err(SourceError::Unreadable));
}
