//! Vulkan の背後実装の、compute パイプラインの生成の門・ロストの反映・破棄の順を守る（TASK-790 のポインタ）。
//!
//! 対象はソースの文字列なので feature・target ではゲートしない（どの組でも同じ結果になる）。

/// compute の口のソース。
const COMPUTE: &str = include_str!("../src/backend_vulkan/compute.rs");

/// Vulkan の背後実装のソース。
const BACKEND: &str = include_str!("../src/backend_vulkan.rs");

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
        "let Some(kernel) = gate_admits(",
        "PIPELINE_CREATION_ENABLED,",
        "plan.words,",
        "&plan.entry_point,",
        "&plan.bindings,",
        ") else {",
        "return Err(super::unsupported(OP));",
        "};",
    ];
    let branch = single_block(COMPUTE, &call);
    assert_eq!(
        body_of(COMPUTE, "fn gate_admits("),
        r"fn gate_admits(
    enabled: bool,
    words: &[u32],
    entry_point: &CStr,
    slots: &[u32],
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
    })
}",
        "the gate must reject a closed build and a missing slot"
    );
    assert_eq!(
        body_of(COMPUTE, "fn admitted_kernel("),
        r"fn admitted_kernel(words: &[u32], entry_point: &CStr) -> Option<&'static AdmittedKernel> {
    ADMITTED_KERNELS
        .iter()
        .find(|kernel| kernel.words == words && kernel.entry_point == entry_point)
}",
        "the words and the entry point must match one row exactly"
    );
    let implementation = single_line(COMPUTE, "impl ComputeOps for VulkanDevice {");
    assert!(
        implementation < branch,
        "the gate must be inside the ComputeOps implementation"
    );
    let lines: Vec<&str> = COMPUTE.lines().collect();
    let creation = lines
        .iter()
        .position(|l| l.contains("create_and_register(&calls,"))
        .expect("the creation call is missing");
    assert!(
        branch + call.len() <= creation,
        "the gate must precede the creation"
    );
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
        "|id| pipelines.origin_of(id),",
        "compute::PRODUCT_RUNNABLE_ORIGINS,",
        ")?;",
        "}",
        "}",
    ];
    let branch = single_block(BACKEND, &check);
    let planning = single_line(BACKEND, "let mut jobs = plan_transfers(");
    let submission = single_line(
        BACKEND,
        ".issue(|| self.submit_recorded(queue, commands.len(), record, generation, call))",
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
