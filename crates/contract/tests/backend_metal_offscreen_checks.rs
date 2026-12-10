//! Metal の背後実装の描画先の作成が、0・上限超過の大きさと確保の失敗の模擬に返す値を、公開の口だけで確かめる
//! （TASK-382 のポインタ）。
//!
//! 公開の口（`MetalDeviceProvider::request` が返す `Box<dyn Device>` の `graphics()`）から呼び、描画先の表が変わらないことは、
//! 前後に作った描画先の識別子が続くことで見る。確保の失敗の模擬は、故障の差し込みのデコレータ `FaultInjecting` が内側を呼ばずに
//! 返す値で、背後実装が計算した値ではない（計算した値は crate の中の試験が確かめる）。この模擬の試験だけが feature `fault-injection` の
//! 下にあり、0・上限超過の試験は `backend-metal,graphics` の組でも流れる。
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

/// 1×1 の `Rgba8Unorm` の描画先を作り、識別子を返す。描画先は破棄する。
fn probe_id(device: &dyn Device) -> u64 {
    let ops = graphics(device);
    let target: RenderTargetHandle = ops
        .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
        .expect("probe target");
    let id = target.__backend_id();
    ops.destroy_offscreen_target(target);
    id
}

// COVL-7
/// 0 と `limits().max_texture_size` 超えは、2 つの口とも `InvalidArgument` で、描画先の識別子を使わない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn zero_and_over_limit_sizes_are_invalid_argument_through_the_public_device() {
    let device = new_device();
    let ops = graphics(device.as_ref());
    let over = device.limits().max_texture_size + 1;
    let first = probe_id(device.as_ref());
    for (w, h) in [(0, 720), (1280, 0), (0, 0), (over, 1), (1, over)] {
        for format in [
            PixelFormat::Rgba8Unorm,
            PixelFormat::Bgra8Unorm,
            PixelFormat::Rgba32Float,
        ] {
            assert!(
                matches!(
                    ops.create_offscreen_target(w, h, format),
                    Err(ContractError::InvalidArgument(_))
                ),
                "{w}x{h} {format:?}"
            );
            assert!(
                matches!(
                    ops.create_offscreen_target_with_depth(w, h, format, depth_config()),
                    Err(ContractError::InvalidArgument(_))
                ),
                "{w}x{h} {format:?} with depth"
            );
        }
    }
    assert_eq!(probe_id(device.as_ref()), first + 1);
}

/// 故障の差し込みのデコレータ越しの作成。feature `fault-injection` の組でだけコンパイルする。
#[cfg(feature = "fault-injection")]
mod simulated_allocation_failure {
    use super::*;
    use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};

    /// 確保の失敗の模擬は、要求の大きさを載せた `AllocationFailed` で、内側の device を呼ばない。その後の作成は通る。
    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn a_simulated_allocation_failure_leaves_the_device_creating_targets() {
        let device = new_device();
        let oom = FaultInjecting::new(device.as_ref(), FaultScript::AllocationFails);
        let pass = FaultInjecting::new(device.as_ref(), FaultScript::PassThrough);
        let requested_bytes = 1280 * 720 * 16;
        let first = probe_id(device.as_ref());
        assert_eq!(
            oom.allocate_with(requested_bytes, |device, _| {
                graphics(*device).create_offscreen_target(1280, 720, PixelFormat::Rgba32Float)
            })
            .map(|target| target.__backend_id()),
            Err(ContractError::AllocationFailed { requested_bytes })
        );
        assert_eq!(
            oom.allocate_with(requested_bytes, |device, _| {
                graphics(*device).create_offscreen_target_with_depth(
                    1280,
                    720,
                    PixelFormat::Rgba32Float,
                    depth_config(),
                )
            })
            .map(|(color, depth)| (color.__backend_id(), depth.__backend_id())),
            Err(ContractError::AllocationFailed { requested_bytes })
        );
        let created = pass.allocate_with(requested_bytes, |device, _| {
            graphics(*device).create_offscreen_target(1280, 720, PixelFormat::Rgba32Float)
        });
        assert_eq!(created.map(|target| target.__backend_id()), Ok(first + 1));
    }
}
