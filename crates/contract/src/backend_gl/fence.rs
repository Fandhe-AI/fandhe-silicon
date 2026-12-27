//! fence の完了した値と、待っている sync の一覧を持つ子モジュール（TASK-2692 のポインタ）。
//!
//! GL は呼ばない。sync の作成・状態・使用中か・削除は、呼ぶ側が渡す関数で受ける。

#![forbid(unsafe_code)]
#![cfg_attr(not(test), expect(dead_code, reason = "called only from tests"))]

use std::sync::Arc;

use fandhe_silicon_core::error::ContractError;

/// signal した値と、その完了を知らせる sync。
#[derive(Debug)]
struct Pending<S> {
    value: u64,
    sync: S,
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
    use fandhe_silicon_core::capability::BackendKind;

    use super::super::gl::{Current, SyncObject};
    use super::super::simulation::{Call, GlCall, NoContext, Simulation};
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
            fence.maintain_shared(|sync| gl.sync_signaled(sync), |sync| gl.delete_sync(sync));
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
        fence.destroy_shared(|sync| gl.delete_sync(sync));
        assert_eq!(Arc::strong_count(&waiter), 1);
        assert_eq!(
            calls(&simulation),
            ["glFenceSync()", "glFenceSync()", "glDeleteSync(2)"]
        );
    }
}
