//! Vulkan の device で `wait_blocking` を公開の口から照らす試験（TASK-600 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付ける。どの試験も本体を別のスレッドで流し、上限の時間で打ち切る。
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
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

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

/// 番号だけ替えた印を返す。
fn with_sequence(token: &SubmitToken, sequence: u64) -> SubmitToken {
    SubmitToken::__backend_new(token.generation, sequence, token.__backend_device_id())
}

fn submit_empty(device: &dyn Device) -> SubmitToken {
    let queue = device.queue();
    match queue.submit(queue.create_encoder(), &[]) {
        Ok(t) => t,
        Err(e) => panic!("submit failed: {e:?}"),
    }
}

/// 門で止めた投入は、期限つきの `wait_blocking` が `Timeout` を返し、`poll` は `Pending` のまま。門を開けると
/// 期限なしの `wait_blocking` が `Ok` を返し、`poll` は `Complete`。
#[test]
#[ignore = "requires a Vulkan device"]
fn a_gated_submission_times_out_and_completes_after_the_gate_opens() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let queue = d.queue();
        assert_eq!(hooks(d).arm_gate(), Ok(()));
        let token = submit_empty(d);
        assert_eq!(
            queue.wait_blocking(token, Some(Duration::from_millis(100))),
            Err(ContractError::Timeout)
        );
        assert_eq!(queue.poll(token), CompletionState::Pending);
        assert_eq!(hooks(d).open_gate(), Ok(()));
        assert_eq!(queue.wait_blocking(token, None), Ok(()));
        assert_eq!(queue.poll(token), CompletionState::Complete);
    });
}

// CMD-39
/// 完了を待った投入は、もう一度待っても `Ok` で、`poll` は `Complete`。
#[test]
#[ignore = "requires a Vulkan device"]
fn a_waited_submission_waits_ok_again_and_polls_complete() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let queue = d.queue();
        let token = submit_empty(d);
        assert_eq!(queue.wait_blocking(token, None), Ok(()));
        assert_eq!(queue.wait_blocking(token, Some(Duration::ZERO)), Ok(()));
        assert_eq!(queue.poll(token), CompletionState::Complete);
    });
}

/// 門の期限で開いた投入は、期限なしの `wait_blocking` が `Ok` を返す。
#[test]
#[ignore = "requires a Vulkan device"]
fn a_wait_without_a_limit_ends_when_the_gate_expires() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let queue = d.queue();
        assert_eq!(hooks(d).arm_gate(), Ok(()));
        let token = submit_empty(d);
        assert_eq!(queue.wait_blocking(token, None), Ok(()));
        assert_eq!(queue.poll(token), CompletionState::Complete);
    });
}

// CMD-82
/// 払い出していない番号（0 と最後の番号より大きいもの）は、期限によらず待たずに `InvalidArgument` を返す。
#[test]
#[ignore = "requires a Vulkan device"]
fn unissued_sequences_are_rejected_without_waiting() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let queue = d.queue();
        let token = submit_empty(d);
        assert_eq!(queue.wait_blocking(token, None), Ok(()));
        for sequence in [0, token.sequence + 1, u64::MAX] {
            for timeout in [None, Some(Duration::ZERO), Some(Duration::from_secs(5))] {
                let start = Instant::now();
                assert_eq!(
                    queue.wait_blocking(with_sequence(&token, sequence), timeout),
                    Err(ContractError::InvalidArgument(format!(
                        "wait_blocking: sequence {sequence} was not returned by submit on this device (last returned: {})",
                        token.sequence
                    ))),
                    "{sequence} {timeout:?}"
                );
                assert!(start.elapsed() < Duration::from_secs(1), "{sequence}");
            }
        }
    });
}

/// 別の device の印は `DeviceMismatch` を返し、自分の印の待ちは変わらない。
#[test]
#[ignore = "requires a Vulkan device"]
fn a_token_of_another_device_is_a_mismatch() {
    within(|| {
        let first = new_device();
        let second = new_device();
        let token = submit_empty(first.as_ref());
        assert_eq!(
            second.queue().wait_blocking(token, None),
            Err(ContractError::DeviceMismatch)
        );
        assert_eq!(first.queue().wait_blocking(token, None), Ok(()));
    });
}

/// 模擬のロストの後は、ロストの前の印も別の device の印も、呼んだ時点の世代の `DeviceLost` を返す。
#[test]
#[ignore = "requires a Vulkan device"]
fn tokens_after_a_simulated_loss_wait_device_lost() {
    within(|| {
        let device = new_device();
        let other = new_device();
        let d = device.as_ref();
        let queue = d.queue();
        let finished = submit_empty(d);
        assert_eq!(queue.wait_blocking(finished, None), Ok(()));
        assert_eq!(hooks(d).arm_gate(), Ok(()));
        let gated = submit_empty(d);
        let foreign = submit_empty(other.as_ref());
        assert_eq!(
            hooks(d).simulate_device_lost(DeviceLostReason::Unknown),
            Ok(())
        );
        let lost = Err(ContractError::DeviceLost {
            generation: d.generation(),
        });
        for token in [finished, gated, foreign] {
            assert_eq!(queue.wait_blocking(token, Some(Duration::ZERO)), lost);
            assert_eq!(queue.wait_blocking(token, None), lost);
        }
        assert_eq!(hooks(d).open_gate(), Ok(()));
        assert_eq!(queue.wait_blocking(gated, None), lost);
    });
}
