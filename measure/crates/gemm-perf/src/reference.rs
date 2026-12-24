//! 行ごとの CPU の参照をファイルに書き出し、その一覧を読む。spec TASK-1065 のポインタ。
//!
//! 参照は `<行の名前>.f32le`（リトルエンディアンの f32、行優先の M×N）。一覧
//! `reference-manifest.json` は全部の参照を書けた後にだけ作る。書き込みは新規の作成だけで、
//! 途中で失敗すると書けた参照は残る（自動では消さない）。

use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::parity::gemm_inputs::{
    GemmGateRow, GemmInputDtype, generate_f32, reference_for,
};
use measure_perf::jsonread::{self, Value};

use crate::error::ToolError;
use crate::{hex, parse_digest, row_from_name};

/// 一覧のファイルの名前。
const MANIFEST_NAME: &str = "reference-manifest.json";
/// 一覧の書式の名前。
const MANIFEST_SCHEMA: &str = "gemm-perf-reference/1";
/// 読む一覧の大きさの上限（バイト）。
const MAX_MANIFEST_BYTES: u64 = 64 * 1024;

const INVALID: ToolError = ToolError::Reference("invalid manifest");
/// 行の指定の誤り。
pub(crate) const BAD_ROWS: ToolError = ToolError::Reference("rows must be non-empty and unique");
const COMPUTE: ToolError = ToolError::Reference("cannot compute the reference");
const WRITE: ToolError = ToolError::Io("cannot write a reference file");
const READ: ToolError = ToolError::Io("cannot read the manifest");

/// 参照のファイル 1 つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferenceFile {
    /// 行。
    pub row: GemmGateRow,
    /// 参照のファイルのパス。
    pub path: PathBuf,
    /// 参照のファイルの sha256。
    pub sha256: [u8; 32],
}

fn reference_path(dir: &Path, row: GemmGateRow) -> PathBuf {
    dir.join(format!("{}.f32le", row.name()))
}

/// 行の参照（binary16 の入力・f32 の累積）をリトルエンディアンの列にする。
fn reference_bytes(row: GemmGateRow) -> Result<Vec<u8>, ToolError> {
    let inputs = generate_f32(row).map_err(|_| COMPUTE)?;
    let reference = reference_for(row, GemmInputDtype::F16Acc, &inputs).map_err(|_| COMPUTE)?;
    drop(inputs);
    let values = reference.values();
    let len = values.len().checked_mul(4).ok_or(COMPUTE)?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(len).map_err(|_| COMPUTE)?;
    for v in values {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    Ok(bytes)
}

fn write_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// `rows` の参照を `out_dir`（在るディレクトリ）に書き、最後に一覧を書く。
///
/// 順は `GemmGateRow::ALL`。行が空か重複、`out_dir` がディレクトリでない、または書くファイルの名前が
/// 1 つでも在れば、参照を計算せず何も書かない。
pub fn write_references(
    out_dir: &Path,
    rows: &[GemmGateRow],
) -> Result<Vec<ReferenceFile>, ToolError> {
    write_with(out_dir, rows, reference_bytes)
}

/// [`write_references`] の本体。行のバイト列の作り方を受ける。
fn write_with(
    out_dir: &Path,
    rows: &[GemmGateRow],
    mut bytes_of: impl FnMut(GemmGateRow) -> Result<Vec<u8>, ToolError>,
) -> Result<Vec<ReferenceFile>, ToolError> {
    let ordered: Vec<GemmGateRow> = GemmGateRow::ALL
        .into_iter()
        .filter(|r| rows.contains(r))
        .collect();
    if rows.is_empty() || ordered.len() != rows.len() {
        return Err(BAD_ROWS);
    }
    match fs::metadata(out_dir) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Err(ToolError::Io("the output path is not a directory")),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return Err(ToolError::Io("the output directory does not exist"));
        }
        Err(_) => return Err(ToolError::Io("cannot inspect the output directory")),
    }
    let manifest = out_dir.join(MANIFEST_NAME);
    let names = ordered
        .iter()
        .map(|&row| reference_path(out_dir, row))
        .chain(std::iter::once(manifest.clone()));
    for path in names {
        // 切れたシンボリックリンクも「在る」に数える。
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Ok(_) => return Err(ToolError::Io("an output file already exists")),
            Err(_) => return Err(ToolError::Io("cannot inspect an output file")),
        }
    }
    let mut files = Vec::new();
    let mut entries = Vec::new();
    for row in ordered {
        let bytes = bytes_of(row)?;
        let path = reference_path(out_dir, row);
        write_new(&path, &bytes).map_err(|_| WRITE)?;
        let sha256 = sha256_bytes(&bytes);
        entries.push(format!(
            r#"{{"row":"{}","elements":{},"sha256":"{}"}}"#,
            row.name(),
            bytes.len() / 4,
            hex(&sha256)
        ));
        files.push(ReferenceFile { row, path, sha256 });
    }
    let text = format!(
        r#"{{"schema":"{MANIFEST_SCHEMA}","rows":[{}]}}"#,
        entries.join(",")
    );
    write_new(&manifest, text.as_bytes()).map_err(|_| WRITE)?;
    Ok(files)
}

/// object のキーがちょうど `keys` か。
fn has_keys(value: &Value, keys: &[&str]) -> bool {
    matches!(value, Value::Object(members)
        if members.len() == keys.len() && keys.iter().all(|k| value.get(k).is_some()))
}

/// `dir` の一覧を読む。
///
/// 参照のパスは一覧から読まず、`dir` と行の名前から作る。参照のファイル自体の長さと sha256 は
/// 照らさない（読む側の `gemm_perf::read_reference` が照らす）。
pub fn load_manifest(dir: &Path) -> Result<Vec<ReferenceFile>, ToolError> {
    let path = dir.join(MANIFEST_NAME);
    let metadata = fs::metadata(&path).map_err(|_| READ)?;
    if !metadata.is_file() || metadata.len() > MAX_MANIFEST_BYTES {
        return Err(INVALID);
    }
    let mut bytes = Vec::new();
    File::open(&path)
        .map_err(|_| READ)?
        .take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| READ)?;
    if u64::try_from(bytes.len()).map_or(true, |len| len > MAX_MANIFEST_BYTES) {
        return Err(INVALID);
    }
    let value = jsonread::parse(&bytes).map_err(|_| INVALID)?;
    if !has_keys(&value, &["schema", "rows"])
        || value.get("schema").and_then(Value::as_str) != Some(MANIFEST_SCHEMA)
    {
        return Err(INVALID);
    }
    let entries = value
        .get("rows")
        .and_then(Value::as_array)
        .filter(|e| !e.is_empty())
        .ok_or(INVALID)?;
    let mut files: Vec<ReferenceFile> = Vec::new();
    for entry in entries {
        let file = read_entry(dir, entry).ok_or(INVALID)?;
        if files.iter().any(|f| f.row == file.row) {
            return Err(INVALID);
        }
        files.push(file);
    }
    Ok(files)
}

fn read_entry(dir: &Path, entry: &Value) -> Option<ReferenceFile> {
    if !has_keys(entry, &["row", "elements", "sha256"]) {
        return None;
    }
    let row = row_from_name(entry.get("row")?.as_str()?)?;
    let elements = u64::try_from(row.m().checked_mul(row.n())?).ok()?;
    if entry.get("elements")?.as_u64()? != elements {
        return None;
    }
    Some(ReferenceFile {
        row,
        path: reference_path(dir, row),
        sha256: parse_digest(entry.get("sha256")?.as_str()?)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// mode 0700 で 1 段のディレクトリを作る。
    #[cfg(unix)]
    fn create_private_dir(path: &Path) -> std::io::Result<()> {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)
    }

    /// mode の無い環境では指定せずに作る。
    #[cfg(not(unix))]
    fn create_private_dir(path: &Path) -> std::io::Result<()> {
        fs::create_dir(path)
    }

    /// 一時ディレクトリの下に（Unix では mode 0700 で）新しく作る（名前が在れば通し番号を変える）。
    /// 単体試験には `CARGO_TARGET_TMPDIR` が無いので、`tests/common` は使えない。
    fn work_dir() -> PathBuf {
        for n in 0..1000 {
            let name = format!("gemm-perf-reference-unit-{}-{n}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            match create_private_dir(&dir) {
                Ok(()) => return dir,
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => panic!("cannot create a work directory: {e}"),
            }
        }
        panic!("no free work directory name");
    }

    #[test]
    fn a_failure_on_the_second_row_leaves_no_manifest() {
        let dir = work_dir();
        let rows = [GemmGateRow::Sq2048, GemmGateRow::Sq512];
        let result = write_with(&dir, &rows, |row| match row {
            GemmGateRow::Sq512 => Ok(vec![0; 4]),
            _ => Err(COMPUTE),
        });
        let first = dir.join("sq512.f32le");
        let kept = fs::read(&first);
        let second = dir.join("sq2048.f32le").exists();
        let manifest = dir.join(MANIFEST_NAME).exists();
        let _ = fs::remove_file(&first);
        fs::remove_dir(&dir).unwrap();
        assert_eq!(result, Err(COMPUTE));
        assert_eq!(kept.unwrap(), vec![0; 4]);
        assert!(!second);
        assert!(!manifest);
    }
}
