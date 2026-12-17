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

/// `__backend_scoped` を呼ぶか、`map` へ渡している所の数。名前を書いただけの所は数えない。
fn wrap_calls(source: &str) -> usize {
    source.matches("__backend_scoped(").count()
        + source
            .matches(".map(fandhe_silicon_core::scoped_device::__backend_scoped)")
            .count()
}

// DEV-174
#[test]
fn each_provider_wraps_the_device_it_returns() {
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
        assert_eq!(wrap_calls(body), 1, "{label}: {item:?} {function}");
    }
    // `request_device` の戻りが、そのまま `CudaDeviceProvider` の戻りになる。
    let cuda = strip_comments_and_literals(CUDA);
    let provider = body_of(&cuda, "impl DeviceProvider for CudaDeviceProvider ");
    assert!(
        body_of(provider, "fn request(")
            .trim_end_matches('}')
            .trim_end()
            .ends_with("request_device(req)"),
        "cuda: the provider does not return request_device"
    );
    // 上の関数の外に包む所が無い。
    for (label, source, expected) in [
        ("metal", METAL, 1),
        ("vulkan", VULKAN, 1),
        ("cuda", CUDA, 2),
    ] {
        let stripped = strip_comments_and_literals(source);
        assert_eq!(wrap_calls(&stripped), expected, "{label}");
        assert_eq!(
            stripped.matches("__backend_scoped").count(),
            expected,
            "{label}: named without a call"
        );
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
    // 上の 3 つのほかに、引数の device を直接 Metal の具体型へ照らす所が無い。
    assert_eq!(
        stripped.matches("as_custom::<MetalDevice>(device)").count(),
        3
    );
}
