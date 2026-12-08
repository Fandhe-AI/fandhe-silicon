//! 3 つの feature（`ext-interop`・`fault-injection`・`artifact-inspection`）を付けたビルドで、
//! Metal の device の 4 つの拡張アクセサの返りを公開の `Device` 越しに照らす（TASK-195 のポインタ）。
//!
//! device を作るので `#[ignore]` を付け、専用の device の回でだけ流す。macOS 以外では 0 件になる。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};

// DEV-80
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn metal_device_reports_the_four_extension_accessors_through_dyn_device() {
    let device: Box<dyn Device> = MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .unwrap_or_else(|e| panic!("request failed: {e:?}"));
    assert!(device.external_interop().is_none());
    assert!(device.physical_gpu_id().is_none());
    assert!(device.fault_hooks().is_some());
    assert!(device.artifact_hooks().is_some());
}
