//! JSON の文字列のエスケープの公開テスト。`push_string` と `escape_string_with` が
//! 固定の期待のバイト列と一致することを確かめる（TASK-27 のポインタ）。

use measure_perf::json::{escape_string_with, push_string};
use std::convert::Infallible;

/// (入力, 期待の出力)。引用符・逆斜線・短い形・ほかの制御文字・DEL・非 ASCII の BMP・BMP の外・空文字列。
const CASES: &[(&str, &str)] = &[
    ("", "\"\""),
    ("cpu-instant", "\"cpu-instant\""),
    ("a\"b", "\"a\\\"b\""),
    ("a\\b", "\"a\\\\b\""),
    ("\n\r\t", "\"\\n\\r\\t\""),
    ("\u{0}\u{1}\u{1f}", "\"\\u0000\\u0001\\u001f\""),
    ("\u{7f}", "\"\\u007f\""),
    ("\u{e9}\u{20ac}", "\"\\u00e9\\u20ac\""),
    ("\u{1f600}", "\"\\ud83d\\ude00\""),
];

#[test]
fn push_string_matches_the_expected_bytes() {
    for (input, want) in CASES {
        let mut got = String::new();
        push_string(&mut got, input);
        assert_eq!(got, *want, "input {input:?}");
    }
}

#[test]
fn escape_string_with_matches_the_expected_bytes_without_a_string() {
    for (input, want) in CASES {
        let mut got = Vec::new();
        escape_string_with(input, |piece| {
            got.extend_from_slice(piece.as_bytes());
            Ok::<(), Infallible>(())
        })
        .unwrap();
        assert_eq!(got, want.as_bytes(), "input {input:?}");
    }
}

#[test]
fn escape_string_with_stops_at_the_first_sink_failure() {
    let mut calls = 0;
    let got = escape_string_with("abc", |_| {
        calls += 1;
        if calls == 2 { Err("sink") } else { Ok(()) }
    });
    assert_eq!(got, Err("sink"));
    assert_eq!(calls, 2);
}
