//! 複素数の演算の能力の問合せの鍵を、公開のパスだけで固定する公開テスト（TASK-2803）。
//!
//! 期待は文字列のリテラルで書き、製品の一覧から作らない。

use fandhe_silicon_core::binding::BINDING_CAPABILITY_KEYS;
use fandhe_silicon_core::capability::FeatureId;
use fandhe_silicon_core::capability_extension_key::{CAPABILITY_EXTENSION_KEYS, SUBGROUP_SET_KEYS};
use fandhe_silicon_core::complex::{
    COMPLEX_CAPABILITY_KEYS, COMPLEX_COMPARE_BF16, COMPLEX_COMPARE_F16, COMPLEX_COMPARE_F32,
    COMPLEX_COMPARE_F64, COMPLEX_CORE_BF16, COMPLEX_CORE_F16, COMPLEX_CORE_F32, COMPLEX_CORE_F64,
    COMPLEX_MATH_BF16, COMPLEX_MATH_F16, COMPLEX_MATH_F32, COMPLEX_MATH_F64, ComplexClass,
    ComplexPrecision, complex_feature,
};
use fandhe_silicon_core::compute_extension::COMPUTE_EXTENSION_KEYS;
use fandhe_silicon_core::debug_capability_key::DEBUG_CAPABILITY_KEYS;
use fandhe_silicon_core::external_sync_key::EXTERNAL_SYNC_KEYS;
use fandhe_silicon_core::limit_value::LIMIT_CAPABILITY_KEYS;
use fandhe_silicon_core::memory::{
    MANAGED_MEMORY_KEYS, MEMORY_HEAP, MEMORY_PLACEMENT, RESIDENCY_CAPABILITY_KEYS, UNIFIED_MEMORY,
};
use fandhe_silicon_core::out_of_bounds_access::OUT_OF_BOUNDS_ACCESS_KEYS;
use fandhe_silicon_core::pipeline_cache::PIPELINE_CACHE_CAPABILITY_KEYS;
use fandhe_silicon_core::pipeline_compile_info::PIPELINE_COMPILE_INFO_KEYS;
use fandhe_silicon_core::texture_extension_key::{SAMPLER_EXTENSION_KEYS, TEXTURE_EXTENSION_KEYS};
use fandhe_silicon_core::thread_dispatch_key::THREAD_DISPATCH_KEYS;

#[test]
fn the_keys_have_fixed_names_and_order() {
    let named = [
        COMPLEX_CORE_F16,
        COMPLEX_CORE_BF16,
        COMPLEX_CORE_F32,
        COMPLEX_CORE_F64,
        COMPLEX_COMPARE_F16,
        COMPLEX_COMPARE_BF16,
        COMPLEX_COMPARE_F32,
        COMPLEX_COMPARE_F64,
        COMPLEX_MATH_F16,
        COMPLEX_MATH_BF16,
        COMPLEX_MATH_F32,
        COMPLEX_MATH_F64,
    ];
    assert_eq!(COMPLEX_CAPABILITY_KEYS, named);
    assert_eq!(
        named.map(|key| key.0),
        [
            "cap:COMPLEX_CORE_F16",
            "cap:COMPLEX_CORE_BF16",
            "cap:COMPLEX_CORE_F32",
            "cap:COMPLEX_CORE_F64",
            "cap:COMPLEX_COMPARE_F16",
            "cap:COMPLEX_COMPARE_BF16",
            "cap:COMPLEX_COMPARE_F32",
            "cap:COMPLEX_COMPARE_F64",
            "cap:COMPLEX_MATH_F16",
            "cap:COMPLEX_MATH_BF16",
            "cap:COMPLEX_MATH_F32",
            "cap:COMPLEX_MATH_F64",
        ]
    );
}

#[test]
fn each_pair_of_class_and_precision_has_its_own_key() {
    let classes = [
        ComplexClass::Core,
        ComplexClass::Compare,
        ComplexClass::Math,
    ];
    let precisions = [
        ComplexPrecision::F16,
        ComplexPrecision::Bf16,
        ComplexPrecision::F32,
        ComplexPrecision::F64,
    ];
    let keys: Vec<FeatureId> = classes
        .iter()
        .flat_map(|&c| precisions.iter().map(move |&p| complex_feature(c, p)))
        .collect();
    assert_eq!(keys, COMPLEX_CAPABILITY_KEYS);
}

#[test]
fn the_keys_do_not_appear_in_the_other_lists() {
    let others: [&[FeatureId]; 16] = [
        BINDING_CAPABILITY_KEYS,
        CAPABILITY_EXTENSION_KEYS,
        COMPUTE_EXTENSION_KEYS,
        DEBUG_CAPABILITY_KEYS,
        EXTERNAL_SYNC_KEYS,
        LIMIT_CAPABILITY_KEYS,
        MANAGED_MEMORY_KEYS,
        OUT_OF_BOUNDS_ACCESS_KEYS,
        PIPELINE_CACHE_CAPABILITY_KEYS,
        PIPELINE_COMPILE_INFO_KEYS,
        RESIDENCY_CAPABILITY_KEYS,
        SAMPLER_EXTENSION_KEYS,
        SUBGROUP_SET_KEYS,
        TEXTURE_EXTENSION_KEYS,
        THREAD_DISPATCH_KEYS,
        &[UNIFIED_MEMORY, MEMORY_PLACEMENT, MEMORY_HEAP],
    ];
    for key in COMPLEX_CAPABILITY_KEYS {
        for list in others {
            assert!(!list.contains(key), "{key:?}");
        }
    }
}
