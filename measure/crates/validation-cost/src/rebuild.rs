//! 読んだ記録が、`record` の書く形のままかを確かめる。spec TASK-1571 のポインタ。
//!
//! 記録に固有の値だけを `measure_perf` の型の読みで取り出し、[`build`] で組み立て直して、書き出した字句が元の
//! バイト列と同じことを求める。欄の書式・固定の値・欄どうしの関係の規則は、書く側の 1 か所だけにある。

use measure_perf::jsonread::Value;
use measure_perf::probe::env_snapshot_from_value;
use measure_perf::record::{
    CommitSha, DeviceName, Id, OptionToken, RecordError, Sha256, UtcTime, VersionText,
};
use measure_perf::sample::{PhaseSamples, SubmissionSample};

use crate::error::ToolError;
use crate::line::{Arm, Kernel};
use crate::runrecord::{Measured, Metric, Run, Shared, arm_options, build, check_probes};

const INVALID: ToolError = ToolError::Record("a run record is invalid");

/// 確かめた記録の組。
pub(crate) struct Cell {
    pub(crate) kernel: Kernel,
    pub(crate) arm: Arm,
    pub(crate) metric: Metric,
}

/// `.` でつないだ欄の値。
fn at<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(root, |value, key| value.get(key))
}

/// 文字列の欄を、値の型の `parse` で読む。取得不能の予約語はどの型の形にも合わない。
fn token<T>(root: &Value, path: &str, parse: impl Fn(&str) -> Result<T, RecordError>) -> Option<T> {
    parse(at(root, path)?.as_str()?).ok()
}

fn shared(root: &Value) -> Option<Shared> {
    Some(Shared {
        session_ref: token(root, "session_ref", Id::parse)?,
        cpu: token(root, "environment.cpu", DeviceName::parse)?,
        rustc_version: token(root, "environment.rustc_version", VersionText::parse)?,
        metal_toolchain: token(root, "environment.metal_toolchain", VersionText::parse)?,
        lockfile: token(root, "environment.cargo_lock_sha256", Sha256::parse)?,
        features: at(root, "environment.feature_set")?
            .as_array()?
            .iter()
            .map(|v| OptionToken::parse(v.as_str()?).ok())
            .collect::<Option<_>>()?,
        before: env_snapshot_from_value(at(root, "environment.before")?).ok()?,
        after: env_snapshot_from_value(at(root, "environment.after")?).ok()?,
    })
}

/// 区間 `phase` の標本。GPU の時間は `null` を取得不能として受ける。
fn samples(root: &Value, phase: &str) -> Option<Vec<SubmissionSample>> {
    let times = |key| at(root, &format!("body.{key}.{phase}"))?.as_array();
    times("cpu_ns")?
        .iter()
        .zip(times("gpu_ns")?)
        .map(|(cpu, gpu)| {
            Some(SubmissionSample {
                cpu_ns: cpu.as_u64()?,
                gpu_ns: match gpu {
                    Value::Null => None,
                    number => Some(number.as_u64()?),
                },
            })
        })
        .collect()
}

fn measured(root: &Value) -> Option<Measured> {
    let cold = samples(root, "cold")?;
    let measured = samples(root, "measured")?;
    if at(root, "body.submission_count")?.as_u64()? == 0 {
        let all = cold.iter().chain(&measured);
        return Some(Measured::Create(all.map(|s| s.cpu_ns).collect()));
    }
    Some(Measured::Submit {
        samples: PhaseSamples {
            cold,
            warmup: samples(root, "warmup")?,
            measured,
        },
        input: token(root, "evidence.input_sha256.src", Sha256::parse)?,
        output: token(root, "evidence.output_sha256", Sha256::parse)?,
    })
}

fn run(root: &Value) -> Option<Run> {
    let kernels = at(root, "evidence.kernel_sha256")?;
    let kernel = Kernel::ALL
        .into_iter()
        .find(|k| kernels.get(k.name()).is_some())?;
    let options: Vec<&str> = at(root, "environment.shader_compile_options")?
        .as_array()?
        .iter()
        .map(Value::as_str)
        .collect::<Option<_>>()?;
    Some(Run {
        run_id: token(root, "run_id", Id::parse)?,
        kernel,
        arm: Arm::ALL
            .into_iter()
            .find(|arm| arm_options(*arm) == options)?,
        started: token(root, "started_utc", UtcTime::parse)?,
        ended: token(root, "ended_utc", UtcTime::parse)?,
        device_name: token(root, "environment.gpu", DeviceName::parse)?,
        os_version: token(root, "environment.os_version", VersionText::parse)?,
        repo_commit: token(root, "environment.repo_commit", CommitSha::parse)?,
        xcode_version: token(root, "environment.xcode_version", VersionText::parse)?,
        kernel_sha256: Sha256::parse(kernels.get(kernel.name())?.as_str()?).ok()?,
        program_sha256: token(root, "evidence.artifact_sha256.program", Sha256::parse)?,
        measured: measured(root)?,
    })
}

/// `bytes` を読んだ `root` から記録を組み立て直し、同じバイト列になることと、断面が run を挟むことを確かめる。
pub(crate) fn check(bytes: &[u8], root: &Value) -> Result<Cell, ToolError> {
    let (shared, run) = shared(root).zip(run(root)).ok_or(INVALID)?;
    let record = build(&shared, &run).map_err(|_| INVALID)?;
    let json = record.to_json().map_err(|_| INVALID)?;
    if bytes.strip_suffix(b"\n") != Some(json.as_bytes()) {
        return Err(INVALID);
    }
    check_probes(&shared, &run)?;
    Ok(Cell {
        kernel: run.kernel,
        arm: run.arm,
        metric: match run.measured {
            Measured::Submit { .. } => Metric::Submit,
            Measured::Create(_) => Metric::Create,
        },
    })
}
