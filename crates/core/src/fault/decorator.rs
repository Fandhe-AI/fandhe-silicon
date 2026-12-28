//! 試験用のデコレータ。筋書きに当たると内側（背後実装）を呼ばずに合成の値を返す（TASK-271 の (2)〜(8)）。
//!
//! (3) 能力不足の返しは、指定した機能の能力を `Unsupported` に差し替え、その機能を要る呼び出しに
//! `CapabilityInsufficient` を返させる。(4) 能力の取得の失敗の返しは、問合せに `S0`（不明）を返させ、
//! `Unsupported` とは区別する。
//!
//! (5) 投入の回数の計数は、内側の投入が呼ばれた回数を `submit_call_count` で読ませる（再試行しないことの確認の入力）。
//! (6) 模擬の OOM は、確保を内側に渡さず `AllocationFailed` に要求の大きさを載せて返す。
//! (7) 模擬の実行時エラーは、投入は通したまま完了の報告だけを実行時エラーにする（閉じた状態は `Lost`、
//! `wait_blocking` の戻りは TASK-264 (3) に従い `BackendFailure`）。
//! (8) 上限の差し替えは、型を消した値で内側の上限を置き換える口。`LimitsTable`（TASK-157）の置き換えは
//! `Capabilities::limits()` にも効く。別の型の置き換えは `limits()` に効かず、内側の表を返す。
//! (9) 能力の問合せの値の差し替え（TASK-921）は、指定した機能の `query`・`query_ex` を、内側を呼ばずに
//! 筋書きが持つ値で返す。ほかの機能と `*_with` の差し込みは内側へ渡す。
//!
//! このデコレータは `Device` のトレイトを実装せず、包む型を型引数にし、内側の呼び出しはクロージャで受ける。
//! `Device` を包む実装は、そのメソッドからここの `*_with` を呼ぶ形にする。差し込むのは模擬であって、
//! 実際の故障ではない。名前は仮。

use std::any::Any;
use std::sync::atomic::{AtomicU64, Ordering};

use super::FaultHooks;
use crate::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use crate::capability_entries::CapabilityEntries;
use crate::cuda_tile::{TileEntry, TileEntryKind};
use crate::error::{
    CompletionState, CompletionStateEx, ContractError, DeviceLostReason, UnsupportedReason,
};
use crate::instance_flags::InstanceFlags;
use crate::limit_value::LimitValueQuery;
use crate::memory::{AllocationDescriptor, MemoryReport, MemoryValue};
use crate::value_key::ValueKey;

/// デコレータが差し込む筋書き。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum FaultScript {
    /// 何も差し込まず、内側の値をそのまま返す。
    PassThrough,
    /// 完了を報告させない（待機は `Timeout`、拡張の確認は `Unknown`）。
    CompletionUnknown,
    /// 指定した機能の能力を `Unsupported` に差し替え、その機能を要る呼び出しに能力不足を返させる。
    CapabilityInsufficient {
        /// 差し替える機能。
        feature: FeatureId,
        /// 要る呼び出しが求める段階。
        required: CapabilityLevel,
    },
    /// 能力の取得を失敗させる（すべての機能で `S0`〈不明〉を返し、`Unsupported` は返さない）。
    CapabilityQueryFails,
    /// 確保を失敗させる（内側を呼ばず `AllocationFailed` を返す。名前は仮）。
    AllocationFails,
    /// 偽の予算を当てる。予算を指定した置き場つきの確保（`allocate_placed_with`）で、内側の報告の使用量と
    /// 要求の大きさの和が `budget_bytes` を超えれば、内側を呼ばず `AllocationFailed` を返す。
    SimulatedBudget {
        /// 偽の予算（バイト）。
        budget_bytes: u64,
    },
    /// 完了の報告を実行時エラーにする（投入は内側へ通す。模擬であって実際の故障ではない。名前は仮）。
    RuntimeError {
        /// `wait_blocking` の `BackendFailure` に載せる背後実装の種類（デコレータは内側の種類を知れないため筋書きが持つ）。
        backend: BackendKind,
        /// `BackendFailure` に載せる説明。
        detail: String,
    },
    /// 指定した機能の `query`・`query_ex` を、内側を呼ばずに `query` の値で返す（`query` は `query.level`）。
    CapabilityOverride {
        /// 値を差し替える機能。
        feature: FeatureId,
        /// その機能の問合せに返す値。
        query: CapabilityQuery,
    },
}

/// 内側 `D` を包み、筋書きに従って差し込む試験用のデコレータ。
#[derive(Debug)]
pub struct FaultInjecting<D> {
    inner: D,
    script: FaultScript,
    submit_calls: AtomicU64,
    limits_override: Option<Box<dyn Any + Send + Sync>>,
}

impl<D> FaultInjecting<D> {
    /// 内側と筋書きを渡して作る。
    pub fn new(inner: D, script: FaultScript) -> Self {
        Self {
            inner,
            script,
            submit_calls: AtomicU64::new(0),
            limits_override: None,
        }
    }

    /// 上限の置き換えを持たせる。筋書きとは独立で、同時に使える。
    /// 型を消して持つ。`L` が `LimitsTable` なら `limits()` と `limits_with::<LimitsTable>` の両方に効く。
    /// 別の型なら `limits()` には効かず内側の表を返し、`limits_with::<LimitsTable>` は `InvalidArgument` を返す。
    pub fn with_limits_override<L: Any + Send + Sync>(mut self, limits: L) -> Self {
        self.limits_override = Some(Box::new(limits));
        self
    }

    /// 上限の差し込み。置き換えが無ければ内側を 1 回呼んでその値を返す。置き換えが `L` なら内側を呼ばず
    /// その複製を返す。置き換えの型が `L` でなければ、実際の上限を黙って返さず `InvalidArgument` を返す。
    pub fn limits_with<L, F>(&self, call_inner: F) -> Result<L, ContractError>
    where
        L: Any + Clone,
        F: FnOnce(&D) -> L,
    {
        match &self.limits_override {
            None => Ok(call_inner(&self.inner)),
            Some(o) => o.downcast_ref::<L>().cloned().ok_or_else(|| {
                ContractError::InvalidArgument("limits override type mismatch".into())
            }),
        }
    }

    /// 内側への参照。
    pub fn inner(&self) -> &D {
        &self.inner
    }

    /// 筋書きへの参照。
    pub fn script(&self) -> &FaultScript {
        &self.script
    }

    /// 投入の差し込み。内側を呼ぶときに計数をちょうど 1 増やし、内側の値（`Ok`・`Err` とも）をそのまま返す。
    /// どの筋書きでも内側へ渡して数える（完了不明は投入後の待ち・確認の側で差し込む）。
    pub fn submit_with<T, F>(&self, call_inner: F) -> Result<T, ContractError>
    where
        F: FnOnce(&D) -> Result<T, ContractError>,
    {
        self.submit_calls.fetch_add(1, Ordering::SeqCst);
        call_inner(&self.inner)
    }

    /// 内側の投入が呼ばれた回数。
    pub fn submit_call_count(&self) -> u64 {
        self.submit_calls.load(Ordering::SeqCst)
    }

    /// 確保の差し込み。`AllocationFails` なら `call_inner` を呼ばず
    /// `Err(AllocationFailed { requested_bytes })` を返す。それ以外は内側の値をそのまま返す。
    pub fn allocate_with<T, F>(
        &self,
        requested_bytes: u64,
        call_inner: F,
    ) -> Result<T, ContractError>
    where
        F: FnOnce(&D, u64) -> Result<T, ContractError>,
    {
        match self.script {
            FaultScript::AllocationFails => {
                Err(ContractError::AllocationFailed { requested_bytes })
            }
            _ => call_inner(&self.inner, requested_bytes),
        }
    }

    /// 置き場つきの確保の差し込み。`AllocationFails` は指定に依らず、`SimulatedBudget` は予算を指定した確保で
    /// 偽の予算を超えるときに、`call_inner` を呼ばず `AllocationFailed` を返す。それ以外は内側の値をそのまま返す。
    ///
    /// 偽の予算の照らしでは、`read_report` の使用量の全部の heap の和に、要求の大きさを足す（内部の再利用の
    /// 空きは見ない）。使用量を読めないときは内側へ渡す。内側の引数の検査より先に照らす。報告の値は差し替えない。
    pub fn allocate_placed_with<T, R, F>(
        &self,
        desc: &AllocationDescriptor,
        read_report: R,
        call_inner: F,
    ) -> Result<T, ContractError>
    where
        R: FnOnce(&D) -> MemoryReport,
        F: FnOnce(&D, &AllocationDescriptor) -> Result<T, ContractError>,
    {
        let failed = || ContractError::AllocationFailed {
            requested_bytes: desc.byte_len(),
        };
        match self.script {
            FaultScript::AllocationFails => Err(failed()),
            FaultScript::SimulatedBudget { budget_bytes } if desc.within_budget() => {
                if let MemoryValue::Bytes(usage) = read_report(&self.inner).total_usage()
                    && usage
                        .checked_add(desc.byte_len())
                        .is_none_or(|sum| sum > budget_bytes)
                {
                    return Err(failed());
                }
                call_inner(&self.inner, desc)
            }
            _ => call_inner(&self.inner, desc),
        }
    }

    /// 完了待ちの差し込み。`CompletionUnknown` なら `call_inner` を呼ばず `Err(Timeout)` を返す。
    /// `RuntimeError` なら `call_inner` を呼ばず、筋書きの `backend`・`detail` を載せた
    /// `Err(BackendFailure { op: "wait_blocking", .. })` を返す。
    /// それ以外の筋書きは内側の値をそのまま返す。
    pub fn wait_blocking_with<F>(&self, call_inner: F) -> Result<(), ContractError>
    where
        F: FnOnce(&D) -> Result<(), ContractError>,
    {
        match &self.script {
            FaultScript::CompletionUnknown => Err(ContractError::Timeout),
            FaultScript::RuntimeError { backend, detail } => Err(ContractError::BackendFailure {
                op: "wait_blocking",
                backend: *backend,
                detail: detail.clone(),
            }),
            FaultScript::PassThrough
            | FaultScript::CapabilityInsufficient { .. }
            | FaultScript::CapabilityQueryFails
            | FaultScript::CapabilityOverride { .. }
            | FaultScript::AllocationFails
            | FaultScript::SimulatedBudget { .. } => call_inner(&self.inner),
        }
    }

    /// 拡張の完了状態の差し込み。`CompletionUnknown` なら `call_inner` を呼ばず `Unknown` を返す。
    /// `RuntimeError` なら `call_inner` を呼ばず `RuntimeError` を返す。
    /// それ以外の筋書きは内側の値をそのまま返す。
    pub fn poll_ex_with<F>(&self, call_inner: F) -> CompletionStateEx
    where
        F: FnOnce(&D) -> CompletionStateEx,
    {
        match &self.script {
            FaultScript::CompletionUnknown => CompletionStateEx::Unknown,
            FaultScript::RuntimeError { .. } => CompletionStateEx::RuntimeError,
            FaultScript::PassThrough
            | FaultScript::CapabilityInsufficient { .. }
            | FaultScript::CapabilityQueryFails
            | FaultScript::CapabilityOverride { .. }
            | FaultScript::AllocationFails
            | FaultScript::SimulatedBudget { .. } => call_inner(&self.inner),
        }
    }

    /// 閉じた完了状態の差し込み。`RuntimeError` なら `call_inner` を呼ばず `Lost` を返す。
    /// それ以外は（`CompletionUnknown` を含め）内側の値をそのまま返す。
    pub fn poll_with<F>(&self, call_inner: F) -> CompletionState
    where
        F: FnOnce(&D) -> CompletionState,
    {
        match &self.script {
            FaultScript::RuntimeError { .. } => CompletionState::Lost,
            FaultScript::PassThrough
            | FaultScript::CompletionUnknown
            | FaultScript::CapabilityInsufficient { .. }
            | FaultScript::CapabilityQueryFails
            | FaultScript::CapabilityOverride { .. }
            | FaultScript::AllocationFails
            | FaultScript::SimulatedBudget { .. } => call_inner(&self.inner),
        }
    }

    /// 能力を要る呼び出し（パイプライン生成）の差し込み。`CapabilityInsufficient` なら `call_inner` を呼ばず、
    /// `Err(CapabilityInsufficient { actual: Unsupported, .. })` を返す。それ以外は内側の値をそのまま返す。
    pub fn create_pipeline_with<T, F>(&self, call_inner: F) -> Result<T, ContractError>
    where
        F: FnOnce(&D) -> Result<T, ContractError>,
    {
        match &self.script {
            FaultScript::CapabilityInsufficient { feature, required } => {
                Err(ContractError::CapabilityInsufficient {
                    feature: *feature,
                    required: *required,
                    actual: CapabilityLevel::Unsupported,
                })
            }
            FaultScript::PassThrough
            | FaultScript::CompletionUnknown
            | FaultScript::CapabilityQueryFails
            | FaultScript::CapabilityOverride { .. }
            | FaultScript::AllocationFails
            | FaultScript::SimulatedBudget { .. }
            | FaultScript::RuntimeError { .. } => call_inner(&self.inner),
        }
    }
}

/// `CapabilityQueryFails` のときに返す値（`S0`〈不明〉。理由も根拠も持たない）。
const QUERY_FAILED: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S0,
    unsupported_reason: None,
    evidence: None,
};

/// 能力問合せの差し込み。`CapabilityQueryFails` は `S0`、対象の機能の `CapabilityInsufficient` は
/// `Unsupported`、対象の機能の `CapabilityOverride` は渡された値を、内側を呼ばずに返す。
/// それ以外は内側へそのまま渡す。
impl<D: Capabilities> Capabilities for FaultInjecting<D> {
    fn limits(&self) -> &LimitsTable {
        self.limits_override
            .as_ref()
            .and_then(|o| o.downcast_ref::<LimitsTable>())
            .unwrap_or_else(|| self.inner.limits())
    }

    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        match &self.script {
            FaultScript::CapabilityQueryFails => CapabilityLevel::S0,
            FaultScript::CapabilityInsufficient { feature: f, .. } if *f == feature => {
                CapabilityLevel::Unsupported
            }
            FaultScript::CapabilityOverride { feature: f, query } if *f == feature => query.level,
            _ => self.inner.query(feature),
        }
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        match &self.script {
            FaultScript::CapabilityQueryFails => QUERY_FAILED,
            FaultScript::CapabilityInsufficient { feature: f, .. } if *f == feature => {
                CapabilityQuery {
                    level: CapabilityLevel::Unsupported,
                    unsupported_reason: Some(UnsupportedReason::NotSupported),
                    evidence: None,
                }
            }
            FaultScript::CapabilityOverride { feature: f, query } if *f == feature => *query,
            _ => self.inner.query_ex(feature),
        }
    }

    fn query_entries(&self, key: FeatureId) -> CapabilityEntries {
        match &self.script {
            FaultScript::CapabilityQueryFails => CapabilityEntries::capture_failed(),
            FaultScript::CapabilityInsufficient { feature: f, .. }
            | FaultScript::CapabilityOverride { feature: f, .. }
                if *f == key =>
            {
                CapabilityEntries::new(self.query_ex(key), Vec::new())
                    .unwrap_or_else(|_| CapabilityEntries::capture_failed())
            }
            _ => self.inner.query_entries(key),
        }
    }

    /// 同じ綴りの機能 ID を指す台本を値の鍵にも当てる。
    /// 非対応の上書きは理由と根拠つきの非対応の組、それ以外の上書きは `capture_failed()` を返し、内側を呼ばない。
    fn query_value(&self, key: ValueKey) -> LimitValueQuery {
        match &self.script {
            FaultScript::CapabilityQueryFails => LimitValueQuery::capture_failed(),
            FaultScript::CapabilityInsufficient { feature: f, .. } if f.0 == key.0 => {
                LimitValueQuery::unsupported(UnsupportedReason::NotSupported, None)
            }
            FaultScript::CapabilityOverride { feature: f, query } if f.0 == key.0 => {
                match (query.level, query.unsupported_reason) {
                    (CapabilityLevel::Unsupported, Some(r)) => {
                        LimitValueQuery::unsupported(r, query.evidence)
                    }
                    _ => LimitValueQuery::capture_failed(),
                }
            }
            _ => self.inner.query_value(key),
        }
    }

    fn query_sync_combination(
        &self,
        combination: crate::compute_extension::SyncCombination,
    ) -> CapabilityQuery {
        match &self.script {
            FaultScript::CapabilityQueryFails => QUERY_FAILED,
            _ => self.inner.query_sync_combination(combination),
        }
    }

    /// `CapabilityQueryFails` では、どの種類の行も `S0`（理由・根拠・対象なし）で返す。
    fn tile_entries(&self) -> Vec<TileEntry> {
        match &self.script {
            FaultScript::CapabilityQueryFails => TileEntryKind::ALL
                .iter()
                .map(|&kind| TileEntry {
                    kind,
                    query: QUERY_FAILED,
                    architectures: Vec::new(),
                })
                .collect(),
            _ => self.inner.tile_entries(),
        }
    }

    /// `CapabilityQueryFails` では空の集合を返す。
    fn instance_flags_supported(&self) -> InstanceFlags {
        match &self.script {
            FaultScript::CapabilityQueryFails => InstanceFlags::empty(),
            _ => self.inner.instance_flags_supported(),
        }
    }
}

/// 口は内側へそのまま渡す。内側が既定の実装の口では、その `Err` がそのまま返る。
impl<D: FaultHooks> FaultHooks for FaultInjecting<D> {
    fn simulate_device_lost(&self, reason: DeviceLostReason) -> Result<(), ContractError> {
        self.inner.simulate_device_lost(reason)
    }

    fn arm_gate(&self) -> Result<(), ContractError> {
        self.inner.arm_gate()
    }

    fn open_gate(&self) -> Result<(), ContractError> {
        self.inner.open_gate()
    }

    fn simulate_runtime_error(&self, detail: String) -> Result<(), ContractError> {
        self.inner.simulate_runtime_error(detail)
    }

    fn simulate_validation_report(&self, detail: String) -> Result<(), ContractError> {
        self.inner.simulate_validation_report(detail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability_entries::{CapabilityElement, CapabilityEntry, NumericType};
    use crate::limit_value::LimitValue;
    use std::cell::Cell;

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: 0,
        max_dispatch_dims: [0, 0, 0],
        max_texture_size: 0,
    };

    const OPEN: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::S2,
        unsupported_reason: None,
        evidence: None,
    };
    const KEY: FeatureId = FeatureId("k");
    const OTHER: FeatureId = FeatureId("o");

    /// `query_entries` の呼ばれた回数を数え、要素のある値を返す内側。
    struct Counting(Cell<u32>);

    fn row() -> CapabilityEntries {
        let entry = CapabilityEntry {
            element: CapabilityElement::Numeric {
                numeric: NumericType::Float32,
                usage: None,
            },
            query: OPEN,
        };
        CapabilityEntries::new(OPEN, vec![entry]).unwrap()
    }

    impl Capabilities for Counting {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            CapabilityLevel::S2
        }
        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
        fn query_entries(&self, _: FeatureId) -> CapabilityEntries {
            self.0.set(self.0.get() + 1);
            row()
        }
    }

    fn wrap(script: FaultScript) -> FaultInjecting<Counting> {
        FaultInjecting::new(Counting(Cell::new(0)), script)
    }

    #[test]
    fn query_entries_follows_script() {
        let fails = wrap(FaultScript::CapabilityQueryFails);
        assert_eq!(
            fails.query_entries(KEY),
            CapabilityEntries::capture_failed()
        );
        assert_eq!(fails.inner.0.get(), 0);

        let insufficient = wrap(FaultScript::CapabilityInsufficient {
            feature: KEY,
            required: CapabilityLevel::S2,
        });
        let v = insufficient.query_entries(KEY);
        assert_eq!(v.key_query().level, CapabilityLevel::Unsupported);
        assert_eq!(
            v.key_query().unsupported_reason,
            Some(UnsupportedReason::NotSupported)
        );
        assert!(v.entries().is_empty());
        assert_eq!(insufficient.inner.0.get(), 0);

        let good = wrap(FaultScript::CapabilityOverride {
            feature: KEY,
            query: OPEN,
        });
        let v = good.query_entries(KEY);
        assert_eq!(v.key_query(), OPEN);
        assert!(v.entries().is_empty());
        let bad = wrap(FaultScript::CapabilityOverride {
            feature: KEY,
            query: CapabilityQuery {
                level: CapabilityLevel::Unsupported,
                unsupported_reason: None,
                evidence: None,
            },
        });
        assert_eq!(bad.query_entries(KEY), CapabilityEntries::capture_failed());
        assert_eq!(good.inner.0.get() + bad.inner.0.get(), 0);

        assert_eq!(insufficient.query_entries(OTHER), row());
        assert_eq!(wrap(FaultScript::PassThrough).query_entries(KEY), row());
        let pass = wrap(FaultScript::PassThrough);
        let _ = pass.query_entries(KEY);
        assert_eq!(pass.inner.0.get(), 1);
    }

    /// `query_value` の呼ばれた回数を数え、値を持つ組を返す内側。
    struct ValueCounting(Cell<u32>);

    fn value_row() -> LimitValueQuery {
        LimitValueQuery::with_value(CapabilityLevel::S2, None, LimitValue::Integer(7)).unwrap()
    }

    impl Capabilities for ValueCounting {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            CapabilityLevel::S2
        }
        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
        fn query_value(&self, _: ValueKey) -> LimitValueQuery {
            self.0.set(self.0.get() + 1);
            value_row()
        }
    }

    fn wrap_value(script: FaultScript) -> FaultInjecting<ValueCounting> {
        FaultInjecting::new(ValueCounting(Cell::new(0)), script)
    }

    #[test]
    fn query_value_follows_script() {
        let vk = ValueKey("k");
        let fails = wrap_value(FaultScript::CapabilityQueryFails);
        assert_eq!(fails.query_value(vk), LimitValueQuery::capture_failed());
        assert_eq!(fails.inner.0.get(), 0);

        let insufficient = wrap_value(FaultScript::CapabilityInsufficient {
            feature: KEY,
            required: CapabilityLevel::S2,
        });
        assert_eq!(
            insufficient.query_value(vk),
            LimitValueQuery::unsupported(UnsupportedReason::NotSupported, None)
        );
        assert_eq!(insufficient.inner.0.get(), 0);

        let over = wrap_value(FaultScript::CapabilityOverride {
            feature: KEY,
            query: OPEN,
        });
        assert_eq!(over.query_value(vk), LimitValueQuery::capture_failed());
        assert_eq!(over.inner.0.get(), 0);

        assert_eq!(
            wrap_value(FaultScript::PassThrough).query_value(vk),
            value_row()
        );
        assert_eq!(insufficient.query_value(ValueKey("o")), value_row());
        assert_eq!(insufficient.inner.0.get(), 1);
        let pass = wrap_value(FaultScript::PassThrough);
        let _ = pass.query_value(vk);
        assert_eq!(pass.inner.0.get(), 1);
    }

    #[test]
    fn query_value_override_levels() {
        let vk = ValueKey("k");
        let unsupported = CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            evidence: None,
        };
        let a = wrap_value(FaultScript::CapabilityOverride {
            feature: KEY,
            query: unsupported,
        });
        assert_eq!(a.query_value(vk).query(), unsupported);
        let b = wrap_value(FaultScript::CapabilityOverride {
            feature: KEY,
            query: OPEN,
        });
        assert_eq!(b.query_value(vk), LimitValueQuery::capture_failed());
        assert_eq!(a.inner.0.get() + b.inner.0.get(), 0);
    }
}
