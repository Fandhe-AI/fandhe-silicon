//! Vulkan の `Profile::Graphics` の device で、模擬のロストの後の描画先の作成を公開の口から照らす試験（TASK-398 のポインタ）。
//!
//! Vulkan の device が要る。試験には `#[ignore]` を付けていて、`--ignored` を付けたときだけ走る。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, DeviceLostReason};
use fandhe_silicon_core::fault::{HookFault, inject};
use fandhe_silicon_core::graphics::{CompareFunction, DepthConfig, DepthFormat, PixelFormat};

fn new_device() -> Box<dyn Device> {
    match VulkanDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile: Profile::Graphics,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(device) => device,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

fn lose(device: &dyn Device) {
    assert_eq!(
        inject(
            device.fault_hooks(),
            HookFault::DeviceLost(DeviceLostReason::Unknown)
        ),
        Ok(())
    );
}

// TEX-11
#[test]
#[ignore = "requires a Vulkan device"]
fn create_offscreen_target_after_a_simulated_loss_returns_device_lost() {
    let device = new_device();
    let d = device.as_ref();
    let graphics = d.graphics().expect("graphics ops");
    let before = d.generation();
    lose(d);
    let after = d.generation();
    assert!(
        before < after,
        "generation did not advance: {before} -> {after}"
    );

    let lost = Err(ContractError::DeviceLost { generation: after });
    assert_eq!(
        graphics
            .create_offscreen_target(1280, 720, PixelFormat::Rgba8Unorm)
            .map(|_| ()),
        lost
    );
    assert_eq!(
        graphics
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
            .map(|_| ()),
        lost
    );
}
