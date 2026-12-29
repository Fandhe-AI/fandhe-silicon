//! `BundledInstance::new` と `request_with` の戻り値を公開の口から確かめる（TASK-2967）。device には触らない。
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
    let result = BundledInstance::new(&InstanceDescriptor::default());
    if enabled_backends().is_empty() {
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
    for backend in enabled_backends().iter().filter_map(BackendSet::to_kind) {
        let result = requested(&InstanceDescriptor::default(), backend);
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
