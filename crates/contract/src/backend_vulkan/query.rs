//! Vulkan の背後実装の問合せの組（`QuerySetOps`）。
//!
//! `Timestamp` の組の作成・破棄・種類と個数・刻みの周期を扱う。使えるかは `open_device` が 1 回だけ捕捉する。
//! 表は `Buffers` の欄に置く。錠の順は、バッファの表（この表を含む）、次に投入済みの表。
//! 組を参照する投入が終わっていない間は破棄を遅らせ、回収の点で手放す。
//! 下位の呼び出しは `QueryCalls` の裏に置き、順と失敗の後の表は device に触らない試験で確かめる。
//!
//! spec との対応: TASK-616（ポインタ表記。説明は `docs/vulkan-query-set.md`）。

use std::collections::BTreeMap;

use ash::vk;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{CommandEncoder, QUERY_SIZE, validate_query_set_count};
use fandhe_silicon_core::memory::BufferHandle;
use fandhe_silicon_core::query_set::{QuerySetDescriptor, QuerySetHandle, QuerySetOps, QueryType};

use super::{BACKEND, PendingReleases, VulkanDevice, remove_issued, unsupported};

/// 失敗の値に載せる、作成の操作の名前。
const OP_CREATE: &str = "create_query_set";

/// `open_device` が捕捉する、タイムスタンプを使えるかと刻みの周期。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct QueryContext {
    /// 使う queue family が時刻を書け、compute と graphics の queue で時刻が同じ単位で、刻みの周期が正かつ有限か。
    usable: bool,
    /// 刻みの周期（ナノ秒 / 刻み）。
    period: f64,
}

/// queue family の有効なビット数と限界値から捕捉を作る。family の添字が列の外なら非対応にする。
pub(super) fn capture(
    families: &[vk::QueueFamilyProperties],
    family: u32,
    limits: &vk::PhysicalDeviceLimits,
) -> QueryContext {
    let valid_bits = usize::try_from(family)
        .ok()
        .and_then(|index| families.get(index))
        .map_or(0, |properties| properties.timestamp_valid_bits);
    QueryContext {
        usable: valid_bits != 0
            && limits.timestamp_compute_and_graphics == vk::TRUE
            && limits.timestamp_period.is_finite()
            && limits.timestamp_period > 0.0,
        period: f64::from(limits.timestamp_period),
    }
}

/// 表の項目。
struct QuerySetEntry {
    pool: vk::QueryPool,
    /// 払い出したときの device の世代。
    generation: u64,
    /// 組を使った最後の投入の通し番号。使っていなければ `None`。
    last_submission: Option<u64>,
}

/// 問合せの組の表。識別子は 1 から払い出し、再利用しない。
#[derive(Default)]
pub(super) struct QuerySetTable {
    last_id: u64,
    map: BTreeMap<u64, QuerySetEntry>,
    /// 表から外したが、参照する投入が終わっていない組。
    pending: PendingReleases<vk::QueryPool>,
}

impl QuerySetTable {
    /// 次に払い出す識別子。尽きていたら `None`。表は変えない。
    fn next_id(&self) -> Option<u64> {
        self.last_id.checked_add(1)
    }

    /// 破棄を遅らせている組があるか。
    pub(super) fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }
}

/// 下位の呼び出し。実物は `VulkanQueryCalls`、試験は記録するだけの値。
trait QueryCalls {
    fn create_query_pool(&self, count: u32) -> Result<vk::QueryPool, vk::Result>;
    fn destroy_query_pool(&self, pool: vk::QueryPool);
}

/// 開いている device への下位の呼び出し。
struct VulkanQueryCalls<'a> {
    device: &'a ash::Device,
}

impl QueryCalls for VulkanQueryCalls<'_> {
    fn create_query_pool(&self, count: u32) -> Result<vk::QueryPool, vk::Result> {
        let info = vk::QueryPoolCreateInfo::default()
            .query_type(vk::QueryType::TIMESTAMP)
            .query_count(count);
        // SAFETY: `device` は生きている device。`info` は局所の値で `pNext` は無く、`count` は
        // `validate_query_set_count` を通した値（1 以上・上限以下）。
        unsafe { self.device.create_query_pool(&info, None) }
    }

    fn destroy_query_pool(&self, pool: vk::QueryPool) {
        // SAFETY: `pool` は同じ device が作り、表から外した値で、1 回だけ渡す。参照する投入が終わっているか、
        // `device_wait_idle` の後で、呼び出し側は投入の資源を漏らすときには呼ばない。`Native` が device を破棄する前に呼ぶ。
        unsafe { self.device.destroy_query_pool(pool, None) }
    }
}

/// 個数・種類・捕捉の順に照らす。作らない形と使えない device は `Unsupported`。
fn check_request(ctx: &QueryContext, desc: &QuerySetDescriptor<'_>) -> Result<(), ContractError> {
    validate_query_set_count(desc.count)?;
    if desc.ty != QueryType::Timestamp || !ctx.usable {
        return Err(unsupported(OP_CREATE));
    }
    Ok(())
}

/// ロストの照らし（下位を呼ばない）の後に `check_request` を行い、呼んだ時点の世代を返す。
fn prepare(
    ctx: &QueryContext,
    desc: &QuerySetDescriptor<'_>,
    ensure_not_lost: impl FnOnce() -> Result<u64, ContractError>,
) -> Result<u64, ContractError> {
    let generation = ensure_not_lost()?;
    check_request(ctx, desc)?;
    Ok(generation)
}

/// 下位の作成の失敗を契約のエラーへ写す。
fn create_failure(result: vk::Result, count: u32) -> ContractError {
    match result {
        vk::Result::ERROR_OUT_OF_HOST_MEMORY | vk::Result::ERROR_OUT_OF_DEVICE_MEMORY => {
            ContractError::AllocationFailed {
                requested_bytes: u64::from(count).saturating_mul(QUERY_SIZE),
            }
        }
        other => ContractError::BackendFailure {
            op: OP_CREATE,
            backend: BACKEND,
            detail: format!("create_query_pool: {other:?}"),
        },
    }
}

/// 組を作って表に入れ、識別子を返す。失敗の後は表も `last_id` も変えない。
fn create_and_register(
    calls: Option<&impl QueryCalls>,
    table: &mut QuerySetTable,
    count: u32,
    generation: u64,
) -> Result<u64, ContractError> {
    let calls = calls.ok_or_else(|| {
        ContractError::DeviceUnavailable("create_query_set: device is not open".to_string())
    })?;
    let id = table.next_id().ok_or(ContractError::AllocationFailed {
        requested_bytes: u64::from(count).saturating_mul(QUERY_SIZE),
    })?;
    let pool = calls
        .create_query_pool(count)
        .map_err(|result| create_failure(result, count))?;
    table.last_id = id;
    table.map.insert(
        id,
        QuerySetEntry {
            pool,
            generation,
            last_submission: None,
        },
    );
    Ok(id)
}

/// 自分の device の組を表から外す。すぐ手放せるなら組を返し、参照する投入が終わっていなければ遅らせて `None`。
///
/// 別の device・表に無い・世代違いのハンドルは、表を変えずに `None`。
fn take_for_destroy(
    table: &mut QuerySetTable,
    device_id: u64,
    handle: &QuerySetHandle,
    unfinished: impl FnOnce(u64) -> bool,
) -> Option<vk::QueryPool> {
    if handle.__backend_device_id() != device_id {
        return None;
    }
    let entry = remove_issued(
        &mut table.map,
        handle.__backend_id(),
        handle.__backend_generation(),
        |entry| entry.generation,
    )?;
    match entry.last_submission {
        Some(sequence) if unfinished(sequence) => {
            table.pending.push(sequence, entry.pool);
            None
        }
        _ => Some(entry.pool),
    }
}

/// 遅らせていた組のうち、参照する投入が終わったものを手放す。
pub(super) fn release_finished_pools(
    device: &ash::Device,
    table: &mut QuerySetTable,
    unfinished: impl Fn(u64) -> bool,
) {
    release_with(&VulkanQueryCalls { device }, table, unfinished);
}

fn release_with(
    calls: &impl QueryCalls,
    table: &mut QuerySetTable,
    unfinished: impl Fn(u64) -> bool,
) {
    for pool in table.pending.take_finished(unfinished) {
        calls.destroy_query_pool(pool);
    }
}

/// device の破棄で、表と遅らせていた組を全部手放す。
pub(super) fn destroy_all(device: &ash::Device, table: &mut QuerySetTable) {
    destroy_every(&VulkanQueryCalls { device }, table);
}

fn destroy_every(calls: &impl QueryCalls, table: &mut QuerySetTable) {
    for entry in std::mem::take(&mut table.map).into_values() {
        calls.destroy_query_pool(entry.pool);
    }
    for pool in table.pending.drain() {
        calls.destroy_query_pool(pool);
    }
}

/// 刻みの周期。ロストの照らしの後、使えない device では `Unsupported`（0 を返さない）。
fn period_with(
    ctx: &QueryContext,
    ensure_not_lost: impl FnOnce() -> Result<u64, ContractError>,
) -> Result<f64, ContractError> {
    ensure_not_lost()?;
    if ctx.usable {
        Ok(ctx.period)
    } else {
        Err(unsupported("timestamp_period"))
    }
}

impl VulkanDevice {
    /// 開いている device の下位の呼び出しの口。device が無ければ `None`。
    fn query_calls(&self) -> Option<VulkanQueryCalls<'_>> {
        self.native
            .device
            .as_ref()
            .map(|device| VulkanQueryCalls { device })
    }
}

impl QuerySetOps for VulkanDevice {
    /// ロスト・個数・種類・捕捉の順に照らしてから、`Timestamp` の組を 1 つ作る。
    ///
    /// 照らしの失敗は下位の作成を呼ばず、表も変えない。
    fn create_query_set(
        &self,
        desc: &QuerySetDescriptor<'_>,
    ) -> Result<QuerySetHandle, ContractError> {
        let generation = prepare(&self.query, desc, || {
            self.check_not_lost()?;
            Ok(self.current_generation())
        })?;
        let calls = self.query_calls();
        let id = {
            let mut buffers = self.lock();
            create_and_register(calls.as_ref(), &mut buffers.queries, desc.count, generation)?
        };
        Ok(QuerySetHandle::__backend_new(
            generation, id, self.id, desc.ty, desc.count,
        ))
    }

    fn write_timestamp(
        &self,
        _encoder: &mut CommandEncoder,
        _query_set: &QuerySetHandle,
        _query_index: u32,
    ) -> Result<(), ContractError> {
        Err(unsupported("write_timestamp"))
    }

    fn resolve_query_set(
        &self,
        _encoder: &mut CommandEncoder,
        _query_set: &QuerySetHandle,
        _first_query: u32,
        _query_count: u32,
        _destination: &BufferHandle,
        _destination_offset: u64,
    ) -> Result<(), ContractError> {
        Err(unsupported("resolve_query_set"))
    }

    /// この device の組を表から外す。参照する投入が終わっていなければ、回収の点まで手放しを遅らせる。ロストの後も動く。
    fn destroy(&self, query_set: QuerySetHandle) {
        let mut buffers = self.lock();
        let pool = take_for_destroy(&mut buffers.queries, self.id, &query_set, |sequence| {
            self.submission_unfinished(sequence)
        });
        if let Some(pool) = pool
            && let Some(calls) = self.query_calls()
        {
            calls.destroy_query_pool(pool);
        }
    }

    fn timestamp_period(&self) -> Result<f64, ContractError> {
        period_with(&self.query, || {
            self.check_not_lost()?;
            Ok(self.current_generation())
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use ash::vk::Handle;

    use super::super::Buffers;
    use super::*;

    /// ash の型は `Debug` を持たないので、`==` で比べる `assert_eq!`。
    macro_rules! assert_eq {
        ($a:expr, $b:expr $(,)?) => {
            assert!($a == $b)
        };
    }

    const USABLE: QueryContext = QueryContext {
        usable: true,
        period: 52.0,
    };
    const UNUSABLE: QueryContext = QueryContext {
        usable: false,
        period: 52.0,
    };

    /// 呼ばれた下位の呼び出しを記録し、作成に結果コードを差し込む。
    struct Recorder {
        created: RefCell<Vec<u32>>,
        destroyed: RefCell<Vec<u64>>,
        fail: Option<vk::Result>,
    }

    impl Recorder {
        fn new() -> Self {
            Self {
                created: RefCell::new(Vec::new()),
                destroyed: RefCell::new(Vec::new()),
                fail: None,
            }
        }
        fn failing(result: vk::Result) -> Self {
            Self {
                fail: Some(result),
                ..Self::new()
            }
        }
    }

    impl QueryCalls for Recorder {
        fn create_query_pool(&self, count: u32) -> Result<vk::QueryPool, vk::Result> {
            if let Some(result) = self.fail {
                return Err(result);
            }
            let mut created = self.created.borrow_mut();
            created.push(count);
            Ok(vk::QueryPool::from_raw(created.len() as u64))
        }
        fn destroy_query_pool(&self, pool: vk::QueryPool) {
            self.destroyed.borrow_mut().push(pool.as_raw());
        }
    }

    fn desc(ty: QueryType, count: u32) -> QuerySetDescriptor<'static> {
        QuerySetDescriptor::new(ty, count)
    }

    fn ok_gen() -> Result<u64, ContractError> {
        Ok(7)
    }

    fn handle(id: u64, device: u64, generation: u64) -> QuerySetHandle {
        QuerySetHandle::__backend_new(generation, id, device, QueryType::Timestamp, 4)
    }

    fn registered(recorder: &Recorder, table: &mut QuerySetTable) -> u64 {
        create_and_register(Some(recorder), table, 4, 7).unwrap()
    }

    #[test]
    fn unsupported_shapes_do_not_reach_the_lower_call() {
        for (ctx, ty) in [
            (USABLE, QueryType::Occlusion),
            (USABLE, QueryType::PipelineStatistics),
            (UNUSABLE, QueryType::Timestamp),
        ] {
            let result = prepare(&ctx, &desc(ty, 4), ok_gen);
            assert!(matches!(
                result,
                Err(ContractError::Unsupported {
                    op: "create_query_set",
                    ..
                })
            ));
        }
    }

    #[test]
    fn a_lost_device_returns_before_any_check() {
        let result = prepare(&USABLE, &desc(QueryType::Timestamp, 0), || {
            Err(ContractError::DeviceLost { generation: 3 })
        });
        assert!(matches!(
            result,
            Err(ContractError::DeviceLost { generation: 3 })
        ));
    }

    #[test]
    fn count_bounds_are_checked_before_the_kind() {
        for count in [0, 4097] {
            let result = prepare(&UNUSABLE, &desc(QueryType::Occlusion, count), ok_gen);
            assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
        }
        for count in [1, 4096] {
            let recorder = Recorder::new();
            let mut table = QuerySetTable::default();
            let generation = prepare(&USABLE, &desc(QueryType::Timestamp, count), ok_gen).unwrap();
            assert_eq!(generation, 7);
            create_and_register(Some(&recorder), &mut table, count, generation).unwrap();
            assert_eq!(recorder.created.borrow().as_slice(), &[count][..]);
        }
    }

    #[test]
    fn ids_start_at_one_and_are_not_reused() {
        let recorder = Recorder::new();
        let mut table = QuerySetTable::default();
        assert_eq!(registered(&recorder, &mut table), 1);
        assert_eq!(registered(&recorder, &mut table), 2);
        let first = handle(1, 9, 7);
        assert!(take_for_destroy(&mut table, 9, &first, |_| false).is_some());
        assert_eq!(registered(&recorder, &mut table), 3);
    }

    #[test]
    fn an_exhausted_id_space_fails_without_touching_the_table() {
        let recorder = Recorder::new();
        let mut table = QuerySetTable {
            last_id: u64::MAX,
            ..QuerySetTable::default()
        };
        let result = create_and_register(Some(&recorder), &mut table, 4, 7);
        assert!(matches!(
            result,
            Err(ContractError::AllocationFailed {
                requested_bytes: 32
            })
        ));
        assert!(recorder.created.borrow().is_empty());
        assert!(recorder.destroyed.borrow().is_empty());
        assert!(table.map.is_empty());
        assert_eq!(table.last_id, u64::MAX);
    }

    #[test]
    fn lower_failures_map_and_leave_the_table_unchanged() {
        for result in [
            vk::Result::ERROR_OUT_OF_HOST_MEMORY,
            vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
        ] {
            let recorder = Recorder::failing(result);
            let mut table = QuerySetTable::default();
            let err = create_and_register(Some(&recorder), &mut table, 4, 7);
            assert!(matches!(
                err,
                Err(ContractError::AllocationFailed {
                    requested_bytes: 32
                })
            ));
            assert!(table.map.is_empty());
            assert_eq!(table.last_id, 0);
        }
        let recorder = Recorder::failing(vk::Result::ERROR_INITIALIZATION_FAILED);
        let mut table = QuerySetTable::default();
        let err = create_and_register(Some(&recorder), &mut table, 4, 7);
        assert!(matches!(
            err,
            Err(ContractError::BackendFailure {
                op: "create_query_set",
                ..
            })
        ));
        assert!(table.map.is_empty());
        assert_eq!(table.last_id, 0);
    }

    #[test]
    fn a_missing_device_is_unavailable() {
        let mut table = QuerySetTable::default();
        let err = create_and_register(None::<&Recorder>, &mut table, 4, 7);
        assert!(matches!(err, Err(ContractError::DeviceUnavailable(_))));
    }

    #[test]
    fn destroy_ignores_foreign_unknown_and_stale_handles() {
        let recorder = Recorder::new();
        let mut table = QuerySetTable::default();
        let id = registered(&recorder, &mut table);
        for h in [handle(id, 10, 7), handle(id + 5, 9, 7), handle(id, 9, 8)] {
            assert!(take_for_destroy(&mut table, 9, &h, |_| false).is_none());
            assert_eq!(table.map.len(), 1);
            assert!(!table.has_pending());
        }
        let pool = take_for_destroy(&mut table, 9, &handle(id, 9, 7), |_| false);
        assert!(pool.is_some());
        assert!(table.map.is_empty());
        assert!(take_for_destroy(&mut table, 9, &handle(id, 9, 7), |_| false).is_none());
    }

    #[test]
    fn destroy_is_delayed_while_a_submission_uses_the_set() {
        let recorder = Recorder::new();
        let mut table = QuerySetTable::default();
        let id = registered(&recorder, &mut table);
        table.map.get_mut(&id).unwrap().last_submission = Some(5);
        let taken = take_for_destroy(&mut table, 9, &handle(id, 9, 7), |s| s == 5);
        assert!(taken.is_none());
        assert!(table.map.is_empty());
        assert!(table.has_pending());
        assert!(recorder.destroyed.borrow().is_empty());

        release_with(&recorder, &mut table, |_| true);
        assert!(recorder.destroyed.borrow().is_empty());
        assert!(table.has_pending());

        release_with(&recorder, &mut table, |_| false);
        assert_eq!(recorder.destroyed.borrow().as_slice(), &[1][..]);
        assert!(!table.has_pending());
        release_with(&recorder, &mut table, |_| false);
        assert_eq!(recorder.destroyed.borrow().len(), 1);
    }

    #[test]
    fn a_finished_submission_is_released_at_once() {
        let recorder = Recorder::new();
        let mut table = QuerySetTable::default();
        let id = registered(&recorder, &mut table);
        table.map.get_mut(&id).unwrap().last_submission = Some(5);
        let taken = take_for_destroy(&mut table, 9, &handle(id, 9, 7), |_| false);
        assert!(taken.is_some());
        assert!(!table.has_pending());
    }

    #[test]
    fn destroy_every_releases_the_table_and_the_delayed_sets() {
        let recorder = Recorder::new();
        let mut buffers = Buffers::default();
        let table = &mut buffers.queries;
        let a = registered(&recorder, table);
        registered(&recorder, table);
        table.map.get_mut(&a).unwrap().last_submission = Some(1);
        take_for_destroy(table, 9, &handle(a, 9, 7), |_| true);
        destroy_every(&recorder, table);
        let mut destroyed = recorder.destroyed.borrow().clone();
        destroyed.sort_unstable();
        assert_eq!(destroyed, vec![1, 2]);
        assert!(table.map.is_empty());
        assert!(!table.has_pending());
    }

    #[test]
    fn period_is_the_captured_value_and_never_zero_when_unusable() {
        assert_eq!(period_with(&USABLE, ok_gen).unwrap(), 52.0);
        assert!(matches!(
            period_with(&UNUSABLE, ok_gen),
            Err(ContractError::Unsupported {
                op: "timestamp_period",
                ..
            })
        ));
        assert!(matches!(
            period_with(&USABLE, || Err(ContractError::DeviceLost { generation: 2 })),
            Err(ContractError::DeviceLost { generation: 2 })
        ));
    }

    #[test]
    fn capture_covers_the_four_cases() {
        let limits = |both: vk::Bool32| vk::PhysicalDeviceLimits {
            timestamp_period: 2.5,
            timestamp_compute_and_graphics: both,
            ..Default::default()
        };
        let family = |bits: u32| vk::QueueFamilyProperties {
            timestamp_valid_bits: bits,
            ..Default::default()
        };

        let both = capture(&[family(64)], 0, &limits(vk::TRUE));
        assert!(both.usable);
        assert_eq!(both.period, 2.5_f64);
        assert!(!capture(&[family(0)], 0, &limits(vk::TRUE)).usable);
        assert!(!capture(&[family(64)], 0, &limits(vk::FALSE)).usable);
        assert!(!capture(&[family(64)], 3, &limits(vk::TRUE)).usable);
    }

    #[test]
    fn capture_rejects_non_positive_or_non_finite_period() {
        let family = [vk::QueueFamilyProperties {
            timestamp_valid_bits: 64,
            ..Default::default()
        }];
        for period in [0.0_f32, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let limits = vk::PhysicalDeviceLimits {
                timestamp_period: period,
                timestamp_compute_and_graphics: vk::TRUE,
                ..Default::default()
            };
            assert!(!capture(&family, 0, &limits).usable, "{period}");
        }
    }
}
