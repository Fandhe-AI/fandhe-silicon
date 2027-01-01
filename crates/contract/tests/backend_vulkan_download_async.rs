//! Vulkan の device で `download_async` を公開の口から照らす試験（TASK-331 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付け、本体を別のスレッドで流して上限の時間で打ち切る。投入を未完了に
//! 保つには試験用の門（`fault-injection`）を使う。feature `native-blocking-wait` の有無の両方で同じ試験が走る。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{CompletionState, ContractError, DeviceLostReason};
use fandhe_silicon_core::execution::SubmitToken;
use fandhe_silicon_core::fault::FaultHooks;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// 完了を待つ繰り返しの上限。
const WAIT_LIMIT: Duration = Duration::from_secs(10);

/// 試験のバッファの長さ。
const LEN: u64 = 64;

const PENDING_READ: &str = "buffer has a download_async read waiting for delivery";

type Received = Arc<Mutex<Vec<Result<Vec<u8>, ContractError>>>>;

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

fn allocate_with(device: &dyn Device, usage: BufferUsage) -> BufferHandle {
    match device.memory().allocate(LEN, usage) {
        Ok(h) => h,
        Err(e) => panic!("allocate failed: {e:?}"),
    }
}

fn allocate(device: &dyn Device) -> BufferHandle {
    allocate_with(device, BufferUsage::UPLOAD | BufferUsage::DOWNLOAD)
}

/// 0 でない値が並ぶ `LEN` バイトの列。
fn pattern() -> Vec<u8> {
    (1..=64).collect()
}

/// パターンを書いた元と、全バイトが 0 の先。
fn source_and_destination(device: &dyn Device) -> (BufferHandle, BufferHandle) {
    let (src, dst) = (allocate(device), allocate(device));
    assert_eq!(device.memory().upload(&src, 0, &pattern()), Ok(()));
    (src, dst)
}

/// `download_async` を呼び、結果を溜める入れ物を返す。
fn request(device: &dyn Device, buffer: &BufferHandle, offset: u64, len: u64) -> Received {
    let received = Received::default();
    let writer = Arc::clone(&received);
    device.memory().download_async(
        buffer,
        offset,
        len,
        Box::new(move |result| match writer.lock() {
            Ok(mut v) => v.push(result),
            Err(_) => panic!("the sink is poisoned"),
        }),
    );
    received
}

fn got(received: &Received) -> Vec<Result<Vec<u8>, ContractError>> {
    match received.lock() {
        Ok(v) => v.clone(),
        Err(_) => panic!("the sink is poisoned"),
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

/// `poll` を 1 ms 間隔で繰り返し、`Complete` になるまで待つ。`WAIT_LIMIT` で失敗とする。
fn poll_until_complete(device: &dyn Device, token: &SubmitToken) {
    let start = Instant::now();
    loop {
        let copy = SubmitToken::__backend_new(
            token.generation,
            token.sequence,
            token.__backend_device_id(),
        );
        match device.queue().poll(copy) {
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

/// 門を開け、投入が GPU で終わる時間だけ、device を呼ばずに待つ。
fn open_and_let_finish(device: &dyn Device) {
    assert_eq!(hooks(device).open_gate(), Ok(()));
    std::thread::sleep(Duration::from_millis(100));
}

fn pending_read() -> ContractError {
    ContractError::InvalidArgument(PENDING_READ.into())
}

// MEM-6
#[test]
#[ignore = "requires a Vulkan device"]
fn a_read_of_an_idle_buffer_is_delivered_inside_the_call_once() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let (src, _) = source_and_destination(d);
        assert_eq!(got(&request(d, &src, 0, LEN)), [Ok(pattern())]);
        assert_eq!(
            got(&request(d, &src, 8, 4)),
            [Ok(pattern()[8..12].to_vec())]
        );
    });
}

// MEM-77
#[test]
#[ignore = "requires a Vulkan device"]
fn rejections_and_an_empty_range_are_delivered_inside_the_call_once() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let buffer = allocate(d);
        for (offset, len) in [(0, LEN + 1), (LEN, 1), (u64::MAX, 1)] {
            let result = got(&request(d, &buffer, offset, len));
            assert!(
                matches!(result[..], [Err(ContractError::InvalidArgument(_))]),
                "offset={offset} len={len}: {result:?}"
            );
        }
        let no_download = allocate_with(d, BufferUsage::UPLOAD);
        let result = got(&request(d, &no_download, 0, 4));
        assert!(
            matches!(result[..], [Err(ContractError::InvalidArgument(_))]),
            "{result:?}"
        );
        assert_eq!(got(&request(d, &buffer, LEN, 0)), [Ok(Vec::new())]);
        let other = new_device();
        assert_eq!(
            got(&request(other.as_ref(), &buffer, 0, 4)),
            [Err(ContractError::DeviceMismatch)]
        );
    });
}

// MEM-6
#[test]
#[ignore = "requires a Vulkan device"]
fn a_read_waits_for_the_submission_and_refuses_writes_until_delivery() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let (src, dst) = source_and_destination(d);
        let token = submit_gated_copy(d, &src, &dst);
        let first = request(d, &dst, 0, LEN);
        let second = request(d, &dst, 0, 4);
        assert_eq!(got(&first), []);
        assert_eq!(got(&second), []);
        // 長さ 0 は、使用中のバッファでも投入を待たない。
        assert_eq!(got(&request(d, &dst, 0, 0)), [Ok(vec![])]);

        // 記録はできるが、投入は拒む。書き込み先でも読み元でも同じ。
        let queue = d.queue();
        let other = allocate(d);
        let mut writes = queue.create_encoder();
        assert_eq!(d.memory().clear_buffer(&mut writes, &dst, 0, LEN), Ok(()));
        let mut reads = queue.create_encoder();
        assert_eq!(
            d.memory()
                .copy_buffer_to_buffer(&mut reads, &dst, 0, &other, 0, LEN),
            Ok(())
        );
        for encoder in [writes, reads] {
            assert_eq!(queue.submit(encoder, &[]).map(|_| ()), Err(pending_read()));
        }
        let mut many = queue.create_encoder();
        assert_eq!(d.memory().clear_buffer(&mut many, &dst, 0, LEN), Ok(()));
        assert_eq!(
            queue.submit_many(vec![many], &[], &[]).map(|_| ()),
            Err(pending_read())
        );

        // 投入が GPU で終わっても、配達するまでは `upload` を拒む。
        open_and_let_finish(d);
        assert_eq!(d.memory().upload(&dst, 0, &[0; 4]), Err(pending_read()));
        assert_eq!(got(&first), []);

        poll_until_complete(d, &token);
        assert_eq!(got(&first), [Ok(pattern())]);
        assert_eq!(got(&second), [Ok(pattern()[..4].to_vec())]);
        assert_eq!(d.memory().upload(&dst, 0, &[0; 4]), Ok(()));
    });
}

#[test]
#[ignore = "requires a Vulkan device"]
fn allocate_delivers_a_finished_read() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let (src, dst) = source_and_destination(d);
        let _token = submit_gated_copy(d, &src, &dst);
        let received = request(d, &dst, 0, LEN);
        open_and_let_finish(d);
        assert_eq!(got(&received), []);
        let _other = allocate(d);
        assert_eq!(got(&received), [Ok(pattern())]);
    });
}

/// 終わった投入を待つ読み戻しを 1 つ作り、`call` の中で配達されることを照らす。
fn delivered_inside(device: &dyn Device, call: impl FnOnce(SubmitToken)) {
    let (src, dst) = source_and_destination(device);
    let token = submit_gated_copy(device, &src, &dst);
    let received = request(device, &dst, 0, LEN);
    open_and_let_finish(device);
    assert_eq!(got(&received), []);
    call(token);
    assert_eq!(got(&received), [Ok(pattern())]);
}

#[test]
#[ignore = "requires a Vulkan device"]
fn other_calls_deliver_a_finished_read() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let queue = d.queue();
        delivered_inside(d, |_| {
            let encoder = queue.create_encoder();
            assert!(queue.submit(encoder, &[]).is_ok());
        });
        delivered_inside(d, |_| {
            let encoder = queue.create_encoder();
            assert!(queue.submit_many(vec![encoder], &[], &[]).is_ok());
        });
        delivered_inside(d, |token| {
            let _ = queue.poll_ex(token);
        });
        delivered_inside(d, |token| queue.on_complete(token, Box::new(|_| {})));
        delivered_inside(d, |_| {
            let _ = d.poll_device();
        });
        #[cfg(feature = "native-blocking-wait")]
        delivered_inside(d, |token| {
            assert_eq!(queue.wait_blocking(token, Some(WAIT_LIMIT)), Ok(()));
        });
        #[cfg(feature = "native-blocking-wait")]
        delivered_inside(d, |_| {
            assert_eq!(d.wait_device(Some(WAIT_LIMIT)), Ok(()));
        });
    });
}

#[test]
#[ignore = "requires a Vulkan device"]
fn free_and_destroy_cancel_the_read_without_the_contents() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let cancelled = Err(ContractError::InvalidArgument(
            "download_async was cancelled because the buffer was freed".into(),
        ));
        let (src, freed) = source_and_destination(d);
        let destroyed = allocate(d);
        let token = submit_gated_copy(d, &src, &freed);
        let second = submit_gated_copy(d, &src, &destroyed);
        let by_free = request(d, &freed, 0, LEN);
        let by_destroy = request(d, &destroyed, 0, LEN);
        d.memory().free(freed);
        assert_eq!(got(&by_free), std::slice::from_ref(&cancelled));
        assert_eq!(got(&by_destroy), []);
        d.memory().destroy(destroyed);
        assert_eq!(got(&by_destroy), [cancelled]);
        assert_eq!(hooks(d).open_gate(), Ok(()));
        poll_until_complete(d, &token);
        poll_until_complete(d, &second);
        assert_eq!(got(&by_free).len(), 1);
        assert_eq!(got(&by_destroy).len(), 1);
    });
}

#[test]
#[ignore = "requires a Vulkan device"]
fn dropping_the_device_delivers_the_contents_once() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let (src, dst) = source_and_destination(d);
        let _token = submit_gated_copy(d, &src, &dst);
        let received = request(d, &dst, 0, LEN);
        assert_eq!(got(&received), []);
        drop(device);
        assert_eq!(got(&received), [Ok(pattern())]);
    });
}

#[test]
#[ignore = "requires a Vulkan device"]
fn destroying_the_device_delivers_device_lost_once() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let (src, dst) = source_and_destination(d);
        let _token = submit_gated_copy(d, &src, &dst);
        let received = request(d, &dst, 0, LEN);
        let generation = d.generation();
        device.destroy();
        assert_eq!(
            got(&received),
            [Err(ContractError::DeviceLost { generation })]
        );
    });
}

#[test]
#[ignore = "requires a Vulkan device"]
fn a_lost_device_delivers_device_lost_once() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let (src, dst) = source_and_destination(d);
        let _token = submit_gated_copy(d, &src, &dst);
        let received = request(d, &dst, 0, LEN);
        assert_eq!(
            hooks(d).simulate_device_lost(DeviceLostReason::Unknown),
            Ok(())
        );
        let lost = Err(ContractError::DeviceLost {
            generation: d.generation(),
        });
        assert_eq!(got(&received), std::slice::from_ref(&lost));
        assert_eq!(got(&request(d, &dst, 0, LEN)), [lost]);
        drop(device);
        assert_eq!(got(&received).len(), 1);
    });
}
