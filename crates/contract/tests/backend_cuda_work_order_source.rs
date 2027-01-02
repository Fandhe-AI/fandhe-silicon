//! 番号を持たずに終わった投入の仕事を、別の stream の転送が追い越さないこと（TASK-2070 のポインタ）と、差し替えた後の古い中身を
//! 使い終えるまで外さないこと（TASK-1774 のポインタ）を、ソースの字句で照らす。
//! device は開かないので、どの OS でも流れる。

#[allow(dead_code)]
mod common;

use common::strip_comments_and_literals;

const SOURCE: &str = include_str!("../src/backend_cuda.rs");
const REPLACE: &str = include_str!("../src/backend_cuda/pipeline_replace.rs");
const CONTEXT: &str = include_str!("../src/backend_cuda/context.rs");
const EVENT: &str = include_str!("../src/backend_cuda/event.rs");
const TABLE: &str = include_str!("../src/backend_cuda/pipeline_table.rs");

fn between(from: &str, to: &str) -> &'static str {
    between_in(SOURCE, from, to)
}

fn between_in(source: &'static str, from: &str, to: &str) -> &'static str {
    source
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
            "self.prepare_launches(",
            "let handed = self.lock_pipelines().hand_over(encoders)?;",
            "let work = UnnumberedWork::watch(&self.unnumbered_work);",
            "subs.issue(",
            "self.attach_gate()?;\n            }\n            bracket_launch(",
            "self.launch_transfers(",
            "self.lock_pipelines().issued(handed, sequence);",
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

/// 投入の口は 2 つとも、取り出した記録先を控える 1 つの関数を通る。控えるのは、取り出しが通った後・照らしの前から。
#[test]
fn every_submission_notes_the_encoders_it_claimed() {
    let body = between("\n    fn submit_claimed(", "\n    }\n");
    assert_in_order(
        body,
        &[
            "self.open.claim(&ids)?;",
            "let _claimed = ClaimedEncoders::new(&self.open.closed, &ids);",
            "self.plan(&buffers.map, &records)?;",
            "self.issue_event(subs, generation, buffers, &jobs, &ids)",
        ],
    );
    assert_eq!(SOURCE.matches("self.open.claim(").count(), 1);
    assert_eq!(SOURCE.matches("self.issue_event(").count(), 1);
    assert_eq!(SOURCE.matches("self.submit_claimed(").count(), 2);
    // カーネルを積む道は、付け替えを通る `issue_event` から呼ぶ 1 本だけ。
    for call in [
        "self.prepare_launches(",
        "self.launch_transfers(",
        "self.launch_kernel(",
        "self.launch_kernel_with_attributes(",
        "library_call::cuLaunchKernel(",
        "library_call::cuLaunchKernelEx(",
    ] {
        assert_eq!(SOURCE.matches(call).count(), 1, "{call}");
    }
}

/// 記録は、照らした中身の鍵で台帳に覚えてから足す。中身を引く読みは 1 回で、起動と属性の照らしは鍵で引く。
#[test]
fn a_dispatch_runs_the_contents_that_were_checked() {
    let body = between("\n    fn record_dispatch(", "\n    }\n");
    assert_in_order(
        body,
        &[
            ".current(id)",
            "check_dispatch_record(\n            key,",
            "check_requirements(self, pipeline.__backend_requirements())?;",
            "check_requirements(self, &requirements)?;",
            ".entry(key)",
            ".record(encoder.__backend_id(), id, key)",
            "self.record_transfer(encoder,",
        ],
    );
    let prepare = between("\n    fn prepare_launches", "\n    }\n");
    assert_eq!(prepare.matches(".entry(dispatch.pipeline)").count(), 1);
    assert!(!prepare.contains(".current("));
}

/// 回収は、手放しを遅らせたバッファが無い時の早い戻りより先。差し替えは、ロスト・出どころ・宣言を照らし、錠を持たずに作り、
/// 投入を観測し直してから置く。
#[test]
fn replaced_contents_are_collected_under_the_locks() {
    let body = between("\n    fn release_finished(&self) {", "\n    }\n");
    assert_in_order(body, &["self.release_replaced();", "return;"]);
    let replace = between_in(REPLACE, "fn replace_pipeline_with(", "\n    }\n");
    assert_in_order(
        replace,
        &[
            "self.lost_delivery();",
            "self.check_not_lost()?;",
            "let generation = self.current_generation();",
            "self.with_pipeline_entry(op, pipeline,",
            "check_replaceable(origin)?;",
            "validate_declared_operands(declared, &layout)?;",
            "self.build_pipeline_entry(",
            "pipeline.__backend_requirements(),",
            "declared.map(|declared| (C2_OP_REPLACE_CHECKED, declared)),",
            "group_memory,",
            "self.lock_observed();",
            "self.lock_pipelines();",
            "self.is_lost() || self.current_generation() != generation",
            "pipelines.replace(",
            "self.release_artifacts(",
            "drop(unplaced);",
            "self.drive_callbacks();",
            "self.check_not_lost().and(replaced)",
        ],
    );
    let lookup = between("\n    fn with_pipeline_entry<", "\n    }\n");
    assert_in_order(
        lookup,
        &[
            "ContractError::DeviceMismatch",
            "ContractError::InvalidArgument(",
        ],
    );
    let release = between_in(REPLACE, "fn release_replaced(", "\n    }\n");
    assert_in_order(
        release,
        &["self.lock_observed();", "self.release_artifacts("],
    );
    // device の `Drop` は、終わりを確かめずに投入の表から外すので、回収を呼ばない。
    let teardown = between("\nimpl Drop for CudaDevice {", "\n}\n");
    assert!(!teardown.contains("release_artifacts") && !teardown.contains("release_replaced"));
}

/// モジュールを外すのは cudarc の drop だけで、表の中身のモジュールを動作中に落とす所は 1 つ。
#[test]
fn modules_are_unloaded_only_by_dropping_the_last_share() {
    for source in [SOURCE, REPLACE, TABLE] {
        assert!(!source.contains("cuModuleUnload(") && !source.contains("module::unload("));
    }
    let (product, _) = TABLE.split_once("\nmod tests {").expect("tests");
    assert_eq!(product.matches("drop(module)").count(), 1);
    assert_eq!(product.matches(".take_released()").count(), 1);
}

/// 前の操作の記録は context に戻し、外した時の失敗は報告の列に積む。
#[test]
fn the_unload_keeps_the_earlier_record_and_reports_its_own_failure() {
    let calls = between_in(REPLACE, "impl UnloadCalls for CudaDevice {", "\n}\n");
    for (start, body) in [
        (
            "fn take_earlier(",
            "record_to_keep(self.take_records(UNLOAD))",
        ),
        ("fn put_back(", "self.context.put_back(earlier);"),
        (
            "fn bind(",
            "self.driver_result(OP, self.context.bind_current_thread()",
        ),
        (
            "fn take_failure(",
            "self.driver_result(UNLOAD, self.context.take_given()",
        ),
        ("fn report(", "self.errors.report_queue().push(failure);"),
    ] {
        assert!(
            between_in(calls, start, "\n    }").contains(body),
            "{start}"
        );
    }
}

/// 完了の問合せは、失敗の記録を取り出さず、残った失敗で未完了の投入を失敗にしない。
#[test]
fn a_completion_query_does_not_take_the_recorded_failures() {
    let classify = between("fn classify_event<", "\n    }\n");
    assert!(classify.contains("event.query_complete()"));
    assert!(!classify.contains("after_record") && !classify.contains("check_err"));
    let timing = between("fn gpu_timing(", "\n    }\n");
    assert!(timing.contains("event_state,"));
    assert!(!timing.contains("check_err"));
}

/// device の失敗は device の記録にだけ残し、取り出しは 1 件ずつ返す。
#[test]
fn the_device_record_is_kept_apart_from_the_context_record() {
    let method = |head: &str| between_in(CONTEXT, head, "\n    }\n");
    let leave = method("pub(super) fn leave_failure<");
    assert!(leave.contains("self.own.keep(result);") && !leave.contains("cudarc"));
    assert!(method("pub(super) fn check_err(").contains("self.own.take_first("));
    assert!(method("pub(super) fn take_all(").contains("self.own.take_all("));
    // `cudarc` の記録へ書くのは、取り出した物を戻す口だけ。
    assert_eq!(CONTEXT.matches(".record_err(").count(), 1);
    assert!(method("pub(super) fn put_back_given(").contains(".record_err(given);"));
    assert_in_order(
        method("pub(super) fn after_record<"),
        &["self.check_err()?;", "call()"],
    );
    assert_in_order(
        method("pub(super) fn bind_current_thread("),
        &["self.check_err()?;", "self.set_current()"],
    );
    assert!(!method("pub(super) fn bind_for_release(").contains("check_err"));
    assert!(!method("pub(super) fn take_given(").contains("own"));
}

/// 関数の属性の読み取りは、記録を見てから呼ぶ。
#[test]
fn a_function_attribute_is_read_after_the_records() {
    let read = between("fn function_attribute(", "\n    }\n");
    assert!(read.contains("self.context.after_record(read)"));
}

/// 転送の終わりの確かめは、`cudarc` の記録だけを取り出し、device の記録を残す。
#[test]
fn a_pinned_read_leaves_the_device_record() {
    let end = between("impl TransferEnd for PinnedRead {", "fn wait_event");
    assert!(end.contains("self.context.take_given()") && !end.contains("check_err"));
}

/// event の問い合わせは記録を見ず、破棄は記録を取り出さずに失敗を device の記録に残す。解放の道の口は
/// `cudarc` の記録だけを見る。
#[test]
fn an_event_keeps_the_record_on_the_query_release_and_drop_paths() {
    let method = |head: &str| between_in(EVENT, head, "\n    }\n");
    let query = method("pub(super) fn query_complete(");
    for word in ["bind_", "check_err", "after_record"] {
        assert!(!query.contains(word), "{word}");
    }
    let drop = between_in(EVENT, "impl Drop for DeviceEvent {", "\n}\n");
    assert!(drop.contains(".leave_failure(self.context.bind_without_taking());"));
    assert!(drop.contains(".leave_failure(DriverFailure::check(\"cuEventDestroy_v2\", status));"));
    assert!(!drop.contains("check_err") && !drop.contains("bind_current_thread"));
    for head in [
        "pub(super) fn mark_for_release(",
        "pub(super) fn wait_complete_for_release(",
    ] {
        assert!(
            method(head).contains("self.context.bind_for_release()?;")
                || method(head).contains("context.bind_for_release()?;")
        );
        assert!(!method(head).contains("bind_current_thread"), "{head}");
    }
    for head in [
        "pub(super) fn unrecorded(",
        "pub(super) fn record_on(",
        "pub(super) fn wait_complete(",
    ] {
        assert!(method(head).contains("bind_current_thread()?;"), "{head}");
    }
    // `mark` は両方の記録を見る口を通り、自分では作らない。
    let mark = method("pub(super) fn mark(");
    assert!(mark.contains("Self::unrecorded(context, timed)?;"));
    assert!(!mark.contains("Self::create"));
    // 破棄が使う結び付けは、記録を取り出さない。
    let bind = between_in(CONTEXT, "pub(super) fn bind_without_taking(", "\n    }\n");
    let body = bind.split_once('{').map(|(_, body)| body.trim());
    assert_eq!(body, Some("self.set_current()"));
    let set = between_in(CONTEXT, "fn set_current(", "\n    }\n");
    for word in ["check_err", "take", "discard_all", "after_record", ".own"] {
        assert!(!set.contains(word), "{word}");
    }
    // 解放の道の口を使う所。定義の 1 件と合わせて、背後実装の全部のファイルで数える。
    let sources = backend_sources();
    let count = |word: &str| -> usize { sources.iter().map(|s| s.matches(word).count()).sum() };
    assert_eq!(count("mark_for_release"), 1 + 2);
    assert_eq!(count("wait_complete_for_release"), 1 + 1);
}

/// `backend_cuda.rs` と `backend_cuda/` の全部のファイルの、コメントと文字列を除いた本文。
fn backend_sources() -> Vec<String> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/backend_cuda");
    let mut sources = vec![strip_comments_and_literals(SOURCE)];
    for entry in std::fs::read_dir(dir).expect("backend_cuda directory") {
        let path = entry.expect("directory entry").path();
        if path.extension().is_some_and(|e| e == "rs") {
            let source = std::fs::read_to_string(path).expect("source file");
            sources.push(strip_comments_and_literals(&source));
        }
    }
    sources
}
