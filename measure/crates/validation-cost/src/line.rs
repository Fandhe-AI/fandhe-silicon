//! 契約の crate の試験（`backend_metal/validation_cost.rs`）が書く 1 行の JSON を厳格に読む。spec TASK-1571 のポインタ。
//!
//! 入力は信頼しない。キーの集まり・順・型が違えば [`ToolError::Log`] にする。書式の見本は
//! `docs/validation-cost-line.example.json` で、書く側の試験も同じファイルを照らす。

use measure_perf::evidence::{CommitSha, DeviceName, Sha256, VersionText};
use measure_perf::jsonread::{self, Value};
use measure_perf::record::UtcTime;
use measure_perf::sample::{SampleCounts, SubmissionSample};

use crate::error::ToolError;

const SCHEMA: &str = "validation-cost/1";
const INVALID: ToolError = ToolError::Log("a result line is invalid");

/// 1 つの子がパイプラインを作る回数。
pub const CREATIONS: usize = 21;

/// 1 行のキー。この順。
const KEYS: [&str; 20] = [
    "schema",
    "kernel",
    "arm",
    "run",
    "launch_unix_ns",
    "build",
    "repo_commit",
    "xcode_version",
    "os_version",
    "device_name",
    "elements",
    "counts",
    "creation_ns",
    "submissions",
    "kernel_sha256",
    "input_sha256",
    "output_sha256",
    "program_sha256",
    "started_unix_s",
    "ended_unix_s",
];

/// 比べる腕。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arm {
    /// 検証の変数の無いプロセス。
    Plain,
    /// 検証の変数だけを付けたプロセス。
    Loaded,
    /// 検証の変数を付け、パイプラインの検証も有効にしたプロセス。
    Enabled,
}

impl Arm {
    /// 流す順。
    pub const ALL: [Self; 3] = [Self::Plain, Self::Loaded, Self::Enabled];

    /// 行と記録に書く綴り。
    pub const fn name(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Loaded => "loaded",
            Self::Enabled => "enabled",
        }
    }
}

/// 測るカーネル。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kernel {
    /// メモリの読み書きが多い。
    Memory,
    /// 計算が多い。
    Arithmetic,
}

impl Kernel {
    /// 全部のカーネル。
    pub const ALL: [Self; 2] = [Self::Memory, Self::Arithmetic];

    /// 行と記録に書く綴り。
    pub const fn name(self) -> &'static str {
        match self {
            Self::Memory => "memory",
            Self::Arithmetic => "arithmetic",
        }
    }

    /// 入力と出力の語数。
    pub const fn elements(self) -> u64 {
        match self {
            Self::Memory => 1 << 20,
            Self::Arithmetic => 1 << 16,
        }
    }
}

/// 1 つの子の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// カーネル。
    pub kernel: Kernel,
    /// 腕。
    pub arm: Arm,
    /// 腕の中の番号（1 から）。
    pub run: u64,
    /// 親の起動ごとの時刻（UTC の ns）。
    pub launch_unix_ns: u64,
    /// 本リポの commit。
    pub repo_commit: CommitSha,
    /// Xcode の版。
    pub xcode_version: VersionText,
    /// OS の版。
    pub os_version: VersionText,
    /// device の名前。
    pub device_name: DeviceName,
    /// 入力と出力の語数。[`Kernel::elements`] と同じ。
    pub elements: u64,
    /// 投入の回数。
    pub counts: SampleCounts,
    /// パイプラインを作る時間（ns）。[`CREATIONS`] 個。
    pub creation_ns: Vec<u64>,
    /// cold・warmup・計測の順の投入。
    pub submissions: Vec<SubmissionSample>,
    /// カーネルのソースの sha256。
    pub kernel_sha256: Sha256,
    /// 入力の sha256。
    pub input_sha256: Sha256,
    /// 出力の sha256。
    pub output_sha256: Sha256,
    /// 流した試験の実行ファイルの sha256。
    pub program_sha256: Sha256,
    /// 測り始め。
    pub started: UtcTime,
    /// 測り終わり。
    pub ended: UtcTime,
}

/// `value` が `keys` とちょうど同じ順のキーを持つ object なら、値を順に返す。
fn fields<'a, const N: usize>(value: &'a Value, keys: &[&str; N]) -> Option<[&'a Value; N]> {
    let Value::Object(entries) = value else {
        return None;
    };
    let same = entries
        .iter()
        .map(|(k, _)| k.as_str())
        .eq(keys.iter().copied());
    let values: Vec<&Value> = entries.iter().map(|(_, v)| v).collect();
    same.then(|| values.try_into().ok()).flatten()
}

fn counts(value: &Value) -> Option<SampleCounts> {
    let [cold, warmup, measured] = fields(value, &["cold", "warmup", "measured"])?;
    let count = |v: &Value| usize::try_from(v.as_u64()?).ok();
    Some(SampleCounts {
        cold: count(cold)?,
        warmup: count(warmup)?,
        measured: count(measured).filter(|n| *n > 0)?,
    })
}

fn submission(value: &Value) -> Option<SubmissionSample> {
    let [submit, gpu] = value.as_array()? else {
        return None;
    };
    Some(SubmissionSample {
        cpu_ns: submit.as_u64()?,
        gpu_ns: match gpu {
            Value::Null => None,
            number => Some(number.as_u64()?),
        },
    })
}

fn read(root: &Value) -> Option<Line> {
    let [
        schema,
        kernel,
        arm,
        run,
        launch_unix_ns,
        build,
        repo_commit,
        xcode_version,
        os_version,
        device_name,
        elements,
        count_object,
        creation_ns,
        submissions,
        kernel_sha256,
        input_sha256,
        output_sha256,
        program_sha256,
        started,
        ended,
    ] = fields(root, &KEYS)?;
    if schema.as_str()? != SCHEMA || build.as_str()? != "release" {
        return None;
    }
    let digest = |v: &Value| Sha256::parse(v.as_str()?).ok();
    let version = |v: &Value| VersionText::parse(v.as_str()?).ok();
    let time = |v: &Value| UtcTime::from_unix_secs(v.as_u64()?).ok();
    let counts = counts(count_object)?;
    let total = counts
        .cold
        .checked_add(counts.warmup)?
        .checked_add(counts.measured)?;
    let kernel = Kernel::ALL
        .into_iter()
        .find(|k| Some(k.name()) == kernel.as_str())?;
    let line = Line {
        kernel,
        arm: Arm::ALL
            .into_iter()
            .find(|a| Some(a.name()) == arm.as_str())?,
        run: run.as_u64()?,
        launch_unix_ns: launch_unix_ns.as_u64()?,
        repo_commit: CommitSha::parse(repo_commit.as_str()?).ok()?,
        xcode_version: version(xcode_version)?,
        os_version: version(os_version)?,
        device_name: DeviceName::parse(device_name.as_str()?).ok()?,
        elements: elements.as_u64().filter(|n| *n == kernel.elements())?,
        counts,
        creation_ns: creation_ns
            .as_array()?
            .iter()
            .map(Value::as_u64)
            .collect::<Option<_>>()?,
        submissions: submissions
            .as_array()?
            .iter()
            .map(submission)
            .collect::<Option<_>>()?,
        kernel_sha256: digest(kernel_sha256)?,
        input_sha256: digest(input_sha256)?,
        output_sha256: digest(output_sha256)?,
        program_sha256: digest(program_sha256)?,
        started: time(started)?,
        ended: time(ended)?,
    };
    let complete = line.submissions.len() == total && line.creation_ns.len() == CREATIONS;
    (complete && line.started <= line.ended).then_some(line)
}

/// 1 行の JSON を読む。
///
/// キーの集まりと順、書式の名前、`release` のビルド、知っているカーネルと腕、カーネルの語数、作る回数、
/// 投入の数が回数の合計と同じこと、時刻の順を確かめる。
pub fn parse(bytes: &[u8]) -> Result<Line, ToolError> {
    let root = jsonread::parse(bytes).map_err(|_| INVALID)?;
    read(&root).ok_or(INVALID)
}
