//! Metal の背後実装で、模擬のロストの後の描画先の作成が `DeviceLost` を返すことを、公開の口だけから確かめる（TASK-383 のポインタ）。
//!
//! どの試験も Metal の device に触るので `#[ignore]` を付け、専用の device の回でだけ流す。
//! macOS 以外ではこのファイルは 0 件になる。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, DeviceLostReason};
use fandhe_silicon_core::fault::{HookFault, inject};
use fandhe_silicon_core::graphics::{
    CompareFunction, DepthConfig, DepthFormat, GraphicsOps, PixelFormat,
};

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

/// 模擬のロストを差し込み、差し込みの後の世代を返す。世代はロストの前と異なる。
fn lose(device: &dyn Device) -> u64 {
    let before = device.generation();
    if let Err(e) = inject(
        device.fault_hooks(),
        HookFault::DeviceLost(DeviceLostReason::Unknown),
    ) {
        panic!("loss must be injected: {e:?}");
    }
    let generation = device.generation();
    assert_ne!(generation, before);
    generation
}

// TEX-11
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn color_target_creation_after_a_simulated_loss_is_device_lost_with_generation() {
    let device = new_device();
    let ops = graphics(device.as_ref());
    let generation = lose(device.as_ref());
    for _ in 0..2 {
        assert_eq!(
            ops.create_offscreen_target(64, 64, PixelFormat::Rgba8Unorm)
                .map(|_| ()),
            Err(ContractError::DeviceLost { generation })
        );
    }
    assert_eq!(device.generation(), generation);
}

// TEX-11
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn color_and_depth_target_creation_after_a_simulated_loss_is_device_lost_with_generation() {
    let device = new_device();
    let ops = graphics(device.as_ref());
    let generation = lose(device.as_ref());
    for _ in 0..2 {
        let depth = DepthConfig {
            format: DepthFormat::Depth32Float,
            clear_value: 1.0,
            compare: CompareFunction::Less,
            write_enabled: true,
        };
        assert_eq!(
            ops.create_offscreen_target_with_depth(64, 64, PixelFormat::Rgba8Unorm, depth)
                .map(|_| ()),
            Err(ContractError::DeviceLost { generation })
        );
    }
    assert_eq!(device.generation(), generation);
}
