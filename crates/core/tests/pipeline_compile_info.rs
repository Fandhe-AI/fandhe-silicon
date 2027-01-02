//! パイプラインのコンパイル結果の情報の型・鍵・既定の本体を、公開のパスだけで確かめる（TASK-1688）。

use std::cell::Cell;
use std::collections::BTreeSet;

use fandhe_silicon_core::capability::FeatureId;
use fandhe_silicon_core::compute_extension::{ComputeExtensionValues, PipelineExtensionValues};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    BindingLayout, ComputeOps, PipelineHandle, PipelineInput, ThreadgroupMemory,
};
use fandhe_silicon_core::pipeline_compile_info::{
    CompileStatistic, CompileStatisticValue, InternalRepresentation, PIPELINE_COMPILE_INFO,
    PIPELINE_COMPILE_INFO_KEYS, PIPELINE_COMPILE_INFO_REGISTERS_PER_THREAD,
    PIPELINE_COMPILE_INFO_REPRESENTATIONS, PIPELINE_COMPILE_INFO_STATISTICS, PIPELINE_OCCUPANCY,
    PipelineCompileInfo, PipelineExecutableInfo,
};

#[test]
fn keys_are_the_five_in_order_with_cap_prefix() {
    assert_eq!(
        PIPELINE_COMPILE_INFO_KEYS,
        &[
            PIPELINE_COMPILE_INFO,
            PIPELINE_COMPILE_INFO_REGISTERS_PER_THREAD,
            PIPELINE_COMPILE_INFO_STATISTICS,
            PIPELINE_COMPILE_INFO_REPRESENTATIONS,
            PIPELINE_OCCUPANCY,
        ]
    );
    assert_eq!(
        PIPELINE_COMPILE_INFO_KEYS
            .iter()
            .map(|k| k.0)
            .collect::<Vec<_>>(),
        [
            "cap:PIPELINE_COMPILE_INFO",
            "cap:PIPELINE_COMPILE_INFO_REGISTERS_PER_THREAD",
            "cap:PIPELINE_COMPILE_INFO_STATISTICS",
            "cap:PIPELINE_COMPILE_INFO_REPRESENTATIONS",
            "cap:PIPELINE_OCCUPANCY",
        ]
    );
    let set: BTreeSet<&str> = PIPELINE_COMPILE_INFO_KEYS.iter().map(|k| k.0).collect();
    assert_eq!(set.len(), 5);
}

#[test]
fn keys_do_not_overlap_other_key_lists() {
    use fandhe_silicon_core::{
        binding, capability_extension_key as cek, compute_extension, downlevel_key, feature_key,
        limit_key, limit_value, out_of_bounds_access, texture_extension_key as tek,
        texture_format_key,
    };
    let others: [(&str, &[FeatureId]); 14] = [
        ("FEATURE_QUERY_KEYS", feature_key::FEATURE_QUERY_KEYS),
        (
            "COMPUTE_EXTENSION_KEYS",
            compute_extension::COMPUTE_EXTENSION_KEYS,
        ),
        ("CAPABILITY_EXTENSION_KEYS", cek::CAPABILITY_EXTENSION_KEYS),
        ("SUBGROUP_SET_KEYS", cek::SUBGROUP_SET_KEYS),
        ("CAPABILITY_ENTRY_KEYS", cek::CAPABILITY_ENTRY_KEYS),
        (
            "OUT_OF_BOUNDS_ACCESS_KEYS",
            out_of_bounds_access::OUT_OF_BOUNDS_ACCESS_KEYS,
        ),
        ("BINDING_CAPABILITY_KEYS", binding::BINDING_CAPABILITY_KEYS),
        ("LIMIT_CAPABILITY_KEYS", limit_value::LIMIT_CAPABILITY_KEYS),
        ("SHADER_MODEL_KEYS", limit_value::SHADER_MODEL_KEYS),
        ("TEXTURE_EXTENSION_KEYS", tek::TEXTURE_EXTENSION_KEYS),
        ("SAMPLER_EXTENSION_KEYS", tek::SAMPLER_EXTENSION_KEYS),
        ("DOWNLEVEL_QUERY_KEYS", downlevel_key::DOWNLEVEL_QUERY_KEYS),
        ("LIMIT_QUERY_KEYS", limit_key::LIMIT_QUERY_KEYS),
        (
            "TEXTURE_FORMAT_QUERY_KEYS",
            texture_format_key::TEXTURE_FORMAT_QUERY_KEYS,
        ),
    ];
    for (name, list) in others {
        for key in PIPELINE_COMPILE_INFO_KEYS {
            assert!(!list.contains(key), "{key:?} is also in {name}");
        }
    }
}

#[test]
fn builders_keep_values_and_distinguish_none_from_empty() {
    let e = PipelineExecutableInfo::new("main", "d");
    assert_eq!((e.name.as_str(), e.description.as_str()), ("main", "d"));
    assert_eq!(e.registers_per_thread, None);
    assert_eq!(e.statistics, None);
    assert_eq!(e.representations, None);

    let with_empty_stats = e.clone().with_statistics(Vec::new());
    assert_eq!(with_empty_stats.statistics, Some(Vec::new()));
    assert_ne!(with_empty_stats, e);
    let with_empty_reps = e.clone().with_representations(Vec::new());
    assert_eq!(with_empty_reps.representations, Some(Vec::new()));
    assert_ne!(with_empty_reps, e);

    let stat = CompileStatistic::new("n", "s", CompileStatisticValue::U64(3));
    let rep = InternalRepresentation::new("ir", "r", true, b"x".to_vec());
    let full = e
        .with_registers_per_thread(32)
        .with_statistics(vec![stat.clone()])
        .with_representations(vec![rep.clone()]);
    assert_eq!(full.registers_per_thread, Some(32));
    assert_eq!(full.statistics, Some(vec![stat.clone()]));
    assert_eq!(full.representations, Some(vec![rep]));
    assert_eq!((stat.name.as_str(), stat.description.as_str()), ("n", "s"));

    let info = PipelineCompileInfo::new(vec![full.clone()]);
    assert_eq!(info.executables, vec![full]);
}

#[test]
fn statistic_values_compare_by_variant_and_value() {
    use CompileStatisticValue::{Bool, F64, I64, U64};
    assert_eq!(Bool(true), Bool(true));
    assert_ne!(Bool(true), Bool(false));
    assert_eq!(I64(-1), I64(-1));
    assert_ne!(I64(1), I64(2));
    assert_eq!(U64(1), U64(1));
    assert_ne!(U64(1), U64(2));
    assert_eq!(F64(0.5), F64(0.5));
    assert_ne!(F64(0.5), F64(1.5));
    assert_ne!(I64(1), U64(1));
    assert_ne!(Bool(true), U64(1));
}

/// 必須の 4 つだけを実装し、呼ばれた回数を数える。
struct RequiredOnly {
    calls: Cell<u32>,
}

impl ComputeOps for RequiredOnly {
    fn create_pipeline(
        &self,
        _input: PipelineInput<'_>,
        _layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        self.calls.set(self.calls.get() + 1);
        Ok(PipelineHandle::__backend_new(1, 1))
    }

    fn compute_extension_values(&self) -> ComputeExtensionValues {
        self.calls.set(self.calls.get() + 1);
        ComputeExtensionValues::new()
    }

    fn compute_pipeline_extension_values(
        &self,
        _pipeline: &PipelineHandle,
        _threads_per_threadgroup: [u32; 3],
        _threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<PipelineExtensionValues, ContractError> {
        self.calls.set(self.calls.get() + 1);
        Ok(PipelineExtensionValues::new())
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
        Err(ContractError::Unsupported {
            op: "pipeline_max_threads",
            backend: fandhe_silicon_core::capability::BackendKind::Vulkan,
        })
    }
}

#[test]
fn default_bodies_return_unsupported_extension_default() {
    let ops = RequiredOnly {
        calls: Cell::new(0),
    };
    let d: &dyn ComputeOps = &ops;
    let p = PipelineHandle::__backend_new(3, 4);
    assert!(matches!(
        d.pipeline_compile_info(&p),
        Err(ContractError::UnsupportedExtensionDefault {
            op: "pipeline_compile_info"
        })
    ));
    assert!(matches!(
        d.pipeline_occupancy(&p, 64, 16),
        Err(ContractError::UnsupportedExtensionDefault {
            op: "pipeline_occupancy"
        })
    ));
    assert_eq!(ops.calls.get(), 0);
}
