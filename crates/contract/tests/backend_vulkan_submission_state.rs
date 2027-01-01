//! Vulkan の device で、門で止めた投入に使ったバッファの解放の保留と、submit しない記録先の破棄を公開の口から照らす試験（TASK-334 のポインタ）。
//!
//! どの試験も device に触り、`#[ignore]` を付ける。どの試験も本体を別のスレッドで流し、上限の時間で打ち切る。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(all(
    not(target_arch = "wasm32"),
    feature = "backend-vulkan",
    feature = "fault-injection",
    feature = "native-blocking-wait"
))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{CompletionState, CompletionStateEx, ContractError};
use fandhe_silicon_core::execution::SubmitToken;
use fandhe_silicon_core::fault::FaultHooks;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// 試験のバッファの長さ。
const LEN: u64 = 64;

/// 完了を待つ繰り返しの上限。
const WAIT_LIMIT: Duration = Duration::from_secs(10);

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

/// 試験の入力の内容。
fn pattern() -> Vec<u8> {
    (0..LEN).map(|i| (i as u8) ^ 0xA5).collect()
}

/// `poll` が `Complete` を返すまで繰り返す。`Pending` 以外の状態と上限の超過は失敗とする。
fn poll_until_complete(device: &dyn Device, token: SubmitToken) {
    let start = Instant::now();
    loop {
        match device.queue().poll(token) {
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

// MEM-20
/// 門で止めたコピーの元を `free` した後、期限つきの `wait_blocking` が `Timeout` を返しても保留の数は変わらない。
#[test]
#[ignore = "requires a Vulkan device"]
fn a_timeout_keeps_the_freed_source_of_a_gated_copy_held() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let memory = d.memory();
        assert_eq!(memory.pending_release_count(), Some(0));
        let src = allocate(d);
        let dst = allocate(d);
        let token = submit_gated_copy(d, &src, &dst);
        memory.free(src);
        assert_eq!(memory.pending_release_count(), Some(1));
        assert_eq!(
            d.queue()
                .wait_blocking(token, Some(Duration::from_millis(100))),
            Err(ContractError::Timeout)
        );
        assert_eq!(memory.pending_release_count(), Some(1));
        // 門を開けて投入を終わらせ、`Drop` が止まったフェンスを待たないようにする。
        assert_eq!(hooks(d).open_gate(), Ok(()));
        assert_eq!(d.queue().wait_blocking(token, None), Ok(()));
    });
}

// MEM-20
/// 門を開けると `poll` が `Complete` を返し、回収の後に保留の数が 0 になり、コピーの先は元の内容になる。
#[test]
#[ignore = "requires a Vulkan device"]
fn the_gate_opening_completes_the_copy_and_the_count_drops_to_zero() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let memory = d.memory();
        assert_eq!(memory.pending_release_count(), Some(0));
        let src = allocate(d);
        let dst = allocate(d);
        let bytes = pattern();
        assert_eq!(memory.upload(&src, 0, &bytes), Ok(()));
        let token = submit_gated_copy(d, &src, &dst);
        memory.free(src);
        assert_eq!(memory.pending_release_count(), Some(1));
        assert_eq!(
            d.queue()
                .wait_blocking(token, Some(Duration::from_millis(100))),
            Err(ContractError::Timeout)
        );
        assert_eq!(memory.pending_release_count(), Some(1));
        assert_eq!(hooks(d).open_gate(), Ok(()));
        poll_until_complete(d, token);
        // 完了を見た後の `poll` は回収の点を決まって通る。
        assert_eq!(d.queue().poll(token), CompletionState::Complete);
        assert_eq!(memory.pending_release_count(), Some(0));
        assert_eq!(memory.download_blocking(&dst, 0, LEN), Ok(bytes));
        memory.free(dst);
        assert_eq!(memory.pending_release_count(), Some(0));
    });
}

/// `poll_ex` が `Complete` を返すまで繰り返す。`Pending` 以外の状態と上限の超過は失敗とする。
fn poll_ex_until_complete(device: &dyn Device, token: SubmitToken) {
    let start = Instant::now();
    loop {
        match device.queue().poll_ex(token) {
            CompletionStateEx::Complete => return,
            CompletionStateEx::Pending => {}
            other => panic!("unexpected state: {other:?}"),
        }
        assert!(
            start.elapsed() < WAIT_LIMIT,
            "submission did not complete in time"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

// MEM-22
/// 門で止めた 1 つの投入の 2 つのコピー元を `free` した後、`Timeout` の前後の `poll_ex` は `Pending` で保留の数も変わらない。完了の後に 0 になる。
#[test]
#[ignore = "requires a Vulkan device"]
fn poll_ex_keeps_sources_behind_a_gated_copy_held() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let memory = d.memory();
        let queue = d.queue();
        assert_eq!(memory.pending_release_count(), Some(0));
        let first_src = allocate(d);
        let first_dst = allocate(d);
        let second_src = allocate(d);
        let second_dst = allocate(d);
        let first = pattern();
        let second: Vec<u8> = first.iter().map(|b| !b).collect();
        assert_eq!(memory.upload(&first_src, 0, &first), Ok(()));
        assert_eq!(memory.upload(&second_src, 0, &second), Ok(()));
        assert_eq!(hooks(d).arm_gate(), Ok(()));
        let mut encoder = queue.create_encoder();
        assert_eq!(
            memory.copy_buffer_to_buffer(&mut encoder, &first_src, 0, &first_dst, 0, LEN),
            Ok(())
        );
        assert_eq!(
            memory.copy_buffer_to_buffer(&mut encoder, &second_src, 0, &second_dst, 0, LEN),
            Ok(())
        );
        let token = match queue.submit(encoder, &[]) {
            Ok(t) => t,
            Err(e) => panic!("submit failed: {e:?}"),
        };
        memory.free(first_src);
        memory.free(second_src);
        assert_eq!(memory.pending_release_count(), Some(2));
        assert_eq!(queue.poll_ex(token), CompletionStateEx::Pending);
        assert_eq!(memory.pending_release_count(), Some(2));
        assert_eq!(
            queue.wait_blocking(token, Some(Duration::from_millis(100))),
            Err(ContractError::Timeout)
        );
        assert_eq!(queue.poll_ex(token), CompletionStateEx::Pending);
        assert_eq!(memory.pending_release_count(), Some(2));
        assert_eq!(hooks(d).open_gate(), Ok(()));
        poll_ex_until_complete(d, token);
        // 完了を見た後の `poll_ex` は回収の点を決まって通る。
        assert_eq!(queue.poll_ex(token), CompletionStateEx::Complete);
        assert_eq!(memory.pending_release_count(), Some(0));
        assert_eq!(memory.download_blocking(&first_dst, 0, LEN), Ok(first));
        assert_eq!(memory.download_blocking(&second_dst, 0, LEN), Ok(second));
        memory.free(first_dst);
        memory.free(second_dst);
        assert_eq!(memory.pending_release_count(), Some(0));
    });
}

// MEM-25
/// コピーを記録して `submit` せずに破棄した記録先は通し番号を消費せず、その中だけのバッファは保留に入らない。
#[test]
#[ignore = "requires a Vulkan device"]
fn an_encoder_dropped_without_submit_leaves_the_sequence_unchanged() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let memory = d.memory();
        let queue = d.queue();
        assert_eq!(memory.pending_release_count(), Some(0));
        let first = match queue.submit(queue.create_encoder(), &[]) {
            Ok(t) => t,
            Err(e) => panic!("submit failed: {e:?}"),
        };
        let src = allocate(d);
        let dst = allocate(d);
        let mut encoder = queue.create_encoder();
        assert_eq!(
            memory.copy_buffer_to_buffer(&mut encoder, &src, 0, &dst, 0, LEN),
            Ok(())
        );
        drop(encoder);
        memory.free(src);
        assert_eq!(memory.pending_release_count(), Some(0));
        let second = match queue.submit(queue.create_encoder(), &[]) {
            Ok(t) => t,
            Err(e) => panic!("submit failed: {e:?}"),
        };
        assert_eq!(second.sequence, first.sequence + 1);
        assert_eq!(second.generation, first.generation);
        assert_eq!(queue.wait_blocking(second, None), Ok(()));
        memory.free(dst);
        assert_eq!(memory.pending_release_count(), Some(0));
    });
}
