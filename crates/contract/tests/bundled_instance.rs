//! `BundledInstance::new` の戻り値を公開の口から確かめる（TASK-2967）。device には触らない。
#![cfg(feature = "contract-core")]

use fandhe_silicon_contract::build_backends::enabled_backends;
use fandhe_silicon_contract::instance::BundledInstance;
use fandhe_silicon_core::backend_set::BackendSet;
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
