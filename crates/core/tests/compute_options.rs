//! compute の指定の型を、外の crate から公開のパスだけで確かめる統合テスト（TASK-2040）。

use std::collections::HashSet;

use fandhe_silicon_core::execution::ComputePipelineOptions;

#[test]
fn pipeline_options_keep_the_explicit_value() {
    const FILLED: ComputePipelineOptions = ComputePipelineOptions::new(true);
    const UNTOUCHED: ComputePipelineOptions = ComputePipelineOptions::new(false);
    assert!(FILLED.zero_initialize_workgroup_memory());
    assert!(!UNTOUCHED.zero_initialize_workgroup_memory());
}

/// 2 つの値は等しくなく、集合や表の鍵にしても 1 つにまとまらない。
#[test]
fn pipeline_options_with_different_values_are_different_keys() {
    let keys: HashSet<_> = [true, false, true]
        .map(ComputePipelineOptions::new)
        .into_iter()
        .collect();
    assert_eq!(keys.len(), 2);
}
