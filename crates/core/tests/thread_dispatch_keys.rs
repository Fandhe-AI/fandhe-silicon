//! スレッドの総数の dispatch と最大のスレッド数の問合せの鍵を、公開のパスだけで固定する公開テスト（TASK-2070 のポインタ）。
//!
//! 期待は文字列のリテラルで書き、製品の一覧から作らない。

use fandhe_silicon_core::binding::BINDING_CAPABILITY_KEYS;
use fandhe_silicon_core::capability::FeatureId;
use fandhe_silicon_core::capability_extension_key::{
    CAPABILITY_ENTRY_KEYS, CAPABILITY_EXTENSION_KEYS, SUBGROUP_SET_KEYS,
};
use fandhe_silicon_core::compute_extension::COMPUTE_EXTENSION_KEYS;
use fandhe_silicon_core::debug_capability_key::DEBUG_CAPABILITY_KEYS;
use fandhe_silicon_core::downlevel_key::DOWNLEVEL_QUERY_KEYS;
use fandhe_silicon_core::external_sync_key::EXTERNAL_SYNC_KEYS;
use fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS;
use fandhe_silicon_core::limit_key::LIMIT_QUERY_KEYS;
use fandhe_silicon_core::limit_value::{LIMIT_CAPABILITY_KEYS, SHADER_MODEL_KEYS};
use fandhe_silicon_core::memory::{
    MANAGED_MEMORY_KEYS, MEMORY_HEAP, MEMORY_PLACEMENT, RESIDENCY_CAPABILITY_KEYS, UNIFIED_MEMORY,
};
use fandhe_silicon_core::out_of_bounds_access::OUT_OF_BOUNDS_ACCESS_KEYS;
use fandhe_silicon_core::pipeline_cache::PIPELINE_CACHE_CAPABILITY_KEYS;
use fandhe_silicon_core::pipeline_compile_info::PIPELINE_COMPILE_INFO_KEYS;
use fandhe_silicon_core::texture_extension_key::{SAMPLER_EXTENSION_KEYS, TEXTURE_EXTENSION_KEYS};
use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;
use fandhe_silicon_core::thread_dispatch_key::{
    DISPATCH_THREADS, PIPELINE_MAX_THREADS, THREAD_DISPATCH_KEYS,
};

#[test]
fn the_keys_have_fixed_names_and_order() {
    let named = [DISPATCH_THREADS, PIPELINE_MAX_THREADS];
    assert_eq!(THREAD_DISPATCH_KEYS, named);
    assert_eq!(
        named.map(|key| key.0),
        ["cap:DISPATCH_THREADS", "cap:PIPELINE_MAX_THREADS"]
    );
}

#[test]
fn the_keys_do_not_appear_in_the_other_lists() {
    let others: [&[FeatureId]; 21] = [
        BINDING_CAPABILITY_KEYS,
        CAPABILITY_ENTRY_KEYS,
        CAPABILITY_EXTENSION_KEYS,
        COMPUTE_EXTENSION_KEYS,
        DEBUG_CAPABILITY_KEYS,
        DOWNLEVEL_QUERY_KEYS,
        EXTERNAL_SYNC_KEYS,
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
        &[UNIFIED_MEMORY, MEMORY_PLACEMENT, MEMORY_HEAP],
    ];
    for key in THREAD_DISPATCH_KEYS {
        for list in others {
            assert!(!list.contains(key), "{key:?}");
        }
    }
}
