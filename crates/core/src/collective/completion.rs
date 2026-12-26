//! 集合通信 1 回分の完了の値・待ち・報告の口と、使っているバッファの表（TASK-1801）。
//!
//! 進めるのは報告の口を持つ背後実装。錠の順は、使用の表、集合通信 1 回分の状態。
//! 状態の錠を持ったまま、使用の表の錠や別の状態の錠は取らない。

use core::fmt;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
#[cfg(feature = "native-blocking-wait")]
use std::time::{Duration, Instant};

use super::CollectiveGroup;
use crate::capability::BackendKind;
use crate::error::ContractError;
use crate::memory::BufferHandle;

/// 完了の値・報告の口・使用の表が `Arc` で指す中身。
struct Shared {
    op: &'static str,
    group_name: String,
    size: usize,
    /// rank 0 の device の種類。
    backend: BackendKind,
    state: Mutex<State>,
    changed: Condvar,
    /// 使用の表から除いてよいか。利用者へ `Complete` を返したときと、仕事を積む前に取り下げたときに立つ。
    observed: AtomicBool,
}

/// `outcome` は最初の失敗を残し、`unreported` はその後の報告でも減る。
struct State {
    reported: Vec<bool>,
    unreported: usize,
    outcome: Outcome,
    /// 起こされる前の待ちの数。試験が、待ちに入ったことを確かめるのに使う。
    #[cfg(all(test, feature = "native-blocking-wait"))]
    waiters: usize,
}

enum Outcome {
    Pending,
    Complete,
    Failed(ContractError),
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn observe(&self) {
        self.observed.store(true, Ordering::Release);
    }

    fn is_observed(&self) -> bool {
        self.observed.load(Ordering::Acquire)
    }

    fn status(&self) -> Result<CollectiveStatus, ContractError> {
        match &self.lock().outcome {
            Outcome::Pending => Ok(CollectiveStatus::Pending),
            Outcome::Complete => Ok(CollectiveStatus::Complete),
            Outcome::Failed(error) => Err(error.clone()),
        }
    }

    /// `rank` の結果を 1 回だけ受ける。拒むときは状態を変えない。
    fn report(&self, rank: u32, result: Result<(), ContractError>) -> Result<(), ContractError> {
        let mut state = self.lock();
        let size = state.reported.len();
        let slot = usize::try_from(rank)
            .ok()
            .and_then(|index| state.reported.get_mut(index))
            .ok_or_else(|| {
                ContractError::InvalidArgument(format!(
                    "collective group {:?}: rank {rank} is not less than group size {size}",
                    self.group_name
                ))
            })?;
        if *slot {
            return Err(ContractError::InvalidArgument(format!(
                "collective group {:?}: rank {rank} has already reported or does not report for this operation",
                self.group_name
            )));
        }
        *slot = true;
        state.unreported -= 1;
        if matches!(state.outcome, Outcome::Pending) {
            match result {
                Err(error) => state.outcome = Outcome::Failed(error),
                Ok(()) if state.unreported == 0 => state.outcome = Outcome::Complete,
                Ok(()) => return Ok(()),
            }
            self.changed.notify_all();
        }
        Ok(())
    }
}

/// 集合通信 1 回分の完了の値。
///
/// 複製できない。
///
/// ```compile_fail,E0277
/// use fandhe_silicon_core::collective::CollectiveCompletion;
///
/// fn needs_clone<T: Clone>() {}
/// needs_clone::<CollectiveCompletion>();
/// ```
///
/// スレッドの間では渡せる。
///
/// ```
/// use fandhe_silicon_core::collective::CollectiveCompletion;
///
/// fn needs_send_sync<T: Send + Sync>() {}
/// needs_send_sync::<CollectiveCompletion>();
/// ```
pub struct CollectiveCompletion {
    shared: Arc<Shared>,
}

/// group の名前と大きさだけを書く。状態は書かない。
impl fmt::Debug for CollectiveCompletion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CollectiveCompletion")
            .field("group", &self.shared.group_name)
            .field("size", &self.shared.size)
            .finish_non_exhaustive()
    }
}

/// 集合通信の、失敗でない状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CollectiveStatus {
    /// 終わっていない。
    Pending,
    /// 報告の対象の rank の仕事が全部成功で終わった。
    /// 対象は、`Send`・`Receive` では組の 2 rank、ほかは group の全部の rank。
    Complete,
}

impl CollectiveCompletion {
    /// 待たずに状態を返す。`Complete` を返すと、完了を見たことになる。
    ///
    /// # Errors
    ///
    /// どれかの rank が失敗した後は、最初の失敗の値を毎回返す。
    /// 報告の対象の rank がそろって報告する前に背後実装の側の値が手放され、先の失敗が無ければ `BackendFailure`。
    pub fn poll(&self) -> Result<CollectiveStatus, ContractError> {
        let status = self.shared.status()?;
        if status == CollectiveStatus::Complete {
            self.shared.observe();
        }
        Ok(status)
    }

    /// 終わるまで現在のスレッドを止める。`Ok` を返すと、完了を見たことになる。
    ///
    /// `limit` が `None` のとき（と期限の時刻を表せないとき）は期限がなく、
    /// ほかの rank が報告しなければ戻らない。`Some(Duration::ZERO)` は 1 回だけ見る。
    ///
    /// # Errors
    ///
    /// - `Timeout`: `limit` までに終わらなかった。状態は変わらず、もう一度待てる。
    /// - ほか: どれかの rank が失敗した（最初の失敗の値）。
    /// - `BackendFailure`: 報告の対象の rank がそろって報告する前に背後実装の側の値が手放された（先の失敗が無いとき）。
    #[cfg(feature = "native-blocking-wait")]
    pub fn wait_blocking(&self, limit: Option<Duration>) -> Result<(), ContractError> {
        let deadline = limit.and_then(|limit| Instant::now().checked_add(limit));
        let mut state = self.shared.lock();
        loop {
            match &state.outcome {
                Outcome::Complete => {
                    self.shared.observe();
                    return Ok(());
                }
                Outcome::Failed(error) => return Err(error.clone()),
                Outcome::Pending => {}
            }
            let remaining =
                deadline.map(|deadline| deadline.saturating_duration_since(Instant::now()));
            if remaining.is_some_and(|remaining| remaining.is_zero()) {
                return Err(ContractError::Timeout);
            }
            // 錠は待ちが不可分に放すので、錠を取れた側には数えた待ちが止まって見える。
            #[cfg(all(test, feature = "native-blocking-wait"))]
            {
                state.waiters += 1;
            }
            let changed = &self.shared.changed;
            state = match remaining {
                None => changed.wait(state).unwrap_or_else(PoisonError::into_inner),
                Some(remaining) => {
                    changed
                        .wait_timeout(state, remaining)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
            };
            #[cfg(all(test, feature = "native-blocking-wait"))]
            {
                state.waiters -= 1;
            }
        }
    }
}

/// 投入が前提にした集合通信の状態を見る値。背後実装だけが使う。
#[doc(hidden)]
#[allow(non_camel_case_types)]
pub struct __BackendCollectiveDependency {
    shared: Arc<Shared>,
}

impl __BackendCollectiveDependency {
    pub(super) fn new(completion: &CollectiveCompletion) -> Self {
        Self {
            shared: Arc::clone(&completion.shared),
        }
    }

    /// 待たずに状態を返す。`Complete` を返しても、利用者が完了を見たことにはならない。
    ///
    /// # Errors
    ///
    /// `CollectiveCompletion::poll` と同じ。
    #[doc(hidden)]
    pub fn poll(&self) -> Result<CollectiveStatus, ContractError> {
        self.shared.status()
    }
}

/// 集合通信を進める口。背後実装だけが使う。
///
/// 報告の対象の rank がそろって報告する前に落とすと、先の失敗が無ければ `BackendFailure` になる。
#[doc(hidden)]
#[allow(non_camel_case_types)]
pub struct __BackendCollectiveOperation {
    shared: Arc<Shared>,
}

impl __BackendCollectiveOperation {
    /// `group` の大きさの集合通信を作る。`group` は借り続けない。
    #[doc(hidden)]
    pub fn __backend_new(group: &CollectiveGroup<'_>, op: &'static str) -> Self {
        let size = group.devices.len();
        Self {
            shared: Arc::new(Shared {
                op,
                group_name: group.name.clone(),
                size,
                // `CollectiveGroup::new` は空の列を拒む。
                backend: group.devices[0].backend(),
                state: Mutex::new(State {
                    reported: vec![false; size],
                    unreported: size,
                    outcome: Outcome::Pending,
                    #[cfg(all(test, feature = "native-blocking-wait"))]
                    waiters: 0,
                }),
                changed: Condvar::new(),
                observed: AtomicBool::new(false),
            }),
        }
    }

    /// `pair` の 2 つの rank だけが報告する集合通信を作る。ほかの rank は報告済みにする。
    pub(super) fn __backend_new_pair(
        group: &CollectiveGroup<'_>,
        op: &'static str,
        pair: (u32, u32),
    ) -> Self {
        let operation = Self::__backend_new(group, op);
        {
            let mut state = operation.shared.lock();
            for (rank, reported) in (0u32..).zip(&mut state.reported) {
                *reported = rank != pair.0 && rank != pair.1;
            }
            state.unreported = state.reported.iter().filter(|reported| !**reported).count();
        }
        operation
    }

    /// 完了の値を返す。複数回呼んでも、値が指す状態は 1 つ。
    #[doc(hidden)]
    pub fn completion(&self) -> CollectiveCompletion {
        CollectiveCompletion {
            shared: Arc::clone(&self.shared),
        }
    }

    /// `rank` の仕事が成功で終わったことを報告する。
    ///
    /// # Errors
    ///
    /// `rank >= size`、報告の対象でない rank、同じ rank の 2 回目は `InvalidArgument`（状態は変わらない）。
    #[doc(hidden)]
    pub fn report_done(&self, rank: u32) -> Result<(), ContractError> {
        self.shared.report(rank, Ok(()))
    }

    /// `rank` の仕事が失敗したことを報告する。残るのは最初の失敗。
    ///
    /// # Errors
    ///
    /// `report_done` と同じ。
    #[doc(hidden)]
    pub fn report_failed(&self, rank: u32, error: ContractError) -> Result<(), ContractError> {
        self.shared.report(rank, Err(error))
    }

    /// 仕事を積む前の集合通信を失敗にし、使用の表から外せる状態にする。
    ///
    /// 仕事を 1 つも積んでいないときだけ呼ぶ。待ちは `BackendFailure` で戻る。
    pub(super) fn withdraw(self) {
        let shared = &*self.shared;
        let mut state = shared.lock();
        state.reported.fill(true);
        state.unreported = 0;
        if matches!(state.outcome, Outcome::Pending) {
            state.outcome = Outcome::Failed(ContractError::BackendFailure {
                op: shared.op,
                backend: shared.backend,
                detail: format!(
                    "collective group {:?}: dropped before every rank submitted",
                    shared.group_name
                ),
            });
        }
        shared.observe();
        shared.changed.notify_all();
    }
}

impl Drop for __BackendCollectiveOperation {
    fn drop(&mut self) {
        let shared = &*self.shared;
        let mut state = shared.lock();
        if state.unreported > 0 && matches!(state.outcome, Outcome::Pending) {
            state.outcome = Outcome::Failed(ContractError::BackendFailure {
                op: shared.op,
                backend: shared.backend,
                detail: format!(
                    "collective group {:?}: operation dropped before every rank reported",
                    shared.group_name
                ),
            });
            shared.changed.notify_all();
        }
    }
}

/// バッファの世代・識別子・device の識別子。
type BufferKey = (u64, u64, u64);

fn key(buffer: &BufferHandle) -> BufferKey {
    (
        buffer.__backend_generation(),
        buffer.__backend_id(),
        buffer.__backend_device_id(),
    )
}

type Table = HashMap<BufferKey, Vec<Arc<Shared>>>;

/// バッファごとに、それを使う集合通信を持つ表。背後実装が device ごとに 1 つ持つ。
#[doc(hidden)]
#[allow(non_camel_case_types)]
#[derive(Default)]
pub struct __BackendCollectiveUses {
    uses: Mutex<Table>,
}

impl __BackendCollectiveUses {
    fn lock(&self) -> MutexGuard<'_, Table> {
        self.uses.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `operation` が `buffer` を使うことを載せる。完了を見た集合通信と、取り下げたものは表から除く。
    ///
    /// 照らしてから載せるときは `check_and_record` を使う。
    #[doc(hidden)]
    pub fn record(&self, buffer: &BufferHandle, operation: &__BackendCollectiveOperation) {
        record(&mut self.lock(), &[buffer], operation);
    }

    /// `after` を前提にする投入が `buffer` を使えるかを、待たずに照らす。
    ///
    /// # Errors
    ///
    /// `InvalidArgument`: `buffer` に載せた、取り下げていないもののうち、次のどちらかがある。
    /// - 失敗した（`after` の中身は見ない）。
    /// - `poll` の `Complete` も `wait_blocking` の `Ok` も返しておらず、`after` が指さない。
    #[doc(hidden)]
    pub fn check(
        &self,
        buffer: &BufferHandle,
        after: &[&CollectiveCompletion],
    ) -> Result<(), ContractError> {
        check(&mut self.lock(), buffer, after)
    }

    /// `buffers` の全部を照らしてから、`operation` が使うことを載せる。
    ///
    /// 照らしてから載せ終わるまで、表の錠を放さない。
    ///
    /// # Errors
    ///
    /// どれかを `check` が拒めば、その値を返す。1 件も載せない。
    #[doc(hidden)]
    pub fn check_and_record(
        &self,
        buffers: &[&BufferHandle],
        after: &[&CollectiveCompletion],
        operation: &__BackendCollectiveOperation,
    ) -> Result<(), ContractError> {
        let mut table = self.lock();
        for buffer in buffers {
            check(&mut table, buffer, after)?;
        }
        record(&mut table, buffers, operation);
        Ok(())
    }

    /// `buffer` に載せたものに、報告していない rank が残るものがあるか。
    #[doc(hidden)]
    pub fn in_use(&self, buffer: &BufferHandle) -> bool {
        let operations = self.lock().get(&key(buffer)).cloned().unwrap_or_default();
        operations.iter().any(|shared| shared.lock().unreported > 0)
    }
}

fn record(table: &mut Table, buffers: &[&BufferHandle], operation: &__BackendCollectiveOperation) {
    table.retain(|_, operations| {
        operations.retain(|shared| !shared.is_observed());
        !operations.is_empty()
    });
    for buffer in buffers {
        let operations = table.entry(key(buffer)).or_default();
        if !operations
            .iter()
            .any(|shared| Arc::ptr_eq(shared, &operation.shared))
        {
            operations.push(Arc::clone(&operation.shared));
        }
    }
}

fn check(
    table: &mut Table,
    buffer: &BufferHandle,
    after: &[&CollectiveCompletion],
) -> Result<(), ContractError> {
    let key = key(buffer);
    let Some(operations) = table.get_mut(&key) else {
        return Ok(());
    };
    operations.retain(|shared| !shared.is_observed());
    if operations.is_empty() {
        table.remove(&key);
        return Ok(());
    }
    for shared in operations {
        let failed = matches!(shared.lock().outcome, Outcome::Failed(_));
        // 上で除いた後に、別のスレッドが完了を見たか取り下げた。
        if shared.is_observed() {
            continue;
        }
        if failed {
            return Err(ContractError::InvalidArgument(format!(
                "collective group {:?}: buffer is used by a failed {} operation",
                shared.group_name, shared.op
            )));
        }
        let listed = after
            .iter()
            .any(|completion| Arc::ptr_eq(&completion.shared, shared));
        if !listed {
            return Err(ContractError::InvalidArgument(format!(
                "collective group {:?}: buffer is used by a {} operation whose completion has not been observed",
                shared.group_name, shared.op
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
    use crate::device::{Device, DeviceDiagnostics, DeviceOwnership};
    use crate::error_scope::ErrorRouter;
    use crate::execution::CommandQueue;
    use crate::memory::{BufferUsage, MemoryOps};

    /// `backend` と `generation` だけに答える device。
    struct Bare(BackendKind, u64);

    impl Capabilities for Bare {
        fn query(&self, _f: FeatureId) -> CapabilityLevel {
            unreachable!()
        }
        fn limits(&self) -> &LimitsTable {
            unreachable!()
        }
    }

    impl Device for Bare {
        fn backend(&self) -> BackendKind {
            self.0
        }
        fn ownership(&self) -> &DeviceOwnership {
            unreachable!()
        }
        fn generation(&self) -> u64 {
            self.1
        }
        fn memory(&self) -> &dyn MemoryOps {
            unreachable!()
        }
        fn queue(&self) -> &dyn CommandQueue {
            unreachable!()
        }
        fn diagnostics(&self) -> DeviceDiagnostics {
            unreachable!()
        }
        fn errors(&self) -> &ErrorRouter {
            unreachable!()
        }

        fn internal_counters(&self) -> crate::allocator_report::InternalCounters {
            unreachable!()
        }

        fn allocator_report(&self) -> crate::allocator_report::AllocatorReport {
            unreachable!()
        }
    }

    /// rank 0 が `Cuda`、ほかが `Metal` の group で集合通信を作る。
    fn operation(size: u64) -> __BackendCollectiveOperation {
        let devices: Vec<Bare> = (0..size)
            .map(|rank| {
                let backend = if rank == 0 {
                    BackendKind::Cuda
                } else {
                    BackendKind::Metal
                };
                Bare(backend, rank)
            })
            .collect();
        let borrowed: Vec<&dyn Device> = devices.iter().map(|d| d as &dyn Device).collect();
        let group = CollectiveGroup::new("workers", &borrowed).expect("valid group");
        __BackendCollectiveOperation::__backend_new(&group, "test_op")
    }

    fn buffer(generation: u64, id: u64, device_id: u64) -> BufferHandle {
        BufferHandle::__backend_new(generation, id, device_id, 4, BufferUsage::STORAGE)
    }

    fn failure() -> ContractError {
        ContractError::DeviceLost { generation: 7 }
    }

    fn assert_invalid<T: std::fmt::Debug>(result: Result<T, ContractError>) {
        assert!(
            matches!(result, Err(ContractError::InvalidArgument(ref m)) if m.contains("\"workers\"")),
            "{result:?}"
        );
    }

    #[test]
    fn completes_only_after_every_rank_reports() {
        let operation = operation(3);
        let first = operation.completion();
        let second = operation.completion();
        for rank in [2, 0] {
            operation.report_done(rank).expect("report");
            assert_eq!(first.poll(), Ok(CollectiveStatus::Pending));
        }
        operation.report_done(1).expect("report");
        assert_eq!(first.poll(), Ok(CollectiveStatus::Complete));
        assert_eq!(second.poll(), Ok(CollectiveStatus::Complete));
    }

    #[test]
    fn the_first_failure_is_shown_at_once_and_kept() {
        let operation = operation(3);
        let first = operation.completion();
        let second = operation.completion();
        operation.report_failed(1, failure()).expect("report");
        assert_eq!(first.poll(), Err(failure()));
        operation
            .report_failed(0, ContractError::DeviceMismatch)
            .expect("report");
        operation.report_done(2).expect("report");
        for completion in [&first, &second, &first] {
            assert_eq!(completion.poll(), Err(failure()));
        }
    }

    #[test]
    fn bad_and_repeated_reports_are_rejected_without_a_change() {
        let pending = operation(2);
        for rank in [2, u32::MAX] {
            assert_invalid(pending.report_done(rank));
            assert_invalid(pending.report_failed(rank, failure()));
        }
        pending.report_done(0).expect("report");
        assert_invalid(pending.report_done(0));
        assert_invalid(pending.report_failed(0, failure()));
        assert_eq!(pending.completion().poll(), Ok(CollectiveStatus::Pending));
        pending.report_done(1).expect("report");
        assert_eq!(pending.completion().poll(), Ok(CollectiveStatus::Complete));

        let failed = operation(2);
        failed.report_failed(0, failure()).expect("report");
        assert_invalid(failed.report_done(0));
        assert_eq!(failed.completion().poll(), Err(failure()));
    }

    #[test]
    fn dropping_before_every_report_fails_the_operation() {
        let dropped = operation(2);
        let completion = dropped.completion();
        dropped.report_done(0).expect("report");
        drop(dropped);
        assert!(matches!(
            completion.poll(),
            Err(ContractError::BackendFailure { op: "test_op", backend: BackendKind::Cuda, detail })
                if detail.contains("\"workers\"")
        ));

        let failed = operation(2);
        let completion = failed.completion();
        failed.report_failed(1, failure()).expect("report");
        drop(failed);
        assert_eq!(completion.poll(), Err(failure()));

        let done = operation(1);
        let completion = done.completion();
        done.report_done(0).expect("report");
        drop(done);
        assert_eq!(completion.poll(), Ok(CollectiveStatus::Complete));
    }

    #[test]
    fn check_rejects_a_finished_operation_until_it_is_observed() {
        let uses = __BackendCollectiveUses::default();
        let operation = operation(1);
        let used = buffer(1, 2, 3);
        uses.record(&used, &operation);
        assert_invalid(uses.check(&used, &[]));
        operation.report_done(0).expect("report");
        assert_invalid(uses.check(&used, &[]));
        operation.completion().poll().expect("complete");
        assert_eq!(uses.check(&used, &[]), Ok(()));
    }

    #[test]
    fn check_accepts_only_the_listed_completions() {
        let uses = __BackendCollectiveUses::default();
        let first = operation(1);
        let second = operation(1);
        let used = buffer(1, 2, 3);
        uses.record(&used, &first);
        let listed = first.completion();
        let other = second.completion();
        assert_eq!(uses.check(&used, &[&listed]), Ok(()));
        assert_invalid(uses.check(&used, &[&other]));

        uses.record(&used, &second);
        assert_invalid(uses.check(&used, &[&listed]));
        assert_invalid(uses.check(&used, &[&other]));
        assert_eq!(uses.check(&used, &[&listed, &other]), Ok(()));
    }

    #[test]
    fn a_failed_operation_is_rejected_even_when_listed() {
        let uses = __BackendCollectiveUses::default();
        let operation = operation(1);
        let used = buffer(1, 2, 3);
        uses.record(&used, &operation);
        operation.report_failed(0, failure()).expect("report");
        assert_invalid(uses.check(&used, &[&operation.completion()]));
        assert_invalid(uses.check(&used, &[]));
    }

    #[test]
    fn the_key_is_generation_id_and_device_id() {
        let uses = __BackendCollectiveUses::default();
        let operation = operation(1);
        uses.record(&buffer(1, 2, 3), &operation);
        assert_invalid(uses.check(&buffer(1, 2, 3), &[]));
        assert!(uses.in_use(&buffer(1, 2, 3)));
        for other in [buffer(9, 2, 3), buffer(1, 9, 3), buffer(1, 2, 9)] {
            assert_eq!(uses.check(&other, &[]), Ok(()));
            assert!(!uses.in_use(&other));
        }
    }

    #[test]
    fn a_failed_buffer_stays_in_use_until_every_rank_reports() {
        let uses = __BackendCollectiveUses::default();
        let operation = operation(2);
        let used = buffer(1, 2, 3);
        uses.record(&used, &operation);
        operation.report_failed(0, failure()).expect("report");
        assert!(uses.in_use(&used));
        operation.report_done(1).expect("report");
        assert!(!uses.in_use(&used));
        assert_invalid(uses.check(&used, &[]));
    }

    #[test]
    fn a_dropped_operation_keeps_the_buffer_in_use() {
        let uses = __BackendCollectiveUses::default();
        let operation = operation(2);
        let used = buffer(1, 2, 3);
        uses.record(&used, &operation);
        drop(operation);
        assert!(uses.in_use(&used));
        assert_invalid(uses.check(&used, &[]));
    }

    #[test]
    fn observed_operations_leave_the_table_and_failed_ones_stay() {
        let uses = __BackendCollectiveUses::default();
        let observed = operation(1);
        let failed = operation(1);
        let used = buffer(1, 1, 1);
        uses.record(&used, &observed);
        uses.record(&used, &observed);
        uses.record(&buffer(2, 2, 2), &failed);
        assert_eq!(uses.lock()[&key(&used)].len(), 1);

        observed.report_done(0).expect("report");
        observed.completion().poll().expect("complete");
        failed.report_failed(0, failure()).expect("report");
        assert_eq!(uses.check(&used, &[]), Ok(()));
        assert!(!uses.lock().contains_key(&key(&used)));

        uses.record(&used, &observed);
        uses.record(&buffer(3, 3, 3), &operation(1));
        let table = uses.lock();
        assert!(!table.contains_key(&key(&used)));
        assert!(table.contains_key(&key(&buffer(2, 2, 2))));
    }

    #[test]
    fn the_shared_values_are_send_and_sync() {
        fn needs_send_sync<T: Send + Sync>() {}
        needs_send_sync::<CollectiveCompletion>();
        needs_send_sync::<__BackendCollectiveOperation>();
        needs_send_sync::<__BackendCollectiveUses>();
    }

    #[cfg(feature = "native-blocking-wait")]
    mod blocking {
        use super::*;
        use std::sync::mpsc;
        use std::thread;

        #[test]
        fn a_zero_limit_looks_once_and_can_be_retried() {
            let operation = operation(1);
            let completion = operation.completion();
            assert_eq!(
                completion.wait_blocking(Some(Duration::ZERO)),
                Err(ContractError::Timeout)
            );
            assert_eq!(completion.poll(), Ok(CollectiveStatus::Pending));
            operation.report_done(0).expect("report");
            assert_eq!(completion.wait_blocking(Some(Duration::ZERO)), Ok(()));
        }

        #[test]
        fn a_wait_without_a_limit_returns_a_finished_result() {
            let done = operation(1);
            done.report_done(0).expect("report");
            assert_eq!(done.completion().wait_blocking(None), Ok(()));

            let failed = operation(1);
            failed.report_failed(0, failure()).expect("report");
            assert_eq!(failed.completion().wait_blocking(None), Err(failure()));
        }

        #[test]
        fn a_successful_wait_observes_the_completion() {
            let uses = __BackendCollectiveUses::default();
            let operation = operation(1);
            let used = buffer(1, 2, 3);
            uses.record(&used, &operation);
            operation.report_done(0).expect("report");
            assert_invalid(uses.check(&used, &[]));
            let completion = operation.completion();
            assert_eq!(completion.wait_blocking(Some(Duration::MAX)), Ok(()));
            assert_eq!(uses.check(&used, &[]), Ok(()));
        }

        /// 別のスレッドが `limit` の待ちに入ってから `advance` を呼び、その待ちの戻り値を返す。
        fn wait_across(
            limit: Option<Duration>,
            advance: impl FnOnce(__BackendCollectiveOperation),
        ) -> Result<(), ContractError> {
            let operation = operation(1);
            let completion = operation.completion();
            let (sender, receiver) = mpsc::channel();
            thread::spawn(move || sender.send(completion.wait_blocking(limit)));
            while operation.shared.lock().waiters == 0 {
                assert_eq!(receiver.try_recv(), Err(mpsc::TryRecvError::Empty));
                thread::yield_now();
            }
            advance(operation);
            receiver
                .recv_timeout(Duration::from_secs(60))
                .expect("the waiting thread returns")
        }

        /// 起こされずに残った待ちが試験を止め続けないための上限。
        const LIMIT: Option<Duration> = Some(Duration::from_secs(120));

        #[test]
        fn another_thread_wakes_on_the_last_report() {
            let result = wait_across(LIMIT, |operation| {
                operation.report_done(0).expect("report");
            });
            assert_eq!(result, Ok(()));
        }

        #[test]
        fn another_thread_wakes_on_a_failure() {
            let result = wait_across(LIMIT, |operation| {
                operation.report_failed(0, failure()).expect("report");
            });
            assert_eq!(result, Err(failure()));
        }

        #[test]
        fn another_thread_wakes_when_the_operation_is_dropped() {
            let result = wait_across(LIMIT, drop);
            assert!(matches!(result, Err(ContractError::BackendFailure { .. })));
        }

        #[test]
        fn a_wait_without_a_deadline_stays_until_the_last_report() {
            // `Duration::MAX` は期限の時刻を表せないので、`None` と同じく期限なしになる。
            for limit in [None, Some(Duration::MAX)] {
                let result = wait_across(limit, |operation| {
                    operation.report_done(0).expect("report");
                });
                assert_eq!(result, Ok(()), "{limit:?}");
            }
        }
    }
}
