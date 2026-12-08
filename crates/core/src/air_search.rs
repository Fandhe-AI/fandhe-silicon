//! Metal の中間表現（LLVM IR のテキスト）を関数ごとに分け、名前つきのパターンの呼び出しを数える純粋関数の置き場。
//!
//! 入力は文字列とパターンの列だけで、ファイル・環境変数・device は読まない。
//! 解釈できない入力は `Err` で返し、件数 0 の `Ok` と区別する。
//!
//! feature `test-support` の裏にだけあり、試験が使う。製品の経路からは使わない。
//! ポインタ: `docs/spec/05-tasks.md` の TASK-937。

use std::fmt;

/// 名前つきのパターン。本文の中の `@` で始まる識別子が `symbol` と等しいか `symbol.` で始まる呼び出しを 1 件と数える。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AirPattern {
    /// 結果で引くための名前。1 回の [`search`] の中で重複しない。
    pub id: &'static str,
    /// 数える識別子（`@` を除く）。
    pub symbol: &'static str,
}

/// f16 の積和のパターン。
pub const F16_FMA_PATTERN: AirPattern = AirPattern {
    id: "f16-fma",
    symbol: "air.fma.f16",
};

/// u32 の subgroup の総和のパターン（型の接尾辞まで含めて区別する）。
pub const SUBGROUP_SUM_U32_PATTERN: AirPattern = AirPattern {
    id: "subgroup-sum-u32",
    symbol: "air.simd_sum.u.i32",
};

/// f32 の subgroup の総和のパターン。
pub const SUBGROUP_SUM_F32_PATTERN: AirPattern = AirPattern {
    id: "subgroup-sum-f32",
    symbol: "air.simd_sum.f32",
};

/// f32 の atomic の加算のパターン。
pub const ATOMIC_ADD_PATTERN: AirPattern = AirPattern {
    id: "atomic-add",
    symbol: "air.atomic.global.add.f32",
};

/// 4 操作のパターン。順は f16 の積和・u32 の総和・f32 の総和・atomic の加算。
pub const OP_PATTERNS: [AirPattern; 4] = [
    F16_FMA_PATTERN,
    SUBGROUP_SUM_U32_PATTERN,
    SUBGROUP_SUM_F32_PATTERN,
    ATOMIC_ADD_PATTERN,
];

/// `Err` の種類。`as_str()` と `Display` は固定の英語の文言で、入力の値を含まない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AirSearchError {
    /// 空白だけを含む空の入力。
    EmptyInput,
    /// `define` の行が 1 つも無い。
    NoDefine,
    /// `define` の行が `{` で終わらない。
    DefineNotOpened,
    /// `define` の行に関数の名前が無い。
    MissingFunctionName,
    /// 本文が閉じないまま入力が終わる、または本文の中で次の `define` の行が来る。
    UnterminatedFunction,
    /// 同じ名前の本文のある関数が 2 つある。
    DuplicateFunctionName,
    /// パターンの列が空。
    EmptyPatterns,
    /// パターンの id の重複。
    DuplicatePatternId,
    /// パターンの id か symbol が空。
    EmptyPatternKey,
    /// 本文の中に、引用符つきの識別子（`@"name"`）がある。読めないので数えずに拒む。
    QuotedIdentifier,
    /// 本文の中に、呼び出し先が同じ行で決まらない `call`・`invoke` の行がある（複数行の呼び出しなど）。
    UnparsedCall,
    /// 判定で指した入口が報告に無い。
    FunctionNotFound,
    /// 判定で指した id が報告のパターンに無い。
    UnknownPatternId,
}

impl AirSearchError {
    /// 固定の英語の文言。
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::EmptyInput => "input is empty",
            Self::NoDefine => "no define line",
            Self::DefineNotOpened => "define line does not end with an opening brace",
            Self::MissingFunctionName => "function name is missing",
            Self::UnterminatedFunction => "function body is not closed",
            Self::DuplicateFunctionName => "function name is duplicated",
            Self::EmptyPatterns => "pattern list is empty",
            Self::DuplicatePatternId => "pattern id is duplicated",
            Self::EmptyPatternKey => "pattern id or symbol is empty",
            Self::QuotedIdentifier => "quoted identifier is not supported",
            Self::UnparsedCall => "call target is not on the same line",
            Self::FunctionNotFound => "function is not found",
            Self::UnknownPatternId => "pattern id is unknown",
        }
    }
}

impl fmt::Display for AirSearchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::error::Error for AirSearchError {}

/// [`search`] の結果。本文のある関数ごとに、パターンの id と件数を持つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AirReport {
    functions: Vec<(String, Vec<(&'static str, u64)>)>,
}

impl AirReport {
    /// 関数と id の件数。関数か id が無ければ `None`。
    pub fn count(&self, function: &str, id: &str) -> Option<u64> {
        let (_, counts) = self.functions.iter().find(|(n, _)| n == function)?;
        counts.iter().find(|(i, _)| *i == id).map(|(_, c)| *c)
    }

    /// 本文のある関数の名前を出現の順に返す。
    pub fn functions(&self) -> impl Iterator<Item = &str> {
        self.functions.iter().map(|(n, _)| n.as_str())
    }
}

/// 識別子に使う字。
fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '$' | '-')
}

/// `@` の直後から識別子を取り出す。
fn ident_after(rest: &str) -> &str {
    let end = rest.find(|c: char| !is_ident_char(c)).unwrap_or(rest.len());
    &rest[..end]
}

/// 行からコメント（文字列の外の `;` から行末）と文字列リテラルの中身を除く。
///
/// `@"name"` の形（引用符つきの名前）は読めないので `QuotedIdentifier` で返す。
fn code_part(line: &str) -> Result<String, AirSearchError> {
    let mut out = String::with_capacity(line.len());
    let mut in_str = false;
    let mut prev = '\0';
    for c in line.chars() {
        if in_str {
            if c == '"' {
                in_str = false;
            }
        } else if c == ';' {
            break;
        } else if c == '"' {
            if prev == '@' {
                return Err(AirSearchError::QuotedIdentifier);
            }
            in_str = true;
        } else {
            out.push(c);
        }
        prev = c;
    }
    Ok(out)
}

/// 行の呼び出し（`call`・`invoke`）の呼び出し先の識別子。
///
/// キーワードの後ろを、括弧の外で読み、最初の `@name` を呼び出し先とする。
/// 戻り値の型や属性の括弧（`align(4)`・`addrspace(1)*` など）は読み飛ばす。
/// `%name(` の形（間接呼び出し）と `asm` は呼び出し先を持たないので `None`。
/// 関数アドレスの参照（`ptrtoint ptr @name to i64`）・引数の中の `@`・メタデータの `@` は数えない。
/// 呼び出し先が行の中で決まらない形（呼び出し先が次の行にある複数行の呼び出しなど）は、
/// 0 件として通さず `UnparsedCall` で返す。
fn callee(code: &str) -> Result<Option<&str>, AirSearchError> {
    let is_word = |c: char| is_ident_char(c) || matches!(c, '%' | '@' | '!');
    let mut start = 0;
    let after = loop {
        let rest = &code[start..];
        let Some((i, len)) = rest
            .find("call")
            .map(|i| (i, 4))
            .into_iter()
            .chain(rest.find("invoke").map(|i| (i, 6)))
            .min_by_key(|(i, _)| *i)
        else {
            return Ok(None);
        };
        let b = start + i;
        let before_ok = code[..b].chars().next_back().is_none_or(|c| !is_word(c));
        let after_ok = code[b + len..]
            .chars()
            .next()
            .is_none_or(|c| !is_word(c) && c != ':');
        if before_ok && after_ok {
            break &code[b + len..];
        }
        start = b + len;
    };
    // 呼び出し先のオペランドの位置まで、括弧の外の語を順に読む。
    // `%name` は戻り値型か間接の呼び出し先で、続く `(...)` の後ろが `@` なら型（その `@` が呼び出し先）。
    let bytes = after.as_bytes();
    let skip_group = |mut i: usize| -> Option<usize> {
        // `i` は `(` の位置。対応する `)` の次の位置を返す。
        let mut depth = 0usize;
        while i < bytes.len() {
            match bytes[i] {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i + 1);
                    }
                }
                _ => {}
            }
            i += 1;
        }
        None
    };
    let mut i = 0;
    let mut seen_token = false;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'(' {
            i = skip_group(i).ok_or(AirSearchError::UnparsedCall)?;
            seen_token = true;
        } else if c == b'@' {
            return Ok(Some(ident_after(&after[i + 1..])));
        } else if c == b'%' {
            let end = i + 1 + ident_after(&after[i + 1..]).len();
            let tail = after[end..].trim_start();
            let paren = end + (after[end..].len() - tail.len());
            if !tail.starts_with('(') {
                i = end;
                seen_token = true;
                continue;
            }
            let adjacent = paren == end;
            let group_end = skip_group(paren).ok_or(AirSearchError::UnparsedCall)?;
            let next = after[group_end..].trim_start();
            match next.chars().next() {
                // 型 `%T (...)` の後ろに呼び出し先が続く。
                Some('@') | Some('%') => {
                    i = group_end;
                    seen_token = true;
                }
                // 行末: 型と呼び出し先の行またぎ、または型の後ろに何も無い間接呼び出し。
                // 前に型の語があり、`%name(` と詰めて書かれているときだけ間接呼び出しとする。
                None => {
                    return if adjacent && seen_token {
                        Ok(None)
                    } else {
                        Err(AirSearchError::UnparsedCall)
                    };
                }
                // `,` `!` などが続く。呼び出し先は `%name` で、間接呼び出し。
                Some(_) => return Ok(None),
            }
        } else if c.is_ascii_alphabetic() {
            let word = ident_after(&after[i..]);
            if word == "asm" {
                return Ok(None);
            }
            i += word.len();
            seen_token = true;
        } else {
            i += 1;
        }
    }
    Err(AirSearchError::UnparsedCall)
}

/// 行が `define` の行か（行頭に字下げが無く、`define` の後が空白か行末）。
fn is_define_line(line: &str) -> bool {
    line.strip_prefix("define")
        .is_some_and(|r| r.is_empty() || r.starts_with(char::is_whitespace))
}

/// `text` を関数ごとに分け、各パターンの呼び出しを数える。
///
/// 数えるのは本文（`define` の行の `{` から `}` だけの行まで）の中だけで、`declare` や関数の外の行は数えない。
/// 行の `;` から行末はコメントとして除き、文字列リテラルの中は数えない。
pub fn search(text: &str, patterns: &[AirPattern]) -> Result<AirReport, AirSearchError> {
    if patterns.is_empty() {
        return Err(AirSearchError::EmptyPatterns);
    }
    for (i, p) in patterns.iter().enumerate() {
        if p.id.is_empty() || p.symbol.is_empty() {
            return Err(AirSearchError::EmptyPatternKey);
        }
        if patterns[..i].iter().any(|q| q.id == p.id) {
            return Err(AirSearchError::DuplicatePatternId);
        }
    }
    if text.trim().is_empty() {
        return Err(AirSearchError::EmptyInput);
    }
    let mut functions: Vec<(String, Vec<(&'static str, u64)>)> = Vec::new();
    let mut open = false;
    for raw in text.lines() {
        let line = raw.trim_end();
        if !open {
            if !is_define_line(line) {
                continue;
            }
            if !line.ends_with('{') {
                return Err(AirSearchError::DefineNotOpened);
            }
            let name = match line.find('@') {
                Some(at) => ident_after(&line[at + 1..]),
                None => "",
            };
            if name.is_empty() {
                return Err(AirSearchError::MissingFunctionName);
            }
            if functions.iter().any(|(n, _)| n == name) {
                return Err(AirSearchError::DuplicateFunctionName);
            }
            functions.push((
                name.to_string(),
                patterns.iter().map(|p| (p.id, 0)).collect(),
            ));
            open = true;
            continue;
        }
        if is_define_line(line) {
            return Err(AirSearchError::UnterminatedFunction);
        }
        if line.trim() == "}" {
            open = false;
            continue;
        }
        let code = code_part(line)?;
        let Some((_, counts)) = functions.last_mut() else {
            continue;
        };
        if let Some(ident) = callee(&code)? {
            for (p, slot) in patterns.iter().zip(counts.iter_mut()) {
                let hit = ident == p.symbol
                    || ident
                        .strip_prefix(p.symbol)
                        .is_some_and(|r| r.starts_with('.'));
                if hit {
                    slot.1 += 1;
                }
            }
        }
    }
    if open {
        return Err(AirSearchError::UnterminatedFunction);
    }
    if functions.is_empty() {
        return Err(AirSearchError::NoDefine);
    }
    Ok(AirReport { functions })
}

/// 判定する経路。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AirRoute {
    /// 件数が 1 件以上であることを期待する入口。
    N,
    /// 件数が 0 件であることを期待する入口。
    G,
}

impl AirRoute {
    /// 行に出す文字列。
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::N => "N",
            Self::G => "G",
        }
    }
}

/// 件数の期待。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AirExpectation {
    /// 1 件以上。
    AtLeastOne,
    /// 0 件。
    Zero,
}

impl AirExpectation {
    /// 行に出す文字列。
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::AtLeastOne => "at-least-1",
            Self::Zero => "zero",
        }
    }
}

/// [`judge_routes`] の 1 行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AirRouteRow {
    /// 操作の id。
    pub op: String,
    /// 経路。
    pub route: AirRoute,
    /// 入口の名前。
    pub function: String,
    /// 数えた件数。
    pub count: u64,
    /// 期待。
    pub expected: AirExpectation,
    /// 件数が期待を満たすか。
    pub ok: bool,
}

/// `(操作の id, N の入口名, G の入口名)` の組ごとに、N の行（1 件以上）と G の行（0 件）を返す。
///
/// 入口が報告に無ければ `FunctionNotFound`、id が報告のパターンに無ければ `UnknownPatternId`。
pub fn judge_routes(
    report: &AirReport,
    ops: &[(&str, &str, &str)],
) -> Result<Vec<AirRouteRow>, AirSearchError> {
    let mut rows = Vec::with_capacity(ops.len() * 2);
    for (op, n_fn, g_fn) in ops {
        for (route, function, expected) in [
            (AirRoute::N, *n_fn, AirExpectation::AtLeastOne),
            (AirRoute::G, *g_fn, AirExpectation::Zero),
        ] {
            if !report.functions().any(|f| f == function) {
                return Err(AirSearchError::FunctionNotFound);
            }
            let count = report
                .count(function, op)
                .ok_or(AirSearchError::UnknownPatternId)?;
            let ok = match expected {
                AirExpectation::AtLeastOne => count >= 1,
                AirExpectation::Zero => count == 0,
            };
            rows.push(AirRouteRow {
                op: (*op).to_string(),
                route,
                function: function.to_string(),
                count,
                expected,
                ok,
            });
        }
    }
    Ok(rows)
}

/// 1 行の文字列にする。
pub fn route_line(row: &AirRouteRow) -> String {
    format!(
        "op={} route={} function={} count={} expected={} ok={}",
        row.op,
        row.route.as_str(),
        row.function,
        row.count,
        row.expected.as_str(),
        row.ok
    )
}
