//! Rust のソースのバイト列から、`const`・`static` で宣言した `&str` の raw 文字列リテラルを取り出す純粋な関数（TASK-527 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。`extract_raw_str_literals` は名前と中身（区切りの内側のバイト）を出現の順に返す。
//! raw 文字列でない・型が `&str` でない・終わりの区切りと `;` が揃わない宣言は返さない。
//! コメント・普通の文字列・文字リテラルの中は走査しない。取り出しの入力は引数のバイト列だけで、panic しない。
//!
//! 外から渡す一覧（1 行 4 欄: 相対パス・名前・sha256・入口名）の検査、読み取り元のファイルから取り出した
//! 中身の sha256 との照らし、名前の規則による群の分けも置く。環境変数の値は `Option<&OsStr>` で受け、
//! 失敗は固定の文言と行の番号だけで、パス・名前・値を含めない。期待の値はこのファイルに持たない。
//!
//! 主の群を NVRTC で PTX にして `Ptx` のパイプラインを作る device の要る試験（`#[ignore]` 付き）と、
//! その結果を 1 件 1 行の固定の語で出す部品・群ごとの件数の行も置く（TASK-527 のポインタ）。
//! 別の群は `CudaCWithOptions` の口で作る device の要る試験（`#[ignore]` 付き）で流す。
//! 1 回目は探索先なしで、外れたときだけ探索先を 1 つ足して 1 回だけ作り直し、結果は固定の語の行で出す。
//!
//! 組み立てに依るカーネルは実施しない。一覧に現れる読み取り元のファイルごとの印（`format!`・`concat!`・`render_` で始まる識別子の呼び出し）の
//! 出現数と、別の群の名前の出現数（定義の 1 回を除く）を数え、固定の行で出す（TASK-527 のポインタ）。
//!
//! 4 本の入口名でリテラルを引き、PTX のパイプラインで GEMM→加算→Relu を投入して CPU の参照と比べる
//! device の要る試験（`#[ignore]` 付き）と、その起動の形を作る純粋な部品も置く（TASK-527 のポインタ）。

use std::ffi::OsStr;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

/// 取り出した 1 つの宣言。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RawStrLiteral<'a> {
    /// 宣言の名前（ASCII の識別子）。
    name: &'a str,
    /// raw 文字列の中身（区切りの内側のバイトのまま）。
    content: &'a [u8],
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// `i` から始まる識別子の語の終わり（語の次の位置）を返す。`i` が識別子の先頭でなければ `i`。
fn word_end(s: &[u8], i: usize) -> usize {
    if !s.get(i).copied().is_some_and(is_ident_start) {
        return i;
    }
    let mut e = i + 1;
    while s.get(e).copied().is_some_and(is_ident_char) {
        e += 1;
    }
    e
}

/// `i` から ASCII の空白を読み飛ばした位置を返す。
fn skip_ws(s: &[u8], mut i: usize) -> usize {
    while s.get(i).is_some_and(u8::is_ascii_whitespace) {
        i += 1;
    }
    i
}

/// `i` から ASCII の空白と、行コメント・ブロックコメントを読み飛ばした位置を返す。
fn skip_ws_and_comments(s: &[u8], mut i: usize) -> usize {
    loop {
        i = skip_ws(s, i);
        if s.get(i) == Some(&b'/') && s.get(i + 1) == Some(&b'/') {
            while i < s.len() && s[i] != b'\n' {
                i += 1;
            }
        } else if s.get(i) == Some(&b'/') && s.get(i + 1) == Some(&b'*') {
            i = skip_block_comment(s, i);
        } else {
            return i;
        }
    }
}

/// `i` が `#` の `n` 個と `"` で始まるとき、`#` の数 `n` と中身の先頭の位置を返す。
fn raw_open(s: &[u8], i: usize) -> Option<(usize, usize)> {
    let mut p = i;
    while s.get(p) == Some(&b'#') {
        p += 1;
    }
    if s.get(p) == Some(&b'"') {
        Some((p - i, p + 1))
    } else {
        None
    }
}

/// 中身の先頭 `start` から、最初に現れる「`"` と続く `#` が `n` 個」の `"` の位置を返す。
fn raw_close(s: &[u8], start: usize, n: usize) -> Option<usize> {
    let mut q = start;
    while q < s.len() {
        if s[q] == b'"' {
            let hashes = s.get(q + 1..q + 1 + n)?;
            if hashes.iter().all(|&b| b == b'#') {
                return Some(q);
            }
        }
        q += 1;
    }
    None
}

/// 普通の文字列の開きの `"` の位置 `i` から、閉じの次の位置を返す。閉じが無ければ入力の終わり。
fn skip_string(s: &[u8], i: usize) -> usize {
    let mut p = i + 1;
    while let Some(&b) = s.get(p) {
        match b {
            b'\\' => p += 2,
            b'"' => return p + 1,
            _ => p += 1,
        }
    }
    s.len()
}

/// ブロックコメントの開き `/*` の位置 `i` から、閉じの次の位置を返す（入れ子を数える）。
fn skip_block_comment(s: &[u8], i: usize) -> usize {
    let mut depth = 1usize;
    let mut p = i + 2;
    while p < s.len() {
        if s[p] == b'/' && s.get(p + 1) == Some(&b'*') {
            depth += 1;
            p += 2;
        } else if s[p] == b'*' && s.get(p + 1) == Some(&b'/') {
            depth -= 1;
            p += 2;
            if depth == 0 {
                return p;
            }
        } else {
            p += 1;
        }
    }
    s.len()
}

/// UTF-8 の先頭バイトから 1 文字のバイト数を返す。
fn utf8_len(b: u8) -> usize {
    match b {
        0xF0..=0xFF => 4,
        0xE0..=0xEF => 3,
        0xC0..=0xDF => 2,
        _ => 1,
    }
}

/// `'` の位置 `i` から、文字リテラルなら閉じの次の位置を返す。ライフタイムなら `i + 1`。
fn skip_quote(s: &[u8], i: usize) -> usize {
    match s.get(i + 1) {
        Some(&b'\\') => {
            let mut p = i + 3;
            while let Some(&b) = s.get(p) {
                p += 1;
                if b == b'\'' {
                    return p;
                }
            }
            s.len()
        }
        Some(&b) if b != b'\'' => {
            let close = i + 1 + utf8_len(b);
            if s.get(close) == Some(&b'\'') {
                close + 1
            } else {
                i + 1
            }
        }
        _ => i + 1,
    }
}

/// キーワード（`const`・`static`）の直後 `kw_end` から宣言 1 つを解析する。
/// 当たれば取り出した値と `;` の次の位置を返す。
fn parse_decl(s: &[u8], kw_end: usize) -> Option<(RawStrLiteral<'_>, usize)> {
    let name_start = skip_ws(s, kw_end);
    if name_start == kw_end {
        return None;
    }
    let name_end = word_end(s, name_start);
    let name_bytes = s.get(name_start..name_end).filter(|n| !n.is_empty())?;
    if name_bytes == b"_" {
        return None;
    }
    let name = std::str::from_utf8(name_bytes).ok()?;

    let mut p = skip_ws(s, name_end);
    if s.get(p) != Some(&b':') {
        return None;
    }
    p = skip_ws(s, p + 1);
    if s.get(p) != Some(&b'&') {
        return None;
    }
    p = skip_ws(s, p + 1);
    let ty_end = word_end(s, p);
    if s.get(p..ty_end) != Some(b"str".as_slice()) {
        return None;
    }
    p = skip_ws(s, ty_end);
    if s.get(p) != Some(&b'=') {
        return None;
    }
    p = skip_ws(s, p + 1);
    if s.get(p) != Some(&b'r') {
        return None;
    }
    let (n, content_start) = raw_open(s, p + 1)?;
    let q = raw_close(s, content_start, n)?;
    let after = skip_ws(s, q + 1 + n);
    if s.get(after) != Some(&b';') {
        return None;
    }
    let content = s.get(content_start..q)?;
    Some((RawStrLiteral { name, content }, after + 1))
}

/// ソースのバイト列から、条件に当たる宣言を出現の順に返す。panic しない。
fn extract_raw_str_literals(source: &[u8]) -> Vec<RawStrLiteral<'_>> {
    let s = source;
    let mut found = Vec::new();
    let mut i = 0usize;
    while i < s.len() {
        let b = s[i];
        if b == b'/' && s.get(i + 1) == Some(&b'/') {
            while i < s.len() && s[i] != b'\n' {
                i += 1;
            }
        } else if b == b'/' && s.get(i + 1) == Some(&b'*') {
            i = skip_block_comment(s, i);
        } else if b == b'"' {
            i = skip_string(s, i);
        } else if b == b'\'' {
            i = skip_quote(s, i);
        } else if is_ident_start(b) {
            let e = word_end(s, i);
            let word = &s[i..e];
            if matches!(word, b"r" | b"br" | b"cr")
                && let Some((n, content_start)) = raw_open(s, e)
            {
                i = match raw_close(s, content_start, n) {
                    Some(q) => q + 1 + n,
                    None => s.len(),
                };
            } else if word == b"const" || word == b"static" {
                match parse_decl(s, e) {
                    Some((lit, next)) => {
                        found.push(lit);
                        i = next;
                    }
                    None => i = e,
                }
            } else {
                i = e;
            }
        } else {
            i += 1;
        }
    }
    found
}

/// 外から受ける一覧のファイルの絶対パスを入れる環境変数の名前。
const LIST_ENV: &str = "FANDHE_SILICON_LITERAL_LIST";
/// 外から受ける読み取り元のディレクトリの絶対パスを入れる環境変数の名前。
const DIR_ENV: &str = "FANDHE_SILICON_LITERAL_DIR";

/// 一覧のファイルの大きさの上限（バイト）。
const LIST_MAX_BYTES: usize = 64 * 1024;
/// 一覧の行の数の上限。
const LIST_MAX_LINES: usize = 1024;
/// 読み取り元の 1 ファイルの大きさの上限（バイト）。
const SOURCE_MAX_BYTES: usize = 1024 * 1024;
const PATH_MAX_BYTES: usize = 256;
const NAME_MAX_BYTES: usize = 128;
const ENTRY_MAX_BYTES: usize = 64;

/// 環境変数の値の検査の失敗。値そのものは持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EnvValueError {
    Missing,
    Empty,
    NotAbsolute,
}

/// 2 つの環境変数のどちらで失敗したか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InputError {
    List(EnvValueError),
    Dir(EnvValueError),
}

/// 検査を通した外からの入力。
#[derive(Debug, Clone, PartialEq, Eq)]
struct LiteralInputs {
    list: PathBuf,
    dir: PathBuf,
}

/// 環境変数の値を絶対パスとして検査する。ファイルシステムには触れない。
fn abs_path_from_value(value: Option<&OsStr>) -> Result<PathBuf, EnvValueError> {
    let v = value.ok_or(EnvValueError::Missing)?;
    if v.is_empty() {
        return Err(EnvValueError::Empty);
    }
    let p = PathBuf::from(v);
    if p.is_absolute() {
        Ok(p)
    } else {
        Err(EnvValueError::NotAbsolute)
    }
}

/// 一覧のファイルと読み取り元のディレクトリの 2 つの値を検査する。
fn literal_inputs_from_values(
    list: Option<&OsStr>,
    dir: Option<&OsStr>,
) -> Result<LiteralInputs, InputError> {
    let list = abs_path_from_value(list).map_err(InputError::List)?;
    let dir = abs_path_from_value(dir).map_err(InputError::Dir)?;
    Ok(LiteralInputs { list, dir })
}

/// 一覧の 1 行。
#[derive(Debug, Clone, PartialEq, Eq)]
struct ListEntry {
    /// 1 から数えた行の番号。
    line: usize,
    path: String,
    name: String,
    sha256: [u8; 32],
    /// 入口名。`-` のときは `None`。
    entry: Option<String>,
}

/// 一覧の失敗。行の番号のほかに値を持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListError {
    Unreadable,
    NotRegular,
    TooLarge,
    Empty,
    TooManyLines { line: usize },
    NotUtf8 { line: usize },
    FieldCount { line: usize },
    BadPath { line: usize },
    BadName { line: usize },
    BadHash { line: usize },
    BadEntry { line: usize },
    Duplicate { line: usize },
}

impl std::fmt::Display for ListError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            Self::Unreadable => write!(f, "literal list unreadable"),
            Self::NotRegular => write!(f, "literal list is not a regular file"),
            Self::TooLarge => write!(f, "literal list too large"),
            Self::Empty => write!(f, "literal list has no entries"),
            Self::TooManyLines { line } => write!(f, "literal list line {line}: too many lines"),
            Self::NotUtf8 { line } => write!(f, "literal list line {line}: not utf-8"),
            Self::FieldCount { line } => write!(f, "literal list line {line}: wrong field count"),
            Self::BadPath { line } => write!(f, "literal list line {line}: bad path"),
            Self::BadName { line } => write!(f, "literal list line {line}: bad name"),
            Self::BadHash { line } => write!(f, "literal list line {line}: bad digest"),
            Self::BadEntry { line } => write!(f, "literal list line {line}: bad entry"),
            Self::Duplicate { line } => write!(f, "literal list line {line}: duplicate entry"),
        }
    }
}

/// 識別子の形（ASCII。`_` 単独は不可）かつ `max` バイト以下か。
fn is_identifier(s: &str, max: usize) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= max
        && b != b"_"
        && is_ident_start(b[0])
        && b.iter().copied().all(is_ident_char)
}

/// 相対パスの形（`/` 区切り・空・`.`・`..` の成分なし・制御文字と空白なし）か。
fn is_relative_path(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= PATH_MAX_BYTES
        && !s.chars().any(|c| c.is_control() || c.is_whitespace())
        && s.split('/').all(is_normal_component)
}

/// 成分がバックスラッシュ・ドライブ接頭辞・`..` などを含まず、単一の通常の成分か。
fn is_normal_component(c: &str) -> bool {
    !c.contains(['\\', ':'])
        && matches!(
            Path::new(c).components().collect::<Vec<_>>().as_slice(),
            [Component::Normal(_)]
        )
}

/// 小文字の 16 進ちょうど 64 桁を 32 バイトへ変換する。
fn decode_sha256(s: &str) -> Option<[u8; 32]> {
    let b = s.as_bytes();
    if b.len() != 64 {
        return None;
    }
    let nibble = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let mut out = [0u8; 32];
    let (pairs, _) = b.as_chunks::<2>();
    for (o, pair) in out.iter_mut().zip(pairs) {
        *o = (nibble(pair[0])? << 4) | nibble(pair[1])?;
    }
    Some(out)
}

/// 一覧のバイト列を 1 行 4 欄（相対パス・名前・sha256・入口名）として解析する。
fn parse_literal_list(bytes: &[u8]) -> Result<Vec<ListEntry>, ListError> {
    if bytes.len() > LIST_MAX_BYTES {
        return Err(ListError::TooLarge);
    }
    let body = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    if body.is_empty() {
        return Err(ListError::Empty);
    }
    let lines: Vec<&[u8]> = body.split(|&b| b == b'\n').collect();
    if lines.len() > LIST_MAX_LINES {
        return Err(ListError::TooManyLines {
            line: LIST_MAX_LINES + 1,
        });
    }
    let mut seen = std::collections::HashSet::new();
    let mut entries = Vec::with_capacity(lines.len());
    for (i, raw) in lines.into_iter().enumerate() {
        let line = i + 1;
        let text = std::str::from_utf8(raw).map_err(|_| ListError::NotUtf8 { line })?;
        let fields: Vec<&str> = text.split(' ').collect();
        let [path, name, digest, entry] = fields[..] else {
            return Err(ListError::FieldCount { line });
        };
        if !is_relative_path(path) {
            return Err(ListError::BadPath { line });
        }
        if !is_identifier(name, NAME_MAX_BYTES) {
            return Err(ListError::BadName { line });
        }
        let sha256 = decode_sha256(digest).ok_or(ListError::BadHash { line })?;
        let entry = if entry == "-" {
            None
        } else if is_identifier(entry, ENTRY_MAX_BYTES) {
            Some(entry.to_owned())
        } else {
            return Err(ListError::BadEntry { line });
        };
        if !seen.insert((path, name)) {
            return Err(ListError::Duplicate { line });
        }
        entries.push(ListEntry {
            line,
            path: path.to_owned(),
            name: name.to_owned(),
            sha256,
            entry,
        });
    }
    Ok(entries)
}

/// 上限 `max` までファイルを読む。超えたら `None`。
fn read_limited(file: std::fs::File, max: usize) -> std::io::Result<Option<Vec<u8>>> {
    let mut buf = Vec::new();
    file.take(max as u64 + 1).read_to_end(&mut buf)?;
    Ok((buf.len() <= max).then_some(buf))
}

/// 一覧のファイル（シンボリックリンクでない通常のファイル）を読んで解析する。
fn read_literal_list(path: &Path) -> Result<Vec<ListEntry>, ListError> {
    let md = std::fs::symlink_metadata(path).map_err(|_| ListError::Unreadable)?;
    if !md.is_file() {
        return Err(ListError::NotRegular);
    }
    let file = std::fs::File::open(path).map_err(|_| ListError::Unreadable)?;
    let bytes = read_limited(file, LIST_MAX_BYTES)
        .map_err(|_| ListError::Unreadable)?
        .ok_or(ListError::TooLarge)?;
    parse_literal_list(&bytes)
}

/// 読み取り元のファイルの読み込みの失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceError {
    Unreadable,
    UnsafePath,
    NotRegular,
    TooLarge,
}

/// `dir` の下の相対パス `rel` のファイルを読む。成分ごとにシンボリックリンクを拒む。
fn read_source_file(dir: &Path, rel: &str) -> Result<Vec<u8>, SourceError> {
    let comps: Vec<&str> = rel.split('/').collect();
    if !comps.iter().all(|c| is_normal_component(c)) {
        return Err(SourceError::UnsafePath);
    }
    let mut cur = dir.to_path_buf();
    for (i, comp) in comps.iter().enumerate() {
        cur.push(comp);
        let md = std::fs::symlink_metadata(&cur).map_err(|_| SourceError::Unreadable)?;
        if md.file_type().is_symlink() {
            return Err(SourceError::UnsafePath);
        }
        let last = i + 1 == comps.len();
        if (last && !md.is_file()) || (!last && !md.is_dir()) {
            return Err(SourceError::NotRegular);
        }
    }
    let file = std::fs::File::open(&cur).map_err(|_| SourceError::Unreadable)?;
    read_limited(file, SOURCE_MAX_BYTES)
        .map_err(|_| SourceError::Unreadable)?
        .ok_or(SourceError::TooLarge)
}

/// 照らしの失敗。行の番号のほかに値を持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MatchError {
    Source { line: usize, error: SourceError },
    DuplicateExtracted { line: usize },
    Missing { line: usize },
    Unlisted { line: usize },
    HashMismatch { line: usize },
}

impl std::fmt::Display for MatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            Self::Source { line, error } => {
                write!(f, "literal list line {line}: source file {error:?}")
            }
            Self::DuplicateExtracted { line } => {
                write!(f, "literal list line {line}: duplicate extracted name")
            }
            Self::Missing { line } => write!(f, "literal list line {line}: not extracted"),
            Self::Unlisted { line } => {
                write!(f, "literal list line {line}: extracted but not listed")
            }
            Self::HashMismatch { line } => write!(f, "literal list line {line}: digest mismatch"),
        }
    }
}

/// 名前の規則による群。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LiteralGroup {
    /// 入口名を持つ主の群。
    Main,
    /// `_BODY`・`_PREFIX` で終わる名前と `TP_SK_FIXUP_KERNEL`。
    Other,
    /// 入口名が `-` で、sha256 の照らすだけの群。
    HashOnly,
}

/// 名前の規則を先に当て、残りを入口名の有無で分ける。
fn literal_group(name: &str, entry: Option<&str>) -> LiteralGroup {
    if name.ends_with("_BODY") || name.ends_with("_PREFIX") || name == "TP_SK_FIXUP_KERNEL" {
        LiteralGroup::Other
    } else if entry.is_some() {
        LiteralGroup::Main
    } else {
        LiteralGroup::HashOnly
    }
}

/// 照らしを通った 1 件。
#[derive(Debug, Clone, PartialEq, Eq)]
struct MatchedLiteral {
    line: usize,
    path: String,
    name: String,
    entry: Option<String>,
    content: Vec<u8>,
    group: LiteralGroup,
}

/// 一覧の全行を読み取り元から取り出した結果と照らす。1 件でも食い違えば失敗。
/// 成功のときは一覧の行の順に返す。
fn verify_literals(dir: &Path, entries: &[ListEntry]) -> Result<Vec<MatchedLiteral>, MatchError> {
    use std::collections::HashMap;
    type Extracted = HashMap<String, ([u8; 32], Vec<u8>)>;
    let mut per_file: HashMap<&str, Extracted> = HashMap::new();
    for first in entries {
        let path = first.path.as_str();
        if per_file.contains_key(path) {
            continue;
        }
        let line = first.line;
        let source =
            read_source_file(dir, path).map_err(|error| MatchError::Source { line, error })?;
        let mut found = Extracted::new();
        for lit in extract_raw_str_literals(&source) {
            let sha = fandhe_silicon_core::hash::sha256_bytes(lit.content);
            if found
                .insert(lit.name.to_owned(), (sha, lit.content.to_vec()))
                .is_some()
            {
                return Err(MatchError::DuplicateExtracted { line });
            }
        }
        if found
            .keys()
            .any(|n| !entries.iter().any(|e| e.path == path && e.name == *n))
        {
            return Err(MatchError::Unlisted { line });
        }
        per_file.insert(path, found);
    }
    let mut matched = Vec::with_capacity(entries.len());
    for e in entries {
        let line = e.line;
        let (sha, content) = per_file
            .get(e.path.as_str())
            .and_then(|m| m.get(&e.name))
            .ok_or(MatchError::Missing { line })?;
        if *sha != e.sha256 {
            return Err(MatchError::HashMismatch { line });
        }
        matched.push(MatchedLiteral {
            line,
            path: e.path.clone(),
            name: e.name.clone(),
            entry: e.entry.clone(),
            content: content.clone(),
            group: literal_group(&e.name, e.entry.as_deref()),
        });
    }
    Ok(matched)
}

/// NVRTC の呼び出しの結果の種類。ログ・オプションは運ばない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CompileOutcome {
    Ok,
    CompileError,
    NotUtf8,
    NulByte,
    Other,
}

impl CompileOutcome {
    const ALL: [Self; 5] = [
        Self::Ok,
        Self::CompileError,
        Self::NotUtf8,
        Self::NulByte,
        Self::Other,
    ];

    fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::CompileError => "compile-error",
            Self::NotUtf8 => "not-utf8",
            Self::NulByte => "nul-byte",
            Self::Other => "other",
        }
    }
}

/// 再試行の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RetryOutcome {
    /// 1 回目が通ったので再試行しなかった。
    None,
    /// 探索先が無く再試行できなかった。
    Unavailable,
    /// 再試行した結果。
    Ran(CompileOutcome),
}

impl RetryOutcome {
    fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Unavailable => "unavailable",
            Self::Ran(outcome) => outcome.as_str(),
        }
    }
}

/// パイプラインの作成の結果の種類。理由の文は見ない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PipelineOutcome {
    Ok,
    /// PTX が得られず作成を試みなかった。
    NotAttempted,
    RejectedModule,
    RejectedFunction,
    RejectedCudaC,
    RejectedOther,
    Unsupported,
    InvalidArgument,
    BackendFailure,
    DeviceLost,
    DeviceUnavailable,
    Other,
}

impl PipelineOutcome {
    const ALL: [Self; 12] = [
        Self::Ok,
        Self::NotAttempted,
        Self::RejectedModule,
        Self::RejectedFunction,
        Self::RejectedCudaC,
        Self::RejectedOther,
        Self::Unsupported,
        Self::InvalidArgument,
        Self::BackendFailure,
        Self::DeviceLost,
        Self::DeviceUnavailable,
        Self::Other,
    ];

    fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::NotAttempted => "not-attempted",
            Self::RejectedModule => "artifact-rejected:module",
            Self::RejectedFunction => "artifact-rejected:function",
            Self::RejectedCudaC => "artifact-rejected:cuda-c",
            Self::RejectedOther => "artifact-rejected:other",
            Self::Unsupported => "unsupported",
            Self::InvalidArgument => "invalid-argument",
            Self::BackendFailure => "backend-failure",
            Self::DeviceLost => "device-lost",
            Self::DeviceUnavailable => "device-unavailable",
            Self::Other => "other",
        }
    }
}

/// 契約のエラーを固定の種類に写す。理由の文・詳細は見ない。
fn pipeline_outcome(error: &fandhe_silicon_core::error::ContractError) -> PipelineOutcome {
    use fandhe_silicon_core::error::ContractError;
    match error {
        ContractError::ArtifactRejected { kind, .. } => match *kind {
            "module" => PipelineOutcome::RejectedModule,
            "function" => PipelineOutcome::RejectedFunction,
            "cuda-c" => PipelineOutcome::RejectedCudaC,
            _ => PipelineOutcome::RejectedOther,
        },
        ContractError::Unsupported { .. } => PipelineOutcome::Unsupported,
        ContractError::InvalidArgument(_) => PipelineOutcome::InvalidArgument,
        ContractError::BackendFailure { .. } => PipelineOutcome::BackendFailure,
        ContractError::DeviceLost { .. } => PipelineOutcome::DeviceLost,
        ContractError::DeviceUnavailable(_) => PipelineOutcome::DeviceUnavailable,
        _ => PipelineOutcome::Other,
    }
}

/// 出力の行に出る群（NVRTC にかける 2 つの群）。入口名の無い群は行を出さない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineGroup {
    Main,
    Other,
}

impl LineGroup {
    fn as_str(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Other => "other",
        }
    }
}

/// 群から出力の行の群へ写す。照らすだけの群は `None`。
fn line_group(group: LiteralGroup) -> Option<LineGroup> {
    match group {
        LiteralGroup::Main => Some(LineGroup::Main),
        LiteralGroup::Other => Some(LineGroup::Other),
        LiteralGroup::HashOnly => None,
    }
}

/// 1 リテラルの結果の行。名前・パス・ソース・ログの欄を持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LiteralLine {
    /// 一覧の行の順での 1 始まりの位置（群をまたいで共通）。
    serial: usize,
    group: LineGroup,
    first: CompileOutcome,
    retry: RetryOutcome,
    pipeline: PipelineOutcome,
}

impl LiteralLine {
    /// 欄どうしが矛盾しない。再試行は 1 回目が外れたときだけで、PTX が得られたときだけパイプラインを試みる。
    fn is_consistent(&self) -> bool {
        if self.group != LineGroup::Main {
            return false;
        }
        let retry_ok = match (self.first, self.retry) {
            (CompileOutcome::Ok, RetryOutcome::None) => true,
            (CompileOutcome::Ok, _) => false,
            (_, RetryOutcome::None) => false,
            _ => true,
        };
        let has_ptx =
            self.first == CompileOutcome::Ok || self.retry == RetryOutcome::Ran(CompileOutcome::Ok);
        retry_ok && has_ptx == (self.pipeline != PipelineOutcome::NotAttempted)
    }
}

/// 結果の行の書式: `literal <番号> group=<群> first=<種類> retry=<種類> pipeline=<種類>`。
fn format_literal_line(line: &LiteralLine) -> String {
    format!(
        "literal {} group={} first={} retry={} pipeline={}",
        line.serial,
        line.group.as_str(),
        line.first.as_str(),
        line.retry.as_str(),
        line.pipeline.as_str()
    )
}

/// 欄の頭 `key=` を外して値を返す。
fn field<'a>(token: Option<&'a str>, key: &str) -> Option<&'a str> {
    token?.strip_prefix(key)?.strip_prefix('=')
}

/// 先頭の 0 や符号のない 10 進の数だけを受ける。
fn parse_count(s: &str) -> Option<usize> {
    let n: usize = s.parse().ok()?;
    (n.to_string() == s).then_some(n)
}

/// `format_literal_line` の逆。書式・語彙・欄の矛盾のどれかが外れたら `None`。
fn parse_literal_line(text: &str) -> Option<LiteralLine> {
    let mut tokens = text.split(' ');
    if tokens.next()? != "literal" {
        return None;
    }
    let serial = parse_count(tokens.next()?).filter(|n| *n >= 1)?;
    let group = match field(tokens.next(), "group")? {
        "main" => LineGroup::Main,
        "other" => LineGroup::Other,
        _ => return None,
    };
    let first_word = field(tokens.next(), "first")?;
    let first = CompileOutcome::ALL
        .into_iter()
        .find(|o| o.as_str() == first_word)?;
    let retry_word = field(tokens.next(), "retry")?;
    let retry = match retry_word {
        "none" => RetryOutcome::None,
        "unavailable" => RetryOutcome::Unavailable,
        word => RetryOutcome::Ran(
            CompileOutcome::ALL
                .into_iter()
                .find(|o| o.as_str() == word)?,
        ),
    };
    let pipeline_word = field(tokens.next(), "pipeline")?;
    let pipeline = PipelineOutcome::ALL
        .into_iter()
        .find(|o| o.as_str() == pipeline_word)?;
    if tokens.next().is_some() {
        return None;
    }
    let line = LiteralLine {
        serial,
        group,
        first,
        retry,
        pipeline,
    };
    line.is_consistent().then_some(line)
}

/// 別の群の再試行の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OtherRetry {
    None,
    Unavailable,
    Ran(PipelineOutcome),
}

impl OtherRetry {
    fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Unavailable => "unavailable",
            Self::Ran(o) => o.as_str(),
        }
    }
}

/// 別の群の 1 リテラルの結果の行。名前・パス・ソース・ログの欄を持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OtherLine {
    serial: usize,
    first: PipelineOutcome,
    retry: OtherRetry,
    pipeline: PipelineOutcome,
}

impl OtherLine {
    /// 欄どうしが矛盾しない。再試行は 1 回目が作成の失敗のときだけで、最終の結果は再試行の結果（無ければ 1 回目）。
    fn is_consistent(&self) -> bool {
        match self.first {
            PipelineOutcome::NotAttempted => {
                self.retry == OtherRetry::None && self.pipeline == PipelineOutcome::NotAttempted
            }
            PipelineOutcome::Ok => {
                self.retry == OtherRetry::None && self.pipeline == PipelineOutcome::Ok
            }
            first => match self.retry {
                OtherRetry::None => false,
                OtherRetry::Unavailable => self.pipeline == first,
                OtherRetry::Ran(x) => x != PipelineOutcome::NotAttempted && self.pipeline == x,
            },
        }
    }
}

/// 別の群の行の書式: `literal <番号> group=other first=<種類> retry=<種類> pipeline=<種類>`。
fn format_other_line(line: &OtherLine) -> String {
    format!(
        "literal {} group=other first={} retry={} pipeline={}",
        line.serial,
        line.first.as_str(),
        line.retry.as_str(),
        line.pipeline.as_str()
    )
}

fn outcome_from_word(word: &str) -> Option<PipelineOutcome> {
    PipelineOutcome::ALL
        .into_iter()
        .find(|o| o.as_str() == word)
}

/// `format_other_line` の逆。書式・語彙・欄の矛盾のどれかが外れたら `None`。
fn parse_other_line(text: &str) -> Option<OtherLine> {
    let mut tokens = text.split(' ');
    if tokens.next()? != "literal" {
        return None;
    }
    let serial = parse_count(tokens.next()?).filter(|n| *n >= 1)?;
    if field(tokens.next(), "group")? != "other" {
        return None;
    }
    let first = outcome_from_word(field(tokens.next(), "first")?)?;
    let retry = match field(tokens.next(), "retry")? {
        "none" => OtherRetry::None,
        "unavailable" => OtherRetry::Unavailable,
        word => OtherRetry::Ran(outcome_from_word(word)?),
    };
    let pipeline = outcome_from_word(field(tokens.next(), "pipeline")?)?;
    if tokens.next().is_some() {
        return None;
    }
    let line = OtherLine {
        serial,
        first,
        retry,
        pipeline,
    };
    line.is_consistent().then_some(line)
}

/// 出力の 1 行を群で振り分けて読んだ結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutputLine {
    Main(LiteralLine),
    Other(OtherLine),
}

fn parse_output_line(text: &str) -> Option<OutputLine> {
    parse_literal_line(text)
        .map(OutputLine::Main)
        .or_else(|| parse_other_line(text).map(OutputLine::Other))
}

/// 別の群の 1 件を作る。入口名が無い・UTF-8 でない件は `create` を呼ばない。
/// 1 回目は探索先なしで、外れて `dir` があるときだけ探索先を足して 1 回だけ作り直す。
fn attempt_other(
    serial: usize,
    entry: Option<&str>,
    content: &[u8],
    dir: Option<&str>,
    mut create: impl FnMut(&str, &str, Option<&str>) -> PipelineOutcome,
) -> OtherLine {
    let (Some(entry), Ok(source)) = (entry, std::str::from_utf8(content)) else {
        return OtherLine {
            serial,
            first: PipelineOutcome::NotAttempted,
            retry: OtherRetry::None,
            pipeline: PipelineOutcome::NotAttempted,
        };
    };
    let first = create(source, entry, None);
    if first == PipelineOutcome::Ok {
        return OtherLine {
            serial,
            first,
            retry: OtherRetry::None,
            pipeline: first,
        };
    }
    match dir {
        Some(d) => {
            let again = create(source, entry, Some(d));
            OtherLine {
                serial,
                first,
                retry: OtherRetry::Ran(again),
                pipeline: again,
            }
        }
        None => OtherLine {
            serial,
            first,
            retry: OtherRetry::Unavailable,
            pipeline: first,
        },
    }
}

/// 群ごとの件数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GroupCounts {
    main: usize,
    other: usize,
    hash_only: usize,
}

/// 照らしを通った件を群ごとに数える。
fn count_groups(matched: &[MatchedLiteral]) -> GroupCounts {
    let count = |g: LiteralGroup| matched.iter().filter(|m| m.group == g).count();
    GroupCounts {
        main: count(LiteralGroup::Main),
        other: count(LiteralGroup::Other),
        hash_only: count(LiteralGroup::HashOnly),
    }
}

/// 件数の行の書式: `literal-groups main=<n> other=<n> hash-only=<n>`。
fn format_group_counts(counts: &GroupCounts) -> String {
    format!(
        "literal-groups main={} other={} hash-only={}",
        counts.main, counts.other, counts.hash_only
    )
}

/// `format_group_counts` の逆。
fn parse_group_counts(text: &str) -> Option<GroupCounts> {
    let mut tokens = text.split(' ');
    if tokens.next()? != "literal-groups" {
        return None;
    }
    let main = parse_count(field(tokens.next(), "main")?)?;
    let other = parse_count(field(tokens.next(), "other")?)?;
    let hash_only = parse_count(field(tokens.next(), "hash-only")?)?;
    if tokens.next().is_some() {
        return None;
    }
    Some(GroupCounts {
        main,
        other,
        hash_only,
    })
}

/// 4 本のカーネルの入口名。
const GEMM_NAIVE_ENTRY: &str = "gemm_naive_f32";
const GEMM_TILED_ENTRY: &str = "gemm_tiled_f32";
const EW_ADD_ENTRY: &str = "ew_add_f32";
const EW_RELU_ENTRY: &str = "ew_relu_f32";

/// GEMM の block の一辺。
const GEMM_BLOCK_EDGE: usize = 16;
/// tiled の GEMM の 1 block が持つ出力の一辺。
const TILED_OUTPUT_EDGE: usize = 64;
/// 要素ごとの演算の block のスレッド数。
const EW_THREADS: usize = 256;

/// 1 段の起動の形。仮引数は slot の昇順で、定数は 4 バイトの `i32`。
#[derive(Debug, Clone, PartialEq, Eq)]
struct KernelLaunch {
    groups: [u32; 3],
    threads: [u32; 3],
    layout: Vec<u32>,
    constants: Vec<(u32, Vec<u8>)>,
}

/// 起動の形を作れない入力。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LaunchError {
    SizeOverflow,
    ZeroGrid,
}

impl std::fmt::Display for LaunchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::SizeOverflow => "a launch value is too large for the kernel parameter type",
            Self::ZeroGrid => "a launch has an empty grid",
        })
    }
}

fn i32_bytes(x: usize) -> Result<Vec<u8>, LaunchError> {
    let v = i32::try_from(x).map_err(|_| LaunchError::SizeOverflow)?;
    Ok(v.to_ne_bytes().to_vec())
}

fn grid_dim(extent: usize, per_block: usize) -> Result<u32, LaunchError> {
    u32::try_from(extent.div_ceil(per_block)).map_err(|_| LaunchError::SizeOverflow)
}

/// GEMM の起動の形。束縛は slot 0〜2、定数は slot 3・4・5 に `m`・`n`・`k` の順。x が列（`n`）、y が行（`m`）。
fn gemm_launch(
    m: usize,
    k: usize,
    n: usize,
    per_block: usize,
) -> Result<KernelLaunch, LaunchError> {
    let constants = vec![(3, i32_bytes(m)?), (4, i32_bytes(n)?), (5, i32_bytes(k)?)];
    if m == 0 || n == 0 {
        return Err(LaunchError::ZeroGrid);
    }
    let edge = GEMM_BLOCK_EDGE as u32;
    Ok(KernelLaunch {
        groups: [grid_dim(n, per_block)?, grid_dim(m, per_block)?, 1],
        threads: [edge, edge, 1],
        layout: vec![0, 1, 2, 3, 4, 5],
        constants,
    })
}

fn gemm_naive_launch(m: usize, k: usize, n: usize) -> Result<KernelLaunch, LaunchError> {
    gemm_launch(m, k, n, GEMM_BLOCK_EDGE)
}

fn gemm_tiled_launch(m: usize, k: usize, n: usize) -> Result<KernelLaunch, LaunchError> {
    gemm_launch(m, k, n, TILED_OUTPUT_EDGE)
}

/// 要素ごとの演算の起動の形。束縛は slot `0..bindings`、要素数の定数は slot `bindings`。
fn elementwise_launch(numel: usize, bindings: u32) -> Result<KernelLaunch, LaunchError> {
    let constant = i32_bytes(numel)?;
    if numel == 0 {
        return Err(LaunchError::ZeroGrid);
    }
    Ok(KernelLaunch {
        groups: [grid_dim(numel, EW_THREADS)?, 1, 1],
        threads: [EW_THREADS as u32, 1, 1],
        layout: (0..=bindings).collect(),
        constants: vec![(bindings, constant)],
    })
}

/// 入口名での引きの失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EntryLookupError {
    Missing,
    Ambiguous,
}

impl std::fmt::Display for EntryLookupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Missing => "an entry name is missing from the list",
            Self::Ambiguous => "an entry name appears more than once in the list",
        })
    }
}

/// 入口名が `entry` に等しい件を 1 件だけ返す。0 件・2 件以上は失敗。
fn find_by_entry<'a>(
    matched: &'a [MatchedLiteral],
    entry: &str,
) -> Result<&'a MatchedLiteral, EntryLookupError> {
    let mut found = matched.iter().filter(|m| m.entry.as_deref() == Some(entry));
    match (found.next(), found.next()) {
        (Some(m), None) => Ok(m),
        (None, _) => Err(EntryLookupError::Missing),
        _ => Err(EntryLookupError::Ambiguous),
    }
}

/// 4 本を naive・tiled・add・relu の順に引く。失敗は並びの中の番号と種類。
fn select_kernels(
    matched: &[MatchedLiteral],
) -> Result<[&MatchedLiteral; 4], (usize, EntryLookupError)> {
    let pick = |i: usize, entry: &str| find_by_entry(matched, entry).map_err(|e| (i, e));
    Ok([
        pick(0, GEMM_NAIVE_ENTRY)?,
        pick(1, GEMM_TILED_ENTRY)?,
        pick(2, EW_ADD_ENTRY)?,
        pick(3, EW_RELU_ENTRY)?,
    ])
}

/// 組み立ての印の出現数。コメント・文字列・文字・raw 文字列の中は数えない。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct AssemblyMarks {
    /// `format!` の呼び出し。
    format: usize,
    /// `concat!` の呼び出し。
    concat: usize,
    /// 識別子が `render_` で始まる関数・メソッドの呼び出し（`fn` の定義は数えない）。
    render: usize,
}

/// `i` が `::` で始まり、`<`〜対応する `>` の型引数を読み飛ばした先（空白・コメントは飛ばす）が `(` か。
/// `::` の中の 2 つの `:` の間は詰める。型引数が閉じない、または `(` が続かない関数参照は偽。
fn is_turbofish_call(s: &[u8], i: usize) -> bool {
    if s.get(i) != Some(&b':') || s.get(i + 1) != Some(&b':') {
        return false;
    }
    let mut p = skip_ws_and_comments(s, i + 2);
    if s.get(p) != Some(&b'<') {
        return false;
    }
    // 型引数の中でも外側の走査と同じ部品でコメント・文字列・文字・raw 文字列を読み飛ばし、
    // `{ .. }`（const 式）の中の `<`・`>`・`<<`・`>>` は区切りに数えない。
    let mut angle = 0usize;
    let mut brace = 0usize;
    while p < s.len() {
        let b = s[p];
        if b == b'/' && s.get(p + 1) == Some(&b'/') {
            while p < s.len() && s[p] != b'\n' {
                p += 1;
            }
        } else if b == b'/' && s.get(p + 1) == Some(&b'*') {
            p = skip_block_comment(s, p);
        } else if b == b'"' {
            p = skip_string(s, p);
        } else if b == b'\'' {
            p = skip_quote(s, p);
        } else if is_ident_start(b) {
            let e = word_end(s, p);
            let raw = if matches!(&s[p..e], b"r" | b"br" | b"cr") {
                raw_open(s, e)
            } else {
                None
            };
            p = match raw {
                Some((n, start)) => match raw_close(s, start, n) {
                    Some(q) => q + 1 + n,
                    None => s.len(),
                },
                None => e,
            };
        } else {
            match b {
                b'{' => brace += 1,
                b'}' => brace = brace.saturating_sub(1),
                b'<' if brace == 0 => angle += 1,
                // `->` の `>` は閉じではない。
                b'>' if brace == 0 && p > 0 && s[p - 1] != b'-' => {
                    angle = angle.saturating_sub(1);
                    if angle == 0 {
                        return s.get(skip_ws_and_comments(s, p + 1)) == Some(&b'(');
                    }
                }
                _ => {}
            }
            p += 1;
        }
    }
    false
}

/// ソースのバイト列で 3 種の印を数える。panic しない。
/// `format`・`concat` は識別子のあとに（空白をはさんで）`!` が続き、その次が `=` でないとき。
/// `render_` で始まる識別子は、あとに `(` か `::<..>(`（`::` と `<` の間と型引数の閉じの後の空白・コメントは読み飛ばす。`(` が続かない関数参照は数えない）が続き、直前の語が `fn` でないとき。
fn count_assembly_marks(source: &[u8]) -> AssemblyMarks {
    let s = source;
    let mut marks = AssemblyMarks::default();
    let mut after_fn = false;
    let mut i = 0usize;
    while i < s.len() {
        let b = s[i];
        if b == b'/' && s.get(i + 1) == Some(&b'/') {
            while i < s.len() && s[i] != b'\n' {
                i += 1;
            }
        } else if b == b'/' && s.get(i + 1) == Some(&b'*') {
            i = skip_block_comment(s, i);
        } else if b == b'"' {
            after_fn = false;
            i = skip_string(s, i);
        } else if b == b'\'' {
            after_fn = false;
            i = skip_quote(s, i);
        } else if is_ident_start(b) {
            let e = word_end(s, i);
            let word = &s[i..e];
            let raw = if matches!(word, b"r" | b"br" | b"cr") {
                raw_open(s, e)
            } else {
                None
            };
            if let Some((n, content_start)) = raw {
                after_fn = false;
                i = match raw_close(s, content_start, n) {
                    Some(q) => q + 1 + n,
                    None => s.len(),
                };
                continue;
            }
            // raw 識別子 `r#name` は `r#` を読み飛ばし、`name` を 1 語として次の周回で扱う（直前の語の状態を保つ）。
            if word == b"r"
                && s.get(e) == Some(&b'#')
                && s.get(e + 1).is_some_and(|c| is_ident_start(*c))
            {
                i = e + 1;
                continue;
            }
            let next = skip_ws_and_comments(s, e);
            let bang = s.get(next) == Some(&b'!') && s.get(next + 1) != Some(&b'=');
            if word == b"format" && bang {
                marks.format += 1;
            } else if word == b"concat" && bang {
                marks.concat += 1;
            } else if word.starts_with(b"render_")
                && !after_fn
                && (s.get(next) == Some(&b'(') || is_turbofish_call(s, next))
            {
                marks.render += 1;
            }
            after_fn = word == b"fn";
            i = e;
        } else {
            if !b.is_ascii_whitespace() {
                after_fn = false;
            }
            i += 1;
        }
    }
    marks
}

/// 全ソースの全バイトの中の `name` の出現数から、定義の 1 回を引いた数。
/// 前後が識別子の文字でない一致だけを数え、コメントと文字列の中も数える。
/// 同じ名前が別のファイルにもあれば、その定義も数に入る。空の名前は 0。
fn count_name_refs(sources: &[&[u8]], name: &str) -> usize {
    let n = name.as_bytes();
    if n.is_empty() {
        return 0;
    }
    let mut total = 0usize;
    for s in sources {
        let mut from = 0usize;
        while let Some(rest) = s.get(from..) {
            let Some(pos) = rest.windows(n.len()).position(|w| w == n) else {
                break;
            };
            let start = from + pos;
            let end = start + n.len();
            let before_ok = start == 0 || !is_ident_char(s[start - 1]);
            let after_ok = s.get(end).is_none_or(|b| !is_ident_char(*b));
            if before_ok && after_ok {
                total += 1;
            }
            from = start + 1;
        }
    }
    total.saturating_sub(1)
}

/// 読み取り元から数えた報告。
#[derive(Debug, Clone, PartialEq, Eq)]
struct AssemblyReport {
    /// 一覧に初めて現れたパスの順のファイルごとの印の数。
    files: Vec<AssemblyMarks>,
    /// 別の群の件ごとの `(通し番号, 定義を除いた出現数)`。通し番号は一覧の順の 1 始まり。
    refs: Vec<(usize, usize)>,
}

/// 一覧に現れるパスだけを読み、印の数と別の群の名前の出現数を数える。
fn assembly_report(dir: &Path, matched: &[MatchedLiteral]) -> Result<AssemblyReport, MatchError> {
    let mut paths: Vec<&str> = Vec::new();
    let mut sources: Vec<Vec<u8>> = Vec::new();
    for m in matched {
        if paths.contains(&m.path.as_str()) {
            continue;
        }
        let line = m.line;
        let bytes =
            read_source_file(dir, &m.path).map_err(|error| MatchError::Source { line, error })?;
        paths.push(m.path.as_str());
        sources.push(bytes);
    }
    let files = sources.iter().map(|s| count_assembly_marks(s)).collect();
    let slices: Vec<&[u8]> = sources.iter().map(Vec::as_slice).collect();
    let refs = matched
        .iter()
        .enumerate()
        .filter(|(_, m)| m.group == LiteralGroup::Other)
        .map(|(i, m)| (i + 1, count_name_refs(&slices, &m.name)))
        .collect();
    Ok(AssemblyReport { files, refs })
}

/// 実施しない旨の固定の行。
const ASSEMBLY_NOT_RUN_LINE: &str = "assembly-kernels run=no reason=not-mechanically-reproducible";

/// ファイルごとの行の書式: `assembly-file <番号> format=<n> concat=<n> render=<n>`。
fn format_assembly_file_line(serial: usize, marks: &AssemblyMarks) -> String {
    format!(
        "assembly-file {serial} format={} concat={} render={}",
        marks.format, marks.concat, marks.render
    )
}

/// `format_assembly_file_line` の逆。
fn parse_assembly_file_line(text: &str) -> Option<(usize, AssemblyMarks)> {
    let mut tokens = text.split(' ');
    if tokens.next()? != "assembly-file" {
        return None;
    }
    let serial = parse_count(tokens.next()?).filter(|n| *n >= 1)?;
    let format = parse_count(field(tokens.next(), "format")?)?;
    let concat = parse_count(field(tokens.next(), "concat")?)?;
    let render = parse_count(field(tokens.next(), "render")?)?;
    if tokens.next().is_some() {
        return None;
    }
    Some((
        serial,
        AssemblyMarks {
            format,
            concat,
            render,
        },
    ))
}

/// 別の群の件ごとの行の書式: `assembly-ref <番号> refs=<n>`。
fn format_assembly_ref_line(serial: usize, refs: usize) -> String {
    format!("assembly-ref {serial} refs={refs}")
}

/// `format_assembly_ref_line` の逆。
fn parse_assembly_ref_line(text: &str) -> Option<(usize, usize)> {
    let mut tokens = text.split(' ');
    if tokens.next()? != "assembly-ref" {
        return None;
    }
    let serial = parse_count(tokens.next()?).filter(|n| *n >= 1)?;
    let refs = parse_count(field(tokens.next(), "refs")?)?;
    if tokens.next().is_some() {
        return None;
    }
    Some((serial, refs))
}

#[cfg(test)]
mod pure_tests {
    use super::*;

    fn pairs(src: &[u8]) -> Vec<(&str, &[u8])> {
        extract_raw_str_literals(src)
            .into_iter()
            .map(|l| (l.name, l.content))
            .collect()
    }

    fn names(src: &[u8]) -> Vec<&str> {
        extract_raw_str_literals(src)
            .into_iter()
            .map(|l| l.name)
            .collect()
    }

    #[test]
    fn extracts_zero_one_and_two_hash_forms() {
        assert_eq!(
            pairs(br#"const A: &str = r"x";"#),
            vec![("A", b"x".as_slice())]
        );
        assert_eq!(
            pairs(br##"const A: &str = r#"x"#;"##),
            vec![("A", b"x".as_slice())]
        );
        assert_eq!(
            pairs(br####"const A: &str = r##"x"##;"####),
            vec![("A", b"x".as_slice())]
        );
    }

    #[test]
    fn keeps_line_endings_and_whitespace_bytes() {
        let got = pairs(b"const A: &str = r\"\n a\r\n\tb \n\";");
        assert_eq!(got, vec![("A", b"\n a\r\n\tb \n".as_slice())]);
    }

    #[test]
    fn keeps_non_ascii_bytes() {
        let src = "const A: &str = r\"\u{e9}\u{3042}\";".as_bytes();
        assert_eq!(pairs(src), vec![("A", "\u{e9}\u{3042}".as_bytes())]);
    }

    #[test]
    fn keeps_inner_quote_when_hashes_are_used() {
        assert_eq!(
            pairs(br##"const A: &str = r#"a"b"#;"##),
            vec![("A", b"a\"b".as_slice())]
        );
    }

    #[test]
    fn returns_empty_content() {
        assert_eq!(
            pairs(br#"const A: &str = r"";"#),
            vec![("A", b"".as_slice())]
        );
    }

    #[test]
    fn accepts_const_and_static_with_visibility_and_attributes() {
        let src = br#"
#[allow(dead_code)]
pub const A: &str = r"a";
pub(crate) static B: &str = r"b";
static C: &str = r"c";
"#;
        assert_eq!(names(src), vec!["A", "B", "C"]);
    }

    #[test]
    fn accepts_tight_and_multiline_token_spacing() {
        assert_eq!(names(br#"const A:&str=r"a";"#), vec!["A"]);
        let src = b"const\nA\n:\n&\nstr\n=\nr\"a\"\n;";
        assert_eq!(names(src), vec!["A"]);
    }

    #[test]
    fn rejects_non_raw_and_other_types() {
        assert!(names(br#"const A: &str = "x";"#).is_empty());
        assert!(names(br#"const A: &[u8] = b"x";"#).is_empty());
        assert!(names(br#"const A: &[u8] = r"x";"#).is_empty());
        assert!(names(br#"const A: &'static str = r"x";"#).is_empty());
        assert!(names(br#"const A: String = r"x";"#).is_empty());
        assert!(names(br#"static mut A: &str = r"x";"#).is_empty());
        assert!(names(br#"const fn a() -> &str { r"x" }"#).is_empty());
        assert!(names(br#"const A: &str = br"x";"#).is_empty());
        assert!(names(br#"const _: &str = r"x";"#).is_empty());
    }

    #[test]
    fn rejects_mismatched_delimiters() {
        assert!(names(br###"const A: &str = r#"x"##;"###).is_empty());
        assert!(names(br###"const A: &str = r##"x"#;"###).is_empty());
        assert!(names(br#"const A: &str = r"x""#).is_empty());
        assert!(names(br#"const A: &str = r"x" ,"#).is_empty());
    }

    #[test]
    fn rejects_unterminated_raw_string() {
        assert!(names(b"const A: &str = r#\"abc\"").is_empty());
        assert!(names(b"const A: &str = r\"abc").is_empty());
    }

    #[test]
    fn returns_all_in_order_around_rejected_ones() {
        let src = br##"
const A: &str = r"a";
const X: &str = "not raw";
static B: &str = r#"b"#;
const Y: &[u8] = r"y";
const C: &str = r"c";
"##;
        assert_eq!(names(src), vec!["A", "B", "C"]);
    }

    #[test]
    fn does_not_scan_comments_or_strings() {
        let src = br#"
// const A: &str = r"a";
/* const B: &str = r"b"; /* const C: &str = r"c"; */ const D: &str = r"d"; */
let s = "const E: &str = r\"e\";";
const F: &str = r"f";
"#;
        assert_eq!(names(src), vec!["F"]);
    }

    #[test]
    fn does_not_scan_inside_an_extracted_body() {
        let src = br##"const A: &str = r#"const B: &str = r"y";"#;"##;
        assert_eq!(names(src), vec!["A"]);
    }

    #[test]
    fn unmatched_raw_string_does_not_swallow_later_declarations() {
        let src = br##"
const K: &[u8] = r#"a " // /* ' b"#;
f(r#"x " /* ' y"#);
const B: &str = r"z";
"##;
        assert_eq!(names(src), vec!["B"]);
    }

    #[test]
    fn char_literals_and_lifetimes_do_not_swallow_later_declarations() {
        let src = br#"
let c = '"';
const A: &str = r"a";
fn f<'a>(x: &'a str) {}
const B: &str = r"b";
let d = '\'';
const C: &str = r"c";
"#;
        assert_eq!(names(src), vec!["A", "B", "C"]);
    }

    #[test]
    fn raw_identifier_is_not_a_raw_string() {
        let src = br#"let r#type = 1; const A: &str = r"a";"#;
        assert_eq!(names(src), vec!["A"]);
    }

    #[test]
    fn empty_and_truncated_inputs_do_not_panic() {
        assert!(names(b"").is_empty());
        assert!(names(b"const").is_empty());
        assert!(names(b"const A").is_empty());
        assert!(names(b"const A: &str = r#\"").is_empty());
        assert!(names(b"const A: &str = r#").is_empty());
        assert!(names(b"r#").is_empty());
        assert!(names(b"'").is_empty());
        assert!(names(b"/*").is_empty());
        assert!(names(b"\"\\").is_empty());
        assert!(names(b"'\\").is_empty());
    }

    // ---- 外から渡す一覧の検査と照らし（TASK-527 の 2/8） ----

    use fandhe_silicon_core::hash::sha256_bytes;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn hex(h: &[u8; 32]) -> String {
        h.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn sha_hex(content: &[u8]) -> String {
        hex(&sha256_bytes(content))
    }

    /// 試験ごとに一意な一時ディレクトリ。落とすときに消す。
    struct Tmp(PathBuf);

    impl Tmp {
        fn new(tag: &str) -> Self {
            static N: AtomicUsize = AtomicUsize::new(0);
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let p = std::env::temp_dir().join(format!(
                "fandhe-silicon-kernel-literals-{tag}-{}-{}-{nanos}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&p).expect("create temp dir");
            Self(p)
        }

        fn write(&self, rel: &str, bytes: &[u8]) {
            let p = self.0.join(rel);
            std::fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
            std::fs::write(p, bytes).expect("write");
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn line(path: &str, name: &str, content: &[u8], entry: &str) -> String {
        format!("{path} {name} {} {entry}", sha_hex(content))
    }

    fn parse(text: &str) -> Result<Vec<ListEntry>, ListError> {
        parse_literal_list(text.as_bytes())
    }

    #[test]
    fn env_names_are_fixed() {
        assert_eq!(LIST_ENV, "FANDHE_SILICON_LITERAL_LIST");
        assert_eq!(DIR_ENV, "FANDHE_SILICON_LITERAL_DIR");
    }

    #[test]
    fn env_value_checks() {
        assert_eq!(abs_path_from_value(None), Err(EnvValueError::Missing));
        assert_eq!(
            abs_path_from_value(Some(OsStr::new(""))),
            Err(EnvValueError::Empty)
        );
        assert_eq!(
            abs_path_from_value(Some(OsStr::new("a/b"))),
            Err(EnvValueError::NotAbsolute)
        );
        let abs = std::env::temp_dir();
        assert_eq!(abs_path_from_value(Some(abs.as_os_str())), Ok(abs.clone()));
    }

    #[test]
    fn env_pair_tells_which_variable_failed() {
        let abs = std::env::temp_dir();
        let a = abs.as_os_str();
        assert_eq!(
            literal_inputs_from_values(None, Some(a)),
            Err(InputError::List(EnvValueError::Missing))
        );
        assert_eq!(
            literal_inputs_from_values(Some(a), Some(OsStr::new("x"))),
            Err(InputError::Dir(EnvValueError::NotAbsolute))
        );
        assert_eq!(
            literal_inputs_from_values(Some(OsStr::new("")), None),
            Err(InputError::List(EnvValueError::Empty))
        );
        let ok = literal_inputs_from_values(Some(a), Some(a)).expect("both absolute");
        assert_eq!(ok.list, abs);
        assert_eq!(ok.dir, abs);
    }

    #[cfg(unix)]
    #[test]
    fn env_value_non_utf8_absolute_is_accepted() {
        use std::os::unix::ffi::OsStrExt;
        let v = OsStr::from_bytes(b"/tmp/\xff");
        assert_eq!(abs_path_from_value(Some(v)), Ok(PathBuf::from(v)));
    }

    #[test]
    fn list_accepts_valid_lines_with_and_without_final_lf() {
        let l1 = line("a/b.rs", "KERNEL_A", b"x", "kern_a");
        let l2 = line("c.rs", "_PRE_BODY", b"y", "-");
        let text = format!("{l1}\n{l2}");
        for t in [text.clone(), format!("{text}\n")] {
            let v = parse(&t).expect("valid");
            assert_eq!(v.len(), 2);
            assert_eq!((v[0].line, v[0].path.as_str()), (1, "a/b.rs"));
            assert_eq!(v[0].name, "KERNEL_A");
            assert_eq!(v[0].sha256, sha256_bytes(b"x"));
            assert_eq!(v[0].entry.as_deref(), Some("kern_a"));
            assert_eq!((v[1].line, v[1].entry.clone()), (2, None));
            assert_eq!(v[1].sha256, sha256_bytes(b"y"));
        }
    }

    #[test]
    fn list_rejects_wrong_field_counts() {
        let ok = line("a.rs", "A", b"x", "-");
        let d = sha_hex(b"x");
        let cases = [
            format!("a.rs A {d}"),
            format!("{ok} extra"),
            format!("a.rs A  {d} -"),
            format!(" {ok}"),
            format!("{ok} "),
            String::new(),
        ];
        for c in cases {
            let text = format!("{ok}\n{c}\n");
            assert_eq!(
                parse(&text),
                Err(ListError::FieldCount { line: 2 }),
                "{c:?}"
            );
        }
        // 空行は 2 行目に当たる（最後の LF 1 つだけは区切りとして除く）。
        assert_eq!(
            parse(&format!("{ok}\n\n{ok}")),
            Err(ListError::FieldCount { line: 2 })
        );
    }

    #[test]
    fn list_rejects_bad_digests() {
        let good = sha_hex(b"x");
        let bad = [
            good[..63].to_owned(),
            format!("{good}0"),
            good.to_uppercase(),
            format!("g{}", &good[1..]),
            String::new(),
        ];
        for d in bad {
            let text = format!("a.rs A {d} -");
            assert_eq!(parse(&text), Err(ListError::BadHash { line: 1 }));
        }
    }

    #[test]
    fn list_rejects_bad_paths() {
        let d = sha_hex(b"x");
        let long = "a".repeat(PATH_MAX_BYTES + 1);
        let max = "a".repeat(PATH_MAX_BYTES);
        let bad = [
            "/abs.rs",
            ".",
            "./a.rs",
            "a/../b.rs",
            "a//b.rs",
            "a/",
            "..",
            long.as_str(),
            "a\tb.rs",
            "a\rb.rs",
            "a\u{7f}b.rs",
        ];
        for p in bad {
            let text = format!("{p} A {d} -");
            assert_eq!(parse(&text), Err(ListError::BadPath { line: 1 }), "{p:?}");
        }
        assert!(parse(&format!("{max} A {d} -")).is_ok());
    }

    #[test]
    fn list_rejects_bad_names() {
        let d = sha_hex(b"x");
        let long = "A".repeat(NAME_MAX_BYTES + 1);
        for n in ["1A", "_", "A-B", "名前", long.as_str()] {
            let text = format!("a.rs {n} {d} -");
            assert_eq!(parse(&text), Err(ListError::BadName { line: 1 }), "{n:?}");
        }
        let max = "A".repeat(NAME_MAX_BYTES);
        assert!(parse(&format!("a.rs {max} {d} -")).is_ok());
        assert!(parse(&format!("a.rs _x {d} -")).is_ok());
    }

    #[test]
    fn list_rejects_bad_entries() {
        let d = sha_hex(b"x");
        let long = "k".repeat(ENTRY_MAX_BYTES + 1);
        for e in ["1k", "k-k", "--", long.as_str()] {
            let text = format!("a.rs A {d} {e}");
            assert_eq!(parse(&text), Err(ListError::BadEntry { line: 1 }), "{e:?}");
        }
        let max = "k".repeat(ENTRY_MAX_BYTES);
        assert!(parse(&format!("a.rs A {d} {max}")).is_ok());
        // CRLF の行は CR が入口名に入るので失敗する。
        assert_eq!(
            parse(&format!("a.rs A {d} k\r\n")),
            Err(ListError::BadEntry { line: 1 })
        );
    }

    #[test]
    fn list_rejects_duplicates_at_second_line() {
        let a = line("a.rs", "A", b"x", "-");
        let b = line("a.rs", "B", b"x", "-");
        let a2 = line("a.rs", "A", b"y", "k");
        assert_eq!(
            parse(&format!("{a}\n{b}\n{a2}")),
            Err(ListError::Duplicate { line: 3 })
        );
        // パスが違えば同じ名前でよい。
        let a3 = line("b.rs", "A", b"x", "-");
        assert!(parse(&format!("{a}\n{a3}")).is_ok());
    }

    #[test]
    fn list_rejects_non_utf8_line() {
        let ok = line("a.rs", "A", b"x", "-");
        let mut bytes = format!("{ok}\n").into_bytes();
        bytes.extend_from_slice(b"a.rs B \xff -");
        assert_eq!(
            parse_literal_list(&bytes),
            Err(ListError::NotUtf8 { line: 2 })
        );
    }

    #[test]
    fn list_size_and_line_limits() {
        assert_eq!(parse(""), Err(ListError::Empty));
        assert_eq!(parse("\n"), Err(ListError::Empty));
        let at_limit = vec![b'a'; LIST_MAX_BYTES];
        assert_eq!(
            parse_literal_list(&at_limit),
            Err(ListError::FieldCount { line: 1 })
        );
        let over = vec![b'a'; LIST_MAX_BYTES + 1];
        assert_eq!(parse_literal_list(&over), Err(ListError::TooLarge));
        let n = LIST_MAX_LINES;
        assert_eq!(
            parse(&"x\n".repeat(n)),
            Err(ListError::FieldCount { line: 1 })
        );
        assert_eq!(
            parse(&"x\n".repeat(n + 1)),
            Err(ListError::TooManyLines { line: n + 1 })
        );
    }

    #[test]
    fn list_errors_display_fixed_text_without_values() {
        let d = sha_hex(b"secret-content");
        let cases = [
            format!("SECRET_PATH A {d} -\nSECRET_PATH A {d} -"),
            format!("SECRET_PATH SECRET_NAME {d}0 -"),
            format!("SECRET_PATH SECRET_NAME {d} 1SECRET_ENTRY"),
            "SECRET_PATH SECRET_NAME".to_owned(),
        ];
        for c in cases {
            let msg = parse(&c).unwrap_err().to_string();
            assert!(msg.starts_with("literal list line "), "{msg}");
            for v in ["SECRET", &d] {
                assert!(!msg.contains(v), "{msg}");
            }
            assert!(!format!("{:?}", parse(&c).unwrap_err()).contains("SECRET"));
        }
    }

    const SRC: &str = "const A_BODY: &str = r#\"alpha\"#;\nstatic KERN: &str = r\"beta\";\n";

    fn list_for(pairs: &[(&str, &str, &[u8], &str)]) -> Vec<ListEntry> {
        let text: Vec<String> = pairs.iter().map(|(p, n, c, e)| line(p, n, c, e)).collect();
        parse(&text.join("\n")).expect("valid list")
    }

    #[test]
    fn verify_accepts_exact_match_in_list_order() {
        let t = Tmp::new("ok");
        t.write("src/k.rs", SRC.as_bytes());
        let entries = list_for(&[
            ("src/k.rs", "KERN", b"beta", "kern"),
            ("src/k.rs", "A_BODY", b"alpha", "-"),
        ]);
        let m = verify_literals(&t.0, &entries).expect("match");
        assert_eq!(m.len(), 2);
        assert_eq!((m[0].line, m[0].name.as_str()), (1, "KERN"));
        assert_eq!(m[0].path, "src/k.rs");
        assert_eq!(m[0].content, b"beta");
        assert_eq!(m[0].entry.as_deref(), Some("kern"));
        assert_eq!(m[0].group, LiteralGroup::Main);
        assert_eq!((m[1].line, m[1].content.clone()), (2, b"alpha".to_vec()));
        assert_eq!(
            (m[1].entry.clone(), m[1].group),
            (None, LiteralGroup::Other)
        );
    }

    #[test]
    fn verify_spans_several_files() {
        let t = Tmp::new("multi");
        t.write("a.rs", b"const X: &str = r\"1\";");
        t.write("d/b.rs", b"const X: &str = r\"2\"; const Y: &str = r\"3\";");
        let entries = list_for(&[
            ("a.rs", "X", b"1", "-"),
            ("d/b.rs", "X", b"2", "-"),
            ("d/b.rs", "Y", b"3", "ky"),
        ]);
        let m = verify_literals(&t.0, &entries).expect("match");
        let got: Vec<_> = m
            .iter()
            .map(|l| (l.path.as_str(), l.name.as_str()))
            .collect();
        assert_eq!(got, [("a.rs", "X"), ("d/b.rs", "X"), ("d/b.rs", "Y")]);
        assert_eq!(m[2].group, LiteralGroup::Main);
        assert_eq!(m[0].group, LiteralGroup::HashOnly);
    }

    #[test]
    fn verify_rejects_listed_but_not_extracted() {
        let t = Tmp::new("missing");
        t.write("k.rs", SRC.as_bytes());
        let entries = list_for(&[
            ("k.rs", "KERN", b"beta", "-"),
            ("k.rs", "A_BODY", b"alpha", "-"),
            ("k.rs", "NOPE", b"z", "-"),
        ]);
        assert_eq!(
            verify_literals(&t.0, &entries),
            Err(MatchError::Missing { line: 3 })
        );
    }

    #[test]
    fn verify_rejects_extracted_but_not_listed() {
        let t = Tmp::new("unlisted");
        t.write("k.rs", SRC.as_bytes());
        let entries = list_for(&[("k.rs", "KERN", b"beta", "-")]);
        assert_eq!(
            verify_literals(&t.0, &entries),
            Err(MatchError::Unlisted { line: 1 })
        );
    }

    #[test]
    fn verify_rejects_a_single_changed_digest() {
        let t = Tmp::new("hash");
        t.write("k.rs", SRC.as_bytes());
        let entries = list_for(&[
            ("k.rs", "KERN", b"beta", "-"),
            ("k.rs", "A_BODY", b"alphA", "-"),
        ]);
        assert_eq!(
            verify_literals(&t.0, &entries),
            Err(MatchError::HashMismatch { line: 2 })
        );
    }

    #[test]
    fn verify_rejects_duplicate_extracted_names() {
        let t = Tmp::new("dupx");
        t.write("k.rs", b"const A: &str = r\"1\"; static A: &str = r\"2\";");
        let entries = list_for(&[("k.rs", "A", b"1", "-")]);
        assert_eq!(
            verify_literals(&t.0, &entries),
            Err(MatchError::DuplicateExtracted { line: 1 })
        );
    }

    #[test]
    fn verify_reports_source_failures_by_line() {
        let t = Tmp::new("src");
        t.write("ok.rs", b"const A: &str = r\"1\";");
        let entries = list_for(&[("ok.rs", "A", b"1", "-"), ("gone.rs", "B", b"2", "-")]);
        assert_eq!(
            verify_literals(&t.0, &entries),
            Err(MatchError::Source {
                line: 2,
                error: SourceError::Unreadable
            })
        );
    }

    #[test]
    fn match_errors_display_fixed_text() {
        let all = [
            MatchError::Source {
                line: 4,
                error: SourceError::TooLarge,
            },
            MatchError::DuplicateExtracted { line: 4 },
            MatchError::Missing { line: 4 },
            MatchError::Unlisted { line: 4 },
            MatchError::HashMismatch { line: 4 },
        ];
        for e in all {
            let m = e.to_string();
            assert!(m.starts_with("literal list line 4: "), "{m}");
        }
    }

    #[test]
    fn source_file_size_and_kind_checks() {
        let t = Tmp::new("size");
        t.write("max.rs", &vec![b'a'; SOURCE_MAX_BYTES]);
        t.write("over.rs", &vec![b'a'; SOURCE_MAX_BYTES + 1]);
        t.write("d/x.rs", b"x");
        assert_eq!(
            read_source_file(&t.0, "max.rs").map(|v| v.len()),
            Ok(SOURCE_MAX_BYTES)
        );
        assert_eq!(
            read_source_file(&t.0, "over.rs"),
            Err(SourceError::TooLarge)
        );
        assert_eq!(
            read_source_file(&t.0, "none.rs"),
            Err(SourceError::Unreadable)
        );
        assert_eq!(read_source_file(&t.0, "d"), Err(SourceError::NotRegular));
        assert_eq!(
            read_source_file(&t.0, "d/x.rs/y"),
            Err(SourceError::NotRegular)
        );
        for bad in [
            "", "../x", "a//b", "./a", "d/..", "a\\b", "C:/x", "C:x", "a:b",
        ] {
            assert_eq!(
                read_source_file(&t.0, bad),
                Err(SourceError::UnsafePath),
                "{bad:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn source_symlinks_are_rejected() {
        use std::os::unix::fs::symlink;
        let outside = Tmp::new("outside");
        outside.write("secret.rs", b"const A: &str = r\"1\";");
        let t = Tmp::new("link");
        t.write("real.rs", b"const A: &str = r\"1\";");
        symlink(outside.0.join("secret.rs"), t.0.join("leaf.rs")).expect("symlink");
        symlink(t.0.join("real.rs"), t.0.join("inner.rs")).expect("symlink");
        symlink(&outside.0, t.0.join("sub")).expect("symlink");
        assert_eq!(
            read_source_file(&t.0, "leaf.rs"),
            Err(SourceError::UnsafePath)
        );
        assert_eq!(
            read_source_file(&t.0, "inner.rs"),
            Err(SourceError::UnsafePath)
        );
        assert_eq!(
            read_source_file(&t.0, "sub/secret.rs"),
            Err(SourceError::UnsafePath)
        );
        assert!(read_source_file(&t.0, "real.rs").is_ok());
    }

    #[test]
    fn list_file_reading() {
        let t = Tmp::new("listfile");
        let l = line("a.rs", "A", b"x", "-");
        t.write("list.txt", l.as_bytes());
        let v = read_literal_list(&t.0.join("list.txt")).expect("read");
        assert_eq!(v.len(), 1);
        t.write("big.txt", &vec![b'a'; LIST_MAX_BYTES + 1]);
        assert_eq!(
            read_literal_list(&t.0.join("big.txt")),
            Err(ListError::TooLarge)
        );
        assert_eq!(
            read_literal_list(&t.0.join("none.txt")),
            Err(ListError::Unreadable)
        );
        assert_eq!(read_literal_list(&t.0), Err(ListError::NotRegular));
        t.write("empty.txt", b"");
        assert_eq!(
            read_literal_list(&t.0.join("empty.txt")),
            Err(ListError::Empty)
        );
    }

    #[cfg(unix)]
    #[test]
    fn list_file_symlink_is_rejected() {
        let t = Tmp::new("listlink");
        t.write("list.txt", line("a.rs", "A", b"x", "-").as_bytes());
        std::os::unix::fs::symlink(t.0.join("list.txt"), t.0.join("link.txt")).expect("symlink");
        assert_eq!(
            read_literal_list(&t.0.join("link.txt")),
            Err(ListError::NotRegular)
        );
    }

    #[test]
    fn groups_follow_name_rules_first() {
        for e in [None, Some("k")] {
            assert_eq!(literal_group("X_BODY", e), LiteralGroup::Other);
            assert_eq!(literal_group("X_PREFIX", e), LiteralGroup::Other);
            assert_eq!(literal_group("TP_SK_FIXUP_KERNEL", e), LiteralGroup::Other);
            assert_ne!(literal_group("X_BODY_X", e), LiteralGroup::Other);
            assert_ne!(literal_group("X_PREFIX2", e), LiteralGroup::Other);
            assert_ne!(literal_group("TP_SK_FIXUP_KERNEL2", e), LiteralGroup::Other);
        }
        assert_eq!(literal_group("KERN", Some("k")), LiteralGroup::Main);
        assert_eq!(literal_group("KERN", None), LiteralGroup::HashOnly);
        assert_eq!(literal_group("X_BODY_X", None), LiteralGroup::HashOnly);
    }

    // ---- 出力の行（TASK-527 の 3/8） ----

    fn all_lines() -> Vec<LiteralLine> {
        let mut lines = Vec::new();
        let retries = std::iter::once(RetryOutcome::None)
            .chain(std::iter::once(RetryOutcome::Unavailable))
            .chain(CompileOutcome::ALL.into_iter().map(RetryOutcome::Ran));
        let retries: Vec<RetryOutcome> = retries.collect();
        for group in [LineGroup::Main, LineGroup::Other] {
            for first in CompileOutcome::ALL {
                for retry in &retries {
                    for pipeline in PipelineOutcome::ALL {
                        lines.push(LiteralLine {
                            serial: 7,
                            group,
                            first,
                            retry: *retry,
                            pipeline,
                        });
                    }
                }
            }
        }
        lines
    }

    #[test]
    fn literal_line_round_trips_for_consistent_combinations() {
        let mut consistent = 0;
        for line in all_lines() {
            let text = format_literal_line(&line);
            if line.is_consistent() {
                consistent += 1;
                assert_eq!(parse_literal_line(&text), Some(line), "{text}");
            } else {
                assert_eq!(parse_literal_line(&text), None, "{text}");
            }
        }
        assert!(consistent > 0);
    }

    #[test]
    fn literal_line_has_the_fixed_shape_and_only_closed_characters() {
        let line = LiteralLine {
            serial: 12,
            group: LineGroup::Main,
            first: CompileOutcome::CompileError,
            retry: RetryOutcome::Ran(CompileOutcome::Ok),
            pipeline: PipelineOutcome::RejectedModule,
        };
        assert_eq!(
            format_literal_line(&line),
            "literal 12 group=main first=compile-error retry=ok pipeline=artifact-rejected:module"
        );
        for l in all_lines() {
            let text = format_literal_line(&l);
            assert!(
                text.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b" =:-".contains(&b)),
                "{text}"
            );
        }
    }

    #[test]
    fn literal_line_parse_rejects_malformed_text() {
        let good = "literal 3 group=main first=ok retry=none pipeline=ok";
        assert!(parse_literal_line(good).is_some());
        for bad in [
            "",
            "literal",
            "literal 0 group=main first=ok retry=none pipeline=ok",
            "literal 03 group=main first=ok retry=none pipeline=ok",
            "literal +3 group=main first=ok retry=none pipeline=ok",
            "literal x group=main first=ok retry=none pipeline=ok",
            "literal 3 group=hash-only first=ok retry=none pipeline=ok",
            "literal 3 group=main first=fine retry=none pipeline=ok",
            "literal 3 group=main first=ok retry=later pipeline=ok",
            "literal 3 group=main first=ok retry=none pipeline=good",
            "literal 3 group=main first=ok retry=none",
            "literal 3 group=main first=ok retry=none pipeline=ok extra=1",
            "literal 3 first=ok group=main retry=none pipeline=ok",
            "literal 3 group=main first=ok retry=none pipeline=ok ",
            "literal  3 group=main first=ok retry=none pipeline=ok",
            "literal 3 group=main first=ok retry=ok pipeline=ok",
            "literal 3 group=main first=compile-error retry=none pipeline=not-attempted",
            "literal 3 group=main first=compile-error retry=unavailable pipeline=ok",
            "literal 3 group=main first=ok retry=none pipeline=not-attempted",
            "literal 3 group=other first=compile-error retry=ok pipeline=ok",
        ] {
            assert_eq!(parse_literal_line(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn pipeline_outcome_maps_kinds_and_ignores_reason_text() {
        use fandhe_silicon_core::capability::BackendKind;
        use fandhe_silicon_core::error::ContractError;
        let rejected = |kind: &'static str, reason: &str| ContractError::ArtifactRejected {
            kind,
            reason: reason.to_string(),
        };
        for reason in ["", "a", "/some/path error log"] {
            assert_eq!(
                pipeline_outcome(&rejected("module", reason)),
                PipelineOutcome::RejectedModule
            );
            assert_eq!(
                pipeline_outcome(&rejected("function", reason)),
                PipelineOutcome::RejectedFunction
            );
            assert_eq!(
                pipeline_outcome(&rejected("cuda-c", reason)),
                PipelineOutcome::RejectedCudaC
            );
            assert_eq!(
                pipeline_outcome(&rejected("else", reason)),
                PipelineOutcome::RejectedOther
            );
            assert_eq!(
                pipeline_outcome(&ContractError::InvalidArgument(reason.to_string())),
                PipelineOutcome::InvalidArgument
            );
            assert_eq!(
                pipeline_outcome(&ContractError::DeviceUnavailable(reason.to_string())),
                PipelineOutcome::DeviceUnavailable
            );
        }
        assert_eq!(
            pipeline_outcome(&ContractError::Unsupported {
                op: "x",
                backend: BackendKind::Cuda
            }),
            PipelineOutcome::Unsupported
        );
        assert_eq!(
            pipeline_outcome(&ContractError::BackendFailure {
                op: "x",
                backend: BackendKind::Cuda,
                detail: "d".to_string()
            }),
            PipelineOutcome::BackendFailure
        );
        assert_eq!(
            pipeline_outcome(&ContractError::DeviceLost { generation: 1 }),
            PipelineOutcome::DeviceLost
        );
        assert_eq!(
            pipeline_outcome(&ContractError::Timeout),
            PipelineOutcome::Other
        );
    }

    #[test]
    fn line_group_skips_hash_only() {
        assert_eq!(line_group(LiteralGroup::Main), Some(LineGroup::Main));
        assert_eq!(line_group(LiteralGroup::Other), Some(LineGroup::Other));
        assert_eq!(line_group(LiteralGroup::HashOnly), None);
    }

    fn matched(group: LiteralGroup) -> MatchedLiteral {
        MatchedLiteral {
            line: 1,
            path: "p".to_string(),
            name: "n".to_string(),
            entry: None,
            content: Vec::new(),
            group,
        }
    }

    #[test]
    fn group_counts_count_and_round_trip() {
        let list = [
            matched(LiteralGroup::Main),
            matched(LiteralGroup::HashOnly),
            matched(LiteralGroup::Main),
            matched(LiteralGroup::Other),
            matched(LiteralGroup::Main),
        ];
        let counts = count_groups(&list);
        assert_eq!(
            counts,
            GroupCounts {
                main: 3,
                other: 1,
                hash_only: 1
            }
        );
        let text = format_group_counts(&counts);
        assert_eq!(text, "literal-groups main=3 other=1 hash-only=1");
        assert_eq!(parse_group_counts(&text), Some(counts));
        assert_eq!(
            count_groups(&[]),
            GroupCounts {
                main: 0,
                other: 0,
                hash_only: 0
            }
        );
        for bad in [
            "",
            "literal-groups",
            "literal-groups main=1 other=1",
            "literal-groups main=01 other=1 hash-only=1",
            "literal-groups main=1 other=1 hash-only=-1",
            "literal-groups other=1 main=1 hash-only=1",
            "literal-groups main=1 other=1 hash-only=1 extra=1",
            "literal-groups main=1 other=1 hash-only=1 ",
        ] {
            assert_eq!(parse_group_counts(bad), None, "{bad:?}");
        }
    }

    // ---- 別の群の行（TASK-527 の 4/8） ----

    fn all_other_lines() -> Vec<OtherLine> {
        let mut retries = vec![OtherRetry::None, OtherRetry::Unavailable];
        retries.extend(PipelineOutcome::ALL.into_iter().map(OtherRetry::Ran));
        let mut lines = Vec::new();
        for first in PipelineOutcome::ALL {
            for retry in &retries {
                for pipeline in PipelineOutcome::ALL {
                    lines.push(OtherLine {
                        serial: 7,
                        first,
                        retry: *retry,
                        pipeline,
                    });
                }
            }
        }
        lines
    }

    #[test]
    fn other_line_round_trips_for_consistent_combinations() {
        let mut consistent = 0;
        for line in all_other_lines() {
            let text = format_other_line(&line);
            if line.is_consistent() {
                consistent += 1;
                assert_eq!(parse_other_line(&text), Some(line), "{text}");
            } else {
                assert_eq!(parse_other_line(&text), None, "{text}");
            }
        }
        assert!(consistent > 0);
    }

    #[test]
    fn other_line_has_the_fixed_shape() {
        let line = OtherLine {
            serial: 5,
            first: PipelineOutcome::RejectedCudaC,
            retry: OtherRetry::Ran(PipelineOutcome::Ok),
            pipeline: PipelineOutcome::Ok,
        };
        assert_eq!(
            format_other_line(&line),
            "literal 5 group=other first=artifact-rejected:cuda-c retry=ok pipeline=ok"
        );
        for l in all_other_lines() {
            let text = format_other_line(&l);
            assert!(
                text.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b" =:-".contains(&b)),
                "{text}"
            );
        }
    }

    #[test]
    fn other_line_parse_rejects_malformed_text() {
        let good = "literal 3 group=other first=unsupported retry=ok pipeline=ok";
        assert!(parse_other_line(good).is_some());
        for bad in [
            "",
            "literal",
            "literal 0 group=other first=ok retry=none pipeline=ok",
            "literal 03 group=other first=ok retry=none pipeline=ok",
            "literal +3 group=other first=ok retry=none pipeline=ok",
            "literal 3 group=main first=ok retry=none pipeline=ok",
            "literal 3 group=hash-only first=ok retry=none pipeline=ok",
            "literal 3 group=other first=compile-error retry=ok pipeline=ok",
            "literal 3 group=other first=ok retry=none",
            "literal 3 group=other first=ok retry=none pipeline=ok extra=1",
            "literal 3 first=ok group=other retry=none pipeline=ok",
            "literal 3 group=other first=ok retry=none pipeline=ok ",
            "literal  3 group=other first=ok retry=none pipeline=ok",
            "literal 3 group=other first=unsupported retry=not-attempted pipeline=ok",
            "literal 3 group=other first=ok retry=ok pipeline=ok",
            "literal 3 group=other first=not-attempted retry=unavailable pipeline=not-attempted",
            "literal 3 group=other first=unsupported retry=none pipeline=unsupported",
            "literal 3 group=other first=unsupported retry=unavailable pipeline=ok",
        ] {
            assert_eq!(parse_other_line(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn output_line_dispatches_by_group() {
        let main = "literal 1 group=main first=ok retry=none pipeline=ok";
        let other = "literal 2 group=other first=ok retry=none pipeline=ok";
        assert!(matches!(parse_output_line(main), Some(OutputLine::Main(_))));
        assert!(matches!(
            parse_output_line(other),
            Some(OutputLine::Other(_))
        ));
        assert_eq!(parse_literal_line(other), None);
        assert_eq!(parse_other_line(main), None);
        assert_eq!(parse_output_line("literal 1 group=hash-only"), None);
    }

    #[test]
    fn attempt_other_skips_create_without_entry_or_utf8() {
        let mut calls = 0;
        for (entry, content) in [(None, &b"x"[..]), (Some("k"), &[0xff, 0xfe][..])] {
            let line = attempt_other(3, entry, content, Some("/d"), |_, _, _| {
                calls += 1;
                PipelineOutcome::Ok
            });
            assert_eq!(line.first, PipelineOutcome::NotAttempted);
            assert_eq!(line.retry, OtherRetry::None);
            assert_eq!(line.pipeline, PipelineOutcome::NotAttempted);
            assert!(line.is_consistent());
        }
        assert_eq!(calls, 0);
    }

    #[test]
    fn attempt_other_retries_once_only_after_a_failure() {
        // 1 回目が通る: 1 回だけ、探索先なし。
        let mut seen: Vec<Option<String>> = Vec::new();
        let line = attempt_other(1, Some("k"), b"x", Some("/d"), |_, _, inc| {
            seen.push(inc.map(str::to_string));
            PipelineOutcome::Ok
        });
        assert_eq!(seen, vec![None]);
        assert_eq!(line.retry, OtherRetry::None);
        assert!(line.is_consistent());

        // 1 回目が外れ、探索先がある: ちょうど 2 回で、2 回目も外れても 3 回目は無い。
        for second in [PipelineOutcome::Ok, PipelineOutcome::RejectedCudaC] {
            let mut seen: Vec<Option<String>> = Vec::new();
            let line = attempt_other(2, Some("k"), b"x", Some("/d"), |_, _, inc| {
                seen.push(inc.map(str::to_string));
                if seen.len() == 1 {
                    PipelineOutcome::RejectedOther
                } else {
                    second
                }
            });
            assert_eq!(seen, vec![None, Some("/d".to_string())]);
            assert_eq!(line.first, PipelineOutcome::RejectedOther);
            assert_eq!(line.retry, OtherRetry::Ran(second));
            assert_eq!(line.pipeline, second);
            assert!(line.is_consistent());
        }
    }

    #[test]
    fn attempt_other_without_a_search_dir_does_not_retry() {
        let mut calls = 0;
        let line = attempt_other(4, Some("k"), b"x", None, |_, _, inc| {
            calls += 1;
            assert_eq!(inc, None);
            PipelineOutcome::Unsupported
        });
        assert_eq!(calls, 1);
        assert_eq!(line.retry, OtherRetry::Unavailable);
        assert_eq!(line.pipeline, PipelineOutcome::Unsupported);
        assert!(line.is_consistent());
    }

    fn lit(name: &str, entry: Option<&str>) -> MatchedLiteral {
        MatchedLiteral {
            line: 1,
            path: "p".into(),
            name: name.into(),
            entry: entry.map(String::from),
            content: Vec::new(),
            group: LiteralGroup::Main,
        }
    }

    fn i32s(x: i32) -> Vec<u8> {
        x.to_ne_bytes().to_vec()
    }

    #[test]
    fn kernel_entry_names_are_fixed() {
        assert_eq!(GEMM_NAIVE_ENTRY, "gemm_naive_f32");
        assert_eq!(GEMM_TILED_ENTRY, "gemm_tiled_f32");
        assert_eq!(EW_ADD_ENTRY, "ew_add_f32");
        assert_eq!(EW_RELU_ENTRY, "ew_relu_f32");
    }

    #[test]
    fn naive_gemm_launch_shape() {
        let l = gemm_naive_launch(37, 53, 41).expect("launch");
        assert_eq!(l.groups, [3, 3, 1]);
        assert_eq!(l.threads, [16, 16, 1]);
        assert_eq!(l.layout, vec![0, 1, 2, 3, 4, 5]);
        assert_eq!(
            l.constants,
            vec![(3, i32s(37)), (4, i32s(41)), (5, i32s(53))]
        );
        assert_eq!(
            gemm_naive_launch(512, 512, 512).unwrap().groups,
            [32, 32, 1]
        );
        // x が列（n）、y が行（m）。
        assert_eq!(gemm_naive_launch(16, 1, 17).unwrap().groups, [2, 1, 1]);
    }

    #[test]
    fn tiled_gemm_launch_shape() {
        let l = gemm_tiled_launch(37, 53, 41).expect("launch");
        assert_eq!(l.groups, [1, 1, 1]);
        assert_eq!(l.threads, [16, 16, 1]);
        assert_eq!(
            l.constants,
            gemm_naive_launch(37, 53, 41).unwrap().constants
        );
        assert_eq!(gemm_tiled_launch(512, 512, 512).unwrap().groups, [8, 8, 1]);
        assert_eq!(gemm_tiled_launch(64, 1, 65).unwrap().groups, [2, 1, 1]);
        assert_eq!(gemm_tiled_launch(65, 1, 64).unwrap().groups, [1, 2, 1]);
    }

    #[test]
    fn elementwise_launch_shape() {
        let add = elementwise_launch(1517, 3).expect("launch");
        assert_eq!(add.groups, [6, 1, 1]);
        assert_eq!(add.threads, [256, 1, 1]);
        assert_eq!(add.layout, vec![0, 1, 2, 3]);
        assert_eq!(add.constants, vec![(3, i32s(1517))]);
        let relu = elementwise_launch(1517, 2).expect("launch");
        assert_eq!(relu.layout, vec![0, 1, 2]);
        assert_eq!(relu.constants, vec![(2, i32s(1517))]);
        assert_eq!(elementwise_launch(256, 3).unwrap().groups, [1, 1, 1]);
        assert_eq!(elementwise_launch(257, 3).unwrap().groups, [2, 1, 1]);
    }

    #[test]
    fn launch_rejects_overflow_and_empty_grids() {
        let big = i32::MAX as usize + 1;
        for r in [
            gemm_naive_launch(big, 1, 1),
            gemm_naive_launch(1, big, 1),
            gemm_naive_launch(1, 1, big),
            gemm_tiled_launch(big, 1, 1),
            gemm_tiled_launch(1, big, 1),
            gemm_tiled_launch(1, 1, big),
            elementwise_launch(big, 3),
        ] {
            assert_eq!(r, Err(LaunchError::SizeOverflow));
        }
        assert!(gemm_naive_launch(i32::MAX as usize, 1, 1).is_ok());
        assert!(elementwise_launch(i32::MAX as usize, 3).is_ok());
        assert_eq!(gemm_naive_launch(0, 1, 1), Err(LaunchError::ZeroGrid));
        assert_eq!(gemm_tiled_launch(1, 1, 0), Err(LaunchError::ZeroGrid));
        assert_eq!(elementwise_launch(0, 2), Err(LaunchError::ZeroGrid));
        assert!(gemm_naive_launch(1, 0, 1).is_ok());
    }

    #[test]
    fn launch_constants_are_four_bytes() {
        for l in [
            gemm_naive_launch(3, 4, 5).unwrap(),
            gemm_tiled_launch(3, 4, 5).unwrap(),
            elementwise_launch(9, 3).unwrap(),
            elementwise_launch(9, 2).unwrap(),
        ] {
            assert!(l.constants.iter().all(|(_, b)| b.len() == 4));
        }
    }

    #[test]
    fn lookup_errors_have_fixed_messages() {
        for text in [
            LaunchError::SizeOverflow.to_string(),
            LaunchError::ZeroGrid.to_string(),
            EntryLookupError::Missing.to_string(),
            EntryLookupError::Ambiguous.to_string(),
        ] {
            assert!(!text.is_empty());
            assert!(!text.chars().any(|c| c.is_ascii_digit()));
        }
    }

    #[test]
    fn find_by_entry_uses_the_entry_only() {
        let list = [
            lit("A", Some("k1")),
            lit("k2", Some("other")),
            lit("k2", None),
        ];
        assert_eq!(find_by_entry(&list, "k1").unwrap().name, "A");
        assert_eq!(find_by_entry(&list, "k2"), Err(EntryLookupError::Missing));
        let dup = [lit("A", Some("k1")), lit("B", Some("k1"))];
        assert_eq!(find_by_entry(&dup, "k1"), Err(EntryLookupError::Ambiguous));
    }

    #[test]
    fn select_kernels_reports_the_missing_position() {
        let full = [
            lit("a", Some(GEMM_NAIVE_ENTRY)),
            lit("b", Some(GEMM_TILED_ENTRY)),
            lit("c", Some(EW_ADD_ENTRY)),
            lit("d", Some(EW_RELU_ENTRY)),
        ];
        let picked = select_kernels(&full).expect("all four");
        assert_eq!(picked.map(|m| m.name.as_str()), ["a", "b", "c", "d"]);
        for missing in 0..4 {
            let mut list = full.to_vec();
            list.remove(missing);
            assert_eq!(
                select_kernels(&list).err(),
                Some((missing, EntryLookupError::Missing))
            );
        }
    }

    fn marks(f: usize, c: usize, r: usize) -> AssemblyMarks {
        AssemblyMarks {
            format: f,
            concat: c,
            render: r,
        }
    }

    // 組み立ての印の数え上げ（TASK-527）。
    #[test]
    fn marks_count_the_three_kinds() {
        let src = b"let a = std::format!(\"x\"); let b = concat!(\"a\", \"b\"); let c = format !(\"y\");\n\
                    let d = render_x(1); let e = obj.render_y(2); let f = render_z::<T>(3);";
        assert_eq!(count_assembly_marks(src), marks(2, 1, 3));
    }

    #[test]
    fn marks_see_through_comments_before_the_next_token() {
        let src = b"let a = format /* c */!(\"x\"); let b = concat // c\n!(\"y\");\n\
                    let c = render_x /* c */(1); let d = render_y /* c */::<T>(2);\
                    let e = render_p:: <T>(3); let f = render_q::/* c */<T>(4);";
        assert_eq!(count_assembly_marks(src), marks(1, 1, 4));
    }

    #[test]
    fn marks_skip_definitions_and_other_names() {
        let src = b"fn render_x(a: u8) {} pub fn  render_y<T>() {}\n\
                    if format != 1 {} let g = format_args!(\"z\"); let h = concatcp!(a, b); write!(f, \"\");\n\
                    let p = render_value; let q = other_render_x(1);";
        assert_eq!(count_assembly_marks(src), AssemblyMarks::default());
    }

    #[test]
    fn marks_count_turbofish_only_when_called() {
        let src = b"let f = render_x::<T>; let g = render_y::<Vec<T>> /* c */ (1); let h = render_z::<fn() -> u8>();";
        assert_eq!(count_assembly_marks(src), marks(0, 0, 2));
    }

    #[test]
    fn marks_turbofish_skips_comments_inside_type_args() {
        let src = b"render_x::<T /* > */>(); render_y::<T // >\n>();";
        assert_eq!(count_assembly_marks(src), marks(0, 0, 2));
    }

    #[test]
    fn marks_turbofish_skips_string_and_char_literals() {
        let src =
            b"render_x::<{ \">\" .len() }>(); render_y::<{ '<' as usize }>(); render_z::<\"<\">();";
        assert_eq!(count_assembly_marks(src), marks(0, 0, 3));
        // 閉じない型引数に `>` が文字列の中にしか無ければ数えない。
        assert_eq!(
            count_assembly_marks(b"render_x::<\">\" ;"),
            AssemblyMarks::default()
        );
    }

    #[test]
    fn marks_turbofish_skips_raw_strings() {
        let src = b"render_x::<{ r#\"a\" > b\"#.len() }>();";
        assert_eq!(count_assembly_marks(src), marks(0, 0, 1));
    }

    #[test]
    fn marks_turbofish_ignores_operators_inside_braces() {
        let src = b"render_x::<{ 1 << 2 }>(); render_y::<{ 8 >> 1 }>(); render_z::<{ 1 < 2 }>(); render_w::<Vec<{ 1 << 2 }>>();";
        assert_eq!(count_assembly_marks(src), marks(0, 0, 4));
        // 波括弧の演算子を深さに数えて閉じを取り違えない: 関数参照は数えない。
        assert_eq!(
            count_assembly_marks(b"let f = render_x::<{ 1 << 2 }>; g(1);"),
            AssemblyMarks::default()
        );
    }

    #[test]
    fn marks_treat_raw_identifiers_as_one_token() {
        let defs = b"fn r#render_x() {} pub fn r#render_y<T>() {}";
        assert_eq!(count_assembly_marks(defs), AssemblyMarks::default());
        let calls = b"let a = r#render_x(1); let b = r#render_y::<T>(2);";
        assert_eq!(count_assembly_marks(calls), marks(0, 0, 2));
    }

    #[test]
    fn marks_skip_comments_strings_and_raw_strings() {
        let src = b"// format!(a)\n/* concat!(b) */ let a = \"format!(c) render_a(1)\";\n\
                    let b = r#\"render_a( format!(d) \"#; let c = b\"concat!(e)\"; let d = '\"'; let e = format!(f);";
        assert_eq!(count_assembly_marks(src), marks(1, 0, 0));
    }

    #[test]
    fn marks_do_not_panic_on_empty_or_truncated_input() {
        assert_eq!(count_assembly_marks(b""), AssemblyMarks::default());
        for src in [
            &b"format"[..],
            b"format!",
            b"concat !",
            b"render_a",
            b"render_a:",
            b"render_a::",
            b"\"format!(",
            b"r#\"render_a(",
            b"/* format!(",
            b"'",
        ] {
            let _ = count_assembly_marks(src);
        }
        assert_eq!(count_assembly_marks(b"render_a("), marks(0, 0, 1));
        assert_eq!(
            count_assembly_marks(b"render_a::<"),
            AssemblyMarks::default()
        );
        assert_eq!(
            count_assembly_marks(b"render_a::<T>"),
            AssemblyMarks::default()
        );
    }

    // 名前の出現数の数え上げ。
    #[test]
    fn name_refs_exclude_the_definition_only() {
        let def: &[u8] = b"const X_BODY: &str = r\"a\";";
        assert_eq!(count_name_refs(&[def], "X_BODY"), 0);
        let more: &[u8] = b"const X_BODY: &str = r\"a\"; let t = X_BODY; // X_BODY";
        assert_eq!(count_name_refs(&[more], "X_BODY"), 2);
        let tpl: &[u8] = b"const U: &str = \"{X_BODY}\";";
        assert_eq!(count_name_refs(&[def, tpl], "X_BODY"), 1);
        let same: &[u8] = b"const X_BODY: &str = r\"b\";";
        assert_eq!(count_name_refs(&[def, same], "X_BODY"), 1);
    }

    #[test]
    fn name_refs_need_word_boundaries() {
        let src: &[u8] =
            b"const X_BODY: &str = r\"a\"; const AX_BODY: u8 = 0; const X_BODY_2: u8 = 1;";
        assert_eq!(count_name_refs(&[src], "X_BODY"), 0);
        assert_eq!(count_name_refs(&[b"X_BODY"], "X_BODY"), 0);
        assert_eq!(count_name_refs(&[b"{X_BODY}(X_BODY)"], "X_BODY"), 1);
    }

    #[test]
    fn name_refs_of_an_empty_name_or_input_are_zero() {
        assert_eq!(count_name_refs(&[b"abc"], ""), 0);
        assert_eq!(count_name_refs(&[], "A"), 0);
        assert_eq!(count_name_refs(&[b""], "A"), 0);
    }

    fn matched_for(tmp: &Tmp, files: &[(&str, &str)]) -> Vec<MatchedLiteral> {
        let mut text = String::new();
        for (path, src) in files {
            tmp.write(path, src.as_bytes());
        }
        for (path, src) in files {
            for lit in extract_raw_str_literals(src.as_bytes()) {
                let entry = if lit.name.ends_with("_BODY") {
                    "-"
                } else {
                    "k"
                };
                text.push_str(&line(path, lit.name, lit.content, entry));
                text.push('\n');
            }
        }
        let entries = parse(&text).expect("list");
        verify_literals(&tmp.0, &entries).expect("verify")
    }

    #[test]
    fn report_counts_files_in_order_and_refs_by_serial() {
        let tmp = Tmp::new("report");
        let a = "const K1: &str = r\"x\";\nconst A_BODY: &str = r\"y\";\nfn f() { let _ = format!(\"{}\", A_BODY); }\n";
        let b = "const B_BODY: &str = r\"z\";\nfn g() { render_a(1); concat!(\"a\"); }\n";
        let matched = matched_for(&tmp, &[("p/a.rs", a), ("p/b.rs", b)]);
        assert_eq!(matched.len(), 3);
        let report = assembly_report(&tmp.0, &matched).expect("report");
        assert_eq!(report.files, vec![marks(1, 0, 0), marks(0, 1, 1)]);
        assert_eq!(report.refs, vec![(2, 1), (3, 0)]);
    }

    #[test]
    fn report_fails_on_an_unreadable_path_with_its_first_line() {
        let tmp = Tmp::new("report-missing");
        let matched = matched_for(&tmp, &[("a.rs", "const K: &str = r\"x\";")]);
        let mut broken = matched.clone();
        let mut gone = matched[0].clone();
        gone.path = "gone.rs".to_owned();
        gone.line = 7;
        broken.push(gone.clone());
        gone.line = 9;
        broken.push(gone);
        assert_eq!(
            assembly_report(&tmp.0, &broken),
            Err(MatchError::Source {
                line: 7,
                error: SourceError::Unreadable
            })
        );
    }

    // 出力の行の書式。
    fn is_closed_charset(text: &str) -> bool {
        text.bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b' ' | b'=' | b'-'))
    }

    #[test]
    fn assembly_lines_round_trip() {
        for m in [marks(0, 0, 0), marks(3, 12, 405)] {
            let text = format_assembly_file_line(2, &m);
            assert_eq!(parse_assembly_file_line(&text), Some((2, m)));
        }
        for refs in [0, 1, 99] {
            let text = format_assembly_ref_line(5, refs);
            assert_eq!(parse_assembly_ref_line(&text), Some((5, refs)));
        }
    }

    #[test]
    fn assembly_lines_have_a_fixed_shape() {
        assert_eq!(
            format_assembly_file_line(1, &marks(2, 3, 4)),
            "assembly-file 1 format=2 concat=3 render=4"
        );
        assert_eq!(format_assembly_ref_line(7, 0), "assembly-ref 7 refs=0");
        assert_eq!(
            ASSEMBLY_NOT_RUN_LINE,
            "assembly-kernels run=no reason=not-mechanically-reproducible"
        );
        assert!(ASSEMBLY_NOT_RUN_LINE.contains("not-mechanically-reproducible"));
        for text in [
            ASSEMBLY_NOT_RUN_LINE.to_owned(),
            format_assembly_file_line(10, &marks(1, 2, 3)),
            format_assembly_ref_line(10, 4),
        ] {
            assert!(is_closed_charset(&text), "{text}");
        }
    }

    #[test]
    fn assembly_lines_reject_malformed_input() {
        for bad in [
            "",
            "assembly-file",
            "assembly-file 0 format=0 concat=0 render=0",
            "assembly-file 01 format=0 concat=0 render=0",
            "assembly-file 1 format=00 concat=0 render=0",
            "assembly-file 1 format=+1 concat=0 render=0",
            "assembly-file 1 format=-1 concat=0 render=0",
            "assembly-file 1 format=0 concat=0",
            "assembly-file 1 concat=0 format=0 render=0",
            "assembly-file 1 format=0 concat=0 render=0 x=1",
            "assembly-file 1  format=0 concat=0 render=0",
            "assembly-file 1 format=0 concat=0 render=0 ",
        ] {
            assert_eq!(parse_assembly_file_line(bad), None, "{bad}");
        }
        for bad in [
            "",
            "assembly-ref",
            "assembly-ref 0 refs=1",
            "assembly-ref 1 refs=01",
            "assembly-ref 1 refs=-1",
            "assembly-ref 1",
            "assembly-ref 1 refs=1 x=1",
            "assembly-ref 1 count=1",
        ] {
            assert_eq!(parse_assembly_ref_line(bad), None, "{bad}");
        }
    }

    #[test]
    fn assembly_lines_are_not_accepted_by_the_other_parsers() {
        let lines = [
            ASSEMBLY_NOT_RUN_LINE.to_owned(),
            format_assembly_file_line(1, &marks(1, 2, 3)),
            format_assembly_ref_line(1, 2),
        ];
        for text in &lines {
            assert!(parse_literal_line(text).is_none(), "{text}");
            assert!(parse_other_line(text).is_none(), "{text}");
            assert!(parse_output_line(text).is_none(), "{text}");
            assert!(parse_group_counts(text).is_none(), "{text}");
            assert!(parse_assembly_file_line(text).is_some() == text.starts_with("assembly-file"));
            assert!(parse_assembly_ref_line(text).is_some() == text.starts_with("assembly-ref"));
        }
    }
}

/// 主の群を NVRTC で PTX にして `Ptx` のパイプラインを作る試験と、別の群を `CudaCWithOptions` で作る試験（device の要る試験）。
#[cfg(all(feature = "backend-cuda", feature = "native-blocking-wait"))]
mod device {
    use std::ffi::OsStr;
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::time::Duration;

    use cudarc::nvrtc::{CompileOptions, compile_ptx_with_opts};
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
    };
    use fandhe_silicon_core::execution::{BindingLayout, CudaCOptions, PipelineInput};

    use super::{
        ASSEMBLY_NOT_RUN_LINE, CompileOutcome, DIR_ENV, EW_ADD_ENTRY, EW_RELU_ENTRY, EnvValueError,
        GEMM_NAIVE_ENTRY, GEMM_TILED_ENTRY, InputError, KernelLaunch, LIST_ENV, LineGroup,
        LiteralGroup, LiteralLine, MatchedLiteral, PipelineOutcome, RetryOutcome, assembly_report,
        attempt_other, count_groups, elementwise_launch, format_assembly_file_line,
        format_assembly_ref_line, format_group_counts, format_literal_line, format_other_line,
        gemm_naive_launch, gemm_tiled_launch, literal_inputs_from_values, pipeline_outcome,
        read_literal_list, select_kernels, verify_literals,
    };
    use crate::backend_cuda::CudaDeviceProvider;
    use crate::cuda_coopmat_device_tests::{
        INCLUDE_DIR_ENV, IncludeDirError, include_dir_from_value,
    };
    use crate::cuda_ptx_device_tests::NVRTC_OPTIONS;
    use crate::dispatch_flow::{StageKernel, StageLaunch, run_gemm_add_relu};
    use crate::dispatch_flow_cases::{addend, flow_reference, flow_verdict};
    use fandhe_silicon_core::parity::gemm_inputs::{GemmGateRow, GemmInputsF32, generate_f32};
    use fandhe_silicon_core::test_frame::Verdict;

    /// 試験の本体の上限。件数が多く、1 件で最大 2 回コンパイルする。
    const LIMIT: Duration = Duration::from_secs(1800);

    /// `body` を別のスレッドで流し、`limit` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
    fn within(limit: Duration, body: impl FnOnce() + Send + 'static) {
        let (sender, receiver) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            body();
            let _ = sender.send(());
        });
        match receiver.recv_timeout(limit) {
            Ok(()) => {
                let _ = handle.join();
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Err(payload) = handle.join() {
                    std::panic::resume_unwind(payload);
                }
                panic!("the test body ended without reporting");
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                panic!("the test body did not end within {limit:?}")
            }
        }
    }

    /// 1 回目のオプション。アーキテクチャの指定の 1 要素だけ。
    fn arch_options() -> Vec<String> {
        NVRTC_OPTIONS
            .iter()
            .filter(|o| o.starts_with("--gpu-architecture="))
            .map(|o| (*o).to_string())
            .collect()
    }

    fn first_options() -> CompileOptions {
        CompileOptions {
            options: arch_options(),
            ..CompileOptions::default()
        }
    }

    fn retry_options(dir: &str) -> CompileOptions {
        CompileOptions {
            include_paths: vec![dir.to_string()],
            ..first_options()
        }
    }

    /// 中身を NVRTC で PTX にする。失敗は種類だけを返し、ログ・オプションは捨てる。
    fn compile(content: &[u8], options: CompileOptions) -> Result<String, CompileOutcome> {
        let Ok(text) = std::str::from_utf8(content) else {
            return Err(CompileOutcome::NotUtf8);
        };
        // NVRTC の入口は NUL を含む入力で panic するので、呼ぶ前に照らす。
        if content.contains(&0) {
            return Err(CompileOutcome::NulByte);
        }
        match compile_ptx_with_opts(text, options) {
            Ok(ptx) => Ok(ptx.to_src()),
            Err(cudarc::nvrtc::CompileError::CompileError { .. }) => {
                Err(CompileOutcome::CompileError)
            }
            Err(_) => Err(CompileOutcome::Other),
        }
    }

    /// 探索先の値の検査の失敗。値は持たない。
    #[derive(Debug, PartialEq, Eq)]
    enum SearchDirError {
        Invalid,
        NotADirectory,
    }

    /// 環境変数の値から再試行の探索先を決める。無い・空は `None`、あって不正なら失敗。
    fn search_dir(value: Option<&OsStr>) -> Result<Option<String>, SearchDirError> {
        match include_dir_from_value(value) {
            Ok(dir) if std::fs::metadata(&dir).is_ok_and(|m| m.is_dir()) => Ok(Some(dir)),
            Ok(_) => Err(SearchDirError::NotADirectory),
            Err(IncludeDirError::Missing) => Ok(None),
            Err(_) => Err(SearchDirError::Invalid),
        }
    }

    /// 環境変数の 2 つの入力を検査し、一覧と読み取り元を照らした結果と再試行の探索先を返す。失敗は device を作る前の panic。
    fn load_inputs() -> (Vec<MatchedLiteral>, Option<String>) {
        let inputs = literal_inputs_from_values(
            std::env::var_os(LIST_ENV).as_deref(),
            std::env::var_os(DIR_ENV).as_deref(),
        )
        .unwrap_or_else(|e| {
            let (which, why) = match e {
                InputError::List(w) => ("list", w),
                InputError::Dir(w) => ("dir", w),
            };
            let why = match why {
                EnvValueError::Missing => "missing",
                EnvValueError::Empty => "empty",
                EnvValueError::NotAbsolute => "not-absolute",
            };
            panic!("literal input: {which} {why}")
        });
        let entries = read_literal_list(&inputs.list).unwrap_or_else(|e| panic!("{e}"));
        let matched = verify_literals(&inputs.dir, &entries).unwrap_or_else(|e| panic!("{e}"));
        let dir = search_dir(std::env::var_os(INCLUDE_DIR_ENV).as_deref())
            .unwrap_or_else(|e| panic!("include dir: {e:?}"));
        (matched, dir)
    }

    /// 環境変数の 2 つの入力を検査し、一覧と読み取り元を照らした結果と読み取り元のディレクトリを返す。
    /// 失敗は device を作る前の panic で、文言は `load_inputs` と同じ固定の語。
    fn load_matched() -> (Vec<MatchedLiteral>, PathBuf) {
        let inputs = literal_inputs_from_values(
            std::env::var_os(LIST_ENV).as_deref(),
            std::env::var_os(DIR_ENV).as_deref(),
        )
        .unwrap_or_else(|e| {
            let (which, why) = match e {
                InputError::List(w) => ("list", w),
                InputError::Dir(w) => ("dir", w),
            };
            let why = match why {
                EnvValueError::Missing => "missing",
                EnvValueError::Empty => "empty",
                EnvValueError::NotAbsolute => "not-absolute",
            };
            panic!("literal input: {which} {why}")
        });
        let entries = read_literal_list(&inputs.list).unwrap_or_else(|e| panic!("{e}"));
        let matched = verify_literals(&inputs.dir, &entries).unwrap_or_else(|e| panic!("{e}"));
        (matched, inputs.dir)
    }

    // 組み立てに依るカーネルは実施せず、印と名前の出現数を固定の行で出す。device は開かない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn assembly_built_literals_are_not_run_and_marks_are_counted() {
        within(LIMIT, || {
            let (matched, dir) = load_matched();
            let report = assembly_report(&dir, &matched).unwrap_or_else(|e| panic!("{e}"));
            println!("{ASSEMBLY_NOT_RUN_LINE}");
            for (index, marks) in report.files.iter().enumerate() {
                println!("{}", format_assembly_file_line(index + 1, marks));
            }
            for (serial, refs) in &report.refs {
                println!("{}", format_assembly_ref_line(*serial, *refs));
            }
            println!("{}", format_group_counts(&count_groups(&matched)));
        });
    }

    /// CUDA の device を 1 つ作る（ComputeOnly・ProductIndependent）。
    fn open_device() -> Box<dyn Device> {
        match CudaDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Cuda,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        }) {
            Ok(device) => device,
            Err(e) => panic!(
                "device request failed: kind={}",
                pipeline_outcome(&e).as_str()
            ),
        }
    }

    // 1 回目のオプションは、アーキテクチャの指定の 1 要素だけ。
    #[test]
    fn first_options_hold_only_the_architecture() {
        let options = arch_options();
        assert_eq!(options.len(), 1);
        assert!(options[0].starts_with("--gpu-architecture="));
        let first = first_options();
        assert_eq!(first.options, options);
        assert!(first.include_paths.is_empty());
        assert_eq!(first.use_fast_math, None);
        assert_eq!(first.fmad, None);
        assert_eq!(retry_options("/x").include_paths, vec!["/x".to_string()]);
        assert_eq!(retry_options("/x").options, options);
    }

    // 探索先の値は、無い・空は再試行なし、不正は失敗、ディレクトリは採る。
    #[test]
    fn search_dir_follows_the_value() {
        assert_eq!(search_dir(None), Ok(None));
        assert_eq!(search_dir(Some(OsStr::new(""))), Ok(None));
        assert_eq!(
            search_dir(Some(OsStr::new("relative"))),
            Err(SearchDirError::Invalid)
        );
        assert_eq!(search_dir(Some(OsStr::new("/"))), Ok(Some("/".to_string())));
        assert_eq!(
            search_dir(Some(OsStr::new("/nonexistent-literal-search-dir"))),
            Err(SearchDirError::NotADirectory)
        );
    }

    // NUL と UTF-8 でない入力は NVRTC を呼ぶ前に種類で返る。
    #[test]
    fn compile_rejects_bad_bytes_before_calling_nvrtc() {
        assert_eq!(
            compile(b"a\0b", first_options()),
            Err(CompileOutcome::NulByte)
        );
        assert_eq!(
            compile(&[0xff, 0xfe], first_options()),
            Err(CompileOutcome::NotUtf8)
        );
    }

    // 主の群の全件が、1 回目か再試行で PTX になり、`Ptx` のパイプラインを作れる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn main_group_literals_create_ptx_pipelines() {
        within(LIMIT, || {
            let (matched, dir) = load_inputs();

            let device = open_device();
            let Some(compute) = device.compute() else {
                panic!("the device has no compute port");
            };
            let mut failed: Vec<usize> = Vec::new();
            for (index, m) in matched.iter().enumerate() {
                if m.group != LiteralGroup::Main {
                    continue;
                }
                let Some(entry) = m.entry.as_deref() else {
                    panic!("a main-group literal has no entry name");
                };
                let mut ptx = None;
                let first = match compile(&m.content, first_options()) {
                    Ok(p) => {
                        ptx = Some(p);
                        CompileOutcome::Ok
                    }
                    Err(outcome) => outcome,
                };
                let retry = if first == CompileOutcome::Ok {
                    RetryOutcome::None
                } else if let Some(dir) = dir.as_deref() {
                    match compile(&m.content, retry_options(dir)) {
                        Ok(p) => {
                            ptx = Some(p);
                            RetryOutcome::Ran(CompileOutcome::Ok)
                        }
                        Err(outcome) => RetryOutcome::Ran(outcome),
                    }
                } else {
                    RetryOutcome::Unavailable
                };
                let pipeline = match &ptx {
                    None => PipelineOutcome::NotAttempted,
                    Some(source) => match compute.create_pipeline(
                        PipelineInput::Ptx {
                            source,
                            entry_point: entry,
                        },
                        &BindingLayout::new(vec![]),
                    ) {
                        Ok(_) => PipelineOutcome::Ok,
                        Err(e) => pipeline_outcome(&e),
                    },
                };
                let line = LiteralLine {
                    serial: index + 1,
                    group: LineGroup::Main,
                    first,
                    retry,
                    pipeline,
                };
                println!("{}", format_literal_line(&line));
                if pipeline != PipelineOutcome::Ok {
                    failed.push(index + 1);
                }
            }
            println!("{}", format_group_counts(&count_groups(&matched)));
            assert!(
                failed.is_empty(),
                "main-group literals without a PTX pipeline: count={} serials={}",
                failed.len(),
                failed
                    .iter()
                    .map(usize::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            );
        });
    }

    // 別の群の各件を、オプション付きの CUDA C の口で作り、結果を固定の語の行で出す。
    // 作成が通るか通らないかは失敗にしない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn other_group_literals_go_through_cuda_c_with_options() {
        within(LIMIT, || {
            let (matched, dir) = load_inputs();
            let device = open_device();
            let Some(compute) = device.compute() else {
                panic!("the device has no compute port");
            };
            for (index, m) in matched.iter().enumerate() {
                if m.group != LiteralGroup::Other {
                    continue;
                }
                let serial = index + 1;
                let line = attempt_other(
                    serial,
                    m.entry.as_deref(),
                    &m.content,
                    dir.as_deref(),
                    |source, entry, include| {
                        let paths: Vec<&str> = include.into_iter().collect();
                        match compute.create_pipeline(
                            PipelineInput::CudaCWithOptions {
                                source,
                                entry_point: entry,
                                options: CudaCOptions::new().with_include_paths(&paths),
                            },
                            &BindingLayout::new(vec![]),
                        ) {
                            Ok(_) => PipelineOutcome::Ok,
                            Err(e) => pipeline_outcome(&e),
                        }
                    },
                );
                println!("{}", format_other_line(&line));
                assert!(line.is_consistent(), "inconsistent line: serial={serial}");
            }
            println!("{}", format_group_counts(&count_groups(&matched)));
        });
    }

    /// 1 本の入口を PTX にする。1 回目で外れたときだけ、探索先があれば 1 回再試行する。
    fn compile_kernel(index: usize, m: &MatchedLiteral, dir: Option<&str>) -> String {
        let outcome = match compile(&m.content, first_options()) {
            Ok(ptx) => return ptx,
            Err(first) => match dir {
                Some(dir) => match compile(&m.content, retry_options(dir)) {
                    Ok(ptx) => return ptx,
                    Err(retry) => retry,
                },
                None => first,
            },
        };
        panic!("kernel {index} did not compile: kind={}", outcome.as_str())
    }

    fn stage<'a>(ptx: &'a str, entry: &'a str, launch: &'a KernelLaunch) -> StageKernel<'a> {
        StageKernel {
            input: PipelineInput::Ptx {
                source: ptx,
                entry_point: entry,
            },
            launch: StageLaunch {
                layout: &launch.layout,
                constants: &launch.constants,
                groups: launch.groups,
                threads: launch.threads,
                threadgroup_memory: None,
            },
        }
    }

    /// 一覧から 4 本を引き、GEMM の 1 本と加算・Relu を PTX で投入して CPU の参照と比べる。
    fn run_flow_case(tiled: bool) {
        let (matched, dir) = load_inputs();
        let kernels = select_kernels(&matched)
            .unwrap_or_else(|(i, e)| panic!("kernel {i} lookup failed: {e}"));
        let gemm_index = usize::from(tiled);
        let gemm_entry = if tiled {
            GEMM_TILED_ENTRY
        } else {
            GEMM_NAIVE_ENTRY
        };
        let gemm_ptx = compile_kernel(gemm_index, kernels[gemm_index], dir.as_deref());
        let add_ptx = compile_kernel(2, kernels[2], dir.as_deref());
        let relu_ptx = compile_kernel(3, kernels[3], dir.as_deref());

        struct Prepared {
            name: &'static str,
            inputs: GemmInputsF32,
            second: Vec<f32>,
            expected: crate::dispatch_flow_cases::FlowOutputs,
            gemm: KernelLaunch,
            add: KernelLaunch,
            relu: KernelLaunch,
        }
        let mut rows = Vec::new();
        for row in [GemmGateRow::Odd37x41x53, GemmGateRow::Sq512] {
            let (m, k, n) = (row.m(), row.k(), row.n());
            let inputs = generate_f32(row).expect("inputs");
            let numel = m.checked_mul(n).expect("numel");
            let second = addend(numel).expect("addend");
            let expected =
                flow_reference(inputs.a(), inputs.b(), m, k, n, &second).expect("reference");
            let gemm = if tiled {
                gemm_tiled_launch(m, k, n)
            } else {
                gemm_naive_launch(m, k, n)
            }
            .unwrap_or_else(|e| panic!("launch: {e}"));
            rows.push(Prepared {
                name: row.name(),
                inputs,
                second,
                expected,
                gemm,
                add: elementwise_launch(numel, 3).unwrap_or_else(|e| panic!("launch: {e}")),
                relu: elementwise_launch(numel, 2).unwrap_or_else(|e| panic!("launch: {e}")),
            });
        }

        let device = open_device();
        for r in &rows {
            let got = run_gemm_add_relu(
                &*device,
                [
                    stage(&gemm_ptx, gemm_entry, &r.gemm),
                    stage(&add_ptx, EW_ADD_ENTRY, &r.add),
                    stage(&relu_ptx, EW_RELU_ENTRY, &r.relu),
                ],
                r.inputs.a(),
                r.inputs.b(),
                &r.second,
            )
            .unwrap_or_else(|e| panic!("flow failed: {e}"));
            let shape = format!("{}-{}", r.name, if tiled { "tiled" } else { "naive" });
            assert_eq!(
                flow_verdict(&shape, &r.expected, &got),
                Verdict::Match,
                "output differs from the CPU reference: shape={shape}"
            );
        }
    }

    // naive の GEMM・加算・Relu の 3 本を PTX で投入して CPU の参照と比べる（TASK-527）。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn naive_gemm_add_relu_literals_match_the_cpu_reference() {
        within(LIMIT, || run_flow_case(false));
    }

    // tiled の GEMM・加算・Relu の 3 本を PTX で投入して CPU の参照と比べる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn tiled_gemm_add_relu_literals_match_the_cpu_reference() {
        within(LIMIT, || run_flow_case(true));
    }
}
