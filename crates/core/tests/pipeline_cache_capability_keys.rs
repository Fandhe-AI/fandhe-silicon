//! パイプラインの作成とキャッシュまわりの能力の鍵 4 つと一覧を、別の crate から公開のパスだけで固定する（TASK-1705）。
//!
//! 期待は文字列のリテラルで書き、製品の一覧から作らない。

use fandhe_silicon_core::binding::BINDING_CAPABILITY_KEYS;
use fandhe_silicon_core::capability::{CapabilityLevel, CapabilityQuery, FeatureId};
use fandhe_silicon_core::capability_extension_key::{
    CAPABILITY_ENTRY_KEYS, CAPABILITY_EXTENSION_KEYS, SUBGROUP_SET_KEYS,
};
use fandhe_silicon_core::compute_extension::COMPUTE_EXTENSION_KEYS;
use fandhe_silicon_core::downlevel_key::DOWNLEVEL_QUERY_KEYS;
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS;
use fandhe_silicon_core::instance_flags::InstanceFlags;
use fandhe_silicon_core::limit_key::LIMIT_QUERY_KEYS;
use fandhe_silicon_core::limit_value::{LIMIT_CAPABILITY_KEYS, SHADER_MODEL_KEYS};
use fandhe_silicon_core::memory::{MANAGED_MEMORY_KEYS, RESIDENCY_CAPABILITY_KEYS};
use fandhe_silicon_core::out_of_bounds_access::OUT_OF_BOUNDS_ACCESS_KEYS;
use fandhe_silicon_core::pipeline_cache::{
    PIPELINE_CACHE_CAPABILITY_KEYS, PIPELINE_CACHE_HIT_REQUIRED, PIPELINE_COMPILED_BYTES,
    PIPELINE_CREATION_REPORT, PIPELINE_FROM_IDENTIFIER,
};
use fandhe_silicon_core::pipeline_compile_info::PIPELINE_COMPILE_INFO_KEYS;
use fandhe_silicon_core::strict_gate::apply_strict;
use fandhe_silicon_core::texture_extension_key::{SAMPLER_EXTENSION_KEYS, TEXTURE_EXTENSION_KEYS};
use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;

#[test]
fn the_four_keys_have_fixed_names_and_order() {
    let named = [
        PIPELINE_CACHE_HIT_REQUIRED,
        PIPELINE_CREATION_REPORT,
        PIPELINE_FROM_IDENTIFIER,
        PIPELINE_COMPILED_BYTES,
    ];
    assert_eq!(PIPELINE_CACHE_CAPABILITY_KEYS, named);
    assert_eq!(
        named.map(|key| key.0),
        [
            "cap:PIPELINE_CACHE_HIT_REQUIRED",
            "cap:PIPELINE_CREATION_REPORT",
            "cap:PIPELINE_FROM_IDENTIFIER",
            "cap:PIPELINE_COMPILED_BYTES",
        ]
    );
}

#[test]
fn the_keys_do_not_appear_in_the_other_lists() {
    let others: [&[FeatureId]; 17] = [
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
        PIPELINE_COMPILE_INFO_KEYS,
        RESIDENCY_CAPABILITY_KEYS,
        SAMPLER_EXTENSION_KEYS,
        SHADER_MODEL_KEYS,
        SUBGROUP_SET_KEYS,
        TEXTURE_EXTENSION_KEYS,
        TEXTURE_FORMAT_QUERY_KEYS,
    ];
    for key in PIPELINE_CACHE_CAPABILITY_KEYS {
        for list in others {
            assert!(!list.contains(key), "{key:?}");
        }
    }
}

#[test]
fn the_strict_flag_turns_every_answer_into_not_supported() {
    let answer = CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(UnsupportedReason::NoApi),
        evidence: None,
    };
    for key in PIPELINE_CACHE_CAPABILITY_KEYS {
        assert_eq!(apply_strict(InstanceFlags::empty(), *key, answer), answer);
        assert_eq!(
            apply_strict(InstanceFlags::STRICT_WEBGPU_COMPLIANCE, *key, answer),
            CapabilityQuery {
                unsupported_reason: Some(UnsupportedReason::NotSupported),
                ..answer
            }
        );
    }
}
