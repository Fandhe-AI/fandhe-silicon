//! run の記録を腕の間で比べ、run 間の中央値と比を 1 行の JSON にする。spec TASK-1571 のポインタ。
//!
//! 記録は信頼しない入力として扱う。違ってよい欄だけを名指しし（`PER_RUN`・`PER_METRIC`・`PER_KERNEL`）、残りの
//! 欄が 1 つでも違うか、取得不能なら、値を出さずに断る。知らない欄のある記録も断る。
//! run ごとの検証と run 間の中央値は `measure_perf::runs` を使う。合否の閾値は持たない。

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use measure_perf::evidence::UNAVAILABLE;
use measure_perf::json;
use measure_perf::jsonread::{self, Value};
use measure_perf::runs::{AcrossOutput, Band, RunInput, aggregate, run_input};

use crate::error::ToolError;
use crate::line::{Arm, CREATIONS, Kernel};
use crate::log::RUNS;
use crate::read_bounded;
use crate::runrecord::{Metric, arm_layers, arm_options, run_id_tail};

/// 読む記録の数の上限。
const MAX_RECORDS: usize = 4096;

const INVALID: ToolError = ToolError::Record("a run record is invalid");
const INCOMPLETE: ToolError = ToolError::Record(
    "the runs are not r1 to r6 of one prefix for every kernel, arm and measured time",
);

/// `record` が書く記録の全部の欄。この順で、欠けた欄とほかの欄は受けない。
const FIELDS: [&str; 51] = [
    "schema_version",
    "run_id",
    "task_ids",
    "behavior_ids",
    "machine_combination",
    "machine",
    "label",
    "label_reason",
    "body_kind",
    "started_utc",
    "ended_utc",
    "session_ref",
    "evidence.adapter_backend",
    "evidence.adapter_name",
    "evidence.kernel_sha256",
    "evidence.artifact_sha256",
    "evidence.input_sha256",
    "evidence.output_sha256",
    "environment.gpu",
    "environment.cpu",
    "environment.os_name",
    "environment.os_version",
    "environment.rustc_version",
    "environment.repo_commit",
    "environment.cargo_lock_sha256",
    "environment.build_profile",
    "environment.feature_set",
    "environment.target_features",
    "environment.shader_compile_options",
    "environment.library_versions",
    "environment.validation_layers",
    "environment.xcode_version",
    "environment.metal_toolchain",
    "environment.before.utc",
    "environment.before.power_source",
    "environment.before.low_power_mode",
    "environment.before.thermal_warning",
    "environment.before.loadavg",
    "environment.after.utc",
    "environment.after.power_source",
    "environment.after.low_power_mode",
    "environment.after.thermal_warning",
    "environment.after.loadavg",
    "body.sample_counts",
    "body.submission_count",
    "body.dispatch_count",
    "body.processed_count",
    "body.instructions_found",
    "body.cpu_ns",
    "body.gpu_ns",
    "body.stats",
];

/// `FIELDS` の名前を `.` でつなぐ、中へ入る欄。
const SECTIONS: [&str; 5] = [
    "evidence",
    "environment",
    "environment.before",
    "environment.after",
    "body",
];

/// run・腕・測った時間ごとに違ってよい欄。
const PER_RUN: [&str; 8] = [
    "run_id",
    "started_utc",
    "ended_utc",
    "environment.shader_compile_options",
    "environment.validation_layers",
    "body.cpu_ns",
    "body.gpu_ns",
    "body.stats",
];

/// `PER_RUN` に加えて、投入の記録と作る時間の記録の間で違ってよい欄。
const PER_METRIC: [&str; 6] = [
    "evidence.input_sha256",
    "evidence.output_sha256",
    "body.sample_counts",
    "body.submission_count",
    "body.dispatch_count",
    "body.processed_count",
];

/// `PER_RUN` に加えて、カーネルの間で違ってよい欄。
const PER_KERNEL: [&str; 4] = [
    "evidence.kernel_sha256",
    "evidence.input_sha256",
    "evidence.output_sha256",
    "body.processed_count",
];

struct Record {
    /// [`FIELDS`] の順の値。
    values: Vec<Value>,
    input: RunInput,
    kernel: Kernel,
    arm: Arm,
    metric: Metric,
}

/// 欄 `name` の値。
fn get<'a>(values: &'a [Value], name: &str) -> Option<&'a Value> {
    values.get(FIELDS.iter().position(|field| *field == name)?)
}

/// 欄を [`SECTIONS`] の中まで開いて、出てきた順に `out` へ足す。
fn flatten(value: &Value, prefix: &str, out: &mut Vec<(String, Value)>) -> Option<()> {
    let Value::Object(entries) = value else {
        return None;
    };
    for (key, value) in entries {
        let path = format!("{prefix}{key}");
        if SECTIONS.contains(&path.as_str()) {
            flatten(value, &format!("{path}."), out)?;
        } else {
            out.push((path, value.clone()));
        }
    }
    Some(())
}

/// 取得不能の値を含むか。
fn unavailable(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Str(text) => text == UNAVAILABLE,
        Value::Array(items) => items.iter().any(unavailable),
        Value::Object(entries) => entries.iter().any(|(_, v)| unavailable(v)),
        _ => false,
    }
}

/// 作る時間の記録の `sample_counts` が、最初の 1 回を cold とした [`CREATIONS`] 回か。
fn planned_creations(counts: &Value) -> Option<bool> {
    let count = |key| counts.get(key)?.as_u64();
    let found = [count("cold")?, count("warmup")?, count("measured")?];
    Some(found == [1, 0, CREATIONS as u64 - 1])
}

fn read_record(bytes: &[u8]) -> Option<Record> {
    let root = jsonread::parse(bytes).ok()?;
    let input = run_input(&root).ok()?;
    let mut entries = Vec::new();
    flatten(&root, "", &mut entries)?;
    let complete = entries.iter().map(|(name, _)| name.as_str()).eq(FIELDS);
    let missing = entries
        .iter()
        .any(|(name, value)| !name.starts_with("body.") && unavailable(value));
    if !complete || missing {
        return None;
    }
    let values: Vec<Value> = entries.into_iter().map(|(_, value)| value).collect();

    let Value::Object(kernels) = get(&values, "evidence.kernel_sha256")? else {
        return None;
    };
    let [(name, _)] = &kernels[..] else {
        return None;
    };
    let kernel = Kernel::ALL.into_iter().find(|k| k.name() == name)?;
    let options: Vec<&str> = get(&values, "environment.shader_compile_options")?
        .as_array()?
        .iter()
        .map(Value::as_str)
        .collect::<Option<_>>()?;
    let arm = Arm::ALL
        .into_iter()
        .find(|arm| arm_options(*arm) == options)?;
    let layers = get(&values, "environment.validation_layers")?.as_str()?;
    if layers != arm_layers(arm).name()
        || get(&values, "environment.build_profile")?.as_str()? != "release"
    {
        return None;
    }
    let metric = match get(&values, "body.submission_count")?.as_u64()? {
        0 => Metric::Create,
        _ => Metric::Submit,
    };
    let planned = match metric {
        Metric::Create => planned_creations(get(&values, "body.sample_counts")?)?,
        Metric::Submit => get(&values, "body.processed_count")?.as_u64() == Some(kernel.elements()),
    };
    planned.then_some(Record {
        values,
        input,
        kernel,
        arm,
        metric,
    })
}

/// 測る前も後も、電源につながり、低電力でなく、熱の警告が無いこと。
///
/// 理由の語は、`scripts/perf-record-check.sh` が判定から外すときの語と同じ。
fn check_power(record: &Record) -> Result<(), ToolError> {
    for snapshot in ["before", "after"] {
        let state = |key| get(&record.values, &format!("environment.{snapshot}.{key}"));
        let off = |key| state(key) == Some(&Value::Bool(false));
        let excluded = if state("power_source").and_then(Value::as_str) != Some("ac") {
            "a run is excluded: power-not-ac"
        } else if !off("low_power_mode") {
            "a run is excluded: low-power-mode"
        } else if !off("thermal_warning") {
            "a run is excluded: thermal-warning"
        } else {
            continue;
        };
        return Err(ToolError::Record(excluded));
    }
    Ok(())
}

/// `except` の欄を除く全部の欄が、`records` の間で同じこと。
fn check_same(records: &[&Record], except: &[&[&str]]) -> Result<(), ToolError> {
    let compared = |name: &str| !except.iter().any(|names| names.contains(&name));
    for pair in records.windows(2) {
        let values = pair[0].values.iter().zip(&pair[1].values);
        for (&name, (left, right)) in FIELDS.iter().zip(values) {
            if left != right && compared(name) {
                return Err(ToolError::Differs(name));
            }
        }
    }
    Ok(())
}

/// カーネル・腕・測った時間ごとに、ただ 1 つの先頭の r1 から [`RUNS`] までがちょうど 1 つずつあること。
///
/// ID は記録の中身（カーネル・腕・時間）とも合わなければならない。
fn check_runs(records: &[&Record], kernels: usize) -> Result<(), ToolError> {
    let prefix_of = |r: &Record| {
        (1..=RUNS).find_map(|run| {
            let tail = run_id_tail(r.kernel, r.arm, run, r.metric);
            r.input.run_id().strip_suffix(&tail).map(str::to_owned)
        })
    };
    let prefixes: Vec<Option<String>> = records.iter().map(|r| prefix_of(r)).collect();
    let one = prefixes.windows(2).all(|pair| pair[0] == pair[1]);
    if !one || prefixes.contains(&None) {
        return Err(INCOMPLETE);
    }
    let ids: HashSet<&str> = records.iter().map(|r| r.input.run_id()).collect();
    if ids.len() != records.len() {
        return Err(ToolError::Record("a run id is duplicated"));
    }
    // どの ID も決めた組のどれかなので、重なりが無く数が合えば、全部の組がそろっている。
    let planned = kernels * Metric::ALL.len() * Arm::ALL.len() * RUNS as usize;
    if records.len() != planned {
        return Err(INCOMPLETE);
    }
    Ok(())
}

/// 腕ごとの集計。[`Arm::ALL`] の順。
fn arms(group: &[&Record], metric: Metric) -> Result<[AcrossOutput; 3], ToolError> {
    let group: Vec<&Record> = group
        .iter()
        .copied()
        .filter(|r| r.metric == metric)
        .collect();
    check_same(&group, &[&PER_RUN])?;
    let of = |arm: Arm| -> Result<AcrossOutput, ToolError> {
        let runs: Vec<RunInput> = group
            .iter()
            .filter(|r| r.arm == arm)
            .map(|r| r.input.clone())
            .collect();
        aggregate(&runs).map_err(|_| INVALID)
    };
    let [plain, loaded, enabled] = Arm::ALL;
    Ok([of(plain)?, of(loaded)?, of(enabled)?])
}

/// 比 `value ÷ base` を 10,000 倍して四捨五入した整数。`base` が 0 か、収まらなければ `None`。
fn ratio_e4(value: u64, base: u64) -> Option<u64> {
    let (value, base) = (u128::from(value), u128::from(base));
    let doubled = (value * 20_000).checked_div(base)?;
    u64::try_from(doubled.div_ceil(2)).ok()
}

/// 3 つの腕の帯と比を足す。1 つでも取れない run があれば `null`。
fn push_times(out: &mut String, key: &str, bands: Option<[Band; 3]>) {
    out.push_str(&format!(",\"{key}\":"));
    let Some(bands) = bands else {
        out.push_str("null");
        return;
    };
    let [plain, loaded, enabled] = bands.map(|band| band.median);
    out.push('{');
    for (arm, band) in Arm::ALL.into_iter().zip(bands) {
        out.push_str(&format!("\"{}\":{{\"median\":", arm.name()));
        json::push_quarter(out, band.median);
        out.push_str(",\"min\":");
        json::push_quarter(out, band.min);
        out.push_str(",\"max\":");
        json::push_quarter(out, band.max);
        out.push_str("},");
    }
    out.push_str("\"loaded_to_plain_e4\":");
    json::push_opt_u64(out, ratio_e4(loaded, plain));
    out.push_str(",\"enabled_to_loaded_e4\":");
    json::push_opt_u64(out, ratio_e4(enabled, loaded));
    out.push_str(",\"enabled_to_plain_e4\":");
    json::push_opt_u64(out, ratio_e4(enabled, plain));
    out.push('}');
}

/// 記録のバイト列の集まりを比べ、1 行の JSON を返す。
pub fn compare(files: &[Vec<u8>]) -> Result<String, ToolError> {
    let records = files
        .iter()
        .map(|bytes| read_record(bytes).ok_or(INVALID))
        .collect::<Result<Vec<_>, _>>()?;
    let all: Vec<&Record> = records.iter().collect();
    if all.is_empty() {
        return Err(ToolError::Record("no run records"));
    }
    for record in &records {
        check_power(record)?;
    }
    // カーネルをまたぐのは同じ時間の記録の間だけ。時間をまたぐのは、下のカーネルごとの照らし。
    for metric in Metric::ALL {
        let same_metric: Vec<&Record> = records.iter().filter(|r| r.metric == metric).collect();
        check_same(&same_metric, &[&PER_RUN, &PER_KERNEL])?;
    }
    let groups: Vec<(Kernel, Vec<&Record>)> = Kernel::ALL
        .into_iter()
        .map(|kernel| {
            let group = records.iter().filter(|r| r.kernel == kernel);
            (kernel, group.collect::<Vec<_>>())
        })
        .filter(|(_, group)| !group.is_empty())
        .collect();
    check_runs(&all, groups.len())?;
    let mut out = String::from("{\"schema\":\"validation-cost-compare/1\",\"kernels\":[");
    for (i, (kernel, group)) in groups.iter().enumerate() {
        check_same(group, &[&PER_RUN, &PER_METRIC])?;
        let create = arms(group, Metric::Create)?;
        let submit = arms(group, Metric::Submit)?;
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"kernel\":\"{}\",\"runs_per_arm\":{RUNS}",
            kernel.name(),
        ));
        push_times(&mut out, "create_ns", Some(create.map(|a| a.cpu)));
        let gpu: Option<Vec<Band>> = submit.iter().map(|a| a.gpu).collect();
        push_times(&mut out, "submit_ns", Some(submit.map(|a| a.cpu)));
        push_times(&mut out, "gpu_ns", gpu.and_then(|g| g.try_into().ok()));
        out.push('}');
    }
    out.push_str("]}");
    Ok(out)
}

/// `dir` の直下の全部のファイルを記録として読み、[`compare`] に渡す。記録でない物があれば断る。
pub fn compare_dir(dir: &Path) -> Result<String, ToolError> {
    const READ: ToolError = ToolError::Io("cannot read the run records");
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).map_err(|_| READ)? {
        let entry = entry.map_err(|_| READ)?;
        if !entry.file_type().map_err(|_| READ)?.is_file() || files.len() == MAX_RECORDS {
            return Err(READ);
        }
        files.push(read_bounded(&entry.path(), jsonread::MAX_BYTES).map_err(|_| READ)?);
    }
    compare(&files)
}
