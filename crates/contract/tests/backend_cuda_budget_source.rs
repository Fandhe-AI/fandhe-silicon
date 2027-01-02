//! CUDA の置き場つきの確保が、予算の照らしを回収と確保より前に置くことを、ソースの字句で照らす（TASK-1816 のポインタ）。
//! device は開かないので、どの OS でも流れる。

const SOURCE: &str = include_str!("../src/backend_cuda.rs");

#[test]
fn the_budget_is_checked_after_the_limit_and_before_the_reclaim() {
    let body = SOURCE
        .split_once("fn allocate_device_memory(")
        .and_then(|(_, rest)| rest.split_once("fn check_allocation_budget("))
        .map(|(body, _)| body)
        .expect("allocate_device_memory");
    let steps = [
        "hold_buffer(",
        "if within_budget {",
        "self.check_allocation_budget(",
        "self.release_finished();",
        "self.new_block(",
    ];
    let positions: Vec<usize> = steps
        .iter()
        .map(|step| body.find(step).unwrap_or_else(|| panic!("missing {step}")))
        .collect();
    assert!(positions.is_sorted(), "{positions:?}");
}

#[test]
fn a_placed_allocation_passes_the_budget_flag_on() {
    let body = SOURCE
        .split_once("fn allocate_placed(&self, desc: &AllocationDescriptor)")
        .and_then(|(_, rest)| rest.split_once("fn is_write_combined("))
        .map(|(body, _)| body)
        .expect("allocate_placed");
    assert!(body.contains("desc.within_budget()"));
}

#[test]
fn an_unpooled_allocation_checks_the_budget_before_the_reclaim() {
    let body = SOURCE
        .split_once("fn allocate_unpooled_memory(")
        .and_then(|(_, rest)| rest.split_once("fn new_unpooled_block("))
        .map(|(body, _)| body)
        .expect("allocate_unpooled_memory");
    let steps = [
        ".blocks.reserve(",
        "if within_budget {",
        "self.check_allocation_budget(",
        "self.release_finished();",
        "self.new_unpooled_block(",
    ];
    let positions: Vec<usize> = steps
        .iter()
        .map(|step| body.find(step).unwrap_or_else(|| panic!("missing {step}")))
        .collect();
    assert!(positions.is_sorted(), "{positions:?}");
}
