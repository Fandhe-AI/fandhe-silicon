//! compute の指定の型を、外の crate から公開のパスだけで確かめる統合テスト（TASK-2040）。

use std::collections::HashSet;

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    ComputePipelineOptions, DispatchOptions, DispatchTimestampWrites, PipelineStatisticsFlags,
    validate_dispatch_timestamp_writes,
};
use fandhe_silicon_core::query_set::{QuerySetHandle, QueryType};

fn check(
    ty: QueryType,
    count: u32,
    beginning: Option<u32>,
    end: Option<u32>,
) -> Result<(), ContractError> {
    let set = QuerySetHandle::__backend_new(1, 1, 1, ty, count);
    let mut writes = DispatchTimestampWrites::new(&set);
    writes.beginning_index = beginning;
    writes.end_index = end;
    validate_dispatch_timestamp_writes(&writes)
}

#[track_caller]
fn assert_refused(result: Result<(), ContractError>, expected: &str) {
    assert_eq!(
        result,
        Err(ContractError::InvalidArgument(expected.to_string()))
    );
}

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

#[test]
fn dispatch_options_add_nothing_by_default() {
    assert!(DispatchOptions::new().timestamp_writes.is_none());
    assert!(DispatchOptions::default().timestamp_writes.is_none());
    let set = QuerySetHandle::__backend_new(1, 7, 1, QueryType::Timestamp, 2);
    let writes = DispatchTimestampWrites::new(&set);
    assert_eq!(writes.query_set.__backend_id(), 7);
    assert_eq!((writes.beginning_index, writes.end_index), (None, None));
}

/// 全部の組で、断る理由を試験の側の表と比べる。通る組の数はリテラルで持つ。
#[test]
fn timestamp_writes_are_checked_for_every_pair() {
    let indices = || std::iter::once(None).chain((0..=5).map(Some));
    let mut accepted = 0;
    for ty in [
        QueryType::Timestamp,
        QueryType::Occlusion,
        QueryType::PipelineStatistics(PipelineStatisticsFlags::VERTEX_SHADER_INVOCATIONS),
    ] {
        for count in 0..=4 {
            for beginning in indices() {
                for end in indices() {
                    let result = check(ty, count, beginning, end);
                    let outside = |i: Option<u32>| i.is_some_and(|i| i >= count);
                    let reason = match (ty, beginning, end) {
                        (QueryType::Timestamp, None, None) => Some("have no index"),
                        (QueryType::Timestamp, b, e) if b == e => Some("the same index"),
                        (QueryType::Timestamp, b, e) if outside(b) || outside(e) => {
                            Some("is out of range")
                        }
                        (QueryType::Timestamp, ..) => None,
                        _ => Some("need a timestamp query set"),
                    };
                    match (result, reason) {
                        (Ok(()), None) => accepted += 1,
                        (Err(ContractError::InvalidArgument(m)), Some(part))
                            if m.contains(part) => {}
                        (result, reason) => {
                            panic!("{ty:?} {count} {beginning:?} {end:?}: {result:?} {reason:?}")
                        }
                    }
                }
            }
        }
    }
    // 個数 n の組では、片方だけが 2n 組、両方が n(n - 1) 組。n = 0〜4 の和。
    assert_eq!(accepted, 20 + 20);
}

#[test]
fn timestamp_writes_are_checked_in_order() {
    let time = QueryType::Timestamp;
    assert_refused(
        check(QueryType::Occlusion, 2, None, None),
        "timestamp writes need a timestamp query set, got Occlusion",
    );
    assert_refused(check(time, 0, None, None), "timestamp writes have no index");
    assert_refused(
        check(time, 2, Some(9), Some(9)),
        "timestamp writes use the same index for both ends: 9",
    );
    assert_refused(
        check(time, 2, Some(3), Some(2)),
        "timestamp write index 3 is out of range for a query set of 2",
    );
    assert_refused(
        check(time, 2, None, Some(2)),
        "timestamp write index 2 is out of range for a query set of 2",
    );
}
