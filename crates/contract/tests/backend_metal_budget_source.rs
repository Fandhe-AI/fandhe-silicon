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

#[test]
fn the_budget_counts_the_length_asked_from_metal() {
    let body = SOURCE
        .split_once("fn check_allocation_budget(")
        .and_then(|(_, rest)| rest.split_once("fn issue_buffer("))
        .map(|(body, _)| body)
        .expect("check_allocation_budget");
    let positions: Vec<usize> = [
        ".pool.growth(PoolKey { byte_len, class })",
        "let growth = class.native_len(growth).unwrap_or(u64::MAX);",
        "check_memory_budget(",
        "                growth,\n",
    ]
    .iter()
    .map(|step| body.find(step).expect(step))
    .collect();
    assert!(positions.is_sorted(), "{positions:?}");
}

#[test]
fn no_placement_reaches_the_allocation_around_the_budget_check() {
    let body = SOURCE
        .split_once("fn allocate_placed(")
        .and_then(|(_, rest)| rest.split_once("fn is_write_combined("))
        .map(|(body, _)| body)
        .expect("allocate_placed");
    // 置き場で分けずに照らし、早く返る道を持たず、確保の本体は 1 回だけ呼ぶ。
    let check: Vec<&str> = body
        .lines()
        .map(str::trim)
        .skip_while(|line| *line != "self.check_allocation_limit(desc.byte_len(), class)?;")
        .take(6)
        .collect();
    assert_eq!(
        check,
        [
            "self.check_allocation_limit(desc.byte_len(), class)?;",
            "if desc.within_budget() {",
            "self.check_allocation_budget(desc.byte_len(), class)?;",
            "}",
            "self.release_finished();",
            "self.issue_buffer(desc.byte_len(), desc.usage(), class, generation)",
        ]
    );
    assert!(!body.contains("return"));
    // 確保の本体を呼ぶのは、`allocate` と `allocate_placed` の 2 か所だけ。
    assert_eq!(SOURCE.matches("self.issue_buffer(").count(), 2);
}
