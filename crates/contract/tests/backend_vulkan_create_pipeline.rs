//! Vulkan の背後実装の `create_pipeline` の確認（TASK-790 のポインタ）。
//!
//! compute の口と問合せの値、入力の種類・`BindingLayout`・入口名の拒否、生成の門、模擬のロストの後の値を、
//! 公開の口だけで確かめる。
//! どの試験も device に触るので `#[ignore]` を付け、`--ignored` のときだけ走る。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::compute_extension::ComputeExtensionValues;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, DeviceLostReason};
use fandhe_silicon_core::execution::{
    BindingLayout, ComputeOps, CudaCOptions, FunctionConstant, FunctionConstantValue,
    MslFloatFunctions, MslMathMode, PipelineInput,
};
use fandhe_silicon_core::fault::{HookFault, inject};
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::pipeline_input_kind::PipelineInputKinds;

/// 入口 `k` が何もしない compute の SPIR-V。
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

const CONSTANTS: [FunctionConstant; 1] = [FunctionConstant {
    index: 0,
    value: FunctionConstantValue::U32(4),
}];

const DXIL: [u8; 4] = *b"DXBC";

/// `ComputeOnly` の device を作る。`Box<dyn Device>` は `Debug` を持たないので `match` で取り出す。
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

/// `compute()` の口。無ければ落とす。
fn compute(device: &dyn Device) -> &dyn ComputeOps {
    match device.compute() {
        Some(ops) => ops,
        None => panic!("compute() must be Some"),
    }
}

/// `create_pipeline` を呼び、印を捨てた結果を返す。
fn create(
    device: &dyn Device,
    input: PipelineInput<'_>,
    slots: &[u32],
) -> Result<(), ContractError> {
    compute(device)
        .create_pipeline(input, &BindingLayout::new(slots.to_vec()))
        .map(|_| ())
}

fn spirv(entry_point: &str) -> PipelineInput<'_> {
    PipelineInput::SpirV {
        words: &SPIRV_WORDS,
        entry_point,
    }
}

fn wgsl() -> PipelineInput<'static> {
    PipelineInput::Wgsl {
        source: "@compute @workgroup_size(1) fn k() {}",
        entry_point: "k",
    }
}

fn unsupported() -> ContractError {
    ContractError::Unsupported {
        op: "create_pipeline",
        backend: BackendKind::Vulkan,
    }
}

/// `SpirV`・`Wgsl` のほかの 9 種。
fn other_inputs() -> [PipelineInput<'static>; 9] {
    [
        PipelineInput::Msl {
            source: "s",
            entry_point: "k",
        },
        PipelineInput::CudaC {
            source: "s",
            entry_point: "k",
        },
        PipelineInput::Ptx {
            source: "s",
            entry_point: "k",
        },
        PipelineInput::Dxil {
            bytes: &DXIL,
            entry_point: "k",
        },
        PipelineInput::MslSpecialized {
            source: "s",
            entry_point: "k",
            function_constants: &CONSTANTS,
        },
        PipelineInput::MslWithOptions {
            source: "s",
            entry_point: "k",
            math_mode: MslMathMode::Safe,
        },
        PipelineInput::MslSpecializedWithOptions {
            source: "s",
            entry_point: "k",
            function_constants: &CONSTANTS,
            math_mode: MslMathMode::Safe,
            float_functions: MslFloatFunctions::Precise,
        },
        PipelineInput::CudaCWithOptions {
            source: "s",
            entry_point: "k",
            options: CudaCOptions::new(),
        },
        PipelineInput::Metallib {
            bytes: b"MTLB",
            entry_point: "k",
        },
    ]
}

/// `ComputeOnly` の device に compute の口があり、受け付ける種類は空で、compute の拡張の値は全欄が値なし。
#[test]
#[ignore = "requires a Vulkan device"]
fn compute_port_is_present_and_accepts_no_inputs() {
    let device = new_device();
    assert!(device.compute().is_some());
    assert_eq!(device.accepted_pipeline_inputs(), PipelineInputKinds::new());
    assert_eq!(
        compute(device.as_ref()).compute_extension_values(),
        ComputeExtensionValues::new()
    );
}

/// 照らしを通る `SpirV` と `Wgsl` は `Unsupported` で、その後も device を使える。
#[test]
#[ignore = "requires a Vulkan device"]
fn spirv_and_wgsl_are_unsupported() {
    let device = new_device();
    for _ in 0..2 {
        assert_eq!(
            create(device.as_ref(), spirv("k"), &[0]),
            Err(unsupported())
        );
        assert_eq!(create(device.as_ref(), wgsl(), &[0]), Err(unsupported()));
    }
    match device.memory().allocate(16, BufferUsage::STORAGE) {
        Ok(buffer) => device.memory().free(buffer),
        Err(e) => panic!("allocate must succeed: {e:?}"),
    }
}

/// ほかの 9 種は `ArtifactRejected` で、11 種とも問合せの値と生成の成否が一致する。
#[test]
#[ignore = "requires a Vulkan device"]
fn other_inputs_are_rejected_as_artifacts() {
    let device = new_device();
    for input in other_inputs() {
        let name = input.kind();
        match create(device.as_ref(), input, &[0]) {
            Err(ContractError::ArtifactRejected { kind, .. }) => {
                assert_eq!(kind, "unsupported-input", "{name:?}");
            }
            other => panic!("{name:?}: expected ArtifactRejected, got {other:?}"),
        }
    }
    for input in other_inputs().into_iter().chain([spirv("k"), wgsl()]) {
        let name = input.kind();
        let accepted = device.accepted_pipeline_inputs().contains(name);
        let created = create(device.as_ref(), input, &[0]);
        assert_eq!(accepted, created.is_ok(), "{name:?}");
    }
}

/// 重複した `slots` と NUL を含む入口名は `InvalidArgument`。入力の種類の誤りは重複より先に返る。
#[test]
#[ignore = "requires a Vulkan device"]
fn layout_and_entry_point_are_checked_before_the_gate() {
    let device = new_device();
    assert_eq!(
        create(device.as_ref(), spirv("k"), &[1, 1]),
        Err(ContractError::InvalidArgument(
            "duplicate slot in binding layout: 1".to_string()
        ))
    );
    assert_eq!(
        create(device.as_ref(), spirv("k\0"), &[0]),
        Err(ContractError::InvalidArgument(
            "entry point must not contain a NUL byte".to_string()
        ))
    );
    for input in other_inputs() {
        let name = input.kind();
        match create(device.as_ref(), input, &[1, 1]) {
            Err(ContractError::ArtifactRejected { kind, .. }) => {
                assert_eq!(kind, "unsupported-input", "{name:?}");
            }
            other => panic!("{name:?}: expected ArtifactRejected, got {other:?}"),
        }
    }
}

/// 模擬のロストの後は、妥当な入力も誤った入力も device の世代の `DeviceLost`。
#[test]
#[ignore = "requires a Vulkan device"]
fn create_pipeline_after_the_loss_returns_device_lost() {
    let device = new_device();
    if let Err(e) = inject(
        device.fault_hooks(),
        HookFault::DeviceLost(DeviceLostReason::Unknown),
    ) {
        panic!("loss must be injected: {e:?}");
    }
    let lost = Err(ContractError::DeviceLost {
        generation: device.generation(),
    });
    assert_eq!(create(device.as_ref(), spirv("k"), &[0]), lost);
    assert_eq!(create(device.as_ref(), spirv("k\0"), &[1, 1]), lost);
    for input in other_inputs() {
        let name = input.kind();
        assert_eq!(create(device.as_ref(), input, &[0]), lost, "{name:?}");
    }
}

// TASK-519 のポインタ。
/// 公開の `Device` の `compute()` から `pipeline_cache_key` に届き、同じ入力で同じキーを返す。模擬のロストの後も同じ。
#[test]
#[ignore = "requires a Vulkan device"]
fn pipeline_cache_key_reaches_through_the_public_device() {
    let device = new_device();
    let compute = compute(device.as_ref());
    let input = PipelineInput::SpirV {
        words: &SPIRV_WORDS,
        entry_point: "k",
    };
    let first = compute.pipeline_cache_key(&input, false).expect("a key");
    assert_eq!(compute.pipeline_cache_key(&input, false), Some(first));
    assert_eq!(first.compiler_id, "vulkan-driver");
    assert_eq!(first.target, "spirv");
    println!("specialization_hash={:#018x}", first.specialization_hash);
    assert_eq!(
        inject(
            device.fault_hooks(),
            HookFault::DeviceLost(DeviceLostReason::Unknown)
        ),
        Ok(())
    );
    assert_eq!(compute.pipeline_cache_key(&input, false), Some(first));
}
