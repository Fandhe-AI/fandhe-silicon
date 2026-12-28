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

/// Metal の背後実装が、対応付けと貸し出しの数えを照らす所（TASK-323 のポインタ）。
///
/// ホストの読み書きの入口、投入の 2 つの道、手放し、回収、`Drop` のどれか 1 つでも外れると、
/// 貸したメモリを別の道が読み書きするか解放する。
#[test]
fn metal_checks_the_mapping_on_every_path_that_touches_a_buffer() {
    let src = BACKENDS[1].1;
    for (head, part) in [
        (
            "fn with_host_buffer<R>(",
            "self.maps.check_not_mapped(entry.slot)?;",
        ),
        (
            "fn commit_records_inner(",
            "self.maps.check_not_mapped(entry.slot)?;",
        ),
        (
            "fn commit_render_inner(",
            "self.maps.check_not_mapped(entry.slot)?;",
        ),
        (
            "fn check_recording_unmapped<",
            "self.check_unmapped_in(&self.lock_buffers(), handles)",
        ),
        (
            "fn check_unmapped_in<",
            "self.maps.check_not_mapped(entry.slot)?;",
        ),
        ("fn release_buffer(", "self.maps.discard(entry.slot)"),
        ("fn release_buffer(", "ifin_use||lent{"),
        ("fn release_finished(", "self.maps.is_lent(entry.slot)"),
        (
            "fn keep_lent_memory(",
            "std::mem::forget(entry.buffer.clone());",
        ),
    ] {
        assert!(
            squeeze(body(src, head)).contains(&squeeze(part)),
            "{head} {part}"
        );
    }
    assert!(squeeze(src).contains("self.finish_reads();self.keep_lent_memory();"));
    // 記録の 5 つの入口（コピー、クリア、描画先からの写し、問合せの解決、描画）。
    assert_eq!(
        squeeze(src)
            .matches("self.check_recording_unmapped(")
            .count(),
        5
    );
    // compute の dispatch は、引数を照らす錠の中で全部の束縛とグループの数のバッファを照らし、記録を積む前に返す。
    let dispatch = squeeze(body(src, "fn record_dispatch("));
    let checked = squeeze(
        "self.check_unmapped_in(&buffers, bindings.iter().map(|binding| binding.buffer).chain(size.buffer()),)",
    );
    let at = |part: &str| dispatch.find(part).unwrap_or_else(|| panic!("no {part}"));
    assert_eq!(dispatch.matches("self.lock_buffers()").count(), 1);
    assert!(at("letunmapped={") < at(&checked));
    assert!(at(&checked) < at("PENDING_READ"));
    assert!(at("PENDING_READ") < at("unmapped?;"));
    assert!(at("unmapped?;") < at("self.open.record("));
}
