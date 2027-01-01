//! Vulkan の device で、門で止めたコピーに使ったバッファの解放の保留の数を公開の口から照らす試験（TASK-332 のポインタ）。
//!
//! どの試験も device に触り、`#[ignore]` を付ける。どの試験も本体を別のスレッドで流し、上限の時間で打ち切る。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{CompletionState, ContractError};
use fandhe_silicon_core::execution::SubmitToken;
use fandhe_silicon_core::fault::FaultHooks;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// 完了を待つ繰り返しの上限。
const WAIT_LIMIT: Duration = Duration::from_secs(10);

/// 試験のバッファの長さ。
const LEN: u64 = 64;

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

/// `UPLOAD | DOWNLOAD` の `LEN` バイトのバッファを確保する。
fn allocate(device: &dyn Device) -> BufferHandle {
    match device
        .memory()
        .allocate(LEN, BufferUsage::UPLOAD | BufferUsage::DOWNLOAD)
    {
        Ok(h) => h,
        Err(e) => panic!("allocate failed: {e:?}"),
    }
}

/// 印の写しを返す。
fn copy_of(token: &SubmitToken) -> SubmitToken {
    SubmitToken::__backend_new(
        token.generation,
        token.sequence,
        token.__backend_device_id(),
    )
}

/// `poll` を 1 ms 間隔で繰り返し、`Complete` になるまで待つ。`WAIT_LIMIT` で失敗とする。
fn poll_until_complete(device: &dyn Device, token: &SubmitToken) {
    let start = Instant::now();
    loop {
        match device.queue().poll(copy_of(token)) {
            CompletionState::Complete => return,
            CompletionState::Pending => {}
            other => panic!("unexpected state: {other:?}"),
        }
        assert!(
            start.elapsed() < WAIT_LIMIT,
            "submission did not complete in time"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// 門を仕込み、`src` から `dst` へのコピーを記録して投入する。
fn submit_gated_copy(device: &dyn Device, src: &BufferHandle, dst: &BufferHandle) -> SubmitToken {
    assert_eq!(hooks(device).arm_gate(), Ok(()));
    let queue = device.queue();
    let mut encoder = queue.create_encoder();
    assert_eq!(
        device
            .memory()
            .copy_buffer_to_buffer(&mut encoder, src, 0, dst, 0, LEN),
        Ok(())
    );
    match queue.submit(encoder, &[]) {
        Ok(t) => t,
        Err(e) => panic!("submit failed: {e:?}"),
    }
}

/// 元の内容。
fn pattern() -> Vec<u8> {
    (0..LEN).map(|i| (i as u8) ^ 0xA5).collect()
}

// MEM-9
/// 門で止めたコピーの元を `free` すると数が 1 になり、門を開けて回収の点を通ると 0 になり、コピーの先は元の内容になる。
#[test]
#[ignore = "requires a Vulkan device"]
fn a_freed_copy_source_is_counted_until_the_gated_copy_completes() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let memory = d.memory();
        assert_eq!(memory.pending_release_count(), Some(0));
        let src = allocate(d);
        let dst = allocate(d);
        let unused = allocate(d);
        let bytes = pattern();
        assert_eq!(memory.upload(&src, 0, &bytes), Ok(()));
        let token = submit_gated_copy(d, &src, &dst);
        memory.free(unused);
        assert_eq!(memory.pending_release_count(), Some(0));
        memory.free(src);
        assert_eq!(memory.pending_release_count(), Some(1));
        assert_eq!(d.queue().poll(copy_of(&token)), CompletionState::Pending);
        assert_eq!(memory.pending_release_count(), Some(1));
        assert_eq!(hooks(d).open_gate(), Ok(()));
        poll_until_complete(d, &token);
        // `Complete` を見た後の空の投入（回収の点）の後に数を照らす。
        let queue = d.queue();
        if let Err(e) = queue.submit(queue.create_encoder(), &[]) {
            panic!("submit failed: {e:?}");
        }
        assert_eq!(memory.pending_release_count(), Some(0));
        assert_eq!(memory.download_blocking(&dst, 0, LEN), Ok(bytes));
        memory.free(dst);
        assert_eq!(memory.pending_release_count(), Some(0));
    });
}

/// `pending_release_count` を呼ぶだけでは回収しない。コピーの先の `download_blocking` が通った後も、回収の点を通るまで数は変わらない。
#[test]
#[ignore = "requires a Vulkan device"]
fn reading_the_count_does_not_release_held_buffers() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let memory = d.memory();
        let src = allocate(d);
        let dst = allocate(d);
        let bytes = pattern();
        assert_eq!(memory.upload(&src, 0, &bytes), Ok(()));
        let token = submit_gated_copy(d, &src, &dst);
        memory.free(src);
        assert_eq!(hooks(d).open_gate(), Ok(()));
        // 先の `download_blocking` は、投入が終わるまで使用中の `InvalidArgument` を返し、終われば内容を返す。回収の点ではない。
        let in_use =
            ContractError::InvalidArgument("buffer is in use by an unfinished submission".into());
        let start = Instant::now();
        let read = loop {
            match memory.download_blocking(&dst, 0, LEN) {
                Ok(read) => break read,
                Err(e) => assert_eq!(e, in_use),
            }
            assert!(
                start.elapsed() < WAIT_LIMIT,
                "submission did not complete in time"
            );
            std::thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(read, bytes);
        assert_eq!(memory.pending_release_count(), Some(1));
        assert_eq!(memory.pending_release_count(), Some(1));
        assert_eq!(d.queue().poll(copy_of(&token)), CompletionState::Complete);
        assert_eq!(memory.pending_release_count(), Some(0));
        memory.free(dst);
    });
}
