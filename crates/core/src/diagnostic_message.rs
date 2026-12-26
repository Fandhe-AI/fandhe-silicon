//! 診断メッセージの値の型（TASK-1562 のポインタ）。
//!
//! 重大度 `MessageSeverity`・種類 `LogKind`・出どころ `MessageSource`・メッセージ `DiagnosticMessage` を置く。
//! 種類から重大度は `LogKind::severity` で一つに決まり、`Fatal` へ写す種類は無い。
//! `Fatal` は基盤自身の報告 `DiagnosticMessage::from_foundation` でだけ作れる。
//! 本文は `MESSAGE_BODY_LIMIT` バイトまでで、超えた分は UTF-8 の文字の境界で切る。
//! 値の型は状態を持たない。
//! 口の trait `DiagnosticMessageNotify` と部品 `DiagnosticMessageRouter` は、1 つの lock の中に登録・保持・待ち列を持つ。
//! 関数が無いあいだは `MESSAGE_RETENTION_LIMIT` 件まで保持し、超えた分は重大度ごとに数える。
//! 破棄の件数は `DroppedLogReport` で読み、増えた分は `DroppedLogCounter::report_increase` が `Warning` で 1 件届ける。
//! スレッドは作らず、背後実装の API は呼ばない。

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};

use crate::capability::{BackendKind, FeatureId};

/// シェーダーの中から出したログを、診断の口で受け取れるかを問う能力の鍵（TASK-1569）。
///
/// 鍵があることは、受け取れることを意味しない。値は問合せの結果で決まる。
///
/// ```
/// use fandhe_silicon_core::diagnostic_message::SHADER_LOG;
///
/// assert_eq!(SHADER_LOG.0, "cap:SHADER_LOG");
/// ```
pub const SHADER_LOG: FeatureId = FeatureId("cap:SHADER_LOG");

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

/// 診断メッセージを受ける関数。メッセージごとに呼ばれる。
#[cfg(not(target_arch = "wasm32"))]
pub type DiagnosticMessageCallback = Box<dyn FnMut(DiagnosticMessage) + Send>;

/// `DiagnosticMessageCallback` の wasm32 版。単一スレッドなので `Send` を要求しない。
#[cfg(target_arch = "wasm32")]
pub type DiagnosticMessageCallback = Box<dyn FnMut(DiagnosticMessage)>;

/// 持っておく列と次に配る列の、合わせた件数の上限。
pub const MESSAGE_RETENTION_LIMIT: usize = 64;

/// 診断メッセージの口を持つ側が実装するトレイト。`dyn` で使える。
pub trait DiagnosticMessageNotify {
    /// 診断メッセージを受ける関数を登録する。登録がある場合は置き換える。
    /// 旧関数の実行中に置き換えても、実行中の呼びは旧関数で自分の列を最後まで渡す。
    fn set_diagnostic_message_callback(&self, callback: DiagnosticMessageCallback);

    /// 持っていたメッセージを古い順に、上限で捨てた件数と一緒に返し、どちらも空にする。
    fn take_diagnostic_messages(&self) -> RetainedMessages;
}

/// `take_diagnostic_messages` の戻り。持っていたメッセージと、上限で捨てた件数。
#[non_exhaustive]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RetainedMessages {
    messages: Vec<DiagnosticMessage>,
    overflow: OverflowCounts,
}

impl RetainedMessages {
    /// 持っていたメッセージ。古い順。
    pub fn messages(&self) -> &[DiagnosticMessage] {
        &self.messages
    }

    /// 持っていたメッセージを取り出す。古い順。
    pub fn into_messages(self) -> Vec<DiagnosticMessage> {
        self.messages
    }

    /// 上限で捨てた `severity` のメッセージの件数。
    pub fn overflow_count(&self, severity: MessageSeverity) -> u64 {
        self.overflow.get(severity)
    }
}

/// 重大度ごとの捨てた件数。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct OverflowCounts {
    info: u64,
    warning: u64,
    error: u64,
    fatal: u64,
}

impl OverflowCounts {
    /// 重大度が足されたらここがコンパイルエラーになる。
    fn slot(&mut self, severity: MessageSeverity) -> &mut u64 {
        match severity {
            MessageSeverity::Info => &mut self.info,
            MessageSeverity::Warning => &mut self.warning,
            MessageSeverity::Error => &mut self.error,
            MessageSeverity::Fatal => &mut self.fatal,
        }
    }

    fn add(&mut self, severity: MessageSeverity) {
        let slot = self.slot(severity);
        *slot = slot.saturating_add(1);
    }

    fn get(&self, severity: MessageSeverity) -> u64 {
        let mut copy = *self;
        *copy.slot(severity)
    }
}

#[derive(Default)]
struct State {
    callback: Option<DiagnosticMessageCallback>,
    /// 登録のたびに増える世代。
    generation: u64,
    /// 関数を取り出して呼んでいる間 true。
    in_call: bool,
    /// 関数が無いあいだに持ったメッセージ（`take` で読める）。
    retained: VecDeque<DiagnosticMessage>,
    /// 次の呼び出しで関数へ渡す列（`take` では読めない）。
    pending: VecDeque<DiagnosticMessage>,
    /// 上限を超えて持たずに数えた件数。
    overflow: OverflowCounts,
}

impl State {
    /// 関数が無く、実行中でもない。
    fn is_unregistered(&self) -> bool {
        self.callback.is_none() && !self.in_call
    }

    /// 上限に余裕があれば積み、無ければ重大度ごとに数える。
    fn push_bounded(&mut self, to_pending: bool, message: DiagnosticMessage) {
        if self.retained.len() + self.pending.len() >= MESSAGE_RETENTION_LIMIT {
            self.overflow.add(message.severity());
        } else if to_pending {
            self.pending.push_back(message);
        } else {
            self.retained.push_back(message);
        }
    }

    /// 次に配る列を順のまま持っておく列の末尾へ移す。合計の件数は変わらない。
    fn settle_pending(&mut self) {
        let moved = std::mem::take(&mut self.pending);
        self.retained.extend(moved);
    }
}

/// 口の部品。背後実装や試験のスタブが持ち、`DiagnosticMessageNotify` の実装の中身にする。
///
/// 関数は、基盤の呼び出しの中で、呼んだスレッドで、lock の外で、同時に 2 つ走らせずに呼ぶ。
/// 別のスレッドからは `enqueue` で積むだけにし、次の `deliver` か `deliver_pending` で配る。
///
/// # Examples
///
/// ```
/// use std::sync::{Arc, Mutex};
/// use fandhe_silicon_core::diagnostic_message::{
///     DiagnosticMessage, DiagnosticMessageNotify, DiagnosticMessageRouter, MessageSeverity,
/// };
///
/// let router = DiagnosticMessageRouter::new();
/// let seen = Arc::new(Mutex::new(Vec::new()));
/// let sink = Arc::clone(&seen);
/// router.set_diagnostic_message_callback(Box::new(move |m| sink.lock().unwrap().push(m)));
/// router.deliver(DiagnosticMessage::from_foundation(MessageSeverity::Info, "a"));
/// assert_eq!(seen.lock().unwrap().len(), 1);
///
/// let bare = DiagnosticMessageRouter::new();
/// bare.deliver(DiagnosticMessage::from_foundation(MessageSeverity::Warning, "b"));
/// assert_eq!(bare.take_diagnostic_messages().messages().len(), 1);
/// ```
#[derive(Default)]
pub struct DiagnosticMessageRouter {
    state: Mutex<State>,
}

impl DiagnosticMessageRouter {
    /// 関数が無い状態で作る。
    pub fn new() -> Self {
        Self::default()
    }

    /// 毒化していても中身を取り出す。panic しない。
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// メッセージを 1 件受けて配る。基盤の呼び出しの中から呼ぶ。
    ///
    /// 関数があり実行中でなければ、次に配る列を古い順に、続けて今回の値を、lock の外で渡す。
    /// 実行中なら次に配る列に積む。関数が無ければ持っておく列に積む。
    pub fn deliver(&self, message: DiagnosticMessage) {
        self.dispatch(Some(message));
    }

    /// メッセージを積むだけで、関数は呼ばない。別のスレッドから呼べる。
    ///
    /// 積んだ分は次の `deliver` か `deliver_pending` で配る。上限を超えた分は重大度ごとに数える。
    pub fn enqueue(&self, message: DiagnosticMessage) {
        self.lock().push_bounded(true, message);
    }

    /// 次に配る列を古い順に、関数へ lock の外で渡す。実行中・空なら何もしない。
    /// 関数が無ければ、その列を持っておく列の末尾へ移す。
    pub fn deliver_pending(&self) {
        self.dispatch(None);
    }

    fn dispatch(&self, message: Option<DiagnosticMessage>) {
        let (cb, generation, queue) = {
            let mut st = self.lock();
            if st.in_call {
                if let Some(m) = message {
                    st.push_bounded(true, m);
                }
                return;
            }
            if st.callback.is_none() {
                st.settle_pending();
                if let Some(m) = message {
                    st.push_bounded(false, m);
                }
                return;
            }
            if message.is_none() && st.pending.is_empty() {
                return;
            }
            let Some(cb) = st.callback.take() else { return };
            st.in_call = true;
            let mut queue = std::mem::take(&mut st.pending);
            queue.extend(message);
            (cb, st.generation, queue)
        };
        self.run(cb, generation, queue);
    }

    /// 取り出した関数で列を古い順に呼ぶ。抜けるとき（panic の巻き戻しを含む）は guard が状態を戻す。
    fn run(
        &self,
        cb: DiagnosticMessageCallback,
        generation: u64,
        queue: VecDeque<DiagnosticMessage>,
    ) {
        let mut guard = RestoreGuard {
            router: self,
            generation,
            cb: Some(cb),
            queue,
        };
        while let Some(message) = guard.queue.pop_front() {
            if let Some(cb) = guard.cb.as_mut() {
                cb(message);
            }
        }
    }
}

/// 呼んでいる間だけ取り出した関数と未配達の列を、抜けるときに状態へ戻す。
/// 呼び切れなかった値は次に配る列の先頭へ順を保って戻し、上限を超える分は重大度ごとに数える。
/// 取り出した時点から登録の世代が変わっていたら関数は戻さず、lock を手放してから破棄する。
struct RestoreGuard<'a> {
    router: &'a DiagnosticMessageRouter,
    generation: u64,
    cb: Option<DiagnosticMessageCallback>,
    queue: VecDeque<DiagnosticMessage>,
}

impl Drop for RestoreGuard<'_> {
    fn drop(&mut self) {
        let leftover_cb = {
            let mut st = self.router.lock();
            st.in_call = false;
            if !self.queue.is_empty() {
                let mut merged = std::mem::take(&mut self.queue);
                merged.append(&mut st.pending);
                let room = MESSAGE_RETENTION_LIMIT.saturating_sub(st.retained.len());
                if merged.len() > room {
                    for dropped in merged.drain(room..) {
                        st.overflow.add(dropped.severity());
                    }
                }
                st.pending = merged;
            }
            if st.generation == self.generation && st.callback.is_none() {
                st.callback = self.cb.take();
                None
            } else {
                self.cb.take()
            }
        };
        drop(leftover_cb);
    }
}

impl DiagnosticMessageNotify for DiagnosticMessageRouter {
    fn set_diagnostic_message_callback(&self, callback: DiagnosticMessageCallback) {
        let old = {
            let mut st = self.lock();
            if st.is_unregistered() {
                st.settle_pending();
            }
            st.generation = st.generation.wrapping_add(1);
            st.callback.replace(callback)
        };
        drop(old);
    }

    fn take_diagnostic_messages(&self) -> RetainedMessages {
        let mut st = self.lock();
        if st.is_unregistered() {
            st.settle_pending();
        }
        RetainedMessages {
            messages: std::mem::take(&mut st.retained).into_iter().collect(),
            overflow: std::mem::take(&mut st.overflow),
        }
    }
}

/// 背後実装のログのバッファで捨てられた件数。
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DroppedLogCount {
    /// 数えた累計。
    Counted(u64),
    /// 件数を得られない。`Counted(0)` とは別の値。
    Unavailable,
}

/// 捨てられたログの件数を読む trait。`dyn` で使える。既定の method は無い。
pub trait DroppedLogReport {
    /// device ごとの累計を返す。読んでも減らない。
    fn dropped_log_count(&self) -> DroppedLogCount;
}

/// 件数の増えた通知の本文の句。続けて件数の数字を置く。
const DROPPED_LOG_NOTICE: &str = "log messages dropped by a full log buffer: ";

#[derive(Debug, Default)]
struct DroppedLogState {
    /// 数えた累計。飽和加算で増やす。
    total: u64,
    /// まだ通知していない増えた分。
    unreported: u64,
}

/// 捨てられたログの件数を数え、増えた分を診断の口へ知らせる部品。device が 1 つ持つ。
///
/// `record` は件数を足すだけで、利用者の関数を呼ばず panic もしない。別のスレッドから呼べる。
/// `report_increase` は基盤の呼び出しの中から呼び、増えた回ごとに `Warning` を 1 件届ける。
///
/// # Examples
///
/// ```
/// use fandhe_silicon_core::diagnostic_message::{
///     DiagnosticMessageNotify, DiagnosticMessageRouter, DroppedLogCount, DroppedLogCounter,
///     DroppedLogReport, MessageSeverity,
/// };
///
/// let router = DiagnosticMessageRouter::new();
/// let counter = DroppedLogCounter::counting();
/// counter.record(3);
/// counter.report_increase(&router);
/// assert_eq!(counter.dropped_log_count(), DroppedLogCount::Counted(3));
/// let taken = router.take_diagnostic_messages();
/// assert_eq!(taken.messages().len(), 1);
/// assert_eq!(taken.messages()[0].severity(), MessageSeverity::Warning);
/// ```
#[derive(Debug)]
pub struct DroppedLogCounter {
    /// `None` は件数を得られない device。
    state: Option<Mutex<DroppedLogState>>,
}

impl DroppedLogCounter {
    /// 0 件から数える部品を作る。
    pub fn counting() -> Self {
        Self {
            state: Some(Mutex::new(DroppedLogState::default())),
        }
    }

    /// 件数を得られない部品を作る。`record` は何もせず、通知も出ない。
    pub fn unavailable() -> Self {
        Self { state: None }
    }

    /// 毒化していても中身を取り出す。panic しない。
    fn lock(state: &Mutex<DroppedLogState>) -> MutexGuard<'_, DroppedLogState> {
        state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 捨てられた件数を足す。累計は飽和加算で、巻き戻らない。
    pub fn record(&self, dropped: u64) {
        let Some(state) = &self.state else { return };
        let mut st = Self::lock(state);
        st.total = st.total.saturating_add(dropped);
        st.unreported = st.unreported.saturating_add(dropped);
    }

    /// 前回から増えた分があれば、`Warning` を 1 件 `router` へ届ける。基盤の呼び出しの中から呼ぶ。
    ///
    /// 増えていない・件数を得られない部品では何も届けない。
    /// 本文は決まった句と増えた件数の数字だけで、自分の lock を手放してから配る。
    pub fn report_increase(&self, router: &DiagnosticMessageRouter) {
        let Some(state) = &self.state else { return };
        let increase = std::mem::take(&mut Self::lock(state).unreported);
        if increase == 0 {
            return;
        }
        let body = format!("{DROPPED_LOG_NOTICE}{increase}");
        router.deliver(DiagnosticMessage::from_foundation(
            MessageSeverity::Warning,
            &body,
        ));
    }
}

impl DroppedLogReport for DroppedLogCounter {
    fn dropped_log_count(&self) -> DroppedLogCount {
        match &self.state {
            Some(state) => DroppedLogCount::Counted(Self::lock(state).total),
            None => DroppedLogCount::Unavailable,
        }
    }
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

    use std::sync::{Arc, Mutex};

    type Log = Arc<Mutex<Vec<DiagnosticMessage>>>;

    fn msg(severity: MessageSeverity, body: &str) -> DiagnosticMessage {
        DiagnosticMessage::from_foundation(severity, body)
    }

    fn info(i: usize) -> DiagnosticMessage {
        msg(MessageSeverity::Info, &i.to_string())
    }

    fn recorder(router: &DiagnosticMessageRouter) -> Log {
        let log: Log = Arc::default();
        let sink = Arc::clone(&log);
        router.set_diagnostic_message_callback(Box::new(move |m| sink.lock().unwrap().push(m)));
        log
    }

    fn bodies(m: &[DiagnosticMessage]) -> Vec<String> {
        m.iter().map(|m| m.body().to_owned()).collect()
    }

    const ALL: [MessageSeverity; 4] = [
        MessageSeverity::Info,
        MessageSeverity::Warning,
        MessageSeverity::Error,
        MessageSeverity::Fatal,
    ];

    #[test]
    fn unregistered_retains_in_order_and_empties() {
        let r = DiagnosticMessageRouter::new();
        for i in 0..3 {
            r.deliver(info(i));
        }
        let taken = r.take_diagnostic_messages();
        assert_eq!(bodies(taken.messages()), ["0", "1", "2"]);
        for s in ALL {
            assert_eq!(taken.overflow_count(s), 0);
        }
        let again = r.take_diagnostic_messages();
        assert!(again.messages().is_empty());
        assert_eq!(again, RetainedMessages::default());
    }

    #[test]
    fn retention_boundary_counts_by_severity() {
        assert_eq!(MESSAGE_RETENTION_LIMIT, 64);
        let r = DiagnosticMessageRouter::new();
        for i in 0..MESSAGE_RETENTION_LIMIT {
            r.deliver(info(i));
        }
        let t = r.take_diagnostic_messages();
        assert_eq!(t.messages().len(), 64);
        assert_eq!(t.overflow_count(MessageSeverity::Info), 0);
        for i in 0..MESSAGE_RETENTION_LIMIT {
            r.deliver(info(i));
        }
        r.deliver(info(64));
        let t = r.take_diagnostic_messages();
        assert_eq!(t.messages().len(), 64);
        assert_eq!(t.overflow_count(MessageSeverity::Info), 1);
        assert_eq!(t.overflow_count(MessageSeverity::Warning), 0);
    }

    #[test]
    fn overflow_is_counted_per_severity_without_eviction() {
        let r = DiagnosticMessageRouter::new();
        for i in 0..MESSAGE_RETENTION_LIMIT {
            r.deliver(info(i));
        }
        for (n, s) in ALL.into_iter().enumerate() {
            for _ in 0..=n {
                r.deliver(msg(s, "late"));
            }
        }
        let t = r.take_diagnostic_messages();
        assert_eq!(t.messages().len(), 64);
        assert_eq!(t.messages()[0].body(), "0");
        assert_eq!(t.messages()[63].body(), "63");
        for (n, s) in ALL.into_iter().enumerate() {
            assert_eq!(t.overflow_count(s), n as u64 + 1);
        }
    }

    #[test]
    fn queue_and_retained_share_the_limit() {
        let r = DiagnosticMessageRouter::new();
        for i in 0..40 {
            r.deliver(info(i));
        }
        for i in 40..70 {
            r.enqueue(info(i));
        }
        let t = r.take_diagnostic_messages();
        assert_eq!(t.messages().len(), 64);
        assert_eq!(t.messages()[63].body(), "63");
        assert_eq!(t.overflow_count(MessageSeverity::Info), 6);
    }

    #[test]
    fn registered_delivers_each_severity_in_order() {
        let r = DiagnosticMessageRouter::new();
        let log = recorder(&r);
        for s in ALL {
            r.deliver(msg(s, "x"));
        }
        let got: Vec<_> = log.lock().unwrap().iter().map(|m| m.severity()).collect();
        assert_eq!(got, ALL);
        assert!(r.take_diagnostic_messages().messages().is_empty());
    }

    #[test]
    fn messages_before_registration_are_not_handed_over() {
        let r = DiagnosticMessageRouter::new();
        r.deliver(info(0));
        r.enqueue(info(1));
        let log = recorder(&r);
        r.deliver(info(2));
        assert_eq!(bodies(&log.lock().unwrap()), ["2"]);
        assert_eq!(bodies(r.take_diagnostic_messages().messages()), ["0", "1"]);
    }

    #[test]
    fn unregistered_deliver_keeps_enqueue_order() {
        let r = DiagnosticMessageRouter::new();
        r.enqueue(info(0));
        r.deliver(info(1));
        assert_eq!(bodies(r.take_diagnostic_messages().messages()), ["0", "1"]);
        r.enqueue(info(2));
        r.deliver_pending();
        r.deliver(info(3));
        assert_eq!(
            bodies(&r.take_diagnostic_messages().into_messages()),
            ["2", "3"]
        );
    }

    #[test]
    fn enqueue_does_not_call_until_pending_is_delivered() {
        let r = DiagnosticMessageRouter::new();
        let log = recorder(&r);
        r.enqueue(info(0));
        r.enqueue(info(1));
        assert!(log.lock().unwrap().is_empty());
        r.deliver_pending();
        assert_eq!(bodies(&log.lock().unwrap()), ["0", "1"]);
        r.deliver_pending();
        assert_eq!(log.lock().unwrap().len(), 2);
    }

    #[test]
    fn deliver_sends_pending_before_the_new_message() {
        let r = DiagnosticMessageRouter::new();
        let log = recorder(&r);
        r.enqueue(info(0));
        r.deliver(info(1));
        assert_eq!(bodies(&log.lock().unwrap()), ["0", "1"]);
    }

    #[test]
    fn reentrant_calls_are_queued_not_nested() {
        let r = Arc::new(DiagnosticMessageRouter::new());
        let log: Log = Arc::default();
        let depth = Arc::new(Mutex::new((0usize, 0usize)));
        let (r2, sink, d) = (Arc::clone(&r), Arc::clone(&log), Arc::clone(&depth));
        r.set_diagnostic_message_callback(Box::new(move |m| {
            {
                let mut d = d.lock().unwrap();
                d.0 += 1;
                d.1 = d.1.max(d.0);
            }
            if m.body() == "first" {
                r2.deliver(msg(MessageSeverity::Info, "second"));
                r2.deliver_pending();
            }
            sink.lock().unwrap().push(m);
            d.lock().unwrap().0 -= 1;
        }));
        r.deliver(msg(MessageSeverity::Info, "first"));
        assert_eq!(bodies(&log.lock().unwrap()), ["first"]);
        r.deliver_pending();
        assert_eq!(bodies(&log.lock().unwrap()), ["first", "second"]);
        assert_eq!(depth.lock().unwrap().1, 1);
    }

    #[test]
    fn replacing_uses_only_the_later_callback() {
        let r = DiagnosticMessageRouter::new();
        let first = recorder(&r);
        let second = recorder(&r);
        r.deliver(info(0));
        assert!(first.lock().unwrap().is_empty());
        assert_eq!(second.lock().unwrap().len(), 1);
    }

    #[test]
    fn replacing_during_a_call_finishes_the_old_queue() {
        let r = Arc::new(DiagnosticMessageRouter::new());
        let old: Log = Arc::default();
        let new: Log = Arc::default();
        let (r2, sink, new2) = (Arc::clone(&r), Arc::clone(&old), Arc::clone(&new));
        r.set_diagnostic_message_callback(Box::new(move |m| {
            if m.body() == "a" {
                let sink2 = Arc::clone(&new2);
                r2.set_diagnostic_message_callback(Box::new(move |m| {
                    sink2.lock().unwrap().push(m);
                }));
            }
            sink.lock().unwrap().push(m);
        }));
        r.enqueue(info(1));
        r.deliver(msg(MessageSeverity::Info, "a"));
        assert_eq!(bodies(&old.lock().unwrap()), ["1", "a"]);
        r.deliver(info(2));
        assert_eq!(bodies(&new.lock().unwrap()), ["2"]);
        assert_eq!(old.lock().unwrap().len(), 2);
    }

    struct DropCalls(Arc<DiagnosticMessageRouter>);

    impl Drop for DropCalls {
        fn drop(&mut self) {
            self.0.deliver(msg(MessageSeverity::Info, "from drop"));
            self.0.enqueue(msg(MessageSeverity::Info, "from drop"));
        }
    }

    #[test]
    fn dropping_the_old_callback_may_call_the_router() {
        let r = Arc::new(DiagnosticMessageRouter::new());
        let guard = DropCalls(Arc::clone(&r));
        r.set_diagnostic_message_callback(Box::new(move |_| {
            let _keep = &guard;
        }));
        let log = recorder(&r);
        r.deliver(info(0));
        assert_eq!(log.lock().unwrap().len(), 3);
    }

    #[test]
    fn panicking_callback_keeps_registration_and_undelivered_messages() {
        let r = DiagnosticMessageRouter::new();
        let seen: Log = Arc::default();
        let sink = Arc::clone(&seen);
        r.set_diagnostic_message_callback(Box::new(move |m| {
            if m.body() == "boom" {
                panic!("callback failure");
            }
            sink.lock().unwrap().push(m);
        }));
        r.enqueue(info(1));
        r.enqueue(msg(MessageSeverity::Fatal, "boom"));
        r.enqueue(info(2));
        r.enqueue(msg(MessageSeverity::Error, "3"));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            r.deliver_pending();
        }));
        assert!(result.is_err());
        assert_eq!(bodies(&seen.lock().unwrap()), ["1"]);
        r.deliver_pending();
        assert_eq!(bodies(&seen.lock().unwrap()), ["1", "2", "3"]);
    }

    #[test]
    fn restore_counts_what_does_not_fit_by_severity() {
        let r = Arc::new(DiagnosticMessageRouter::new());
        let r2 = Arc::clone(&r);
        r.set_diagnostic_message_callback(Box::new(move |_| {
            for i in 0..MESSAGE_RETENTION_LIMIT {
                r2.enqueue(info(i));
            }
            panic!("callback failure");
        }));
        for s in [
            MessageSeverity::Info,
            MessageSeverity::Warning,
            MessageSeverity::Fatal,
        ] {
            r.enqueue(msg(s, "queued"));
        }
        r.enqueue(msg(MessageSeverity::Fatal, "queued"));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            r.deliver_pending();
        }));
        assert!(result.is_err());
        // 先頭の 1 件は呼びの中で取り出され、残り 3 件が先頭に戻る。新しく積まれた末尾の 3 件が数えられる。
        let mut st = r.lock();
        assert_eq!(st.pending.len(), MESSAGE_RETENTION_LIMIT);
        let head: Vec<_> = st.pending.iter().take(3).map(|m| m.severity()).collect();
        assert_eq!(
            head,
            [
                MessageSeverity::Warning,
                MessageSeverity::Fatal,
                MessageSeverity::Fatal
            ]
        );
        assert_eq!(st.overflow.get(MessageSeverity::Info), 3);
        assert_eq!(st.overflow.get(MessageSeverity::Fatal), 0);
        st.callback = None;
    }

    #[test]
    fn works_through_dyn() {
        let r = DiagnosticMessageRouter::new();
        let notify: &dyn DiagnosticMessageNotify = &r;
        notify.set_diagnostic_message_callback(Box::new(|_| {}));
        assert!(notify.take_diagnostic_messages().messages().is_empty());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn other_thread_enqueue_is_delivered_by_the_calling_thread() {
        let r = DiagnosticMessageRouter::new();
        let main_id = std::thread::current().id();
        let ids = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&ids);
        r.set_diagnostic_message_callback(Box::new(move |_| {
            sink.lock().unwrap().push(std::thread::current().id());
        }));
        std::thread::scope(|s| {
            s.spawn(|| r.enqueue(info(0)));
        });
        assert!(ids.lock().unwrap().is_empty());
        r.deliver_pending();
        assert_eq!(*ids.lock().unwrap(), [main_id]);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn router_is_send_and_sync() {
        fn require<T: Send + Sync>() {}
        require::<DiagnosticMessageRouter>();
    }

    fn notice(n: u64) -> String {
        format!("{DROPPED_LOG_NOTICE}{n}")
    }

    #[test]
    fn dropped_count_values_are_distinct() {
        assert_ne!(DroppedLogCount::Unavailable, DroppedLogCount::Counted(0));
        assert_eq!(
            DroppedLogCounter::counting().dropped_log_count(),
            DroppedLogCount::Counted(0)
        );
        assert_eq!(
            DroppedLogCounter::unavailable().dropped_log_count(),
            DroppedLogCount::Unavailable
        );
    }

    #[test]
    fn report_increase_delivers_warning_per_increase() {
        let router = DiagnosticMessageRouter::new();
        let log = recorder(&router);
        let c = DroppedLogCounter::counting();
        c.record(2);
        c.record(3);
        c.report_increase(&router);
        c.report_increase(&router);
        c.record(1);
        c.report_increase(&router);
        let seen = log.lock().unwrap();
        assert_eq!(bodies(&seen), [notice(5), notice(1)]);
        for m in seen.iter() {
            assert_eq!(m.severity(), MessageSeverity::Warning);
            assert_eq!(m.kind(), None);
            assert_eq!(m.source(), MessageSource::Foundation);
        }
        assert_eq!(c.dropped_log_count(), DroppedLogCount::Counted(6));
    }

    #[test]
    fn record_zero_adds_nothing() {
        let router = DiagnosticMessageRouter::new();
        let log = recorder(&router);
        let c = DroppedLogCounter::counting();
        c.record(0);
        c.report_increase(&router);
        assert!(log.lock().unwrap().is_empty());
        assert_eq!(c.dropped_log_count(), DroppedLogCount::Counted(0));
    }

    #[test]
    fn total_saturates_and_keeps_reporting() {
        let router = DiagnosticMessageRouter::new();
        let log = recorder(&router);
        let c = DroppedLogCounter::counting();
        c.record(u64::MAX);
        c.report_increase(&router);
        c.record(7);
        assert_eq!(c.dropped_log_count(), DroppedLogCount::Counted(u64::MAX));
        c.report_increase(&router);
        assert_eq!(bodies(&log.lock().unwrap()), [notice(u64::MAX), notice(7)]);
    }

    #[test]
    fn unavailable_never_reports() {
        let router = DiagnosticMessageRouter::new();
        let log = recorder(&router);
        let c = DroppedLogCounter::unavailable();
        c.record(5);
        c.report_increase(&router);
        assert_eq!(c.dropped_log_count(), DroppedLogCount::Unavailable);
        assert!(log.lock().unwrap().is_empty());
        assert!(router.take_diagnostic_messages().messages().is_empty());
    }

    #[test]
    fn report_without_callback_is_retained_and_overflow_counted() {
        let router = DiagnosticMessageRouter::new();
        let c = DroppedLogCounter::counting();
        c.record(4);
        c.report_increase(&router);
        let taken = router.take_diagnostic_messages();
        assert_eq!(bodies(taken.messages()), [notice(4)]);

        for i in 0..MESSAGE_RETENTION_LIMIT {
            router.deliver(info(i));
        }
        c.record(1);
        c.report_increase(&router);
        let taken = router.take_diagnostic_messages();
        assert_eq!(taken.messages().len(), MESSAGE_RETENTION_LIMIT);
        assert_eq!(taken.overflow_count(MessageSeverity::Warning), 1);
    }

    #[test]
    fn calls_inside_callback_do_not_block() {
        let router = Arc::new(DiagnosticMessageRouter::new());
        let c = Arc::new(DroppedLogCounter::counting());
        let seen: Log = Arc::default();
        {
            let (r, c, sink) = (Arc::clone(&router), Arc::clone(&c), Arc::clone(&seen));
            router.set_diagnostic_message_callback(Box::new(move |m| {
                let first = sink.lock().unwrap().is_empty();
                sink.lock().unwrap().push(m);
                let _ = c.dropped_log_count();
                if first {
                    c.record(2);
                    c.report_increase(&r);
                }
            }));
        }
        c.record(1);
        c.report_increase(&router);
        router.deliver_pending();
        assert_eq!(bodies(&seen.lock().unwrap()), [notice(1), notice(2)]);
    }

    #[test]
    fn readable_through_dyn() {
        let c = DroppedLogCounter::counting();
        c.record(9);
        let r: &dyn DroppedLogReport = &c;
        assert_eq!(r.dropped_log_count(), DroppedLogCount::Counted(9));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn record_from_other_threads_sums() {
        fn require<T: Send + Sync>() {}
        require::<DroppedLogCounter>();
        let c = DroppedLogCounter::counting();
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| (0..100).for_each(|_| c.record(1)));
            }
        });
        assert_eq!(c.dropped_log_count(), DroppedLogCount::Counted(400));
        let router = DiagnosticMessageRouter::new();
        c.report_increase(&router);
        assert_eq!(
            bodies(router.take_diagnostic_messages().messages()),
            [notice(400)]
        );
    }
}
