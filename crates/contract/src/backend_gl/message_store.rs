//! 診断のメッセージの置き場と、置き場を列挙へ渡す部品（TASK-2600 のポインタ）。
//!
//! GL・EGL の関数もネイティブのポインタも持たない。受けた文を種類と組でためて、古い順に取り出す。中の鍵で順に並べる。鍵を持つ間は GL も EGL も呼ばない。
//! 受けた値を文にする口は、受け取る側のモジュールが持つ（EGL は `egl/messages.rs` の `push`）。

#![forbid(unsafe_code)]

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use fandhe_silicon_core::diagnostic_message::{LogKind, MESSAGE_RETENTION_LIMIT};

use crate::instance::part::{BackendPart, PartList};

/// ためる件数の上限。超えたら古いものから捨てる。診断の口が持つ件数の上限と同じにする。
pub(in crate::backend_gl) const MESSAGE_LIMIT: usize = MESSAGE_RETENTION_LIMIT;

/// 受けたメッセージの置き場。
#[derive(Debug)]
pub(in crate::backend_gl) struct MessageStore {
    stored: Mutex<Stored>,
    /// 捨てた数の文に書く、メッセージの出どころ。
    origin: &'static str,
}

#[derive(Debug)]
struct Stored {
    messages: VecDeque<(LogKind, String)>,
    /// 前に受け取ってから、上限で捨てた数。
    dropped: usize,
}

impl MessageStore {
    pub(in crate::backend_gl) const fn new(origin: &'static str) -> Self {
        Self {
            stored: Mutex::new(Stored {
                messages: VecDeque::new(),
                dropped: 0,
            }),
            origin,
        }
    }

    /// この crate の側の警告を 1 件ためる。件数の上限は、受けたメッセージと同じ。
    pub(in crate::backend_gl) fn warn(&self, body: String) {
        self.keep(LogKind::Warning, body);
    }

    pub(in crate::backend_gl) fn keep(&self, kind: LogKind, body: String) {
        let mut stored = self.stored.lock().unwrap_or_else(PoisonError::into_inner);
        if stored.messages.len() == MESSAGE_LIMIT {
            stored.messages.pop_front();
            stored.dropped = stored.dropped.saturating_add(1);
        }
        stored.messages.push_back((kind, body));
    }

    /// ためたものを古い順に取り出して空にする。捨てたものがあれば、その数の 1 件を先頭に置く。
    #[cfg(any(feature = "sync-request", test))]
    pub(in crate::backend_gl) fn take(&self) -> Vec<(LogKind, String)> {
        let mut stored = self.stored.lock().unwrap_or_else(PoisonError::into_inner);
        let dropped = std::mem::take(&mut stored.dropped);
        let note = (dropped > 0).then(|| {
            let body = format!(
                "{dropped} older {} debug messages were dropped",
                self.origin
            );
            (LogKind::Warning, body)
        });
        note.into_iter().chain(stored.messages.drain(..)).collect()
    }
}

/// 置き場のメッセージを列挙へ渡す部品。adapter は中の部品のものをそのまま返す。
pub(in crate::backend_gl) struct LoggedPart {
    pub(in crate::backend_gl) inner: Arc<dyn BackendPart>,
    /// context と display の破棄の失敗の置き場。instance の旗に依らず渡す。
    pub(in crate::backend_gl) failures: &'static MessageStore,
    /// 受け取る関数が積むメッセージの置き場。検証の旗のときだけ渡す。
    pub(in crate::backend_gl) received: Option<&'static MessageStore>,
}

impl BackendPart for LoggedPart {
    fn adapters(self: Arc<Self>) -> Result<PartList, String> {
        Arc::clone(&self.inner).adapters()
    }

    #[cfg(feature = "sync-request")]
    fn take_logs(&self) -> Vec<(LogKind, String)> {
        let mut logs = self.failures.take();
        logs.extend(self.received.into_iter().flat_map(MessageStore::take));
        logs.extend(self.inner.take_logs());
        logs
    }
}
