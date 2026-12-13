//! Metal の背後実装の `download_async` を公開の `Device` だけから照らす device の要る試験（TASK-318 のポインタ）。
//!
//! 公開の口（`MetalDeviceProvider::request`・`memory()`・`queue()`・`fault_hooks()`）だけを使う。
//! どの試験も device に触るので ignore の属性を付ける。macOS 以外では 0 件になる。
//! どの試験も本体を別のスレッドで流し、上限の時間を過ぎたら失敗とする。
//! `native-blocking-wait` 無しの組で流せる:
//! `cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection --test backend_metal_download_async -- --ignored`
//! 使用中のバッファの登録・配達・破棄の試験は `backend_metal.rs` の単体試験
//! `reads_and_writes_of_an_in_use_buffer_are_rejected_until_completion`・`free_of_a_buffer_with_a_waiting_read_cancels_it_once`
//! などにある。
#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{CompletionState, ContractError, DeviceLostReason};
use fandhe_silicon_core::execution::SubmitToken;
use fandhe_silicon_core::fault::{HookFault, inject};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MemoryOps};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// 駆動しながら配達を待つ上限。
const DRIVE_LIMIT: Duration = Duration::from_secs(10);

/// callback が受けた（呼んだスレッド, 結果）を呼ばれた順に溜める入れ物。
type Received = Arc<Mutex<Vec<(ThreadId, Result<Vec<u8>, ContractError>)>>>;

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
    let request = DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    };
    match MetalDeviceProvider::request(request) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

fn rw() -> BufferUsage {
    BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
}

/// 空の記録先を投入して印を返す。
fn submit_empty(device: &dyn Device) -> SubmitToken {
    let queue = device.queue();
    match queue.submit(queue.create_encoder(), &[]) {
        Ok(t) => t,
        Err(e) => panic!("submit failed: {e:?}"),
    }
}

/// `download_async` を呼び、callback が受けた値を溜める入れ物を返す。
fn register(memory: &dyn MemoryOps, handle: &BufferHandle, offset: u64, len: u64) -> Received {
    let received: Received = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&received);
    memory.download_async(
        handle,
        offset,
        len,
        Box::new(move |result| {
            sink.lock()
                .unwrap()
                .push((std::thread::current().id(), result));
        }),
    );
    received
}

/// 戻った時点で callback がちょうど 1 回呼ばれていることを確かめ、その結果を返す。
fn take_sync(received: &Received) -> Result<Vec<u8>, ContractError> {
    let mut guard = received.lock().unwrap();
    assert_eq!(guard.len(), 1, "callback count right after the call");
    let (thread, result) = guard.remove(0);
    assert_eq!(thread, std::thread::current().id());
    result
}

/// 同期の配達でも駆動の点での配達でも受けられる形。配達を `poll` で駆動しながら待ち、
/// 1 回だけ呼ばれたこと・呼んだスレッドで呼ばれたことを確かめて、その結果を返す。
fn receive_once(
    device: &dyn Device,
    handle: &BufferHandle,
    offset: u64,
    len: u64,
) -> Result<Vec<u8>, ContractError> {
    let token = submit_empty(device);
    let received = register(device.memory(), handle, offset, len);
    let started = Instant::now();
    while received.lock().unwrap().is_empty() {
        assert!(
            started.elapsed() < DRIVE_LIMIT,
            "no delivery in {DRIVE_LIMIT:?}"
        );
        let _ = device.queue().poll(token);
        std::thread::sleep(Duration::from_millis(1));
    }
    let _ = device.queue().poll(token);
    take_sync(&received)
}

fn is_invalid_argument(result: &Result<Vec<u8>, ContractError>) -> bool {
    matches!(result, Err(ContractError::InvalidArgument(_)))
}

// MEM-6
/// 書いた値と一致する内容を、全体と途中の読みのどちらも 1 回だけ受ける。呼んだスレッドで呼ばれ、後の駆動でも増えない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn download_async_delivers_the_written_bytes_once() {
    within(|| {
        let device = new_device();
        let device = device.as_ref();
        let memory = device.memory();
        let payload: Vec<u8> = (0..32_u8).collect();
        let handle = memory.allocate(32, rw()).expect("allocate");
        memory.upload(&handle, 0, &payload).expect("upload");

        let whole = register(memory, &handle, 0, 32);
        let part = register(memory, &handle, 8, 16);
        assert_eq!(take_sync(&whole), Ok(payload.clone()));
        assert_eq!(take_sync(&part), Ok(payload[8..24].to_vec()));

        let token = submit_empty(device);
        assert_ne!(device.queue().poll(token), CompletionState::Lost);
        assert!(whole.lock().unwrap().is_empty());
        assert!(part.lock().unwrap().is_empty());
        memory.free(handle);
    });
}

// MEM-77
/// 範囲を超える引数は、投入を作らずにその場で 1 回だけ `InvalidArgument` を受ける。後の読み書きは通る。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn download_async_out_of_range_calls_back_synchronously_once() {
    within(|| {
        let device = new_device();
        let device = device.as_ref();
        let memory = device.memory();
        let handle = memory.allocate(16, rw()).expect("allocate");

        let control_a = submit_empty(device);
        let control_b = submit_empty(device);
        let control_gap = control_b.sequence - control_a.sequence;

        let before = submit_empty(device);
        for (offset, len) in [(8, 9), (16, 1), (u64::MAX, 1), (1, u64::MAX)] {
            let received = register(memory, &handle, offset, len);
            assert!(
                is_invalid_argument(&take_sync(&received)),
                "({offset}, {len})"
            );
        }
        let after = submit_empty(device);
        assert_eq!(after.sequence - before.sequence, control_gap);

        let payload = vec![7_u8; 16];
        memory
            .upload(&handle, 0, &payload)
            .expect("upload after rejection");
        let received = register(memory, &handle, 0, 16);
        assert_eq!(take_sync(&received), Ok(payload));
        memory.free(handle);
    });
}

// MEM-77
/// 長さ 0 の読みは、その場で 1 回だけ空の列を受ける。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn download_async_of_zero_bytes_calls_back_once_with_an_empty_vec() {
    within(|| {
        let device = new_device();
        let memory = device.memory();
        let handle = memory.allocate(16, rw()).expect("allocate");
        for (offset, len) in [(0, 0), (16, 0)] {
            let received = register(memory, &handle, offset, len);
            assert_eq!(take_sync(&received), Ok(Vec::new()), "({offset}, {len})");
        }
        memory.free(handle);
    });
}

// MEM-77
/// ロストの後の読みは、その場で 1 回だけ `DeviceLost` を受ける。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn download_async_after_the_loss_calls_back_synchronously_with_device_lost() {
    within(|| {
        let device = new_device();
        let device = device.as_ref();
        let memory = device.memory();
        let handle = memory.allocate(16, rw()).expect("allocate");
        inject(
            device.fault_hooks(),
            HookFault::DeviceLost(DeviceLostReason::Unknown),
        )
        .expect("inject device lost");
        let generation = device.generation();
        let received = register(memory, &handle, 0, 16);
        assert_eq!(
            take_sync(&received),
            Err(ContractError::DeviceLost { generation })
        );
    });
}

// MEM-77
/// 呼び出し側は同期の配達でも駆動の点での配達でも受けられる。内容・範囲超え・長さ 0 を同じ受け方で受ける。
/// 使用中のバッファの駆動の点での配達は、`backend_metal.rs` の
/// `reads_and_writes_of_an_in_use_buffer_are_rejected_until_completion` が確かめる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn download_async_caller_handles_sync_and_async_delivery() {
    within(|| {
        let device = new_device();
        let device = device.as_ref();
        let memory = device.memory();
        let payload: Vec<u8> = (100..116_u8).collect();
        let handle = memory.allocate(16, rw()).expect("allocate");
        memory.upload(&handle, 0, &payload).expect("upload");

        assert_eq!(receive_once(device, &handle, 0, 16), Ok(payload));
        assert!(is_invalid_argument(&receive_once(device, &handle, 8, 9)));
        assert_eq!(receive_once(device, &handle, 4, 0), Ok(Vec::new()));
        memory.free(handle);
    });
}

// MEM-78
/// このファイルは `native-blocking-wait` を要さない。駆動は `poll` だけで、4 種の入力が同じ値になる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn download_async_behaves_the_same_without_native_blocking_wait() {
    within(|| {
        let device = new_device();
        let device = device.as_ref();
        let memory = device.memory();
        let payload: Vec<u8> = (1..=16_u8).collect();
        let handle = memory.allocate(16, rw()).expect("allocate");
        memory.upload(&handle, 0, &payload).expect("upload");

        assert_eq!(receive_once(device, &handle, 0, 16), Ok(payload));
        assert!(is_invalid_argument(&receive_once(device, &handle, 16, 1)));
        assert_eq!(receive_once(device, &handle, 0, 0), Ok(Vec::new()));

        inject(
            device.fault_hooks(),
            HookFault::DeviceLost(DeviceLostReason::Unknown),
        )
        .expect("inject device lost");
        let generation = device.generation();
        let received = register(memory, &handle, 0, 16);
        assert_eq!(
            take_sync(&received),
            Err(ContractError::DeviceLost { generation })
        );
    });
}
