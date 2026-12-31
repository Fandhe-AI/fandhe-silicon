//! device の記述子の申告を能力の問合せに当てる検査を、公開のパスだけで確かめる（TASK-1422 のポインタ）。

use fandhe_silicon_core::capability::{
    Capabilities, CapabilityEvidence, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::capability_requirement::Requirement;
use fandhe_silicon_core::device_descriptor::{DeviceDescriptor, RequiredLimitValue};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::limit_value::{
    __BACKEND_ARRAY_LAYOUT_CONSTRAINTS, LimitValue, LimitValueQuery, XLIMIT_MAX_POINT_SIZE,
    XLIMIT_SUBGROUP_MIN_SIZE, XLIMIT_VALUE_KEYS,
};
use fandhe_silicon_core::memory::PAGEABLE_DEVICE_MEMORY;
use fandhe_silicon_core::value_key::{
    LIMIT_MAX_BIND_GROUPS, LIMIT_MAX_BUFFER_SIZE, LIMIT_VALUE_KEYS, ValueKey,
};
use std::cell::RefCell;

use CapabilityLevel::{S0, S1, S2, S3, S4, S5, S6, Unsupported};

const LEVELS: [CapabilityLevel; 8] = [S0, S1, S2, S3, S4, S5, S6, Unsupported];
const A: FeatureId = FeatureId("feature:test-a");
const B: FeatureId = FeatureId("cap:TEST_B");

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 7,
    max_dispatch_dims: [1, 2, 3],
    max_texture_size: 5,
};

/// 表の値を返し、問合せの順を記録する adapter の代わり。
#[derive(Default)]
struct Adapter {
    levels: Vec<(FeatureId, CapabilityLevel)>,
    values: Vec<(ValueKey, LimitValueQuery)>,
    calls: RefCell<Vec<&'static str>>,
}

impl Capabilities for Adapter {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.calls.borrow_mut().push(feature.0);
        self.levels
            .iter()
            .find(|(f, _)| *f == feature)
            .map_or(Unsupported, |(_, l)| *l)
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }

    fn query_value(&self, key: ValueKey) -> LimitValueQuery {
        self.calls.borrow_mut().push(key.0);
        self.values.iter().find(|(k, _)| *k == key).map_or(
            LimitValueQuery::unsupported(UnsupportedReason::UnknownFeature, None),
            |(_, v)| *v,
        )
    }
}

fn value_at(level: CapabilityLevel, value: LimitValue) -> LimitValueQuery {
    LimitValueQuery::with_value(level, Some(CapabilityEvidence::RuntimeApi), value)
        .expect("a value at S1 to S6")
}

fn with_values(values: &[(ValueKey, LimitValue)]) -> Adapter {
    Adapter {
        values: values.iter().map(|(k, v)| (*k, value_at(S2, *v))).collect(),
        ..Adapter::default()
    }
}

fn features(list: &[(FeatureId, CapabilityLevel)]) -> DeviceDescriptor {
    let mut desc = DeviceDescriptor::default();
    desc.required_features = list
        .iter()
        .map(|&(feature, required)| Requirement { feature, required })
        .collect();
    desc
}

fn limits(list: &[(ValueKey, RequiredLimitValue)]) -> DeviceDescriptor {
    let mut desc = DeviceDescriptor::default();
    desc.required_limits = list.to_vec();
    desc
}

fn insufficient(limit: ValueKey, required: u64, actual: Option<u64>) -> Result<(), ContractError> {
    Err(ContractError::LimitInsufficient {
        limit,
        required,
        actual,
    })
}

fn rank(level: CapabilityLevel) -> Option<usize> {
    [S1, S2, S3, S4, S5, S6].iter().position(|l| *l == level)
}

#[test]
fn an_empty_descriptor_passes_without_asking() {
    let adapter = Adapter::default();
    assert_eq!(
        DeviceDescriptor::default().check_requirements(&adapter),
        Ok(())
    );
    assert!(adapter.calls.borrow().is_empty());
}

#[test]
fn every_pair_of_levels_follows_the_order_from_s1_to_s6() {
    for actual in LEVELS {
        for required in [S1, S2, S3, S4, S5, S6] {
            let adapter = Adapter {
                levels: vec![(A, actual)],
                ..Adapter::default()
            };
            let met = rank(actual).is_some_and(|a| Some(a) >= rank(required));
            let want = if met {
                Ok(())
            } else {
                Err(ContractError::CapabilityInsufficient {
                    feature: A,
                    required,
                    actual,
                })
            };
            assert_eq!(
                features(&[(A, required)]).check_requirements(&adapter),
                want
            );
            assert_eq!(adapter.query(A), actual);
        }
    }
}

#[test]
fn every_listed_limit_is_compared_in_its_own_direction() {
    let mut smaller = Vec::new();
    for key in LIMIT_VALUE_KEYS.iter().chain(XLIMIT_VALUE_KEYS) {
        let adapter = with_values(&[(*key, LimitValue::Integer(16))]);
        let at = |v| limits(&[(*key, RequiredLimitValue::Integer(v))]).check_requirements(&adapter);
        if *key == XLIMIT_SUBGROUP_MIN_SIZE {
            for v in [0, 16, u64::MAX] {
                assert!(matches!(at(v), Err(ContractError::InvalidArgument(_))));
            }
            continue;
        }
        assert_eq!(at(16), Ok(()), "{}", key.0);
        match (at(15), at(17)) {
            (Ok(()), high) => assert_eq!(high, insufficient(*key, 17, Some(16)), "{}", key.0),
            (low, Ok(())) => {
                assert_eq!(low, insufficient(*key, 15, Some(16)), "{}", key.0);
                smaller.push(key.0);
            }
            other => panic!("{}: {other:?}", key.0),
        }
    }
    smaller.sort_unstable();
    assert_eq!(
        smaller,
        [
            "limit:min_storage_buffer_offset_alignment",
            "limit:min_uniform_buffer_offset_alignment",
            "xlimit:min_intersection_function_buffer_alignment",
            "xlimit:min_intersection_function_stride_alignment",
            "xlimit:min_map_offset_alignment",
            "xlimit:min_texture_to_buffer_copy_alignment",
        ]
    );
}

#[test]
fn an_extent_is_compared_by_width_then_height() {
    const KEY: ValueKey = ValueKey("xlimit:max_tile_extent_samples_1");
    let adapter = with_values(&[(
        KEY,
        LimitValue::Extent {
            width: 32,
            height: 16,
        },
    )]);
    for (width, height, want) in [
        (32, 16, Ok(())),
        (0, 0, Ok(())),
        (33, 16, insufficient(KEY, 33, Some(32))),
        (32, 17, insufficient(KEY, 17, Some(16))),
        (33, 17, insufficient(KEY, 33, Some(32))),
    ] {
        let desc = limits(&[(KEY, RequiredLimitValue::Extent { width, height })]);
        assert_eq!(desc.check_requirements(&adapter), want, "{width}x{height}");
    }
}

#[test]
fn a_limit_without_a_value_is_insufficient() {
    let missing = [
        LimitValueQuery::capture_failed(),
        LimitValueQuery::unsupported(UnsupportedReason::NoApi, None),
    ];
    for query in missing {
        let adapter = Adapter {
            values: vec![(LIMIT_MAX_BUFFER_SIZE, query)],
            ..Adapter::default()
        };
        assert_eq!(
            limits(&[(LIMIT_MAX_BUFFER_SIZE, RequiredLimitValue::Integer(0))])
                .check_requirements(&adapter),
            insufficient(LIMIT_MAX_BUFFER_SIZE, 0, None)
        );
    }
    let unlisted = ValueKey("limit:not_listed");
    assert_eq!(
        limits(&[(
            unlisted,
            RequiredLimitValue::Extent {
                width: 3,
                height: 4
            }
        )])
        .check_requirements(&Adapter::default()),
        insufficient(unlisted, 3, None)
    );
}

#[test]
fn every_level_with_a_value_is_compared() {
    for level in [S1, S2, S3, S4, S5, S6] {
        let adapter = Adapter {
            values: vec![(
                LIMIT_MAX_BUFFER_SIZE,
                value_at(level, LimitValue::Integer(4)),
            )],
            ..Adapter::default()
        };
        let at = |v| {
            limits(&[(LIMIT_MAX_BUFFER_SIZE, RequiredLimitValue::Integer(v))])
                .check_requirements(&adapter)
        };
        assert_eq!(at(4), Ok(()), "{level:?}");
        assert_eq!(at(5), insufficient(LIMIT_MAX_BUFFER_SIZE, 5, Some(4)));
    }
}

#[test]
fn shapes_must_match_unless_the_limit_is_unlimited() {
    let integer = RequiredLimitValue::Integer(1);
    let extent = RequiredLimitValue::Extent {
        width: 1,
        height: 1,
    };
    let key = XLIMIT_MAX_POINT_SIZE;
    let actual_extent = LimitValue::Extent {
        width: 9,
        height: 9,
    };
    let array_layout = LimitValue::ArrayLayout(__BACKEND_ARRAY_LAYOUT_CONSTRAINTS[0].1);
    for (actual, required, ok) in [
        (LimitValue::Integer(9), integer, true),
        (LimitValue::Integer(9), extent, false),
        (actual_extent, extent, true),
        (actual_extent, integer, false),
        (LimitValue::Float(9.0), integer, false),
        (LimitValue::Float(9.0), extent, false),
        (LimitValue::Unlimited, integer, true),
        (LimitValue::Unlimited, extent, true),
        (array_layout, integer, false),
        (array_layout, extent, false),
    ] {
        let result = limits(&[(key, required)]).check_requirements(&with_values(&[(key, actual)]));
        if ok {
            assert_eq!(result, Ok(()), "{actual:?} {required:?}");
        } else {
            assert!(
                matches!(result, Err(ContractError::InvalidArgument(_))),
                "{actual:?} {required:?}: {result:?}"
            );
        }
    }
}

#[test]
fn features_come_before_limits_and_the_first_failure_stops() {
    let adapter = Adapter {
        levels: vec![(A, S2), (B, S1)],
        values: vec![(LIMIT_MAX_BIND_GROUPS, value_at(S2, LimitValue::Integer(4)))],
        ..Adapter::default()
    };
    let mut desc = features(&[(A, S1), (B, S2)]);
    desc.required_limits = vec![
        (LIMIT_MAX_BIND_GROUPS, RequiredLimitValue::Integer(3)),
        (LIMIT_MAX_BIND_GROUPS, RequiredLimitValue::Integer(5)),
        (LIMIT_MAX_BUFFER_SIZE, RequiredLimitValue::Integer(1)),
    ];
    assert_eq!(
        desc.check_requirements(&adapter),
        Err(ContractError::CapabilityInsufficient {
            feature: B,
            required: S2,
            actual: S1,
        })
    );
    assert_eq!(adapter.calls.take(), [A.0, B.0]);

    desc.required_features[1].required = S1;
    assert_eq!(
        desc.check_requirements(&adapter),
        insufficient(LIMIT_MAX_BIND_GROUPS, 5, Some(4))
    );
    assert_eq!(
        adapter.calls.take(),
        [A.0, B.0, LIMIT_MAX_BIND_GROUPS.0, LIMIT_MAX_BIND_GROUPS.0]
    );
    assert_eq!(adapter.limits(), &LIMITS);
}

#[test]
fn a_device_behind_dyn_can_be_checked() {
    let adapter = with_values(&[(LIMIT_MAX_BIND_GROUPS, LimitValue::Integer(4))]);
    let caps: &dyn Capabilities = &adapter;
    let desc = limits(&[(LIMIT_MAX_BIND_GROUPS, RequiredLimitValue::Integer(4))]);
    assert_eq!(desc.check_requirements(caps), Ok(()));
}

fn pageable() -> DeviceDescriptor {
    let mut desc = DeviceDescriptor::default();
    desc.pageable_device_memory = true;
    desc
}

#[test]
fn pageable_memory_needs_a_queried_level_when_it_is_requested() {
    for actual in LEVELS {
        let adapter = Adapter {
            levels: vec![(PAGEABLE_DEVICE_MEMORY, actual)],
            ..Adapter::default()
        };
        let want = if matches!(actual, S0 | S1 | Unsupported) {
            Err(ContractError::CapabilityInsufficient {
                feature: PAGEABLE_DEVICE_MEMORY,
                required: S2,
                actual,
            })
        } else {
            Ok(())
        };
        assert_eq!(pageable().check_requirements(&adapter), want, "{actual:?}");
        assert_eq!(adapter.calls.take(), [PAGEABLE_DEVICE_MEMORY.0]);
        assert_eq!(
            DeviceDescriptor::default().check_requirements(&adapter),
            Ok(())
        );
        assert!(adapter.calls.take().is_empty());
    }
}

#[test]
fn pageable_memory_is_checked_after_the_features_and_the_limits() {
    let adapter = Adapter {
        levels: vec![(A, S2)],
        values: vec![(LIMIT_MAX_BIND_GROUPS, value_at(S2, LimitValue::Integer(4)))],
        ..Adapter::default()
    };
    let mut desc = pageable();
    desc.required_features = vec![Requirement {
        feature: A,
        required: S3,
    }];
    desc.required_limits = vec![(LIMIT_MAX_BIND_GROUPS, RequiredLimitValue::Integer(5))];
    assert_eq!(
        desc.check_requirements(&adapter),
        Err(ContractError::CapabilityInsufficient {
            feature: A,
            required: S3,
            actual: S2,
        })
    );
    desc.required_features[0].required = S2;
    assert_eq!(
        desc.check_requirements(&adapter),
        insufficient(LIMIT_MAX_BIND_GROUPS, 5, Some(4))
    );
    adapter.calls.take();
    desc.required_limits[0].1 = RequiredLimitValue::Integer(4);
    assert_eq!(
        desc.check_requirements(&adapter),
        Err(ContractError::CapabilityInsufficient {
            feature: PAGEABLE_DEVICE_MEMORY,
            required: S2,
            actual: Unsupported,
        })
    );
    assert_eq!(
        adapter.calls.take(),
        [A.0, LIMIT_MAX_BIND_GROUPS.0, PAGEABLE_DEVICE_MEMORY.0]
    );
}

#[test]
fn listing_the_pageable_key_does_not_request_pageable_memory() {
    let desc = features(&[(PAGEABLE_DEVICE_MEMORY, S2)]);
    assert!(!desc.pageable_device_memory);
    let adapter = Adapter {
        levels: vec![(PAGEABLE_DEVICE_MEMORY, S2)],
        ..Adapter::default()
    };
    assert_eq!(desc.check_requirements(&adapter), Ok(()));
    assert_eq!(adapter.calls.take(), [PAGEABLE_DEVICE_MEMORY.0]);
}
