//! fence の完了した値と、待っている sync の一覧を持つ子モジュール（TASK-2692 のポインタ）。
//!
//! fence の型は GL を呼ばず、sync の作成・状態・使用中か・削除を、呼ぶ側が渡す関数で受ける。
//! 完了を待つ `wait` だけは、context の順番を取って GL を呼ぶ。

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "fence status queries and some waits have no caller in product code"
    )
)]

use std::sync::Arc;
use std::time::Duration;

use fandhe_silicon_core::error::ContractError;

use super::context::{Entered, SharedContext};
use super::gl::{SyncObject, WaitStatus};

/// 1 回の `client_wait_sync` に渡す時間の上限（10 ミリ秒）。
const SLICE_NS: u32 = 10_000_000;

/// signal した値と、その完了を知らせる sync。
#[derive(Debug)]
struct Pending<S> {
    value: u64,
    sync: S,
}

/// 待ちを始めるときの、fence の答え。
#[derive(Debug)]
pub(super) enum Waiting<S> {
    /// 値は完了している。GL を呼ばずに終える。
    Completed,
    /// その値以上の signal が無い。
    NotSignaled,
    /// 待つ相手がある。
    For(Waiter<S>),
}

/// 待つ側が持つもの。作るのは `Fence::waiting` だけで、`value` は相手の sync の値を超えない。
#[derive(Debug)]
pub(super) struct Waiter<S> {
    /// 待つ相手。参照を 1 つ持つ。
    sync: Arc<S>,
    /// 待つ値。
    value: u64,
}

impl<S> Waiter<S> {
    /// 待つ相手の sync。
    pub(super) fn sync(&self) -> &S {
        &self.sync
    }

    /// 参照を手放す。最後の参照なら中身を返す。同時に手放しても、中身を受けるのは 1 つだけ。
    pub(super) fn release(self) -> Option<S> {
        Arc::into_inner(self.sync)
    }
}

/// fence を待った結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WaitOutcome {
    /// 値は完了した。
    Completed,
    /// その値以上の signal が無い。
    NotSignaled,
    /// 時間内に完了しなかった。
    TimedOut,
    /// GL が待てなかったと答えた。
    Failed,
    /// GL が上のどれでもない値を返した。
    Unexpected(u32),
    /// 違う context の sync なので、GL を呼ばなかった。
    OtherContext,
}

/// `waiting` が返す相手の完了を、`timeout` まで待つ。
///
/// - 指定が無ければ `u32::MAX` ナノ秒、あっても `u32::MAX` に切り詰め、さらに `i32::MAX` 以下にした時間を、合計の上限にする。
/// - 1 回の `client_wait_sync` には `SLICE_NS` 以下を渡し、そのつど `enter` で順番を取り直して、呼んだ後に放す。
///   渡した時間の合計は上限を超えない。指定が 0 でも 1 回は呼ぶ。順番を待った時間は、合計に入らない。
/// - `enter` は `context` の順番を取る。失敗したら、その値を返して、以後の GL を呼ばない。
/// - `waiting` と `completed` は、順番を持たずに呼ぶ。呼ぶ側が fence の錠を取るのはこの 2 つの中だけにし、返る前に放す
///   （錠の順は、順番の次に fence の錠）。呼ぶスレッドは順番を持たないこと。
/// - 完了を確かめたら `completed` を呼ぶ。
/// - 終わりに相手の参照を手放す。最後の参照（fence が壊された後）なら、順番を取り直して sync を消す。
///   順番が取れないか、違う context の sync なら、消さずに残す。`enter` の失敗で返るときも残す。
pub(super) fn wait<'c, E>(
    context: &SharedContext,
    mut enter: impl FnMut() -> Result<Entered<'c>, E>,
    timeout: Option<Duration>,
    waiting: impl FnOnce() -> Waiting<SyncObject>,
    completed: impl FnOnce(&Waiter<SyncObject>),
) -> Result<WaitOutcome, E> {
    let waiter = match waiting() {
        Waiting::Completed => return Ok(WaitOutcome::Completed),
        Waiting::NotSignaled => return Ok(WaitOutcome::NotSignaled),
        Waiting::For(waiter) => waiter,
    };
    let total = timeout.map_or(u32::MAX, |timeout| {
        u32::try_from(timeout.as_nanos()).unwrap_or(u32::MAX)
    });
    let mut left = total.min(i32::MAX.unsigned_abs());
    let outcome = loop {
        let slice = left.min(SLICE_NS);
        // 順番は、この文の終わりで放す。
        let status = enter()?.client_wait_sync(waiter.sync(), slice);
        left -= slice;
        break match status {
            WaitStatus::Signaled => WaitOutcome::Completed,
            WaitStatus::TimedOut if left > 0 => {
                context.let_waiting_threads_go_first();
                continue;
            }
            WaitStatus::TimedOut => WaitOutcome::TimedOut,
            WaitStatus::Failed => WaitOutcome::Failed,
            WaitStatus::Unexpected(value) => WaitOutcome::Unexpected(value),
            WaitStatus::OtherContext => WaitOutcome::OtherContext,
        };
    };
    if outcome == WaitOutcome::Completed {
        completed(&waiter);
    }
    if let Some(sync) = waiter.release()
        && let Ok(gl) = enter()
    {
        // 違う context の sync は返ってくる。GL を呼ばずに落とす。
        drop(gl.delete_sync(sync));
    }
    Ok(outcome)
}

/// 投入の完了を値で知らせる fence。`S` は sync 1 つの持ち主。
///
/// sync の削除は GL の呼び出しなので、落とすだけでは消えない。終わりに `destroy` を呼ぶ。
#[derive(Debug)]
#[must_use = "dropping a fence does not delete its pending syncs"]
pub(super) struct Fence<S> {
    /// 完了した値。小さくならない。
    completed: u64,
    /// 待っている sync。値の小さい順。
    pending: Vec<Pending<S>>,
}

impl<S> Default for Fence<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S> Fence<S> {
    /// 完了した値が 0 で、待っている sync を持たない fence を作る。
    pub(super) const fn new() -> Self {
        Self {
            completed: 0,
            pending: Vec::new(),
        }
    }

    /// `create` で sync を作り、`value` とともに待っている sync の一覧へ足す。
    ///
    /// - エラー: `value` が前に signal した値と完了した値より大きくなければ、`create` を呼ばずに `InvalidArgument`。`create` の失敗はそのまま返す。
    /// - 失敗したときは一覧を変えない。
    pub(super) fn signal(
        &mut self,
        value: u64,
        create: impl FnOnce() -> Result<S, ContractError>,
    ) -> Result<(), ContractError> {
        let last = self.pending.last().map_or(0, |pending| pending.value);
        let last = last.max(self.completed);
        if value <= last {
            return Err(ContractError::InvalidArgument(format!(
                "fence value {value} is not greater than {last}"
            )));
        }
        let sync = create()?;
        self.pending.push(Pending { value, sync });
        Ok(())
    }

    /// 完了した値を進めて返す。
    ///
    /// 待っている sync を古い順に `signaled` で確かめ、最初の完了していないもので止める。完了したと分かっている値の sync は確かめない。
    pub(super) fn latest(&mut self, mut signaled: impl FnMut(&S) -> bool) -> u64 {
        for pending in &self.pending {
            if pending.value <= self.completed {
                continue;
            }
            if !signaled(&pending.sync) {
                break;
            }
            self.completed = pending.value;
        }
        self.completed
    }

    /// 完了した値を進めてから、その値以下の sync を一覧から外して、古い順に `delete` へ渡す。
    ///
    /// `in_use` が真を返した sync は残す。次の `maintain` か `destroy` が渡す。
    pub(super) fn maintain(
        &mut self,
        signaled: impl FnMut(&S) -> bool,
        mut in_use: impl FnMut(&S) -> bool,
        mut delete: impl FnMut(S),
    ) {
        let completed = self.latest(signaled);
        self.pending
            .extract_if(.., |pending| {
                pending.value <= completed && !in_use(&pending.sync)
            })
            .for_each(|pending| delete(pending.sync));
    }

    /// 待っている sync を、完了したかに依らず全部、古い順に `delete` へ渡して fence を終える。
    pub(super) fn destroy(self, mut delete: impl FnMut(S)) {
        for pending in self.pending {
            delete(pending.sync);
        }
    }

    /// 一覧にある sync の数。
    pub(super) fn pending_count(&self) -> usize {
        self.pending.len()
    }
}

/// sync を共有の参照で持つ fence。完了を待つ側は、参照を 1 つ写して持つ。
impl<S> Fence<Arc<S>> {
    /// `value` の完了を待つ相手を返す。相手は、値が `value` 以上の最初の sync。
    ///
    /// GL は呼ばず、完了した値も進めない。待つ間、fence の排他を持ち続けなくてよいように、参照を写して返す。
    pub(super) fn waiting(&self, value: u64) -> Waiting<S> {
        if value <= self.completed {
            return Waiting::Completed;
        }
        match self.pending.iter().find(|pending| pending.value >= value) {
            Some(pending) => Waiting::For(Waiter {
                sync: Arc::clone(&pending.sync),
                value,
            }),
            None => Waiting::NotSignaled,
        }
    }

    /// `waiter` の相手の完了を確かめた後に呼び、待った値を完了した値にする。値は小さくならない。
    ///
    /// 完了を確かめずに呼ばない。
    pub(super) fn complete(&mut self, waiter: &Waiter<S>) {
        self.completed = self.completed.max(waiter.value);
    }

    /// `maintain` と同じ。ほかに参照がある sync を使用中とし、消さずに残す。
    pub(super) fn maintain_shared(
        &mut self,
        mut signaled: impl FnMut(&S) -> bool,
        delete: impl FnMut(S),
    ) {
        self.maintain(
            |sync| signaled(sync),
            |sync| Arc::strong_count(sync) > 1,
            only_when_unshared(delete),
        );
    }

    /// `destroy` と同じ。ただし、ほかに参照がある sync は `delete` へ渡さない。その物は GL の側に残る。
    pub(super) fn destroy_shared(self, delete: impl FnMut(S)) {
        self.destroy(only_when_unshared(delete));
    }
}

/// 最後の参照のときだけ、中身を `delete` へ渡す。
fn only_when_unshared<S>(mut delete: impl FnMut(S)) -> impl FnMut(Arc<S>) {
    move |sync| {
        if let Some(sync) = Arc::into_inner(sync) {
            delete(sync);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Barrier, Mutex};

    use fandhe_silicon_core::capability::BackendKind;

    use super::super::context::{EnterError, MarkSource};
    use super::super::gl::Current;
    use super::super::simulation::{
        Call, EglCall, GlCall, NoContext, SimulatedMarks, Simulation, When,
    };
    use super::super::values::SAMPLE;
    use super::*;

    /// 値 10・20・30・40 を、順に sync の `a`・`b`・`c`・`d` で signal した fence。
    fn signaled_four_times() -> Fence<char> {
        let mut fence = Fence::new();
        for (value, sync) in [(10, 'a'), (20, 'b'), (30, 'c'), (40, 'd')] {
            fence.signal(value, || Ok(sync)).unwrap();
        }
        fence
    }

    /// `done` の sync だけが完了した状態で値を問い合わせ、値と、確かめた sync を順に返す。
    fn query(fence: &mut Fence<char>, done: &str) -> (u64, String) {
        let mut asked = String::new();
        let value = fence.latest(|sync| {
            asked.push(*sync);
            done.contains(*sync)
        });
        (value, asked)
    }

    /// `done` が完了し `in_use` が使用中の状態で保守し、消した sync を順に返す。
    fn maintain(fence: &mut Fence<char>, done: &str, in_use: &str) -> String {
        let mut deleted = String::new();
        fence.maintain(
            |sync| done.contains(*sync),
            |sync| in_use.contains(*sync),
            |sync| deleted.push(sync),
        );
        deleted
    }

    /// 破棄で消した sync を順に返す。
    fn destroy(fence: Fence<char>) -> String {
        let mut deleted = String::new();
        fence.destroy(|sync| deleted.push(sync));
        deleted
    }

    // GL-300
    #[test]
    fn a_new_fence_is_at_zero_with_nothing_pending() {
        let mut fence = Fence::new();
        assert_eq!(query(&mut fence, ""), (0, String::new()));
        assert_eq!(fence.pending_count(), 0);
        assert_eq!(maintain(&mut fence, "", ""), "");
        assert_eq!(destroy(fence), "");
    }

    // GL-300
    #[test]
    fn destroying_deletes_every_pending_sync() {
        let mut fence = signaled_four_times();
        assert_eq!(query(&mut fence, "a").0, 10);
        assert_eq!(destroy(fence), "abcd");
    }

    // GL-301
    #[test]
    fn a_signal_adds_one_pending_sync() {
        let mut fence = Fence::new();
        assert_eq!(fence.signal(5, || Ok('a')), Ok(()));
        assert_eq!(fence.pending_count(), 1);
        assert_eq!(fence.signal(6, || Ok('b')), Ok(()));
        assert_eq!(fence.pending_count(), 2);
        assert_eq!(query(&mut fence, "a"), (5, "ab".to_owned()));
        assert_eq!(query(&mut fence, "ab"), (6, "b".to_owned()));
    }

    // GL-301
    #[test]
    fn a_failed_creation_is_returned_and_adds_nothing() {
        let failure = ContractError::BackendFailure {
            op: "submit",
            backend: BackendKind::Gl,
            detail: "no sync".to_owned(),
        };
        let mut fence = signaled_four_times();
        let result = fence.signal(50, || Err(failure.clone()));
        assert_eq!(result, Err(failure));
        assert_eq!(fence.pending_count(), 4);
        // 同じ値でやり直せる。
        assert_eq!(fence.signal(50, || Ok('e')), Ok(()));
        assert_eq!(destroy(fence), "abcde");
    }

    #[test]
    fn a_value_that_does_not_grow_is_rejected_before_creating_a_sync() {
        fn reject(fence: &mut Fence<char>, value: u64) {
            let pending = fence.pending_count();
            let result = fence.signal(value, || unreachable!());
            assert!(
                matches!(result, Err(ContractError::InvalidArgument(_))),
                "{value}"
            );
            assert_eq!(fence.pending_count(), pending);
        }
        reject(&mut Fence::new(), 0);
        let mut fence = signaled_four_times();
        for value in [0, 39, 40] {
            reject(&mut fence, value);
        }
        // 一覧が空になっても、完了した値へは戻れない。
        assert_eq!(maintain(&mut fence, "abcd", ""), "abcd");
        reject(&mut fence, 40);
        assert_eq!(fence.signal(41, || Ok('e')), Ok(()));
    }

    // GL-302
    #[test]
    fn a_query_stops_at_the_first_sync_that_is_not_signaled() {
        for (done, value, asked) in [
            ("", 0, "a"),
            ("a", 10, "ab"),
            // 後ろが完了していても、手前で止まる。
            ("acd", 10, "ab"),
            ("bcd", 0, "a"),
            ("abcd", 40, "abcd"),
        ] {
            let mut fence = signaled_four_times();
            assert_eq!(query(&mut fence, done), (value, asked.to_owned()), "{done}");
            assert_eq!(fence.pending_count(), 4, "{done}");
        }
    }

    // GL-302
    #[test]
    fn a_query_keeps_the_completed_value() {
        let mut fence = signaled_four_times();
        assert_eq!(query(&mut fence, "ab").0, 20);
        // 完了した値の sync は確かめ直さず、値は戻らない。
        assert_eq!(query(&mut fence, ""), (20, "c".to_owned()));
        assert_eq!(query(&mut fence, "c"), (30, "cd".to_owned()));
    }

    // GL-306
    #[test]
    fn maintenance_deletes_only_completed_syncs() {
        let mut fence = signaled_four_times();
        assert_eq!(maintain(&mut fence, "", ""), "");
        assert_eq!(maintain(&mut fence, "abd", ""), "ab");
        assert_eq!(fence.pending_count(), 2);
        assert_eq!(query(&mut fence, ""), (20, "c".to_owned()));
        assert_eq!(maintain(&mut fence, "cd", ""), "cd");
        assert_eq!(fence.pending_count(), 0);
        assert_eq!(query(&mut fence, ""), (40, String::new()));
    }

    // GL-306
    #[test]
    fn maintenance_keeps_a_sync_in_use_until_it_is_released() {
        let mut fence = signaled_four_times();
        assert_eq!(maintain(&mut fence, "abc", "bd"), "ac");
        assert_eq!(fence.pending_count(), 2);
        // 残した sync は完了しているので、問い合わせで確かめない。
        assert_eq!(query(&mut fence, ""), (30, "d".to_owned()));
        assert_eq!(maintain(&mut fence, "", ""), "b");
        assert_eq!(destroy(fence), "d");
    }

    /// `gl` で作った sync を `value` で signal し、待つ側が持つ参照を返す。
    fn signal_with(
        gl: &Current<'_>,
        fence: &mut Fence<Arc<SyncObject>>,
        value: u64,
    ) -> Arc<SyncObject> {
        let mut shared = None;
        fence
            .signal(value, || {
                let sync = Arc::new(gl.create_sync().unwrap());
                shared = Some(Arc::clone(&sync));
                Ok(sync)
            })
            .unwrap();
        shared.unwrap()
    }

    /// 受けた呼び出し。
    fn calls(simulation: &Simulation) -> Vec<String> {
        simulation
            .log()
            .iter()
            .map(|logged| format!("{}({})", logged.call.function(), logged.args))
            .collect()
    }

    /// `waiting` の相手。無ければ、理由の名前。
    fn partner(fence: &Fence<Arc<char>>, value: u64) -> Result<char, &'static str> {
        match fence.waiting(value) {
            Waiting::Completed => Err("completed"),
            Waiting::NotSignaled => Err("not signaled"),
            Waiting::For(waiter) => Ok(*waiter.sync()),
        }
    }

    /// 値 10・20 を、順に sync の `a`・`b` で signal した fence。
    fn shared_signaled_twice() -> Fence<Arc<char>> {
        let mut fence = Fence::new();
        for (value, sync) in [(10, 'a'), (20, 'b')] {
            fence.signal(value, || Ok(Arc::new(sync))).unwrap();
        }
        fence
    }

    // GL-303・GL-304
    #[test]
    fn a_wait_is_for_the_first_sync_at_or_above_the_value() {
        let fence = shared_signaled_twice();
        for (value, expected) in [
            (0, Err("completed")),
            (1, Ok('a')),
            (10, Ok('a')),
            (11, Ok('b')),
            (20, Ok('b')),
            (21, Err("not signaled")),
        ] {
            assert_eq!(partner(&fence, value), expected, "{value}");
        }
        assert_eq!(partner(&Fence::new(), 0), Err("completed"));
        assert_eq!(partner(&Fence::new(), 1), Err("not signaled"));
    }

    /// `value` を待つ側。
    fn waiter(fence: &Fence<Arc<char>>, value: u64) -> Waiter<char> {
        match fence.waiting(value) {
            Waiting::For(waiter) => waiter,
            _ => panic!("{value} has no partner"),
        }
    }

    // GL-303
    #[test]
    fn a_waited_value_is_kept_as_completed() {
        let mut fence = shared_signaled_twice();
        let (lower, higher) = (waiter(&fence, 3), waiter(&fence, 15));
        fence.complete(&higher);
        // 相手の値（20）ではなく、待った値まで進む。
        assert_eq!(fence.latest(|_| false), 15);
        assert_eq!(partner(&fence, 15), Err("completed"));
        assert_eq!(partner(&fence, 16), Ok('b'));
        // 値は小さくならない。
        fence.complete(&lower);
        assert_eq!(fence.latest(|_| false), 15);
    }

    #[test]
    fn a_waiter_keeps_its_partner_out_of_maintenance() {
        let mut fence = shared_signaled_twice();
        let waiter = waiter(&fence, 10);
        let mut deleted = Vec::new();
        fence.maintain_shared(|_| true, |sync| deleted.push(sync));
        assert_eq!(deleted, ['b']);
        drop(waiter);
        fence.maintain_shared(|_| true, |sync| deleted.push(sync));
        assert_eq!(deleted, ['b', 'a']);
    }

    // GL-302
    #[test]
    fn a_query_reads_no_gl_sync_after_the_first_unsignaled_one() {
        // `GL_SIGNALED`・`GL_UNSIGNALED`。3 つ目の答えは使われずに残る。
        let simulation = Simulation::new()
            .answering(Call::Gl(GlCall::FenceSync), &[1, 2, 3])
            .answering(Call::Gl(GlCall::GetSynciv), &[0x9119, 0x9118, 0x9119]);
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(NoContext));
        let mut fence = Fence::new();
        for value in [10, 20, 30] {
            drop(signal_with(&gl, &mut fence, value));
        }
        let value = fence.latest(|sync| gl.sync_signaled(sync) == Some(true));
        assert_eq!(value, 10);
        assert_eq!(
            calls(&simulation)[3..],
            ["glGetSynciv(1)", "glGetSynciv(2)"]
        );
        assert_eq!(
            simulation.unused_answers(),
            [(Call::Gl(GlCall::GetSynciv), 0x9119)]
        );
    }

    // GL-306
    #[test]
    fn a_sync_that_a_waiter_holds_is_not_deleted() {
        let simulation = Simulation::new()
            .answering(Call::Gl(GlCall::FenceSync), &[1, 2])
            .answering(Call::Gl(GlCall::GetSynciv), &[0x9119, 0x9119]);
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(NoContext));
        let mut fence = Fence::new();
        let waiter = signal_with(&gl, &mut fence, 10);
        drop(signal_with(&gl, &mut fence, 20));
        let mut maintain = || {
            fence.maintain_shared(
                |sync| gl.sync_signaled(sync) == Some(true),
                |sync| assert!(gl.delete_sync(sync).is_none()),
            );
            fence.pending_count()
        };
        assert_eq!(maintain(), 1);
        drop(waiter);
        assert_eq!(maintain(), 0);
        assert_eq!(
            calls(&simulation),
            [
                "glFenceSync()",
                "glFenceSync()",
                "glGetSynciv(1)",
                "glGetSynciv(2)",
                "glDeleteSync(2)",
                "glDeleteSync(1)",
            ]
        );
        assert_eq!(simulation.unused_answers(), []);
    }

    // GL-300
    #[test]
    fn destroying_leaves_a_sync_that_a_waiter_holds() {
        let simulation = Simulation::new().answering(Call::Gl(GlCall::FenceSync), &[1, 2]);
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(NoContext));
        let mut fence = Fence::new();
        let waiter = signal_with(&gl, &mut fence, 10);
        drop(signal_with(&gl, &mut fence, 20));
        fence.destroy_shared(|sync| assert!(gl.delete_sync(sync).is_none()));
        assert_eq!(Arc::strong_count(&waiter), 1);
        assert_eq!(
            calls(&simulation),
            ["glFenceSync()", "glFenceSync()", "glDeleteSync(2)"]
        );
    }

    const SIGNALED: u64 = 0x911A;
    const TIMEOUT: u64 = 0x911B;
    const WAIT_FAILED: u64 = 0x911D;
    /// 順番が来ることを見る試験の上限。混んだ端末でも届かない長さ。
    const LONG: Duration = Duration::from_secs(60);
    /// 順番が来ないことを見る試験の上限。
    const SHORT: Duration = Duration::from_millis(20);

    /// 値 10 を sync 7 で signal した fence と、その context。`None` の fence は壊した後。
    struct Waited {
        source: Arc<SimulatedMarks>,
        context: SharedContext,
        fence: Mutex<Option<Fence<Arc<SyncObject>>>>,
    }

    impl Waited {
        /// `results` は、待ちが順に返す値。
        fn new(results: &[u64]) -> Self {
            Self::on(Simulation::new(), results, LONG)
        }

        fn on(simulation: Simulation, results: &[u64], limit: Duration) -> Self {
            let simulation = simulation
                .answering(Call::Gl(GlCall::FenceSync), &[7])
                .answering(Call::Gl(GlCall::ClientWaitSync), results);
            let source = Arc::new(SimulatedMarks {
                simulation,
                values: SAMPLE.gl,
            });
            let mut fence = Fence::new();
            let gl = Current::simulated(&source.simulation, &SAMPLE.gl, Box::new(NoContext));
            drop(signal_with(&gl, &mut fence, 10));
            drop(gl);
            let context = SharedContext::new(Arc::clone(&source) as Arc<dyn MarkSource>);
            Self {
                context: context.with_limit(limit).with_give_way(LONG),
                source,
                fence: Mutex::new(Some(fence)),
            }
        }

        fn waiting(&self, value: u64) -> Waiting<SyncObject> {
            let fence = self.fence.lock().unwrap();
            fence.as_ref().unwrap().waiting(value)
        }

        fn completed(&self, waiter: &Waiter<SyncObject>) {
            if let Some(fence) = self.fence.lock().unwrap().as_mut() {
                fence.complete(waiter);
            }
        }

        /// `enter` を順番の取り口にして、`value` を待つ。
        fn wait_through<'c>(
            &'c self,
            value: u64,
            timeout: Option<Duration>,
            enter: impl FnMut() -> Result<Entered<'c>, EnterError>,
        ) -> Result<WaitOutcome, EnterError> {
            wait(
                &self.context,
                enter,
                timeout,
                || self.waiting(value),
                |waiter| self.completed(waiter),
            )
        }

        fn wait(&self, value: u64, timeout: Option<Duration>) -> Result<WaitOutcome, EnterError> {
            self.wait_through(value, timeout, || self.context.try_enter())
        }

        /// fence を壊す。待つ側が持つ sync は残る。
        fn destroy(&self) {
            let fence = self.fence.lock().unwrap().take().unwrap();
            fence.destroy_shared(|_| unreachable!("a waiter holds the sync"));
        }

        /// 完了した値。
        fn completed_value(&self) -> u64 {
            let mut fence = self.fence.lock().unwrap();
            fence.as_mut().unwrap().latest(|_| false)
        }

        /// signal より後の呼び出し。
        fn calls(&self) -> Vec<String> {
            calls(&self.source.simulation).split_off(1)
        }
    }

    /// 待ちの 1 回分の呼び出し。
    fn slice(ns: u32) -> [String; 2] {
        [
            "eglMakeCurrent()".to_owned(),
            format!("glClientWaitSync(7 {ns})"),
        ]
    }

    // GL-303・GL-304
    #[test]
    fn a_wait_that_needs_no_sync_takes_no_turn() {
        let waited = Waited::new(&[SIGNALED]);
        for (value, outcome) in [(0, WaitOutcome::Completed), (11, WaitOutcome::NotSignaled)] {
            let result = waited.wait_through(value, None, || unreachable!("no turn is needed"));
            assert_eq!(result, Ok(outcome), "{value}");
        }
        assert_eq!(waited.calls(), [""; 0]);
        assert_eq!(waited.wait(10, None), Ok(WaitOutcome::Completed));
        let before = waited.calls().len();
        // 待った値は完了しているので、次は呼ばない。
        assert_eq!(waited.wait(10, None), Ok(WaitOutcome::Completed));
        assert_eq!(waited.calls().len(), before);
    }

    // GL-305
    #[test]
    fn a_wait_is_cut_into_slices_that_add_up_to_the_timeout() {
        for (timeout, slices) in [
            (0, vec![0]),
            (1, vec![1]),
            (10_000_000, vec![10_000_000]),
            (10_000_001, vec![10_000_000, 1]),
            (25_000_000, vec![10_000_000, 10_000_000, 5_000_000]),
        ] {
            let waited = Waited::new(&vec![TIMEOUT; slices.len()]);
            let outcome = waited.wait(10, Some(Duration::from_nanos(timeout)));
            assert_eq!(outcome, Ok(WaitOutcome::TimedOut), "{timeout}");
            let expected: Vec<String> = slices.iter().flat_map(|ns| slice(*ns)).collect();
            assert_eq!(waited.calls(), expected, "{timeout}");
            assert_eq!(waited.completed_value(), 0);
            // 区切りの間にだけ、先を譲る口を呼ぶ。
            assert_eq!(waited.context.gave_way(), slices.len() - 1, "{timeout}");
        }
    }

    // GL-305
    #[test]
    fn no_timeout_and_a_huge_one_wait_for_the_largest_signed_total() {
        // `i32::MAX` ナノ秒は、10 ミリ秒が 214 回と、残り。
        for timeout in [None, Some(Duration::MAX), Some(Duration::from_secs(5))] {
            let waited = Waited::new(&[TIMEOUT; 215]);
            assert_eq!(waited.wait(10, timeout), Ok(WaitOutcome::TimedOut));
            let mut expected: Vec<String> = (0..214).flat_map(|_| slice(10_000_000)).collect();
            expected.extend(slice(7_483_647));
            assert_eq!(waited.calls(), expected, "{timeout:?}");
        }
    }

    // GL-305
    #[test]
    fn a_signal_in_a_later_slice_completes_the_value() {
        let waited = Waited::new(&[TIMEOUT, SIGNALED]);
        assert_eq!(waited.wait(3, None), Ok(WaitOutcome::Completed));
        assert_eq!(
            waited.calls(),
            [slice(10_000_000), slice(10_000_000)].concat()
        );
        assert_eq!(waited.completed_value(), 3);
    }

    // GL-305
    #[test]
    fn a_failed_or_unknown_result_ends_the_wait_without_completing() {
        for (result, outcome) in [
            (WAIT_FAILED, WaitOutcome::Failed),
            (0x9119, WaitOutcome::Unexpected(0x9119)),
        ] {
            let waited = Waited::new(&[result]);
            assert_eq!(waited.wait(10, None), Ok(outcome));
            assert_eq!(waited.calls(), slice(10_000_000));
            assert_eq!(waited.completed_value(), 0);
        }
    }

    #[test]
    fn the_turn_and_the_fence_are_free_between_slices() {
        let waited = Waited::new(&[TIMEOUT, TIMEOUT, SIGNALED]);
        let mut entries = 0;
        let outcome = waited.wait_through(10, None, || {
            entries += 1;
            assert!(waited.fence.try_lock().is_ok());
            waited.context.try_enter()
        });
        assert_eq!(outcome, Ok(WaitOutcome::Completed));
        assert_eq!(entries, 3);
    }

    #[test]
    fn another_thread_gets_the_turn_between_slices() {
        let waited = Waited::on(
            Simulation::new().answering(Call::Gl(GlCall::FenceSync), &[9]),
            &[TIMEOUT, SIGNALED],
            LONG,
        );
        // 先に足した答えが signal に使われるので、待つ相手の sync は 9。
        let context = &waited.context;
        std::thread::scope(|scope| {
            let mut other = None;
            let outcome = waited.wait_through(10, None, || {
                let entered = waited.context.try_enter()?;
                if other.is_none() {
                    other = Some(scope.spawn(move || {
                        let gl = context.enter().unwrap();
                        gl.create_sync().is_some()
                    }));
                    while waited.context.waiting_threads() == 0 {
                        std::thread::yield_now();
                    }
                }
                Ok(entered)
            });
            assert_eq!(outcome, Ok(WaitOutcome::Completed));
            assert!(other.take().unwrap().join().unwrap());
        });
        assert_eq!(
            waited.calls(),
            [
                "eglMakeCurrent()",
                "glClientWaitSync(9 10000000)",
                "eglMakeCurrent()",
                "glFenceSync()",
                "eglMakeCurrent()",
                "glClientWaitSync(9 10000000)",
            ]
        );
    }

    #[test]
    fn a_turn_that_does_not_come_ends_the_wait_with_no_call() {
        let waited = Waited::on(Simulation::new(), &[], SHORT);
        let held = waited.context.enter().unwrap();
        let before = waited.calls();
        assert_eq!(waited.wait(10, None), Err(EnterError::TimedOut(SHORT)));
        assert_eq!(waited.calls(), before);
        drop(held);
    }

    #[test]
    fn a_context_lost_while_waiting_ends_the_wait_and_calls_nothing_more() {
        let simulation =
            Simulation::new().failing(Call::Egl(EglCall::MakeCurrent), When::Nth(2), 0x300E);
        let waited = Waited::on(simulation, &[TIMEOUT], LONG);
        // fence を壊した後でも、順番を取り直さず、sync を残す。
        let mut entries = 0;
        let outcome = waited.wait_through(10, None, || {
            entries += 1;
            if entries == 2 {
                waited.destroy();
            }
            waited.context.try_enter()
        });
        assert!(matches!(outcome, Err(EnterError::NoMark(_))), "{outcome:?}");
        assert_eq!(entries, 2);
        let mut expected = slice(10_000_000).to_vec();
        expected.push("eglMakeCurrent()".to_owned());
        assert_eq!(waited.calls(), expected);
    }

    #[test]
    fn a_waiter_deletes_the_sync_of_a_fence_destroyed_during_the_wait() {
        for result in [SIGNALED, TIMEOUT, WAIT_FAILED] {
            let waited = Waited::new(&[result]);
            let mut entries = 0;
            let outcome = waited.wait_through(10, Some(Duration::ZERO), || {
                entries += 1;
                if entries == 1 {
                    waited.destroy();
                }
                waited.context.try_enter()
            });
            assert!(outcome.is_ok());
            let mut expected = slice(0).to_vec();
            expected.extend(["eglMakeCurrent()".to_owned(), "glDeleteSync(7)".to_owned()]);
            assert_eq!(waited.calls(), expected, "{result:#x}");
        }
    }

    #[test]
    fn a_waiter_leaves_the_sync_when_it_gets_no_turn_to_delete_it() {
        let waited = Waited::new(&[SIGNALED]);
        let mut entries = 0;
        let outcome = waited.wait_through(10, None, || {
            entries += 1;
            if entries == 1 {
                waited.destroy();
                return waited.context.try_enter();
            }
            Err(EnterError::TimedOut(SHORT))
        });
        assert_eq!(outcome, Ok(WaitOutcome::Completed));
        assert_eq!(entries, 2);
        assert_eq!(waited.calls(), slice(10_000_000));
    }

    #[test]
    fn a_sync_of_another_context_is_neither_waited_nor_deleted() {
        let (waited, other) = (Waited::new(&[]), Waited::new(&[]));
        let outcome = wait(
            &other.context,
            || other.context.try_enter(),
            None,
            || {
                let waiting = waited.waiting(10);
                waited.destroy();
                waiting
            },
            |_| unreachable!("the value did not complete"),
        );
        assert_eq!(outcome, Ok(WaitOutcome::OtherContext));
        assert_eq!(other.calls(), ["eglMakeCurrent()", "eglMakeCurrent()"]);
        assert_eq!(waited.calls(), [""; 0]);
    }

    #[test]
    fn two_waiters_that_let_go_at_once_delete_the_sync_once() {
        for _ in 0..32 {
            let waited = Waited::new(&[SIGNALED, SIGNALED]);
            // 2 つが相手を持ってから壊し、そろって待ち始める。
            let waitings = [waited.waiting(10), waited.waiting(10)];
            waited.destroy();
            let start = Barrier::new(2);
            std::thread::scope(|scope| {
                for waiting in waitings {
                    let (waited, start) = (&waited, &start);
                    scope.spawn(move || {
                        start.wait();
                        let outcome = wait(
                            &waited.context,
                            || waited.context.try_enter(),
                            None,
                            || waiting,
                            |waiter| waited.completed(waiter),
                        );
                        assert_eq!(outcome, Ok(WaitOutcome::Completed));
                    });
                }
            });
            let deleted = waited.calls();
            let deleted = deleted.iter().filter(|call| *call == "glDeleteSync(7)");
            assert_eq!(deleted.count(), 1);
        }
    }
}
