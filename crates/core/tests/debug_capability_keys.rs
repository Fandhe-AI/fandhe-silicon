//! デバッグ向けの操作の能力の鍵と一覧を、別の crate から公開のパスだけで固定する公開テスト（TASK-1918 のポインタ）。
//!
//! 期待は文字列のリテラルで書き、製品の一覧から作らない。

use fandhe_silicon_core::binding::BINDING_CAPABILITY_KEYS;
use fandhe_silicon_core::capability::FeatureId;
use fandhe_silicon_core::capability_extension_key::{CAPABILITY_EXTENSION_KEYS, SUBGROUP_SET_KEYS};
use fandhe_silicon_core::compute_extension::COMPUTE_EXTENSION_KEYS;
use fandhe_silicon_core::debug_capability_key::{
    CAPTURE_DEVICE, CAPTURE_REGION, DEBUG_CAPABILITY_KEYS, LABEL_DELIVERY,
    PIPELINE_SHADER_VALIDATION,
};
use fandhe_silicon_core::limit_value::LIMIT_CAPABILITY_KEYS;
use fandhe_silicon_core::memory::{MANAGED_MEMORY_KEYS, RESIDENCY_CAPABILITY_KEYS};
use fandhe_silicon_core::out_of_bounds_access::OUT_OF_BOUNDS_ACCESS_KEYS;
use fandhe_silicon_core::pipeline_cache::PIPELINE_CACHE_CAPABILITY_KEYS;
use fandhe_silicon_core::pipeline_compile_info::PIPELINE_COMPILE_INFO_KEYS;
use fandhe_silicon_core::texture_extension_key::{SAMPLER_EXTENSION_KEYS, TEXTURE_EXTENSION_KEYS};

#[test]
fn the_keys_have_fixed_names_and_order() {
    let named = [
        LABEL_DELIVERY,
        CAPTURE_REGION,
        CAPTURE_DEVICE,
        PIPELINE_SHADER_VALIDATION,
    ];
    assert_eq!(DEBUG_CAPABILITY_KEYS, named);
    assert_eq!(
        named.map(|key| key.0),
        [
            "cap:LABEL_DELIVERY",
            "cap:CAPTURE_REGION",
            "cap:CAPTURE_DEVICE",
            "cap:PIPELINE_SHADER_VALIDATION",
        ]
    );
}

#[test]
fn the_keys_do_not_appear_in_the_other_lists() {
    let others: [&[FeatureId]; 12] = [
        BINDING_CAPABILITY_KEYS,
        CAPABILITY_EXTENSION_KEYS,
        COMPUTE_EXTENSION_KEYS,
        LIMIT_CAPABILITY_KEYS,
        OUT_OF_BOUNDS_ACCESS_KEYS,
        PIPELINE_COMPILE_INFO_KEYS,
        RESIDENCY_CAPABILITY_KEYS,
        SAMPLER_EXTENSION_KEYS,
        TEXTURE_EXTENSION_KEYS,
        SUBGROUP_SET_KEYS,
        PIPELINE_CACHE_CAPABILITY_KEYS,
        MANAGED_MEMORY_KEYS,
    ];
    for key in DEBUG_CAPABILITY_KEYS {
        for list in others {
            assert!(!list.contains(key), "{key:?}");
        }
    }
}
