//! provider の戻りを包む所と、ネイティブの口が包みを外す所を、ソースの字句で守る試験（TASK-140）。
//!
//! 対象はソースの文字列なので feature・target ではゲートしない。device には触れない。

#[allow(dead_code)]
mod common;

use common::strip_comments_and_literals;

const METAL: &str = include_str!("../src/backend_metal.rs");
const VULKAN: &str = include_str!("../src/backend_vulkan.rs");
const CUDA: &str = include_str!("../src/backend_cuda.rs");

/// `source` に 1 つだけある `anchor` の後の、最初の `{` から対応する `}` までを返す。
/// `source` は `strip_comments_and_literals` を通したものに限る。
fn body_of<'a>(source: &'a str, anchor: &str) -> &'a str {
    assert_eq!(source.matches(anchor).count(), 1, "anchor: {anchor}");
    let after = &source[source.find(anchor).expect("anchor")..];
    let body = &after[after.find('{').expect("opening brace")..];
    let mut depth = 0_usize;
    for (i, c) in body.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &body[..=i];
                }
            }
            _ => {}
        }
    }
    panic!("unbalanced braces after {anchor}");
}

// DEV-174
#[test]
fn each_provider_wraps_the_device_it_returns() {
    const WRAP: &str = "__backend_scoped";
    // ソース・囲む item・device を返す関数。
    let sites = [
        (
            "metal",
            METAL,
            Some("impl DeviceProvider for MetalDeviceProvider "),
            "fn request(",
        ),
        (
            "vulkan",
            VULKAN,
            Some("impl DeviceProvider for VulkanDeviceProvider "),
            "fn request(",
        ),
        ("cuda", CUDA, None, "fn request_device("),
        (
            "cuda",
            CUDA,
            Some("macro_rules! injected_nvrtc_provider "),
            "fn request(",
        ),
    ];
    for (label, source, item, function) in sites {
        let stripped = strip_comments_and_literals(source);
        let scope = item.map_or(stripped.as_str(), |item| body_of(&stripped, item));
        let body = body_of(scope, function);
        assert_eq!(
            body.matches(WRAP).count(),
            1,
            "{label}: {item:?} {function}"
        );
    }
    // 上の関数の外に包む所が無い。
    for (label, source, expected) in [
        ("metal", METAL, 1),
        ("vulkan", VULKAN, 1),
        ("cuda", CUDA, 2),
    ] {
        let stripped = strip_comments_and_literals(source);
        assert_eq!(stripped.matches(WRAP).count(), expected, "{label}");
    }
}

// DEV-174
#[test]
fn native_entries_unwrap_before_the_type_lookup() {
    let stripped = strip_comments_and_literals(METAL);
    for function in [
        "fn native_device_objects<",
        "fn buffer_from_native(",
        "fn texture_from_native(",
    ] {
        let body = body_of(&stripped, function);
        let unwrap = body
            .find("let device = __backend_unscoped(device);")
            .unwrap_or_else(|| panic!("{function}: the wrapper is not removed"));
        let lookup = body
            .find("as_custom::<")
            .unwrap_or_else(|| panic!("{function}: no type lookup"));
        assert!(unwrap < lookup, "{function}");
    }
}
