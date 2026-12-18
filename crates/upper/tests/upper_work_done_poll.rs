//! 上の層の `poll`・`poll_ex`・`on_submitted_work_done` が、契約の queue の操作をちょうど 1 回呼び、
//! 印と閉包をそのまま渡して結果を値のまま返すことの統合テスト（TASK-2397）。
//!
//! 呼び出しを記録する試験用の device を使う。

mod common;

use std::sync::{Arc, Mutex};

use common::{Call, Overrides, Recorder};
use fandhe_silicon_core::error::{CompletionState, CompletionStateEx};
use fandhe_silicon_upper::UpperDevice;

/// 記録から `Poll` と `OnComplete` の個数を数える。
fn count(calls: &[Call], want: &Call) -> usize {
    calls.iter().filter(|c| *c == want).count()
}

#[test]
fn poll_and_poll_ex_delegate_once_and_return_values_as_is() {
    let dev = Recorder::new(Overrides::default());
    let queue = UpperDevice::new(&dev).queue();
    let id = queue
        .submit(queue.create_command_encoder().finish())
        .expect("submit");

    let before = count(&dev.calls(), &Call::Poll);
    assert_eq!(queue.poll(id), CompletionState::Complete);
    assert_eq!(count(&dev.calls(), &Call::Poll), before + 1);

    // 契約の `poll_ex` の既定は `poll` を 1 回呼んで写す。
    let before = count(&dev.calls(), &Call::Poll);
    assert_eq!(queue.poll_ex(id), CompletionStateEx::Complete);
    assert_eq!(count(&dev.calls(), &Call::Poll), before + 1);
}

#[test]
fn poll_passes_token_through_so_foreign_token_is_lost() {
    let a = Recorder::new(Overrides::default());
    let b = Recorder::new(Overrides::default());
    let qa = UpperDevice::new(&a).queue();
    let qb = UpperDevice::new(&b).queue();
    let id_a = qa
        .submit(qa.create_command_encoder().finish())
        .expect("submit");

    // 別の device の queue へ渡した印は、そのまま渡るので Lost になる。
    assert_eq!(qb.poll(id_a), CompletionState::Lost);
    assert_eq!(qb.poll_ex(id_a), CompletionStateEx::Lost);
}

#[test]
fn on_submitted_work_done_delegates_once_and_passes_callback_through() {
    let dev = Recorder::new(Overrides::default());
    let queue = UpperDevice::new(&dev).queue();
    let id = queue
        .submit(queue.create_command_encoder().finish())
        .expect("submit");

    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    queue.on_submitted_work_done(
        id,
        Box::new(move |state: CompletionState| sink.lock().expect("lock").push(state)),
    );

    assert_eq!(count(&dev.calls(), &Call::OnComplete), 1);
    assert_eq!(*seen.lock().expect("lock"), vec![CompletionState::Complete]);
}
