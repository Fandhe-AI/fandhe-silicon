//! CUDA の device で `download_async` を公開の口から照らす試験（TASK-344 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付ける。どの試験も本体を別のスレッドで流し、上限の時間で打ち切る。
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_cuda::CudaDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::SubmitToken;
use fandhe_silicon_core::fault::FaultHooks;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const LEN: u64 = 64;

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
        for (offset, len) in [(1, LEN), (1, u64::MAX)] {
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
