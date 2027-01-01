//! feature `vulkan-shader-arith` を付けた Vulkan の device の作成が、公開の口の基本の経路を壊さないことの試験
//! （TASK-942 のポインタ）。どの試験も device に触るので `#[ignore]` を付ける。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{DeviceOwnership, DeviceProvider, DeviceRequest, Profile};
#[cfg(feature = "native-blocking-wait")]
use fandhe_silicon_core::memory::BufferUsage;
#[cfg(feature = "native-blocking-wait")]
use std::sync::mpsc;
#[cfg(feature = "native-blocking-wait")]
use std::time::Duration;

/// 試験 1 本の上限。
#[cfg(feature = "native-blocking-wait")]
const LIMIT: Duration = Duration::from_secs(30);

/// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
#[cfg(feature = "native-blocking-wait")]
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

/// 診断・確保・書き込み・読み戻し・解放の往復を 1 回流す。
fn round_trip(profile: Profile) {
    let device = match VulkanDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    };
    assert_eq!(device.backend(), BackendKind::Vulkan);
    let diagnostics = device.diagnostics();
    assert_eq!(diagnostics.backend_name, "vulkan");
    assert!(
        diagnostics.adapter_name.contains(" (vulkan api="),
        "{}",
        diagnostics.adapter_name
    );
    #[cfg(feature = "native-blocking-wait")]
    {
        let memory = device.memory();
        let len = 4097_u64;
        let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let handle = match memory.allocate(len, usage) {
            Ok(h) => h,
            Err(e) => panic!("allocate failed: {e:?}"),
        };
        let src: Vec<u8> = (0..len)
            .map(|i| u8::try_from(i % 251).unwrap_or(0) + 1)
            .collect();
        if let Err(e) = memory.upload(&handle, 0, &src) {
            panic!("upload failed: {e:?}");
        }
        match memory.download_blocking(&handle, 0, len) {
            Ok(bytes) => assert_eq!(bytes, src),
            Err(e) => panic!("download_blocking failed: {e:?}"),
        }
        memory.free(handle);
    }
}

#[test]
#[ignore = "requires a Vulkan device"]
fn compute_device_round_trips_with_shader_arith() {
    #[cfg(feature = "native-blocking-wait")]
    within(|| round_trip(Profile::ComputeOnly));
    #[cfg(not(feature = "native-blocking-wait"))]
    round_trip(Profile::ComputeOnly);
}

#[cfg(feature = "graphics")]
#[test]
#[ignore = "requires a Vulkan device"]
fn graphics_device_round_trips_with_shader_arith() {
    #[cfg(feature = "native-blocking-wait")]
    within(|| round_trip(Profile::Graphics));
    #[cfg(not(feature = "native-blocking-wait"))]
    round_trip(Profile::Graphics);
}
