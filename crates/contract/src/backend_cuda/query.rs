//! CUDA の背後実装の問合せの組（`QuerySetOps`）の作成・破棄・刻みの周期と、時刻の基準の event の作成。
//!
//! 組は専用の錠の表の項目で持ち、CUDA の資源は組ごとには確保しない。作る前に、ロスト・個数・種類の順に照らす。
//! タイムスタンプの書き込みと結果の解決は `Unsupported` を返す。基準の event は device の作成で 1 つ記録して同期する。
//!
//! spec との対応: TASK-623（ポインタ表記。説明は `docs/cuda-query-set.md`）。

use std::collections::BTreeMap;

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{QUERY_SIZE, validate_query_set_count};
use fandhe_silicon_core::query_set::{QuerySetDescriptor, QuerySetHandle, QuerySetOps, QueryType};

use super::{BACKEND, BufferHandle, CommandEncoder, CudaDevice, backend_failure, remove_issued};

/// 刻みの周期（ナノ秒 / 刻み）。
const TIMESTAMP_PERIOD_NS: f64 = 1.0;

/// 組の表の 1 件。
struct QuerySetEntry {
    /// 払い出したときの device の世代。
    generation: u64,
}

/// device が持つ問合せの組の表。識別子は 1 から払い出し、再利用しない。
#[derive(Default)]
pub(super) struct QuerySetTable {
    last_id: u64,
    map: BTreeMap<u64, QuerySetEntry>,
}

impl QuerySetTable {
    /// 次に払い出す識別子。尽きていたら `None`。表は変えない。
    fn next_id(&self) -> Option<u64> {
        self.last_id.checked_add(1)
    }
}

/// 組を表に登録して識別子を返す。純粋で、device に触らない。
///
/// ロスト、個数、種類、識別子の順に照らし、拒否のときは表も `last_id` も変えない。
/// `generation` は `ensure_not_lost` が `Ok` を返した後に読む。
fn create_in_table(
    table: &mut QuerySetTable,
    desc: &QuerySetDescriptor<'_>,
    generation: impl FnOnce() -> u64,
    ensure_not_lost: impl FnOnce() -> Result<(), ContractError>,
) -> Result<u64, ContractError> {
    ensure_not_lost()?;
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
            generation: generation(),
        },
    );
    table.last_id = id;
    Ok(id)
}

/// `device_id` の device の表から、handle の組を外して返す。
///
/// 別の device の handle と、払い出しの世代と識別子の組が表に無い handle は、表を変えずに `None`。
fn take_query_set(
    table: &mut QuerySetTable,
    device_id: u64,
    query_set: &QuerySetHandle,
) -> Option<QuerySetEntry> {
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

impl CudaDevice {
    /// 組の表の錠を取る。poison されていても中身を使う。
    fn lock_query_sets(&self) -> std::sync::MutexGuard<'_, QuerySetTable> {
        self.query_sets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// 問合せの組の作成と破棄と周期。書き込みと解決は `Unsupported`。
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
        let generation = std::cell::Cell::new(0);
        let id = create_in_table(
            &mut self.lock_query_sets(),
            desc,
            || generation.get(),
            || {
                self.check_not_lost()?;
                generation.set(self.current_generation());
                Ok(())
            },
        )?;
        Ok(QuerySetHandle::__backend_new(
            generation.get(),
            id,
            self.id,
            desc.ty,
            desc.count,
        ))
    }

    /// 記録先を変えずに `Unsupported` を返す。
    fn write_timestamp(
        &self,
        _encoder: &mut CommandEncoder,
        _query_set: &QuerySetHandle,
        _query_index: u32,
    ) -> Result<(), ContractError> {
        Err(ContractError::Unsupported {
            op: "write_timestamp",
            backend: BACKEND,
        })
    }

    /// 記録先を変えずに `Unsupported` を返す。
    fn resolve_query_set(
        &self,
        _encoder: &mut CommandEncoder,
        _query_set: &QuerySetHandle,
        _first_query: u32,
        _query_count: u32,
        _destination: &BufferHandle,
        _destination_offset: u64,
    ) -> Result<(), ContractError> {
        Err(ContractError::Unsupported {
            op: "resolve_query_set",
            backend: BACKEND,
        })
    }

    /// この device の表の組を外す。別の device の handle と表に無い handle は何もしない。ロストの後も外す。
    fn destroy(&self, query_set: QuerySetHandle) {
        let _deliver = self.lost_delivery();
        let _ = take_query_set(&mut self.lock_query_sets(), self.id, &query_set);
    }

    /// ロストの後は `DeviceLost`、そうでなければ 1.0。
    fn timestamp_period(&self) -> Result<f64, ContractError> {
        timestamp_period_with(|| self.check_not_lost())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use fandhe_silicon_core::execution::QUERY_SET_MAX_QUERIES;

    use super::*;

    fn lost() -> Result<(), ContractError> {
        Err(ContractError::DeviceLost { generation: 1 })
    }

    /// 偽の下位の失敗。本物の `DriverError` の `Debug` は driver を読むので使わない。
    fn driver_error() -> &'static str {
        "fake failure"
    }

    fn create(table: &mut QuerySetTable, ty: QueryType, count: u32) -> Result<u64, ContractError> {
        create_in_table(table, &QuerySetDescriptor::new(ty, count), || 5, || Ok(()))
    }

    /// `Timestamp` 以外は `Unsupported` で、表も識別子も変わらない。
    #[test]
    fn non_timestamp_kinds_are_unsupported() {
        for ty in [QueryType::Occlusion, QueryType::PipelineStatistics] {
            let mut table = QuerySetTable::default();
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
        let mut table = QuerySetTable::default();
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

    /// ロストの照らしは個数・種類より先で、個数の拒否は種類より先。
    #[test]
    fn check_order() {
        let mut table = QuerySetTable::default();
        let desc = QuerySetDescriptor::new(QueryType::Occlusion, 0);
        assert!(matches!(
            create_in_table(&mut table, &desc, || 5, lost),
            Err(ContractError::DeviceLost { .. })
        ));
        assert!(matches!(
            create_in_table(&mut table, &desc, || 5, || Ok(())),
            Err(ContractError::InvalidArgument(_))
        ));
        assert!(table.map.is_empty());
    }

    /// 識別子は 1 から進み、外しても再利用しない。尽きたら `AllocationFailed` で表を変えない。
    #[test]
    fn ids_are_not_reused_and_exhaustion_is_reported() {
        let mut table = QuerySetTable::default();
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
        let mut table = QuerySetTable::default();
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
}
