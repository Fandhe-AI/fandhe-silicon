//! Metal の背後実装の描画のパイプラインの作成を、公開の口だけから確かめる（TASK-842 のポインタ）。
//!
//! `Profile::Graphics` の device の `graphics()` から得た 2 つの口と、要求の宣言が空の 2 つの口がパイプラインを作ること、
//! 描画の handle を dispatch に渡すと拒まれること、模擬のロストの後は入力を照らす前に拒まれることを確かめる。
//! 表の中身と、受けない入力ごとの値は `backend_metal` の中の試験が持つ。
//! どの試験も Metal の device に触るので `#[ignore]` を付け、専用の実機の回でだけ流す。
//! macOS 以外ではこのファイルは 0 件になる。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, DeviceLostReason};
use fandhe_silicon_core::execution::{BindingLayout, PipelineHandle, PipelineInput};
use fandhe_silicon_core::fault::{HookFault, inject};
use fandhe_silicon_core::graphics::{DepthFormat, GraphicsOps};
use fandhe_silicon_core::memory::BufferUsage;

/// 頂点の関数 2 つとフラグメントの関数 1 つ。slot 0 が頂点の並び、slot 1 が倍率。
const SHADERS: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    vertex float4 first_vertex(uint id [[vertex_id]], const device float4* points [[buffer(0)]],\n\
        constant float4& scale [[buffer(1)]]) {\n\
        return points[id] * scale;\n\
    }\n\
    vertex float4 second_vertex(uint id [[vertex_id]], const device float4* points [[buffer(0)]],\n\
        constant float4& scale [[buffer(1)]]) {\n\
        return points[id] + scale;\n\
    }\n\
    fragment float4 flat_fragment() { return float4(1.0); }\n";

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

fn graphics(device: &dyn Device) -> &dyn GraphicsOps {
    device.graphics().expect("graphics ops")
}

fn msl(entry_point: &str) -> PipelineInput<'_> {
    PipelineInput::Msl {
        source: SHADERS,
        entry_point,
    }
}

fn layout() -> BindingLayout {
    BindingLayout::new(vec![0, 1])
}

/// 番号がどれも違い、device の識別子が同じ device のバッファの値と等しいことを照らす。
fn assert_distinct_and_owned(device: &dyn Device, pipelines: &[PipelineHandle]) {
    let memory = device.memory();
    let buffer = memory.allocate(16, BufferUsage::STORAGE).expect("allocate");
    for (at, pipeline) in pipelines.iter().enumerate() {
        assert_eq!(pipeline.__backend_device_id(), buffer.__backend_device_id());
        for other in &pipelines[..at] {
            assert_ne!(pipeline.__backend_id(), other.__backend_id());
        }
    }
    memory.free(buffer);
}

// REND-3
/// 頂点関数を変えた 2 回の `create_render_pipeline` が、番号の違う 2 つの handle を返す。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn graphics_device_creates_two_pipelines_from_two_vertex_functions() {
    let device = new_device();
    let pipelines = ["first_vertex", "second_vertex"].map(|vertex| {
        graphics(device.as_ref())
            .create_render_pipeline(msl(vertex), msl("flat_fragment"), &layout())
            .expect("render pipeline")
    });
    assert_distinct_and_owned(device.as_ref(), &pipelines);
}

// REND-5
/// `create_render_pipeline_with_depth` が、`Depth32Float` で handle を返す。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn graphics_device_creates_a_pipeline_with_depth() {
    let device = new_device();
    let pipeline = graphics(device.as_ref())
        .create_render_pipeline_with_depth(
            msl("first_vertex"),
            msl("flat_fragment"),
            &layout(),
            DepthFormat::Depth32Float,
        )
        .expect("render pipeline with depth");
    assert_distinct_and_owned(device.as_ref(), &[pipeline]);
}

/// 要求の宣言が空なら、宣言を受ける 2 つの口もパイプラインを作る。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn empty_requirements_create_pipelines_through_both_entry_points() {
    let device = new_device();
    let ops = graphics(device.as_ref());
    let plain = ops
        .create_render_pipeline_with_requirements(
            msl("first_vertex"),
            msl("flat_fragment"),
            &layout(),
            &[],
        )
        .expect("render pipeline");
    let depth = ops
        .create_render_pipeline_with_depth_and_requirements(
            msl("first_vertex"),
            msl("flat_fragment"),
            &layout(),
            DepthFormat::Depth32Float,
            &[],
        )
        .expect("render pipeline with depth");
    assert_distinct_and_owned(device.as_ref(), &[plain, depth]);
}

/// 描画のパイプラインの handle を `dispatch_ex` に渡すと、compute の表に無い handle として拒まれる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_render_pipeline_is_rejected_by_dispatch() {
    let device = new_device();
    let pipeline = graphics(device.as_ref())
        .create_render_pipeline(msl("first_vertex"), msl("flat_fragment"), &layout())
        .expect("render pipeline");
    let queue = device.queue();
    let mut encoder = queue.create_encoder();
    assert_eq!(
        queue.dispatch_ex(&mut encoder, &pipeline, &[], &[], [1; 3], [1; 3], &[]),
        Err(ContractError::InvalidArgument(
            "pipeline handle is not in this device's table".into()
        ))
    );
}

/// 模擬のロストの後は、2 つの口とも、受ける入力にも、受けない入力と重複した slot にも、その時点の世代の `DeviceLost` を返す。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn creation_after_a_simulated_loss_is_device_lost_before_the_input_checks() {
    let device = new_device();
    let ops = graphics(device.as_ref());
    let before = device.generation();
    if let Err(e) = inject(
        device.fault_hooks(),
        HookFault::DeviceLost(DeviceLostReason::Unknown),
    ) {
        panic!("loss must be injected: {e:?}");
    }
    let generation = device.generation();
    assert_ne!(generation, before);
    let ptx = || PipelineInput::Ptx {
        source: "",
        entry_point: "first_vertex",
    };
    for slots in [vec![0, 1], vec![0, 0]] {
        let layout = BindingLayout::new(slots);
        for unaccepted in [false, true] {
            let vertex = || {
                if unaccepted {
                    ptx()
                } else {
                    msl("first_vertex")
                }
            };
            let lost = Err(ContractError::DeviceLost { generation });
            assert_eq!(
                ops.create_render_pipeline(vertex(), msl("flat_fragment"), &layout)
                    .map(|_| ()),
                lost
            );
            assert_eq!(
                ops.create_render_pipeline_with_depth(
                    vertex(),
                    msl("flat_fragment"),
                    &layout,
                    DepthFormat::Depth32Float,
                )
                .map(|_| ()),
                lost
            );
        }
    }
}
