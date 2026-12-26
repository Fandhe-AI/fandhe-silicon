//! CUDA の `Shared` の device の試験（TASK-172 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付け、`--ignored` を付けたときだけ走る。
//! ロストの試験は feature `fault-injection` を付けたときだけ入る。
#![cfg(not(target_arch = "wasm32"))]

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cudarc::driver::CudaContext;
use fandhe_silicon_contract::backend_cuda::CudaDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, NativeDeviceHandle, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(60);

/// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
/// 表はスレッドごとなので、試験は互いの device を見ない。
fn within(body: impl FnOnce() + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        body();
        let _ = sender.send(());
    });
    if let Err(mpsc::RecvTimeoutError::Timeout) = receiver.recv_timeout(LIMIT) {
        panic!("the test body did not end within {LIMIT:?}");
    }
    if let Err(payload) = handle.join() {
        std::panic::resume_unwind(payload);
    }
}

fn open(ownership: DeviceOwnership) -> Box<dyn Device> {
    match CudaDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Cuda,
        profile: Profile::ComputeOnly,
        ownership,
    }) {
        Ok(device) => device,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

fn shared() -> Box<dyn Device> {
    open(DeviceOwnership::Shared)
}

fn usage() -> BufferUsage {
    BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
}

fn read_back(device: &dyn Device, handle: &BufferHandle) -> Result<Vec<u8>, ContractError> {
    let received = Arc::new(Mutex::new(None));
    let writer = Arc::clone(&received);
    device.memory().download_async(
        handle,
        0,
        handle.size(),
        Box::new(move |result| *writer.lock().expect("the sink") = Some(result)),
    );
    let result = received.lock().expect("the sink").take();
    result.expect("the callback ran")
}

/// 確保して `byte` で埋める。
fn filled(device: &dyn Device, byte: u8) -> BufferHandle {
    let handle = device.memory().allocate(16, usage()).expect("allocate");
    assert_eq!(device.memory().upload(&handle, 0, &[byte; 16]), Ok(()));
    handle
}

/// 世代が違い、互いのバッファを受けないこと。
fn assert_separate(a: &dyn Device, b: &dyn Device) {
    assert_ne!(a.generation(), b.generation());
    for (owner, other) in [(a, b), (b, a)] {
        let handle = owner.memory().allocate(16, usage()).expect("allocate");
        assert_eq!(
            other.memory().upload(&handle, 0, &[0; 16]),
            Err(ContractError::DeviceMismatch)
        );
    }
}

// DEV-17
/// 同じスレッドの 2 回の `Shared` は同じ device で、互いのバッファと `errors()` を分け合う。
#[test]
#[ignore = "requires a CUDA device"]
fn two_shared_requests_share_one_device_and_its_buffers() {
    within(|| {
        let (a, b) = (shared(), shared());
        assert_eq!(a.generation(), b.generation());
        assert_eq!(a.diagnostics(), b.diagnostics());
        assert!(std::ptr::eq(a.errors(), b.errors()));
        for (writer, reader, byte) in [(&a, &b, 3), (&b, &a, 7)] {
            assert_eq!(writer.backend(), BackendKind::Cuda);
            assert!(matches!(writer.ownership(), DeviceOwnership::Shared));
            let handle = filled(&**writer, byte);
            assert_eq!(read_back(&**reader, &handle), Ok(vec![byte; 16]));
            reader.memory().free(handle);
        }
        a.destroy();
        b.destroy();
    });
}

// DEV-17
/// 片方を落としても `destroy` しても残りが使え、全部を手放した後の要求は新しい device になる。
#[test]
#[ignore = "requires a CUDA device"]
fn the_rest_stay_usable_until_the_last_one_is_gone() {
    within(|| {
        for release in [drop::<Box<dyn Device>>, Device::destroy] {
            let (a, b) = (shared(), shared());
            let generation = b.generation();
            let handle = filled(&*a, 9);
            release(a);
            assert_eq!(read_back(&*b, &handle), Ok(vec![9; 16]));
            let more = filled(&*b, 4);
            b.memory().free(more);
            release(b);

            let next = shared();
            assert_ne!(next.generation(), generation);
            let handle = filled(&*next, 5);
            assert_eq!(read_back(&*next, &handle), Ok(vec![5; 16]));
            release(next);
        }
    });
}

// DEV-17
/// 分け合う device が生きていても、背後実装の合わない `Shared` の要求は拒む。
#[test]
#[ignore = "requires a CUDA device"]
fn a_live_shared_device_does_not_answer_a_mismatched_request() {
    within(|| {
        let held = shared();
        let refused = CudaDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Metal,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::Shared,
        });
        assert!(matches!(
            refused.err(),
            Some(ContractError::InvalidCombination(_))
        ));
        assert_eq!(shared().generation(), held.generation());
    });
}

// DEV-17
/// `ProductIndependent` とも、同じ GPU の context を渡した `Imported` とも分け合わず、間に作っても共有は続く。
#[test]
#[ignore = "requires a CUDA device"]
fn shared_devices_stay_apart_from_the_other_ownerships() {
    within(|| {
        let a = shared();
        let independent = open(DeviceOwnership::ProductIndependent);
        let given = CudaContext::new(0).expect("the context of device 0");
        let imported = open(DeviceOwnership::Imported {
            native: NativeDeviceHandle::new(Arc::clone(&given)),
        });
        let b = shared();
        assert_eq!(a.generation(), b.generation());
        assert_separate(&*a, &*independent);
        assert_separate(&*a, &*imported);
        for device in [a, b, independent, imported] {
            device.destroy();
        }
        assert_eq!(Arc::strong_count(&given), 1);
    });
}

// DEV-17
/// 別のスレッドの `Shared` は別の device で、そのスレッドの中では分け合う。
#[test]
#[ignore = "requires a CUDA device"]
fn another_thread_shares_its_own_device() {
    within(|| {
        let here = shared();
        let (first, second) = std::thread::spawn(|| {
            let (a, b) = (shared(), shared());
            (a.generation(), b.generation())
        })
        .join()
        .expect("the other thread");
        assert_eq!(first, second);
        assert_ne!(first, here.generation());
        assert_eq!(shared().generation(), here.generation());
    });
}

// DEV-17
/// 片方のロストはもう片方にも見え、次の `Shared` の要求は新しい device になる。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a CUDA device"]
fn a_lost_shared_device_is_not_given_again() {
    use fandhe_silicon_core::error::DeviceLostReason;
    use fandhe_silicon_core::fault::{HookFault, inject};

    within(|| {
        let (a, b) = (shared(), shared());
        let loss = HookFault::DeviceLost(DeviceLostReason::Unknown);
        assert_eq!(inject(a.fault_hooks(), loss), Ok(()));
        assert_eq!(
            b.memory().allocate(16, usage()).err(),
            Some(ContractError::DeviceLost {
                generation: b.generation()
            })
        );
        let (c, d) = (shared(), shared());
        assert_eq!(c.generation(), d.generation());
        assert_ne!(c.generation(), a.generation());
        let handle = filled(&*c, 6);
        assert_eq!(read_back(&*d, &handle), Ok(vec![6; 16]));
    });
}
