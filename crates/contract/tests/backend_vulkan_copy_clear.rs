//! Vulkan の device でバッファのコピーとクリアの記録・投入・解放の保留を公開の口から照らす試験（TASK-618 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付ける。どの試験も本体を別のスレッドで流し、上限の時間で打ち切る。
//! 結果は host で作った期待とバイトで比べる。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::SubmitToken;
use fandhe_silicon_core::fault::FaultHooks;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use std::sync::mpsc;
use std::time::Duration;

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// 試験のバッファの長さ。
const LEN: usize = 64;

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
    match VulkanDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

fn hooks(device: &dyn Device) -> &dyn FaultHooks {
    match device.fault_hooks() {
        Some(h) => h,
        None => panic!("the Vulkan device has no fault hooks"),
    }
}

fn invalid(msg: &str) -> ContractError {
    ContractError::InvalidArgument(msg.into())
}

/// `UPLOAD | DOWNLOAD` の `LEN` バイトのバッファを確保し、`bytes` を書く。
fn buffer_with(device: &dyn Device, bytes: &[u8]) -> BufferHandle {
    buffer_of(device, BufferUsage::UPLOAD | BufferUsage::DOWNLOAD, bytes)
}

/// 用途 `usage` の `LEN` バイトのバッファを確保し、`UPLOAD` があれば `bytes` を書く。
fn buffer_of(device: &dyn Device, usage: BufferUsage, bytes: &[u8]) -> BufferHandle {
    let handle = match device.memory().allocate(LEN as u64, usage) {
        Ok(h) => h,
        Err(e) => panic!("allocate failed: {e:?}"),
    };
    if usage.contains(BufferUsage::UPLOAD) {
        assert_eq!(device.memory().upload(&handle, 0, bytes), Ok(()));
    }
    handle
}

fn read(device: &dyn Device, buffer: &BufferHandle) -> Vec<u8> {
    match device.memory().download_blocking(buffer, 0, LEN as u64) {
        Ok(bytes) => bytes,
        Err(e) => panic!("download_blocking failed: {e:?}"),
    }
}

/// 0, 1, 2, ... の `LEN` バイト。
fn ramp() -> Vec<u8> {
    (0..LEN).map(|i| i as u8).collect()
}

fn filled(value: u8) -> Vec<u8> {
    vec![value; LEN]
}

fn wait(device: &dyn Device, token: SubmitToken) {
    assert_eq!(device.queue().wait_blocking(token, None), Ok(()));
}

// CMD-61
/// 記録の後・投入の前は先の内容が変わらず、投入して待った後は先の範囲だけが元の範囲と一致する。
#[test]
#[ignore = "requires a Vulkan device"]
fn a_recorded_copy_takes_effect_only_after_submit() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let src = buffer_with(d, &ramp());
        let dst = buffer_with(d, &filled(0xEE));
        let mut encoder = d.queue().create_encoder();
        assert_eq!(
            d.memory()
                .copy_buffer_to_buffer(&mut encoder, &src, 8, &dst, 16, 32),
            Ok(())
        );
        assert_eq!(read(d, &dst), filled(0xEE));
        let token = match d.queue().submit(encoder, &[]) {
            Ok(t) => t,
            Err(e) => panic!("submit failed: {e:?}"),
        };
        wait(d, token);
        let mut expected = filled(0xEE);
        expected[16..48].copy_from_slice(&ramp()[8..40]);
        assert_eq!(read(d, &dst), expected);
        assert_eq!(read(d, &src), ramp());
    });
}

// CMD-94
/// クリアの範囲だけが 0 になり、範囲の外は変わらない。
#[test]
#[ignore = "requires a Vulkan device"]
fn a_recorded_clear_zeroes_only_the_range() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let buffer = buffer_with(d, &filled(0xEE));
        let mut encoder = d.queue().create_encoder();
        assert_eq!(
            d.memory().clear_buffer(&mut encoder, &buffer, 12, 20),
            Ok(())
        );
        assert_eq!(read(d, &buffer), filled(0xEE));
        let token = match d.queue().submit(encoder, &[]) {
            Ok(t) => t,
            Err(e) => panic!("submit failed: {e:?}"),
        };
        wait(d, token);
        let mut expected = filled(0xEE);
        expected[12..32].fill(0);
        assert_eq!(read(d, &buffer), expected);
    });
}

/// 同じ記録先の「A → B のコピー・B の一部のクリア・B → C のコピー」は、記録した順に効く。
#[test]
#[ignore = "requires a Vulkan device"]
fn records_take_effect_in_recorded_order() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let a = buffer_with(d, &ramp());
        let b = buffer_with(d, &filled(0xEE));
        let c = buffer_with(d, &filled(0x11));
        let memory = d.memory();
        let mut encoder = d.queue().create_encoder();
        assert_eq!(
            memory.copy_buffer_to_buffer(&mut encoder, &a, 0, &b, 0, LEN as u64),
            Ok(())
        );
        assert_eq!(memory.clear_buffer(&mut encoder, &b, 0, 16), Ok(()));
        assert_eq!(
            memory.copy_buffer_to_buffer(&mut encoder, &b, 0, &c, 0, LEN as u64),
            Ok(())
        );
        let token = match d.queue().submit(encoder, &[]) {
            Ok(t) => t,
            Err(e) => panic!("submit failed: {e:?}"),
        };
        wait(d, token);
        let mut expected = ramp();
        expected[0..16].fill(0);
        assert_eq!(read(d, &b), expected);
        assert_eq!(read(d, &c), expected);
    });
}

/// 2 つの記録先を 1 回に積むと、渡した順に効く。
#[test]
#[ignore = "requires a Vulkan device"]
fn submit_many_takes_effect_in_encoder_order() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let a = buffer_with(d, &ramp());
        let b = buffer_with(d, &filled(0xEE));
        let c = buffer_with(d, &filled(0x11));
        let memory = d.memory();
        let queue = d.queue();
        let mut first = queue.create_encoder();
        assert_eq!(
            memory.copy_buffer_to_buffer(&mut first, &a, 0, &b, 0, LEN as u64),
            Ok(())
        );
        let mut second = queue.create_encoder();
        assert_eq!(memory.clear_buffer(&mut second, &b, 0, 8), Ok(()));
        assert_eq!(
            memory.copy_buffer_to_buffer(&mut second, &b, 0, &c, 0, LEN as u64),
            Ok(())
        );
        let token = match queue.submit_many(vec![first, second], &[], &[]) {
            Ok(t) => t,
            Err(e) => panic!("submit_many failed: {e:?}"),
        };
        wait(d, token);
        let mut expected = ramp();
        expected[0..8].fill(0);
        assert_eq!(read(d, &c), expected);
    });
}

/// 記録の時点の各行の拒否の後も、同じ記録先に正しい記録を足して投入できる。
#[test]
#[ignore = "requires a Vulkan device"]
fn record_time_rejections_keep_the_encoder_usable() {
    within(|| {
        let device = new_device();
        let other = new_device();
        let d = device.as_ref();
        let memory = d.memory();
        let src = buffer_with(d, &ramp());
        let dst = buffer_with(d, &filled(0xEE));
        let upload_only = buffer_of(d, BufferUsage::UPLOAD, &filled(0x22));
        let download_only = buffer_of(d, BufferUsage::DOWNLOAD, &[]);
        let foreign = buffer_with(other.as_ref(), &filled(0x33));
        let mut foreign_encoder = other.queue().create_encoder();
        assert_eq!(
            memory.copy_buffer_to_buffer(&mut foreign_encoder, &src, 0, &dst, 0, 4),
            Err(invalid("encoder is not open on this device"))
        );
        let mut encoder = d.queue().create_encoder();
        assert_eq!(
            memory.copy_buffer_to_buffer(&mut encoder, &src, 0, &foreign, 0, 4),
            Err(ContractError::DeviceMismatch)
        );
        assert_eq!(
            memory.copy_buffer_to_buffer(&mut encoder, &upload_only, 0, &dst, 0, 4),
            Err(invalid(
                "copy_buffer_to_buffer: buffer usage lacks DOWNLOAD required for copy-buffer-source"
            ))
        );
        assert_eq!(
            memory.copy_buffer_to_buffer(&mut encoder, &src, 0, &download_only, 0, 4),
            Err(invalid(
                "copy_buffer_to_buffer: buffer usage lacks UPLOAD required for copy-buffer-destination"
            ))
        );
        assert_eq!(
            memory.copy_buffer_to_buffer(&mut encoder, &src, 32, &dst, 0, 36),
            Err(invalid(
                "buffer range end (68) exceeds allocation length (64)"
            ))
        );
        assert_eq!(
            memory.copy_buffer_to_buffer(&mut encoder, &src, u64::MAX, &dst, 0, 4),
            Err(invalid(
                "buffer range end overflows u64 (offset 18446744073709551615, len 4)"
            ))
        );
        assert_eq!(
            memory.copy_buffer_to_buffer(&mut encoder, &src, 2, &dst, 0, 4),
            Err(invalid(
                "copy_buffer_to_buffer: offset and size must be multiples of 4"
            ))
        );
        assert_eq!(
            memory.copy_buffer_to_buffer(&mut encoder, &src, 0, &src, 32, 4),
            Err(invalid(
                "copy_buffer_to_buffer: source and destination must be different buffers"
            ))
        );
        assert_eq!(
            memory.clear_buffer(&mut encoder, &download_only, 0, 4),
            Err(invalid("clear_buffer: buffer usage lacks UPLOAD"))
        );
        assert_eq!(
            memory.clear_buffer(&mut encoder, &dst, 4, 6),
            Err(invalid(
                "clear_buffer: offset and size must be multiples of 4"
            ))
        );
        assert_eq!(
            memory.copy_buffer_to_buffer(&mut encoder, &src, 0, &dst, 0, 16),
            Ok(())
        );
        let token = match d.queue().submit(encoder, &[]) {
            Ok(t) => t,
            Err(e) => panic!("submit failed: {e:?}"),
        };
        wait(d, token);
        let mut expected = filled(0xEE);
        expected[0..16].copy_from_slice(&ramp()[0..16]);
        assert_eq!(read(d, &dst), expected);
        assert_eq!(read(other.as_ref(), &foreign), filled(0x33));
    });
}

/// 長さ 0 のコピーとクリアは `Ok` で、投入しても内容は変わらない。
#[test]
#[ignore = "requires a Vulkan device"]
fn zero_length_records_nothing() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let src = buffer_with(d, &ramp());
        let dst = buffer_with(d, &filled(0xEE));
        let mut encoder = d.queue().create_encoder();
        assert_eq!(
            d.memory()
                .copy_buffer_to_buffer(&mut encoder, &src, 0, &dst, 0, 0),
            Ok(())
        );
        assert_eq!(
            d.memory().clear_buffer(&mut encoder, &dst, LEN as u64, 0),
            Ok(())
        );
        let token = match d.queue().submit(encoder, &[]) {
            Ok(t) => t,
            Err(e) => panic!("submit failed: {e:?}"),
        };
        wait(d, token);
        assert_eq!(read(d, &dst), filled(0xEE));
    });
}

/// 記録の後に元を `free` すると投入は `InvalidArgument` で、通し番号を消費しない。
#[test]
#[ignore = "requires a Vulkan device"]
fn freeing_a_recorded_buffer_before_submit_rejects_the_submission() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let queue = d.queue();
        let src = buffer_with(d, &ramp());
        let dst = buffer_with(d, &filled(0xEE));
        let before = match queue.submit(queue.create_encoder(), &[]) {
            Ok(t) => t,
            Err(e) => panic!("submit failed: {e:?}"),
        };
        let mut encoder = queue.create_encoder();
        assert_eq!(
            d.memory()
                .copy_buffer_to_buffer(&mut encoder, &src, 0, &dst, 0, 16),
            Ok(())
        );
        d.memory().free(src);
        assert_eq!(
            queue.submit(encoder, &[]),
            Err(invalid(
                "a copied or cleared buffer was freed before submit"
            ))
        );
        let after = match queue.submit(queue.create_encoder(), &[]) {
            Ok(t) => t,
            Err(e) => panic!("submit failed: {e:?}"),
        };
        assert_eq!(after.sequence, before.sequence + 1);
        wait(d, after);
        assert_eq!(read(d, &dst), filled(0xEE));
    });
}

/// 門で止めた投入の間に元を `free` しても、門を開けて待った後の先は元の内容と一致する。
#[test]
#[ignore = "requires a Vulkan device"]
fn freeing_the_source_while_gated_keeps_the_result() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let src = buffer_with(d, &ramp());
        let dst = buffer_with(d, &filled(0xEE));
        assert_eq!(hooks(d).arm_gate(), Ok(()));
        let mut encoder = d.queue().create_encoder();
        assert_eq!(
            d.memory()
                .copy_buffer_to_buffer(&mut encoder, &src, 0, &dst, 0, LEN as u64),
            Ok(())
        );
        let token = match d.queue().submit(encoder, &[]) {
            Ok(t) => t,
            Err(e) => panic!("submit failed: {e:?}"),
        };
        d.memory().free(src);
        assert_eq!(hooks(d).open_gate(), Ok(()));
        wait(d, token);
        assert_eq!(read(d, &dst), ramp());
    });
}

/// 門で止めた投入が参照する間、元・先への `upload` は使用中の `InvalidArgument`。`download_blocking` は投入の完了を待ち、
/// コピーの後の内容を返す。完了の後は `upload` も通る。
#[test]
#[ignore = "requires a Vulkan device"]
fn in_use_buffers_reject_upload_and_blocking_reads_wait_for_completion() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let memory = d.memory();
        let src = buffer_with(d, &ramp());
        let dst = buffer_with(d, &filled(0xEE));
        assert_eq!(hooks(d).arm_gate(), Ok(()));
        let mut encoder = d.queue().create_encoder();
        assert_eq!(
            memory.copy_buffer_to_buffer(&mut encoder, &src, 0, &dst, 0, LEN as u64),
            Ok(())
        );
        let token = match d.queue().submit(encoder, &[]) {
            Ok(t) => t,
            Err(e) => panic!("submit failed: {e:?}"),
        };
        let in_use = invalid("buffer is in use by an unfinished submission");
        assert_eq!(memory.upload(&src, 0, &[0x77; 4]), Err(in_use.clone()));
        assert_eq!(memory.upload(&dst, 0, &[0x77; 4]), Err(in_use));
        // 門は開けない（期限で開く）。読みは投入の完了を待つので、コピーの後の内容が返る。
        assert_eq!(read(d, &dst), ramp());
        assert_eq!(
            memory.download_blocking(&src, 0, 4),
            Ok(ramp()[..4].to_vec())
        );
        wait(d, token);
        assert_eq!(read(d, &dst), ramp());
        assert_eq!(memory.upload(&src, 0, &[0x77; 4]), Ok(()));
        assert_eq!(memory.download_blocking(&src, 0, 4), Ok(vec![0x77; 4]));
    });
}

/// 門で止めた投入の間に元を `free` して同じ長さ・用途を確保し別の模様を書いても、待った後の先は元の内容と一致する。
#[test]
#[ignore = "requires a Vulkan device"]
fn a_freed_in_flight_buffer_is_not_reused_before_completion() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let src = buffer_with(d, &ramp());
        let dst = buffer_with(d, &filled(0xEE));
        assert_eq!(hooks(d).arm_gate(), Ok(()));
        let mut encoder = d.queue().create_encoder();
        assert_eq!(
            d.memory()
                .copy_buffer_to_buffer(&mut encoder, &src, 0, &dst, 0, LEN as u64),
            Ok(())
        );
        let token = match d.queue().submit(encoder, &[]) {
            Ok(t) => t,
            Err(e) => panic!("submit failed: {e:?}"),
        };
        d.memory().free(src);
        let other = buffer_with(d, &filled(0x5A));
        assert_eq!(hooks(d).open_gate(), Ok(()));
        wait(d, token);
        assert_eq!(read(d, &dst), ramp());
        assert_eq!(read(d, &other), filled(0x5A));
    });
}
