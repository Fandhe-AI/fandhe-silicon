//! CUDA の device で `download_async` を公開の口から照らす試験（TASK-344 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付ける。どの試験も本体を別のスレッドで流し、上限の時間で打ち切る。
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_cuda::CudaDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, DeviceLostReason};
use fandhe_silicon_core::execution::SubmitToken;
use fandhe_silicon_core::fault::FaultHooks;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LEN: u64 = 64;

/// 門を閉じたまま確かめる部分の上限（門は勝手に開く期限より短く取る）。
const WINDOW: Duration = Duration::from_millis(250);

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// `download_async` の callback が受けた結果を溜める入れ物。
type Received = Arc<Mutex<Vec<Result<Vec<u8>, ContractError>>>>;

type Callback = Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>;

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

fn hooks(device: &dyn Device) -> &dyn FaultHooks {
    match device.fault_hooks() {
        Some(h) => h,
        None => panic!("the CUDA device has no fault hooks"),
    }
}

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

/// `src` から `dst` へのコピーを記録して投入する。
fn submit_copy(device: &dyn Device, src: &BufferHandle, dst: &BufferHandle) -> SubmitToken {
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

/// 受け取りを溜める入れ物と、それへ積む callback の組を返す。
fn sink() -> (Received, Callback) {
    let received: Received = Arc::new(Mutex::new(Vec::new()));
    let writer = Arc::clone(&received);
    let callback: Callback = Box::new(move |r| match writer.lock() {
        Ok(mut v) => v.push(r),
        Err(_) => panic!("the sink is poisoned"),
    });
    (received, callback)
}

fn count(received: &Received) -> usize {
    match received.lock() {
        Ok(v) => v.len(),
        Err(_) => panic!("the sink is poisoned"),
    }
}

fn bytes() -> Vec<u8> {
    (0..LEN).map(|i| (i as u8) ^ 0x5A).collect()
}

// MEM-6
/// 待つ投入が無ければ、戻った直後に 1 回、書いた値で呼ばれる。
#[test]
#[ignore = "requires a CUDA device"]
fn download_async_calls_back_once_with_the_written_bytes() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let memory = d.memory();
        let buffer = allocate(d);
        let written = bytes();
        assert_eq!(memory.upload(&buffer, 0, &written), Ok(()));
        let (received, callback) = sink();
        memory.download_async(&buffer, 0, LEN, callback);
        assert_eq!(count(&received), 1);
        assert_eq!(received.lock().unwrap()[0], Ok(written));
        memory.free(buffer);
    });
}

// MEM-6
/// 書き手が未完了の間は戻っても呼ばれず、門を開けて待つと 1 回だけ書き手の値で呼ばれる。
#[test]
#[ignore = "requires a CUDA device"]
fn download_async_returns_before_a_gated_writer_finishes_and_delivers_after_the_gate_opens() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let memory = d.memory();
        let queue = d.queue();
        let src = allocate(d);
        let dst = allocate(d);
        let written = bytes();
        assert_eq!(memory.upload(&src, 0, &written), Ok(()));
        assert_eq!(hooks(d).arm_gate(), Ok(()));
        let token = submit_copy(d, &src, &dst);
        let (received, callback) = sink();
        memory.download_async(&dst, 0, LEN, callback);
        assert_eq!(count(&received), 0);
        assert_eq!(hooks(d).open_gate(), Ok(()));
        assert_eq!(queue.wait_blocking(copy_of(&token), None), Ok(()));
        assert_eq!(count(&received), 1);
        assert_eq!(received.lock().unwrap()[0], Ok(written));
        let _ = queue.poll(copy_of(&token));
        assert_eq!(count(&received), 1);
        memory.free(src);
        memory.free(dst);
    });
}

// MEM-77
/// 範囲が確保長を超える・あふれるときは呼び出しの中で 1 回 `InvalidArgument`。ちょうどは `Ok`。
#[test]
#[ignore = "requires a CUDA device"]
fn download_async_beyond_the_length_calls_back_inside_the_call_with_invalid_argument() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let memory = d.memory();
        let buffer = allocate(d);
        for (offset, len) in [(1, LEN), (4, LEN), (1, u64::MAX), (4, u64::MAX - 3)] {
            let (received, callback) = sink();
            memory.download_async(&buffer, offset, len, callback);
            assert_eq!(count(&received), 1);
            assert!(matches!(
                received.lock().unwrap()[0],
                Err(ContractError::InvalidArgument(_))
            ));
        }
        let (received, callback) = sink();
        memory.download_async(&buffer, 0, LEN, callback);
        assert_eq!(count(&received), 1);
        assert!(received.lock().unwrap()[0].is_ok());
        memory.free(buffer);
    });
}

// MEM-77
/// 長さ 0 は書き手が未完了でも呼び出しの中で 1 回 `Ok(空)`。
#[test]
#[ignore = "requires a CUDA device"]
fn download_async_of_zero_length_calls_back_with_an_empty_vec() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let memory = d.memory();
        let queue = d.queue();
        let src = allocate(d);
        let dst = allocate(d);
        let (received, callback) = sink();
        memory.download_async(&dst, 0, 0, callback);
        assert_eq!(count(&received), 1);
        assert_eq!(received.lock().unwrap()[0], Ok(Vec::new()));
        assert_eq!(hooks(d).arm_gate(), Ok(()));
        let token = submit_copy(d, &src, &dst);
        let (gated, callback) = sink();
        memory.download_async(&dst, 0, 0, callback);
        assert_eq!(count(&gated), 1);
        assert_eq!(gated.lock().unwrap()[0], Ok(Vec::new()));
        assert_eq!(hooks(d).open_gate(), Ok(()));
        assert_eq!(queue.wait_blocking(copy_of(&token), None), Ok(()));
        assert_eq!(count(&gated), 1);
        memory.free(src);
        memory.free(dst);
    });
}

/// 記録先に `buffer` のクリアを記録して返す。
fn clear_encoder(
    device: &dyn Device,
    buffer: &BufferHandle,
) -> fandhe_silicon_core::execution::CommandEncoder {
    let mut encoder = device.queue().create_encoder();
    assert_eq!(
        device.memory().clear_buffer(&mut encoder, buffer, 0, LEN),
        Ok(())
    );
    encoder
}

// MEM-6
/// 読み戻しが待つ間は、そのバッファへの `upload` と記録先の投入は拒まれ、ほかのバッファ・別の読み戻しは拒まれない。
#[test]
#[ignore = "requires a CUDA device"]
fn upload_and_submit_are_rejected_while_a_read_back_waits() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let memory = d.memory();
        let queue = d.queue();
        let src = allocate(d);
        let dst = allocate(d);
        let other = allocate(d);
        let written = bytes();
        assert_eq!(memory.upload(&src, 0, &written), Ok(()));
        let started = Instant::now();
        assert_eq!(hooks(d).arm_gate(), Ok(()));
        let token = submit_copy(d, &src, &dst);
        let (first, callback) = sink();
        memory.download_async(&dst, 0, LEN, callback);
        assert_eq!(count(&first), 0);
        assert!(matches!(
            memory.upload(&dst, 0, &written),
            Err(ContractError::InvalidArgument(_))
        ));
        assert!(matches!(
            queue.submit(clear_encoder(d, &dst), &[]),
            Err(ContractError::InvalidArgument(_))
        ));
        let mut copy_into = queue.create_encoder();
        assert_eq!(
            memory.copy_buffer_to_buffer(&mut copy_into, &src, 0, &dst, 0, LEN),
            Ok(())
        );
        assert!(matches!(
            queue.submit_many(vec![copy_into], &[], &[]),
            Err(ContractError::InvalidArgument(_))
        ));
        assert!(queue.submit(clear_encoder(d, &other), &[]).is_ok());
        assert!(
            queue
                .submit_many(vec![clear_encoder(d, &other)], &[], &[])
                .is_ok()
        );
        let (second, callback) = sink();
        memory.download_async(&dst, 0, LEN, callback);
        assert_eq!(count(&second), 0);
        assert_eq!(count(&first), 0);
        assert!(started.elapsed() < WINDOW, "the window was exceeded");
        assert_eq!(hooks(d).open_gate(), Ok(()));
        assert_eq!(memory.upload(&other, 0, &written), Ok(()));
        assert_eq!(memory.download_blocking(&dst, 0, LEN), Ok(written.clone()));
        assert_eq!(count(&first), 0);
        assert_eq!(count(&second), 0);
        assert!(matches!(
            memory.upload(&dst, 0, &written),
            Err(ContractError::InvalidArgument(_))
        ));
        assert_eq!(queue.wait_blocking(copy_of(&token), None), Ok(()));
        assert_eq!(*first.lock().unwrap(), vec![Ok(written.clone())]);
        assert_eq!(*second.lock().unwrap(), vec![Ok(written)]);
        let _ = queue.poll(copy_of(&token));
        assert_eq!(count(&first), 1);
        assert_eq!(count(&second), 1);
        memory.free(src);
        memory.free(dst);
        memory.free(other);
    });
}

// MEM-6
/// 待ちの間の `free` は、callback を `free` の中で 1 回だけ `InvalidArgument` で呼び、後の駆動で増えない。
#[test]
#[ignore = "requires a CUDA device"]
fn free_during_the_wait_calls_back_once_with_invalid_argument() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let memory = d.memory();
        let queue = d.queue();
        let src = allocate(d);
        let dst = allocate(d);
        assert_eq!(hooks(d).arm_gate(), Ok(()));
        let token = submit_copy(d, &src, &dst);
        let (received, callback) = sink();
        memory.download_async(&dst, 0, LEN, callback);
        assert_eq!(count(&received), 0);
        memory.free(dst);
        assert_eq!(count(&received), 1);
        assert!(matches!(
            received.lock().unwrap()[0],
            Err(ContractError::InvalidArgument(_))
        ));
        assert_eq!(hooks(d).open_gate(), Ok(()));
        assert_eq!(queue.wait_blocking(copy_of(&token), None), Ok(()));
        assert_eq!(count(&received), 1);
        memory.free(src);
    });
}

// MEM-6
/// 模擬のロストは、待っている読み戻しへ新しい世代の `DeviceLost` を 1 回だけ渡す。
#[test]
#[ignore = "requires a CUDA device"]
fn a_simulated_loss_hands_device_lost_to_a_waiting_read_back_once() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let memory = d.memory();
        let queue = d.queue();
        let src = allocate(d);
        let dst = allocate(d);
        let before = d.generation();
        assert_eq!(hooks(d).arm_gate(), Ok(()));
        let token = submit_copy(d, &src, &dst);
        let (received, callback) = sink();
        memory.download_async(&dst, 0, LEN, callback);
        assert_eq!(count(&received), 0);
        assert_eq!(
            hooks(d).simulate_device_lost(DeviceLostReason::Unknown),
            Ok(())
        );
        let generation = d.generation();
        assert!(generation > before);
        assert_eq!(
            *received.lock().unwrap(),
            vec![Err(ContractError::DeviceLost { generation })]
        );
        let _ = queue.poll(copy_of(&token));
        assert_eq!(count(&received), 1);
        assert_eq!(hooks(d).open_gate(), Ok(()));
    });
}

// MEM-6
/// device の破棄は、待っている読み戻しへ `DeviceLost` を 1 回だけ渡す（門は破棄の中で開く）。
#[test]
#[ignore = "requires a CUDA device"]
fn destroying_the_device_hands_device_lost_to_a_waiting_read_back_once() {
    within(|| {
        let device = new_device();
        let (received, callback) = sink();
        let generation = {
            let d = device.as_ref();
            let src = allocate(d);
            let dst = allocate(d);
            assert_eq!(hooks(d).arm_gate(), Ok(()));
            let _token = submit_copy(d, &src, &dst);
            d.memory().download_async(&dst, 0, LEN, callback);
            assert_eq!(count(&received), 0);
            d.generation()
        };
        device.destroy();
        assert_eq!(
            *received.lock().unwrap(),
            vec![Err(ContractError::DeviceLost { generation })]
        );
    });
}

// MEM-6
/// 門が開いた後に device を落とすと、待っていた読み戻しは書いた値で 1 回だけ呼ばれる。
#[test]
#[ignore = "requires a CUDA device"]
fn dropping_the_device_after_the_gate_opens_hands_the_bytes_once() {
    within(|| {
        let device = new_device();
        let (received, callback) = sink();
        let written = bytes();
        {
            let d = device.as_ref();
            let src = allocate(d);
            let dst = allocate(d);
            assert_eq!(d.memory().upload(&src, 0, &written), Ok(()));
            assert_eq!(hooks(d).arm_gate(), Ok(()));
            let _token = submit_copy(d, &src, &dst);
            d.memory().download_async(&dst, 0, LEN, callback);
            assert_eq!(count(&received), 0);
            assert_eq!(hooks(d).open_gate(), Ok(()));
        }
        drop(device);
        assert_eq!(*received.lock().unwrap(), vec![Ok(written)]);
    });
}
