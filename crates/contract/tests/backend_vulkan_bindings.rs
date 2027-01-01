//! Vulkan の device で、束縛の組と 2 つの配置を作る口を照らす試験（TASK-152 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付ける。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};

#[path = "common/bindings.rs"]
mod common_bindings;

fn new_device(ownership: DeviceOwnership) -> Box<dyn Device> {
    match VulkanDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile: Profile::ComputeOnly,
        ownership,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

#[test]
#[ignore = "requires a Vulkan device"]
fn the_device_makes_a_layout_a_pipeline_layout_and_a_group() {
    common_bindings::makes_a_layout_a_pipeline_layout_and_a_group(
        new_device,
        [DeviceOwnership::ProductIndependent, DeviceOwnership::Shared],
    );
}

#[test]
#[ignore = "requires a Vulkan device"]
fn a_freed_buffer_and_a_foreign_layout_are_refused() {
    common_bindings::refuses_a_freed_buffer_and_a_foreign_layout(new_device);
}
