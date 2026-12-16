//! compute の拡張の 23 鍵が、行がある場合・提供しない行がある場合・行が無い場合の 3 つで、
//! 能力問合せの口から決めた値を返すことを公開のパスだけで確かめる（TASK-2041 のポインタ）。
//!
//! 行の値と期待はリテラルで書く。行が無い場合は、既定を一覧に無い鍵の値にした空の表で作る。

use std::collections::HashSet;

use fandhe_silicon_core::capability::{
    Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
};
use fandhe_silicon_core::capability_rule::{CapabilityTable, check_query_ex};
use fandhe_silicon_core::capability_table::{FeatureRow, UNLISTED_FEATURE_QUERY, query_from_table};
use fandhe_silicon_core::compute_extension::{
    ASYNC_MEMORY_BARRIER, ASYNC_MEMORY_BULK_COPY, ASYNC_MEMORY_CLUSTER_STORE, ASYNC_MEMORY_COPY,
    ASYNC_MEMORY_MULTICAST, CLUSTER_LAUNCH_CONTROL, COMMAND_CAPTURE_REPLAY, COMPUTE_DERIVATIVES,
    COMPUTE_EXTENSION_KEYS, COOPERATIVE_LAUNCH, DEPENDENT_LAUNCH, DEVICE_GENERATED_DISPATCH,
    DEVICE_SIDE_LAUNCH, DYNAMIC_SHARED_MEMORY_OPT_IN, EXECUTION_CONTEXT_PARTITION,
    EXECUTION_CONTEXT_PRIORITY, SHADER_CLOCK_DEVICE, SHADER_CLOCK_SUBGROUP,
    SHARED_MEMORY_LAYOUT_EXPLICIT, SHARED_MEMORY_LAYOUT_VARIABLE_SIZE, SPLIT_BARRIER,
    SUBGROUP_SIZE_CONTROL, WORK_GRAPHS, WORKGROUP_CLUSTER,
};
use fandhe_silicon_core::error::UnsupportedReason;

/// 提供する行。段階・根拠を持ち、理由は無い。
const fn provided(level: CapabilityLevel, evidence: CapabilityEvidence) -> CapabilityQuery {
    CapabilityQuery {
        level,
        unsupported_reason: None,
        evidence: Some(evidence),
    }
}

/// 提供しない行。理由と根拠を持つ。
const fn not_provided(reason: UnsupportedReason, evidence: CapabilityEvidence) -> CapabilityQuery {
    CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(reason),
        evidence: Some(evidence),
    }
}

/// 行が無い場合の返りのリテラル。
const NO_ROW: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::UnknownFeature),
    evidence: None,
};

/// 提供する行の 6 通り。段階 S1〜S6 と根拠の 6 値を 1 つずつ組にする。
const PROVIDED_ROWS: [CapabilityQuery; 6] = [
    provided(CapabilityLevel::S1, CapabilityEvidence::RuntimeApi),
    provided(CapabilityLevel::S2, CapabilityEvidence::StaticVendorTable),
    provided(CapabilityLevel::S3, CapabilityEvidence::ProbeCompile),
    provided(
        CapabilityLevel::S4,
        CapabilityEvidence::ImplementationLedger,
    ),
    provided(CapabilityLevel::S5, CapabilityEvidence::FieldRecord),
    provided(
        CapabilityLevel::S6,
        CapabilityEvidence::PerformanceComparison,
    ),
];

/// 提供しない行の 2 通り。
const NOT_PROVIDED_ROWS: [CapabilityQuery; 2] = [
    not_provided(UnsupportedReason::NoApi, CapabilityEvidence::RuntimeApi),
    not_provided(
        UnsupportedReason::NotSupported,
        CapabilityEvidence::FieldRecord,
    ),
];

/// 行を置かない表。表に無い鍵は一覧に無い鍵の値を返す。
fn empty_table() -> CapabilityTable {
    CapabilityTable::new().with_default(UNLISTED_FEATURE_QUERY)
}

/// `query_ex`・`query`・`check_query_ex` の 3 つが期待と合うことを見る。
fn assert_answer(device: &dyn Capabilities, key: FeatureId, expected: CapabilityQuery) {
    assert_eq!(device.query_ex(key), expected, "query_ex: {}", key.0);
    assert_eq!(device.query(key), expected.level, "query: {}", key.0);
    assert_eq!(
        check_query_ex(device, key),
        Ok(expected),
        "check_query_ex: {}",
        key.0
    );
}

/// 1 鍵に 3 つの場合を全部置き、返りを見る。ほかの鍵は行が無い値のまま。
fn assert_three_cases(key: FeatureId) {
    for row in PROVIDED_ROWS.into_iter().chain(NOT_PROVIDED_ROWS) {
        let table = empty_table().with(key, row);
        assert_answer(&table, key, row);
        for other in COMPUTE_EXTENSION_KEYS.iter().filter(|k| **k != key) {
            assert_answer(&table, *other, NO_ROW);
        }
    }
    assert_answer(&empty_table(), key, NO_ROW);
}

// COMP-114
#[test]
fn subgroup_size_control_runs_three_cases() {
    assert_three_cases(SUBGROUP_SIZE_CONTROL);
}

// COMP-116
#[test]
fn split_barrier_runs_three_cases() {
    assert_three_cases(SPLIT_BARRIER);
}

// COMP-117
#[test]
fn dynamic_shared_memory_opt_in_runs_three_cases() {
    assert_three_cases(DYNAMIC_SHARED_MEMORY_OPT_IN);
}

// COMP-118
#[test]
fn shared_memory_layout_runs_three_cases() {
    assert_three_cases(SHARED_MEMORY_LAYOUT_EXPLICIT);
    assert_three_cases(SHARED_MEMORY_LAYOUT_VARIABLE_SIZE);
}

// COMP-119
#[test]
fn workgroup_cluster_runs_three_cases() {
    assert_three_cases(WORKGROUP_CLUSTER);
}

// COMP-120
#[test]
fn cluster_launch_control_runs_three_cases() {
    assert_three_cases(CLUSTER_LAUNCH_CONTROL);
}

// COMP-121
#[test]
fn async_memory_runs_three_cases() {
    assert_three_cases(ASYNC_MEMORY_BARRIER);
    assert_three_cases(ASYNC_MEMORY_COPY);
    assert_three_cases(ASYNC_MEMORY_BULK_COPY);
    assert_three_cases(ASYNC_MEMORY_CLUSTER_STORE);
    assert_three_cases(ASYNC_MEMORY_MULTICAST);
}

// COMP-122
#[test]
fn dependent_launch_runs_three_cases() {
    assert_three_cases(DEPENDENT_LAUNCH);
}

// COMP-123
#[test]
fn cooperative_launch_runs_three_cases() {
    assert_three_cases(COOPERATIVE_LAUNCH);
}

// COMP-124
#[test]
fn compute_derivatives_runs_three_cases() {
    assert_three_cases(COMPUTE_DERIVATIVES);
}

// COMP-125
#[test]
fn shader_clock_runs_three_cases() {
    assert_three_cases(SHADER_CLOCK_SUBGROUP);
    assert_three_cases(SHADER_CLOCK_DEVICE);
}

// COMP-129
#[test]
fn device_generated_dispatch_runs_three_cases() {
    assert_three_cases(DEVICE_GENERATED_DISPATCH);
}

// COMP-130
#[test]
fn work_graphs_runs_three_cases() {
    assert_three_cases(WORK_GRAPHS);
}

// COMP-131
#[test]
fn device_side_launch_runs_three_cases() {
    assert_three_cases(DEVICE_SIDE_LAUNCH);
}

// COMP-132
#[test]
fn command_capture_replay_runs_three_cases() {
    assert_three_cases(COMMAND_CAPTURE_REPLAY);
}

// COMP-133
#[test]
fn execution_context_runs_three_cases() {
    assert_three_cases(EXECUTION_CONTEXT_PARTITION);
    assert_three_cases(EXECUTION_CONTEXT_PRIORITY);
}

#[test]
fn every_key_runs_three_cases() {
    assert_eq!(COMPUTE_EXTENSION_KEYS.len(), 23);
    let distinct: HashSet<&str> = COMPUTE_EXTENSION_KEYS.iter().map(|k| k.0).collect();
    assert_eq!(distinct.len(), 23);
    for key in COMPUTE_EXTENSION_KEYS {
        assert_three_cases(*key);
    }
}

#[test]
fn unlisted_value_is_the_literal_expectation() {
    assert_eq!(UNLISTED_FEATURE_QUERY, NO_ROW);
}

#[test]
fn every_key_takes_every_case_in_a_mixed_table() {
    let mut checked = 0usize;
    for shift in 0..3usize {
        let mut table = empty_table();
        let mut expected = Vec::new();
        for (i, key) in COMPUTE_EXTENSION_KEYS.iter().enumerate() {
            let want = match (i + shift) % 3 {
                0 => PROVIDED_ROWS[i % PROVIDED_ROWS.len()],
                1 => NOT_PROVIDED_ROWS[i % NOT_PROVIDED_ROWS.len()],
                _ => NO_ROW,
            };
            if want != NO_ROW {
                table = table.with(*key, want);
            }
            expected.push((*key, want));
        }
        for (key, want) in &expected {
            assert_answer(&table, *key, *want);
            checked += 1;
        }
        for (key, want) in expected.iter().rev() {
            assert_answer(&table, *key, *want);
        }
    }
    assert_eq!(checked, 23 * 3);
}

#[test]
fn query_failure_differs_from_the_three_cases() {
    let failure = CapabilityQuery {
        level: CapabilityLevel::S0,
        unsupported_reason: None,
        evidence: None,
    };
    for key in COMPUTE_EXTENSION_KEYS {
        let table = empty_table().with(*key, failure);
        assert_answer(&table, *key, failure);
        assert_ne!(table.query_ex(*key), NO_ROW, "{}", key.0);
        for row in PROVIDED_ROWS.into_iter().chain(NOT_PROVIDED_ROWS) {
            assert_ne!(table.query_ex(*key), row, "{}", key.0);
        }
    }
}

/// 静的な表から引く口でも、行が無い鍵は評価の関数を呼ばずに行が無い値を返す。
#[test]
fn static_table_without_a_row_returns_the_unlisted_value() {
    static EMPTY: [FeatureRow<CapabilityQuery>; 0] = [];
    static ONE: [FeatureRow<CapabilityQuery>; 1] = [FeatureRow {
        feature: SPLIT_BARRIER,
        rule: provided(CapabilityLevel::S2, CapabilityEvidence::RuntimeApi),
        source: "test",
    }];
    for key in COMPUTE_EXTENSION_KEYS {
        let got = query_from_table(&EMPTY, *key, |_| panic!("not called: {}", key.0));
        assert_eq!(got, NO_ROW, "{}", key.0);
        let got = query_from_table(&ONE, *key, |rule| *rule);
        if *key == SPLIT_BARRIER {
            assert_eq!(
                got,
                provided(CapabilityLevel::S2, CapabilityEvidence::RuntimeApi)
            );
        } else {
            assert_eq!(got, NO_ROW, "{}", key.0);
        }
    }
}
