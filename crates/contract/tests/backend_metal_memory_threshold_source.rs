//! Metal のメモリの予算の閾値の照らしが、資源を作る Metal の呼び出しより前にあることを、ソースの字句で照らす
//! （TASK-1397 のポインタ）。device は開かないので、どの OS でも流れる。

const SOURCE: &str = include_str!("../src/backend_metal.rs");
const TRANSIENT: &str = include_str!("../src/backend_metal/imp/transient_heap.rs");

/// `start` から後ろで、`check` が `create` より前にあることを確かめる。
fn checked_before(source: &str, start: &str, check: &str, create: &str) {
    let (_, body) = source.split_once(start).expect(start);
    let check_at = body.find(check).expect(check);
    let create_at = body.find(create).expect(create);
    assert!(check_at < create_at, "{start}: {check_at} >= {create_at}");
}

#[test]
fn every_resource_creation_is_checked_before_metal_is_called() {
    for (source, start, check, create) in [
        (
            SOURCE,
            "fn allocate(\n            &self,\n            byte_len: u64,\n            usage: BufferUsage,\n        ) -> Result<BufferHandle, ContractError> {\n            self.check_not_lost()?;\n            // 駆動",
            "self.check_creation_threshold(byte_len)?;",
            "self.issue_buffer(",
        ),
        (
            SOURCE,
            "fn allocate_placed(",
            "self.check_creation_threshold(desc.byte_len())?;",
            "self.issue_buffer(",
        ),
        (
            TRANSIENT,
            "fn allocate_transient_buffer(",
            "self.check_creation_threshold(byte_len)?;",
            "new_region(&self.device)",
        ),
        (
            SOURCE,
            "fn create_texture(\n            &self,\n            desc: &TextureDescriptor<'_>,\n        ) -> Result<TextureHandle, ContractError> {\n            self.check_not_lost()?;",
            "self.check_creation_threshold(plan.requested_bytes)?;",
            "self.new_texture(",
        ),
        (
            SOURCE,
            "fn new_target(",
            "self.check_creation_threshold(target.requested_bytes())?;",
            "self.new_target_texture(",
        ),
        (
            SOURCE,
            "fn new_counter_sample_buffer(",
            "self.check_creation_threshold(",
            "newCounterSampleBufferWithDescriptor_error(",
        ),
    ] {
        checked_before(source, start, check, create);
    }
    // 照らしを呼ぶのは、上の 6 か所だけ。
    let calls = "self.check_creation_threshold(";
    assert_eq!(SOURCE.matches(calls).count(), 5);
    assert_eq!(TRANSIENT.matches(calls).count(), 1);
}

#[test]
fn a_thresholded_request_checks_the_budget_and_skips_the_shared_table() {
    let (_, body) = SOURCE
        .split_once("fn request_build(")
        .expect("request_build");
    let steps = [
        "let use_table = use_table && thresholds == MemoryBudgetThresholds::default();",
        "if shared && use_table {",
        "super::check_thresholds_readable(thresholds, device.recommendedMaxWorkingSetSize())?;",
        "new_queue(&device, shader_log.as_ref())",
        "created.thresholds = thresholds;",
    ];
    let positions: Vec<usize> = steps
        .iter()
        .map(|step| body.find(step).expect(step))
        .collect();
    assert!(positions.is_sorted(), "{positions:?}");
}
