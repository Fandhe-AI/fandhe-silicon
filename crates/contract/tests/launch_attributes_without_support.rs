//! 起動の属性と共有メモリの上限の宣言を持たない背後実装の返し（TASK-2066 のポインタ）。
//!
//! 公開の口だけで確かめる。どの試験も device に触るので `#[ignore]` を付け、`--ignored` のときだけ走る。
//! 説明は `docs/launch-attributes.md`。
#![cfg(any(
    all(feature = "backend-metal", target_os = "macos"),
    all(feature = "backend-vulkan", not(target_arch = "wasm32")),
    all(feature = "backend-cuda", not(target_arch = "wasm32"))
))]

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::compute_extension::DYNAMIC_SHARED_MEMORY_OPT_IN;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, PipelineHandle, PipelineInput};
use fandhe_silicon_core::launch_attributes::LaunchAttributes;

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

/// 属性を指定した記録は、ほかの引数を見る前に `Unsupported`。何も指定しない組は `dispatch_ex` と同じ返し。
/// 共有メモリの上限の宣言は、入力を見る前に、足りない能力の鍵を載せて断る。
fn attributes_and_the_declaration_are_refused<P: DeviceProvider>(kind: BackendKind) {
    let device = new_device::<P>(kind);
    let queue = device.queue();
    // この device が作っていない印。
    let pipeline = PipelineHandle::__backend_new(u64::MAX, 0);
    let mut encoder = queue.create_encoder();
    let none = LaunchAttributes::new();
    for attributes in [
        none.with_cluster_size([1, 1, 1]),
        none.with_cooperative(),
        none.with_cluster_size([0, 0, 0]).with_cooperative(),
    ] {
        let got = queue.dispatch_with_attributes(
            &mut encoder,
            &pipeline,
            &[],
            &[],
            [1, 1, 1],
            [1, 1, 1],
            &[],
            &attributes,
        );
        assert_eq!(
            got,
            Err(ContractError::Unsupported {
                op: "dispatch_with_attributes",
                backend: kind,
            }),
            "{attributes:?}"
        );
    }
    let plain = queue.dispatch_ex(&mut encoder, &pipeline, &[], &[], [1; 3], [1; 3], &[]);
    let empty = queue.dispatch_with_attributes(
        &mut encoder,
        &pipeline,
        &[],
        &[],
        [1; 3],
        [1; 3],
        &[],
        &none,
    );
    assert!(plain.is_err());
    assert_eq!(empty, plain);

    let made = device
        .compute()
        .expect("compute ops")
        .create_pipeline_with_group_memory(
            PipelineInput::Msl {
                source: "",
                entry_point: "",
            },
            &BindingLayout::new(Vec::new()),
            &[],
            0,
        );
    match made {
        Err(ContractError::CapabilityInsufficient { feature, .. }) => {
            assert_eq!(feature, DYNAMIC_SHARED_MEMORY_OPT_IN);
        }
        other => panic!("expected CapabilityInsufficient, got {other:?}"),
    }
}

#[cfg(all(feature = "backend-metal", target_os = "macos"))]
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn metal_refuses_attributes_and_the_declaration() {
    attributes_and_the_declaration_are_refused::<
        fandhe_silicon_contract::backend_metal::MetalDeviceProvider,
    >(BackendKind::Metal);
}

#[cfg(all(feature = "backend-vulkan", not(target_arch = "wasm32")))]
#[test]
#[ignore = "requires a Vulkan device"]
fn vulkan_refuses_attributes_and_the_declaration() {
    attributes_and_the_declaration_are_refused::<
        fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider,
    >(BackendKind::Vulkan);
}

#[cfg(all(feature = "backend-cuda", not(target_arch = "wasm32")))]
#[test]
#[ignore = "requires a CUDA device"]
fn cuda_refuses_attributes_and_the_declaration() {
    attributes_and_the_declaration_are_refused::<
        fandhe_silicon_contract::backend_cuda::CudaDeviceProvider,
    >(BackendKind::Cuda);
}
