//! 試験用の device と検証の層の、置き場つきの確保と、それに続く操作の値を確かめる統合テスト（TASK-1814 のポインタ）。
#![cfg(feature = "test-support")]

use fandhe_silicon_core::capability::{BackendKind, CUSTOM_PORT_AVAILABLE};
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{
    AllocationDescriptor, BufferUsage, MEMORY_PLACEMENT, MemoryAdvice, MemoryLocation,
    MemoryPlacement,
};
use fandhe_silicon_core::stub_device::StubDeviceProvider;

const BACKEND: BackendKind = BackendKind::Metal;

fn device() -> Box<dyn Device> {
    StubDeviceProvider::request(DeviceRequest {
        backend: BACKEND,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    })
    .expect("device")
}

fn unsupported<T>(op: &'static str) -> Result<T, ContractError> {
    Err(ContractError::Unsupported {
        op,
        backend: BACKEND,
    })
}

#[test]
fn a_cpu_visible_buffer_is_zeroed_and_answers_write_combined() {
    let device = device();
    let memory = device.memory();
    let usage = BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    for combined in [false, true] {
        let desc = AllocationDescriptor::new(8, usage, MemoryPlacement::CpuVisible)
            .with_write_combined(combined);
        let buffer = memory.allocate_placed(&desc).expect("allocate_placed");
        assert_eq!((buffer.size(), buffer.usage()), (8, usage));
        assert_eq!(memory.is_write_combined(&buffer), Ok(combined));
        let (tx, rx) = std::sync::mpsc::channel();
        memory.download_async(
            &buffer,
            0,
            8,
            Box::new(move |r| tx.send(r).expect("receiver")),
        );
        assert_eq!(rx.try_recv(), Ok(Ok(vec![0; 8])));
        memory.free(buffer);
    }
    let plain = memory.allocate(8, usage).expect("allocate");
    assert!(matches!(
        memory.is_write_combined(&plain),
        Err(ContractError::InvalidArgument(_))
    ));
}

#[test]
fn refusals_tell_a_wrong_argument_from_an_unsupported_placement() {
    let device = device();
    let memory = device.memory();
    let place = |len, usage, placement| AllocationDescriptor::new(len, usage, placement);
    let storage = BufferUsage::STORAGE;
    for wrong in [
        place(u64::MAX, storage, MemoryPlacement::Unified),
        place(8, BufferUsage::UPLOAD, MemoryPlacement::GpuOnly),
        place(8, storage, MemoryPlacement::TileOnly).with_write_combined(true),
    ] {
        let refused = memory.allocate_placed(&wrong).map(drop);
        assert!(
            matches!(refused, Err(ContractError::InvalidArgument(_))),
            "{wrong:?}: {refused:?}"
        );
    }
    for placement in [
        MemoryPlacement::GpuOnly,
        MemoryPlacement::TileOnly,
        MemoryPlacement::Unified,
    ] {
        let refused = memory.allocate_placed(&place(8, storage, placement));
        assert_eq!(refused.map(drop), unsupported("allocate_placed"));
    }
}

/// `CpuVisible` の確保を実行するので、能力の鍵は使える値を返す。
#[test]
fn the_placement_key_is_available_on_the_stub_device() {
    let device = device();
    assert_eq!(device.query_ex(MEMORY_PLACEMENT), CUSTOM_PORT_AVAILABLE);
    assert_eq!(device.query(MEMORY_PLACEMENT), CUSTOM_PORT_AVAILABLE.level);
}

#[test]
fn the_other_operations_are_unsupported() {
    let device = device();
    let memory = device.memory();
    let buffer = memory.allocate(8, BufferUsage::STORAGE).expect("allocate");
    assert_eq!(
        memory.prefetch_buffer(&buffer, 0, 8, MemoryLocation::Device),
        unsupported("prefetch_buffer")
    );
    assert_eq!(
        memory.advise_buffer(&buffer, 0, 8, MemoryAdvice::AccessedByDevice),
        unsupported("advise_buffer")
    );
    assert_eq!(
        memory.discard_buffer(&buffer, 0, 8),
        unsupported("discard_buffer")
    );
    assert_eq!(
        memory.discard_and_prefetch_buffer(&buffer, 0, 8, MemoryLocation::Host),
        unsupported("discard_and_prefetch_buffer")
    );
}

/// 検証の層は、置き場つきで確保したバッファの用途も覚え、用途に無い書き込みを中へ渡さずに拒む。
#[cfg(feature = "api-validation")]
#[test]
fn the_validation_layer_remembers_the_usage_of_a_placed_buffer() {
    use fandhe_silicon_core::validation_layer::ValidationLayer;
    let layer = ValidationLayer::new(device());
    let desc = AllocationDescriptor::new(8, BufferUsage::DOWNLOAD, MemoryPlacement::CpuVisible);
    let buffer = layer
        .memory()
        .allocate_placed(&desc)
        .expect("allocate_placed");
    assert!(matches!(
        layer.memory().upload(&buffer, 0, &[1]),
        Err(ContractError::ValidationFailed { .. })
    ));
}

/// heap を持たない試験用の device は、予算の指定がある確保を通さず、何も変えない。上限の拒否はその前に返す。
#[test]
fn a_budgeted_allocation_is_not_made_without_a_heap() {
    let device = device();
    let memory = device.memory();
    let plain = AllocationDescriptor::new(8, BufferUsage::STORAGE, MemoryPlacement::CpuVisible);
    let budgeted = plain.with_within_budget(true);
    let before = memory.memory_report();
    let refused = memory.allocate_placed(&budgeted).map(drop);
    assert!(
        matches!(
            refused,
            Err(ContractError::BackendFailure {
                op: "allocate_placed",
                ..
            })
        ),
        "{refused:?}"
    );
    assert_eq!(memory.memory_report(), before);
    assert_eq!(memory.set_memory_limit(Some(4)), Ok(()));
    assert_eq!(
        memory.allocate_placed(&budgeted).map(drop),
        Err(ContractError::AllocationFailed { requested_bytes: 8 })
    );
    assert_eq!(memory.set_memory_limit(None), Ok(()));
    let buffer = memory.allocate_placed(&plain).expect("without the flag");
    memory.free(buffer);
}
