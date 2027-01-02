//! パイプラインの中身の差し替えの 3 つの操作の、既定の本体と鍵を固定する公開テスト（TASK-1771 のポインタ）。

use std::cell::Cell;

use fandhe_silicon_core::capability::{BackendKind, FeatureId};
use fandhe_silicon_core::compute_extension::{ComputeExtensionValues, PipelineExtensionValues};
use fandhe_silicon_core::debug_capability_key::DEBUG_CAPABILITY_KEYS;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    BindingLayout, ComputeOps, PipelineHandle, PipelineInput, ThreadgroupMemory,
};
use fandhe_silicon_core::pipeline_replace_key::PIPELINE_REPLACE;

/// 差し替えを上書きせず、作成の口が呼ばれた回数を数える。
#[derive(Default)]
struct Plain {
    creations: Cell<u32>,
}

impl ComputeOps for Plain {
    fn create_pipeline(
        &self,
        _input: PipelineInput<'_>,
        _layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        self.creations.set(self.creations.get() + 1);
        Ok(PipelineHandle::__backend_new(7, 3))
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

#[test]
fn the_replacements_are_extension_defaults_on_a_type_that_does_not_override() {
    let ops = Plain::default();
    let input = || PipelineInput::Msl {
        source: "",
        entry_point: "main",
    };
    let mut pipeline = PipelineHandle::__backend_new(5, 9);
    for _ in 0..2 {
        assert_eq!(
            ops.replace_pipeline(&mut pipeline, input()),
            Err(ContractError::UnsupportedExtensionDefault {
                op: "replace_pipeline"
            })
        );
        assert_eq!(
            ops.replace_pipeline_checked(&mut pipeline, input(), &[]),
            Err(ContractError::UnsupportedExtensionDefault {
                op: "replace_pipeline_checked"
            })
        );
    }
    assert_eq!(ops.creations.get(), 0);
    assert_eq!(pipeline.__backend_id(), 5);
    assert_eq!(pipeline.__backend_device_id(), 9);
    assert!(pipeline.__backend_requirements().is_empty());
}

#[test]
fn the_release_count_is_none_by_default() {
    let ops: &dyn ComputeOps = &Plain::default();
    assert_eq!(ops.pending_pipeline_release_count(), None);
}

#[test]
fn the_key_has_a_fixed_name_and_is_outside_the_debug_list() {
    assert_eq!(PIPELINE_REPLACE, FeatureId("cap:PIPELINE_REPLACE"));
    assert!(!DEBUG_CAPABILITY_KEYS.contains(&PIPELINE_REPLACE));
}

/// 対応と答える実装でも、旗があると非対応になる。
#[cfg(feature = "test-support")]
#[test]
fn the_key_is_narrowed_by_the_strict_flag() {
    use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, CapabilityQuery};
    use fandhe_silicon_core::capability_rule::CapabilityTable;
    use fandhe_silicon_core::error::UnsupportedReason;
    use fandhe_silicon_core::instance_flags::InstanceFlags;
    use fandhe_silicon_core::strict_gate::StrictFeatureGate;

    let open = CapabilityQuery {
        level: CapabilityLevel::S2,
        unsupported_reason: None,
        evidence: None,
    };
    let ask = |flags| {
        StrictFeatureGate::new(CapabilityTable::new().with_default(open), flags)
            .query_ex(PIPELINE_REPLACE)
    };
    assert_eq!(ask(InstanceFlags::empty()), open);
    assert_eq!(
        ask(InstanceFlags::STRICT_WEBGPU_COMPLIANCE),
        CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            evidence: None,
        }
    );
}
