//! CUDA のライブラリの関数を、状態の値を整数で受ける形だけで呼ぶことをソースで固定する（TASK-2882）。
//!
//! 読むのは `src/backend_cuda.rs` と `src/backend_cuda/` の `.rs`。コメントと文字列を除いて照らすので、
//! feature・target によらない。判定は純粋関数に分け、違反を足した見本を渡す陽性対照を置く。

#[allow(dead_code)]
mod common;

use std::path::Path;

use common::strip_comments_and_literals;

const CALL_FILE: &str = "src/backend_cuda/library_call.rs";

/// `cudarc::cublas::sys::` の下で名指ししてよい型の名前。
const ALLOWED: [&str; 3] = ["cublasStatus_t", "cublasHandle_t", "libraryPropertyType"];

/// `const _` の右辺にだけ書いてよい関数の名前（署名を照らす代入）。
const SIGNATURE_CHECKED: [&str; 2] = ["cublasGetStatusString", "cublasGetStatusName"];

/// 識別子と記号 1 文字の列にする。空白とコメントと文字列は残らない。
fn tokens(source: &str) -> Vec<String> {
    let stripped = strip_comments_and_literals(source);
    let mut out: Vec<String> = Vec::new();
    let mut word = String::new();
    for c in stripped.chars() {
        if c.is_alphanumeric() || c == '_' {
            word.push(c);
            continue;
        }
        if !word.is_empty() {
            out.push(std::mem::take(&mut word));
        }
        if !c.is_whitespace() {
            out.push(c.to_string());
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// `tokens` の中の `pattern`（空白区切り）の開始位置。
fn positions(tokens: &[String], pattern: &str) -> Vec<usize> {
    let want: Vec<&str> = pattern.split_whitespace().collect();
    tokens
        .windows(want.len())
        .enumerate()
        .filter(|(_, window)| window.iter().zip(&want).all(|(a, b)| a == b))
        .map(|(at, _)| at)
        .collect()
}

/// `head` の直後の `{` から、対応する `}` までの範囲。
fn body_of(tokens: &[String], head: &str) -> Option<std::ops::Range<usize>> {
    let from = *positions(tokens, head).first()?;
    let open = from + tokens[from..].iter().position(|t| t == "{")?;
    let mut depth = 0usize;
    for (at, token) in tokens.iter().enumerate().skip(open) {
        match token.as_str() {
            "{" => depth += 1,
            "}" => {
                depth -= 1;
                if depth == 0 {
                    return Some(open..at + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// `at` を含む文が `const _:` で始まるか。
fn in_unnamed_const(tokens: &[String], at: usize) -> bool {
    let start = tokens[..at]
        .iter()
        .rposition(|t| matches!(t.as_str(), ";" | "{" | "}"))
        .map_or(0, |end| end + 1);
    tokens[start..at].starts_with(&["const".to_string(), "_".to_string(), ":".to_string()])
}

/// 番地を引く所と、関数ポインタの型を書く所の違反。
fn declaration_violations(path: &str, source: &str) -> Vec<String> {
    let t = tokens(source);
    let mut out = Vec::new();
    let allowed: Vec<std::ops::Range<usize>> = if path == CALL_FILE {
        [
            "macro_rules ! library_address",
            "macro_rules ! library_function",
            "fn status_text",
        ]
        .iter()
        .filter_map(|head| body_of(&t, head))
        .collect()
    } else {
        Vec::new()
    };
    let inside = |at: usize| allowed.iter().any(|r| r.contains(&at));
    let lookups = positions(&t, "get : : <");
    let expected = usize::from(path == CALL_FILE);
    if lookups.len() != expected || lookups.iter().any(|&at| !inside(at)) {
        out.push(format!("{path}: symbol lookup outside the macro"));
    }
    // 型引数を書かない取り出し。ほかのファイルの `.get(` はライブラリ以外のもので、cuBLAS の
    // ライブラリは `binding_violations` により取れないので、見ない。
    if path == CALL_FILE && !positions(&t, ". get (").is_empty() {
        out.push(format!("{path}: symbol lookup without the type"));
    }
    // マクロが受けた束縛の module で呼んでよいのは、ライブラリの在りかと取り出しだけ。
    // 束縛の関数は、型を照らす `const _` の右辺にだけ書く。
    for at in positions(&t, "$ ( $ sys : : ) +") {
        let rest = t[at + 8..].iter().take(3).map(String::as_str);
        let rest: Vec<&str> = rest.collect();
        let loader = matches!(rest[..], ["is_culib_present" | "culib", "(", ..]);
        let checked = rest == ["$", "name", ";"] && in_unnamed_const(&t, at);
        if !loader && !checked {
            out.push(format!(
                "{path}: binding function in the macro at token {at}"
            ));
        }
    }
    // 文字列の `"C"` は除かれるので、`extern fn` が並ぶ。
    for at in positions(&t, "extern fn") {
        let host_fn = t.get(at + 2).is_some_and(|name| name == "gate_host_fn");
        if !inside(at) && !host_fn {
            out.push(format!("{path}: `extern fn` outside the macro"));
        }
    }
    out
}

/// 束縛の `cublas` の module の、型以外を指す所。
fn binding_violations(path: &str, source: &str) -> Vec<String> {
    let t = tokens(source);
    let mut out = Vec::new();
    for (at, token) in t.iter().enumerate() {
        if token != "cublas" {
            continue;
        }
        let text = |range: std::ops::Range<usize>| {
            t.get(range)
                .map_or_else(String::new, |tokens| tokens.join(""))
        };
        let from_sys = at >= 3 && text(at - 3..at) == "cudarc::" && text(at + 1..at + 4) == "::sys";
        let after = at + 4;
        let ok = from_sys
            && if text(after..after + 2) == "::" {
                t.get(after + 2).is_some_and(|name| {
                    let assigned = SIGNATURE_CHECKED.contains(&name.as_str())
                        && path == CALL_FILE
                        && in_unnamed_const(&t, at)
                        && t.get(after + 3).is_some_and(|end| end == ";");
                    ALLOWED.contains(&name.as_str()) || assigned
                })
            } else {
                // module をそのまま渡すのは、2 つのマクロの呼び出しだけ。
                let as_binding = at >= 5 && text(at - 5..at - 3) == "binding:";
                let as_address = at >= 9 && text(at - 9..at - 5) == "library_address!(fn";
                as_binding || as_address
            };
        if !ok {
            out.push(format!("{path}: binding path at token {at}"));
        }
    }
    out
}

/// `src/backend_cuda.rs` と配下の `.rs` を（crate からの相対パス, 中身）で集める。
fn sources() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut paths = vec!["src/backend_cuda.rs".to_string()];
    let dir = root.join("src/backend_cuda");
    for entry in std::fs::read_dir(&dir).expect("backend_cuda directory") {
        let path = entry.expect("directory entry").path();
        assert!(!path.is_dir(), "{path:?}: nested modules are not read");
        if path.extension().is_some_and(|x| x == "rs") {
            let name = path.file_name().and_then(|n| n.to_str()).expect("utf-8");
            paths.push(format!("src/backend_cuda/{name}"));
        }
    }
    paths
        .into_iter()
        .map(|path| {
            let text = std::fs::read_to_string(root.join(&path)).expect("source");
            (path, text)
        })
        .collect()
}

fn call_source() -> String {
    sources()
        .into_iter()
        .find(|(path, _)| path == CALL_FILE)
        .expect("library_call.rs")
        .1
}

// TASK-2882
#[test]
fn every_library_function_is_declared_through_the_checked_macro() {
    for (path, source) in sources() {
        assert_eq!(declaration_violations(&path, &source), Vec::<String>::new());
    }
    for sample in [
        "fn f() { library.get::<F>(name) }",
        "type F = unsafe extern \"C\" fn(u32) -> u32;",
        "fn f() { $($sys::)+$name($($arg),*) }",
        "fn f() { let g = $($sys::)+$name; }",
        "fn f() { $($sys::)+cublasDestroy_v2(h) }",
    ] {
        assert!(!declaration_violations("src/backend_cuda/x.rs", sample).is_empty());
        let added = format!("{}\n{sample}", call_source());
        assert!(!declaration_violations(CALL_FILE, &added).is_empty());
    }
    let added = format!("{}\nfn f() {{ library.get(name) }}", call_source());
    assert!(!declaration_violations(CALL_FILE, &added).is_empty());
}

/// `head` の本体に無い `wants`。
fn missing_in(source: &str, head: &str, wants: &[&'static str]) -> Vec<&'static str> {
    let t = tokens(source);
    let Some(body) = body_of(&t, head) else {
        return vec!["the body"];
    };
    let body = t[body].join("");
    wants
        .iter()
        .copied()
        .filter(|want| !body.contains(&tokens(want).join("")))
        .collect()
}

/// マクロの本体に無い、引数の型の照らしと状態の型の照らし。
fn missing_checks(source: &str) -> Vec<&'static str> {
    missing_in(
        source,
        "macro_rules ! library_function",
        &[
            "$vis unsafe fn $name($($arg:$ty),*)",
            "const _: unsafe fn($($ty),*) -> $status = $($sys::)+$name;",
            "const fn status_type<T: LibraryStatus>() {} status_type::<$status>()",
            "type Function = unsafe extern fn($($ty),*) -> u32;",
            "OnceLock<Option<Function>>",
            "transmute::<*mut c_void, Function>",
            "const _: () = assert!(size_of::<$status>() == size_of::<u32>()",
            "&& align_of::<$status>() == align_of::<u32>());",
        ],
    )
}

/// `status_text` に無い署名の照らしと、試験でないビルドでも走る状態の型の照らし。
fn missing_status_text_checks(source: &str) -> Vec<&'static str> {
    let mut missing = missing_in(
        source,
        "fn status_text",
        &[
            // 表に無い値をライブラリに渡さない行。本体の最初の文に置く。
            "{ cublas_status_name(status)?;",
            "type Binding = unsafe fn(cudarc::cublas::sys::cublasStatus_t) -> *const c_char;",
            "const _: Binding = cudarc::cublas::sys::cublasGetStatusString;",
            "const _: Binding = cudarc::cublas::sys::cublasGetStatusName;",
            "type Function = unsafe extern fn(u32) -> *const c_char;",
        ],
    );
    let layout = "const _: () = assert!(
        size_of::<cudarc::cublas::sys::cublasStatus_t>() == size_of::<u32>()
            && align_of::<cudarc::cublas::sys::cublasStatus_t>() == align_of::<u32>()
    );";
    if !tokens(source).join("").contains(&tokens(layout).join("")) {
        missing.push("the layout of the status type");
    }
    missing
}

// TASK-2882
#[test]
fn the_macro_checks_the_binding_signature_and_the_status_layout() {
    let source = call_source();
    assert_eq!(missing_checks(&source), Vec::<&str>::new());
    for removed in [
        "const _: unsafe fn($($ty),*) -> $status = $($sys::)+$name;",
        "status_type::<$status>()",
        "&& align_of::<$status>() == align_of::<u32>()",
    ] {
        assert!(source.contains(removed), "{removed}");
        assert!(!missing_checks(&source.replace(removed, "")).is_empty());
    }
}

// TASK-2882
#[test]
fn the_status_text_checks_the_binding_signature_and_the_status_layout() {
    let source = call_source();
    assert_eq!(missing_status_text_checks(&source), Vec::<&str>::new());
    for removed in [
        "cublas_status_name(status)?;",
        "const _: Binding = cudarc::cublas::sys::cublasGetStatusString;",
        "const _: Binding = cudarc::cublas::sys::cublasGetStatusName;",
        "&& align_of::<cudarc::cublas::sys::cublasStatus_t>() == align_of::<u32>()",
    ] {
        assert!(source.contains(removed), "{removed}");
        assert!(!missing_status_text_checks(&source.replace(removed, "")).is_empty());
    }
}

/// `library_function!` の呼び出しで宣言した関数の名前。
fn declared_functions(source: &str) -> Vec<String> {
    let t = tokens(source);
    positions(&t, "library_function ! (")
        .into_iter()
        .filter_map(|at| {
            let name = at + t[at..].iter().position(|token| token == "fn")? + 1;
            t.get(name).cloned()
        })
        .collect()
}

/// 宣言した名前のうち、実物の試験が回す一覧に無いもの。名前は文字列なので、生のソースで読む。
fn unlisted_functions(call: &str, device_tests: &str) -> Vec<String> {
    let list: Vec<&str> = device_tests
        .split_once("fn every_declared_function_is_in_the_loaded_library")
        .and_then(|(_, rest)| rest.split_once("assert!("))
        .map_or_else(Vec::new, |(list, _)| list.lines().map(str::trim).collect());
    declared_functions(call)
        .into_iter()
        .filter(|name| !list.contains(&format!("\"{name}\",").as_str()))
        .collect()
}

// TASK-2882
#[test]
fn every_declared_function_is_listed_in_the_library_test() {
    let call = call_source();
    let device_tests = sources()
        .into_iter()
        .find(|(path, _)| path.ends_with("/library_call_device_tests.rs"))
        .expect("library_call_device_tests.rs")
        .1;
    assert!(!declared_functions(&call).is_empty());
    assert_eq!(
        unlisted_functions(&call, &device_tests),
        Vec::<String>::new()
    );
    let added = format!("{call}\nlibrary_function!(\n    fn fandheAdded() -> S;\n);");
    assert_eq!(unlisted_functions(&added, &device_tests), ["fandheAdded"]);
}

// TASK-2882
#[test]
fn no_binding_function_that_returns_a_status_is_called() {
    for (path, source) in sources() {
        assert_eq!(binding_violations(&path, &source), Vec::<String>::new());
    }
    for sample in [
        "fn f() { cudarc::cublas::sys::cublasDestroy_v2(h) }",
        "use cudarc::cublas::sys;",
        "use cudarc::cublas::sys::*;",
        "use cudarc::cublas::sys::{cublasDestroy_v2};",
        "use cudarc::cublas::result;",
        "use cudarc::cublas::safe::CudaBlas;",
        "use cudarc::{cublas, driver};",
        "use cudarc::cublas as blas;",
        "fn f() { let g = cudarc::cublas::sys::cublasGetStatusString; }",
        "const _: F = cudarc::cublas::sys::cublasGetStatusString(s);",
    ] {
        assert!(
            !binding_violations("src/backend_cuda/x.rs", sample).is_empty(),
            "{sample}"
        );
        assert!(
            !binding_violations(CALL_FILE, sample).is_empty(),
            "{sample}"
        );
    }
}
