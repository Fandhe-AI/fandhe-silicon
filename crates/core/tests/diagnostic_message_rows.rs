//! 診断メッセージの型・写し・本文の上限・口・保持・配送の部品を、公開のパスだけで確かめる
//! （TASK-1562 のポインタ）。
//!
//! スタブは部品を持ち、口の trait を委譲で実装する。期待値は実装の関数から作らずリテラルで書く。

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device_lost::{DeviceLostNotify, LostCallback};
use fandhe_silicon_core::diagnostic_message::{
    DiagnosticMessage, DiagnosticMessageCallback, DiagnosticMessageNotify, DiagnosticMessageRouter,
    LogKind, MESSAGE_BODY_LIMIT, MESSAGE_RETENTION_LIMIT, MessageSeverity, MessageSource,
    RetainedMessages,
};
use fandhe_silicon_core::error::{ContractError, DeviceLostReason};
use fandhe_silicon_core::error_scope::ErrorRouter;

/// 部品を持つだけの device に見立てたスタブ。
struct StubDevice {
    router: DiagnosticMessageRouter,
}

impl StubDevice {
    fn new() -> Self {
        Self {
            router: DiagnosticMessageRouter::new(),
        }
    }

    /// 基盤の呼び出しの中でメッセージを受ける形。
    fn foundation_call(&self, message: DiagnosticMessage) {
        self.router.deliver(message);
    }

    /// 基盤の呼び出しの中で、積んであった分だけを配る形。
    fn pending_call(&self) {
        self.router.deliver_pending();
    }

    /// 背後実装のスレッドから、積むだけの形。
    fn backend_thread_push(&self, message: DiagnosticMessage) {
        self.router.enqueue(message);
    }
}

impl DiagnosticMessageNotify for StubDevice {
    fn set_diagnostic_message_callback(&self, callback: DiagnosticMessageCallback) {
        self.router.set_diagnostic_message_callback(callback);
    }

    fn take_diagnostic_messages(&self) -> RetainedMessages {
        self.router.take_diagnostic_messages()
    }
}

type Seen = Arc<Mutex<Vec<DiagnosticMessage>>>;

const ALL_SEVERITIES: [MessageSeverity; 4] = [
    MessageSeverity::Info,
    MessageSeverity::Warning,
    MessageSeverity::Error,
    MessageSeverity::Fatal,
];

fn msg(severity: MessageSeverity, body: &str) -> DiagnosticMessage {
    DiagnosticMessage::from_foundation(severity, body)
}

fn info(index: usize) -> DiagnosticMessage {
    msg(MessageSeverity::Info, &format!("m{index}"))
}

/// 口の trait 越しに記録する関数を登録する。
fn register(notify: &dyn DiagnosticMessageNotify) -> Seen {
    let seen: Seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    notify.set_diagnostic_message_callback(Box::new(move |m| sink.lock().unwrap().push(m)));
    seen
}

fn bodies(messages: &[DiagnosticMessage]) -> Vec<String> {
    messages.iter().map(|m| m.body().to_string()).collect()
}

fn indexed(range: std::ops::Range<usize>) -> Vec<String> {
    range.map(|i| format!("m{i}")).collect()
}

fn assert_no_overflow(taken: &RetainedMessages) {
    for s in ALL_SEVERITIES {
        assert_eq!(taken.overflow_count(s), 0, "{s:?}");
    }
}

// ERR-79
#[test]
fn four_severities_reach_the_callback_in_order() {
    let dev = StubDevice::new();
    let seen = register(&dev);
    for (i, s) in ALL_SEVERITIES.into_iter().enumerate() {
        dev.foundation_call(msg(s, &format!("m{i}")));
    }
    let got = seen.lock().unwrap();
    assert_eq!(got.len(), 4);
    for (i, s) in ALL_SEVERITIES.into_iter().enumerate() {
        assert_eq!(got[i].severity(), s);
        assert_eq!(got[i].body(), format!("m{i}"));
    }
    let taken = dev.take_diagnostic_messages();
    assert!(taken.messages().is_empty());
    assert_no_overflow(&taken);
}

// ERR-79
#[test]
fn severities_sort_in_ascending_order() {
    let mut v = [
        MessageSeverity::Fatal,
        MessageSeverity::Error,
        MessageSeverity::Warning,
        MessageSeverity::Info,
    ];
    v.sort();
    assert_eq!(v, ALL_SEVERITIES);
    assert!(MessageSeverity::Info < MessageSeverity::Warning);
    assert!(MessageSeverity::Warning < MessageSeverity::Error);
    assert!(MessageSeverity::Error < MessageSeverity::Fatal);
}

// ERR-79
#[test]
fn unregistered_device_retains_in_arrival_order() {
    let dev = StubDevice::new();
    for i in 0..3 {
        dev.foundation_call(info(i));
    }
    let taken = dev.take_diagnostic_messages();
    assert_eq!(bodies(taken.messages()), ["m0", "m1", "m2"]);
    assert_no_overflow(&taken);
    let again = dev.take_diagnostic_messages();
    assert!(again.messages().is_empty());
    assert_no_overflow(&again);
}

// ERR-79
#[test]
fn messages_before_registration_are_not_handed_to_the_callback() {
    let dev = StubDevice::new();
    dev.foundation_call(info(0));
    dev.foundation_call(info(1));
    let seen = register(&dev);
    dev.foundation_call(info(2));
    assert_eq!(bodies(&seen.lock().unwrap()), ["m2"]);
    assert_eq!(
        bodies(dev.take_diagnostic_messages().messages()),
        ["m0", "m1"]
    );
}

// ERR-79
#[test]
fn retention_boundary_per_severity() {
    assert_eq!(MESSAGE_RETENTION_LIMIT, 64);
    for s in ALL_SEVERITIES {
        let dev = StubDevice::new();
        for i in 0..64 {
            dev.foundation_call(msg(s, &format!("m{i}")));
        }
        dev.foundation_call(msg(s, "over"));
        // 65 件目は保持に入らず、その重大度だけ 1 になる。
        let taken = dev.take_diagnostic_messages();
        assert_eq!(taken.messages().len(), 64, "{s:?}");
        assert_eq!(taken.messages()[63].body(), "m63");
        for other in ALL_SEVERITIES {
            let want = u64::from(other == s);
            assert_eq!(taken.overflow_count(other), want, "{s:?} / {other:?}");
        }
        let again = dev.take_diagnostic_messages();
        assert!(again.messages().is_empty());
        assert_no_overflow(&again);
    }
    // 64 件ちょうどでは溢れない。
    let dev = StubDevice::new();
    for i in 0..64 {
        dev.foundation_call(info(i));
    }
    let taken = dev.take_diagnostic_messages();
    assert_eq!(taken.messages().len(), 64);
    assert_no_overflow(&taken);
}

// ERR-79
#[test]
fn mixed_overflow_keeps_the_first_messages_and_counts_each_severity() {
    let dev = StubDevice::new();
    for i in 0..64 {
        dev.foundation_call(msg(ALL_SEVERITIES[i % 4], &format!("m{i}")));
    }
    let extra = [
        (MessageSeverity::Info, 1),
        (MessageSeverity::Warning, 2),
        (MessageSeverity::Error, 3),
        (MessageSeverity::Fatal, 4),
    ];
    for (s, n) in extra {
        for _ in 0..n {
            dev.foundation_call(msg(s, "late"));
        }
    }
    let taken = dev.take_diagnostic_messages();
    // 重大度が高くても、保持した分を押し出さない。
    assert_eq!(bodies(taken.messages()), indexed(0..64));
    for (s, n) in extra {
        assert_eq!(taken.overflow_count(s), n, "{s:?}");
    }
}

// ERR-79
#[test]
fn retained_and_queued_share_one_limit() {
    let cases: [(usize, usize); 5] = [(0, 65), (1, 64), (40, 30), (63, 2), (64, 1)];
    for (retained, queued) in cases {
        let dev = StubDevice::new();
        for i in 0..retained {
            dev.foundation_call(info(i));
        }
        for i in retained..retained + queued {
            dev.backend_thread_push(info(i));
        }
        let taken = dev.take_diagnostic_messages();
        let total = retained + queued;
        let kept = total.min(64);
        assert_eq!(
            bodies(taken.messages()),
            indexed(0..kept),
            "{retained}+{queued}"
        );
        let want_overflow = (total - kept) as u64;
        assert_eq!(taken.overflow_count(MessageSeverity::Info), want_overflow);
        assert_eq!(taken.overflow_count(MessageSeverity::Warning), 0);
    }
}

// ERR-79
#[test]
fn registered_queue_is_bounded_and_delivered_in_order() {
    let dev = StubDevice::new();
    let seen = register(&dev);
    for i in 0..65 {
        dev.backend_thread_push(info(i));
    }
    assert!(seen.lock().unwrap().is_empty());
    dev.pending_call();
    assert_eq!(bodies(&seen.lock().unwrap()), indexed(0..64));
    let taken = dev.take_diagnostic_messages();
    assert!(taken.messages().is_empty());
    assert_eq!(taken.overflow_count(MessageSeverity::Info), 1);
}

// ERR-79
#[test]
fn registering_again_replaces_the_callback() {
    let dev = StubDevice::new();
    let first = register(&dev);
    let second = register(&dev);
    dev.foundation_call(info(0));
    assert!(first.lock().unwrap().is_empty());
    assert_eq!(bodies(&second.lock().unwrap()), ["m0"]);
}

// ERR-79
#[test]
fn messages_sent_from_the_callback_arrive_later_without_nesting() {
    let dev = Arc::new(StubDevice::new());
    let seen: Seen = Arc::new(Mutex::new(Vec::new()));
    let depth = Arc::new(AtomicUsize::new(0));
    let max_depth = Arc::new(AtomicUsize::new(0));
    {
        let weak: Weak<StubDevice> = Arc::downgrade(&dev);
        let (seen, depth, max_depth) = (
            Arc::clone(&seen),
            Arc::clone(&depth),
            Arc::clone(&max_depth),
        );
        dev.set_diagnostic_message_callback(Box::new(move |m| {
            let now = depth.fetch_add(1, Ordering::SeqCst) + 1;
            max_depth.fetch_max(now, Ordering::SeqCst);
            let first = m.body() == "first";
            seen.lock().unwrap().push(m);
            if first && let Some(d) = weak.upgrade() {
                d.foundation_call(msg(MessageSeverity::Info, "r1"));
                d.foundation_call(msg(MessageSeverity::Info, "r2"));
            }
            depth.fetch_sub(1, Ordering::SeqCst);
        }));
    }
    dev.foundation_call(msg(MessageSeverity::Info, "first"));
    // 最初の配送が戻った時点では、関数の中から送った分は届いていない。
    assert_eq!(bodies(&seen.lock().unwrap()), ["first"]);
    dev.pending_call();
    assert_eq!(bodies(&seen.lock().unwrap()), ["first", "r1", "r2"]);
    assert_eq!(max_depth.load(Ordering::SeqCst), 1);
}

#[cfg(not(target_arch = "wasm32"))]
mod threaded {
    use super::*;
    use std::sync::mpsc;
    use std::thread::{self, ThreadId};
    use std::time::Duration;

    const WAIT: Duration = Duration::from_secs(10);

    // ERR-79
    #[test]
    fn push_from_another_thread_is_delivered_on_the_next_foundation_call() {
        let dev = StubDevice::new();
        let ids: Arc<Mutex<Vec<ThreadId>>> = Arc::new(Mutex::new(Vec::new()));
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        {
            let (ids, seen) = (Arc::clone(&ids), Arc::clone(&seen));
            dev.set_diagnostic_message_callback(Box::new(move |m| {
                ids.lock().unwrap().push(thread::current().id());
                seen.lock().unwrap().push(m);
            }));
        }
        let pusher_id = thread::scope(|s| {
            s.spawn(|| {
                dev.backend_thread_push(info(0));
                dev.backend_thread_push(info(1));
                thread::current().id()
            })
            .join()
            .unwrap()
        });
        assert!(seen.lock().unwrap().is_empty());
        dev.foundation_call(info(2));
        assert_eq!(bodies(&seen.lock().unwrap()), ["m0", "m1", "m2"]);
        let ids = ids.lock().unwrap();
        assert_eq!(ids.len(), 3);
        assert!(ids.iter().all(|id| *id == thread::current().id()));
        assert!(ids.iter().all(|id| *id != pusher_id));
    }

    // ERR-79
    #[test]
    fn two_callbacks_never_run_at_the_same_time() {
        let dev = StubDevice::new();
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let (entered_tx, entered_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        {
            let seen = Arc::clone(&seen);
            let mut blocked_once = false;
            dev.set_diagnostic_message_callback(Box::new(move |m| {
                seen.lock().unwrap().push(m);
                // 最初の呼びだけ止める。後の呼びは止めない。
                if !blocked_once {
                    blocked_once = true;
                    let _ = entered_tx.send(());
                    let _ = release_rx.recv_timeout(WAIT);
                }
            }));
        }
        let (entered, during, after_release) = thread::scope(|s| {
            let a = s.spawn(|| dev.foundation_call(info(0)));
            let entered = entered_rx.recv_timeout(WAIT).is_ok();
            // 関数が止まっている間に別のスレッドが送っても、関数は呼ばれずに戻る。
            let b = s.spawn(|| dev.foundation_call(info(1)));
            b.join().unwrap();
            let during = bodies(&seen.lock().unwrap());
            let _ = release_tx.send(());
            a.join().unwrap();
            dev.pending_call();
            (entered, during, bodies(&seen.lock().unwrap()))
        });
        assert!(entered);
        assert_eq!(during, ["m0"]);
        assert_eq!(after_release, ["m0", "m1"]);
    }
}

// ERR-79
#[test]
fn body_limit_boundaries_with_multibyte_characters() {
    assert_eq!(MESSAGE_BODY_LIMIT, 4096);
    for len in [0_usize, 4095, 4096, 4097] {
        let body = "a".repeat(len);
        let m = msg(MessageSeverity::Info, &body);
        assert_eq!(m.body().len(), len.min(4096), "{len}");
        assert_eq!(m.is_body_truncated(), len > 4096, "{len}");
        assert!(body.starts_with(m.body()));
    }
    let chars = ['a', 'é', '日', '😀'];
    for (idx, ch) in chars.into_iter().enumerate() {
        let w = idx + 1;
        assert_eq!(ch.len_utf8(), w);
        for pad in 0..=3_usize {
            let fit = (4096 - pad) / w;
            for count in [fit - 1, fit, fit + 1, fit + 2] {
                let body = format!("{}{}", "x".repeat(pad), ch.to_string().repeat(count));
                let m = msg(MessageSeverity::Warning, &body);
                let over = body.len() > 4096;
                let want = if over { pad + w * fit } else { body.len() };
                assert_eq!(m.body().len(), want, "w={w} pad={pad} count={count}");
                assert_eq!(m.is_body_truncated(), over, "w={w} pad={pad} count={count}");
                assert!(body.starts_with(m.body()));
                assert!(m.body().len() <= 4096);
            }
        }
    }
}

// ERR-79
#[test]
fn body_passes_through_delivery_unchanged() {
    let dev = StubDevice::new();
    let seen = register(&dev);
    let bodies_in = ["line1\nline2", "line1\r\nline2", "日本語の本文\nと English"];
    for b in bodies_in {
        dev.foundation_call(msg(MessageSeverity::Error, b));
    }
    let got = seen.lock().unwrap();
    for (m, b) in got.iter().zip(bodies_in) {
        assert_eq!(m.body(), b);
        assert!(!m.is_body_truncated());
    }
}

// ERR-82
#[test]
fn log_kind_maps_to_severity_for_every_backend() {
    let table = [
        (LogKind::Verbose, MessageSeverity::Info),
        (LogKind::Info, MessageSeverity::Info),
        (LogKind::Warning, MessageSeverity::Warning),
        (LogKind::Error, MessageSeverity::Error),
    ];
    let backends = [
        BackendKind::Metal,
        BackendKind::Vulkan,
        BackendKind::Cuda,
        BackendKind::Dx12Compute,
        BackendKind::Gl,
    ];
    for backend in backends {
        for (kind, severity) in table {
            let m = DiagnosticMessage::from_log(backend, kind, "body");
            assert_eq!(m.severity(), severity);
            assert_ne!(m.severity(), MessageSeverity::Fatal);
            assert_eq!(m.kind(), Some(kind));
            assert_eq!(m.source(), MessageSource::Backend(backend));
            assert_eq!(kind.severity(), severity);
        }
    }
    let verbose = DiagnosticMessage::from_log(BackendKind::Metal, LogKind::Verbose, "x");
    let plain = DiagnosticMessage::from_log(BackendKind::Metal, LogKind::Info, "x");
    assert_eq!(verbose.severity(), plain.severity());
    assert_ne!(verbose.kind(), plain.kind());
}

// ERR-82
#[test]
fn foundation_report_keeps_severity_and_has_no_kind() {
    for s in ALL_SEVERITIES {
        let m = DiagnosticMessage::from_foundation(s, "state");
        assert_eq!(m.severity(), s);
        assert_eq!(m.kind(), None);
        assert_eq!(m.source(), MessageSource::Foundation);
    }
}

#[test]
fn constructors_take_no_contract_error() {
    let from_log: fn(BackendKind, LogKind, &str) -> DiagnosticMessage = DiagnosticMessage::from_log;
    let from_foundation: fn(MessageSeverity, &str) -> DiagnosticMessage =
        DiagnosticMessage::from_foundation;
    let a = from_log(BackendKind::Cuda, LogKind::Error, "e");
    let b = from_foundation(MessageSeverity::Error, "e");
    assert_eq!(a.severity(), b.severity());
}

/// ロストの口・捕捉されなかったエラーの口・診断の口を持つスタブ。
struct LostStub {
    errors: ErrorRouter,
    diagnostics: DiagnosticMessageRouter,
    lost: Mutex<Option<LostCallback>>,
}

impl DeviceLostNotify for LostStub {
    fn set_lost_callback(&self, callback: LostCallback) {
        *self.lost.lock().unwrap() = Some(callback);
    }
}

impl DiagnosticMessageNotify for LostStub {
    fn set_diagnostic_message_callback(&self, callback: DiagnosticMessageCallback) {
        self.diagnostics.set_diagnostic_message_callback(callback);
    }

    fn take_diagnostic_messages(&self) -> RetainedMessages {
        self.diagnostics.take_diagnostic_messages()
    }
}

#[test]
fn device_lost_does_not_flow_into_the_diagnostic_channel() {
    let stub = LostStub {
        errors: ErrorRouter::new(),
        diagnostics: DiagnosticMessageRouter::new(),
        lost: Mutex::new(None),
    };
    let lost_calls = Arc::new(AtomicUsize::new(0));
    {
        let lost_calls = Arc::clone(&lost_calls);
        stub.set_lost_callback(Box::new(move |_| {
            lost_calls.fetch_add(1, Ordering::SeqCst);
        }));
    }
    let diag_calls = Arc::new(AtomicUsize::new(0));
    {
        let diag_calls = Arc::clone(&diag_calls);
        stub.set_diagnostic_message_callback(Box::new(move |_| {
            diag_calls.fetch_add(1, Ordering::SeqCst);
        }));
    }
    let cb = stub.lost.lock().unwrap().take().unwrap();
    cb(DeviceLostReason::Destroyed);
    stub.errors
        .deliver_uncaptured(ContractError::DeviceLost { generation: 1 });
    assert_eq!(lost_calls.load(Ordering::SeqCst), 1);
    assert_eq!(diag_calls.load(Ordering::SeqCst), 0);
    assert!(stub.take_diagnostic_messages().messages().is_empty());

    let bare = LostStub {
        errors: ErrorRouter::new(),
        diagnostics: DiagnosticMessageRouter::new(),
        lost: Mutex::new(None),
    };
    bare.errors
        .deliver_uncaptured(ContractError::DeviceLost { generation: 1 });
    assert!(bare.take_diagnostic_messages().messages().is_empty());
}
