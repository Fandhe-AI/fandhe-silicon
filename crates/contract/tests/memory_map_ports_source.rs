//! 3 つの背後実装の、バッファの対応付けの 4 つの操作の形をソースで確かめる試験（TASK-2959・TASK-323 のポインタのみ）。
//!
//! CUDA と Vulkan は、どの操作も `map_unsupported` に自分の名前を渡すだけ。Metal は対応付けを持ち、
//! 能力が無い device でだけ `map_unsupported` を通る。`map_unsupported` はロストの照らしの後に `Unsupported` を返す。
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
    for (ty, src, _) in BACKENDS
        .into_iter()
        .filter(|(ty, _, _)| *ty != "MetalDevice")
    {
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

/// Metal の 4 つの操作は、能力とロストの照らしを先に通り、`contents()` を読む前に storage を照らす。
#[test]
fn metal_checks_before_it_lends_memory() {
    let src = BACKENDS[1].1;
    let ops = body(src, "impl MemoryOps for MetalDevice ");
    for (head, part) in [
        ("fn map_async(", "self.begin_map("),
        ("fn unmap(", "self.check_mappable(\"unmap\")?;"),
        ("fn mapped_range<", "self.lend_view(\"mapped_range\","),
        (
            "fn mapped_range_mut<",
            "self.lend_view(\"mapped_range_mut\",",
        ),
    ] {
        assert!(
            squeeze(body(ops, head)).contains(&squeeze(part)),
            "{head} {part}"
        );
    }
    for head in ["fn begin_map(", "fn lend_view("] {
        assert!(
            squeeze(body(src, head)).contains("self.check_mappable("),
            "{head}"
        );
    }
    // 対応付けを始める前の拒否。取り込んだバッファ・対応付け中・確かめていない解決先・読み戻しの待ち・storage。
    let begin = squeeze(body(src, "fn begin_map("));
    for part in [
        "matches!(entry.origin, BufferOrigin::Imported) {\n return Err(ContractError::Unsupported {",
        "self.maps.check_not_mapped(entry.slot)?;",
        "buffers.resolves.check_host_access(id)?;",
        "self.lock_reads().is_waiting(id) {\n return Err(",
        "check_cpu_access(&entry.buffer)?;",
    ] {
        assert!(begin.contains(&squeeze(part)), "begin_map {part}");
    }
    // ロストの確かめ直しは利用者の関数を呼びうるので、表の錠を取った後では行わない。
    for head in ["fn begin_map(", "fn lend_view("] {
        let whole = squeeze(body(src, head));
        let (_, locked) = whole.split_once("self.lock_buffers();").expect("lock");
        for part in ["map_unsupported(", "check_not_lost(", "check_mappable("] {
            assert!(!locked.contains(part), "{head} {part}");
        }
    }
    let lend = squeeze(body(src, "fn lend_view("));
    let storage = lend.find("check_cpu_access(buffer)?;").expect("check");
    let count = lend.find("self.maps.lend(").expect("lend");
    let contents = lend.find(".contents()").expect("contents");
    assert!(storage < contents && contents < count);
}
