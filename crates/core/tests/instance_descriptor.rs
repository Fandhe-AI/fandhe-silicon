//! `instance` module の記述子と閾値の型を、外の crate から公開のパスだけで固定する試験（TASK-2967）。

use fandhe_silicon_core::backend_set::BackendSet;
use fandhe_silicon_core::instance::{InstanceDescriptor, MemoryBudgetThresholds};
use fandhe_silicon_core::instance_flags::InstanceFlags;

// DEV-218
#[test]
fn descriptor_defaults_to_all_backends_no_flags_no_thresholds() {
    let d = InstanceDescriptor::default();
    assert_eq!(d.backends.bits(), 0b1_1111);
    assert_eq!(d.flags.bits(), 0);
    assert_eq!(d.memory_budget_thresholds.for_resource_creation, None);
    assert_eq!(d.memory_budget_thresholds.for_device_loss, None);
}

// DEV-237・DEV-238
#[test]
fn thresholds_keep_every_assigned_value() {
    for value in [Some(0), Some(100), Some(255), None] {
        let mut d = InstanceDescriptor::default();
        d.memory_budget_thresholds.for_device_loss = Some(7);
        d.memory_budget_thresholds.for_resource_creation = value;
        assert_eq!(d.memory_budget_thresholds.for_resource_creation, value);
        assert_eq!(d.memory_budget_thresholds.for_device_loss, Some(7));

        let mut d = InstanceDescriptor::default();
        d.memory_budget_thresholds.for_resource_creation = Some(7);
        d.memory_budget_thresholds.for_device_loss = value;
        assert_eq!(d.memory_budget_thresholds.for_device_loss, value);
        assert_eq!(d.memory_budget_thresholds.for_resource_creation, Some(7));
    }
}

#[test]
fn values_differing_in_one_field_are_not_equal() {
    let base = InstanceDescriptor::default();
    assert_eq!(base, InstanceDescriptor::default());

    let mut backends = base.clone();
    backends.backends = BackendSet::VULKAN;
    let mut flags = base.clone();
    flags.flags = InstanceFlags::DEBUG;
    let mut creation = base.clone();
    creation.memory_budget_thresholds.for_resource_creation = Some(0);
    let mut loss = base.clone();
    loss.memory_budget_thresholds.for_device_loss = Some(0);

    let all = [base, backends, flags, creation, loss];
    for (i, a) in all.iter().enumerate() {
        for (j, b) in all.iter().enumerate() {
            assert_eq!(a == b, i == j, "{i} {j}");
        }
    }
    assert_ne!(
        MemoryBudgetThresholds::default(),
        all[3].memory_budget_thresholds
    );
}
