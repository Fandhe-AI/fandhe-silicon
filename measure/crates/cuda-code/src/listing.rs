//! `nvdisasm --emit-json` が返す字句を件数の表に畳む。I/O は持たず、`record` の副命令が呼ぶ。
//!
//! 読むのは全体の情報の版と `SM`、関数の名前・バイト数・命令の名前、求められたときだけレジスタ数の注記。
//! ほかの欄は読まずに捨てるので、オペランドやソースの行はこの module の外へ出ない。
//! 1 つでも読めなければ、読めた分を返さずに失敗にする。

use std::collections::{BTreeMap, BTreeSet};

use measure_perf::jsonread::{self, Value};
use measure_perf::record::SemVer;

use crate::error::ToolError;

/// 関数の数の上限。
pub const MAX_FUNCTIONS: usize = 1024;
/// 命令の名前の長さの上限（バイト）。
pub const MAX_OPCODE_BYTES: usize = 64;
/// 関数の名前の長さの上限（バイト）。
pub const MAX_FUNCTION_NAME_BYTES: usize = 1024;
/// 命令 1 つ（隙間を含む）が占めるバイト数。
pub const INSTRUCTION_BYTES: u64 = 16;

const SHAPE: ToolError = ToolError::Listing("unexpected shape");
const VERSION: ToolError = ToolError::Mismatch("nvdisasm version");
const INSTRUCTION: ToolError = ToolError::Listing("unreadable instruction");
const REGISTERS: ToolError = ToolError::Listing("register annotation");

/// 関数 1 つの件数。数え直せる値（合計など）は欄に持たず、メソッドで計算する。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    /// 関数の名前。
    pub name: String,
    /// 関数のバイト数。
    pub code_bytes: u64,
    /// 空の命令（隙間）の数。
    pub gap_count: u64,
    /// `.` より後ろも含めた綴りを鍵にした件数。
    pub opcode_counts: BTreeMap<String, u64>,
    /// 注記の R レジスタの数。注記を読まないときと、注記が無いときは `None`。
    pub register_count: Option<u64>,
}

impl Function {
    /// 空でない命令の数。合計が `u64` に収まらなければ `None`。
    pub fn instruction_count(&self) -> Option<u64> {
        self.opcode_counts
            .values()
            .try_fold(0u64, |sum, &n| sum.checked_add(n))
    }

    /// 最初の `.` の前の名前ごとの件数。
    pub fn base_opcode_counts(&self) -> BTreeMap<&str, u64> {
        let mut counts = BTreeMap::new();
        for (opcode, &n) in &self.opcode_counts {
            let base = opcode.split_once('.').map_or(opcode.as_str(), |(b, _)| b);
            let slot: &mut u64 = counts.entry(base).or_default();
            // 呼び手が先に全体の合計の桁あふれを断るので、飽和は起きない。
            *slot = slot.saturating_add(n);
        }
        counts
    }

    /// ローカルメモリの読み（`LDL`）の件数。
    pub fn local_load_count(&self) -> u64 {
        self.base_opcode_counts().get("LDL").copied().unwrap_or(0)
    }

    /// ローカルメモリの書き（`STL`）の件数。
    pub fn local_store_count(&self) -> u64 {
        self.base_opcode_counts().get("STL").copied().unwrap_or(0)
    }
}

/// 読んだ出力の全体。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    /// 出力を作った `nvdisasm` の版。
    pub version: SemVer,
    /// JSON の書式の版。
    pub schema_version: SemVer,
    /// `SM.version` の `(major, minor)`。
    pub sm: (u64, u64),
    /// 関数。出力の順で、名前の重複は無い。
    pub functions: Vec<Function>,
}

/// 件数の鍵にできる綴りか。先頭は `A`〜`Z`、残りは ASCII の英数字と `_`、区切りの `.` は語の間に 1 つずつ。
pub fn is_opcode(name: &str) -> bool {
    name.len() <= MAX_OPCODE_BYTES
        && name.starts_with(|c: char| c.is_ascii_uppercase())
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.'))
        && name.split('.').all(|part| !part.is_empty())
}

/// 記録に載せられる関数の名前か。1〜[`MAX_FUNCTION_NAME_BYTES`] バイトの表示できる ASCII で、
/// 空白・`/`・`\`・`~`・`"`・`'` を含まないものに限る。出力の読みと記録の読みの両方が使う。
pub fn is_function_name(name: &str) -> bool {
    (1..=MAX_FUNCTION_NAME_BYTES).contains(&name.len())
        && name
            .bytes()
            .all(|c| c.is_ascii_graphic() && !matches!(c, b'/' | b'\\' | b'~' | b'"' | b'\''))
}

fn number(value: &Value, key: &str) -> Result<u64, ToolError> {
    value.get(key).and_then(Value::as_u64).ok_or(SHAPE)
}

/// `nvdisasm V<x.y.z>` の版。後ろは終わりか空白だけを受ける。
fn producer_version(producer: &str) -> Option<SemVer> {
    let rest = producer.strip_prefix("nvdisasm V")?;
    SemVer::parse(rest.split(' ').next()?).ok()
}

/// 全体の情報（1 つ目の要素）の版と `SM`。
fn metadata(value: &Value) -> Result<(SemVer, SemVer, (u64, u64)), ToolError> {
    let producer = value.get("Producer").and_then(Value::as_str).ok_or(SHAPE)?;
    let version = producer_version(producer).ok_or(VERSION)?;
    let schema = value.get("SchemaVersion").ok_or(SHAPE)?;
    let schema = format!(
        "{}.{}.{}",
        number(schema, "major")?,
        number(schema, "minor")?,
        number(schema, "revision")?
    );
    let schema = SemVer::parse(&schema).map_err(|_| SHAPE)?;
    let sm = value
        .get("SM")
        .and_then(|sm| sm.get("version"))
        .ok_or(SHAPE)?;
    Ok((
        version,
        schema,
        (number(sm, "major")?, number(sm, "minor")?),
    ))
}

/// `register` の種類の注記が持つレジスタの数。注記が無ければ `None`。重なりと数でない値は失敗。
fn registers(function: &Value) -> Result<Option<u64>, ToolError> {
    let Some(annotations) = function.get("annotations") else {
        return Ok(None);
    };
    let mut found = None;
    for annotation in annotations.as_array().ok_or(REGISTERS)? {
        if annotation.get("type").and_then(Value::as_str) != Some("register") {
            continue;
        }
        let count = annotation
            .get("R-regs")
            .and_then(Value::as_u64)
            .ok_or(REGISTERS)?;
        if found.replace(count).is_some() {
            return Err(REGISTERS);
        }
    }
    Ok(found)
}

fn function(value: &Value, annotations: bool) -> Result<Function, ToolError> {
    let name = value
        .get("function-name")
        .and_then(Value::as_str)
        .ok_or(SHAPE)?;
    if !is_function_name(name) {
        return Err(ToolError::Listing("function name"));
    }
    let code_bytes = number(value, "length")?;
    let instructions = value
        .get("sass-instructions")
        .and_then(Value::as_array)
        .ok_or(SHAPE)?;
    let mut gap_count = 0u64;
    let mut opcode_counts: BTreeMap<String, u64> = BTreeMap::new();
    for instruction in instructions {
        let opcode = instruction
            .get("opcode")
            .and_then(Value::as_str)
            .ok_or(INSTRUCTION)?;
        // 件数は要素の数を超えないので、加算は桁あふれしない。
        if opcode.is_empty() {
            gap_count += 1;
        } else if is_opcode(opcode) {
            *opcode_counts.entry(opcode.to_owned()).or_default() += 1;
        } else {
            return Err(INSTRUCTION);
        }
    }
    let expected = u64::try_from(instructions.len())
        .ok()
        .and_then(|n| n.checked_mul(INSTRUCTION_BYTES));
    if expected != Some(code_bytes) {
        return Err(ToolError::Listing("length differs"));
    }
    if opcode_counts.is_empty() {
        return Err(ToolError::Listing("empty function"));
    }
    Ok(Function {
        name: name.to_owned(),
        code_bytes,
        gap_count,
        opcode_counts,
        register_count: if annotations { registers(value)? } else { None },
    })
}

/// `nvdisasm` の標準出力を読む。`annotations` が偽なら注記は読まず、レジスタ数は全部 `None`。
///
/// 入口の有無と、版・`SM` の申告との照らしは呼び手が行う。
pub fn parse(bytes: &[u8], annotations: bool) -> Result<Listing, ToolError> {
    let root = jsonread::parse(bytes).map_err(|_| ToolError::Listing("invalid json"))?;
    let (meta, list) = match root.as_array().ok_or(SHAPE)? {
        [meta, list] => (meta, list),
        [meta, list, Value::Object(_)] => (meta, list),
        _ => return Err(SHAPE),
    };
    let (version, schema_version, sm) = metadata(meta)?;
    let list = list.as_array().ok_or(SHAPE)?;
    if !(1..=MAX_FUNCTIONS).contains(&list.len()) {
        return Err(SHAPE);
    }
    let mut names = BTreeSet::new();
    let mut functions = Vec::with_capacity(list.len());
    for item in list {
        let function = function(item, annotations)?;
        if !names.insert(function.name.clone()) {
            return Err(ToolError::Listing("duplicate function"));
        }
        functions.push(function);
    }
    Ok(Listing {
        version,
        schema_version,
        sm,
        functions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_producer_is_followed_by_nothing_or_a_space() {
        let version = |s| producer_version(s).map(|v| v.as_str().to_owned());
        assert_eq!(version("nvdisasm V0.0.1"), Some("0.0.1".to_owned()));
        assert_eq!(version("nvdisasm V0.0.1 x"), Some("0.0.1".to_owned()));
        assert_eq!(version("nvdisasm V0.0.1x"), None);
        assert_eq!(version("nvdisasm 0.0.1"), None);
    }

    #[test]
    fn an_opcode_has_a_fixed_shape() {
        for name in ["A", "AAA.X64_1.Y", &"A".repeat(MAX_OPCODE_BYTES)] {
            assert!(is_opcode(name), "{name}");
        }
        let long = "A".repeat(MAX_OPCODE_BYTES + 1);
        for name in ["", "a", "1A", ".A", "A.", "A..B", "A B", "A-B", &long] {
            assert!(!is_opcode(name), "{name}");
        }
    }
}
