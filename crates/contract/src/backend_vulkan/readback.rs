//! Vulkan の非同期の読み戻し `download_async`（TASK-331 のポインタ。説明は `docs/vulkan-download-async.md`）と、
//! 投入の完了を待って読む `download_blocking` の本体（TASK-329 のポインタ。説明は `docs/vulkan-upload-download.md`）。
//!
//! 登録した読み戻しはバッファの表の錠の中の一覧に置く。待つ投入が全部終わったと確かめた後に、同じ錠の中でホストの
//! 領域へ写し、callback は錠を放してから呼ぶ。待つ間のバッファへの書き込みと投入は、同じ錠の中で一覧を見て拒む。
//! 駆動はこの device の呼び出しの中で起き、待ちのスレッドは持たない。`download_blocking` は待つ間のバッファを控えて
//! 同じ拒否に載せ、錠を放して呼び出しのスレッドで待つ（fence の待ちは親の module）。`unsafe` は持たない（写す元の借用は
//! `RawBuffer::bytes_mut`）。

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use fandhe_silicon_core::error::{CompletionState, ContractError};
use fandhe_silicon_core::memory::{BufferHandle, UsageRole};

use super::{
    Buffers, InFlightUses, PanicPayload, QueueState, Submissions, VulkanDevice, access_range,
    keep_first_panic,
};
#[cfg(feature = "native-blocking-wait")]
use super::{IN_USE, ReadRefusal, blocking_read_refusal};
#[cfg(feature = "native-blocking-wait")]
use std::sync::atomic::Ordering;

/// 読み戻しの結果を受ける callback。
pub(super) type ReadbackCallback = Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>;

/// 読み戻しを待つ間のバッファへの書き込み・記録・投入を拒む文言。
const PENDING_READ: &str = "buffer has a download_async read waiting for delivery";

/// `download_blocking` の待ちの間のバッファへの書き込み・記録・投入を拒む文言。
const BLOCKING_READ: &str = "buffer has a download_blocking read in progress";

/// `free`・`destroy` が読み戻しの待ちを取り消すときに callback へ渡す文言。
const CANCELLED_READ: &str = "download_async was cancelled because the buffer was freed";

/// 登録した読み戻しの 1 件。
pub(super) struct PendingRead {
    buffer_id: u64,
    /// 登録したときの device の世代。
    generation: u64,
    /// 読む範囲 `[start, end)`。登録の時点で確保の長さに照らしてある。
    start: usize,
    end: usize,
    /// そのバッファを使った投入のうち、呼び出しの時点で終わりを確かめていなかった番号。
    waits: Vec<u64>,
    /// 呼び出しの時点で確保した結果の領域。配達では確保しない。
    out: Vec<u8>,
    callback: ReadbackCallback,
}

/// 配達する 1 件。
pub(super) struct Delivery {
    /// 登録したときの世代。呼ぶ直前に世代が進んでいれば、値を `DeviceLost` に置き換える。
    generation: u64,
    value: Value,
    callback: ReadbackCallback,
}

/// 配達する値。
enum Value {
    Ready(Result<Vec<u8>, ContractError>),
    Lost,
}

/// 読み戻し 1 件の判定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Judgement {
    /// 待つ投入が残る。
    Wait,
    /// 待つ投入が全部終わったと確かめた。内容を読んでよい。
    Read,
    /// 待つ投入のどれかの完了を確かめられない。内容を読まない。
    Failed,
    /// ロスト。内容を読まない。
    Lost,
}

/// 判定を配達の値にする。
///
/// `copy` は `Read` で範囲が空でないときだけ呼び、範囲の内容を `out` へ写させる。バッファが無ければ `false` を返す。空の
/// 範囲は投入を待たずに配達するので、GPU が書いている途中でありうる領域を借りない。
fn value_of(
    judgement: Judgement,
    range: std::ops::Range<usize>,
    mut out: Vec<u8>,
    copy: impl FnOnce(std::ops::Range<usize>, &mut Vec<u8>) -> bool,
) -> Value {
    match judgement {
        Judgement::Read if range.is_empty() => Value::Ready(Ok(out)),
        Judgement::Read => {
            if copy(range, &mut out) {
                Value::Ready(Ok(out))
            } else {
                Value::Ready(Err(ContractError::InvalidArgument(CANCELLED_READ.into())))
            }
        }
        Judgement::Lost => Value::Lost,
        // 配達できない `Wait` は、破棄の時の「確かめられない」と同じに扱い、内容を読まない。
        Judgement::Failed | Judgement::Wait => Value::Ready(Err(unconfirmed_use("download_async"))),
    }
}

/// バッファを使った投入の完了を確かめられないときに、読み出し `op` が返す失敗。
pub(super) fn unconfirmed_use(op: &'static str) -> ContractError {
    ContractError::BackendFailure {
        op,
        backend: super::BACKEND,
        detail: "completion of a submission using the buffer is not confirmed".into(),
    }
}

/// 判定。順は、世代違い（ロスト）、ロストの印、未完了、完了でない投入、の順。
///
/// 先に全部の番号の状態を取る。状態の取得がロストの印を立てることがあるので、`loss_seen` はその後に読む。
fn judge(
    generation: u64,
    current_generation: u64,
    waits: &[u64],
    state_of: impl Fn(u64) -> CompletionState,
    loss_seen: impl FnOnce() -> bool,
) -> Judgement {
    if generation != current_generation {
        return Judgement::Lost;
    }
    let states: Vec<CompletionState> = waits.iter().map(|&sequence| state_of(sequence)).collect();
    if loss_seen() {
        Judgement::Lost
    } else if states.contains(&CompletionState::Pending) {
        Judgement::Wait
    } else if states.iter().any(|s| *s != CompletionState::Complete) {
        Judgement::Failed
    } else {
        Judgement::Read
    }
}

/// バッファを使った投入 `uses` のうち、呼び出しの時点で終わりを確かめていない番号と、待ちか投入の失敗の印の付いた番号
/// （資源を手放した後も含める）。
///
/// そのバッファを使っていない投入は、終わっていなくても失敗していても含めない。
fn waits_of<G>(submissions: &Submissions<G>, uses: &InFlightUses) -> Vec<u64> {
    uses.sequences
        .iter()
        .copied()
        .filter(|&sequence| submissions.is_remembered(sequence))
        .collect()
}

/// `ids` のどれかに読み戻しの待ち（`download_async` の配達の待ちか、`download_blocking` の呼び出し）があれば
/// `InvalidArgument`。
pub(super) fn check_not_waiting(
    reads: &[PendingRead],
    blocking_reads: &[u64],
    ids: impl IntoIterator<Item = u64>,
) -> Result<(), ContractError> {
    for id in ids {
        if blocking_reads.contains(&id) {
            return Err(ContractError::InvalidArgument(BLOCKING_READ.into()));
        }
        if reads.iter().any(|read| read.buffer_id == id) {
            return Err(ContractError::InvalidArgument(PENDING_READ.into()));
        }
    }
    Ok(())
}

/// `download_blocking` が戻るまで、そのバッファを読み戻しの待ちとして数える印。どの経路で戻っても（panic を含む）落とすときに
/// 1 件外す。
///
/// `Drop` はバッファの表の錠を取るので、その錠の guard より先に宣言した変数で持つ（後に落ちる）。
#[cfg(feature = "native-blocking-wait")]
struct HeldRead<'a> {
    device: &'a VulkanDevice,
    buffer_id: u64,
}

#[cfg(feature = "native-blocking-wait")]
impl Drop for HeldRead<'_> {
    fn drop(&mut self) {
        let mut buffers = self.device.lock();
        let held = &mut buffers.blocking_reads;
        if let Some(index) = held.iter().position(|&id| id == self.buffer_id) {
            held.swap_remove(index);
        }
    }
}

/// `download_blocking` の待つ前の照らしの結果。
#[cfg(feature = "native-blocking-wait")]
enum BlockingStep<'a> {
    /// この呼び出しの中で内容か空が決まった。
    Done(Vec<u8>),
    /// 最後の使いの失敗などでロストと分かった。錠を放してからロストへ移す。
    Lost,
    /// `waits` の投入を待ってから読む。
    Wait {
        start: usize,
        end: usize,
        out: Vec<u8>,
        waits: Vec<u64>,
        hold: HeldRead<'a>,
    },
}

/// そのバッファの読み戻しを一覧から外して返す。
pub(super) fn take_cancelled(
    reads: &mut Vec<PendingRead>,
    buffer_id: u64,
) -> Vec<ReadbackCallback> {
    let (cancelled, kept): (Vec<_>, Vec<_>) = std::mem::take(reads)
        .into_iter()
        .partition(|read| read.buffer_id == buffer_id);
    *reads = kept;
    cancelled.into_iter().map(|read| read.callback).collect()
}

/// 取り消した読み戻しを 1 回ずつ呼ぶ。1 つが panic しても残りを呼び切り、最初の panic の中身を返す。錠を持たずに呼ぶ。
pub(super) fn run_cancelled(callbacks: Vec<ReadbackCallback>) -> Option<PanicPayload> {
    let mut first_panic = None;
    for callback in callbacks {
        let value = Err(ContractError::InvalidArgument(CANCELLED_READ.into()));
        if let Err(payload) = catch_unwind(AssertUnwindSafe(|| callback(value))) {
            keep_first_panic(&mut first_panic, payload);
        }
    }
    first_panic
}

/// 配達を 1 回ずつ呼ぶ。panic の扱いは `run_cancelled` と同じ。錠を持たずに呼ぶ。
///
/// 呼ぶ直前に `read_generation` で世代を読み直し、登録の世代より進んでいれば、内容を渡さず `DeviceLost` を渡す。
pub(super) fn run_deliveries(
    deliveries: Vec<Delivery>,
    read_generation: impl Fn() -> u64,
) -> Option<PanicPayload> {
    let mut first_panic = None;
    for delivery in deliveries {
        let generation = read_generation();
        let value = match delivery.value {
            Value::Ready(value) if delivery.generation >= generation => value,
            _ => Err(ContractError::DeviceLost { generation }),
        };
        let callback = delivery.callback;
        if let Err(payload) = catch_unwind(AssertUnwindSafe(|| callback(value))) {
            keep_first_panic(&mut first_panic, payload);
        }
    }
    first_panic
}

impl VulkanDevice {
    /// `download_async` の本体。呼び出しの時点の拒否・長さ 0・待つ投入の無い読み戻しは、この呼び出しの中で 1 回呼ぶ。
    ///
    /// ほかの読み戻しの配達はしない（ロストへ移った呼び出しで、古い世代の登録を掃くのを除く）。ロストの照らしが呼ぶ
    /// 通知先が panic しても、この callback を呼んでから再送出する。
    pub(super) fn read_back(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
        callback: ReadbackCallback,
    ) {
        let mut first_panic = None;
        let lost = match catch_unwind(AssertUnwindSafe(|| self.check_not_lost())) {
            Ok(checked) => checked,
            Err(payload) => {
                first_panic = Some(payload);
                Err(ContractError::DeviceLost {
                    generation: self.current_generation(),
                })
            }
        };
        let mut slot = Some(callback);
        let started = lost.and_then(|()| self.start_readback(src, src_offset, byte_len, &mut slot));
        // 判定が立てたロストの印は、錠を放した後、callback を呼ぶ前に反映する。
        if let Some(payload) = self.settle_catching() {
            keep_first_panic(&mut first_panic, payload);
        }
        let payload = match started {
            Ok(Some(delivery)) => run_deliveries(vec![delivery], || self.current_generation()),
            Ok(None) => None,
            Err(error) => slot
                .take()
                .and_then(|callback| catch_unwind(AssertUnwindSafe(|| callback(Err(error)))).err()),
        };
        if let Some(payload) = payload {
            keep_first_panic(&mut first_panic, payload);
        }
        if let Some(payload) = first_panic {
            resume_unwind(payload);
        }
    }

    /// `download_blocking` の本体。照らしを全部通してから、そのバッファを使った投入の完了を `wait` で待って読む。
    ///
    /// 待つ番号を決めるのと待ちの控えを置くのは同じバッファの表の錠の中で行うので、その後にこのバッファを使う投入と
    /// `upload` は増えない。`wait` は錠を持たずに 1 回だけ呼ぶ（製品では `wait_for_uses`。試験は待つ間の操作を照らすために
    /// 差し替える）。待ちの間に利用者の関数は呼ばない。ロストへ移る所（通知先と古い世代の登録の配達）は錠の外。
    #[cfg(feature = "native-blocking-wait")]
    pub(super) fn read_after_wait(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
        wait: impl FnOnce(&Self, &[u64]) -> Result<(), ContractError>,
    ) -> Result<Vec<u8>, ContractError> {
        const OP: &str = "download_blocking";
        self.check_not_lost()?;
        let step = {
            let mut guard = self.lock();
            let buffers = &mut *guard;
            let entry = self.entry_mut(&mut buffers.map, src)?;
            buffers.resolves.check_host_access(src.__backend_id())?;
            let (start, end) = access_range(
                OP,
                UsageRole::ReadbackSource,
                entry.usage,
                entry.byte_len,
                src_offset,
                byte_len,
            )?;
            if start == end {
                return Ok(Vec::new());
            }
            // 結果の領域は待つ前に確保する。
            let mut out = Vec::new();
            out.try_reserve_exact(end - start)
                .map_err(|_| ContractError::AllocationFailed {
                    requested_bytes: byte_len,
                })?;
            let mut refusal = None;
            let mut waits = Vec::new();
            // 使った番号を持たないバッファでは、投入済みの表の錠を取らない。
            if entry.uses.newest().is_some() {
                let mut state = self.lock_submit();
                self.reclaim_submitted(&mut state);
                let submissions = &state.submissions;
                // 印の付いた投入は、完了を確かめるまで待たずに使用中とする（終わらない待ちに入らない）。
                if entry.uses.sequences.iter().any(|&used| {
                    submissions.has_wait_failure(used) && submissions.is_unfinished(used)
                }) {
                    return Err(ContractError::InvalidArgument(IN_USE.into()));
                }
                refusal = blocking_read_refusal(submissions, &entry.uses, || {
                    self.loss_seen.load(Ordering::Acquire)
                });
                waits = entry
                    .uses
                    .sequences
                    .iter()
                    .copied()
                    .filter(|&used| submissions.is_unfinished(used))
                    .collect();
            }
            match refusal {
                Some(ReadRefusal::Lost) => BlockingStep::Lost,
                Some(ReadRefusal::Unconfirmed) => return Err(unconfirmed_use(OP)),
                None if waits.is_empty() => {
                    out.extend_from_slice(&entry.raw.bytes_mut()[start..end]);
                    BlockingStep::Done(out)
                }
                None => {
                    buffers.blocking_reads.push(src.__backend_id());
                    BlockingStep::Wait {
                        start,
                        end,
                        out,
                        waits,
                        hold: HeldRead {
                            device: self,
                            buffer_id: src.__backend_id(),
                        },
                    }
                }
            }
        };
        // `_hold` は下のバッファの表の錠の guard より先に宣言するので、guard の後に落ちる。
        let (start, end, mut out, waits, _hold) = match step {
            BlockingStep::Done(out) => return Ok(out),
            BlockingStep::Lost => return Err(self.lost_in_read()),
            BlockingStep::Wait {
                start,
                end,
                out,
                waits,
                hold,
            } => (start, end, out, waits, hold),
        };
        let waited = wait(self, &waits);
        // ロストは待ちの失敗より先に返す。
        self.check_not_lost()?;
        waited?;
        let mut guard = self.lock();
        let buffers = &mut *guard;
        // 待つ間に `free` されたバッファは、表に無いので内容を渡さない。
        let entry = self.entry_mut(&mut buffers.map, src)?;
        let judgement = {
            let mut state = self.lock_submit();
            self.reclaim_submitted(&mut state);
            judge(
                src.__backend_generation(),
                self.current_generation(),
                &waits,
                |sequence| {
                    state
                        .submissions
                        .state_of(sequence, |submitted| self.classify(submitted))
                },
                || self.loss_seen.load(Ordering::Acquire),
            )
        };
        match judgement {
            Judgement::Read => {
                out.extend_from_slice(&entry.raw.bytes_mut()[start..end]);
                Ok(out)
            }
            Judgement::Lost => {
                drop(guard);
                Err(self.lost_in_read())
            }
            Judgement::Wait | Judgement::Failed => Err(unconfirmed_use(OP)),
        }
    }

    /// `download_blocking` がロストを見つけたときの値。ロストへ移る所は利用者の通知先を呼ぶので、錠を持たずに呼ぶ。
    #[cfg(feature = "native-blocking-wait")]
    fn lost_in_read(&self) -> ContractError {
        match self.settle_observed_loss() {
            Err(error) => error,
            Ok(()) => ContractError::DeviceLost {
                generation: self.current_generation(),
            },
        }
    }

    /// 照らして、今渡せるなら `Some`、待つなら一覧に積んで `None`。`Err` では `callback` を取り出さない。
    ///
    /// 照らす順は `download_blocking` と同じ（ロストからの順）で、使用中は拒まない。長さ 0 は待たない。
    fn start_readback(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
        callback: &mut Option<ReadbackCallback>,
    ) -> Result<Option<Delivery>, ContractError> {
        let mut guard = self.lock();
        let buffers = &mut *guard;
        let entry = self.entry_mut(&mut buffers.map, src)?;
        buffers.resolves.check_host_access(src.__backend_id())?;
        let (start, end) = access_range(
            "download_async",
            UsageRole::ReadbackSource,
            entry.usage,
            entry.byte_len,
            src_offset,
            byte_len,
        )?;
        let uses = entry.uses.clone();
        let mut out = Vec::new();
        out.try_reserve_exact(end - start)
            .map_err(|_| ContractError::AllocationFailed {
                requested_bytes: byte_len,
            })?;
        let mut state = self.lock_submit();
        self.reclaim_submitted(&mut state);
        let waits = if start == end {
            Vec::new()
        } else {
            waits_of(&state.submissions, &uses)
        };
        let Some(callback) = callback.take() else {
            return Ok(None);
        };
        let read = PendingRead {
            buffer_id: src.__backend_id(),
            generation: src.__backend_generation(),
            start,
            end,
            waits,
            out,
            callback,
        };
        match self.judge_readback(&read, &state) {
            Judgement::Wait => {
                buffers.reads.push(read);
                Ok(None)
            }
            judgement => Ok(Some(self.deliver_as(buffers, read, judgement))),
        }
    }

    /// 投入済みの表に照らした判定。両方の錠を握って呼ぶ。
    fn judge_readback(&self, read: &PendingRead, state: &QueueState) -> Judgement {
        judge(
            read.generation,
            self.current_generation(),
            &read.waits,
            |sequence| {
                state
                    .submissions
                    .state_of(sequence, |submitted| self.classify(submitted))
            },
            || self.loss_seen.load(std::sync::atomic::Ordering::Acquire),
        )
    }

    /// 判定に従って配達を作る。内容を写すのは、`Read` で範囲が空でないときだけ。バッファの表の錠を握って呼ぶ。
    fn deliver_as(
        &self,
        buffers: &mut Buffers,
        read: PendingRead,
        judgement: Judgement,
    ) -> Delivery {
        let PendingRead {
            buffer_id,
            generation,
            start,
            end,
            out,
            callback,
            ..
        } = read;
        let value = value_of(judgement, start..end, out, |range, out| {
            let Some(entry) = buffers.map.get_mut(&buffer_id) else {
                return false;
            };
            // 待つ投入は全部終わり、待つ間の書き込みと投入は拒んできたので、GPU はこのバッファに書いていない。
            out.extend_from_slice(&entry.raw.bytes_mut()[range]);
            true
        });
        Delivery {
            generation,
            value,
            callback,
        }
    }

    /// 待つ投入が終わった読み戻しを、呼んだスレッドで 1 回ずつ配達し、最初の panic の中身を返す。錠を持たずに呼ぶ。
    pub(super) fn drive_readbacks(&self) -> Option<PanicPayload> {
        let ready = {
            let mut guard = self.lock();
            let buffers = &mut *guard;
            if buffers.reads.is_empty() {
                return None;
            }
            let mut state = self.lock_submit();
            self.reclaim_submitted(&mut state);
            let mut ready = Vec::new();
            for read in std::mem::take(&mut buffers.reads) {
                match self.judge_readback(&read, &state) {
                    Judgement::Wait => buffers.reads.push(read),
                    judgement => ready.push(self.deliver_as(buffers, read, judgement)),
                }
            }
            ready
        };
        let mut first_panic = self.settle_catching();
        if let Some(payload) = run_deliveries(ready, || self.current_generation()) {
            keep_first_panic(&mut first_panic, payload);
        }
        first_panic
    }

    /// device の `Drop` で、残る読み戻しを全部配達の値にする。
    ///
    /// `settled`（queue の仕事を待てた）で `lost` でないときだけ判定し、終わりを確かめた投入だけを待つものは内容を写す。
    pub(super) fn finish_readbacks(&self, settled: bool, lost: bool) -> Vec<Delivery> {
        let mut guard = self.lock();
        let buffers = &mut *guard;
        let state = self.lock_submit();
        std::mem::take(&mut buffers.reads)
            .into_iter()
            .map(|read| {
                let judgement = if !settled || lost {
                    Judgement::Lost
                } else {
                    self.judge_readback(&read, &state)
                };
                self.deliver_as(buffers, read, judgement)
            })
            .collect()
    }

    /// 明示の破棄で、残る読み戻しを、投入の完了を待たずに全部 `DeviceLost` にする。内容は読まない。
    pub(super) fn lose_readbacks(&self) -> Vec<Delivery> {
        std::mem::take(&mut self.lock().reads)
            .into_iter()
            .map(|read| Delivery {
                generation: read.generation,
                value: Value::Lost,
                callback: read.callback,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    fn read(buffer_id: u64, callback: ReadbackCallback) -> PendingRead {
        PendingRead {
            buffer_id,
            generation: 1,
            start: 0,
            end: 4,
            waits: vec![1],
            out: Vec::new(),
            callback,
        }
    }

    #[test]
    fn a_read_is_judged_in_order() {
        use CompletionState::{Complete, Lost, Pending};
        let run = |generation, states: &[CompletionState], seen| {
            let waits: Vec<u64> = (0..states.len() as u64).collect();
            judge(generation, 2, &waits, |s| states[s as usize], || seen)
        };
        assert_eq!(run(2, &[], false), Judgement::Read);
        assert_eq!(run(2, &[Complete, Complete], false), Judgement::Read);
        assert_eq!(run(2, &[Complete, Pending], false), Judgement::Wait);
        assert_eq!(run(2, &[Lost, Pending], false), Judgement::Wait);
        assert_eq!(run(2, &[Lost, Complete], false), Judgement::Failed);
        assert_eq!(run(2, &[Complete, Lost], false), Judgement::Failed);
        assert_eq!(run(2, &[Pending], true), Judgement::Lost);
        assert_eq!(run(2, &[], true), Judgement::Lost);
        assert_eq!(run(1, &[Complete], false), Judgement::Lost);
    }

    /// 配達の値を callback の受ける形にする。`Lost` は `None`。
    fn delivered(value: Value) -> Option<Result<Vec<u8>, ContractError>> {
        match value {
            Value::Ready(result) => Some(result),
            Value::Lost => None,
        }
    }

    #[test]
    fn only_a_confirmed_read_of_a_non_empty_range_touches_the_buffer() {
        let untouched = |judgement, range| {
            delivered(value_of(judgement, range, Vec::new(), |_, _| {
                panic!("the mapped memory must not be borrowed")
            }))
        };
        // 長さ 0 は使用中のバッファでも配達するので、領域に触らない。
        assert_eq!(untouched(Judgement::Read, 4..4), Some(Ok(Vec::new())));
        assert_eq!(untouched(Judgement::Lost, 0..4), None);
        for judgement in [Judgement::Failed, Judgement::Wait] {
            assert_eq!(
                untouched(judgement, 0..4),
                Some(Err(ContractError::BackendFailure {
                    op: "download_async",
                    backend: super::super::BACKEND,
                    detail: "completion of a submission using the buffer is not confirmed".into(),
                }))
            );
        }
        let bytes = [1, 2, 3, 4];
        let read = value_of(Judgement::Read, 1..3, Vec::new(), |range, out| {
            out.extend_from_slice(&bytes[range]);
            true
        });
        assert_eq!(delivered(read), Some(Ok(vec![2, 3])));
        let gone = value_of(Judgement::Read, 0..4, Vec::new(), |_, _| false);
        assert_eq!(
            delivered(gone),
            Some(Err(ContractError::InvalidArgument(CANCELLED_READ.into())))
        );
    }

    use super::super::GroupState;

    /// 通し番号 1〜`count` の投入を積んだ表。表の値は通し番号と同じ数。
    fn submissions(count: u8) -> Submissions<u8> {
        let mut submissions = Submissions::<u8>::new();
        for number in 1..=count {
            submissions.issue(|| Ok(number)).expect("issue");
        }
        submissions
    }

    fn uses(sequences: &[u64]) -> InFlightUses {
        let mut uses = InFlightUses::default();
        for &sequence in sequences {
            uses.add(sequence, |_| true);
        }
        uses
    }

    #[test]
    fn a_submission_that_did_not_use_the_buffer_is_not_waited_for() {
        let mut submissions = submissions(3);
        assert_eq!(waits_of(&submissions, &uses(&[])), Vec::<u64>::new());
        assert_eq!(waits_of(&submissions, &uses(&[2])), [2]);
        // 使っていない投入の待ちが失敗しても、待つ番号にも判定にも入らない。
        submissions.mark_wait_failure(1, ContractError::Timeout);
        let waits = waits_of(&submissions, &uses(&[2]));
        assert_eq!(waits, [2]);
        let state_of = |sequence| submissions.state_of(sequence, |_| GroupState::Completed);
        assert_eq!(judge(1, 1, &waits, state_of, || false), Judgement::Read);
    }

    #[test]
    fn an_earlier_unconfirmed_use_is_waited_for_after_a_later_one_finishes() {
        let mut submissions = submissions(3);
        let used = uses(&[1, 3]);
        let waits = waits_of(&submissions, &used);
        assert_eq!(waits, [1, 3]);
        // 先頭だけが終わっていない。
        let only_first_runs = |&number: &u8| match number {
            1 => GroupState::Pending,
            _ => GroupState::Completed,
        };
        let state_of = |sequence| submissions.state_of(sequence, only_first_runs);
        assert_eq!(judge(1, 1, &waits, state_of, || false), Judgement::Wait);
        // 先の投入の待ちが失敗した後は、後の投入が終わって回収しても、その番号が残り、内容を読まない。
        submissions.mark_wait_failure(1, ContractError::Timeout);
        submissions.reclaim(|_| GroupState::Completed, drop, || false);
        let waits = waits_of(&submissions, &used);
        assert_eq!(waits, [1]);
        let state_of = |sequence| submissions.state_of(sequence, |_| GroupState::Completed);
        assert_eq!(judge(1, 1, &waits, state_of, || false), Judgement::Failed);
    }

    /// 待避した資源を手放した後も、待ちが失敗した番号は待つ番号に残り、内容を読まない。
    #[test]
    fn a_released_wait_failure_still_fails_the_read() {
        let mut submissions = submissions(1);
        submissions.mark_wait_failure(1, ContractError::Timeout);
        let mut released = 0;
        submissions.reclaim(|_| GroupState::Completed, |_| released += 1, || false);
        assert_eq!(released, 1);
        assert!(!submissions.is_unfinished(1));
        let waits = waits_of(&submissions, &uses(&[1]));
        assert_eq!(waits, [1]);
        let state_of = |sequence| submissions.state_of(sequence, |_| GroupState::Completed);
        assert_eq!(judge(1, 1, &waits, state_of, || false), Judgement::Failed);
    }

    /// バッファを書くか使う経路が、待ちの一覧を照らすことを、ソースの呼び出しの数で守る（`upload`・投入・描画の投入・
    /// 描画先からの写しの記録）。
    #[test]
    fn every_path_that_uses_a_buffer_consults_the_waiting_reads() {
        for (source, calls) in [
            (include_str!("../backend_vulkan.rs"), 2),
            (include_str!("render_submit.rs"), 1),
            (include_str!("target_copy.rs"), 1),
        ] {
            assert_eq!(
                source.matches("readback::check_not_waiting(").count(),
                calls
            );
        }
    }

    #[test]
    fn only_a_buffer_with_a_waiting_read_is_refused() {
        let reads = vec![read(7, Box::new(|_| {}))];
        assert!(check_not_waiting(&reads, &[], [1, 2]).is_ok());
        assert_eq!(
            check_not_waiting(&reads, &[], [1, 7]),
            Err(ContractError::InvalidArgument(PENDING_READ.into()))
        );
        let blocking = [3, 3];
        assert!(check_not_waiting(&[], &blocking, [1, 2]).is_ok());
        assert_eq!(
            check_not_waiting(&[], &blocking, [1, 3]),
            Err(ContractError::InvalidArgument(BLOCKING_READ.into()))
        );
    }

    type Seen = Arc<Mutex<Vec<Result<Vec<u8>, ContractError>>>>;

    fn sink(seen: &Seen) -> ReadbackCallback {
        let seen = Arc::clone(seen);
        Box::new(move |result| seen.lock().expect("sink").push(result))
    }

    #[test]
    fn cancelling_takes_only_the_reads_of_the_buffer() {
        let seen = Seen::default();
        let mut reads = vec![
            read(1, sink(&seen)),
            read(2, sink(&seen)),
            read(1, sink(&seen)),
        ];
        let cancelled = take_cancelled(&mut reads, 1);
        assert_eq!(reads.len(), 1);
        assert!(run_cancelled(cancelled).is_none());
        let cancelled = Err(ContractError::InvalidArgument(CANCELLED_READ.into()));
        assert_eq!(*seen.lock().expect("sink"), [cancelled.clone(), cancelled]);
    }

    #[test]
    fn every_delivery_runs_once_after_a_panic_and_a_newer_generation_wins() {
        let seen = Seen::default();
        let delivery = |generation, value, callback| Delivery {
            generation,
            value,
            callback,
        };
        let ready = || Value::Ready(Ok(vec![9]));
        let deliveries = vec![
            delivery(
                2,
                ready(),
                Box::new(|_| -> () { panic!("boom") }) as ReadbackCallback,
            ),
            delivery(2, ready(), sink(&seen)),
            delivery(1, ready(), sink(&seen)),
            delivery(2, Value::Lost, sink(&seen)),
        ];
        assert!(run_deliveries(deliveries, || 2).is_some());
        let lost = Err(ContractError::DeviceLost { generation: 2 });
        assert_eq!(
            *seen.lock().expect("sink"),
            [Ok(vec![9]), lost.clone(), lost]
        );
    }
}

/// 描画の口が要る、待つ間の拒否の試験。`--ignored` を付けたときだけ走る。
#[cfg(all(test, feature = "graphics", feature = "fault-injection"))]
mod device_tests {
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::execution::{CommandQueue, SubmitToken};
    use fandhe_silicon_core::fault::FaultHooks;
    use fandhe_silicon_core::graphics::{GraphicsOps, PixelFormat};
    use fandhe_silicon_core::memory::{BufferUsage, MemoryOps};

    use super::super::open_device;
    use super::super::render_pipeline::render_pipeline_device_tests::admitted_render;
    use super::*;

    const LEN: u64 = 64 * 32 * 4;

    type Seen = Arc<Mutex<Vec<Result<Vec<u8>, ContractError>>>>;

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::Graphics,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    fn buffer(device: &VulkanDevice) -> BufferHandle {
        let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        device.allocate(LEN, usage).expect("allocate")
    }

    /// 門で止めたコピーで `dst` を使用中にして、`dst` の読み戻しを登録する。
    fn waiting_read(device: &VulkanDevice, dst: &BufferHandle) -> (SubmitToken, Seen) {
        let src = buffer(device);
        assert_eq!(device.arm_gate(), Ok(()));
        let mut encoder = device.create_encoder();
        assert_eq!(
            device.copy_buffer_to_buffer(&mut encoder, &src, 0, dst, 0, LEN),
            Ok(())
        );
        let token = device.submit(encoder, &[]).expect("submit");
        let seen = Seen::default();
        let sink = Arc::clone(&seen);
        device.download_async(
            dst,
            0,
            LEN,
            Box::new(move |result| sink.lock().expect("sink").push(result)),
        );
        assert!(seen.lock().expect("sink").is_empty());
        (token, seen)
    }

    fn finish(device: &VulkanDevice, token: SubmitToken, seen: &Seen) {
        assert_eq!(device.open_gate(), Ok(()));
        let start = Instant::now();
        while seen.lock().expect("sink").is_empty() {
            let copy = SubmitToken::__backend_new(
                token.generation,
                token.sequence,
                token.__backend_device_id(),
            );
            let _ = device.poll(copy);
            assert!(start.elapsed() < Duration::from_secs(10), "not delivered");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(seen.lock().expect("sink").len(), 1);
    }

    fn pending_read() -> ContractError {
        ContractError::InvalidArgument(PENDING_READ.into())
    }

    // REND-27
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_target_copy_into_a_waiting_buffer_is_rejected_when_recorded() {
        let d = open();
        let dst = buffer(&d);
        let target = d
            .create_offscreen_target(64, 32, PixelFormat::Rgba8Unorm)
            .expect("create_offscreen_target");
        let (token, seen) = waiting_read(&d, &dst);
        let mut encoder = d.create_encoder();
        assert_eq!(
            d.copy_target_to_buffer(&mut encoder, &target, &dst, 0),
            Err(pending_read())
        );
        finish(&d, token, &seen);
        assert_eq!(
            d.copy_target_to_buffer(&mut encoder, &target, &dst, 0),
            Ok(())
        );
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_target_copy_recorded_before_the_read_is_rejected_at_the_submission() {
        let d = open();
        let dst = buffer(&d);
        let target = d
            .create_offscreen_target(64, 32, PixelFormat::Rgba8Unorm)
            .expect("create_offscreen_target");
        let mut encoder = d.create_encoder();
        assert_eq!(
            d.copy_target_to_buffer(&mut encoder, &target, &dst, 0),
            Ok(())
        );
        let (token, seen) = waiting_read(&d, &dst);
        assert_eq!(d.submit(encoder, &[]).map(|_| ()), Err(pending_read()));
        finish(&d, token, &seen);
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_render_that_uses_a_waiting_vertex_buffer_is_rejected() {
        let d = open();
        let vertices = buffer(&d);
        let target = d
            .create_offscreen_target(64, 32, PixelFormat::Rgba8Unorm)
            .expect("create_offscreen_target");
        let pipeline = admitted_render(&d, true, None);
        let mut encoder = d.create_render_encoder(&target);
        assert_eq!(d.draw(&mut encoder, &pipeline, &vertices, 3), Ok(()));
        let (token, seen) = waiting_read(&d, &vertices);
        assert_eq!(
            d.submit_render(encoder, &[]).map(|_| ()),
            Err(pending_read())
        );
        finish(&d, token, &seen);
    }
}

/// 投入の完了を待つ `download_blocking` の device の要る試験。`--ignored` を付けたときだけ走る。
///
/// `VulkanDevice` は `Sync` でないので、待つ間の操作は、`read_after_wait` の待ちを差し替えて同じスレッドから呼ぶ。
#[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]
mod blocking_read_device_tests {
    use std::cell::Cell;
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;

    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::error::DeviceLostReason;
    use fandhe_silicon_core::execution::{CommandQueue, SubmitToken};
    use fandhe_silicon_core::fault::FaultHooks;
    use fandhe_silicon_core::memory::{BufferUsage, MemoryOps};

    use super::super::open_device;
    use super::*;
    use ash::vk;

    type Delivered = Arc<Mutex<Vec<Result<Vec<u8>, ContractError>>>>;

    const LEN: u64 = 64;
    const OLD: [u8; LEN as usize] = [0xEE; LEN as usize];
    const NEW: [u8; LEN as usize] = [0x5A; LEN as usize];
    /// 門は期限で自分で開くので、開く前に照らせた回が出るまで繰り返す上限。
    const GATE_ATTEMPTS: usize = 8;
    /// 試験 1 本の上限。待ちが戻らないときに止まり続けないためのもの。
    const LIMIT: Duration = Duration::from_secs(60);

    /// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
    fn within(body: impl FnOnce() + Send + 'static) {
        let (sender, receiver) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            body();
            let _ = sender.send(());
        });
        if receiver.recv_timeout(LIMIT) == Err(mpsc::RecvTimeoutError::Timeout) {
            panic!("the test body did not end within {LIMIT:?}");
        }
        if let Err(payload) = handle.join() {
            std::panic::resume_unwind(payload);
        }
    }

    /// 門が開く前に照らせた回（`true`）が出るまで `attempt` を繰り返す。`attempt` は、差し替えた待ちが呼ばれなかった回に
    /// `false` を返す（門が先に開き、待つ投入が無かった回）。
    fn while_gated(attempt: impl FnMut() -> bool) {
        assert!(
            std::iter::repeat_with(attempt)
                .take(GATE_ATTEMPTS)
                .any(|checked| checked),
            "the gate opened too early in every attempt"
        );
    }

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    fn filled(d: &VulkanDevice, bytes: &[u8]) -> BufferHandle {
        let usage = BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let buffer = d.allocate(LEN, usage).expect("allocate");
        assert_eq!(d.upload(&buffer, 0, bytes), Ok(()));
        buffer
    }

    fn copy(d: &VulkanDevice, src: &BufferHandle, dst: &BufferHandle) -> SubmitToken {
        let mut encoder = d.create_encoder();
        assert_eq!(
            d.copy_buffer_to_buffer(&mut encoder, src, 0, dst, 0, LEN),
            Ok(())
        );
        d.submit(encoder, &[]).expect("submit")
    }

    /// 門で止めたコピーで `dst` を使用中にする。
    fn gated_copy(d: &VulkanDevice) -> (BufferHandle, BufferHandle, SubmitToken) {
        let (src, dst) = (filled(d, &NEW), filled(d, &OLD));
        assert_eq!(d.arm_gate(), Ok(()));
        let token = copy(d, &src, &dst);
        (src, dst, token)
    }

    /// 投入がまだ終わっていないか。回収も通知もしない。
    fn running(d: &VulkanDevice, token: &SubmitToken) -> bool {
        let state = d.lock_submit();
        state
            .submissions
            .state_of(token.sequence, |submitted| d.classify(submitted))
            == CompletionState::Pending
    }

    fn duplicate(buffer: &BufferHandle) -> BufferHandle {
        BufferHandle::__backend_new(
            buffer.__backend_generation(),
            buffer.__backend_id(),
            buffer.__backend_device_id(),
            buffer.size(),
            buffer.usage(),
        )
    }

    fn held(d: &VulkanDevice) -> usize {
        d.lock().blocking_reads.len()
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_blocking_read_returns_the_bytes_written_by_the_submission_it_waited_for() {
        within(|| {
            while_gated(|| {
                let d = open();
                let (src, dst, token) = gated_copy(&d);
                let gated = running(&d, &token);
                // 門は開けない（期限で開く）。待たずに読めば `OLD` が返る。
                assert_eq!(d.download_blocking(&dst, 0, LEN), Ok(NEW.to_vec()));
                assert_eq!(d.download_blocking(&src, 0, LEN), Ok(NEW.to_vec()));
                assert_eq!(held(&d), 0);
                gated
            });
        });
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn writes_and_submissions_are_refused_while_a_blocking_read_waits() {
        within(|| {
            while_gated(|| {
                let d = open();
                let (src, dst, token) = gated_copy(&d);
                let other = filled(&d, &OLD);
                let delivered = Delivered::default();
                let sink = Arc::clone(&delivered);
                let mut recorded = d.create_encoder();
                assert_eq!(
                    d.copy_buffer_to_buffer(&mut recorded, &src, 0, &dst, 0, LEN),
                    Ok(())
                );
                let refused = ContractError::InvalidArgument(BLOCKING_READ.into());
                let waited = Cell::new(false);
                let nested_waited = Cell::new(false);
                let read = d.read_after_wait(&dst, 0, LEN, |d, waits| {
                    waited.set(true);
                    assert_eq!(waits, [token.sequence]);
                    assert_eq!(held(d), 1);
                    assert_eq!(d.upload(&dst, 0, &OLD), Err(refused.clone()));
                    assert_eq!(d.submit(recorded, &[]).map(|_| ()), Err(refused.clone()));
                    // ほかの読み戻しは拒まない。
                    let nested = d.read_after_wait(&dst, 0, LEN, |d, waits| {
                        nested_waited.set(true);
                        assert_eq!(held(d), 2);
                        d.wait_for_uses(waits)
                    });
                    assert_eq!(nested, Ok(NEW.to_vec()));
                    assert_eq!(held(d), 1);
                    d.download_async(
                        &dst,
                        0,
                        LEN,
                        Box::new(move |result| sink.lock().expect("sink").push(result)),
                    );
                    // 別のバッファの操作は拒まない。
                    assert_eq!(d.upload(&other, 0, &NEW), Ok(()));
                    copy(d, &src, &other);
                    assert_eq!(d.open_gate(), Ok(()));
                    d.wait_for_uses(waits)
                });
                assert_eq!(read, Ok(NEW.to_vec()));
                if !waited.get() {
                    return false;
                }
                assert_eq!(held(&d), 0);
                let _ = d.poll(token);
                assert_eq!(*delivered.lock().expect("sink"), [Ok(NEW.to_vec())]);
                assert_eq!(d.upload(&dst, 0, &OLD), Ok(()));
                nested_waited.get()
            });
        });
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_blocking_read_does_not_deliver_a_waiting_async_read() {
        within(|| {
            while_gated(|| {
                let d = open();
                let (_src, dst, token) = gated_copy(&d);
                let delivered = Delivered::default();
                let sink = Arc::clone(&delivered);
                d.download_async(
                    &dst,
                    0,
                    LEN,
                    Box::new(move |result| sink.lock().expect("sink").push(result)),
                );
                let completed: Arc<Mutex<Vec<CompletionState>>> = Arc::default();
                let sink = Arc::clone(&completed);
                let registered = SubmitToken::__backend_new(
                    token.generation,
                    token.sequence,
                    token.__backend_device_id(),
                );
                d.on_complete(
                    registered,
                    Box::new(move |state| sink.lock().expect("sink").push(state)),
                );
                let waited = Cell::new(false);
                let read = d.read_after_wait(&dst, 0, LEN, |d, waits| {
                    waited.set(true);
                    assert_eq!(d.open_gate(), Ok(()));
                    d.wait_for_uses(waits)
                });
                assert_eq!(read, Ok(NEW.to_vec()));
                if !waited.get() {
                    return false;
                }
                // 読み戻しの待ちの callback と完了の callback は、`download_blocking` の中では呼ばない。
                assert!(delivered.lock().expect("sink").is_empty());
                assert!(completed.lock().expect("sink").is_empty());
                let _ = d.poll(token);
                assert_eq!(*delivered.lock().expect("sink"), [Ok(NEW.to_vec())]);
                assert_eq!(
                    *completed.lock().expect("sink"),
                    [CompletionState::Complete]
                );
                true
            });
        });
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_blocking_read_waits_for_every_submission_that_uses_the_buffer() {
        within(|| {
            while_gated(|| {
                let d = open();
                let (src, dst, first) = gated_copy(&d);
                let second = copy(&d, &src, &dst);
                let waited = Cell::new(false);
                let read = d.read_after_wait(&dst, 0, LEN, |d, waits| {
                    // 後の投入だけが先に終わって回収される回は数えない。
                    if waits == [first.sequence, second.sequence] {
                        waited.set(true);
                    }
                    assert_eq!(d.open_gate(), Ok(()));
                    d.wait_for_uses(waits)
                });
                assert_eq!(read, Ok(NEW.to_vec()));
                waited.get()
            });
        });
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn an_empty_blocking_read_of_a_used_buffer_does_not_wait() {
        within(|| {
            while_gated(|| {
                let d = open();
                let (_src, dst, token) = gated_copy(&d);
                let read = d.read_after_wait(&dst, LEN, 0, |_, _| panic!("must not wait"));
                let gated = running(&d, &token);
                assert_eq!(read, Ok(Vec::new()));
                assert_eq!(held(&d), 0);
                assert_eq!(d.open_gate(), Ok(()));
                gated
            });
        });
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_buffer_freed_during_a_blocking_read_gives_no_bytes() {
        within(|| {
            while_gated(|| {
                let d = open();
                let (_src, dst, token) = gated_copy(&d);
                let waited = Cell::new(false);
                let read = d.read_after_wait(&dst, 0, LEN, |d, waits| {
                    waited.set(true);
                    d.free(duplicate(&dst));
                    assert_eq!(d.open_gate(), Ok(()));
                    d.wait_for_uses(waits)
                });
                if !waited.get() {
                    return false;
                }
                assert_eq!(
                    read,
                    Err(ContractError::InvalidArgument(
                        "unknown buffer handle".into()
                    ))
                );
                assert_eq!(held(&d), 0);
                assert_eq!(d.poll(token), CompletionState::Complete);
                assert_eq!(d.pending_release_count(), Some(0));
                true
            });
        });
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_loss_during_a_blocking_read_returns_device_lost() {
        within(|| {
            while_gated(|| {
                let d = open();
                let (_src, dst, _token) = gated_copy(&d);
                let waited = Cell::new(false);
                let read = d.read_after_wait(&dst, 0, LEN, |d, waits| {
                    waited.set(true);
                    assert_eq!(d.simulate_device_lost(DeviceLostReason::Unknown), Ok(()));
                    d.wait_for_uses(waits)
                });
                if !waited.get() {
                    return false;
                }
                assert_eq!(
                    read,
                    Err(ContractError::DeviceLost {
                        generation: d.generation(),
                    })
                );
                assert_eq!(held(&d), 0);
                true
            });
        });
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_lost_fence_wait_of_a_blocking_read_moves_the_device() {
        within(|| {
            while_gated(|| {
                let d = open();
                let (_src, dst, token) = gated_copy(&d);
                let waited = Cell::new(false);
                let read = d.read_after_wait(&dst, 0, LEN, |d, waits| {
                    waited.set(true);
                    d.injected_results
                        .lock()
                        .unwrap()
                        .insert("wait_for_fences", vk::Result::ERROR_DEVICE_LOST);
                    d.wait_for_uses(waits)
                });
                if !waited.get() {
                    return false;
                }
                assert_ne!(d.generation(), token.generation);
                assert_eq!(
                    read,
                    Err(ContractError::DeviceLost {
                        generation: d.generation(),
                    })
                );
                assert_eq!(held(&d), 0);
                true
            });
        });
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_panic_during_the_wait_releases_the_buffer() {
        within(|| {
            while_gated(|| {
                let d = open();
                let (_src, dst, token) = gated_copy(&d);
                let waited = Cell::new(false);
                let panicked = catch_unwind(AssertUnwindSafe(|| {
                    d.read_after_wait(&dst, 0, LEN, |_, _| {
                        waited.set(true);
                        panic!("boom")
                    })
                }));
                if !waited.get() {
                    return false;
                }
                assert!(panicked.is_err());
                assert_eq!(held(&d), 0);
                assert_eq!(d.open_gate(), Ok(()));
                assert_eq!(d.wait_blocking(token, None), Ok(()));
                assert_eq!(d.upload(&dst, 0, &OLD), Ok(()));
                true
            });
        });
    }
}
