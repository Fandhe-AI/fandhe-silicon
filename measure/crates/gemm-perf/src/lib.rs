//! 行列積の性能の run の道具（spec TASK-1065）。流す順の計画（[`plan`]）、行ごとの CPU の
//! 参照の書き出し（[`reference`]）、計画の順に子を流す回の流れ（[`session`]）、空打ちからの
//! 所要時間の見積もり（[`estimate`]）、完了した回の run の記録（[`runrecord`]）と
//! 行ごとの集計（[`judge`]）を持つ。
//! 子の起動（[`launch`]）・門の run の結果の照らし（[`gatelog`]）・1 セルの結果の
//! 読み（[`raw`]）は、回の流れが使う部品。
//!
//! bin `gemm-perf`（`src/main.rs`）が [`run`] を呼ぶ。副命令と引数は `docs/gemm-perf.md`。

use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

use fandhe_silicon_core::parity::gemm_inputs::GemmGateRow;
use fandhe_silicon_core::parity::gemm_perf::PerfCounts;

mod args;
pub mod error;
pub mod estimate;
mod finished;
pub mod gatelog;
pub mod judge;
pub mod launch;
pub mod plan;
pub mod raw;
pub mod reference;
mod rowfile;
pub mod runrecord;
pub mod session;

use args::{Args, number};
use error::ToolError;
use gatelog::KernelDigests;
use judge::{JudgeConfig, judge_sessions};
use plan::{PlanKind, PlanSpec, build_plan};
use runrecord::{RecordConfig, write_run_records};
use session::{SessionConfig, run_session};

const OUTPUT: ToolError = ToolError::Io("cannot write to standard output");

/// 識別名と完全一致する行。
pub(crate) fn row_from_name(name: &str) -> Option<GemmGateRow> {
    GemmGateRow::ALL.into_iter().find(|r| r.name() == name)
}

/// 64 桁の小文字の 16 進。
pub(crate) fn hex(digest: &[u8; 32]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// 64 桁の小文字の 16 進だけを読む。
pub(crate) fn parse_digest(text: &str) -> Option<[u8; 32]> {
    fn nibble(c: u8) -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            _ => None,
        }
    }
    let bytes = text.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let mut out = [0_u8; 32];
    for (o, pair) in out.iter_mut().zip(bytes.as_chunks::<2>().0) {
        *o = (nibble(pair[0])? << 4) | nibble(pair[1])?;
    }
    Some(out)
}

/// 副命令を 1 つ実行し、結果の行を `out` に書く。`args` はプログラム名を除く。
pub fn run(args: &[OsString], out: &mut dyn Write) -> Result<(), ToolError> {
    let args: Vec<&str> = args
        .iter()
        .map(|a| {
            a.to_str()
                .ok_or(ToolError::Usage("an argument is not UTF-8"))
        })
        .collect::<Result<_, _>>()?;
    match args.split_first() {
        Some((&"plan", rest)) => run_plan(rest, out),
        Some((&"reference", rest)) => run_reference(rest, out),
        Some((&"run", rest)) => run_run(rest, out),
        Some((&"estimate", rest)) => run_estimate(rest, out),
        Some((&"record", rest)) => run_record(rest, out),
        Some((&"judge", rest)) => run_judge(rest, out),
        _ => Err(ToolError::Usage(
            "expected plan, reference, run, estimate, record or judge",
        )),
    }
}

fn row_argument(name: &str) -> Result<GemmGateRow, ToolError> {
    row_from_name(name).ok_or(ToolError::Usage("unknown row"))
}

fn rows_argument(list: &str) -> Result<Vec<GemmGateRow>, ToolError> {
    list.split(',').map(row_argument).collect()
}

/// 引数の値が原因の失敗を、同じ文言の `Usage`（終了コード 2）にする。ほかはそのまま返す。
fn argument_error(error: ToolError) -> ToolError {
    match error {
        ToolError::Plan(message) | ToolError::Reference(message)
            if [
                plan::BAD_ROWS,
                plan::BAD_MIN_TAKEN_RUNS,
                plan::BAD_LIMITS,
                reference::BAD_ROWS,
            ]
            .contains(&error) =>
        {
            ToolError::Usage(message)
        }
        other => other,
    }
}

fn run_plan(args: &[&str], out: &mut dyn Write) -> Result<(), ToolError> {
    const KNOWN: [&str; 9] = [
        "--kind",
        "--cold",
        "--warmup",
        "--measured",
        "--min-taken-runs",
        "--thermal-wait-secs",
        "--limit-secs",
        "--rows",
        "--out",
    ];
    let args = Args::parse(args, &KNOWN, &["--limit-secs"])?;
    let kind = PlanKind::from_name(args.required("--kind")?)
        .ok_or(ToolError::Usage("unknown plan kind"))?;
    let counts = PerfCounts::new(
        number(args.required("--cold")?)?,
        number(args.required("--warmup")?)?,
        number(args.required("--measured")?)?,
    )
    .ok_or(ToolError::Usage("invalid submission counts"))?;
    let limits = args
        .required_all("--limit-secs")?
        .into_iter()
        .map(|limit| {
            let (row, secs) = limit
                .split_once('=')
                .ok_or(ToolError::Usage("a limit must be <row>=<secs>"))?;
            Ok((row_argument(row)?, number(secs)?))
        })
        .collect::<Result<Vec<_>, ToolError>>()?;
    let spec = PlanSpec {
        kind,
        counts,
        min_taken_runs: number(args.required("--min-taken-runs")?)?,
        thermal_wait_secs: number(args.required("--thermal-wait-secs")?)?,
        limits,
        rows: rows_argument(args.required("--rows")?)?,
    };
    let path = Path::new(args.required("--out")?);
    let plan = build_plan(spec).map_err(argument_error)?;
    // 末尾に改行を付けない。ファイルの sha256 が `sha256_hex` と同じになる。
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut file| {
            file.write_all(plan.to_json().as_bytes())?;
            file.sync_all()
        })
        .map_err(|_| ToolError::Io("cannot create the plan file"))?;
    writeln!(
        out,
        "plan_sha256={} processes={}",
        plan.sha256_hex(),
        plan.processes().len()
    )
    .map_err(|_| OUTPUT)
}

fn run_reference(args: &[&str], out: &mut dyn Write) -> Result<(), ToolError> {
    let args = Args::parse(args, &["--rows", "--out-dir"], &[])?;
    let rows = rows_argument(args.required("--rows")?)?;
    let dir = Path::new(args.required("--out-dir")?);
    let files = reference::write_references(dir, &rows).map_err(argument_error)?;
    for file in files {
        writeln!(out, "row={} sha256={}", file.row.name(), hex(&file.sha256))
            .map_err(|_| OUTPUT)?;
    }
    Ok(())
}

fn run_run(args: &[&str], out: &mut dyn Write) -> Result<(), ToolError> {
    const KNOWN: [&str; 17] = [
        "--session-dir",
        "--plan",
        "--plan-sha256",
        "--reference-dir",
        "--gate-log",
        "--wgpu-program",
        "--wgpu-program-sha256",
        "--metal-program",
        "--metal-program-sha256",
        "--wgsl-source",
        "--wgsl-sha256",
        "--msl-source",
        "--msl-sha256",
        "--msl-entry",
        "--probe-script",
        "--probe-limit-secs",
        "--run-prefix",
    ];
    let args = Args::parse(args, &KNOWN, &[])?;
    let path = |name: &str| args.required(name).map(PathBuf::from);
    let digest =
        |name: &str| parse_digest(args.required(name)?).ok_or(ToolError::Usage("invalid sha256"));
    let config = SessionConfig {
        session_dir: path("--session-dir")?,
        plan: path("--plan")?,
        plan_sha256: digest("--plan-sha256")?,
        reference_dir: path("--reference-dir")?,
        gate_log: path("--gate-log")?,
        wgpu_program: path("--wgpu-program")?,
        wgpu_program_sha256: digest("--wgpu-program-sha256")?,
        metal_program: path("--metal-program")?,
        metal_program_sha256: digest("--metal-program-sha256")?,
        wgsl_source: path("--wgsl-source")?,
        wgsl_sha256: digest("--wgsl-sha256")?,
        msl_source: path("--msl-source")?,
        msl_sha256: digest("--msl-sha256")?,
        msl_entry: args.required("--msl-entry")?.to_owned(),
        probe_script: path("--probe-script")?,
        probe_limit_secs: number(args.required("--probe-limit-secs")?)?,
        run_prefix: args.required("--run-prefix")?.to_owned(),
    };
    run_session(&config, |name| std::env::var_os(name), out).map(|_| ())
}

fn run_estimate(args: &[&str], out: &mut dyn Write) -> Result<(), ToolError> {
    let args = Args::parse(args, &["--session-dir", "--plan"], &[])?;
    let session_dir = Path::new(args.required("--session-dir")?);
    let plan = Path::new(args.required("--plan")?);
    estimate::run_estimate(session_dir, plan, out)
}

fn run_record(args: &[&str], out: &mut dyn Write) -> Result<(), ToolError> {
    const KNOWN: [&str; 13] = [
        "--session-dir",
        "--session-ref",
        "--gpu",
        "--cpu",
        "--os-version",
        "--rustc-version",
        "--repo-commit",
        "--xcode-version",
        "--metal-toolchain",
        "--wgpu-lockfile",
        "--metal-lockfile",
        "--wgpu-version",
        "--wgpu-basis",
    ];
    let args = Args::parse(args, &KNOWN, &[])?;
    let path = |name: &str| args.required(name).map(PathBuf::from);
    let text = |name: &str| args.required(name).map(str::to_owned);
    let config = RecordConfig {
        session_dir: path("--session-dir")?,
        session_ref: text("--session-ref")?,
        gpu: text("--gpu")?,
        cpu: text("--cpu")?,
        os_version: text("--os-version")?,
        rustc_version: text("--rustc-version")?,
        repo_commit: text("--repo-commit")?,
        xcode_version: text("--xcode-version")?,
        metal_toolchain: text("--metal-toolchain")?,
        wgpu_lockfile: path("--wgpu-lockfile")?,
        metal_lockfile: path("--metal-lockfile")?,
        wgpu_version: text("--wgpu-version")?,
        wgpu_basis: text("--wgpu-basis")?,
    };
    let records = write_run_records(&config)?;
    writeln!(out, "records={records}").map_err(|_| OUTPUT)
}

fn run_judge(args: &[&str], out: &mut dyn Write) -> Result<(), ToolError> {
    const KNOWN: [&str; 6] = [
        "--first",
        "--second",
        "--min-taken-runs",
        "--gate-log",
        "--wgsl-sha256",
        "--msl-sha256",
    ];
    let args = Args::parse(args, &KNOWN, &["--second"])?;
    let digest =
        |name: &str| parse_digest(args.required(name)?).ok_or(ToolError::Usage("invalid sha256"));
    let config = JudgeConfig {
        first: PathBuf::from(args.required("--first")?),
        second: args
            .all("--second")
            .into_iter()
            .map(PathBuf::from)
            .collect(),
        min_taken_runs: number(args.required("--min-taken-runs")?)?,
        gate_log: PathBuf::from(args.required("--gate-log")?),
        digests: KernelDigests {
            wgsl: digest("--wgsl-sha256")?,
            msl: digest("--msl-sha256")?,
        },
    };
    let rows = judge_sessions(&config)?;
    writeln!(out, "{}", judge::render(&rows)).map_err(|_| OUTPUT)
}
