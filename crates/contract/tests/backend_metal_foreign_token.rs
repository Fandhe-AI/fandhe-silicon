//! Metal の背後実装で、別の device が返した `SubmitToken` を受け側の `poll`・`poll_ex`・`on_complete`・
//! `wait_blocking` に渡した結果の確認（TASK-353 のポインタ）。
//!
//! device に触るので `#[ignore]` を付け、`--ignored` を付けたときだけ走る。macOS 以外ではこのファイルは 0 件になる。

#![cfg(target_os = "macos")]

use std::sync::{Arc, Mutex};

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{CompletionState, CompletionStateEx, ContractError};
use fandhe_silicon_core::execution::SubmitToken;

fn new_device() -> Box<dyn Device> {
    match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

/// 空の記録先を投入して印を返す。
fn submit_empty(device: &dyn Device) -> SubmitToken {
    let queue = device.queue();
    queue.submit(queue.create_encoder(), &[]).expect("submit")
}

/// 試験の前提。`first` の自分の印 `own`（待ち済み）、`second` の自然な印 `natural`、
/// `own` と番号・世代が同じで device の識別子だけが `second` のものの印 `worst` を返す。
fn prepare() -> (
    Box<dyn Device>,
    Box<dyn Device>,
    SubmitToken,
    SubmitToken,
    SubmitToken,
) {
    let first = new_device();
    let second = new_device();
    let own = submit_empty(first.as_ref());
    let natural = submit_empty(second.as_ref());
    let worst =
        SubmitToken::__backend_new(own.generation, own.sequence, natural.__backend_device_id());
    assert_eq!(worst.sequence, own.sequence);
    assert_eq!(worst.generation, own.generation);
    assert_ne!(worst.__backend_device_id(), own.__backend_device_id());
    first.queue().wait_blocking(own, None).expect("wait own");
    (first, second, own, natural, worst)
}

// MEM-28
/// 別の device の印の `poll`・`poll_ex` は `Lost`。自分の待ち済みの印は `Complete` のまま。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn poll_and_poll_ex_report_lost_for_a_foreign_token_with_the_same_sequence() {
    let (first, _second, own, natural, worst) = prepare();
    let queue = first.queue();
    assert_eq!(queue.poll(own), CompletionState::Complete);
    assert_eq!(queue.poll(natural), CompletionState::Lost);
    assert_eq!(queue.poll(worst), CompletionState::Lost);
    assert_eq!(queue.poll_ex(natural), CompletionStateEx::Lost);
    assert_eq!(queue.poll_ex(worst), CompletionStateEx::Lost);
}

/// 別の device の印の `on_complete` は、呼び出しの中でコールバックに `Lost` を 1 回だけ渡す。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn on_complete_reports_lost_in_the_call_for_a_foreign_token() {
    let (first, _second, own, natural, worst) = prepare();
    let queue = first.queue();
    let seen_natural = Arc::new(Mutex::new(Vec::new()));
    let seen_worst = Arc::new(Mutex::new(Vec::new()));
    for (token, seen) in [(natural, &seen_natural), (worst, &seen_worst)] {
        let sink = Arc::clone(seen);
        queue.on_complete(
            token,
            Box::new(move |state| sink.lock().expect("lock").push(state)),
        );
        assert_eq!(*seen.lock().expect("lock"), vec![CompletionState::Lost]);
    }
    assert_eq!(queue.poll(own), CompletionState::Complete);
    assert_eq!(seen_natural.lock().expect("lock").len(), 1);
    assert_eq!(seen_worst.lock().expect("lock").len(), 1);
}

/// 別の device の印の `wait_blocking` は `DeviceMismatch`。持ち主の device では通る。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn wait_blocking_rejects_a_foreign_token_with_a_mismatch() {
    let (first, second, _own, natural, worst) = prepare();
    assert_eq!(
        first.queue().wait_blocking(natural, None),
        Err(ContractError::DeviceMismatch)
    );
    assert_eq!(
        first.queue().wait_blocking(worst, None),
        Err(ContractError::DeviceMismatch)
    );
    assert_eq!(second.queue().wait_blocking(natural, None), Ok(()));
}

/// 拒んだ別の device の印の後も、受け側の device の自分の印と通し番号は変わらない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_rejected_foreign_token_leaves_the_receiving_device_unchanged() {
    let (first, _second, own, natural, worst) = prepare();
    let queue = first.queue();
    for token in [natural, worst] {
        let _ = queue.poll(token);
        let _ = queue.poll_ex(token);
        queue.on_complete(token, Box::new(|_| {}));
        let _ = queue.wait_blocking(token, None);
    }
    assert_eq!(queue.poll(own), CompletionState::Complete);
    assert_eq!(queue.wait_blocking(own, None), Ok(()));
    assert_eq!(submit_empty(first.as_ref()).sequence, own.sequence + 1);
}
