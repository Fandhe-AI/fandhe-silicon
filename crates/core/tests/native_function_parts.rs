//! 作ったパイプラインの中身を見せる口の、背後実装によらない部品（鍵 2 つと `read_native`）の確認（TASK-542 のポインタ）。

use std::any::Any;
use std::cell::Cell;
use std::sync::Arc;

use fandhe_silicon_core::capability::{
    API_BIND_GROUP_AS_CUSTOM, API_DEVICE_AS_CUSTOM, API_DEVICE_AS_HAL,
    API_PIPELINE_CACHE_AS_CUSTOM, API_PIPELINE_LAYOUT_AS_CUSTOM, API_RENDER_PIPELINE_AS_CUSTOM,
    API_SHADER_MODULE_AS_CUSTOM,
};
use fandhe_silicon_core::device::read_native;
use fandhe_silicon_core::downlevel_key::DOWNLEVEL_QUERY_KEYS;
use fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS;
use fandhe_silicon_core::limit_key::LIMIT_QUERY_KEYS;

#[test]
fn the_two_keys_have_their_own_values_and_stay_out_of_the_lists() {
    assert_eq!(
        (
            API_SHADER_MODULE_AS_CUSTOM.0,
            API_PIPELINE_CACHE_AS_CUSTOM.0
        ),
        (
            "api:wgpu/src/api/shader_module.rs:as_custom:31",
            "api:wgpu/src/api/pipeline_cache.rs:as_custom:93"
        )
    );
    for key in [API_SHADER_MODULE_AS_CUSTOM, API_PIPELINE_CACHE_AS_CUSTOM] {
        for other in [
            API_DEVICE_AS_CUSTOM,
            API_DEVICE_AS_HAL,
            API_RENDER_PIPELINE_AS_CUSTOM,
            API_BIND_GROUP_AS_CUSTOM,
            API_PIPELINE_LAYOUT_AS_CUSTOM,
        ] {
            assert_ne!(key, other);
        }
        for list in [FEATURE_QUERY_KEYS, DOWNLEVEL_QUERY_KEYS, LIMIT_QUERY_KEYS] {
            assert!(!list.contains(&key), "{key:?}");
        }
    }
}

#[test]
fn the_named_type_is_read_once_and_another_type_is_not_read() {
    let calls = Cell::new(0);
    let native: &dyn Any = &String::from("kernel");
    let read = read_native(native, |s: &String| {
        calls.set(calls.get() + 1);
        s.len()
    });
    assert_eq!((read, calls.get()), (Some(6), 1));
    let other = read_native(native, |_: &u32| calls.set(calls.get() + 1));
    assert_eq!((other, calls.get()), (None, 1));
}

/// 読んだ値の複製は持ち出せて、元の値と同じ物を指す。
#[test]
fn a_counted_clone_can_leave_the_closure() {
    let owned = Arc::new(5_u8);
    let native: &dyn Any = &owned;
    let kept = read_native(native, |a: &Arc<u8>| Arc::clone(a)).expect("the same type");
    assert!(Arc::ptr_eq(&kept, &owned));
}
