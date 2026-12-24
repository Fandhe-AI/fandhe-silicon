//! 完了した回の子ごとに run の記録を作り、`runs/<run_id>.json` に書く。spec TASK-1065 のポインタ。
//!
//! - 全部の記録を作れて、書く名前がどれも無いときだけ書く。途中で失敗したら、この呼び出しが
//!   書いた記録だけを消す。
//! - 取得不能の欄を作らない。欠けがあれば [`ToolError::Record`]。
//! - エンコードと読み戻しの時間は `perf/raw/` にだけ残る。欄の割り当ては `docs/gemm-perf.md`。

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::parity::gemm_population::GemmGateArm;
use measure_perf::record::{
    AdapterBackend, BackendEnv, BaselineSourceSpec, Basis, Body, BuildProfile, CommitSha,
    DeviceName, EnvSnapshot, Envelope, Environment, Evidence, HashTable, Id, Label, Machine,
    MachineCombination, Name, OptionToken, OsName, OutputHash, PerfSamplesBody, RefId, RunRecord,
    SemVer, SessionRef, Sha256, ValidationLayers, VersionText, WgpuBaseline, write_new,
};
use measure_perf::sample::{PhaseSamples, SampleCounts, SubmissionSample};

use crate::error::ToolError;
use crate::finished::{FinishedChild, FinishedRow, read_session};
use crate::hex;
use crate::raw::RawCell;
use crate::session::read_bounded;

/// 記録に書くタスクの ID。
const TASK_ID: &str = "TASK-1065";
/// `g5`・`g7` の実行ファイルを作る feature。
const METAL_FEATURE: &str = "gemm-gate";
/// `Cargo.lock` の読みの上限（バイト）。
const MAX_LOCKFILE_BYTES: usize = 8 * 1024 * 1024;

const RELATIVE: ToolError = ToolError::Usage("a path is not absolute");
const BAD_VALUE: ToolError = ToolError::Usage("invalid record value");
const LOCKFILE: ToolError = ToolError::Io("cannot read a lockfile");
const NO_RUNS: ToolError = ToolError::Record("the runs directory is missing");
const MISSING: ToolError = ToolError::Record("a result is missing");
const INCOMPLETE: ToolError = ToolError::Record("a snapshot is incomplete");
const INVALID: ToolError = ToolError::Record("a record value is invalid");
const EXISTS: ToolError = ToolError::Record("a record already exists");
const WRITE: ToolError = ToolError::Io("cannot write a record");

/// 記録を書く指定。パスは全部絶対パス。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordConfig {
    /// 回のディレクトリ。
    pub session_dir: PathBuf,
    /// 回の ID。
    pub session_ref: String,
    /// GPU の名前。
    pub gpu: String,
    /// CPU の名前。
    pub cpu: String,
    /// OS の版。
    pub os_version: String,
    /// rustc の版。
    pub rustc_version: String,
    /// 本リポの commit。
    pub repo_commit: String,
    /// Xcode の版。
    pub xcode_version: String,
    /// Metal toolchain の版。
    pub metal_toolchain: String,
    /// `g1`・`g2` の workspace の `Cargo.lock`。
    pub wgpu_lockfile: PathBuf,
    /// `g5`・`g7` の workspace の `Cargo.lock`。
    pub metal_lockfile: PathBuf,
    /// 比較基準の wgpu の版。
    pub wgpu_version: String,
    /// 比較基準の区分。
    pub wgpu_basis: String,
}

/// 検証を通った指定の値。
struct Values {
    session_ref: Id,
    gpu: DeviceName,
    cpu: DeviceName,
    os_version: VersionText,
    rustc_version: VersionText,
    repo_commit: CommitSha,
    xcode_version: VersionText,
    metal_toolchain: VersionText,
    wgpu_lock: Sha256,
    metal_lock: Sha256,
    wgpu_version: SemVer,
    wgpu_basis: Basis,
}

fn lockfile_digest(path: &Path) -> Result<Sha256, ToolError> {
    let bytes = read_bounded(path, MAX_LOCKFILE_BYTES).map_err(|_| LOCKFILE)?;
    Sha256::parse(&hex(&sha256_bytes(&bytes))).map_err(|_| LOCKFILE)
}

fn values(config: &RecordConfig) -> Result<Values, ToolError> {
    let paths = [
        &config.session_dir,
        &config.wgpu_lockfile,
        &config.metal_lockfile,
    ];
    if !paths.iter().all(|p| p.is_absolute()) {
        return Err(RELATIVE);
    }
    let bad = |_| BAD_VALUE;
    Ok(Values {
        session_ref: Id::parse(&config.session_ref).map_err(bad)?,
        gpu: DeviceName::parse(&config.gpu).map_err(bad)?,
        cpu: DeviceName::parse(&config.cpu).map_err(bad)?,
        os_version: VersionText::parse(&config.os_version).map_err(bad)?,
        rustc_version: VersionText::parse(&config.rustc_version).map_err(bad)?,
        repo_commit: CommitSha::parse(&config.repo_commit).map_err(bad)?,
        xcode_version: VersionText::parse(&config.xcode_version).map_err(bad)?,
        metal_toolchain: VersionText::parse(&config.metal_toolchain).map_err(bad)?,
        wgpu_version: SemVer::parse(&config.wgpu_version).map_err(bad)?,
        wgpu_basis: Basis::parse(&config.wgpu_basis).map_err(bad)?,
        wgpu_lock: lockfile_digest(&config.wgpu_lockfile)?,
        metal_lock: lockfile_digest(&config.metal_lockfile)?,
    })
}

fn name(text: &str) -> Result<Name, ToolError> {
    Name::parse(text).map_err(|_| INVALID)
}

fn table(entries: &[(&str, &[u8; 32])]) -> Result<HashTable, ToolError> {
    entries
        .iter()
        .map(|(key, digest)| {
            let digest = Sha256::parse(&hex(digest)).map_err(|_| INVALID)?;
            Ok((name(key)?, digest))
        })
        .collect()
}

fn evidence(arm: GemmGateArm, raw: &RawCell) -> Result<Evidence, ToolError> {
    // `g7` のカーネルはビルドした metallib なので、成果物の表に載せる。
    let (kernel, artifact) = if arm == GemmGateArm::G7 {
        (table(&[])?, table(&[("metallib", &raw.kernel_sha256)])?)
    } else {
        (table(&[("source", &raw.kernel_sha256)])?, table(&[])?)
    };
    Ok(Evidence {
        adapter_backend: Some(AdapterBackend::Metal),
        adapter_name: Some(DeviceName::parse(&raw.device_name).map_err(|_| INVALID)?),
        kernel_sha256: Some(kernel),
        artifact_sha256: Some(artifact),
        input_sha256: Some(table(&[
            ("a", &raw.input_a_sha256),
            ("b", &raw.input_b_sha256),
        ])?),
        output_sha256: OutputHash::Sha256(
            Sha256::parse(&hex(&raw.output_sha256)).map_err(|_| INVALID)?,
        ),
    })
}

/// 全部の欄がそろった断面だけを受ける。
fn complete(snapshot: &EnvSnapshot) -> Result<EnvSnapshot, ToolError> {
    if snapshot.utc.is_none()
        || snapshot.power_source.is_none()
        || snapshot.low_power_mode.is_none()
        || snapshot.thermal_warning.is_none()
        || snapshot.loadavg.is_none()
    {
        return Err(INCOMPLETE);
    }
    Ok(snapshot.clone())
}

fn body(raw: &RawCell) -> Result<Body, ToolError> {
    let counts = SampleCounts {
        cold: raw.counts.cold(),
        warmup: raw.counts.warmup(),
        measured: raw.counts.measured(),
    };
    let mut samples = raw.submissions.iter().map(|s| SubmissionSample {
        cpu_ns: s.submit_complete_ns,
        gpu_ns: s.gpu_ns,
    });
    let cold = samples.by_ref().take(counts.cold).collect();
    let warmup = samples.by_ref().take(counts.warmup).collect();
    let measured = samples.collect();
    let total = u64::try_from(raw.submissions.len()).map_err(|_| INVALID)?;
    let samples = PhaseSamples {
        cold,
        warmup,
        measured,
    };
    PerfSamplesBody::new(counts, samples, total, total)
        .map(Body::PerfSamples)
        .map_err(|_| INVALID)
}

fn record(
    values: &Values,
    row: &FinishedRow,
    child: &FinishedChild,
) -> Result<(Id, RunRecord), ToolError> {
    let raw = child.raw.as_ref().ok_or(MISSING)?;
    let arm = child.process.cell.arm();
    let wgpu = matches!(arm, GemmGateArm::G1 | GemmGateArm::G2);
    let run_id = Id::parse(&child.child.run_id).map_err(|_| INVALID)?;
    let feature_set = if wgpu {
        Vec::new()
    } else {
        vec![OptionToken::parse(METAL_FEATURE).map_err(|_| INVALID)?]
    };
    let environment = Environment {
        gpu: Some(values.gpu.clone()),
        cpu: Some(values.cpu.clone()),
        // 本記録は Metal の回のもの。
        os_name: Some(OsName::Macos),
        os_version: Some(values.os_version.clone()),
        rustc_version: Some(values.rustc_version.clone()),
        repo_commit: Some(values.repo_commit.clone()),
        cargo_lock_sha256: Some(if wgpu {
            values.wgpu_lock.clone()
        } else {
            values.metal_lock.clone()
        }),
        build_profile: Some(BuildProfile::Release),
        feature_set: Some(feature_set),
        target_features: Some(Vec::new()),
        shader_compile_options: Some(Vec::new()),
        library_versions: Some(BTreeMap::new()),
        validation_layers: Some(ValidationLayers::Disabled),
        backend_env: BackendEnv::Metal {
            xcode_version: Some(values.xcode_version.clone()),
            metal_toolchain: Some(values.metal_toolchain.clone()),
        },
        before: complete(&row.before)?,
        after: complete(&row.after)?,
    };
    let envelope = Envelope {
        run_id: run_id.clone(),
        task_ids: vec![RefId::parse(TASK_ID).map_err(|_| INVALID)?],
        behavior_ids: Vec::new(),
        machine_combination: MachineCombination::MetalMacMini,
        machine: Machine::MacMini,
        label: Label::Pending,
        started_utc: child.child.started_utc.clone(),
        ended_utc: child.child.ended_utc.clone(),
        session_ref: SessionRef::Session(values.session_ref.clone()),
        evidence: evidence(arm, raw)?,
        environment,
        wgpu_baseline: wgpu.then(|| WgpuBaseline {
            version: Some(values.wgpu_version.clone()),
            source: BaselineSourceSpec::CratesIo,
            lockfile_sha256: Some(values.wgpu_lock.clone()),
            basis: values.wgpu_basis.clone(),
        }),
    };
    let record = RunRecord::new(envelope, body(raw)?).map_err(|_| INVALID)?;
    // 書き出せない値は、1 件も書く前に見つける。
    record.to_json().map_err(|_| INVALID)?;
    Ok((run_id, record))
}

/// 記録を書き、書いた数を返す。
///
/// - エラー: 指定の値の誤りは [`ToolError::Usage`]。完了していない回、結果や断面の欠け、
///   既にある記録は [`ToolError::Record`]。書き出しの失敗は [`ToolError::Io`]。
///   どの失敗でも、この呼び出しが書いた記録は残さない。
pub fn write_run_records(config: &RecordConfig) -> Result<usize, ToolError> {
    let values = values(config)?;
    let session = read_session(&config.session_dir, ToolError::Record)?;
    let runs = config.session_dir.join("runs");
    if !fs::metadata(&runs).is_ok_and(|m| m.is_dir()) {
        return Err(NO_RUNS);
    }
    let mut records = Vec::new();
    for row in &session.rows {
        for child in &row.children {
            let (run_id, record) = record(&values, row, child)?;
            records.push((runs.join(format!("{}.json", run_id.as_str())), record));
        }
    }
    for (path, _) in &records {
        match fs::symlink_metadata(path) {
            Ok(_) => return Err(EXISTS),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(_) => return Err(WRITE),
        }
    }
    for (written, (path, record)) in records.iter().enumerate() {
        if write_new(path, record).is_err() {
            for (path, _) in records.iter().take(written) {
                // 消せなくても、返すのは書き出しの失敗。
                let _ = fs::remove_file(path);
            }
            return Err(WRITE);
        }
    }
    Ok(records.len())
}
