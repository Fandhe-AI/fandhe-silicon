//! `Device` の計数器と割り当ての報告の読み出しの公開テスト（TASK-204 のポインタ）。
//!
//! 公開のパスだけを使い、試験用の device（`StubDevice`）と、それを包む 2 つの型で値を照らす。

use fandhe_silicon_core::allocator_report::{
    AllocatorReport, InternalCounters, ResourceKind, check_allocator_report,
};
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, HeldMemory, MemoryValue};
use fandhe_silicon_core::scoped_device::__backend_scoped;
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_core::validation_layer::ValidationLayer;

const KIND: ResourceKind = ResourceKind::Buffer;

fn stub() -> Box<dyn Device> {
    Box::new(StubDevice::new(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }))
}

/// 試験用の device と、それを包む 2 つの型。
fn devices() -> Vec<(&'static str, Box<dyn Device>)> {
    vec![
        ("plain", stub()),
        ("scoped", __backend_scoped(stub())),
        ("validation", Box::new(ValidationLayer::new(stub()))),
    ]
}

/// （作成、解放、下位の確保、下位の解放、保持中の大きさ）。
fn totals(device: &dyn Device) -> (u64, u64, u64, u64, u64) {
    let counters = device.internal_counters();
    let (core, backend) = (counters.core(KIND), counters.backend(KIND));
    (
        core.created(),
        core.released(),
        backend.lower_allocations(),
        backend.lower_releases(),
        backend.held_bytes(),
    )
}

/// 報告の割り当ての大きさ、ブロックの（大きさ、使用中）。小さい順。
fn listed(report: &AllocatorReport) -> (Vec<u64>, Vec<(u64, u64)>) {
    let mut allocations: Vec<_> = report.allocations().iter().map(|a| a.size()).collect();
    let mut blocks: Vec<_> = report
        .blocks()
        .iter()
        .map(|b| (b.size(), b.used()))
        .collect();
    allocations.sort_unstable();
    blocks.sort_unstable();
    (allocations, blocks)
}

/// 計数器・報告・遅延解放の件数が互いに合う。
fn assert_consistent(device: &dyn Device) {
    let (counters, report) = (device.internal_counters(), device.allocator_report());
    assert_eq!(check_allocator_report(&report), Ok(()));
    let (core, backend) = (counters.core(KIND), counters.backend(KIND));
    assert_eq!(core.live(), report.allocations().len() as u64);
    assert_eq!(
        backend.lower_allocations() - backend.lower_releases(),
        report.blocks().len() as u64
    );
    let sizes: u64 = report.blocks().iter().map(|b| b.size()).sum();
    assert_eq!(backend.held_bytes(), sizes);
    assert_eq!(
        core.pending_release(),
        device.memory().pending_release_count()
    );
    assert_eq!(counters.naming_failures(), 0);
}

fn allocate(device: &dyn Device, byte_len: u64) -> BufferHandle {
    device
        .memory()
        .allocate(byte_len, BufferUsage::UPLOAD)
        .expect("allocate")
}

#[test]
fn a_new_device_reads_zero_and_an_empty_report() {
    for (name, device) in devices() {
        assert_eq!(
            device.internal_counters(),
            InternalCounters::new(),
            "{name}"
        );
        assert_eq!(
            device.allocator_report(),
            AllocatorReport::default(),
            "{name}"
        );
    }
}

#[test]
fn allocations_and_both_releases_are_read_back() {
    for (name, device) in devices() {
        let device = &*device;
        let first = allocate(device, 64);
        let second = allocate(device, 4096);
        assert_eq!(totals(device), (2, 0, 2, 0, 4160), "{name}");
        assert_eq!(
            listed(&device.allocator_report()),
            (vec![64, 4096], vec![(64, 64), (4096, 4096)]),
            "{name}"
        );
        assert_consistent(device);
        device.memory().free(first);
        assert_eq!(totals(device), (2, 1, 2, 1, 4096), "{name}");
        assert_eq!(
            listed(&device.allocator_report()),
            (vec![4096], vec![(4096, 4096)]),
            "{name}"
        );
        assert_consistent(device);
        device.memory().destroy(second);
        assert_eq!(totals(device), (2, 2, 2, 2, 0), "{name}");
        assert_eq!(
            device.allocator_report(),
            AllocatorReport::default(),
            "{name}"
        );
        assert_consistent(device);
    }
}

/// 失敗した確保・別の device のハンドルの解放・読み出しの繰り返しは、値を変えない。
#[test]
fn rejected_calls_and_reads_change_nothing() {
    let other = stub();
    for (name, device) in devices() {
        let device = &*device;
        let _kept = allocate(device, 16);
        let before = (device.internal_counters(), device.allocator_report());
        let too_large = device.limits().max_buffer_bytes.saturating_add(1);
        assert!(
            device
                .memory()
                .allocate(too_large, BufferUsage::UPLOAD)
                .is_err()
        );
        device.memory().free(allocate(&*other, 16));
        device.memory().destroy(allocate(&*other, 16));
        for _ in 0..2 {
            assert_eq!(
                (device.internal_counters(), device.allocator_report()),
                before,
                "{name}"
            );
        }
    }
}

/// 数えた量は確保・解放に付いて変わり、最大は戻すまで下がらない。包む型は中の値を返す。
#[test]
fn the_memory_report_follows_allocations_and_the_peak_resets() {
    for (name, device) in devices() {
        let device = &*device;
        let memory = device.memory();
        let report = memory.memory_report();
        assert_eq!(report.held(), HeldMemory::default(), "{name}");
        assert_eq!(report.max_buffer_bytes(), device.limits().max_buffer_bytes);
        assert_eq!(report.total_budget(), MemoryValue::QueryFailed, "{name}");
        let first = allocate(device, 64);
        let second = allocate(device, 16);
        memory.free(first);
        let held = || memory.memory_report().held();
        assert_eq!(held(), HeldMemory::new(16, 0, 80, None), "{name}");
        memory.reset_peak_memory();
        assert_eq!(held(), HeldMemory::new(16, 0, 16, None), "{name}");
        assert_eq!(memory.release_cached_memory(), Ok(0), "{name}");
        assert!(matches!(
            memory.take_memory_events(),
            Err(ContractError::Unsupported { .. })
        ));
        memory.destroy(second);
        assert_eq!(held(), HeldMemory::new(0, 0, 16, None), "{name}");
    }
}

/// 上限を超える確保は何も変えずに断られ、ちょうどの確保は通る。いまの量より小さい上限も受ける。
#[test]
fn the_memory_limit_refuses_only_what_exceeds_it() {
    for (name, device) in devices() {
        let device = &*device;
        let memory = device.memory();
        let kept = allocate(device, 60);
        assert_eq!(memory.set_memory_limit(Some(64)), Ok(()), "{name}");
        let before = (device.internal_counters(), memory.memory_report());
        assert_eq!(before.1.held().limit(), Some(64), "{name}");
        let refused = |len| {
            let error = memory.allocate(len, BufferUsage::UPLOAD).unwrap_err();
            let requested_bytes = len;
            assert_eq!(error, ContractError::AllocationFailed { requested_bytes });
        };
        refused(5);
        assert_eq!(
            (device.internal_counters(), memory.memory_report()),
            before,
            "{name}"
        );
        let exact = allocate(device, 4);
        assert_eq!(memory.set_memory_limit(Some(1)), Ok(()), "{name}");
        assert_eq!(memory.memory_report().held().in_use_bytes(), 64, "{name}");
        refused(1);
        assert_eq!(memory.set_memory_limit(None), Ok(()), "{name}");
        memory.free(allocate(device, 128));
        memory.free(kept);
        memory.free(exact);
    }
}
