//! CUDA の managed とホストの確保の、0 埋め・解放の同期・CPU から触れないことを、ソースの字句で照らす（TASK-1816 のポインタ）。
//! device は開かないので、どの OS でも流れる。

const SOURCE: &str = include_str!("../src/backend_cuda.rs");
const CALLS: &str = include_str!("../src/backend_cuda/managed_memory.rs");
const HOST: &str = include_str!("../src/backend_cuda/host_memory.rs");
const BUFFER: &str = include_str!("../src/backend_cuda/buffer_memory.rs");

fn body_of<'a>(from: &str, to: &str) -> &'a str {
    SOURCE
        .split_once(from)
        .and_then(|(_, rest)| rest.split_once(to))
        .map(|(body, _)| body)
        .unwrap_or_else(|| panic!("missing {from}"))
}

#[test]
fn a_new_block_is_zeroed_and_waited_for_before_it_is_recorded() {
    let body = body_of("fn new_unpooled_block(", "fn release_unpooled_block(");
    let steps = [
        "managed_memory::allocate_uninit(",
        "host_memory::allocate_uninit(",
        "self.context.after_record(|| self.stream.memset_zeros(all))",
        "self.stream.synchronize()",
        ".record_new(",
    ];
    let positions: Vec<usize> = steps
        .iter()
        .map(|step| body.find(step).unwrap_or_else(|| panic!("missing {step}")))
        .collect();
    assert!(positions.is_sorted(), "{positions:?}");
}

#[test]
fn a_free_leaves_the_release_until_a_stream_mark_has_completed() {
    let body = body_of("fn release_unpooled_block(", "fn settle_retiring(");
    assert!(body.contains("DeviceEvent::mark_for_release(&self.context, &self.stream)"));
    let body = body_of("fn settle_retiring(", "fn release_unpooled_now(");
    let done = body.find("Ok(true) => finished.push(item)").expect("done");
    let drop = body
        .find("self.release_native(item.memory, true)")
        .expect("drop");
    assert!(done < drop);
    // 照らしを終える前に一覧から取り出さない。
    let judged = body.find("self.zeroing_done(&item.done)").expect("judge");
    let taken = body
        .find("std::mem::take(&mut buffers.retiring)")
        .expect("take");
    assert!(judged < taken);
    // 印を確かめていない道は、同期を確かめてから落とす。
    let now = body_of("fn release_unpooled_now(", "fn check_allocation_budget(");
    assert!(now.contains("self.release_native(memory, false)"));
    // managed とホストの確保を手放す道は、この関数を通る。
    let routed = SOURCE.matches("self.release_unpooled_block(").count();
    assert_eq!(routed, 2, "free and destroy");
    let both = "Some(memory @ (BufferMemory::Managed(_) | BufferMemory::Host(_)))";
    assert_eq!(SOURCE.matches(both).count(), 2, "free and destroy");
}

#[test]
fn the_slice_is_kept_behind_a_type_without_a_host_accessor() {
    assert!(CALLS.contains("pub(super) struct ManagedSlice(UnifiedSlice<u8>);"));
    for name in ["as_slice(", "as_mut_slice("] {
        assert!(!CALLS.contains(&format!(".{name}")), "{name}");
    }
    assert!(
        !SOURCE.contains("UnifiedSlice"),
        "the raw slice stays in its module"
    );
}

#[test]
fn a_host_block_is_kept_behind_a_type_without_a_host_accessor() {
    assert!(HOST.contains("    pinned: PinnedHostSlice<u8>,"));
    // ホストの側の参照を作らない。番地は device の番地を取るときだけ使う（後ろは試験の中）。
    for name in ["as_slice(", "as_mut_slice(", "from_raw_parts"] {
        assert!(!HOST.contains(name), "{name}");
    }
    assert_eq!(HOST.matches(".as_mut_ptr()").count(), 1);
    const GATE: &str = "#[cfg(all(test, feature = \"native-blocking-wait\"))]";
    for (reader, name) in [
        ("self.pinned.as_ptr()?.addr()", "shares_the_host_address"),
        ("self.pinned.as_ptr()?.cast_mut().cast()", "driver_flags"),
    ] {
        let (_, body) = HOST
            .split_once(&format!("{GATE}\n    pub(super) fn {name}("))
            .unwrap_or_else(|| panic!("{name} is test-only"));
        let end = body.find("\n    }\n").expect("end of the function");
        assert!(body[..end].contains(reader), "{name}");
    }
    assert_eq!(HOST.matches(".as_ptr()").count(), 2);
    assert!(
        !BUFFER.contains("PinnedHostSlice"),
        "the raw slice stays in its module"
    );
}

#[test]
fn a_dropped_host_block_waits_even_if_an_earlier_failure_is_recorded() {
    let (_, rest) = HOST
        .split_once("impl Drop for HostMemory {")
        .expect("the drop");
    let end = rest.find("\n}\n").expect("end of the drop");
    let body = &rest[..end];
    // 記録を取り出してから 1 回だけ同期し、取り出した記録、同期の失敗の順に戻す。
    let steps = [
        "let earlier = self.context.take_given();",
        "let synced = self.event.synchronize();",
        "self.context.put_back_given(earlier);",
        "self.context.leave_failure(synced);",
    ];
    let positions: Vec<usize> = steps
        .iter()
        .map(|step| body.find(step).unwrap_or_else(|| panic!("missing {step}")))
        .collect();
    assert!(positions.is_sorted(), "{positions:?}");
    assert_eq!(body.matches(".synchronize()").count(), 1);
}

#[test]
fn the_write_combined_query_returns_the_flag_given_at_the_allocation() {
    let body = body_of(
        "fn is_write_combined(&self, buffer: &BufferHandle)",
        "fn prefetch_buffer(",
    );
    assert!(body.contains("BufferMemory::Host(memory) => Ok(memory.is_write_combined())"));
    assert!(HOST.contains("::<u8>(len, allocation_flags(write_combined))"));
    // 下位の API に旗を読みに行くのは試験だけ。
    assert_eq!(HOST.matches("cuMemHostGetFlags(").count(), 1);
    assert!(!SOURCE.contains("cuMemHostGetFlags("));
}

#[test]
fn a_prefetch_waits_for_nothing_on_another_stream() {
    let body = body_of("fn prefetch_buffer(", "fn advise_buffer(");
    let sent = body.find("managed_memory::prefetch(").expect("send");
    for check in [
        "self.managed_range(",
        "resolves.check_host_access(",
        "self.readback_marked(",
        "self.concurrent_managed_access",
    ] {
        let at = body
            .find(check)
            .unwrap_or_else(|| panic!("missing {check}"));
        assert!(at < sent, "{check}");
    }
}

#[test]
fn an_advice_does_not_look_at_pending_transfers() {
    let body = body_of("fn advise_buffer(", "refuse_managed_memory_ops!(discard");
    assert!(body.contains("managed_memory::advise("));
    for check in ["check_host_access(", "readback_marked("] {
        assert!(!body.contains(check), "{check}");
    }
}
