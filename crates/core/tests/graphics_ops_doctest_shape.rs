//! `GraphicsOps` の rustdoc にある `compile_fail,E0046` の例の形を、ソースの文字列から確かめる統合テスト。
//!
//! rustdoc の `compile_fail,E0046` は「E0046 が出ること」しか見ない。例の局所の実装から別の操作が
//! 抜けても通ってしまうので、各例が「trait の全操作から狙った 1 操作だけを除いた集合」であることをここで押さえる。
//! 同じ集合に除いた 1 操作を足した実装がコンパイルに通ることは、rustdoc 側の通常の例が確かめる。
//! 既定の本体を持つ操作は実装に要らないので、「全操作」は既定の本体を持たない必須の操作だけを数える。

use std::collections::BTreeSet;

const SOURCE: &str = include_str!("../src/graphics.rs");

/// `fn name(` の行から操作名を取り出す。
fn fn_name(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix("fn ")?;
    Some(rest.split('(').next()?.trim())
}

/// `pub trait GraphicsOps` の本体にある操作名を、必須の操作と既定の本体を持つ操作に分けた組。
///
/// 署名の終わりは、`fn` の行から数えて最初に `;`（必須）か `{`（既定の本体）で終わる行とする。
fn trait_ops() -> (BTreeSet<String>, BTreeSet<String>) {
    let body = SOURCE
        .split("pub trait GraphicsOps {")
        .nth(1)
        .expect("trait GraphicsOps");
    let mut required = BTreeSet::new();
    let mut defaulted = BTreeSet::new();
    let mut pending: Option<String> = None;
    for line in body.lines() {
        if line.starts_with('}') {
            break;
        }
        // trait 直下の宣言だけ（4 スペースの字下げ・doc コメントでない行）を拾う。
        if line.starts_with("    fn ") {
            assert!(pending.is_none(), "previous signature has no end");
            pending = Some(fn_name(line).expect("fn name").to_string());
        }
        if pending.is_some() {
            let end = line.trim_end();
            if end.ends_with(';') {
                required.insert(pending.take().expect("pending"));
            } else if end.ends_with('{') {
                defaulted.insert(pending.take().expect("pending"));
            }
        }
    }
    assert!(pending.is_none(), "last signature has no end");
    (required, defaulted)
}

/// `compile_fail,E0046` の例ごとの、局所の実装が持つ操作名の集合。
fn compile_fail_impls() -> Vec<BTreeSet<String>> {
    let mut blocks = Vec::new();
    let mut current: Option<BTreeSet<String>> = None;
    for line in SOURCE.lines() {
        let Some(doc) = line.strip_prefix("///") else {
            continue;
        };
        match (&mut current, doc.trim()) {
            (None, "```compile_fail,E0046") => current = Some(BTreeSet::new()),
            (Some(_), "```") => blocks.push(current.take().expect("open block")),
            (Some(set), _) if doc.starts_with("     fn ") => {
                set.insert(fn_name(doc).expect("fn name").to_string());
            }
            _ => {}
        }
    }
    blocks
}

#[test]
fn each_e0046_example_lacks_exactly_one_operation() {
    let (all, defaulted) = trait_ops();
    let blocks = compile_fail_impls();
    assert_eq!(all.len(), 33, "required trait operations");
    assert_eq!(
        defaulted,
        BTreeSet::from([
            "create_render_pipeline_with_depth_and_requirements".to_string(),
            "create_render_pipeline_with_requirements".to_string(),
        ]),
        "trait operations with a default body"
    );
    assert_eq!(blocks.len(), 22, "E0046 examples with a local impl");

    let mut missing_all = BTreeSet::new();
    for block in &blocks {
        let missing: Vec<&String> = all.difference(block).collect();
        assert_eq!(missing.len(), 1, "exactly one missing: {missing:?}");
        assert!(block.is_subset(&all), "no unknown operation in the impl");
        assert!(missing_all.insert(missing[0].clone()), "distinct targets");
    }
    for name in [
        "draw_mesh_tasks",
        "draw_mesh_tasks_indirect",
        "multi_draw_mesh_tasks_indirect",
        "multi_draw_mesh_tasks_indirect_count",
        "insert_debug_marker",
        "push_debug_group",
        "pop_debug_group",
        "write_timestamp",
        "begin_pipeline_statistics_query",
        "set_bind_group",
        "render_pipeline_binding_layout",
        "draw_range",
        "draw_indexed",
        "create_render_pipeline_with_descriptor",
    ] {
        assert!(missing_all.contains(name), "{name} has an E0046 example");
    }
}
