//! CUDA の背後実装の問合せの組（`QuerySetOps`）の作成・破棄・刻みの周期と、時刻の基準の event の作成。
//!
//! 組は専用の錠の表の項目で持ち、CUDA の資源は組ごとには確保しない。作る前に、ロスト・個数・種類の順に照らす。
//! タイムスタンプの書き込みは記録先に積み、投入で時刻つきの event を stream に記録して添字の枠へ入れる。
//! 結果の解決は記録だけを足し、投入で範囲の枠の event を捕まえる。値は投入の完了を最初に観測した呼び出しの中で、ホストが解決先へ書く。
//! 基準の event は device の作成で 1 つ記録して同期する。
//!
//! spec との対応: TASK-623（ポインタ表記。説明は `docs/cuda-query-set.md`）。

use std::collections::BTreeMap;
use std::sync::Arc;

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    QUERY_SIZE, validate_query_resolve, validate_query_set_count,
};
use fandhe_silicon_core::query_set::{
    QuerySetDescriptor, QuerySetHandle, QuerySetOps, QueryType, RecordedUse, ResolveLedger,
};

use super::context::DeviceContext;
use super::library_call;
use super::status::DriverFailure;
use super::{
    BACKEND, BufferHandle, CommandEncoder, CudaDevice, DeviceEvent, RecordedBuffer,
    RecordedQuerySet, TransferJob, TransferOperand, TransferRecord, UsageRole, backend_failure,
    check_transfer_operand, check_transfer_usage, remove_issued,
};

/// 刻みの周期（ナノ秒 / 刻み）。
const TIMESTAMP_PERIOD_NS: f64 = 1.0;

/// 組の表の 1 件。`E` は時刻つきの event の型で、試験では偽の値を入れる。
struct QuerySetEntry<E> {
    /// 払い出したときの device の世代。
    generation: u64,
    ty: QueryType,
    count: u32,
    /// 添字ごとの枠。書かれていない添字は `None`。長さは `count`。
    slots: Vec<Option<Arc<E>>>,
}

/// device が持つ問合せの組の表。識別子は 1 から払い出し、再利用しない。
pub(super) struct QuerySetTable<E> {
    last_id: u64,
    map: BTreeMap<u64, QuerySetEntry<E>>,
}

impl<E> Default for QuerySetTable<E> {
    fn default() -> Self {
        Self {
            last_id: 0,
            map: BTreeMap::new(),
        }
    }
}

impl<E> QuerySetTable<E> {
    /// 次に払い出す識別子。尽きていたら `None`。表は変えない。
    fn next_id(&self) -> Option<u64> {
        self.last_id.checked_add(1)
    }
}

/// 組を表に登録して識別子を返す。純粋で、device に触らない。
///
/// 個数、種類、識別子の順に照らし、拒否のときは表も `last_id` も変えない。
/// ロストの照らしは呼び出し側が表の錠を取る前に済ませる。`generation` はその照らしの前に読んだ値を渡す。
fn create_in_table<E>(
    table: &mut QuerySetTable<E>,
    desc: &QuerySetDescriptor<'_>,
    generation: u64,
) -> Result<u64, ContractError> {
    validate_query_set_count(desc.count)?;
    if desc.ty != QueryType::Timestamp {
        return Err(ContractError::Unsupported {
            op: "create_query_set",
            backend: BACKEND,
        });
    }
    let id = table
        .next_id()
        .ok_or_else(|| ContractError::AllocationFailed {
            requested_bytes: u64::from(desc.count).saturating_mul(QUERY_SIZE),
        })?;
    table.map.insert(
        id,
        QuerySetEntry {
            generation,
            ty: desc.ty,
            count: desc.count,
            slots: vec![None; desc.count as usize],
        },
    );
    table.last_id = id;
    Ok(id)
}

/// `device_id` の device の表から、handle の組を外して返す。
///
/// 別の device の handle と、払い出しの世代と識別子の組が表に無い handle は、表を変えずに `None`。
fn take_query_set<E>(
    table: &mut QuerySetTable<E>,
    device_id: u64,
    query_set: &QuerySetHandle,
) -> Option<QuerySetEntry<E>> {
    if query_set.__backend_device_id() != device_id {
        return None;
    }
    remove_issued(
        &mut table.map,
        query_set.__backend_id(),
        query_set.__backend_generation(),
        |entry| entry.generation,
    )
}

/// ロストの照らしの後に、刻みの周期を返す。
fn timestamp_period_with(
    ensure_not_lost: impl FnOnce() -> Result<(), ContractError>,
) -> Result<f64, ContractError> {
    ensure_not_lost()?;
    Ok(TIMESTAMP_PERIOD_NS)
}

/// 時刻の基準の event を、作成・記録・同期の順に行って返す。どれかが失敗したら、後の呼び出しはしない。
///
/// 失敗は `BackendFailure`（`op` は `record_event`）。下位の呼び出しは閉包で受け、失敗の値は `Debug` で `detail` に写す。
pub(super) fn record_base_event<E, X: std::fmt::Debug>(
    create: impl FnOnce() -> Result<E, X>,
    record: impl FnOnce(&E) -> Result<(), X>,
    synchronize: impl FnOnce(&E) -> Result<(), X>,
) -> Result<E, ContractError> {
    let event = create().map_err(|e| backend_failure("record_event", e))?;
    record(&event).map_err(|e| backend_failure("record_event", e))?;
    synchronize(&event).map_err(|e| backend_failure("record_event", e))?;
    Ok(event)
}

/// 書き込みの記録の時点で、表から引いた組 1 つの事実。
#[derive(Debug, Clone, Copy)]
pub(super) struct QuerySetFacts {
    generation: u64,
    ty: QueryType,
    count: u32,
}

/// 書き込みの記録の時点で、ハンドル 1 本について引いた事実。
#[derive(Debug, Clone, Copy)]
pub(super) struct QuerySetOperand {
    /// ハンドルの払い出し元がこの device か。
    same_device: bool,
    id: u64,
    generation: u64,
    ty: QueryType,
    count: u32,
    /// 表に項目があれば、その事実。
    entry: Option<QuerySetFacts>,
}

/// ハンドルと表の項目から、照らしに渡す事実を作る。device の識別子の照合は呼び出し側が `same_device` に渡す。
fn operand_of<E>(
    table: &QuerySetTable<E>,
    same_device: bool,
    query_set: &QuerySetHandle,
) -> QuerySetOperand {
    let id = query_set.__backend_id();
    QuerySetOperand {
        same_device,
        id,
        generation: query_set.__backend_generation(),
        ty: query_set.ty(),
        count: query_set.count(),
        entry: table.map.get(&id).map(|e| QuerySetFacts {
            generation: e.generation,
            ty: e.ty,
            count: e.count,
        }),
    }
}

/// `write_timestamp` の記録の時点の照らし。device に触らない。
///
/// - 照らす順: 記録先が開いている・ロスト・device・表・世代・種類と個数・種類が `Timestamp`・添字
/// - 戻り値: 通れば記録先に足す記録
/// - エラー: 記録先 `InvalidArgument`・ロスト `DeviceLost`・別の device `DeviceMismatch`・ほかの外れ `InvalidArgument`
pub(super) fn check_timestamp_record(
    encoder_open: bool,
    ensure_not_lost: impl FnOnce() -> Result<(), ContractError>,
    operand: QuerySetOperand,
    index: u32,
) -> Result<TransferRecord, ContractError> {
    if !encoder_open {
        return Err(ContractError::InvalidArgument(
            "encoder is not open on this device".into(),
        ));
    }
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
    if entry.ty != QueryType::Timestamp || index >= entry.count {
        return Err(ContractError::InvalidArgument(
            "timestamp query index is out of range".into(),
        ));
    }
    Ok(TransferRecord::Timestamp {
        query_set: RecordedQuerySet {
            query_set_id: operand.id,
            generation: operand.generation,
        },
        index,
    })
}

/// 解決の記録の範囲の引数。組の中の最初の添字・個数・解決先の offset。
#[derive(Debug, Clone, Copy)]
pub(super) struct ResolveRange {
    pub(super) first_query: u32,
    pub(super) query_count: u32,
    pub(super) dst_offset: u64,
}

/// 記録先・ロスト・組のハンドル（device・表・世代・種類と個数）を、この順に照らして表の事実を返す。device に触らない。
fn check_query_set_handle(
    encoder_open: bool,
    ensure_not_lost: impl FnOnce() -> Result<(), ContractError>,
    operand: QuerySetOperand,
) -> Result<QuerySetFacts, ContractError> {
    if !encoder_open {
        return Err(ContractError::InvalidArgument(
            "encoder is not open on this device".into(),
        ));
    }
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

/// `resolve_query_set` の記録の時点の照らし。device に触らない。
///
/// - 照らす順: 記録先が開いている・ロスト・組のハンドル・解決先のバッファ（device・世代・表・大きさ）・解決先の用途
///   （`QUERY_RESOLVE`）・範囲と整列と長さ・確かめていない解決先
/// - `ledger_check`: 解決先を解決として台帳に当てた結果。呼び出し側が表の錠の中で求める
/// - 戻り値: 通って `query_count` が 0 なら `Ok(None)`（何も記録しない）。それ以外は記録先に足す記録
pub(super) fn check_resolve_record(
    encoder_open: bool,
    ensure_not_lost: impl FnOnce() -> Result<(), ContractError>,
    set: QuerySetOperand,
    dst: TransferOperand,
    range: ResolveRange,
    ledger_check: Result<(), ContractError>,
) -> Result<Option<TransferRecord>, ContractError> {
    let facts = check_query_set_handle(encoder_open, ensure_not_lost, set)?;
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
    Ok(Some(TransferRecord::Resolve {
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

/// 投入の時の、確かめていない解決先の照らし。`jobs` は渡した記録先の順につないだ 1 列で、1 つの投入として台帳に当てる。
/// 外れれば `InvalidArgument`。台帳は変えない。
pub(super) fn check_submission_resolves(
    jobs: &[TransferJob],
    ledger: &ResolveLedger,
) -> Result<(), ContractError> {
    let ids: Vec<Vec<u64>> = jobs.iter().map(TransferJob::buffer_ids).collect();
    let uses: Vec<RecordedUse<'_>> = jobs
        .iter()
        .zip(&ids)
        .map(|(job, ids)| match job {
            TransferJob::Resolve { dst, .. } => RecordedUse::Resolve { destination: *dst },
            _ => RecordedUse::Buffers(ids),
        })
        .collect();
    ledger.check_submission(&uses)
}

/// 投入が捕まえた、解決 1 件の値の元。添字ごとの event（書かれていない添字は `None`）と、書き込み先。
pub(super) struct ResolveWrite<E> {
    pub(super) dst: u64,
    pub(super) dst_generation: u64,
    pub(super) dst_offset: u64,
    pub(super) events: Vec<Option<Arc<E>>>,
}

/// 解決の範囲の枠の event を捕まえる。同じ投入の中で先に積んだ書き込み（`staged`。後のものが優先）、無ければ組の表の枠。
///
/// 表に無い組・世代の違う組・枠が空の添字は `None`。
pub(super) fn capture_events<E>(
    table: &QuerySetTable<E>,
    staged: &[StagedTimestamp<E>],
    query_set_id: u64,
    generation: u64,
    first_query: u32,
    query_count: u32,
) -> Vec<Option<Arc<E>>> {
    let entry = table
        .map
        .get(&query_set_id)
        .filter(|entry| entry.generation == generation);
    (first_query..first_query.saturating_add(query_count))
        .map(|index| {
            staged
                .iter()
                .rev()
                .find(|item| {
                    item.query_set_id == query_set_id
                        && item.generation == generation
                        && item.index == index
                })
                .map(|item| Arc::clone(&item.event))
                .or_else(|| {
                    entry
                        .and_then(|entry| entry.slots.get(index as usize))
                        .and_then(Option::clone)
                })
        })
        .collect()
}

/// 経過のミリ秒を、ナノ秒の `u64` に直す（`ms × 1.0e6` を丸める）。負・非有限・`u64` に入らない値は `None`。
fn nanos_from_millis(ms: f32) -> Option<u64> {
    let nanos = (f64::from(ms) * 1.0e6).round();
    // `u64::MAX as f64` は 2^64 に丸まるので、2^64 未満で比べる。
    (0.0..18_446_744_073_709_551_616.0)
        .contains(&nanos)
        .then_some(nanos as u64)
}

/// 添字の順に、各 event の基準からの経過をナノ秒で返す。`None` の枠は `None`。`elapsed` の失敗はそのまま返す。
///
/// 経過が負・非有限の添字も `None`（書かない）。
pub(super) fn resolve_values<E, X>(
    events: &[Option<Arc<E>>],
    mut elapsed: impl FnMut(&E) -> Result<f32, X>,
) -> Result<Vec<Option<u64>>, X> {
    events
        .iter()
        .map(|event| match event {
            Some(event) => Ok(nanos_from_millis(elapsed(event)?)),
            None => Ok(None),
        })
        .collect()
}

/// 値のある添字の連続を 1 区間にまとめ、（解決先の先頭からの位置, リトルエンディアンのバイト列）の列にする。
///
/// 位置は `dst_offset + 添字 × QUERY_SIZE`。値の無い添字は区間を切り、書かない。
pub(super) fn value_runs(dst_offset: u64, values: &[Option<u64>]) -> Vec<(u64, Vec<u8>)> {
    let mut runs: Vec<(u64, Vec<u8>)> = Vec::new();
    let mut open = false;
    for (index, value) in values.iter().enumerate() {
        match value {
            Some(value) => {
                if !open {
                    runs.push((dst_offset + index as u64 * QUERY_SIZE, Vec::new()));
                    open = true;
                }
                if let Some((_, bytes)) = runs.last_mut() {
                    bytes.extend_from_slice(&value.to_le_bytes());
                }
            }
            None => open = false,
        }
    }
    runs
}

/// 基準の event から `end` の event までの経過（ミリ秒）。完了を確かめた後に呼ぶ。同期しない。
pub(super) fn event_elapsed(
    context: &DeviceContext,
    start: &DeviceEvent,
    end: &DeviceEvent,
) -> Result<f32, DriverFailure> {
    context.bind_current_thread()?;
    let mut milliseconds = 0.0_f32;
    // SAFETY: `start`・`end` は呼ぶ側が `Arc` で持つ生きた event で、どちらもこの device の同じ context で作り、
    // 同じ stream に時刻つきで記録している。context は直前でこのスレッドに結んだ。呼ぶのは投入の完了を確かめた後で、
    // どちらの event も stream の順で完了している。出力のポインタはこの関数の局所の値で、driver は保持しない。
    let status = unsafe {
        library_call::cuEventElapsedTime(&mut milliseconds, start.handle(), end.handle())
    };
    DriverFailure::check("cuEventElapsedTime", status).map(|()| milliseconds)
}

/// 投入の時の組の確かめ。記録した組が表に有り、表の世代が記録の世代と同じで、記録の世代が今の世代と同じことを照らす。
/// 外れれば `InvalidArgument`。副作用は持たない。
pub(super) fn check_recorded_query_sets(
    records: &[TransferRecord],
    lookup: impl Fn(u64) -> Option<u64>,
    current_generation: u64,
) -> Result<(), ContractError> {
    for record in records {
        if let TransferRecord::Timestamp { query_set, .. }
        | TransferRecord::Resolve { query_set, .. } = record
        {
            let alive = query_set.generation == current_generation
                && lookup(query_set.query_set_id) == Some(query_set.generation);
            if !alive {
                return Err(ContractError::InvalidArgument(
                    "query set handle is not live".into(),
                ));
            }
        }
    }
    Ok(())
}

/// 投入で stream に記録した時刻つきの event 1 つと、入れる先の枠。
pub(super) struct StagedTimestamp<E> {
    pub(super) query_set_id: u64,
    pub(super) generation: u64,
    pub(super) index: u32,
    pub(super) event: Arc<E>,
}

/// 積んだ event を、記録の順に枠へ入れる。同じ添字の後の記録が枠を置き換える。
///
/// 表に無い組と世代の違う組には入れない（積んだ後に破棄された組）。入れなかった event と、置き換えられた枠の event は
/// 返す。呼び出し側は組の表の錠を放してから落とす（event の破棄が下位の呼び出しを行いうるため）。
#[must_use]
pub(super) fn commit_timestamps<E>(
    table: &mut QuerySetTable<E>,
    staged: Vec<StagedTimestamp<E>>,
) -> Vec<Arc<E>> {
    let mut released = Vec::new();
    for item in staged {
        let slot = table
            .map
            .get_mut(&item.query_set_id)
            .filter(|entry| entry.generation == item.generation)
            .and_then(|entry| entry.slots.get_mut(item.index as usize));
        match slot {
            Some(slot) => released.extend(slot.replace(item.event)),
            None => released.push(item.event),
        }
    }
    released
}

impl CudaDevice {
    /// 組の表の錠を取る。poison されていても中身を使う。
    fn lock_query_sets(&self) -> std::sync::MutexGuard<'_, QuerySetTable<DeviceEvent>> {
        self.query_sets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// 投入の時に、記録した組が生きているかを照らす。組の表の錠は葉なので、バッファの表と投入済みの表の錠を持ったまま呼べる。
    pub(super) fn check_recorded_query_sets(
        &self,
        records: &[TransferRecord],
    ) -> Result<(), ContractError> {
        if !records.iter().any(|r| {
            matches!(
                r,
                TransferRecord::Timestamp { .. } | TransferRecord::Resolve { .. }
            )
        }) {
            return Ok(());
        }
        let table = self.lock_query_sets();
        check_recorded_query_sets(
            records,
            |id| table.map.get(&id).map(|e| e.generation),
            self.current_generation(),
        )
    }

    /// 解決の範囲の枠の event を捕まえる。組の表の錠は葉なので、バッファの表と投入済みの表の錠を持ったまま呼べる。
    pub(super) fn capture_resolve_events(
        &self,
        staged: &[StagedTimestamp<DeviceEvent>],
        query_set_id: u64,
        generation: u64,
        first_query: u32,
        query_count: u32,
    ) -> Vec<Option<Arc<DeviceEvent>>> {
        capture_events(
            &self.lock_query_sets(),
            staged,
            query_set_id,
            generation,
            first_query,
            query_count,
        )
    }

    /// 投入で積んだ event を枠へ入れる。バッファの表と投入済みの表の錠を持ったまま呼べる。
    pub(super) fn commit_timestamps(&self, staged: Vec<StagedTimestamp<DeviceEvent>>) {
        if !staged.is_empty() {
            let released = commit_timestamps(&mut self.lock_query_sets(), staged);
            // 錠は上の文の終わりで放している。event の破棄はその後に行う。
            drop(released);
        }
    }
}

/// 問合せの組の作成と破棄と周期と、書き込み・解決の記録。
impl QuerySetOps for CudaDevice {
    /// ロスト、個数、種類の順に照らしてから、`Timestamp` の組を表へ登録する。
    ///
    /// ロストの後は `DeviceLost`、個数が範囲の外なら `InvalidArgument`、`Timestamp` 以外は `Unsupported`、
    /// 識別子が尽きたときは `AllocationFailed`。拒否の後は、表も識別子も変えない。
    fn create_query_set(
        &self,
        desc: &QuerySetDescriptor<'_>,
    ) -> Result<QuerySetHandle, ContractError> {
        let _deliver = self.lost_delivery();
        // 世代はロストの照らしの前に読む（照らしの後に読むと、並行のロストの後の世代の handle を払い出しうる）。
        let generation = self.current_generation();
        self.check_not_lost()?;
        let id = create_in_table(&mut self.lock_query_sets(), desc, generation)?;
        Ok(QuerySetHandle::__backend_new(
            generation, id, self.id, desc.ty, desc.count,
        ))
    }

    /// 記録の時点に照らしてから、書き込みの記録を記録先の列の末尾に足す。stream へ積むのは投入の時。
    ///
    /// 照らす順は記録先・ロスト・device・表・世代・種類と個数・種類と添字。拒否の後は記録先も表も変えない。
    fn write_timestamp(
        &self,
        encoder: &mut CommandEncoder,
        query_set: &QuerySetHandle,
        query_index: u32,
    ) -> Result<(), ContractError> {
        let _deliver = self.lost_delivery();
        let operand = operand_of(
            &self.lock_query_sets(),
            query_set.__backend_device_id() == self.id,
            query_set,
        );
        let record = check_timestamp_record(
            self.open.is_open(encoder.__backend_id()),
            || self.check_not_lost(),
            operand,
            query_index,
        )?;
        self.open.record(encoder.__backend_id(), record)?;
        encoder.__backend_record();
        Ok(())
    }

    /// 記録の時点に照らしてから、解決の記録を記録先の列の末尾に足す。値は投入の完了を最初に観測した呼び出しの中で書く。
    ///
    /// 照らす順は記録先・ロスト・組・解決先・用途・範囲・確かめていない解決先。`query_count` が 0 なら何も記録しない。
    /// 拒否の後は記録先も台帳も変えない。
    fn resolve_query_set(
        &self,
        encoder: &mut CommandEncoder,
        query_set: &QuerySetHandle,
        first_query: u32,
        query_count: u32,
        destination: &BufferHandle,
        destination_offset: u64,
    ) -> Result<(), ContractError> {
        let _deliver = self.lost_delivery();
        let set = operand_of(
            &self.lock_query_sets(),
            query_set.__backend_device_id() == self.id,
            query_set,
        );
        let (dst, ledger_check) = {
            let buffers = self.lock();
            (
                self.transfer_operand(&buffers, destination),
                buffers.resolves.check_submission(&[RecordedUse::Resolve {
                    destination: destination.__backend_id(),
                }]),
            )
        };
        let record = check_resolve_record(
            self.open.is_open(encoder.__backend_id()),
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
            self.check_all_unmapped([destination.__backend_id()])?;
            self.open.record(encoder.__backend_id(), record)?;
            encoder.__backend_record();
        }
        Ok(())
    }
    /// この device の表の組を外す。別の device の handle と表に無い handle は何もしない。ロストの後も外す。
    fn destroy(&self, query_set: QuerySetHandle) {
        let _deliver = self.lost_delivery();
        let taken = take_query_set(&mut self.lock_query_sets(), self.id, &query_set);
        // 錠は上の文の終わりで放している。枠が持つ event の破棄はその後に行う。
        drop(taken);
    }

    /// ロストの後は `DeviceLost`、そうでなければ 1.0。
    fn timestamp_period(&self) -> Result<f64, ContractError> {
        let _deliver = self.lost_delivery();
        timestamp_period_with(|| self.check_not_lost())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use fandhe_silicon_core::execution::{PipelineStatisticsFlags, QUERY_SET_MAX_QUERIES};

    use super::*;

    fn lost() -> Result<(), ContractError> {
        Err(ContractError::DeviceLost { generation: 1 })
    }

    /// 偽の下位の失敗。本物の `DriverError` の `Debug` は driver を読むので使わない。
    fn driver_error() -> &'static str {
        "fake failure"
    }

    fn create(
        table: &mut QuerySetTable<u32>,
        ty: QueryType,
        count: u32,
    ) -> Result<u64, ContractError> {
        create_in_table(table, &QuerySetDescriptor::new(ty, count), 5)
    }

    /// `Timestamp` 以外は `Unsupported` で、表も識別子も変わらない。
    #[test]
    fn non_timestamp_kinds_are_unsupported() {
        for ty in [
            QueryType::Occlusion,
            QueryType::PipelineStatistics(PipelineStatisticsFlags::VERTEX_SHADER_INVOCATIONS),
        ] {
            let mut table = QuerySetTable::<u32>::default();
            assert!(matches!(
                create(&mut table, ty, 4),
                Err(ContractError::Unsupported {
                    op: "create_query_set",
                    backend: BACKEND
                })
            ));
            assert!(table.map.is_empty());
            assert_eq!(table.last_id, 0);
        }
    }

    /// 個数は 1 から 4096 まで通り、0 と 4097 は `InvalidArgument` で表を変えない。
    #[test]
    fn count_bounds() {
        let mut table = QuerySetTable::<u32>::default();
        for count in [0, QUERY_SET_MAX_QUERIES + 1] {
            assert!(matches!(
                create(&mut table, QueryType::Timestamp, count),
                Err(ContractError::InvalidArgument(_))
            ));
            assert!(table.map.is_empty());
            assert_eq!(table.last_id, 0);
        }
        for count in [1, QUERY_SET_MAX_QUERIES] {
            assert!(create(&mut table, QueryType::Timestamp, count).is_ok());
        }
    }

    /// 個数の拒否は種類より先。
    #[test]
    fn check_order() {
        let mut table = QuerySetTable::<u32>::default();
        let desc = QuerySetDescriptor::new(QueryType::Occlusion, 0);
        assert!(matches!(
            create_in_table(&mut table, &desc, 5),
            Err(ContractError::InvalidArgument(_))
        ));
        assert!(table.map.is_empty());
    }

    /// 識別子は 1 から進み、外しても再利用しない。尽きたら `AllocationFailed` で表を変えない。
    #[test]
    fn ids_are_not_reused_and_exhaustion_is_reported() {
        let mut table = QuerySetTable::<u32>::default();
        assert_eq!(create(&mut table, QueryType::Timestamp, 1).unwrap(), 1);
        assert_eq!(create(&mut table, QueryType::Timestamp, 1).unwrap(), 2);
        let handle = QuerySetHandle::__backend_new(5, 2, 10, QueryType::Timestamp, 1);
        assert!(take_query_set(&mut table, 10, &handle).is_some());
        assert_eq!(create(&mut table, QueryType::Timestamp, 1).unwrap(), 3);

        table.last_id = u64::MAX;
        let before = table.map.len();
        assert!(matches!(
            create(&mut table, QueryType::Timestamp, 3),
            Err(ContractError::AllocationFailed { requested_bytes }) if requested_bytes == 3 * QUERY_SIZE
        ));
        assert_eq!(table.map.len(), before);
        assert_eq!(table.last_id, u64::MAX);
    }

    /// `take_query_set` は別の device・表に無い・世代の違う handle を無視し、自分の handle だけを外す。
    #[test]
    fn take_ignores_foreign_handles() {
        let mut table = QuerySetTable::<u32>::default();
        let id = create(&mut table, QueryType::Timestamp, 2).unwrap();
        let foreign = QuerySetHandle::__backend_new(5, id, 99, QueryType::Timestamp, 2);
        let missing = QuerySetHandle::__backend_new(5, id + 1, 10, QueryType::Timestamp, 2);
        let stale = QuerySetHandle::__backend_new(4, id, 10, QueryType::Timestamp, 2);
        for handle in [&foreign, &missing, &stale] {
            assert!(take_query_set(&mut table, 10, handle).is_none());
            assert_eq!(table.map.len(), 1);
        }
        let own = QuerySetHandle::__backend_new(5, id, 10, QueryType::Timestamp, 2);
        assert!(take_query_set(&mut table, 10, &own).is_some());
        assert!(take_query_set(&mut table, 10, &own).is_none());
    }

    /// 周期は 1.0 で、ロストの後は `DeviceLost`。
    #[test]
    fn period() {
        assert_eq!(timestamp_period_with(|| Ok(())).unwrap(), 1.0);
        assert!(matches!(
            timestamp_period_with(lost),
            Err(ContractError::DeviceLost { .. })
        ));
    }

    fn failure_is_record_event(r: Result<u8, ContractError>) {
        assert!(matches!(
            r,
            Err(ContractError::BackendFailure {
                op: "record_event",
                backend: BACKEND,
                ..
            })
        ));
    }

    /// 基準の event は作成、記録、同期の順に呼び、失敗した時点で後を呼ばない。
    #[test]
    fn base_event_steps() {
        let calls = RefCell::new(Vec::new());
        let ok = record_base_event(
            || {
                calls.borrow_mut().push("create");
                Ok::<u8, &str>(7u8)
            },
            |_| {
                calls.borrow_mut().push("record");
                Ok(())
            },
            |_| {
                calls.borrow_mut().push("sync");
                Ok(())
            },
        );
        assert_eq!(ok.unwrap(), 7);
        assert_eq!(*calls.borrow(), ["create", "record", "sync"]);

        let calls = RefCell::new(Vec::new());
        failure_is_record_event(record_base_event(
            || Err(driver_error()),
            |_| {
                calls.borrow_mut().push("record");
                Ok(())
            },
            |_| {
                calls.borrow_mut().push("sync");
                Ok(())
            },
        ));
        assert!(calls.borrow().is_empty());

        failure_is_record_event(record_base_event(
            || Ok(1u8),
            |_| Err(driver_error()),
            |_| {
                calls.borrow_mut().push("sync");
                Ok(())
            },
        ));
        assert!(calls.borrow().is_empty());

        failure_is_record_event(record_base_event(
            || Ok(1u8),
            |_| Ok(()),
            |_| Err(driver_error()),
        ));
    }

    fn operand(
        table: &QuerySetTable<u32>,
        same_device: bool,
        handle: &QuerySetHandle,
    ) -> QuerySetOperand {
        operand_of(table, same_device, handle)
    }

    /// 表に `Timestamp` の組を 1 つ作り、世代 5・device 10 の handle を返す。
    fn table_with_set(count: u32) -> (QuerySetTable<u32>, QuerySetHandle) {
        let mut table = QuerySetTable::<u32>::default();
        let id = create(&mut table, QueryType::Timestamp, count).unwrap();
        (
            table,
            QuerySetHandle::__backend_new(5, id, 10, QueryType::Timestamp, count),
        )
    }

    fn check(
        open: bool,
        not_lost: bool,
        table: &QuerySetTable<u32>,
        same_device: bool,
        handle: &QuerySetHandle,
        index: u32,
    ) -> Result<TransferRecord, ContractError> {
        check_timestamp_record(
            open,
            || if not_lost { Ok(()) } else { lost() },
            operand(table, same_device, handle),
            index,
        )
    }

    fn invalid(r: Result<TransferRecord, ContractError>, text: &str) {
        match r {
            Err(ContractError::InvalidArgument(m)) => assert_eq!(m, text),
            other => panic!("expected InvalidArgument({text}), got {other:?}"),
        }
    }

    /// 記録の照らしは、記録先・ロスト・device・表・世代・種類と個数・添字の順に拒む。
    #[test]
    fn timestamp_record_check_order() {
        let (table, handle) = table_with_set(4);
        let ok = check(true, true, &table, true, &handle, 0).unwrap();
        assert!(matches!(
            ok,
            TransferRecord::Timestamp { index: 0, query_set } if query_set.generation == 5
        ));

        // 記録先が開いていないことが、ロストと別の device より先。
        invalid(
            check(false, false, &table, false, &handle, 9),
            "encoder is not open on this device",
        );
        assert!(matches!(
            check(true, false, &table, false, &handle, 9),
            Err(ContractError::DeviceLost { .. })
        ));
        assert!(matches!(
            check(true, true, &table, false, &handle, 9),
            Err(ContractError::DeviceMismatch)
        ));

        let missing = QuerySetHandle::__backend_new(5, 99, 10, QueryType::Timestamp, 4);
        invalid(
            check(true, true, &table, true, &missing, 9),
            "query set handle is not live",
        );
        let stale =
            QuerySetHandle::__backend_new(4, handle.__backend_id(), 10, QueryType::Timestamp, 4);
        invalid(
            check(true, true, &table, true, &stale, 9),
            "query set handle generation does not match",
        );
        let wrong_count =
            QuerySetHandle::__backend_new(5, handle.__backend_id(), 10, QueryType::Timestamp, 3);
        invalid(
            check(true, true, &table, true, &wrong_count, 9),
            "query set handle is not live",
        );
        let wrong_type =
            QuerySetHandle::__backend_new(5, handle.__backend_id(), 10, QueryType::Occlusion, 4);
        invalid(
            check(true, true, &table, true, &wrong_type, 0),
            "query set handle is not live",
        );
    }

    /// 添字は `count - 1` まで通り、`count` は拒む。
    #[test]
    fn timestamp_index_bounds() {
        let (table, handle) = table_with_set(4);
        assert!(check(true, true, &table, true, &handle, 3).is_ok());
        invalid(
            check(true, true, &table, true, &handle, 4),
            "timestamp query index is out of range",
        );
    }

    /// 開いた記録先に足した記録は並びの順で残り、拒否は列を変えない。
    #[test]
    fn rejected_record_leaves_the_open_encoder_unchanged() {
        let (table, handle) = table_with_set(2);
        let open = super::super::OpenEncoders::default();
        open.open(7);
        for index in [0, 1, 2] {
            if let Ok(record) = check(true, true, &table, true, &handle, index) {
                open.record(7, record).unwrap();
            }
        }
        let records = open.claim(&[7]).unwrap();
        assert_eq!(records.len(), 2);
        assert!(matches!(
            records[1],
            TransferRecord::Timestamp { index: 1, .. }
        ));
    }

    fn recorded(id: u64, generation: u64, index: u32) -> TransferRecord {
        TransferRecord::Timestamp {
            query_set: RecordedQuerySet {
                query_set_id: id,
                generation,
            },
            index,
        }
    }

    /// 記録の列を件の列へ、記録の順のまま写す。バッファは指さない。
    #[test]
    fn plan_keeps_the_recorded_order() {
        let records = [
            recorded(1, 5, 0),
            TransferRecord::Clear {
                buffer: super::super::RecordedBuffer {
                    buffer_id: 3,
                    generation: 5,
                },
                offset: 0,
                size: 4,
            },
            recorded(1, 5, 1),
        ];
        let jobs = super::super::plan_transfers(&records, |_| Some((5, 16)), 5).unwrap();
        assert_eq!(jobs.len(), 3);
        assert!(matches!(
            jobs[0],
            super::super::TransferJob::Timestamp { index: 0, .. }
        ));
        assert!(matches!(
            jobs[1],
            super::super::TransferJob::Clear { buffer: 3, .. }
        ));
        assert!(matches!(
            jobs[2],
            super::super::TransferJob::Timestamp { index: 1, .. }
        ));
        assert!(jobs[0].buffer_ids().is_empty());
        assert!(records[0].buffers().is_empty());
    }

    /// 投入の時の照らしは、表に無い組・世代の違う組・今の世代と違う組を拒む。
    #[test]
    fn recorded_query_sets_must_be_live_at_submit() {
        let lookup = |id: u64| (id == 1).then_some(5);
        assert!(check_recorded_query_sets(&[recorded(1, 5, 0)], lookup, 5).is_ok());
        assert!(check_recorded_query_sets(&[], lookup, 5).is_ok());
        for record in [recorded(2, 5, 0), recorded(1, 4, 0)] {
            invalid_submit(check_recorded_query_sets(&[record], lookup, 5));
        }
        invalid_submit(check_recorded_query_sets(&[recorded(1, 5, 0)], lookup, 6));
    }

    fn invalid_submit(r: Result<(), ContractError>) {
        assert!(matches!(
            r,
            Err(ContractError::InvalidArgument(m)) if m == "query set handle is not live"
        ));
    }

    fn staged(id: u64, generation: u64, index: u32, event: u32) -> StagedTimestamp<u32> {
        StagedTimestamp {
            query_set_id: id,
            generation,
            index,
            event: Arc::new(event),
        }
    }

    fn slot(table: &QuerySetTable<u32>, id: u64, index: usize) -> Option<u32> {
        table.map[&id].slots[index].as_deref().copied()
    }

    /// 同じ添字への 2 回目が枠を新しい event に置き換え、ほかの枠は変わらない。
    #[test]
    fn commit_replaces_the_slot_in_record_order() {
        let (mut table, handle) = table_with_set(3);
        let id = handle.__backend_id();
        let first = Arc::new(10u32);
        let _ = commit_timestamps(
            &mut table,
            vec![
                StagedTimestamp {
                    query_set_id: id,
                    generation: 5,
                    index: 0,
                    event: Arc::clone(&first),
                },
                staged(id, 5, 2, 30),
            ],
        );
        assert_eq!(slot(&table, id, 0), Some(10));
        assert_eq!(slot(&table, id, 1), None);
        assert_eq!(slot(&table, id, 2), Some(30));
        let _ = commit_timestamps(&mut table, vec![staged(id, 5, 0, 11), staged(id, 5, 0, 12)]);
        assert_eq!(slot(&table, id, 0), Some(12));
        // 置き換えた前の event は、持っている側の参照が生きている間は値が変わらない。
        assert_eq!(*first, 10);
        assert_eq!(Arc::strong_count(&first), 1);
    }

    /// 表に無い組・世代の違う組・範囲の外の添字には入れず、ほかの枠を変えない。
    #[test]
    fn commit_ignores_dead_targets() {
        let (mut table, handle) = table_with_set(1);
        let id = handle.__backend_id();
        let _ = commit_timestamps(
            &mut table,
            vec![
                staged(id + 1, 5, 0, 1),
                staged(id, 4, 0, 2),
                staged(id, 5, 1, 3),
            ],
        );
        assert_eq!(slot(&table, id, 0), None);
    }

    /// 積む途中の失敗は番号を使わず、枠を変えない。
    #[test]
    fn failed_issue_uses_no_sequence_and_keeps_the_slots() {
        let (mut table, handle) = table_with_set(1);
        let id = handle.__backend_id();
        let mut subs = super::super::Submissions::<u8>::new();
        let mut pending = Vec::new();
        let r = subs.issue(|| {
            pending.push(staged(id, 5, 0, 1));
            Err(backend_failure("record_event", driver_error()))
        });
        failure_is_record_event(r.map(|_| 0));
        assert_eq!(subs.next_sequence, 1);
        assert!(subs.pending.is_empty());
        // 失敗では積んだ列を渡さずに捨てるので、枠は空のまま。
        drop(pending);
        assert_eq!(slot(&table, id, 0), None);
        let ok = subs.issue(|| Ok(0)).unwrap();
        assert_eq!(ok, 1);
        let _ = commit_timestamps(&mut table, vec![staged(id, 5, 0, 7)]);
        assert_eq!(slot(&table, id, 0), Some(7));
    }

    /// 組を破棄しても、複製を持つ側の event は生き続ける。
    #[test]
    fn destroy_keeps_shared_events_alive() {
        let (mut table, handle) = table_with_set(1);
        let id = handle.__backend_id();
        let event = Arc::new(9u32);
        let _ = commit_timestamps(
            &mut table,
            vec![StagedTimestamp {
                query_set_id: id,
                generation: 5,
                index: 0,
                event: Arc::clone(&event),
            }],
        );
        assert_eq!(Arc::strong_count(&event), 2);
        let taken = take_query_set(&mut table, 10, &handle).unwrap();
        drop(taken);
        assert_eq!(Arc::strong_count(&event), 1);
        assert_eq!(*event, 9);
    }

    use fandhe_silicon_core::error::CompletionState;
    use fandhe_silicon_core::memory::BufferUsage;

    use super::super::TransferEntry;

    const DST: u64 = 40;

    fn dst_operand(usage: BufferUsage, len: u64) -> TransferOperand {
        TransferOperand {
            same_device: true,
            generation_current: true,
            entry: Some(TransferEntry {
                buffer_id: DST,
                generation: 5,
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

    fn resolve(
        table: &QuerySetTable<u32>,
        handle: &QuerySetHandle,
        dst: TransferOperand,
        r: ResolveRange,
        ledger_check: Result<(), ContractError>,
    ) -> Result<Option<TransferRecord>, ContractError> {
        check_resolve_record(
            true,
            || Ok(()),
            operand(table, true, handle),
            dst,
            r,
            ledger_check,
        )
    }

    fn invalid_text(r: Result<Option<TransferRecord>, ContractError>, text: &str) {
        match r {
            Err(ContractError::InvalidArgument(m)) => assert_eq!(m, text),
            other => panic!("expected InvalidArgument({text}), got {other:?}"),
        }
    }

    /// 解決の記録の照らしは、記録先・ロスト・device・表・世代・解決先・用途・範囲・台帳の順に拒む。
    // CMD-51
    #[test]
    fn resolve_record_check_order() {
        let (table, handle) = table_with_set(4);
        let usage = BufferUsage::QUERY_RESOLVE;
        let ok = resolve(
            &table,
            &handle,
            dst_operand(usage, 64),
            range(1, 2, 0),
            Ok(()),
        );
        assert!(matches!(
            ok,
            Ok(Some(TransferRecord::Resolve {
                first_query: 1,
                query_count: 2,
                dst_offset: 0,
                ..
            }))
        ));
        let not_open = check_resolve_record(
            false,
            lost,
            operand(&table, false, &handle),
            dst_operand(usage, 64),
            range(0, 1, 0),
            Ok(()),
        );
        invalid_text(not_open, "encoder is not open on this device");
        let gone = check_resolve_record(
            true,
            lost,
            operand(&table, false, &handle),
            dst_operand(usage, 64),
            range(0, 1, 0),
            Ok(()),
        );
        assert!(matches!(gone, Err(ContractError::DeviceLost { .. })));
        let foreign = check_resolve_record(
            true,
            || Ok(()),
            operand(&table, false, &handle),
            dst_operand(usage, 64),
            range(0, 1, 0),
            Ok(()),
        );
        assert!(matches!(foreign, Err(ContractError::DeviceMismatch)));
        let stale =
            QuerySetHandle::__backend_new(4, handle.__backend_id(), 10, QueryType::Timestamp, 4);
        invalid_text(
            resolve(
                &table,
                &stale,
                dst_operand(usage, 64),
                range(0, 1, 0),
                Ok(()),
            ),
            "query set handle generation does not match",
        );
        // 解決先の device は組の照らしの後。
        let mut foreign_dst = dst_operand(usage, 64);
        foreign_dst.same_device = false;
        assert!(matches!(
            resolve(&table, &handle, foreign_dst, range(0, 1, 0), Ok(())),
            Err(ContractError::DeviceMismatch)
        ));
        let mut missing_dst = dst_operand(usage, 64);
        missing_dst.entry = None;
        assert!(matches!(
            resolve(&table, &handle, missing_dst, range(0, 1, 0), Ok(())),
            Err(ContractError::InvalidArgument(_))
        ));
        // 用途の無い解決先は、範囲の拒否より先。
        let no_usage = resolve(
            &table,
            &handle,
            dst_operand(BufferUsage::UPLOAD, 64),
            range(9, 1, 3),
            Ok(()),
        );
        assert!(
            matches!(no_usage, Err(ContractError::InvalidArgument(m)) if m.starts_with("resolve_query_set: "))
        );
        // 範囲の拒否は台帳より先。
        let ledger_err = || Err(ContractError::InvalidArgument("unconfirmed".into()));
        assert!(matches!(
            resolve(&table, &handle, dst_operand(usage, 64), range(9, 1, 0), ledger_err()),
            Err(ContractError::InvalidArgument(m)) if m != "unconfirmed"
        ));
        invalid_text(
            resolve(
                &table,
                &handle,
                dst_operand(usage, 64),
                range(0, 1, 0),
                ledger_err(),
            ),
            "unconfirmed",
        );
    }

    /// 範囲の境と整列と個数 0。
    // CMD-50
    #[test]
    fn resolve_range_bounds() {
        let (table, handle) = table_with_set(4);
        let usage = BufferUsage::QUERY_RESOLVE;
        let go = |first, count, offset, len| {
            resolve(
                &table,
                &handle,
                dst_operand(usage, len),
                range(first, count, offset),
                Ok(()),
            )
        };
        assert!(matches!(go(0, 4, 0, 32), Ok(Some(_))));
        assert!(go(0, 5, 0, 64).is_err());
        assert!(go(3, 2, 0, 64).is_err());
        assert!(matches!(go(3, 1, 0, 8), Ok(Some(_))));
        assert!(go(0, 4, 0, 31).is_err());
        assert!(matches!(go(0, 1, 256, 264), Ok(Some(_))));
        assert!(go(0, 1, 256, 263).is_err());
        assert!(go(0, 1, 8, 64).is_err());
        assert!(matches!(go(0, 0, 0, 64), Ok(None)));
        assert!(go(4, 0, 0, 64).is_ok());
        assert!(go(5, 0, 0, 64).is_err());
    }

    /// 個数 0 は、確かめていない解決先でも何も記録せず通る。
    #[test]
    fn zero_count_resolve_skips_the_ledger() {
        let (table, handle) = table_with_set(4);
        let r = resolve(
            &table,
            &handle,
            dst_operand(BufferUsage::QUERY_RESOLVE, 64),
            range(0, 0, 0),
            Err(ContractError::InvalidArgument("unconfirmed".into())),
        );
        assert!(matches!(r, Ok(None)));
    }

    fn resolve_job(dst: u64) -> super::super::TransferJob {
        super::super::TransferJob::Resolve {
            query_set_id: 1,
            generation: 5,
            first_query: 0,
            query_count: 1,
            dst,
            dst_offset: 0,
        }
    }

    fn buffers_job(ids: &[u64]) -> super::super::TransferJob {
        super::super::TransferJob::Clear {
            buffer: ids[0],
            range: (0, 4),
        }
    }

    /// 投入の照らし: 確かめていない解決先を使う件、解決より後の同じ解決先の使用、確かめた後の使用。
    // CMD-55
    #[test]
    fn submission_check_follows_the_ledger_and_the_record_order() {
        let mut ledger = ResolveLedger::new();
        assert!(
            check_submission_resolves(&[buffers_job(&[DST]), resolve_job(DST)], &ledger).is_ok()
        );
        assert!(
            check_submission_resolves(&[resolve_job(DST), resolve_job(DST + 1)], &ledger).is_ok()
        );
        let after = check_submission_resolves(&[resolve_job(DST), buffers_job(&[DST])], &ledger);
        assert!(matches!(after, Err(ContractError::InvalidArgument(_))));
        ledger.register_resolve(DST, 3);
        let before = ledger.clone();
        for jobs in [
            vec![buffers_job(&[DST])],
            vec![resolve_job(DST)],
            vec![buffers_job(&[7]), buffers_job(&[DST])],
        ] {
            assert!(matches!(
                check_submission_resolves(&jobs, &ledger),
                Err(ContractError::InvalidArgument(_))
            ));
        }
        assert!(check_submission_resolves(&[buffers_job(&[7])], &ledger).is_ok());
        assert_eq!(ledger, before);
        assert!(ledger.check_host_access(DST).is_err());
        ledger.observe_poll(3, CompletionState::Complete);
        assert!(check_submission_resolves(&[buffers_job(&[DST])], &ledger).is_ok());
        assert!(ledger.check_host_access(DST).is_ok());
    }

    /// 確かめた状態になるのは `poll` の `Complete` と待ちの `Ok` だけ。ほかの結果と後の番号では変わらない。
    // CMD-55
    #[test]
    fn only_complete_and_ok_confirm_the_destination() {
        use fandhe_silicon_core::error::CompletionStateEx;
        let fresh = || {
            let mut ledger = ResolveLedger::new();
            ledger.register_resolve(DST, 3);
            ledger
        };
        let mut ledger = fresh();
        ledger.observe_poll(3, CompletionState::Pending);
        ledger.observe_poll(3, CompletionState::Lost);
        ledger.observe_poll(4, CompletionState::Complete);
        ledger.observe_poll_ex(3, CompletionStateEx::RuntimeError);
        ledger.observe_poll_ex(3, CompletionStateEx::Unknown);
        ledger.observe_completion_result(3, &Err(ContractError::Timeout));
        ledger.observe_completion_result(4, &Ok(()));
        assert!(ledger.check_host_access(DST).is_err());
        let mut by_poll = fresh();
        by_poll.observe_poll(3, CompletionState::Complete);
        assert!(by_poll.check_host_access(DST).is_ok());
        let mut by_wait = fresh();
        by_wait.observe_completion_result(3, &Ok(()));
        assert!(by_wait.check_host_access(DST).is_ok());
    }

    /// 捕まえる event: 同じ投入の先の書き込み（後のものが優先）、無ければ枠、書かれていない添字と表に無い組は `None`。
    #[test]
    fn capture_prefers_the_staged_write_and_leaves_gaps() {
        let (mut table, handle) = table_with_set(4);
        let id = handle.__backend_id();
        let _ = commit_timestamps(&mut table, vec![staged(id, 5, 0, 10), staged(id, 5, 2, 12)]);
        let staged_now = [
            staged(id, 5, 0, 20),
            staged(id, 5, 0, 21),
            staged(id, 5, 1, 31),
        ];
        let got: Vec<Option<u32>> = capture_events(&table, &staged_now, id, 5, 0, 4)
            .into_iter()
            .map(|e| e.map(|e| *e))
            .collect();
        assert_eq!(got, [Some(21), Some(31), Some(12), None]);
        // 後に積む書き込みは、前の解決には入らない（範囲の外の添字は見ない）。
        let narrow = capture_events(&table, &staged_now, id, 5, 2, 1);
        assert_eq!(narrow.len(), 1);
        let missing = capture_events(&table, &staged_now, id + 1, 5, 0, 2);
        assert!(missing.iter().all(Option::is_none));
        let stale = capture_events(&table, &[], id, 4, 0, 4);
        assert!(stale.iter().all(Option::is_none));
    }

    /// ミリ秒からナノ秒へ: 丸める。負・非有限・あふれは書かない。
    #[test]
    fn nanos_conversion() {
        assert_eq!(nanos_from_millis(0.0), Some(0));
        assert_eq!(nanos_from_millis(1.0), Some(1_000_000));
        assert_eq!(nanos_from_millis(0.000_000_6), Some(1));
        assert_eq!(nanos_from_millis(-0.5), None);
        assert_eq!(nanos_from_millis(f32::NAN), None);
        assert_eq!(nanos_from_millis(f32::INFINITY), None);
        assert_eq!(nanos_from_millis(f32::MAX), None);
    }

    /// 値は添字の順で、`None` の枠は経過を読まない。経過の失敗はそのまま返る。
    #[test]
    fn values_follow_the_index_order() {
        let events = vec![
            Some(Arc::new(2u32)),
            None,
            Some(Arc::new(7u32)),
            Some(Arc::new(9u32)),
        ];
        let seen = RefCell::new(Vec::new());
        let values = resolve_values(&events, |e| {
            seen.borrow_mut().push(*e);
            Ok::<f32, &str>(if *e == 9 { -1.0 } else { *e as f32 })
        })
        .unwrap();
        assert_eq!(values, [Some(2_000_000), None, Some(7_000_000), None]);
        assert_eq!(*seen.borrow(), [2, 7, 9]);
        let failed = resolve_values(&events, |e| if *e == 7 { Err("fail") } else { Ok(1.0) });
        assert_eq!(failed, Err("fail"));
    }

    /// 連続する値は 1 区間にまとまり、値の無い添字で切れる。位置は offset + 添字 × 8。
    #[test]
    fn runs_group_consecutive_values() {
        let runs = value_runs(256, &[Some(1), Some(2), None, Some(3), None, None, Some(4)]);
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[0].0, 256);
        assert_eq!(runs[0].1.len(), 16);
        assert_eq!(&runs[0].1[..8], &1u64.to_le_bytes());
        assert_eq!(&runs[0].1[8..], &2u64.to_le_bytes());
        assert_eq!(runs[1].0, 256 + 3 * 8);
        assert_eq!(runs[1].1, 3u64.to_le_bytes());
        assert_eq!(runs[2].0, 256 + 6 * 8);
        assert!(value_runs(0, &[None, None]).is_empty());
        assert!(value_runs(0, &[]).is_empty());
    }

    /// 解決の記録と件は解決先だけを指し、投入の時の組の照らしが生きていない組を拒む。
    #[test]
    fn resolve_records_point_at_the_destination_and_the_set() {
        let record = TransferRecord::Resolve {
            query_set: RecordedQuerySet {
                query_set_id: 1,
                generation: 5,
            },
            first_query: 0,
            query_count: 2,
            dst: super::super::RecordedBuffer {
                buffer_id: 3,
                generation: 5,
            },
            dst_offset: 0,
        };
        assert_eq!(record.buffers().len(), 1);
        let lookup = |id: u64| (id == 3).then_some((5, 16));
        let jobs = super::super::plan_transfers(std::slice::from_ref(&record), lookup, 5).unwrap();
        assert_eq!(jobs[0].buffer_ids(), [3]);
        // 解決先が 16 バイトに満たないと、積む時の範囲の照らしで拒む。
        let small = |id: u64| (id == 3).then_some((5, 8));
        assert!(super::super::plan_transfers(std::slice::from_ref(&record), small, 5).is_err());
        let gone = |_: u64| None;
        assert!(super::super::plan_transfers(std::slice::from_ref(&record), gone, 5).is_err());
        let sets = |id: u64| (id == 1).then_some(5);
        assert!(check_recorded_query_sets(std::slice::from_ref(&record), sets, 5).is_ok());
        invalid_submit(check_recorded_query_sets(
            std::slice::from_ref(&record),
            |_| None,
            5,
        ));
    }
}
