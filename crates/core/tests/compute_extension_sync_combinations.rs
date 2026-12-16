//! 操作・スコープ・順序の 32 組の問合せが、組ごとに決めた値を返し、23 鍵と独立であることを
//! 公開のパスだけで確かめる（TASK-2041 のポインタ）。
//!
//! 組の表を持つ実装は、この試験の中の自前のスタブ。鍵の行は `CapabilityTable` へ渡す。

#![cfg(feature = "test-support")]

use std::collections::HashSet;

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
    LimitsTable,
};
use fandhe_silicon_core::capability_rule::CapabilityTable;
use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
use fandhe_silicon_core::compute_extension::{
    COMPUTE_EXTENSION_KEYS, MemoryOrder, MemoryScope, SPLIT_BARRIER, SyncCombination, SyncOperation,
};
use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::stub_device::StubDevice;

const OPERATIONS: [SyncOperation; 2] = [SyncOperation::AtomicAccess, SyncOperation::Barrier];
const SCOPES: [MemoryScope; 4] = [
    MemoryScope::Thread,
    MemoryScope::Subgroup,
    MemoryScope::Workgroup,
    MemoryScope::Device,
];
const ORDERS: [MemoryOrder; 4] = [
    MemoryOrder::Relaxed,
    MemoryOrder::Acquire,
    MemoryOrder::Release,
    MemoryOrder::AcqRel,
];

/// 行が無い値のリテラル。
const NO_ROW: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::UnknownFeature),
    evidence: None,
};

const LEVELS: [CapabilityLevel; 6] = [
    CapabilityLevel::S1,
    CapabilityLevel::S2,
    CapabilityLevel::S3,
    CapabilityLevel::S4,
    CapabilityLevel::S5,
    CapabilityLevel::S6,
];
const EVIDENCES: [CapabilityEvidence; 6] = [
    CapabilityEvidence::RuntimeApi,
    CapabilityEvidence::StaticVendorTable,
    CapabilityEvidence::ProbeCompile,
    CapabilityEvidence::ImplementationLedger,
    CapabilityEvidence::FieldRecord,
    CapabilityEvidence::PerformanceComparison,
];

fn all_combinations() -> Vec<SyncCombination> {
    let mut out = Vec::new();
    for operation in OPERATIONS {
        for scope in SCOPES {
            for order in ORDERS {
                out.push(SyncCombination {
                    operation,
                    scope,
                    order,
                });
            }
        }
    }
    out
}

/// 組の番号ごとに互いに異なる値。段階 6 通りと根拠 6 通りの組から取る。
fn value_for(index: usize) -> CapabilityQuery {
    CapabilityQuery {
        level: LEVELS[index % 6],
        unsupported_reason: None,
        evidence: Some(EVIDENCES[(index / 6 + index) % 6]),
    }
}

/// 鍵の行は表へ渡し、組は自前の表で返すスタブ。
struct SyncStub {
    keys: CapabilityTable,
    rows: Vec<(SyncCombination, CapabilityQuery)>,
}

impl SyncStub {
    fn new(rows: Vec<(SyncCombination, CapabilityQuery)>) -> Self {
        Self {
            keys: CapabilityTable::new().with_default(UNLISTED_FEATURE_QUERY),
            rows,
        }
    }

    fn with_key(mut self, key: FeatureId, value: CapabilityQuery) -> Self {
        self.keys = self.keys.with(key, value);
        self
    }
}

impl Capabilities for SyncStub {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.keys.query(feature)
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        self.keys.query_ex(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.keys.limits()
    }

    fn query_sync_combination(&self, combination: SyncCombination) -> CapabilityQuery {
        self.rows
            .iter()
            .find(|(c, _)| *c == combination)
            .map(|(_, v)| *v)
            .unwrap_or(UNLISTED_FEATURE_QUERY)
    }
}

fn full_rows() -> Vec<(SyncCombination, CapabilityQuery)> {
    all_combinations()
        .into_iter()
        .enumerate()
        .map(|(i, c)| (c, value_for(i)))
        .collect()
}

#[test]
fn vocabulary_product_has_32_distinct_combinations() {
    let all = all_combinations();
    assert_eq!(all.len(), 32);
    assert_eq!(all.iter().copied().collect::<HashSet<_>>().len(), 32);
    let values: Vec<_> = (0..32).map(value_for).collect();
    for (i, a) in values.iter().enumerate() {
        for b in &values[i + 1..] {
            assert_ne!(a, b);
        }
    }
}

#[test]
fn every_combination_returns_its_configured_value() {
    let stub = SyncStub::new(full_rows());
    let dev: &dyn Capabilities = &stub;
    let mut compared = 0;
    for (i, c) in all_combinations().into_iter().enumerate() {
        assert_eq!(dev.query_sync_combination(c), value_for(i), "{c:?}");
        compared += 1;
    }
    assert_eq!(compared, 32);
}

#[test]
fn a_single_row_table_answers_only_that_combination() {
    let all = all_combinations();
    for (i, only) in all.iter().enumerate() {
        let stub = SyncStub::new(vec![(*only, value_for(i))]);
        let dev: &dyn Capabilities = &stub;
        for c in &all {
            if c == only {
                assert_eq!(dev.query_sync_combination(*c), value_for(i), "{c:?}");
            } else {
                let got = dev.query_sync_combination(*c);
                assert_eq!(got, NO_ROW, "{c:?}");
                assert_eq!(got, UNLISTED_FEATURE_QUERY, "{c:?}");
            }
        }
    }
}

#[test]
fn default_bodies_return_the_no_row_value_for_all_32() {
    let table = CapabilityTable::new().with_default(UNLISTED_FEATURE_QUERY);
    let device = StubDevice::new(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    });
    let dyns: [&dyn Capabilities; 2] = [&table, &device];
    for dev in dyns {
        for c in all_combinations() {
            assert_eq!(dev.query_sync_combination(c), NO_ROW, "{c:?}");
        }
    }
}

fn key_row() -> CapabilityQuery {
    CapabilityQuery {
        level: CapabilityLevel::S3,
        unsupported_reason: None,
        evidence: Some(CapabilityEvidence::ProbeCompile),
    }
}

#[test]
fn split_barrier_is_independent_of_the_combination_table() {
    let empty = SyncStub::new(vec![]).with_key(SPLIT_BARRIER, key_row());
    assert_eq!(empty.query_ex(SPLIT_BARRIER), key_row());
    assert_eq!(empty.query(SPLIT_BARRIER), CapabilityLevel::S3);

    let full_without_key = SyncStub::new(full_rows());
    assert_eq!(full_without_key.query_ex(SPLIT_BARRIER), NO_ROW);
    assert_eq!(
        full_without_key.query(SPLIT_BARRIER),
        CapabilityLevel::Unsupported
    );

    let both = SyncStub::new(full_rows()).with_key(SPLIT_BARRIER, key_row());
    assert_eq!(both.query_ex(SPLIT_BARRIER), key_row());
    for (i, c) in all_combinations().into_iter().enumerate() {
        assert_eq!(empty.query_sync_combination(c), NO_ROW, "{c:?}");
        assert_eq!(both.query_sync_combination(c), value_for(i), "{c:?}");
    }
}

#[test]
fn combination_values_do_not_change_the_23_keys() {
    assert_eq!(COMPUTE_EXTENSION_KEYS.len(), 23);
    let shifted: Vec<_> = full_rows()
        .into_iter()
        .enumerate()
        .map(|(i, (c, _))| (c, value_for((i + 7) % 32)))
        .collect();
    let a = SyncStub::new(full_rows()).with_key(SPLIT_BARRIER, key_row());
    let b = SyncStub::new(shifted).with_key(SPLIT_BARRIER, key_row());
    let c = SyncStub::new(vec![]).with_key(SPLIT_BARRIER, key_row());
    assert_ne!(
        a.query_sync_combination(all_combinations()[0]),
        b.query_sync_combination(all_combinations()[0])
    );
    for key in COMPUTE_EXTENSION_KEYS {
        assert_eq!(a.query_ex(*key), b.query_ex(*key), "{}", key.0);
        assert_eq!(a.query_ex(*key), c.query_ex(*key), "{}", key.0);
        assert_eq!(a.query(*key), b.query(*key), "{}", key.0);
        assert_eq!(a.query(*key), c.query(*key), "{}", key.0);
    }
}

#[test]
fn registration_order_and_query_order_do_not_change_values() {
    let forward = SyncStub::new(full_rows());
    let mut reversed_rows = full_rows();
    reversed_rows.reverse();
    let reversed = SyncStub::new(reversed_rows);
    let all = all_combinations();

    let mut order: Vec<usize> = (0..32).collect();
    order.reverse();
    for dev in [&forward, &reversed] {
        for i in &order {
            assert_eq!(dev.query_sync_combination(all[*i]), value_for(*i), "{i}");
        }
    }

    // 鍵と組を交互に、逆順で問い合わせる。
    let keyed = SyncStub::new(full_rows()).with_key(SPLIT_BARRIER, key_row());
    for i in order {
        assert_eq!(keyed.query_ex(SPLIT_BARRIER), key_row());
        assert_eq!(keyed.query_sync_combination(all[i]), value_for(i), "{i}");
    }
    for (i, c) in all.iter().enumerate() {
        assert_eq!(keyed.query_sync_combination(*c), value_for(i), "{c:?}");
        assert_eq!(keyed.query(SPLIT_BARRIER), CapabilityLevel::S3);
    }
}
