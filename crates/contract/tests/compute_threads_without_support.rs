//! 総スレッド数の dispatch と、パイプラインの最大のスレッド数の問合せを持たない背後実装の返し（TASK-2040 のポインタ）。
//!
//! 公開の口だけで確かめる。どの試験も device に触るので `#[ignore]` を付け、`--ignored` のときだけ走る。
//! 説明は `docs/launch-check-dry-run.md`。
#![cfg(any(
    all(feature = "backend-metal", target_os = "macos"),
    all(
        any(feature = "backend-vulkan", feature = "backend-cuda"),
        not(target_arch = "wasm32")
    )
))]

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{DeviceOwnership, DeviceProvider, DeviceRequest, Profile};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::PipelineHandle;

/// 2 つの口は、この device が作っていない印を渡しても、印を見る前に断る。
fn both_operations_are_refused<P: DeviceProvider>(backend: BackendKind) {
    let device = match P::request(DeviceRequest {
        backend,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(device) => device,
        Err(e) => panic!("request failed: {e:?}"),
    };
    let foreign = PipelineHandle::__backend_new(u64::MAX, 0);
    let compute = device.compute().expect("compute ops");
    assert_eq!(
        compute.pipeline_max_threads(&foreign),
        Err(ContractError::Unsupported {
            op: "pipeline_max_threads",
            backend,
        })
    );
    let queue = device.queue();
    let mut encoder = queue.create_encoder();
    assert_eq!(
        queue.dispatch_threads_ex(&mut encoder, &foreign, &[], &[], [7, 1, 1], [4, 1, 1], &[]),
        Err(ContractError::UnsupportedExtensionDefault {
            op: "dispatch_threads_ex",
        })
    );
}

#[cfg(all(feature = "backend-metal", target_os = "macos"))]
#[test]
#[ignore = "requires a Metal device"]
fn metal_refuses_both_operations() {
    both_operations_are_refused::<fandhe_silicon_contract::backend_metal::MetalDeviceProvider>(
        BackendKind::Metal,
    );
}

#[cfg(all(feature = "backend-vulkan", not(target_arch = "wasm32")))]
#[test]
#[ignore = "requires a Vulkan device"]
fn vulkan_refuses_both_operations() {
    both_operations_are_refused::<fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider>(
        BackendKind::Vulkan,
    );
}

#[cfg(all(feature = "backend-cuda", not(target_arch = "wasm32")))]
#[test]
#[ignore = "requires a CUDA device"]
fn cuda_refuses_both_operations() {
    both_operations_are_refused::<fandhe_silicon_contract::backend_cuda::CudaDeviceProvider>(
        BackendKind::Cuda,
    );
}
