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
                t.get(after + 2)
                    .is_some_and(|name| ALLOWED.contains(&name.as_str()))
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
    ] {
        assert!(!declaration_violations("src/backend_cuda/x.rs", sample).is_empty());
        let added = format!("{}\n{sample}", call_source());
        assert!(!declaration_violations(CALL_FILE, &added).is_empty());
    }
}

/// マクロの本体に無い、引数の型の照らしと状態の型の大きさの照らし。
fn missing_checks(source: &str) -> Vec<&'static str> {
    let t = tokens(source);
    let Some(body) = body_of(&t, "macro_rules ! library_function") else {
        return vec!["the macro"];
    };
    let body = t[body].join("");
    [
        "$vis unsafe fn $name($($arg:$ty),*)",
        "const _: unsafe fn($($ty),*) -> $status = $($sys::)+$name;",
        "Option<extern fn($($ty),*) -> u32>",
        "transmute::<*mut c_void, extern fn($($ty),*) -> u32>",
        "const _: () = assert!(size_of::<$status>() == size_of::<u32>()",
        "&& align_of::<$status>() == align_of::<u32>());",
    ]
    .into_iter()
    .filter(|want| !body.contains(&tokens(want).join("")))
    .collect()
}

// TASK-2882
#[test]
fn the_macro_checks_the_binding_signature_and_the_status_layout() {
    let source = call_source();
    assert_eq!(missing_checks(&source), Vec::<&str>::new());
    for removed in [
        "const _: unsafe fn($($ty),*) -> $status = $($sys::)+$name;",
        "&& align_of::<$status>() == align_of::<u32>()",
    ] {
        assert!(source.contains(removed), "{removed}");
        assert!(!missing_checks(&source.replace(removed, "")).is_empty());
    }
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
    ] {
        assert!(
            !binding_violations("src/backend_cuda/x.rs", sample).is_empty(),
            "{sample}"
        );
    }
}
