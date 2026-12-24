//! 行列積の性能の run の道具（spec TASK-1065）。流す順の計画（[`plan`]）と、
//! 行ごとの CPU の参照の書き出し（[`reference`]）を持つ。device には触れない。
//! 子の起動（[`launch`]）・門の run の結果の照らし（[`gatelog`]）・1 セルの結果の
//! 読み（[`raw`]）は、ライブラリの部品で、bin の副命令は持たない。
//!
//! bin `gemm-perf`（`src/main.rs`）が [`run`] を呼ぶ。副命令と引数は `docs/gemm-perf.md`。

use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

use fandhe_silicon_core::parity::gemm_inputs::GemmGateRow;
use fandhe_silicon_core::parity::gemm_perf::PerfCounts;

mod args;
pub mod error;
pub mod gatelog;
pub mod launch;
pub mod plan;
pub mod raw;
pub mod reference;

use args::{Args, number};
use error::ToolError;
use plan::{PlanKind, PlanSpec, build_plan};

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
        _ => Err(ToolError::Usage("expected plan or reference")),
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
