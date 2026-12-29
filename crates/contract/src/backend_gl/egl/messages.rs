//! `EGL_KHR_debug` で受けたメッセージを文にする口と、置き場を列挙へ渡す部品（TASK-2599 のポインタ）。
//!
//! EGL の関数もネイティブのポインタも持たない。受け取る関数は、呼び手の値を運ぶ引数を持たず、どのスレッドからも呼ばれうるので、
//! 置き場はプロセスで 1 つの `static` にする。置き場の型は `backend_gl/message_store.rs` にある。

#![forbid(unsafe_code)]

use std::sync::Arc;

use fandhe_silicon_core::diagnostic_message::{LogKind, MESSAGE_BODY_LIMIT};

use crate::backend_gl::message_store::MessageStore;
use crate::instance::part::{BackendPart, PartList};

/// 1 件から写す `command` のバイト数の上限。
pub(super) const COMMAND_BYTES: usize = 128;
/// 1 件から写す `message` のバイト数の上限。本文の上限と同じにして、長い文は本文の側で「切った」と分かるようにする。
pub(super) const TEXT_BYTES: usize = MESSAGE_BODY_LIMIT;

const EGL_DEBUG_MSG_CRITICAL_KHR: i32 = 0x33B9;
const EGL_DEBUG_MSG_ERROR_KHR: i32 = 0x33BA;
const EGL_DEBUG_MSG_WARN_KHR: i32 = 0x33BB;
const EGL_DEBUG_MSG_INFO_KHR: i32 = 0x33BC;
const EGL_TRUE: isize = 1;
const EGL_NONE: isize = 0x3038;

/// `eglDebugMessageControlKHR` の属性。既定で有効なのは critical と error だけなので、4 種を明示して有効にする。
pub(super) const CONTROL_ATTRIBUTES: [isize; 9] = [
    EGL_DEBUG_MSG_CRITICAL_KHR as isize,
    EGL_TRUE,
    EGL_DEBUG_MSG_ERROR_KHR as isize,
    EGL_TRUE,
    EGL_DEBUG_MSG_WARN_KHR as isize,
    EGL_TRUE,
    EGL_DEBUG_MSG_INFO_KHR as isize,
    EGL_TRUE,
    EGL_NONE,
];

/// メッセージの種類の番号を、ログの種類にする。
///
/// critical・error は `Error`、warn は `Warning`、ほかは `Verbose`。
fn log_kind(message_type: i32) -> LogKind {
    match message_type {
        EGL_DEBUG_MSG_CRITICAL_KHR | EGL_DEBUG_MSG_ERROR_KHR => LogKind::Error,
        EGL_DEBUG_MSG_WARN_KHR => LogKind::Warning,
        _ => LogKind::Verbose,
    }
}

impl MessageStore {
    /// 1 件ためる。`command` と `message` は、EGL が null を渡したら `None`。
    pub(super) fn push(
        &self,
        error: u32,
        command: Option<&[u8]>,
        message_type: i32,
        message: Option<&[u8]>,
    ) {
        let text = |bytes: Option<&[u8]>| {
            bytes.map_or_else(
                || "<none>".into(),
                |bytes| String::from_utf8_lossy(bytes).into_owned(),
            )
        };
        let body = format!(
            "EGL debug message: {} error {error:#06X}: {}",
            text(command),
            text(message)
        );
        self.keep(log_kind(message_type), body);
    }
}

/// 置き場のメッセージを列挙へ渡す部品。adapter は中の部品のものをそのまま返す。
pub(super) struct LoggedPart {
    pub(super) inner: Arc<dyn BackendPart>,
    pub(super) store: &'static MessageStore,
}

impl BackendPart for LoggedPart {
    fn adapters(self: Arc<Self>) -> Result<PartList, String> {
        Arc::clone(&self.inner).adapters()
    }

    #[cfg(feature = "sync-request")]
    fn take_logs(&self) -> Vec<(LogKind, String)> {
        let mut logs = self.store.take();
        logs.extend(self.inner.take_logs());
        logs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend_gl::message_store::MESSAGE_LIMIT;

    // GL-27
    #[test]
    fn the_message_type_decides_the_log_kind() {
        let store = MessageStore::new("EGL");
        for message_type in [0x33B9, 0x33BA, 0x33BB, 0x33BC, 0] {
            store.push(0x3000, Some(b"eglSwapBuffers"), message_type, Some(b"text"));
        }
        let kinds: Vec<_> = store.take().into_iter().map(|(kind, _)| kind).collect();
        assert_eq!(
            kinds,
            [
                LogKind::Error,
                LogKind::Error,
                LogKind::Warning,
                LogKind::Verbose,
                LogKind::Verbose
            ]
        );
    }

    #[test]
    fn a_missing_text_is_told_and_taking_empties_the_store() {
        let store = MessageStore::new("EGL");
        store.push(0x300C, None, 0x33BA, None);
        assert_eq!(
            store.take(),
            [(
                LogKind::Error,
                "EGL debug message: <none> error 0x300C: <none>".to_owned()
            )]
        );
        assert_eq!(store.take(), []);
    }

    #[test]
    fn the_oldest_messages_are_dropped_and_counted() {
        let store = MessageStore::new("EGL");
        for number in 0..MESSAGE_LIMIT + 2 {
            let text = number.to_string();
            store.push(0x3000, None, 0x33BB, Some(text.as_bytes()));
        }
        let taken = store.take();
        assert_eq!(taken.len(), MESSAGE_LIMIT + 1);
        assert_eq!(taken[0].1, "2 older EGL debug messages were dropped");
        assert!(taken[1].1.ends_with(": 2"), "{}", taken[1].1);
        // 捨てた数は 1 回だけ出る。
        store.push(0x3000, None, 0x33BB, None);
        assert_eq!(store.take().len(), 1);
    }
}
