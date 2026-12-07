//! Metal の device で、入力 10 件を上の層の経路と下-1 の直接の経路に流して記録の時点の結果を比べる（TASK-2403）。
//! device に触るので `#[ignore]`。macOS 以外では 0 件。投入はしない。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::dispatch_inputs::{DISPATCH_INPUTS, DispatchInput, ExpectedCheck};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::PipelineInput;
use measure_upper_dispatch::{run_direct, run_via_upper};

/// 宣言（slot・dtype）に合わせた 3 つの入口。
const KERNELS: &str = "#include <metal_stdlib>
using namespace metal;
kernel void one_f32(device float* a [[buffer(0)]]) { a[0] = 1.0f; }
kernel void one_u32(constant uint* c [[buffer(3)]], uint gid [[thread_position_in_grid]]) {
    uint v = c[gid];
    (void)v;
}
kernel void four(
    device float* a [[buffer(0)]],
    device float* b [[buffer(1)]],
    device float* c [[buffer(2)]],
    constant uint* n [[buffer(3)]]) {
    c[0] = a[0] + b[0] + float(n[0]);
}
";

/// `layout_slots` で入口を選ぶ。
fn kernel(input: &DispatchInput) -> PipelineInput<'static> {
    let entry_point = match input.layout_slots {
        [0] => "one_f32",
        [3] => "one_u32",
        [0, 1, 2, 3] => "four",
        other => panic!("{}: unexpected layout {other:?}", input.name),
    };
    PipelineInput::Msl {
        source: KERNELS,
        entry_point,
    }
}

fn device() -> Box<dyn Device> {
    match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("metal device: {e:?}"),
    }
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn both_paths_agree_and_match_the_expected_check_on_ten_inputs() {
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
                    | ExpectedCheck::ZeroDispatchDims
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
            "zero_dispatch_dims",
        ]
    );
    let (mut passed, mut checked, mut zero) = (0, 0, 0);
    for input in inputs {
        let direct = run_direct(d.as_ref(), input, kernel(input)).expect(input.name);
        let upper = run_via_upper(d.as_ref(), input, kernel(input)).expect(input.name);
        assert_eq!(direct.create, Ok(()), "{}", input.name);
        assert_eq!(upper.create, Ok(()), "{}", input.name);
        assert_eq!(direct, upper, "{}", input.name);
        match input.expected {
            ExpectedCheck::Pass => {
                passed += 1;
                assert_eq!(upper.dispatch, Some(Ok(())), "{}", input.name);
            }
            ExpectedCheck::ZeroDispatchDims => {
                zero += 1;
                match &upper.dispatch {
                    Some(Err(ContractError::InvalidArgument(m))) => {
                        assert!(m.contains("dispatch_dims"), "{}: {m}", input.name)
                    }
                    other => panic!("{}: {other:?}", input.name),
                }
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
    assert_eq!((passed, checked, zero), (3, 6, 1));
}
