//! dry run の入口が呼ぶ操作の順と、返す値を、公開のパスだけで確かめる統合テスト（TASK-2040）。

mod scoped_device;

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    Binding, BindingLayout, ConstantBinding, DType, DryRunReport, OperandSpec, PipelineInput,
    ThreadgroupMemory, dry_run_dispatch,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::stub_device::StubDeviceProvider;

use scoped_device::{Counted, Ports};

/// 宣言は F32 が 4 つの slot 0 と、F32 が 1 つの slot 1。`layout` と `size` だけを変えて呼ぶ。
fn dry_run(
    device: &dyn Device,
    layout: Vec<u32>,
    size: u64,
) -> Result<DryRunReport, ContractError> {
    let spec = |slot, shape| OperandSpec {
        slot,
        dtype: DType::F32,
        shape,
        stride: &[1],
        alignment: 4,
    };
    let buffer = BufferHandle::__backend_new(0, 1, 7, size, BufferUsage::STORAGE);
    dry_run_dispatch(
        device,
        PipelineInput::Msl {
            source: "",
            entry_point: "main",
        },
        &BindingLayout::new(layout),
        &[spec(0, &[4]), spec(1, &[1])],
        &[Binding::new(0, &buffer, 0)],
        &[ConstantBinding::new(1, &[0; 4])],
        [2, 1, 1],
        [4, 1, 1],
        &[ThreadgroupMemory::new(0, 16)],
    )
}

fn stub(profile: Profile) -> Box<dyn Device> {
    StubDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile,
        ownership: DeviceOwnership::Shared,
    })
    .expect("device")
}

// COMP-113
#[test]
fn a_dry_run_records_once_and_never_submits() {
    let (device, ops, _) = Counted::new(None);
    let expected = device
        .compute()
        .unwrap()
        .create_pipeline_checked(
            PipelineInput::Msl {
                source: "",
                entry_point: "main",
            },
            &BindingLayout::new(vec![0, 1]),
            &[],
        )
        .unwrap();
    ops.borrow_mut().clear();
    let report = dry_run(&device, vec![0, 1], 16).unwrap();
    assert_eq!(
        *ops.borrow(),
        [
            "create_pipeline_checked",
            "create_encoder",
            "dispatch_checked"
        ]
    );
    assert_eq!(report.pipeline.__backend_id(), expected.__backend_id());
}

// COMP-113
#[test]
fn a_failed_pipeline_stops_before_the_encoder() {
    let failure = ContractError::BackendFailure {
        op: "create_pipeline",
        backend: BackendKind::Metal,
        detail: "compile".to_string(),
    };
    let (device, ops, _) = Counted::new(Some(failure.clone()));
    assert_eq!(dry_run(&device, vec![0, 1], 16).unwrap_err(), failure);
    assert_eq!(*ops.borrow(), ["create_pipeline_checked"]);
}

// COMP-113
#[test]
fn a_device_without_compute_is_unsupported() {
    let expected = |backend| ContractError::Unsupported {
        op: "dry_run_dispatch",
        backend,
    };
    let (device, ops, _) = Counted::with_ports(None, Ports::Nothing);
    let backend = device.backend();
    ops.borrow_mut().clear();
    assert_eq!(
        dry_run(&device, vec![0, 1], 16).unwrap_err(),
        expected(backend)
    );
    let recorded = ops.borrow();
    assert!(recorded.iter().all(|op| *op == "backend"), "{recorded:?}");
    assert_eq!(
        dry_run(&*stub(Profile::CpuOnly), vec![0, 1], 16).unwrap_err(),
        expected(BackendKind::Vulkan)
    );
}

/// 宣言の照らしは既定の本体、記録の拒否は試験用の device の返す値。
// COMP-113
#[test]
fn refusals_come_back_as_the_usual_path_returns_them() {
    let device = stub(Profile::ComputeOnly);
    let refused = |result: Result<DryRunReport, ContractError>, id: &str| match result {
        Err(ContractError::InvalidArgument(m)) => assert!(m.starts_with(id), "{id}: {m}"),
        other => panic!("{id}: unexpected {other:?}"),
    };
    refused(dry_run(&*device, vec![0], 16), "C1:");
    refused(dry_run(&*device, vec![0, 1], 12), "C4:");
    assert_eq!(
        dry_run(&*device, vec![0, 1], 16).unwrap_err(),
        ContractError::Unsupported {
            op: "dispatch_ex",
            backend: BackendKind::Vulkan,
        }
    );
}
