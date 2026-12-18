//! 上の層の完了通知と完了状態の問合せが、下-1 の印・閉包・値をそのまま受け渡すことの統合テスト（TASK-2397）。
//!
//! 呼び出しを記録し、故障の筋書きを差し込める試験用の device を使う。期待はリテラルか、
//! 同じ筋書きの別の device へ下-1 の口を直接呼んだ値で作る。

mod common;

use std::sync::{Arc, Mutex};

use common::{Call, Overrides, Recorder};
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::error::{CompletionState, CompletionStateEx};
use fandhe_silicon_core::execution::SubmitToken;
use fandhe_silicon_core::fault::decorator::FaultScript;
use fandhe_silicon_upper::{Queue, UpperDevice};

/// 記録の中の `Submit` の印を、投入の順に取り出す。
fn tokens(calls: &[Call]) -> Vec<SubmitToken> {
    calls
        .iter()
        .filter_map(|c| match c {
            Call::Submit { token, .. } => *token,
            _ => None,
        })
        .collect()
}

/// 試験の筋書きの一覧。
fn scripts() -> Vec<FaultScript> {
    vec![
        FaultScript::PassThrough,
        FaultScript::CompletionUnknown,
        FaultScript::RuntimeError {
            backend: BackendKind::Metal,
            detail: "scripted".to_string(),
        },
    ]
}

fn with_script(script: FaultScript) -> Recorder {
    Recorder::new(Overrides {
        script,
        ..Overrides::default()
    })
}

/// 下-1 の口へ直接 1 件投入し、その印を返す。
fn direct_submit(dev: &Recorder) -> SubmitToken {
    let q = dev.queue();
    q.submit(q.create_encoder(), &[]).expect("submit")
}

fn submit_upper(queue: &Queue<'_>) -> fandhe_silicon_upper::SubmitId {
    queue
        .submit(queue.create_command_encoder().finish())
        .expect("submit")
}

// UPPER-70
#[test]
fn work_done_maps_to_on_complete_once() {
    let dev = Recorder::new(Overrides::default());
    let queue = UpperDevice::new(&dev).queue();
    let id = submit_upper(&queue);

    let before = dev.calls();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    queue.on_submitted_work_done(
        id,
        Box::new(move |s: CompletionState| sink.lock().expect("lock").push(s)),
    );
    let after = dev.calls();

    assert_eq!(after[before.len()..], [Call::OnComplete]);
    // 投入の印がそのまま渡るので、同じ device では Lost にならない。
    assert_eq!(*seen.lock().expect("lock"), vec![CompletionState::Complete]);
}

// UPPER-84
#[test]
fn work_done_passes_lost_as_is() {
    let a = Recorder::new(Overrides::default());
    let b = Recorder::new(Overrides::default());
    let qa = UpperDevice::new(&a).queue();
    let qb = UpperDevice::new(&b).queue();
    let id_a = submit_upper(&qa);

    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    qb.on_submitted_work_done(
        id_a,
        Box::new(move |s: CompletionState| sink.lock().expect("lock").push(s)),
    );

    assert_eq!(*seen.lock().expect("lock"), vec![CompletionState::Lost]);
}

// UPPER-70
#[test]
fn work_done_keeps_no_token() {
    let dev = Recorder::new(Overrides::default());
    let upper = UpperDevice::new(&dev);
    let queue = upper.queue();
    let first = submit_upper(&queue);
    let _second = submit_upper(&queue);
    let t1 = tokens(&dev.calls())[0];

    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    queue.on_submitted_work_done(
        first,
        Box::new(move |s: CompletionState| sink.lock().expect("lock").push(s)),
    );

    let direct = dev.queue().poll(t1);
    assert_eq!(*seen.lock().expect("lock"), vec![direct]);

    let want = std::mem::size_of::<&'static dyn Device>();
    assert_eq!(std::mem::size_of::<UpperDevice<'static>>(), want);
    assert_eq!(std::mem::size_of::<Queue<'static>>(), want);
}

// UPPER-83
#[test]
fn poll_values_pass_through() {
    for script in scripts() {
        let up_dev = with_script(script.clone());
        let direct_dev = with_script(script.clone());
        let queue = UpperDevice::new(&up_dev).queue();
        let id = submit_upper(&queue);
        let t = direct_submit(&direct_dev);

        let got = queue.poll(id);
        let got_ex = queue.poll_ex(id);
        assert_eq!(got, direct_dev.queue().poll(t), "{script:?}");
        assert_eq!(got_ex, direct_dev.queue().poll_ex(t), "{script:?}");

        match script {
            FaultScript::PassThrough => {
                assert_eq!(got, CompletionState::Complete);
                assert_eq!(got_ex, CompletionStateEx::Complete);
            }
            FaultScript::CompletionUnknown => assert_eq!(got_ex, CompletionStateEx::Unknown),
            FaultScript::RuntimeError { .. } => {
                assert_eq!(got_ex, CompletionStateEx::RuntimeError);
                assert_eq!(got, CompletionState::Lost);
            }
            _ => unreachable!("scripts() が返す筋書きだけを回す"),
        }
    }
}

// UPPER-83
#[test]
fn unknown_is_not_rounded() {
    let dev = with_script(FaultScript::CompletionUnknown);
    let queue = UpperDevice::new(&dev).queue();
    let id = submit_upper(&queue);

    let state = queue.poll_ex(id);
    assert_ne!(state, CompletionStateEx::Pending);
    assert_ne!(state, CompletionStateEx::Complete);
}

// UPPER-83
#[test]
fn poll_calls_once() {
    for script in scripts() {
        let up_dev = with_script(script.clone());
        let direct_dev = with_script(script.clone());
        let queue = UpperDevice::new(&up_dev).queue();
        let id = submit_upper(&queue);
        let t = direct_submit(&direct_dev);

        let n = up_dev.calls().len();
        queue.poll(id);
        let upper_poll = up_dev.calls()[n..].to_vec();
        let n = up_dev.calls().len();
        queue.poll_ex(id);
        let upper_poll_ex = up_dev.calls()[n..].to_vec();

        let n = direct_dev.calls().len();
        direct_dev.queue().poll(t);
        let direct_poll = direct_dev.calls()[n..].to_vec();
        let n = direct_dev.calls().len();
        direct_dev.queue().poll_ex(t);
        let direct_poll_ex = direct_dev.calls()[n..].to_vec();

        assert_eq!(upper_poll, [Call::Poll], "{script:?}");
        assert_eq!(upper_poll_ex, [Call::Poll], "{script:?}");
        assert_eq!(upper_poll, direct_poll, "{script:?}");
        assert_eq!(upper_poll_ex, direct_poll_ex, "{script:?}");
    }
}
