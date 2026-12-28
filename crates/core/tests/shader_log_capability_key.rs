//! シェーダーのログの能力の鍵が、ほかの鍵の一覧に入らないことと、旗を立てたときの値を公開のパスだけで固定する（TASK-1569）。

use fandhe_silicon_core::binding::BINDING_CAPABILITY_KEYS;
use fandhe_silicon_core::capability::{CapabilityLevel, CapabilityQuery, FeatureId};
use fandhe_silicon_core::capability_extension_key::{
    CAPABILITY_ENTRY_KEYS, CAPABILITY_EXTENSION_KEYS, SUBGROUP_SET_KEYS,
};
use fandhe_silicon_core::compute_extension::COMPUTE_EXTENSION_KEYS;
use fandhe_silicon_core::diagnostic_message::SHADER_LOG;
use fandhe_silicon_core::downlevel_key::DOWNLEVEL_QUERY_KEYS;
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS;
use fandhe_silicon_core::instance_flags::InstanceFlags;
use fandhe_silicon_core::limit_key::LIMIT_QUERY_KEYS;
use fandhe_silicon_core::limit_value::{LIMIT_CAPABILITY_KEYS, SHADER_MODEL_KEYS};
use fandhe_silicon_core::memory::{MANAGED_MEMORY_KEYS, RESIDENCY_CAPABILITY_KEYS};
use fandhe_silicon_core::out_of_bounds_access::OUT_OF_BOUNDS_ACCESS_KEYS;
use fandhe_silicon_core::pipeline_cache::PIPELINE_CACHE_CAPABILITY_KEYS;
use fandhe_silicon_core::pipeline_compile_info::PIPELINE_COMPILE_INFO_KEYS;
use fandhe_silicon_core::strict_gate::apply_strict;
use fandhe_silicon_core::texture_extension_key::{SAMPLER_EXTENSION_KEYS, TEXTURE_EXTENSION_KEYS};
use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;

#[test]
fn the_key_does_not_appear_in_the_other_lists() {
    let others: [&[FeatureId]; 18] = [
        BINDING_CAPABILITY_KEYS,
        CAPABILITY_ENTRY_KEYS,
        CAPABILITY_EXTENSION_KEYS,
        COMPUTE_EXTENSION_KEYS,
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
        assert!(!list.contains(&SHADER_LOG));
    }
}

#[test]
fn the_strict_flag_turns_the_answer_into_not_supported() {
    for (level, unsupported_reason) in [
        (CapabilityLevel::S0, None),
        (CapabilityLevel::Unsupported, Some(UnsupportedReason::NoApi)),
    ] {
        let answer = CapabilityQuery {
            level,
            unsupported_reason,
            evidence: None,
        };
        assert_eq!(
            apply_strict(InstanceFlags::empty(), SHADER_LOG, answer),
            answer
        );
        assert_eq!(
            apply_strict(InstanceFlags::STRICT_WEBGPU_COMPLIANCE, SHADER_LOG, answer),
            CapabilityQuery {
                level: CapabilityLevel::Unsupported,
                unsupported_reason: Some(UnsupportedReason::NotSupported),
                evidence: None,
            }
        );
    }
}
