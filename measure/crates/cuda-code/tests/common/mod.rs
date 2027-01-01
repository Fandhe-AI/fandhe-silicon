//! 結合試験が共有する、作り物の `nvdisasm` の出力と作業のディレクトリ。名前と数は実物の出力ではない。
#![allow(dead_code, unused_imports)]

#[path = "../../../perf/tests/common/mod.rs"]
mod work;

pub use work::WorkDir;

/// 関数の要素を 1 つ組み立てる。バイト数は命令の個数の 16 倍にする。
pub fn function(name: &str, opcodes: &[&str], registers: Option<u64>) -> String {
    let instructions: Vec<String> = opcodes
        .iter()
        .map(|o| format!("{{\"opcode\":\"{o}\"}}"))
        .collect();
    let annotations = registers.map_or(String::new(), |n| {
        format!("\"annotations\":[{{\"type\":\"register\",\"R-regs\":{n}}}],")
    });
    format!(
        "{{\"function-name\":\"{name}\",\"length\":{},{annotations}\"sass-instructions\":[{}]}}",
        16 * opcodes.len(),
        instructions.join(",")
    )
}

/// 出力の全体を組み立てる。`version` は道具が名乗る版、`sm` は `(major, minor)`。
pub fn listing(version: &str, sm: (u32, u32), functions: &[String]) -> String {
    format!(
        "[{{\"Producer\":\"nvdisasm V{version}\",\"SchemaVersion\":{{\"major\":0,\"minor\":0,\"revision\":1}},\
        \"SM\":{{\"version\":{{\"major\":{},\"minor\":{}}}}}}},[{}]]",
        sm.0,
        sm.1,
        functions.join(",")
    )
}

/// 1 か所だけの置き換え。
pub fn replaced(text: &str, from: &str, to: &str) -> String {
    assert_eq!(text.matches(from).count(), 1, "{from}");
    text.replace(from, to)
}
