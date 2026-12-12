//! WGSL のソースの字句解析（TASK-1617）。
//!
//! [`tokenize`] はソースを、空白・コメントも含めて隙間なく並ぶ字句の列にする。
//! 再帰を使わず、offset と長さは検査つきの変換で作るのでパニックしない。
//! 識別子の Unicode の判定は Unicode 16.0 の `XID_Start`・`XID_Continue` の範囲表による。

use super::error::SyntaxError;
use super::span::Span;
use std::collections::BTreeSet;

/// 字句。
///
/// 外から構造体式では作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::wgsl::lexer::{Token, TokenKind};
/// use fandhe_silicon_core::wgsl::span::Span;
/// let _ = Token { kind: TokenKind::Blankspace, span: Span::new(0, 0) };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Token {
    /// 字句の種類。
    pub kind: TokenKind,
    /// ソース上の範囲。
    pub span: Span,
}

impl Token {
    /// 字句の綴り。範囲がソースの外か文字の途中なら `None`。
    pub fn text<'a>(&self, source: &'a str) -> Option<&'a str> {
        let start = usize::try_from(self.span.offset).ok()?;
        let end = usize::try_from(self.span.end()?).ok()?;
        source.get(start..end)
    }

    /// 空白とコメントなら真。
    pub fn is_trivia(&self) -> bool {
        matches!(
            self.kind,
            TokenKind::Blankspace | TokenKind::LineComment | TokenKind::BlockComment
        )
    }
}

/// 字句の種類。予約語・キーワードは [`TokenKind::Identifier`] として返す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TokenKind {
    /// 空白（並んだものを 1 つにまとめる）。
    Blankspace,
    /// 行コメント（改行は含めない）。
    LineComment,
    /// ブロックコメント（入れ子を含めて外側の閉じまで）。
    BlockComment,
    /// 識別子。
    Identifier,
    /// 数値のリテラル。値は評価しない。
    Number(NumberKind),
    /// 記号。
    Symbol(Symbol),
}

/// 数値のリテラルの種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NumberKind {
    /// 接尾辞のない整数。
    AbstractInt,
    /// 接尾辞 `i` の整数。
    I32,
    /// 接尾辞 `u` の整数。
    U32,
    /// 接尾辞のない浮動小数点。
    AbstractFloat,
    /// 接尾辞 `f` の浮動小数点。
    F32,
    /// 接尾辞 `h` の浮動小数点。
    F16,
}

/// 記号。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Symbol {
    /// `&`
    And,
    /// `&&`
    AndAnd,
    /// `->`
    Arrow,
    /// `@`
    At,
    /// `/`
    ForwardSlash,
    /// `!`
    Bang,
    /// `[`
    BracketLeft,
    /// `]`
    BracketRight,
    /// `{`
    BraceLeft,
    /// `}`
    BraceRight,
    /// `:`
    Colon,
    /// `,`
    Comma,
    /// `=`
    Equal,
    /// `==`
    EqualEqual,
    /// `!=`
    NotEqual,
    /// `>`（テンプレート引数の終了でないもの）
    GreaterThan,
    /// `>=`
    GreaterThanEqual,
    /// `>>`
    ShiftRight,
    /// `<`（テンプレート引数の開始でないもの）
    LessThan,
    /// `<=`
    LessThanEqual,
    /// `<<`
    ShiftLeft,
    /// `%`
    Modulo,
    /// `-`
    Minus,
    /// `--`
    MinusMinus,
    /// `.`
    Period,
    /// `+`
    Plus,
    /// `++`
    PlusPlus,
    /// `|`
    Or,
    /// `||`
    OrOr,
    /// `(`
    ParenLeft,
    /// `)`
    ParenRight,
    /// `;`
    Semicolon,
    /// `*`
    Star,
    /// `~`
    Tilde,
    /// `^`
    Xor,
    /// `_`（単独のもの）
    Underscore,
    /// `+=`
    PlusEqual,
    /// `-=`
    MinusEqual,
    /// `*=`
    TimesEqual,
    /// `/=`
    DivisionEqual,
    /// `%=`
    ModuloEqual,
    /// `&=`
    AndEqual,
    /// `|=`
    OrEqual,
    /// `^=`
    XorEqual,
    /// `>>=`
    ShiftRightAssign,
    /// `<<=`
    ShiftLeftAssign,
    /// テンプレート引数の開始の `<`。
    TemplateArgsStart,
    /// テンプレート引数の終了の `>`。
    TemplateArgsEnd,
}

/// 最長一致で引く記号の表（長いものが先）。
const SYMBOLS: &[(&str, Symbol)] = &[
    (">>=", Symbol::ShiftRightAssign),
    ("<<=", Symbol::ShiftLeftAssign),
    ("&&", Symbol::AndAnd),
    ("->", Symbol::Arrow),
    ("==", Symbol::EqualEqual),
    ("!=", Symbol::NotEqual),
    (">=", Symbol::GreaterThanEqual),
    (">>", Symbol::ShiftRight),
    ("<=", Symbol::LessThanEqual),
    ("<<", Symbol::ShiftLeft),
    ("--", Symbol::MinusMinus),
    ("++", Symbol::PlusPlus),
    ("||", Symbol::OrOr),
    ("+=", Symbol::PlusEqual),
    ("-=", Symbol::MinusEqual),
    ("*=", Symbol::TimesEqual),
    ("/=", Symbol::DivisionEqual),
    ("%=", Symbol::ModuloEqual),
    ("&=", Symbol::AndEqual),
    ("|=", Symbol::OrEqual),
    ("^=", Symbol::XorEqual),
    ("&", Symbol::And),
    ("@", Symbol::At),
    ("/", Symbol::ForwardSlash),
    ("!", Symbol::Bang),
    ("[", Symbol::BracketLeft),
    ("]", Symbol::BracketRight),
    ("{", Symbol::BraceLeft),
    ("}", Symbol::BraceRight),
    (":", Symbol::Colon),
    (",", Symbol::Comma),
    ("=", Symbol::Equal),
    (">", Symbol::GreaterThan),
    ("<", Symbol::LessThan),
    ("%", Symbol::Modulo),
    ("-", Symbol::Minus),
    (".", Symbol::Period),
    ("+", Symbol::Plus),
    ("|", Symbol::Or),
    ("(", Symbol::ParenLeft),
    (")", Symbol::ParenRight),
    (";", Symbol::Semicolon),
    ("*", Symbol::Star),
    ("~", Symbol::Tilde),
    ("^", Symbol::Xor),
];

/// 空白の文字（11 個）。
fn is_blank(c: char) -> bool {
    matches!(
        c,
        '\u{20}'
            | '\u{9}'
            | '\u{A}'
            | '\u{B}'
            | '\u{C}'
            | '\u{D}'
            | '\u{85}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{2028}'
            | '\u{2029}'
    )
}

/// 行コメントを終える改行の文字（7 個）。
fn is_line_break(c: char) -> bool {
    matches!(
        c,
        '\u{A}' | '\u{B}' | '\u{C}' | '\u{D}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

fn is_ident_start(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_alphabetic() || c == '_'
    } else {
        in_ranges(XID_START_NON_ASCII, c)
    }
}

fn is_ident_continue(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_alphanumeric() || c == '_'
    } else {
        in_ranges(XID_CONTINUE_NON_ASCII, c)
    }
}

fn in_ranges(table: &[(u32, u32)], c: char) -> bool {
    let cp = u32::from(c);
    table
        .binary_search_by(|&(lo, hi)| {
            if hi < cp {
                core::cmp::Ordering::Less
            } else if lo > cp {
                core::cmp::Ordering::Greater
            } else {
                core::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// ソースの長さを `u32` にする。収まらないときは誤り。
fn source_len(len: usize) -> Result<u32, SyntaxError> {
    u32::try_from(len).map_err(|_| SyntaxError::new("source too large", Span::new(0, 0)))
}

/// ソースを字句の列にする。
///
/// 返る字句の範囲は、ソースの先頭から終わりまで隙間なく並ぶ。
/// 字句の誤りは最初の 1 件で返す。
///
/// ```
/// use fandhe_silicon_core::wgsl::lexer::{tokenize, TokenKind, Symbol};
/// let tokens = tokenize("a<b>").unwrap();
/// let kinds: Vec<_> = tokens.iter().map(|t| t.kind).collect();
/// assert_eq!(kinds[1], TokenKind::Symbol(Symbol::TemplateArgsStart));
/// assert_eq!(kinds[3], TokenKind::Symbol(Symbol::TemplateArgsEnd));
/// assert!(tokenize("$").is_err());
/// ```
pub fn tokenize(source: &str) -> Result<Vec<Token>, SyntaxError> {
    source_len(source.len())?;
    let lexer = Lexer { src: source };
    let templates = lexer.find_templates();
    lexer.run(&templates)
}

/// テンプレート引数の `<`・`>` の位置。
#[derive(Default)]
struct Templates {
    starts: BTreeSet<usize>,
    ends: BTreeSet<usize>,
}

struct Lexer<'a> {
    src: &'a str,
}

impl Lexer<'_> {
    fn char_at(&self, pos: usize) -> Option<char> {
        self.src.get(pos..)?.chars().next()
    }

    fn starts_with(&self, pos: usize, pat: &str) -> bool {
        self.src
            .as_bytes()
            .get(pos..)
            .is_some_and(|b| b.starts_with(pat.as_bytes()))
    }

    fn span(&self, start: usize, end: usize) -> Result<Span, SyntaxError> {
        let offset = u32::try_from(start);
        let length = end.checked_sub(start).map(u32::try_from);
        match (offset, length) {
            (Ok(o), Some(Ok(l))) => Ok(Span::new(o, l)),
            _ => Err(SyntaxError::new("source too large", Span::new(0, 0))),
        }
    }

    fn unexpected(&self, pos: usize) -> SyntaxError {
        let len = self.char_at(pos).map_or(1, char::len_utf8);
        let span = self
            .span(pos, pos.saturating_add(len))
            .unwrap_or(Span::new(0, 0));
        SyntaxError::new("unexpected character", span)
    }

    /// 空白の並びの終わり。
    fn scan_blank(&self, pos: usize) -> usize {
        let mut end = pos;
        while let Some(c) = self.char_at(end) {
            if !is_blank(c) {
                break;
            }
            end = end.saturating_add(c.len_utf8());
        }
        end
    }

    /// 行コメント（`//` から改行の前まで）の終わり。
    fn scan_line_comment(&self, pos: usize) -> usize {
        let mut end = pos.saturating_add(2);
        while let Some(c) = self.char_at(end) {
            if is_line_break(c) {
                break;
            }
            end = end.saturating_add(c.len_utf8());
        }
        end
    }

    /// ブロックコメントの終わり。閉じないときは誤り。
    fn scan_block_comment(&self, pos: usize) -> Result<usize, SyntaxError> {
        let unterminated = |lx: &Self| -> SyntaxError {
            let span = lx
                .span(pos, pos.saturating_add(2))
                .unwrap_or(Span::new(0, 0));
            SyntaxError::new("unterminated block comment", span)
        };
        let mut depth: usize = 1;
        let mut cur = pos.saturating_add(2);
        loop {
            if self.starts_with(cur, "/*") {
                depth = depth.checked_add(1).ok_or_else(|| unterminated(self))?;
                cur = cur.saturating_add(2);
            } else if self.starts_with(cur, "*/") {
                depth = depth.saturating_sub(1);
                cur = cur.saturating_add(2);
                if depth == 0 {
                    return Ok(cur);
                }
            } else {
                match self.char_at(cur) {
                    Some(c) => cur = cur.saturating_add(c.len_utf8()),
                    None => return Err(unterminated(self)),
                }
            }
        }
    }

    /// 識別子の終わり。`__` で始まるときは誤り。
    fn scan_ident(&self, pos: usize) -> Result<usize, SyntaxError> {
        let mut end = pos;
        while let Some(c) = self.char_at(end) {
            if !is_ident_continue(c) {
                break;
            }
            end = end.saturating_add(c.len_utf8());
        }
        if self.starts_with(pos, "__") {
            let span = self.span(pos, end)?;
            return Err(SyntaxError::new(
                "identifier must not start with two underscores",
                span,
            ));
        }
        Ok(end)
    }

    fn starts_number(&self, pos: usize) -> bool {
        match self.char_at(pos) {
            Some(c) if c.is_ascii_digit() => true,
            Some('.') => self
                .char_at(pos.saturating_add(1))
                .is_some_and(|d| d.is_ascii_digit()),
            _ => false,
        }
    }

    /// 数値のリテラル。形に合わないときは誤り（範囲は塊の全体）。
    fn scan_number(&self, pos: usize) -> Result<(NumberKind, usize), SyntaxError> {
        let hex = self.starts_with(pos, "0x") || self.starts_with(pos, "0X");
        let mut end = pos;
        let mut prev = '\0';
        while let Some(c) = self.char_at(end) {
            let take = if c == '+' || c == '-' {
                if hex {
                    prev == 'p' || prev == 'P'
                } else {
                    prev == 'e' || prev == 'E'
                }
            } else {
                c.is_ascii_alphanumeric()
                    || c == '_'
                    || c == '.'
                    || (!c.is_ascii() && is_ident_continue(c))
            };
            if !take {
                break;
            }
            prev = c;
            end = end.saturating_add(c.len_utf8());
        }
        let chunk = self.src.get(pos..end).unwrap_or("");
        match classify_number(chunk.as_bytes()) {
            Some(kind) => Ok((kind, end)),
            None => Err(SyntaxError::new(
                "invalid numeric literal",
                self.span(pos, end)?,
            )),
        }
    }

    /// テンプレート引数の `<`・`>` を見つける。誤りは返さず、字句の誤りの手前で打ち切る。
    fn find_templates(&self) -> Templates {
        let mut found = Templates::default();
        let mut candidates: Vec<(usize, usize)> = Vec::new();
        let mut depth: usize = 0;
        let mut after_ident = false;
        let mut pos = 0;
        while let Some(c) = self.char_at(pos) {
            let was_ident = after_ident;
            after_ident = false;
            let next = if is_blank(c) {
                after_ident = was_ident;
                self.scan_blank(pos)
            } else if self.starts_with(pos, "//") {
                after_ident = was_ident;
                self.scan_line_comment(pos)
            } else if self.starts_with(pos, "/*") {
                after_ident = was_ident;
                match self.scan_block_comment(pos) {
                    Ok(e) => e,
                    Err(_) => break,
                }
            } else if is_ident_start(c) {
                match self.scan_ident(pos) {
                    Ok(e) => {
                        after_ident = self.src.get(pos..e) != Some("_");
                        e
                    }
                    Err(_) => break,
                }
            } else if self.starts_number(pos) {
                match self.scan_number(pos) {
                    Ok((_, e)) => e,
                    Err(_) => break,
                }
            } else {
                let two = |a: &str| self.starts_with(pos, a);
                match c {
                    '<' => {
                        if was_ident && !two("<<") && !two("<=") {
                            candidates.push((pos, depth));
                            pos.saturating_add(1)
                        } else if two("<<") || two("<=") {
                            pos.saturating_add(2)
                        } else {
                            pos.saturating_add(1)
                        }
                    }
                    '>' => {
                        if candidates.last().is_some_and(|&(_, d)| d == depth) {
                            if let Some((start, _)) = candidates.pop() {
                                found.starts.insert(start);
                                found.ends.insert(pos);
                            }
                            pos.saturating_add(1)
                        } else if two(">=") {
                            pos.saturating_add(2)
                        } else {
                            pos.saturating_add(1)
                        }
                    }
                    '(' | '[' => {
                        depth = depth.saturating_add(1);
                        pos.saturating_add(1)
                    }
                    // 閉じ括弧は、同じ深さ以上の候補（括弧の内側で開いた `<`）を捨てる。
                    // 例: `a[b<c]>d` の `<` は `]` で捨てられ、後ろの `>` は組にならない。
                    ')' | ']' => {
                        while candidates.last().is_some_and(|&(_, d)| d >= depth) {
                            candidates.pop();
                        }
                        depth = depth.saturating_sub(1);
                        pos.saturating_add(1)
                    }
                    '-' if two("->") => pos.saturating_add(2),
                    '!' | '=' if two("!=") || two("==") => pos.saturating_add(2),
                    '=' | ';' | '{' | ':' => {
                        depth = 0;
                        candidates.clear();
                        pos.saturating_add(1)
                    }
                    '&' | '|' if two("&&") || two("||") => {
                        while candidates.last().is_some_and(|&(_, d)| d >= depth) {
                            candidates.pop();
                        }
                        pos.saturating_add(2)
                    }
                    _ => pos.saturating_add(c.len_utf8()),
                }
            };
            if next <= pos {
                break;
            }
            pos = next;
        }
        found
    }

    /// 記号を最長一致で取る。テンプレート引数の位置で延ばすのを止める。
    fn scan_symbol(&self, pos: usize, templates: &Templates) -> Option<(Symbol, usize)> {
        if templates.starts.contains(&pos) {
            return Some((Symbol::TemplateArgsStart, pos.saturating_add(1)));
        }
        if templates.ends.contains(&pos) {
            return Some((Symbol::TemplateArgsEnd, pos.saturating_add(1)));
        }
        SYMBOLS.iter().find_map(|&(text, symbol)| {
            if !self.starts_with(pos, text) {
                return None;
            }
            let crosses = (1..text.len()).any(|k| {
                let at = pos.saturating_add(k);
                templates.starts.contains(&at) || templates.ends.contains(&at)
            });
            (!crosses).then(|| (symbol, pos.saturating_add(text.len())))
        })
    }

    fn run(&self, templates: &Templates) -> Result<Vec<Token>, SyntaxError> {
        let mut tokens = Vec::new();
        let mut pos = 0;
        while let Some(c) = self.char_at(pos) {
            let (kind, end) = if is_blank(c) {
                (TokenKind::Blankspace, self.scan_blank(pos))
            } else if self.starts_with(pos, "//") {
                (TokenKind::LineComment, self.scan_line_comment(pos))
            } else if self.starts_with(pos, "/*") {
                (TokenKind::BlockComment, self.scan_block_comment(pos)?)
            } else if is_ident_start(c) {
                let end = self.scan_ident(pos)?;
                if self.src.get(pos..end) == Some("_") {
                    (TokenKind::Symbol(Symbol::Underscore), end)
                } else {
                    (TokenKind::Identifier, end)
                }
            } else if self.starts_number(pos) {
                let (kind, end) = self.scan_number(pos)?;
                (TokenKind::Number(kind), end)
            } else {
                match self.scan_symbol(pos, templates) {
                    Some((symbol, end)) => (TokenKind::Symbol(symbol), end),
                    None => return Err(self.unexpected(pos)),
                }
            };
            if end <= pos {
                return Err(self.unexpected(pos));
            }
            tokens.push(Token {
                kind,
                span: self.span(pos, end)?,
            });
            pos = end;
        }
        Ok(tokens)
    }
}

/// 数値の塊（ASCII だけで、非 ASCII を含めば `None`）を種類に当てる。
fn classify_number(s: &[u8]) -> Option<NumberKind> {
    if let [b'0', b'x' | b'X', rest @ ..] = s {
        classify_hex(rest)
    } else {
        classify_decimal(s)
    }
}

/// 先頭が 0 でない（または 0 だけの）10 進の整数の綴り。
fn is_decimal_int(s: &[u8]) -> bool {
    match s {
        [b'0'] => true,
        [b'1'..=b'9', rest @ ..] => rest.iter().all(u8::is_ascii_digit),
        _ => false,
    }
}

fn digits_end(s: &[u8], from: usize) -> usize {
    let mut i = from;
    while s.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    i
}

/// `[eE][+-]?[0-9]+` を `from` から読む。無ければ `Some(from)`、形が壊れていれば `None`。
fn skip_exponent(s: &[u8], from: usize, marks: [u8; 2]) -> Option<usize> {
    match s.get(from) {
        Some(m) if marks.contains(m) => {
            let mut i = from + 1;
            if matches!(s.get(i), Some(b'+' | b'-')) {
                i += 1;
            }
            let end = digits_end(s, i);
            (end > i).then_some(end)
        }
        _ => Some(from),
    }
}

fn float_kind(suffix: Option<u8>) -> NumberKind {
    match suffix {
        Some(b'f') => NumberKind::F32,
        Some(b'h') => NumberKind::F16,
        _ => NumberKind::AbstractFloat,
    }
}

fn classify_decimal(s: &[u8]) -> Option<NumberKind> {
    let (&last, body) = s.split_last()?;
    match last {
        b'i' | b'u' => {
            return is_decimal_int(body).then_some(if last == b'i' {
                NumberKind::I32
            } else {
                NumberKind::U32
            });
        }
        b'f' | b'h' if !body.is_empty() && body.iter().all(u8::is_ascii_digit) => {
            return Some(float_kind(Some(last)));
        }
        _ => {}
    }
    if is_decimal_int(s) {
        return Some(NumberKind::AbstractInt);
    }
    let (mantissa, suffix) = match last {
        b'f' | b'h' => (body, Some(last)),
        _ => (s, None),
    };
    let int_end = digits_end(mantissa, 0);
    let mut i = int_end;
    let mut frac_digits = 0;
    let has_dot = mantissa.get(i) == Some(&b'.');
    if has_dot {
        i += 1;
        let end = digits_end(mantissa, i);
        frac_digits = end - i;
        i = end;
    }
    let exp_start = i;
    let i = skip_exponent(mantissa, i, *b"eE")?;
    let has_exp = i != exp_start;
    if i != mantissa.len() {
        return None;
    }
    let ok = if has_dot {
        int_end + frac_digits >= 1
    } else {
        int_end >= 1 && has_exp
    };
    ok.then(|| float_kind(suffix))
}

fn classify_hex(s: &[u8]) -> Option<NumberKind> {
    let hex_end = |from: usize| {
        let mut i = from;
        while s.get(i).is_some_and(u8::is_ascii_hexdigit) {
            i += 1;
        }
        i
    };
    let int_end = hex_end(0);
    if int_end >= 1 {
        match s.get(int_end..) {
            Some([]) => return Some(NumberKind::AbstractInt),
            Some([b'i']) => return Some(NumberKind::I32),
            Some([b'u']) => return Some(NumberKind::U32),
            _ => {}
        }
    }
    let mut i = int_end;
    let mut frac_digits = 0;
    let has_dot = s.get(i) == Some(&b'.');
    if has_dot {
        i += 1;
        let end = hex_end(i);
        frac_digits = end - i;
        i = end;
    }
    let exp_start = i;
    let i = skip_exponent(s, i, *b"pP")?;
    let has_exp = i != exp_start;
    let (end, suffix) = match s.get(i) {
        Some(&m @ (b'f' | b'h')) if has_exp => (i + 1, Some(m)),
        _ => (i, None),
    };
    if end != s.len() {
        return None;
    }
    let ok = if has_dot {
        int_end + frac_digits >= 1
    } else {
        int_end >= 1 && has_exp
    };
    ok.then(|| float_kind(suffix))
}

// Unicode 16.0 の `XID_Start`・`XID_Continue`（`_` は別に扱う）。
/// `XID_Start` の非 ASCII の範囲（昇順・両端を含む）。
const XID_START_NON_ASCII: &[(u32, u32)] = &[
    (0xAA, 0xAA),
    (0xB5, 0xB5),
    (0xBA, 0xBA),
    (0xC0, 0xD6),
    (0xD8, 0xF6),
    (0xF8, 0x2C1),
    (0x2C6, 0x2D1),
    (0x2E0, 0x2E4),
    (0x2EC, 0x2EC),
    (0x2EE, 0x2EE),
    (0x370, 0x374),
    (0x376, 0x377),
    (0x37B, 0x37D),
    (0x37F, 0x37F),
    (0x386, 0x386),
    (0x388, 0x38A),
    (0x38C, 0x38C),
    (0x38E, 0x3A1),
    (0x3A3, 0x3F5),
    (0x3F7, 0x481),
    (0x48A, 0x52F),
    (0x531, 0x556),
    (0x559, 0x559),
    (0x560, 0x588),
    (0x5D0, 0x5EA),
    (0x5EF, 0x5F2),
    (0x620, 0x64A),
    (0x66E, 0x66F),
    (0x671, 0x6D3),
    (0x6D5, 0x6D5),
    (0x6E5, 0x6E6),
    (0x6EE, 0x6EF),
    (0x6FA, 0x6FC),
    (0x6FF, 0x6FF),
    (0x710, 0x710),
    (0x712, 0x72F),
    (0x74D, 0x7A5),
    (0x7B1, 0x7B1),
    (0x7CA, 0x7EA),
    (0x7F4, 0x7F5),
    (0x7FA, 0x7FA),
    (0x800, 0x815),
    (0x81A, 0x81A),
    (0x824, 0x824),
    (0x828, 0x828),
    (0x840, 0x858),
    (0x860, 0x86A),
    (0x870, 0x887),
    (0x889, 0x88E),
    (0x8A0, 0x8C9),
    (0x904, 0x939),
    (0x93D, 0x93D),
    (0x950, 0x950),
    (0x958, 0x961),
    (0x971, 0x980),
    (0x985, 0x98C),
    (0x98F, 0x990),
    (0x993, 0x9A8),
    (0x9AA, 0x9B0),
    (0x9B2, 0x9B2),
    (0x9B6, 0x9B9),
    (0x9BD, 0x9BD),
    (0x9CE, 0x9CE),
    (0x9DC, 0x9DD),
    (0x9DF, 0x9E1),
    (0x9F0, 0x9F1),
    (0x9FC, 0x9FC),
    (0xA05, 0xA0A),
    (0xA0F, 0xA10),
    (0xA13, 0xA28),
    (0xA2A, 0xA30),
    (0xA32, 0xA33),
    (0xA35, 0xA36),
    (0xA38, 0xA39),
    (0xA59, 0xA5C),
    (0xA5E, 0xA5E),
    (0xA72, 0xA74),
    (0xA85, 0xA8D),
    (0xA8F, 0xA91),
    (0xA93, 0xAA8),
    (0xAAA, 0xAB0),
    (0xAB2, 0xAB3),
    (0xAB5, 0xAB9),
    (0xABD, 0xABD),
    (0xAD0, 0xAD0),
    (0xAE0, 0xAE1),
    (0xAF9, 0xAF9),
    (0xB05, 0xB0C),
    (0xB0F, 0xB10),
    (0xB13, 0xB28),
    (0xB2A, 0xB30),
    (0xB32, 0xB33),
    (0xB35, 0xB39),
    (0xB3D, 0xB3D),
    (0xB5C, 0xB5D),
    (0xB5F, 0xB61),
    (0xB71, 0xB71),
    (0xB83, 0xB83),
    (0xB85, 0xB8A),
    (0xB8E, 0xB90),
    (0xB92, 0xB95),
    (0xB99, 0xB9A),
    (0xB9C, 0xB9C),
    (0xB9E, 0xB9F),
    (0xBA3, 0xBA4),
    (0xBA8, 0xBAA),
    (0xBAE, 0xBB9),
    (0xBD0, 0xBD0),
    (0xC05, 0xC0C),
    (0xC0E, 0xC10),
    (0xC12, 0xC28),
    (0xC2A, 0xC39),
    (0xC3D, 0xC3D),
    (0xC58, 0xC5A),
    (0xC5D, 0xC5D),
    (0xC60, 0xC61),
    (0xC80, 0xC80),
    (0xC85, 0xC8C),
    (0xC8E, 0xC90),
    (0xC92, 0xCA8),
    (0xCAA, 0xCB3),
    (0xCB5, 0xCB9),
    (0xCBD, 0xCBD),
    (0xCDD, 0xCDE),
    (0xCE0, 0xCE1),
    (0xCF1, 0xCF2),
    (0xD04, 0xD0C),
    (0xD0E, 0xD10),
    (0xD12, 0xD3A),
    (0xD3D, 0xD3D),
    (0xD4E, 0xD4E),
    (0xD54, 0xD56),
    (0xD5F, 0xD61),
    (0xD7A, 0xD7F),
    (0xD85, 0xD96),
    (0xD9A, 0xDB1),
    (0xDB3, 0xDBB),
    (0xDBD, 0xDBD),
    (0xDC0, 0xDC6),
    (0xE01, 0xE30),
    (0xE32, 0xE32),
    (0xE40, 0xE46),
    (0xE81, 0xE82),
    (0xE84, 0xE84),
    (0xE86, 0xE8A),
    (0xE8C, 0xEA3),
    (0xEA5, 0xEA5),
    (0xEA7, 0xEB0),
    (0xEB2, 0xEB2),
    (0xEBD, 0xEBD),
    (0xEC0, 0xEC4),
    (0xEC6, 0xEC6),
    (0xEDC, 0xEDF),
    (0xF00, 0xF00),
    (0xF40, 0xF47),
    (0xF49, 0xF6C),
    (0xF88, 0xF8C),
    (0x1000, 0x102A),
    (0x103F, 0x103F),
    (0x1050, 0x1055),
    (0x105A, 0x105D),
    (0x1061, 0x1061),
    (0x1065, 0x1066),
    (0x106E, 0x1070),
    (0x1075, 0x1081),
    (0x108E, 0x108E),
    (0x10A0, 0x10C5),
    (0x10C7, 0x10C7),
    (0x10CD, 0x10CD),
    (0x10D0, 0x10FA),
    (0x10FC, 0x1248),
    (0x124A, 0x124D),
    (0x1250, 0x1256),
    (0x1258, 0x1258),
    (0x125A, 0x125D),
    (0x1260, 0x1288),
    (0x128A, 0x128D),
    (0x1290, 0x12B0),
    (0x12B2, 0x12B5),
    (0x12B8, 0x12BE),
    (0x12C0, 0x12C0),
    (0x12C2, 0x12C5),
    (0x12C8, 0x12D6),
    (0x12D8, 0x1310),
    (0x1312, 0x1315),
    (0x1318, 0x135A),
    (0x1380, 0x138F),
    (0x13A0, 0x13F5),
    (0x13F8, 0x13FD),
    (0x1401, 0x166C),
    (0x166F, 0x167F),
    (0x1681, 0x169A),
    (0x16A0, 0x16EA),
    (0x16EE, 0x16F8),
    (0x1700, 0x1711),
    (0x171F, 0x1731),
    (0x1740, 0x1751),
    (0x1760, 0x176C),
    (0x176E, 0x1770),
    (0x1780, 0x17B3),
    (0x17D7, 0x17D7),
    (0x17DC, 0x17DC),
    (0x1820, 0x1878),
    (0x1880, 0x18A8),
    (0x18AA, 0x18AA),
    (0x18B0, 0x18F5),
    (0x1900, 0x191E),
    (0x1950, 0x196D),
    (0x1970, 0x1974),
    (0x1980, 0x19AB),
    (0x19B0, 0x19C9),
    (0x1A00, 0x1A16),
    (0x1A20, 0x1A54),
    (0x1AA7, 0x1AA7),
    (0x1B05, 0x1B33),
    (0x1B45, 0x1B4C),
    (0x1B83, 0x1BA0),
    (0x1BAE, 0x1BAF),
    (0x1BBA, 0x1BE5),
    (0x1C00, 0x1C23),
    (0x1C4D, 0x1C4F),
    (0x1C5A, 0x1C7D),
    (0x1C80, 0x1C8A),
    (0x1C90, 0x1CBA),
    (0x1CBD, 0x1CBF),
    (0x1CE9, 0x1CEC),
    (0x1CEE, 0x1CF3),
    (0x1CF5, 0x1CF6),
    (0x1CFA, 0x1CFA),
    (0x1D00, 0x1DBF),
    (0x1E00, 0x1F15),
    (0x1F18, 0x1F1D),
    (0x1F20, 0x1F45),
    (0x1F48, 0x1F4D),
    (0x1F50, 0x1F57),
    (0x1F59, 0x1F59),
    (0x1F5B, 0x1F5B),
    (0x1F5D, 0x1F5D),
    (0x1F5F, 0x1F7D),
    (0x1F80, 0x1FB4),
    (0x1FB6, 0x1FBC),
    (0x1FBE, 0x1FBE),
    (0x1FC2, 0x1FC4),
    (0x1FC6, 0x1FCC),
    (0x1FD0, 0x1FD3),
    (0x1FD6, 0x1FDB),
    (0x1FE0, 0x1FEC),
    (0x1FF2, 0x1FF4),
    (0x1FF6, 0x1FFC),
    (0x2071, 0x2071),
    (0x207F, 0x207F),
    (0x2090, 0x209C),
    (0x2102, 0x2102),
    (0x2107, 0x2107),
    (0x210A, 0x2113),
    (0x2115, 0x2115),
    (0x2118, 0x211D),
    (0x2124, 0x2124),
    (0x2126, 0x2126),
    (0x2128, 0x2128),
    (0x212A, 0x2139),
    (0x213C, 0x213F),
    (0x2145, 0x2149),
    (0x214E, 0x214E),
    (0x2160, 0x2188),
    (0x2C00, 0x2CE4),
    (0x2CEB, 0x2CEE),
    (0x2CF2, 0x2CF3),
    (0x2D00, 0x2D25),
    (0x2D27, 0x2D27),
    (0x2D2D, 0x2D2D),
    (0x2D30, 0x2D67),
    (0x2D6F, 0x2D6F),
    (0x2D80, 0x2D96),
    (0x2DA0, 0x2DA6),
    (0x2DA8, 0x2DAE),
    (0x2DB0, 0x2DB6),
    (0x2DB8, 0x2DBE),
    (0x2DC0, 0x2DC6),
    (0x2DC8, 0x2DCE),
    (0x2DD0, 0x2DD6),
    (0x2DD8, 0x2DDE),
    (0x3005, 0x3007),
    (0x3021, 0x3029),
    (0x3031, 0x3035),
    (0x3038, 0x303C),
    (0x3041, 0x3096),
    (0x309D, 0x309F),
    (0x30A1, 0x30FA),
    (0x30FC, 0x30FF),
    (0x3105, 0x312F),
    (0x3131, 0x318E),
    (0x31A0, 0x31BF),
    (0x31F0, 0x31FF),
    (0x3400, 0x4DBF),
    (0x4E00, 0xA48C),
    (0xA4D0, 0xA4FD),
    (0xA500, 0xA60C),
    (0xA610, 0xA61F),
    (0xA62A, 0xA62B),
    (0xA640, 0xA66E),
    (0xA67F, 0xA69D),
    (0xA6A0, 0xA6EF),
    (0xA717, 0xA71F),
    (0xA722, 0xA788),
    (0xA78B, 0xA7CD),
    (0xA7D0, 0xA7D1),
    (0xA7D3, 0xA7D3),
    (0xA7D5, 0xA7DC),
    (0xA7F2, 0xA801),
    (0xA803, 0xA805),
    (0xA807, 0xA80A),
    (0xA80C, 0xA822),
    (0xA840, 0xA873),
    (0xA882, 0xA8B3),
    (0xA8F2, 0xA8F7),
    (0xA8FB, 0xA8FB),
    (0xA8FD, 0xA8FE),
    (0xA90A, 0xA925),
    (0xA930, 0xA946),
    (0xA960, 0xA97C),
    (0xA984, 0xA9B2),
    (0xA9CF, 0xA9CF),
    (0xA9E0, 0xA9E4),
    (0xA9E6, 0xA9EF),
    (0xA9FA, 0xA9FE),
    (0xAA00, 0xAA28),
    (0xAA40, 0xAA42),
    (0xAA44, 0xAA4B),
    (0xAA60, 0xAA76),
    (0xAA7A, 0xAA7A),
    (0xAA7E, 0xAAAF),
    (0xAAB1, 0xAAB1),
    (0xAAB5, 0xAAB6),
    (0xAAB9, 0xAABD),
    (0xAAC0, 0xAAC0),
    (0xAAC2, 0xAAC2),
    (0xAADB, 0xAADD),
    (0xAAE0, 0xAAEA),
    (0xAAF2, 0xAAF4),
    (0xAB01, 0xAB06),
    (0xAB09, 0xAB0E),
    (0xAB11, 0xAB16),
    (0xAB20, 0xAB26),
    (0xAB28, 0xAB2E),
    (0xAB30, 0xAB5A),
    (0xAB5C, 0xAB69),
    (0xAB70, 0xABE2),
    (0xAC00, 0xD7A3),
    (0xD7B0, 0xD7C6),
    (0xD7CB, 0xD7FB),
    (0xF900, 0xFA6D),
    (0xFA70, 0xFAD9),
    (0xFB00, 0xFB06),
    (0xFB13, 0xFB17),
    (0xFB1D, 0xFB1D),
    (0xFB1F, 0xFB28),
    (0xFB2A, 0xFB36),
    (0xFB38, 0xFB3C),
    (0xFB3E, 0xFB3E),
    (0xFB40, 0xFB41),
    (0xFB43, 0xFB44),
    (0xFB46, 0xFBB1),
    (0xFBD3, 0xFC5D),
    (0xFC64, 0xFD3D),
    (0xFD50, 0xFD8F),
    (0xFD92, 0xFDC7),
    (0xFDF0, 0xFDF9),
    (0xFE71, 0xFE71),
    (0xFE73, 0xFE73),
    (0xFE77, 0xFE77),
    (0xFE79, 0xFE79),
    (0xFE7B, 0xFE7B),
    (0xFE7D, 0xFE7D),
    (0xFE7F, 0xFEFC),
    (0xFF21, 0xFF3A),
    (0xFF41, 0xFF5A),
    (0xFF66, 0xFF9D),
    (0xFFA0, 0xFFBE),
    (0xFFC2, 0xFFC7),
    (0xFFCA, 0xFFCF),
    (0xFFD2, 0xFFD7),
    (0xFFDA, 0xFFDC),
    (0x10000, 0x1000B),
    (0x1000D, 0x10026),
    (0x10028, 0x1003A),
    (0x1003C, 0x1003D),
    (0x1003F, 0x1004D),
    (0x10050, 0x1005D),
    (0x10080, 0x100FA),
    (0x10140, 0x10174),
    (0x10280, 0x1029C),
    (0x102A0, 0x102D0),
    (0x10300, 0x1031F),
    (0x1032D, 0x1034A),
    (0x10350, 0x10375),
    (0x10380, 0x1039D),
    (0x103A0, 0x103C3),
    (0x103C8, 0x103CF),
    (0x103D1, 0x103D5),
    (0x10400, 0x1049D),
    (0x104B0, 0x104D3),
    (0x104D8, 0x104FB),
    (0x10500, 0x10527),
    (0x10530, 0x10563),
    (0x10570, 0x1057A),
    (0x1057C, 0x1058A),
    (0x1058C, 0x10592),
    (0x10594, 0x10595),
    (0x10597, 0x105A1),
    (0x105A3, 0x105B1),
    (0x105B3, 0x105B9),
    (0x105BB, 0x105BC),
    (0x105C0, 0x105F3),
    (0x10600, 0x10736),
    (0x10740, 0x10755),
    (0x10760, 0x10767),
    (0x10780, 0x10785),
    (0x10787, 0x107B0),
    (0x107B2, 0x107BA),
    (0x10800, 0x10805),
    (0x10808, 0x10808),
    (0x1080A, 0x10835),
    (0x10837, 0x10838),
    (0x1083C, 0x1083C),
    (0x1083F, 0x10855),
    (0x10860, 0x10876),
    (0x10880, 0x1089E),
    (0x108E0, 0x108F2),
    (0x108F4, 0x108F5),
    (0x10900, 0x10915),
    (0x10920, 0x10939),
    (0x10980, 0x109B7),
    (0x109BE, 0x109BF),
    (0x10A00, 0x10A00),
    (0x10A10, 0x10A13),
    (0x10A15, 0x10A17),
    (0x10A19, 0x10A35),
    (0x10A60, 0x10A7C),
    (0x10A80, 0x10A9C),
    (0x10AC0, 0x10AC7),
    (0x10AC9, 0x10AE4),
    (0x10B00, 0x10B35),
    (0x10B40, 0x10B55),
    (0x10B60, 0x10B72),
    (0x10B80, 0x10B91),
    (0x10C00, 0x10C48),
    (0x10C80, 0x10CB2),
    (0x10CC0, 0x10CF2),
    (0x10D00, 0x10D23),
    (0x10D4A, 0x10D65),
    (0x10D6F, 0x10D85),
    (0x10E80, 0x10EA9),
    (0x10EB0, 0x10EB1),
    (0x10EC2, 0x10EC4),
    (0x10F00, 0x10F1C),
    (0x10F27, 0x10F27),
    (0x10F30, 0x10F45),
    (0x10F70, 0x10F81),
    (0x10FB0, 0x10FC4),
    (0x10FE0, 0x10FF6),
    (0x11003, 0x11037),
    (0x11071, 0x11072),
    (0x11075, 0x11075),
    (0x11083, 0x110AF),
    (0x110D0, 0x110E8),
    (0x11103, 0x11126),
    (0x11144, 0x11144),
    (0x11147, 0x11147),
    (0x11150, 0x11172),
    (0x11176, 0x11176),
    (0x11183, 0x111B2),
    (0x111C1, 0x111C4),
    (0x111DA, 0x111DA),
    (0x111DC, 0x111DC),
    (0x11200, 0x11211),
    (0x11213, 0x1122B),
    (0x1123F, 0x11240),
    (0x11280, 0x11286),
    (0x11288, 0x11288),
    (0x1128A, 0x1128D),
    (0x1128F, 0x1129D),
    (0x1129F, 0x112A8),
    (0x112B0, 0x112DE),
    (0x11305, 0x1130C),
    (0x1130F, 0x11310),
    (0x11313, 0x11328),
    (0x1132A, 0x11330),
    (0x11332, 0x11333),
    (0x11335, 0x11339),
    (0x1133D, 0x1133D),
    (0x11350, 0x11350),
    (0x1135D, 0x11361),
    (0x11380, 0x11389),
    (0x1138B, 0x1138B),
    (0x1138E, 0x1138E),
    (0x11390, 0x113B5),
    (0x113B7, 0x113B7),
    (0x113D1, 0x113D1),
    (0x113D3, 0x113D3),
    (0x11400, 0x11434),
    (0x11447, 0x1144A),
    (0x1145F, 0x11461),
    (0x11480, 0x114AF),
    (0x114C4, 0x114C5),
    (0x114C7, 0x114C7),
    (0x11580, 0x115AE),
    (0x115D8, 0x115DB),
    (0x11600, 0x1162F),
    (0x11644, 0x11644),
    (0x11680, 0x116AA),
    (0x116B8, 0x116B8),
    (0x11700, 0x1171A),
    (0x11740, 0x11746),
    (0x11800, 0x1182B),
    (0x118A0, 0x118DF),
    (0x118FF, 0x11906),
    (0x11909, 0x11909),
    (0x1190C, 0x11913),
    (0x11915, 0x11916),
    (0x11918, 0x1192F),
    (0x1193F, 0x1193F),
    (0x11941, 0x11941),
    (0x119A0, 0x119A7),
    (0x119AA, 0x119D0),
    (0x119E1, 0x119E1),
    (0x119E3, 0x119E3),
    (0x11A00, 0x11A00),
    (0x11A0B, 0x11A32),
    (0x11A3A, 0x11A3A),
    (0x11A50, 0x11A50),
    (0x11A5C, 0x11A89),
    (0x11A9D, 0x11A9D),
    (0x11AB0, 0x11AF8),
    (0x11BC0, 0x11BE0),
    (0x11C00, 0x11C08),
    (0x11C0A, 0x11C2E),
    (0x11C40, 0x11C40),
    (0x11C72, 0x11C8F),
    (0x11D00, 0x11D06),
    (0x11D08, 0x11D09),
    (0x11D0B, 0x11D30),
    (0x11D46, 0x11D46),
    (0x11D60, 0x11D65),
    (0x11D67, 0x11D68),
    (0x11D6A, 0x11D89),
    (0x11D98, 0x11D98),
    (0x11EE0, 0x11EF2),
    (0x11F02, 0x11F02),
    (0x11F04, 0x11F10),
    (0x11F12, 0x11F33),
    (0x11FB0, 0x11FB0),
    (0x12000, 0x12399),
    (0x12400, 0x1246E),
    (0x12480, 0x12543),
    (0x12F90, 0x12FF0),
    (0x13000, 0x1342F),
    (0x13441, 0x13446),
    (0x13460, 0x143FA),
    (0x14400, 0x14646),
    (0x16100, 0x1611D),
    (0x16800, 0x16A38),
    (0x16A40, 0x16A5E),
    (0x16A70, 0x16ABE),
    (0x16AD0, 0x16AED),
    (0x16B00, 0x16B2F),
    (0x16B40, 0x16B43),
    (0x16B63, 0x16B77),
    (0x16B7D, 0x16B8F),
    (0x16D40, 0x16D6C),
    (0x16E40, 0x16E7F),
    (0x16F00, 0x16F4A),
    (0x16F50, 0x16F50),
    (0x16F93, 0x16F9F),
    (0x16FE0, 0x16FE1),
    (0x16FE3, 0x16FE3),
    (0x17000, 0x187F7),
    (0x18800, 0x18CD5),
    (0x18CFF, 0x18D08),
    (0x1AFF0, 0x1AFF3),
    (0x1AFF5, 0x1AFFB),
    (0x1AFFD, 0x1AFFE),
    (0x1B000, 0x1B122),
    (0x1B132, 0x1B132),
    (0x1B150, 0x1B152),
    (0x1B155, 0x1B155),
    (0x1B164, 0x1B167),
    (0x1B170, 0x1B2FB),
    (0x1BC00, 0x1BC6A),
    (0x1BC70, 0x1BC7C),
    (0x1BC80, 0x1BC88),
    (0x1BC90, 0x1BC99),
    (0x1D400, 0x1D454),
    (0x1D456, 0x1D49C),
    (0x1D49E, 0x1D49F),
    (0x1D4A2, 0x1D4A2),
    (0x1D4A5, 0x1D4A6),
    (0x1D4A9, 0x1D4AC),
    (0x1D4AE, 0x1D4B9),
    (0x1D4BB, 0x1D4BB),
    (0x1D4BD, 0x1D4C3),
    (0x1D4C5, 0x1D505),
    (0x1D507, 0x1D50A),
    (0x1D50D, 0x1D514),
    (0x1D516, 0x1D51C),
    (0x1D51E, 0x1D539),
    (0x1D53B, 0x1D53E),
    (0x1D540, 0x1D544),
    (0x1D546, 0x1D546),
    (0x1D54A, 0x1D550),
    (0x1D552, 0x1D6A5),
    (0x1D6A8, 0x1D6C0),
    (0x1D6C2, 0x1D6DA),
    (0x1D6DC, 0x1D6FA),
    (0x1D6FC, 0x1D714),
    (0x1D716, 0x1D734),
    (0x1D736, 0x1D74E),
    (0x1D750, 0x1D76E),
    (0x1D770, 0x1D788),
    (0x1D78A, 0x1D7A8),
    (0x1D7AA, 0x1D7C2),
    (0x1D7C4, 0x1D7CB),
    (0x1DF00, 0x1DF1E),
    (0x1DF25, 0x1DF2A),
    (0x1E030, 0x1E06D),
    (0x1E100, 0x1E12C),
    (0x1E137, 0x1E13D),
    (0x1E14E, 0x1E14E),
    (0x1E290, 0x1E2AD),
    (0x1E2C0, 0x1E2EB),
    (0x1E4D0, 0x1E4EB),
    (0x1E5D0, 0x1E5ED),
    (0x1E5F0, 0x1E5F0),
    (0x1E7E0, 0x1E7E6),
    (0x1E7E8, 0x1E7EB),
    (0x1E7ED, 0x1E7EE),
    (0x1E7F0, 0x1E7FE),
    (0x1E800, 0x1E8C4),
    (0x1E900, 0x1E943),
    (0x1E94B, 0x1E94B),
    (0x1EE00, 0x1EE03),
    (0x1EE05, 0x1EE1F),
    (0x1EE21, 0x1EE22),
    (0x1EE24, 0x1EE24),
    (0x1EE27, 0x1EE27),
    (0x1EE29, 0x1EE32),
    (0x1EE34, 0x1EE37),
    (0x1EE39, 0x1EE39),
    (0x1EE3B, 0x1EE3B),
    (0x1EE42, 0x1EE42),
    (0x1EE47, 0x1EE47),
    (0x1EE49, 0x1EE49),
    (0x1EE4B, 0x1EE4B),
    (0x1EE4D, 0x1EE4F),
    (0x1EE51, 0x1EE52),
    (0x1EE54, 0x1EE54),
    (0x1EE57, 0x1EE57),
    (0x1EE59, 0x1EE59),
    (0x1EE5B, 0x1EE5B),
    (0x1EE5D, 0x1EE5D),
    (0x1EE5F, 0x1EE5F),
    (0x1EE61, 0x1EE62),
    (0x1EE64, 0x1EE64),
    (0x1EE67, 0x1EE6A),
    (0x1EE6C, 0x1EE72),
    (0x1EE74, 0x1EE77),
    (0x1EE79, 0x1EE7C),
    (0x1EE7E, 0x1EE7E),
    (0x1EE80, 0x1EE89),
    (0x1EE8B, 0x1EE9B),
    (0x1EEA1, 0x1EEA3),
    (0x1EEA5, 0x1EEA9),
    (0x1EEAB, 0x1EEBB),
    (0x20000, 0x2A6DF),
    (0x2A700, 0x2B739),
    (0x2B740, 0x2B81D),
    (0x2B820, 0x2CEA1),
    (0x2CEB0, 0x2EBE0),
    (0x2EBF0, 0x2EE5D),
    (0x2F800, 0x2FA1D),
    (0x30000, 0x3134A),
    (0x31350, 0x323AF),
];

/// `XID_Continue` の非 ASCII の範囲（昇順・両端を含む）。
const XID_CONTINUE_NON_ASCII: &[(u32, u32)] = &[
    (0xAA, 0xAA),
    (0xB5, 0xB5),
    (0xB7, 0xB7),
    (0xBA, 0xBA),
    (0xC0, 0xD6),
    (0xD8, 0xF6),
    (0xF8, 0x2C1),
    (0x2C6, 0x2D1),
    (0x2E0, 0x2E4),
    (0x2EC, 0x2EC),
    (0x2EE, 0x2EE),
    (0x300, 0x374),
    (0x376, 0x377),
    (0x37B, 0x37D),
    (0x37F, 0x37F),
    (0x386, 0x38A),
    (0x38C, 0x38C),
    (0x38E, 0x3A1),
    (0x3A3, 0x3F5),
    (0x3F7, 0x481),
    (0x483, 0x487),
    (0x48A, 0x52F),
    (0x531, 0x556),
    (0x559, 0x559),
    (0x560, 0x588),
    (0x591, 0x5BD),
    (0x5BF, 0x5BF),
    (0x5C1, 0x5C2),
    (0x5C4, 0x5C5),
    (0x5C7, 0x5C7),
    (0x5D0, 0x5EA),
    (0x5EF, 0x5F2),
    (0x610, 0x61A),
    (0x620, 0x669),
    (0x66E, 0x6D3),
    (0x6D5, 0x6DC),
    (0x6DF, 0x6E8),
    (0x6EA, 0x6FC),
    (0x6FF, 0x6FF),
    (0x710, 0x74A),
    (0x74D, 0x7B1),
    (0x7C0, 0x7F5),
    (0x7FA, 0x7FA),
    (0x7FD, 0x7FD),
    (0x800, 0x82D),
    (0x840, 0x85B),
    (0x860, 0x86A),
    (0x870, 0x887),
    (0x889, 0x88E),
    (0x897, 0x8E1),
    (0x8E3, 0x963),
    (0x966, 0x96F),
    (0x971, 0x983),
    (0x985, 0x98C),
    (0x98F, 0x990),
    (0x993, 0x9A8),
    (0x9AA, 0x9B0),
    (0x9B2, 0x9B2),
    (0x9B6, 0x9B9),
    (0x9BC, 0x9C4),
    (0x9C7, 0x9C8),
    (0x9CB, 0x9CE),
    (0x9D7, 0x9D7),
    (0x9DC, 0x9DD),
    (0x9DF, 0x9E3),
    (0x9E6, 0x9F1),
    (0x9FC, 0x9FC),
    (0x9FE, 0x9FE),
    (0xA01, 0xA03),
    (0xA05, 0xA0A),
    (0xA0F, 0xA10),
    (0xA13, 0xA28),
    (0xA2A, 0xA30),
    (0xA32, 0xA33),
    (0xA35, 0xA36),
    (0xA38, 0xA39),
    (0xA3C, 0xA3C),
    (0xA3E, 0xA42),
    (0xA47, 0xA48),
    (0xA4B, 0xA4D),
    (0xA51, 0xA51),
    (0xA59, 0xA5C),
    (0xA5E, 0xA5E),
    (0xA66, 0xA75),
    (0xA81, 0xA83),
    (0xA85, 0xA8D),
    (0xA8F, 0xA91),
    (0xA93, 0xAA8),
    (0xAAA, 0xAB0),
    (0xAB2, 0xAB3),
    (0xAB5, 0xAB9),
    (0xABC, 0xAC5),
    (0xAC7, 0xAC9),
    (0xACB, 0xACD),
    (0xAD0, 0xAD0),
    (0xAE0, 0xAE3),
    (0xAE6, 0xAEF),
    (0xAF9, 0xAFF),
    (0xB01, 0xB03),
    (0xB05, 0xB0C),
    (0xB0F, 0xB10),
    (0xB13, 0xB28),
    (0xB2A, 0xB30),
    (0xB32, 0xB33),
    (0xB35, 0xB39),
    (0xB3C, 0xB44),
    (0xB47, 0xB48),
    (0xB4B, 0xB4D),
    (0xB55, 0xB57),
    (0xB5C, 0xB5D),
    (0xB5F, 0xB63),
    (0xB66, 0xB6F),
    (0xB71, 0xB71),
    (0xB82, 0xB83),
    (0xB85, 0xB8A),
    (0xB8E, 0xB90),
    (0xB92, 0xB95),
    (0xB99, 0xB9A),
    (0xB9C, 0xB9C),
    (0xB9E, 0xB9F),
    (0xBA3, 0xBA4),
    (0xBA8, 0xBAA),
    (0xBAE, 0xBB9),
    (0xBBE, 0xBC2),
    (0xBC6, 0xBC8),
    (0xBCA, 0xBCD),
    (0xBD0, 0xBD0),
    (0xBD7, 0xBD7),
    (0xBE6, 0xBEF),
    (0xC00, 0xC0C),
    (0xC0E, 0xC10),
    (0xC12, 0xC28),
    (0xC2A, 0xC39),
    (0xC3C, 0xC44),
    (0xC46, 0xC48),
    (0xC4A, 0xC4D),
    (0xC55, 0xC56),
    (0xC58, 0xC5A),
    (0xC5D, 0xC5D),
    (0xC60, 0xC63),
    (0xC66, 0xC6F),
    (0xC80, 0xC83),
    (0xC85, 0xC8C),
    (0xC8E, 0xC90),
    (0xC92, 0xCA8),
    (0xCAA, 0xCB3),
    (0xCB5, 0xCB9),
    (0xCBC, 0xCC4),
    (0xCC6, 0xCC8),
    (0xCCA, 0xCCD),
    (0xCD5, 0xCD6),
    (0xCDD, 0xCDE),
    (0xCE0, 0xCE3),
    (0xCE6, 0xCEF),
    (0xCF1, 0xCF3),
    (0xD00, 0xD0C),
    (0xD0E, 0xD10),
    (0xD12, 0xD44),
    (0xD46, 0xD48),
    (0xD4A, 0xD4E),
    (0xD54, 0xD57),
    (0xD5F, 0xD63),
    (0xD66, 0xD6F),
    (0xD7A, 0xD7F),
    (0xD81, 0xD83),
    (0xD85, 0xD96),
    (0xD9A, 0xDB1),
    (0xDB3, 0xDBB),
    (0xDBD, 0xDBD),
    (0xDC0, 0xDC6),
    (0xDCA, 0xDCA),
    (0xDCF, 0xDD4),
    (0xDD6, 0xDD6),
    (0xDD8, 0xDDF),
    (0xDE6, 0xDEF),
    (0xDF2, 0xDF3),
    (0xE01, 0xE3A),
    (0xE40, 0xE4E),
    (0xE50, 0xE59),
    (0xE81, 0xE82),
    (0xE84, 0xE84),
    (0xE86, 0xE8A),
    (0xE8C, 0xEA3),
    (0xEA5, 0xEA5),
    (0xEA7, 0xEBD),
    (0xEC0, 0xEC4),
    (0xEC6, 0xEC6),
    (0xEC8, 0xECE),
    (0xED0, 0xED9),
    (0xEDC, 0xEDF),
    (0xF00, 0xF00),
    (0xF18, 0xF19),
    (0xF20, 0xF29),
    (0xF35, 0xF35),
    (0xF37, 0xF37),
    (0xF39, 0xF39),
    (0xF3E, 0xF47),
    (0xF49, 0xF6C),
    (0xF71, 0xF84),
    (0xF86, 0xF97),
    (0xF99, 0xFBC),
    (0xFC6, 0xFC6),
    (0x1000, 0x1049),
    (0x1050, 0x109D),
    (0x10A0, 0x10C5),
    (0x10C7, 0x10C7),
    (0x10CD, 0x10CD),
    (0x10D0, 0x10FA),
    (0x10FC, 0x1248),
    (0x124A, 0x124D),
    (0x1250, 0x1256),
    (0x1258, 0x1258),
    (0x125A, 0x125D),
    (0x1260, 0x1288),
    (0x128A, 0x128D),
    (0x1290, 0x12B0),
    (0x12B2, 0x12B5),
    (0x12B8, 0x12BE),
    (0x12C0, 0x12C0),
    (0x12C2, 0x12C5),
    (0x12C8, 0x12D6),
    (0x12D8, 0x1310),
    (0x1312, 0x1315),
    (0x1318, 0x135A),
    (0x135D, 0x135F),
    (0x1369, 0x1371),
    (0x1380, 0x138F),
    (0x13A0, 0x13F5),
    (0x13F8, 0x13FD),
    (0x1401, 0x166C),
    (0x166F, 0x167F),
    (0x1681, 0x169A),
    (0x16A0, 0x16EA),
    (0x16EE, 0x16F8),
    (0x1700, 0x1715),
    (0x171F, 0x1734),
    (0x1740, 0x1753),
    (0x1760, 0x176C),
    (0x176E, 0x1770),
    (0x1772, 0x1773),
    (0x1780, 0x17D3),
    (0x17D7, 0x17D7),
    (0x17DC, 0x17DD),
    (0x17E0, 0x17E9),
    (0x180B, 0x180D),
    (0x180F, 0x1819),
    (0x1820, 0x1878),
    (0x1880, 0x18AA),
    (0x18B0, 0x18F5),
    (0x1900, 0x191E),
    (0x1920, 0x192B),
    (0x1930, 0x193B),
    (0x1946, 0x196D),
    (0x1970, 0x1974),
    (0x1980, 0x19AB),
    (0x19B0, 0x19C9),
    (0x19D0, 0x19DA),
    (0x1A00, 0x1A1B),
    (0x1A20, 0x1A5E),
    (0x1A60, 0x1A7C),
    (0x1A7F, 0x1A89),
    (0x1A90, 0x1A99),
    (0x1AA7, 0x1AA7),
    (0x1AB0, 0x1ABD),
    (0x1ABF, 0x1ACE),
    (0x1B00, 0x1B4C),
    (0x1B50, 0x1B59),
    (0x1B6B, 0x1B73),
    (0x1B80, 0x1BF3),
    (0x1C00, 0x1C37),
    (0x1C40, 0x1C49),
    (0x1C4D, 0x1C7D),
    (0x1C80, 0x1C8A),
    (0x1C90, 0x1CBA),
    (0x1CBD, 0x1CBF),
    (0x1CD0, 0x1CD2),
    (0x1CD4, 0x1CFA),
    (0x1D00, 0x1F15),
    (0x1F18, 0x1F1D),
    (0x1F20, 0x1F45),
    (0x1F48, 0x1F4D),
    (0x1F50, 0x1F57),
    (0x1F59, 0x1F59),
    (0x1F5B, 0x1F5B),
    (0x1F5D, 0x1F5D),
    (0x1F5F, 0x1F7D),
    (0x1F80, 0x1FB4),
    (0x1FB6, 0x1FBC),
    (0x1FBE, 0x1FBE),
    (0x1FC2, 0x1FC4),
    (0x1FC6, 0x1FCC),
    (0x1FD0, 0x1FD3),
    (0x1FD6, 0x1FDB),
    (0x1FE0, 0x1FEC),
    (0x1FF2, 0x1FF4),
    (0x1FF6, 0x1FFC),
    (0x200C, 0x200D),
    (0x203F, 0x2040),
    (0x2054, 0x2054),
    (0x2071, 0x2071),
    (0x207F, 0x207F),
    (0x2090, 0x209C),
    (0x20D0, 0x20DC),
    (0x20E1, 0x20E1),
    (0x20E5, 0x20F0),
    (0x2102, 0x2102),
    (0x2107, 0x2107),
    (0x210A, 0x2113),
    (0x2115, 0x2115),
    (0x2118, 0x211D),
    (0x2124, 0x2124),
    (0x2126, 0x2126),
    (0x2128, 0x2128),
    (0x212A, 0x2139),
    (0x213C, 0x213F),
    (0x2145, 0x2149),
    (0x214E, 0x214E),
    (0x2160, 0x2188),
    (0x2C00, 0x2CE4),
    (0x2CEB, 0x2CF3),
    (0x2D00, 0x2D25),
    (0x2D27, 0x2D27),
    (0x2D2D, 0x2D2D),
    (0x2D30, 0x2D67),
    (0x2D6F, 0x2D6F),
    (0x2D7F, 0x2D96),
    (0x2DA0, 0x2DA6),
    (0x2DA8, 0x2DAE),
    (0x2DB0, 0x2DB6),
    (0x2DB8, 0x2DBE),
    (0x2DC0, 0x2DC6),
    (0x2DC8, 0x2DCE),
    (0x2DD0, 0x2DD6),
    (0x2DD8, 0x2DDE),
    (0x2DE0, 0x2DFF),
    (0x3005, 0x3007),
    (0x3021, 0x302F),
    (0x3031, 0x3035),
    (0x3038, 0x303C),
    (0x3041, 0x3096),
    (0x3099, 0x309A),
    (0x309D, 0x309F),
    (0x30A1, 0x30FF),
    (0x3105, 0x312F),
    (0x3131, 0x318E),
    (0x31A0, 0x31BF),
    (0x31F0, 0x31FF),
    (0x3400, 0x4DBF),
    (0x4E00, 0xA48C),
    (0xA4D0, 0xA4FD),
    (0xA500, 0xA60C),
    (0xA610, 0xA62B),
    (0xA640, 0xA66F),
    (0xA674, 0xA67D),
    (0xA67F, 0xA6F1),
    (0xA717, 0xA71F),
    (0xA722, 0xA788),
    (0xA78B, 0xA7CD),
    (0xA7D0, 0xA7D1),
    (0xA7D3, 0xA7D3),
    (0xA7D5, 0xA7DC),
    (0xA7F2, 0xA827),
    (0xA82C, 0xA82C),
    (0xA840, 0xA873),
    (0xA880, 0xA8C5),
    (0xA8D0, 0xA8D9),
    (0xA8E0, 0xA8F7),
    (0xA8FB, 0xA8FB),
    (0xA8FD, 0xA92D),
    (0xA930, 0xA953),
    (0xA960, 0xA97C),
    (0xA980, 0xA9C0),
    (0xA9CF, 0xA9D9),
    (0xA9E0, 0xA9FE),
    (0xAA00, 0xAA36),
    (0xAA40, 0xAA4D),
    (0xAA50, 0xAA59),
    (0xAA60, 0xAA76),
    (0xAA7A, 0xAAC2),
    (0xAADB, 0xAADD),
    (0xAAE0, 0xAAEF),
    (0xAAF2, 0xAAF6),
    (0xAB01, 0xAB06),
    (0xAB09, 0xAB0E),
    (0xAB11, 0xAB16),
    (0xAB20, 0xAB26),
    (0xAB28, 0xAB2E),
    (0xAB30, 0xAB5A),
    (0xAB5C, 0xAB69),
    (0xAB70, 0xABEA),
    (0xABEC, 0xABED),
    (0xABF0, 0xABF9),
    (0xAC00, 0xD7A3),
    (0xD7B0, 0xD7C6),
    (0xD7CB, 0xD7FB),
    (0xF900, 0xFA6D),
    (0xFA70, 0xFAD9),
    (0xFB00, 0xFB06),
    (0xFB13, 0xFB17),
    (0xFB1D, 0xFB28),
    (0xFB2A, 0xFB36),
    (0xFB38, 0xFB3C),
    (0xFB3E, 0xFB3E),
    (0xFB40, 0xFB41),
    (0xFB43, 0xFB44),
    (0xFB46, 0xFBB1),
    (0xFBD3, 0xFC5D),
    (0xFC64, 0xFD3D),
    (0xFD50, 0xFD8F),
    (0xFD92, 0xFDC7),
    (0xFDF0, 0xFDF9),
    (0xFE00, 0xFE0F),
    (0xFE20, 0xFE2F),
    (0xFE33, 0xFE34),
    (0xFE4D, 0xFE4F),
    (0xFE71, 0xFE71),
    (0xFE73, 0xFE73),
    (0xFE77, 0xFE77),
    (0xFE79, 0xFE79),
    (0xFE7B, 0xFE7B),
    (0xFE7D, 0xFE7D),
    (0xFE7F, 0xFEFC),
    (0xFF10, 0xFF19),
    (0xFF21, 0xFF3A),
    (0xFF3F, 0xFF3F),
    (0xFF41, 0xFF5A),
    (0xFF65, 0xFFBE),
    (0xFFC2, 0xFFC7),
    (0xFFCA, 0xFFCF),
    (0xFFD2, 0xFFD7),
    (0xFFDA, 0xFFDC),
    (0x10000, 0x1000B),
    (0x1000D, 0x10026),
    (0x10028, 0x1003A),
    (0x1003C, 0x1003D),
    (0x1003F, 0x1004D),
    (0x10050, 0x1005D),
    (0x10080, 0x100FA),
    (0x10140, 0x10174),
    (0x101FD, 0x101FD),
    (0x10280, 0x1029C),
    (0x102A0, 0x102D0),
    (0x102E0, 0x102E0),
    (0x10300, 0x1031F),
    (0x1032D, 0x1034A),
    (0x10350, 0x1037A),
    (0x10380, 0x1039D),
    (0x103A0, 0x103C3),
    (0x103C8, 0x103CF),
    (0x103D1, 0x103D5),
    (0x10400, 0x1049D),
    (0x104A0, 0x104A9),
    (0x104B0, 0x104D3),
    (0x104D8, 0x104FB),
    (0x10500, 0x10527),
    (0x10530, 0x10563),
    (0x10570, 0x1057A),
    (0x1057C, 0x1058A),
    (0x1058C, 0x10592),
    (0x10594, 0x10595),
    (0x10597, 0x105A1),
    (0x105A3, 0x105B1),
    (0x105B3, 0x105B9),
    (0x105BB, 0x105BC),
    (0x105C0, 0x105F3),
    (0x10600, 0x10736),
    (0x10740, 0x10755),
    (0x10760, 0x10767),
    (0x10780, 0x10785),
    (0x10787, 0x107B0),
    (0x107B2, 0x107BA),
    (0x10800, 0x10805),
    (0x10808, 0x10808),
    (0x1080A, 0x10835),
    (0x10837, 0x10838),
    (0x1083C, 0x1083C),
    (0x1083F, 0x10855),
    (0x10860, 0x10876),
    (0x10880, 0x1089E),
    (0x108E0, 0x108F2),
    (0x108F4, 0x108F5),
    (0x10900, 0x10915),
    (0x10920, 0x10939),
    (0x10980, 0x109B7),
    (0x109BE, 0x109BF),
    (0x10A00, 0x10A03),
    (0x10A05, 0x10A06),
    (0x10A0C, 0x10A13),
    (0x10A15, 0x10A17),
    (0x10A19, 0x10A35),
    (0x10A38, 0x10A3A),
    (0x10A3F, 0x10A3F),
    (0x10A60, 0x10A7C),
    (0x10A80, 0x10A9C),
    (0x10AC0, 0x10AC7),
    (0x10AC9, 0x10AE6),
    (0x10B00, 0x10B35),
    (0x10B40, 0x10B55),
    (0x10B60, 0x10B72),
    (0x10B80, 0x10B91),
    (0x10C00, 0x10C48),
    (0x10C80, 0x10CB2),
    (0x10CC0, 0x10CF2),
    (0x10D00, 0x10D27),
    (0x10D30, 0x10D39),
    (0x10D40, 0x10D65),
    (0x10D69, 0x10D6D),
    (0x10D6F, 0x10D85),
    (0x10E80, 0x10EA9),
    (0x10EAB, 0x10EAC),
    (0x10EB0, 0x10EB1),
    (0x10EC2, 0x10EC4),
    (0x10EFC, 0x10F1C),
    (0x10F27, 0x10F27),
    (0x10F30, 0x10F50),
    (0x10F70, 0x10F85),
    (0x10FB0, 0x10FC4),
    (0x10FE0, 0x10FF6),
    (0x11000, 0x11046),
    (0x11066, 0x11075),
    (0x1107F, 0x110BA),
    (0x110C2, 0x110C2),
    (0x110D0, 0x110E8),
    (0x110F0, 0x110F9),
    (0x11100, 0x11134),
    (0x11136, 0x1113F),
    (0x11144, 0x11147),
    (0x11150, 0x11173),
    (0x11176, 0x11176),
    (0x11180, 0x111C4),
    (0x111C9, 0x111CC),
    (0x111CE, 0x111DA),
    (0x111DC, 0x111DC),
    (0x11200, 0x11211),
    (0x11213, 0x11237),
    (0x1123E, 0x11241),
    (0x11280, 0x11286),
    (0x11288, 0x11288),
    (0x1128A, 0x1128D),
    (0x1128F, 0x1129D),
    (0x1129F, 0x112A8),
    (0x112B0, 0x112EA),
    (0x112F0, 0x112F9),
    (0x11300, 0x11303),
    (0x11305, 0x1130C),
    (0x1130F, 0x11310),
    (0x11313, 0x11328),
    (0x1132A, 0x11330),
    (0x11332, 0x11333),
    (0x11335, 0x11339),
    (0x1133B, 0x11344),
    (0x11347, 0x11348),
    (0x1134B, 0x1134D),
    (0x11350, 0x11350),
    (0x11357, 0x11357),
    (0x1135D, 0x11363),
    (0x11366, 0x1136C),
    (0x11370, 0x11374),
    (0x11380, 0x11389),
    (0x1138B, 0x1138B),
    (0x1138E, 0x1138E),
    (0x11390, 0x113B5),
    (0x113B7, 0x113C0),
    (0x113C2, 0x113C2),
    (0x113C5, 0x113C5),
    (0x113C7, 0x113CA),
    (0x113CC, 0x113D3),
    (0x113E1, 0x113E2),
    (0x11400, 0x1144A),
    (0x11450, 0x11459),
    (0x1145E, 0x11461),
    (0x11480, 0x114C5),
    (0x114C7, 0x114C7),
    (0x114D0, 0x114D9),
    (0x11580, 0x115B5),
    (0x115B8, 0x115C0),
    (0x115D8, 0x115DD),
    (0x11600, 0x11640),
    (0x11644, 0x11644),
    (0x11650, 0x11659),
    (0x11680, 0x116B8),
    (0x116C0, 0x116C9),
    (0x116D0, 0x116E3),
    (0x11700, 0x1171A),
    (0x1171D, 0x1172B),
    (0x11730, 0x11739),
    (0x11740, 0x11746),
    (0x11800, 0x1183A),
    (0x118A0, 0x118E9),
    (0x118FF, 0x11906),
    (0x11909, 0x11909),
    (0x1190C, 0x11913),
    (0x11915, 0x11916),
    (0x11918, 0x11935),
    (0x11937, 0x11938),
    (0x1193B, 0x11943),
    (0x11950, 0x11959),
    (0x119A0, 0x119A7),
    (0x119AA, 0x119D7),
    (0x119DA, 0x119E1),
    (0x119E3, 0x119E4),
    (0x11A00, 0x11A3E),
    (0x11A47, 0x11A47),
    (0x11A50, 0x11A99),
    (0x11A9D, 0x11A9D),
    (0x11AB0, 0x11AF8),
    (0x11BC0, 0x11BE0),
    (0x11BF0, 0x11BF9),
    (0x11C00, 0x11C08),
    (0x11C0A, 0x11C36),
    (0x11C38, 0x11C40),
    (0x11C50, 0x11C59),
    (0x11C72, 0x11C8F),
    (0x11C92, 0x11CA7),
    (0x11CA9, 0x11CB6),
    (0x11D00, 0x11D06),
    (0x11D08, 0x11D09),
    (0x11D0B, 0x11D36),
    (0x11D3A, 0x11D3A),
    (0x11D3C, 0x11D3D),
    (0x11D3F, 0x11D47),
    (0x11D50, 0x11D59),
    (0x11D60, 0x11D65),
    (0x11D67, 0x11D68),
    (0x11D6A, 0x11D8E),
    (0x11D90, 0x11D91),
    (0x11D93, 0x11D98),
    (0x11DA0, 0x11DA9),
    (0x11EE0, 0x11EF6),
    (0x11F00, 0x11F10),
    (0x11F12, 0x11F3A),
    (0x11F3E, 0x11F42),
    (0x11F50, 0x11F5A),
    (0x11FB0, 0x11FB0),
    (0x12000, 0x12399),
    (0x12400, 0x1246E),
    (0x12480, 0x12543),
    (0x12F90, 0x12FF0),
    (0x13000, 0x1342F),
    (0x13440, 0x13455),
    (0x13460, 0x143FA),
    (0x14400, 0x14646),
    (0x16100, 0x16139),
    (0x16800, 0x16A38),
    (0x16A40, 0x16A5E),
    (0x16A60, 0x16A69),
    (0x16A70, 0x16ABE),
    (0x16AC0, 0x16AC9),
    (0x16AD0, 0x16AED),
    (0x16AF0, 0x16AF4),
    (0x16B00, 0x16B36),
    (0x16B40, 0x16B43),
    (0x16B50, 0x16B59),
    (0x16B63, 0x16B77),
    (0x16B7D, 0x16B8F),
    (0x16D40, 0x16D6C),
    (0x16D70, 0x16D79),
    (0x16E40, 0x16E7F),
    (0x16F00, 0x16F4A),
    (0x16F4F, 0x16F87),
    (0x16F8F, 0x16F9F),
    (0x16FE0, 0x16FE1),
    (0x16FE3, 0x16FE4),
    (0x16FF0, 0x16FF1),
    (0x17000, 0x187F7),
    (0x18800, 0x18CD5),
    (0x18CFF, 0x18D08),
    (0x1AFF0, 0x1AFF3),
    (0x1AFF5, 0x1AFFB),
    (0x1AFFD, 0x1AFFE),
    (0x1B000, 0x1B122),
    (0x1B132, 0x1B132),
    (0x1B150, 0x1B152),
    (0x1B155, 0x1B155),
    (0x1B164, 0x1B167),
    (0x1B170, 0x1B2FB),
    (0x1BC00, 0x1BC6A),
    (0x1BC70, 0x1BC7C),
    (0x1BC80, 0x1BC88),
    (0x1BC90, 0x1BC99),
    (0x1BC9D, 0x1BC9E),
    (0x1CCF0, 0x1CCF9),
    (0x1CF00, 0x1CF2D),
    (0x1CF30, 0x1CF46),
    (0x1D165, 0x1D169),
    (0x1D16D, 0x1D172),
    (0x1D17B, 0x1D182),
    (0x1D185, 0x1D18B),
    (0x1D1AA, 0x1D1AD),
    (0x1D242, 0x1D244),
    (0x1D400, 0x1D454),
    (0x1D456, 0x1D49C),
    (0x1D49E, 0x1D49F),
    (0x1D4A2, 0x1D4A2),
    (0x1D4A5, 0x1D4A6),
    (0x1D4A9, 0x1D4AC),
    (0x1D4AE, 0x1D4B9),
    (0x1D4BB, 0x1D4BB),
    (0x1D4BD, 0x1D4C3),
    (0x1D4C5, 0x1D505),
    (0x1D507, 0x1D50A),
    (0x1D50D, 0x1D514),
    (0x1D516, 0x1D51C),
    (0x1D51E, 0x1D539),
    (0x1D53B, 0x1D53E),
    (0x1D540, 0x1D544),
    (0x1D546, 0x1D546),
    (0x1D54A, 0x1D550),
    (0x1D552, 0x1D6A5),
    (0x1D6A8, 0x1D6C0),
    (0x1D6C2, 0x1D6DA),
    (0x1D6DC, 0x1D6FA),
    (0x1D6FC, 0x1D714),
    (0x1D716, 0x1D734),
    (0x1D736, 0x1D74E),
    (0x1D750, 0x1D76E),
    (0x1D770, 0x1D788),
    (0x1D78A, 0x1D7A8),
    (0x1D7AA, 0x1D7C2),
    (0x1D7C4, 0x1D7CB),
    (0x1D7CE, 0x1D7FF),
    (0x1DA00, 0x1DA36),
    (0x1DA3B, 0x1DA6C),
    (0x1DA75, 0x1DA75),
    (0x1DA84, 0x1DA84),
    (0x1DA9B, 0x1DA9F),
    (0x1DAA1, 0x1DAAF),
    (0x1DF00, 0x1DF1E),
    (0x1DF25, 0x1DF2A),
    (0x1E000, 0x1E006),
    (0x1E008, 0x1E018),
    (0x1E01B, 0x1E021),
    (0x1E023, 0x1E024),
    (0x1E026, 0x1E02A),
    (0x1E030, 0x1E06D),
    (0x1E08F, 0x1E08F),
    (0x1E100, 0x1E12C),
    (0x1E130, 0x1E13D),
    (0x1E140, 0x1E149),
    (0x1E14E, 0x1E14E),
    (0x1E290, 0x1E2AE),
    (0x1E2C0, 0x1E2F9),
    (0x1E4D0, 0x1E4F9),
    (0x1E5D0, 0x1E5FA),
    (0x1E7E0, 0x1E7E6),
    (0x1E7E8, 0x1E7EB),
    (0x1E7ED, 0x1E7EE),
    (0x1E7F0, 0x1E7FE),
    (0x1E800, 0x1E8C4),
    (0x1E8D0, 0x1E8D6),
    (0x1E900, 0x1E94B),
    (0x1E950, 0x1E959),
    (0x1EE00, 0x1EE03),
    (0x1EE05, 0x1EE1F),
    (0x1EE21, 0x1EE22),
    (0x1EE24, 0x1EE24),
    (0x1EE27, 0x1EE27),
    (0x1EE29, 0x1EE32),
    (0x1EE34, 0x1EE37),
    (0x1EE39, 0x1EE39),
    (0x1EE3B, 0x1EE3B),
    (0x1EE42, 0x1EE42),
    (0x1EE47, 0x1EE47),
    (0x1EE49, 0x1EE49),
    (0x1EE4B, 0x1EE4B),
    (0x1EE4D, 0x1EE4F),
    (0x1EE51, 0x1EE52),
    (0x1EE54, 0x1EE54),
    (0x1EE57, 0x1EE57),
    (0x1EE59, 0x1EE59),
    (0x1EE5B, 0x1EE5B),
    (0x1EE5D, 0x1EE5D),
    (0x1EE5F, 0x1EE5F),
    (0x1EE61, 0x1EE62),
    (0x1EE64, 0x1EE64),
    (0x1EE67, 0x1EE6A),
    (0x1EE6C, 0x1EE72),
    (0x1EE74, 0x1EE77),
    (0x1EE79, 0x1EE7C),
    (0x1EE7E, 0x1EE7E),
    (0x1EE80, 0x1EE89),
    (0x1EE8B, 0x1EE9B),
    (0x1EEA1, 0x1EEA3),
    (0x1EEA5, 0x1EEA9),
    (0x1EEAB, 0x1EEBB),
    (0x1FBF0, 0x1FBF9),
    (0x20000, 0x2A6DF),
    (0x2A700, 0x2B739),
    (0x2B740, 0x2B81D),
    (0x2B820, 0x2CEA1),
    (0x2CEB0, 0x2EBE0),
    (0x2EBF0, 0x2EE5D),
    (0x2F800, 0x2FA1D),
    (0x30000, 0x3134A),
    (0x31350, 0x323AF),
    (0xE0100, 0xE01EF),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xid_full_sets_and_leading_zero_float_suffix() {
        for src in ["\u{2118}", "a\u{5BF}", "\u{2160}x"] {
            let toks = tokenize(src).unwrap();
            assert_eq!(toks.len(), 1, "{src}");
            assert_eq!(toks[0].kind, TokenKind::Identifier, "{src}");
        }
        assert!(tokenize("\u{B2}").is_err());
        for (src, kind) in [("01f", NumberKind::F32), ("00h", NumberKind::F16)] {
            assert_eq!(all(src), vec![TokenKind::Number(kind)], "{src}");
        }
        assert!(tokenize("01i").is_err());
    }

    fn all(src: &str) -> Vec<TokenKind> {
        tokenize(src).unwrap().iter().map(|t| t.kind).collect()
    }

    fn sig(src: &str) -> Vec<TokenKind> {
        tokenize(src)
            .unwrap()
            .iter()
            .filter(|t| !t.is_trivia())
            .map(|t| t.kind)
            .collect()
    }

    fn sym(s: Symbol) -> TokenKind {
        TokenKind::Symbol(s)
    }

    fn num(src: &str) -> NumberKind {
        match sig(src).as_slice() {
            [TokenKind::Number(k)] => *k,
            other => panic!("{src:?}: {other:?}"),
        }
    }

    fn err(src: &str) -> SyntaxError {
        tokenize(src).unwrap_err()
    }

    #[test]
    fn blank_characters() {
        for c in [
            '\u{20}', '\u{9}', '\u{A}', '\u{B}', '\u{C}', '\u{D}', '\u{85}', '\u{200E}',
            '\u{200F}', '\u{2028}', '\u{2029}',
        ] {
            let s = format!("{c}");
            assert_eq!(all(&s), vec![TokenKind::Blankspace], "{c:?}");
        }
        assert_eq!(
            all(" \t\n a"),
            vec![TokenKind::Blankspace, TokenKind::Identifier]
        );
        for c in ['\u{A0}', '\u{3000}', '\u{2003}'] {
            let s = format!("a{c}");
            let e = err(&s);
            assert_eq!(e.message(), "unexpected character");
            assert_eq!(e.span(), Span::new(1, u32::try_from(c.len_utf8()).unwrap()));
        }
    }

    #[test]
    fn line_comments() {
        for nl in [
            '\u{A}', '\u{B}', '\u{C}', '\u{D}', '\u{85}', '\u{2028}', '\u{2029}',
        ] {
            let s = format!("// x{nl}y");
            assert_eq!(
                all(&s),
                vec![
                    TokenKind::LineComment,
                    TokenKind::Blankspace,
                    TokenKind::Identifier
                ],
                "{nl:?}"
            );
        }
        assert_eq!(all("//"), vec![TokenKind::LineComment]);
        assert_eq!(all("// 末尾"), vec![TokenKind::LineComment]);
    }

    #[test]
    fn block_comments() {
        assert_eq!(all("/**/"), vec![TokenKind::BlockComment]);
        assert_eq!(all("/* a /* b */ c */"), vec![TokenKind::BlockComment]);
        assert_eq!(
            all("/* a */b/* c */"),
            vec![
                TokenKind::BlockComment,
                TokenKind::Identifier,
                TokenKind::BlockComment
            ]
        );
        for src in ["/* a", "/* a /* b */", "/*/", "x /*", "/* 🙂"] {
            let e = err(src);
            let start = u32::try_from(src.find("/*").unwrap()).unwrap();
            assert_eq!(e.message(), "unterminated block comment", "{src:?}");
            assert_eq!(e.span(), Span::new(start, 2), "{src:?}");
        }
    }

    #[test]
    fn identifiers() {
        assert_eq!(sig("abc _x x1 A_b"), vec![TokenKind::Identifier; 4]);
        assert_eq!(sig("_"), vec![sym(Symbol::Underscore)]);
        assert_eq!(sig("_1"), vec![TokenKind::Identifier]);
        assert_eq!(sig("変数 café Δx"), vec![TokenKind::Identifier; 3]);
        assert_eq!(sig("fn var struct"), vec![TokenKind::Identifier; 3]);
        let e = err("a __x");
        assert_eq!(
            e.message(),
            "identifier must not start with two underscores"
        );
        assert_eq!(e.span(), Span::new(2, 3));
        assert_eq!(err("__").span(), Span::new(0, 2));
        assert_eq!(err("🙂").message(), "unexpected character");
        assert_eq!(err("a 🙂").span(), Span::new(2, 4));
    }

    #[test]
    fn numbers() {
        let cases: &[(&str, NumberKind)] = &[
            ("0", NumberKind::AbstractInt),
            ("123", NumberKind::AbstractInt),
            ("0i", NumberKind::I32),
            ("12i", NumberKind::I32),
            ("0u", NumberKind::U32),
            ("12u", NumberKind::U32),
            ("0x1F", NumberKind::AbstractInt),
            ("0Xab", NumberKind::AbstractInt),
            ("0x1fi", NumberKind::I32),
            ("0xFu", NumberKind::U32),
            ("0f", NumberKind::F32),
            ("0h", NumberKind::F16),
            ("12f", NumberKind::F32),
            ("12h", NumberKind::F16),
            ("1.", NumberKind::AbstractFloat),
            ("1.5", NumberKind::AbstractFloat),
            (".5", NumberKind::AbstractFloat),
            ("1.5f", NumberKind::F32),
            (".5h", NumberKind::F16),
            ("1e3", NumberKind::AbstractFloat),
            ("1E+3f", NumberKind::F32),
            ("1.5e-3h", NumberKind::F16),
            ("01.5", NumberKind::AbstractFloat),
            ("0x1.8p3", NumberKind::AbstractFloat),
            ("0x.8p3f", NumberKind::F32),
            ("0x1.p-2h", NumberKind::F16),
            ("0x1p4", NumberKind::AbstractFloat),
            ("0x1.8", NumberKind::AbstractFloat),
            ("0x1.8f", NumberKind::AbstractFloat),
            ("0x1.", NumberKind::AbstractFloat),
        ];
        for &(src, kind) in cases {
            assert_eq!(num(src), kind, "{src}");
        }
        for src in [
            "01", "0x", "1e", "1e+", "0x1p", "1.0u", "0x1h", "1_0", "2x", "1.2.3", "1.0i", "00",
            "0x.", "0xg", "1é",
        ] {
            let e = err(src);
            assert_eq!(e.message(), "invalid numeric literal", "{src}");
            assert_eq!(
                e.span(),
                Span::new(0, u32::try_from(src.len()).unwrap()),
                "{src}"
            );
        }
        assert_eq!(
            sig("1+2"),
            vec![
                TokenKind::Number(NumberKind::AbstractInt),
                sym(Symbol::Plus),
                TokenKind::Number(NumberKind::AbstractInt)
            ]
        );
        assert_eq!(sig("0x1e+5").len(), 3);
        assert_eq!(
            sig("a.x"),
            vec![
                TokenKind::Identifier,
                sym(Symbol::Period),
                TokenKind::Identifier
            ]
        );
    }

    #[test]
    fn symbols_longest_match() {
        let cases: &[(&str, Symbol)] = &[
            ("&", Symbol::And),
            ("&&", Symbol::AndAnd),
            ("->", Symbol::Arrow),
            ("@", Symbol::At),
            ("/", Symbol::ForwardSlash),
            ("!", Symbol::Bang),
            ("[", Symbol::BracketLeft),
            ("]", Symbol::BracketRight),
            ("{", Symbol::BraceLeft),
            ("}", Symbol::BraceRight),
            (":", Symbol::Colon),
            (",", Symbol::Comma),
            ("=", Symbol::Equal),
            ("==", Symbol::EqualEqual),
            ("!=", Symbol::NotEqual),
            (">", Symbol::GreaterThan),
            (">=", Symbol::GreaterThanEqual),
            (">>", Symbol::ShiftRight),
            ("<", Symbol::LessThan),
            ("<=", Symbol::LessThanEqual),
            ("<<", Symbol::ShiftLeft),
            ("%", Symbol::Modulo),
            ("-", Symbol::Minus),
            ("--", Symbol::MinusMinus),
            (".", Symbol::Period),
            ("+", Symbol::Plus),
            ("++", Symbol::PlusPlus),
            ("|", Symbol::Or),
            ("||", Symbol::OrOr),
            ("(", Symbol::ParenLeft),
            (")", Symbol::ParenRight),
            (";", Symbol::Semicolon),
            ("*", Symbol::Star),
            ("~", Symbol::Tilde),
            ("^", Symbol::Xor),
            ("_", Symbol::Underscore),
            ("+=", Symbol::PlusEqual),
            ("-=", Symbol::MinusEqual),
            ("*=", Symbol::TimesEqual),
            ("/=", Symbol::DivisionEqual),
            ("%=", Symbol::ModuloEqual),
            ("&=", Symbol::AndEqual),
            ("|=", Symbol::OrEqual),
            ("^=", Symbol::XorEqual),
            (">>=", Symbol::ShiftRightAssign),
            ("<<=", Symbol::ShiftLeftAssign),
        ];
        for &(src, s) in cases {
            assert_eq!(all(src), vec![sym(s)], "{src}");
        }
        assert_eq!(
            sig("a->b"),
            vec![
                TokenKind::Identifier,
                sym(Symbol::Arrow),
                TokenKind::Identifier
            ]
        );
        assert_eq!(sig("@group(0)").first(), Some(&sym(Symbol::At)));
    }

    fn template_marks(src: &str) -> Vec<char> {
        let mut out = Vec::new();
        for k in sig(src) {
            match k {
                TokenKind::Symbol(Symbol::TemplateArgsStart) => out.push('['),
                TokenKind::Symbol(Symbol::TemplateArgsEnd) => out.push(']'),
                _ => {}
            }
        }
        out
    }

    #[test]
    fn identifier_unicode_classes() {
        for src in ["cafe\u{301}", "\u{3b1}\u{300}x", "a\u{b7}b"] {
            assert_eq!(sig(src), vec![TokenKind::Identifier], "{src}");
        }
        assert!(tokenize("a\u{b2}").is_err());
    }

    #[test]
    fn template_lists() {
        assert_eq!(template_marks("array<vec4<f32>>"), vec!['[', '[', ']', ']']);
        assert_eq!(
            all("array<vec4<f32>>")
                .iter()
                .filter(|k| **k == sym(Symbol::TemplateArgsEnd))
                .count(),
            2
        );
        assert_eq!(template_marks("var<storage, read_write>"), vec!['[', ']']);
        assert_eq!(template_marks("vec4 /*c*/ <f32>"), vec!['[', ']']);
        assert_eq!(template_marks("a<b>(c)"), vec!['[', ']']);
        assert_eq!(template_marks("f(a<b, c>d)"), vec!['[', ']']);
        for src in [
            "a < b || c > d",
            "x = a < b; z > w",
            "a << b",
            "a <= b",
            "a[b<c]>d",
            "a < b",
            "1 < 2 > 3",
        ] {
            assert_eq!(template_marks(src), Vec::<char>::new(), "{src}");
        }
        assert_eq!(template_marks("a[b<c>(d)]"), vec!['[', ']']);
        assert_eq!(template_marks("a[b<c]>d"), Vec::<char>::new());
        assert_eq!(template_marks("a < b -> c"), Vec::<char>::new());
        assert_eq!(template_marks("a<b> -> c"), vec!['[', ']']);
        let k = sig("a<b>=c");
        assert_eq!(
            k,
            vec![
                TokenKind::Identifier,
                sym(Symbol::TemplateArgsStart),
                TokenKind::Identifier,
                sym(Symbol::TemplateArgsEnd),
                sym(Symbol::Equal),
                TokenKind::Identifier
            ]
        );
        assert_eq!(sig("a >>= b").get(1), Some(&sym(Symbol::ShiftRightAssign)));
        assert_eq!(sig("a<<=b").get(1), Some(&sym(Symbol::ShiftLeftAssign)));
    }

    #[test]
    fn tokens_tile_the_source() {
        let src = "fn f(a: array<i32, 4>) -> f32 { /* x */ return 1.5e3f; } // end\n";
        let tokens = tokenize(src).unwrap();
        let mut at = 0u32;
        for t in &tokens {
            assert_eq!(t.span.offset, at);
            assert!(t.text(src).is_some());
            at += t.span.length;
        }
        assert_eq!(usize::try_from(at).unwrap(), src.len());
        assert_eq!(tokens[0].text(src), Some("fn"));
        assert_eq!(Token { ..tokens[0] }.text("x"), None);
    }

    #[test]
    fn diagnostic_positions() {
        let src = "ab\r\n変数 = $;";
        let e = err(src);
        assert_eq!(e.message(), "unexpected character");
        let d = e.to_diagnostic(src);
        let loc = d.location.unwrap();
        assert_eq!(
            (loc.line, loc.column, loc.offset, loc.length),
            (2, 10, 13, 1)
        );
        assert_eq!(
            d.severity,
            crate::compile_diagnostic::DiagnosticSeverity::Error
        );
        assert_eq!(d.message, "unexpected character");
        let src = "🙂\n  🙂";
        let e = err(src);
        let loc = e.to_diagnostic(src).location.unwrap();
        assert_eq!((loc.line, loc.column, loc.offset, loc.length), (1, 1, 0, 4));
        assert!(e.to_diagnostic("").location.is_none());
    }

    #[test]
    fn source_len_bounds() {
        assert_eq!(source_len(0), Ok(0));
        assert_eq!(source_len(usize::try_from(u32::MAX).unwrap()), Ok(u32::MAX));
        let e = source_len(usize::try_from(u32::MAX).unwrap() + 1).unwrap_err();
        assert_eq!(e.message(), "source too large");
        assert_eq!(e.span(), Span::new(0, 0));
        assert!(source_len(usize::MAX).is_err());
        let d = e.to_diagnostic("x");
        let loc = d.location.unwrap();
        assert_eq!((loc.line, loc.column, loc.offset, loc.length), (1, 1, 0, 0));
    }

    #[test]
    fn deep_nesting_does_not_overflow_stack() {
        let mut src = String::new();
        for _ in 0..50_000 {
            src.push_str("/*");
        }
        for _ in 0..50_000 {
            src.push_str("*/");
        }
        assert_eq!(all(&src), vec![TokenKind::BlockComment]);
        let opens = "(".repeat(100_000);
        assert_eq!(tokenize(&opens).unwrap().len(), 100_000);
        let tmpl = "a<".repeat(20_000);
        assert!(tokenize(&tmpl).is_ok());
    }

    #[test]
    fn pseudo_random_inputs_hold_invariants() {
        let alphabet: Vec<&str> = vec![
            "<", ">", "(", ")", "[", "]", "=", "!", "&", "|", "+", "-", "*", "/", "%", ".", ",",
            ";", ":", "{", "}", "@", "_", "a", "b", "f32", "0", "1", "9", "x", "e", "p", "h", "u",
            "i", " ", "\n", "\t", "$", "#", "変", "🙂", "é", "\u{A0}", "//", "/*", "*/", "0x",
            "1e+", "__",
        ];
        let mut state: u64 = 0x1234_5678_9abc_def0;
        let mut next = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            usize::try_from(state >> 33).unwrap()
        };
        let (mut ok, mut bad) = (0, 0);
        for _ in 0..4000 {
            let n = next() % 24;
            let src: String = (0..n).map(|_| alphabet[next() % alphabet.len()]).collect();
            match tokenize(&src) {
                Ok(tokens) => {
                    ok += 1;
                    let mut at = 0usize;
                    for t in &tokens {
                        assert_eq!(usize::try_from(t.span.offset).unwrap(), at, "{src:?}");
                        assert!(t.text(&src).is_some(), "{src:?}");
                        assert!(t.span.length > 0);
                        at += usize::try_from(t.span.length).unwrap();
                    }
                    assert_eq!(at, src.len(), "{src:?}");
                }
                Err(e) => {
                    bad += 1;
                    assert!(e.message().len() <= 128);
                    let d = e.to_diagnostic(&src);
                    assert!(d.location.is_some(), "{src:?}");
                    assert!(d.message.len() <= 128);
                }
            }
        }
        assert!(ok > 100 && bad > 100, "ok={ok} bad={bad}");
    }
}
