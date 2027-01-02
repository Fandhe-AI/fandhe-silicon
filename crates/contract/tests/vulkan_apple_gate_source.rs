//! Apple の target で Vulkan の module を含める条件の抜けを、ソースの文字列で見る試験（TASK-1514 のポインタ）。
//!
//! `src/` と `tests/` の下の `.rs`（下位のディレクトリを含む）を読むだけで、feature と target の条件を付けず、どの feature の組でも流す。
//! `backend-vulkan` を見る条件は、Apple の条件を重ねた形だけを通す。

#[allow(dead_code)]
mod common;

use common::strip_comments_and_literals;
use std::fs;
use std::path::{Path, PathBuf};

const LEXEME: &str = r#"feature="backend-vulkan""#;
/// 式の中で `feature = "backend-vulkan"` の項に置き換える形。
const IN_EXPRESSION: &str = r#"all(feature="backend-vulkan",any(not(target_vendor="apple"),feature="backend-vulkan-portability"))"#;
/// 結合試験のファイルの頭に重ねる 1 行。
const FILE_HEAD: &str =
    r#"#![cfg(any(not(target_vendor="apple"),feature="backend-vulkan-portability"))]"#;
/// `lib.rs` の module の宣言。今の条件の行の上に Apple の条件を重ねる。
const MODULE_DECLARATION: &str = concat!(
    r#"#[cfg(any(not(target_vendor="apple"),feature="backend-vulkan-portability"))]"#,
    r#"#[cfg(all(feature="backend-vulkan",not(target_arch="wasm32")))]"#,
    r#"#[allow(unsafe_code)]pubmodbackend_vulkan;"#,
);

/// `lib.rs` の、module を含めない Apple の組だけで `ash` を参照する宣言。
const UNUSED_DEPENDENCY_USE: &str = concat!(
    r#"#[cfg(all(target_vendor="apple",not(feature="backend-vulkan-portability"),"#,
    r#"feature="backend-vulkan"))]useashas_;"#,
);

/// 見ないファイルと、その理由。
const EXCLUDED: [(&str, &str); 5] = [
    ("tests/vulkan_apple_gate_source.rs", "自身"),
    ("tests/wgsl_entry_point_front.rs", "印字"),
    ("tests/wgsl_front.rs", "印字"),
    ("tests/wgsl_semantics_front.rs", "印字"),
    ("tests/wgsl_validation_front.rs", "印字"),
];

/// 行コメントの行と空白を除き、属性の末尾の `,` を畳んだ文字列。
fn normalized(body: &str) -> String {
    let text: String = body
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .flat_map(|l| l.chars())
        .filter(|c| !c.is_whitespace())
        .collect();
    text.replace(",)", ")")
}

/// コメントと文字列を除いたコードが、識別子 `backend_vulkan` を持つか。
fn uses_module(body: &str) -> bool {
    strip_comments_and_literals(body)
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .any(|word| word == "backend_vulkan")
}

/// `text` の中の、Apple の条件を重ねていない `backend-vulkan` の条件の数。
fn bare_lexemes(text: &str) -> usize {
    let offset = IN_EXPRESSION.find(LEXEME).unwrap_or_default();
    text.match_indices(LEXEME)
        .filter(|(i, _)| {
            !i.checked_sub(offset)
                .and_then(|start| text.get(start..))
                .is_some_and(|rest| rest.starts_with(IN_EXPRESSION))
        })
        .count()
}

/// `src/` の 1 ファイルの問題。`text` は [`normalized`] の結果。
fn source_problems(name: &str, text: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let mut rest = text.to_string();
    if name == "src/lib.rs" {
        for block in [MODULE_DECLARATION, UNUSED_DEPENDENCY_USE] {
            let found = text.matches(block).count();
            if found != 1 {
                problems.push(format!("{name}: {block} found {found} times"));
            }
            rest = rest.replace(block, "");
        }
    }
    let bare = bare_lexemes(&rest);
    if bare != 0 {
        problems.push(format!(
            "{name}: {bare} condition(s) without the Apple term"
        ));
    }
    problems
}

/// `tests/` の下の 1 ファイルの問題。頭の 1 行を持つか、すべての条件が Apple の条件を重ねていれば通る。
fn test_problems(name: &str, text: &str, uses_module: bool) -> Vec<String> {
    let relevant = uses_module || text.contains(LEXEME);
    if !relevant || text.contains(FILE_HEAD) {
        return Vec::new();
    }
    if text.contains(LEXEME) && bare_lexemes(text) == 0 {
        return Vec::new();
    }
    vec![format!("{name}: Vulkan test code without the Apple term")]
}

fn problems(name: &str, body: &str) -> Vec<String> {
    if name.starts_with("src/") {
        source_problems(name, &normalized(body))
    } else {
        test_problems(name, &normalized(body), uses_module(body))
    }
}

/// `dir` の下の `.rs` を、下位のディレクトリまで集める。読めないものは失敗にする。
fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    for entry in entries {
        let path = entry
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
            .path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|x| x == "rs") {
            out.push(path);
        }
    }
}

/// この crate の [`sources_under`]。
fn sources() -> Vec<(String, String)> {
    sources_under(Path::new(env!("CARGO_MANIFEST_DIR")))
}

/// `root` の `src/` と `tests/` の下の、`root` からの相対の名前と本文の組。
fn sources_under(root: &Path) -> Vec<(String, String)> {
    let mut paths = Vec::new();
    rust_files(&root.join("src"), &mut paths);
    rust_files(&root.join("tests"), &mut paths);
    paths.sort();
    paths
        .iter()
        .map(|p| {
            let name = p.strip_prefix(root).expect("under the crate");
            let body = fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
            (name.to_string_lossy().replace('\\', "/"), body)
        })
        .collect()
}

fn excluded(name: &str) -> bool {
    EXCLUDED.iter().any(|(n, _)| *n == name)
}

fn body_of<'a>(files: &'a [(String, String)], name: &str) -> &'a str {
    let found = files.iter().find(|(n, _)| n == name);
    &found.unwrap_or_else(|| panic!("{name} is not listed")).1
}

/// 空白を除くと `line` になる行を除いた写し。1 行も除けなければ失敗にする。
fn without_line(body: &str, line: &str) -> String {
    let kept: Vec<&str> = body.lines().filter(|l| normalized(l) != line).collect();
    assert!(
        kept.len() < body.lines().count(),
        "no line to remove: {line}"
    );
    kept.join("\n")
}

/// `n` 番目の重ねた形を、重ねる前の条件へ戻した写し。
fn reverted(text: &str, n: usize) -> String {
    let (at, _) = text
        .match_indices(IN_EXPRESSION)
        .nth(n)
        .expect("the occurrence to revert");
    let mut out = text.to_string();
    out.replace_range(at..at + IN_EXPRESSION.len(), LEXEME);
    out
}

#[test]
fn every_vulkan_condition_has_the_apple_term() {
    let files = sources();
    for name in [
        "src/lib.rs",
        "tests/backend_vulkan_device.rs",
        "tests/backend_cfg_gate.rs",
        "tests/common/mod.rs",
    ] {
        body_of(&files, name);
    }
    for (name, _) in EXCLUDED {
        body_of(&files, name);
    }
    let found: Vec<String> = files
        .iter()
        .filter(|(name, _)| !excluded(name))
        .flat_map(|(name, body)| problems(name, body))
        .collect();
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn removing_the_line_above_the_module_declaration_is_found() {
    let files = sources();
    let line = normalized(FILE_HEAD).replacen("#!", "#", 1);
    let copy = without_line(body_of(&files, "src/lib.rs"), &line);
    assert!(!problems("src/lib.rs", &copy).is_empty());
}

#[test]
fn reverting_any_condition_in_the_sources_is_found() {
    let mut reverted_count = 0;
    for (name, body) in sources() {
        if !name.starts_with("src/") {
            continue;
        }
        let text = normalized(&body);
        for n in 0..text.matches(IN_EXPRESSION).count() {
            let found = source_problems(&name, &reverted(&text, n));
            assert!(!found.is_empty(), "{name}: occurrence {n}");
            reverted_count += 1;
        }
    }
    assert!(reverted_count > 0);
}

#[test]
fn removing_the_file_head_of_a_test_is_found() {
    let files = sources();
    let name = "tests/backend_vulkan_device.rs";
    let copy = without_line(body_of(&files, name), FILE_HEAD);
    assert!(!problems(name, &copy).is_empty());
}

#[test]
fn reverting_a_condition_in_a_shared_test_file_is_found() {
    let files = sources();
    let name = "tests/backend_cfg_gate.rs";
    let text = normalized(body_of(&files, name));
    let copy = reverted(&text, 0);
    assert!(!test_problems(name, &copy, true).is_empty());
}

#[test]
fn a_new_test_without_a_condition_is_found() {
    let sample = "use fandhe_silicon_contract::backend_vulkan;\n\n#[test]\nfn t() {}\n";
    assert!(!problems("tests/sample.rs", sample).is_empty());
    let gated = format!("{FILE_HEAD}\n{sample}");
    assert!(problems("tests/sample.rs", &gated).is_empty());
}

/// 下位のディレクトリのファイルの抜けを、走査から判定まで通して見つける対照。
#[test]
fn a_nested_test_without_a_condition_is_found() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("vulkan_apple_gate_source");
    let nested = root.join("tests/sub/deeper");
    fs::create_dir_all(root.join("src")).expect("the src directory");
    fs::create_dir_all(&nested).expect("the nested directory");
    let sample = "use fandhe_silicon_contract::backend_vulkan;\n";
    fs::write(nested.join("bare.rs"), sample).expect("the bare sample");
    let gated = format!("{FILE_HEAD}\n{sample}");
    fs::write(nested.join("gated.rs"), gated).expect("the gated sample");

    let found: Vec<String> = sources_under(&root)
        .iter()
        .flat_map(|(name, body)| problems(name, body))
        .collect();
    assert_eq!(
        found,
        ["tests/sub/deeper/bare.rs: Vulkan test code without the Apple term"]
    );
}
