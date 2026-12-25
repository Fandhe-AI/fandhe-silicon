//! Metal の背後実装の device に実行時エラーの差し込みを仕込み、失敗にした投入の `wait_blocking`・`poll`・`poll_ex`・
//! `gpu_timing` を公開の `Device` から照らす試験（TASK-280・TASK-596 のポインタ）。
//!
//! どの試験も device に触るので ignore の属性を付ける。macOS 以外では 0 件になる。
//! どの試験も本体を別のスレッドで流し、上限の時間を過ぎたら失敗とする。
#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{CompletionState, CompletionStateEx, ContractError, FailureClass};
use fandhe_silicon_core::execution::{GpuTiming, SubmitToken};
use fandhe_silicon_core::fault::{HookFault, inject};
use fandhe_silicon_core::memory::BufferUsage;
use std::sync::mpsc;
use std::time::Duration;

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

fn compute_only() -> DeviceRequest {
    DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }
}

fn new_device() -> Box<dyn Device> {
    match MetalDeviceProvider::request(compute_only()) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

/// 空の記録先を投入して、投入の印を返す。
fn submit_empty(device: &dyn Device) -> SubmitToken {
    let queue = device.queue();
    match queue.submit(queue.create_encoder(), &[]) {
        Ok(t) => t,
        Err(e) => panic!("submit failed: {e:?}"),
    }
}

/// 次に確定する投入 1 件を、説明 `injected` の失敗にする仕込みを置く。
fn arm(device: &dyn Device) {
    arm_with(device, "injected");
}

/// 次に確定する投入 1 件を、説明 `detail` の失敗にする仕込みを置く。
fn arm_with(device: &dyn Device, detail: &str) {
    assert_eq!(
        inject(device.fault_hooks(), HookFault::RuntimeError(detail.into())),
        Ok(())
    );
}

/// 仕込みで失敗にした投入の `wait_blocking` が返す値。
fn injected_failure() -> ContractError {
    failure_with("injected")
}

/// 説明 `detail` の仕込みで失敗にした投入の `wait_blocking` が返す値。
fn failure_with(detail: &str) -> ContractError {
    ContractError::BackendFailure {
        op: "wait_blocking",
        backend: BackendKind::Metal,
        detail: detail.into(),
    }
}

// ERR-24 / ERR-28
/// 仕込みの後の投入は、`wait_blocking` が上限なし・ありのどちらでも説明つきの `BackendFailure`（種類は `Runtime`）、
/// `poll` が `Lost`、`poll_ex` が `RuntimeError`。別の投入で回収を進めた後も、同じ値を返す。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn an_armed_runtime_error_fails_the_next_submission_with_its_description() {
    within(|| {
        let device = new_device();
        let queue = device.queue();
        arm(device.as_ref());
        let failed = submit_empty(device.as_ref());

        assert_eq!(queue.wait_blocking(failed, None), Err(injected_failure()));
        let timed = queue.wait_blocking(failed, Some(LIMIT));
        assert_eq!(timed, Err(injected_failure()));
        assert_eq!(
            timed.as_ref().err().map(ContractError::failure_class),
            Some(FailureClass::Runtime)
        );
        assert_eq!(queue.poll(failed), CompletionState::Lost);
        assert_eq!(queue.poll_ex(failed), CompletionStateEx::RuntimeError);

        let next = submit_empty(device.as_ref());
        assert_eq!(queue.wait_blocking(next, None), Ok(()));
        assert_eq!(queue.poll_ex(next), CompletionStateEx::Complete);

        assert_eq!(queue.poll(failed), CompletionState::Lost);
        assert_eq!(queue.poll_ex(failed), CompletionStateEx::RuntimeError);
        assert_eq!(queue.wait_blocking(failed, None), Err(injected_failure()));
    });
}

// ERR-42
/// 失敗にした投入の後も device は失われない。世代は変わらず、確保・書き込み・読み戻しの往復が値を保ち、
/// 新しい投入は `Ok`・`Complete` で終わる（仕込みは 1 件で外れる）。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_device_keeps_working_after_the_injected_failure() {
    within(|| {
        let device = new_device();
        let queue = device.queue();
        let generation = device.generation();
        arm(device.as_ref());
        let failed = submit_empty(device.as_ref());
        assert_eq!(queue.wait_blocking(failed, None), Err(injected_failure()));

        let memory = device.memory();
        let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let payload: Vec<u8> = (1..=16).collect();
        let handle = memory.allocate(16, usage).expect("allocate");
        memory.upload(&handle, 0, &payload).expect("upload");
        let back = memory
            .download_blocking(&handle, 0, 16)
            .expect("download_blocking");
        assert!(back == payload, "the bytes did not round-trip");
        memory.free(handle);

        let next = submit_empty(device.as_ref());
        assert_eq!(queue.wait_blocking(next, None), Ok(()));
        assert_eq!(queue.poll_ex(next), CompletionStateEx::Complete);
        assert_eq!(queue.poll(next), CompletionState::Complete);
        assert_ne!(queue.poll_ex(next), CompletionStateEx::Lost);
        assert_eq!(device.generation(), generation);
    });
}

// ERR-29
/// 投入 A・仕込み・投入 B・投入 C の順では、B だけが失敗になる。A と C は `Ok`・`Complete` で、
/// B の失敗を観測した後も `Complete` のまま。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn only_the_armed_submission_fails_among_three() {
    within(|| {
        let device = new_device();
        let queue = device.queue();
        let a = submit_empty(device.as_ref());
        arm(device.as_ref());
        let b = submit_empty(device.as_ref());
        let c = submit_empty(device.as_ref());

        assert_eq!(queue.wait_blocking(a, None), Ok(()));
        assert_eq!(queue.wait_blocking(b, None), Err(injected_failure()));
        assert_eq!(queue.wait_blocking(c, None), Ok(()));

        for _ in 0..2 {
            assert_eq!(queue.poll_ex(a), CompletionStateEx::Complete);
            assert_eq!(queue.poll_ex(c), CompletionStateEx::Complete);
            assert_eq!(queue.poll(a), CompletionState::Complete);
            assert_eq!(queue.poll(c), CompletionState::Complete);
            assert_eq!(queue.poll_ex(b), CompletionStateEx::RuntimeError);
        }
    });
}

// MEM-23
/// 説明の違う仕込みで失敗にした 2 件と成功する 1 件を投入し、別の投入で回収を進めた後も、
/// 失敗の 2 件は `poll` が `Lost`・`poll_ex` が `RuntimeError`・`wait_blocking` が各自の説明の `BackendFailure` で、
/// 成功の 1 件は `Complete`・`Ok`。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn each_failed_submission_keeps_its_own_description_after_reclaim() {
    within(|| {
        let device = new_device();
        let queue = device.queue();
        arm_with(device.as_ref(), "first");
        let first = submit_empty(device.as_ref());
        arm_with(device.as_ref(), "second");
        let second = submit_empty(device.as_ref());
        let ok = submit_empty(device.as_ref());

        assert_eq!(queue.wait_blocking(first, None), Err(failure_with("first")));
        assert_eq!(
            queue.wait_blocking(second, None),
            Err(failure_with("second"))
        );
        assert_eq!(queue.wait_blocking(ok, None), Ok(()));

        let next = submit_empty(device.as_ref());
        assert_eq!(queue.wait_blocking(next, None), Ok(()));

        for _ in 0..2 {
            for (token, detail) in [(first, "first"), (second, "second")] {
                assert_eq!(queue.poll(token), CompletionState::Lost);
                assert_eq!(queue.poll_ex(token), CompletionStateEx::RuntimeError);
                assert_eq!(queue.wait_blocking(token, None), Err(failure_with(detail)));
            }
            assert_eq!(queue.poll(ok), CompletionState::Complete);
            assert_eq!(queue.poll_ex(ok), CompletionStateEx::Complete);
            assert_eq!(queue.wait_blocking(ok, None), Ok(()));
        }
    });
}

// TASK-596
/// 仕込みで失敗にした投入の `gpu_timing` は、終わった後・`wait_blocking` が失敗を返した後・別の投入で回収を進めた後の
/// どれでも `Unavailable`。次の投入の `gpu_timing` は `Available` で、終了が開始以上。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn gpu_timing_of_an_armed_failure_is_unavailable_and_the_next_submission_is_timed() {
    within(|| {
        let device = new_device();
        let queue = device.queue();
        arm(device.as_ref());
        let failed = submit_empty(device.as_ref());

        // `gpu_timing` は回収しないので、ここで見る値は回収の前のもの。終わらなければ `within` の上限で失敗する。
        let settled = loop {
            match queue.gpu_timing(failed) {
                GpuTiming::Pending => std::thread::sleep(Duration::from_millis(1)),
                other => break other,
            }
        };
        assert_eq!(settled, GpuTiming::Unavailable);

        assert_eq!(queue.wait_blocking(failed, None), Err(injected_failure()));
        assert_eq!(queue.gpu_timing(failed), GpuTiming::Unavailable);

        let next = submit_empty(device.as_ref());
        assert_eq!(queue.wait_blocking(next, None), Ok(()));
        let timing = queue.gpu_timing(next);
        assert!(
            matches!(
                timing,
                GpuTiming::Available { start_seconds, end_seconds } if end_seconds >= start_seconds
            ),
            "{timing:?}"
        );

        assert_eq!(queue.poll_ex(next), CompletionStateEx::Complete);
        assert_eq!(queue.wait_blocking(failed, None), Err(injected_failure()));
        assert_eq!(queue.gpu_timing(failed), GpuTiming::Unavailable);
        assert_eq!(queue.gpu_timing(next), timing);
    });
}
