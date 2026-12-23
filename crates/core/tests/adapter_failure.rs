//! adapter が無いときの失敗と消費済みの印を、外の crate から公開のパスだけで確かめる試験（TASK-1408）。

use std::sync::{Arc, Barrier};
use std::thread;

use fandhe_silicon_core::adapter::{
    ADAPTER_ALREADY_CONSUMED, AdapterConsumption, NO_ADAPTERS_FOUND, NO_COMPATIBLE_ADAPTER,
    NO_FALLBACK_ADAPTER, NO_FEATURE_LEVEL_ADAPTER, NO_PREFERRED_ADAPTER, no_adapters_found,
    no_compatible_adapter, no_fallback_adapter, no_feature_level_adapter, no_preferred_adapter,
};
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;

fn consumed_error() -> ContractError {
    ContractError::InvalidArgument("request_device: adapter is already consumed".to_string())
}

// DEV-253
#[test]
fn no_adapter_errors_are_device_unavailable() {
    let cases = [
        (
            no_adapters_found(BackendKind::Metal),
            "no adapters found (backend Metal)",
        ),
        (
            no_adapters_found(BackendKind::Vulkan),
            "no adapters found (backend Vulkan)",
        ),
        (
            no_adapters_found(BackendKind::Cuda),
            "no adapters found (backend Cuda)",
        ),
        (
            no_adapters_found(BackendKind::Dx12Compute),
            "no adapters found (backend Dx12Compute)",
        ),
        (
            no_adapters_found(BackendKind::Gl),
            "no adapters found (backend Gl)",
        ),
        (
            no_fallback_adapter(BackendKind::Metal),
            "no fallback adapter (backend Metal)",
        ),
        (
            no_fallback_adapter(BackendKind::Vulkan),
            "no fallback adapter (backend Vulkan)",
        ),
        (
            no_fallback_adapter(BackendKind::Cuda),
            "no fallback adapter (backend Cuda)",
        ),
        (
            no_fallback_adapter(BackendKind::Dx12Compute),
            "no fallback adapter (backend Dx12Compute)",
        ),
        (
            no_fallback_adapter(BackendKind::Gl),
            "no fallback adapter (backend Gl)",
        ),
        (
            no_compatible_adapter(BackendKind::Metal),
            "no adapter compatible with the surface (backend Metal)",
        ),
        (
            no_compatible_adapter(BackendKind::Vulkan),
            "no adapter compatible with the surface (backend Vulkan)",
        ),
        (
            no_compatible_adapter(BackendKind::Cuda),
            "no adapter compatible with the surface (backend Cuda)",
        ),
        (
            no_compatible_adapter(BackendKind::Dx12Compute),
            "no adapter compatible with the surface (backend Dx12Compute)",
        ),
        (
            no_compatible_adapter(BackendKind::Gl),
            "no adapter compatible with the surface (backend Gl)",
        ),
    ];
    for (err, message) in cases {
        assert_eq!(err, ContractError::DeviceUnavailable(message.to_string()));
        assert_eq!(err.to_string(), format!("device unavailable: {message}"));
    }
}

// DEV-253
#[test]
fn no_adapter_phrases_are_fixed_and_distinct() {
    assert_eq!(NO_ADAPTERS_FOUND, "no adapters found");
    assert_eq!(NO_FALLBACK_ADAPTER, "no fallback adapter");
    assert_eq!(
        NO_COMPATIBLE_ADAPTER,
        "no adapter compatible with the surface"
    );
    let phrases = [
        NO_ADAPTERS_FOUND,
        NO_FALLBACK_ADAPTER,
        NO_COMPATIBLE_ADAPTER,
    ];
    for (i, a) in phrases.iter().enumerate() {
        for (j, b) in phrases.iter().enumerate() {
            // 自分自身だけが前置きになる。
            assert_eq!(a.starts_with(b), i == j, "{a:?} / {b:?}");
        }
    }
}

// DEV-253
#[test]
fn level_and_preference_errors_are_device_unavailable() {
    let cases = [
        (
            no_feature_level_adapter(BackendKind::Metal),
            "no adapter supporting the feature level (backend Metal)",
        ),
        (
            no_feature_level_adapter(BackendKind::Vulkan),
            "no adapter supporting the feature level (backend Vulkan)",
        ),
        (
            no_feature_level_adapter(BackendKind::Cuda),
            "no adapter supporting the feature level (backend Cuda)",
        ),
        (
            no_feature_level_adapter(BackendKind::Dx12Compute),
            "no adapter supporting the feature level (backend Dx12Compute)",
        ),
        (
            no_feature_level_adapter(BackendKind::Gl),
            "no adapter supporting the feature level (backend Gl)",
        ),
        (
            no_preferred_adapter(BackendKind::Metal),
            "no adapter matching the power preference (backend Metal)",
        ),
        (
            no_preferred_adapter(BackendKind::Vulkan),
            "no adapter matching the power preference (backend Vulkan)",
        ),
        (
            no_preferred_adapter(BackendKind::Cuda),
            "no adapter matching the power preference (backend Cuda)",
        ),
        (
            no_preferred_adapter(BackendKind::Dx12Compute),
            "no adapter matching the power preference (backend Dx12Compute)",
        ),
        (
            no_preferred_adapter(BackendKind::Gl),
            "no adapter matching the power preference (backend Gl)",
        ),
    ];
    for (err, message) in cases {
        assert_eq!(err, ContractError::DeviceUnavailable(message.to_string()));
        assert_eq!(err.to_string(), format!("device unavailable: {message}"));
    }
}

// DEV-253
#[test]
fn all_adapter_phrases_are_distinct() {
    assert_eq!(
        NO_FEATURE_LEVEL_ADAPTER,
        "no adapter supporting the feature level"
    );
    assert_eq!(
        NO_PREFERRED_ADAPTER,
        "no adapter matching the power preference"
    );
    let phrases = [
        NO_ADAPTERS_FOUND,
        NO_FALLBACK_ADAPTER,
        NO_COMPATIBLE_ADAPTER,
        NO_FEATURE_LEVEL_ADAPTER,
        NO_PREFERRED_ADAPTER,
    ];
    for (i, a) in phrases.iter().enumerate() {
        for (j, b) in phrases.iter().enumerate() {
            // 自分自身だけが前置きになる。
            assert_eq!(a.starts_with(b), i == j, "{a:?} / {b:?}");
        }
    }
}

// DEV-329
#[test]
fn consumption_succeeds_once() {
    assert_eq!(ADAPTER_ALREADY_CONSUMED, "adapter is already consumed");
    let marker = AdapterConsumption::new();
    assert!(!marker.is_consumed());
    marker.try_begin("request_device").unwrap().commit();
    assert!(marker.is_consumed());
    assert_eq!(
        marker.try_begin("request_device").unwrap_err(),
        consumed_error()
    );
    assert!(marker.is_consumed());
}

// DEV-329
#[test]
fn dropped_attempt_does_not_consume() {
    let marker = AdapterConsumption::new();
    let attempt = marker.try_begin("request_device").unwrap();
    assert_eq!(
        marker.try_begin("request_device").unwrap_err(),
        consumed_error()
    );
    // 断られた呼び出しは、最中の試みの印を戻さない。
    assert!(marker.is_consumed());
    drop(attempt);
    assert!(!marker.is_consumed());
    marker.try_begin("request_device").unwrap().commit();
    assert!(marker.is_consumed());
}

// DEV-329
#[test]
fn markers_are_independent() {
    let first = AdapterConsumption::new();
    let second = AdapterConsumption::new();
    first.try_begin("request_device").unwrap().commit();
    assert!(first.is_consumed());
    assert!(!second.is_consumed());
    second.try_begin("request_device").unwrap().commit();
    assert!(second.is_consumed());
}

// DEV-329
#[test]
fn only_one_thread_consumes() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<AdapterConsumption>();

    const THREADS: usize = 8;
    let marker = Arc::new(AdapterConsumption::new());
    let barrier = Arc::new(Barrier::new(THREADS));
    let handles: Vec<_> = (0..THREADS)
        .map(|_| {
            let marker = Arc::clone(&marker);
            let barrier = Arc::clone(&barrier);
            thread::spawn(move || {
                barrier.wait();
                marker
                    .try_begin("request_device")
                    .map(|attempt| attempt.commit())
            })
        })
        .collect();
    let results: Vec<Result<(), ContractError>> =
        handles.into_iter().map(|h| h.join().unwrap()).collect();

    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    let rejected = Err(consumed_error());
    assert_eq!(
        results.iter().filter(|r| **r == rejected).count(),
        THREADS - 1
    );
    assert!(marker.is_consumed());
}
