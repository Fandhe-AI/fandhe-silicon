//! 試験用の device で、上の層を通す経路と下-1 の直接の経路が全入力で同じ結果になることを確かめる（TASK-2403）。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::dispatch_inputs::DISPATCH_INPUTS;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::PipelineInput;
use fandhe_silicon_core::stub_device::StubDeviceProvider;
use measure_upper_dispatch::{run_direct, run_via_upper};

fn device() -> Box<dyn Device> {
    StubDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("device")
}

fn kernel() -> PipelineInput<'static> {
    PipelineInput::Msl {
        source: "kernel void k() {}",
        entry_point: "k",
    }
}

#[test]
fn both_paths_agree_on_every_input() {
    let d = device();
    assert_eq!(DISPATCH_INPUTS.len(), 13);
    for input in &DISPATCH_INPUTS {
        let direct = run_direct(d.as_ref(), input, kernel()).expect(input.name);
        let upper = run_via_upper(d.as_ref(), input, kernel()).expect(input.name);
        assert_eq!(direct, upper, "{}", input.name);
    }
}

#[test]
fn results_match_the_expected_check() {
    let d = device();
    let (mut checked, mut passed) = (0, 0);
    for input in &DISPATCH_INPUTS {
        let out = run_via_upper(d.as_ref(), input, kernel()).expect(input.name);
        if let Some(prefix) = input.expected.prefix() {
            checked += 1;
            let err = match (&out.create, &out.dispatch) {
                (Err(e), None) => e,
                (Ok(()), Some(Err(e))) => e,
                other => panic!("{}: {other:?}", input.name),
            };
            match err {
                ContractError::InvalidArgument(m) => {
                    assert!(m.starts_with(prefix), "{}: {m}", input.name)
                }
                other => panic!("{}: {other:?}", input.name),
            }
        } else {
            passed += 1;
            assert_eq!(out.create, Ok(()), "{}", input.name);
            assert_eq!(
                out.dispatch,
                Some(Err(ContractError::Unsupported {
                    op: "dispatch_ex",
                    backend: d.backend(),
                })),
                "{}",
                input.name
            );
        }
    }
    assert_eq!((checked, passed), (8, 5));
}
