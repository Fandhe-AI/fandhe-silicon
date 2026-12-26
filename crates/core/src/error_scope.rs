//! 捕捉されなかったエラーの通知の口と、エラーの範囲の種類の型と、それを支える状態を持つ部品の置き場（TASK-140 のポインタ）。
//!
//! 戻り値の経路が無いエラーは、`UncapturedErrorNotify` で登録した関数へ `ContractError` として渡す。
//! 関数が未登録のあいだは `ErrorRouter` が上限つきで値を持ち、`take_uncaptured_errors` で読める。
//! エラーの範囲の開始と終了は `ErrorScopes`・`ErrorScope` が受け持ち、積みは呼んだスレッドごとに持つ。
//! `ErrorFilter::of` は `ContractError` の値から範囲の種類を引く。
//! `ErrorScope::suppressed_count` は、範囲が値を持たずに数えた 2 件目以降の件数を読む。
//! `ReportQueue` は任意のスレッドから積むだけの上限つきの列で、`ErrorRouter::deliver_reports` が呼んだスレッドで配る。
//! 背後実装の API は呼ばない。名前は仮。

use std::collections::{HashMap, VecDeque};
use std::marker::PhantomData;
use std::mem::ManuallyDrop;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, ThreadId};

use crate::error::ContractError;
use crate::validation::ValidationReporter;

/// エラーの範囲の種類。
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorFilter {
    /// 検証の種類。
    Validation,
    /// メモリ不足の種類。
    OutOfMemory,
    /// 内部の種類。
    Internal,
}

impl ErrorFilter {
    /// `error` が当たる種類。どの種類にも当たらない値は `None`。
    ///
    /// ```
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::error_scope::ErrorFilter;
    ///
    /// let oom = ContractError::AllocationFailed { requested_bytes: 16 };
    /// assert_eq!(ErrorFilter::of(&oom), Some(ErrorFilter::OutOfMemory));
    /// assert_eq!(ErrorFilter::of(&ContractError::Timeout), None);
    /// ```
    ///
    /// ```
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::error_scope::ErrorFilter;
    ///
    /// let e = ContractError::PropagatedFailure { op: "dispatch" };
    /// assert_eq!(ErrorFilter::of(&e), Some(ErrorFilter::Internal));
    /// ```
    #[must_use]
    pub fn of(error: &ContractError) -> Option<Self> {
        match error {
            ContractError::ValidationFailed(_)
            | ContractError::InvalidArgument(_)
            | ContractError::DeviceMismatch
            | ContractError::InvalidCombination(_)
            | ContractError::ArtifactRejected { .. }
            | ContractError::PipelineCacheRejected { .. }
            | ContractError::Unsupported { .. }
            | ContractError::CapabilityInsufficient { .. }
            | ContractError::LimitInsufficient { .. }
            | ContractError::DeviceIdentityMismatch { .. }
            | ContractError::UnsupportedExtensionDefault { .. } => Some(Self::Validation),
            ContractError::AllocationFailed { .. } => Some(Self::OutOfMemory),
            ContractError::BackendFailure { .. }
            | ContractError::CapacityExceeded { .. }
            | ContractError::PropagatedFailure { .. } => Some(Self::Internal),
            ContractError::DeviceLost { .. }
            | ContractError::Timeout
            | ContractError::DeviceUnavailable(_) => None,
        }
    }
}

/// 捕捉されなかったエラーを受ける関数。エラーごとに `ContractError` を渡して呼ばれる。
#[cfg(not(target_arch = "wasm32"))]
pub type UncapturedErrorCallback = Box<dyn FnMut(ContractError) + Send>;

/// `UncapturedErrorCallback` の wasm32 版。単一スレッドなので `Send` を要求しない。
#[cfg(target_arch = "wasm32")]
pub type UncapturedErrorCallback = Box<dyn FnMut(ContractError)>;

/// 関数が未登録のあいだ持っておく値と、次の呼び出しで関数へ渡す列の、合わせた件数の上限。
pub const UNCAPTURED_RETENTION_LIMIT: usize = 64;

/// 捕捉されなかったエラーの口を持つ側が実装するトレイト。`dyn` で使える。
pub trait UncapturedErrorNotify {
    /// 捕捉されなかったエラーを受ける関数を登録する。登録済みなら置き換える。
    /// 旧関数の実行中に置き換えても、実行中の呼びは旧関数で自分の列を最後まで渡す。
    fn set_uncaptured_error_callback(&self, callback: UncapturedErrorCallback);

    /// 持っていた値を古い順に返し、上限を超えて数えただけの件数を返す。どちらも空にする。
    fn take_uncaptured_errors(&self) -> (Vec<ContractError>, u64);
}

#[derive(Default)]
struct State {
    callback: Option<UncapturedErrorCallback>,
    /// 登録のたびに増える世代。
    generation: u64,
    /// 関数を取り出して呼んでいる間 true。
    in_call: bool,
    /// 未登録のあいだに持った値（`take` で読める）。
    retained: VecDeque<ContractError>,
    /// 次の呼び出しで関数へ渡す列（`take` では読めない）。
    pending: VecDeque<ContractError>,
    /// 上限を超えて値を持たずに数えた件数。
    overflow: u64,
    /// 呼んだスレッドごとの、開いている範囲の積み（末尾が最も内側）。
    scopes: HashMap<ThreadId, Vec<ScopeEntry>>,
    /// 次に払い出す範囲の識別の値。
    next_scope_id: u64,
}

/// 開いている範囲 1 つ分。値は最初の 1 件だけ持ち、2 件目以降は件数だけ数える。
struct ScopeEntry {
    id: u64,
    filter: ErrorFilter,
    first: Option<ContractError>,
    extra: u64,
}

impl ScopeEntry {
    fn absorb(&mut self, error: ContractError) {
        if self.first.is_none() {
            self.first = Some(error);
        } else {
            self.extra = self.extra.saturating_add(1);
        }
    }
}

impl State {
    fn has_callback(&self) -> bool {
        self.callback.is_some() || self.in_call
    }

    /// `thread` の積みの、種類が合う最も内側の範囲。
    fn innermost_mut(&mut self, thread: ThreadId, kind: ErrorFilter) -> Option<&mut ScopeEntry> {
        self.scopes
            .get_mut(&thread)?
            .iter_mut()
            .rev()
            .find(|e| e.filter == kind)
    }

    fn is_full(&self) -> bool {
        self.retained.len() + self.pending.len() >= UNCAPTURED_RETENTION_LIMIT
    }

    /// 上限に余裕があれば積み、無ければ件数だけ数える。
    fn push_bounded(&mut self, to_pending: bool, error: ContractError) {
        if self.is_full() {
            self.overflow = self.overflow.saturating_add(1);
        } else if to_pending {
            self.pending.push_back(error);
        } else {
            self.retained.push_back(error);
        }
    }
}

#[derive(Default)]
struct QueueState {
    /// 積んだ順の通し番号と値の組。
    items: VecDeque<(u64, ContractError)>,
    /// 次に積む値へ振る通し番号。
    next_seq: u64,
    /// 上限を超えて値を持たずに数えた件数。
    overflow: u64,
}

/// 任意のスレッドから積める、上限つきの列。利用者の関数は呼ばない。
///
/// 持ち手は `ErrorRouter::report_queue` で得る。積んだ値は、`ErrorRouter::deliver_reports` を呼んだスレッドで配られる。
/// 値は `UNCAPTURED_RETENTION_LIMIT` 件まで持ち、超えた分は値を捨てて件数だけ数える。
pub struct ReportQueue {
    state: Mutex<QueueState>,
}

impl ReportQueue {
    /// 毒化していても中身を取り出す。panic しない。
    fn lock(&self) -> MutexGuard<'_, QueueState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 報告を 1 件末尾へ積む。`DeviceLost` は積まず数えない。上限に達していれば値を捨てて件数だけ数える。
    pub fn push(&self, error: ContractError) {
        if matches!(error, ContractError::DeviceLost { .. }) {
            return;
        }
        let mut st = self.lock();
        if st.items.len() < UNCAPTURED_RETENTION_LIMIT {
            let seq = st.next_seq;
            st.next_seq = seq.saturating_add(1);
            st.items.push_back((seq, error));
        } else {
            st.overflow = st.overflow.saturating_add(1);
        }
    }

    /// 通し番号が `limit` より小さい先頭の値を 1 件取り出す。ロックはこの関数の中だけで持つ。
    /// 再入や並行の呼び出しが先に取り出した分は飛ばされ、`limit` 以降の値は取り出さない。
    fn pop_front_before(&self, limit: u64) -> Option<ContractError> {
        let mut st = self.lock();
        match st.items.front() {
            Some(&(seq, _)) if seq < limit => st.items.pop_front().map(|(_, e)| e),
            _ => None,
        }
    }
}

/// 口の部品。背後実装や試験のスタブが持ち、`UncapturedErrorNotify` の実装の中身にする。
pub struct ErrorRouter {
    state: Mutex<State>,
    reports: Arc<ReportQueue>,
    validation: Option<Arc<ValidationReporter>>,
}

impl Default for ErrorRouter {
    fn default() -> Self {
        Self {
            state: Mutex::default(),
            reports: Arc::new(ReportQueue {
                state: Mutex::default(),
            }),
            validation: None,
        }
    }
}

impl ErrorRouter {
    /// 関数が未登録の状態で作る。検証の口にはつながない。
    pub fn new() -> Self {
        Self::default()
    }

    /// 検証の口の部品とつないで作る。`deliver_reports` が検証の報告をそこへ渡す。
    pub fn with_validation(validation: Arc<ValidationReporter>) -> Self {
        Self {
            validation: Some(validation),
            ..Self::default()
        }
    }

    /// 報告を積む列の持ち手。別のスレッドへ渡せる。
    ///
    /// ```
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::error_scope::{ErrorRouter, UncapturedErrorNotify};
    ///
    /// let router = ErrorRouter::new();
    /// router.report_queue().push(ContractError::Timeout);
    /// router.deliver_reports();
    /// assert_eq!(router.take_uncaptured_errors(), (vec![ContractError::Timeout], 0));
    /// ```
    pub fn report_queue(&self) -> Arc<ReportQueue> {
        Arc::clone(&self.reports)
    }

    /// 戻り値の経路が無い報告を 1 件、決まった順で配る。
    ///
    /// 1. 呼んだスレッドの、種類が合う最も内側の範囲
    /// 2. `ValidationFailed` で `validation` があれば、その口
    /// 3. 捕捉されなかったエラーの口（未登録なら保持）
    ///
    /// `DeviceLost` はどこへも入らない。
    pub fn deliver_report(&self, validation: Option<&ValidationReporter>, error: ContractError) {
        let Some(error) = self.capture_unreturned(ErrorFilter::of(&error), error) else {
            return;
        };
        let undelivered = match (error, validation) {
            (ContractError::ValidationFailed(detail), Some(reporter)) => {
                match reporter.try_report(detail) {
                    Ok(()) => return,
                    Err(e) => e,
                }
            }
            (other, _) => other,
        };
        self.deliver_uncaptured(undelivered);
    }

    /// `report_queue` の値を古い順に `deliver_report` で配る。
    ///
    /// 配るのは呼んだ時点までに積まれた値だけで、配る間に積まれた値は、関数の中からの再入や別スレッドの呼び出しがあっても、次の呼び出しへ回る。
    /// 超えて数えた件数は `take_uncaptured_errors` の件数へ足す。
    /// 利用者の関数はどのロックも持たずに呼ぶ。関数が panic しても、配っていない値は列に残る。
    pub fn deliver_reports(&self) {
        let (limit, overflow) = {
            let mut q = self.reports.lock();
            (q.next_seq, std::mem::take(&mut q.overflow))
        };
        if overflow != 0 {
            let mut st = self.lock();
            st.overflow = st.overflow.saturating_add(overflow);
        }
        while let Some(error) = self.reports.pop_front_before(limit) {
            self.deliver_report(self.validation.as_deref(), error);
        }
    }

    /// 毒化していても中身を取り出す。panic しない。
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 戻り値の経路が無いエラーを 1 件受ける。`DeviceLost` は何もしない。
    ///
    /// 関数が登録済みで実行中でなければ、次の呼び出しで渡す列を古い順に先に渡してから、
    /// lock の外で関数を呼ぶ。関数の実行中は次の呼び出しで渡す列に積み、関数は呼ばない。
    /// 未登録なら持っておく列に積む。
    pub fn deliver_uncaptured(&self, error: ContractError) {
        if matches!(error, ContractError::DeviceLost { .. }) {
            return;
        }
        let (cb, generation, queue) = {
            let mut st = self.lock();
            if st.in_call {
                st.push_bounded(true, error);
                return;
            }
            match st.callback.take() {
                Some(cb) => {
                    st.in_call = true;
                    let mut queue = std::mem::take(&mut st.pending);
                    queue.push_back(error);
                    (cb, st.generation, queue)
                }
                None => {
                    st.push_bounded(false, error);
                    return;
                }
            }
        };
        self.run(cb, generation, queue);
    }

    /// 次の呼び出しで渡す列を古い順に、登録された関数へ lock の外で渡す。
    /// 関数の実行中は何もしない。未登録なら、その列を持っておく列の末尾へ移す。
    pub fn deliver_pending(&self) {
        let (cb, generation, queue) = {
            let mut st = self.lock();
            if st.in_call || st.pending.is_empty() {
                return;
            }
            match st.callback.take() {
                Some(cb) => {
                    st.in_call = true;
                    (cb, st.generation, std::mem::take(&mut st.pending))
                }
                None => {
                    let moved = std::mem::take(&mut st.pending);
                    st.retained.extend(moved);
                    return;
                }
            }
        };
        self.run(cb, generation, queue);
    }

    /// 戻り値で返したエラーを、呼んだスレッドの種類が合う最も内側の範囲へ写す。
    ///
    /// `kind` が `None`・合う範囲なし・`DeviceLost` なら何もしない。口・保持の列へは流さない。
    pub fn record_returned(&self, kind: Option<ErrorFilter>, error: &ContractError) {
        let Some(kind) = kind else { return };
        if matches!(error, ContractError::DeviceLost { .. }) {
            return;
        }
        let mut st = self.lock();
        if let Some(entry) = st.innermost_mut(thread::current().id(), kind) {
            entry.absorb(error.clone());
        }
    }

    /// 戻り値の経路が無いエラーを、合う範囲があれば積んで `None` を返す。
    ///
    /// `DeviceLost` は積まず `None`。`kind` が `None` か合う範囲が無ければ `Some(error)` を返し、
    /// 口へ流すかどうかは呼び出し側が決める。
    pub fn capture_unreturned(
        &self,
        kind: Option<ErrorFilter>,
        error: ContractError,
    ) -> Option<ContractError> {
        if matches!(error, ContractError::DeviceLost { .. }) {
            return None;
        }
        let Some(kind) = kind else { return Some(error) };
        let mut st = self.lock();
        match st.innermost_mut(thread::current().id(), kind) {
            Some(entry) => {
                entry.absorb(error);
                None
            }
            None => Some(error),
        }
    }

    /// 取り出した関数で列を古い順に呼ぶ。抜けるとき（panic の巻き戻しを含む）は guard が状態を戻す。
    fn run(&self, cb: UncapturedErrorCallback, generation: u64, queue: VecDeque<ContractError>) {
        let mut guard = RestoreGuard {
            router: self,
            generation,
            cb: Some(cb),
            queue,
        };
        while let Some(error) = guard.queue.pop_front() {
            if let Some(cb) = guard.cb.as_mut() {
                cb(error);
            }
        }
    }
}

/// 呼んでいる間だけ取り出した関数と未配達の列を、抜けるときに状態へ戻す。
/// 呼び切れなかった値は次の呼び出しで渡す列の先頭へ順を保って戻し、上限を超える分は件数に数える。
/// 取り出した時点から登録の世代が変わっていたら関数は戻さず、lock を手放してから破棄する。
struct RestoreGuard<'a> {
    router: &'a ErrorRouter,
    generation: u64,
    cb: Option<UncapturedErrorCallback>,
    queue: VecDeque<ContractError>,
}

impl Drop for RestoreGuard<'_> {
    fn drop(&mut self) {
        let leftover_cb = {
            let mut st = self.router.lock();
            st.in_call = false;
            if !self.queue.is_empty() {
                let mut merged = std::mem::take(&mut self.queue);
                merged.append(&mut st.pending);
                let room = UNCAPTURED_RETENTION_LIMIT.saturating_sub(st.retained.len());
                if merged.len() > room {
                    let dropped = u64::try_from(merged.len() - room).unwrap_or(u64::MAX);
                    st.overflow = st.overflow.saturating_add(dropped);
                    merged.truncate(room);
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

impl UncapturedErrorNotify for ErrorRouter {
    fn set_uncaptured_error_callback(&self, callback: UncapturedErrorCallback) {
        let old = {
            let mut st = self.lock();
            st.generation += 1;
            st.callback.replace(callback)
        };
        drop(old);
    }

    fn take_uncaptured_errors(&self) -> (Vec<ContractError>, u64) {
        let mut st = self.lock();
        let values = std::mem::take(&mut st.retained).into_iter().collect();
        let count = std::mem::take(&mut st.overflow);
        (values, count)
    }
}

/// エラーの範囲を開く側が実装するトレイト。`dyn` で使える。
pub trait ErrorScopes {
    /// 呼んだスレッドの積みの最も内側に範囲を開く。失敗しない。
    fn push_error_scope(&self, filter: ErrorFilter) -> ErrorScope<'_>;
}

impl ErrorScopes for ErrorRouter {
    fn push_error_scope(&self, filter: ErrorFilter) -> ErrorScope<'_> {
        let thread = thread::current().id();
        let mut st = self.lock();
        let id = st.next_scope_id;
        st.next_scope_id = id.wrapping_add(1);
        st.scopes.entry(thread).or_default().push(ScopeEntry {
            id,
            filter,
            first: None,
            extra: 0,
        });
        ErrorScope {
            router: self,
            id,
            thread,
            _not_send: PhantomData,
        }
    }
}

/// 開いている範囲。`pop` で閉じ、閉じずに落とすと外側の同じ種類の範囲か口へ値を退避する。
///
/// 開いたスレッドの積みに属するので `Send`・`Sync` を持たない。
///
/// ```compile_fail,E0277
/// use fandhe_silicon_core::error_scope::{ErrorFilter, ErrorRouter, ErrorScopes};
/// fn require_send<T: Send>(_: T) {}
/// let r = ErrorRouter::new();
/// require_send(r.push_error_scope(ErrorFilter::Validation));
/// ```
///
/// ```
/// use fandhe_silicon_core::error_scope::{ErrorFilter, ErrorRouter, ErrorScopes};
/// let r = ErrorRouter::new();
/// let scope = r.push_error_scope(ErrorFilter::Validation);
/// assert_eq!(scope.pop().unwrap(), None);
/// ```
///
/// 2 件目以降は値を持たず、件数だけ `suppressed_count` で読める。
///
/// ```
/// use fandhe_silicon_core::error_scope::{ErrorFilter, ErrorRouter, ErrorScopes};
/// use fandhe_silicon_core::error::ContractError;
/// let r = ErrorRouter::new();
/// let scope = r.push_error_scope(ErrorFilter::OutOfMemory);
/// for n in [16, 32] {
///     let e = ContractError::AllocationFailed { requested_bytes: n };
///     r.record_returned(ErrorFilter::of(&e), &e);
/// }
/// assert_eq!(scope.suppressed_count(), 1);
/// assert_eq!(
///     scope.pop().unwrap(),
///     Some(ContractError::AllocationFailed { requested_bytes: 16 })
/// );
/// ```
///
/// 閉じた範囲は `pop` が `self` を消費するので、もう一度閉じられない。
///
/// ```compile_fail,E0382
/// use fandhe_silicon_core::error_scope::ErrorScope;
/// fn twice(scope: ErrorScope<'_>) {
///     let _ = scope.pop();
///     let _ = scope.pop();
/// }
/// ```
///
/// 欄が非公開なので、`push_error_scope` を通さずに範囲を組めない。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::error_scope::{ErrorRouter, ErrorScope};
/// use std::marker::PhantomData;
/// use std::thread::ThreadId;
/// fn f(router: &ErrorRouter, thread: ThreadId) {
///     let _ = ErrorScope { router, id: 0, thread, _not_send: PhantomData };
/// }
/// ```
#[must_use]
pub struct ErrorScope<'a> {
    router: &'a ErrorRouter,
    id: u64,
    thread: ThreadId,
    _not_send: PhantomData<*const ()>,
}

impl ErrorScope<'_> {
    /// この範囲が値を持たずに数えた、2 件目以降の件数。範囲は開いたまま。
    ///
    /// `pop` は件数を返さないので、`pop` の前に読む。
    #[must_use]
    pub fn suppressed_count(&self) -> u64 {
        let st = self.router.lock();
        st.scopes
            .get(&self.thread)
            .and_then(|s| s.iter().find(|e| e.id == self.id))
            .map_or(0, |e| e.extra)
    }

    /// 範囲を閉じ、最初に捕捉した値を返す（無ければ `Ok(None)`）。
    ///
    /// 呼んだスレッドの積みの最も内側でなければ `InvalidArgument` を返す。
    /// このとき `self` は消費され、`pop` せずに落とした場合と同じく範囲を外して値を退避する。
    pub fn pop(self) -> Result<Option<ContractError>, ContractError> {
        let st = self.router.lock();
        let innermost = st
            .scopes
            .get(&self.thread)
            .and_then(|s| s.last())
            .is_some_and(|e| e.id == self.id);
        if !innermost {
            // ロックを放してから通常の `Drop`（外側か口への退避）に任せる。
            drop(st);
            return Err(ContractError::InvalidArgument(
                "error scope is not the innermost open scope on this thread".into(),
            ));
        }
        let this = ManuallyDrop::new(self);
        let mut st = st;
        let Some(stack) = st.scopes.get_mut(&this.thread) else {
            return Ok(None);
        };
        let entry = stack.pop();
        if stack.is_empty() {
            st.scopes.remove(&this.thread);
        }
        Ok(entry.and_then(|e| e.first))
    }
}

impl Drop for ErrorScope<'_> {
    fn drop(&mut self) {
        let mut st = self.router.lock();
        let Some(stack) = st.scopes.get_mut(&self.thread) else {
            return;
        };
        let Some(pos) = stack.iter().position(|e| e.id == self.id) else {
            return;
        };
        let entry = stack.remove(pos);
        let outer = stack[..pos]
            .iter_mut()
            .rev()
            .find(|e| e.filter == entry.filter);
        let leftover = match outer {
            Some(outer) => {
                if let Some(first) = entry.first {
                    outer.absorb(first);
                }
                outer.extra = outer.extra.saturating_add(entry.extra);
                None
            }
            None => Some(entry),
        };
        if stack.is_empty() {
            st.scopes.remove(&self.thread);
        }
        if let Some(entry) = leftover {
            if let Some(first) = entry.first {
                let to_pending = st.has_callback();
                st.push_bounded(to_pending, first);
            }
            st.overflow = st.overflow.saturating_add(entry.extra);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{BackendKind, CapabilityLevel, FeatureId};
    use crate::error::IdentityMismatchReason;
    use std::sync::Arc;

    fn err(s: &str) -> ContractError {
        ContractError::ValidationFailed(s.into())
    }

    type Log = Arc<Mutex<Vec<ContractError>>>;

    fn recorder() -> (Log, UncapturedErrorCallback) {
        let log: Log = Arc::default();
        let l = Arc::clone(&log);
        (log, Box::new(move |e| l.lock().unwrap().push(e)))
    }

    #[test]
    fn unregistered_reports_are_retained_oldest_first() {
        let r = ErrorRouter::new();
        r.deliver_uncaptured(err("a"));
        r.deliver_uncaptured(err("b"));
        assert_eq!(r.take_uncaptured_errors(), (vec![err("a"), err("b")], 0));
        assert_eq!(r.take_uncaptured_errors(), (vec![], 0));
    }

    #[test]
    fn retention_is_bounded_and_overflow_is_counted() {
        assert_eq!(UNCAPTURED_RETENTION_LIMIT, 64);
        let r = ErrorRouter::new();
        for i in 0..65 {
            r.deliver_uncaptured(err(&i.to_string()));
        }
        let (values, count) = r.take_uncaptured_errors();
        assert_eq!(values.len(), 64);
        assert_eq!(values[0], err("0"));
        assert_eq!(count, 1);
        assert_eq!(r.take_uncaptured_errors(), (vec![], 0));
    }

    #[test]
    fn registered_callback_receives_and_nothing_is_retained() {
        let r = ErrorRouter::new();
        let (log, cb) = recorder();
        r.set_uncaptured_error_callback(cb);
        r.deliver_uncaptured(err("a"));
        r.deliver_uncaptured(err("b"));
        assert_eq!(*log.lock().unwrap(), vec![err("a"), err("b")]);
        assert_eq!(r.take_uncaptured_errors(), (vec![], 0));
    }

    #[test]
    fn retained_before_registration_is_not_handed_over() {
        let r = ErrorRouter::new();
        r.deliver_uncaptured(err("old"));
        let (log, cb) = recorder();
        r.set_uncaptured_error_callback(cb);
        assert!(log.lock().unwrap().is_empty());
        assert_eq!(r.take_uncaptured_errors(), (vec![err("old")], 0));
    }

    #[test]
    fn later_registration_replaces_earlier() {
        let r = ErrorRouter::new();
        let (first, cb1) = recorder();
        let (second, cb2) = recorder();
        r.set_uncaptured_error_callback(cb1);
        r.set_uncaptured_error_callback(cb2);
        r.deliver_uncaptured(err("a"));
        assert!(first.lock().unwrap().is_empty());
        assert_eq!(*second.lock().unwrap(), vec![err("a")]);
    }

    #[test]
    fn device_lost_goes_nowhere() {
        let r = ErrorRouter::new();
        r.deliver_uncaptured(ContractError::DeviceLost { generation: 1 });
        assert_eq!(r.take_uncaptured_errors(), (vec![], 0));
        let (log, cb) = recorder();
        r.set_uncaptured_error_callback(cb);
        r.deliver_uncaptured(ContractError::DeviceLost { generation: 1 });
        r.deliver_pending();
        assert!(log.lock().unwrap().is_empty());
        assert_eq!(r.take_uncaptured_errors(), (vec![], 0));
    }

    #[test]
    fn report_from_inside_callback_waits_for_next_delivery() {
        let r = Arc::new(ErrorRouter::new());
        let log: Log = Arc::default();
        let (rc, l) = (Arc::clone(&r), Arc::clone(&log));
        r.set_uncaptured_error_callback(Box::new(move |e| {
            let first = l.lock().unwrap().is_empty();
            l.lock().unwrap().push(e);
            if first {
                rc.deliver_uncaptured(err("inner"));
            }
        }));
        r.deliver_uncaptured(err("outer"));
        assert_eq!(*log.lock().unwrap(), vec![err("outer")]);
        assert_eq!(r.take_uncaptured_errors(), (vec![], 0));
        r.deliver_pending();
        assert_eq!(*log.lock().unwrap(), vec![err("outer"), err("inner")]);
        r.deliver_pending();
        assert_eq!(log.lock().unwrap().len(), 2);
    }

    #[test]
    fn registration_survives_a_panicking_callback() {
        let r = ErrorRouter::new();
        let log: Log = Arc::default();
        let l = Arc::clone(&log);
        r.set_uncaptured_error_callback(Box::new(move |e| {
            if e == err("boom") {
                panic!("callback panic");
            }
            l.lock().unwrap().push(e);
        }));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            r.deliver_uncaptured(err("boom"));
        }));
        assert!(result.is_err());
        r.deliver_uncaptured(err("after"));
        assert_eq!(*log.lock().unwrap(), vec![err("after")]);
    }

    #[test]
    fn unfinished_values_return_in_order_after_a_panic() {
        let r = ErrorRouter::new();
        let log: Log = Arc::default();
        let l = Arc::clone(&log);
        r.set_uncaptured_error_callback(Box::new(move |e| {
            if e == err("boom") {
                panic!("callback panic");
            }
            l.lock().unwrap().push(e);
        }));
        // 実行中の印を立てて、次の呼び出しで渡す列に 3 件積む。
        r.lock().in_call = true;
        r.deliver_uncaptured(err("boom"));
        r.deliver_uncaptured(err("x"));
        r.deliver_uncaptured(err("y"));
        r.lock().in_call = false;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            r.deliver_pending();
        }));
        assert!(result.is_err());
        assert!(log.lock().unwrap().is_empty());
        r.deliver_pending();
        assert_eq!(*log.lock().unwrap(), vec![err("x"), err("y")]);
    }

    #[test]
    fn replacing_callback_during_call_finishes_old_queue_then_uses_new() {
        let r = Arc::new(ErrorRouter::new());
        let old_log: Log = Arc::default();
        let (new_log, new_cb) = recorder();
        let new_cb = Arc::new(Mutex::new(Some(new_cb)));
        let (rc, l) = (Arc::clone(&r), Arc::clone(&old_log));
        r.set_uncaptured_error_callback(Box::new(move |e| {
            l.lock().unwrap().push(e);
            if let Some(cb) = new_cb.lock().unwrap().take() {
                rc.set_uncaptured_error_callback(cb);
            }
        }));
        // 次の呼び出しで渡す列に 2 件積んでから、旧関数で 3 件をまとめて渡す。
        r.lock().in_call = true;
        r.deliver_uncaptured(err("p1"));
        r.deliver_uncaptured(err("p2"));
        r.lock().in_call = false;
        r.deliver_uncaptured(err("a"));
        assert_eq!(
            *old_log.lock().unwrap(),
            vec![err("p1"), err("p2"), err("a")]
        );
        assert!(new_log.lock().unwrap().is_empty());
        r.deliver_uncaptured(err("z"));
        assert_eq!(old_log.lock().unwrap().len(), 3);
        assert_eq!(*new_log.lock().unwrap(), vec![err("z")]);
    }

    #[test]
    fn pending_values_are_delivered_before_a_new_report() {
        let r = ErrorRouter::new();
        r.lock().in_call = true;
        r.deliver_uncaptured(err("p1"));
        r.deliver_uncaptured(err("p2"));
        r.lock().in_call = false;
        let (log, cb) = recorder();
        r.set_uncaptured_error_callback(cb);
        r.deliver_uncaptured(err("n"));
        assert_eq!(*log.lock().unwrap(), vec![err("p1"), err("p2"), err("n")]);
        assert!(r.lock().pending.is_empty());
    }

    #[test]
    fn deliver_pending_inside_callback_does_nothing() {
        let r = Arc::new(ErrorRouter::new());
        let log: Log = Arc::default();
        let (rc, l) = (Arc::clone(&r), Arc::clone(&log));
        r.set_uncaptured_error_callback(Box::new(move |e| {
            let first = l.lock().unwrap().is_empty();
            l.lock().unwrap().push(e);
            if first {
                rc.deliver_uncaptured(err("inner"));
                rc.deliver_pending();
                assert_eq!(l.lock().unwrap().len(), 1);
            }
        }));
        r.deliver_uncaptured(err("outer"));
        assert_eq!(*log.lock().unwrap(), vec![err("outer")]);
        r.deliver_pending();
        assert_eq!(*log.lock().unwrap(), vec![err("outer"), err("inner")]);
    }

    fn scoped(r: &ErrorRouter, k: ErrorFilter, s: &str) -> Option<ContractError> {
        r.capture_unreturned(Some(k), err(s))
    }

    use ErrorFilter::{Internal, OutOfMemory, Validation};

    #[test]
    fn empty_scope_pops_none() {
        let r = ErrorRouter::new();
        assert_eq!(r.push_error_scope(Validation).pop().unwrap(), None);
    }

    #[test]
    fn captured_value_returns_from_pop_not_to_callback() {
        let r = ErrorRouter::new();
        let (log, cb) = recorder();
        r.set_uncaptured_error_callback(cb);
        let s = r.push_error_scope(Validation);
        assert_eq!(scoped(&r, Validation, "a"), None);
        assert_eq!(scoped(&r, Validation, "b"), None);
        assert_eq!(s.pop().unwrap(), Some(err("a")));
        assert!(log.lock().unwrap().is_empty());
        assert_eq!(r.take_uncaptured_errors(), (vec![], 0));
    }

    #[test]
    fn mismatched_kind_is_skipped_and_none_or_no_scope_returns_value() {
        let r = ErrorRouter::new();
        assert_eq!(scoped(&r, Validation, "x"), Some(err("x")));
        let outer = r.push_error_scope(Validation);
        let inner = r.push_error_scope(OutOfMemory);
        assert_eq!(scoped(&r, Validation, "a"), None);
        assert_eq!(r.capture_unreturned(None, err("n")), Some(err("n")));
        assert_eq!(inner.pop().unwrap(), None);
        assert_eq!(outer.pop().unwrap(), Some(err("a")));
    }

    #[test]
    fn nested_scopes_capture_innermost() {
        let r = ErrorRouter::new();
        let outer = r.push_error_scope(Validation);
        let inner = r.push_error_scope(Validation);
        scoped(&r, Validation, "a");
        assert_eq!(inner.pop().unwrap(), Some(err("a")));
        assert_eq!(outer.pop().unwrap(), None);
    }

    #[test]
    fn record_returned_maps_to_scope_and_ignores_without() {
        let r = ErrorRouter::new();
        r.record_returned(Some(Validation), &err("a"));
        assert_eq!(r.take_uncaptured_errors(), (vec![], 0));
        let s = r.push_error_scope(Validation);
        r.record_returned(Some(Validation), &err("a"));
        r.record_returned(Some(Validation), &err("b"));
        r.record_returned(None, &err("c"));
        r.record_returned(Some(Internal), &err("d"));
        assert_eq!(s.pop().unwrap(), Some(err("a")));
    }

    #[test]
    fn non_innermost_pop_is_rejected_and_inner_keeps_working() {
        let r = ErrorRouter::new();
        let outer = r.push_error_scope(Validation);
        let inner = r.push_error_scope(Validation);
        assert!(matches!(
            outer.pop(),
            Err(ContractError::InvalidArgument(_))
        ));
        scoped(&r, Validation, "a");
        assert_eq!(inner.pop().unwrap(), Some(err("a")));
        // 拒まれた範囲は外れており、後のエラーは吸われず口へ届く。
        assert_eq!(
            r.capture_unreturned(Some(Validation), err("b")),
            Some(err("b"))
        );
    }

    #[test]
    fn rejected_pop_moves_value_out_like_drop() {
        let r = ErrorRouter::new();
        let top = r.push_error_scope(Validation);
        let outer = r.push_error_scope(Validation);
        // inner を開く前に outer へエラーを捕捉させ、拒まれた pop が退避する値を持たせる。
        scoped(&r, Validation, "a");
        let inner = r.push_error_scope(Validation);
        assert!(outer.pop().is_err());
        assert_eq!(inner.pop().unwrap(), None);
        assert_eq!(top.pop().unwrap(), Some(err("a")));
        assert_eq!(r.take_uncaptured_errors(), (vec![], 0));
    }

    #[test]
    fn dropped_inner_value_moves_to_outer_same_kind() {
        let r = ErrorRouter::new();
        let outer = r.push_error_scope(Validation);
        let mid = r.push_error_scope(Internal);
        let inner = r.push_error_scope(Validation);
        scoped(&r, Validation, "a");
        drop(inner);
        drop(mid);
        assert_eq!(outer.pop().unwrap(), Some(err("a")));
        assert_eq!(r.take_uncaptured_errors(), (vec![], 0));
    }

    #[test]
    fn dropped_scope_without_outer_goes_to_retained_when_unregistered() {
        let r = ErrorRouter::new();
        let s = r.push_error_scope(Validation);
        scoped(&r, Validation, "a");
        scoped(&r, Validation, "b");
        drop(s);
        assert_eq!(r.take_uncaptured_errors(), (vec![err("a")], 1));
    }

    #[test]
    fn dropped_scope_without_outer_goes_to_pending_when_registered() {
        let r = ErrorRouter::new();
        let (log, cb) = recorder();
        r.set_uncaptured_error_callback(cb);
        let s = r.push_error_scope(Validation);
        scoped(&r, Validation, "a");
        drop(s);
        assert!(log.lock().unwrap().is_empty());
        assert_eq!(r.take_uncaptured_errors(), (vec![], 0));
        r.deliver_pending();
        assert_eq!(*log.lock().unwrap(), vec![err("a")]);
    }

    #[test]
    fn dropping_non_innermost_removes_only_that_scope() {
        let r = ErrorRouter::new();
        let outer = r.push_error_scope(Validation);
        let inner = r.push_error_scope(OutOfMemory);
        drop(outer);
        scoped(&r, OutOfMemory, "a");
        assert_eq!(inner.pop().unwrap(), Some(err("a")));
    }

    #[test]
    fn device_lost_never_enters_a_scope() {
        let r = ErrorRouter::new();
        let s = r.push_error_scope(Validation);
        let lost = ContractError::DeviceLost { generation: 1 };
        assert_eq!(r.capture_unreturned(Some(Validation), lost.clone()), None);
        r.record_returned(Some(Validation), &lost);
        assert_eq!(s.pop().unwrap(), None);
        assert_eq!(r.take_uncaptured_errors(), (vec![], 0));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn scopes_are_per_thread() {
        let r = ErrorRouter::new();
        let (tx, rx) = std::sync::mpsc::channel();
        let (tx2, rx2) = std::sync::mpsc::channel::<()>();
        let rr = &r;
        std::thread::scope(|sc| {
            sc.spawn(move || {
                let s = rr.push_error_scope(Validation);
                tx.send(()).unwrap();
                rx2.recv().unwrap();
                assert_eq!(s.pop().unwrap(), None);
            });
            rx.recv().unwrap();
            assert_eq!(scoped(&r, Validation, "a"), Some(err("a")));
            tx2.send(()).unwrap();
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn router_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<ErrorRouter>();
    }

    #[test]
    fn every_contract_error_value_maps_to_the_expected_filter() {
        let table: Vec<(ContractError, Option<ErrorFilter>)> = vec![
            (
                ContractError::ValidationFailed("a".into()),
                Some(Validation),
            ),
            (ContractError::InvalidArgument("a".into()), Some(Validation)),
            (ContractError::DeviceMismatch, Some(Validation)),
            (
                ContractError::InvalidCombination("a".into()),
                Some(Validation),
            ),
            (
                ContractError::ArtifactRejected {
                    kind: "k",
                    reason: "r".into(),
                },
                Some(Validation),
            ),
            (
                ContractError::Unsupported {
                    op: "o",
                    backend: BackendKind::Metal,
                },
                Some(Validation),
            ),
            (
                ContractError::CapabilityInsufficient {
                    feature: FeatureId("f"),
                    required: CapabilityLevel::S3,
                    actual: CapabilityLevel::S0,
                },
                Some(Validation),
            ),
            (
                ContractError::DeviceIdentityMismatch {
                    reason: IdentityMismatchReason::Mismatch,
                },
                Some(Validation),
            ),
            (
                ContractError::UnsupportedExtensionDefault { op: "o" },
                Some(Validation),
            ),
            (
                ContractError::AllocationFailed { requested_bytes: 8 },
                Some(OutOfMemory),
            ),
            (
                ContractError::BackendFailure {
                    op: "o",
                    backend: BackendKind::Vulkan,
                    detail: "d".into(),
                },
                Some(Internal),
            ),
            (
                ContractError::CapacityExceeded {
                    op: "o",
                    backend: BackendKind::Cuda,
                    capacity: 4,
                },
                Some(Internal),
            ),
            (ContractError::PropagatedFailure { op: "o" }, Some(Internal)),
            (
                ContractError::LimitInsufficient {
                    limit: crate::value_key::ValueKey("limit:test"),
                    required: 8,
                    actual: Some(4),
                },
                Some(Validation),
            ),
            (
                ContractError::PipelineCacheRejected {
                    reason: crate::pipeline_cache::PipelineCacheRejectReason::OtherDevice,
                },
                Some(Validation),
            ),
            (ContractError::DeviceLost { generation: 1 }, None),
            (ContractError::Timeout, None),
            (ContractError::DeviceUnavailable("a".into()), None),
        ];
        assert_eq!(table.len(), 18);
        let kinds: std::collections::HashSet<_> = table
            .iter()
            .map(|(e, _)| std::mem::discriminant(e))
            .collect();
        assert_eq!(kinds.len(), 18);
        for (e, want) in &table {
            assert_eq!(ErrorFilter::of(e), *want, "{e:?}");
        }
        let count = |k: Option<ErrorFilter>| table.iter().filter(|(_, w)| *w == k).count();
        assert_eq!(count(Some(Validation)), 11);
        assert_eq!(count(Some(OutOfMemory)), 1);
        assert_eq!(count(Some(Internal)), 3);
        assert_eq!(count(None), 3);
    }

    #[test]
    fn suppressed_count_saturates_at_max() {
        let r = ErrorRouter::new();
        let scope = r.push_error_scope(Validation);
        assert_eq!(scoped(&r, Validation, "a"), None);
        r.lock()
            .innermost_mut(thread::current().id(), Validation)
            .unwrap()
            .extra = u64::MAX;
        assert_eq!(scoped(&r, Validation, "b"), None);
        assert_eq!(scope.suppressed_count(), u64::MAX);
        assert_eq!(scope.pop().unwrap(), Some(err("a")));
    }

    #[test]
    fn suppressed_count_reads_a_non_innermost_scope() {
        let r = ErrorRouter::new();
        let outer = r.push_error_scope(Validation);
        assert_eq!(outer.suppressed_count(), 0);
        for s in ["a", "b", "c"] {
            assert_eq!(scoped(&r, Validation, s), None);
        }
        let inner = r.push_error_scope(Validation);
        assert_eq!(scoped(&r, Validation, "d"), None);
        assert_eq!(outer.suppressed_count(), 2);
        assert_eq!(inner.suppressed_count(), 0);
        assert_eq!(inner.pop().unwrap(), Some(err("d")));
        assert_eq!(outer.pop().unwrap(), Some(err("a")));
    }
}
