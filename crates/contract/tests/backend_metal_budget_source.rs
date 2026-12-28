//! Metal の置き場つきの確保が、予算の照らしを回収と確保より前に置くことを、ソースの字句で照らす（TASK-1827 のポインタ）。
//! device は開かないので、どの OS でも流れる。

const SOURCE: &str = include_str!("../src/backend_metal.rs");

#[test]
fn the_budget_is_checked_after_the_limit_and_before_the_reclaim() {
    let body = SOURCE
        .split_once("fn allocate_placed(")
        .and_then(|(_, rest)| rest.split_once("self.issue_buffer("))
        .map(|(body, _)| body)
        .expect("allocate_placed");
    let steps = [
        "validate_allocation_request(",
        "self.check_allocation_limit(",
        "if desc.within_budget() {",
        "self.check_allocation_budget(",
        "self.release_finished();",
    ];
    let positions: Vec<usize> = steps
        .iter()
        .map(|step| body.find(step).unwrap_or_else(|| panic!("missing {step}")))
        .collect();
    assert!(positions.is_sorted(), "{positions:?}");
}
