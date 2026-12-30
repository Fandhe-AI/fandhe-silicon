//! CUDA の背後実装で、用途の申告と申告のない操作の拒否を公開の `Device` から照らす試験（TASK-1812 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付ける。どの試験も本体を別のスレッドで流し、上限の時間を過ぎたら失敗とする。
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_cuda::CudaDeviceProvider;
use fandhe_silicon_core::binding::{
    BindGroupDescriptor, BindGroupEntry, BindGroupLayoutDescriptor, BindingDeclaration,
    BindingResource, BindingType, BufferBinding, BufferBindingType, ShaderStageSet,
};
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{Binding, BindingLayout, PipelineHandle, PipelineInput};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use std::sync::mpsc;
use std::time::Duration;

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// 中身の無いカーネル。束縛の検査だけを通すのに使う。
const TOUCH: &str = "extern \"C\" __global__ void touch(unsigned int* a) {}";
const TOUCH2: &str = "extern \"C\" __global__ void touch2(unsigned int* a, unsigned int* b) {}";

const LEN: u64 = 16;

/// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
fn within(body: impl FnOnce() + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        body();
        let _ = sender.send(());
    });
    match receiver.recv_timeout(LIMIT) {
        Ok(()) => {
            let _ = handle.join();
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            if let Err(payload) = handle.join() {
                std::panic::resume_unwind(payload);
            }
            panic!("the test body ended without reporting");
        }
        Err(mpsc::RecvTimeoutError::Timeout) => {
            panic!("the test body did not end within {LIMIT:?}")
        }
    }
}

fn new_device() -> Box<dyn Device> {
    match CudaDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Cuda,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

fn pipeline(
    device: &dyn Device,
    source: &'static str,
    entry: &'static str,
    slots: Vec<u32>,
) -> PipelineHandle {
    device
        .compute()
        .expect("a CUDA device must expose compute()")
        .create_pipeline(
            PipelineInput::CudaC {
                source,
                entry_point: entry,
            },
            &BindingLayout::new(slots),
        )
        .expect("create_pipeline")
}

fn read(device: &dyn Device, buffer: &BufferHandle) -> Vec<u8> {
    device
        .memory()
        .download_blocking(buffer, 0, LEN)
        .expect("download")
}

/// 記録先を投入して終わりまで待つ。
fn flush(device: &dyn Device, encoder: fandhe_silicon_core::execution::CommandEncoder) {
    let queue = device.queue();
    let token = queue.submit(encoder, &[]).expect("submit");
    queue
        .wait_blocking(token, Some(Duration::from_secs(10)))
        .expect("wait_blocking");
}

fn invalid_with(result: Result<(), ContractError>, needles: &[&str]) {
    match result {
        Err(ContractError::InvalidArgument(message)) => {
            for needle in needles {
                assert!(message.contains(needle), "{message:?} lacks {needle:?}");
            }
        }
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}

fn ud() -> BufferUsage {
    BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
}

/// `STORAGE` の無い束縛は記録の時点で拒み、記録先に何も積まない。`STORAGE` を持つ束縛は積まれる。
#[test]
#[ignore = "requires a CUDA device"]
fn a_dispatch_binding_without_storage_is_rejected_and_records_nothing() {
    within(|| {
        let device = new_device();
        let memory = device.memory();
        let queue = device.queue();
        let p = pipeline(device.as_ref(), TOUCH, "touch", vec![0]);
        let weak = memory.allocate(LEN, ud()).expect("allocate");
        let bytes: Vec<u8> = (1..=LEN as u8).collect();
        memory.upload(&weak, 0, &bytes).expect("upload");

        let mut enc = queue.create_encoder();
        invalid_with(
            queue.dispatch(&mut enc, &p, &[Binding::new(0, &weak, 0)], [1, 1, 1]),
            &["dispatch_ex", "STORAGE"],
        );
        let token = queue.submit(enc, &[]).expect("empty record submits");
        queue
            .wait_blocking(token, Some(Duration::from_secs(10)))
            .expect("wait_blocking");
        assert_eq!(read(device.as_ref(), &weak), bytes);

        let strong = memory
            .allocate(LEN, BufferUsage::STORAGE | ud())
            .expect("allocate");
        let mut enc = queue.create_encoder();
        queue
            .dispatch(&mut enc, &p, &[Binding::new(0, &strong, 0)], [1, 1, 1])
            .expect("dispatch");
        assert!(matches!(
            queue.submit(enc, &[]),
            Err(ContractError::Unsupported { op: "submit", .. })
        ));
        memory.free(weak);
        memory.free(strong);
    });
}

/// `STORAGE` があれば、ほかの用途を足して申告しても束縛できる。
#[test]
#[ignore = "requires a CUDA device"]
fn a_storage_binding_is_accepted_with_any_other_usages_declared() {
    within(|| {
        let device = new_device();
        let memory = device.memory();
        let queue = device.queue();
        let p = pipeline(device.as_ref(), TOUCH, "touch", vec![0]);
        for usage in [
            BufferUsage::STORAGE,
            BufferUsage::STORAGE | BufferUsage::UNIFORM,
            BufferUsage::STORAGE | ud() | BufferUsage::UNIFORM,
        ] {
            let buffer = memory.allocate(LEN, usage).expect("allocate");
            let mut enc = queue.create_encoder();
            queue
                .dispatch(&mut enc, &p, &[Binding::new(0, &buffer, 0)], [1, 1, 1])
                .expect("dispatch");
            memory.free(buffer);
        }
    });
}

/// 別の device のバッファの照らしは、用途の照らしより先に返る。
#[test]
#[ignore = "requires a CUDA device"]
fn binding_handle_checks_come_before_the_usage_check() {
    within(|| {
        let first = new_device();
        let second = new_device();
        let p = pipeline(first.as_ref(), TOUCH2, "touch2", vec![0, 1]);
        let weak = first.memory().allocate(LEN, ud()).expect("allocate");
        let foreign = second
            .memory()
            .allocate(LEN, BufferUsage::STORAGE | ud())
            .expect("allocate");
        let queue = first.queue();
        let mut enc = queue.create_encoder();
        let result = queue.dispatch(
            &mut enc,
            &p,
            &[Binding::new(0, &weak, 0), Binding::new(1, &foreign, 0)],
            [1, 1, 1],
        );
        assert!(
            matches!(result, Err(ContractError::DeviceMismatch)),
            "{result:?}"
        );
        first.memory().free(weak);
        second.memory().free(foreign);
    });
}

/// コピーとクリアは必要な用途が無ければ拒み、拒否の後も内容は変わらない。
#[test]
#[ignore = "requires a CUDA device"]
fn copy_and_clear_without_the_needed_usage_are_rejected_and_keep_the_contents() {
    within(|| {
        let device = new_device();
        let memory = device.memory();
        let queue = device.queue();
        let a: Vec<u8> = (1..=LEN as u8).collect();
        let b: Vec<u8> = (101..101 + LEN as u8).collect();

        let src_no_download = memory
            .allocate(LEN, BufferUsage::UPLOAD | BufferUsage::STORAGE)
            .expect("allocate");
        let dst_ok = memory.allocate(LEN, ud()).expect("allocate");
        let src_ok = memory.allocate(LEN, ud()).expect("allocate");
        let dst_no_upload = memory
            .allocate(LEN, BufferUsage::DOWNLOAD | BufferUsage::STORAGE)
            .expect("allocate");
        let clear_no_upload = memory
            .allocate(LEN, BufferUsage::DOWNLOAD | BufferUsage::STORAGE)
            .expect("allocate");
        // UPLOAD の無いバッファへは公開の口から非ゼロを置けないので、ここではゼロのまま残ることだけを確かめる。
        // 非ゼロの内容が残ることは `backend_cuda` の単体試験 `a_rejected_clear_keeps_the_nonzero_contents_written_by_a_kernel` が確かめる。
        memory.upload(&src_no_download, 0, &a).expect("upload");
        memory.upload(&dst_ok, 0, &b).expect("upload");
        memory.upload(&src_ok, 0, &a).expect("upload");

        let mut enc = queue.create_encoder();
        invalid_with(
            memory.copy_buffer_to_buffer(&mut enc, &src_no_download, 0, &dst_ok, 0, LEN),
            &["copy_buffer_to_buffer", "DOWNLOAD"],
        );
        invalid_with(
            memory.copy_buffer_to_buffer(&mut enc, &src_ok, 0, &dst_no_upload, 0, LEN),
            &["UPLOAD"],
        );
        invalid_with(
            memory.clear_buffer(&mut enc, &clear_no_upload, 0, LEN),
            &["clear_buffer", "UPLOAD"],
        );
        flush(device.as_ref(), enc);
        assert_eq!(read(device.as_ref(), &dst_ok), b);
        assert_eq!(read(device.as_ref(), &dst_no_upload), vec![0; LEN as usize]);
        assert_eq!(
            read(device.as_ref(), &clear_no_upload),
            vec![0; LEN as usize]
        );

        let copy_dst = memory.allocate(LEN, ud()).expect("allocate");
        let clear_target = memory.allocate(LEN, ud()).expect("allocate");
        memory.upload(&clear_target, 0, &a).expect("upload");
        let mut enc = queue.create_encoder();
        memory
            .copy_buffer_to_buffer(&mut enc, &src_ok, 0, &copy_dst, 0, LEN)
            .expect("copy");
        memory
            .clear_buffer(&mut enc, &clear_target, 0, LEN)
            .expect("clear");
        flush(device.as_ref(), enc);
        assert_eq!(read(device.as_ref(), &copy_dst), a);
        assert_eq!(read(device.as_ref(), &clear_target), vec![0; LEN as usize]);
        for buffer in [
            src_no_download,
            dst_ok,
            src_ok,
            dst_no_upload,
            clear_no_upload,
            copy_dst,
            clear_target,
        ] {
            memory.free(buffer);
        }
    });
}

/// コピーの長さと offset が 4 の倍数でなければ拒む。拒否の後も同じ記録先を使える。
#[test]
#[ignore = "requires a CUDA device"]
fn a_copy_length_that_is_not_a_multiple_of_four_is_rejected() {
    within(|| {
        let device = new_device();
        let memory = device.memory();
        let queue = device.queue();
        let src = memory.allocate(LEN, ud()).expect("allocate");
        let dst = memory.allocate(LEN, ud()).expect("allocate");
        let a: Vec<u8> = (1..=LEN as u8).collect();
        let b: Vec<u8> = (101..101 + LEN as u8).collect();
        memory.upload(&src, 0, &a).expect("upload");
        memory.upload(&dst, 0, &b).expect("upload");

        let mut enc = queue.create_encoder();
        for (so, d_o, size) in [(0, 0, 6), (2, 0, 4), (0, 2, 4)] {
            let r = memory.copy_buffer_to_buffer(&mut enc, &src, so, &dst, d_o, size);
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
        }
        memory
            .copy_buffer_to_buffer(&mut enc, &src, 4, &dst, 4, 8)
            .expect("aligned copy");
        flush(device.as_ref(), enc);
        let mut expected = b.clone();
        expected[4..12].copy_from_slice(&a[4..12]);
        assert_eq!(read(device.as_ref(), &dst), expected);
        memory.free(src);
        memory.free(dst);
    });
}

/// `UNIFORM`・`STORAGE` の申告は受け付けられ、問合せがその値を返す。
#[test]
#[ignore = "requires a CUDA device"]
fn declared_uniform_and_storage_usages_are_accepted_and_the_query_returns_them() {
    within(|| {
        let device = new_device();
        let memory = device.memory();
        for usage in [
            BufferUsage::UNIFORM,
            BufferUsage::STORAGE,
            BufferUsage::UNIFORM | BufferUsage::STORAGE,
        ] {
            let buffer = memory.allocate(LEN, usage).expect("allocate");
            assert_eq!(buffer.usage(), usage);
            memory.free(buffer);
        }
    });
}

/// `UNIFORM` の無いバッファは uniform の束縛の組にできず、拒否の後も内容と device はそのまま使える。
#[test]
#[ignore = "requires a CUDA device"]
fn a_uniform_binding_without_uniform_is_rejected_and_the_device_stays_usable() {
    within(|| {
        let device = new_device();
        let memory = device.memory();
        let ops = device
            .bindings()
            .expect("a CUDA device must expose bindings()");
        let declarations = [BindingDeclaration::new(
            0,
            ShaderStageSet::COMPUTE,
            BindingType::buffer(BufferBindingType::Uniform),
        )];
        let layout = ops
            .create_bind_group_layout(&BindGroupLayoutDescriptor::new(&declarations))
            .expect("layout");
        let group = |buffer: &BufferHandle| {
            let entries = [BindGroupEntry::new(
                0,
                BindingResource::Buffer(BufferBinding::new(buffer, 0, None)),
            )];
            ops.create_bind_group(&BindGroupDescriptor::new(&layout, &entries))
                .map(drop)
        };

        let weak = memory
            .allocate(LEN, BufferUsage::STORAGE | ud())
            .expect("allocate");
        let bytes: Vec<u8> = (1..=LEN as u8).collect();
        memory.upload(&weak, 0, &bytes).expect("upload");
        invalid_with(group(&weak), &["UNIFORM", "uniform-binding"]);
        assert_eq!(read(device.as_ref(), &weak), bytes);

        let strong = memory
            .allocate(LEN, BufferUsage::UNIFORM | ud())
            .expect("allocate");
        group(&strong).expect("a buffer with UNIFORM makes a group");
        memory.upload(&strong, 0, &bytes).expect("upload");
        flush(device.as_ref(), device.queue().create_encoder());
        assert_eq!(read(device.as_ref(), &strong), bytes);
        memory.free(weak);
        memory.free(strong);
    });
}
