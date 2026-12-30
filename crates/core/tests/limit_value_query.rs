//! 段階と値の組の型の組み立てと読み出しの規則を、外の crate から公開のパスだけで確かめる公開テスト（TASK-2543）。

use fandhe_silicon_core::capability::{CapabilityEvidence, CapabilityLevel, CapabilityQuery};
use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::limit_value::{
    __BACKEND_ARRAY_LAYOUT_CONSTRAINTS, LimitValue, LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY,
};

#[test]
fn with_value_level_and_evidence_rules() {
    // (段階, 根拠なしで通るか, 根拠ありで通るか)
    let table = [
        (CapabilityLevel::S0, false, false),
        (CapabilityLevel::S1, true, true),
        (CapabilityLevel::S2, true, true),
        (CapabilityLevel::S3, false, true),
        (CapabilityLevel::S4, false, true),
        (CapabilityLevel::S5, false, true),
        (CapabilityLevel::S6, false, true),
        (CapabilityLevel::Unsupported, false, false),
    ];
    for (level, without, with) in table {
        for (evidence, expect_ok) in [
            (None, without),
            (Some(CapabilityEvidence::RuntimeApi), with),
        ] {
            let r = LimitValueQuery::with_value(level, evidence, LimitValue::Integer(1));
            if expect_ok {
                let q = r.expect("組み立てが通る");
                assert_eq!(q.level(), level);
                assert_eq!(q.evidence(), evidence);
            } else {
                assert!(
                    matches!(r, Err(ContractError::InvalidArgument(_))),
                    "{level:?} {evidence:?}"
                );
            }
        }
    }
}

#[test]
fn with_value_rejects_non_finite_float() {
    for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let r = LimitValueQuery::with_value(CapabilityLevel::S1, None, LimitValue::Float(v));
        assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{v}");
    }
    for v in [-1.0_f32, 0.0, 14.0] {
        let q = LimitValueQuery::with_value(CapabilityLevel::S1, None, LimitValue::Float(v))
            .expect("有限の値は通る");
        assert_eq!(q.value(), Some(LimitValue::Float(v)));
    }
}

#[test]
fn with_value_keeps_every_form() {
    let values = [
        LimitValue::Integer(7),
        LimitValue::Extent {
            width: 2,
            height: 3,
        },
        LimitValue::Float(0.5),
        LimitValue::Unlimited,
        LimitValue::Integer(0),
        LimitValue::Integer(u64::MAX),
        LimitValue::Extent {
            width: 0,
            height: 0,
        },
        LimitValue::ArrayLayout(__BACKEND_ARRAY_LAYOUT_CONSTRAINTS[0].1),
    ];
    for v in values {
        let q = LimitValueQuery::with_value(CapabilityLevel::S1, None, v).expect("通る");
        assert_eq!(q.value(), Some(v));
        assert_eq!(q.unsupported_reason(), None);
    }
    let q = LimitValueQuery::with_value(CapabilityLevel::S1, None, LimitValue::Unlimited)
        .expect("通る");
    assert_ne!(q.value(), Some(LimitValue::Integer(u64::MAX)));
}

// COVL-278
#[test]
fn unsupported_and_capture_failed_carry_no_value() {
    for (reason, evidence) in [
        (UnsupportedReason::NotSupported, None),
        (
            UnsupportedReason::UnknownFeature,
            Some(CapabilityEvidence::StaticVendorTable),
        ),
    ] {
        let q = LimitValueQuery::unsupported(reason, evidence);
        assert_eq!(q.level(), CapabilityLevel::Unsupported);
        assert_eq!(q.unsupported_reason(), Some(reason));
        assert_eq!(q.evidence(), evidence);
        assert_eq!(q.value(), None);
    }
    let q = LimitValueQuery::capture_failed();
    assert_eq!(q.level(), CapabilityLevel::S0);
    assert_eq!(q.unsupported_reason(), None);
    assert_eq!(q.evidence(), None);
    assert_eq!(q.value(), None);
}

#[test]
fn query_matches_the_three_parts() {
    let mut all = vec![
        LimitValueQuery::with_value(CapabilityLevel::S1, None, LimitValue::Integer(3))
            .expect("通る"),
        LimitValueQuery::with_value(
            CapabilityLevel::S4,
            Some(CapabilityEvidence::RuntimeApi),
            LimitValue::Unlimited,
        )
        .expect("通る"),
        LimitValueQuery::unsupported(UnsupportedReason::NotSupported, None),
        LimitValueQuery::unsupported(
            UnsupportedReason::UnknownFeature,
            Some(CapabilityEvidence::StaticVendorTable),
        ),
        LimitValueQuery::capture_failed(),
    ];
    all.push(UNLISTED_LIMIT_VALUE_QUERY);
    for q in all {
        assert_eq!(
            q.query(),
            CapabilityQuery {
                level: q.level(),
                unsupported_reason: q.unsupported_reason(),
                evidence: q.evidence(),
            }
        );
    }
    assert_eq!(UNLISTED_LIMIT_VALUE_QUERY.query(), UNLISTED_FEATURE_QUERY);
}

#[test]
fn first_violation_wins() {
    let r = LimitValueQuery::with_value(CapabilityLevel::S3, None, LimitValue::Float(f32::NAN));
    let Err(ContractError::InvalidArgument(m)) = r else {
        panic!("InvalidArgument を期待");
    };
    assert!(
        m.starts_with("limit value: level S3 requires evidence"),
        "{m}"
    );
    assert!(!m.starts_with("limit value: float"), "{m}");
}
