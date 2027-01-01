//! この device が作っていない印を、総スレッド数の dispatch と最大のスレッド数の問合せに渡すと断る返し（TASK-2040・TASK-2070 のポインタ）。
//!
//! 公開の口だけで確かめる。どの試験も device に触るので `#[ignore]` を付け、`--ignored` のときだけ走る。
//! 説明は `docs/launch-check-dry-run.md`。
#![cfg(any(
    all(feature = "backend-metal", target_os = "macos"),
    all(
        any(
            all(
                feature = "backend-vulkan",
                any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
            ),
            feature = "backend-cuda"
        ),
        not(target_arch = "wasm32")
    )
))]

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{DeviceOwnership, DeviceProvider, DeviceRequest, Profile};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::PipelineHandle;

/// 問合せと dispatch が、それぞれ渡されたエラーを返すことを確かめる。
fn both_operations_are_refused<P: DeviceProvider>(
    backend: BackendKind,
    expected_query_error: ContractError,
    expected_dispatch_error: ContractError,
) {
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
        Err(expected_query_error)
    );
    let queue = device.queue();
    let mut encoder = queue.create_encoder();
    assert_eq!(
        queue.dispatch_threads_ex(&mut encoder, &foreign, &[], &[], [7, 1, 1], [4, 1, 1], &[]),
        Err(expected_dispatch_error)
    );
}

/// 総数の dispatch を上書きしない背後実装の返し。印は見ない。
#[cfg(any(
    all(feature = "backend-metal", target_os = "macos"),
    all(
        all(
            feature = "backend-vulkan",
            any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
        ),
        not(target_arch = "wasm32")
    )
))]
fn no_thread_grid() -> ContractError {
    ContractError::UnsupportedExtensionDefault {
        op: "dispatch_threads_ex",
    }
}

/// 最大のスレッド数の問合せを持たない背後実装の返し。
#[cfg(any(
    all(feature = "backend-metal", target_os = "macos"),
    all(
        all(
            feature = "backend-vulkan",
            any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
        ),
        not(target_arch = "wasm32")
    )
))]
fn no_maximum(backend: BackendKind) -> ContractError {
    ContractError::Unsupported {
        op: "pipeline_max_threads",
        backend,
    }
}

#[cfg(all(feature = "backend-metal", target_os = "macos"))]
#[test]
#[ignore = "requires a Metal device"]
fn metal_refuses_both_operations() {
    both_operations_are_refused::<fandhe_silicon_contract::backend_metal::MetalDeviceProvider>(
        BackendKind::Metal,
        no_maximum(BackendKind::Metal),
        no_thread_grid(),
    );
}

#[cfg(all(
    all(
        feature = "backend-vulkan",
        any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
    ),
    not(target_arch = "wasm32")
))]
#[test]
#[ignore = "requires a Vulkan device"]
fn vulkan_refuses_both_operations() {
    both_operations_are_refused::<fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider>(
        BackendKind::Vulkan,
        no_maximum(BackendKind::Vulkan),
        no_thread_grid(),
    );
}

#[cfg(all(feature = "backend-cuda", not(target_arch = "wasm32")))]
#[test]
#[ignore = "requires a CUDA device"]
fn cuda_rejects_a_handle_of_another_device() {
    // 印の device の識別子は、どの device とも違う。
    both_operations_are_refused::<fandhe_silicon_contract::backend_cuda::CudaDeviceProvider>(
        BackendKind::Cuda,
        ContractError::DeviceMismatch,
        ContractError::DeviceMismatch,
    );
}
