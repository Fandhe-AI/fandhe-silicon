//! 本物の口が、破棄の失敗の置き場を渡すことをソースの字句で固定する（TASK-2600 のポインタ）。
//!
//! 受けたメッセージの置き場と型が同じで、取り違えても試験の模擬の道は通らない。本物の EGL を開く試験は既定で流れず、
//! WGL の `system` は Windows の target にだけあるので、字句で照らす。

/// 空白と、引数の並びの終わりのカンマを除いたソース。改行の入れ方の違いに依らずに照らす。
fn without_spaces(source: &str) -> String {
    let packed: String = source.chars().filter(|c| !c.is_whitespace()).collect();
    packed.replace(",)", ")")
}

fn count(source: &str, needle: &str) -> usize {
    without_spaces(source)
        .matches(&without_spaces(needle))
        .count()
}

#[test]
fn the_egl_part_hands_the_failure_store_to_the_display_and_the_part() {
    let source = include_str!("../src/backend_gl/egl.rs");
    let call = "part_with_logs(logs, |failures| open(None, flags, failures), flags, &FAILURES, &descriptor.gl)";
    assert_eq!(count(source, call), 1);
    let call = "Ok(prepare(functions, &USES, route, display, rules, failures)?)";
    assert_eq!(count(source, call), 1);
}

#[test]
fn the_wgl_part_and_its_context_use_the_failure_store() {
    let source = include_str!("../src/backend_gl/wgl/system.rs");
    let body = "fn failures(&self) -> &'static MessageStore { &super::FAILURES }";
    assert_eq!(count(source, body), 1);
    let call = "super::part_of(context, descriptor.flags, &super::FAILURES, &descriptor.gl)";
    assert_eq!(count(source, call), 1);
}
