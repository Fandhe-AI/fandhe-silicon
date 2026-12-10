//! PTX のテキストから入口名を取り出し、渡された名前の有無を判定する純粋な部品。device にも NVRTC にも触れない（TASK-530）。

use std::collections::BTreeSet;

/// 入口名の有無の判定の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub(super) enum EntryLookup {
    /// 入口名が宣言されている。
    Present,
    /// テキストを解釈でき、宣言された入口名の中に無い。
    Absent,
    /// テキストを解釈できない。
    Undetermined,
}

/// PTX の識別子に使える字（先頭以外）。
fn is_ident_tail(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

/// 指令の字句の途中に現れうる字（`%` を含む）。
fn is_token_char(b: u8) -> bool {
    is_ident_tail(b) || b == b'%'
}

/// コメントを空白に、文字列を空白 1 字に置き換えた列を返す。改行は残す。閉じない `/*` と `"` は `None`。
fn strip(ptx: &str) -> Option<Vec<u8>> {
    let b = ptx.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                out.push(b' ');
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i += 2;
                loop {
                    match (b.get(i), b.get(i + 1)) {
                        (Some(b'*'), Some(b'/')) => {
                            i += 2;
                            break;
                        }
                        (Some(c), _) => {
                            if *c == b'\n' {
                                out.push(b'\n');
                            }
                            i += 1;
                        }
                        (None, _) => return None,
                    }
                }
                out.push(b' ');
            }
            b'"' => {
                i += 1;
                loop {
                    match b.get(i) {
                        Some(b'\\') => i += 2,
                        Some(b'"') => {
                            i += 1;
                            break;
                        }
                        Some(b'\n') => {
                            out.push(b'\n');
                            i += 1;
                        }
                        Some(_) => i += 1,
                        None => return None,
                    }
                }
                out.push(b' ');
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    Some(out)
}

/// `.` で始まる指令の字句を (始まり, 終わり) で列挙する。直前が識別子の字なら字句の始まりとみない。
fn directives(s: &[u8]) -> Vec<(usize, usize)> {
    let mut v = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let starts = s[i] == b'.'
            && (i == 0 || !(is_token_char(s[i - 1]) || s[i - 1] == b'.'))
            && s.get(i + 1).is_some_and(|c| is_token_char(*c));
        if starts {
            let mut j = i + 1;
            while j < s.len() && is_token_char(s[j]) {
                j += 1;
            }
            v.push((i, j));
            i = j;
        } else {
            i += 1;
        }
    }
    v
}

/// `at` から識別子を 1 つ読み、(名前, 終わりの添字) を返す。
fn read_ident(s: &[u8], at: usize) -> Option<(String, usize)> {
    let first = *s.get(at)?;
    let mut j = at + 1;
    if first.is_ascii_alphabetic() {
        // 先頭が英字なら後続は 0 字以上。
    } else if first == b'_' || first == b'$' || first == b'%' {
        // 先頭が記号なら後続が 1 字以上要る。
        if !s.get(j).is_some_and(|c| is_ident_tail(*c)) {
            return None;
        }
    } else {
        return None;
    }
    while j < s.len() && is_ident_tail(s[j]) {
        j += 1;
    }
    let name = std::str::from_utf8(&s[at..j]).ok()?.to_owned();
    Some((name, j))
}

/// 解釈できるとき、`.entry` の宣言の入口名の集合を返す。解釈できないとき `None`。
///
/// 解釈できる条件: コメントと文字列を除いた後に `.version` と `.target` の字句がどちらもあり、
/// 全ての `.entry` の後ろに識別子が続き、その直後が空白・`(`・`{`・`;` のどれかであること。
/// `.entry` の前の修飾子と、`.entry` と名前・名前と `(` の間の改行は問わない。
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn entry_names(ptx: &str) -> Option<BTreeSet<String>> {
    let s = strip(ptx)?;
    let tokens = directives(&s);
    let has = |word: &[u8]| tokens.iter().any(|&(a, e)| &s[a..e] == word);
    if !has(b".version") || !has(b".target") {
        return None;
    }
    let mut names = BTreeSet::new();
    for &(a, e) in &tokens {
        if &s[a..e] != b".entry" {
            continue;
        }
        let mut at = e;
        while s.get(at).is_some_and(u8::is_ascii_whitespace) {
            at += 1;
        }
        let (name, end) = read_ident(&s, at)?;
        match s.get(end) {
            Some(c) if c.is_ascii_whitespace() || matches!(c, b'(' | b'{' | b';') => {}
            _ => return None,
        }
        names.insert(name);
    }
    Some(names)
}

/// `name` が PTX の入口名として宣言されているかを完全一致で判定する。
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn lookup_entry(ptx: &str, name: &str) -> EntryLookup {
    match entry_names(ptx) {
        None => EntryLookup::Undetermined,
        Some(set) if set.contains(name) => EntryLookup::Present,
        Some(_) => EntryLookup::Absent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = ".version 8.0\n.target sm_80\n.address_size 64\n";

    fn ptx(body: &str) -> String {
        format!("{HEAD}{body}")
    }

    fn names(text: &str) -> Vec<String> {
        entry_names(text).unwrap().into_iter().collect()
    }

    // ART-74
    #[test]
    fn visible_entry_is_present() {
        let t = ptx(".visible .entry add_one(\n.param .u64 p\n)\n{\nret;\n}\n");
        assert_eq!(lookup_entry(&t, "add_one"), EntryLookup::Present);
    }

    // ART-74
    #[test]
    fn plain_and_weak_entries_are_present() {
        let t = ptx(".entry a()\n{\nret;\n}\n.weak .entry b()\n{\nret;\n}\n");
        assert_eq!(lookup_entry(&t, "a"), EntryLookup::Present);
        assert_eq!(lookup_entry(&t, "b"), EntryLookup::Present);
    }

    // ART-74
    #[test]
    fn newlines_around_the_name_are_read() {
        let t = ptx(".visible .entry\n  spaced\n  (\n)\n{\nret;\n}\n");
        assert_eq!(lookup_entry(&t, "spaced"), EntryLookup::Present);
    }

    // ART-75
    #[test]
    fn entries_inside_comments_are_ignored() {
        let t = ptx("// .entry other(\n/* .entry\n other2(\n*/\n.entry real()\n{\nret;\n}\n");
        assert_eq!(names(&t), vec!["real".to_owned()]);
        assert_eq!(lookup_entry(&t, "other"), EntryLookup::Absent);
        assert_eq!(lookup_entry(&t, "other2"), EntryLookup::Absent);
    }

    // ART-75
    #[test]
    fn match_is_exact_not_prefix() {
        let t = ptx(".entry add_one_kernel()\n{\nret;\n}\n");
        assert_eq!(lookup_entry(&t, "add_one"), EntryLookup::Absent);
        assert_eq!(lookup_entry(&t, "add_one_kernel_x"), EntryLookup::Absent);
        assert_eq!(lookup_entry(&t, "add_one_kernel"), EntryLookup::Present);
    }

    // ART-75
    #[test]
    fn no_entry_declaration_gives_an_empty_set() {
        let t = ptx(".func helper()\n{\nret;\n}\n");
        assert_eq!(entry_names(&t), Some(BTreeSet::new()));
        assert_eq!(lookup_entry(&t, "anything"), EntryLookup::Absent);
    }

    // ART-75
    #[test]
    fn missing_version_or_target_is_undetermined() {
        let no_version = ".target sm_80\n.entry a()\n{\nret;\n}\n";
        let no_target = ".version 8.0\n.entry a()\n{\nret;\n}\n";
        let commented = "// .version 8.0\n.target sm_80\n.entry a()\n{\nret;\n}\n";
        for t in [no_version, no_target, commented] {
            assert_eq!(lookup_entry(t, "a"), EntryLookup::Undetermined);
            assert_eq!(lookup_entry(t, "b"), EntryLookup::Undetermined);
        }
    }

    // ART-75
    #[test]
    fn entry_without_a_name_is_undetermined() {
        for body in [".entry (\n)\n{\nret;\n}\n", ".entry", ".entry   \n"] {
            assert_eq!(lookup_entry(&ptx(body), "a"), EntryLookup::Undetermined);
        }
    }

    // ART-75
    #[test]
    fn unterminated_block_comment_is_undetermined() {
        let t = ptx(".entry a()\n{\nret;\n}\n/* never closed\n");
        assert_eq!(lookup_entry(&t, "a"), EntryLookup::Undetermined);
    }

    // ART-75
    #[test]
    fn unterminated_string_is_undetermined() {
        let t = ptx(".file 1 \"never closed\n.entry a()\n{\nret;\n}\n");
        assert_eq!(lookup_entry(&t, "a"), EntryLookup::Undetermined);
    }

    // ART-75
    #[test]
    fn longer_directive_is_not_an_entry() {
        let t = ptx(".entry_x foo()\n{\nret;\n}\n.entryfoo bar\n.entry real()\n{\nret;\n}\n");
        assert_eq!(names(&t), vec!["real".to_owned()]);
        assert_eq!(lookup_entry(&t, "foo"), EntryLookup::Absent);
        assert_eq!(lookup_entry(&t, "bar"), EntryLookup::Absent);
    }

    // ART-75
    #[test]
    fn name_followed_by_a_foreign_character_is_undetermined() {
        let t = ptx(".entry foo-bar()\n{\nret;\n}\n");
        assert_eq!(lookup_entry(&t, "foo"), EntryLookup::Undetermined);
    }

    // ART-75
    #[test]
    fn string_contents_are_not_read() {
        let t = ptx(".file 1 \"a//b/*.entry x(*/\"\n.entry real()\n{\nret;\n}\n");
        assert_eq!(lookup_entry(&t, "real"), EntryLookup::Present);
        assert_eq!(lookup_entry(&t, "x"), EntryLookup::Absent);
    }

    // ART-74
    #[test]
    fn multiple_entries_and_symbol_characters_are_collected() {
        let t = ptx(
            ".entry b$1()\n{\nret;\n}\n.entry _Z3fooPf(\n)\n{\nret;\n}\n.entry a_b{\nret;\n}\n",
        );
        assert_eq!(
            names(&t),
            vec!["_Z3fooPf".to_owned(), "a_b".to_owned(), "b$1".to_owned()]
        );
    }

    // ART-75
    #[test]
    fn empty_input_is_undetermined() {
        assert_eq!(lookup_entry("", "a"), EntryLookup::Undetermined);
        assert_eq!(entry_names(""), None);
    }

    // ART-75
    #[test]
    fn non_ascii_text_does_not_panic() {
        let t = ptx("// 日本語のコメント\n.entry ünï()\n{\nret;\n}\n");
        assert_eq!(lookup_entry(&t, "x"), EntryLookup::Undetermined);
    }
}
