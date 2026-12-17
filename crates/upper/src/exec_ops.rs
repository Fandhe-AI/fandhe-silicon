//! 上の層の下-2 の窓口（`lib.rs` から `pub use` される）。
//!
//! 下-2 の `Exec` を 1 つ持つ。作る関数は `UpperDevice` にある。
//! 操作の入口と経路の問合せは、同名の下-2 の関数を 1 回呼び、引数と結果をそのまま渡す。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_exec::{
    AtomicAddOperands, Exec, F16FmaOperands, OpId, OptIn, Outcome, RouteReport,
    SubgroupSumF32Operands, SubgroupSumU32Operands,
};

/// 下-2 の `Exec` を 1 つ持つ窓口。既定の opt-in は作るときに決まり、変える関数は無い。
///
/// f32 の非正規化数の判定は値ごとに保持されるので、1 つ作って使い回す。
///
/// ```
/// use fandhe_silicon_core::device::Device;
/// use fandhe_silicon_upper::UpperDevice;
///
/// fn probe(dev: &dyn Device) {
///     let _ = UpperDevice::new(dev).exec().default_opt_in();
/// }
/// ```
pub struct UpperExec<'d> {
    inner: Exec<'d>,
}

impl<'d> UpperExec<'d> {
    /// `inner` を所有で包む。
    pub(crate) fn from_exec(inner: Exec<'d>) -> Self {
        Self { inner }
    }

    /// 作るときに決めた既定の opt-in を返す。
    pub fn default_opt_in(&self) -> OptIn {
        self.inner.default_opt_in()
    }

    /// 下-2 の `query_route` を 1 回呼び、結果を値のまま返す。
    pub fn query_route(
        &self,
        op: OpId,
        opt_in: Option<OptIn>,
    ) -> Result<RouteReport, ContractError> {
        self.inner.query_route(op, opt_in)
    }

    /// 下-2 の `f16_fma` を 1 回呼び、結果を値のまま返す。
    pub fn f16_fma(
        &self,
        opt_in: Option<OptIn>,
        n: u64,
        operands: F16FmaOperands<'_>,
    ) -> Result<Outcome, ContractError> {
        self.inner.f16_fma(opt_in, n, operands)
    }

    /// 下-2 の `subgroup_sum_u32` を 1 回呼び、結果を値のまま返す。
    pub fn subgroup_sum_u32(
        &self,
        opt_in: Option<OptIn>,
        n: u64,
        operands: SubgroupSumU32Operands<'_>,
    ) -> Result<Outcome, ContractError> {
        self.inner.subgroup_sum_u32(opt_in, n, operands)
    }

    /// 下-2 の `subgroup_sum_f32` を 1 回呼び、結果を値のまま返す。
    pub fn subgroup_sum_f32(
        &self,
        opt_in: Option<OptIn>,
        n: u64,
        operands: SubgroupSumF32Operands<'_>,
    ) -> Result<Outcome, ContractError> {
        self.inner.subgroup_sum_f32(opt_in, n, operands)
    }

    /// 下-2 の `atomic_add` を 1 回呼び、結果を値のまま返す。
    pub fn atomic_add(
        &self,
        opt_in: Option<OptIn>,
        n: u64,
        m: u64,
        operands: AtomicAddOperands<'_>,
    ) -> Result<Outcome, ContractError> {
        self.inner.atomic_add(opt_in, n, m, operands)
    }

    /// 下-2 の `external_interop_shared_memory` を 1 回呼び、結果を値のまま返す。
    pub fn external_interop_shared_memory(
        &self,
        opt_in: Option<OptIn>,
    ) -> Result<Outcome, ContractError> {
        self.inner.external_interop_shared_memory(opt_in)
    }

    /// 下-2 の `hardware_ray_tracing` を 1 回呼び、結果を値のまま返す。
    pub fn hardware_ray_tracing(&self, opt_in: Option<OptIn>) -> Result<Outcome, ContractError> {
        self.inner.hardware_ray_tracing(opt_in)
    }

    /// 下-2 の `unified_memory_sharing` を 1 回呼び、結果を値のまま返す。
    pub fn unified_memory_sharing(&self, opt_in: Option<OptIn>) -> Result<Outcome, ContractError> {
        self.inner.unified_memory_sharing(opt_in)
    }
}
