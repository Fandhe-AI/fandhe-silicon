//! Vulkan の device で、模擬のロストの後に門で止めたコピーのバッファを `free` したときの解放の保留と回収を公開の口から照らす試験（TASK-335 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付ける。どの試験も本体を別のスレッドで流し、上限の時間で打ち切る。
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
use fandhe_silicon_core::error::{CompletionState, ContractError, DeviceLostReason};
use fandhe_silicon_core::execution::SubmitToken;
use fandhe_silicon_core::fault::{FaultHooks, HookFault, inject};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// 回収を待つ繰り返しの上限。
const WAIT_LIMIT: Duration = Duration::from_secs(10);

/// 試験のバッファの長さ。
const LEN: u64 = 64;

/// 門の見張りが門を開ける期限の半分。これより前に読み終えれば、数は見張りの影響を受けない。
const WINDOW: Duration = Duration::from_millis(250);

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

fn lose(device: &dyn Device) {
    assert_eq!(
        inject(
            device.fault_hooks(),
            HookFault::DeviceLost(DeviceLostReason::Unknown)
        ),
        Ok(())
    );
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

/// ロストの後の `wait_blocking` を 1 ms 間隔で繰り返し、解放の保留の数が 0 になるまで待つ。
///
/// ロストの後の `wait_blocking` は、呼んだ時点の世代を載せた `DeviceLost` を返しつつ、完了した保留を回収する。
/// `WAIT_LIMIT` を過ぎたら失敗とする。
fn wait_until_released(device: &dyn Device, token: SubmitToken) {
    let start = Instant::now();
    loop {
        assert_eq!(
            device.queue().wait_blocking(token, None),
            Err(ContractError::DeviceLost {
                generation: device.generation()
            })
        );
        if device.memory().pending_release_count() == Some(0) {
            return;
        }
        assert!(
            start.elapsed() < WAIT_LIMIT,
            "pending releases were not reclaimed in time"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

// MEM-30
/// ロストの後に、門で止めたコピーのバッファを `free` しても panic せず、数は完了まで残り、門を開けて回収すると 0 になる。
#[test]
#[ignore = "requires a Vulkan device"]
fn a_buffer_freed_after_a_simulated_loss_is_held_until_the_gated_copy_completes() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let memory = d.memory();
        let src = allocate(d);
        let dst = allocate(d);
        let unused = allocate(d);
        assert_eq!(memory.upload(&src, 0, &pattern()), Ok(()));
        assert_eq!(memory.pending_release_count(), Some(0));
        let started = Instant::now();
        let token = submit_gated_copy(d, &src, &dst);
        lose(d);
        memory.free(unused);
        let after_unused = memory.pending_release_count();
        memory.free(src);
        let after_src = memory.pending_release_count();
        memory.free(dst);
        let after_dst = memory.pending_release_count();
        assert!(
            started.elapsed() < WINDOW,
            "the gate may have been opened by the watchdog"
        );
        assert_eq!(after_unused, Some(0));
        assert_eq!(after_src, Some(1));
        assert_eq!(after_dst, Some(2));
        assert_eq!(d.queue().poll(token), CompletionState::Lost);
        assert_eq!(memory.pending_release_count(), Some(2));
        assert_eq!(hooks(d).open_gate(), Ok(()));
        wait_until_released(d, token);
        assert_eq!(memory.pending_release_count(), Some(0));
    });
}

// MEM-30
/// ロストの後に、投入に使っていないバッファを `free` しても panic せず、数は増えない。
#[test]
#[ignore = "requires a Vulkan device"]
fn a_free_after_a_simulated_loss_of_an_idle_buffer_does_not_panic() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let idle = allocate(d);
        lose(d);
        d.memory().free(idle);
        assert_eq!(d.memory().pending_release_count(), Some(0));
    });
}
