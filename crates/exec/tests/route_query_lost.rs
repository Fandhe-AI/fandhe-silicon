//! ロストへ移った device での 2 つの問い合わせ（`Exec::query_route`・`query_route_small_matmul`）の試験。
//!
//! 公開のパスだけを使い、ロストは `common::Scripted::lose` で装う（`Device::lost_generation` が `Some` を返す）。
//! 置き場の説明は docs/exec-route-query-lost.md。

mod common;

use common::Scripted;
use fandhe_silicon_core::capability::{CapabilityLevel, CapabilityQuery};
use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::error::{CompletionStateEx, ContractError};
use fandhe_silicon_exec::{
    Exec, F16FmaOperands, OpId, OptIn, Outcome, Route, SEMANTICS_NOT_PRESERVABLE,
};

/// ロストへ移した後の世代として装う値。
const LOST: u64 = 7;

const fn opt(g: bool, c: bool) -> OptIn {
    OptIn {
        allow_gpu_emulated: g,
        allow_cpu: c,
    }
}

const ALL_OPT: [OptIn; 4] = [
    opt(false, false),
    opt(true, false),
    opt(false, true),
    opt(true, true),
];

const OPS: [OpId; 4] = [
    OpId::F16Fma,
    OpId::SubgroupSumU32,
    OpId::SubgroupSumF32,
    OpId::AtomicAdd,
];

const MATMUL: [OpId; 2] = [OpId::SmallMatmulF32, OpId::SmallMatmulF16];

fn device(level: CapabilityLevel) -> Scripted {
    Scripted::answering(CapabilityQuery {
        level,
        unsupported_reason: None,
        evidence: None,
    })
}

fn lose(dev: &Scripted) {
    dev.lose(LOST);
    assert_eq!(dev.lost_generation(), Some(LOST));
}

fn lost<T>() -> Result<T, ContractError> {
    Err(ContractError::DeviceLost { generation: LOST })
}

#[test]
fn query_route_returns_device_lost_without_asking_the_capability() {
    for level in [CapabilityLevel::S0, CapabilityLevel::S2] {
        let dev = device(level);
        let exec = Exec::new(&dev, opt(false, false));
        lose(&dev);
        for op in OPS {
            for over in ALL_OPT {
                assert_eq!(exec.query_route(op, Some(over)), lost(), "{op:?} {over:?}");
            }
        }
        assert_eq!(dev.query_ex_calls(), 0);
        assert_eq!(dev.poll_device_calls(), 0);
    }
}

#[test]
fn an_exec_made_after_the_loss_also_returns_device_lost() {
    let dev = device(CapabilityLevel::S0);
    lose(&dev);
    let exec = Exec::new(&dev, opt(false, true));
    assert_eq!(exec.query_route(OpId::F16Fma, None), lost());
}

#[test]
fn small_matmul_query_returns_device_lost_without_asking_the_capability() {
    let dev = device(CapabilityLevel::S0);
    let exec = Exec::new(&dev, opt(false, false));
    lose(&dev);
    for op in MATMUL {
        for over in ALL_OPT {
            let got = exec.query_route_small_matmul(op, Some(over), 2, 3, 4);
            assert_eq!(got, lost(), "{op:?} {over:?}");
        }
    }
    assert_eq!(dev.query_ex_calls(), 0);
}

#[test]
fn a_held_cpu_judgment_does_not_hide_the_loss() {
    for op in [OpId::SubgroupSumF32, OpId::AtomicAdd] {
        let dev = device(CapabilityLevel::S0);
        let exec = Exec::new(&dev, opt(false, true));
        let held = exec.query_route(op, None).expect("report");
        assert_eq!(held.route, Some(Route::Cpu));
        lose(&dev);
        assert_eq!(exec.query_route(op, None), lost(), "{op:?}");
    }
}

#[test]
fn operations_without_a_route_stay_ok_on_a_lost_device() {
    let dev = device(CapabilityLevel::S0);
    let exec = Exec::new(&dev, opt(true, true));
    let ops: Vec<OpId> = [OpId::IntegerDotProduct, OpId::AtomicOutsideAdd]
        .into_iter()
        .chain(SEMANTICS_NOT_PRESERVABLE.iter().copied())
        .collect();
    assert_eq!(ops.len(), 5);
    let before: Vec<_> = ops.iter().map(|op| exec.query_route(*op, None)).collect();
    lose(&dev);
    for (op, before) in ops.into_iter().zip(before) {
        let after = exec.query_route(op, None);
        assert_eq!(after.as_ref().expect("Ok").route, None, "{op:?}");
        assert_eq!(after, before, "{op:?}");
    }
}

#[test]
fn argument_errors_come_before_the_loss() {
    let dev = device(CapabilityLevel::S0);
    let exec = Exec::new(&dev, opt(true, true));
    lose(&dev);
    let invalid = |got: Result<_, ContractError>| {
        assert!(
            matches!(got, Err(ContractError::InvalidArgument(_))),
            "{got:?}"
        );
    };
    for op in MATMUL {
        invalid(exec.query_route(op, None));
        invalid(exec.query_route_small_matmul(op, None, 0, 3, 4));
    }
    invalid(exec.query_route_small_matmul(OpId::F16Fma, None, 2, 3, 4));
}

/// `poll_device` の値では判定しない。待ちの失敗の後の生きた device は `Lost` を返すことがある。
#[test]
fn a_device_not_moved_to_lost_is_answered_whatever_poll_device_says() {
    for state in [
        CompletionStateEx::Lost,
        CompletionStateEx::Pending,
        CompletionStateEx::Complete,
        CompletionStateEx::RuntimeError,
        CompletionStateEx::Unknown,
    ] {
        let dev = device(CapabilityLevel::S0);
        let exec = Exec::new(&dev, opt(false, true));
        dev.set_polled(state);
        assert_eq!(dev.lost_generation(), None);
        for op in OPS {
            assert!(exec.query_route(op, None).is_ok(), "{op:?} {state:?}");
        }
        for op in MATMUL {
            let got = exec.query_route_small_matmul(op, None, 2, 3, 4);
            assert!(got.is_ok(), "{op:?} {state:?}");
        }
        assert_eq!(dev.poll_device_calls(), 0);
    }
}

/// 入口はロストの照らしを持たないので、host の計算と「非対応」は今までどおり `Ok`。
#[test]
fn entries_are_not_changed_by_the_loss() {
    let dev = device(CapabilityLevel::S0);
    let exec = Exec::new(&dev, opt(false, true));
    lose(&dev);
    let input = [1u16; 2];
    let mut out = [7u16; 2];
    let mut call = |over| {
        exec.f16_fma(
            over,
            2,
            F16FmaOperands::Host {
                a: &input,
                b: &input,
                c: &input,
                out: &mut out,
            },
        )
    };
    assert!(matches!(call(None), Ok(Outcome::Ran { .. })));
    assert!(matches!(
        call(Some(opt(false, false))),
        Ok(Outcome::Unavailable { .. })
    ));
}

/// `StubDevice` の `simulate_native_kernels_lost` は口の答えだけを変え、ロストへは移さない。
#[cfg(feature = "native-blocking-wait")]
#[test]
fn lost_native_kernels_are_not_a_lost_device() {
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::stub_device::StubDevice;

    let dev = StubDevice::new(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    });
    dev.simulate_native_kernels_lost();
    assert_eq!(dev.lost_generation(), None);
    let exec = Exec::new(&dev, opt(false, true));
    assert!(exec.query_route(OpId::F16Fma, None).is_ok());
}
