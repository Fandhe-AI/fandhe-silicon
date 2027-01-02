//! compute のパイプラインを作る操作の能力の要求を受ける版（`ComputeOps::create_pipeline_with_requirements`・
//! `create_pipeline_checked_with_requirements`）と、パイプラインの印が持つ要求の列を、外の crate から公開のパスだけで
//! 確かめる統合テスト（TASK-2961 のポインタ）。
//!
//! 既定の本体（宣言の照らし、空の宣言の素通し、空でない宣言の拒否）と、試験用の device の上書き（宣言の照らし・
//! 能力の問合せへの当て・印への要求の列・拒否で通し番号が進まないこと）と、試験用の device の queue の
//! `dispatch_ex`・`dispatch`・`dispatch_checked`・`dispatch_prechecked` が印の要求の列を当て直すことを固定する。

use std::cell::Cell;

use fandhe_silicon_core::capability::{
    API_DEVICE_CREATE_SAMPLER, API_DEVICE_CREATE_TEXTURE, BackendKind, CapabilityLevel, FeatureId,
};
use fandhe_silicon_core::capability_requirement::Requirement;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    BindingLayout, CommandQueue, ComputeOps, DType, OperandSpec, PipelineHandle, PipelineInput,
};
use fandhe_silicon_core::stub_device::StubDeviceProvider;

use CapabilityLevel::{S0, S1, S2, S3, Unsupported};

const BACKENDS: [BackendKind; 3] = [BackendKind::Metal, BackendKind::Vulkan, BackendKind::Cuda];
const OTHER: FeatureId = FeatureId("feature:test-requirement-other");

fn device_for(backend: BackendKind, profile: Profile) -> Box<dyn Device> {
    StubDeviceProvider::request(DeviceRequest {
        backend,
        profile,
        ownership: DeviceOwnership::Shared,
    })
    .expect("device")
}

fn req(feature: FeatureId, required: CapabilityLevel) -> Requirement {
    Requirement { feature, required }
}

fn input() -> PipelineInput<'static> {
    PipelineInput::Msl {
        source: "",
        entry_point: "main",
    }
}

fn layout() -> BindingLayout {
    BindingLayout::new(vec![0])
}

fn spec(slot: u32) -> OperandSpec<'static> {
    OperandSpec {
        slot,
        dtype: DType::F32,
        shape: &[4],
        stride: &[1],
        alignment: 4,
    }
}

fn insufficient(
    feature: FeatureId,
    required: CapabilityLevel,
    actual: CapabilityLevel,
) -> ContractError {
    ContractError::CapabilityInsufficient {
        feature,
        required,
        actual,
    }
}

/// `create_pipeline` だけを実装し、呼ばれた回数を数える。必須の問合せは値の無い値を返す。
struct Counting {
    calls: Cell<u32>,
}

impl ComputeOps for Counting {
    fn compute_extension_values(
        &self,
    ) -> fandhe_silicon_core::compute_extension::ComputeExtensionValues {
        fandhe_silicon_core::compute_extension::ComputeExtensionValues::new()
    }

    fn compute_pipeline_extension_values(
        &self,
        _pipeline: &fandhe_silicon_core::execution::PipelineHandle,
        _threads_per_threadgroup: [u32; 3],
        _threadgroup_memory: &[fandhe_silicon_core::execution::ThreadgroupMemory],
    ) -> Result<
        fandhe_silicon_core::compute_extension::PipelineExtensionValues,
        fandhe_silicon_core::error::ContractError,
    > {
        Err(fandhe_silicon_core::error::ContractError::Unsupported {
            op: "compute_pipeline_extension_values",
            backend: fandhe_silicon_core::capability::BackendKind::Vulkan,
        })
    }

    fn pipeline_binding_layout(
        &self,
        _: &fandhe_silicon_core::execution::PipelineHandle,
    ) -> Result<
        fandhe_silicon_core::execution::BindingLayout,
        fandhe_silicon_core::error::ContractError,
    > {
        Err(fandhe_silicon_core::error::ContractError::DeviceMismatch)
    }

    fn pipeline_max_threads(
        &self,
        _: &fandhe_silicon_core::execution::PipelineHandle,
    ) -> Result<u32, fandhe_silicon_core::error::ContractError> {
        Err(fandhe_silicon_core::error::ContractError::Unsupported {
            op: "pipeline_max_threads",
            backend: fandhe_silicon_core::capability::BackendKind::Vulkan,
        })
    }

    fn create_pipeline(
        &self,
        _input: PipelineInput<'_>,
        _layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        self.calls.set(self.calls.get() + 1);
        Ok(PipelineHandle::__backend_new(7, 1))
    }
}

fn counting() -> Counting {
    Counting {
        calls: Cell::new(0),
    }
}

#[test]
fn default_body_with_no_requirements_calls_create_pipeline_once() {
    let c = counting();
    let p = c
        .create_pipeline_with_requirements(input(), &layout(), &[])
        .expect("pipeline");
    assert_eq!(c.calls.get(), 1);
    assert_eq!(p.__backend_id(), 7);
    assert!(p.__backend_requirements().is_empty());
}

#[test]
fn default_body_rejects_requirements_without_creating() {
    let c = counting();
    let r = c.create_pipeline_with_requirements(input(), &layout(), &[req(OTHER, S1)]);
    assert_eq!(
        r.unwrap_err(),
        ContractError::UnsupportedExtensionDefault {
            op: "create_pipeline_with_requirements"
        }
    );
    assert_eq!(c.calls.get(), 0);
}

#[test]
fn default_body_rejects_s0_or_unsupported_declarations_first() {
    for bad in [S0, Unsupported] {
        let c = counting();
        let r = c.create_pipeline_with_requirements(input(), &layout(), &[req(OTHER, bad)]);
        assert!(
            matches!(r, Err(ContractError::InvalidArgument(_))),
            "{bad:?}"
        );
        assert_eq!(c.calls.get(), 0);
    }
}

#[test]
fn checked_default_body_checks_operands_before_requirements() {
    let c = counting();
    let r = c.create_pipeline_checked_with_requirements(
        input(),
        &BindingLayout::new(vec![0, 1]),
        &[spec(0)],
        &[req(OTHER, S0)],
    );
    assert!(
        matches!(&r, Err(ContractError::InvalidArgument(m)) if m.starts_with("C1")),
        "{r:?}"
    );
    let r = c.create_pipeline_checked_with_requirements(input(), &layout(), &[spec(0)], &[]);
    assert!(r.is_ok());
    assert_eq!(c.calls.get(), 1);
}

#[test]
fn stub_creates_a_pipeline_holding_the_merged_requirements() {
    for backend in BACKENDS {
        let d = device_for(backend, Profile::ComputeOnly);
        let compute = d.compute().expect("compute");
        let p = compute
            .create_pipeline_with_requirements(
                input(),
                &layout(),
                &[
                    req(API_DEVICE_CREATE_TEXTURE, S1),
                    req(API_DEVICE_CREATE_SAMPLER, S1),
                    req(API_DEVICE_CREATE_TEXTURE, S2),
                ],
            )
            .expect("pipeline");
        assert_eq!(
            p.__backend_requirements(),
            &[
                req(API_DEVICE_CREATE_TEXTURE, S2),
                req(API_DEVICE_CREATE_SAMPLER, S1)
            ],
            "{backend:?}"
        );
        assert_eq!(p.__backend_device_id(), d.generation());
        let empty = compute
            .create_pipeline_with_requirements(input(), &layout(), &[])
            .expect("pipeline");
        assert!(empty.__backend_requirements().is_empty());
        assert_eq!(empty.__backend_id(), p.__backend_id() + 1);
    }
}

#[test]
fn stub_rejections_do_not_advance_the_serial() {
    let d = device_for(BackendKind::Vulkan, Profile::Graphics);
    let compute = d.compute().expect("compute");
    let before = compute
        .create_pipeline(input(), &layout())
        .expect("pipeline");
    assert_eq!(
        compute
            .create_pipeline_with_requirements(
                input(),
                &layout(),
                &[req(API_DEVICE_CREATE_TEXTURE, S3)]
            )
            .unwrap_err(),
        insufficient(API_DEVICE_CREATE_TEXTURE, S3, S2)
    );
    assert_eq!(
        compute
            .create_pipeline_with_requirements(input(), &layout(), &[req(OTHER, S1)])
            .unwrap_err(),
        insufficient(OTHER, S1, Unsupported)
    );
    assert!(matches!(
        compute.create_pipeline_with_requirements(input(), &layout(), &[req(OTHER, S0)]),
        Err(ContractError::InvalidArgument(_))
    ));
    let after = compute
        .create_pipeline(input(), &layout())
        .expect("pipeline");
    assert_eq!(after.__backend_id(), before.__backend_id() + 1);
}

#[test]
fn stub_reports_only_the_first_shortage() {
    let d = device_for(BackendKind::Cuda, Profile::ComputeOnly);
    let compute = d.compute().expect("compute");
    let r = compute.create_pipeline_with_requirements(
        input(),
        &layout(),
        &[
            req(API_DEVICE_CREATE_SAMPLER, S2),
            req(OTHER, S1),
            req(API_DEVICE_CREATE_TEXTURE, S3),
        ],
    );
    assert_eq!(r.unwrap_err(), insufficient(OTHER, S1, Unsupported));
}

#[test]
fn stub_checked_version_checks_operands_then_requirements() {
    let d = device_for(BackendKind::Metal, Profile::ComputeOnly);
    let compute = d.compute().expect("compute");
    let r = compute.create_pipeline_checked_with_requirements(
        input(),
        &BindingLayout::new(vec![0, 1]),
        &[spec(0)],
        &[req(OTHER, S1)],
    );
    assert!(
        matches!(&r, Err(ContractError::InvalidArgument(m)) if m.starts_with("C1")),
        "{r:?}"
    );
    let r = compute.create_pipeline_checked_with_requirements(
        input(),
        &layout(),
        &[spec(0)],
        &[req(OTHER, S1)],
    );
    assert_eq!(r.unwrap_err(), insufficient(OTHER, S1, Unsupported));
    let p = compute
        .create_pipeline_checked_with_requirements(
            input(),
            &layout(),
            &[spec(0)],
            &[req(API_DEVICE_CREATE_TEXTURE, S2)],
        )
        .expect("pipeline");
    assert_eq!(
        p.__backend_requirements(),
        &[req(API_DEVICE_CREATE_TEXTURE, S2)]
    );
}

/// 印の要求の列を当て直す 4 つの口の結果を、同じ記録先で順に返す。
fn record_all(q: &dyn CommandQueue, p: &PipelineHandle) -> [Result<(), ContractError>; 4] {
    let mut encoder = q.create_encoder();
    let a = q.dispatch_ex(&mut encoder, p, &[], &[], [1, 1, 1], [1, 1, 1], &[]);
    let b = q.dispatch(&mut encoder, p, &[], [1, 1, 1]);
    let c = q.dispatch_checked(&mut encoder, p, &[], &[], &[], [1, 1, 1], [1, 1, 1], &[]);
    let e = q.check_bindings(p, &[], &[], &[]).and_then(|checked| {
        q.dispatch_prechecked(&mut encoder, &checked, [1, 1, 1], [1, 1, 1], &[])
    });
    [a, b, c, e]
}

#[test]
fn stub_queue_rechecks_the_pipeline_requirements() {
    for backend in BACKENDS {
        let d = device_for(backend, Profile::ComputeOnly);
        let unsupported = ContractError::Unsupported {
            op: "dispatch_ex",
            backend,
        };
        let met = d
            .compute()
            .expect("compute")
            .create_pipeline_with_requirements(
                input(),
                &layout(),
                &[req(API_DEVICE_CREATE_TEXTURE, S2)],
            )
            .expect("pipeline");
        for r in record_all(d.queue(), &met) {
            assert_eq!(r.unwrap_err(), unsupported, "{backend:?}");
        }
        let forged = PipelineHandle::__backend_new_with_requirements(
            1,
            d.generation(),
            vec![req(API_DEVICE_CREATE_SAMPLER, S1), req(OTHER, S2)],
        );
        for r in record_all(d.queue(), &forged) {
            assert_eq!(
                r.unwrap_err(),
                insufficient(OTHER, S2, Unsupported),
                "{backend:?}"
            );
        }
        let plain = PipelineHandle::__backend_new(1, d.generation());
        for r in record_all(d.queue(), &plain) {
            assert_eq!(r.unwrap_err(), unsupported, "{backend:?}");
        }
    }
}

#[test]
fn stub_queue_checks_operands_before_the_pipeline_requirements() {
    let d = device_for(BackendKind::Metal, Profile::ComputeOnly);
    let q = d.queue();
    let forged = PipelineHandle::__backend_new_with_requirements(1, 1, vec![req(OTHER, S1)]);
    let mut encoder = q.create_encoder();
    let declared = [OperandSpec {
        slot: 0,
        dtype: DType::F32,
        shape: &[u64::MAX],
        stride: &[1],
        alignment: 0,
    }];
    let r = q.dispatch_checked(
        &mut encoder,
        &forged,
        &[],
        &[],
        &declared,
        [1, 1, 1],
        [1, 1, 1],
        &[],
    );
    assert!(
        matches!(&r, Err(ContractError::InvalidArgument(m)) if m.starts_with("C8")),
        "{r:?}"
    );
}
