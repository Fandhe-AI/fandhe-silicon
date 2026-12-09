//! `crates/contract/Cargo.toml` の `ash`・`cudarc` の宣言を固定する試験（TASK-230）。
//!
//! `ash` を静的リンクの feature（`linked`）にすると Vulkan のローダが無い環境でリンクに失敗するため、
//! `loaded` で実行時に読み込む。`cudarc` は `fallback-dynamic-loading` で CUDA のドライバを実行時に読み込む。
//! どちらも `default-features = false` で、feature の集合が期待と完全に一致することを確かめる。
//! 判定は純粋関数 `problems` に分け、実物の本文の `ash`・`cudarc` の行だけを変えた入力を渡す陽性対照を常設する。
//! 条件のない試験で、device には触らない。想定外の形は黙って通さず、問題として積んで落とす。

use std::collections::BTreeSet;

const ASH: (&str, &[&str]) = ("ash", &["loaded", "std"]);
const CUDARC: (&str, &[&str]) = (
    "cudarc",
    &["driver", "nvrtc", "fallback-dynamic-loading", "cuda-12060"],
);
const DEFAULT_OFF: &str = "default-features = false";

/// 行末の TOML のコメントを除く。この manifest の値の文字列に `#` は現れない。
fn strip_comment(line: &str) -> &str {
    line.split('#').next().unwrap_or(line)
}

/// TOML のリテラル文字列（単一引用符）を二重引用符へ寄せる。この manifest の値の文字列に `'`・`"` は現れない。
fn unify_quotes(line: &str) -> String {
    line.replace('\'', "\"")
}

/// 行頭が `<name> = ` の行を探し、コメントを除いた本体を返す。ちょうど 1 本でなければ `Err`。
fn find_line<'a>(text: &'a str, name: &str) -> Result<&'a str, String> {
    let prefix = format!("{name} = ");
    let found: Vec<&str> = text
        .lines()
        .map(strip_comment)
        .filter(|l| l.trim_start().starts_with(&prefix))
        .collect();
    if found.len() == 1 {
        Ok(found[0])
    } else {
        Err(format!("expected one `{name}` line, found {}", found.len()))
    }
}

/// 行の `features = [...]` の要素の集合。形が読めなければ `Err`。
fn feature_set(line: &str) -> Result<BTreeSet<String>, String> {
    if line.contains('\\') {
        return Err(format!("unsupported escape in line: {line}"));
    }
    let rest = unify_quotes(line).replace(DEFAULT_OFF, "");
    let start = rest
        .find("features = [")
        .ok_or_else(|| format!("no features array in line: {line}"))?;
    let body = &rest[start + "features = [".len()..];
    let end = body
        .find(']')
        .ok_or_else(|| format!("unterminated features array in line: {line}"))?;
    let mut set = BTreeSet::new();
    for item in body[..end].split(',') {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let name = item
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .ok_or_else(|| format!("unquoted feature `{item}` in line: {line}"))?;
        set.insert(name.to_string());
    }
    Ok(set)
}

/// `[features]` テーブルが `ash`・`cudarc` の feature を追加指定している項目（`ash/x`・`ash?/x` など）。
fn table_feature_additions(text: &str) -> Vec<String> {
    let mut in_features = false;
    let mut out = Vec::new();
    // 複数行の配列の中にいる間は、`[`・`]` で始まる行をテーブルの見出しとみなさない。
    let mut depth: i32 = 0;
    for raw in text.lines() {
        let line = strip_comment(raw).trim();
        let is_header = depth == 0 && line.starts_with('[') && line.ends_with(']');
        let opens = line.matches('[').count() as i32;
        let closes = line.matches(']').count() as i32;
        if !is_header {
            depth = (depth + opens - closes).max(0);
        }
        if is_header {
            in_features = line.replace([' ', '\t', '"', '\''], "") == "[features]";
            continue;
        }
        if !in_features {
            continue;
        }
        // 文字列のエスケープは解析しない。`\` を含む行は未対応の形として問題に積む。
        if line.contains('\\') {
            out.push(format!(
                "`[features]` line uses an unsupported escape: {line}"
            ));
            continue;
        }
        for item in unify_quotes(line).split('"').skip(1).step_by(2) {
            if ["ash/", "ash?/", "cudarc/", "cudarc?/"]
                .iter()
                .any(|p| item.starts_with(p))
            {
                out.push(item.to_string());
            }
        }
    }
    out
}

/// 違反を文字列で返す。空なら宣言は期待どおり。
fn problems(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for item in table_feature_additions(text) {
        out.push(format!("`[features]` adds a dependency feature: `{item}`"));
    }
    for (name, expected) in [ASH, CUDARC] {
        let line = match find_line(text, name) {
            Ok(l) => l,
            Err(e) => {
                out.push(e);
                continue;
            }
        };
        if !line.contains(DEFAULT_OFF) {
            out.push(format!("`{name}` does not set `{DEFAULT_OFF}`"));
        }
        match feature_set(line) {
            Ok(set) => {
                let want: BTreeSet<String> = expected.iter().map(|s| s.to_string()).collect();
                if set != want {
                    out.push(format!("`{name}` features are {set:?}, expected {want:?}"));
                }
                if name == "ash" && set.contains("linked") {
                    out.push("`ash` enables the static-linking feature `linked`".to_string());
                }
            }
            Err(e) => out.push(e),
        }
    }
    out
}

/// `<name> = ` の行 1 本だけに `f` を当てた本文を返す。変更が起きなければ落とす。
fn with_line_changed(text: &str, name: &str, f: impl Fn(&str) -> String) -> String {
    let line = find_line(text, name).expect("the line exists");
    let changed = text.replacen(line, &f(line), 1);
    assert_ne!(changed, text, "the input must actually change");
    changed
}

const REAL: &str = include_str!("../Cargo.toml");

// BUILD-7
#[test]
fn the_manifest_declares_the_dynamic_loading_features() {
    assert_eq!(problems(REAL), Vec::<String>::new());
    assert!(!find_line(REAL, "ash").unwrap().contains("\"linked\""));
}

#[test]
fn a_static_linking_feature_is_reported() {
    let text = with_line_changed(REAL, "ash", |l| {
        l.replace("\"loaded\", \"std\"", "\"loaded\", \"std\", \"linked\"")
    });
    assert!(!problems(&text).is_empty());
}

#[test]
fn a_changed_cudarc_feature_set_is_reported() {
    let removed = with_line_changed(REAL, "cudarc", |l| l.replace("\"nvrtc\", ", ""));
    assert!(!problems(&removed).is_empty());
    let added = with_line_changed(REAL, "cudarc", |l| {
        l.replace("\"cuda-12060\"", "\"cuda-12060\", \"static-linking\"")
    });
    assert!(!problems(&added).is_empty());
}

#[test]
fn default_features_left_on_is_reported() {
    for name in ["ash", "cudarc"] {
        let text = with_line_changed(REAL, name, |l| l.replace("default-features = false, ", ""));
        assert!(!problems(&text).is_empty(), "{name}");
    }
}

#[test]
fn unreadable_shapes_are_reported() {
    let missing = REAL.replace("\nash = ", "\nash_gone = ");
    assert!(!problems(&missing).is_empty());
    let twice = format!("{REAL}\nash = {{ version = \"=0.38.0\" }}\n");
    assert!(!problems(&twice).is_empty());
    let unclosed = with_line_changed(REAL, "cudarc", |l| l.replace("]", ""));
    assert!(!problems(&unclosed).is_empty());
}

#[test]
fn a_commented_default_off_does_not_count() {
    for name in ["ash", "cudarc"] {
        let text = with_line_changed(REAL, name, |l| {
            format!(
                "{} # default-features = false",
                l.replace("default-features = false, ", "")
            )
        });
        assert!(!problems(&text).is_empty(), "{name}");
    }
}

#[test]
fn a_feature_added_through_the_features_table_is_reported() {
    for item in [
        "ash/linked",
        "ash?/linked",
        "cudarc/static-linking",
        "cudarc?/static-linking",
    ] {
        let text = REAL.replacen(
            "[features]\n",
            &format!("[features]\nextra = [\"{item}\"]\n"),
            1,
        );
        assert_ne!(text, REAL);
        assert!(!problems(&text).is_empty(), "{item}");
    }
}

#[test]
fn single_quoted_feature_specs_are_read_too() {
    let table = REAL.replacen("[features]\n", "[features]\nextra = ['ash/linked']\n", 1);
    assert_ne!(table, REAL);
    assert!(!problems(&table).is_empty());
    let array = with_line_changed(REAL, "ash", |l| l.replace("\"std\"", "'std', 'linked'"));
    assert!(!problems(&array).is_empty());
}

#[test]
fn a_spaced_features_table_header_is_read_too() {
    let text = REAL.replacen(
        "[features]\n",
        "[ features ]\nextra = [\"ash/linked\"]\n",
        1,
    );
    assert_ne!(text, REAL);
    assert!(!problems(&text).is_empty());
}

#[test]
fn a_quoted_features_table_header_is_read_too() {
    for header in ["[\"features\"]", "['features']", "[ \"features\" ]"] {
        let text = REAL.replacen(
            "[features]\n",
            &format!("{header}\nextra = [\"ash/linked\"]\n"),
            1,
        );
        assert_ne!(text, REAL);
        assert!(!problems(&text).is_empty(), "{header}");
    }
}

#[test]
fn a_multiline_array_does_not_end_the_features_table() {
    let text = REAL.replacen(
        "[features]\n",
        "[features]\ndefault = [\n    \"x\",\n]\nextra = [\"ash/linked\"]\n",
        1,
    );
    assert_ne!(text, REAL);
    assert!(!problems(&text).is_empty());
}

#[test]
fn escaped_strings_are_rejected_as_unsupported() {
    let table = REAL.replacen(
        "[features]\n",
        "[features]\nextra = [\"ash\\u002flinked\"]\n",
        1,
    );
    assert_ne!(table, REAL);
    assert!(!problems(&table).is_empty());
    let array = with_line_changed(REAL, "ash", |l| l.replace("\"std\"", "\"st\\u0064\""));
    assert!(!problems(&array).is_empty());
}
