//! 番号を持たずに終わった投入の仕事を、別の stream の転送が追い越さないことを、ソースの字句で照らす（TASK-2070 のポインタ）。
//! device は開かないので、どの OS でも流れる。

const SOURCE: &str = include_str!("../src/backend_cuda.rs");

fn between(from: &str, to: &str) -> &'static str {
    SOURCE
        .split_once(from)
        .and_then(|(_, rest)| rest.split_once(to))
        .map(|(body, _)| body)
        .unwrap_or_else(|| panic!("missing {from}"))
}

/// `steps` が `body` に 1 回ずつ、この順で出る。
fn assert_in_order(body: &str, steps: &[&str]) {
    let positions: Vec<usize> = steps
        .iter()
        .map(|step| {
            assert_eq!(body.matches(step).count(), 1, "{step}");
            body.find(step).expect("counted above")
        })
        .collect();
    assert!(positions.is_sorted(), "{steps:?} at {positions:?}");
}

#[test]
fn a_submission_is_watched_from_before_its_first_command_until_its_uses_are_recorded() {
    let body = between("\n    fn issue_event(", "\n    }\n");
    assert_in_order(
        body,
        &[
            "let work = UnnumberedWork::watch(&self.unnumbered_work);",
            "subs.issue(",
            "self.attach_gate()?;\n            }\n            bracket_launch(",
            "self.launch_transfers(",
            "record_uses(",
            "subs.host_writes_due.insert(sequence);",
            "work.numbered();",
        ],
    );
    // カーネルを積む道は、見張りのあるこの 1 つだけ。
    assert_eq!(SOURCE.matches("self.launch_transfers(").count(), 1);
    assert_eq!(SOURCE.matches("self.launch_kernel(").count(), 1);
    assert_eq!(SOURCE.matches("UnnumberedWork::watch(").count(), 1);
}

#[test]
fn a_read_back_follows_the_device_stream_before_it_queues_anything() {
    let body = between("\n    fn enqueue_transfer(", "\n    fn collect_transfer(");
    assert_in_order(
        body,
        &[
            "self.readback_stream()?;",
            "follow_unnumbered(&self.unnumbered_work, || {",
            "stream.join(&self.stream)",
            "alloc_pinned_with_flags::<u8>(",
            "settled.set(false);",
            "stream.memcpy_dtoh(view,",
        ],
    );
}

#[test]
fn the_mark_is_never_taken_down() {
    // 欄の宣言・初期値・見張り・読む所の 4 つだけ。
    assert_eq!(SOURCE.matches("unnumbered_work: ").count(), 2);
    assert_eq!(SOURCE.matches("self.unnumbered_work").count(), 2);
}
