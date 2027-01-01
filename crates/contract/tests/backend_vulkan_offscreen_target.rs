//! Vulkan の背後実装の描画先の作成を、公開の口から device で通す試験（TASK-393 のポインタ）。
//!
//! `Profile::Graphics` の device の `graphics()` が描画先の作成の口を持つこと、作った handle の device の識別子と世代が
//! 同じ device の別の操作の値と等しいこと、`Bgra8Unorm`・`Rgba32Float` の描画先も作れること（TASK-395）、`Profile::ComputeOnly` の device には口が無いことを確かめる。
//! Vulkan の device が要る。どの試験も `#[ignore]` を付けていて、`--ignored` を付けたときだけ走る。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::graphics::{CompareFunction, DepthConfig, DepthFormat, PixelFormat};
use fandhe_silicon_core::memory::BufferUsage;

fn new_device(profile: Profile) -> Box<dyn Device> {
    match VulkanDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(device) => device,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

// TEX-2
#[test]
#[ignore = "requires a Vulkan device"]
fn graphics_device_creates_a_target_owned_by_the_same_device() {
    let device = new_device(Profile::Graphics);
    let graphics = device.graphics().expect("graphics ops");
    let target = graphics
        .create_offscreen_target(1280, 720, PixelFormat::Rgba8Unorm)
        .expect("create color target");

    let memory = device.memory();
    let buffer = memory.allocate(16, BufferUsage::STORAGE).expect("allocate");
    assert_eq!(target.__backend_device_id(), buffer.__backend_device_id());
    assert_eq!(target.__backend_generation(), buffer.__backend_generation());
    memory.free(buffer);
    graphics.destroy_offscreen_target(target);
}

// TEX-4
#[test]
#[ignore = "requires a Vulkan device"]
fn graphics_device_creates_color_and_depth_targets_with_distinct_ids() {
    let device = new_device(Profile::Graphics);
    let graphics = device.graphics().expect("graphics ops");
    let (color, depth) = graphics
        .create_offscreen_target_with_depth(
            1280,
            720,
            PixelFormat::Rgba8Unorm,
            DepthConfig {
                format: DepthFormat::Depth32Float,
                clear_value: 1.0,
                compare: CompareFunction::Less,
                write_enabled: true,
            },
        )
        .expect("create color and depth targets");

    assert_ne!(color.__backend_id(), depth.__backend_id());
    assert_eq!(color.__backend_device_id(), depth.__backend_device_id());
    assert_eq!(color.__backend_generation(), depth.__backend_generation());
    graphics.destroy_offscreen_target(color);
    // 深度の描画先は、device の破棄に任せる。
}

// TEX-7
#[test]
#[ignore = "requires a Vulkan device"]
fn graphics_device_creates_bgra8unorm_and_rgba32float_targets() {
    let device = new_device(Profile::Graphics);
    let graphics = device.graphics().expect("graphics ops");
    let memory = device.memory();
    let buffer = memory.allocate(16, BufferUsage::STORAGE).expect("allocate");
    for format in [PixelFormat::Bgra8Unorm, PixelFormat::Rgba32Float] {
        let target = graphics
            .create_offscreen_target(1280, 720, format)
            .unwrap_or_else(|e| panic!("create {format:?} target: {e:?}"));
        assert_eq!(target.__backend_device_id(), buffer.__backend_device_id());
        assert_eq!(target.__backend_generation(), buffer.__backend_generation());
        println!("target: format={format:?} id={}", target.__backend_id());
        graphics.destroy_offscreen_target(target);
    }
    memory.free(buffer);
}

#[test]
#[ignore = "requires a Vulkan device"]
fn compute_only_device_has_no_graphics_ops() {
    let device = new_device(Profile::ComputeOnly);
    assert!(device.graphics().is_none());
}
