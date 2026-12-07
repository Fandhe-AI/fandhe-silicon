//! CUDA の device で、上の層の経路と下-1 の直接の経路の記録の時点の結果を比べる（TASK-2425）。
//! 正しい宣言の 3 件と C4〜C8 の 6 件を両方の経路に流す。投入はしない。
//! device に触るので `#[ignore]`。feature `cuda` が無いビルドでは 0 件。

#![cfg(feature = "cuda")]

use fandhe_silicon_contract::backend_cuda::CudaDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::dispatch_inputs::{DISPATCH_INPUTS, DispatchInput, ExpectedCheck};
use fandhe_silicon_core::error::ContractError;
use measure_upper_dispatch::cuda::CudaKernel;
use measure_upper_dispatch::{run_direct, run_via_upper};

fn device() -> Box<dyn Device> {
    match CudaDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Cuda,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("cuda device: {e:?}"),
    }
}

/// 入力の宣言と配置に合う `CudaC` のカーネルを組む。
fn kernel(input: &DispatchInput) -> CudaKernel {
    match CudaKernel::new(input) {
        Ok(k) => k,
        Err(e) => panic!("{}: {e:?}", input.name),
    }
}

#[test]
#[ignore = "requires a CUDA device"]
fn both_paths_agree_and_match_the_expected_check_on_pass_and_c4_to_c8_inputs() {
    // UPPER-3〜UPPER-8
    let d = device();
    let inputs: Vec<&DispatchInput> = DISPATCH_INPUTS
        .iter()
        .filter(|i| {
            matches!(
                i.expected,
                ExpectedCheck::Pass
                    | ExpectedCheck::C4
                    | ExpectedCheck::C5
                    | ExpectedCheck::C6
                    | ExpectedCheck::C7
                    | ExpectedCheck::C8
            )
        })
        .collect();
    let names: Vec<&str> = inputs.iter().map(|i| i.name).collect();
    assert_eq!(
        names,
        [
            "pass_base",
            "pass_aligned_offset",
            "pass_constant_len",
            "c4_capacity",
            "c4_offset_past_end",
            "c5_alignment",
            "c6_constant_len",
            "c7_undeclared_slot",
            "c8_zero_length",
        ]
    );
    let (mut passed, mut checked) = (0, 0);
    for input in inputs {
        let k = kernel(input);
        let direct = run_direct(d.as_ref(), input, k.pipeline_input()).expect(input.name);
        let upper = run_via_upper(d.as_ref(), input, k.pipeline_input()).expect(input.name);
        assert_eq!(direct.create, Ok(()), "{}", input.name);
        assert_eq!(upper.create, Ok(()), "{}", input.name);
        assert_eq!(direct, upper, "{}", input.name);
        match input.expected {
            ExpectedCheck::Pass => {
                passed += 1;
                assert_eq!(upper.dispatch, Some(Ok(())), "{}", input.name);
            }
            e => {
                checked += 1;
                let Some(prefix) = e.prefix() else {
                    panic!("{}: no prefix", input.name)
                };
                match &upper.dispatch {
                    Some(Err(ContractError::InvalidArgument(m))) => {
                        assert!(m.starts_with(prefix), "{}: {m}", input.name)
                    }
                    other => panic!("{}: {other:?}", input.name),
                }
            }
        }
    }
    assert_eq!((passed, checked), (3, 6));
}
