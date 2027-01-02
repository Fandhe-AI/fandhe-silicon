//! 問合せの組の型・操作の口・確かめた解決先の台帳（TASK-609）。
//!
//! 共通の crate の `sampler` と並ぶ module で、feature の条件なしで公開される。
//! 背後実装の API は呼ばず、値の型と、問合せの組を指す不透明な handle と、操作の集まりの trait と、
//! 解決先のバッファが「解決の投入の完了を確かめたか」を持つ純粋な台帳 [`ResolveLedger`] を置く。

use std::collections::{HashMap, HashSet};

use crate::error::{CompletionState, CompletionStateEx, ContractError};
use crate::execution::{CommandEncoder, PipelineStatisticsFlags};
use crate::memory::BufferHandle;

/// 問合せの組の種類。
///
/// パイプライン統計は、記録するフラグの組を値に持つ。組が違えば別の種類として比べる。
///
/// 外の crate の `match` には `_` の腕が要る。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::query_set::QueryType;
/// fn name(t: QueryType) -> &'static str {
///     match t {
///         QueryType::Timestamp => "timestamp",
///         QueryType::Occlusion => "occlusion",
///         QueryType::PipelineStatistics(_) => "statistics",
///     }
/// }
/// ```
///
/// ```
/// use fandhe_silicon_core::query_set::QueryType;
/// fn name(t: QueryType) -> &'static str {
///     match t {
///         QueryType::Timestamp => "timestamp",
///         _ => "other",
///     }
/// }
/// assert_eq!(name(QueryType::Timestamp), "timestamp");
/// assert_eq!(name(QueryType::Occlusion), "other");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum QueryType {
    /// タイムスタンプ。
    Timestamp,
    /// 遮蔽。
    Occlusion,
    /// パイプライン統計。値は記録するフラグの組。
    PipelineStatistics(PipelineStatisticsFlags),
}

/// 問合せの組を作るときに渡す指定の組。
///
/// 値は検査せず保持する。`new` で作り、欄を書き換える。
///
/// ```
/// use fandhe_silicon_core::query_set::{QuerySetDescriptor, QueryType};
/// let mut d = QuerySetDescriptor::new(QueryType::Timestamp, 8);
/// assert_eq!(d.label, None);
/// d.label = Some("frame");
/// assert_eq!(d.count, 8);
/// ```
///
/// 外の crate からの構造体式は拒まれる。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::query_set::{QuerySetDescriptor, QueryType};
/// let _ = QuerySetDescriptor { label: None, ty: QueryType::Timestamp, count: 1 };
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct QuerySetDescriptor<'a> {
    /// 名前。
    pub label: Option<&'a str>,
    /// 組の種類。
    pub ty: QueryType,
    /// 組に入れる問合せの個数。
    pub count: u32,
}

impl QuerySetDescriptor<'_> {
    /// 名前なしの記述子を作る。
    pub fn new(ty: QueryType, count: u32) -> Self {
        Self {
            label: None,
            ty,
            count,
        }
    }
}

/// 問合せの組を指す不透明な handle。
///
/// 欄は非公開で、`Clone`・`Copy` を実装しない。`ty()`・`count()` は作ったときの値を返す。
/// `__backend_*` は背後実装だけが使う口。`__backend_new` は safe で、検査しない。
///
/// ```
/// use fandhe_silicon_core::query_set::{QuerySetHandle, QueryType};
/// let h = QuerySetHandle::__backend_new(5, 3, 1, QueryType::Timestamp, 16);
/// assert_eq!(h.__backend_generation(), 5);
/// assert_eq!(h.__backend_id(), 3);
/// assert_eq!(h.__backend_device_id(), 1);
/// assert_eq!(h.ty(), QueryType::Timestamp);
/// assert_eq!(h.count(), 16);
/// ```
///
/// 構造体式は拒まれる。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::query_set::{QuerySetHandle, QueryType};
/// let _ = QuerySetHandle { generation: 5, id: 3, device_id: 1, ty: QueryType::Timestamp, count: 1 };
/// ```
///
/// `clone` は呼べない。
///
/// ```compile_fail,E0599
/// use fandhe_silicon_core::query_set::{QuerySetHandle, QueryType};
/// let h = QuerySetHandle::__backend_new(5, 3, 1, QueryType::Timestamp, 1);
/// let _ = h.clone();
/// ```
#[derive(Debug)]
pub struct QuerySetHandle {
    generation: u64,
    id: u64,
    device_id: u64,
    ty: QueryType,
    count: u32,
}

impl QuerySetHandle {
    /// 背後実装向けの組み立ての口。検査はしない。
    #[doc(hidden)]
    pub fn __backend_new(
        generation: u64,
        id: u64,
        device_id: u64,
        ty: QueryType,
        count: u32,
    ) -> Self {
        Self {
            generation,
            id,
            device_id,
            ty,
            count,
        }
    }

    /// 作ったときの組の種類。
    pub fn ty(&self) -> QueryType {
        self.ty
    }

    /// 作ったときの問合せの個数。
    pub fn count(&self) -> u32 {
        self.count
    }

    /// 背後実装向けの読み出しの口（世代）。
    #[doc(hidden)]
    pub fn __backend_generation(&self) -> u64 {
        self.generation
    }

    /// 背後実装向けの読み出しの口（識別子）。
    #[doc(hidden)]
    pub fn __backend_id(&self) -> u64 {
        self.id
    }

    /// 背後実装向けの読み出しの口（所属する device の識別子）。
    #[doc(hidden)]
    pub fn __backend_device_id(&self) -> u64 {
        self.device_id
    }
}

/// 問合せの組の操作の集まり。`Device::query_sets()` が返す。
///
/// 組・記録先・解決先は、この device が払い出したものだけを受ける。
///
/// ```
/// use fandhe_silicon_core::query_set::QuerySetOps;
/// fn takes(_: &dyn QuerySetOps) {}
/// ```
///
/// `destroy` は handle を消費する。
///
/// ```compile_fail,E0382
/// use fandhe_silicon_core::query_set::{QuerySetHandle, QuerySetOps, QueryType};
/// fn twice(ops: &dyn QuerySetOps) {
///     let h = QuerySetHandle::__backend_new(1, 1, 1, QueryType::Timestamp, 1);
///     ops.destroy(h);
///     ops.destroy(h);
/// }
/// ```
pub trait QuerySetOps {
    /// 問合せの組を作る。
    fn create_query_set(
        &self,
        desc: &QuerySetDescriptor<'_>,
    ) -> Result<QuerySetHandle, ContractError>;

    /// タイムスタンプの書き込みを記録先へ記録する。
    fn write_timestamp(
        &self,
        encoder: &mut CommandEncoder,
        query_set: &QuerySetHandle,
        query_index: u32,
    ) -> Result<(), ContractError>;

    /// 問合せの結果を解決先のバッファへ書く記録を記録先へ積む。
    fn resolve_query_set(
        &self,
        encoder: &mut CommandEncoder,
        query_set: &QuerySetHandle,
        first_query: u32,
        query_count: u32,
        destination: &BufferHandle,
        destination_offset: u64,
    ) -> Result<(), ContractError>;

    /// 問合せの組を破棄する。この device の組でなければ何もしない。
    fn destroy(&self, query_set: QuerySetHandle);

    /// 刻みの周期（ナノ秒 / 刻み）。
    fn timestamp_period(&self) -> Result<f64, ContractError>;
}

/// 解決先のバッファの、解決の投入の完了を確かめたかの状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolveDestinationState {
    /// 確かめていない。`sequence` は解決を含む投入の通し番号。
    Unconfirmed {
        /// 解決を含む投入の通し番号。
        sequence: u64,
    },
    /// 確かめた。
    Confirmed,
}

/// 1 つの投入に含まれる記録が使うバッファの区分。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RecordedUse<'a> {
    /// 解決の記録。`destination` は解決先のバッファの識別子。
    Resolve {
        /// 解決先のバッファの識別子。
        destination: u64,
    },
    /// 解決以外の記録が使うバッファの識別子（束縛・コピーの両側・間接実行の引数など）。
    Buffers(&'a [u64]),
}

const ERR_UNCONFIRMED_SUBMISSION: &str =
    "resolve destination of an earlier submission is not confirmed complete";
const ERR_USED_AFTER_RESOLVE: &str =
    "buffer is used after being resolved into in the same submission";
const ERR_UNCONFIRMED_HOST: &str = "resolve destination is not confirmed complete";

/// 解決先のバッファごとに、解決の投入の完了を確かめたかを持つ台帳。
///
/// 確かめた状態になるのは、解決を含む投入の通し番号について、`poll`・`poll_ex` の `Complete` か
/// `wait_blocking` の `Ok` を受けたときだけ。照らしの関数は状態を変えない。
///
/// ```
/// use fandhe_silicon_core::error::CompletionState;
/// use fandhe_silicon_core::query_set::{RecordedUse, ResolveLedger};
/// let mut ledger = ResolveLedger::new();
/// ledger.register_resolve(7, 1);
/// assert!(ledger.check_submission(&[RecordedUse::Buffers(&[7])]).is_err());
/// ledger.observe_poll(1, CompletionState::Complete);
/// assert!(ledger.check_submission(&[RecordedUse::Buffers(&[7])]).is_ok());
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolveLedger {
    states: HashMap<u64, ResolveDestinationState>,
}

impl ResolveLedger {
    /// 空の台帳を作る。
    pub fn new() -> Self {
        Self::default()
    }

    /// 解決を含む投入の登録。確かめていない状態にする（確かめた状態からも上書きする）。
    pub fn register_resolve(&mut self, buffer_id: u64, sequence: u64) {
        self.states
            .insert(buffer_id, ResolveDestinationState::Unconfirmed { sequence });
    }

    fn confirm(&mut self, sequence: u64) {
        for state in self.states.values_mut() {
            if *state == (ResolveDestinationState::Unconfirmed { sequence }) {
                *state = ResolveDestinationState::Confirmed;
            }
        }
    }

    /// `poll` の結果を受ける。`Complete` のときだけ、その通し番号の項目を確かめた状態にする。
    pub fn observe_poll(&mut self, sequence: u64, state: CompletionState) {
        if state == CompletionState::Complete {
            self.confirm(sequence);
        }
    }

    /// `poll_ex` の結果を受ける。`Complete` のときだけ、その通し番号の項目を確かめた状態にする。
    pub fn observe_poll_ex(&mut self, sequence: u64, state: CompletionStateEx) {
        if state == CompletionStateEx::Complete {
            self.confirm(sequence);
        }
    }

    /// 待つ操作の結果を受ける口。`Ok(())` のときだけ、その通し番号の項目を確かめた状態にする。
    pub fn observe_completion_result(&mut self, sequence: u64, result: &Result<(), ContractError>) {
        if result.is_ok() {
            self.confirm(sequence);
        }
    }

    /// バッファの解放。項目を消す。
    pub fn release(&mut self, buffer_id: u64) {
        self.states.remove(&buffer_id);
    }

    /// 解決先の状態。項目が無ければ `None`。
    pub fn state(&self, buffer_id: u64) -> Option<ResolveDestinationState> {
        self.states.get(&buffer_id).copied()
    }

    fn is_unconfirmed(&self, buffer_id: u64) -> bool {
        matches!(
            self.states.get(&buffer_id),
            Some(ResolveDestinationState::Unconfirmed { .. })
        )
    }

    /// 1 つの投入に含まれる記録（記録の順）が使うバッファを照らす。状態は変えない。
    ///
    /// 確かめていない解決先を使う記録（別の解決の解決先を含む）と、同じ投入の中で解決より後に
    /// その解決先を使う記録を `InvalidArgument` で拒む。解決より前の使用と、同じ投入の中の別の解決は拒まない。
    pub fn check_submission(&self, uses: &[RecordedUse<'_>]) -> Result<(), ContractError> {
        let mut resolved: HashSet<u64> = HashSet::new();
        for u in uses {
            match u {
                RecordedUse::Resolve { destination } => {
                    if self.is_unconfirmed(*destination) {
                        return Err(invalid(ERR_UNCONFIRMED_SUBMISSION));
                    }
                    resolved.insert(*destination);
                }
                RecordedUse::Buffers(ids) => {
                    for id in *ids {
                        if self.is_unconfirmed(*id) {
                            return Err(invalid(ERR_UNCONFIRMED_SUBMISSION));
                        }
                        if resolved.contains(id) {
                            return Err(invalid(ERR_USED_AFTER_RESOLVE));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// ホストの読み書きの前の照らし。確かめていない解決先は `InvalidArgument`。項目が無いバッファは通す。
    pub fn check_host_access(&self, buffer_id: u64) -> Result<(), ContractError> {
        if self.is_unconfirmed(buffer_id) {
            return Err(invalid(ERR_UNCONFIRMED_HOST));
        }
        Ok(())
    }
}

fn invalid(msg: &str) -> ContractError {
    ContractError::InvalidArgument(msg.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_then_confirm_by_matching_sequence_only() {
        let mut l = ResolveLedger::new();
        l.register_resolve(1, 10);
        l.observe_poll(11, CompletionState::Complete);
        assert_eq!(
            l.state(1),
            Some(ResolveDestinationState::Unconfirmed { sequence: 10 })
        );
        l.observe_poll(10, CompletionState::Pending);
        l.observe_poll_ex(10, CompletionStateEx::Unknown);
        l.observe_completion_result(10, &Err(ContractError::DeviceLost { generation: 1 }));
        assert_eq!(
            l.state(1),
            Some(ResolveDestinationState::Unconfirmed { sequence: 10 })
        );
        l.observe_completion_result(10, &Ok(()));
        assert_eq!(l.state(1), Some(ResolveDestinationState::Confirmed));
    }

    #[test]
    fn release_removes_entry_and_re_register_unconfirms() {
        let mut l = ResolveLedger::new();
        l.register_resolve(1, 1);
        l.observe_poll(1, CompletionState::Complete);
        l.register_resolve(1, 2);
        assert_eq!(
            l.state(1),
            Some(ResolveDestinationState::Unconfirmed { sequence: 2 })
        );
        l.release(1);
        assert_eq!(l.state(1), None);
    }

    #[test]
    fn rejection_leaves_ledger_unchanged() {
        let mut l = ResolveLedger::new();
        l.register_resolve(1, 1);
        let before = l.clone();
        assert!(l.check_submission(&[RecordedUse::Buffers(&[1])]).is_err());
        assert!(l.check_host_access(1).is_err());
        assert_eq!(l, before);
    }
}
