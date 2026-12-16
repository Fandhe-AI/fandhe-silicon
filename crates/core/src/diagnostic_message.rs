//! 診断メッセージの値の型（TASK-1562 のポインタ）。
//!
//! 重大度 `MessageSeverity`・種類 `LogKind`・出どころ `MessageSource`・メッセージ `DiagnosticMessage` を置く。
//! 種類から重大度は `LogKind::severity` で一つに決まり、`Fatal` へ写す種類は無い。
//! `Fatal` は基盤自身の報告 `DiagnosticMessage::from_foundation` でだけ作れる。
//! 本文は `MESSAGE_BODY_LIMIT` バイトまでで、超えた分は UTF-8 の文字の境界で切る。
//! 状態・lock・スレッドは持たず、背後実装の API は呼ばない。

use crate::capability::BackendKind;

/// 診断メッセージの本文の長さの上限（UTF-8 のバイト数）。
pub const MESSAGE_BODY_LIMIT: usize = 4096;

/// 診断メッセージの重大度。宣言の順が `Ord` の順になる。
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MessageSeverity {
    /// 情報。
    Info,
    /// 警告。
    Warning,
    /// エラー。
    Error,
    /// 致命。基盤自身の報告にだけ使う。
    Fatal,
}

/// 受けたログの種類。
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LogKind {
    /// 詳細。重大度は `Info` になる。
    Verbose,
    /// 情報。
    Info,
    /// 警告。
    Warning,
    /// エラー。
    Error,
}

impl LogKind {
    /// 種類から決まる重大度を返す。`Fatal` は返さない。
    ///
    /// 明示の `match` で決める。種類が足されたらここがコンパイルエラーになり、更新を強制する。
    ///
    /// # Examples
    ///
    /// ```
    /// use fandhe_silicon_core::diagnostic_message::{LogKind, MessageSeverity};
    ///
    /// assert_eq!(LogKind::Verbose.severity(), MessageSeverity::Info);
    /// assert_eq!(LogKind::Error.severity(), MessageSeverity::Error);
    /// ```
    pub const fn severity(self) -> MessageSeverity {
        match self {
            LogKind::Verbose => MessageSeverity::Info,
            LogKind::Info => MessageSeverity::Info,
            LogKind::Warning => MessageSeverity::Warning,
            LogKind::Error => MessageSeverity::Error,
        }
    }
}

/// 診断メッセージの出どころ。
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MessageSource {
    /// 基盤自身が組み立てた報告。
    Foundation,
    /// 背後実装から受けたログ。
    Backend(BackendKind),
}

/// 診断メッセージ。欄は非公開で、読み出しの関数で読む。
///
/// 種類と重大度の対応が崩れないよう、構築は `from_log` と `from_foundation` の 2 つだけ。
///
/// # Examples
///
/// ```
/// use fandhe_silicon_core::capability::BackendKind;
/// use fandhe_silicon_core::diagnostic_message::{DiagnosticMessage, LogKind, MessageSeverity};
///
/// let m = DiagnosticMessage::from_log(BackendKind::Vulkan, LogKind::Warning, "slow path");
/// assert_eq!(m.severity(), MessageSeverity::Warning);
/// assert_eq!(m.kind(), Some(LogKind::Warning));
/// assert_eq!(m.body(), "slow path");
///
/// let f = DiagnosticMessage::from_foundation(MessageSeverity::Fatal, "state lost");
/// assert_eq!(f.kind(), None);
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticMessage {
    severity: MessageSeverity,
    kind: Option<LogKind>,
    source: MessageSource,
    body: String,
    body_truncated: bool,
}

impl DiagnosticMessage {
    /// 背後実装から受けたログのメッセージを作る。重大度は `kind.severity()` で決まる。
    pub fn from_log(backend: BackendKind, kind: LogKind, body: &str) -> Self {
        let (body, body_truncated) = clip_body(body);
        Self {
            severity: kind.severity(),
            kind: Some(kind),
            source: MessageSource::Backend(backend),
            body,
            body_truncated,
        }
    }

    /// 基盤自身の報告のメッセージを作る。種類は持たない。`Fatal` もここでだけ作れる。
    pub fn from_foundation(severity: MessageSeverity, body: &str) -> Self {
        let (body, body_truncated) = clip_body(body);
        Self {
            severity,
            kind: None,
            source: MessageSource::Foundation,
            body,
            body_truncated,
        }
    }

    /// 重大度。
    pub fn severity(&self) -> MessageSeverity {
        self.severity
    }

    /// 種類。基盤自身の報告では `None`。
    pub fn kind(&self) -> Option<LogKind> {
        self.kind
    }

    /// 本文。`MESSAGE_BODY_LIMIT` バイトを超えた分は切られている。
    pub fn body(&self) -> &str {
        &self.body
    }

    /// 出どころ。
    pub fn source(&self) -> MessageSource {
        self.source
    }

    /// 本文が上限で切られたか。本文そのものには印を足さない。
    pub fn is_body_truncated(&self) -> bool {
        self.body_truncated
    }
}

/// 本文を上限までの文字の境界で切る。切った後の部分だけを確保する。
fn clip_body(body: &str) -> (String, bool) {
    if body.len() <= MESSAGE_BODY_LIMIT {
        return (body.to_owned(), false);
    }
    let mut end = MESSAGE_BODY_LIMIT;
    while !body.is_char_boundary(end) {
        end -= 1;
    }
    (body[..end].to_owned(), true)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [LogKind; 4] = [
        LogKind::Verbose,
        LogKind::Info,
        LogKind::Warning,
        LogKind::Error,
    ];

    #[test]
    fn severity_orders_info_to_fatal() {
        assert!(MessageSeverity::Info < MessageSeverity::Warning);
        assert!(MessageSeverity::Warning < MessageSeverity::Error);
        assert!(MessageSeverity::Error < MessageSeverity::Fatal);
    }

    #[test]
    fn kind_maps_to_severity_without_fatal() {
        assert_eq!(LogKind::Verbose.severity(), MessageSeverity::Info);
        assert_eq!(LogKind::Info.severity(), MessageSeverity::Info);
        assert_eq!(LogKind::Warning.severity(), MessageSeverity::Warning);
        assert_eq!(LogKind::Error.severity(), MessageSeverity::Error);
        assert_ne!(LogKind::Verbose, LogKind::Info);
        for k in KINDS {
            assert_ne!(k.severity(), MessageSeverity::Fatal);
        }
    }

    #[test]
    fn from_log_follows_kind() {
        for k in KINDS {
            let m = DiagnosticMessage::from_log(BackendKind::Cuda, k, "x");
            assert_eq!(m.severity(), k.severity());
            assert_eq!(m.kind(), Some(k));
            assert_eq!(m.source(), MessageSource::Backend(BackendKind::Cuda));
        }
    }

    #[test]
    fn from_foundation_has_no_kind() {
        for s in [
            MessageSeverity::Info,
            MessageSeverity::Warning,
            MessageSeverity::Error,
            MessageSeverity::Fatal,
        ] {
            let m = DiagnosticMessage::from_foundation(s, "x");
            assert_eq!(m.severity(), s);
            assert_eq!(m.kind(), None);
            assert_eq!(m.source(), MessageSource::Foundation);
        }
    }

    #[test]
    fn body_limit_boundaries() {
        for len in [0, MESSAGE_BODY_LIMIT] {
            let body = "a".repeat(len);
            let m = DiagnosticMessage::from_foundation(MessageSeverity::Info, &body);
            assert!(!m.is_body_truncated());
            assert_eq!(m.body(), body);
        }
        let body = "a".repeat(MESSAGE_BODY_LIMIT + 1);
        let m = DiagnosticMessage::from_log(BackendKind::Metal, LogKind::Info, &body);
        assert!(m.is_body_truncated());
        assert_eq!(m.body().len(), MESSAGE_BODY_LIMIT);
    }

    #[test]
    fn truncation_stays_on_char_boundary() {
        // 3 バイト文字が上限をまたぐ並びにする。
        let body = format!("a{}", "あ".repeat(MESSAGE_BODY_LIMIT));
        let m = DiagnosticMessage::from_foundation(MessageSeverity::Error, &body);
        assert!(m.is_body_truncated());
        assert!(m.body().len() <= MESSAGE_BODY_LIMIT);
        assert!(body.starts_with(m.body()));
        assert_eq!(m.body().len(), 1 + 3 * ((MESSAGE_BODY_LIMIT - 1) / 3));
    }

    #[test]
    fn body_is_kept_verbatim() {
        let body = "行 1\n行 2: 日本語\r\n";
        let m = DiagnosticMessage::from_log(BackendKind::Vulkan, LogKind::Verbose, body);
        assert_eq!(m.body(), body);
        assert!(!m.is_body_truncated());
    }
}
