//! compute の拡張の鍵と語彙の型を、別の crate から固定する公開テスト（TASK-2041）。

#![deny(unreachable_patterns)]

use std::collections::HashSet;

use fandhe_silicon_core::compute_extension::*;
use fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS;
use fandhe_silicon_core::out_of_bounds_access::OUT_OF_BOUNDS_ACCESS_KEYS;

const EXPECTED: [&str; 23] = [
    "cap:SUBGROUP_SIZE_CONTROL",
    "cap:SPLIT_BARRIER",
    "cap:DYNAMIC_SHARED_MEMORY_OPT_IN",
    "cap:SHARED_MEMORY_LAYOUT_EXPLICIT",
    "cap:SHARED_MEMORY_LAYOUT_VARIABLE_SIZE",
    "cap:WORKGROUP_CLUSTER",
    "cap:CLUSTER_LAUNCH_CONTROL",
    "cap:ASYNC_MEMORY_BARRIER",
    "cap:ASYNC_MEMORY_COPY",
    "cap:ASYNC_MEMORY_BULK_COPY",
    "cap:ASYNC_MEMORY_CLUSTER_STORE",
    "cap:ASYNC_MEMORY_MULTICAST",
    "cap:DEPENDENT_LAUNCH",
    "cap:COOPERATIVE_LAUNCH",
    "cap:COMPUTE_DERIVATIVES",
    "cap:SHADER_CLOCK_SUBGROUP",
    "cap:SHADER_CLOCK_DEVICE",
    "cap:DEVICE_GENERATED_DISPATCH",
    "cap:WORK_GRAPHS",
    "cap:DEVICE_SIDE_LAUNCH",
    "cap:COMMAND_CAPTURE_REPLAY",
    "cap:EXECUTION_CONTEXT_PARTITION",
    "cap:EXECUTION_CONTEXT_PRIORITY",
];

#[test]
fn keys_match_fixed_strings_in_order() {
    let got: Vec<&str> = COMPUTE_EXTENSION_KEYS.iter().map(|k| k.0).collect();
    assert_eq!(got, EXPECTED);
    let consts = [
        SUBGROUP_SIZE_CONTROL,
        SPLIT_BARRIER,
        DYNAMIC_SHARED_MEMORY_OPT_IN,
        SHARED_MEMORY_LAYOUT_EXPLICIT,
        SHARED_MEMORY_LAYOUT_VARIABLE_SIZE,
        WORKGROUP_CLUSTER,
        CLUSTER_LAUNCH_CONTROL,
        ASYNC_MEMORY_BARRIER,
        ASYNC_MEMORY_COPY,
        ASYNC_MEMORY_BULK_COPY,
        ASYNC_MEMORY_CLUSTER_STORE,
        ASYNC_MEMORY_MULTICAST,
        DEPENDENT_LAUNCH,
        COOPERATIVE_LAUNCH,
        COMPUTE_DERIVATIVES,
        SHADER_CLOCK_SUBGROUP,
        SHADER_CLOCK_DEVICE,
        DEVICE_GENERATED_DISPATCH,
        WORK_GRAPHS,
        DEVICE_SIDE_LAUNCH,
        COMMAND_CAPTURE_REPLAY,
        EXECUTION_CONTEXT_PARTITION,
        EXECUTION_CONTEXT_PRIORITY,
    ];
    assert_eq!(COMPUTE_EXTENSION_KEYS, &consts[..]);
}

#[test]
fn keys_are_unique() {
    assert_eq!(COMPUTE_EXTENSION_KEYS.len(), 23);
    let set: HashSet<&str> = COMPUTE_EXTENSION_KEYS.iter().map(|k| k.0).collect();
    assert_eq!(set.len(), 23);
}

#[test]
fn keys_follow_string_rule() {
    for k in COMPUTE_EXTENSION_KEYS {
        let rest = k.0.strip_prefix("cap:").expect("prefix");
        assert!(!rest.is_empty());
        assert!(
            rest.bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_'),
            "{}",
            k.0
        );
    }
}

#[test]
fn keys_are_independent_of_other_lists() {
    assert_eq!(FEATURE_QUERY_KEYS.len(), 79);
    let ours: HashSet<&str> = COMPUTE_EXTENSION_KEYS.iter().map(|k| k.0).collect();
    for k in FEATURE_QUERY_KEYS {
        assert!(!ours.contains(k.0), "{}", k.0);
    }
    for k in OUT_OF_BOUNDS_ACCESS_KEYS {
        assert!(!ours.contains(k.0), "{}", k.0);
    }
}

#[test]
fn memory_scope_stays_non_exhaustive() {
    fn label(v: &MemoryScope) -> &'static str {
        match v {
            MemoryScope::Thread => "Thread",
            MemoryScope::Subgroup => "Subgroup",
            MemoryScope::Workgroup => "Workgroup",
            MemoryScope::Device => "Device",
            _ => "other",
        }
    }
    assert_eq!(label(&MemoryScope::Device), "Device");
}

#[test]
fn memory_order_stays_non_exhaustive() {
    fn label(v: &MemoryOrder) -> &'static str {
        match v {
            MemoryOrder::Relaxed => "Relaxed",
            MemoryOrder::Acquire => "Acquire",
            MemoryOrder::Release => "Release",
            MemoryOrder::AcqRel => "AcqRel",
            _ => "other",
        }
    }
    assert_eq!(label(&MemoryOrder::AcqRel), "AcqRel");
}

#[test]
fn sync_operation_stays_non_exhaustive() {
    fn label(v: &SyncOperation) -> &'static str {
        match v {
            SyncOperation::AtomicAccess => "AtomicAccess",
            SyncOperation::Barrier => "Barrier",
            _ => "other",
        }
    }
    assert_eq!(label(&SyncOperation::Barrier), "Barrier");
}

#[test]
fn combinations_are_distinct_and_fields_read_back() {
    let ops = [SyncOperation::AtomicAccess, SyncOperation::Barrier];
    let scopes = [
        MemoryScope::Thread,
        MemoryScope::Subgroup,
        MemoryScope::Workgroup,
        MemoryScope::Device,
    ];
    let orders = [
        MemoryOrder::Relaxed,
        MemoryOrder::Acquire,
        MemoryOrder::Release,
        MemoryOrder::AcqRel,
    ];
    let mut set = HashSet::new();
    for &operation in &ops {
        for &scope in &scopes {
            for &order in &orders {
                let c = SyncCombination {
                    operation,
                    scope,
                    order,
                };
                assert_eq!((c.operation, c.scope, c.order), (operation, scope, order));
                set.insert(c);
            }
        }
    }
    assert_eq!(set.len(), 32);
}
