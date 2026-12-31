//! シェーダーの検証の有無の測定（spec TASK-1571）を扱う道具。契約の crate の試験が出した行を読み
//! （[`line`]・[`log`]）、run の記録にし（[`runrecord`]）、記録を腕の間で比べる（[`compare`]）。
//!
//! device には触れず、子も起こさない。比べる条件が違う行と記録は、値を出す前に断る。
//! bin `validation-cost`（`src/main.rs`）が [`run`] を呼ぶ。副命令と引数は
//! `docs/pipeline-shader-validation-cost.md`。

use std::ffi::OsString;
use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

pub mod compare;
pub mod error;
pub mod line;
pub mod log;
mod rebuild;
pub mod runrecord;

use error::ToolError;
use runrecord::RecordConfig;

const OUTPUT: ToolError = ToolError::Io("cannot write to standard output");

/// `limit` バイトまでのファイルを読む。超えれば `InvalidData`。
pub(crate) fn read_bounded(path: &Path, limit: usize) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}

/// `--name value` の並び。`names` の全部がちょうど 1 回ずつ要り、`names` の順の値を返す。
fn arguments<'a, const N: usize>(
    args: &[&'a str],
    names: [&str; N],
) -> Result<[&'a str; N], ToolError> {
    let mut values = [None; N];
    let mut rest = args.iter();
    while let Some(name) = rest.next() {
        let at = names.iter().position(|known| known == name);
        let slot = at.and_then(|at| values.get_mut(at));
        let slot = slot.ok_or(ToolError::Usage("unknown argument"))?;
        let value = rest.next().ok_or(ToolError::Usage("missing value"))?;
        if slot.replace(*value).is_some() {
            return Err(ToolError::Usage("duplicate argument"));
        }
    }
    if values.contains(&None) {
        return Err(ToolError::Usage("missing required argument"));
    }
    Ok(values.map(Option::unwrap_or_default))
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
    let line = match args.split_first() {
        Some((&"record", rest)) => run_record(rest)?,
        Some((&"compare", rest)) => {
            let [dir] = arguments(rest, ["--runs-dir"])?;
            compare::compare_dir(Path::new(dir))?
        }
        _ => return Err(ToolError::Usage("expected record or compare")),
    };
    writeln!(out, "{line}").map_err(|_| OUTPUT)
}

fn run_record(args: &[&str]) -> Result<String, ToolError> {
    let [
        log,
        runs_dir,
        probe_before,
        probe_after,
        session_ref,
        run_prefix,
        cpu,
        rustc_version,
        metal_toolchain,
        lockfile,
        features,
    ] = arguments(
        args,
        [
            "--log",
            "--runs-dir",
            "--probe-before",
            "--probe-after",
            "--session-ref",
            "--run-prefix",
            "--cpu",
            "--rustc-version",
            "--metal-toolchain",
            "--lockfile",
            "--features",
        ],
    )?;
    let records = runrecord::write_run_records(&RecordConfig {
        log: PathBuf::from(log),
        runs_dir: PathBuf::from(runs_dir),
        probe_before: PathBuf::from(probe_before),
        probe_after: PathBuf::from(probe_after),
        session_ref: session_ref.to_owned(),
        run_prefix: run_prefix.to_owned(),
        cpu: cpu.to_owned(),
        rustc_version: rustc_version.to_owned(),
        metal_toolchain: metal_toolchain.to_owned(),
        lockfile: PathBuf::from(lockfile),
        features: features.split(',').map(str::to_owned).collect(),
    })?;
    Ok(format!("records={records}"))
}
