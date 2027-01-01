//! Vulkan の背後実装の `create_pipeline_checked` の、引数の宣言の照らしの確認（TASK-447 のポインタ）。
//!
//! 宣言の件数と次元数の誤りが、入力の種類・入口名・生成の門より先に返ることを、公開の口だけで確かめる。
//! どの試験も device に触るので `#[ignore]` を付け、`--ignored` のときだけ走る。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, DType, OperandSpec, PipelineInput};

/// SPIR-V の識別子だけの語の列。
const WORDS: [u32; 1] = [0x0723_0203];

fn new_device() -> Box<dyn Device> {
    match VulkanDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(device) => device,
        Err(e) => panic!("request must succeed: {e:?}"),
    }
}

/// `create_pipeline_checked` を呼び、印を捨てた結果を返す。
fn create_checked(
    device: &dyn Device,
    input: PipelineInput<'_>,
    slots: &[u32],
    declared: &[OperandSpec<'_>],
) -> Result<(), ContractError> {
    let Some(ops) = device.compute() else {
        panic!("compute() must be Some");
    };
    ops.create_pipeline_checked(input, &BindingLayout::new(slots.to_vec()), declared)
        .map(|_| ())
}

fn spec<'a>(slot: u32, shape: &'a [u64], stride: &'a [i64]) -> OperandSpec<'a> {
    OperandSpec {
        slot,
        dtype: DType::U32,
        shape,
        stride,
        alignment: 4,
    }
}

/// 受け付ける種類の入力と、宣言が合えば種類・入口名で拒まれる入力。
fn inputs() -> [PipelineInput<'static>; 3] {
    [
        PipelineInput::SpirV {
            words: &WORDS,
            entry_point: "k",
        },
        PipelineInput::SpirV {
            words: &WORDS,
            entry_point: "k\0",
        },
        PipelineInput::Msl {
            source: "s",
            entry_point: "k",
        },
    ]
}

fn invalid(message: &str) -> Result<(), ContractError> {
    Err(ContractError::InvalidArgument(message.to_string()))
}

/// 件数の違いは `C1`、次元数の違いは `C3` で始まる `InvalidArgument`。両方が違えば `C1`。
#[test]
#[ignore = "requires a Vulkan device"]
fn mismatched_declarations_are_rejected_before_the_input_is_looked_at() {
    let device = new_device();
    let one = [spec(0, &[4], &[1])];
    let two = [spec(0, &[4], &[1]), spec(1, &[4], &[1])];
    let second_is_short = [spec(0, &[4], &[1]), spec(1, &[2, 2], &[1])];
    let without_stride = [spec(3, &[4], &[])];
    let cases: [(&[u32], &[OperandSpec<'_>], &str); 6] = [
        (
            &[0, 1],
            &one,
            "C1: declared count (1) differs from BindingLayout.slots count (2)",
        ),
        (
            &[0],
            &two,
            "C1: declared count (2) differs from BindingLayout.slots count (1)",
        ),
        (
            &[0],
            &[],
            "C1: declared count (0) differs from BindingLayout.slots count (1)",
        ),
        (
            &[0],
            &second_is_short,
            "C1: declared count (2) differs from BindingLayout.slots count (1)",
        ),
        (
            &[0, 1],
            &second_is_short,
            "C3: slot 1: shape has 2 dimensions but stride has 1",
        ),
        (
            &[3],
            &without_stride,
            "C3: slot 3: shape has 1 dimensions but stride has 0",
        ),
    ];
    for (slots, declared, message) in cases {
        for input in inputs() {
            let kind = input.kind();
            assert_eq!(
                create_checked(device.as_ref(), input, slots, declared),
                invalid(message),
                "{kind:?}"
            );
        }
    }
}

/// 宣言の照らしを通った入力は、`create_pipeline` と同じ値で返る。
#[test]
#[ignore = "requires a Vulkan device"]
fn after_the_declaration_check_the_values_are_those_of_create_pipeline() {
    let device = new_device();
    let [spirv, nul, msl] = inputs();
    assert_eq!(
        create_checked(device.as_ref(), spirv, &[], &[]),
        Err(ContractError::Unsupported {
            op: "create_pipeline",
            backend: BackendKind::Vulkan,
        })
    );
    assert_eq!(
        create_checked(device.as_ref(), nul, &[], &[]),
        invalid("entry point must not contain a NUL byte")
    );
    match create_checked(device.as_ref(), msl, &[], &[]) {
        Err(ContractError::ArtifactRejected { kind, .. }) => assert_eq!(kind, "unsupported-input"),
        other => panic!("expected ArtifactRejected, got {other:?}"),
    }
}
