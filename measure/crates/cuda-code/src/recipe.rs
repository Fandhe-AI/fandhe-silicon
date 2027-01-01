//! 作り方のファイル（cubin をどう作ったかの申告）の読み。`record` の副命令が最初に呼ぶ。
//! 知らない欄・欠けた欄・形の違う値は断る（重複したキーは `jsonread` が断る）。
//! 指定の形・版の形・ソースの名前の形は、[`crate::record`] が記録を読み直すときにも使う。

use std::collections::BTreeSet;

use measure_perf::jsonread::{self, Value};
use measure_perf::record::{Name, OptionToken, SemVer};

use crate::error::ToolError;

/// 作り方のファイルの大きさの上限（バイト）。
pub const MAX_RECIPE_BYTES: usize = 64 * 1024;
/// 入口とソースの数の上限。
pub const MAX_ENTRIES: usize = 64;
/// 通した道具の数の上限。
pub const MAX_COMPILE_STEPS: usize = 4;
/// 道具 1 つの指定の数の上限。
pub const MAX_OPTIONS: usize = 64;
/// 入口の名前の長さの上限（バイト）。
pub const MAX_NAME_BYTES: usize = 1024;

const INVALID: ToolError = ToolError::Recipe("the recipe is invalid");

/// `sm_XX` の指定。番号は `nvdisasm` の出力の `SM` と照らす。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    text: String,
    major: u32,
    minor: u32,
}

impl Target {
    /// `sm_121` のような綴りを読む。数の部分は 10〜999 で、末尾に `a` か `f` を 1 字まで許す。
    pub fn parse(text: &str) -> Option<Self> {
        let rest = text.strip_prefix("sm_")?;
        let digits = rest.strip_suffix(['a', 'f']).unwrap_or(rest);
        if !(2..=3).contains(&digits.len())
            || !digits.bytes().all(|c| c.is_ascii_digit())
            || digits.starts_with('0')
        {
            return None;
        }
        let number: u32 = digits.parse().ok()?;
        Some(Self {
            text: text.to_owned(),
            major: number / 10,
            minor: number % 10,
        })
    }

    /// 指定の綴り。
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// `(major, minor)`。数を 10 で割った商と余り。
    pub fn version(&self) -> (u32, u32) {
        (self.major, self.minor)
    }
}

/// cubin を作るのに通した道具。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompilerTool {
    /// `nvcc`。
    Nvcc,
    /// `nvrtc`。
    Nvrtc,
    /// `ptxas`。
    Ptxas,
}

impl CompilerTool {
    /// ファイルに書く綴り。
    pub fn name(self) -> &'static str {
        match self {
            Self::Nvcc => "nvcc",
            Self::Nvrtc => "nvrtc",
            Self::Ptxas => "ptxas",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        [Self::Nvcc, Self::Nvrtc, Self::Ptxas]
            .into_iter()
            .find(|tool| tool.name() == text)
    }
}

/// `compile_steps` の要素 1 つ。書かれた値がそのまま記録に入る。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileStep {
    /// 道具。
    pub tool: CompilerTool,
    /// 道具の版。
    pub version: SemVer,
    /// 渡した指定（`/`・空白・引用符を含まない）。
    pub options: Vec<OptionToken>,
}

/// 読んだ作り方。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipe {
    /// 対象の `sm_XX`。
    pub target: Target,
    /// 使う `nvdisasm` の版。
    pub nvdisasm_version: SemVer,
    /// cubin がコンパイラの注記を持ち、それを読むか。
    pub annotations: bool,
    /// 入口の関数の名前。
    pub entries: BTreeSet<String>,
    /// ソースとヘッダーの名前。
    pub sources: BTreeSet<Name>,
    /// 通した道具。順はそのまま。
    pub compile_steps: Vec<CompileStep>,
}

/// 入口に書ける識別子か。先頭は英字のほか `_`・`$`・`%` も許すが、その記号だけの名前は断る。
/// 2 文字目からは `%` を使えない。
pub fn is_entry_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    let Some((&first, rest)) = bytes.split_first() else {
        return false;
    };
    bytes.len() <= MAX_NAME_BYTES
        && (first.is_ascii_alphabetic()
            || (matches!(first, b'_' | b'$' | b'%') && !rest.is_empty()))
        && rest
            .iter()
            .all(|&c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$'))
}

/// object の欄が `keys` の全部でちょうどであることを確かめ、`keys` の順の値を返す。
pub(crate) fn fields<'a, const N: usize>(
    value: &'a Value,
    keys: [&str; N],
) -> Option<[&'a Value; N]> {
    let Value::Object(members) = value else {
        return None;
    };
    if members.len() != N {
        return None;
    }
    let mut found = [value; N];
    for (slot, key) in found.iter_mut().zip(keys) {
        *slot = value.get(key)?;
    }
    Some(found)
}

/// 通した道具の並び（1〜[`MAX_COMPILE_STEPS`] 個）。
pub(crate) fn compile_steps(value: &Value) -> Option<Vec<CompileStep>> {
    let items = value.as_array()?;
    if !(1..=MAX_COMPILE_STEPS).contains(&items.len()) {
        return None;
    }
    items.iter().map(compile_step).collect()
}

fn compile_step(value: &Value) -> Option<CompileStep> {
    let [tool, version, options] = fields(value, ["tool", "version", "options"])?;
    let options = options.as_array()?;
    if options.len() > MAX_OPTIONS {
        return None;
    }
    Some(CompileStep {
        tool: CompilerTool::parse(tool.as_str()?)?,
        version: SemVer::parse(version.as_str()?).ok()?,
        options: options
            .iter()
            .map(|option| OptionToken::parse(option.as_str()?).ok())
            .collect::<Option<_>>()?,
    })
}

/// 文字列の配列（1〜[`MAX_ENTRIES`] 個・重複なし）を、`parse` の型の集合にする。
fn unique<T: Ord>(value: &Value, parse: impl Fn(&str) -> Option<T>) -> Option<BTreeSet<T>> {
    let items = value.as_array()?;
    if !(1..=MAX_ENTRIES).contains(&items.len()) {
        return None;
    }
    let mut set = BTreeSet::new();
    for item in items {
        if !set.insert(parse(item.as_str()?)?) {
            return None;
        }
    }
    Some(set)
}

fn recipe(root: &Value) -> Option<Recipe> {
    let [target, version, annotations, entries, sources, steps] = fields(
        root,
        [
            "target",
            "nvdisasm_version",
            "annotations",
            "entries",
            "sources",
            "compile_steps",
        ],
    )?;
    let Value::Bool(annotations) = *annotations else {
        return None;
    };
    Some(Recipe {
        target: Target::parse(target.as_str()?)?,
        nvdisasm_version: SemVer::parse(version.as_str()?).ok()?,
        annotations,
        entries: unique(entries, |name| is_entry_name(name).then(|| name.to_owned()))?,
        sources: unique(sources, |name| Name::parse(name).ok())?,
        compile_steps: compile_steps(steps)?,
    })
}

/// 作り方のファイルの中身を読む。大きさの上限は呼び手が読むときに守り、ここでも確かめる。
pub fn parse(bytes: &[u8]) -> Result<Recipe, ToolError> {
    if bytes.len() > MAX_RECIPE_BYTES {
        return Err(INVALID);
    }
    let root = jsonread::parse(bytes).map_err(|_| INVALID)?;
    recipe(&root).ok_or(INVALID)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_digit_is_the_minor_number() {
        assert_eq!(Target::parse("sm_90").map(|t| t.version()), Some((9, 0)));
        assert_eq!(Target::parse("sm_121f").map(|t| t.version()), Some((12, 1)));
    }

    #[test]
    fn an_entry_name_of_a_single_symbol_is_refused() {
        for name in ["_", "$", "%", "", "1a", "a.b", "a%"] {
            assert!(!is_entry_name(name), "{name}");
        }
        for name in ["a", "_a", "$a", "%a", "a_$1"] {
            assert!(is_entry_name(name), "{name}");
        }
        assert!(is_entry_name(&"a".repeat(MAX_NAME_BYTES)));
        assert!(!is_entry_name(&"a".repeat(MAX_NAME_BYTES + 1)));
    }
}
