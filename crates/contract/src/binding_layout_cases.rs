//! compute のパイプラインから `BindingLayout` を取り出す口の、背後実装に依らない確かめの本体（TASK-778）。
//!
//! 契約の crate の試験のビルドの中にだけ置く。呼び手は device を 2 つ開き、配置を受けて自分の入力で
//! パイプラインを作る閉包を渡す。試験用の device の分はこの file の下の試験が流し、device の要る分は
//! 背後実装ごとの試験の file が呼ぶ。呼ぶのは共通の crate の trait の口だけで、GPU に仕事を積まない。

use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, ComputeOps, PipelineHandle};

/// 配置を受けて、その device にパイプラインを作る閉包。
pub(crate) type CreatePipeline<'a> =
    &'a dyn Fn(&dyn Device, &BindingLayout) -> Result<PipelineHandle, ContractError>;

fn compute(device: &dyn Device) -> &dyn ComputeOps {
    device.compute().expect("compute")
}

/// `a` と `b` は、まだパイプラインを作っていない別々の device であること。
///
/// 照らすもの: 順不同の slot の配置と空の配置が等しく返ること、続けて 2 回呼んで同じこと、番号が同じ
/// 別の device のパイプラインが `DeviceMismatch` になること、作っていない番号が `InvalidArgument` になること。
pub(crate) fn check_binding_layout(a: &dyn Device, b: &dyn Device, create: CreatePipeline<'_>) {
    let unordered = BindingLayout::new(vec![5, 0, 2]);
    let empty = BindingLayout::new(Vec::new());
    let first = create(a, &unordered).expect("pipeline on the first device");
    let foreign = create(b, &empty).expect("pipeline on the second device");
    // 番号が同じ組でないと、下の `DeviceMismatch` は表を引いた後の照らしでも通ってしまう。
    assert_eq!(first.__backend_id(), foreign.__backend_id());
    let second = create(a, &empty).expect("second pipeline on the first device");

    for (pipeline, layout) in [(&second, &empty), (&first, &unordered)] {
        for _ in 0..2 {
            assert_eq!(
                compute(a).pipeline_binding_layout(pipeline).as_ref(),
                Ok(layout)
            );
        }
    }
    for (device, pipeline) in [(a, &foreign), (b, &first)] {
        assert_eq!(
            compute(device).pipeline_binding_layout(pipeline),
            Err(ContractError::DeviceMismatch)
        );
    }
    let never_made = PipelineHandle::__backend_new(u64::MAX, first.__backend_device_id());
    assert_invalid(
        compute(a).pipeline_binding_layout(&never_made),
        "unknown pipeline",
    );
}

/// 拒否が、操作の名前と `reason` を載せた `InvalidArgument` であること。
pub(crate) fn assert_invalid(result: Result<BindingLayout, ContractError>, reason: &str) {
    match result {
        Err(ContractError::InvalidArgument(message)) => {
            assert!(message.contains("pipeline_binding_layout"), "{message}");
            assert!(message.contains(reason), "{message}");
        }
        other => panic!("{other:?}"),
    }
}

#[cfg(test)]
mod stub_tests {
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
    };
    use fandhe_silicon_core::execution::PipelineInput;
    use fandhe_silicon_core::stub_device::StubDeviceProvider;

    fn open() -> Box<dyn Device> {
        StubDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("device")
    }

    #[test]
    fn the_stub_device_passes_the_shared_checks() {
        let (a, b) = (open(), open());
        super::check_binding_layout(a.as_ref(), b.as_ref(), &|device, layout| {
            super::compute(device).create_pipeline(
                PipelineInput::Msl {
                    source: "",
                    entry_point: "main",
                },
                layout,
            )
        });
    }
}
