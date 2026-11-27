//! 能力の要求の共通の関数（`capability_requirement` モジュール）を、外の crate から公開のパスだけで
//! 試験用の device と故障の差し込みのデコレータに当てる統合テスト（TASK-2961 のポインタ）。
//!
//! 試験用の device の問合せの値（作る操作の行の 2 つの鍵は `S2`、ほかは `Unsupported`）と、
//! デコレータが差し替えた値（`S0`・指定の段階）に対して、満たす要求が通ること、満たさない最初の 1 件が
//! `CapabilityInsufficient` の 3 つの欄で返ること、宣言の誤りが `InvalidArgument` で返ることを固定する。
//! 試験用の device と故障の差し込みのデコレータだけを使う。

use fandhe_silicon_core::capability::{
    API_DEVICE_CREATE_SAMPLER, API_DEVICE_CREATE_TEXTURE, BackendKind, Capabilities,
    CapabilityLevel, CapabilityQuery, FeatureId,
};
use fandhe_silicon_core::capability_requirement::{
    Requirement, RequirementRow, check_requirements, merge_requirements, requirements_from_table,
    satisfies,
};
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, FailureClass};
use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};
use fandhe_silicon_core::stub_device::{StubDevice, StubDeviceProvider};

use CapabilityLevel::{S0, S1, S2, S3, S6, Unsupported};

const BACKENDS: [BackendKind; 3] = [BackendKind::Metal, BackendKind::Vulkan, BackendKind::Cuda];
const OTHER: FeatureId = FeatureId("feature:test-requirement-other");

fn request(backend: BackendKind) -> DeviceRequest {
    DeviceRequest {
        backend,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    }
}

fn device_for(backend: BackendKind) -> Box<dyn Device> {
    StubDeviceProvider::request(request(backend)).expect("device")
}

fn req(feature: FeatureId, required: CapabilityLevel) -> Requirement {
    Requirement { feature, required }
}

fn insufficient(
    feature: FeatureId,
    required: CapabilityLevel,
    actual: CapabilityLevel,
) -> Result<(), ContractError> {
    Err(ContractError::CapabilityInsufficient {
        feature,
        required,
        actual,
    })
}

#[test]
fn requirements_met_by_the_stub_device_pass() {
    for backend in BACKENDS {
        let d = device_for(backend);
        assert_eq!(d.query(API_DEVICE_CREATE_TEXTURE), S2);
        let list = [
            req(API_DEVICE_CREATE_TEXTURE, S1),
            req(API_DEVICE_CREATE_SAMPLER, S2),
        ];
        assert_eq!(check_requirements(&*d, &list), Ok(()), "{backend:?}");
        assert_eq!(check_requirements(&*d, &[]), Ok(()), "{backend:?}");
    }
}

#[test]
fn a_higher_requirement_names_feature_required_and_actual() {
    for backend in BACKENDS {
        let d = device_for(backend);
        let r = check_requirements(&*d, &[req(API_DEVICE_CREATE_TEXTURE, S3)]);
        assert_eq!(
            r,
            insufficient(API_DEVICE_CREATE_TEXTURE, S3, S2),
            "{backend:?}"
        );
        assert_eq!(r.unwrap_err().failure_class(), FailureClass::Capability);
    }
}

#[test]
fn an_unsupported_feature_gives_actual_unsupported() {
    let d = device_for(BackendKind::Metal);
    assert_eq!(d.query(OTHER), Unsupported);
    assert_eq!(
        check_requirements(&*d, &[req(OTHER, S1)]),
        insufficient(OTHER, S1, Unsupported)
    );
}

#[test]
fn a_query_failure_gives_actual_s0_for_every_feature() {
    let d = FaultInjecting::new(
        StubDevice::new(request(BackendKind::Vulkan)),
        FaultScript::CapabilityQueryFails,
    );
    for feature in [API_DEVICE_CREATE_TEXTURE, OTHER] {
        assert_eq!(d.query(feature), S0);
        assert_eq!(
            check_requirements(&d, &[req(feature, S1)]),
            insufficient(feature, S1, S0)
        );
    }
}

#[test]
fn an_overridden_level_is_compared_in_order() {
    for (level, required, ok) in [
        (S6, S6, true),
        (S6, S1, true),
        (S3, S3, true),
        (S2, S3, false),
        (S1, S2, false),
    ] {
        let d = FaultInjecting::new(
            StubDevice::new(request(BackendKind::Cuda)),
            FaultScript::CapabilityOverride {
                feature: OTHER,
                query: CapabilityQuery {
                    level,
                    unsupported_reason: None,
                    evidence: None,
                },
            },
        );
        assert_eq!(satisfies(level, required), ok);
        let r = check_requirements(&d, &[req(OTHER, required)]);
        if ok {
            assert_eq!(r, Ok(()), "{level:?} {required:?}");
        } else {
            assert_eq!(
                r,
                insufficient(OTHER, required, level),
                "{level:?} {required:?}"
            );
        }
    }
}

#[test]
fn only_the_first_of_several_shortages_is_returned() {
    let d = device_for(BackendKind::Metal);
    let list = [
        req(API_DEVICE_CREATE_SAMPLER, S2),
        req(API_DEVICE_CREATE_TEXTURE, S3),
        req(OTHER, S1),
    ];
    assert_eq!(
        check_requirements(&*d, &list),
        insufficient(API_DEVICE_CREATE_TEXTURE, S3, S2)
    );
}

#[test]
fn derived_requirements_come_before_declared_ones() {
    static ROWS: [RequirementRow<bool>; 1] = [RequirementRow {
        applies: |b| *b,
        requirement: Requirement {
            feature: OTHER,
            required: S1,
        },
    }];
    let d = device_for(BackendKind::Vulkan);
    let derived = requirements_from_table(&ROWS, &true);
    let merged = merge_requirements(&derived, &[req(API_DEVICE_CREATE_TEXTURE, S3)]).unwrap();
    assert_eq!(
        merged,
        vec![req(OTHER, S1), req(API_DEVICE_CREATE_TEXTURE, S3)]
    );
    assert_eq!(
        check_requirements(&*d, &merged),
        insufficient(OTHER, S1, Unsupported)
    );
    assert_eq!(requirements_from_table(&ROWS, &false), vec![]);
}

#[test]
fn declared_s0_or_unsupported_is_invalid_argument_before_any_query() {
    for bad in [S0, Unsupported] {
        let r = merge_requirements(&[], &[req(API_DEVICE_CREATE_TEXTURE, bad)]);
        let Err(e) = r else {
            panic!("accepted {bad:?}");
        };
        assert!(matches!(e, ContractError::InvalidArgument(_)), "{e:?}");
        assert_ne!(e.failure_class(), FailureClass::Capability);
    }
}

#[test]
fn the_same_list_gives_the_same_result_again() {
    let d = device_for(BackendKind::Cuda);
    let list = [req(API_DEVICE_CREATE_TEXTURE, S3)];
    let first = check_requirements(&*d, &list);
    assert_eq!(first, check_requirements(&*d, &list));
    assert_eq!(
        check_requirements(&*d, &[req(API_DEVICE_CREATE_TEXTURE, S2)]),
        Ok(())
    );
}
