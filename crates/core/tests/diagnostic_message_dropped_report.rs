//! 背後実装の側の破棄の件数の報告を、公開のパスだけで確かめる（TASK-1562 のポインタ）。
//!
//! スタブは容量つきのログのバッファと部品を持ち、口と報告の trait を実装する。

use std::sync::{Arc, Mutex};

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::diagnostic_message::{
    DiagnosticMessage, DiagnosticMessageCallback, DiagnosticMessageNotify, DiagnosticMessageRouter,
    DroppedLogCount, DroppedLogCounter, DroppedLogReport, LogKind, MessageSeverity, MessageSource,
    RetainedMessages,
};

/// 容量 `cap` のログのバッファを持つ device に見立てたスタブ。
struct LogDevice {
    router: DiagnosticMessageRouter,
    counter: DroppedLogCounter,
    cap: usize,
    buffer: Mutex<Vec<(LogKind, String)>>,
}

impl LogDevice {
    fn new(cap: usize) -> Self {
        Self {
            router: DiagnosticMessageRouter::new(),
            counter: DroppedLogCounter::counting(),
            cap,
            buffer: Mutex::new(Vec::new()),
        }
    }

    /// 背後実装がログを出す。満杯なら捨てて件数に足し、関数は呼ばない。
    fn emit(&self, kind: LogKind, body: &str) {
        let mut buffer = self.buffer.lock().unwrap();
        if buffer.len() >= self.cap {
            self.counter.record(1);
        } else {
            buffer.push((kind, body.to_string()));
        }
    }

    /// 基盤の呼び出し。溜まったログを配り、続けて増えた分を知らせる。
    fn call(&self) {
        let drained = std::mem::take(&mut *self.buffer.lock().unwrap());
        for (kind, body) in drained {
            self.router.deliver(DiagnosticMessage::from_log(
                BackendKind::Vulkan,
                kind,
                &body,
            ));
        }
        self.counter.report_increase(&self.router);
    }
}

impl DiagnosticMessageNotify for LogDevice {
    fn set_diagnostic_message_callback(&self, callback: DiagnosticMessageCallback) {
        self.router.set_diagnostic_message_callback(callback);
    }

    fn take_diagnostic_messages(&self) -> RetainedMessages {
        self.router.take_diagnostic_messages()
    }
}

impl DroppedLogReport for LogDevice {
    fn dropped_log_count(&self) -> DroppedLogCount {
        self.counter.dropped_log_count()
    }
}

const NOTICE_3: &str = "log messages dropped by a full log buffer: 3";

fn foundation_bodies(messages: &[DiagnosticMessage]) -> Vec<String> {
    messages
        .iter()
        .filter(|m| m.source() == MessageSource::Foundation)
        .map(|m| m.body().to_string())
        .collect()
}

fn read(report: &dyn DroppedLogReport) -> DroppedLogCount {
    report.dropped_log_count()
}

// ERR-74
#[test]
fn overflow_beyond_capacity_becomes_the_cumulative_count() {
    for (cap, dropped) in [(0_usize, 3_usize), (2, 3), (5, 3), (2, 0)] {
        let dev = LogDevice::new(cap);
        for i in 0..cap + dropped {
            dev.emit(LogKind::Info, &format!("log{i}"));
        }
        dev.call();
        assert_eq!(read(&dev), DroppedLogCount::Counted(dropped as u64));
        assert_eq!(read(&dev), DroppedLogCount::Counted(dropped as u64));
        let taken = dev.take_diagnostic_messages();
        let notices = foundation_bodies(taken.messages());
        // 受けたログ cap 件と、増えたときだけの通知 1 件。
        assert_eq!(taken.messages().len(), cap + usize::from(dropped > 0));
        assert_eq!(notices.len(), usize::from(dropped > 0));
    }
}

// ERR-74
#[test]
fn notice_is_a_warning_from_the_foundation_with_a_fixed_body() {
    let dev = LogDevice::new(1);
    for i in 0..4 {
        dev.emit(LogKind::Error, &format!("log{i}"));
    }
    dev.call();
    let taken = dev.take_diagnostic_messages();
    let notice = taken.messages().last().unwrap();
    assert_eq!(notice.severity(), MessageSeverity::Warning);
    assert_eq!(notice.kind(), None);
    assert_eq!(notice.source(), MessageSource::Foundation);
    assert_eq!(notice.body(), NOTICE_3);
    assert!(!notice.is_body_truncated());
}

// ERR-74
#[test]
fn one_notice_per_increase() {
    let dev = LogDevice::new(2);
    let seen = Arc::new(Mutex::new(Vec::new()));
    {
        let sink = Arc::clone(&seen);
        dev.set_diagnostic_message_callback(Box::new(move |m| sink.lock().unwrap().push(m)));
    }
    for _ in 0..4 {
        dev.emit(LogKind::Info, "a");
    }
    dev.call();
    for _ in 0..3 {
        dev.emit(LogKind::Info, "b");
    }
    dev.call();
    // 増えていない呼び出しでは通知は出ない。
    dev.call();
    let notices = foundation_bodies(&seen.lock().unwrap());
    assert_eq!(
        notices,
        [
            "log messages dropped by a full log buffer: 2",
            "log messages dropped by a full log buffer: 1",
        ]
    );
    assert_eq!(read(&dev), DroppedLogCount::Counted(3));
}

// ERR-74
#[test]
fn increases_before_one_report_make_one_notice() {
    let router = DiagnosticMessageRouter::new();
    let counter = DroppedLogCounter::counting();
    counter.record(2);
    counter.record(3);
    counter.report_increase(&router);
    counter.report_increase(&router);
    let taken = router.take_diagnostic_messages();
    assert_eq!(taken.messages().len(), 1);
    assert_eq!(taken.messages()[0].severity(), MessageSeverity::Warning);
    assert_eq!(
        taken.messages()[0].body(),
        "log messages dropped by a full log buffer: 5"
    );
    assert_eq!(counter.dropped_log_count(), DroppedLogCount::Counted(5));
}

/// 件数を固定の値で返す手書きのスタブ。
struct FixedReport(DroppedLogCount);

impl DroppedLogReport for FixedReport {
    fn dropped_log_count(&self) -> DroppedLogCount {
        self.0
    }
}

// ERR-74
#[test]
fn unavailable_differs_from_zero_and_emits_nothing() {
    let unavailable = FixedReport(DroppedLogCount::Unavailable);
    let zero = FixedReport(DroppedLogCount::Counted(0));
    assert_eq!(read(&unavailable), DroppedLogCount::Unavailable);
    assert_eq!(read(&zero), DroppedLogCount::Counted(0));
    assert_ne!(read(&unavailable), read(&zero));

    let router = DiagnosticMessageRouter::new();
    let counter = DroppedLogCounter::unavailable();
    counter.record(7);
    counter.report_increase(&router);
    assert_eq!(read(&counter), DroppedLogCount::Unavailable);
    assert_ne!(read(&counter), read(&zero));
    let taken = router.take_diagnostic_messages();
    assert!(taken.messages().is_empty());
    for s in [
        MessageSeverity::Info,
        MessageSeverity::Warning,
        MessageSeverity::Error,
        MessageSeverity::Fatal,
    ] {
        assert_eq!(taken.overflow_count(s), 0);
    }
}

// ERR-74
#[test]
fn cumulative_count_saturates_instead_of_wrapping() {
    let router = DiagnosticMessageRouter::new();
    let counter = DroppedLogCounter::counting();
    counter.record(u64::MAX - 1);
    counter.record(1);
    counter.record(1);
    assert_eq!(
        counter.dropped_log_count(),
        DroppedLogCount::Counted(u64::MAX)
    );
    counter.report_increase(&router);
    let taken = router.take_diagnostic_messages();
    assert_eq!(taken.messages().len(), 1);
    assert_eq!(
        taken.messages()[0].body(),
        "log messages dropped by a full log buffer: 18446744073709551615"
    );
}

// ERR-74
#[test]
fn notices_beyond_the_retention_limit_are_counted_as_warnings() {
    let router = DiagnosticMessageRouter::new();
    let counter = DroppedLogCounter::counting();
    for i in 0..64 {
        router.deliver(DiagnosticMessage::from_foundation(
            MessageSeverity::Info,
            &format!("m{i}"),
        ));
    }
    for _ in 0..3 {
        counter.record(1);
        counter.report_increase(&router);
    }
    let taken = router.take_diagnostic_messages();
    assert_eq!(taken.messages().len(), 64);
    assert!(
        taken
            .messages()
            .iter()
            .all(|m| m.severity() == MessageSeverity::Info)
    );
    assert_eq!(taken.overflow_count(MessageSeverity::Warning), 3);
    assert_eq!(taken.overflow_count(MessageSeverity::Info), 0);
    assert_eq!(taken.overflow_count(MessageSeverity::Error), 0);
    assert_eq!(taken.overflow_count(MessageSeverity::Fatal), 0);
    assert_eq!(counter.dropped_log_count(), DroppedLogCount::Counted(3));
}

// ERR-74
#[test]
fn notices_alone_can_exceed_the_retention_limit() {
    let router = DiagnosticMessageRouter::new();
    let counter = DroppedLogCounter::counting();
    for _ in 0..65 {
        counter.record(1);
        counter.report_increase(&router);
    }
    let taken = router.take_diagnostic_messages();
    assert_eq!(taken.messages().len(), 64);
    assert_eq!(taken.overflow_count(MessageSeverity::Warning), 1);
    assert_eq!(counter.dropped_log_count(), DroppedLogCount::Counted(65));
}
