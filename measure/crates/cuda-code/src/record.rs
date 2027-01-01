//! 機械語の記録（cubin 1 つに JSON 1 つ）の型・書き出し・読み。spec TASK-2972 のポインタ。
//!
//! `record` の副命令が書き、結び付けと比べ（`match-run`・`match-records`）が読み直す。
//! 読み手は値を構造体に取り込んでから `to_json` を通し、ファイルの字句と一致しなければ受け付けない。
//! 欄の順と、ほかの欄から計算する値（合計・まとめた件数・ローカルメモリの件数）は書く側の 1 か所だけにある。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::Path;

use measure_perf::json;
use measure_perf::jsonread::{self, Value};
use measure_perf::record::{HashTable, Name, SemVer, Sha256};

use crate::error::ToolError;
use crate::listing::{Function, INSTRUCTION_BYTES, MAX_FUNCTIONS, is_function_name, is_opcode};
use crate::recipe::{CompileStep, MAX_ENTRIES, Target, compile_steps, is_entry_name};

/// `record_kind` の値。
pub const RECORD_KIND: &str = "cuda-machine-code";
/// `schema_version` の値。
pub const SCHEMA_VERSION: &str = "1";

const INVALID: ToolError = ToolError::Record("a machine code record is invalid");
const WRITE: ToolError = ToolError::Io("cannot write the record");

/// 記録の全体。`entries`・`other_functions` は名前の順で持つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// 対象の `sm_XX`。
    pub target: Target,
    /// 通した道具の申告。
    pub compile_steps: Vec<CompileStep>,
    /// ソースとヘッダーの SHA-256。
    pub source_sha256: HashTable,
    /// cubin の SHA-256。
    pub cubin_sha256: Sha256,
    /// cubin のバイト数。
    pub cubin_bytes: u64,
    /// `nvdisasm` の版。
    pub nvdisasm_version: SemVer,
    /// `nvdisasm` の JSON の書式の版。
    pub nvdisasm_schema_version: SemVer,
    /// 注記を読んだか。渡した選択肢の欄はこれで決まる。
    pub annotations: bool,
    /// 申告した入口の関数。
    pub entries: Vec<Function>,
    /// それ以外の関数。
    pub other_functions: Vec<Function>,
}

/// `nvdisasm` に渡す選択肢。cubin のパスは含まない。起動と記録の両方がこれを使う。
pub fn nvdisasm_options(annotations: bool) -> &'static [&'static str] {
    if annotations {
        &["--emit-json", "--annotate"]
    } else {
        &["--emit-json"]
    }
}

fn push_counts<'a>(out: &mut String, counts: impl IntoIterator<Item = (&'a str, u64)>) {
    out.push('{');
    for (i, (name, n)) in counts.into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        json::push_string(out, name);
        let _ = write!(out, ":{n}");
    }
    out.push('}');
}

fn push_function(out: &mut String, function: &Function) -> Result<(), ToolError> {
    let instructions = function.instruction_count().ok_or(INVALID)?;
    out.push_str("{\"name\":");
    json::push_string(out, &function.name);
    let _ = write!(
        out,
        ",\"code_bytes\":{},\"instruction_count\":{instructions},\"gap_count\":{},\"opcode_counts\":",
        function.code_bytes, function.gap_count
    );
    push_counts(
        out,
        function.opcode_counts.iter().map(|(k, &v)| (k.as_str(), v)),
    );
    out.push_str(",\"base_opcode_counts\":");
    push_counts(out, function.base_opcode_counts());
    let _ = write!(
        out,
        ",\"local_load_count\":{},\"local_store_count\":{},\"register_count\":",
        function.local_load_count(),
        function.local_store_count()
    );
    json::push_opt_u64(out, function.register_count);
    out.push('}');
    Ok(())
}

fn push_functions(out: &mut String, functions: &[Function]) -> Result<(), ToolError> {
    out.push('[');
    for (i, function) in functions.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_function(out, function)?;
    }
    out.push(']');
    Ok(())
}

impl Record {
    /// 欄の順が固定の 1 行の JSON にする（末尾の改行は付けない）。
    pub fn to_json(&self) -> Result<String, ToolError> {
        let mut out = String::from("{\"record_kind\":");
        json::push_string(&mut out, RECORD_KIND);
        out.push_str(",\"schema_version\":");
        json::push_string(&mut out, SCHEMA_VERSION);
        out.push_str(",\"target\":");
        json::push_string(&mut out, self.target.as_str());
        out.push_str(",\"compile_steps\":[");
        for (i, step) in self.compile_steps.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"tool\":");
            json::push_string(&mut out, step.tool.name());
            out.push_str(",\"version\":");
            json::push_string(&mut out, step.version.as_str());
            out.push_str(",\"options\":");
            json::push_str_array(&mut out, step.options.iter().map(|o| o.as_str()));
            out.push('}');
        }
        out.push_str("],\"source_sha256\":");
        json::push_str_map(
            &mut out,
            self.source_sha256
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str())),
        );
        out.push_str(",\"cubin_sha256\":");
        json::push_string(&mut out, self.cubin_sha256.as_str());
        let _ = write!(
            out,
            ",\"cubin_bytes\":{},\"nvdisasm_version\":",
            self.cubin_bytes
        );
        json::push_string(&mut out, self.nvdisasm_version.as_str());
        out.push_str(",\"nvdisasm_schema_version\":");
        json::push_string(&mut out, self.nvdisasm_schema_version.as_str());
        out.push_str(",\"nvdisasm_options\":");
        json::push_str_array(&mut out, nvdisasm_options(self.annotations).iter().copied());
        out.push_str(",\"entries\":");
        push_functions(&mut out, &self.entries)?;
        out.push_str(",\"other_functions\":");
        push_functions(&mut out, &self.other_functions)?;
        out.push('}');
        Ok(out)
    }

    /// 記録のファイルの中身を読む。`record` が書く形でなければ失敗。
    pub fn parse(bytes: &[u8]) -> Result<Self, ToolError> {
        let root = jsonread::parse(bytes).map_err(|_| INVALID)?;
        let record = record(&root).ok_or(INVALID)?;
        let json = record.to_json()?;
        if bytes.strip_suffix(b"\n") != Some(json.as_bytes()) {
            return Err(INVALID);
        }
        Ok(record)
    }
}

fn text<'a>(root: &'a Value, key: &str) -> Option<&'a str> {
    root.get(key)?.as_str()
}

fn members(value: &Value) -> Option<&[(String, Value)]> {
    match value {
        Value::Object(members) => Some(members),
        _ => None,
    }
}

/// 関数 1 つを読み、関数の中で閉じる関係（バイト数・件数が 1 以上・注記の有無）を確かめる。
fn function(value: &Value, annotations: bool) -> Option<Function> {
    let mut opcode_counts = BTreeMap::new();
    for (opcode, n) in members(value.get("opcode_counts")?)? {
        let n = n.as_u64().filter(|&n| n > 0)?;
        if !is_opcode(opcode) {
            return None;
        }
        opcode_counts.insert(opcode.clone(), n);
    }
    let register_count = match value.get("register_count")? {
        Value::Null => None,
        number if annotations => Some(number.as_u64()?),
        _ => return None,
    };
    let function = Function {
        name: text(value, "name")
            .filter(|name| is_function_name(name))?
            .to_owned(),
        code_bytes: value.get("code_bytes")?.as_u64()?,
        gap_count: value.get("gap_count")?.as_u64()?,
        opcode_counts,
        register_count,
    };
    let instructions = function.instruction_count().filter(|&n| n > 0)?;
    let bytes = instructions
        .checked_add(function.gap_count)?
        .checked_mul(INSTRUCTION_BYTES)?;
    (bytes == function.code_bytes).then_some(function)
}

/// 関数の並び。名前は厳密な昇順。
fn functions(value: &Value, annotations: bool) -> Option<Vec<Function>> {
    let functions: Vec<Function> = value
        .as_array()?
        .iter()
        .map(|item| function(item, annotations))
        .collect::<Option<_>>()?;
    functions
        .is_sorted_by(|a, b| a.name < b.name)
        .then_some(functions)
}

fn record(root: &Value) -> Option<Record> {
    let options: Vec<&str> = root
        .get("nvdisasm_options")?
        .as_array()?
        .iter()
        .map(Value::as_str)
        .collect::<Option<_>>()?;
    let annotations = [false, true]
        .into_iter()
        .find(|&a| nvdisasm_options(a) == options)?;
    let mut source_sha256 = HashTable::new();
    for (name, hash) in members(root.get("source_sha256")?)? {
        source_sha256.insert(Name::parse(name).ok()?, Sha256::parse(hash.as_str()?).ok()?);
    }
    let entries = functions(root.get("entries")?, annotations)?;
    let other_functions = functions(root.get("other_functions")?, annotations)?;
    let names: BTreeSet<&str> = other_functions.iter().map(|f| f.name.as_str()).collect();
    let entries_are_valid = entries.iter().all(|f| {
        is_entry_name(&f.name)
            && !names.contains(f.name.as_str())
            && f.register_count.is_some() == annotations
    });
    let count = entries.len().checked_add(other_functions.len())?;
    if !(1..=MAX_ENTRIES).contains(&source_sha256.len())
        || !(1..=MAX_ENTRIES).contains(&entries.len())
        || count > MAX_FUNCTIONS
        || !entries_are_valid
    {
        return None;
    }
    Some(Record {
        target: Target::parse(text(root, "target")?)?,
        compile_steps: compile_steps(root.get("compile_steps")?)?,
        source_sha256,
        cubin_sha256: Sha256::parse(text(root, "cubin_sha256")?).ok()?,
        cubin_bytes: root.get("cubin_bytes")?.as_u64()?,
        nvdisasm_version: SemVer::parse(text(root, "nvdisasm_version")?).ok()?,
        nvdisasm_schema_version: SemVer::parse(text(root, "nvdisasm_schema_version")?).ok()?,
        annotations,
        entries,
        other_functions,
    })
}

/// 記録を新しいファイルへ書く（末尾に改行 1 つ）。既にあるファイルは上書きしない。
///
/// 途中で失敗したときは、この呼び出しで作ったものを取り除く（前からあったファイルには触れない）。unix では
/// group・other が書けない mode にする。run の記録の `measure_perf::record::write_new` に倣う（型が違う）。
pub fn write_new(path: &Path, record: &Record) -> Result<(), ToolError> {
    let json = record.to_json()?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o644);
    }
    let file = options.open(path).map_err(|_| WRITE)?;
    write_or_remove(path, file, |f| {
        strip_group_other_write(f)?;
        f.write_all(json.as_bytes())?;
        f.write_all(b"\n")
    })
}

/// [`write_new`] が作ったばかりの `file` へ `body` で書く。失敗したら `path` を消す。
fn write_or_remove(
    path: &Path,
    mut file: File,
    body: impl FnOnce(&mut File) -> std::io::Result<()>,
) -> Result<(), ToolError> {
    body(&mut file).map_err(|_| {
        drop(file);
        // 部分のファイルを残すと再試行が断られるため、自分が作ったものを消す。
        let _ = std::fs::remove_file(path);
        WRITE
    })
}

/// 作った直後の記述子から group・other の書き込みのビットだけを外す。unix 以外では何もしない。
fn strip_group_other_write(file: &File) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = file.metadata()?.permissions();
        let mode = permissions.mode();
        if mode & 0o022 != 0 {
            permissions.set_mode(mode & !0o022);
            file.set_permissions(permissions)?;
        }
    }
    #[cfg(not(unix))]
    let _ = file;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 作るときの mode は umask で絞られるので、広げた mode を渡して照らす。絞られた mode は緩めない。
    #[cfg(unix)]
    #[test]
    fn only_the_group_and_other_write_bits_are_removed() {
        use std::os::unix::fs::PermissionsExt;
        let work = crate::work::WorkDir::new("cuda-code-mode");
        for (name, before, after) in [("a", 0o666, 0o644), ("b", 0o600, 0o600)] {
            let file = File::create_new(work.path().join(name)).unwrap();
            file.set_permissions(std::fs::Permissions::from_mode(before))
                .unwrap();
            strip_group_other_write(&file).unwrap();
            let mode = file.metadata().unwrap().permissions().mode();
            assert_eq!(mode & 0o777, after);
        }
    }

    #[test]
    fn a_failed_write_removes_the_file_it_created() {
        let work = crate::work::WorkDir::new("cuda-code-write");
        let path = work.path().join("record.json");
        let file = File::create_new(&path).unwrap();
        let failed = write_or_remove(&path, file, |f| {
            f.write_all(b"partial")?;
            Err(std::io::ErrorKind::Other.into())
        });
        assert_eq!(failed, Err(WRITE));
        assert!(!path.exists());
    }
}
