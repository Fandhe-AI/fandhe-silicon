//! 常駐の能力の鍵 4 つと一覧を、別の crate から公開のパスだけで固定する公開テスト（TASK-1826 のポインタ）。
//!
//! 期待は文字列のリテラルで書き、製品の一覧から作らない。

use fandhe_silicon_core::binding::BINDING_CAPABILITY_KEYS;
use fandhe_silicon_core::capability::FeatureId;
use fandhe_silicon_core::capability_extension_key::CAPABILITY_EXTENSION_KEYS;
use fandhe_silicon_core::compute_extension::COMPUTE_EXTENSION_KEYS;
use fandhe_silicon_core::limit_value::LIMIT_CAPABILITY_KEYS;
use fandhe_silicon_core::memory::{
    PAGEABLE_DEVICE_MEMORY, RESIDENCY_CAPABILITY_KEYS, RESIDENCY_LIMIT, RESIDENCY_PRIORITY,
    RESIDENCY_SET,
};
use fandhe_silicon_core::out_of_bounds_access::OUT_OF_BOUNDS_ACCESS_KEYS;
use fandhe_silicon_core::pipeline_compile_info::PIPELINE_COMPILE_INFO_KEYS;
use fandhe_silicon_core::texture_extension_key::{SAMPLER_EXTENSION_KEYS, TEXTURE_EXTENSION_KEYS};

#[test]
fn the_four_keys_have_fixed_names_and_order() {
    let named = [
        RESIDENCY_SET,
        RESIDENCY_LIMIT,
        RESIDENCY_PRIORITY,
        PAGEABLE_DEVICE_MEMORY,
    ];
    assert_eq!(RESIDENCY_CAPABILITY_KEYS, named);
    assert_eq!(
        named.map(|key| key.0),
        [
            "cap:RESIDENCY_SET",
            "cap:RESIDENCY_LIMIT",
            "cap:RESIDENCY_PRIORITY",
            "cap:PAGEABLE_DEVICE_MEMORY",
        ]
    );
}

#[test]
fn the_keys_do_not_appear_in_the_other_lists() {
    let others: [&[FeatureId]; 8] = [
        BINDING_CAPABILITY_KEYS,
        CAPABILITY_EXTENSION_KEYS,
        COMPUTE_EXTENSION_KEYS,
        LIMIT_CAPABILITY_KEYS,
        OUT_OF_BOUNDS_ACCESS_KEYS,
        PIPELINE_COMPILE_INFO_KEYS,
        SAMPLER_EXTENSION_KEYS,
        TEXTURE_EXTENSION_KEYS,
    ];
    for key in RESIDENCY_CAPABILITY_KEYS {
        for list in others {
            assert!(!list.contains(key), "{key:?}");
        }
    }
}
