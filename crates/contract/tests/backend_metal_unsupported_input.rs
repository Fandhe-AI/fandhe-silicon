//! Metal の背後実装が、他の言語の中身の整った入力を `unsupported-input` で拒み、受け付けた形の入力の生成の失敗と `kind` で区別できることを、公開の口だけから確かめる（TASK-244 のポインタ）。
//!
//! `Device::compute` が返す `ComputeOps::create_pipeline` と `create_pipeline_checked` を呼び、返る `ContractError` の値を照らす。
//! どの試験も Metal の device に触るので ignore を付け、専用の device の回でだけ流す。
//! どの試験も本体を別のスレッドで流し、上限の時間を過ぎたら失敗とする。
//! macOS 以外ではこのファイルは 0 件になる。説明は `docs/metal-unsupported-input.md`。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, CudaCOptions, PipelineInput};
use std::sync::mpsc;
use std::time::Duration;

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// 受け付ける compute の MSL。
const KERNEL: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void k(device float* out [[buffer(0)]], uint tid [[thread_position_in_grid]]) { out[tid] = 1.0; }\n";

/// 何もしない compute の入口 `k` の SPIR-V の語の列（`Shader`・`Logical GLSL450`・`GLCompute`・`LocalSize 1 1 1`）。
const SPIRV_WORDS: [u32; 34] = [
    0x0723_0203, // magic
    0x0001_0000, // version 1.0
    0,           // generator
    5,           // id bound
    0,           // schema
    0x0002_0011, // OpCapability
    1,           // Shader
    0x0003_000E, // OpMemoryModel
    0,           // Logical
    1,           // GLSL450
    0x0004_000F, // OpEntryPoint
    5,           // GLCompute
    3,           // %3
    0x0000_006B, // "k"
    0x0006_0010, // OpExecutionMode
    3,           // %3
    17,          // LocalSize
    1,
    1,
    1,
    0x0002_0013, // OpTypeVoid
    1,           // %1
    0x0003_0021, // OpTypeFunction
    2,           // %2
    1,           // returns %1
    0x0005_0036, // OpFunction
    1,           // result type %1
    3,           // result %3
    0,           // control none
    2,           // function type %2
    0x0002_00F8, // OpLabel
    4,           // %4
    0x0001_00FD, // OpReturn
    0x0001_0038, // OpFunctionEnd
];

/// `CudaCWithOptions` の入力に渡す置き場所の並び。
const INCLUDE_PATHS: [&str; 1] = ["include"];

/// 引数の無い CUDA C の kernel `k`。
const CUDA_C: &str = "extern \"C\" __global__ void k() {}";

/// 引数の無い PTX の入口 `k`。
const PTX: &str =
    ".version 7.0\n.target sm_52\n.address_size 64\n.visible .entry k()\n{\n\tret;\n}\n";

/// DXBC のコンテナの見出しだけの 32 バイト（`DXBC`・0 の digest・版 1.0・全体の長さ 32・部の数 0）。
const DXBC: [u8; 32] = [
    0x44, 0x58, 0x42, 0x43, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x01, 0x00, 0x00, 0x00,
    0x20, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// 受け付けた形の入力の生成の失敗の `kind` の一覧。
const GENERATION_KINDS: [&str; 5] = [
    "msl",
    "render-pipeline",
    "metallib",
    "binary-archive",
    "compute-pipeline",
];

/// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
fn within(body: impl FnOnce() + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        body();
        let _ = sender.send(());
    });
    match receiver.recv_timeout(LIMIT) {
        Ok(()) => {
            let _ = handle.join();
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            if let Err(payload) = handle.join() {
                std::panic::resume_unwind(payload);
            }
            panic!("the test body ended without reporting");
        }
        Err(mpsc::RecvTimeoutError::Timeout) => {
            panic!("the test body did not end within {LIMIT:?}")
        }
    }
}

/// `Graphics` の device を作る。`Box<dyn Device>` は `Debug` を持たないので `match` で取り出す。
fn new_device() -> Box<dyn Device> {
    match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::Graphics,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(device) => device,
        Err(e) => panic!("request must succeed: {e:?}"),
    }
}

/// 他の言語の中身の整った入力。どれも引数を持たない入口 `k` で、拒否の原因は言語だけ。
fn well_formed_unsupported_inputs() -> Vec<(&'static str, PipelineInput<'static>)> {
    vec![
        (
            "SpirV",
            PipelineInput::SpirV {
                words: &SPIRV_WORDS,
                entry_point: "k",
            },
        ),
        (
            "CudaC",
            PipelineInput::CudaC {
                source: CUDA_C,
                entry_point: "k",
            },
        ),
        (
            "CudaCWithOptions",
            PipelineInput::CudaCWithOptions {
                source: CUDA_C,
                entry_point: "k",
                options: CudaCOptions::new()
                    .with_include_paths(&INCLUDE_PATHS)
                    .with_fmad(false)
                    .with_seed(7),
            },
        ),
        (
            "Ptx",
            PipelineInput::Ptx {
                source: PTX,
                entry_point: "k",
            },
        ),
        (
            "Dxil",
            PipelineInput::Dxil {
                bytes: &DXBC,
                entry_point: "k",
            },
        ),
    ]
}

/// `create_pipeline` を呼び、`ArtifactRejected` の `(kind, reason)` を返す。ほかの値は名前を付けて panic する。
fn rejected(
    device: &dyn Device,
    name: &str,
    input: PipelineInput<'_>,
    slots: Vec<u32>,
) -> (String, String) {
    let compute = device.compute().expect("compute ops");
    match compute.create_pipeline(input, &BindingLayout::new(slots)) {
        Err(ContractError::ArtifactRejected { kind, reason }) => (kind.to_string(), reason),
        Err(other) => panic!("{name}: expected ArtifactRejected, got {other:?}"),
        Ok(_) => panic!("{name}: expected ArtifactRejected, got Ok"),
    }
}

/// `reason` を英数字以外で語に分けた集合に、`word` が丸ごとあるか。
fn has_word(reason: &str, word: &str) -> bool {
    reason
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .any(|t| t == word)
}

// BUILD-66
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn well_formed_inputs_of_other_languages_are_rejected_as_unsupported_input() {
    within(|| {
        let device = new_device();
        for (name, input) in well_formed_unsupported_inputs() {
            let (kind, reason) = rejected(device.as_ref(), name, input, vec![]);
            assert_eq!(kind, "unsupported-input", "{name}");
            assert!(!reason.is_empty(), "{name}: reason is empty");
            assert!(has_word(&reason, name), "{name}: {reason}");
            for accepted in [
                "Msl",
                "MslSpecialized",
                "MslWithOptions",
                "MslSpecializedWithOptions",
                "Metallib",
            ] {
                assert!(has_word(&reason, accepted), "{name}: {accepted}: {reason}");
            }
        }
        let compute = device.compute().expect("compute ops");
        let valid = PipelineInput::Msl {
            source: KERNEL,
            entry_point: "k",
        };
        assert!(
            compute
                .create_pipeline(valid, &BindingLayout::new(vec![0]))
                .is_ok(),
            "a valid MSL must still be accepted after the rejections"
        );
    });
}

// BUILD-66
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_failed_generation_is_told_apart_from_an_unsupported_input_by_kind() {
    within(|| {
        let device = new_device();
        let missing = PipelineInput::Msl {
            source: KERNEL,
            entry_point: "no_such",
        };
        let (missing_kind, _) = rejected(device.as_ref(), "missing entry", missing, vec![0]);
        assert_eq!(missing_kind, "msl");
        assert_ne!(missing_kind, "unsupported-input");
        assert!(GENERATION_KINDS.contains(&missing_kind.as_str()));
        for (name, input) in well_formed_unsupported_inputs() {
            let (kind, _) = rejected(device.as_ref(), name, input, vec![]);
            assert_eq!(kind, "unsupported-input", "{name}");
            assert!(!GENERATION_KINDS.contains(&kind.as_str()), "{name}");
            assert_ne!(kind, missing_kind, "{name}");
        }
    });
}

/// `create_pipeline_checked` を呼び、`ArtifactRejected` の `(kind, reason)` を返す。ほかの値は形を付けて panic する。
fn rejected_checked(
    device: &dyn Device,
    name: &str,
    form: &str,
    input: PipelineInput<'_>,
    slots: Vec<u32>,
    declared: &[fandhe_silicon_core::execution::OperandSpec<'_>],
) -> (String, String) {
    let compute = device.compute().expect("compute ops");
    match compute.create_pipeline_checked(input, &BindingLayout::new(slots), declared) {
        Err(ContractError::ArtifactRejected { kind, reason }) => (kind.to_string(), reason),
        Err(other) => panic!("{name} ({form}): expected ArtifactRejected, got {other:?}"),
        Ok(_) => panic!("{name} ({form}): expected ArtifactRejected, got Ok"),
    }
}

// ART-14
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn well_formed_inputs_of_other_languages_are_rejected_by_create_pipeline_checked() {
    use fandhe_silicon_core::execution::{DType, OperandSpec};
    within(|| {
        let device = new_device();
        let declared = [OperandSpec {
            slot: 0,
            dtype: DType::F32,
            shape: &[1],
            stride: &[1],
            alignment: 4,
        }];
        for form in ["empty", "declared"] {
            for (name, input) in well_formed_unsupported_inputs() {
                let (kind, reason) = if form == "empty" {
                    rejected_checked(device.as_ref(), name, form, input, vec![], &[])
                } else {
                    rejected_checked(device.as_ref(), name, form, input, vec![0], &declared)
                };
                assert_eq!(kind, "unsupported-input", "{name} ({form})");
                assert!(!reason.is_empty(), "{name} ({form}): reason is empty");
                assert!(has_word(&reason, name), "{name} ({form}): {reason}");
                for accepted in [
                    "Msl",
                    "MslSpecialized",
                    "MslWithOptions",
                    "MslSpecializedWithOptions",
                    "Metallib",
                ] {
                    assert!(
                        has_word(&reason, accepted),
                        "{name} ({form}): {accepted}: {reason}"
                    );
                }
            }
        }
        let compute = device.compute().expect("compute ops");
        let valid = PipelineInput::Msl {
            source: KERNEL,
            entry_point: "k",
        };
        assert!(
            compute
                .create_pipeline(valid, &BindingLayout::new(vec![0]))
                .is_ok(),
            "a valid MSL must still be accepted after the rejections"
        );
    });
}

// ART-14
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn create_pipeline_and_create_pipeline_checked_reject_each_input_with_the_same_value() {
    within(|| {
        let device = new_device();
        let plain = well_formed_unsupported_inputs();
        let checked = well_formed_unsupported_inputs();
        for ((name, input), (_, input_checked)) in plain.into_iter().zip(checked) {
            let expected = rejected(device.as_ref(), name, input, vec![]);
            let actual =
                rejected_checked(device.as_ref(), name, "empty", input_checked, vec![], &[]);
            assert_eq!(actual, expected, "{name}");
        }
    });
}
