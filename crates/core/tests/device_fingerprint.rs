//! device の識別の値とキャッシュの保存先の名前の確認（TASK-1683）。
//!
//! 公開のパスだけを使い、名前の形・同じ値と違う値の扱い・成果物のキャッシュキーとの違いを固定する。

use std::collections::HashSet;

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::compute_extension::{ComputeExtensionValues, PipelineExtensionValues};
use fandhe_silicon_core::device_fingerprint::{DeviceFingerprint, pipeline_cache_name};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    BindingLayout, CacheKey, ComputeOps, PipelineHandle, PipelineInput, ThreadgroupMemory,
};
use fandhe_silicon_core::hash::sha256_u64;

const SAMPLES: [u64; 7] = [
    0,
    1,
    0xabc,
    0x0123_4567_89ab_cdee,
    0x0123_4567_89ab_cdef,
    1 << 63,
    u64::MAX,
];

fn name_of(v: u64) -> String {
    pipeline_cache_name(DeviceFingerprint::from_u64(v))
}

// ART-141
#[test]
fn name_has_the_fixed_form() {
    assert_eq!(name_of(0), "fandhe_silicon_cache_0000000000000000");
    assert_eq!(name_of(0xabc), "fandhe_silicon_cache_0000000000000abc");
    assert_eq!(
        name_of(0x0123_4567_89ab_cdef),
        "fandhe_silicon_cache_0123456789abcdef"
    );
    assert_eq!(name_of(u64::MAX), "fandhe_silicon_cache_ffffffffffffffff");
}

// ART-141
#[test]
fn same_value_gives_the_same_name() {
    for v in [0, 1, u64::MAX, 0x0123_4567_89ab_cdef] {
        let a = DeviceFingerprint::from_u64(v);
        let b = DeviceFingerprint::from_u64(v);
        assert_eq!(pipeline_cache_name(a), pipeline_cache_name(b));
    }
}

// ART-141
#[test]
fn different_values_give_different_names() {
    let names: HashSet<String> = SAMPLES.iter().map(|&v| name_of(v)).collect();
    assert_eq!(names.len(), 7);
}

// ART-141
#[test]
fn name_characters_and_length() {
    for v in SAMPLES {
        let n = name_of(v);
        assert_eq!(n.len(), 37);
        assert!(n.starts_with("fandhe_silicon_cache_"));
        assert!(
            n.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        );
        for bad in ['/', '\\', '.', '\0', ' '] {
            assert!(!n.contains(bad));
        }
    }
}

// ART-141
#[test]
fn fingerprint_keeps_its_value() {
    for v in [0, 1, u64::MAX] {
        assert_eq!(DeviceFingerprint::from_u64(v).as_u64(), v);
    }
    let a = DeviceFingerprint::from_u64(5);
    let b = DeviceFingerprint::from_u64(5);
    assert_eq!(a, b);
    assert_ne!(a, DeviceFingerprint::from_u64(6));
    let set: HashSet<DeviceFingerprint> = [a, b].into_iter().collect();
    assert_eq!(set.len(), 1);
}

/// キーだけを返す、試験の中の実装。
struct KeyOnly;

impl ComputeOps for KeyOnly {
    fn compute_extension_values(&self) -> ComputeExtensionValues {
        ComputeExtensionValues::new()
    }

    fn compute_pipeline_extension_values(
        &self,
        _pipeline: &PipelineHandle,
        _threads_per_threadgroup: [u32; 3],
        _threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<PipelineExtensionValues, ContractError> {
        Err(ContractError::Unsupported {
            op: "compute_pipeline_extension_values",
            backend: BackendKind::Vulkan,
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

    fn pipeline_max_threads(&self, _: &PipelineHandle) -> Result<u32, ContractError> {
        Err(ContractError::Unsupported {
            op: "pipeline_max_threads",
            backend: BackendKind::Vulkan,
        })
    }

    fn create_pipeline(
        &self,
        _input: PipelineInput<'_>,
        _layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        Err(ContractError::Unsupported {
            op: "create_pipeline",
            backend: BackendKind::Vulkan,
        })
    }

    fn pipeline_cache_key(
        &self,
        input: &PipelineInput<'_>,
        bounds_checked: bool,
    ) -> Option<CacheKey> {
        match input {
            PipelineInput::Wgsl { source, .. } => Some(CacheKey {
                source_hash: sha256_u64(source.as_bytes()),
                compiler_id: "test-compiler",
                compiler_version: 1,
                target: "test-target",
                options_hash: 0,
                bounds_checked,
                specialization_hash: 0,
                driver_version: None,
            }),
            _ => None,
        }
    }
}

fn wgsl(source: &str) -> PipelineInput<'_> {
    PipelineInput::Wgsl {
        source,
        entry_point: "main",
    }
}

// ART-141
#[test]
fn name_is_not_the_artifact_cache_key() {
    let ops = KeyOnly;
    let f = DeviceFingerprint::from_u64(0x0123_4567_89ab_cdef);
    let k1 = ops.pipeline_cache_key(&wgsl("fn main() {}"), true);
    let k2 = ops.pipeline_cache_key(&wgsl("fn main() { }"), true);
    assert!(k1.is_some() && k2.is_some());
    assert_ne!(k1, k2);
    assert_eq!(pipeline_cache_name(f), pipeline_cache_name(f));

    let input = wgsl("fn main() {}");
    let g = DeviceFingerprint::from_u64(1);
    assert_eq!(
        ops.pipeline_cache_key(&input, true),
        ops.pipeline_cache_key(&input, true)
    );
    assert_ne!(pipeline_cache_name(f), pipeline_cache_name(g));
}
