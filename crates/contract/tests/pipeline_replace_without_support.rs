//! パイプラインの中身の差し替えの、公開の口から見た断り（TASK-1771 のポインタ）。
//!
//! 公開の口だけで確かめる。どの試験も device に触るので `#[ignore]` を付け、`--ignored` のときだけ走る。
#![cfg(all(
    feature = "hot-reload",
    any(
        all(feature = "backend-metal", target_os = "macos"),
        feature = "backend-vulkan",
        feature = "backend-cuda"
    ),
    not(target_arch = "wasm32")
))]

use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel};
use fandhe_silicon_core::device::{DeviceOwnership, DeviceProvider, DeviceRequest, Profile};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{PipelineHandle, PipelineInput};
use fandhe_silicon_core::pipeline_replace_key::PIPELINE_REPLACE;

/// 差し替えは、handle の持ち主も入力も見る前に `Unsupported`。handle は変わらず、数は数えない。
fn the_replacement_is_refused<P: DeviceProvider>(backend: BackendKind) {
    let device = match P::request(DeviceRequest {
        backend,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    };
    assert_eq!(device.query(PIPELINE_REPLACE), CapabilityLevel::Unsupported);
    let compute = device.compute().expect("compute ops");
    let input = || PipelineInput::Msl {
        source: "",
        entry_point: "",
    };
    let mut pipeline = PipelineHandle::__backend_new(1, 0);
    let refused = |op| Err(ContractError::Unsupported { op, backend });
    assert_eq!(
        compute.replace_pipeline(&mut pipeline, input()),
        refused("replace_pipeline")
    );
    assert_eq!(
        compute.replace_pipeline_checked(&mut pipeline, input(), &[]),
        refused("replace_pipeline_checked")
    );
    assert_eq!(pipeline.__backend_id(), 1);
    assert_eq!(pipeline.__backend_device_id(), 0);
    assert_eq!(compute.pending_pipeline_release_count(), None);
}

#[cfg(all(feature = "backend-metal", target_os = "macos"))]
#[test]
#[ignore = "requires a Metal device"]
fn metal_refuses_the_replacement() {
    the_replacement_is_refused::<fandhe_silicon_contract::backend_metal::MetalDeviceProvider>(
        BackendKind::Metal,
    );
}

#[cfg(feature = "backend-vulkan")]
#[test]
#[ignore = "requires a Vulkan device"]
fn vulkan_refuses_the_replacement() {
    the_replacement_is_refused::<fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider>(
        BackendKind::Vulkan,
    );
}

#[cfg(feature = "backend-cuda")]
#[test]
#[ignore = "requires a CUDA device"]
fn cuda_refuses_the_replacement() {
    the_replacement_is_refused::<fandhe_silicon_contract::backend_cuda::CudaDeviceProvider>(
        BackendKind::Cuda,
    );
}
