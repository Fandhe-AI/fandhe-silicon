//! CUDA の機械語の記録（spec TASK-2972 のポインタ）を扱う道具。作り方のファイルを読み（[`recipe`]）、
//! 逆アセンブラの返す JSON を関数ごとの件数に畳み（[`listing`]）、件数だけを持つ記録にする（[`record`]）。
//! `nvdisasm` は [`tool`] が起動し、記録どうしと run の記録の照らしは [`pairing`] が持つ。
//!
//! 記録が持つのは件数・名前・版・ハッシュで、命令の要素から読むのは `opcode` だけ。失敗の表示は固定の字句。
//! 本 crate は device に触れない。bin `cuda-code`（`src/main.rs`）が [`run`] を呼ぶ。副命令と手順は
//! `docs/cuda-machine-code-record.md`。

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::path::Path;

use fandhe_silicon_core::hash::sha256_bytes;
use measure_perf::jsonread;
use measure_perf::record::{HashTable, Sha256};

pub mod error;
pub mod listing;
pub mod pairing;
pub mod recipe;
pub mod record;
pub mod tool;

use error::ToolError;
use record::Record;

#[cfg(test)]
#[path = "../../perf/tests/common/mod.rs"]
mod work;

/// ソース 1 つと cubin の大きさの上限（バイト）。
pub const MAX_INPUT_BYTES: usize = 16 * 1024 * 1024;

const ELF_MAGIC: &[u8] = b"\x7fELF";
const OUTPUT: ToolError = ToolError::Io("cannot write to standard output");

/// `limit` バイトまでの通常のファイルを読む。FIFO は開く操作が戻らないので、開く前に種類を見る。
fn read_bounded(path: &Path, limit: usize) -> Result<Vec<u8>, ToolError> {
    let failed = |e: std::io::Error| match e.kind() {
        ErrorKind::FileTooLarge => ToolError::Io("a file is too large"),
        _ => ToolError::Io("cannot read a file"),
    };
    if !std::fs::metadata(path).map_err(failed)?.is_file() {
        return Err(ToolError::Io("not a regular file"));
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|f| f.take(limit as u64 + 1).read_to_end(&mut bytes))
        .map_err(failed)?;
    if bytes.len() > limit {
        return Err(failed(ErrorKind::FileTooLarge.into()));
    }
    Ok(bytes)
}

fn sha256(bytes: &[u8]) -> Result<Sha256, ToolError> {
    let hex: String = sha256_bytes(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Sha256::parse(&hex).map_err(|_| ToolError::Io("cannot hash a file"))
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

/// 副命令を 1 つ実行し、成功の 1 行を `out` に書く。`args` はプログラム名を除く。
pub fn run(args: &[OsString], out: &mut dyn Write) -> Result<(), ToolError> {
    let args: Vec<&str> = args
        .iter()
        .map(|a| {
            a.to_str()
                .ok_or(ToolError::Usage("an argument is not UTF-8"))
        })
        .collect::<Result<_, _>>()?;
    let line = match args.split_first() {
        Some((&"record", rest)) => {
            run_record(rest)?;
            "recorded"
        }
        Some((&"match-run", rest)) => {
            let [record, run] = arguments(rest, ["--record", "--run"])?;
            let record = read_record(record)?;
            let run = read_bounded(Path::new(run), jsonread::MAX_BYTES)?;
            pairing::match_run(&record, &run)?;
            "matched"
        }
        Some((&"match-records", rest)) => {
            let [before, after] = arguments(rest, ["--before", "--after"])?;
            pairing::match_records(&read_record(before)?, &read_record(after)?)?;
            "comparable"
        }
        _ => {
            return Err(ToolError::Usage(
                "expected record, match-run or match-records",
            ));
        }
    };
    writeln!(out, "{line}").map_err(|_| OUTPUT)
}

fn read_record(path: &str) -> Result<Record, ToolError> {
    Record::parse(&read_bounded(Path::new(path), jsonread::MAX_BYTES)?)
}

/// 作り方を読み、cubin を逆アセンブルして件数の記録を書く。どこかで失敗すれば記録は残らない。
fn run_record(args: &[&str]) -> Result<(), ToolError> {
    let [recipe, cubin, sources_dir, nvdisasm, out] = arguments(
        args,
        [
            "--recipe",
            "--cubin",
            "--sources-dir",
            "--nvdisasm",
            "--out",
        ],
    )?;
    let nvdisasm = Path::new(nvdisasm);
    if !nvdisasm.is_absolute() {
        return Err(ToolError::Usage("--nvdisasm is not an absolute path"));
    }
    // 大きすぎる作り方も、形の誤りと同じ終了コードで断る。
    let recipe =
        read_bounded(Path::new(recipe), recipe::MAX_RECIPE_BYTES).map_err(|e| match e {
            ToolError::Io("a file is too large") => ToolError::Recipe("the recipe is invalid"),
            other => other,
        })?;
    let recipe = recipe::parse(&recipe)?;
    let out = Path::new(out);
    // 逆アセンブルの前に早く断る。上書きしないことは、書くときの `create_new` が守る。
    if out.symlink_metadata().is_ok() {
        return Err(ToolError::Io("the output file already exists"));
    }
    let mut source_sha256 = HashTable::new();
    for name in &recipe.sources {
        let path = Path::new(sources_dir).join(name.as_str());
        let hash = sha256(&read_bounded(&path, MAX_INPUT_BYTES)?)?;
        source_sha256.insert(name.clone(), hash);
    }
    let cubin = std::path::absolute(cubin).map_err(|_| ToolError::Io("cannot read a file"))?;
    let bytes = read_bounded(&cubin, MAX_INPUT_BYTES)?;
    if !bytes.starts_with(ELF_MAGIC) {
        return Err(ToolError::Mismatch("cubin is not an ELF file"));
    }
    let cubin_sha256 = sha256(&bytes)?;

    let output = tool::disassemble(nvdisasm, &cubin, recipe.annotations)?;
    if sha256(&read_bounded(&cubin, MAX_INPUT_BYTES)?)? != cubin_sha256 {
        return Err(ToolError::Mismatch("cubin changed while reading"));
    }
    let listing = listing::parse(&output, recipe.annotations)?;
    if listing.version != recipe.nvdisasm_version {
        return Err(ToolError::Mismatch("nvdisasm version"));
    }
    let (major, minor) = recipe.target.version();
    if listing.sm != (u64::from(major), u64::from(minor)) {
        return Err(ToolError::Mismatch("target"));
    }

    let (mut entries, mut other_functions): (Vec<_>, Vec<_>) = listing
        .functions
        .into_iter()
        .partition(|f| recipe.entries.contains(&f.name));
    // 関数の名前は重複しないので、数が同じなら申告した入口が全部ある。
    let found: BTreeSet<&str> = entries.iter().map(|f| f.name.as_str()).collect();
    if found.len() != recipe.entries.len() {
        return Err(ToolError::Mismatch("entry missing"));
    }
    if recipe.annotations && entries.iter().any(|f| f.register_count.is_none()) {
        return Err(ToolError::Listing("register annotation"));
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    other_functions.sort_by(|a, b| a.name.cmp(&b.name));
    let record = Record {
        target: recipe.target,
        compile_steps: recipe.compile_steps,
        source_sha256,
        cubin_sha256,
        cubin_bytes: bytes.len() as u64,
        nvdisasm_version: listing.version,
        nvdisasm_schema_version: listing.schema_version,
        annotations: recipe.annotations,
        entries,
        other_functions,
    };
    record::write_new(out, &record)
}
