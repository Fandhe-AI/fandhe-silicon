//! Vulkan の device で、`on_complete` の通知の回数と値を公開の口から照らす試験（TASK-601 のポインタ）。
//!
//! どの試験も device に触り、`#[ignore]` を付ける。どの試験も本体を別のスレッドで流し、上限の時間で打ち切る。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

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
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// 完了を待つ繰り返しの上限。
const WAIT_LIMIT: Duration = Duration::from_secs(10);

/// 試験のバッファの長さ。
const LEN: u64 = 64;

/// 門が自動で開くより前に照らし終えたことを確かめるための経過の上限。
const WINDOW: Duration = Duration::from_millis(250);

/// 受けた状態と呼ばれたスレッドの記録。
type Seen = Arc<Mutex<Vec<(CompletionState, ThreadId)>>>;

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

/// 印の写しを返す。
fn copy_of(token: &SubmitToken) -> SubmitToken {
    SubmitToken::__backend_new(
        token.generation,
        token.sequence,
        token.__backend_device_id(),
    )
}

/// `poll` を 1 ms 間隔で繰り返し、`Complete` になるまで待つ。`WAIT_LIMIT` で失敗とする。
fn poll_until_complete(device: &dyn Device, token: &SubmitToken) {
    let start = Instant::now();
    loop {
        match device.queue().poll(copy_of(token)) {
            CompletionState::Complete => return,
            CompletionState::Pending => {}
            other => panic!("unexpected state: {other:?}"),
        }
        assert!(
            start.elapsed() < WAIT_LIMIT,
            "submission did not complete in time"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// 門を仕込み、コピーを記録して投入する。
fn submit_gated_copy(device: &dyn Device) -> SubmitToken {
    let src = allocate(device);
    let dst = allocate(device);
    assert_eq!(hooks(device).arm_gate(), Ok(()));
    let queue = device.queue();
    let mut encoder = queue.create_encoder();
    assert_eq!(
        device
            .memory()
            .copy_buffer_to_buffer(&mut encoder, &src, 0, &dst, 0, LEN),
        Ok(())
    );
    match queue.submit(encoder, &[]) {
        Ok(t) => t,
        Err(e) => panic!("submit failed: {e:?}"),
    }
}

/// 空の記録先を投入して印を返す。
fn submit_empty(device: &dyn Device) -> SubmitToken {
    let queue = device.queue();
    match queue.submit(queue.create_encoder(), &[]) {
        Ok(t) => t,
        Err(e) => panic!("submit failed: {e:?}"),
    }
}

/// 模擬のロストを起こす。
fn lose(device: &dyn Device) {
    assert_eq!(
        inject(
            device.fault_hooks(),
            HookFault::DeviceLost(DeviceLostReason::Unknown)
        ),
        Ok(())
    );
}

/// 受けた状態と呼ばれたスレッドを積む callback と、その記録を返す。
fn recorder() -> (Seen, Box<dyn FnOnce(CompletionState) + Send>) {
    let seen: Seen = Arc::new(Mutex::new(Vec::new()));
    let s = Arc::clone(&seen);
    let callback = Box::new(move |state| {
        s.lock().unwrap().push((state, std::thread::current().id()));
    });
    (seen, callback)
}

/// 受けた状態だけを取り出す。
fn states(seen: &Seen) -> Vec<CompletionState> {
    seen.lock().unwrap().iter().map(|(s, _)| *s).collect()
}

/// 記録した呼び出しのスレッドを取り出す。
fn threads(seen: &Seen) -> Vec<ThreadId> {
    seen.lock().unwrap().iter().map(|(_, t)| *t).collect()
}

/// 空の投入と `poll` を呼ぶ。通知の駆動を通す。
fn drive(device: &dyn Device) {
    let t = submit_empty(device);
    poll_until_complete(device, &t);
}

/// 回収済みの印は、登録の呼び出しの中で `Complete` を 1 回渡し、駆動を重ねても増えない。
#[test]
#[ignore = "requires a Vulkan device"]
fn a_reclaimed_token_calls_back_complete_once_inside_the_call() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let t = submit_empty(d);
        poll_until_complete(d, &t);
        let (seen, cb) = recorder();
        d.queue().on_complete(copy_of(&t), cb);
        assert_eq!(states(&seen), vec![CompletionState::Complete]);
        assert_eq!(threads(&seen), vec![std::thread::current().id()]);
        let _ = d.queue().poll(copy_of(&t));
        drive(d);
        assert_eq!(states(&seen).len(), 1);
    });
}

/// 別の device の印と払い出していない番号の印は、登録の呼び出しの中で `Lost` を 1 回渡し、通し番号を進めない。
#[test]
#[ignore = "requires a Vulkan device"]
fn foreign_and_unissued_tokens_call_back_lost_once_inside_the_call() {
    within(|| {
        let a = new_device();
        let b = new_device();
        let ta = submit_empty(a.as_ref());
        let tb = submit_empty(b.as_ref());
        poll_until_complete(b.as_ref(), &tb);
        let (seen_foreign, cb) = recorder();
        b.queue().on_complete(copy_of(&ta), cb);
        assert_eq!(states(&seen_foreign), vec![CompletionState::Lost]);
        let unissued =
            SubmitToken::__backend_new(tb.generation, tb.sequence + 1, tb.__backend_device_id());
        let (seen_unissued, cb) = recorder();
        b.queue().on_complete(unissued, cb);
        assert_eq!(states(&seen_unissued), vec![CompletionState::Lost]);
        let zero = SubmitToken::__backend_new(tb.generation, 0, tb.__backend_device_id());
        let (seen_zero, cb) = recorder();
        b.queue().on_complete(zero, cb);
        assert_eq!(states(&seen_zero), vec![CompletionState::Lost]);
        // 通し番号は、登録で進まず、次の投入で 1 だけ進む。
        let next = submit_empty(b.as_ref());
        assert_eq!(next.sequence, tb.sequence + 1);
        poll_until_complete(b.as_ref(), &next);
        drive(b.as_ref());
        assert_eq!(states(&seen_foreign).len(), 1);
        assert_eq!(states(&seen_unissued).len(), 1);
        assert_eq!(states(&seen_zero).len(), 1);
        poll_until_complete(a.as_ref(), &ta);
    });
}

/// 門で止めた投入への登録は、開けた後の `poll` の中で `Complete` をちょうど 1 回、その `poll` のスレッドで渡す。
#[test]
#[ignore = "requires a Vulkan device"]
fn a_gated_registration_calls_back_complete_once_from_the_driving_call() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let start = Instant::now();
        let t = submit_gated_copy(d);
        let (seen, cb) = recorder();
        d.queue().on_complete(copy_of(&t), cb);
        assert!(states(&seen).is_empty());
        assert!(start.elapsed() < WINDOW, "the gate may have opened itself");
        assert_eq!(hooks(d).open_gate(), Ok(()));
        poll_until_complete(d, &t);
        assert_eq!(states(&seen), vec![CompletionState::Complete]);
        assert_eq!(threads(&seen), vec![std::thread::current().id()]);
        let _ = d.queue().poll(copy_of(&t));
        drive(d);
        assert_eq!(states(&seen).len(), 1);
    });
}

/// 登録の後の模擬のロストは、登録に `Lost` を 1 回渡し、その後の駆動と破棄で増えない。
#[test]
#[ignore = "requires a Vulkan device"]
fn a_registration_gets_lost_once_when_the_device_is_lost_afterwards() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let start = Instant::now();
        let t = submit_gated_copy(d);
        let (seen, cb) = recorder();
        d.queue().on_complete(copy_of(&t), cb);
        assert!(states(&seen).is_empty());
        lose(d);
        assert_eq!(states(&seen), vec![CompletionState::Lost]);
        assert!(start.elapsed() < WINDOW, "the gate may have opened itself");
        assert_eq!(hooks(d).open_gate(), Ok(()));
        assert_eq!(d.queue().poll(copy_of(&t)), CompletionState::Lost);
        assert_eq!(
            d.queue().wait_blocking(copy_of(&t), None),
            Err(ContractError::DeviceLost {
                generation: d.generation()
            })
        );
        assert_eq!(states(&seen).len(), 1);
        drop(device);
        assert_eq!(states(&seen).len(), 1);
    });
}

/// ロストの前に `Complete` を受けた登録は、ロストの後の駆動と破棄で呼び直されない。
#[test]
#[ignore = "requires a Vulkan device"]
fn a_registration_that_got_complete_is_not_called_again_after_the_loss() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let t = submit_gated_copy(d);
        let (seen, cb) = recorder();
        d.queue().on_complete(copy_of(&t), cb);
        assert_eq!(hooks(d).open_gate(), Ok(()));
        poll_until_complete(d, &t);
        assert_eq!(states(&seen), vec![CompletionState::Complete]);
        lose(d);
        assert_eq!(d.queue().poll(copy_of(&t)), CompletionState::Lost);
        assert_eq!(
            d.queue().wait_blocking(copy_of(&t), None),
            Err(ContractError::DeviceLost {
                generation: d.generation()
            })
        );
        assert_eq!(states(&seen), vec![CompletionState::Complete]);
        drop(device);
        assert_eq!(states(&seen), vec![CompletionState::Complete]);
    });
}

/// ロストの後の登録は、回収済みの印も門で止めた印も、呼び出しの中で `Lost` を 1 回渡す。
#[test]
#[ignore = "requires a Vulkan device"]
fn registrations_after_the_loss_call_back_lost_once_inside_the_call() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let done = submit_empty(d);
        poll_until_complete(d, &done);
        let start = Instant::now();
        let gated = submit_gated_copy(d);
        lose(d);
        let (seen_done, cb) = recorder();
        d.queue().on_complete(copy_of(&done), cb);
        assert_eq!(states(&seen_done), vec![CompletionState::Lost]);
        let (seen_gated, cb) = recorder();
        d.queue().on_complete(copy_of(&gated), cb);
        assert_eq!(states(&seen_gated), vec![CompletionState::Lost]);
        assert!(start.elapsed() < WINDOW, "the gate may have opened itself");
        assert_eq!(hooks(d).open_gate(), Ok(()));
        let _ = d.queue().poll(copy_of(&gated));
        let _ = d.queue().wait_blocking(copy_of(&gated), None);
        assert_eq!(states(&seen_done).len(), 1);
        assert_eq!(states(&seen_gated).len(), 1);
    });
}
