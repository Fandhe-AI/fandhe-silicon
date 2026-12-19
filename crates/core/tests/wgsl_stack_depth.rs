//! 深さの上限の内側の入力を `check_source` に通しても、小さいスタックの呼び出し元を溢れさせないことの試験。
//!
//! 入力の WGSL は信頼できない値で、検査の再帰は呼び出し元のスレッドのスタックを使う。
//! 既定の 2 MiB より小さい 1.25 MiB のスレッドで、道ごとに構文の入れ子の上限まで潜る入力を流す。
//! 溢れるとプロセスごと落ちるので、道ごとに別の試験にして落ちた名前で道が分かるようにする。
//!
//! feature `wgsl` が要る。GPU も device も要らない。

use fandhe_silicon_core::wgsl::{check_source, parser, resolve_overrides};

/// 試験のスレッドのスタックの大きさ（バイト）。既定の 2 MiB より小さく、道ごとの最小（Linux の debug で最大 847 KiB）に
/// 対して aarch64 の枠の差（約 1.1 倍）を見込んだ余裕を持たせる。
const STACK_BYTES: usize = 1280 * 1024;

/// 構文の入れ子の上限（`(`・`[`・`{`・テンプレート引数の合計）の内側で、関数本体の `{` の分を引いた深さ。
const NEST: usize = parser::MAX_NESTING_DEPTH - 2;

/// 名前解決の参照の連鎖の上限いっぱいの段数。
const CHAIN: usize = 128;

/// `source` を `STACK_BYTES` のスレッドで検査し、受理なら `true` を返す。スタックが溢れるとプロセスごと落ちる。
fn check_small_stack(source: String) -> bool {
    std::thread::Builder::new()
        .stack_size(STACK_BYTES)
        .spawn(move || check_source(&source).is_ok())
        .expect("spawn")
        .join()
        .expect("no panic")
}

/// `open` を `n` 個重ねた中心に `core` を置き、`close` を `n` 個閉じた式。
fn nest(open: &str, core: &str, close: &str, n: usize) -> String {
    format!("{}{core}{}", open.repeat(n), close.repeat(n))
}

/// 式 `expr` を、モジュールの `const` の初期値と関数の中の `let` の初期値の両方に置いて検査する。
fn both_places(expr: &str) {
    assert!(
        check_small_stack(format!("const a = {expr};\n")),
        "module const"
    );
    assert!(
        check_small_stack(format!(
            "fn f(p: i32, q: array<i32, 4>) {{ let a = {expr}; }}\n"
        )),
        "function let"
    );
}

#[test]
fn nested_parentheses() {
    both_places(&nest("(", "1", ")", NEST));
    both_places(&nest("-(", "1", ")", NEST));
}

#[test]
fn nested_binary_operands() {
    both_places(&nest("1 + (", "1", ")", NEST));
    both_places(&nest("1 * (", "1", ")", NEST));
    // 実行時の値を含む右の入れ子（定数でない式の型づけの道）。
    assert!(check_small_stack(format!(
        "fn f(p: i32) {{ let a = {}; }}\n",
        nest("p + (", "p", ")", NEST)
    )));
}

#[test]
fn nested_function_calls() {
    both_places(&nest("abs(", "1", ")", NEST));
    both_places(&nest("max(1, ", "1", ")", NEST));
    assert!(check_small_stack(format!(
        "fn f(p: i32) {{ let a = {}; }}\n",
        nest("abs(", "p", ")", NEST)
    )));
}

#[test]
fn nested_constructors() {
    both_places(&nest("array(", "1", ")", NEST));
    both_places(&nest("i32(", "1", ")", NEST));
    assert!(check_small_stack(format!(
        "fn f(p: i32) {{ let a = {}; }}\n",
        nest("i32(", "p", ")", NEST)
    )));
}

#[test]
fn const_reference_chains() {
    let mut module = String::from("const c0 = 1;\n");
    let mut local = String::from("fn f() {\nconst c0 = 1;\n");
    for i in 1..CHAIN {
        module.push_str(&format!("const c{i} = c{} + 1;\n", i - 1));
        local.push_str(&format!("const c{i} = c{} + 1;\n", i - 1));
    }
    local.push_str("}\n");
    assert!(check_small_stack(module));
    assert!(check_small_stack(local));
}

#[test]
fn nested_shifts() {
    both_places(&nest("0u << (", "0u", ")", NEST));
    assert!(check_small_stack(format!(
        "fn f(p: u32) {{ let a = {}; }}\n",
        nest("0u << (", "p", ")", NEST)
    )));
}

#[test]
fn nested_indices() {
    assert!(check_small_stack(format!(
        "const t = array<i32, 2>(0, 1);\nconst a = {};\n",
        nest("t[", "0", "]", NEST)
    )));
    assert!(check_small_stack(format!(
        "fn f(q: array<i32, 4>) {{ let a = {}; }}\n",
        nest("q[", "0", "]", NEST)
    )));
}

#[test]
fn nested_statements() {
    assert!(check_small_stack(format!(
        "fn f() {{ {} }}\n",
        nest("if true { ", "", " }", NEST)
    )));
    assert!(check_small_stack(format!(
        "fn f() {{ {} }}\n",
        nest("{ ", "let a = 1;", " }", NEST)
    )));
}

#[test]
fn nested_mixed_operators() {
    // 二項・前置・添字・呼び出しを 1 段に重ねる（式の評価は 1 段で複数回入る）。
    both_places(&nest("1 + -array(", "1", ")[0]", NEST));
    assert!(check_small_stack(format!(
        "fn f(p: i32) {{ let a = {}; }}\n",
        nest("p + -array(", "p", ")[0]", NEST)
    )));
}

#[test]
fn nested_else_and_loop_statements() {
    assert!(check_small_stack(format!(
        "fn f() {{ {} }}\n",
        nest("if true { } else { ", "", " }", NEST)
    )));
    assert!(check_small_stack(format!(
        "fn f() {{ {} }}\n",
        nest("loop { ", "break;", " }", NEST)
    )));
    assert!(check_small_stack(format!(
        "fn f(p: i32) {{ {} }}\n",
        nest("if p == 1 { } else if p == 2 { } else { ", "", " }", NEST)
    )));
}

#[test]
fn nested_template_arguments() {
    assert!(check_small_stack(format!(
        "var<private> a: {};\n",
        nest("array<", "i32", ", 1>", NEST)
    )));
    assert!(check_small_stack(format!(
        "fn f() {{ var a: {}; let b = {}(); }}\n",
        nest("array<", "i32", ", 1>", NEST),
        nest("array<", "i32", ", 1>", NEST)
    )));
}

/// `source` を検査し、すべての `override` の値を解決して、全部が解決できたかを返す。
fn resolve_all_small_stack(source: String) -> bool {
    std::thread::Builder::new()
        .stack_size(STACK_BYTES)
        .spawn(move || {
            let Ok(module) = check_source(&source) else {
                return false;
            };
            let set: Vec<_> = module.overrides().iter().map(|o| o.index()).collect();
            resolve_overrides(&module, &set, &[]).is_ok_and(|v| v.len() == set.len())
        })
        .expect("spawn")
        .join()
        .expect("no panic")
}

#[test]
fn override_reference_chain_and_nested_initializers() {
    let mut chain = String::from("override o0: i32 = 1;\n");
    for i in 1..CHAIN {
        chain.push_str(&format!("override o{i}: i32 = o{} + 1;\n", i - 1));
    }
    assert!(resolve_all_small_stack(chain));
    for expr in [
        nest("1 + (", "1", ")", NEST),
        nest("1 + -array(", "1", ")[0]", NEST),
        nest("abs(", "1", ")", NEST),
    ] {
        assert!(resolve_all_small_stack(format!(
            "override o: i32 = {expr};\n"
        )));
    }
}
