//! 検証の指定を添えた作成の口の、既定の本体を固定する公開テスト（TASK-1570 のポインタ）。

use std::cell::Cell;

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::compute_extension::{ComputeExtensionValues, PipelineExtensionValues};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    BindingLayout, ComputeOps, DType, OperandSpec, PipelineHandle, PipelineInput,
    PipelineShaderValidation, ThreadgroupMemory,
};

/// `create_pipeline` だけを実装し、呼ばれた回数を数える。
struct Counting {
    calls: Cell<u32>,
    fail: bool,
}

impl ComputeOps for Counting {
    fn create_pipeline(
        &self,
        _input: PipelineInput<'_>,
        _layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        self.calls.set(self.calls.get() + 1);
        if self.fail {
            Err(ContractError::InvalidArgument("inner".into()))
        } else {
            Ok(PipelineHandle::__backend_new(7, 3))
        }
    }

    fn compute_extension_values(&self) -> ComputeExtensionValues {
        ComputeExtensionValues::new()
    }

    fn compute_pipeline_extension_values(
        &self,
        _pipeline: &PipelineHandle,
        _threads_per_threadgroup: [u32; 3],
        _threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<PipelineExtensionValues, ContractError> {
        Err(unsupported("compute_pipeline_extension_values"))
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

    fn pipeline_max_threads(&self, _: &PipelineHandle) -> Result<u32, ContractError> {
        Err(unsupported("pipeline_max_threads"))
    }
}

fn unsupported(op: &'static str) -> ContractError {
    ContractError::Unsupported {
        op,
        backend: BackendKind::Vulkan,
    }
}

fn counting(fail: bool) -> Counting {
    Counting {
        calls: Cell::new(0),
        fail,
    }
}

fn input() -> PipelineInput<'static> {
    PipelineInput::Msl {
        source: "",
        entry_point: "main",
    }
}

fn declared(slot: u32) -> [OperandSpec<'static>; 1] {
    [OperandSpec {
        slot,
        dtype: DType::F32,
        shape: &[4],
        stride: &[1],
        alignment: 4,
    }]
}

#[test]
fn the_default_value_is_default() {
    assert_eq!(
        PipelineShaderValidation::default(),
        PipelineShaderValidation::Default
    );
}

#[test]
fn default_validation_calls_the_existing_creation_once() {
    let layout = BindingLayout::new(vec![0]);
    let validation = PipelineShaderValidation::Default;
    for fail in [false, true] {
        let want = counting(fail).create_pipeline(input(), &layout);

        let c = counting(fail);
        let got = c.create_pipeline_with_validation(input(), &layout, validation);
        assert_eq!(c.calls.get(), 1);
        assert_eq!(format!("{got:?}"), format!("{want:?}"));

        let c = counting(fail);
        let got =
            c.create_pipeline_checked_with_validation(input(), &layout, &declared(0), validation);
        assert_eq!(c.calls.get(), 1);
        assert_eq!(format!("{got:?}"), format!("{want:?}"));
    }

    let c = counting(false);
    let want = c.create_pipeline_checked(input(), &layout, &[]);
    let got = c.create_pipeline_checked_with_validation(input(), &layout, &[], validation);
    assert!(matches!(got, Err(ContractError::InvalidArgument(_))));
    assert_eq!(format!("{got:?}"), format!("{want:?}"));
    assert_eq!(c.calls.get(), 0);
}

#[test]
fn enabled_validation_is_an_extension_default_on_a_type_that_does_not_override() {
    let layout = BindingLayout::new(vec![0]);
    let c = counting(false);
    assert_eq!(
        c.create_pipeline_with_validation(input(), &layout, PipelineShaderValidation::Enabled)
            .unwrap_err(),
        ContractError::UnsupportedExtensionDefault {
            op: "create_pipeline_with_validation"
        }
    );
    // 合わない宣言でも照らさない。
    assert_eq!(
        c.create_pipeline_checked_with_validation(
            input(),
            &layout,
            &[],
            PipelineShaderValidation::Enabled,
        )
        .unwrap_err(),
        ContractError::UnsupportedExtensionDefault {
            op: "create_pipeline_checked_with_validation"
        }
    );
}

#[test]
fn enabled_validation_does_not_fall_back_to_a_plain_pipeline() {
    let layout = BindingLayout::new(vec![0]);
    let c = counting(false);
    let enabled = PipelineShaderValidation::Enabled;
    assert!(
        c.create_pipeline_with_validation(input(), &layout, enabled)
            .is_err()
    );
    assert!(
        c.create_pipeline_checked_with_validation(input(), &layout, &declared(0), enabled)
            .is_err()
    );
    assert_eq!(c.calls.get(), 0);
}
