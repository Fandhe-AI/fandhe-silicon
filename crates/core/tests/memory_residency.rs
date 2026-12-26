//! 常駐の優先度の値の検査と、常駐の操作を提供しない `StubDevice` の返す値を、別の crate から確かめる
//! （TASK-1826 のポインタ）。GPU には触れない。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{ResidencyPriority, ResidencySetHandle};

fn priority(value: f32) -> ResidencyPriority {
    ResidencyPriority::new(value).expect("a value in the range")
}

#[test]
fn a_priority_keeps_a_value_in_the_range() {
    for value in [0.0, f32::MIN_POSITIVE, 0.25, 0.5, 1.0 - f32::EPSILON, 1.0] {
        assert_eq!(priority(value).value(), value);
    }
    assert!(priority(0.25) < priority(0.5));
}

#[test]
fn a_priority_rejects_every_other_value() {
    let below = -f32::MIN_POSITIVE;
    let above = 1.0 + f32::EPSILON;
    for value in [
        below,
        above,
        -1.0,
        2.0,
        f32::MAX,
        f32::MIN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
        -f32::NAN,
    ] {
        assert_eq!(
            ResidencyPriority::new(value),
            Err(ContractError::InvalidArgument(
                "residency priority must be between 0.0 and 1.0".into()
            )),
            "{value}"
        );
    }
}

#[test]
fn a_set_handle_can_be_shared_between_threads() {
    fn check<T: Send + Sync>() {}
    check::<ResidencySetHandle>();
    check::<ResidencyPriority>();
}

#[test]
fn a_set_handle_gives_back_the_numbers_it_was_made_from() {
    let set = ResidencySetHandle::__backend_new(5, 3, 1);
    assert_eq!(set.__backend_generation(), 5);
    assert_eq!(set.__backend_id(), 3);
    assert_eq!(set.__backend_device_id(), 1);
}

/// 提供しない背後実装は、成功を返さずに、呼んだ操作の名前つきの `Unsupported` を返す。
#[cfg(feature = "test-support")]
#[test]
fn a_device_without_residency_control_refuses_every_operation() {
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
    };
    use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
    use fandhe_silicon_core::stub_device::StubDeviceProvider;

    let backend = BackendKind::Metal;
    let device: Box<dyn Device> = StubDeviceProvider::request(DeviceRequest {
        backend,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    })
    .expect("device");
    let memory = device.memory();
    let buffer: BufferHandle = memory.allocate(16, BufferUsage::STORAGE).expect("allocate");
    let set = ResidencySetHandle::__backend_new(1, 1, 1);
    let refused = |op| Err(ContractError::Unsupported { op, backend });

    assert_eq!(
        memory.create_residency_set().map(drop),
        refused("create_residency_set")
    );
    assert_eq!(
        memory.residency_set_add(&set, &buffer),
        refused("residency_set_add")
    );
    assert_eq!(
        memory.residency_set_remove(&set, &buffer),
        refused("residency_set_remove")
    );
    assert_eq!(
        memory.residency_set_commit(&set),
        refused("residency_set_commit")
    );
    assert_eq!(
        memory.set_residency_priority(&buffer, priority(0.5)),
        refused("set_residency_priority")
    );
    for limit in [None, Some(0), Some(u64::MAX)] {
        assert_eq!(
            memory.set_residency_limit(limit),
            refused("set_residency_limit")
        );
    }
    let queue = device.queue();
    let commands = vec![queue.create_encoder()];
    assert_eq!(
        queue
            .submit_with_residency_sets(commands, &[], &[], &[&set])
            .map(drop),
        refused("submit_with_residency_sets")
    );
    memory.release_residency_set(set);
    assert_eq!(memory.upload(&buffer, 0, &[1; 16]), Ok(()));
}

/// 集合の列が空なら、集合を提供しない背後実装でも `submit_many` と同じ結果になる。断られた投入は番号を使わない。
#[cfg(feature = "test-support")]
#[test]
fn an_empty_list_of_sets_submits_like_submit_many() {
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{DeviceOwnership, DeviceProvider, DeviceRequest, Profile};
    use fandhe_silicon_core::stub_device::StubDeviceProvider;

    let device = StubDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    })
    .expect("device");
    let queue = device.queue();
    let first = queue
        .submit_many(vec![queue.create_encoder()], &[], &[])
        .expect("submit_many");
    let set = ResidencySetHandle::__backend_new(1, 1, 1);
    let commands = vec![queue.create_encoder()];
    assert!(
        queue
            .submit_with_residency_sets(commands, &[], &[], &[&set])
            .is_err()
    );
    let second = queue
        .submit_with_residency_sets(vec![queue.create_encoder()], &[first], &[], &[])
        .expect("an empty list");
    assert_eq!(second.sequence, first.sequence + 1);
    assert_eq!(
        queue
            .submit_with_residency_sets(Vec::new(), &[], &[], &[])
            .map(drop),
        queue.submit_many(Vec::new(), &[], &[]).map(drop)
    );
}
