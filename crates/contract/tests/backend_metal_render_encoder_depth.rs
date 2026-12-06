//! Metal の背後実装の `create_render_encoder_with_depth` が、取り違えた組に返す拒否の値と、正しい組に返す記録先を、
//! 公開の口だけで確かめる（TASK-843 のポインタ）。
//!
//! 拒否は、別 device の描画先・表に無い（破棄済みの）描画先・大きさの違う組・色と深度の取り違えで、どれも
//! 拒否の値を持つ記録先（識別子 0）になる。正しい組は拒否の値を持たず、識別子が 0 でない記録先になり、
//! 深度の添え物と depth-stencil 状態を設定する経路（device の上でだけ流れる）を通る。
//! どの試験も Metal の device に触るので `#[ignore]` を付け、専用の実機の回でだけ流す。
//! macOS 以外ではこのファイルは 0 件になる。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::graphics::{
    CompareFunction, DepthConfig, DepthFormat, GraphicsOps, PixelFormat,
};
use fandhe_silicon_core::render_target::RenderTargetHandle;

const CLEAR: [f32; 4] = [0.25, 0.5, 0.75, 1.0];

/// `Profile::Graphics` の device を作る。`Box<dyn Device>` は `Debug` を持たないので `match` で取り出す。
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

fn depth_config() -> DepthConfig {
    DepthConfig {
        format: DepthFormat::Depth32Float,
        clear_value: 1.0,
        compare: CompareFunction::Less,
        write_enabled: true,
    }
}

/// 色と深度の描画先の組を作る。
fn pair(device: &dyn Device, width: u32, height: u32) -> (RenderTargetHandle, RenderTargetHandle) {
    graphics(device)
        .create_offscreen_target_with_depth(width, height, PixelFormat::Rgba8Unorm, depth_config())
        .expect("color and depth targets")
}

/// 拒否の値を持つ記録先を作らせ、拒否の値と識別子 0 を確かめる。
fn assert_rejected(
    device: &dyn Device,
    color: &RenderTargetHandle,
    depth: &RenderTargetHandle,
    check: impl Fn(&ContractError) -> bool,
    what: &str,
) {
    let encoder = graphics(device).create_render_encoder_with_depth(color, depth, CLEAR);
    let rejected = encoder.__backend_rejected();
    assert!(
        rejected.is_some_and(check),
        "{what}: unexpected rejection {rejected:?}"
    );
    assert_eq!(encoder.__backend_id(), 0, "{what}");
}

fn is_invalid(e: &ContractError) -> bool {
    matches!(e, ContractError::InvalidArgument(_))
}

/// 正しい組は拒否の値を持たず、識別子が 0 でない記録先になり、続けて作れる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn matching_color_and_depth_targets_create_a_recording() {
    let device = new_device();
    let (color, depth) = pair(device.as_ref(), 8, 4);
    let ops = graphics(device.as_ref());
    let first = ops.create_render_encoder_with_depth(&color, &depth, CLEAR);
    assert_eq!(first.__backend_rejected(), None);
    assert_ne!(first.__backend_id(), 0);
    assert_eq!(first.__backend_device_id(), color.__backend_device_id());
    let second = ops.create_render_encoder_with_depth(&color, &depth, [0.0; 4]);
    assert_eq!(second.__backend_rejected(), None);
    assert_ne!(second.__backend_id(), first.__backend_id());
}

/// 別 device の描画先は、色・深度のどちらでも `DeviceMismatch` で、自 device では続けて作れる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn targets_of_another_device_are_device_mismatch() {
    let (a, b) = (new_device(), new_device());
    let (color_a, depth_a) = pair(a.as_ref(), 4, 4);
    let (color_b, depth_b) = pair(b.as_ref(), 4, 4);
    let is_mismatch = |e: &ContractError| matches!(e, ContractError::DeviceMismatch);
    assert_rejected(b.as_ref(), &color_a, &depth_b, is_mismatch, "foreign color");
    assert_rejected(b.as_ref(), &color_b, &depth_a, is_mismatch, "foreign depth");
    let ok = graphics(b.as_ref()).create_render_encoder_with_depth(&color_b, &depth_b, CLEAR);
    assert_eq!(ok.__backend_rejected(), None);
}

/// 破棄した描画先（表に無い識別子）は `InvalidArgument` になる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn destroyed_targets_are_invalid_argument() {
    let device = new_device();
    let ops = graphics(device.as_ref());
    let (color, depth) = pair(device.as_ref(), 4, 4);
    let (color_id, depth_id) = (color.__backend_id(), depth.__backend_id());
    let (generation, device_id) = (color.__backend_generation(), color.__backend_device_id());
    let (live_color, live_depth) = pair(device.as_ref(), 4, 4);
    ops.destroy_offscreen_target(color);
    ops.destroy_offscreen_target(depth);
    // 破棄で消費した handle と同じ値の handle を作り直し、表に無い識別子として渡す。
    let stale_color = RenderTargetHandle::__backend_new(generation, color_id, device_id);
    let stale_depth = RenderTargetHandle::__backend_new(generation, depth_id, device_id);
    assert_rejected(
        device.as_ref(),
        &stale_color,
        &live_depth,
        is_invalid,
        "destroyed color",
    );
    assert_rejected(
        device.as_ref(),
        &live_color,
        &stale_depth,
        is_invalid,
        "destroyed depth",
    );
}

/// 大きさの違う組・色と深度を入れ替えた組・同じ描画先を 2 回渡した組は `InvalidArgument` になる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn mismatched_pairs_are_invalid_argument() {
    let device = new_device();
    let (color, depth) = pair(device.as_ref(), 8, 4);
    let (_, other_depth) = pair(device.as_ref(), 8, 5);
    let (wide_color, _) = pair(device.as_ref(), 9, 4);
    let d = device.as_ref();
    assert_rejected(d, &color, &other_depth, is_invalid, "height differs");
    assert_rejected(d, &wide_color, &depth, is_invalid, "width differs");
    assert_rejected(d, &depth, &color, is_invalid, "swapped");
    assert_rejected(d, &color, &color, is_invalid, "same target");
}
