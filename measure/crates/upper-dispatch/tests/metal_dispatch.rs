//! Metal の device で、上の層の経路と下-1 の直接の経路の記録の時点の結果を比べる（TASK-2403）。
//! 入力 10 件の比べ・対応しない入力の作成の拒否・束縛の組の作成と dispatch の拒否の 3 本。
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
use fandhe_silicon_upper::{
    BindGroup, BindGroupConst, BindGroupEntry, Buffer, ComputePipeline, UpperDevice,
};
use measure_upper_dispatch::{THREADS_PER_THREADGROUP, run_direct, run_via_upper};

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

/// 名前で入力を引く。
fn input(name: &str) -> &'static DispatchInput {
    DISPATCH_INPUTS
        .iter()
        .find(|i| i.name == name)
        .unwrap_or_else(|| panic!("no input named {name}"))
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn unsupported_spirv_input_is_rejected_with_the_same_value_on_both_paths() {
    // UPPER-58
    const WORDS: [u32; 1] = [0x0723_0203];
    fn spirv() -> PipelineInput<'static> {
        PipelineInput::SpirV {
            words: &WORDS,
            entry_point: "one_f32",
        }
    }
    let d = device();
    let base = input("pass_base");
    let direct = run_direct(d.as_ref(), base, spirv()).expect("direct");
    let upper = run_via_upper(d.as_ref(), base, spirv()).expect("upper");
    assert_eq!(direct, upper);
    assert_eq!(upper.dispatch, None);
    match &upper.create {
        Err(ContractError::ArtifactRejected { kind, reason }) => {
            assert_eq!(*kind, "unsupported-input");
            assert!(reason.contains("SpirV"), "{reason}");
        }
        other => panic!("unexpected create result: {other:?}"),
    }
    let compute = d.compute().expect("compute");
    let layout = base.layout();
    let raw = match compute.create_pipeline_checked(spirv(), &layout, base.declared) {
        Ok(_) => panic!("direct create must fail"),
        Err(e) => e,
    };
    let via = match ComputePipeline::create_checked(
        compute,
        spirv(),
        &layout,
        base.declared,
        THREADS_PER_THREADGROUP,
        Vec::new(),
    ) {
        Ok(_) => panic!("upper create must fail"),
        Err(e) => e,
    };
    assert_eq!(raw, via);
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn bind_group_creation_checks_nothing_and_the_rejection_comes_from_dispatch() {
    // UPPER-57
    let d = device();
    for name in ["c7_undeclared_slot", "c4_offset_past_end"] {
        let input = input(name);
        assert_eq!(input.layout_slots, [0], "{name}");
        match input.expected {
            ExpectedCheck::C7 => assert!(
                input
                    .buffers
                    .iter()
                    .any(|b| !input.declared.iter().any(|o| o.slot == b.slot)),
                "{name}"
            ),
            ExpectedCheck::C4 => assert!(
                input.buffers.iter().any(|b| b.offset > b.byte_len),
                "{name}"
            ),
            e => panic!("{name}: unexpected {e:?}"),
        }
        let compute = d.compute().expect(name);
        let dims = input
            .dispatch_dims(d.limits().max_dispatch_dims)
            .expect(name);
        let layout = input.layout();
        let pipeline = match ComputePipeline::create_checked(
            compute,
            kernel(input),
            &layout,
            input.declared,
            THREADS_PER_THREADGROUP,
            Vec::new(),
        ) {
            Ok(p) => p,
            Err(e) => panic!("{name}: create failed: {e:?}"),
        };
        let handles = input.allocate_buffers(d.memory()).expect(name);
        let buffers: Vec<Buffer> = handles.into_iter().map(Buffer::from_handle).collect();
        let result = {
            let entries: Vec<BindGroupEntry<'_>> = input
                .buffers
                .iter()
                .zip(&buffers)
                .map(|(spec, buffer)| BindGroupEntry {
                    slot: spec.slot,
                    buffer,
                    offset: spec.offset,
                })
                .collect();
            let consts: Vec<BindGroupConst<'_>> = input
                .constants
                .iter()
                .map(|c| BindGroupConst {
                    slot: c.slot,
                    bytes: c.bytes,
                })
                .collect();
            let group = BindGroup::new(&entries, &consts);
            let mut pass = UpperDevice::new(d.as_ref())
                .queue()
                .create_command_encoder()
                .begin_compute_pass()
                .set_pipeline(&pipeline)
                .set_bind_group(&group);
            let r = pass.dispatch_workgroups(dims);
            drop(pass.end());
            r
        };
        for b in buffers {
            d.memory().free(b.into_handle());
        }
        let prefix = input.expected.prefix().expect(name);
        match &result {
            Err(ContractError::InvalidArgument(m)) => {
                assert!(m.starts_with(prefix), "{name}: {m}")
            }
            other => panic!("{name}: {other:?}"),
        }
        let direct = run_direct(d.as_ref(), input, kernel(input)).expect(name);
        assert_eq!(direct.dispatch, Some(result), "{name}");
    }
}
