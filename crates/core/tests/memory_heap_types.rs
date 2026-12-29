//! 明示のヒープの型と、試験用の device のヒープの操作の返しを、公開のパスだけで確かめる公開テスト（TASK-1817 のポインタ）。

use fandhe_silicon_core::memory::{BufferUsage, HeapDescriptor, HeapHandle};

#[test]
fn the_heap_descriptor_keeps_what_was_given() {
    let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD;
    let desc = HeapDescriptor::new(4096, usage);
    assert_eq!(desc.byte_len(), 4096);
    assert_eq!(desc.usage(), usage);
}

#[test]
fn the_heap_handle_returns_what_the_backend_gave() {
    let heap = HeapHandle::__backend_new(5, 3, 9);
    assert_eq!(heap.__backend_generation(), 5);
    assert_eq!(heap.__backend_id(), 3);
    assert_eq!(heap.__backend_device_id(), 9);
}

#[cfg(feature = "test-support")]
#[test]
fn the_stub_device_refuses_every_heap_operation() {
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
    use fandhe_silicon_core::device::{DeviceOwnership, DeviceProvider, DeviceRequest, Profile};
    use fandhe_silicon_core::error::ContractError;
    use fandhe_silicon_core::memory::MEMORY_HEAP;
    use fandhe_silicon_core::stub_device::StubDeviceProvider;

    let backend = BackendKind::Metal;
    let device = StubDeviceProvider::request(DeviceRequest {
        backend,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    })
    .expect("device");
    let memory = device.memory();
    let usage = BufferUsage::STORAGE;
    let heap = HeapHandle::__backend_new(1, 1, 1);
    let before = memory.memory_report();
    let answers = [
        memory
            .create_heap(&HeapDescriptor::new(4096, usage))
            .map(drop),
        memory.place_buffer(&heap, 0, 64, usage).map(drop),
        memory.heap_max_available(&heap, 16).map(drop),
        memory.heap_purgeable_state(&heap).map(drop),
        memory.buffer_requirements(64, usage).map(drop),
        memory.dedicated_requirement(64, usage).map(drop),
    ];
    let ops = [
        "create_heap",
        "place_buffer",
        "heap_max_available",
        "heap_purgeable_state",
        "buffer_requirements",
        "dedicated_requirement",
    ];
    for (answer, op) in answers.into_iter().zip(ops) {
        assert_eq!(answer, Err(ContractError::Unsupported { op, backend }));
    }
    memory.release_heap(heap);
    assert_eq!(memory.memory_report(), before);
    assert_eq!(device.query_ex(MEMORY_HEAP), UNLISTED_FEATURE_QUERY);
}
