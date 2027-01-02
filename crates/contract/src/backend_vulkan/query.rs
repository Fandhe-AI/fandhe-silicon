//! Vulkan の背後実装の問合せの組（`QuerySetOps`）。
//!
//! `Timestamp` の組の作成・破棄・種類と個数・刻みの周期・書き込みの記録・結果の解決の記録を扱う。使えるかは `open_device` が 1 回だけ捕捉する。
//! 表は `Buffers` の欄に置く。錠の順は、バッファの表（この表を含む）、次に投入済みの表。
//! 組を参照する投入が終わっていない間は破棄を遅らせ、回収の点で手放す。
//! 下位の呼び出しは `QueryCalls` の裏に置き、順と失敗の後の表は device に触らない試験で確かめる。
//!
//! spec との対応: TASK-616（ポインタ表記。説明は `docs/vulkan-query-set.md`）。

use std::collections::{BTreeMap, BTreeSet};

use ash::vk;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    CommandEncoder, QUERY_SIZE, validate_query_resolve, validate_query_set_count,
};
use fandhe_silicon_core::memory::{BufferHandle, UsageRole};
use fandhe_silicon_core::query_set::{
    QuerySetDescriptor, QuerySetHandle, QuerySetOps, QueryType, RecordedUse, ResolveLedger,
};

use super::{
    BACKEND, InFlightUses, PendingReleases, RecordedBuffer, TransferCommand, TransferJob,
    TransferOperand, TransferRecord, VulkanDevice, check_transfer_operand, check_transfer_usage,
    remove_issued, unsupported,
};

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
    /// 組を使った投入の通し番号の組。
    uses: InFlightUses,
    /// 払い出したときの種類。
    ty: QueryType,
    /// 払い出したときの個数。
    count: u32,
    /// 成功した投入が全範囲のリセットを済ませたか。
    initialized: bool,
}

/// 記録の時点の、組への参照（識別子と世代）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RecordedQuerySet {
    pub(super) query_set_id: u64,
    pub(super) generation: u64,
}

/// 記録先に積んだ、タイムスタンプの書き込み 1 件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TimestampRecord {
    pub(super) query_set: RecordedQuerySet,
    pub(super) index: u32,
}

/// 記録先に積んだ、問合せの結果の解決 1 件。`query_count` は 1 以上。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ResolveRecord {
    pub(super) query_set: RecordedQuerySet,
    pub(super) first_query: u32,
    pub(super) query_count: u32,
    pub(super) dst: RecordedBuffer,
    pub(super) dst_offset: u64,
}

/// 表から引いた組の事実。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct QueryFacts {
    generation: u64,
    ty: QueryType,
    count: u32,
}

/// 書き込みの引数のハンドルが言う値と、表から引いた事実。
#[derive(Debug, Clone, Copy)]
struct QuerySetOperand {
    same_device: bool,
    id: u64,
    generation: u64,
    ty: QueryType,
    count: u32,
    entry: Option<QueryFacts>,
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

    /// 識別子の組の事実。表に無ければ `None`。
    pub(super) fn facts(&self, id: u64) -> Option<QueryFacts> {
        self.map.get(&id).map(|entry| QueryFacts {
            generation: entry.generation,
            ty: entry.ty,
            count: entry.count,
        })
    }

    /// 識別子の組の払い出しの世代。表に無ければ `None`。
    pub(super) fn generation_of(&self, id: u64) -> Option<u64> {
        self.map.get(&id).map(|entry| entry.generation)
    }

    /// 識別子の組の native の pool。表に無ければ `None`。
    pub(super) fn pool_of(&self, id: u64) -> Option<vk::QueryPool> {
        self.map.get(&id).map(|entry| entry.pool)
    }

    /// 使う組から、終わった投入の番号を外す。投入の前に呼ぶ。
    pub(super) fn forget_finished(
        &mut self,
        used: &BTreeSet<u64>,
        unfinished: impl Fn(u64) -> bool,
    ) {
        for id in used {
            if let Some(entry) = self.map.get_mut(id) {
                entry.uses.forget_finished(&unfinished);
            }
        }
    }

    /// 使う組のうち、まだ全範囲のリセットを済ませていないものの（pool, 個数）を識別子の昇順で返す。
    pub(super) fn first_use_resets(&self, used: &BTreeSet<u64>) -> Vec<(vk::QueryPool, u32)> {
        used.iter()
            .filter_map(|id| self.map.get(id))
            .filter(|entry| !entry.initialized)
            .map(|entry| (entry.pool, entry.count))
            .collect()
    }

    /// 使う組のうち、まだ全範囲のリセットを済ませていないものの識別子。
    pub(super) fn uninitialized(&self, used: &BTreeSet<u64>) -> BTreeSet<u64> {
        used.iter()
            .copied()
            .filter(|id| self.map.get(id).is_some_and(|entry| !entry.initialized))
            .collect()
    }

    /// 組を、全範囲のリセットを済ませていない状態に戻す。リセットを含む投入が積まれたと言えないときに呼ぶ。
    pub(super) fn require_reset(&mut self, ids: &BTreeSet<u64>) {
        for id in ids {
            if let Some(entry) = self.map.get_mut(id) {
                entry.initialized = false;
            }
        }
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
            uses: InFlightUses::default(),
            ty: QueryType::Timestamp,
            count,
            initialized: false,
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
    unfinished: impl Fn(u64) -> bool,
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
    if entry.uses.in_use(unfinished) {
        table.pending.push(entry.uses, entry.pool);
        None
    } else {
        Some(entry.pool)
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

/// 組のハンドルを、ロスト・device・表・世代・種類と個数の順に照らす（記録先の照らしは呼び出し側が先に済ませる）。
fn check_query_set_handle(
    ensure_not_lost: impl FnOnce() -> Result<(), ContractError>,
    operand: QuerySetOperand,
) -> Result<QueryFacts, ContractError> {
    ensure_not_lost()?;
    if !operand.same_device {
        return Err(ContractError::DeviceMismatch);
    }
    let not_live = || ContractError::InvalidArgument("query set handle is not live".into());
    let entry = operand.entry.ok_or_else(not_live)?;
    if entry.generation != operand.generation {
        return Err(ContractError::InvalidArgument(
            "query set handle generation does not match".into(),
        ));
    }
    if entry.ty != operand.ty || entry.count != operand.count {
        return Err(not_live());
    }
    Ok(entry)
}

/// `write_timestamp` の記録の時点の照らし。device に触らない。
///
/// - 順: 記録先が開いている・ロスト・組のハンドル・種類と添字・使える device
/// - エラー: 記録先と入力の外れは `InvalidArgument`、別の device は `DeviceMismatch`、使えない device は `Unsupported`
fn check_timestamp_record(
    encoder_open: bool,
    ensure_not_lost: impl FnOnce() -> Result<(), ContractError>,
    operand: QuerySetOperand,
    index: u32,
    usable: bool,
) -> Result<TimestampRecord, ContractError> {
    if !encoder_open {
        return Err(ContractError::InvalidArgument(
            "encoder is not open on this device".into(),
        ));
    }
    let entry = check_query_set_handle(ensure_not_lost, operand)?;
    if entry.ty != QueryType::Timestamp || index >= entry.count {
        return Err(ContractError::InvalidArgument(
            "timestamp query index is out of range".into(),
        ));
    }
    if !usable {
        return Err(unsupported("write_timestamp"));
    }
    Ok(TimestampRecord {
        query_set: RecordedQuerySet {
            query_set_id: operand.id,
            generation: operand.generation,
        },
        index,
    })
}

/// `resolve_query_set` の範囲の引数。
#[derive(Debug, Clone, Copy)]
struct ResolveRange {
    first_query: u32,
    query_count: u32,
    dst_offset: u64,
}

/// `resolve_query_set` の記録の時点の照らし。device に触らない。
///
/// - 順: 記録先が開いている・ロスト・組のハンドル・解決先のバッファ・解決先の用途・範囲と整列と長さ・`query_count` が 0（何も記録せず `Ok(None)`）・確かめていない解決先
/// - `ledger_check` は解決先を台帳に当てた結果で、呼び出し側がバッファの表の錠の中で求める
/// - `query_count` が 0 のときは台帳の照らしの前に `Ok(None)` を返す（台帳の結果は見ない）
fn check_resolve_record(
    encoder_open: bool,
    ensure_not_lost: impl FnOnce() -> Result<(), ContractError>,
    set: QuerySetOperand,
    dst: TransferOperand,
    range: ResolveRange,
    ledger_check: Result<(), ContractError>,
) -> Result<Option<ResolveRecord>, ContractError> {
    if !encoder_open {
        return Err(ContractError::InvalidArgument(
            "encoder is not open on this device".into(),
        ));
    }
    let facts = check_query_set_handle(ensure_not_lost, set)?;
    let dst_entry = check_transfer_operand(dst)?;
    check_transfer_usage(
        "resolve_query_set",
        dst_entry.usage,
        UsageRole::QueryResolveDestination,
    )?;
    validate_query_resolve(
        facts.count,
        QUERY_SIZE,
        range.first_query,
        range.query_count,
        dst_entry.allocation_len,
        range.dst_offset,
    )?;
    if range.query_count == 0 {
        return Ok(None);
    }
    ledger_check?;
    Ok(Some(ResolveRecord {
        query_set: RecordedQuerySet {
            query_set_id: set.id,
            generation: set.generation,
        },
        first_query: range.first_query,
        query_count: range.query_count,
        dst: RecordedBuffer {
            buffer_id: dst_entry.buffer_id,
            generation: dst_entry.generation,
        },
        dst_offset: range.dst_offset,
    }))
}

/// 投入の時の、確かめていない解決先の照らし。`groups` は渡した記録先の順の列で、1 つの投入として照らす。
///
/// 通れば、解決先の識別子を並びの順に重複なく返す。台帳は変えない。
pub(super) fn check_submission_resolves(
    groups: &[Vec<TransferRecord>],
    ledger: &ResolveLedger,
) -> Result<Vec<u64>, ContractError> {
    enum Slot {
        Buffers(Vec<u64>),
        Resolve(u64),
    }
    let slots: Vec<Slot> = groups
        .iter()
        .flatten()
        .filter_map(|record| match record {
            TransferRecord::Timestamp(_) => None,
            TransferRecord::Resolve(resolve) => Some(Slot::Resolve(resolve.dst.buffer_id)),
            other => Some(Slot::Buffers(
                other.buffers().iter().map(|b| b.buffer_id).collect(),
            )),
        })
        .collect();
    let uses: Vec<RecordedUse<'_>> = slots
        .iter()
        .map(|slot| match slot {
            Slot::Buffers(ids) => RecordedUse::Buffers(ids),
            Slot::Resolve(destination) => RecordedUse::Resolve {
                destination: *destination,
            },
        })
        .collect();
    ledger.check_submission(&uses)?;
    let mut seen = BTreeSet::new();
    Ok(slots
        .iter()
        .filter_map(|slot| match slot {
            Slot::Resolve(id) if seen.insert(*id) => Some(*id),
            _ => None,
        })
        .collect())
}

/// 投入が使う組（タイムスタンプの書き込みと解決）の識別子。
pub(super) fn used_query_sets(jobs: &[Vec<TransferJob>]) -> BTreeSet<u64> {
    jobs.iter()
        .flatten()
        .filter_map(|job| match job {
            TransferJob::Timestamp { query_set, .. } | TransferJob::Resolve { query_set, .. } => {
                Some(*query_set)
            }
            _ => None,
        })
        .collect()
}

/// 解決の直前に置く全体のメモリバリアの段と access（元の段, 先の段, 元の access, 先の access）。
///
/// 先の段は写しの段（`TRANSFER`）で、その段で起きる種類の access だけを置く。
pub(super) fn resolve_barrier_masks() -> (
    vk::PipelineStageFlags,
    vk::PipelineStageFlags,
    vk::AccessFlags,
    vk::AccessFlags,
) {
    (
        vk::PipelineStageFlags::ALL_COMMANDS,
        vk::PipelineStageFlags::TRANSFER,
        vk::AccessFlags::MEMORY_WRITE,
        vk::AccessFlags::TRANSFER_READ | vk::AccessFlags::TRANSFER_WRITE,
    )
}

/// 解決の写しの旗。待たず（`WAIT` なし）、書かれていない添字の値は決めない。
pub(super) fn copy_query_results_flags() -> vk::QueryResultFlags {
    vk::QueryResultFlags::TYPE_64
}

/// 解決の写しの結果 1 件の間隔（バイト）。
pub(super) fn copy_query_results_stride() -> u64 {
    QUERY_SIZE
}

/// 投入の時の組の確かめ。表に有り、表の世代が記録の世代と同じで、記録の世代が今の世代と同じことを照らす。
pub(super) fn check_recorded_query_sets(
    sets: impl IntoIterator<Item = RecordedQuerySet>,
    lookup: impl Fn(u64) -> Option<u64>,
    current_generation: u64,
) -> Result<(), ContractError> {
    for set in sets {
        let alive = set.generation == current_generation
            && lookup(set.query_set_id) == Some(set.generation);
        if !alive {
            return Err(ContractError::InvalidArgument(
                "query set handle is not live".into(),
            ));
        }
    }
    Ok(())
}

/// 先頭に置く全体のメモリバリアの段と access（元の段, 先の段, 元の access, 先の access）。
pub(super) fn head_barrier_masks() -> (
    vk::PipelineStageFlags,
    vk::PipelineStageFlags,
    vk::AccessFlags,
    vk::AccessFlags,
) {
    (
        vk::PipelineStageFlags::ALL_COMMANDS,
        vk::PipelineStageFlags::ALL_COMMANDS,
        vk::AccessFlags::MEMORY_WRITE,
        vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE,
    )
}

/// 問合せの記録を含む投入の各 command buffer の先頭に、全体のバリアを置く。
///
/// 最初の command buffer では、そのバリアの後に、初めて使う組の全範囲のリセットを `first_use` の順に置く。
/// 問合せの記録が無い投入（`has_queries` が偽）は、列を変えない。
pub(super) fn prepend_query_heads<B>(
    commands: Vec<Vec<TransferCommand<B>>>,
    has_queries: bool,
    first_use: &[(vk::QueryPool, u32)],
) -> Vec<Vec<TransferCommand<B>>> {
    if !has_queries {
        return commands;
    }
    commands
        .into_iter()
        .enumerate()
        .map(|(index, group)| {
            let mut head = vec![TransferCommand::QueryBarrier];
            if index == 0 {
                head.extend(
                    first_use
                        .iter()
                        .map(|&(pool, count)| TransferCommand::ResetQueries {
                            pool,
                            first: 0,
                            count,
                        }),
                );
            }
            head.extend(group);
            head
        })
        .collect()
}

/// 投入 `submit` を呼び、番号を払い出したときだけ、使った組を初期化済みにしてその番号を覚える。
///
/// 失敗したときは表を変えない。払い出した番号の投入が積まれたと言えないときは、呼ぶ側が後で `require_reset` を呼ぶ。
pub(super) fn issue_marking(
    table: &mut QuerySetTable,
    used: &BTreeSet<u64>,
    submit: impl FnOnce() -> Result<u64, ContractError>,
) -> Result<u64, ContractError> {
    let sequence = submit()?;
    for id in used {
        if let Some(entry) = table.map.get_mut(id) {
            entry.initialized = true;
            // 終わった番号は、呼ぶ側が先に `forget_finished` で外す。
            entry.uses.add(sequence, |_| true);
        }
    }
    Ok(sequence)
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

    /// 記録先・ロスト・組のハンドル・種類と添字・使える device の順に照らし、記録先の列の末尾に書き込みを足す。
    ///
    /// 照らしの失敗は記録先も表も変えない。下位の命令は投入のときに積む。
    fn write_timestamp(
        &self,
        encoder: &mut CommandEncoder,
        query_set: &QuerySetHandle,
        query_index: u32,
    ) -> Result<(), ContractError> {
        let encoder_id = encoder.__backend_id();
        let encoder_open = self.open.is_open(encoder_id);
        let entry = self.lock().queries.facts(query_set.__backend_id());
        let operand = QuerySetOperand {
            same_device: query_set.__backend_device_id() == self.id,
            id: query_set.__backend_id(),
            generation: query_set.__backend_generation(),
            ty: query_set.ty(),
            count: query_set.count(),
            entry,
        };
        let record = check_timestamp_record(
            encoder_open,
            || self.check_not_lost(),
            operand,
            query_index,
            self.query.usable,
        )?;
        self.open
            .record(encoder_id, TransferRecord::Timestamp(record))?;
        encoder.__backend_record();
        Ok(())
    }

    /// 記録先・ロスト・組のハンドル・解決先のバッファ・解決先の用途・範囲と整列と長さ・確かめていない解決先の順に照らし、
    /// 記録先の列の末尾に解決を足す。`query_count` が 0 なら、確かめていない解決先の照らしより前に何も足さずに `Ok`。
    ///
    /// 照らしの失敗は記録先も表も台帳も変えない。書かれていない添字の値は決まらず、待たない。
    fn resolve_query_set(
        &self,
        encoder: &mut CommandEncoder,
        query_set: &QuerySetHandle,
        first_query: u32,
        query_count: u32,
        destination: &BufferHandle,
        destination_offset: u64,
    ) -> Result<(), ContractError> {
        let encoder_id = encoder.__backend_id();
        let (entry, dst, ledger_check) = {
            let buffers = self.lock();
            (
                buffers.queries.facts(query_set.__backend_id()),
                self.transfer_operand(&buffers, destination),
                buffers.resolves.check_submission(&[RecordedUse::Resolve {
                    destination: destination.__backend_id(),
                }]),
            )
        };
        let set = QuerySetOperand {
            same_device: query_set.__backend_device_id() == self.id,
            id: query_set.__backend_id(),
            generation: query_set.__backend_generation(),
            ty: query_set.ty(),
            count: query_set.count(),
            entry,
        };
        let record = check_resolve_record(
            self.open.is_open(encoder_id),
            || self.check_not_lost(),
            set,
            dst,
            ResolveRange {
                first_query,
                query_count,
                dst_offset: destination_offset,
            },
            ledger_check,
        )?;
        if let Some(record) = record {
            self.open
                .record(encoder_id, TransferRecord::Resolve(record))?;
            encoder.__backend_record();
        }
        Ok(())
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
    use fandhe_silicon_core::execution::PipelineStatisticsFlags;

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
            (
                USABLE,
                QueryType::PipelineStatistics(PipelineStatisticsFlags::VERTEX_SHADER_INVOCATIONS),
            ),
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
        table.map.get_mut(&id).unwrap().uses = InFlightUses::from(5);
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

    /// 先の投入が終わらない間は、後の投入が終わっていても組の破棄を遅らせる。終わった番号は投入の前に外れる。
    #[test]
    fn destroy_is_delayed_until_every_submission_that_used_the_set_finishes() {
        let recorder = Recorder::new();
        let mut table = QuerySetTable::default();
        let id = registered(&recorder, &mut table);
        let used: BTreeSet<u64> = [id].into_iter().collect();
        issue_marking(&mut table, &used, || Ok(1)).unwrap();
        issue_marking(&mut table, &used, || Ok(2)).unwrap();
        table.forget_finished(&used, |s| s == 2);
        issue_marking(&mut table, &used, || Ok(3)).unwrap();
        assert!(table.map[&id].uses.in_use(|s| s == 2));
        assert!(!table.map[&id].uses.in_use(|s| s == 1));
        let taken = take_for_destroy(&mut table, 9, &handle(id, 9, 7), |s| s == 2);
        assert!(taken.is_none());
        release_with(&recorder, &mut table, |s| s == 2);
        assert!(recorder.destroyed.borrow().is_empty());
        release_with(&recorder, &mut table, |_| false);
        assert_eq!(recorder.destroyed.borrow().len(), 1);
    }

    #[test]
    fn a_finished_submission_is_released_at_once() {
        let recorder = Recorder::new();
        let mut table = QuerySetTable::default();
        let id = registered(&recorder, &mut table);
        table.map.get_mut(&id).unwrap().uses = InFlightUses::from(5);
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
        table.map.get_mut(&a).unwrap().uses = InFlightUses::from(1);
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
    // CMD-50
    fn operand(entry: Option<QueryFacts>) -> QuerySetOperand {
        QuerySetOperand {
            same_device: true,
            id: 1,
            generation: 7,
            ty: QueryType::Timestamp,
            count: 4,
            entry,
        }
    }

    fn facts() -> Option<QueryFacts> {
        Some(QueryFacts {
            generation: 7,
            ty: QueryType::Timestamp,
            count: 4,
        })
    }

    fn not_lost() -> Result<(), ContractError> {
        Ok(())
    }

    fn invalid(text: &str) -> ContractError {
        ContractError::InvalidArgument(text.into())
    }

    #[test]
    fn write_checks_run_in_order_and_return_their_values() {
        let check = |open, lost: bool, op: QuerySetOperand, index, usable| {
            check_timestamp_record(
                open,
                || {
                    if lost {
                        Err(ContractError::DeviceLost { generation: 2 })
                    } else {
                        Ok(())
                    }
                },
                op,
                index,
                usable,
            )
        };
        // 記録先が閉じているのは、ロストより先。
        assert!(
            check(false, true, operand(facts()), 0, true)
                == Err(invalid("encoder is not open on this device"))
        );
        assert!(
            check(true, true, operand(facts()), 0, true)
                == Err(ContractError::DeviceLost { generation: 2 })
        );
        let foreign = QuerySetOperand {
            same_device: false,
            ..operand(facts())
        };
        assert!(check(true, false, foreign, 0, true) == Err(ContractError::DeviceMismatch));
        assert!(
            check(true, false, operand(None), 0, true)
                == Err(invalid("query set handle is not live"))
        );
        let stale = QuerySetOperand {
            generation: 8,
            ..operand(facts())
        };
        assert!(
            check(true, false, stale, 0, true)
                == Err(invalid("query set handle generation does not match"))
        );
        let wrong_count = QuerySetOperand {
            count: 5,
            ..operand(facts())
        };
        assert!(
            check(true, false, wrong_count, 0, true)
                == Err(invalid("query set handle is not live"))
        );
        assert!(
            check(true, false, operand(facts()), 4, true)
                == Err(invalid("timestamp query index is out of range"))
        );
        assert!(matches!(
            check(true, false, operand(facts()), 3, false),
            Err(ContractError::Unsupported {
                op: "write_timestamp",
                ..
            })
        ));
        let record = check(true, false, operand(facts()), 3, true).unwrap();
        assert!(
            record
                == TimestampRecord {
                    query_set: RecordedQuerySet {
                        query_set_id: 1,
                        generation: 7,
                    },
                    index: 3,
                }
        );
    }

    #[test]
    fn a_refused_write_leaves_the_open_encoder_unchanged() {
        let open = super::super::OpenEncoders::default();
        open.open(5);
        let refused = check_timestamp_record(open.is_open(5), not_lost, operand(None), 0, true);
        assert!(refused.is_err());
        assert!(open.claim(&[5]).unwrap()[0].is_empty());
    }

    #[test]
    fn commands_follow_the_recorded_order_with_a_reset_before_each_write() {
        use super::super::{TransferJob, command_plan};
        let pool = vk::QueryPool::from_raw(9);
        let jobs = [
            TransferJob::Clear {
                buffer: 1,
                offset: 0,
                size: 4,
            },
            TransferJob::Timestamp {
                query_set: 1,
                index: 2,
            },
            TransferJob::Timestamp {
                query_set: 1,
                index: 2,
            },
        ];
        let plan = command_plan(&jobs, Some, |id| (id == 1).then_some(pool)).unwrap();
        let reset = TransferCommand::ResetQueries {
            pool,
            first: 2,
            count: 1,
        };
        let write = TransferCommand::WriteTimestamp { pool, index: 2 };
        assert!(
            plan == vec![
                TransferCommand::TransferBarrier,
                TransferCommand::Fill {
                    buffer: 1,
                    offset: 0,
                    size: 4,
                },
                TransferCommand::QueryBarrier,
                reset,
                write,
                TransferCommand::QueryBarrier,
                reset,
                write,
                TransferCommand::HostBarrier,
            ]
        );
        let gone = command_plan::<u64>(&jobs[1..], Some, |_| None);
        assert!(gone == Err(invalid("query set handle is not live")));
    }

    #[test]
    fn heads_are_added_only_to_submissions_with_query_records() {
        let pool = vk::QueryPool::from_raw(3);
        let body = || {
            vec![
                vec![TransferCommand::<u64>::HostBarrier],
                vec![TransferCommand::TransferBarrier],
            ]
        };
        assert!(prepend_query_heads(body(), false, &[(pool, 4)]) == body());
        let reset = TransferCommand::ResetQueries {
            pool,
            first: 0,
            count: 4,
        };
        let out = prepend_query_heads(body(), true, &[(pool, 4)]);
        assert!(
            out == vec![
                vec![
                    TransferCommand::QueryBarrier,
                    reset,
                    TransferCommand::HostBarrier
                ],
                vec![
                    TransferCommand::QueryBarrier,
                    TransferCommand::TransferBarrier
                ],
            ]
        );
        let initialized = prepend_query_heads(body(), true, &[]);
        assert!(initialized[0][0] == TransferCommand::QueryBarrier);
        assert!(initialized[0][1] == TransferCommand::HostBarrier);
    }

    #[test]
    fn head_barrier_is_a_full_memory_barrier() {
        let (src_stage, dst_stage, src_access, dst_access) = head_barrier_masks();
        let all = vk::PipelineStageFlags::ALL_COMMANDS.as_raw();
        assert_eq!(src_stage.as_raw(), all);
        assert_eq!(dst_stage.as_raw(), all);
        assert_eq!(src_access.as_raw(), vk::AccessFlags::MEMORY_WRITE.as_raw());
        assert_eq!(
            dst_access.as_raw(),
            (vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE).as_raw()
        );
    }

    #[test]
    fn first_use_lists_only_uninitialized_sets_in_id_order() {
        let recorder = Recorder::new();
        let mut table = QuerySetTable::default();
        let a = registered(&recorder, &mut table);
        let b = registered(&recorder, &mut table);
        let used: BTreeSet<u64> = [b, a].into_iter().collect();
        assert_eq!(table.first_use_resets(&used).len(), 2);
        table.map.get_mut(&a).unwrap().initialized = true;
        let rest = table.first_use_resets(&used);
        assert!(rest == vec![(vk::QueryPool::from_raw(2), 4)]);
    }

    #[test]
    fn marks_are_set_only_after_a_successful_submission() {
        let recorder = Recorder::new();
        let mut table = QuerySetTable::default();
        let id = registered(&recorder, &mut table);
        let used: BTreeSet<u64> = [id].into_iter().collect();
        let failed = issue_marking(&mut table, &used, || {
            Err(ContractError::DeviceLost { generation: 1 })
        });
        assert!(failed.is_err());
        let entry = table.map.get(&id).unwrap();
        assert!(!entry.initialized);
        assert_eq!(entry.uses, InFlightUses::default());
        assert_eq!(issue_marking(&mut table, &used, || Ok(11)).unwrap(), 11);
        let entry = table.map.get(&id).unwrap();
        assert!(entry.initialized);
        assert_eq!(entry.uses, InFlightUses::from(11));
        // 印を入れた組の破棄は、投入が終わるまで遅らせる。
        let taken = take_for_destroy(&mut table, 9, &handle(id, 9, 7), |s| s == 11);
        assert!(taken.is_none());
        assert!(table.has_pending());
        release_with(&recorder, &mut table, |_| false);
        assert_eq!(recorder.destroyed.borrow().as_slice(), &[1][..]);
    }

    /// 積まれたと言えない投入が初めて使った組だけを、次の投入でもう 1 回リセットする。使った番号は残る。
    #[test]
    fn a_first_reset_that_may_not_have_run_is_repeated() {
        let recorder = Recorder::new();
        let mut table = QuerySetTable::default();
        let old = registered(&recorder, &mut table);
        issue_marking(&mut table, &BTreeSet::from([old]), || Ok(1)).unwrap();
        let new = registered(&recorder, &mut table);
        let used = BTreeSet::from([old, new]);
        let first_used = table.uninitialized(&used);
        assert_eq!(first_used, BTreeSet::from([new]));
        issue_marking(&mut table, &used, || Ok(2)).unwrap();
        assert!(table.first_use_resets(&used).is_empty());
        table.require_reset(&first_used);
        let resets = table.first_use_resets(&used);
        assert_eq!(resets, vec![(table.map[&new].pool, table.map[&new].count)]);
        for id in used {
            assert!(table.map[&id].uses.in_use(|s| s == 2));
        }
    }

    #[test]
    fn recorded_sets_are_checked_again_at_submit() {
        let set = |id, generation| RecordedQuerySet {
            query_set_id: id,
            generation,
        };
        let lookup = |id: u64| (id == 1).then_some(7);
        let gone = invalid("query set handle is not live");
        assert!(check_recorded_query_sets([set(1, 7)], lookup, 7).is_ok());
        assert!(check_recorded_query_sets([set(2, 7)], lookup, 7) == Err(gone.clone()));
        assert!(check_recorded_query_sets([set(1, 6)], lookup, 7) == Err(gone.clone()));
        assert!(check_recorded_query_sets([set(1, 7)], lookup, 8) == Err(gone));
    }

    // CMD-51
    use fandhe_silicon_core::error::CompletionState;
    use fandhe_silicon_core::memory::BufferUsage;

    use super::super::TransferEntry;

    fn dst_operand(usage: BufferUsage, len: u64) -> TransferOperand {
        TransferOperand {
            same_device: true,
            generation_current: true,
            entry: Some(TransferEntry {
                buffer_id: 40,
                generation: 1,
                issued_matches: true,
                size_matches: true,
                usage,
                allocation_len: len,
            }),
        }
    }

    fn range(first_query: u32, query_count: u32, dst_offset: u64) -> ResolveRange {
        ResolveRange {
            first_query,
            query_count,
            dst_offset,
        }
    }

    fn resolve_check(
        open: bool,
        lost: bool,
        set: QuerySetOperand,
        dst: TransferOperand,
        r: ResolveRange,
        ledger: Result<(), ContractError>,
    ) -> Result<Option<ResolveRecord>, ContractError> {
        check_resolve_record(
            open,
            || {
                if lost {
                    Err(ContractError::DeviceLost { generation: 2 })
                } else {
                    Ok(())
                }
            },
            set,
            dst,
            r,
            ledger,
        )
    }

    fn resolve_ok(r: ResolveRange) -> Result<Option<ResolveRecord>, ContractError> {
        resolve_check(
            true,
            false,
            operand(facts()),
            dst_operand(BufferUsage::QUERY_RESOLVE, 1024),
            r,
            Ok(()),
        )
    }

    #[test]
    fn resolve_checks_run_in_order() {
        let good_dst = dst_operand(BufferUsage::QUERY_RESOLVE, 1024);
        let one = range(0, 1, 0);
        // 記録先が閉じているのは、ロストより先。
        assert!(
            resolve_check(false, true, operand(facts()), good_dst, one, Ok(()))
                == Err(invalid("encoder is not open on this device"))
        );
        assert!(
            resolve_check(true, true, operand(facts()), good_dst, one, Ok(()))
                == Err(ContractError::DeviceLost { generation: 2 })
        );
        let foreign_set = QuerySetOperand {
            same_device: false,
            ..operand(facts())
        };
        assert!(
            resolve_check(true, false, foreign_set, good_dst, one, Ok(()))
                == Err(ContractError::DeviceMismatch)
        );
        for set in [
            operand(None),
            QuerySetOperand {
                generation: 6,
                ..operand(facts())
            },
            QuerySetOperand {
                count: 5,
                ..operand(facts())
            },
        ] {
            assert!(resolve_check(true, false, set, good_dst, one, Ok(())).is_err());
        }
        // 組の外れは、解決先の外れより先。
        let foreign_dst = TransferOperand {
            same_device: false,
            ..good_dst
        };
        assert!(
            resolve_check(true, false, operand(None), foreign_dst, one, Ok(()))
                == Err(invalid("query set handle is not live"))
        );
        assert!(
            resolve_check(true, false, operand(facts()), foreign_dst, one, Ok(()))
                == Err(ContractError::DeviceMismatch)
        );
        let stale = TransferOperand {
            generation_current: false,
            ..good_dst
        };
        let unknown = TransferOperand {
            entry: None,
            ..good_dst
        };
        let mut wrong_size = good_dst;
        if let Some(entry) = wrong_size.entry.as_mut() {
            entry.size_matches = false;
        }
        for dst in [stale, unknown, wrong_size] {
            assert!(matches!(
                resolve_check(true, false, operand(facts()), dst, one, Ok(())),
                Err(ContractError::InvalidArgument(_))
            ));
        }
        // 用途の外れは範囲・台帳の外れより先。
        let no_usage = dst_operand(BufferUsage::UPLOAD, 1024);
        let refused = resolve_check(
            true,
            false,
            operand(facts()),
            no_usage,
            range(0, 1, 1),
            Err(invalid("ledger")),
        );
        assert!(matches!(
            refused,
            Err(ContractError::InvalidArgument(ref m)) if m.starts_with("resolve_query_set:")
        ));
        // 範囲の外れは台帳の外れより先。
        let bad_range = resolve_check(
            true,
            false,
            operand(facts()),
            good_dst,
            range(0, 1, 255),
            Err(invalid("ledger")),
        );
        assert!(bad_range != Err(invalid("ledger")) && bad_range.is_err());
        assert!(
            resolve_check(
                true,
                false,
                operand(facts()),
                good_dst,
                one,
                Err(invalid("ledger"))
            ) == Err(invalid("ledger"))
        );
    }

    #[test]
    fn resolve_range_boundaries() {
        assert!(resolve_ok(range(0, 1, 255)).is_err());
        assert!(resolve_ok(range(0, 1, 0)).is_ok());
        assert!(resolve_ok(range(0, 1, 256)).is_ok());
        // 個数 4 の組。
        assert!(resolve_ok(range(0, 4, 0)).is_ok());
        assert!(resolve_ok(range(1, 4, 0)).is_err());
        // 終端が解決先の長さちょうどは通り、1 超えると拒む。
        let tight = dst_operand(BufferUsage::QUERY_RESOLVE, 256 + 24);
        let at = |count| {
            resolve_check(
                true,
                false,
                operand(facts()),
                tight,
                range(0, count, 256),
                Ok(()),
            )
        };
        assert!(at(3).is_ok());
        assert!(at(4).is_err());
    }

    #[test]
    fn resolve_of_zero_queries_records_nothing_before_the_ledger_check() {
        let record = |r, ledger| {
            resolve_check(
                true,
                false,
                operand(facts()),
                dst_operand(BufferUsage::QUERY_RESOLVE, 1024),
                r,
                ledger,
            )
        };
        assert!(record(range(0, 0, 0), Err(invalid("ledger"))) == Ok(None));
        assert!(record(range(0, 1, 0), Err(invalid("ledger"))) == Err(invalid("ledger")));
        let made = record(range(1, 2, 256), Ok(())).unwrap().unwrap();
        assert!(
            made == ResolveRecord {
                query_set: RecordedQuerySet {
                    query_set_id: 1,
                    generation: 7
                },
                first_query: 1,
                query_count: 2,
                dst: RecordedBuffer {
                    buffer_id: 40,
                    generation: 1
                },
                dst_offset: 256,
            }
        );
    }

    fn rec(id: u64) -> RecordedBuffer {
        RecordedBuffer {
            buffer_id: id,
            generation: 1,
        }
    }

    fn resolve_rec(dst: u64) -> TransferRecord {
        TransferRecord::Resolve(ResolveRecord {
            query_set: RecordedQuerySet {
                query_set_id: 1,
                generation: 7,
            },
            first_query: 0,
            query_count: 1,
            dst: rec(dst),
            dst_offset: 0,
        })
    }

    fn copy_rec(src: u64, dst: u64) -> TransferRecord {
        TransferRecord::Copy {
            src: rec(src),
            src_offset: 0,
            dst: rec(dst),
            dst_offset: 0,
            size: 4,
        }
    }

    fn clear_rec(buffer: u64) -> TransferRecord {
        TransferRecord::Clear {
            buffer: rec(buffer),
            offset: 0,
            size: 4,
        }
    }

    fn unconfirmed(dst: u64, sequence: u64) -> ResolveLedger {
        let mut ledger = ResolveLedger::new();
        ledger.register_resolve(dst, sequence);
        ledger
    }

    #[test]
    fn unconfirmed_destinations_are_refused_in_every_use() {
        let ledger = unconfirmed(40, 3);
        for record in [
            copy_rec(40, 41),
            copy_rec(41, 40),
            clear_rec(40),
            resolve_rec(40),
        ] {
            assert!(check_submission_resolves(&[vec![record]], &ledger).is_err());
        }
        assert!(check_submission_resolves(&[vec![copy_rec(41, 42)]], &ledger).is_ok());
        let before = ledger.clone();
        let _ = check_submission_resolves(&[vec![clear_rec(40)]], &ledger);
        assert!(ledger == before);
    }

    #[test]
    fn use_after_resolve_in_one_submission_is_refused_but_before_is_not() {
        let ledger = ResolveLedger::new();
        let after = [vec![resolve_rec(40), clear_rec(40)]];
        assert!(check_submission_resolves(&after, &ledger).is_err());
        let before = [vec![clear_rec(40), resolve_rec(40)]];
        assert!(check_submission_resolves(&before, &ledger) == Ok(vec![40]));
        let twice = [vec![resolve_rec(40), resolve_rec(40), resolve_rec(41)]];
        assert!(check_submission_resolves(&twice, &ledger) == Ok(vec![40, 41]));
        // 複数の記録先は 1 つの投入として照らす。
        let many = [vec![resolve_rec(40)], vec![copy_rec(41, 40)]];
        assert!(check_submission_resolves(&many, &ledger).is_err());
        let stamps = [vec![TransferRecord::Timestamp(TimestampRecord {
            query_set: RecordedQuerySet {
                query_set_id: 1,
                generation: 7,
            },
            index: 0,
        })]];
        assert!(check_submission_resolves(&stamps, &unconfirmed(40, 1)) == Ok(Vec::new()));
    }

    #[test]
    fn the_ledger_confirms_only_on_the_resolving_submission_completing() {
        use fandhe_silicon_core::error::CompletionStateEx;
        let host = |ledger: &ResolveLedger| ledger.check_host_access(40).is_ok();
        let mut ledger = unconfirmed(40, 3);
        assert!(!host(&ledger));
        ledger.observe_poll(4, CompletionState::Complete);
        ledger.observe_poll(3, CompletionState::Pending);
        ledger.observe_poll(3, CompletionState::Lost);
        ledger.observe_poll_ex(3, CompletionStateEx::RuntimeError);
        ledger.observe_poll_ex(3, CompletionStateEx::Unknown);
        ledger.observe_completion_result(3, &Err(ContractError::DeviceLost { generation: 1 }));
        assert!(!host(&ledger));
        let snapshot = ledger.clone();
        let _ = check_submission_resolves(&[vec![clear_rec(40)]], &ledger);
        assert!(ledger == snapshot);
        ledger.observe_poll(3, CompletionState::Complete);
        assert!(host(&ledger));
        assert!(check_submission_resolves(&[vec![clear_rec(40)]], &ledger).is_ok());
        let mut by_ex = unconfirmed(40, 3);
        by_ex.observe_poll_ex(3, CompletionStateEx::Complete);
        assert!(host(&by_ex));
        let mut by_wait = unconfirmed(40, 3);
        by_wait.observe_completion_result(3, &Ok(()));
        assert!(host(&by_wait));
        by_wait.release(40);
        assert!(by_wait.state(40).is_none());
    }

    #[test]
    fn resolve_commands_barrier_then_copy_with_64_bit_flags_and_no_wait() {
        use super::super::command_plan;
        let pool = vk::QueryPool::from_raw(9);
        let jobs = [
            TransferJob::Timestamp {
                query_set: 1,
                index: 0,
            },
            TransferJob::Resolve {
                query_set: 1,
                first: 0,
                count: 2,
                dst: 40,
                dst_offset: 256,
            },
        ];
        let plan = command_plan(&jobs, Some, |id| (id == 1).then_some(pool)).unwrap();
        assert!(
            plan == vec![
                TransferCommand::QueryBarrier,
                TransferCommand::ResetQueries {
                    pool,
                    first: 0,
                    count: 1
                },
                TransferCommand::WriteTimestamp { pool, index: 0 },
                TransferCommand::ResolveBarrier,
                TransferCommand::CopyQueryResults {
                    pool,
                    first: 0,
                    count: 2,
                    dst: 40,
                    dst_offset: 256
                },
                TransferCommand::HostBarrier,
            ]
        );
        assert!(
            command_plan::<u64>(&jobs[1..], Some, |_| None)
                == Err(invalid("query set handle is not live"))
        );
        let flags = copy_query_results_flags();
        assert_eq!(flags.as_raw(), vk::QueryResultFlags::TYPE_64.as_raw());
        assert_eq!(copy_query_results_stride(), QUERY_SIZE);
        let (src_stage, dst_stage, src_access, dst_access) = resolve_barrier_masks();
        assert_eq!(
            src_stage.as_raw(),
            vk::PipelineStageFlags::ALL_COMMANDS.as_raw()
        );
        assert_eq!(
            dst_stage.as_raw(),
            vk::PipelineStageFlags::TRANSFER.as_raw()
        );
        assert_eq!(src_access.as_raw(), vk::AccessFlags::MEMORY_WRITE.as_raw());
        assert_eq!(
            dst_access.as_raw(),
            (vk::AccessFlags::TRANSFER_READ | vk::AccessFlags::TRANSFER_WRITE).as_raw()
        );
    }

    #[test]
    fn plan_transfers_rechecks_resolves_and_resolve_only_submissions_get_heads() {
        use super::super::plan_transfers;
        let lookup = |len: u64| move |id: u64| (id == 40).then_some((1, len));
        let groups = [vec![resolve_rec(40)]];
        let jobs = plan_transfers(&groups, lookup(1024), 1).unwrap();
        assert!(
            jobs == vec![vec![TransferJob::Resolve {
                query_set: 1,
                first: 0,
                count: 1,
                dst: 40,
                dst_offset: 0
            }]]
        );
        // 解放した後・世代違い・長さが縮んだ後は拒む。
        assert!(plan_transfers(&groups, |_| None, 1).is_err());
        assert!(plan_transfers(&groups, lookup(1024), 2).is_err());
        assert!(plan_transfers(&groups, lookup(4), 1).is_err());
        // 解決だけの投入も組を使う。
        let used = used_query_sets(&jobs);
        assert!(used == BTreeSet::from([1]));
        let pool = vk::QueryPool::from_raw(3);
        let commands = vec![vec![TransferCommand::<u64>::HostBarrier]];
        let out = prepend_query_heads(commands, !used.is_empty(), &[(pool, 4)]);
        assert!(out[0][0] == TransferCommand::QueryBarrier);
        assert!(
            out[0][1]
                == TransferCommand::ResetQueries {
                    pool,
                    first: 0,
                    count: 4
                }
        );
    }
}
