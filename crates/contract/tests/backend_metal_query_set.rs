//! 製品のビルドから見える Metal の問合せの組の口の確認（TASK-609 のポインタ）。
//!
//! 製品のビルドでは投入の門が閉じているので、書き込み・解決を含む投入は `Unsupported` になる。
//! device に触る試験は `#[ignore]` を付ける。device に触らない試験は device なしで通る。
//! macOS 以外ではこのファイルは 0 件になる。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, DeviceLostReason};
use fandhe_silicon_core::execution::{
    QUERY_SET_MAX_QUERIES, QUERY_SIZE, validate_query_resolve, validate_query_set_count,
};
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::query_set::{QuerySetDescriptor, QuerySetHandle, QuerySetOps, QueryType};

fn new_device() -> Box<dyn Device> {
    match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

fn is_unsupported(e: &ContractError, expected_op: &str) -> bool {
    matches!(
        e,
        ContractError::Unsupported { op, backend: BackendKind::Metal } if *op == expected_op
    )
}

/// 組を作る。作成が `Unsupported` を返す device なら `None`。
fn create_or_none(ops: &dyn QuerySetOps, count: u32) -> Option<QuerySetHandle> {
    match ops.create_query_set(&QuerySetDescriptor::new(QueryType::Timestamp, count)) {
        Ok(set) => Some(set),
        Err(e) if is_unsupported(&e, "create_query_set") => None,
        Err(e) => panic!("create_query_set failed: {e:?}"),
    }
}

#[test]
fn the_entry_path_and_shared_checks_compile_without_a_device() {
    fn reach(d: &dyn Device) -> Option<&dyn QuerySetOps> {
        d.query_sets()
    }
    let _: fn(&dyn Device) -> Option<&dyn QuerySetOps> = reach;

    let desc = QuerySetDescriptor::new(QueryType::Timestamp, 4);
    assert_eq!(desc.ty, QueryType::Timestamp);
    assert_eq!(desc.count, 4);
    assert!(validate_query_set_count(0).is_err());
    assert!(validate_query_set_count(QUERY_SET_MAX_QUERIES).is_ok());
    assert!(validate_query_set_count(QUERY_SET_MAX_QUERIES + 1).is_err());
    assert_eq!(validate_query_resolve(4, QUERY_SIZE, 0, 4, 256, 0), Ok(32));
}

#[test]
#[ignore = "requires a Metal device"]
fn create_destroy_type_count_and_period_work() {
    let device = new_device();
    let ops = device.query_sets().expect("query_sets");
    if let Err(e) = ops.timestamp_period() {
        assert!(is_unsupported(&e, "timestamp_period"), "{e:?}");
    }
    let Some(set) = create_or_none(ops, 4) else {
        return;
    };
    assert_eq!(set.ty(), QueryType::Timestamp);
    assert_eq!(set.count(), 4);
    ops.destroy(set);
}

#[test]
#[ignore = "requires a Metal device"]
fn submit_with_write_and_resolve_is_unsupported_and_leaves_state() {
    let device = new_device();
    let ops = device.query_sets().expect("query_sets");
    let Some(set) = create_or_none(ops, 4) else {
        return;
    };
    let memory = device.memory();
    let queue = device.queue();
    let dst = memory
        .allocate(
            256,
            BufferUsage::QUERY_RESOLVE | BufferUsage::DOWNLOAD | BufferUsage::UPLOAD,
        )
        .expect("allocate");
    memory.upload(&dst, 0, &[0xAB; 256]).expect("upload");

    let mut encoder = queue.create_encoder();
    ops.write_timestamp(&mut encoder, &set, 0).expect("write");
    ops.resolve_query_set(&mut encoder, &set, 0, 4, &dst, 0)
        .expect("resolve");
    let r = queue.submit(encoder, &[]);
    assert!(matches!(&r, Err(e) if is_unsupported(e, "submit")), "{r:?}");

    assert_eq!(
        memory.download_blocking(&dst, 0, 256).expect("download"),
        vec![0xAB; 256]
    );
    let mut next = queue.create_encoder();
    ops.write_timestamp(&mut next, &set, 1)
        .expect("write after rejection");
}

#[test]
#[ignore = "requires a Metal device"]
fn simulated_loss_rejects_create_write_and_period() {
    let device = new_device();
    let ops = device.query_sets().expect("query_sets");
    let set = create_or_none(ops, 4);
    let mut encoder = device.queue().create_encoder();
    device
        .fault_hooks()
        .expect("fault_hooks")
        .simulate_device_lost(DeviceLostReason::Unknown)
        .expect("simulate loss");

    let r = ops.create_query_set(&QuerySetDescriptor::new(QueryType::Timestamp, 4));
    assert!(matches!(r, Err(ContractError::DeviceLost { .. })), "{r:?}");
    let r = ops.timestamp_period();
    assert!(matches!(r, Err(ContractError::DeviceLost { .. })), "{r:?}");
    if let Some(set) = set {
        let r = ops.write_timestamp(&mut encoder, &set, 0);
        assert!(matches!(r, Err(ContractError::DeviceLost { .. })), "{r:?}");
    }
}
