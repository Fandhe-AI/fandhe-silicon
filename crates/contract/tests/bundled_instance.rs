//! `BundledInstance::new` と `request_with` の戻り値を公開の口から確かめる（TASK-2967）。既定で流れる試験は device に
//! 触らず、本物の GL のライブラリも開かない。GL を含みうる記述子は `descriptor_opening_nothing` で作る。
#![cfg(feature = "contract-core")]

use fandhe_silicon_contract::build_backends::enabled_backends;
use fandhe_silicon_contract::instance::BundledInstance;
#[cfg(feature = "sync-request")]
use fandhe_silicon_contract::instance::request_with;
use fandhe_silicon_core::backend_set::BackendSet;
#[cfg(feature = "sync-request")]
use fandhe_silicon_core::capability::BackendKind;
#[cfg(feature = "sync-request")]
use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::instance::InstanceDescriptor;

/// 既定の記述子から、本物のライブラリを開く背後実装を外したもの。
///
/// GL は Apple の target ではライブラリを開かないので、そこでは残す。
fn descriptor_opening_nothing() -> InstanceDescriptor {
    let mut descriptor = InstanceDescriptor::default();
    if !cfg!(target_vendor = "apple") {
        descriptor.backends = descriptor.backends.difference(BackendSet::GL);
    }
    descriptor
}

#[test]
fn requests_outside_the_build_are_invalid() {
    for backends in [BackendSet::empty(), BackendSet::DX12_COMPUTE] {
        let mut descriptor = InstanceDescriptor::default();
        descriptor.backends = backends;
        let result = BundledInstance::new(&descriptor);
        assert!(
            matches!(result, Err(ContractError::InvalidCombination(_))),
            "{result:?}"
        );
    }
}

#[test]
fn default_descriptor_follows_the_build_set() {
    let descriptor = descriptor_opening_nothing();
    let result = BundledInstance::new(&descriptor);
    if descriptor
        .backends
        .intersection(enabled_backends())
        .is_empty()
    {
        assert!(
            matches!(result, Err(ContractError::InvalidCombination(_))),
            "{result:?}"
        );
    } else {
        assert!(
            matches!(result, Err(ContractError::DeviceUnavailable(_))),
            "{result:?}"
        );
    }
}

/// `descriptor` で `backend` を名指し、戻り値の device は捨てる。
#[cfg(feature = "sync-request")]
fn requested(descriptor: &InstanceDescriptor, backend: BackendKind) -> Result<(), ContractError> {
    let req = DeviceRequest {
        backend,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    };
    request_with(descriptor, req).map(|_| ())
}

#[cfg(feature = "sync-request")]
#[test]
fn named_backend_outside_the_descriptor_is_invalid() {
    for backend in BackendSet::all().iter().filter_map(BackendSet::to_kind) {
        let mut descriptor = InstanceDescriptor::default();
        descriptor.backends = BackendSet::all().difference(BackendSet::from_kind(backend));
        let result = requested(&descriptor, backend);
        assert!(
            matches!(result, Err(ContractError::InvalidCombination(_))),
            "{backend:?}: {result:?}"
        );
    }
}

#[cfg(feature = "sync-request")]
#[test]
fn named_backend_in_the_build_is_unavailable() {
    let descriptor = descriptor_opening_nothing();
    let built = descriptor.backends.intersection(enabled_backends());
    for backend in built.iter().filter_map(BackendSet::to_kind) {
        let result = requested(&descriptor, backend);
        assert!(
            matches!(result, Err(ContractError::DeviceUnavailable(_))),
            "{backend:?}: {result:?}"
        );
    }
}

// ERR-71
#[cfg(feature = "sync-request")]
#[test]
fn a_shader_log_request_to_a_backend_that_cannot_receive_it_is_unsupported() {
    let mut logging = InstanceDescriptor::default();
    logging.shader_log.enabled = true;
    let mut resized = InstanceDescriptor::default();
    resized.shader_log.buffer_bytes = 4096;
    let mut oversized = logging.clone();
    oversized.shader_log.buffer_bytes = u32::MAX;
    for backend in enabled_backends().iter().filter_map(BackendSet::to_kind) {
        for descriptor in [&logging, &resized] {
            let expected = if backend == BackendKind::Metal {
                // 集合にある背後実装は、既定の要求と同じ所まで進む。
                requested(&InstanceDescriptor::default(), backend)
            } else {
                Err(ContractError::Unsupported {
                    op: "request(shader log)",
                    backend,
                })
            };
            assert_eq!(requested(descriptor, backend), expected);
        }
        let result = requested(&oversized, backend);
        assert!(
            matches!(result, Err(ContractError::InvalidArgument(_))),
            "{backend:?}: {result:?}"
        );
    }
}

/// GL だけの記述子。
#[cfg(all(
    feature = "backend-gl",
    not(target_arch = "wasm32"),
    not(target_os = "windows")
))]
fn gl_only() -> InstanceDescriptor {
    let mut descriptor = InstanceDescriptor::default();
    descriptor.backends = BackendSet::GL;
    descriptor
}

/// Apple の target では、公開の口から GL の部品を作る道を通り、ライブラリを開かずに理由が返る。
#[cfg(all(feature = "backend-gl", target_vendor = "apple"))]
#[test]
fn gl_is_unavailable_without_opening_a_library_on_apple_targets() {
    let results = [
        BundledInstance::new(&gl_only()).map(|_| ()),
        requested(&gl_only(), BackendKind::Gl),
    ];
    for result in results {
        assert!(
            matches!(&result, Err(ContractError::DeviceUnavailable(text))
                if text.contains("libEGL is not opened on Apple targets")),
            "{result:?}"
        );
    }
}

#[cfg(all(
    feature = "backend-gl",
    not(target_arch = "wasm32"),
    not(target_os = "windows"),
    not(target_vendor = "apple")
))]
#[test]
#[ignore = "opens the real EGL library; run alone with --ignored --exact"]
fn gl_is_reached_through_the_public_entry_points() {
    use fandhe_silicon_core::instance::{Instance, SyncInstance};

    let instance = BundledInstance::new(&gl_only()).expect("instance");
    assert_eq!(instance.backends(), BackendSet::GL);
    let adapters = instance.enumerate_adapters().expect("adapters");
    assert_eq!(adapters.adapters.len(), 1);
    let device = requested(&gl_only(), BackendKind::Gl);
    assert_eq!(device, Ok(()));
}
