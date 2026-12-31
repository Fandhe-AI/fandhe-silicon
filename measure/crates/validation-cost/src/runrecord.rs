//! 測定の行から run の記録を作り、`<runs-dir>/<run_id>.json` に書く。spec TASK-1571 のポインタ。
//!
//! - 1 つの行から、投入の時間（`submit`）とパイプラインを作る時間（`create`）の 2 つの記録を作る。
//! - 全部の記録を作れて、書く名前がどれも無いときだけ書く。
//! - 欄の割り当ては `docs/pipeline-shader-validation-cost.md`。

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use fandhe_silicon_core::hash::sha256_bytes;
use measure_perf::probe::env_snapshot_from_probe;
use measure_perf::record::{
    AdapterBackend, BackendEnv, Body, BuildProfile, CommitSha, DeviceName, EnvSnapshot, Envelope,
    Environment, Evidence, HashTable, Id, Label, Machine, MachineCombination, Name, OptionToken,
    OsName, OutputHash, PerfSamplesBody, RefId, RunRecord, SessionRef, Sha256, UtcTime,
    ValidationLayers, VersionText, write_new,
};
use measure_perf::sample::{PhaseSamples, SampleCounts, SubmissionSample};

use crate::error::ToolError;
use crate::line::{Arm, CREATIONS, Kernel, Line};
use crate::{log, read_bounded};

/// 記録に書くタスクの ID。
const TASK_ID: &str = "TASK-1571";
const MAX_LOCKFILE_BYTES: usize = 8 * 1024 * 1024;
const MAX_PROBE_BYTES: usize = 64 * 1024;

const BAD_VALUE: ToolError = ToolError::Usage("invalid record value");
const INVALID: ToolError = ToolError::Record("a record value is invalid");
const EXISTS: ToolError = ToolError::Record("a record already exists");
const WRITE: ToolError = ToolError::Io("cannot write a record");

/// 記録を書く指定。測定の行にある値（device・OS・Xcode・commit）は受けない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordConfig {
    /// 試験の標準出力。
    pub log: PathBuf,
    /// 記録を書く、在るディレクトリ。
    pub runs_dir: PathBuf,
    /// 測る前の `scripts/metal-session.sh probe` の出力。
    pub probe_before: PathBuf,
    /// 測った後の同じ出力。
    pub probe_after: PathBuf,
    /// 回の ID。
    pub session_ref: String,
    /// run の ID の先頭。
    pub run_prefix: String,
    /// CPU の名前。
    pub cpu: String,
    /// rustc の版。
    pub rustc_version: String,
    /// Metal toolchain の版。
    pub metal_toolchain: String,
    /// 製品の workspace の `Cargo.lock`。
    pub lockfile: PathBuf,
    /// 試験のビルドで有効にした feature。
    pub features: Vec<String>,
}

/// 記録が持つ時間。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Metric {
    /// 投入の時間。
    Submit,
    /// パイプラインを作る時間。
    Create,
}

impl Metric {
    pub(crate) const ALL: [Self; 2] = [Self::Submit, Self::Create];

    const fn name(self) -> &'static str {
        match self {
            Self::Submit => "submit",
            Self::Create => "create",
        }
    }
}

/// run の ID の、先頭の後ろの綴り。比べる側も、記録の中身と ID が合うかをこれで照らす。
pub(crate) fn run_id_tail(kernel: Kernel, arm: Arm, run: u64, metric: Metric) -> String {
    let (kernel, arm, metric) = (kernel.name(), arm.name(), metric.name());
    format!("-{kernel}-{arm}-r{run}-{metric}")
}

/// 全部の記録で同じ値。
pub(crate) struct Shared {
    pub(crate) session_ref: Id,
    pub(crate) cpu: DeviceName,
    pub(crate) rustc_version: VersionText,
    pub(crate) metal_toolchain: VersionText,
    pub(crate) lockfile: Sha256,
    pub(crate) features: Vec<OptionToken>,
    pub(crate) before: EnvSnapshot,
    pub(crate) after: EnvSnapshot,
}

/// 1 つの記録に固有の値。[`Shared`] とこれに無い欄は、[`build`] が決まった値か計算した値を書く。
pub(crate) struct Run {
    pub(crate) run_id: Id,
    pub(crate) kernel: Kernel,
    pub(crate) arm: Arm,
    pub(crate) started: UtcTime,
    pub(crate) ended: UtcTime,
    pub(crate) device_name: DeviceName,
    pub(crate) os_version: VersionText,
    pub(crate) repo_commit: CommitSha,
    pub(crate) xcode_version: VersionText,
    pub(crate) kernel_sha256: Sha256,
    pub(crate) program_sha256: Sha256,
    pub(crate) measured: Measured,
}

/// 測った時間と、時間の種類ごとの値。
pub(crate) enum Measured {
    /// 投入の時間。
    Submit {
        samples: PhaseSamples,
        input: Sha256,
        output: Sha256,
    },
    /// パイプラインを作る時間（ns）。流した順。
    Create(Vec<u64>),
}

/// 腕ごとの、シェーダーのコンパイルの指定の綴り。記録から腕を読み戻すときにも使う。
pub(crate) fn arm_options(arm: Arm) -> &'static [&'static str] {
    match arm {
        Arm::Plain => &["shaderValidation=default"],
        Arm::Loaded => &[
            "MTL_SHADER_VALIDATION=1",
            "MTL_SHADER_VALIDATION_DEFAULT_STATE=none",
            "shaderValidation=default",
        ],
        Arm::Enabled => &[
            "MTL_SHADER_VALIDATION=1",
            "MTL_SHADER_VALIDATION_DEFAULT_STATE=none",
            "shaderValidation=enabled",
        ],
    }
}

/// 腕のプロセスで、検証の変数が付いているか。
pub(crate) fn arm_layers(arm: Arm) -> ValidationLayers {
    match arm {
        Arm::Plain => ValidationLayers::Disabled,
        Arm::Loaded | Arm::Enabled => ValidationLayers::Enabled,
    }
}

fn snapshot(path: &Path) -> Result<EnvSnapshot, ToolError> {
    let bytes =
        read_bounded(path, MAX_PROBE_BYTES).map_err(|_| ToolError::Io("cannot read a probe"))?;
    env_snapshot_from_probe(&bytes).map_err(|_| ToolError::Record("a probe is invalid"))
}

fn options(texts: impl IntoIterator<Item = impl AsRef<str>>) -> Option<Vec<OptionToken>> {
    texts
        .into_iter()
        .map(|text| OptionToken::parse(text.as_ref()).ok())
        .collect()
}

fn shared(config: &RecordConfig) -> Result<Shared, ToolError> {
    let version = |text: &str| VersionText::parse(text).map_err(|_| BAD_VALUE);
    let lockfile = read_bounded(&config.lockfile, MAX_LOCKFILE_BYTES)
        .map_err(|_| ToolError::Io("cannot read the lockfile"))?;
    let digest: String = sha256_bytes(&lockfile)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok(Shared {
        session_ref: Id::parse(&config.session_ref).map_err(|_| BAD_VALUE)?,
        cpu: DeviceName::parse(&config.cpu).map_err(|_| BAD_VALUE)?,
        rustc_version: version(&config.rustc_version)?,
        metal_toolchain: version(&config.metal_toolchain)?,
        lockfile: Sha256::parse(&digest).map_err(|_| INVALID)?,
        features: options(&config.features).ok_or(BAD_VALUE)?,
        before: snapshot(&config.probe_before)?,
        after: snapshot(&config.probe_after)?,
    })
}

fn table(entries: &[(&str, &Sha256)]) -> Result<HashTable, ToolError> {
    entries
        .iter()
        .map(|(name, digest)| {
            let name = Name::parse(name).map_err(|_| INVALID)?;
            Ok((name, (*digest).clone()))
        })
        .collect()
}

/// 投入の時間の本体。投入の数は標本の数、語数はカーネルで決まる。
fn submit_body(kernel: Kernel, samples: &PhaseSamples) -> Result<Body, ToolError> {
    let counts = SampleCounts {
        cold: samples.cold.len(),
        warmup: samples.warmup.len(),
        measured: samples.measured.len(),
    };
    let total = counts.cold + counts.warmup + counts.measured;
    let total = u64::try_from(total).map_err(|_| INVALID)?;
    let body = PerfSamplesBody::new(counts, samples.clone(), total, total).map_err(|_| INVALID)?;
    Ok(Body::PerfSamples(
        body.with_processed_count(Some(kernel.elements())),
    ))
}

/// パイプラインを作る時間の本体。[`CREATIONS`] 回の最初の 1 回を cold とし、投入の数は 0。
fn create_body(creation_ns: &[u64]) -> Result<Body, ToolError> {
    if creation_ns.len() != CREATIONS {
        return Err(INVALID);
    }
    let sample = |ns: &u64| SubmissionSample {
        cpu_ns: *ns,
        gpu_ns: None,
    };
    let (cold, measured) = creation_ns.split_at_checked(1).ok_or(INVALID)?;
    let phases = PhaseSamples {
        cold: cold.iter().map(sample).collect(),
        warmup: Vec::new(),
        measured: measured.iter().map(sample).collect(),
    };
    let counts = SampleCounts {
        cold: phases.cold.len(),
        warmup: 0,
        measured: phases.measured.len(),
    };
    PerfSamplesBody::new(counts, phases, 0, 0)
        .map(Body::PerfSamples)
        .map_err(|_| INVALID)
}

/// 記録を 1 つ組み立てる。固定の値と、値の間の関係の置き場はここだけ。
///
/// 書くときと、読んだ記録を照らすとき（`rebuild`）の両方が呼ぶ。
pub(crate) fn build(shared: &Shared, run: &Run) -> Result<RunRecord, ToolError> {
    let (body, input, output) = match &run.measured {
        Measured::Submit {
            samples,
            input,
            output,
        } => (
            submit_body(run.kernel, samples)?,
            table(&[("src", input)])?,
            OutputHash::Sha256(output.clone()),
        ),
        Measured::Create(creation_ns) => (
            create_body(creation_ns)?,
            HashTable::new(),
            OutputHash::NoOutput,
        ),
    };
    let environment = Environment {
        gpu: Some(run.device_name.clone()),
        cpu: Some(shared.cpu.clone()),
        os_name: Some(OsName::Macos),
        os_version: Some(run.os_version.clone()),
        rustc_version: Some(shared.rustc_version.clone()),
        repo_commit: Some(run.repo_commit.clone()),
        cargo_lock_sha256: Some(shared.lockfile.clone()),
        build_profile: Some(BuildProfile::Release),
        feature_set: Some(shared.features.clone()),
        target_features: Some(Vec::new()),
        shader_compile_options: Some(options(arm_options(run.arm)).ok_or(INVALID)?),
        library_versions: Some(BTreeMap::new()),
        validation_layers: Some(arm_layers(run.arm)),
        backend_env: BackendEnv::Metal {
            xcode_version: Some(run.xcode_version.clone()),
            metal_toolchain: Some(shared.metal_toolchain.clone()),
        },
        before: shared.before.clone(),
        after: shared.after.clone(),
    };
    let envelope = Envelope {
        run_id: run.run_id.clone(),
        task_ids: vec![RefId::parse(TASK_ID).map_err(|_| INVALID)?],
        behavior_ids: Vec::new(),
        machine_combination: MachineCombination::MetalMacMini,
        machine: Machine::MacMini,
        label: Label::Pending,
        started_utc: run.started.clone(),
        ended_utc: run.ended.clone(),
        session_ref: SessionRef::Session(shared.session_ref.clone()),
        evidence: Evidence {
            adapter_backend: Some(AdapterBackend::Metal),
            adapter_name: Some(run.device_name.clone()),
            kernel_sha256: Some(table(&[(run.kernel.name(), &run.kernel_sha256)])?),
            artifact_sha256: Some(table(&[("program", &run.program_sha256)])?),
            input_sha256: Some(input),
            output_sha256: output,
        },
        environment,
        wgpu_baseline: None,
    };
    RunRecord::new(envelope, body).map_err(|_| INVALID)
}

/// 測る前と後の断面の時刻が、run を挟んでいること。
pub(crate) fn check_probes(shared: &Shared, run: &Run) -> Result<(), ToolError> {
    let before = shared
        .before
        .utc
        .as_ref()
        .is_some_and(|t| *t <= run.started);
    let after = shared.after.utc.as_ref().is_some_and(|t| run.ended <= *t);
    if before && after {
        Ok(())
    } else {
        Err(ToolError::Record("the probes do not surround the runs"))
    }
}

/// 測定の 1 行から作る、時間の種類 `metric` の記録の値。
fn run_of(prefix: &str, line: &Line, metric: Metric) -> Result<Run, ToolError> {
    let tail = run_id_tail(line.kernel, line.arm, line.run, metric);
    let measured = match metric {
        Metric::Submit => {
            let mut samples = line.submissions.iter().copied();
            Measured::Submit {
                samples: PhaseSamples {
                    cold: samples.by_ref().take(line.counts.cold).collect(),
                    warmup: samples.by_ref().take(line.counts.warmup).collect(),
                    measured: samples.collect(),
                },
                input: line.input_sha256.clone(),
                output: line.output_sha256.clone(),
            }
        }
        Metric::Create => Measured::Create(line.creation_ns.clone()),
    };
    Ok(Run {
        run_id: Id::parse(&format!("{prefix}{tail}")).map_err(|_| BAD_VALUE)?,
        kernel: line.kernel,
        arm: line.arm,
        started: line.started.clone(),
        ended: line.ended.clone(),
        device_name: line.device_name.clone(),
        os_version: line.os_version.clone(),
        repo_commit: line.repo_commit.clone(),
        xcode_version: line.xcode_version.clone(),
        kernel_sha256: line.kernel_sha256.clone(),
        program_sha256: line.program_sha256.clone(),
        measured,
    })
}

/// 測定の行を確かめて記録を書き、書いた数を返す。
///
/// 測る前と後の断面の時刻が、全部の run を挟んでいなければ断る。
pub fn write_run_records(config: &RecordConfig) -> Result<usize, ToolError> {
    let shared = shared(config)?;
    let mut records = Vec::new();
    for line in &log::read(&config.log)? {
        for metric in Metric::ALL {
            let run = run_of(&config.run_prefix, line, metric)?;
            check_probes(&shared, &run)?;
            let record = build(&shared, &run)?;
            // 書き出せない値は、1 件も書く前に見つける。
            record.to_json().map_err(|_| INVALID)?;
            let name = format!("{}.json", run.run_id.as_str());
            records.push((config.runs_dir.join(name), record));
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
