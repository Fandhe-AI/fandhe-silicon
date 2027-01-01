//! Vulkan の `Shared` の device の試験（TASK-171 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付け、`--ignored` を付けたときだけ走る。
//! 読み戻しに `download_blocking` を使うので、feature `native-blocking-wait` を要る。描画の試験は feature `graphics`、門とロストの試験は feature `fault-injection` を付けたときだけ入る。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

use std::sync::mpsc;
use std::time::Duration;
#[cfg(feature = "fault-injection")]
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, NativeDeviceHandle, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(60);

/// 1 つの完了を待つ上限。
#[cfg(feature = "fault-injection")]
const WAIT_LIMIT: Duration = Duration::from_secs(10);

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

fn request(
    backend: BackendKind,
    profile: Profile,
    ownership: DeviceOwnership,
) -> Result<Box<dyn Device>, ContractError> {
    VulkanDeviceProvider::request(DeviceRequest {
        backend,
        profile,
        ownership,
    })
}

fn open(profile: Profile, ownership: DeviceOwnership) -> Box<dyn Device> {
    match request(BackendKind::Vulkan, profile, ownership) {
        Ok(device) => device,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

fn shared() -> Box<dyn Device> {
    open(Profile::ComputeOnly, DeviceOwnership::Shared)
}

fn usage() -> BufferUsage {
    BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
}

/// `ready` が真を返すまで繰り返し呼ぶ。`WAIT_LIMIT` を過ぎたら失敗とする。
#[cfg(feature = "fault-injection")]
fn wait_until(mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < WAIT_LIMIT, "not ready in time");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn read_back(device: &dyn Device, handle: &BufferHandle) -> Result<Vec<u8>, ContractError> {
    device.memory().download_blocking(handle, 0, handle.size())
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
#[ignore = "requires a Vulkan device"]
fn two_shared_requests_share_one_device_and_its_buffers() {
    within(|| {
        let (a, b) = (shared(), shared());
        assert_eq!(a.generation(), b.generation());
        assert_eq!(a.diagnostics(), b.diagnostics());
        assert!(std::ptr::eq(a.errors(), b.errors()));
        for (writer, reader, byte) in [(&a, &b, 3), (&b, &a, 7)] {
            assert_eq!(writer.backend(), BackendKind::Vulkan);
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
/// 片方を落としても `destroy` しても残りが使え、全部を手放した後の要求は新しい device になり、前のバッファを受けない。
#[test]
#[ignore = "requires a Vulkan device"]
fn the_rest_stay_usable_until_the_last_one_is_gone() {
    within(|| {
        for release in [drop::<Box<dyn Device>>, Device::destroy] {
            let (a, b) = (shared(), shared());
            let generation = b.generation();
            let old = filled(&*a, 9);
            release(a);
            assert_eq!(read_back(&*b, &old), Ok(vec![9; 16]));
            let more = filled(&*b, 4);
            b.memory().free(more);
            release(b);

            let next = shared();
            assert_ne!(next.generation(), generation);
            assert_eq!(
                next.memory().upload(&old, 0, &[0; 16]),
                Err(ContractError::DeviceMismatch)
            );
            let handle = filled(&*next, 5);
            assert_eq!(read_back(&*next, &handle), Ok(vec![5; 16]));
            release(next);
        }
    });
}

// DEV-17
/// 分け合う device が生きていても、検査で拒む要求は拒む。
#[test]
#[ignore = "requires a Vulkan device"]
fn a_live_shared_device_does_not_answer_a_rejected_request() {
    within(|| {
        let held = shared();
        for (backend, profile) in [
            (BackendKind::Metal, Profile::ComputeOnly),
            (BackendKind::Vulkan, Profile::CpuOnly),
        ] {
            assert!(matches!(
                request(backend, profile, DeviceOwnership::Shared).err(),
                Some(ContractError::InvalidCombination(_))
            ));
        }
        let native = NativeDeviceHandle::new(0_u8);
        assert!(matches!(
            request(
                BackendKind::Vulkan,
                Profile::ComputeOnly,
                DeviceOwnership::Imported { native }
            )
            .err(),
            Some(ContractError::Unsupported { .. })
        ));
        assert_eq!(shared().generation(), held.generation());
    });
}

// DEV-17
/// `ProductIndependent` とは分け合わず、間に作っても共有は続く。
#[test]
#[ignore = "requires a Vulkan device"]
fn shared_and_product_independent_devices_do_not_share() {
    within(|| {
        let a = shared();
        let independent = open(Profile::ComputeOnly, DeviceOwnership::ProductIndependent);
        let b = shared();
        assert_eq!(a.generation(), b.generation());
        assert_separate(&*a, &*independent);
        independent.destroy();
        let handle = filled(&*a, 8);
        assert_eq!(read_back(&*b, &handle), Ok(vec![8; 16]));
    });
}

// DEV-17
/// `profile` が違う `Shared` は別の device で、それぞれの中では分け合う。
#[cfg(feature = "graphics")]
#[test]
#[ignore = "requires a Vulkan device"]
fn shared_requests_with_different_profiles_get_different_devices() {
    within(|| {
        let graphics = || open(Profile::Graphics, DeviceOwnership::Shared);
        let (a, b) = (shared(), graphics());
        assert!(a.graphics().is_none());
        assert!(b.graphics().is_some());
        assert_separate(&*a, &*b);
        assert_eq!(shared().generation(), a.generation());
        assert_eq!(graphics().generation(), b.generation());
    });
}

// DEV-17
/// 別のスレッドの `Shared` は別の device で、そのスレッドの中では分け合う。
#[test]
#[ignore = "requires a Vulkan device"]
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
/// 片方が積んだ投入の途中でそれを落としても `destroy` しても、待たずに戻り、投入と完了の通知はもう片方で続く。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a Vulkan device"]
fn a_submission_goes_on_after_the_one_that_made_it_is_gone() {
    use fandhe_silicon_core::error::{CompletionState, CompletionStateEx};
    use fandhe_silicon_core::fault::{HookFault, inject};

    within(|| {
        for release in [drop::<Box<dyn Device>>, Device::destroy] {
            let (a, b) = (shared(), shared());
            let src = filled(&*a, 7);
            let dst = a.memory().allocate(16, usage()).expect("allocate");
            assert_eq!(inject(b.fault_hooks(), HookFault::ArmGate), Ok(()));
            let mut encoder = a.queue().create_encoder();
            assert_eq!(
                a.memory()
                    .copy_buffer_to_buffer(&mut encoder, &src, 0, &dst, 0, 16),
                Ok(())
            );
            let token = a.queue().submit(encoder, &[]).expect("submit");
            let seen = Arc::new(Mutex::new(Vec::new()));
            let sink = Arc::clone(&seen);
            a.queue().on_complete(
                token,
                Box::new(move |state| sink.lock().expect("the sink").push(state)),
            );

            release(a);
            assert_eq!(b.poll_device(), CompletionStateEx::Pending);
            assert!(seen.lock().expect("the sink").is_empty());
            assert!(matches!(
                b.memory().upload(&src, 0, &[0; 16]),
                Err(ContractError::InvalidArgument(_))
            ));

            assert_eq!(inject(b.fault_hooks(), HookFault::OpenGate), Ok(()));
            wait_until(|| b.poll_device() == CompletionStateEx::Complete);
            assert_eq!(
                *seen.lock().expect("the sink"),
                vec![CompletionState::Complete]
            );
            assert_eq!(read_back(&*b, &dst), Ok(vec![7; 16]));
            release(b);
        }
    });
}

// DEV-17
/// 片方のロストはもう片方にも見え、次の `Shared` の要求は新しい device になる。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a Vulkan device"]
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
        drop((a, b));
        let handle = filled(&*c, 6);
        assert_eq!(read_back(&*d, &handle), Ok(vec![6; 16]));
    });
}
