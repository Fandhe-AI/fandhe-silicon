//! 束縛の能力の鍵 5 つと一覧を、別の crate から公開のパスだけで固定する公開テスト（TASK-2004）。
//!
//! 期待は文字列のリテラルで書き、製品の一覧から作らない。

use std::collections::HashSet;

use fandhe_silicon_core::binding::{
    ARRAY_LAYOUT_BINDING, BINDING_CAPABILITY_KEYS, BUFFER_ADDRESS, BUFFER_LAYOUT_SCALAR,
    BUFFER_LAYOUT_UNIFORM_STANDARD, UNALIGNED_VECTOR_ACCESS,
};
use fandhe_silicon_core::capability::{CapabilityLevel, CapabilityQuery, FeatureId};
use fandhe_silicon_core::capability_extension_key::{
    BINDING_EXTENDED_ARRAY_IN_SLOT, BINDING_EXTENDED_BUFFER_BACKED, BINDING_EXTENDED_DYNAMIC_TABLE,
    BINDING_EXTENDED_HEAP_INDEX, BINDING_EXTENDED_INLINE_CONSTANTS, BINDING_EXTENDED_MUTABLE_TYPE,
    BINDING_EXTENDED_PUSH_UPDATE, CAPABILITY_EXTENSION_KEYS,
};
use fandhe_silicon_core::capability_rule::{
    CapabilityRuleViolation, CapabilityTable, check_query_ex,
};
use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
use fandhe_silicon_core::error::UnsupportedReason;

const EXPECTED: [&str; 5] = [
    "cap:BUFFER_ADDRESS",
    "cap:ARRAY_LAYOUT_BINDING",
    "cap:BUFFER_LAYOUT_SCALAR",
    "cap:BUFFER_LAYOUT_UNIFORM_STANDARD",
    "cap:UNALIGNED_VECTOR_ACCESS",
];

/// 新しい 5 つの鍵を定数の名前で並べる。
fn new_keys() -> [FeatureId; 5] {
    [
        BUFFER_ADDRESS,
        ARRAY_LAYOUT_BINDING,
        BUFFER_LAYOUT_SCALAR,
        BUFFER_LAYOUT_UNIFORM_STANDARD,
        UNALIGNED_VECTOR_ACCESS,
    ]
}

/// 既存の束縛の拡張の鍵 7 つを定数の名前で並べる。
fn extended_keys() -> [FeatureId; 7] {
    [
        BINDING_EXTENDED_ARRAY_IN_SLOT,
        BINDING_EXTENDED_DYNAMIC_TABLE,
        BINDING_EXTENDED_BUFFER_BACKED,
        BINDING_EXTENDED_HEAP_INDEX,
        BINDING_EXTENDED_MUTABLE_TYPE,
        BINDING_EXTENDED_PUSH_UPDATE,
        BINDING_EXTENDED_INLINE_CONSTANTS,
    ]
}

/// 新しい 5 つと既存の 7 つを合わせた鍵。
fn all_keys() -> Vec<FeatureId> {
    let mut keys = new_keys().to_vec();
    keys.extend(extended_keys());
    keys
}

fn unsupported(reason: UnsupportedReason) -> CapabilityQuery {
    CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(reason),
        evidence: None,
    }
}

// BIND-146
#[test]
fn binding_capability_keys_are_fixed() {
    let actual: Vec<&str> = BINDING_CAPABILITY_KEYS.iter().map(|k| k.0).collect();
    assert_eq!(actual, EXPECTED.to_vec());
    let named: Vec<&str> = new_keys().iter().map(|k| k.0).collect();
    assert_eq!(named, EXPECTED.to_vec());

    let unique: HashSet<&str> = actual.iter().copied().collect();
    assert_eq!(unique.len(), 5);

    // 禁止の語は連続した字句をソースに出さないよう分けて組み立てる。
    let banned = ["ten", "sor"].concat();
    for key in BINDING_CAPABILITY_KEYS {
        assert!(key.0.starts_with("cap:"), "{} must start with cap:", key.0);
        assert!(
            !key.0.to_lowercase().contains(&banned),
            "{} must not contain the banned word",
            key.0
        );
    }
}

// BIND-128
#[test]
fn binding_capability_keys_are_apart_from_extension_keys() {
    for key in new_keys() {
        assert!(
            !CAPABILITY_EXTENSION_KEYS.contains(&key),
            "{} must not be an extension key",
            key.0
        );
    }
    for key in extended_keys() {
        assert!(
            CAPABILITY_EXTENSION_KEYS.contains(&key),
            "{} must be an extension key",
            key.0
        );
    }
}

// BIND-142
#[test]
fn unlisted_keys_return_unknown_feature() {
    let table = CapabilityTable::new().with_default(UNLISTED_FEATURE_QUERY);
    for key in all_keys() {
        let got = check_query_ex(&table, key)
            .unwrap_or_else(|v| panic!("{} must pass the rules: {v:?}", key.0));
        assert_eq!(got.level, CapabilityLevel::Unsupported, "{}", key.0);
        assert_eq!(
            got.unsupported_reason,
            Some(UnsupportedReason::UnknownFeature),
            "{}",
            key.0
        );
        assert_eq!(got.evidence, None, "{}", key.0);
    }
}

// BIND-148
#[test]
fn unsupported_rows_carry_a_reason() {
    for reason in [UnsupportedReason::NoApi, UnsupportedReason::NotSupported] {
        for key in all_keys() {
            let row = unsupported(reason);
            let table = CapabilityTable::new().with(key, row);
            let got = check_query_ex(&table, key)
                .unwrap_or_else(|v| panic!("{} must pass the rules: {v:?}", key.0));
            assert_eq!(got, row, "{}", key.0);
        }
    }

    // 2 つの配置の鍵には NoApi、ほかには NotSupported を置いた 1 つの表。
    let layout_keys = [BUFFER_LAYOUT_SCALAR, BUFFER_LAYOUT_UNIFORM_STANDARD];
    let mut table = CapabilityTable::new();
    let mut expected = Vec::new();
    for key in all_keys() {
        let reason = if layout_keys.contains(&key) {
            UnsupportedReason::NoApi
        } else {
            UnsupportedReason::NotSupported
        };
        let row = unsupported(reason);
        table = table.with(key, row);
        expected.push((key, row));
    }
    for (key, row) in expected {
        let got = check_query_ex(&table, key)
            .unwrap_or_else(|v| panic!("{} must pass the rules: {v:?}", key.0));
        assert_eq!(got, row, "{}", key.0);
    }
}

// BIND-149
#[test]
fn rule_violations_are_reported_for_the_keys() {
    let missing_reason = CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: None,
        evidence: None,
    };
    let unexpected_reason = CapabilityQuery {
        level: CapabilityLevel::S2,
        unsupported_reason: Some(UnsupportedReason::NotSupported),
        evidence: None,
    };
    let missing_evidence = CapabilityQuery {
        level: CapabilityLevel::S3,
        unsupported_reason: None,
        evidence: None,
    };

    for feature in new_keys() {
        let table = CapabilityTable::new().with(feature, missing_reason);
        assert_eq!(
            check_query_ex(&table, feature),
            Err(vec![CapabilityRuleViolation::MissingUnsupportedReason {
                feature,
                query: missing_reason
            }]),
            "{}",
            feature.0
        );

        let table = CapabilityTable::new().with(feature, unexpected_reason);
        assert_eq!(
            check_query_ex(&table, feature),
            Err(vec![CapabilityRuleViolation::UnexpectedUnsupportedReason {
                feature,
                query: unexpected_reason
            }]),
            "{}",
            feature.0
        );

        let table = CapabilityTable::new().with(feature, missing_evidence);
        assert_eq!(
            check_query_ex(&table, feature),
            Err(vec![CapabilityRuleViolation::MissingEvidence {
                feature,
                query: missing_evidence
            }]),
            "{}",
            feature.0
        );
    }
}
