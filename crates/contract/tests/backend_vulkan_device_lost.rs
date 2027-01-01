//! Vulkan の device で、模擬のロストの後の操作の拒否と、作り直した device での往復を公開の口から照らす試験（TASK-187 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付ける。どの試験も本体を別のスレッドで流し、上限の時間で打ち切る。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{
    CompletionState, CompletionStateEx, ContractError, DeviceLostReason,
};
use fandhe_silicon_core::execution::PipelineHandle;
use fandhe_silicon_core::fault::{HookFault, inject};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use std::sync::mpsc;
use std::time::Duration;

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// 試験のバッファの長さ。
const LEN: usize = 64;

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

fn lose(device: &dyn Device) {
    assert_eq!(
        inject(
            device.fault_hooks(),
            HookFault::DeviceLost(DeviceLostReason::Unknown)
        ),
        Ok(())
    );
}

fn usage() -> BufferUsage {
    BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
}

/// `usage()` の `LEN` バイトのバッファを確保し、`bytes` を書く。
fn buffer_with(device: &dyn Device, bytes: &[u8]) -> BufferHandle {
    let handle = match device.memory().allocate(LEN as u64, usage()) {
        Ok(h) => h,
        Err(e) => panic!("allocate failed: {e:?}"),
    };
    assert_eq!(device.memory().upload(&handle, 0, bytes), Ok(()));
    handle
}

/// 0, 1, 2, ... の `LEN` バイト。
fn ramp() -> Vec<u8> {
    (0..LEN).map(|i| i as u8).collect()
}

// DEV-141
/// ロストの後は、公開の口の確保・転送・記録・dispatch・投入・待ちが、呼んだ時点の世代を載せた `DeviceLost` を返し、
/// `poll`・`poll_ex` は `Lost` を返す。
#[test]
#[ignore = "requires a Vulkan device"]
fn public_operations_after_a_simulated_loss_return_device_lost() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let src = buffer_with(d, &ramp());
        let dst = buffer_with(d, &[0; LEN]);
        let token = match d.queue().submit(d.queue().create_encoder(), &[]) {
            Ok(t) => t,
            Err(e) => panic!("submit failed: {e:?}"),
        };
        assert_eq!(d.queue().wait_blocking(token, None), Ok(()));
        let mut encoder = d.queue().create_encoder();
        lose(d);
        let lost = Err(ContractError::DeviceLost {
            generation: d.generation(),
        });
        let memory = d.memory();
        let queue = d.queue();
        assert_eq!(memory.allocate(LEN as u64, usage()).map(|_| ()), lost);
        assert_eq!(memory.upload(&src, 0, &ramp()), lost);
        assert_eq!(
            memory.download_blocking(&src, 0, LEN as u64).map(|_| ()),
            lost
        );
        assert_eq!(
            memory.copy_buffer_to_buffer(&mut encoder, &src, 0, &dst, 0, LEN as u64),
            lost
        );
        assert_eq!(memory.clear_buffer(&mut encoder, &dst, 0, LEN as u64), lost);
        let pipeline = PipelineHandle::__backend_new(1, src.__backend_device_id());
        assert_eq!(
            queue.dispatch(&mut encoder, &pipeline, &[], [1, 1, 1]),
            lost
        );
        assert_eq!(queue.submit(encoder, &[]).map(|_| ()), lost);
        assert_eq!(
            queue
                .submit_many(vec![queue.create_encoder()], &[], &[])
                .map(|_| ()),
            lost
        );
        assert_eq!(queue.poll(token), CompletionState::Lost);
        assert_eq!(queue.poll_ex(token), CompletionStateEx::Lost);
        assert_eq!(queue.wait_blocking(token, None), lost);
    });
}

// DEV-147
/// ロストの後に request し直した device は、前の device より大きい世代を持ち、確保・upload・コピーの投入・
/// 読み戻しが通る。前の device は拒んだままでいる。
#[test]
#[ignore = "requires a Vulkan device"]
fn a_device_requested_again_after_a_simulated_loss_round_trips_a_copy() {
    within(|| {
        let old = new_device();
        lose(old.as_ref());
        let lost_generation = old.generation();
        let device = new_device();
        let d = device.as_ref();
        assert!(d.generation() > lost_generation);
        let src = buffer_with(d, &ramp());
        let dst = buffer_with(d, &[0xEE; LEN]);
        let mut encoder = d.queue().create_encoder();
        assert_eq!(
            d.memory()
                .copy_buffer_to_buffer(&mut encoder, &src, 0, &dst, 0, LEN as u64),
            Ok(())
        );
        let token = match d.queue().submit(encoder, &[]) {
            Ok(t) => t,
            Err(e) => panic!("submit failed: {e:?}"),
        };
        assert_eq!(d.queue().wait_blocking(token, None), Ok(()));
        assert_eq!(
            d.memory().download_blocking(&dst, 0, LEN as u64),
            Ok(ramp())
        );
        assert_eq!(
            old.memory().allocate(LEN as u64, usage()).map(|_| ()),
            Err(ContractError::DeviceLost {
                generation: lost_generation,
            })
        );
    });
}
