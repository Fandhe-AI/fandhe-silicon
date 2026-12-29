//! メモリの予算の閾値を Metal の device で照らす試験（TASK-1397 のポインタ）。どの試験も ignore 属性付き。
//!
//! 閾値を超える状態は、照らしに使う予算を `budget_override` で小さくするか、割合を 0 にして作る。
//! メモリを実際に使い切る確保はしない。

use super::*;
use fandhe_silicon_core::memory::MemoryPlacement;
use fandhe_silicon_core::query_set::QueryType;

/// 試験の device の確保の上限。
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

/// どの大きさの作成も閾値に届く device。
fn over_budget_device() -> MetalDevice {
    let mut device = new_device();
    device.thresholds.for_resource_creation = Some(100);
    device.budget_override = Some(1);
    device
}

fn rw() -> BufferUsage {
    BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
}

fn refused(requested_bytes: u64) -> ContractError {
    ContractError::AllocationFailed { requested_bytes }
}

fn compute_request(ownership: DeviceOwnership) -> DeviceRequest {
    DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership,
    }
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn each_buffer_operation_is_refused_before_the_allocation() {
    let device = over_budget_device();
    let placed = AllocationDescriptor::new(16, rw(), MemoryPlacement::CpuVisible);
    assert_eq!(device.allocate(64, rw()).err(), Some(refused(64)));
    assert_eq!(device.allocate_placed(&placed).err(), Some(refused(16)));
    assert_eq!(device.allocate_transient(32, rw()).err(), Some(refused(32)));
    assert_eq!(device.native_allocation_calls.load(Ordering::SeqCst), 0);
    assert_eq!(device.memory_report().held().in_use_bytes(), 0);
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_current_usage_is_added_to_the_requested_size() {
    let mut device = new_device();
    let _held = device.allocate(LIMIT, rw()).expect("allocate");
    device.thresholds.for_resource_creation = Some(100);
    // 要求の 64 バイトだけでは届かない予算。持っているバッファの分で届く。
    device.budget_override = Some(LIMIT);
    assert_eq!(device.allocate(64, rw()).err(), Some(refused(64)));
    device.budget_override = Some(1 << 50);
    assert!(device.allocate(64, rw()).is_ok());
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn no_threshold_refuses_nothing() {
    let mut device = new_device();
    device.budget_override = Some(1);
    for _ in 0..2 {
        let buffer = device.allocate(64, rw()).expect("allocate");
        device.free(buffer);
    }
    assert!(device.allocate_transient(32, rw()).is_ok());
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_reused_buffer_is_counted_like_a_new_one() {
    let mut device = new_device();
    let buffer = device.allocate(64, rw()).expect("allocate");
    device.free(buffer);
    device.thresholds.for_resource_creation = Some(100);
    device.budget_override = Some(1);
    assert_eq!(device.allocate(64, rw()).err(), Some(refused(64)));
}

#[cfg(feature = "graphics")]
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn textures_and_targets_are_refused() {
    let device = over_budget_device();
    let extent = fandhe_silicon_core::texture::TextureExtent {
        width: 4,
        height: 4,
        depth_or_array_layers: 1,
    };
    let desc = TextureDescriptor::new(
        fandhe_silicon_core::texture::TextureDimension::D2,
        extent,
        TextureFormat::Rgba8Unorm,
        fandhe_silicon_core::texture::TextureUsage::TEXTURE_BINDING,
    );
    assert_eq!(device.create_texture(&desc).err(), Some(refused(64)));
    assert_eq!(
        device
            .create_offscreen_target(4, 4, PixelFormat::Rgba8Unorm)
            .err(),
        Some(refused(64))
    );
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn query_sets_are_refused() {
    let device = over_budget_device();
    assert!(device.query_support.usable(), "timestamps are not usable");
    let desc = QuerySetDescriptor::new(QueryType::Timestamp, 2);
    assert_eq!(
        device.create_query_set(&desc).err(),
        Some(refused(2 * super::super::QUERY_SIZE))
    );
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_requested_threshold_reaches_the_device() {
    let mut thresholds = MemoryBudgetThresholds::default();
    thresholds.for_resource_creation = Some(0);
    let req = compute_request(DeviceOwnership::ProductIndependent);
    let device = request_with_thresholds(req, thresholds).expect("request");
    assert_eq!(device.memory().allocate(64, rw()).err(), Some(refused(64)));
    thresholds.for_resource_creation = Some(255);
    let req = compute_request(DeviceOwnership::ProductIndependent);
    let device = request_with_thresholds(req, thresholds).expect("request");
    assert!(device.memory().allocate(64, rw()).is_ok());
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_thresholded_shared_request_does_not_take_the_shared_device() {
    let plain = request_with_thresholds(
        compute_request(DeviceOwnership::Shared),
        MemoryBudgetThresholds::default(),
    )
    .expect("request");
    let mut thresholds = MemoryBudgetThresholds::default();
    thresholds.for_resource_creation = Some(0);
    let strict = request_with_thresholds(compute_request(DeviceOwnership::Shared), thresholds)
        .expect("request");
    assert_eq!(strict.memory().allocate(64, rw()).err(), Some(refused(64)));
    assert!(plain.memory().allocate(64, rw()).is_ok());
}
