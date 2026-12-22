//! Metal の背後実装で、別の device の描画先の拒否を、公開の口だけから確かめる（TASK-384 のポインタ）。
//! 対象は記録先の作成と、描画先からバッファへの写しの記録。
//!
//! 記録先の作成は `Result` を返さないので、拒否は返った記録先への `draw`・`draw_ex` の `DeviceMismatch` で見る。
//! 写しの記録は `Result` を返すので、戻り値を直接見る。
//! パイプラインと頂点バッファは必ず自 device で作り、違いを描画先の device だけにする。
//! どの試験も Metal の device に触るので `#[ignore]` を付け、専用の device の回でだけ流す。
//! macOS 以外ではこのファイルは 0 件になる。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, PipelineHandle, PipelineInput};
use fandhe_silicon_core::graphics::{
    CompareFunction, DepthConfig, DepthFormat, GraphicsOps, PixelFormat,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::render_target::RenderTargetHandle;

const SHADERS: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    vertex float4 bare_vertex(uint id [[vertex_id]], const device float4* points [[buffer(0)]]) {\n\
        return points[id];\n\
    }\n\
    fragment float4 flat_fragment() { return float4(1.0); }\n";

/// 頂点バッファの大きさ。頂点数 3 の呼び出しが収まる。
const VERTEX_BYTES: u64 = 16 * 8;

/// 写しの先の大きさ。`color_target` の全画素（4 バイトずつ）が収まる。
const COPY_BYTES: u64 = 64 * 64 * 4;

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

fn bare_layout() -> BindingLayout {
    BindingLayout::new(vec![0])
}

fn bare_pipeline(device: &dyn Device) -> PipelineHandle {
    graphics(device)
        .create_render_pipeline(msl("bare_vertex"), msl("flat_fragment"), &bare_layout())
        .expect("bare render pipeline")
}

fn bare_depth_pipeline(device: &dyn Device) -> PipelineHandle {
    graphics(device)
        .create_render_pipeline_with_depth(
            msl("bare_vertex"),
            msl("flat_fragment"),
            &bare_layout(),
            DepthFormat::Depth32Float,
        )
        .expect("bare render pipeline with depth")
}

fn vertex_buffer(device: &dyn Device) -> BufferHandle {
    device
        .memory()
        .allocate(VERTEX_BYTES, BufferUsage::STORAGE)
        .expect("allocate")
}

fn copy_destination(device: &dyn Device) -> BufferHandle {
    device
        .memory()
        .allocate(COPY_BYTES, BufferUsage::UPLOAD)
        .expect("allocate")
}

/// 大きさと形式を device の間でそろえた色の描画先。
fn color_target(device: &dyn Device) -> RenderTargetHandle {
    graphics(device)
        .create_offscreen_target(64, 64, PixelFormat::Rgba8Unorm)
        .expect("color target")
}

/// 大きさ・形式・深度の設定を device の間でそろえた色と深度の組。
fn depth_pair(device: &dyn Device) -> (RenderTargetHandle, RenderTargetHandle) {
    graphics(device)
        .create_offscreen_target_with_depth(
            64,
            64,
            PixelFormat::Rgba8Unorm,
            DepthConfig {
                format: DepthFormat::Depth32Float,
                clear_value: 1.0,
                compare: CompareFunction::Less,
                write_enabled: true,
            },
        )
        .expect("color and depth targets")
}

// TEX-12
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_foreign_color_target_rejects_the_recording_and_draw_reports_a_device_mismatch() {
    let device = new_device();
    let other = new_device();
    let ops = graphics(device.as_ref());
    let pipeline = bare_pipeline(device.as_ref());
    let buffer = vertex_buffer(device.as_ref());

    let foreign = color_target(other.as_ref());
    let mut rejected = ops.create_render_encoder(&foreign);
    assert_eq!(
        ops.draw(&mut rejected, &pipeline, &buffer, 3),
        Err(ContractError::DeviceMismatch)
    );
    assert_eq!(
        ops.draw_ex(&mut rejected, &pipeline, &buffer, 3, &[]),
        Err(ContractError::DeviceMismatch)
    );

    let own = color_target(device.as_ref());
    let mut accepted = ops.create_render_encoder(&own);
    assert_eq!(ops.draw(&mut accepted, &pipeline, &buffer, 3), Ok(()));
}

// TEX-12
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_foreign_color_or_depth_target_rejects_create_render_encoder_with_depth() {
    let device = new_device();
    let other = new_device();
    let ops = graphics(device.as_ref());
    let pipeline = bare_depth_pipeline(device.as_ref());
    let buffer = vertex_buffer(device.as_ref());
    let (own_color, own_depth) = depth_pair(device.as_ref());
    let (foreign_color, foreign_depth) = depth_pair(other.as_ref());

    let combinations = [
        (&foreign_color, &own_depth),
        (&own_color, &foreign_depth),
        (&foreign_color, &foreign_depth),
    ];
    for (color, depth) in combinations {
        let mut rejected = ops.create_render_encoder_with_depth(color, depth, [0.0; 4]);
        assert_eq!(
            ops.draw(&mut rejected, &pipeline, &buffer, 3),
            Err(ContractError::DeviceMismatch)
        );
        assert_eq!(
            ops.draw_ex(&mut rejected, &pipeline, &buffer, 3, &[]),
            Err(ContractError::DeviceMismatch)
        );
    }

    let mut accepted = ops.create_render_encoder_with_depth(&own_color, &own_depth, [0.0; 4]);
    assert_eq!(ops.draw(&mut accepted, &pipeline, &buffer, 3), Ok(()));
}

// TEX-12
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_rejected_target_leaves_the_own_device_usable() {
    let device = new_device();
    let other = new_device();
    let fresh = new_device();
    let ops = graphics(device.as_ref());
    let pipeline = bare_pipeline(device.as_ref());
    let depth_pipeline = bare_depth_pipeline(device.as_ref());
    let buffer = vertex_buffer(device.as_ref());

    let foreign = color_target(other.as_ref());
    let mut rejected = ops.create_render_encoder(&foreign);
    assert_eq!(
        ops.draw(&mut rejected, &pipeline, &buffer, 3),
        Err(ContractError::DeviceMismatch)
    );
    let (foreign_color, foreign_depth) = depth_pair(other.as_ref());
    let mut rejected_depth =
        ops.create_render_encoder_with_depth(&foreign_color, &foreign_depth, [0.0; 4]);
    assert_eq!(
        ops.draw(&mut rejected_depth, &depth_pipeline, &buffer, 3),
        Err(ContractError::DeviceMismatch)
    );

    let own = color_target(device.as_ref());
    let mut after = ops.create_render_encoder(&own);
    let after_result = ops.draw(&mut after, &pipeline, &buffer, 3);
    assert_eq!(after_result, Ok(()));
    let (own_color, own_depth) = depth_pair(device.as_ref());
    let mut after_depth = ops.create_render_encoder_with_depth(&own_color, &own_depth, [0.0; 4]);
    assert_eq!(
        ops.draw(&mut after_depth, &depth_pipeline, &buffer, 3),
        Ok(())
    );

    let fresh_ops = graphics(fresh.as_ref());
    let fresh_pipeline = bare_pipeline(fresh.as_ref());
    let fresh_buffer = vertex_buffer(fresh.as_ref());
    let fresh_target = color_target(fresh.as_ref());
    let mut fresh_encoder = fresh_ops.create_render_encoder(&fresh_target);
    assert_eq!(
        fresh_ops.draw(&mut fresh_encoder, &fresh_pipeline, &fresh_buffer, 3),
        after_result
    );
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_foreign_target_rejects_copy_target_to_buffer_and_the_encoder_stays_usable() {
    let device = new_device();
    let other = new_device();
    let ops = graphics(device.as_ref());
    let destination = copy_destination(device.as_ref());
    let foreign = color_target(other.as_ref());
    let own = color_target(device.as_ref());

    let mut encoder = device.queue().create_encoder();
    assert_eq!(
        ops.copy_target_to_buffer(&mut encoder, &foreign, &destination, 0),
        Err(ContractError::DeviceMismatch)
    );
    // 写しの呼び出しは自 device では記録先を読まないので、記録先を使うクリアの記録で確かめる。
    assert_eq!(
        device
            .memory()
            .clear_buffer(&mut encoder, &destination, 0, COPY_BYTES),
        Ok(())
    );
    let after = ops.copy_target_to_buffer(&mut encoder, &own, &destination, 0);
    assert!(
        matches!(
            after,
            Err(ContractError::Unsupported {
                op: "copy_target_to_buffer",
                ..
            })
        ),
        "{after:?}"
    );
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn an_own_target_reports_copy_target_to_buffer_as_unsupported() {
    let device = new_device();
    let ops = graphics(device.as_ref());
    let destination = copy_destination(device.as_ref());
    let own = color_target(device.as_ref());

    let mut encoder = device.queue().create_encoder();
    let result = ops.copy_target_to_buffer(&mut encoder, &own, &destination, 0);
    assert!(
        matches!(
            result,
            Err(ContractError::Unsupported {
                op: "copy_target_to_buffer",
                ..
            })
        ),
        "{result:?}"
    );
}
