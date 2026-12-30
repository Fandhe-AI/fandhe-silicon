//! `instance` module の記述子と閾値の型を、外の crate から公開のパスだけで固定する試験（TASK-2967）。

use fandhe_silicon_core::backend_set::BackendSet;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::instance::{
    GlDebugFns, GlFenceBehavior, Gles3MinorVersion, InstanceDescriptor, MemoryBudgetThresholds,
    ShaderLogOptions,
};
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
    let mut log = base.clone();
    log.shader_log.enabled = true;
    let mut log_bytes = base.clone();
    log_bytes.shader_log.buffer_bytes = 1;
    let mut gl = base.clone();
    gl.gl.gles_minor_version = Gles3MinorVersion::Version0;
    let mut gl_debug = base.clone();
    gl_debug.gl.debug_fns = GlDebugFns::Disabled;
    let mut gl_fence = base.clone();
    gl_fence.gl.fence_behavior = GlFenceBehavior::AutoFinish;

    let all = [
        base, backends, flags, creation, loss, log, log_bytes, gl, gl_debug, gl_fence,
    ];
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

// ERR-71
#[test]
fn shader_log_is_off_with_one_mebibyte_by_default() {
    let options = InstanceDescriptor::default().shader_log;
    assert!(!options.enabled);
    assert_eq!(options.buffer_bytes, 1_048_576);
    assert_eq!(options, ShaderLogOptions::default());
    assert_eq!(options.check(), Ok(()));
}

// ERR-71
#[test]
fn shader_log_buffer_size_outside_the_range_is_invalid_with_and_without_the_flag() {
    for enabled in [false, true] {
        let checked = |bytes: u32| {
            let mut options = ShaderLogOptions::default();
            options.enabled = enabled;
            options.buffer_bytes = bytes;
            options.check()
        };
        for bytes in [1, 1024, 67_108_864] {
            assert_eq!(checked(bytes), Ok(()), "{enabled} {bytes}");
        }
        for bytes in [0, 67_108_865, u32::MAX] {
            assert_eq!(
                checked(bytes),
                Err(ContractError::InvalidArgument(format!(
                    "shader log buffer size must be between 1 and 67108864 bytes: {bytes}"
                ))),
                "{enabled}"
            );
        }
    }
}

// TASK-2609
#[test]
fn the_gles_minor_version_is_automatic_by_default_and_keeps_an_assigned_value() {
    let mut d = InstanceDescriptor::default();
    assert_eq!(d.gl.gles_minor_version, Gles3MinorVersion::Automatic);
    for version in [Gles3MinorVersion::Version0, Gles3MinorVersion::Version2] {
        d.gl.gles_minor_version = version;
        assert_eq!(d.gl.gles_minor_version, version);
    }
}

// TASK-2609
#[test]
fn the_debug_functions_are_automatic_by_default_and_keep_an_assigned_value() {
    let mut d = InstanceDescriptor::default();
    assert_eq!(d.gl.debug_fns, GlDebugFns::Auto);
    for setting in [
        GlDebugFns::ForceEnabled,
        GlDebugFns::Disabled,
        GlDebugFns::Auto,
    ] {
        d.gl.debug_fns = setting;
        assert_eq!(d.gl.debug_fns, setting);
    }
}

// TASK-2609
#[test]
fn the_fence_behavior_is_normal_by_default_and_keeps_an_assigned_value() {
    let mut d = InstanceDescriptor::default();
    assert_eq!(d.gl.fence_behavior, GlFenceBehavior::Normal);
    for behavior in [GlFenceBehavior::AutoFinish, GlFenceBehavior::Normal] {
        d.gl.fence_behavior = behavior;
        assert_eq!(d.gl.fence_behavior, behavior);
    }
}
