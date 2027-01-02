//! Vulkan の背後実装の、compute パイプラインの生成の門・ロストの反映・破棄の順を守る（TASK-790 のポインタ）。
//!
//! 対象はソースの文字列なので feature・target ではゲートしない（どの組でも同じ結果になる）。

/// compute の口のソース。
const COMPUTE: &str = include_str!("../src/backend_vulkan/compute.rs");

/// Vulkan の背後実装のソース。
const BACKEND: &str = include_str!("../src/backend_vulkan.rs");

/// 中身の差し替えのソース。
const REPLACE: &str = include_str!("../src/backend_vulkan/pipeline_replace.rs");

/// `line` と前後の空白を除いて同じ行の位置。コメントの行と、ほかの字句に埋まった行は数えない。
fn exact_line_positions(source: &str, line: &str) -> Vec<usize> {
    source
        .lines()
        .enumerate()
        .filter(|(_, l)| l.trim() == line)
        .map(|(index, _)| index)
        .collect()
}

/// 行頭の `head` の行から、次の行頭の `}` の行まで。`head` の行は 1 つだけであることも確かめる。
fn body_of(source: &str, head: &str) -> String {
    let lines: Vec<&str> = source.lines().collect();
    let starts: Vec<usize> = (0..lines.len())
        .filter(|&index| lines[index].starts_with(head))
        .collect();
    assert_eq!(starts.len(), 1, "expected exactly one line: {head}");
    let length = lines[starts[0]..]
        .iter()
        .position(|l| *l == "}")
        .expect("the block has no closing line");
    lines[starts[0]..=starts[0] + length].join("\n")
}

/// `impl` の中の関数 `head` の、次の `    }` の行までの本体。コメントの行と字下げを除く。1 つだけであることも確かめる。
fn method(source: &str, head: &str) -> String {
    let lines: Vec<&str> = source.lines().collect();
    let head = format!("    {head}(");
    let starts: Vec<usize> = (0..lines.len())
        .filter(|&index| lines[index].starts_with(&head))
        .collect();
    assert_eq!(starts.len(), 1, "expected exactly one {head}");
    lines[starts[0]..]
        .iter()
        .take_while(|line| **line != "    }")
        .map(|line| line.trim())
        .filter(|line| !line.starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `texts` が `body` に 1 回ずつ、渡した順に現れることを確かめる。
fn in_order(body: &str, texts: &[&str]) {
    let positions: Vec<usize> = texts
        .iter()
        .map(|text| {
            assert_eq!(body.matches(text).count(), 1, "expected one: {text}");
            body.find(text).expect("counted above")
        })
        .collect();
    assert!(positions.is_sorted(), "out of order: {texts:?}");
}

/// `source` の中で `line` が 1 つだけあることを確かめて、その位置を返す。
fn single_line(source: &str, line: &str) -> usize {
    let positions = exact_line_positions(source, line);
    assert_eq!(positions.len(), 1, "expected exactly one line: {line}");
    positions[0]
}

/// 前後の空白を除いて `block` と同じ行が続けて並ぶ所が 1 か所だけであることを確かめて、先頭の行の位置を返す。
fn single_block(source: &str, block: &[&str]) -> usize {
    let lines: Vec<&str> = source.lines().map(str::trim).collect();
    let positions: Vec<usize> = lines
        .windows(block.len())
        .enumerate()
        .filter(|(_, window)| *window == block)
        .map(|(index, _)| index)
        .collect();
    assert_eq!(positions.len(), 1, "expected exactly one block: {block:?}");
    positions[0]
}

/// 単体試験のほかのビルドで、下位の作成へ進む前に門が拒むことを、ソースの行で守る。
#[test]
fn pipeline_creation_gate_stays_closed_outside_unit_tests() {
    single_line(
        COMPUTE,
        "pub(super) const PIPELINE_CREATION_ENABLED: bool = cfg!(test);",
    );
    let call = [
        "let limits = KernelLimits {",
        "api_version: self",
        ".capabilities",
        ".map_or(vk::API_VERSION_1_0, |captured| captured.api_version),",
        "workgroup: self.workgroup_limits,",
        "};",
        "let Some(kernel) = gate_admits(",
        "PIPELINE_CREATION_ENABLED,",
        "plan.words,",
        "&plan.entry_point,",
        "&plan.bindings,",
        "&limits,",
        ") else {",
        "return Err(super::unsupported(OP));",
        "};",
        "Ok((plan, &kernel.facts))",
    ];
    single_block(COMPUTE, &call);
    // 照らしは `admit_pipeline` に 1 つだけあり、作成と差し替えの両方が、下位の作成より前に通る。
    let admitted = method(COMPUTE, "pub(super) fn admit_pipeline<'a>");
    assert!(admitted.contains(&call.join("\n")));
    in_order(
        &method(COMPUTE, "fn create_pipeline"),
        &[
            "self.check_not_lost()?;",
            "let (plan, facts) = self.admit_pipeline(&input, layout)?;",
            "create_and_register(&calls,",
        ],
    );
    assert_eq!(COMPUTE.matches("create_and_register(&calls,").count(), 1);
    assert_eq!(REPLACE.matches("create_objects(&calls,").count(), 1);
    assert_eq!(
        body_of(COMPUTE, "fn gate_admits("),
        r"fn gate_admits(
    enabled: bool,
    words: &[u32],
    entry_point: &CStr,
    slots: &[u32],
    limits: &KernelLimits,
) -> Option<&'static AdmittedKernel> {
    if !enabled {
        return None;
    }
    admitted_kernel(words, entry_point).filter(|kernel| {
        kernel
            .facts
            .storage_slots
            .iter()
            .all(|slot| slots.contains(slot))
            && kernel_fits(kernel, limits)
    })
}",
        "the gate must reject a closed build, a missing slot and a kernel that does not fit"
    );
    assert_eq!(
        body_of(COMPUTE, "fn kernel_fits("),
        r"fn kernel_fits(kernel: &AdmittedKernel, limits: &KernelLimits) -> bool {
    let size = kernel.facts.local_size;
    (!kernel.requires_api_1_3 || api_version_at_least_1_3(limits.api_version))
        && size
            .iter()
            .zip(limits.workgroup.size)
            .all(|(&axis, max)| axis <= max)
        && size
            .iter()
            .try_fold(1_u32, |total, &axis| total.checked_mul(axis))
            .is_some_and(|total| total <= limits.workgroup.invocations)
}",
        "the version and the local size must be inside the device limits"
    );
    assert_eq!(
        body_of(COMPUTE, "fn admitted_kernel("),
        r"fn admitted_kernel(words: &[u32], entry_point: &CStr) -> Option<&'static AdmittedKernel> {
    admitted_rows().find(|kernel| kernel.words == words && kernel.entry_point == entry_point)
}",
        "the words and the entry point must match one row exactly"
    );
    assert_eq!(
        body_of(COMPUTE, "fn admitted_rows("),
        r"fn admitted_rows() -> impl Iterator<Item = &'static AdmittedKernel> {
    let rows = ADMITTED_KERNELS.iter();
    #[cfg(test)]
    let rows = rows.chain(&super::test_kernels::TEST_KERNELS);
    rows
}",
        "only the fixed tables may be admitted"
    );
}

/// 差し替えが、閉じた門を引数より先に照らし、どの錠も持たずに作り、錠の中では利用者の callback を呼びうる照らしをしないことを守る。
/// 鍵と数の答えが同じ門に従うことも守る。
#[test]
fn a_replacement_follows_the_creation_gate_and_builds_without_a_lock() {
    let body = method(REPLACE, "pub(super) fn replace_pipeline_with");
    let gate = "if !PIPELINE_CREATION_ENABLED {\nreturn Err(super::unsupported(op));\n}";
    in_order(
        &body,
        &[
            gate,
            "let generation = self.current_generation();",
            "pipeline.__backend_device_id() != self.id",
            "let Some((_, slots, _)) = self.lock_pipelines().dispatch_info(id) else {",
            "validate_declared_operands(declared, &layout)?;",
            "check_requirements(self, pipeline.__backend_requirements())?;",
            "let (plan, facts) = self.admit_pipeline(&input, &layout)?;",
            "create_objects(&calls, &plan, facts, PipelineOrigin::Caller)",
            "let mut made = Unplaced::new(&calls, objects);\nself.check_not_lost()?;",
            "let mut state = self.lock_submit();",
            "self.reclaim_submitted(&mut state);",
            "let mut table = self.lock_pipelines();",
            "self.loss_seen.load(Ordering::Acquire)",
            "|| self.lost.is_lost()",
            "|| self.current_generation() != generation;",
            "if !lost {\nmade.place(&mut table, op, id)?;",
            "self.release_artifacts(&mut table, &state.submissions);",
            "if lost {\nself.check_not_lost()?;",
        ],
    );
    assert!(body.contains(&format!("self.check_not_lost()?;\n{gate}")));
    let locked = &body[body.find("self.lock_submit()").expect("counted above")
        ..body.find("if lost {").expect("counted above")];
    for callback in ["check_not_lost", "settle_observed_loss", "create_objects"] {
        assert_eq!(
            locked.matches(callback).count(),
            0,
            "under a lock: {callback}"
        );
    }
    single_line(
        BACKEND,
        "return pipeline_replace::replace_query(compute::PIPELINE_CREATION_ENABLED);",
    );
    assert!(
        method(COMPUTE, "fn pending_pipeline_release_count")
            .contains("PIPELINE_CREATION_ENABLED.then(|| {")
    );
}

/// 使う中身の付け替えが、失敗しうる準備の後、試験の差し込み・門・`vkQueueSubmit` より前にあり、番号を払い出した直後に結ぶことを守る。
#[test]
fn a_submission_takes_over_its_contents_before_the_queue_submit() {
    let submit = method(BACKEND, "fn submit_recorded");
    in_order(
        &submit,
        &[
            "Ok(fence) => submitted.fence = fence,",
            "return Err(fail(\"create_fence\", e));",
            "if let Err(e) = hand_over() {\nrelease_submitted(device, pool, submitted);\nreturn Err(e);\n}",
            "self.injected_result(\"queue_submit\")",
            "gate_expiry_failure(&gate, call)",
            "spawn_gate_expiry(&self.gate, value, call)",
            "device.queue_submit(",
        ],
    );
    let issue = method(BACKEND, "fn issue_recorded");
    in_order(
        &issue,
        &[
            "self.assign_dispatch_targets(",
            "handed = Some(table.hand_over(ids)?);",
            "self.submit_recorded(",
            "})?;\nif let (Some(table), Some(handed)) = (pipelines.as_deref_mut(), handed) {\ntable.issued(handed, sequence);\n}\nmark_buffers(",
            "table.mark_submitted(&taken, sequence);",
            ".confirm_queued(",
        ],
    );
    let locked = method(BACKEND, "fn issue_locked");
    in_order(
        &locked,
        &[
            "self.reclaim_submitted(&mut state);",
            "self.retire_finished(&mut buffers, &state);",
            "let groups = self.open.claim(ids)?;\n#[cfg(feature = \"hot-reload\")]\nlet _claimed = crate::pipeline_artifacts::ClaimedEncoders::new(&self.open.closed, ids);",
            "self.issue_recorded(",
        ],
    );
}

/// 記録が、上限の照らしと同じ投入済みの表の錠の中で、照らした鍵を控えてから積むことを守る。
#[test]
fn a_dispatch_records_the_contents_it_was_checked_against() {
    in_order(
        &method(BACKEND, "fn dispatch_ex"),
        &[
            ".dispatch_info(id);",
            "let Some((key, slots, facts)) = info else {",
            "dispatch::check_dispatch_record(key, &slots,",
            "record.narrowed = dispatch::check_kernel_facts(",
            "facts,\n&record,\n&buffer_args,",
            "let mut state = self.lock_submit();",
            ".unfinished_sets(key,",
            "self.open.dispatch_count(key)",
            ".record(encoder.__backend_id(), id, key)",
            "self.record_transfer(encoder, Ok(Some(TransferRecord::Dispatch(record))))",
        ],
    );
}

/// 回収が、投入済みの表の錠を握る入口からだけ呼ばれ、`Drop` からは呼ばれないことを守る。
#[test]
fn contents_are_collected_only_after_the_submissions_are_reclaimed() {
    in_order(
        &method(BACKEND, "fn retire_finished"),
        &["self.release_artifacts(&mut self.lock_pipelines(), &state.submissions);"],
    );
    for source in [BACKEND, REPLACE] {
        assert_eq!(source.matches("self.release_artifacts(").count(), 1);
    }
    // 完了したかは投入の表に尋ねる。
    in_order(
        &method(REPLACE, "pub(super) fn release_artifacts"),
        &[
            "self.open.closed.take(),",
            "|sequence| submissions.artifact_state(sequence),",
        ],
    );
    in_order(
        &method(BACKEND, "fn release_finished"),
        &[
            "let idle = idle && self.lock_pipelines().pending() == 0;",
            "if idle {",
            "let mut state = self.lock_submit();",
            "self.reclaim_submitted(&mut state);",
            "self.retire_finished(&mut buffers, &state);",
        ],
    );
    let device = body_of(BACKEND, "impl Drop for VulkanDevice {");
    for call in ["release_artifacts", "retire_finished", "release_finished"] {
        assert_eq!(device.matches(call).count(), 0, "in Drop: {call}");
    }
}

/// 製品のビルドで走らせてよい出どころの一覧が空で、投入の照らしがそれを使うことを、ソースの行の完全一致で守る。
/// 照らしの塊は単体試験のビルドでは走らないので、条件と誤りの返しまで丸ごと照らす。
#[test]
fn no_pipeline_origin_runs_in_product_builds() {
    single_line(
        COMPUTE,
        "pub(super) const PRODUCT_RUNNABLE_ORIGINS: &[PipelineOrigin] = &[];",
    );
    let check = [
        "if !compute::PIPELINE_CREATION_ENABLED {",
        "let mut used = groups",
        ".iter()",
        ".flatten()",
        ".filter_map(|record| match record {",
        "TransferRecord::Dispatch(dispatch) => Some(dispatch.pipeline),",
        "_ => None,",
        "})",
        ".peekable();",
        "if used.peek().is_some() {",
        "let pipelines = self",
        ".pipelines",
        ".lock()",
        ".unwrap_or_else(PoisonError::into_inner);",
        "compute::check_pipeline_origins(",
        "used,",
        "|key| pipelines.origin_of(key),",
        "compute::PRODUCT_RUNNABLE_ORIGINS,",
        ")?;",
        "}",
        "}",
    ];
    let branch = single_block(BACKEND, &check);
    let planning = single_line(BACKEND, "let mut jobs = plan_transfers(");
    let submission = single_block(
        BACKEND,
        &[
            "state.submissions.issue(|| {",
            "self.submit_recorded(queue, commands.len(), record, hand_over, generation, call)",
            "})",
        ],
    );
    assert!(
        branch + check.len() <= planning && planning < submission,
        "the origins must be checked before the submission is planned"
    );
    assert_eq!(
        BACKEND.matches("submit_recorded(").count(),
        2,
        "recorded commands must be submitted from one place only"
    );
}

/// 作成で観測したロストを、表の錠を持つブロックの中で印を立て、ブロックを閉じた後でロストへ移すことを守る。
#[test]
fn creation_loss_is_settled_after_the_table_lock() {
    let note = single_line(COMPUTE, "self.note_loss(vk::Result::ERROR_DEVICE_LOST);");
    let settle = single_line(COMPUTE, "self.settle_observed_loss()?;");
    let open = single_line(COMPUTE, "let result = {");
    let lines: Vec<&str> = COMPUTE.lines().collect();
    // ブロックを閉じる行は、開く行と同じ字下げの最初の `};`。
    let indent = &lines[open][..lines[open].len() - lines[open].trim_start().len()];
    let closing = format!("{indent}}};");
    let close = open
        + lines[open..]
            .iter()
            .position(|l| *l == closing)
            .expect("the lock block has no closing line");
    assert!(
        lines[open..note].iter().any(|l| l.trim() == ".lock()"),
        "the block must take the table lock before the loss is noted"
    );
    assert!(note < close, "the loss must be noted inside the lock block");
    assert!(
        close < settle,
        "the loss must be settled after the lock block"
    );
}

/// パイプラインの物を、待った後で logical device の破棄より前に破棄することを、ソースの並びで守る。
#[test]
fn pipelines_are_released_before_the_device_is_destroyed() {
    let device = body_of(BACKEND, "impl Drop for VulkanDevice {");
    let waits: Vec<usize> = device
        .match_indices("device.device_wait_idle()")
        .map(|(index, _)| index)
        .collect();
    let releases: Vec<usize> = device
        .match_indices("compute::release_on_drop(")
        .map(|(index, _)| index)
        .collect();
    assert_eq!(waits.len(), 1, "expected exactly one wait");
    assert_eq!(releases.len(), 1, "expected exactly one pipeline release");
    assert!(waits[0] < releases[0], "the wait must precede the release");
    // 表から外れた投入でも、完了を確かめていなければ待つ。門を開けられなかったときは待たない。
    let condition = device
        .find(
            "if !self.native.leak
            && (!state.submissions.pending.is_empty() || unconfirmed)
            && let Some(device) = &self.native.device",
        )
        .expect("the condition of the wait has changed");
    let read = device
        .find(".has_unconfirmed();")
        .expect("the unconfirmed submissions must be read");
    assert!(read < condition && condition < waits[0]);
    assert_eq!(
        device.matches("destroy_device(").count(),
        0,
        "the logical device must not be destroyed here"
    );
    // `VulkanDevice` の欄である `Native` は、この `Drop` の本体が終わった後に落ちる。
    let native = body_of(BACKEND, "impl Drop for Native {");
    assert_eq!(
        native.matches("device.destroy_device(None)").count(),
        1,
        "Native must destroy the logical device once"
    );
}

/// 待ちの操作が、ロストの印を確定した後の世代で、待ち自身の `DeviceLost` を返すことを、ソースの並びで守る。
#[test]
fn a_wait_reads_the_generation_again_after_the_loss_is_settled() {
    let waited = single_block(
        BACKEND,
        &[
            "let waited = self.current_generation();",
            "// ロストの照らし（`check_not_lost`・`settle_observed_loss`）。",
            "let result = self",
            ".check_not_lost()",
            ".and_then(|()| self.wait_on_token(token, timeout));",
        ],
    );
    let returned = single_block(
        BACKEND,
        &[
            "self.drive_now();",
            "with_moved_generation(result, waited, self.current_generation())",
            "}",
        ],
    );
    assert!(waited < returned);
}
