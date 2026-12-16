//! 診断メッセージの公開の列挙 4 型の `#[non_exhaustive]` を、別の crate から固定する公開テスト
//! （TASK-1562 のポインタ）。
//!
//! 仕組み: `#![deny(unreachable_patterns)]` のもとで全値を並べた後に `_` の腕を置く。
//! 別の crate からは `#[non_exhaustive]` のせいで `_` の腕が必須になり、属性が外れると `_` が
//! 到達不能になってコンパイルが落ちる。
//! 欄が全部非公開のメッセージの型は、この形に載せられないので読み出しの関数だけで読む。

#![deny(unreachable_patterns)]

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::diagnostic_message::{
    DiagnosticMessage, DroppedLogCount, LogKind, MessageSeverity, MessageSource,
};

#[test]
fn message_severity_stays_non_exhaustive() {
    fn label(v: MessageSeverity) -> &'static str {
        match v {
            MessageSeverity::Info => "Info",
            MessageSeverity::Warning => "Warning",
            MessageSeverity::Error => "Error",
            MessageSeverity::Fatal => "Fatal",
            _ => "other",
        }
    }
    assert_eq!(label(MessageSeverity::Info), "Info");
    assert_eq!(label(MessageSeverity::Warning), "Warning");
    assert_eq!(label(MessageSeverity::Error), "Error");
    assert_eq!(label(MessageSeverity::Fatal), "Fatal");
}

#[test]
fn log_kind_stays_non_exhaustive() {
    fn label(v: LogKind) -> &'static str {
        match v {
            LogKind::Verbose => "Verbose",
            LogKind::Info => "Info",
            LogKind::Warning => "Warning",
            LogKind::Error => "Error",
            _ => "other",
        }
    }
    assert_eq!(label(LogKind::Verbose), "Verbose");
    assert_eq!(label(LogKind::Info), "Info");
    assert_eq!(label(LogKind::Warning), "Warning");
    assert_eq!(label(LogKind::Error), "Error");
}

#[test]
fn message_source_stays_non_exhaustive() {
    fn label(v: MessageSource) -> &'static str {
        match v {
            MessageSource::Foundation => "Foundation",
            MessageSource::Backend(_) => "Backend",
            _ => "other",
        }
    }
    assert_eq!(label(MessageSource::Foundation), "Foundation");
    assert_eq!(label(MessageSource::Backend(BackendKind::Metal)), "Backend");
}

#[test]
fn dropped_log_count_stays_non_exhaustive() {
    fn label(v: DroppedLogCount) -> &'static str {
        match v {
            DroppedLogCount::Counted(_) => "Counted",
            DroppedLogCount::Unavailable => "Unavailable",
            _ => "other",
        }
    }
    assert_eq!(label(DroppedLogCount::Counted(0)), "Counted");
    assert_eq!(label(DroppedLogCount::Unavailable), "Unavailable");
}

#[test]
fn message_is_read_through_accessors() {
    let m = DiagnosticMessage::from_foundation(MessageSeverity::Error, "body");
    let DiagnosticMessage { .. } = &m;
    assert_eq!(m.severity(), MessageSeverity::Error);
    assert_eq!(m.kind(), None);
    assert_eq!(m.body(), "body");
    assert_eq!(m.source(), MessageSource::Foundation);
    assert!(!m.is_body_truncated());
}
