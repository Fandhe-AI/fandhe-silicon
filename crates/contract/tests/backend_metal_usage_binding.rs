//! Metal の device で、束縛・コピー・クリアの用途の拒否と、用途の申告の受け付けを公開の口越しに確かめる試験
//! （TASK-1806 のポインタ）。
//!
//! device に触るので `#[ignore]` を付け、`--ignored` を付けたときだけ走る。macOS 以外ではこのファイルは 0 件になる。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{Binding, BindingLayout, PipelineHandle, PipelineInput};
use fandhe_silicon_core::memory::BufferUsage;

const TOUCH_KERNEL: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void touch(device uint* out [[buffer(0)]]) {}\n";

const TOUCH2_KERNEL: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void touch2(device uint* a [[buffer(0)]], device uint* b [[buffer(1)]]) {}\n";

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

/// `InvalidArgument` の文字列を取り出す。ほかの結果なら panic する。
fn invalid_argument<T: std::fmt::Debug>(r: Result<T, ContractError>) -> String {
    match r {
        Err(ContractError::InvalidArgument(msg)) => msg,
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}

fn pipeline(
    device: &dyn Device,
    source: &'static str,
    entry_point: &'static str,
    slots: Vec<u32>,
) -> PipelineHandle {
    device
        .compute()
        .expect("a Metal device must expose compute()")
        .create_pipeline(
            PipelineInput::Msl {
                source,
                entry_point,
            },
            &BindingLayout::new(slots),
        )
        .expect("create_pipeline")
}

fn rw() -> BufferUsage {
    BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
}

/// TASK-1806 のポインタ。`STORAGE` を欠くバッファの束縛は記録の時点で拒まれ、記録は 0 件のまま。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_dispatch_binding_without_storage_is_rejected_and_records_nothing() {
    let device = new_device();
    let memory = device.memory();
    let queue = device.queue();
    let p = pipeline(device.as_ref(), TOUCH_KERNEL, "touch", vec![0]);
    let payload: Vec<u8> = (1..=16).collect();

    let closed = memory.allocate(16, rw()).expect("allocate");
    memory.upload(&closed, 0, &payload).expect("upload");
    let mut enc = queue.create_encoder();
    let msg =
        invalid_argument(queue.dispatch(&mut enc, &p, &[Binding::new(0, &closed, 0)], [1, 1, 1]));
    assert!(
        msg.contains("dispatch_ex") && msg.contains("STORAGE"),
        "{msg}"
    );
    let token = queue.submit(enc, &[]).expect("empty record submits");
    queue.wait_blocking(token, None).expect("wait_blocking");
    let back = memory.download_blocking(&closed, 0, 16).expect("download");
    assert_eq!(back, payload);

    let open = memory
        .allocate(16, BufferUsage::STORAGE | rw())
        .expect("allocate");
    let mut enc = queue.create_encoder();
    queue
        .dispatch(&mut enc, &p, &[Binding::new(0, &open, 0)], [1, 1, 1])
        .expect("dispatch with STORAGE");
    assert!(matches!(
        queue.submit(enc, &[]),
        Err(ContractError::Unsupported {
            op: "submit",
            backend: BackendKind::Metal,
            ..
        })
    ));

    memory.free(closed);
    memory.free(open);
}

/// TASK-1806 のポインタ。`STORAGE` があれば、ほかの用途を一緒に申告していても束縛は通る。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_storage_binding_is_accepted_with_any_other_usages_declared() {
    let device = new_device();
    let memory = device.memory();
    let queue = device.queue();
    let p = pipeline(device.as_ref(), TOUCH_KERNEL, "touch", vec![0]);

    for usage in [
        BufferUsage::STORAGE,
        BufferUsage::STORAGE | BufferUsage::UNIFORM,
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD | BufferUsage::UNIFORM,
    ] {
        let h = memory.allocate(16, usage).expect("allocate");
        let mut enc = queue.create_encoder();
        queue
            .dispatch(&mut enc, &p, &[Binding::new(0, &h, 0)], [1, 1, 1])
            .unwrap_or_else(|e| panic!("dispatch with {usage:?}: {e:?}"));
        memory.free(h);
    }
}

/// TASK-1806 のポインタ。別の device のバッファの照らしは用途の照らしより先で、`DeviceMismatch` が返る。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn binding_handle_checks_come_before_the_usage_check() {
    let device = new_device();
    let other = new_device();
    let queue = device.queue();
    let p = pipeline(device.as_ref(), TOUCH2_KERNEL, "touch2", vec![0, 1]);

    let closed = device.memory().allocate(16, rw()).expect("allocate");
    let foreign = other
        .memory()
        .allocate(16, BufferUsage::STORAGE)
        .expect("allocate");
    let mut enc = queue.create_encoder();
    let r = queue.dispatch(
        &mut enc,
        &p,
        &[Binding::new(0, &closed, 0), Binding::new(1, &foreign, 0)],
        [1, 1, 1],
    );
    assert!(matches!(r, Err(ContractError::DeviceMismatch)), "{r:?}");

    device.memory().free(closed);
    other.memory().free(foreign);
}

/// TASK-1806 のポインタ。コピーの元・先とクリアの対象に必要な用途が無ければ拒まれ、内容は変わらない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn copy_and_clear_without_the_needed_usage_are_rejected_and_keep_the_contents() {
    let device = new_device();
    let memory = device.memory();
    let queue = device.queue();
    let payload: Vec<u8> = (1..=16).collect();

    // 元が DOWNLOAD を欠く。先の内容は変わらない。
    let src = memory
        .allocate(16, BufferUsage::STORAGE | BufferUsage::UPLOAD)
        .expect("allocate");
    let dst = memory.allocate(16, rw()).expect("allocate");
    memory.upload(&dst, 0, &payload).expect("upload");
    let mut enc = queue.create_encoder();
    let msg = invalid_argument(memory.copy_buffer_to_buffer(&mut enc, &src, 0, &dst, 0, 16));
    assert!(
        msg.contains("copy_buffer_to_buffer") && msg.contains("DOWNLOAD"),
        "{msg}"
    );
    assert_eq!(
        memory.download_blocking(&dst, 0, 16).expect("download"),
        payload
    );
    memory.free(src);
    memory.free(dst);

    // 先が UPLOAD を欠く。先は確保直後の 0 のまま。
    let src = memory.allocate(16, rw()).expect("allocate");
    memory.upload(&src, 0, &payload).expect("upload");
    let dst = memory
        .allocate(16, BufferUsage::STORAGE | BufferUsage::DOWNLOAD)
        .expect("allocate");
    let mut enc = queue.create_encoder();
    let msg = invalid_argument(memory.copy_buffer_to_buffer(&mut enc, &src, 0, &dst, 0, 16));
    assert!(
        msg.contains("copy_buffer_to_buffer") && msg.contains("UPLOAD"),
        "{msg}"
    );
    assert_eq!(
        memory.download_blocking(&dst, 0, 16).expect("download"),
        vec![0u8; 16]
    );

    // クリアの対象が UPLOAD を欠く。
    let mut enc = queue.create_encoder();
    let msg = invalid_argument(memory.clear_buffer(&mut enc, &dst, 0, 16));
    assert!(
        msg.contains("clear_buffer") && msg.contains("UPLOAD"),
        "{msg}"
    );
    assert_eq!(
        memory.download_blocking(&dst, 0, 16).expect("download"),
        vec![0u8; 16]
    );
    memory.free(src);
    memory.free(dst);

    // 必要な用途があれば受け付ける。
    let a = memory.allocate(16, rw()).expect("allocate");
    let b = memory.allocate(16, rw()).expect("allocate");
    let mut enc = queue.create_encoder();
    memory
        .copy_buffer_to_buffer(&mut enc, &a, 0, &b, 0, 16)
        .expect("copy with usages");
    memory
        .clear_buffer(&mut enc, &b, 0, 16)
        .expect("clear with usage");
    memory.free(a);
    memory.free(b);
}

/// TASK-1806 のポインタ。4 の倍数でない長さ・位置のコピーは拒まれ、拒否の後も記録先は使える。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_copy_length_that_is_not_a_multiple_of_four_is_rejected() {
    let device = new_device();
    let memory = device.memory();
    let queue = device.queue();
    let usage = BufferUsage::STORAGE | rw();
    let src = memory.allocate(16, usage).expect("allocate");
    let dst = memory.allocate(16, usage).expect("allocate");

    let mut enc = queue.create_encoder();
    invalid_argument(memory.copy_buffer_to_buffer(&mut enc, &src, 0, &dst, 0, 6));
    invalid_argument(memory.copy_buffer_to_buffer(&mut enc, &src, 2, &dst, 0, 8));
    memory
        .copy_buffer_to_buffer(&mut enc, &src, 4, &dst, 4, 8)
        .expect("aligned copy");

    memory.free(src);
    memory.free(dst);
}

/// TASK-1806 のポインタ。`UNIFORM`・`STORAGE` の申告で確保でき、問合せは渡した値を返す。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn declared_uniform_and_storage_usages_are_accepted_and_the_query_returns_them() {
    let device = new_device();
    let memory = device.memory();
    for usage in [
        BufferUsage::UNIFORM,
        BufferUsage::STORAGE,
        BufferUsage::UNIFORM | BufferUsage::STORAGE,
    ] {
        let h = memory.allocate(16, usage).expect("allocate");
        assert_eq!(h.usage(), usage);
        memory.free(h);
    }
}
