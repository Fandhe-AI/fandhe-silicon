//! CUDA の device で、上の層の経路と下-1 の直接の経路の記録の時点の結果を比べる（TASK-2425）。
//! 正しい宣言の 3 件、C4〜C8 の 6 件、作成の時点で拒否される C1・C3 の 2 件、
//! dispatch_dims で拒否される 2 件、対応しない入力の作成の拒否、
//! 束縛の組の作成が検査をしないことを流す。投入はしない。
//! device に触るので `#[ignore]`。feature `cuda` が無いビルドでは 0 件。

#![cfg(feature = "cuda")]

use fandhe_silicon_contract::backend_cuda::CudaDeviceProvider;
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
use measure_upper_dispatch::cuda::CudaKernel;
use measure_upper_dispatch::{THREADS_PER_THREADGROUP, run_direct, run_via_upper};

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

#[test]
#[ignore = "requires a CUDA device"]
fn both_paths_reject_c1_and_c3_inputs_at_creation_with_the_same_value() {
    // UPPER-11
    let d = device();
    let inputs: Vec<&DispatchInput> = DISPATCH_INPUTS
        .iter()
        .filter(|i| matches!(i.expected, ExpectedCheck::C1 | ExpectedCheck::C3))
        .collect();
    let names: Vec<&str> = inputs.iter().map(|i| i.name).collect();
    assert_eq!(names, ["c1_layout_count", "c3_stride_dims"]);
    let (mut c1, mut c3) = (0, 0);
    for input in inputs {
        let k = kernel(input);
        let Some(compute) = d.compute() else {
            panic!("{}: no compute ops", input.name)
        };
        // 宣言の照らしの無い作成は通る。拒否の出どころが宣言であることを示す。
        if let Err(e) = compute.create_pipeline(k.pipeline_input(), &input.layout()) {
            panic!("{}: {e:?}", input.name);
        }
        let direct = run_direct(d.as_ref(), input, k.pipeline_input()).expect(input.name);
        let upper = run_via_upper(d.as_ref(), input, k.pipeline_input()).expect(input.name);
        assert_eq!(direct, upper, "{}", input.name);
        assert_eq!(upper.dispatch, None, "{}", input.name);
        let Some(prefix) = input.expected.prefix() else {
            panic!("{}: no prefix", input.name)
        };
        match &upper.create {
            Err(ContractError::InvalidArgument(m)) => {
                assert!(m.starts_with(prefix), "{}: {m}", input.name)
            }
            other => panic!("{}: {other:?}", input.name),
        }
        match input.expected {
            ExpectedCheck::C1 => c1 += 1,
            _ => c3 += 1,
        }
    }
    assert_eq!((c1, c3), (1, 1));
}

#[test]
#[ignore = "requires a CUDA device"]
fn both_paths_agree_and_reject_zero_and_over_limit_dispatch_dims() {
    // UPPER-8・UPPER-9
    let d = device();
    let max = d.limits().max_dispatch_dims;
    let inputs: Vec<&DispatchInput> = DISPATCH_INPUTS
        .iter()
        .filter(|i| {
            matches!(
                i.expected,
                ExpectedCheck::ZeroDispatchDims | ExpectedCheck::DispatchDimsOverLimit
            )
        })
        .collect();
    let names: Vec<&str> = inputs.iter().map(|i| i.name).collect();
    assert_eq!(names, ["zero_dispatch_dims", "dispatch_dims_over_limit"]);
    let (mut zero, mut over) = (0, 0);
    for input in inputs {
        let Some(dims) = input.dispatch_dims(max) else {
            panic!("{}: max_dispatch_dims {max:?}", input.name)
        };
        assert_eq!(input.expected.prefix(), None, "{}", input.name);
        match input.expected {
            ExpectedCheck::DispatchDimsOverLimit => {
                over += 1;
                assert!(dims[0] > max[0], "{}: {dims:?} {max:?}", input.name);
            }
            _ => zero += 1,
        }
        let k = kernel(input);
        let direct = run_direct(d.as_ref(), input, k.pipeline_input()).expect(input.name);
        let upper = run_via_upper(d.as_ref(), input, k.pipeline_input()).expect(input.name);
        assert_eq!(direct.create, Ok(()), "{}", input.name);
        assert_eq!(upper.create, Ok(()), "{}", input.name);
        assert_eq!(direct, upper, "{}", input.name);
        match &upper.dispatch {
            Some(Err(ContractError::InvalidArgument(m))) => {
                assert!(m.contains("dispatch_dims"), "{}: {m}", input.name)
            }
            other => panic!("{}: {other:?}", input.name),
        }
    }
    assert_eq!((zero, over), (1, 1));
}
/// 名前で入力を引く。
fn input(name: &str) -> &'static DispatchInput {
    DISPATCH_INPUTS
        .iter()
        .find(|i| i.name == name)
        .unwrap_or_else(|| panic!("no input named {name}"))
}

/// CUDA の背後実装が受け付けない `Msl` の入力。
fn msl() -> PipelineInput<'static> {
    PipelineInput::Msl {
        source: "kernel void one_f32() {}",
        entry_point: "one_f32",
    }
}

#[test]
#[ignore = "requires a CUDA device"]
fn unsupported_msl_input_is_rejected_with_the_same_value_on_both_paths() {
    // UPPER-58
    let d = device();
    let base = input("pass_base");
    let direct = run_direct(d.as_ref(), base, msl()).expect("direct");
    let upper = run_via_upper(d.as_ref(), base, msl()).expect("upper");
    assert_eq!(direct, upper);
    assert_eq!(upper.dispatch, None);
    match &upper.create {
        Err(ContractError::ArtifactRejected { kind, reason }) => {
            assert_eq!(*kind, "unsupported-input");
            assert!(reason.contains("Msl"), "{reason}");
        }
        other => panic!("unexpected create result: {other:?}"),
    }
    let compute = d.compute().expect("compute");
    let layout = base.layout();
    let raw = match compute.create_pipeline_checked(msl(), &layout, base.declared) {
        Ok(_) => panic!("direct create must fail"),
        Err(e) => e,
    };
    let via = match ComputePipeline::create_checked(
        compute,
        msl(),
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
#[ignore = "requires a CUDA device"]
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
        let k = kernel(input);
        let pipeline = match ComputePipeline::create_checked(
            compute,
            k.pipeline_input(),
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
        let direct = run_direct(d.as_ref(), input, k.pipeline_input()).expect(name);
        assert_eq!(direct.dispatch, Some(result), "{name}");
    }
}
