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

/// 生の識別子の `r#` を外す。名指しと取り込みを、同じ名前として照らすため。生の文字列（`r#"`）は残す。
fn without_raw_prefixes(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(at) = rest.find("r#") {
        let (head, tail) = rest.split_at(at);
        out.push_str(head);
        let ident = |c: char| c.is_alphanumeric() || c == '_';
        let starts = !out.ends_with(ident) && tail[2..].starts_with(ident);
        if !starts {
            out.push_str("r#");
        }
        rest = &tail[2..];
    }
    out.push_str(rest);
    out
}

/// 識別子と記号 1 文字の列にする。空白とコメントと文字列は残らない。
fn tokens(source: &str) -> Vec<String> {
    let stripped = strip_comments_and_literals(&without_raw_prefixes(source));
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

/// `CALL_FILE` の中の、`driver` と `nvrtc` の束縛の関数を名指す所。書いてよいのは `const _` の右辺だけ。
/// `binding:` と `library_address!` は module を渡すので、関数の名前を書かない。
fn direct_binding_violations(source: &str) -> Vec<String> {
    let t = tokens(source);
    let mut out = Vec::new();
    // `sys` を別名にすると、下の照らしに当たらない名指しができる。
    for pattern in ["sys as", "sys : : { self as", "sys : : self as"] {
        for at in positions(&t, pattern) {
            out.push(format!("{CALL_FILE}: renamed binding module at token {at}"));
        }
    }
    for at in positions(&t, "sys : :") {
        let name = t.get(at + 3).map_or("", String::as_str);
        let named = name == "*" || name == "{" || binding_function(name);
        let checked = in_unnamed_const(&t, at) && t.get(at + 4).is_some_and(|end| end == ";");
        if named && !checked {
            out.push(format!(
                "{CALL_FILE}: binding function {name} at token {at}"
            ));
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
            "$vis unsafe fn $name($($arg:passed_type!($ty $(, $passed)?)),*)",
            "const _: unsafe fn($($ty),*) -> $status = $($sys::)+$name;",
            "const fn status_type<T: LibraryStatus>() {} status_type::<$status>()",
            "type Function = unsafe extern fn($(passed_type!($ty $(, $passed)?)),*) -> u32;",
            "const fn status_argument<T: LibraryStatus, U: StatusInteger>() {}",
            "status_argument::<$ty, $passed>();",
            "size_of::<$ty>() == size_of::<$passed>()",
            "&& align_of::<$ty>() == align_of::<$passed>()",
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
        "status_argument::<$ty, $passed>();",
        "&& align_of::<$ty>() == align_of::<$passed>()",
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

/// `library_function!` の呼び出し 1 つの中の字句の範囲。括弧の形は問わない。
fn declarations(t: &[String]) -> Vec<std::ops::Range<usize>> {
    positions(t, "library_function !")
        .into_iter()
        .filter_map(|at| {
            let open = at + 2;
            let close = match t.get(open)?.as_str() {
                "(" => ")",
                "{" => "}",
                "[" => "]",
                _ => return None,
            };
            let mut depth = 0usize;
            for (end, token) in t.iter().enumerate().skip(open) {
                if *token == t[open] {
                    depth += 1;
                } else if token == close {
                    depth -= 1;
                    if depth == 0 {
                        return Some(open..end + 1);
                    }
                }
            }
            None
        })
        .collect()
}

/// `library_function!` の呼び出しで宣言した関数の名前。
fn declared_functions(source: &str) -> Vec<String> {
    let t = tokens(source);
    declarations(&t)
        .into_iter()
        .filter_map(|range| {
            let body = &t[range];
            let name = body.iter().position(|token| token == "fn")? + 1;
            body.get(name).cloned()
        })
        .collect()
}

/// `address:` の関数と、そのライブラリに在ることを確かめる実物の試験の名前の末尾の組。
const DEVICE_LISTS: [(&str, &str); 3] = [
    ("cublas_address", "library"),
    ("driver_address", "driver"),
    ("nvrtc_address", "compiler"),
];

/// 宣言した名前のうち、宣言の `address:` に対応する実物の試験の一覧に無いもの。名前は文字列なので、
/// 一覧は生のソースで読む。
fn unlisted_functions(call: &str, device_tests: &str) -> Vec<String> {
    let list = |library: &str| {
        device_tests
            .split_once(&format!(
                "fn every_declared_function_is_in_the_loaded_{library}("
            ))
            .and_then(|(_, rest)| rest.split_once("assert!("))
            .map_or("", |(list, _)| list)
    };
    let t = tokens(call);
    declarations(&t)
        .into_iter()
        .filter_map(|range| {
            let body = &t[range];
            let name = body.get(body.iter().position(|token| token == "fn")? + 1)?;
            let joined = body.join("");
            let listed = DEVICE_LISTS.iter().any(|(address, library)| {
                joined.contains(&format!("address:{address},"))
                    && list(library).contains(&format!("\"{name}\""))
            });
            (!listed).then(|| name.clone())
        })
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
    for (open, close) in [("(", ")"), ("{", "}"), ("[", "]")] {
        let added =
            format!("{call}\nlibrary_function! {open}\n    fn fandheAdded() -> S;\n{close}");
        assert_eq!(unlisted_functions(&added, &device_tests), ["fandheAdded"]);
    }
    // ほかのライブラリの一覧にだけある名前は、在るとみなさない。
    for (name, address) in [
        ("cuInit", "nvrtc_address"),
        ("nvrtcVersion", "driver_address"),
    ] {
        let added =
            format!("library_function!(\n    fn {name}() -> S;\n    address: {address},\n);");
        assert_eq!(unlisted_functions(&added, &device_tests), [name]);
    }
}

/// 番地を引く関数と、束縛の module の組。どちらも同じライブラリを指す。
const LIBRARIES: [(&str, &str); 3] = [
    ("cublas_address", "cudarc::cublas::sys"),
    ("driver_address", "cudarc::driver::sys"),
    ("nvrtc_address", "cudarc::nvrtc::sys"),
];

/// 宣言の `address:` と `binding:` の組と、番地を引く関数の定義が、`LIBRARIES` に無いもの。
fn library_pair_violations(source: &str) -> Vec<String> {
    let t = tokens(source);
    let text = t.join("");
    let mut out = Vec::new();
    for range in declarations(&t) {
        let body = t[range].join("");
        let listed = LIBRARIES.iter().any(|(address, binding)| {
            body.ends_with(&format!("address:{address},binding:{binding})"))
        });
        if !listed {
            out.push(format!("declaration: {body}"));
        }
    }
    let defined = LIBRARIES
        .iter()
        .filter(|(address, binding)| text.contains(&format!("fn{address}({binding}))")))
        .count();
    if defined
        != positions(&t, "library_address ! (").len()
            - positions(&t, "( symbols )").len()
            - positions(&t, "( absent )").len()
            - positions(&t, "( vanished )").len()
    {
        out.push("address function: the module does not match the name".to_string());
    }
    out
}

// TASK-2974
#[test]
fn each_declaration_takes_the_address_from_the_bound_library() {
    let call = call_source();
    assert_eq!(library_pair_violations(&call), Vec::<String>::new());
    for (from, to) in [
        ("address: nvrtc_address", "address: driver_address"),
        (
            "fn nvrtc_address(cudarc::nvrtc::sys)",
            "fn nvrtc_address(cudarc::driver::sys)",
        ),
    ] {
        assert!(call.contains(from), "{from}");
        assert!(
            !library_pair_violations(&call.replace(from, to)).is_empty(),
            "{to}"
        );
    }
}

/// 宣言の引数で、書き込み先にしてよい型。状態などの束縛の enum を足さない。
const WRITTEN_TYPES: [&str; 12] = [
    "cudarc::driver::sys::CUcontext",
    "cudarc::driver::sys::CUuuid",
    "std::ffi::c_char",
    "cudarc::cublas::sys::cublasHandle_t",
    "cudarc::driver::sys::CUarray",
    "cudarc::driver::sys::CUdeviceptr",
    "std::ffi::c_int",
    "usize",
    "f32",
    "c_void",
    "*mutc_void",
    "*constc_char",
];

/// 宣言の中の `*mut` の引数のうち、指す先が `WRITTEN_TYPES` に無いもの。
fn unlisted_written_types(source: &str) -> Vec<String> {
    let t = tokens(source);
    let mut out = Vec::new();
    for range in declarations(&t) {
        let body = &t[range];
        let mut at = 0;
        while at + 1 < body.len() {
            if body[at] == "*" && body[at + 1] == "mut" {
                let pointee: String = body[at + 2..]
                    .iter()
                    .take_while(|token| !matches!(token.as_str(), "," | ")"))
                    .cloned()
                    .collect();
                if !WRITTEN_TYPES.contains(&pointee.as_str()) {
                    out.push(pointee);
                }
                // 入れ子のポインタは、外側の 1 回だけ見る。
                at += 2;
                while at < body.len() && !matches!(body[at].as_str(), "," | ")") {
                    at += 1;
                }
            }
            at += 1;
        }
    }
    out
}

// TASK-2974
#[test]
fn no_declaration_lets_the_library_write_an_enum() {
    assert_eq!(unlisted_written_types(&call_source()), Vec::<String>::new());
    let added = "library_function!(\n    fn f(out: *mut cudarc::driver::sys::CUresult) -> S;\n);";
    assert_eq!(
        unlisted_written_types(added),
        ["cudarc::driver::sys::CUresult"]
    );
}

/// 戻り値や引数を整数で読み書きしてよい束縛の型。足すときは 1 行足す。
const STATUS_TYPES: [&str; 3] = [
    "cudarc::cublas::sys::cublasStatus_t",
    "cudarc::driver::sys::CUresult",
    "cudarc::nvrtc::sys::nvrtcResult",
];

/// `LibraryStatus` を付けた型。
fn status_types(source: &str) -> Vec<String> {
    let t = tokens(source);
    positions(&t, "LibraryStatus for")
        .into_iter()
        .map(|at| {
            t[at + 2..]
                .iter()
                .take_while(|token| *token != "{")
                .cloned()
                .collect()
        })
        .collect()
}

// TASK-2974
#[test]
fn only_the_listed_types_are_status_types_and_the_layout_checks_are_always_built() {
    let all: Vec<String> = sources()
        .iter()
        .flat_map(|(_, source)| status_types(source))
        .collect();
    assert_eq!(all, STATUS_TYPES);
    let call = call_source();
    assert!(positions(&tokens(&call), "# [ cfg ( test ) ] const _").is_empty());
    let added = format!("{call}\n#[cfg(test)]\nconst _: () = assert!(true);");
    assert!(!positions(&tokens(&added), "# [ cfg ( test ) ] const _").is_empty());
}

/// `test` だけの cfg が付いた項目を除いた字句。
fn product_tokens(source: &str) -> Vec<String> {
    let t = tokens(source);
    let mut out = Vec::new();
    let mut at = 0;
    while at < t.len() {
        let rest = t[at..].iter().take(7).map(String::as_str);
        let head: Vec<&str> = rest.collect();
        let test_only = matches!(
            head[..],
            ["#", "[", "cfg", "(", "test", ")", "]"] | ["#", "[", "cfg", "(", "all", "(", "test"]
        );
        if !test_only {
            out.push(t[at].clone());
            at += 1;
            continue;
        }
        // 属性の後ろの 1 項目（文・欄を含む）を飛ばす。欄と文は `,` でも終わる。
        let declares_item = t[at..]
            .iter()
            .take_while(|token| !matches!(token.as_str(), "{" | ";" | ":"))
            .any(|token| matches!(token.as_str(), "fn" | "mod" | "impl" | "struct" | "enum"));
        let mut depth = 0i32;
        while at < t.len() {
            match t[at].as_str() {
                "{" | "(" | "[" => depth += 1,
                "}" | ")" | "]" => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                    if depth == 0 && t[at] == "}" {
                        at += 1;
                        break;
                    }
                }
                "," if depth == 0 && declares_item => {}
                ";" | "," if depth == 0 => {
                    at += 1;
                    break;
                }
                _ => {}
            }
            at += 1;
        }
    }
    out
}

/// `cudarc` 0.19.10 の `driver` と `nvrtc` の安全な口の公開のメソッドと関数のうち、呼ぶとドライバか NVRTC を
/// 呼び得るもの（ほかの公開のメソッドを通るものも含む）と、`DriverError` の `error_name`。版を上げるときに拾い直す。
///
/// 入れないもの: 標準の trait の実装（`clone`・`drop`・`try_from`。呼ぶ形が標準の型と字句で同じ）、
/// `Ptx` の `as_bytes`・`to_src`（中身はメモリ上の値を読むだけ）、`new`（型の名前と組で `wrapped_calls` が数える）。
const WRAPPED_METHODS: [&str; 94] = [
    "alloc",
    "alloc_pinned",
    "alloc_pinned_with_flags",
    "alloc_unified",
    "alloc_zeros",
    "arg",
    "as_mut_ptr",
    "as_mut_slice",
    "as_ptr",
    "as_slice",
    "attach",
    "attribute",
    "begin_capture",
    "binary_version",
    "bind_to_thread",
    "capture_status",
    "check_device_access",
    "check_host_access",
    "clone_dtod",
    "clone_dtoh",
    "clone_htod",
    "compile_ptx",
    "compile_ptx_with_opts",
    "compute_capability",
    "const_size_bytes",
    "device_count",
    "device_ptr",
    "device_ptr_mut",
    "elapsed_ms",
    "end_capture",
    "error_name",
    "fork",
    "from_raw_context",
    "get_attribute",
    "get_cache_config",
    "get_global",
    "get_limit",
    "import_external_memory",
    "is_complete",
    "join",
    "launch",
    "launch_cooperative",
    "leak",
    "load_function",
    "load_module",
    "local_size_bytes",
    "map_all",
    "map_range",
    "max_threads_per_block",
    "mem_get_info",
    "memcpy_dtod",
    "memcpy_dtoh",
    "memcpy_dtov",
    "memcpy_htod",
    "memcpy_stod",
    "memset_zeros",
    "name",
    "new_cig",
    "new_event",
    "new_non_primary",
    "new_stream",
    "new_stream_with_priority",
    "null",
    "num_regs",
    "occupancy_available_dynamic_smem_per_block",
    "occupancy_max_active_blocks_per_multiprocessor",
    "occupancy_max_active_clusters",
    "occupancy_max_potential_block_size",
    "occupancy_max_potential_cluster_size",
    "prefetch",
    "profiler_start",
    "profiler_stop",
    "ptx_version",
    "record",
    "record_event",
    "set_attribute",
    "set_blocking_synchronize",
    "set_cache_config",
    "set_flags",
    "set_function_cache_config",
    "set_limit",
    "shared_size_bytes",
    "stream_synced_mut_slice",
    "stream_synced_slice",
    "synchronize",
    "total_mem",
    "try_clone",
    "try_is_complete",
    "upgrade_device_ptr",
    "upload",
    "uuid",
    "view_ptr",
    "view_ptr_mut",
    "wait",
];

/// `WRAPPED_METHODS` と同じ名前の、自分の型か標準ライブラリのものを呼ぶ受け手。（名前, 受け手）の組で、
/// ここに無い受け手は数える。受け手は、呼び出しの `.` か `::` の前の 1 語。
const OTHER_RECEIVERS: [(&str, &str); 14] = [
    // 標準ライブラリのスライスと `Vec` の値。
    ("as_mut_ptr", "attributes"),
    ("as_mut_ptr", "name_bytes"),
    ("as_mut_ptr", "params"),
    ("as_mut_ptr", "part"),
    ("as_mut_slice", "out"),
    ("as_ptr", "address"),
    ("as_ptr", "bytes"),
    ("as_ptr", "part"),
    // 標準ライブラリの `ptr::null`。
    ("null", "ptr"),
    // 自分の型のメソッドと、自分の module の関数（中の `cudarc` の呼び出しは、その場所で数える）。
    ("check_host_access", "resolves"),
    ("name", "op"),
    ("prefetch", "managed_memory"),
    ("set_limit", "blocks"),
    // `NonNull::dangling().as_ptr()`。受け手が呼び出しの結果なので、関数の名前で分ける。
    ("as_ptr", "dangling"),
];

/// `sys::` の下の名前のうち、型でなく関数を指すもの。
fn binding_function(name: &str) -> bool {
    let upper_after = |prefix: &str| {
        name.strip_prefix(prefix)
            .and_then(|rest| rest.chars().next())
            .is_some_and(char::is_uppercase)
    };
    matches!(name, "is_culib_present" | "culib")
        || (upper_after("cu") || upper_after("nvrtc"))
            && !matches!(name, "nvrtcResult" | "nvrtcProgram")
}

/// `at` の次が `(` か、`::<...>` を挟んだ `(` か。
fn followed_by_call(t: &[String], at: usize) -> bool {
    let is = |i: usize, want: &str| t.get(i).is_some_and(|x| x == want);
    let mut next = at + 1;
    if is(next, ":") && is(next + 1, ":") && is(next + 2, "<") {
        let mut depth = 0usize;
        next += 2;
        while next < t.len() {
            if is(next, "<") {
                depth += 1;
            } else if is(next, ">") && !is(next - 1, "-") {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            next += 1;
        }
        next += 1;
    }
    is(next, "(")
}

/// 製品の字句の中の、`cudarc` を通してライブラリを呼ぶ所の名前。束縛の関数は `sys::` を付け、
/// `result` の module の下は `result::` とまとめる。この 2 つは、呼び出さずに値で渡す形も数える。
fn wrapped_calls(source: &str) -> Vec<String> {
    wrapped_calls_in(&product_tokens(source))
}

fn wrapped_calls_in(t: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for (at, token) in t.iter().enumerate() {
        let after = |offset: usize| t.get(at + offset).map_or("", String::as_str);
        let before = |offset: usize| at.checked_sub(offset).map_or("", |i| t[i].as_str());
        let called = followed_by_call(t, at);
        let path = before(1) == ":" && before(2) == ":";
        // `use` の波括弧の中の関数と glob。
        if token == "sys" && after(1) == ":" && after(2) == ":" {
            if after(3) == "*" {
                out.push("sys::*".to_string());
            } else if after(3) == "{" {
                let inside = t[at + 4..].iter().take_while(|x| *x != "}");
                out.extend(
                    inside
                        .filter(|x| binding_function(x))
                        .map(|x| format!("sys::{x}")),
                );
            }
        }
        if path && before(3) == "sys" && binding_function(token) {
            out.push(format!("sys::{token}"));
            continue;
        }
        if token == "result" {
            let of_cudarc = path && matches!(before(3), "driver" | "nvrtc");
            let used = after(1) == ":" && after(2) == ":" && !matches!(before(3), "std" | "core");
            if of_cudarc || used {
                out.push("result::".to_string());
            }
            continue;
        }
        if called && path && matches!(before(3), "CudaContext" | "Profiler") && token == "new" {
            out.push(format!("{}::new", before(3)));
            continue;
        }
        if !WRAPPED_METHODS.contains(&token.as_str()) {
            continue;
        }
        if called && (before(1) == "." || path) {
            // 受け手が呼び出しの結果のときは、その関数の名前。
            let receiver = match if path { before(3) } else { before(2) } {
                ")" if before(3) == "(" => before(4),
                other => other,
            };
            let other = OTHER_RECEIVERS.contains(&(token.as_str(), receiver))
                || match token.as_str() {
                    // `cudarc` の `join` と `wait` は引数を 1 つ受ける。文字列だけを渡す形は、引数が残らない。
                    "join" => after(2) == ")",
                    // `state` を渡すのは `Condvar` の `wait`。
                    "wait" => after(2) == ")" || after(2) == "state" && after(3) == ")",
                    // 自分の型の `record` は、記録先を最初に受ける。
                    "record" => after(2) == "encoder",
                    _ => false,
                };
            if !other {
                out.push(token.clone());
            }
        } else if path && cudarc_qualifier(before(3)) {
            // 呼び出さずに関数として渡す形。
            out.push(token.clone());
        }
    }
    out
}

/// 呼び出さずに関数を渡すときの、`cudarc` の型か module の名前。
fn cudarc_qualifier(name: &str) -> bool {
    name.starts_with("Cuda")
        || matches!(
            name,
            "PinnedHostSlice"
                | "UnifiedSlice"
                | "DevicePtr"
                | "DevicePtrMut"
                | "HostSlice"
                | "ExternalMemory"
                | "nvrtc"
                // `<CudaStream>::wait` の形。
                | ">"
        )
}

/// 製品の `use` で `cudarc` から取り込んでよいもの。型と定数と module だけで、別名はその組ごとに並べる。
const IMPORTS: [&str; 39] = [
    "cudarc::cublas::sys::cublasStatus_t",
    "cudarc::driver::CudaContext",
    "cudarc::driver::CudaEvent",
    "cudarc::driver::CudaFunction",
    "cudarc::driver::CudaModule",
    "cudarc::driver::CudaSlice",
    "cudarc::driver::CudaStream",
    "cudarc::driver::CudaView",
    "cudarc::driver::CudaViewMut",
    "cudarc::driver::DevicePtr",
    "cudarc::driver::DevicePtrMut",
    "cudarc::driver::DeviceSlice",
    "cudarc::driver::DriverError",
    "cudarc::driver::PinnedHostSlice",
    "cudarc::driver::SyncOnDrop",
    "cudarc::driver::UnifiedSlice",
    "cudarc::driver::UnifiedView",
    "cudarc::driver::UnifiedViewMut",
    "cudarc::driver::sys::CUDA_ARRAY3D_DESCRIPTOR",
    "cudarc::driver::sys::CUDA_ARRAY3D_LAYERED",
    "cudarc::driver::sys::CUDA_ARRAY3D_SURFACE_LDST",
    "cudarc::driver::sys::CUarray",
    "cudarc::driver::sys::CUarray_format",
    "cudarc::driver::sys::CUarray_st",
    "cudarc::driver::sys::CUdevice_attribute as Attr",
    "cudarc::driver::sys::CUdeviceptr",
    "cudarc::driver::sys::CUfunction_attribute_enum as Attr",
    "cudarc::driver::sys::CUlaunchAttribute",
    "cudarc::driver::sys::CUlaunchAttributeID",
    "cudarc::driver::sys::CUlaunchAttributeValue",
    "cudarc::driver::sys::CUmemLocation",
    "cudarc::driver::sys::CUmemLocationType_enum as LocationType",
    "cudarc::driver::sys::CUmem_advise",
    "cudarc::driver::sys::CUresult",
    "cudarc::driver::sys::self",
    "cudarc::nvrtc::CompileError",
    "cudarc::nvrtc::CompileOptions",
    "cudarc::nvrtc::Ptx",
    "cudarc::nvrtc::sys::nvrtcResult",
];

/// 製品の `use` と `extern crate` が `cudarc` から取り込むものを、`cudarc::` からの道と別名の形で返す。
fn cudarc_imports(source: &str) -> Vec<String> {
    let t = product_tokens(source);
    let mut out = Vec::new();
    for (at, token) in t.iter().enumerate() {
        if token == "use" {
            let mut next = at + 1;
            use_tree(&t, &mut next, "", &mut out);
        }
        if token == "cudarc" && at >= 2 && t[at - 2] == "extern" && t[at - 1] == "crate" {
            out.push("extern crate cudarc".to_string());
        }
    }
    out.retain(|path| {
        path.trim_start_matches("::").starts_with("cudarc")
            || path == "extern crate cudarc"
            || renames_a_module(path)
    });
    out
}

/// 道が、`cudarc` の module の名前（`sys`・`result`・`driver`・`nvrtc`）を別名にするか。取り込んだ module の
/// 相対の別名を、道の根によらず捕まえる。
fn renames_a_module(path: &str) -> bool {
    path.split_once(" as ").is_some_and(|(from, _)| {
        let from = from.strip_suffix("::self").unwrap_or(from);
        let last = from.rsplit("::").next().unwrap_or(from);
        matches!(last, "sys" | "result" | "driver" | "nvrtc")
    })
}

/// `use` の木 1 つを読み、葉を `out` に足す。`at` は木の次の字句まで進む。
fn use_tree(t: &[String], at: &mut usize, prefix: &str, out: &mut Vec<String>) {
    let mut path = prefix.to_string();
    while let Some(token) = t.get(*at) {
        match token.as_str() {
            "{" => {
                *at += 1;
                while t.get(*at).is_some_and(|x| x != "}") {
                    use_tree(t, at, &path, out);
                    if t.get(*at).is_some_and(|x| x == ",") {
                        *at += 1;
                    }
                }
                *at += 1;
                return;
            }
            "," | ";" | "}" => break,
            "as" => {
                path.push_str(" as ");
                if let Some(alias) = t.get(*at + 1) {
                    path.push_str(alias);
                }
                *at += 2;
                break;
            }
            other => {
                path.push_str(other);
                *at += 1;
            }
        }
    }
    out.push(path);
}

/// `wrapped_calls` の今の一覧と個数。置き換えた分を消していく。
const REMAINING: &[(&str, usize)] = &[
    ("CudaContext::new", 1),
    ("alloc_pinned_with_flags", 2),
    ("alloc_unified", 1),
    ("alloc_zeros", 1),
    ("as_mut_ptr", 1),
    ("as_slice", 1),
    ("binary_version", 1),
    ("compile_ptx_with_opts", 2),
    ("const_size_bytes", 1),
    // `device_ptr`・`device_ptr_mut` は、受け手の型が字句から分からないので、自分の型の同じ名前のメソッドも含む
    // （中で `cudarc` の物を呼ぶ分け方の腕）。
    ("device_ptr", 7),
    ("device_ptr_mut", 3),
    ("join", 1),
    ("load_function", 2),
    ("load_module", 2),
    ("local_size_bytes", 1),
    ("max_threads_per_block", 1),
    ("memcpy_dtod", 3),
    ("memcpy_dtoh", 2),
    ("memcpy_htod", 2),
    ("memset_zeros", 3),
    ("new_event", 2),
    ("new_stream", 3),
    ("num_regs", 1),
    ("occupancy_max_active_blocks_per_multiprocessor", 1),
    ("occupancy_max_potential_cluster_size", 1),
    ("ptx_version", 1),
    ("record", 1),
    ("record_event", 6),
    ("set_attribute", 1),
    ("shared_size_bytes", 2),
    ("synchronize", 14),
    ("sys::is_culib_present", 2),
    ("try_is_complete", 2),
    ("wait", 1),
];

fn remaining_calls() -> std::collections::BTreeMap<String, usize> {
    let mut counts = std::collections::BTreeMap::new();
    for (path, source) in sources() {
        if path.ends_with("_tests.rs") {
            continue;
        }
        for name in wrapped_calls(&source) {
            *counts.entry(name).or_insert(0) += 1;
        }
    }
    counts
}

// TASK-2974
#[test]
fn only_the_listed_places_still_call_through_cudarc() {
    let want: std::collections::BTreeMap<String, usize> = REMAINING
        .iter()
        .map(|(name, count)| (name.to_string(), *count))
        .collect();
    assert_eq!(remaining_calls(), want);
    for (sample, found) in [
        ("fn f() { cudarc::driver::result::init() }", "result::"),
        ("fn f() { cudarc::driver::sys::cuInit(0) }", "sys::cuInit"),
        (
            "fn f() { cudarc::nvrtc::sys::nvrtcVersion(a, b) }",
            "sys::nvrtcVersion",
        ),
        ("fn f() { stream.synchronize() }", "synchronize"),
        ("fn f() { g(CudaEvent::synchronize) }", "synchronize"),
        ("fn f() { stream.alloc_zeros::<u8>(n) }", "alloc_zeros"),
        (
            "fn f() { context.alloc_pinned_with_flags::<u8>(n, 0) }",
            "alloc_pinned_with_flags",
        ),
        (
            "fn f() { context.alloc_unified::<Vec<u8>>(n, true) }",
            "alloc_unified",
        ),
        ("fn f() { stream.wait(&event) }", "wait"),
        ("fn f() { g(CudaStream::wait) }", "wait"),
        ("fn f() { view.device_ptr(stream) }", "device_ptr"),
        ("fn f() { view.device_ptr_mut(stream) }", "device_ptr_mut"),
        ("fn f() { pinned.as_ptr() }", "as_ptr"),
        ("fn f() { pinned.as_mut_ptr() }", "as_mut_ptr"),
        ("fn f() { g(cudarc::driver::result::init) }", "result::"),
        ("use cudarc::driver::result;", "result::"),
        ("fn f() { g(cudarc::driver::sys::cuInit) }", "sys::cuInit"),
        (
            "use cudarc::nvrtc::sys::{nvrtcResult, nvrtcVersion};",
            "sys::nvrtcVersion",
        ),
        ("use cudarc::driver::sys::*;", "sys::*"),
        ("fn f() { function.num_regs() }", "num_regs"),
        (
            "fn f() { function.shared_size_bytes() }",
            "shared_size_bytes",
        ),
        ("fn f() { function.const_size_bytes() }", "const_size_bytes"),
        ("fn f() { function.local_size_bytes() }", "local_size_bytes"),
        ("fn f() { function.ptx_version() }", "ptx_version"),
        ("fn f() { function.binary_version() }", "binary_version"),
        (
            "fn f() { function.max_threads_per_block() }",
            "max_threads_per_block",
        ),
        ("fn f() { pinned.as_slice() }", "as_slice"),
        ("fn f() { context.alloc_pinned::<u8>(n) }", "alloc_pinned"),
        ("fn f() { stream.clone_dtoh(&slice) }", "clone_dtoh"),
        ("fn f() { g(CudaFunction::num_regs) }", "num_regs"),
        ("fn f() { g(<CudaStream>::wait) }", "wait"),
        ("fn f() { stream.join(other) }", "join"),
        ("fn f() { event.record(&stream) }", "record"),
        ("fn f() { other.name() }", "name"),
        ("fn f() { Profiler::new() }", "Profiler::new"),
        ("fn f() { e.error_name() }", "error_name"),
    ] {
        assert_eq!(wrapped_calls(sample), [found], "{sample}");
    }
    for sample in [
        "fn f() { bytes.as_ptr() }",
        "fn f() { NonNull::<u8>::dangling().as_ptr() }",
        "fn f() { barrier.wait() }",
        "fn f() { condvar.wait(state) }",
        "fn f() { parts.join(\"\\n\") }",
        "fn f() { op.name() }",
        "fn f() { open.record(encoder.id()) }",
        "fn f() { std::ptr::null() }",
        "fn f() -> std::result::Result<(), E> { Ok(()) }",
        "fn f() -> cudarc::driver::sys::CUresult { g(cudarc::nvrtc::sys::nvrtcResult::X) }",
    ] {
        assert!(wrapped_calls(sample).is_empty(), "{sample}");
    }
    assert!(wrapped_calls("#[cfg(test)]\nmod t { fn f() { s.synchronize() } }").is_empty());
    assert!(wrapped_calls("#[cfg(all(test, unix))]\nfn f() { s.synchronize() }").is_empty());
    let with_generics =
        "#[cfg(test)]\nfn f(&self) -> Result<u32, E> { s.synchronize() }\nfn g() { s.join(&t) }";
    assert_eq!(wrapped_calls(with_generics), ["join"]);
}

// TASK-2974
#[test]
fn the_call_file_names_no_driver_or_compiler_function() {
    let call = call_source();
    assert_eq!(direct_binding_violations(&call), Vec::<String>::new());
    for sample in [
        "fn f() { cudarc::driver::sys::cuInit(0) }",
        "fn f() { cudarc::nvrtc::sys::nvrtcVersion(a, b) }",
        "fn f() { let g = cudarc::driver::sys::cuInit; }",
        "use cudarc::driver::sys::{self, cuInit};",
        "use cudarc::nvrtc::sys::*;",
        "use cudarc::driver::sys::self; use sys as s; fn f() { s::cuInit(0) }",
        "use cudarc::driver::sys::self; use r#sys as s; fn f() { s::cuInit(0) }",
        "use cudarc::driver::sys::{self as s}; fn f() { s::cuInit(0) }",
    ] {
        let added = format!("{call}\n{sample}");
        assert!(!direct_binding_violations(&added).is_empty(), "{sample}");
    }
}

// TASK-2974
#[test]
fn only_the_listed_names_are_imported_from_cudarc() {
    let mut used = std::collections::BTreeSet::new();
    for (path, source) in sources() {
        if path.ends_with("_tests.rs") {
            continue;
        }
        used.extend(cudarc_imports(&source));
    }
    let want: std::collections::BTreeSet<String> = IMPORTS.iter().map(|x| x.to_string()).collect();
    assert_eq!(used, want);
    for sample in [
        "use cudarc::nvrtc::compile_ptx_with_opts;",
        "use cudarc::driver::result as r;",
        "use cudarc::driver::sys as s;",
        "use cudarc::driver::sys::{self as s};",
        "use cudarc::driver::{CudaStream as S};",
        "use {cudarc::driver::result, std::fmt};",
        "pub(crate) use ::cudarc::driver::*;",
        "use cudarc as c;",
        "extern crate cudarc as c;",
        "use cudarc::driver::sys::self; use sys as s;",
        "use sys::{self as s};",
        "use self::sys as s;",
        "use r#sys as s;",
        "use result as r;",
        "use super::driver as d;",
        "use {nvrtc as n};",
    ] {
        let found = cudarc_imports(sample);
        assert!(!found.is_empty(), "{sample}");
        assert!(
            found.iter().any(|x| !IMPORTS.contains(&x.as_str())),
            "{sample}: {found:?}"
        );
    }
    assert!(cudarc_imports("#[cfg(test)]\nmod t { use cudarc::driver::result; }").is_empty());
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

/// `cudarc` が、仕事の前に context の記録を見る名前。device の記録はここでは見えないので、呼ぶ側が先に見る。
const CHECKED_FIRST: [&str; 24] = [
    "alloc_pinned_with_flags",
    "alloc_unified",
    "alloc_zeros",
    "as_mut_ptr",
    "as_slice",
    "binary_version",
    "const_size_bytes",
    "join",
    "load_module",
    "local_size_bytes",
    "max_threads_per_block",
    "memcpy_dtod",
    "memcpy_dtoh",
    "memcpy_htod",
    "memset_zeros",
    "new_event",
    "new_stream",
    "num_regs",
    "ptx_version",
    "record",
    "record_event",
    "shared_size_bytes",
    "synchronize",
    "wait",
];

/// 記録を見る口（`after_record` と、それを通す `function_attribute`）の括弧の中を除いた字句。
fn outside_the_gate(source: &str) -> Vec<String> {
    let t = product_tokens(source);
    let mut out = Vec::new();
    let mut at = 0;
    while at < t.len() {
        out.push(t[at].clone());
        let gate = matches!(t[at].as_str(), "after_record" | "function_attribute")
            && t.get(at + 1).is_some_and(|x| x == "(");
        at += 1;
        if gate {
            let mut depth = 0usize;
            while at < t.len() {
                match t[at].as_str() {
                    "(" => depth += 1,
                    ")" => depth -= 1,
                    _ => {}
                }
                at += 1;
                if depth == 0 {
                    break;
                }
            }
        }
    }
    out
}

// TASK-2974
#[test]
fn the_calls_that_skip_the_record_check_are_listed() {
    let mut found = std::collections::BTreeMap::new();
    for (path, source) in sources() {
        if path.ends_with("_tests.rs") {
            continue;
        }
        for name in wrapped_calls_in(&outside_the_gate(&source)) {
            if CHECKED_FIRST.contains(&name.as_str()) {
                *found.entry((path.clone(), name)).or_insert(0usize) += 1;
            }
        }
    }
    let listed: Vec<String> = found
        .into_iter()
        .map(|((path, name), count)| format!("{path} {name} {count}"))
        .collect();
    assert_eq!(listed, UNGATED);
    assert!(
        wrapped_calls_in(&outside_the_gate(
            "fn f() { c.after_record(|| s.synchronize()) }"
        ))
        .is_empty()
    );
    assert_eq!(
        wrapped_calls_in(&outside_the_gate(
            "fn f() { c.after_record(|| a()); s.synchronize() }"
        )),
        ["synchronize"]
    );
}

/// 記録を見る口を通さない呼び出し。解放・終わりの確かめ・device を開く道と、固定した領域を持つ module の待ち。
const UNGATED: [&str; 9] = [
    // device を開く道の記録の作成と、`enqueue_zeroing`（解放の道）。
    "src/backend_cuda.rs memset_zeros 1",
    "src/backend_cuda.rs new_event 1",
    "src/backend_cuda.rs new_stream 1",
    "src/backend_cuda.rs record 1",
    // `enqueue_zeroing` と `release_unpooled_block`。
    "src/backend_cuda.rs record_event 2",
    // device を開く道 1、終わりの確かめ 3、device を落とす道 3。
    "src/backend_cuda.rs synchronize 7",
    // `HostMemory` の破棄と、順序の印の待ち。
    "src/backend_cuda/host_memory.rs synchronize 1",
    "src/backend_cuda/host_memory.rs wait 1",
    // 直前の `bind_current_thread` が 2 つの記録を見る。
    "src/backend_cuda/managed_memory.rs alloc_unified 1",
];
