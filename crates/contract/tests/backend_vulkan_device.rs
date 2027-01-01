//! Vulkan の device を実際に作り、診断・能力・メモリ操作・投入の口を呼ぶ試験（TASK-159 のポインタ）。
//!
//! Vulkan の device が要る。どの試験も `#[ignore]` を付けていて、`--ignored` を付けたときだけ走る。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel};
use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::PipelineHandle;
use fandhe_silicon_core::feature_key::{FEATURE_MAPPABLE_PRIMARY_BUFFERS, FEATURE_SHADER_F16};
use fandhe_silicon_core::memory::BufferUsage;

fn request_with(profile: Profile) -> DeviceRequest {
    DeviceRequest {
        backend: BackendKind::Vulkan,
        profile,
        ownership: DeviceOwnership::ProductIndependent,
    }
}

fn new_device(profile: Profile) -> Box<dyn Device> {
    match VulkanDeviceProvider::request(request_with(profile)) {
        Ok(device) => device,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

// DEV-67
#[test]
#[ignore = "requires a Vulkan device"]
fn compute_only_request_returns_a_vulkan_device() {
    let device = new_device(Profile::ComputeOnly);
    assert_eq!(device.backend(), BackendKind::Vulkan);
    assert!(matches!(
        device.ownership(),
        DeviceOwnership::ProductIndependent
    ));
    let diagnostics = device.diagnostics();
    assert_eq!(diagnostics.backend_name, "vulkan");
    // adapter_name の値は環境ごとに違うので、書式の部品だけを確かめる。
    let name = diagnostics.adapter_name;
    println!("adapter_name={name}");
    let head = name.find(" (vulkan api=").expect("api part");
    assert!(head > 0);
    assert!(name.contains(" driver_version=0x"));
}

#[test]
#[ignore = "requires a Vulkan device"]
fn two_requests_take_increasing_generations() {
    let first = new_device(Profile::ComputeOnly);
    let second = new_device(Profile::ComputeOnly);
    assert!(second.generation() > first.generation());
}

#[test]
#[ignore = "requires a Vulkan device"]
fn query_ex_has_no_rows() {
    let device = new_device(Profile::ComputeOnly);
    assert_eq!(device.query_ex(FEATURE_SHADER_F16), UNLISTED_FEATURE_QUERY);
    assert_eq!(
        device.query(FEATURE_SHADER_F16),
        CapabilityLevel::Unsupported
    );
}

/// `request` が捕捉した値が `query`・`query_ex` に届く経路の確かめ。
/// バッファの対応付けの行は捕捉が成り立てば機種によらず `S1`（根拠なし）になる。
/// 版の問合せが成功して捕捉がある device が前提で、捕捉が無ければ表の 3 行が `S0` になりこの試験は落ちる。
#[test]
#[ignore = "requires a Vulkan device"]
fn captured_capability_reaches_query_and_query_ex() {
    let device = new_device(Profile::ComputeOnly);
    let q = device.query_ex(FEATURE_MAPPABLE_PRIMARY_BUFFERS);
    assert_eq!(q.level, CapabilityLevel::S1);
    assert_eq!(q.unsupported_reason, None);
    assert_eq!(q.evidence, None);
    assert_eq!(
        device.query(FEATURE_MAPPABLE_PRIMARY_BUFFERS),
        CapabilityLevel::S1
    );
}

/// `allocate` は上限 `max_buffer_bytes` に従い（上限が 4 以上なら確保でき、0 の device は `InvalidArgument`）、
/// 記録の操作 `dispatch_ex` は `Unsupported` のまま（TASK-327 のポインタ）。
#[test]
#[ignore = "requires a Vulkan device"]
fn allocate_follows_the_limit_and_queue_operations_are_unsupported() {
    let device = new_device(Profile::ComputeOnly);
    let allocated = device.memory().allocate(4, BufferUsage::STORAGE);
    let mut device_id = 0;
    if device.limits().max_buffer_bytes >= 4 {
        let handle = allocated.expect("allocate within the limit");
        assert_eq!(handle.size(), 4);
        device_id = handle.__backend_device_id();
        device.memory().free(handle);
    } else {
        assert!(matches!(allocated, Err(ContractError::InvalidArgument(_))));
    }
    let queue = device.queue();
    let mut encoder = queue.create_encoder();
    assert!(matches!(
        queue.dispatch_ex(
            &mut encoder,
            &PipelineHandle::__backend_new(1, device_id),
            &[],
            &[],
            [1, 1, 1],
            [1, 1, 1],
            &[],
        ),
        Err(ContractError::Unsupported {
            backend: BackendKind::Vulkan,
            ..
        })
    ));
    assert_eq!(queue.max_buffer_bytes(), device.limits().max_buffer_bytes);
}

#[cfg(feature = "graphics")]
#[test]
#[ignore = "requires a Vulkan device"]
fn graphics_request_returns_a_device_with_feature_graphics() {
    let device = new_device(Profile::Graphics);
    assert_eq!(device.backend(), BackendKind::Vulkan);
    assert!(device.graphics().is_some());
}

#[test]
#[ignore = "requires a Vulkan device"]
fn dropping_a_device_does_not_panic() {
    for _ in 0..2 {
        let device = new_device(Profile::ComputeOnly);
        drop(device);
    }
}

/// 一時資源の確保は `Unsupported` で、ふつうの確保に黙って替えない（TASK-326 のポインタ）。
#[test]
#[ignore = "requires a Vulkan device"]
fn a_transient_allocation_is_unsupported() {
    let device = new_device(Profile::ComputeOnly);
    let result = device.memory().allocate_transient(64, BufferUsage::STORAGE);
    assert_eq!(
        result.err(),
        Some(ContractError::Unsupported {
            op: "allocate_transient",
            backend: BackendKind::Vulkan,
        })
    );
}
