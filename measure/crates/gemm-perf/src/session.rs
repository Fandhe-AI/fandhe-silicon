//! 計画の順に子を 1 つずつ起動して、行の前後の環境の断面と子ごとの結果を残す回の流れ。
//! spec TASK-1065 のポインタ。流す前の確かめ・止まる理由・出すファイルは `docs/gemm-perf-session.md`。
//!
//! - 流す前の確かめが全部通るまで、子も probe も起動しない。
//! - 子を起動した後の異常は、その場で全体を止めて `perf/stopped.json` を残す。流し直さない。
//! - `perf/finished.json` と `perf/stopped.json` が両方できる経路は無い。

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::parity::gemm_inputs::GemmGateRow;
use fandhe_silicon_core::parity::gemm_perf::{
    PERF_CELL_ENV, PERF_COUNTS_ENV, PERF_OUTPUT_ENV, PERF_REFERENCE_ENV, PERF_REFERENCE_SHA256_ENV,
    read_reference,
};
use fandhe_silicon_core::parity::gemm_population::GemmGateArm;
use measure_perf::evidence::{EnvSnapshot, PowerSource};
use measure_perf::jsonread;
use measure_perf::record::Id;

use crate::error::ToolError;
use crate::gatelog::{self, GateTable, KernelDigests};
use crate::hex;
use crate::launch::{ChildEnd, ChildRun, ChildSpec, child_env, read_probe, run_child};
use crate::plan::{Plan, PlannedProcess};
use crate::raw;
use crate::reference::{ReferenceFile, load_manifest};
use crate::rowfile::{self, RowChild};

/// `g1`・`g2` の実行ファイルで流す試験の名前。
const WGPU_TEST: &str = "perf_external_cell";
/// `g5`・`g7` の実行ファイルで流す試験の名前。
const METAL_TEST: &str = "perf_metal_cell";
/// 腕に渡すカーネルのソースの環境変数。
const KERNEL_SOURCE_ENV: &str = "FANDHE_SILICON_KERNEL_SOURCE";
/// 同じく sha256。
const KERNEL_SHA256_ENV: &str = "FANDHE_SILICON_KERNEL_SHA256";
/// 同じく入口の名前（`g5` だけ）。
const KERNEL_ENTRY_ENV: &str = "FANDHE_SILICON_KERNEL_ENTRY";

/// 回のディレクトリの下の、本 module が作るディレクトリ。
pub(crate) const PERF_DIR: &str = "perf";
/// 計画の写し。
pub(crate) const PLAN_COPY: &str = "plan.json";
/// 全部の子が通った回の印。
pub(crate) const FINISHED: &str = "finished.json";
const STOPPED: &str = "stopped.json";
/// 書き終える前の `finished.json`。
const FINISHED_PARTIAL: &str = "finished.json.partial";
/// 完了の記録の書式の名前。
pub(crate) const FINISHED_SCHEMA: &str = "gemm-perf-finished/1";
const STOPPED_SCHEMA: &str = "gemm-perf-stopped/1";

const RELATIVE: ToolError = ToolError::Usage("a path is not absolute");
const PLAN_DIGEST: ToolError = ToolError::Session("the plan digest does not match");
const ARTIFACT_DIGEST: ToolError = ToolError::Session("an artifact digest does not match");
const ARTIFACT_READ: ToolError = ToolError::Io("cannot read an input file");
const NO_REFERENCE: ToolError = ToolError::Reference("a reference is missing");
const BAD_REFERENCE: ToolError = ToolError::Reference("a reference file does not match");
const NO_RUNS: ToolError = ToolError::Session("the runs directory is missing");
const PERF_EXISTS: ToolError = ToolError::Session("the perf directory already exists");
const LAYOUT: ToolError = ToolError::Io("cannot create the perf directory");
const BAD_RUN_ID: ToolError = ToolError::Session("a run id would be invalid");
const STOPPED_SESSION: ToolError = ToolError::Session("the session stopped");
const NOT_RECORDED: ToolError = ToolError::Io("cannot write the session record");

/// 1 回の流れの指定。パスは全部絶対パス。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionConfig {
    /// 回のディレクトリ。下に `runs/` があり、`perf/` は無い。
    pub session_dir: PathBuf,
    /// 計画のファイル。
    pub plan: PathBuf,
    /// 計画のファイルの sha256。
    pub plan_sha256: [u8; 32],
    /// 参照と一覧のディレクトリ。
    pub reference_dir: PathBuf,
    /// 門の run の標準出力を集めたファイル。
    pub gate_log: PathBuf,
    /// `g1`・`g2` の実行ファイル。
    pub wgpu_program: PathBuf,
    /// 同じく sha256。
    pub wgpu_program_sha256: [u8; 32],
    /// `g5`・`g7` の実行ファイル。
    pub metal_program: PathBuf,
    /// 同じく sha256。
    pub metal_program_sha256: [u8; 32],
    /// `g1`・`g2` のソース。
    pub wgsl_source: PathBuf,
    /// 同じく sha256。
    pub wgsl_sha256: [u8; 32],
    /// `g5` のソース。
    pub msl_source: PathBuf,
    /// 同じく sha256。
    pub msl_sha256: [u8; 32],
    /// `g5` のソースの入口の名前。
    pub msl_entry: String,
    /// 環境の断面を出すスクリプト。
    pub probe_script: PathBuf,
    /// probe の時間の上限（秒）。
    pub probe_limit_secs: u64,
    /// run ID の前置き。
    pub run_prefix: String,
}

/// 全部の子が通った回の数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionSummary {
    /// 流した子の数。
    pub children: usize,
    /// 流した行の数。
    pub rows: usize,
}

/// 子を起動した後に止まる理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StopReason {
    Probe,
    Power,
    LowPowerMode,
    Thermal,
    ChildFailed,
    ChildTimedOut,
    OutputMissing,
    OutputInvalid,
    KernelDigest,
    ArtifactChanged,
    Io,
}

impl StopReason {
    /// `stopped.json` に書く固定の語。
    fn word(self) -> &'static str {
        match self {
            Self::Probe => "probe",
            Self::Power => "power",
            Self::LowPowerMode => "low-power-mode",
            Self::Thermal => "thermal",
            Self::ChildFailed => "child-failed",
            Self::ChildTimedOut => "child-timed-out",
            Self::OutputMissing => "output-missing",
            Self::OutputInvalid => "output-invalid",
            Self::KernelDigest => "kernel-digest",
            Self::ArtifactChanged => "artifact-changed",
            Self::Io => "io",
        }
    }
}

/// 止まった理由と、`stopped.json` に書く子の番号。
#[derive(Debug, Clone, Copy)]
struct Stop {
    reason: StopReason,
    index: u32,
}

/// 流す前の確かめを通った材料。
struct Checked {
    plan: Plan,
    gate: GateTable,
    references: Vec<ReferenceFile>,
    perf: PathBuf,
}

/// 通常のファイルだけを `limit` バイトまで読む。超える大きさは失敗。
pub(crate) fn read_bounded(path: &Path, limit: usize) -> std::io::Result<Vec<u8>> {
    let invalid = || std::io::Error::from(ErrorKind::InvalidData);
    // 通常のファイルでないものは開かない（FIFO で止まらないようにする）。
    if !fs::metadata(path)?.is_file() {
        return Err(invalid());
    }
    let limit = u64::try_from(limit).map_err(|_| invalid())?;
    let mut bytes = Vec::new();
    File::open(path)?
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if u64::try_from(bytes.len()).map_or(true, |len| len > limit) {
        return Err(invalid());
    }
    Ok(bytes)
}

/// 通常のファイルの sha256 が `wanted` と同じか。
fn digest_matches(path: &Path, wanted: [u8; 32]) -> Result<bool, ToolError> {
    if !fs::metadata(path).map_err(|_| ARTIFACT_READ)?.is_file() {
        return Err(ARTIFACT_READ);
    }
    let bytes = fs::read(path).map_err(|_| ARTIFACT_READ)?;
    Ok(sha256_bytes(&bytes) == wanted)
}

fn create_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn run_id(prefix: &str, process: &PlannedProcess) -> String {
    format!("{prefix}-{}-r{}", process.cell.id(), process.arm_run)
}

/// 流す前の確かめ。順は `docs/gemm-perf-session.md` の「流す前の確かめ」。
fn prepare(config: &SessionConfig) -> Result<Checked, ToolError> {
    let paths = [
        &config.session_dir,
        &config.plan,
        &config.reference_dir,
        &config.gate_log,
        &config.wgpu_program,
        &config.metal_program,
        &config.wgsl_source,
        &config.msl_source,
        &config.probe_script,
    ];
    if !paths.iter().all(|p| p.is_absolute()) {
        return Err(RELATIVE);
    }
    let plan_bytes = read_bounded(&config.plan, jsonread::MAX_BYTES).map_err(|_| ARTIFACT_READ)?;
    if sha256_bytes(&plan_bytes) != config.plan_sha256 {
        return Err(PLAN_DIGEST);
    }
    let plan = Plan::parse(&plan_bytes)?;
    for (path, wanted) in [
        (&config.wgpu_program, config.wgpu_program_sha256),
        (&config.metal_program, config.metal_program_sha256),
        (&config.wgsl_source, config.wgsl_sha256),
        (&config.msl_source, config.msl_sha256),
    ] {
        if !digest_matches(path, wanted)? {
            return Err(ARTIFACT_DIGEST);
        }
    }
    let log = read_bounded(&config.gate_log, jsonread::MAX_BYTES).map_err(|_| ARTIFACT_READ)?;
    let digests = KernelDigests {
        wgsl: config.wgsl_sha256,
        msl: config.msl_sha256,
    };
    let gate = gatelog::require_all(&gatelog::parse(&log)?, plan.rows(), &digests)?;
    let manifest = load_manifest(&config.reference_dir)?;
    let mut references = Vec::new();
    for &row in plan.rows() {
        let file = manifest.iter().find(|f| f.row == row).ok_or(NO_REFERENCE)?;
        // 一覧の読みは参照を照らさないので、ここで照らして値は捨てる。
        read_reference(&file.path, row, file.sha256).map_err(|_| BAD_REFERENCE)?;
        references.push(file.clone());
    }
    let perf = create_layout(&config.session_dir, &plan_bytes)?;
    let valid_ids = plan
        .processes()
        .iter()
        .map(|p| p.cell.id())
        .max_by_key(|id| id.len())
        .is_some_and(|id| Id::parse(&format!("{}-{id}-r6", config.run_prefix)).is_ok());
    if !valid_ids {
        return Err(BAD_RUN_ID);
    }
    Ok(Checked {
        plan,
        gate,
        references,
        perf,
    })
}

/// `runs/` があることを確かめて、`perf/` とその下と計画の写しを新しく作る。
fn create_layout(session_dir: &Path, plan_bytes: &[u8]) -> Result<PathBuf, ToolError> {
    if !fs::metadata(session_dir.join("runs")).is_ok_and(|m| m.is_dir()) {
        return Err(NO_RUNS);
    }
    let perf = session_dir.join(PERF_DIR);
    fs::create_dir(&perf).map_err(|e| match e.kind() {
        ErrorKind::AlreadyExists => PERF_EXISTS,
        _ => LAYOUT,
    })?;
    for name in ["raw", "stdout", "stderr", "rows"] {
        fs::create_dir(perf.join(name)).map_err(|_| LAYOUT)?;
    }
    create_new(&perf.join(PLAN_COPY), plan_bytes).map_err(|_| LAYOUT)?;
    Ok(perf)
}

/// 断面が流せる条件を満たすか。電源・低電力・熱の順に見る。
fn condition(snapshot: &EnvSnapshot) -> Result<(), StopReason> {
    if snapshot.power_source != Some(PowerSource::Ac) {
        Err(StopReason::Power)
    } else if snapshot.low_power_mode != Some(false) {
        Err(StopReason::LowPowerMode)
    } else if snapshot.thermal_warning != Some(false) {
        Err(StopReason::Thermal)
    } else {
        Ok(())
    }
}

fn probe(config: &SessionConfig, perf: &Path) -> Result<EnvSnapshot, ToolError> {
    let limit = Duration::from_secs(config.probe_limit_secs);
    read_probe(&config.probe_script, limit, perf)
}

fn probe_reason(error: ToolError) -> StopReason {
    match error {
        ToolError::Io(_) => StopReason::Io,
        _ => StopReason::Probe,
    }
}

/// 行の前の断面。probe の失敗だけは `wait` を 1 回待って読み直す。
fn probe_before(
    config: &SessionConfig,
    perf: &Path,
    wait: Duration,
) -> Result<EnvSnapshot, StopReason> {
    let snapshot = match probe(config, perf) {
        Err(ToolError::Session(_)) => {
            thread::sleep(wait);
            probe(config, perf)
        }
        other => other,
    }
    .map_err(probe_reason)?;
    condition(&snapshot)?;
    Ok(snapshot)
}

/// 行の後の断面。待ちも読み直しもしない。
fn probe_after(config: &SessionConfig, perf: &Path) -> Result<EnvSnapshot, StopReason> {
    let snapshot = probe(config, perf).map_err(probe_reason)?;
    condition(&snapshot)?;
    Ok(snapshot)
}

/// 子 1 つの起動の指定と、結果のファイルのパス。
fn child_spec(
    config: &SessionConfig,
    checked: &Checked,
    process: &PlannedProcess,
    lookup: &impl Fn(&str) -> Option<OsString>,
) -> Result<(ChildSpec, PathBuf), StopReason> {
    let reference = reference_of(checked, process.row)?;
    let output = checked
        .perf
        .join("raw")
        .join(format!("{}.json", run_id(&config.run_prefix, process)));
    let counts = checked.plan.counts();
    let mut own: Vec<(&'static str, OsString)> = vec![
        (PERF_CELL_ENV, process.cell.id().into()),
        (
            PERF_COUNTS_ENV,
            format!(
                "{},{},{}",
                counts.cold(),
                counts.warmup(),
                counts.measured()
            )
            .into(),
        ),
        (PERF_REFERENCE_ENV, reference.path.clone().into()),
        (PERF_REFERENCE_SHA256_ENV, hex(&reference.sha256).into()),
        (PERF_OUTPUT_ENV, output.clone().into()),
    ];
    let mut kernel = |source: &Path, sha256: [u8; 32]| {
        own.push((KERNEL_SOURCE_ENV, source.into()));
        own.push((KERNEL_SHA256_ENV, hex(&sha256).into()));
    };
    let (program, test) = match process.cell.arm() {
        GemmGateArm::G1 | GemmGateArm::G2 => {
            kernel(&config.wgsl_source, config.wgsl_sha256);
            (&config.wgpu_program, WGPU_TEST)
        }
        GemmGateArm::G5 => {
            kernel(&config.msl_source, config.msl_sha256);
            own.push((KERNEL_ENTRY_ENV, config.msl_entry.clone().into()));
            (&config.metal_program, METAL_TEST)
        }
        _ => (&config.metal_program, METAL_TEST),
    };
    let args = [
        "--ignored",
        "--exact",
        test,
        "--nocapture",
        "--test-threads=1",
    ];
    let spec = ChildSpec {
        program: program.clone(),
        args: args.iter().map(OsString::from).collect(),
        env: child_env(lookup, &own),
    };
    Ok((spec, output))
}

fn reference_of(checked: &Checked, row: GemmGateRow) -> Result<&ReferenceFile, StopReason> {
    // `prepare` が計画の全部の行の参照をそろえている。
    checked
        .references
        .iter()
        .find(|f| f.row == row)
        .ok_or(StopReason::Io)
}

/// 子の終わり方と結果のファイルを照らす。
fn check_output(
    checked: &Checked,
    process: &PlannedProcess,
    run: &ChildRun,
    output: &Path,
) -> Result<(), StopReason> {
    match run.end {
        ChildEnd::Success => {}
        ChildEnd::Failure => return Err(StopReason::ChildFailed),
        ChildEnd::TimedOut => return Err(StopReason::ChildTimedOut),
    }
    match fs::symlink_metadata(output) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Err(StopReason::OutputInvalid),
        Err(e) if e.kind() == ErrorKind::NotFound => return Err(StopReason::OutputMissing),
        Err(_) => return Err(StopReason::Io),
    }
    let bytes = read_bounded(output, jsonread::MAX_BYTES).map_err(|e| match e.kind() {
        ErrorKind::InvalidData => StopReason::OutputInvalid,
        _ => StopReason::Io,
    })?;
    let cell = raw::parse(&bytes).map_err(|_| StopReason::OutputInvalid)?;
    let timed = !matches!(process.cell.arm(), GemmGateArm::G1 | GemmGateArm::G2);
    if cell.cell != process.cell
        || cell.counts != checked.plan.counts()
        || cell.reference_sha256 != reference_of(checked, process.row)?.sha256
        || cell.submissions.iter().any(|s| s.gpu_ns.is_some() != timed)
    {
        return Err(StopReason::OutputInvalid);
    }
    let gate = checked.gate.get(process.cell);
    if gate.map(|g| g.kernel_sha256) != Some(cell.kernel_sha256) {
        return Err(StopReason::KernelDigest);
    }
    Ok(())
}

/// 子 1 つを起動し、結果を照らして、行の記録の 1 件を返す。
fn run_one(
    config: &SessionConfig,
    checked: &Checked,
    process: &PlannedProcess,
    lookup: &impl Fn(&str) -> Option<OsString>,
    out: &mut dyn Write,
) -> Result<RowChild, StopReason> {
    let id = run_id(&config.run_prefix, process);
    let (spec, output) = child_spec(config, checked, process, lookup)?;
    let new_file = |dir: &str| {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(checked.perf.join(dir).join(format!("{id}.txt")))
            .map_err(|_| StopReason::Io)
    };
    let (stdout, stderr) = (new_file("stdout")?, new_file("stderr")?);
    let secs = checked
        .plan
        .limits()
        .iter()
        .find(|(row, _)| *row == process.row)
        .map(|&(_, secs)| secs)
        .ok_or(StopReason::Io)?;
    let run = run_child(&spec, Duration::from_secs(secs), stdout, stderr)
        .map_err(|_| StopReason::ChildFailed)?;
    check_output(checked, process, &run, &output)?;
    writeln!(
        out,
        "index={} run_id={id} wall_ns={}",
        process.index, run.wall_ns
    )
    .map_err(|_| StopReason::Io)?;
    Ok(RowChild {
        index: process.index,
        run_id: id,
        started_utc: run.started_utc,
        ended_utc: run.ended_utc,
        wall_ns: run.wall_ns,
    })
}

/// 1 行分の子を流し、前後の断面と合わせて行の記録を書く。
fn run_row(
    config: &SessionConfig,
    checked: &Checked,
    row: GemmGateRow,
    lookup: &impl Fn(&str) -> Option<OsString>,
    out: &mut dyn Write,
) -> Result<(), Stop> {
    let processes: Vec<&PlannedProcess> = checked
        .plan
        .processes()
        .iter()
        .filter(|p| p.row == row)
        .collect();
    let first = processes.first().map_or(0, |p| p.index);
    let last = processes.last().map_or(0, |p| p.index);
    let at = |index: u32| move |reason| Stop { reason, index };
    let wait = Duration::from_secs(checked.plan.thermal_wait_secs());
    let before = probe_before(config, &checked.perf, wait).map_err(at(first))?;
    let mut children = Vec::new();
    for process in processes {
        let child = run_one(config, checked, process, lookup, out).map_err(at(process.index))?;
        children.push(child);
    }
    let after = probe_after(config, &checked.perf).map_err(at(last))?;
    let path = checked
        .perf
        .join("rows")
        .join(format!("{}.json", row.name()));
    rowfile::write(&path, row, &before, &after, &children)
        .map_err(|_| StopReason::Io)
        .map_err(at(last))
}

/// 実行ファイルと計画を照らし直してから、`finished.json` を書く。
fn finish(
    config: &SessionConfig,
    checked: &Checked,
    summary: SessionSummary,
) -> Result<(), StopReason> {
    for (path, wanted) in [
        (&config.wgpu_program, config.wgpu_program_sha256),
        (&config.metal_program, config.metal_program_sha256),
        (&config.plan, config.plan_sha256),
    ] {
        if !matches!(digest_matches(path, wanted), Ok(true)) {
            return Err(StopReason::ArtifactChanged);
        }
    }
    let text = format!(
        r#"{{"schema":"{FINISHED_SCHEMA}","children":{},"rows":{}}}"#,
        summary.children, summary.rows
    );
    // 書き終えた後に名前を変えるので、途中の失敗で `finished.json` はできない。
    let partial = checked.perf.join(FINISHED_PARTIAL);
    create_new(&partial, text.as_bytes())
        .and_then(|()| fs::rename(&partial, checked.perf.join(FINISHED)))
        .map_err(|_| StopReason::Io)
}

fn run_rows(
    config: &SessionConfig,
    checked: &Checked,
    lookup: &impl Fn(&str) -> Option<OsString>,
    out: &mut dyn Write,
) -> Result<SessionSummary, Stop> {
    for &row in checked.plan.rows() {
        run_row(config, checked, row, lookup, out)?;
    }
    let summary = SessionSummary {
        children: checked.plan.processes().len(),
        rows: checked.plan.rows().len(),
    };
    let last = checked.plan.processes().last().map_or(0, |p| p.index);
    finish(config, checked, summary).map_err(|reason| Stop {
        reason,
        index: last,
    })?;
    Ok(summary)
}

/// 計画の順に子を流す。`lookup` は子へ引き継ぐ環境変数を引く関数。
///
/// - 戻り値: 全部の子が通り、`perf/finished.json` を書けたときだけ `Ok`。
/// - 出力: 通った子ごとに `index=<n> run_id=<ID> wall_ns=<n>` の 1 行を `out` に書く。
/// - エラー: 流す前の確かめの失敗はそのまま返し、何も起動しない。起動を始めた後の失敗は
///   `perf/stopped.json` を書いて [`ToolError::Session`]（書けなければ [`ToolError::Io`]）。
pub fn run_session(
    config: &SessionConfig,
    lookup: impl Fn(&str) -> Option<OsString>,
    out: &mut dyn Write,
) -> Result<SessionSummary, ToolError> {
    let checked = prepare(config)?;
    run_rows(config, &checked, &lookup, out).map_err(|stop| {
        let text = format!(
            r#"{{"schema":"{STOPPED_SCHEMA}","reason":"{}","index":{}}}"#,
            stop.reason.word(),
            stop.index
        );
        match create_new(&checked.perf.join(STOPPED), text.as_bytes()) {
            Ok(()) => STOPPED_SESSION,
            Err(_) => NOT_RECORDED,
        }
    })
}
