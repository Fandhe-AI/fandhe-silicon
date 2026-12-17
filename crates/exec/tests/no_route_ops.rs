//! 計算の経路を持たない 2 つの入口（`Exec::integer_dot_product`・`Exec::atomic_outside_add`）の試験。
//!
//! 公開のパスだけを使い、入口の返り・`query_route` との一致・下-1 に触れないこと・
//! ほかの操作に影響しないことを確かめる。

mod common;

use common::Scripted;
use fandhe_silicon_core::capability::{CapabilityLevel, CapabilityQuery};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_exec::{
    Exec, F16FmaOperands, OpId, OptIn, Outcome, Route, RouteReport, SEMANTICS_NOT_PRESERVABLE,
    UnavailableReason,
};

const fn opt(g: bool, c: bool) -> OptIn {
    OptIn {
        allow_gpu_emulated: g,
        allow_cpu: c,
    }
}

const DEFAULTS: [OptIn; 4] = [
    opt(false, false),
    opt(true, false),
    opt(false, true),
    opt(true, true),
];

const NO_ROUTE_OPS: [OpId; 2] = [OpId::IntegerDotProduct, OpId::AtomicOutsideAdd];

fn q(level: CapabilityLevel, reason: Option<UnsupportedReason>) -> CapabilityQuery {
    CapabilityQuery {
        level,
        unsupported_reason: reason,
        evidence: None,
    }
}

/// 能力の返りの 5 通り。
fn answers() -> [CapabilityQuery; 5] {
    use CapabilityLevel::*;
    [
        q(Unsupported, Some(UnsupportedReason::NotSupported)),
        q(S0, None),
        q(S1, None),
        q(S2, None),
        q(S3, None),
    ]
}

/// `RouteReport` は `non_exhaustive` なので、6 欄を 1 つずつ期待の値と照らす。
fn assert_no_route_report(report: &RouteReport, op: OpId) {
    assert_eq!(report.op, op);
    assert_eq!(report.route, None);
    assert_eq!(
        report.native_reason,
        Some(UnavailableReason::OutsideVocabulary)
    );
    assert_eq!(
        report.fallback_reason,
        Some(UnavailableReason::OutsideVocabulary)
    );
    assert_eq!(report.observed_level, None);
    assert_eq!(report.f32_denormal, None);
}

fn call(exec: &Exec<'_>, op: OpId, over: Option<OptIn>) -> Result<Outcome, ContractError> {
    match op {
        OpId::IntegerDotProduct => exec.integer_dot_product(over),
        OpId::AtomicOutsideAdd => exec.atomic_outside_add(over),
        _ => unreachable!(),
    }
}

fn unavailable_report(r: Result<Outcome, ContractError>) -> RouteReport {
    match r {
        Ok(Outcome::Unavailable { report }) => report,
        _ => panic!("expected Ok(Outcome::Unavailable)"),
    }
}

fn overs() -> [Option<OptIn>; 5] {
    [
        None,
        Some(DEFAULTS[0]),
        Some(DEFAULTS[1]),
        Some(DEFAULTS[2]),
        Some(DEFAULTS[3]),
    ]
}

#[test]
fn entries_return_unavailable_report() {
    let dev = Scripted::answering(answers()[3]);
    for default in DEFAULTS {
        let exec = Exec::new(&dev, default);
        for op in NO_ROUTE_OPS {
            for over in overs() {
                let report = unavailable_report(call(&exec, op, over));
                assert_no_route_report(&report, op);
            }
        }
    }
}

#[test]
fn reports_do_not_depend_on_capability() {
    let mut seen: Vec<[RouteReport; 2]> = Vec::new();
    for answer in answers() {
        let dev = Scripted::answering(answer);
        let exec = Exec::deny_by_default(&dev);
        seen.push(NO_ROUTE_OPS.map(|op| unavailable_report(call(&exec, op, None))));
    }
    assert!(seen.windows(2).all(|w| w[0] == w[1]));
}

#[test]
fn query_route_equals_entry_report() {
    for answer in answers() {
        let dev = Scripted::answering(answer);
        for default in DEFAULTS {
            let exec = Exec::new(&dev, default);
            for op in NO_ROUTE_OPS {
                for over in overs() {
                    let entry = unavailable_report(call(&exec, op, over));
                    let route = exec.query_route(op, over).expect("query_route is Ok");
                    assert_eq!(route, entry);
                    assert_no_route_report(&route, op);
                }
            }
        }
    }
}

#[test]
fn lower_layer_is_not_touched() {
    let dev = Scripted::answering(answers()[3]);
    let exec = Exec::new(&dev, opt(true, true));
    for op in NO_ROUTE_OPS {
        for over in overs() {
            let _ = call(&exec, op, over);
            let _ = exec.query_route(op, over);
        }
    }
    assert_eq!(dev.query_ex_calls(), 0);
    assert_eq!(dev.memory_calls(), 0);
    assert_eq!(dev.queue_calls(), 0);
}

#[test]
fn other_ops_are_unaffected() {
    let run = |call_no_route: bool| {
        let dev = Scripted::answering(answers()[0]);
        let exec = Exec::new(&dev, opt(false, true));
        if call_no_route {
            for op in NO_ROUTE_OPS {
                let _ = call(&exec, op, None);
            }
        }
        let h = [1u16; 2];
        let mut out = [0u16; 2];
        let r = exec.f16_fma(
            None,
            2,
            F16FmaOperands::Host {
                a: &h,
                b: &h,
                c: &h,
                out: &mut out,
            },
        );
        let Ok(Outcome::Ran { report }) = r else {
            panic!("expected Ok(Outcome::Ran)");
        };
        assert_eq!(report.route, Some(Route::Cpu));
        (out, report, dev.query_ex_calls())
    };
    assert_eq!(run(true), run(false));
}

#[test]
fn values_are_distinct() {
    let ops = [
        OpId::F16Fma,
        OpId::SubgroupSumU32,
        OpId::SubgroupSumF32,
        OpId::AtomicAdd,
        OpId::IntegerDotProduct,
        OpId::AtomicOutsideAdd,
    ];
    for (i, a) in ops.iter().enumerate() {
        for (j, b) in ops.iter().enumerate() {
            assert_eq!(i == j, a == b);
        }
    }
    let others = [
        UnavailableReason::CapabilityUnsupported(None),
        UnavailableReason::CapabilityUnsupported(Some(UnsupportedReason::NoApi)),
        UnavailableReason::CapabilityUnsupported(Some(UnsupportedReason::NotSupported)),
        UnavailableReason::CapabilityUnsupported(Some(UnsupportedReason::UnknownFeature)),
        UnavailableReason::CapabilityUnknown,
        UnavailableReason::OptInNotGiven,
        UnavailableReason::SemanticsNotPreservable,
        UnavailableReason::F32DenormalBehaviorUnknown,
    ];
    for other in others {
        assert_ne!(UnavailableReason::OutsideVocabulary, other);
    }
}

#[test]
fn semantics_not_preservable_lists_three_ops_in_order() {
    assert_eq!(
        SEMANTICS_NOT_PRESERVABLE,
        &[
            OpId::ExternalInteropSharedMemory,
            OpId::HardwareRayTracing,
            OpId::UnifiedMemorySharing,
        ]
    );
}

/// 失われた device の下でも 2 入口の返りが変わらないことの試験。
#[cfg(feature = "native-blocking-wait")]
mod native_blocking_wait {
    use super::*;
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::stub_device::StubDevice;
    use fandhe_silicon_exec::SubgroupSumF32Operands;

    #[test]
    fn entries_stay_unavailable_after_lost() {
        let dev = StubDevice::new(DeviceRequest {
            backend: BackendKind::Metal,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::Shared,
        });
        dev.simulate_native_kernels_lost();

        // 対照: ロストの後、値の出る操作は `DeviceLost`。
        let control = Exec::new(&dev, opt(true, false));
        let x = [1.0f32; 2];
        let mut out = [0.0f32; 1];
        let r = control.subgroup_sum_f32(
            None,
            2,
            SubgroupSumF32Operands::Host {
                x: &x,
                out: &mut out,
            },
        );
        assert!(matches!(r, Err(ContractError::DeviceLost { .. })));

        for default in DEFAULTS {
            let exec = Exec::new(&dev, default);
            for op in NO_ROUTE_OPS {
                for over in overs() {
                    let report = unavailable_report(call(&exec, op, over));
                    assert_no_route_report(&report, op);
                    let route = exec.query_route(op, over).expect("query_route is Ok");
                    assert_eq!(route, report);
                }
            }
        }
    }
}
