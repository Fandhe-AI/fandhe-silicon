//! Vulkan の背後実装の、描画パイプラインの生成の門とロストの反映（TASK-871）と、描画の記録の門（TASK-873）と、投入の門（TASK-874）と、描画先からの写しの門と順（TASK-603）を守る。
//!
//! 対象はソースの文字列なので feature・target ではゲートしない（どの組でも同じ結果になる）。

/// 描画パイプラインの作成のソース。
const RENDER: &str = include_str!("../src/backend_vulkan/render_pipeline.rs");

/// 前後の空白を除いた行の列。
fn trimmed_lines(source: &str) -> Vec<&str> {
    source.lines().map(str::trim).collect()
}

/// `block` と同じ行が続けて並ぶ所が 1 か所だけであることを確かめて、先頭の行の位置を返す。
fn single_block(block: &[&str]) -> usize {
    let lines = trimmed_lines(RENDER);
    let positions: Vec<usize> = lines
        .windows(block.len())
        .enumerate()
        .filter(|(_, window)| *window == block)
        .map(|(index, _)| index)
        .collect();
    assert_eq!(positions.len(), 1, "expected exactly one block: {block:?}");
    positions[0]
}

/// 行頭の `head` の行から、次の行頭の `}` の行まで。`head` の行は 1 つだけであることも確かめる。
fn body_of(head: &str) -> String {
    let lines: Vec<&str> = RENDER.lines().collect();
    let starts: Vec<usize> = (0..lines.len())
        .filter(|&index| lines[index].starts_with(head))
        .collect();
    assert_eq!(starts.len(), 1, "expected exactly one line: {head}");
    let length = lines[starts[0]..]
        .iter()
        .position(|line| *line == "}")
        .expect("the block has no closing line");
    lines[starts[0]..=starts[0] + length].join("\n")
}

/// 単体試験のほかのビルドで、下位の作成へ進む前に門が拒むことを、ソースの行で守る。
#[test]
fn render_pipeline_gate_stays_closed_outside_unit_tests() {
    let call = [
        "let Some(admitted) = gate_admits(PIPELINE_CREATION_ENABLED, &plan) else {",
        "return Err(super::unsupported(op));",
        "};",
    ];
    let branch = single_block(&call);
    assert_eq!(
        body_of("fn gate_admits("),
        r"fn gate_admits(
    enabled: bool,
    plan: &RenderPipelinePlan<'_>,
) -> Option<&'static AdmittedRenderPipeline> {
    if !enabled {
        return None;
    }
    admitted_render_pipeline(plan).filter(|row| {
        row.facts
            .storage_slots
            .iter()
            .all(|slot| plan.bindings.contains(slot))
    })
}",
        "the gate must reject a closed build and a missing slot"
    );
    assert_eq!(
        body_of("fn admitted_render_pipeline("),
        r"fn admitted_render_pipeline(
    plan: &RenderPipelinePlan<'_>,
) -> Option<&'static AdmittedRenderPipeline> {
    ADMITTED_RENDER_PIPELINES.iter().find(|row| {
        row.vertex_words == plan.vertex_words
            && row.vertex_entry_point == plan.vertex_entry_point.as_c_str()
            && row.fragment_words == plan.fragment_words
            && row.fragment_entry_point == plan.fragment_entry_point.as_c_str()
    })
}",
        "both stages must match one row exactly"
    );
    assert_eq!(
        RENDER.matches("cfg!(test)").count(),
        0,
        "the gate value must come from compute.rs"
    );
    let creation = single_block(&[
        "create_and_register(&calls, &mut table, op, &plan, facts, origin, generation);",
    ]);
    assert!(
        branch + call.len() <= creation,
        "the gate must precede the creation"
    );
    assert_eq!(
        RENDER.matches("VulkanPipelineCalls {").count(),
        1,
        "the native calls must be reached from one place only"
    );
}

/// 作成で観測したロストを、表の錠を持つブロックの中で印を立て、ブロックを閉じた後でロストへ移すことを守る。
#[test]
fn render_creation_loss_is_settled_after_the_table_lock() {
    let note = single_block(&["self.note_loss(vk::Result::ERROR_DEVICE_LOST);"]);
    let settle = single_block(&["self.settle_observed_loss()?;"]);
    let open = single_block(&["let result = {"]);
    let lines: Vec<&str> = RENDER.lines().collect();
    // ブロックを閉じる行は、開く行と同じ字下げの最初の `};`。
    let indent = &lines[open][..lines[open].len() - lines[open].trim_start().len()];
    let closing = format!("{indent}}};");
    let close = open
        + lines[open..]
            .iter()
            .position(|line| *line == closing)
            .expect("the lock block has no closing line");
    assert!(
        lines[open..note]
            .iter()
            .any(|line| line.trim() == ".lock()"),
        "the block must take the table lock before the loss is noted"
    );
    assert!(note < close, "the loss must be noted inside the lock block");
    assert!(
        close < settle,
        "the loss must be settled after the lock block"
    );
}

/// 描画の記録の門が、表の引きより前にあり、単体試験のほかのビルドで `Unsupported` を返すことを、ソースの行で守る。
#[test]
fn draw_recording_gate_precedes_every_lookup() {
    const ENCODER: &str = include_str!("../src/backend_vulkan/render_encoder.rs");
    let lines = trimmed_lines(ENCODER);
    let gate = [
        "if !compute::PIPELINE_CREATION_ENABLED {",
        "return Err(unsupported(op));",
        "}",
    ];
    let branches: Vec<usize> = lines
        .windows(gate.len())
        .enumerate()
        .filter(|(_, window)| *window == gate)
        .map(|(index, _)| index)
        .collect();
    assert_eq!(branches.len(), 1, "expected exactly one gate");
    // 表の引きのうち最初の、記録先の表より前。
    let lookup = lines
        .iter()
        .position(|line| line.contains(".renders"))
        .expect("the first table lookup");
    assert!(
        branches[0] + gate.len() <= lookup,
        "the gate must come first"
    );
    assert_eq!(
        ENCODER.matches("cfg!(test)").count(),
        0,
        "the gate value must come from compute.rs"
    );
}

/// 描画の投入の門が、記録先の照らしと表の引きと投入より前にあり、投入へ進む所が 1 か所だけであることを、ソースの行で守る。
#[test]
fn render_submission_gate_precedes_every_lookup() {
    const SUBMIT: &str = include_str!("../src/backend_vulkan/render_submit.rs");
    let lines = trimmed_lines(SUBMIT);
    let gate = [
        "self.check_not_lost()?;",
        "if !compute::PIPELINE_CREATION_ENABLED {",
        "return Err(unsupported(OP));",
        "}",
    ];
    let branches: Vec<usize> = lines
        .windows(gate.len())
        .enumerate()
        .filter(|(_, window)| *window == gate)
        .map(|(index, _)| index)
        .collect();
    assert_eq!(branches.len(), 1, "expected exactly one gate");
    let only = |text: &str| {
        assert_eq!(SUBMIT.matches(text).count(), 1, "expected one: {text}");
        lines
            .iter()
            .position(|line| line.contains(text))
            .expect("counted above")
    };
    for later in [
        "encoder.__backend_device_id()",
        ".recorded(encoder.__backend_id())",
        "self.issue_render(",
        "self.submit_recorded(",
    ] {
        assert!(
            branches[0] + gate.len() <= only(later),
            "the gate must come before {later}"
        );
    }
    assert_eq!(
        SUBMIT.matches("cfg!(test)").count(),
        0,
        "the gate value must come from compute.rs"
    );
}

/// 描画先からバッファへの写しの記録の門が、ロストの照らしの後、記録の照らしと記録より前にあることを、ソースの行で守る。
#[test]
fn target_copy_gate_precedes_every_lookup() {
    const COPY: &str = include_str!("../src/backend_vulkan/target_copy.rs");
    let lines = trimmed_lines(COPY);
    let gate = [
        "self.check_not_lost()?;",
        "if !TARGET_COPY_ENABLED {",
        "if target.__backend_device_id() != self.id {",
        "return Err(ContractError::DeviceMismatch);",
        "}",
        "return Err(unsupported(OP));",
        "}",
        "let record = {",
        "let buffers = self.lock();",
        "check_target_copy_record(",
    ];
    let branches = lines
        .windows(gate.len())
        .filter(|window| *window == gate)
        .count();
    assert_eq!(branches, 1, "expected exactly one gate");
    for only in [
        "const TARGET_COPY_ENABLED: bool = cfg!(test);",
        "TransferRecord::TargetCopy(record)",
        "self.record_transfer(",
    ] {
        assert_eq!(COPY.matches(only).count(), 1, "expected one: {only}");
    }
    assert_eq!(COPY.matches("cfg!(test)").count(), 1);
}

/// 0 で埋めるパスを最初の command buffer のほかの命令より前に記録し、描画先と中間のバッファの引き渡しが投入の成功の後にあることを、
/// ソースの行で守る。
#[test]
fn target_copy_fills_come_first_and_marks_come_after_the_submission() {
    const DEVICE: &str = include_str!("../src/backend_vulkan.rs");
    let lines = trimmed_lines(DEVICE);
    let position = |block: &[&str]| {
        let found: Vec<usize> = lines
            .windows(block.len())
            .enumerate()
            .filter(|(_, window)| *window == block)
            .map(|(index, _)| index)
            .collect();
        assert_eq!(found.len(), 1, "expected exactly one: {block:?}");
        found[0]
    };
    let prepared =
        position(&["let copies = self.prepare_target_copies(buffers, state, &mut jobs)?;"]);
    let filled = position(&[
        "if index == 0 {",
        "render_submit::record_zero_fills(device, command_buffer, copies.fills());",
        "}",
        "for command in &commands[index] {",
    ]);
    let issued =
        position(&["let sequence = query::issue_marking(&mut buffers.queries, &used, || {"]);
    let committed = position(&["copies.commit(buffers, sequence, state);"]);
    assert!(prepared < filled && filled < issued && issued < committed);
}

/// 中間のバッファを native の資源として手放す 3 か所（投入が通る前に落ちたとき、使った投入が終わった後、device の破棄）が残っている
/// ことを、ソースの行で守る。手放し忘れは、値にも画素にも出ない。
#[test]
fn staging_buffers_are_destroyed_on_every_path() {
    const DEVICE: &str = include_str!("../src/backend_vulkan.rs");
    const COPY: &str = include_str!("../src/backend_vulkan/target_copy.rs");
    let count = |source: &str, block: &[&str]| {
        trimmed_lines(source)
            .windows(block.len())
            .filter(|window| *window == block)
            .count()
    };
    let failed = [
        "for (_, raw) in self.items.drain(..) {",
        "destroy_raw_buffer(device, raw.buffer, Some(raw.memory));",
    ];
    assert_eq!(count(COPY, &failed), 1, "a failed submission");
    let finished = [
        ".staging",
        ".take_finished(|sequence| state.submissions.is_unfinished(sequence));",
        "for raw in finished {",
        "destroy_raw_buffer(device, raw.buffer, Some(raw.memory));",
    ];
    assert_eq!(count(DEVICE, &finished), 1, "a finished submission");
    let dropped = ["referenced.extend(buffers.staging.drain());"];
    assert_eq!(count(DEVICE, &dropped), 1, "the drop of the device");
}
