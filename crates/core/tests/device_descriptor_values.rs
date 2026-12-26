//! device の記述子の型と値の検査を、公開のパスだけで確かめる（TASK-1422 のポインタ）。

use fandhe_silicon_core::capability::{CapabilityLevel, FeatureId};
use fandhe_silicon_core::capability_requirement::Requirement;
use fandhe_silicon_core::device_descriptor::{
    DeviceDescriptor, ExperimentalFeatures, MemoryHints, RequiredLimitValue, Trace,
    check_experimental_use, is_experimental_feature,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS;
use fandhe_silicon_core::value_key::LIMIT_MAX_BUFFER_SIZE;

const LEVELS: [CapabilityLevel; 8] = [
    CapabilityLevel::S0,
    CapabilityLevel::S1,
    CapabilityLevel::S2,
    CapabilityLevel::S3,
    CapabilityLevel::S4,
    CapabilityLevel::S5,
    CapabilityLevel::S6,
    CapabilityLevel::Unsupported,
];

const PLAIN: FeatureId = FeatureId("feature:test-plain");
const EXPERIMENTAL: FeatureId = FeatureId("feature:EXPERIMENTAL_TEST");

fn req(feature: FeatureId, required: CapabilityLevel) -> Requirement {
    Requirement { feature, required }
}

fn message(result: Result<(), ContractError>) -> String {
    match result {
        Err(ContractError::InvalidArgument(s)) => s,
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}

#[test]
fn the_default_declares_nothing_and_passes() {
    let desc = DeviceDescriptor::default();
    assert!(desc.required_features.is_empty());
    assert!(desc.required_limits.is_empty());
    assert_eq!(desc.experimental_features, ExperimentalFeatures::disabled());
    assert_eq!(desc.memory_hints, MemoryHints::Performance);
    assert_eq!(desc.trace, Trace::Off);
    assert!(!desc.pageable_device_memory);
    assert_eq!(desc.check_values(), Ok(()));
}

#[test]
fn declarations_keep_their_order_and_duplicates() {
    let mut desc = DeviceDescriptor::default();
    let features = [
        req(FeatureId("cap:B"), CapabilityLevel::S2),
        req(FeatureId("feature:A"), CapabilityLevel::S1),
        req(FeatureId("cap:B"), CapabilityLevel::S1),
    ];
    desc.required_features.extend(features);
    let limits = [
        (LIMIT_MAX_BUFFER_SIZE, RequiredLimitValue::Integer(2)),
        (LIMIT_MAX_BUFFER_SIZE, RequiredLimitValue::Integer(1)),
    ];
    desc.required_limits.extend(limits);
    assert_eq!(desc.required_features, features);
    assert_eq!(desc.required_limits, limits);
    assert_eq!(desc.check_values(), Ok(()));
    assert_eq!(desc.clone(), desc);
}

#[test]
fn every_level_is_accepted_or_rejected_by_one_rule() {
    for level in LEVELS {
        let mut desc = DeviceDescriptor::default();
        desc.required_features.push(req(PLAIN, level));
        let allowed = !matches!(level, CapabilityLevel::S0 | CapabilityLevel::Unsupported);
        assert_eq!(desc.check_values().is_ok(), allowed, "{level:?}");
        if !allowed {
            assert!(message(desc.check_values()).contains(PLAIN.0));
        }
    }
}

#[test]
fn the_manual_range_needs_a_positive_minimum_not_above_the_maximum() {
    let edges = [0, 1, 2, u64::MAX - 1, u64::MAX];
    for min in edges {
        for max in edges {
            let mut desc = DeviceDescriptor::default();
            desc.memory_hints = MemoryHints::Manual {
                min_block_bytes: min,
                max_block_bytes: max,
            };
            assert_eq!(
                desc.check_values().is_ok(),
                min > 0 && min <= max,
                "min={min} max={max}"
            );
        }
    }
    for hint in [MemoryHints::Performance, MemoryHints::MemoryUsage] {
        let mut desc = DeviceDescriptor::default();
        desc.memory_hints = hint;
        assert_eq!(desc.check_values(), Ok(()));
    }
}

#[test]
fn experimental_keys_are_told_apart_by_their_prefix() {
    let listed: Vec<_> = FEATURE_QUERY_KEYS
        .iter()
        .filter(|k| k.0.contains("EXPERIMENTAL"))
        .collect();
    assert!(!listed.is_empty());
    for key in FEATURE_QUERY_KEYS {
        assert_eq!(
            is_experimental_feature(*key),
            key.0.contains("EXPERIMENTAL"),
            "{}",
            key.0
        );
    }
    assert!(!is_experimental_feature(FeatureId("cap:EXPERIMENTAL_X")));
    assert!(!is_experimental_feature(FeatureId(
        "feature:experimental_x"
    )));
    assert!(!is_experimental_feature(FeatureId("")));
}

#[test]
fn consent_decides_only_the_experimental_requirements() {
    for (list, needs_consent) in [
        (vec![], false),
        (vec![req(PLAIN, CapabilityLevel::S1)], false),
        (vec![req(EXPERIMENTAL, CapabilityLevel::S1)], true),
        (
            vec![
                req(PLAIN, CapabilityLevel::S1),
                req(EXPERIMENTAL, CapabilityLevel::S6),
            ],
            true,
        ),
    ] {
        let without = check_experimental_use(ExperimentalFeatures::disabled(), &list);
        assert_eq!(without.is_err(), needs_consent, "{list:?}");
        if needs_consent {
            assert!(message(without).contains(EXPERIMENTAL.0));
        }
        assert_eq!(
            check_experimental_use(ExperimentalFeatures::enabled(), &list),
            Ok(())
        );

        let mut desc = DeviceDescriptor::default();
        desc.required_features = list;
        assert_eq!(desc.check_values().is_err(), needs_consent);
        desc.experimental_features = ExperimentalFeatures::enabled();
        assert_eq!(desc.check_values(), Ok(()));
    }
}

#[test]
fn the_first_mistake_is_consent_then_level_then_range() {
    let mut desc = DeviceDescriptor::default();
    desc.required_features = vec![
        req(PLAIN, CapabilityLevel::S0),
        req(EXPERIMENTAL, CapabilityLevel::S1),
    ];
    desc.memory_hints = MemoryHints::Manual {
        min_block_bytes: 0,
        max_block_bytes: 0,
    };
    assert!(message(desc.check_values()).contains("consent"));
    desc.experimental_features = ExperimentalFeatures::enabled();
    assert!(message(desc.check_values()).contains("level"));
    desc.required_features.remove(0);
    assert!(message(desc.check_values()).contains("block range"));
    desc.memory_hints = MemoryHints::MemoryUsage;
    assert_eq!(desc.check_values(), Ok(()));
}
