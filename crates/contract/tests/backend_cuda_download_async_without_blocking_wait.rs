//! CUDA の device で `native-blocking-wait` を無効にしたビルドの `download_async` を照らす試験（TASK-344 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付ける。
#![cfg(not(target_arch = "wasm32"))]
#![cfg(not(feature = "native-blocking-wait"))]

use fandhe_silicon_contract::backend_cuda::CudaDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use std::sync::{Arc, Mutex};

const LEN: u64 = 64;

type Received = Arc<Mutex<Vec<Result<Vec<u8>, ContractError>>>>;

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

fn allocate(device: &dyn Device) -> BufferHandle {
    match device
        .memory()
        .allocate(LEN, BufferUsage::UPLOAD | BufferUsage::DOWNLOAD)
    {
        Ok(h) => h,
        Err(e) => panic!("allocate failed: {e:?}"),
    }
}

/// 受け取りを 1 つ溜め、取り出して返す。個数が 1 でなければ失敗とする。
fn run_once(
    device: &dyn Device,
    buffer: &BufferHandle,
    offset: u64,
    len: u64,
) -> Result<Vec<u8>, ContractError> {
    let received: Received = Arc::new(Mutex::new(Vec::new()));
    let writer = Arc::clone(&received);
    device.memory().download_async(
        buffer,
        offset,
        len,
        Box::new(move |r| match writer.lock() {
            Ok(mut v) => v.push(r),
            Err(_) => panic!("the sink is poisoned"),
        }),
    );
    let mut got = match received.lock() {
        Ok(v) => v.clone(),
        Err(_) => panic!("the sink is poisoned"),
    };
    assert_eq!(got.len(), 1);
    got.remove(0)
}

// MEM-78
/// `native-blocking-wait` が無くても、戻った直後に 1 回、書いた値で呼ばれる。
#[test]
#[ignore = "requires a CUDA device"]
fn download_async_calls_back_once_without_native_blocking_wait() {
    let device = new_device();
    let d = device.as_ref();
    let buffer = allocate(d);
    let written: Vec<u8> = (0..LEN).map(|i| (i as u8) ^ 0x3C).collect();
    assert_eq!(d.memory().upload(&buffer, 0, &written), Ok(()));
    assert_eq!(run_once(d, &buffer, 0, LEN), Ok(written));
    d.memory().free(buffer);
}

// MEM-78
/// 範囲超過は `Unsupported` ではなく 1 回 `InvalidArgument`。
#[test]
#[ignore = "requires a CUDA device"]
fn download_async_beyond_the_length_gives_invalid_argument_without_native_blocking_wait() {
    let device = new_device();
    let d = device.as_ref();
    let buffer = allocate(d);
    assert!(matches!(
        run_once(d, &buffer, 1, LEN),
        Err(ContractError::InvalidArgument(_))
    ));
    d.memory().free(buffer);
}
