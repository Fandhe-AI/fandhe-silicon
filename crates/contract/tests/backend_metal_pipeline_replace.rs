//! Metal のパイプラインの中身の差し替えの、公開の口の試験（TASK-1772 のポインタ）。
//!
//! device に触るので `#[ignore]` を付け、`--ignored` のときだけ走る。作成と差し替えだけを照らし、投入はしない。
#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel};
use fandhe_silicon_core::device::{DeviceOwnership, DeviceProvider, DeviceRequest, Profile};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    BindingLayout, DType, OperandSpec, PipelineHandle, PipelineInput,
};
use fandhe_silicon_core::pipeline_replace_key::PIPELINE_REPLACE;

const KERNELS: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void write_one(device uint *out [[buffer(0)]]) { out[0] = 1u; }\n\
    kernel void write_two(device uint *out [[buffer(0)]]) { out[0] = 2u; }\n";

fn kernel(entry_point: &str) -> PipelineInput<'_> {
    PipelineInput::Msl {
        source: KERNELS,
        entry_point,
    }
}

#[test]
#[ignore = "requires a Metal device"]
fn a_replacement_changes_the_contents_and_keeps_the_handle() {
    let device = match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    };
    assert_eq!(device.query(PIPELINE_REPLACE), CapabilityLevel::S2);
    let compute = device.compute().expect("compute ops");
    let mut pipeline = compute
        .create_pipeline(kernel("write_one"), &BindingLayout::new(vec![0]))
        .expect("create");
    let identity = |p: &PipelineHandle| (p.__backend_id(), p.__backend_device_id());
    let name = |p: &PipelineHandle| {
        let info = compute.pipeline_compile_info(p).expect("info");
        info.executables[0].name.clone()
    };
    let before = identity(&pipeline);
    assert_eq!(name(&pipeline), "write_one");

    assert_eq!(
        compute.replace_pipeline(&mut pipeline, kernel("write_two")),
        Ok(())
    );
    assert_eq!(name(&pipeline), "write_two");
    assert_eq!(identity(&pipeline), before);
    // 使っている記録先も投入も無いので、戻ったときには残っていない。
    assert_eq!(compute.pending_pipeline_release_count(), Some(0));

    // 拒否では中身が変わらない。宣言は、作ったときの配置に照らす。
    let refused = compute.replace_pipeline(&mut pipeline, kernel("missing"));
    assert!(
        matches!(refused, Err(ContractError::ArtifactRejected { .. })),
        "{refused:?}"
    );
    let declared = |slot| OperandSpec {
        slot,
        dtype: DType::U32,
        shape: &[1],
        stride: &[1],
        alignment: 4,
    };
    let refused =
        compute.replace_pipeline_checked(&mut pipeline, kernel("write_one"), &[declared(1)]);
    assert!(
        matches!(refused, Err(ContractError::InvalidArgument(_))),
        "{refused:?}"
    );
    assert_eq!(name(&pipeline), "write_two");
    assert_eq!(
        compute.replace_pipeline_checked(&mut pipeline, kernel("write_one"), &[declared(0)]),
        Ok(())
    );
    assert_eq!(name(&pipeline), "write_one");

    let mut checked = compute
        .create_pipeline_checked(
            kernel("write_one"),
            &BindingLayout::new(vec![0]),
            &[declared(0)],
        )
        .expect("create checked");
    assert_eq!(
        compute.replace_pipeline(&mut checked, kernel("write_two")),
        Ok(())
    );
    assert_eq!(name(&checked), "write_two");

    // 番号か device の違う handle では、何も替えない。
    let (id, owner) = before;
    let mut missing = PipelineHandle::__backend_new(id + 1000, owner);
    let refused = compute.replace_pipeline(&mut missing, kernel("write_two"));
    assert!(
        matches!(refused, Err(ContractError::InvalidArgument(_))),
        "{refused:?}"
    );
    let mut foreign = PipelineHandle::__backend_new(id, owner + 1);
    assert_eq!(
        compute.replace_pipeline(&mut foreign, kernel("write_two")),
        Err(ContractError::DeviceMismatch)
    );
    assert_eq!(name(&pipeline), "write_one");
    assert_eq!(compute.pending_pipeline_release_count(), Some(0));
}
