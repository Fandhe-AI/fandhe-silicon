//! 共有できる同期の種類の鍵と、代わりの機能を指す理由を公開のパスだけで固定する（TASK-2129）。

use fandhe_silicon_core::binding::BINDING_CAPABILITY_KEYS;
use fandhe_silicon_core::capability::{CapabilityLevel, CapabilityQuery, FeatureId};
use fandhe_silicon_core::capability_extension_key::{
    CAPABILITY_ENTRY_KEYS, CAPABILITY_EXTENSION_KEYS, SUBGROUP_SET_KEYS,
};
use fandhe_silicon_core::compute_extension::COMPUTE_EXTENSION_KEYS;
use fandhe_silicon_core::debug_capability_key::DEBUG_CAPABILITY_KEYS;
use fandhe_silicon_core::downlevel_key::DOWNLEVEL_QUERY_KEYS;
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::external_sync_key::EXTERNAL_SYNC_KEYS;
use fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS;
use fandhe_silicon_core::limit_key::LIMIT_QUERY_KEYS;
use fandhe_silicon_core::limit_value::{LIMIT_CAPABILITY_KEYS, SHADER_MODEL_KEYS};
use fandhe_silicon_core::memory::{MANAGED_MEMORY_KEYS, RESIDENCY_CAPABILITY_KEYS};
use fandhe_silicon_core::out_of_bounds_access::OUT_OF_BOUNDS_ACCESS_KEYS;
use fandhe_silicon_core::pipeline_cache::PIPELINE_CACHE_CAPABILITY_KEYS;
use fandhe_silicon_core::pipeline_compile_info::PIPELINE_COMPILE_INFO_KEYS;
use fandhe_silicon_core::texture_extension_key::{SAMPLER_EXTENSION_KEYS, TEXTURE_EXTENSION_KEYS};
use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;

const EXPECTED: [&str; 10] = [
    "cap:EXTERNAL_SYNC_TIMELINE_SEMAPHORE_OPAQUE_FD_EXPORT",
    "cap:EXTERNAL_SYNC_TIMELINE_SEMAPHORE_OPAQUE_FD_IMPORT",
    "cap:EXTERNAL_SYNC_BINARY_SEMAPHORE_OPAQUE_FD_EXPORT",
    "cap:EXTERNAL_SYNC_BINARY_SEMAPHORE_OPAQUE_FD_IMPORT",
    "cap:EXTERNAL_SYNC_FENCE_OPAQUE_FD_EXPORT",
    "cap:EXTERNAL_SYNC_FENCE_OPAQUE_FD_IMPORT",
    "cap:EXTERNAL_SYNC_BINARY_SEMAPHORE_SYNC_FD_EXPORT",
    "cap:EXTERNAL_SYNC_BINARY_SEMAPHORE_SYNC_FD_IMPORT",
    "cap:EXTERNAL_SYNC_FENCE_SYNC_FD_EXPORT",
    "cap:EXTERNAL_SYNC_FENCE_SYNC_FD_IMPORT",
];

#[test]
fn external_sync_keys_are_unique_and_split_by_direction() {
    let keys: Vec<&str> = EXTERNAL_SYNC_KEYS.iter().map(|k| k.0).collect();
    assert_eq!(keys, EXPECTED);
    for (i, key) in keys.iter().enumerate() {
        assert!(!keys[..i].contains(key), "{key}");
    }
    let stems = |suffix: &str| -> Vec<&str> {
        keys.iter().filter_map(|k| k.strip_suffix(suffix)).collect()
    };
    assert_eq!(stems("_EXPORT").len(), 5);
    assert_eq!(stems("_EXPORT"), stems("_IMPORT"));
}

#[test]
fn the_keys_do_not_appear_in_the_other_lists() {
    let others: [&[FeatureId]; 19] = [
        BINDING_CAPABILITY_KEYS,
        CAPABILITY_ENTRY_KEYS,
        CAPABILITY_EXTENSION_KEYS,
        COMPUTE_EXTENSION_KEYS,
        DEBUG_CAPABILITY_KEYS,
        DOWNLEVEL_QUERY_KEYS,
        FEATURE_QUERY_KEYS,
        LIMIT_CAPABILITY_KEYS,
        LIMIT_QUERY_KEYS,
        MANAGED_MEMORY_KEYS,
        OUT_OF_BOUNDS_ACCESS_KEYS,
        PIPELINE_CACHE_CAPABILITY_KEYS,
        PIPELINE_COMPILE_INFO_KEYS,
        RESIDENCY_CAPABILITY_KEYS,
        SAMPLER_EXTENSION_KEYS,
        SHADER_MODEL_KEYS,
        SUBGROUP_SET_KEYS,
        TEXTURE_EXTENSION_KEYS,
        TEXTURE_FORMAT_QUERY_KEYS,
    ];
    for list in others {
        for key in EXTERNAL_SYNC_KEYS {
            assert!(!list.contains(key), "{key:?}");
        }
    }
}

#[test]
fn provided_by_alternative_points_at_a_key() {
    for &feature in EXTERNAL_SYNC_KEYS {
        let query = CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::ProvidedByAlternative { feature }),
            evidence: None,
        };
        let copied = query;
        assert_eq!(copied, query);
        let Some(UnsupportedReason::ProvidedByAlternative { feature: read }) =
            copied.unsupported_reason
        else {
            panic!("unexpected reason: {copied:?}");
        };
        assert_eq!(read, feature);
        assert!(EXTERNAL_SYNC_KEYS.contains(&read));
    }
}
