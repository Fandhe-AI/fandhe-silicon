//! Vulkan の背後実装の描画パイプラインの生成（TASK-871 のポインタ）と描画の呼び出し（TASK-873 のポインタ）と投入（TASK-874 のポインタ）と描画先からの写し（TASK-603 のポインタ）の確認。
//!
//! 入力の種類・`BindingLayout` の拒否、照らしを通った入力の値、模擬のロストの後の値を、公開の口だけで確かめる。
//! どの試験も device に触るので、`--ignored` のときだけ走る。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, DeviceLostReason};
use fandhe_silicon_core::execution::{
    BindingLayout, CudaCOptions, FunctionConstant, FunctionConstantValue, MslFloatFunctions,
    MslMathMode, PipelineHandle, PipelineInput,
};
use fandhe_silicon_core::fault::{HookFault, inject};
use fandhe_silicon_core::graphics::{DepthFormat, GraphicsOps, PixelFormat};
use fandhe_silicon_core::memory::BufferUsage;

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

/// `Profile::Graphics` の device を作る。
fn new_device() -> Box<dyn Device> {
    match VulkanDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile: Profile::Graphics,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(device) => device,
        Err(e) => panic!("request must succeed: {e:?}"),
    }
}

/// `graphics()` の口。無ければ落とす。
fn graphics(device: &dyn Device) -> &dyn GraphicsOps {
    match device.graphics() {
        Some(ops) => ops,
        None => panic!("graphics() must be Some"),
    }
}

fn spirv() -> PipelineInput<'static> {
    PipelineInput::SpirV {
        words: &SPIRV_WORDS,
        entry_point: "k",
    }
}

fn wgsl() -> PipelineInput<'static> {
    PipelineInput::Wgsl {
        source: "@compute @workgroup_size(1) fn k() {}",
        entry_point: "k",
    }
}

/// `SpirV`・`Wgsl`・`WgslWithOptions` のほかの 9 種。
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

/// 2 つの口を同じ引数で呼び、操作名と結果の組を返す。
fn create_both(
    device: &dyn Device,
    vs: impl Fn() -> PipelineInput<'static>,
    fs: impl Fn() -> PipelineInput<'static>,
    slots: &[u32],
) -> [(&'static str, Result<(), ContractError>); 2] {
    let ops = graphics(device);
    let layout = BindingLayout::new(slots.to_vec());
    [
        (
            "create_render_pipeline",
            ops.create_render_pipeline(vs(), fs(), &layout).map(|_| ()),
        ),
        (
            "create_render_pipeline_with_depth",
            ops.create_render_pipeline_with_depth(vs(), fs(), &layout, DepthFormat::Depth32Float)
                .map(|_| ()),
        ),
    ]
}

/// `other_inputs` の `index` 番目。呼び出しごとに作り直す。
fn other(index: usize) -> PipelineInput<'static> {
    match other_inputs().into_iter().nth(index) {
        Some(input) => input,
        None => panic!("no input at {index}"),
    }
}

fn msl() -> PipelineInput<'static> {
    other(0)
}

fn unsupported(op: &'static str) -> ContractError {
    ContractError::Unsupported {
        op,
        backend: BackendKind::Vulkan,
    }
}

/// 2 つの口とも、`stage` の段の `unsupported-input` の拒否。
fn assert_rejected(results: [(&'static str, Result<(), ContractError>); 2], stage: &str) {
    for (op, result) in results {
        match result {
            Err(ContractError::ArtifactRejected { kind, reason }) => {
                assert_eq!(kind, "unsupported-input", "{op} {stage}");
                assert!(
                    reason.starts_with(&format!("{stage} stage: ")),
                    "{op}: {reason}"
                );
            }
            other => panic!("{op} {stage}: expected ArtifactRejected, got {other:?}"),
        }
    }
}

/// 照らしを通る `SpirV` の組は呼んだ操作の名前の `Unsupported` で、その後も描画先を作れる。
#[test]
#[ignore = "requires a Vulkan device"]
fn accepted_shapes_are_unsupported_through_both_entry_points() {
    let device = new_device();
    for slots in [&[0][..], &[0, 1]] {
        for (op, result) in create_both(device.as_ref(), spirv, spirv, slots) {
            assert_eq!(result, Err(unsupported(op)), "{slots:?}");
        }
    }
    let ops = graphics(device.as_ref());
    match ops.create_offscreen_target(64, 64, PixelFormat::Rgba8Unorm) {
        Ok(target) => ops.destroy_offscreen_target(target),
        Err(e) => panic!("create_offscreen_target must succeed: {e:?}"),
    }
}

/// 単体試験のほかのビルドでは、`submit_render` は記録先を照らす前に `Unsupported`、模擬のロストの後は `DeviceLost` を返す。
/// 渡した記録先が破棄されるので、描画先はその場で手放せる。
#[test]
#[ignore = "requires a Vulkan device"]
fn submission_is_unsupported_outside_unit_tests() {
    let device = new_device();
    let other = new_device();
    let ops = graphics(device.as_ref());
    let target = match ops.create_offscreen_target(64, 64, PixelFormat::Rgba8Unorm) {
        Ok(target) => target,
        Err(e) => panic!("create_offscreen_target must succeed: {e:?}"),
    };
    let encoder = ops.create_render_encoder(&target);
    let foreign = graphics(other.as_ref()).create_render_encoder(&target);
    for encoder in [encoder, foreign] {
        assert_eq!(
            ops.submit_render(encoder, &[]).err(),
            Some(unsupported("submit_render"))
        );
    }
    let encoder = ops.create_render_encoder(&target);
    ops.destroy_offscreen_target(target);
    assert_eq!(device.memory().pending_release_count(), Some(0));
    if let Err(e) = inject(
        device.fault_hooks(),
        HookFault::DeviceLost(DeviceLostReason::Unknown),
    ) {
        panic!("loss must be injected: {e:?}");
    }
    assert_eq!(
        ops.submit_render(encoder, &[]).err(),
        Some(ContractError::DeviceLost {
            generation: device.generation()
        })
    );
}

/// 単体試験のほかのビルドでは、`copy_target_to_buffer` は、別の device の描画先に `DeviceMismatch`、ほかは記録先とバッファを
/// 照らす前に `Unsupported`、模擬のロストの後は `DeviceLost` を返す。記録先は変わらない。
#[test]
#[ignore = "requires a Vulkan device"]
fn target_copies_are_unsupported_outside_unit_tests() {
    let device = new_device();
    let other = new_device();
    let ops = graphics(device.as_ref());
    let new_target =
        |ops: &dyn GraphicsOps| match ops.create_offscreen_target(4, 4, PixelFormat::Rgba8Unorm) {
            Ok(target) => target,
            Err(e) => panic!("create_offscreen_target must succeed: {e:?}"),
        };
    let target = new_target(ops);
    let foreign = new_target(graphics(other.as_ref()));
    // `UPLOAD` が無く、長さも足りないバッファ。
    let dst = match device.memory().allocate(4, BufferUsage::STORAGE) {
        Ok(buffer) => buffer,
        Err(e) => panic!("allocate must succeed: {e:?}"),
    };
    let mut encoder = device.queue().create_encoder();
    assert_eq!(
        ops.copy_target_to_buffer(&mut encoder, &target, &dst, 0),
        Err(unsupported("copy_target_to_buffer"))
    );
    assert_eq!(
        ops.copy_target_to_buffer(&mut encoder, &foreign, &dst, 0),
        Err(ContractError::DeviceMismatch)
    );
    assert!(
        format!("{encoder:?}").contains("recorded: 0"),
        "{encoder:?}"
    );
    if let Err(e) = inject(
        device.fault_hooks(),
        HookFault::DeviceLost(DeviceLostReason::Unknown),
    ) {
        panic!("loss must be injected: {e:?}");
    }
    assert_eq!(
        ops.copy_target_to_buffer(&mut encoder, &foreign, &dst, 0),
        Err(ContractError::DeviceLost {
            generation: device.generation()
        })
    );
}

/// 単体試験のほかのビルドでは、`draw`・`draw_ex` は引数を照らす前に `Unsupported` を返す。
#[test]
#[ignore = "requires a Vulkan device"]
fn draws_are_unsupported_outside_unit_tests() {
    let device = new_device();
    let ops = graphics(device.as_ref());
    let target = match ops.create_offscreen_target(64, 64, PixelFormat::Rgba8Unorm) {
        Ok(target) => target,
        Err(e) => panic!("create_offscreen_target must succeed: {e:?}"),
    };
    let vertices = match device.memory().allocate(48, BufferUsage::STORAGE) {
        Ok(buffer) => buffer,
        Err(e) => panic!("allocate must succeed: {e:?}"),
    };
    let pipeline = PipelineHandle::__backend_new(1, 0);
    let mut encoder = ops.create_render_encoder(&target);
    assert_eq!(
        ops.draw(&mut encoder, &pipeline, &vertices, 3),
        Err(unsupported("draw"))
    );
    assert_eq!(
        ops.draw_ex(&mut encoder, &pipeline, &vertices, 3, &[]),
        Err(unsupported("draw_ex"))
    );
}

/// 単体試験のほかのビルドでも、模擬のロストの後の `draw`・`draw_ex` は `DeviceLost`。
#[test]
#[ignore = "requires a Vulkan device"]
fn a_draw_after_the_loss_returns_device_lost() {
    let device = new_device();
    let ops = graphics(device.as_ref());
    let target = match ops.create_offscreen_target(64, 64, PixelFormat::Rgba8Unorm) {
        Ok(target) => target,
        Err(e) => panic!("create_offscreen_target must succeed: {e:?}"),
    };
    let vertices = match device.memory().allocate(48, BufferUsage::STORAGE) {
        Ok(buffer) => buffer,
        Err(e) => panic!("allocate must succeed: {e:?}"),
    };
    let pipeline = PipelineHandle::__backend_new(1, 0);
    let mut encoder = ops.create_render_encoder(&target);
    if let Err(e) = inject(
        device.fault_hooks(),
        HookFault::DeviceLost(DeviceLostReason::Unknown),
    ) {
        panic!("loss must be injected: {e:?}");
    }
    let lost = Err(ContractError::DeviceLost {
        generation: device.generation(),
    });
    assert_eq!(ops.draw(&mut encoder, &pipeline, &vertices, 3), lost);
    assert_eq!(
        ops.draw_ex(&mut encoder, &pipeline, &vertices, 3, &[]),
        lost
    );
}

/// `SpirV`・`Wgsl`・`WgslWithOptions` のほかの 8 種は段の名前を持つ拒否で、`Wgsl` は `Unsupported`。両方の段が悪いときは頂点。
#[test]
#[ignore = "requires a Vulkan device"]
fn other_inputs_are_rejected_with_the_stage() {
    let device = new_device();
    let d = device.as_ref();
    for index in 0..other_inputs().len() {
        let bad = move || other(index);
        assert_rejected(create_both(d, bad, spirv, &[0]), "vertex");
        assert_rejected(create_both(d, spirv, bad, &[0]), "fragment");
        assert_rejected(create_both(d, bad, wgsl, &[0]), "vertex");
    }
    for results in [
        create_both(d, wgsl, spirv, &[0]),
        create_both(d, spirv, wgsl, &[0]),
        create_both(d, wgsl, msl, &[0]),
    ] {
        for (op, result) in results {
            assert_eq!(result, Err(unsupported(op)));
        }
    }
}

/// 番号 0 の無い `slots` と重複した `slots` は `InvalidArgument`。
#[test]
#[ignore = "requires a Vulkan device"]
fn layouts_without_slot_zero_are_invalid() {
    let device = new_device();
    let no_zero = "binding layout must contain slot 0 for the vertex buffer";
    for (slots, message) in [
        (&[][..], no_zero),
        (&[1], no_zero),
        (&[0, 0], "duplicate slot in binding layout: 0"),
    ] {
        for (op, result) in create_both(device.as_ref(), spirv, spirv, slots) {
            assert_eq!(
                result,
                Err(ContractError::InvalidArgument(message.to_string())),
                "{op} {slots:?}"
            );
        }
    }
}

/// 宣言が空の `_with_requirements` の 2 つは、宣言を受けない口と同じ値を返す。
#[test]
#[ignore = "requires a Vulkan device"]
fn empty_requirements_reach_the_same_checks() {
    let device = new_device();
    let d = device.as_ref();
    let ops = graphics(d);
    type Input = fn() -> PipelineInput<'static>;
    let cases: [(Input, &[u32]); 4] = [(spirv, &[0]), (msl, &[0]), (wgsl, &[0]), (spirv, &[1])];
    for (vs, slots) in cases {
        let layout = BindingLayout::new(slots.to_vec());
        let [(_, plain), (_, with_depth)] = create_both(d, vs, spirv, slots);
        assert!(plain.is_err() && with_depth.is_err(), "{slots:?}");
        assert_eq!(
            ops.create_render_pipeline_with_requirements(vs(), spirv(), &layout, &[])
                .map(|_| ()),
            plain,
            "{slots:?}"
        );
        assert_eq!(
            ops.create_render_pipeline_with_depth_and_requirements(
                vs(),
                spirv(),
                &layout,
                DepthFormat::Depth32Float,
                &[],
            )
            .map(|_| ()),
            with_depth,
            "{slots:?}"
        );
    }
}

/// 模擬のロストの後は、受ける形も誤った入力もその時点の世代の `DeviceLost`。
#[test]
#[ignore = "requires a Vulkan device"]
fn creation_after_the_loss_returns_device_lost() {
    let device = new_device();
    let d = device.as_ref();
    if let Err(e) = inject(
        d.fault_hooks(),
        HookFault::DeviceLost(DeviceLostReason::Unknown),
    ) {
        panic!("loss must be injected: {e:?}");
    }
    let lost = Err(ContractError::DeviceLost {
        generation: d.generation(),
    });
    let mut results = vec![
        create_both(d, spirv, spirv, &[0]),
        create_both(d, wgsl, spirv, &[0]),
        create_both(d, spirv, spirv, &[1]),
        create_both(d, spirv, spirv, &[0, 0]),
    ];
    for index in 0..other_inputs().len() {
        results.push(create_both(d, move || other(index), spirv, &[0]));
    }
    for (op, result) in results.into_iter().flatten() {
        assert_eq!(result, lost, "{op}");
    }
}
