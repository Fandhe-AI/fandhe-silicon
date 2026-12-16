//! 範囲外のアクセスの保証の鍵の形・値の規則・有効な階・階の型を、公開のパスだけで確かめる
//! （TASK-1586 のポインタ）。
//!
//! 鍵の文字列と問合せの値の期待はリテラルで書く。有効な階の期待は、4 つの入力に強い値が
//! あるかどうかから試験の中で求める。階の型の `#[non_exhaustive]` は、
//! `#![deny(unreachable_patterns)]` のもとで全値を並べた後に `_` の腕を置いて固定する。
//! 属性が外れると `_` が到達不能になってコンパイルが落ちる。

#![deny(unreachable_patterns)]

use std::collections::HashSet;

use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, CapabilityQuery, FeatureId};
use fandhe_silicon_core::capability_rule::{CapabilityTable, check_query_ex};
use fandhe_silicon_core::capability_table::{FeatureRow, UNLISTED_FEATURE_QUERY, query_from_table};
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS;
use fandhe_silicon_core::out_of_bounds_access::{
    BufferOutOfBoundsTier, ImageOutOfBoundsTier, OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED,
    OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO, OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING,
    OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO, OUT_OF_BOUNDS_ACCESS_KEYS, OUT_OF_BOUNDS_ACCESS_PER_PIPELINE,
    OutOfBoundsAccessRuleViolation, OutOfBoundsTierInputs, OutOfBoundsTiers,
    check_out_of_bounds_access_rules,
};

const S2_ROW: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S2,
    unsupported_reason: None,
    evidence: None,
};
const UNSUPPORTED_ROW: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::NotSupported),
    evidence: None,
};
const S0_ROW: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S0,
    unsupported_reason: None,
    evidence: None,
};

const BUFFER_TIERS: [BufferOutOfBoundsTier; 2] = [
    BufferOutOfBoundsTier::Baseline,
    BufferOutOfBoundsTier::ZeroOrDiscard,
];
const IMAGE_TIERS: [ImageOutOfBoundsTier; 2] = [
    ImageOutOfBoundsTier::Baseline,
    ImageOutOfBoundsTier::ZeroRead,
];
const STRONG: OutOfBoundsTiers = OutOfBoundsTiers {
    buffer: BufferOutOfBoundsTier::ZeroOrDiscard,
    image: ImageOutOfBoundsTier::ZeroRead,
};

/// 2 つの軸の値の 4 組。
fn all_tiers() -> Vec<OutOfBoundsTiers> {
    let mut out = Vec::new();
    for buffer in BUFFER_TIERS {
        for image in IMAGE_TIERS {
            out.push(OutOfBoundsTiers { buffer, image });
        }
    }
    out
}

/// バッファの閉じ込めと 0 の 2 鍵だけを置いた表。
fn buffer_rows(contained: CapabilityQuery, zero: CapabilityQuery) -> CapabilityTable {
    CapabilityTable::new()
        .with_default(UNLISTED_FEATURE_QUERY)
        .with(OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED, contained)
        .with(OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO, zero)
}

// ERR-87
#[test]
fn keys_are_five_distinct_strings_outside_the_feature_list() {
    let names: Vec<&str> = OUT_OF_BOUNDS_ACCESS_KEYS.iter().map(|k| k.0).collect();
    assert_eq!(
        names,
        [
            "cap:OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED",
            "cap:OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO",
            "cap:OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO",
            "cap:OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING",
            "cap:OUT_OF_BOUNDS_ACCESS_PER_PIPELINE",
        ]
    );
    assert_eq!(
        OUT_OF_BOUNDS_ACCESS_KEYS,
        [
            OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED,
            OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO,
            OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO,
            OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING,
            OUT_OF_BOUNDS_ACCESS_PER_PIPELINE,
        ]
    );
    assert_eq!(names.iter().collect::<HashSet<_>>().len(), 5);
    assert!(
        names
            .iter()
            .all(|n| n.starts_with("cap:OUT_OF_BOUNDS_ACCESS_"))
    );
    assert_eq!(FEATURE_QUERY_KEYS.len(), 79);
    assert!(FEATURE_QUERY_KEYS.iter().all(|key| !names.contains(&key.0)));
}

// ERR-87
#[test]
fn each_key_returns_the_table_value_unchanged() {
    for &key in OUT_OF_BOUNDS_ACCESS_KEYS {
        for value in [S2_ROW, UNSUPPORTED_ROW, S0_ROW] {
            let table = CapabilityTable::new()
                .with_default(UNLISTED_FEATURE_QUERY)
                .with(key, value);
            assert_eq!(table.query_ex(key), value);
            assert_eq!(table.query(key), value.level);
            assert_eq!(check_query_ex(&table, key), Ok(value));
            // ほかの鍵へは漏れない。
            for &other in OUT_OF_BOUNDS_ACCESS_KEYS.iter().filter(|k| **k != key) {
                assert_eq!(table.query_ex(other), UNLISTED_FEATURE_QUERY);
            }
        }
    }
}

// ERR-87
#[test]
fn key_without_a_row_returns_the_unlisted_value() {
    static ROWS: [FeatureRow<CapabilityQuery>; 1] = [FeatureRow {
        feature: OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED,
        rule: S2_ROW,
        source: "test",
    }];
    let ask = |key: FeatureId| query_from_table(&ROWS, key, |rule| *rule);
    assert_eq!(ask(OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED), S2_ROW);
    for &key in &OUT_OF_BOUNDS_ACCESS_KEYS[1..] {
        let value = ask(key);
        assert_eq!(value, UNLISTED_FEATURE_QUERY);
        assert_eq!(value.level, CapabilityLevel::Unsupported);
        assert_eq!(
            value.unsupported_reason,
            Some(UnsupportedReason::UnknownFeature)
        );
    }
}

// ERR-87
#[test]
fn buffer_zero_at_s2_needs_contained_at_s2() {
    for contained in [UNSUPPORTED_ROW, S0_ROW] {
        assert_eq!(
            check_out_of_bounds_access_rules(&buffer_rows(contained, S2_ROW)),
            Err(vec![
                OutOfBoundsAccessRuleViolation::BufferZeroWithoutContained {
                    contained: contained.level,
                }
            ])
        );
    }
    for contained in [S2_ROW, UNSUPPORTED_ROW, S0_ROW] {
        for zero in [UNSUPPORTED_ROW, S0_ROW] {
            assert_eq!(
                check_out_of_bounds_access_rules(&buffer_rows(contained, zero)),
                Ok(())
            );
        }
    }
    assert_eq!(
        check_out_of_bounds_access_rules(&buffer_rows(S2_ROW, S2_ROW)),
        Ok(())
    );
}

// ERR-87
#[test]
fn effective_tier_is_the_strongest_of_all_input_combinations() {
    let mut cases = 0;
    for device_default in all_tiers() {
        for declared in all_tiers() {
            for pipeline_floor in all_tiers() {
                for stage_floor in all_tiers() {
                    let all = [device_default, declared, pipeline_floor, stage_floor];
                    let buffer = if all
                        .iter()
                        .any(|t| t.buffer == BufferOutOfBoundsTier::ZeroOrDiscard)
                    {
                        BufferOutOfBoundsTier::ZeroOrDiscard
                    } else {
                        BufferOutOfBoundsTier::Baseline
                    };
                    let image = if all
                        .iter()
                        .any(|t| t.image == ImageOutOfBoundsTier::ZeroRead)
                    {
                        ImageOutOfBoundsTier::ZeroRead
                    } else {
                        ImageOutOfBoundsTier::Baseline
                    };
                    let inputs = OutOfBoundsTierInputs {
                        device_default,
                        declared,
                        pipeline_floor,
                        stage_floor,
                    };
                    let effective = inputs.effective();
                    assert_eq!(effective, OutOfBoundsTiers { buffer, image }, "{inputs:?}");
                    // どの入力よりも弱くならない。
                    for t in all {
                        assert!(effective.buffer.is_at_least(t.buffer), "{inputs:?}");
                        assert!(effective.image.is_at_least(t.image), "{inputs:?}");
                    }
                    cases += 1;
                }
            }
        }
    }
    assert_eq!(cases, 256);
}

// ERR-87
#[test]
fn baseline_floors_do_not_weaken_the_declared_tier() {
    for declared in all_tiers() {
        let inputs = OutOfBoundsTierInputs {
            device_default: OutOfBoundsTiers::BASELINE,
            declared,
            pipeline_floor: OutOfBoundsTiers::BASELINE,
            stage_floor: OutOfBoundsTiers::BASELINE,
        };
        assert_eq!(inputs.effective(), declared);
        assert!(inputs.requirements().is_empty());
    }
}

// ERR-87
#[test]
fn tier_inputs_have_only_four_tier_fields() {
    // `..` なしの分解なので、欄が増えるとコンパイルが落ちる。
    let OutOfBoundsTierInputs {
        device_default,
        declared,
        pipeline_floor,
        stage_floor,
    } = OutOfBoundsTierInputs {
        device_default: STRONG,
        declared: STRONG,
        pipeline_floor: STRONG,
        stage_floor: STRONG,
    };
    let fields: [OutOfBoundsTiers; 4] = [device_default, declared, pipeline_floor, stage_floor];
    assert_eq!(fields, [STRONG; 4]);
    let effective: fn(OutOfBoundsTierInputs) -> OutOfBoundsTiers = OutOfBoundsTierInputs::effective;
    assert_eq!(
        effective(OutOfBoundsTierInputs {
            device_default,
            declared,
            pipeline_floor,
            stage_floor,
        }),
        STRONG
    );
}

// ERR-87
#[test]
fn buffer_tier_is_ordered_and_stays_non_exhaustive() {
    fn label(v: BufferOutOfBoundsTier) -> &'static str {
        match v {
            BufferOutOfBoundsTier::Baseline => "Baseline",
            BufferOutOfBoundsTier::ZeroOrDiscard => "ZeroOrDiscard",
            _ => "other",
        }
    }
    let mut tiers = [
        BufferOutOfBoundsTier::ZeroOrDiscard,
        BufferOutOfBoundsTier::Baseline,
    ];
    tiers.sort();
    assert_eq!(tiers.map(label), ["Baseline", "ZeroOrDiscard"]);
    assert!(BufferOutOfBoundsTier::Baseline < BufferOutOfBoundsTier::ZeroOrDiscard);
}

// ERR-87
#[test]
fn image_tier_is_ordered_and_stays_non_exhaustive() {
    fn label(v: ImageOutOfBoundsTier) -> &'static str {
        match v {
            ImageOutOfBoundsTier::Baseline => "Baseline",
            ImageOutOfBoundsTier::ZeroRead => "ZeroRead",
            _ => "other",
        }
    }
    let mut tiers = [
        ImageOutOfBoundsTier::ZeroRead,
        ImageOutOfBoundsTier::Baseline,
    ];
    tiers.sort();
    assert_eq!(tiers.map(label), ["Baseline", "ZeroRead"]);
    assert!(ImageOutOfBoundsTier::Baseline < ImageOutOfBoundsTier::ZeroRead);
}
