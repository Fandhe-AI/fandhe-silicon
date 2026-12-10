//! CUDA の device で `gpu_timing` の 4 つの返しを公開の口から照らす試験（TASK-608 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付ける。どの試験も本体を別のスレッドで流し、上限の時間で打ち切る。
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_cuda::CudaDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::CompletionState;
use fandhe_silicon_core::execution::{GpuTiming, SubmitToken};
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

/// 印の写しを返す。
fn copy_of(token: &SubmitToken) -> SubmitToken {
    SubmitToken::__backend_new(
        token.generation,
        token.sequence,
        token.__backend_device_id(),
    )
}

fn submit_empty(device: &dyn Device) -> SubmitToken {
    match device.queue().submit(device.queue().create_encoder(), &[]) {
        Ok(t) => t,
        Err(e) => panic!("submit failed: {e:?}"),
    }
}

fn wait(device: &dyn Device, token: &SubmitToken) {
    assert_eq!(device.queue().wait_blocking(copy_of(token), None), Ok(()));
}

/// `poll` を 1 ms 間隔で繰り返し、`Complete` になるまで待つ。10 秒で失敗とする。
fn poll_until_complete(device: &dyn Device, token: &SubmitToken) {
    let start = Instant::now();
    loop {
        match device.queue().poll(copy_of(token)) {
            CompletionState::Complete => return,
            CompletionState::Pending => {}
            other => panic!("unexpected state: {other:?}"),
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "submission did not complete in time"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// `Available` の 2 値を取り出し、有限で終了が開始以上であることを確かめて返す。
fn available_span(timing: GpuTiming) -> (f64, f64) {
    match timing {
        GpuTiming::Available {
            start_seconds,
            end_seconds,
        } => {
            assert!(start_seconds.is_finite() && end_seconds.is_finite());
            assert!(start_seconds >= 0.0, "start is negative: {start_seconds}");
            assert!(end_seconds >= start_seconds, "end precedes start");
            (start_seconds, end_seconds)
        }
        other => panic!("expected Available, got {other:?}"),
    }
}

/// `wait_blocking(None)` の後は `Available` で、取得を繰り返しても同じ値を返す。
///
/// 時刻を残せるのは、待ちの冒頭で投入が投入済みの表に残っているときだけ。空の投入は直ちに完了し、
/// `submit` の末尾の回収で表から外れうるので、門で止めた投入を開けてから待つ（開けた後の待ちの前に回収は走らない）。
// CMD-49
#[test]
#[ignore = "requires a CUDA device"]
fn available_after_wait_blocking_is_read_only() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        assert_eq!(hooks(d).arm_gate(), Ok(()));
        let token = submit_empty(d);
        assert_eq!(hooks(d).open_gate(), Ok(()));
        wait(d, &token);
        let first = d.queue().gpu_timing(copy_of(&token));
        let (start, end) = available_span(first);
        println!("gpu_timing: start={start} end={end} seconds");
        assert_eq!(d.queue().gpu_timing(copy_of(&token)), first);
        assert_eq!(d.queue().gpu_timing(copy_of(&token)), first);
    });
}

/// 門を開けて投入を完了させ、少し待ってから `wait_blocking(None)` を呼んでも `Available`。
///
/// 待つ前に完了している経路を通す。開けてから待つまでの間に回収は走らないので、時刻は残る。
// CMD-49
#[test]
#[ignore = "requires a CUDA device"]
fn available_after_a_sleep_then_wait_blocking() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        assert_eq!(hooks(d).arm_gate(), Ok(()));
        let token = submit_empty(d);
        assert_eq!(hooks(d).open_gate(), Ok(()));
        std::thread::sleep(Duration::from_millis(50));
        wait(d, &token);
        available_span(d.queue().gpu_timing(copy_of(&token)));
    });
}

/// 門で止めている間の `gpu_timing` は `Pending` で、読んでも表は変わらず、後の待ちで時刻が残る。
// CMD-49
#[test]
#[ignore = "requires a CUDA device"]
fn pending_while_gated_is_not_changed_by_reading() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        assert_eq!(hooks(d).arm_gate(), Ok(()));
        let token = submit_empty(d);
        assert_eq!(d.queue().gpu_timing(copy_of(&token)), GpuTiming::Pending);
        assert_eq!(d.queue().gpu_timing(copy_of(&token)), GpuTiming::Pending);
        assert_eq!(hooks(d).open_gate(), Ok(()));
        wait(d, &token);
        available_span(d.queue().gpu_timing(copy_of(&token)));
    });
}

/// `poll` が回収した投入は `Reclaimed` で、その後に `wait_blocking(None)` を呼んでも時刻は残らない。
// CMD-49
#[test]
#[ignore = "requires a CUDA device"]
fn a_token_reclaimed_by_poll_stays_reclaimed() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let token = submit_empty(d);
        poll_until_complete(d, &token);
        assert_eq!(d.queue().gpu_timing(copy_of(&token)), GpuTiming::Reclaimed);
        wait(d, &token);
        assert_eq!(d.queue().gpu_timing(copy_of(&token)), GpuTiming::Reclaimed);
    });
}

/// `on_complete` の callback が `Complete` を受けた後も、時刻は残らず `Reclaimed`。`wait_blocking` は呼ばない。
// CMD-49
#[test]
#[ignore = "requires a CUDA device"]
fn reclaimed_after_on_complete_delivery() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let token = submit_empty(d);
        let (sender, receiver) = mpsc::channel();
        d.queue().on_complete(
            copy_of(&token),
            Box::new(move |state| {
                let _ = sender.send(state);
            }),
        );
        let start = Instant::now();
        let state = loop {
            let _ = d.queue().poll(copy_of(&token));
            match receiver.recv_timeout(Duration::from_millis(1)) {
                Ok(state) => break state,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    assert!(
                        start.elapsed() < Duration::from_secs(10),
                        "on_complete callback was not called in time"
                    );
                }
                Err(e) => panic!("receiver: {e:?}"),
            }
        };
        assert_eq!(state, CompletionState::Complete);
        assert_eq!(d.queue().gpu_timing(copy_of(&token)), GpuTiming::Reclaimed);
    });
}

/// 別 device の印と、払い出していない番号（0 と先の番号）は `Unavailable`。
// CMD-49
#[test]
#[ignore = "requires a CUDA device"]
fn foreign_and_unissued_tokens_are_unavailable() {
    within(|| {
        let first = new_device();
        let second = new_device();
        let foreign = submit_empty(first.as_ref());
        assert_eq!(
            second.queue().gpu_timing(copy_of(&foreign)),
            GpuTiming::Unavailable
        );
        wait(first.as_ref(), &foreign);
        let own = submit_empty(second.as_ref());
        wait(second.as_ref(), &own);
        for sequence in [0, own.sequence + 98] {
            let token =
                SubmitToken::__backend_new(own.generation, sequence, own.__backend_device_id());
            assert_eq!(second.queue().gpu_timing(token), GpuTiming::Unavailable);
        }
    });
}
