//! Rust のソースのバイト列から、`const`・`static` で宣言した `&str` の raw 文字列リテラルを取り出す純粋な関数（TASK-527 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。`extract_raw_str_literals` は名前と中身（区切りの内側のバイト）を出現の順に返す。
//! raw 文字列でない・型が `&str` でない・終わりの区切りと `;` が揃わない宣言は返さない。
//! コメント・普通の文字列・文字リテラルの中は走査しない。入力は引数のバイト列だけで、panic しない。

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
}
