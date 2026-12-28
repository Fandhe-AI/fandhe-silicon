//! 3 つの背後実装の、バッファの対応付けの 4 つの操作の返しをソースで確かめる試験（TASK-2959 のポインタのみ）。
//!
//! どの操作も `map_unsupported` に自分の名前を渡すだけで、`map_unsupported` はロストの照らしの後に `Unsupported` を返す。
//! device を開かないので、GPU の無い端末でも流れる。

/// 背後実装の型の名前・ソース・`BackendKind` の値の名前。
const BACKENDS: [(&str, &str, &str); 3] = [
    ("CudaDevice", include_str!("../src/backend_cuda.rs"), "Cuda"),
    (
        "MetalDevice",
        include_str!("../src/backend_metal.rs"),
        "Metal",
    ),
    (
        "VulkanDevice",
        include_str!("../src/backend_vulkan.rs"),
        "Vulkan",
    ),
];

/// 空白と改行を除いた文字列。
fn squeeze(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// `src` の中で `head` から始まる、最初の波かっこの対の中身を返す。
fn body<'a>(src: &'a str, head: &str) -> &'a str {
    let start = src.find(head).unwrap_or_else(|| panic!("no {head}"));
    let open = start + src[start..].find('{').expect("open brace");
    let mut depth = 0;
    for (i, c) in src[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return &src[open + 1..open + i];
        }
    }
    panic!("no closing brace for {head}");
}

#[test]
fn every_backend_rejects_the_mapping_operations_by_name() {
    for (ty, src, _) in BACKENDS {
        let ops = body(src, &format!("impl MemoryOps for {ty} "));
        let call = |op: &str| format!("self.map_unsupported(\"{op}\")");
        assert_eq!(
            squeeze(body(ops, "fn map_async(")),
            format!("callback({});", call("map_async")),
            "{ty}"
        );
        for (head, op) in [
            ("fn unmap(", "unmap"),
            ("fn mapped_range<", "mapped_range"),
            ("fn mapped_range_mut<", "mapped_range_mut"),
        ] {
            assert_eq!(squeeze(body(ops, head)), call(op), "{ty}");
        }
    }
}

#[test]
fn every_backend_checks_its_loss_before_it_rejects() {
    for (ty, src, kind) in BACKENDS {
        assert_eq!(
            squeeze(body(src, "fn map_unsupported<T>(")),
            format!(
                "self.check_not_lost()?;Err(ContractError::Unsupported{{op,backend:BackendKind::{kind},}})"
            ),
            "{ty}"
        );
    }
}
