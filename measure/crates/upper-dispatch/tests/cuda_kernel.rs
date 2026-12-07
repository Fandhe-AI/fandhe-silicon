//! CUDA の `CudaC` のカーネルの組み立てを、device に触らずに確かめる（TASK-2425）。

use fandhe_silicon_core::dispatch_inputs::{ConstantSpec, DISPATCH_INPUTS};
use fandhe_silicon_core::execution::{PipelineInput, required_bytes, validate_declared_operands};
use measure_upper_dispatch::cuda::{
    BUFFER_PARAM_BYTES, CUDA_ENTRY_POINT, CudaKernel, CudaKernelError, CudaParam,
};

fn kernel(name: &str) -> CudaKernel {
    let input = DISPATCH_INPUTS
        .iter()
        .find(|i| i.name == name)
        .unwrap_or_else(|| panic!("{name}"));
    CudaKernel::new(input).expect(name)
}

fn buf(slot: u32) -> CudaParam {
    CudaParam::Buffer { slot }
}

fn con(slot: u32, bytes: usize) -> CudaParam {
    CudaParam::Constant { slot, bytes }
}

#[test]
fn params_follow_the_layout_slots_for_every_input() {
    assert_eq!(DISPATCH_INPUTS.len(), 13);
    for name in [
        "pass_base",
        "pass_aligned_offset",
        "c3_stride_dims",
        "c4_capacity",
        "c4_offset_past_end",
        "c5_alignment",
        "c7_undeclared_slot",
        "c8_zero_length",
        "dispatch_dims_over_limit",
    ] {
        assert_eq!(kernel(name).params(), [buf(0)], "{name}");
    }
    assert_eq!(kernel("pass_constant_len").params(), [con(3, 12)]);
    assert_eq!(kernel("c6_constant_len").params(), [con(3, 8)]);
    assert_eq!(kernel("c1_layout_count").params(), [buf(0), buf(1)]);
    assert_eq!(
        kernel("zero_dispatch_dims").params(),
        [buf(0), buf(1), buf(2), con(3, 4)]
    );
}

#[test]
fn params_fit_the_declaration_on_inputs_that_pass_c1_and_c3() {
    let mut checked = 0;
    for input in &DISPATCH_INPUTS {
        if validate_declared_operands(input.declared, &input.layout()).is_err() {
            continue;
        }
        checked += 1;
        let k = CudaKernel::new(input).expect(input.name);
        assert_eq!(k.params().len(), input.declared.len(), "{}", input.name);
        let mut decl: Vec<_> = input.declared.iter().collect();
        decl.sort_by_key(|d| d.slot);
        for (p, d) in k.params().iter().zip(decl) {
            assert_eq!(p.slot(), d.slot, "{}", input.name);
            let size = p.byte_size() as u64;
            assert!(
                size == BUFFER_PARAM_BYTES as u64 || Some(size) == required_bytes(d),
                "{}",
                input.name
            );
        }
    }
    assert_eq!(checked, 11);
}

#[test]
fn constant_params_take_the_constant_bytes() {
    for input in &DISPATCH_INPUTS {
        let k = CudaKernel::new(input).expect(input.name);
        for p in k.params() {
            match p {
                CudaParam::Constant { slot, bytes } => {
                    let c = input.constants.iter().find(|c| c.slot == *slot).unwrap();
                    assert_eq!(*bytes, c.bytes.len(), "{}", input.name);
                }
                CudaParam::Buffer { .. } => {
                    assert_eq!(p.byte_size(), 8, "{}", input.name);
                }
            }
        }
    }
}

#[test]
fn sources_match_the_fixed_text() {
    assert_eq!(
        kernel("pass_base").source(),
        "extern \"C\" __global__ void upper_dispatch(void* p0) {}\n"
    );
    assert_eq!(
        kernel("pass_constant_len").source(),
        concat!(
            "struct upper_dispatch_arg0 { unsigned char bytes[12]; };\n",
            "extern \"C\" __global__ void upper_dispatch(upper_dispatch_arg0 p0) {}\n",
        )
    );
    assert_eq!(
        kernel("zero_dispatch_dims").source(),
        concat!(
            "struct upper_dispatch_arg3 { unsigned char bytes[4]; };\n",
            "extern \"C\" __global__ void upper_dispatch(",
            "void* p0, void* p1, void* p2, upper_dispatch_arg3 p3) {}\n",
        )
    );
}

#[test]
fn pipeline_input_is_cuda_c_with_the_source_and_entry() {
    let k = kernel("pass_base");
    match k.pipeline_input() {
        PipelineInput::CudaC {
            source,
            entry_point,
        } => {
            assert_eq!(source, k.source());
            assert_eq!(entry_point, CUDA_ENTRY_POINT);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn unsorted_layout_and_empty_constant() {
    let mut input = DISPATCH_INPUTS[0];
    input.layout_slots = &[3, 0];
    input.constants = &[ConstantSpec {
        slot: 3,
        bytes: &[1, 2, 3, 4],
    }];
    assert_eq!(
        CudaKernel::new(&input).unwrap().params(),
        [buf(0), con(3, 4)]
    );
    input.constants = &[ConstantSpec {
        slot: 3,
        bytes: &[],
    }];
    assert_eq!(
        CudaKernel::new(&input),
        Err(CudaKernelError::EmptyConstant { slot: 3 })
    );
}
