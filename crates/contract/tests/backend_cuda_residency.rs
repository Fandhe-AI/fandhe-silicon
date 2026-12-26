//! CUDA の device が常駐の操作に返す値と、常駐の鍵の問合せの試験（TASK-1826 のポインタ）。
//!
//! どの試験も device を作るので `#[ignore]` を付け、`--ignored` を付けたときだけ走る。
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_cuda::CudaDeviceProvider;
use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, FeatureId};
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::limit_value::{
    LimitValueQuery, XLIMIT_MAX_RESIDENCY_SETS_PER_COMMAND_BUFFER,
    XLIMIT_MAX_RESIDENCY_SETS_PER_QUEUE,
};
use fandhe_silicon_core::memory::{
    BufferHandle, BufferUsage, MemoryOps, RESIDENCY_CAPABILITY_KEYS, ResidencyPriority,
    ResidencySetHandle,
};

fn new_device() -> Box<dyn Device> {
    CudaDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Cuda,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("request")
}

/// `Result` を返す 6 つの操作を 1 回ずつ呼び、名前と結果を返す。
fn call_all(
    memory: &dyn MemoryOps,
    set: &ResidencySetHandle,
    buffer: &BufferHandle,
) -> [(&'static str, Result<(), ContractError>); 6] {
    let priority = ResidencyPriority::new(0.5).expect("a value in the range");
    [
        (
            "create_residency_set",
            memory.create_residency_set().map(drop),
        ),
        ("residency_set_add", memory.residency_set_add(set, buffer)),
        (
            "residency_set_remove",
            memory.residency_set_remove(set, buffer),
        ),
        ("residency_set_commit", memory.residency_set_commit(set)),
        (
            "set_residency_priority",
            memory.set_residency_priority(buffer, priority),
        ),
        (
            "set_residency_limit",
            memory.set_residency_limit(Some(1 << 20)),
        ),
    ]
}

/// どの操作も、呼んだ操作の名前つきの `Unsupported` を返す。断られた後も、バッファは使える。
#[test]
#[ignore = "requires a CUDA device"]
fn every_residency_operation_is_unsupported() {
    let device = new_device();
    let memory = device.memory();
    let buffer = memory
        .allocate(16, BufferUsage::STORAGE | BufferUsage::UPLOAD)
        .expect("allocate");
    let set = ResidencySetHandle::__backend_new(1, 1, 1);
    let backend = BackendKind::Cuda;
    for (op, got) in call_all(memory, &set, &buffer) {
        assert_eq!(got, Err(ContractError::Unsupported { op, backend }));
    }
    assert_eq!(
        memory.set_residency_limit(None),
        Err(ContractError::Unsupported {
            op: "set_residency_limit",
            backend
        })
    );
    let queue = device.queue();
    let commands = vec![queue.create_encoder()];
    assert_eq!(
        queue
            .submit_with_residency_sets(commands, &[], &[], &[&set])
            .map(drop),
        Err(ContractError::Unsupported {
            op: "submit_with_residency_sets",
            backend
        })
    );
    let first = queue
        .submit_many(vec![queue.create_encoder()], &[], &[])
        .expect("submit_many");
    let second = queue
        .submit_with_residency_sets(vec![queue.create_encoder()], &[first], &[], &[])
        .expect("an empty list of sets");
    assert_eq!(second.sequence, first.sequence + 1);
    memory.release_residency_set(set);
    assert_eq!(memory.upload(&buffer, 0, &[7; 16]), Ok(()));
    memory.free(buffer);
}

/// 4 つの機能の鍵は、2 つの問合せの口で「API が無い」の非対応になる。
#[test]
#[ignore = "requires a CUDA device"]
fn the_four_keys_are_unsupported_through_both_queries() {
    let device = new_device();
    for &key in RESIDENCY_CAPABILITY_KEYS {
        let q = device.query_ex(key);
        assert_eq!(q.level, CapabilityLevel::Unsupported, "{key:?}");
        assert_eq!(
            q.unsupported_reason,
            Some(UnsupportedReason::NoApi),
            "{key:?}"
        );
        assert_eq!(q.evidence, None, "{key:?}");
        assert_eq!(device.query(key), CapabilityLevel::Unsupported, "{key:?}");
    }
}

/// 集合の数の上限の 2 つの鍵は、3 つの問合せの口のどれでも「API が無い」の非対応で、取得の失敗ではない。
#[test]
#[ignore = "requires a CUDA device"]
fn the_set_counts_are_unsupported_through_every_query() {
    let device = new_device();
    let expected = LimitValueQuery::unsupported(UnsupportedReason::NoApi, None);
    for key in [
        XLIMIT_MAX_RESIDENCY_SETS_PER_QUEUE,
        XLIMIT_MAX_RESIDENCY_SETS_PER_COMMAND_BUFFER,
    ] {
        assert_eq!(device.query_value(key), expected, "{key:?}");
        assert_eq!(
            device.query_ex(FeatureId(key.0)),
            expected.query(),
            "{key:?}"
        );
        assert_eq!(
            device.query(FeatureId(key.0)),
            CapabilityLevel::Unsupported,
            "{key:?}"
        );
    }
}

/// 模擬のロストの後は、どの操作も `Unsupported` ではなく今の世代の `DeviceLost` を返す。解放は落ちない。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a CUDA device"]
fn every_residency_operation_is_lost_after_a_loss() {
    use fandhe_silicon_core::error::DeviceLostReason;
    use fandhe_silicon_core::fault::{HookFault, inject};

    let device = new_device();
    let memory = device.memory();
    let buffer = memory.allocate(16, BufferUsage::STORAGE).expect("allocate");
    inject(
        device.fault_hooks(),
        HookFault::DeviceLost(DeviceLostReason::Unknown),
    )
    .expect("loss");
    let generation = device.generation();
    let set = ResidencySetHandle::__backend_new(1, 1, 1);
    for (op, got) in call_all(memory, &set, &buffer) {
        assert_eq!(got, Err(ContractError::DeviceLost { generation }), "{op}");
    }
    let queue = device.queue();
    for sets in [&[][..], &[&set][..]] {
        let commands = vec![queue.create_encoder()];
        assert_eq!(
            queue
                .submit_with_residency_sets(commands, &[], &[], sets)
                .map(drop),
            Err(ContractError::DeviceLost { generation })
        );
    }
    memory.release_residency_set(set);
    memory.free(buffer);
}
