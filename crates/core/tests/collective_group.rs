//! group と rank の型の公開テスト（TASK-1801）。
//!
//! `StubDevice` を包んで背後実装の種類・世代・診断だけを差し替える。

use std::sync::atomic::{AtomicU64, Ordering};

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::collective::CollectiveGroup;
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::error_scope::ErrorRouter;
use fandhe_silicon_core::execution::CommandQueue;
use fandhe_silicon_core::memory::MemoryOps;
use fandhe_silicon_core::stub_device::StubDevice;

const ADAPTER_NAME: &str = "zz-unique-adapter-name";
const ADVANCING_START: u64 = 100;

enum Generation {
    Fixed(u64),
    /// 読むたびに 1 進む。
    Advancing(AtomicU64),
}

struct Wrapped {
    inner: StubDevice,
    backend: BackendKind,
    generation: Generation,
}

impl Capabilities for Wrapped {
    fn query(&self, f: FeatureId) -> CapabilityLevel {
        self.inner.query(f)
    }

    fn limits(&self) -> &LimitsTable {
        self.inner.limits()
    }
}

impl Device for Wrapped {
    fn backend(&self) -> BackendKind {
        self.backend
    }

    fn ownership(&self) -> &DeviceOwnership {
        self.inner.ownership()
    }

    fn generation(&self) -> u64 {
        match &self.generation {
            Generation::Fixed(value) => *value,
            Generation::Advancing(next) => next.fetch_add(1, Ordering::Relaxed),
        }
    }

    fn memory(&self) -> &dyn MemoryOps {
        self.inner.memory()
    }

    fn queue(&self) -> &dyn CommandQueue {
        self.inner.queue()
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        DeviceDiagnostics {
            adapter_name: ADAPTER_NAME.to_string(),
            backend_name: "stub",
        }
    }

    fn errors(&self) -> &ErrorRouter {
        self.inner.errors()
    }

    fn internal_counters(&self) -> fandhe_silicon_core::allocator_report::InternalCounters {
        self.inner.internal_counters()
    }

    fn allocator_report(&self) -> fandhe_silicon_core::allocator_report::AllocatorReport {
        self.inner.allocator_report()
    }
}

fn wrap(backend: BackendKind, generation: Generation) -> Wrapped {
    let inner = StubDevice::new(DeviceRequest {
        backend,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    });
    Wrapped {
        inner,
        backend,
        generation,
    }
}

fn device(backend: BackendKind, generation: u64) -> Wrapped {
    wrap(backend, Generation::Fixed(generation))
}

fn advancing() -> Wrapped {
    wrap(
        BackendKind::Metal,
        Generation::Advancing(AtomicU64::new(ADVANCING_START)),
    )
}

fn ranks(group: &CollectiveGroup<'_>) -> Vec<(u32, u32, u64)> {
    (0..group.size())
        .map(|rank| {
            let p = group.participant(rank).expect("participant");
            (p.rank(), p.group_size(), p.__backend_device().generation())
        })
        .collect()
}

fn invalid_argument(error: Option<ContractError>) -> String {
    match error {
        Some(ContractError::InvalidArgument(message)) => message,
        other => panic!("unexpected: {other:?}"),
    }
}

// MEM-157
#[test]
fn ranks_follow_the_given_order() {
    let a = device(BackendKind::Metal, 1);
    let b = device(BackendKind::Metal, 2);
    let c = device(BackendKind::Metal, 3);

    let one = CollectiveGroup::new("one", &[&a]).expect("group");
    assert_eq!(one.name(), "one");
    assert_eq!(one.size(), 1);
    assert_eq!(ranks(&one), [(0, 1, 1)]);

    let two = CollectiveGroup::new("two", &[&a, &b]).expect("group");
    assert_eq!(ranks(&two), [(0, 2, 1), (1, 2, 2)]);

    let three = CollectiveGroup::new("three", &[&a, &b, &c]).expect("group");
    assert_eq!(ranks(&three), [(0, 3, 1), (1, 3, 2), (2, 3, 3)]);

    let reversed = CollectiveGroup::new("reversed", &[&c, &b, &a]).expect("group");
    assert_eq!(ranks(&reversed), [(0, 3, 3), (1, 3, 2), (2, 3, 1)]);
}

// MEM-157
#[test]
fn empty_name_and_empty_list_are_rejected() {
    let a = device(BackendKind::Metal, 1);
    assert!(matches!(
        CollectiveGroup::new("", &[&a]),
        Err(ContractError::InvalidArgument(_))
    ));
    let message = invalid_argument(CollectiveGroup::new("workers", &[]).err());
    assert!(message.contains("\"workers\""), "{message}");
}

// MEM-157
#[test]
fn the_same_device_twice_is_rejected() {
    let a = device(BackendKind::Metal, 1);
    let b = device(BackendKind::Metal, 2);

    assert!(matches!(
        CollectiveGroup::new("g", &[&a, &a]),
        Err(ContractError::InvalidArgument(_))
    ));
    let message = invalid_argument(CollectiveGroup::new("workers", &[&a, &b, &a]).err());
    assert!(message.contains("\"workers\""), "{message}");
    assert!(message.contains("positions 0 and 2"), "{message}");
    assert!(CollectiveGroup::new("g", &[&a, &b]).is_ok());
}

// MEM-157
#[test]
fn vulkan_and_dx12_devices_are_unsupported() {
    let metal = device(BackendKind::Metal, 1);
    let vulkan = device(BackendKind::Vulkan, 2);
    let dx12 = device(BackendKind::Dx12Compute, 3);
    let unsupported = |backend| {
        Some(ContractError::Unsupported {
            op: "collective_group",
            backend,
        })
    };

    for (devices, backend) in [
        (vec![&vulkan, &metal], BackendKind::Vulkan),
        (vec![&metal, &vulkan], BackendKind::Vulkan),
        (vec![&dx12, &metal], BackendKind::Dx12Compute),
        (vec![&metal, &dx12], BackendKind::Dx12Compute),
        (vec![&metal, &vulkan, &dx12], BackendKind::Vulkan),
        (vec![&metal, &dx12, &vulkan], BackendKind::Dx12Compute),
    ] {
        let devices: Vec<&dyn Device> = devices.into_iter().map(|d| d as &dyn Device).collect();
        assert_eq!(
            CollectiveGroup::new("g", &devices).err(),
            unsupported(backend)
        );
    }
}

// MEM-157
#[test]
fn gl_devices_are_unsupported() {
    let metal = device(BackendKind::Metal, 1);
    let vulkan = device(BackendKind::Vulkan, 2);
    let dx12 = device(BackendKind::Dx12Compute, 3);
    let gl = device(BackendKind::Gl, 4);

    for (devices, backend) in [
        (vec![&gl], BackendKind::Gl),
        (vec![&gl, &metal], BackendKind::Gl),
        (vec![&metal, &gl], BackendKind::Gl),
        (vec![&metal, &gl, &vulkan], BackendKind::Gl),
        (vec![&gl, &dx12], BackendKind::Gl),
        (vec![&gl, &gl], BackendKind::Gl),
        (vec![&metal, &vulkan, &gl], BackendKind::Vulkan),
        (vec![&dx12, &gl], BackendKind::Dx12Compute),
    ] {
        let devices: Vec<&dyn Device> = devices.into_iter().map(|d| d as &dyn Device).collect();
        assert_eq!(
            CollectiveGroup::new("g", &devices).err(),
            Some(ContractError::Unsupported {
                op: "collective_group",
                backend,
            })
        );
    }
}

// MEM-157
#[test]
fn equal_generations_on_different_backends_are_distinct_devices() {
    let metal = device(BackendKind::Metal, 7);
    let cuda = device(BackendKind::Cuda, 7);
    let group = CollectiveGroup::new("mixed", &[&metal, &cuda]).expect("group");
    assert_eq!(group.size(), 2);
}

// MEM-157
#[test]
fn a_generation_that_changes_is_device_lost() {
    let lost = Some(ContractError::DeviceLost {
        generation: ADVANCING_START + 1,
    });

    let alone = advancing();
    assert_eq!(CollectiveGroup::new("g", &[&alone]).err(), lost);

    let stable = device(BackendKind::Metal, 1);
    let behind = advancing();
    assert_eq!(CollectiveGroup::new("g", &[&stable, &behind]).err(), lost);
}

// MEM-157
#[test]
fn a_rank_not_less_than_the_size_is_rejected() {
    let a = device(BackendKind::Metal, 1);
    let group = CollectiveGroup::new("workers", &[&a]).expect("group");

    for rank in [group.size(), u32::MAX] {
        let message = invalid_argument(group.participant(rank).err());
        assert!(message.contains("\"workers\""), "{message}");
    }
}

// MEM-157
#[test]
fn ranks_and_names_may_be_repeated() {
    let a = device(BackendKind::Metal, 1);
    let first = CollectiveGroup::new("same", &[&a]).expect("group");
    let second = CollectiveGroup::new("same", &[&a]).expect("group");

    assert!(first.participant(0).is_ok());
    assert!(first.participant(0).is_ok());
    assert_eq!(first.name(), second.name());
}

// MEM-157
#[test]
fn debug_shows_only_the_name_and_the_size() {
    let a = device(BackendKind::Metal, 1);
    let group = CollectiveGroup::new("workers", &[&a]).expect("group");
    let text = format!("{group:?}");

    assert!(text.contains("\"workers\""), "{text}");
    assert!(text.contains("size: 1"), "{text}");
    assert!(!text.contains(ADAPTER_NAME), "{text}");
}

// MEM-157
#[test]
fn errors_follow_the_check_order() {
    let vulkan = device(BackendKind::Vulkan, 1);
    assert!(matches!(
        CollectiveGroup::new("g", &[&vulkan, &vulkan]),
        Err(ContractError::Unsupported { .. })
    ));

    let moving_vulkan = wrap(
        BackendKind::Vulkan,
        Generation::Advancing(AtomicU64::new(ADVANCING_START)),
    );
    assert!(matches!(
        CollectiveGroup::new("g", &[&moving_vulkan]),
        Err(ContractError::Unsupported { .. })
    ));

    let a = device(BackendKind::Metal, 2);
    let moving = advancing();
    assert!(matches!(
        CollectiveGroup::new("g", &[&a, &a, &moving]),
        Err(ContractError::DeviceLost { .. })
    ));
}

// MEM-157
#[test]
fn separately_created_stub_devices_are_distinct() {
    let request = || DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    };
    let a = StubDevice::new(request());
    let b = StubDevice::new(request());
    assert!(CollectiveGroup::new("g", &[&a, &b]).is_ok());
}
