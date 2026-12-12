//! WGSL のソースの字句解析（TASK-1617）。
//!
//! [`tokenize`] はソースを、空白・コメントも含めて隙間なく並ぶ字句の列にする。
//! 再帰を使わず、offset と長さは検査つきの変換で作るのでパニックしない。
//! 識別子の Unicode の判定は標準ライブラリの判定による近似である。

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
        c.is_alphabetic() || is_other_id_start(c)
    }
}

fn is_ident_continue(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_alphanumeric() || c == '_'
    } else {
        is_xid_continue_non_ascii(c)
    }
}

/// `XID_Start` のうち `is_alphabetic` に入らない文字（`Nl` の主なもの）。
fn is_other_id_start(c: char) -> bool {
    matches!(c, '\u{2160}'..='\u{2188}' | '\u{3007}' | '\u{3021}'..='\u{3029}' | '\u{3038}'..='\u{303A}')
}

/// `No`（`²`・`¼`・丸数字など）の主な範囲。`XID_Continue` ではない。
fn is_other_number(c: char) -> bool {
    matches!(
        c,
        '\u{B2}' | '\u{B3}' | '\u{B9}' | '\u{BC}'..='\u{BE}'
            | '\u{2070}'..='\u{2079}' | '\u{2080}'..='\u{2089}' | '\u{2150}'..='\u{215F}'
            | '\u{2189}' | '\u{2460}'..='\u{249B}' | '\u{24EA}'..='\u{24FF}'
            | '\u{2776}'..='\u{2793}' | '\u{2CFD}' | '\u{3192}'..='\u{3195}'
            | '\u{3220}'..='\u{3229}' | '\u{3248}'..='\u{324F}' | '\u{3251}'..='\u{325F}'
            | '\u{3280}'..='\u{3289}' | '\u{32B1}'..='\u{32BF}'
    )
}

/// 結合文字（`Mn`・`Mc` の主な範囲）・`Pc`・`Other_ID_Continue` の主なもの。
///
/// 表は主な範囲に限る近似で、`XID_Continue` の全体とは一致しない。
fn is_continue_mark(c: char) -> bool {
    matches!(
        c,
        '\u{B7}' | '\u{300}'..='\u{36F}' | '\u{387}' | '\u{483}'..='\u{487}'
            | '\u{591}'..='\u{5BD}' | '\u{610}'..='\u{61A}' | '\u{64B}'..='\u{65F}'
            | '\u{900}'..='\u{903}' | '\u{93A}'..='\u{93C}' | '\u{93E}'..='\u{94F}'
            | '\u{1AB0}'..='\u{1ABD}' | '\u{1DC0}'..='\u{1DFF}'
            | '\u{203F}' | '\u{2040}' | '\u{2054}' | '\u{20D0}'..='\u{20DC}' | '\u{20E1}'
            | '\u{20E5}'..='\u{20F0}' | '\u{FE00}'..='\u{FE0F}' | '\u{FE20}'..='\u{FE2F}'
            | '\u{FE33}' | '\u{FE34}' | '\u{FE4D}'..='\u{FE4F}' | '\u{FF3F}'
    )
}

fn is_xid_continue_non_ascii(c: char) -> bool {
    (c.is_alphanumeric() && !is_other_number(c)) || is_other_id_start(c) || is_continue_mark(c)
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
        b'f' | b'h' if is_decimal_int(body) => return Some(float_kind(Some(last))),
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

#[cfg(test)]
mod tests {
    use super::*;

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
            "0x.", "0xg", "1é", "01f", "00h",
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
