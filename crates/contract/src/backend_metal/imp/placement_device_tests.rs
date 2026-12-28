//! 置き場を指定した確保を Metal の device で照らす試験（TASK-1814 のポインタ）。どの試験も ignore 属性付き。

use super::*;
use fandhe_silicon_core::memory::MemoryPlacement;
use objc2_metal::{MTLCPUCacheMode, MTLResource};

const LIMIT: u64 = 1 << 20;

fn new_device() -> MetalDevice {
    let device = MTLCreateSystemDefaultDevice().expect("default device");
    let queue = device.newCommandQueue().expect("queue");
    MetalDevice::new(
        __backend_next_device_id().expect("id"),
        take_next(&NEXT_GENERATION).expect("generation"),
        String::new(),
        LimitsTable {
            max_buffer_bytes: LIMIT,
            max_dispatch_dims: [u32::MAX; 3],
            max_texture_size: MAX_TEXTURE_SIZE,
        },
        device,
        queue,
    )
}

/// ホストから読み書きする用途。
fn host() -> BufferUsage {
    BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
}

fn place(byte_len: u64, usage: BufferUsage, placement: MemoryPlacement) -> AllocationDescriptor {
    AllocationDescriptor::new(byte_len, usage, placement)
}

/// 使っていないバッファの内容。
fn read(device: &MetalDevice, buffer: &BufferHandle) -> Vec<u8> {
    device
        .read_range("read", buffer, 0, buffer.size())
        .expect("read")
}

/// 表にあるバッファの、Metal の storage と CPU のキャッシュの指定。
fn native_modes(device: &MetalDevice, buffer: &BufferHandle) -> (MTLStorageMode, MTLCPUCacheMode) {
    device
        .with_buffer(&device.lock_buffers(), buffer, |entry| {
            Ok((entry.buffer.storageMode(), entry.buffer.cpuCacheMode()))
        })
        .expect("live buffer")
}

/// CPU から見える確保は、指定したキャッシュの扱いになり、新しいバッファも再利用したバッファも全バイト 0 から始まる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn cpu_visible_buffers_start_zeroed_and_keep_their_cache_mode() {
    let device = new_device();
    assert_eq!(
        device.query_ex(fandhe_silicon_core::memory::MEMORY_PLACEMENT),
        fandhe_silicon_core::capability::CUSTOM_PORT_AVAILABLE
    );
    let mut placements = vec![MemoryPlacement::CpuVisible];
    if device.unified_memory() == Some(true) {
        placements.push(MemoryPlacement::Unified);
    }
    for placement in placements {
        for combined in [false, true] {
            let desc = place(65, host(), placement).with_write_combined(combined);
            let cache = if combined {
                MTLCPUCacheMode::WriteCombined
            } else {
                MTLCPUCacheMode::DefaultCache
            };
            let mut slots = Vec::new();
            for _ in 0..2 {
                let buffer = device.allocate_placed(&desc).expect("allocate_placed");
                assert_eq!((buffer.size(), buffer.usage()), (65, host()));
                assert_eq!(device.is_write_combined(&buffer), Ok(combined));
                assert_eq!(
                    native_modes(&device, &buffer),
                    (MTLStorageMode::Shared, cache)
                );
                assert_eq!(read(&device, &buffer), [0; 65]);
                device.upload(&buffer, 0, &[0xA5; 65]).expect("upload");
                assert_eq!(read(&device, &buffer), [0xA5; 65]);
                slots.push(device.test_slot_of(&buffer));
                device.free(buffer);
            }
            // 同じ指定の確保は、手放したバッファを使い回す。
            assert_eq!(slots[0], slots[1], "{desc:?}");
        }
    }
}

/// 置き場か write-combined の指定が違う確保は、同じ大きさの空きを使い回さない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_freed_buffer_is_not_reused_for_another_class() {
    let device = new_device();
    let plain = device.allocate(64, host()).expect("allocate");
    assert!(matches!(
        device.is_write_combined(&plain),
        Err(ContractError::InvalidArgument(_))
    ));
    device.free(plain);
    let cpu = place(64, host(), MemoryPlacement::CpuVisible);
    let cached = device.allocate_placed(&cpu).expect("allocate_placed");
    device.free(cached);
    let combined = device
        .allocate_placed(&cpu.with_write_combined(true))
        .expect("allocate_placed");
    assert_eq!(device.test_pool_reuse_count(), 0);
    assert_eq!(device.test_pool_len(), 2);
    device.free(combined);
}

/// 拒否は、Metal の確保を呼ばず、再利用の一覧も変えない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn refused_placements_allocate_nothing() {
    let mut device = new_device();
    let kept = device.allocate(64, host()).expect("allocate");
    device.free(kept);
    let calls = device.native_allocation_calls.load(Ordering::SeqCst);
    let storage = BufferUsage::STORAGE;
    for wrong in [
        place(0, storage, MemoryPlacement::CpuVisible),
        place(LIMIT + 1, storage, MemoryPlacement::CpuVisible),
        place(64, host(), MemoryPlacement::GpuOnly),
        place(64, storage, MemoryPlacement::GpuOnly).with_write_combined(true),
    ] {
        let refused = device.allocate_placed(&wrong).map(drop);
        assert!(
            matches!(refused, Err(ContractError::InvalidArgument(_))),
            "{wrong:?}: {refused:?}"
        );
    }
    let unsupported = Err(ContractError::Unsupported {
        op: "allocate_placed",
        backend: BACKEND,
    });
    let tile = place(64, storage, MemoryPlacement::TileOnly);
    assert_eq!(device.allocate_placed(&tile).map(drop), unsupported);
    let unified = place(64, storage, MemoryPlacement::Unified);
    device.has_unified_memory = false;
    assert_eq!(device.allocate_placed(&unified).map(drop), unsupported);
    device.capabilities = None;
    assert!(matches!(
        device.allocate_placed(&unified),
        Err(ContractError::BackendFailure { .. })
    ));
    assert_eq!(device.native_allocation_calls.load(Ordering::SeqCst), calls);
    assert_eq!(
        (device.test_pool_len(), device.test_pool_reuse_count()),
        (1, 0)
    );
}

/// 置き場つきの確保も使用量の上限に照らし、超える分は再利用の一覧を変えず、Metal の確保を呼ばない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn placed_allocations_obey_the_usage_limit() {
    let device = new_device();
    let kept = device.allocate(64, host()).expect("allocate");
    device.free(kept);
    let calls = device.native_allocation_calls.load(Ordering::SeqCst);
    assert_eq!(device.set_memory_limit(Some(64)), Ok(()));
    // 同じ大きさでも、種類が違う空きは使い回さないので、量が増える。
    let desc = place(64, host(), MemoryPlacement::CpuVisible);
    assert_eq!(
        device.allocate_placed(&desc).map(drop),
        Err(ContractError::AllocationFailed {
            requested_bytes: 64
        })
    );
    assert_eq!(device.native_allocation_calls.load(Ordering::SeqCst), calls);
    assert_eq!(
        (device.test_pool_len(), device.test_pool_reuse_count()),
        (1, 0)
    );
    assert_eq!(device.set_memory_limit(Some(128)), Ok(()));
    let buffer = device.allocate_placed(&desc).expect("within the limit");
    device.free(buffer);
}

/// 予算の指定がある確保は、実際の予算の中なら通る。偽の予算を超える分は、Metal の確保を呼ばず、
/// 再利用の一覧と数えた量を変えない。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_budgeted_allocation_is_refused_without_changing_anything() {
    use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};
    let device = new_device();
    let kept = device.allocate(64, host()).expect("allocate");
    device.free(kept);
    let desc = place(64, host(), MemoryPlacement::CpuVisible).with_within_budget(true);
    let calls = device.native_allocation_calls.load(Ordering::SeqCst);
    let held = device.memory_report().held();
    let fake = FaultInjecting::new(&device, FaultScript::SimulatedBudget { budget_bytes: 0 });
    let refused = fake.allocate_placed_with(
        &desc,
        |device| device.memory_report(),
        |device, desc| device.allocate_placed(desc),
    );
    assert_eq!(
        refused.map(drop),
        Err(ContractError::AllocationFailed {
            requested_bytes: 64
        })
    );
    assert_eq!(device.native_allocation_calls.load(Ordering::SeqCst), calls);
    assert_eq!(device.memory_report().held(), held);
    assert_eq!(
        (device.test_pool_len(), device.test_pool_reuse_count()),
        (1, 0)
    );
    let buffer = device.allocate_placed(&desc).expect("within the budget");
    device.free(buffer);
}

/// 中身を移す・助言する・捨てる操作は扱わない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn managed_memory_operations_are_unsupported() {
    let device = new_device();
    let buffer = device
        .allocate_placed(&place(64, host(), MemoryPlacement::CpuVisible))
        .expect("allocate_placed");
    crate::placement_support::assert_managed_memory_ops(&device, &buffer, |op| {
        ContractError::Unsupported {
            op,
            backend: BACKEND,
        }
    });
    device.free(buffer);
}

/// 失った後は、どの操作も `DeviceLost`。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_lost_device_refuses_every_placement_operation() {
    let device = new_device();
    let desc = place(64, host(), MemoryPlacement::CpuVisible);
    let buffer = device.allocate_placed(&desc).expect("allocate_placed");
    device
        .simulate_device_lost(DeviceLostReason::Unknown)
        .expect("simulate");
    let lost = || ContractError::DeviceLost {
        generation: device.current_generation(),
    };
    assert_eq!(device.allocate_placed(&desc).map(drop), Err(lost()));
    assert_eq!(device.is_write_combined(&buffer), Err(lost()));
    crate::placement_support::assert_managed_memory_ops(&device, &buffer, |_| lost());
    device.free(buffer);
}
