//! `ViewMask` と検査の関数を外の crate から公開のパスだけで確かめる試験（TASK-2203）。

use std::collections::HashSet;

use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
use fandhe_silicon_core::capability_requirement::{Requirement, check_requirements};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::feature_key::{FEATURE_MULTIVIEW, FEATURE_SELECTIVE_MULTIVIEW};
use fandhe_silicon_core::graphics::{
    ViewMask, check_view_mask, check_view_mask_limit, check_view_mask_match, view_mask_requirements,
};

use CapabilityLevel::{S0, S1, S2, Unsupported};

const ZERO: &str = "view mask must not be zero";
const EXCEEDS: &str = "view mask exceeds the max view count";
const MISMATCH: &str = "view mask of the pipeline does not match the render pass";

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

/// 表にある鍵はその段階を、表に無い鍵は `Unsupported` を返す試験の中だけの実装。
struct Dev(Vec<(FeatureId, CapabilityLevel)>);

impl Capabilities for Dev {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.0
            .iter()
            .find(|(f, _)| *f == feature)
            .map_or(Unsupported, |(_, l)| *l)
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

/// `InvalidArgument` で、文言が `head` で始まることを照らす。
fn assert_rejected(r: Result<(), ContractError>, head: &str, case: &str) {
    match r {
        Err(ContractError::InvalidArgument(m)) => {
            assert!(m.starts_with(head), "{case}: message {m:?}");
        }
        other => panic!("{case}: expected InvalidArgument, got {other:?}"),
    }
}

/// 鍵ごとに違う段階を返す。
fn level_per_feature(feature: FeatureId) -> CapabilityLevel {
    match feature.0 {
        "feature:MULTIVIEW" => S1,
        "feature:SELECTIVE_MULTIVIEW" => S2,
        other => panic!("unexpected feature: {other}"),
    }
}

/// 拒否の結果から `InvalidArgument` の文言を取り出す。
fn rejected_message(r: Result<ViewMask, ContractError>) -> String {
    match r {
        Err(ContractError::InvalidArgument(m)) => m,
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}

// REND-103
#[test]
fn view_count_builds_full_masks() {
    for n in 1u32..=32 {
        let m = ViewMask::from_view_count(n).expect("count in range");
        assert_eq!(u64::from(m.bits()), (1u64 << n) - 1, "n = {n}");
        assert_eq!(m.view_count(), n, "n = {n}");
        assert_eq!(m.highest_view(), Some(n - 1), "n = {n}");
        assert!(m.is_full(), "n = {n}");
    }
}

// REND-103
#[test]
fn view_count_out_of_range_is_rejected() {
    for n in [0u32, 33, 64, u32::MAX] {
        let m = rejected_message(ViewMask::from_view_count(n));
        assert!(
            m.starts_with("view count must be in 1..=32"),
            "n = {n}: {m}"
        );
    }
}

// REND-106
#[test]
fn bits_are_kept_and_read() {
    let table: [(u32, u32, Option<u32>, bool); 5] = [
        (0, 0, None, false),
        (1, 1, Some(0), true),
        (0b101, 2, Some(2), false),
        (0x8000_0000, 1, Some(31), false),
        (u32::MAX, 32, Some(31), true),
    ];
    for (bits, count, highest, full) in table {
        let m = ViewMask::from_bits(bits);
        assert_eq!(m.bits(), bits);
        assert_eq!(m.view_count(), count, "bits = {bits:#b}");
        assert_eq!(m.highest_view(), highest, "bits = {bits:#b}");
        assert_eq!(m.is_full(), full, "bits = {bits:#b}");
    }
}

// REND-104
#[test]
fn masks_compare_by_bits() {
    let a = ViewMask::from_bits(3);
    let b = ViewMask::from_view_count(2).expect("count in range");
    assert_eq!(a, b);
    let set: HashSet<ViewMask> = [a, b].into_iter().collect();
    assert_eq!(set.len(), 1);
    assert_ne!(ViewMask::from_bits(0b011), ViewMask::from_bits(0b101));
}

// REND-103
#[test]
fn zero_mask_is_rejected() {
    assert_rejected(check_view_mask(ViewMask::from_bits(0)), ZERO, "0");
    for bits in [1u32, 0b101, u32::MAX] {
        assert_eq!(
            check_view_mask(ViewMask::from_bits(bits)),
            Ok(()),
            "{bits:#b}"
        );
    }
}

// REND-106
#[test]
fn requirements_for_full_and_selective() {
    let full = [FEATURE_MULTIVIEW];
    let selective = [FEATURE_MULTIVIEW, FEATURE_SELECTIVE_MULTIVIEW];
    let cases: [(u32, &[FeatureId]); 6] = [
        (1, &full),
        (0b11, &full),
        (u32::MAX, &full),
        (0b10, &selective),
        (0b101, &selective),
        (0x8000_0000, &selective),
    ];
    for (bits, keys) in cases {
        let reqs = view_mask_requirements(ViewMask::from_bits(bits), level_per_feature);
        let expected: Vec<Requirement> = keys
            .iter()
            .map(|k| Requirement {
                feature: *k,
                required: if k.0 == "feature:MULTIVIEW" { S1 } else { S2 },
            })
            .collect();
        assert_eq!(reqs, expected, "bits = {bits:#b}");
    }
}

// REND-105
#[test]
fn missing_features_are_reported_in_order() {
    let reqs = view_mask_requirements(ViewMask::from_bits(0b101), level_per_feature);
    for actual in [S0, Unsupported] {
        let order = [(FEATURE_MULTIVIEW, S1), (FEATURE_SELECTIVE_MULTIVIEW, S2)];
        let mut dev = Dev(order.iter().map(|(f, _)| (*f, actual)).collect());
        for (i, (feature, required)) in order.into_iter().enumerate() {
            assert_eq!(
                check_requirements(&dev, &reqs),
                Err(ContractError::CapabilityInsufficient {
                    feature,
                    required,
                    actual,
                })
            );
            dev.0[i].1 = required;
        }
        assert_eq!(check_requirements(&dev, &reqs), Ok(()));
    }
}

// REND-103
#[test]
fn limit_uses_the_highest_bit() {
    for bits in [0b1111u32, 0b1001, 0b1000] {
        assert_eq!(
            check_view_mask_limit(ViewMask::from_bits(bits), 4),
            Ok(()),
            "{bits:#b}"
        );
    }
    for bits in [0b1_0000u32, 0b1_0001] {
        assert_rejected(
            check_view_mask_limit(ViewMask::from_bits(bits), 4),
            EXCEEDS,
            &format!("{bits:#b}"),
        );
    }
    assert_eq!(
        check_view_mask_limit(ViewMask::from_bits(u32::MAX), 32),
        Ok(())
    );
    assert_rejected(
        check_view_mask_limit(ViewMask::from_bits(1), 0),
        EXCEEDS,
        "limit 0",
    );
    assert_rejected(
        check_view_mask_limit(ViewMask::from_bits(0), 4),
        ZERO,
        "zero mask",
    );
}

// REND-104
#[test]
fn limit_rule_is_the_same_for_any_limit() {
    for limit in 1u32..=32 {
        let full = ViewMask::from_view_count(limit).expect("count in range");
        assert_eq!(
            check_view_mask_limit(full, limit),
            Ok(()),
            "limit = {limit}"
        );
    }
    for limit in 1u32..=31 {
        let over = ViewMask::from_bits(1 << limit);
        assert_rejected(
            check_view_mask_limit(over, limit),
            EXCEEDS,
            &format!("limit = {limit}"),
        );
    }
}

// REND-106
#[test]
fn pipeline_and_pass_masks_must_match() {
    let m = |bits: u32| Some(ViewMask::from_bits(bits));
    assert_eq!(check_view_mask_match(None, None), Ok(()));
    for bits in [1u32, 0b101, u32::MAX] {
        assert_eq!(check_view_mask_match(m(bits), m(bits)), Ok(()), "{bits:#b}");
    }
    let rejected = [
        (m(1), None),
        (None, m(1)),
        (m(0b11), m(0b111)),
        (m(0b111), m(0b11)),
        (m(0b101), m(0b111)),
        (m(0b111), m(0b101)),
    ];
    for (p, q) in rejected {
        assert_rejected(
            check_view_mask_match(p, q),
            MISMATCH,
            &format!("{p:?} vs {q:?}"),
        );
    }
}
