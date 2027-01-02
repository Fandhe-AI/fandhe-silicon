//! device の作成で `MTLDevice` へ必ず送る selector の一覧（`REQUIRED_DEVICE_SELECTORS`）が、呼び出しと食い違わないことを
//! ソースの字句で照らし、実物の device が全部に応えることを device の試験で確かめる（TASK-609 のポインタ）。
//!
//! 字句の照らしは、下の `BODIES` の関数の本体の `device.<名前>(` だけを見る。名前から selector を作る規則は objc2-metal の
//! 名付け（`_` が `:`、引数があれば末尾に `:`）で、呼ぶ相手を別の名前にした呼び出しと、`BODIES` の外の関数は見ない。

#![cfg(feature = "backend-metal")]

use std::collections::BTreeSet;

const METAL: &str = include_str!("../src/backend_metal.rs");
const SHADER_LOG: &str = include_str!("../src/backend_metal/imp/shader_log.rs");

/// 作成の道で `device` を受ける関数の、見出しの行の先頭。
const BODIES: [(&str, &str); 5] = [
    (METAL, "    fn request_build("),
    (
        METAL,
        "        /// device を組み立てる。`request_with` と試験が共有する。\n        fn new(",
    ),
    (METAL, "    fn capture_with_no_above("),
    (METAL, "    fn compile_probe_row("),
    (SHADER_LOG, "pub(super) fn new_queue("),
];

/// 一覧に入れない呼び出し。理由は `REQUIRED_DEVICE_SELECTORS` の説明。
const NOT_REQUIRED: [&str; 3] = [
    // 口の有無を問う呼び出しそのもの。
    "respondsToSelector:",
    // シェーダーのログを受ける指定のときだけ。
    "newCommandQueueWithDescriptor:",
    // probe の library のコンパイルが通ったときだけ。
    "newComputePipelineStateWithFunction:error:",
];

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// `head` で始まる関数を、見出しと同じ字下げの `}` の行まで切り出し、注記の行を除いて空白を詰める。語と語の間の
/// 空白だけは 1 つ残す（`return device` がつながらないように）。
fn body(source: &str, head: &str) -> String {
    assert_eq!(source.matches(head).count(), 1, "{head}");
    let from = &source[source.find(head).expect("head")..];
    let signature = head.lines().last().expect("line");
    let indent = &signature[..signature.len() - signature.trim_start().len()];
    let close = format!("\n{indent}}}\n");
    let end = from.find(&close).expect("closing brace");
    let mut joined = String::new();
    let tokens = from[..end]
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .flat_map(str::split_whitespace);
    for token in tokens {
        if joined.ends_with(word) && token.starts_with(word) {
            joined.push(' ');
        }
        joined.push_str(token);
    }
    joined
}

/// `device.<名前>(` の呼び出しの位置と selector。
fn sends(body: &str) -> Vec<(usize, String)> {
    body.match_indices("device.")
        .filter(|(at, _)| !body[..*at].ends_with(word))
        .filter_map(|(at, found)| {
            let rest = &body[at + found.len()..];
            let name: String = rest.chars().take_while(|c| word(*c)).collect();
            let after = rest[name.len()..].strip_prefix('(')?;
            let mut selector = name.replace('_', ":");
            if !after.starts_with(')') {
                selector.push(':');
            }
            Some((at, selector))
        })
        .collect()
}

/// ソースの `REQUIRED_DEVICE_SELECTORS` の中身。
fn listed() -> BTreeSet<String> {
    let head = "const REQUIRED_DEVICE_SELECTORS: [&CStr; 10] = [\n";
    let from = &METAL[METAL.find(head).expect("the list") + head.len()..];
    from[..from.find("];").expect("end of the list")]
        .lines()
        .map(|line| {
            line.trim()
                .strip_prefix("c\"")
                .and_then(|rest| rest.strip_suffix("\","))
                .expect("one literal per line")
                .to_owned()
        })
        .collect()
}

#[test]
fn the_list_matches_the_messages_of_the_creation_path() {
    let sent: BTreeSet<String> = BODIES
        .iter()
        .flat_map(|(source, head)| sends(&body(source, head)))
        .map(|(_, selector)| selector)
        .filter(|selector| !NOT_REQUIRED.contains(&selector.as_str()))
        .collect();
    assert_eq!(sent, listed());
}

#[test]
fn the_check_comes_before_any_message_to_the_device() {
    let build = body(METAL, BODIES[0].1);
    let gate = "super::check_required_selectors(|selector|{\
                device.respondsToSelector(Sel::register(selector))})?;";
    assert_eq!(build.matches(gate).count(), 1);
    let checked = build.find(gate).expect("gate") + gate.len();
    let before = build.find(gate).expect("gate");
    // 照らしより前には、device への呼び出しも、device を渡す呼び出しも無い。
    assert!(sends(&build[..before]).is_empty());
    assert!(!build[..before].contains("&device"));
    assert!(sends(&build[checked..]).len() >= 4);
}

// 実物が一覧の全部に応えるかは、要求が通ることで確かめる。無ければ、断りの文に selector の名前が出る。
#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires a Metal device"]
fn the_default_device_responds_to_every_required_selector() {
    use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{DeviceOwnership, DeviceProvider, DeviceRequest, Profile};

    MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("request");
}
