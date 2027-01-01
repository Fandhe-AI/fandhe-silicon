//! Vulkan の背後実装の描画先の作成が 0・上限超えの大きさに返す値を、公開の口だけで確かめる試験（TASK-397 のポインタ）。
//!
//! 描画先の表と識別子が変わらないことは、拒否の前後に作った描画先の識別子が 1 つだけ進むことで見る。
//! 確保の失敗の模擬の値は、故障の差し込みのデコレータ `FaultInjecting` が内側を呼ばずに返す値で、背後実装が計算した値ではない。
//! その試験だけが feature `fault-injection` の下にあり、その feature の無い組では 0 件になる。
//! Vulkan の device が要る。どの試験も `#[ignore]` を付けていて、`--ignored` を付けたときだけ走る。
//! 上限ちょうどの大きさの描画先を作る試験が 1 本あり、作れた場合・`InvalidArgument`・`AllocationFailed` のどれだったかを 1 行で出す。
//! 上限の大きさを確保するので、その試験は単独で（`--test-threads=1` で）流す。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::graphics::{
    CompareFunction, DepthConfig, DepthFormat, GraphicsOps, PixelFormat,
};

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

/// 1x1 の色の描画先を作って識別子を取り、破棄して返す。
fn probe_id(device: &dyn Device) -> u64 {
    let ops = graphics(device);
    let target = ops
        .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
        .expect("probe target");
    let id = target.__backend_id();
    ops.destroy_offscreen_target(target);
    id
}

// TEX-8, TEX-9, TEX-10, COVL-7
/// 0 と上限超えの大きさは 2 つの口とも `InvalidArgument` で、識別子を使わない。
#[test]
#[ignore = "requires a Vulkan device"]
fn zero_and_over_limit_sizes_are_invalid_argument_through_the_public_device() {
    let device = new_device();
    let ops = graphics(device.as_ref());
    let over = device
        .limits()
        .max_texture_size
        .checked_add(1)
        .expect("max_texture_size + 1");
    let first = probe_id(device.as_ref());
    let sizes = [
        (0, 720),
        (1280, 0),
        (0, 0),
        (over, 1),
        (1, over),
        (u32::MAX, u32::MAX),
    ];
    for (w, h) in sizes {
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

#[cfg(feature = "fault-injection")]
mod simulated_allocation_failure {
    use super::*;
    use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};

    // TEX-8, TEX-9, TEX-10
    /// 確保の失敗の模擬は、要求の大きさを載せた `AllocationFailed` で、内側の device を呼ばない。その後の作成は通る。
    #[test]
    #[ignore = "requires a Vulkan device"]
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
        match created {
            Ok(target) => {
                assert_eq!(target.__backend_id(), first + 1);
                graphics(device.as_ref()).destroy_offscreen_target(target);
            }
            Err(e) => panic!("create through PassThrough failed: {e:?}"),
        }
    }
}

/// 上限ちょうどの作成の結果を 3 通りの名前に写す。作れた描画先は `destroy` で破棄する。ほかの値はパニック。
fn limit_outcome<T>(
    result: Result<T, ContractError>,
    bytes: u64,
    destroy: impl FnOnce(T),
) -> &'static str {
    match result {
        Ok(made) => {
            destroy(made);
            "created"
        }
        Err(ContractError::InvalidArgument(_)) => "invalid_argument",
        Err(ContractError::AllocationFailed { requested_bytes }) if requested_bytes == bytes => {
            "failed"
        }
        Err(e) => panic!("unexpected result: {e:?}"),
    }
}

// TEX-8, TEX-9, TEX-10, COVL-7
/// 上限ちょうどの作成は、作れたか `InvalidArgument` か正確な `AllocationFailed` で、結果を 1 行出す。
#[test]
#[ignore = "requires a Vulkan device"]
fn a_target_at_the_size_limit_is_created_or_reports_its_exact_cause() {
    let device = new_device();
    let ops = graphics(device.as_ref());
    let max = device.limits().max_texture_size;
    let bytes = u64::from(max)
        .checked_mul(u64::from(max))
        .and_then(|b| b.checked_mul(4))
        .expect("bytes");
    let color = limit_outcome(
        ops.create_offscreen_target(max, max, PixelFormat::Rgba8Unorm),
        bytes,
        |t| ops.destroy_offscreen_target(t),
    );
    println!("offscreen_limit: {color} {max}x{max} Rgba8Unorm requested_bytes={bytes}");
    let with_depth = limit_outcome(
        ops.create_offscreen_target_with_depth(max, max, PixelFormat::Rgba8Unorm, depth_config()),
        bytes,
        |(c, d)| {
            ops.destroy_offscreen_target(c);
            ops.destroy_offscreen_target(d);
        },
    );
    println!(
        "offscreen_limit: {with_depth} {max}x{max} Rgba8Unorm+Depth32Float requested_bytes={bytes}"
    );
}
