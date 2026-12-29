//! パイプラインごとのシェーダーの検証を持たない背後実装の返し（TASK-1570 のポインタ）。
//!
//! 公開の口だけで確かめる。どの試験も device に触るので `#[ignore]` を付け、`--ignored` のときだけ走る。
#![cfg(all(
    feature = "shader-validation",
    any(
        all(feature = "backend-metal", target_os = "macos"),
        feature = "backend-vulkan",
        feature = "backend-cuda"
    ),
    not(target_arch = "wasm32")
))]

use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel};
use fandhe_silicon_core::debug_capability_key::PIPELINE_SHADER_VALIDATION;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, PipelineInput, PipelineShaderValidation};

/// `ComputeOnly` の device を作る。`Box<dyn Device>` は `Debug` を持たないので `match` で取り出す。
fn new_device<P: DeviceProvider>(backend: BackendKind) -> Box<dyn Device> {
    match P::request(DeviceRequest {
        backend,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

/// `Enabled` は入力を見る前に `Unsupported`。`Default` は指定の無い作成と同じ返し。
fn only_the_enabled_validation_is_refused<P: DeviceProvider>(kind: BackendKind) {
    let device = new_device::<P>(kind);
    assert_eq!(
        device.query(PIPELINE_SHADER_VALIDATION),
        CapabilityLevel::Unsupported
    );
    let compute = device.compute().expect("compute ops");
    let input = || PipelineInput::Msl {
        source: "",
        entry_point: "",
    };
    let layout = BindingLayout::new(Vec::new());
    let enabled = PipelineShaderValidation::Enabled;
    let default = PipelineShaderValidation::Default;
    let refused = |op| Some(ContractError::Unsupported { op, backend: kind });

    assert_eq!(
        compute
            .create_pipeline_with_validation(input(), &layout, enabled)
            .err(),
        refused("create_pipeline_with_validation")
    );
    assert_eq!(
        compute
            .create_pipeline_checked_with_validation(input(), &layout, &[], enabled)
            .err(),
        refused("create_pipeline_checked_with_validation")
    );

    let plain = compute.create_pipeline(input(), &layout).err();
    assert!(plain.is_some());
    assert_eq!(
        compute
            .create_pipeline_with_validation(input(), &layout, default)
            .err(),
        plain
    );
    let plain = compute.create_pipeline_checked(input(), &layout, &[]).err();
    assert_eq!(
        compute
            .create_pipeline_checked_with_validation(input(), &layout, &[], default)
            .err(),
        plain
    );
}

#[cfg(all(feature = "backend-metal", target_os = "macos"))]
#[test]
#[ignore = "requires a Metal device"]
fn metal_refuses_only_the_enabled_validation() {
    only_the_enabled_validation_is_refused::<
        fandhe_silicon_contract::backend_metal::MetalDeviceProvider,
    >(BackendKind::Metal);
}

#[cfg(feature = "backend-vulkan")]
#[test]
#[ignore = "requires a Vulkan device"]
fn vulkan_refuses_only_the_enabled_validation() {
    only_the_enabled_validation_is_refused::<
        fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider,
    >(BackendKind::Vulkan);
}

#[cfg(feature = "backend-cuda")]
#[test]
#[ignore = "requires a CUDA device"]
fn cuda_refuses_only_the_enabled_validation() {
    only_the_enabled_validation_is_refused::<
        fandhe_silicon_contract::backend_cuda::CudaDeviceProvider,
    >(BackendKind::Cuda);
}
