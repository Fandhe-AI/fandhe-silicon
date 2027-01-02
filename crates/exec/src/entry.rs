//! 下-2 の値 [`Exec`] と、その 7 つの入口。
//!
//! 7 つの入口とは別に、計算の経路を持たない 2 つの入口 `integer_dot_product`・`atomic_outside_add` がある。
//! どちらも能力・`opt_in`・device の状態によらず `Ok(Outcome::Unavailable { .. })` を返す（TASK-927）。
//!
//! 上の層や利用側が device を借りて [`Exec`] を作り、入口を呼ぶ。4 つの入口は
//! 能力を問い合わせて経路の届き方を決め（`select` の関数）、経路なしなら報告つきの
//! `Ok(Outcome::Unavailable { .. })` を返す。経路が `Route::Cpu` なら host で計算して出力の列に書き、
//! `Ok(Outcome::Ran { .. })` を返す。device の形（feature `native-blocking-wait`）の列は、
//! buffer を読み出して計算し、書き戻す（`device_cpu` の関数。TASK-260）。
//! 経路が `Route::Native`・`Route::GpuEmulated` の列は、feature `native-blocking-wait` で device が
//! `native_kernels()` を持てば、device のカーネルで計算する（`device_gpu` の関数。TASK-933）。
//! それ以外で経路が決まった呼び出しは `Err(ContractError::Unsupported { .. })` を返す。
//! `external_interop_shared_memory`・`hardware_ray_tracing`・`unified_memory_sharing` の 3 つの入口は、能力を問い合わせず
//! `Ok(Outcome::Unavailable { .. })` を返す（TASK-926）。
//! 4 つの入口は最初に要素数と出力の数を検査し（`length` の関数。`docs/spec/05-tasks.md` の TASK-924）、
//! 不正なら能力を問い合わせず `Err(ContractError::InvalidArgument(..))` を返す。
//! 4 つの入口は host の形の列の長さも照らす。
//! `Exec::query_route` は 4 つの入口と同じ選び方で、入口を呼ぶ前に経路の報告を返す。
//! 2 つの問い合わせは、`Device::lost_generation` が `Some` の device には `DeviceLost` を返す。入口はこの照らしを持たない。
//! 小さな行列積の 2 つの入口 `small_matmul_f32`・`small_matmul_f16` は、m・k・n と host の列の長さを検査する（TASK-2171）。
//! 経路が `Route::Cpu` で host の形なら計算して `Ok(Outcome::Ran { .. })` を返し、
//! それ以外で経路が決まった呼び出しは `Err(ContractError::Unsupported { .. })` を返す（TASK-2174）。
//! `Exec::query_route_small_matmul` は m・k・n を受けて、この 2 つの入口を呼ぶ前に経路の報告を返す（同 TASK-2171）。
//! 下-1 の `memory()` を呼ぶのは 4 つの入口の device の形で経路が `Route::Cpu` のときと、下の 2 つの場合だけで、
//! それ以外では下-1 の投入と buffer の確保・解放を呼ばない。どちらも feature `native-blocking-wait` で
//! device が `native_kernels()` を持つときに限る。f32 の 2 操作の `Route::Native`・`Route::GpuEmulated` の判定が
//! core の `run_f32_probe` を通して確保・投入・読み出し・解放を行う（TASK-1347）。
//! 4 つの入口の同じ 2 経路が、確保・書き込み・投入・読み出し・解放を行う（TASK-933。device の形が確保するのは印だけ）。

use crate::denormal::HeldJudgments;
use crate::length::{check_host_len, check_lengths, check_matmul_lengths};
use crate::operands::{
    AtomicAddOperands, F16FmaOperands, SmallMatmulF16Operands, SmallMatmulF32Operands,
    SubgroupSumF32Operands, SubgroupSumU32Operands,
};
use crate::opt_in::OptIn;
use crate::report::{F32DenormalBehavior, Outcome, RouteReport};
use crate::route::{OpId, Route, UnavailableReason};
use crate::select::{
    DenormalJudgment, build_report, effective_opt_in, select_route, selection_input,
};
use fandhe_silicon_core::capability::{BackendKind, FeatureId};
use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::feature_key::{
    FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX, FEATURE_SHADER_F16, FEATURE_SHADER_FLOAT32_ATOMIC,
    FEATURE_SUBGROUP,
};

/// atomic の加算の試しの実行の出力の要素数。
#[cfg(feature = "native-blocking-wait")]
const ATOMIC_PROBE_OUTPUTS: u64 = 3;

/// 試しの実行を core の関数へつなぐための要求。f32 の 2 操作の `Native`・`GpuEmulated` 以外は `None`。
#[cfg(feature = "native-blocking-wait")]
fn native_probe_request(
    op: OpId,
    route: Route,
) -> Option<fandhe_silicon_core::native_kernel::NativeKernelRequest> {
    use fandhe_silicon_core::native_kernel::{
        NativeKernelOp, NativeKernelRequest, NativeKernelRoute,
    };
    let route = match route {
        Route::Native => NativeKernelRoute::Native,
        Route::GpuEmulated => NativeKernelRoute::GpuEmulated,
        _ => return None,
    };
    let (op, m) = match op {
        OpId::SubgroupSumF32 => (NativeKernelOp::SubgroupSumF32, None),
        OpId::AtomicAdd => (NativeKernelOp::AtomicAdd, Some(ATOMIC_PROBE_OUTPUTS)),
        _ => return None,
    };
    Some(NativeKernelRequest {
        op,
        route,
        n: crate::denormal::INPUT_LEN as u64,
        m,
    })
}

/// 行列積の k・n を `usize` にする。入らなければ、列に触れる前に `InvalidArgument` を返す。
fn matmul_inner_dims(k: u64, n: u64) -> Result<(usize, usize), ContractError> {
    match (usize::try_from(k), usize::try_from(n)) {
        (Ok(k), Ok(n)) => Ok((k, n)),
        _ => Err(ContractError::InvalidArgument(
            "matrix dimension does not fit in usize".to_string(),
        )),
    }
}

/// 操作に対応する機能の問合せの鍵。能力を問い合わせない操作は、固定の報告に載せる理由を `Err` で返す。
fn feature_of(op: OpId) -> Result<FeatureId, UnavailableReason> {
    match op {
        OpId::F16Fma => Ok(FEATURE_SHADER_F16),
        OpId::SubgroupSumU32 | OpId::SubgroupSumF32 => Ok(FEATURE_SUBGROUP),
        OpId::AtomicAdd => Ok(FEATURE_SHADER_FLOAT32_ATOMIC),
        OpId::SmallMatmulF32 | OpId::SmallMatmulF16 => Ok(FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX),
        OpId::IntegerDotProduct | OpId::AtomicOutsideAdd => {
            Err(UnavailableReason::OutsideVocabulary)
        }
        OpId::ExternalInteropSharedMemory
        | OpId::HardwareRayTracing
        | OpId::UnifiedMemorySharing => Err(UnavailableReason::SemanticsNotPreservable),
    }
}

/// 計算の経路を持たない操作の報告。能力・印・device の状態によらず同じ値になる。
fn no_route_report(op: OpId, reason: UnavailableReason) -> RouteReport {
    let reason = Some(reason);
    RouteReport {
        op,
        route: None,
        native_reason: reason,
        fallback_reason: reason,
        observed_level: None,
        f32_denormal: None,
    }
}

/// 報告の `f32_denormal` がある場合に限り、`Cuda`・`AtomicAdd`・`Native` の組へ `documented` を入れる。
///
/// 判定・経路の選び方・`behavior` には使わず、組み立てた報告の最後に当てる。
fn with_documented(mut report: RouteReport, backend: BackendKind) -> RouteReport {
    let documented = match (backend, report.op, report.route) {
        (BackendKind::Cuda, OpId::AtomicAdd, Some(Route::Native)) => {
            Some(F32DenormalBehavior::FlushToZero)
        }
        _ => None,
    };
    if let Some(d) = report.f32_denormal.as_mut() {
        d.documented = documented;
    }
    report
}

/// device を借りて既定の opt-in の印を持つ下-2 の値。FB-14。
///
/// 既定の印は作るときに決まり、作った後に変える関数は無い。入口の `opt_in` に
/// `Some` を渡すと、その呼び出しだけ既定を丸ごと置き換える。
///
/// 入口は列の型として [`F16FmaOperands`] などだけを受け、シェーダーや成果物は渡せない。
///
/// ```
/// use fandhe_silicon_exec::{Exec, F16FmaOperands};
///
/// fn f(exec: &Exec<'_>, operands: F16FmaOperands<'_>) {
///     let _ = exec.f16_fma(None, 1, operands);
/// }
/// ```
///
/// ```compile_fail,E0308
/// use fandhe_silicon_exec::Exec;
///
/// fn f(exec: &Exec<'_>, operands: fandhe_silicon_core::execution::PipelineInput<'_>) {
///     let _ = exec.f16_fma(None, 1, operands);
/// }
/// ```
pub struct Exec<'d> {
    device: &'d dyn Device,
    default_opt_in: OptIn,
    /// (操作, 経路) ごとの f32 の非正規化数の判定の保持。
    held: HeldJudgments,
    /// 試験が差す模擬の runner。製品のビルドには無い。
    #[cfg(test)]
    runner: Option<crate::denormal::ProbeRunner<'d>>,
    /// 操作ごとの試験用の印。
    #[cfg(feature = "fault-injection")]
    ports: crate::hooks::Ports,
}

impl<'d> Exec<'d> {
    /// device と既定の印から作る。
    pub fn new(device: &'d dyn Device, default_opt_in: OptIn) -> Self {
        Self {
            device,
            default_opt_in,
            held: HeldJudgments::default(),
            #[cfg(test)]
            runner: None,
            #[cfg(feature = "fault-injection")]
            ports: crate::hooks::Ports::default(),
        }
    }

    /// 試験用: 試しの実行に使う模擬の runner を差した `Exec` を返す。
    #[cfg(test)]
    #[must_use]
    pub(crate) fn with_probe(self, runner: crate::denormal::ProbeRunner<'d>) -> Self {
        Self {
            runner: Some(runner),
            ..self
        }
    }

    /// 既定の印を `OptIn::default()`（どちらも許さない）にして作る。
    pub fn deny_by_default(device: &'d dyn Device) -> Self {
        Self::new(device, OptIn::default())
    }

    /// `op` で `Native` を候補に入れない `Exec` を返す。
    ///
    /// 指定した操作では能力の段階を見ず、報告の `native_reason` が
    /// `UnavailableReason::ForcedUnsupported` になる。`query_ex` は今までどおり 1 回呼び、
    /// 報告の `observed_level` はその値のまま。`GpuEmulated`・`Cpu` は効く印が許すときだけ候補に入る。
    /// 小さな行列積は `OpId::SmallMatmulF32` と `OpId::SmallMatmulF16` を別々に指定し、片方の指定はもう片方の報告を変えない。
    /// 計算の経路を持たない 2 つの操作と、3 つの入口の識別子を渡しても報告は変わらない（理由は `ForcedUnsupported` にならない）。
    /// 指定していない操作・3 つの入口・既定の印は変わらない。何度呼んでも指定は足し合わさる。
    #[cfg(feature = "fault-injection")]
    #[must_use]
    pub fn force_unsupported(self, op: OpId) -> Self {
        Self {
            ports: self.ports.with_forced(op),
            ..self
        }
    }

    /// (`op`, `route`) の f32 の非正規化数の判定を `judgment` に差し込んだ `Exec` を返す。
    ///
    /// 差し込みのある組では、経路の選び方が求める判定がその値になり、その値で経路が決まった報告の
    /// `f32_denormal` の `basis` が `F32DenormalBasis::Injected` になる。差し込みの無い組は
    /// 今までどおり入口の判定を使う。同じ組で呼び直すと後の値が効く。
    /// 判定を求めない操作（`F16Fma`・`SubgroupSumU32`）と計算の経路を持たない 2 つの操作、3 つの入口の識別子、小さな行列積の 2 つの識別子では報告が変わらない。
    /// `force_unsupported` で指定した操作では `Native` に差し込んでも `Native` は選ばれない。
    /// 3 つの入口・既定の印・`query_ex` を呼ぶ回数（1 回）は変わらない。
    #[cfg(feature = "fault-injection")]
    #[must_use]
    pub fn inject_denormal(
        self,
        op: OpId,
        route: Route,
        judgment: crate::report::DenormalInjection,
    ) -> Self {
        Self {
            ports: self.ports.with_injected(op, route, judgment),
            ..self
        }
    }

    /// 作るときに決めた既定の印を返す。
    pub fn default_opt_in(&self) -> OptIn {
        self.default_opt_in
    }

    /// 効く印・`query_ex` の 1 回・選び方・報告の組み立てを通す、4 つの入口と `query_route` の共通の処理。
    ///
    /// 経路の選び方が判定を求めたとき、(操作, 経路) の保持があればそれを使い、無ければ試しの実行を
    /// 1 回流して判定を保持する。(`OpId::SubgroupSumF32`, `Route::Cpu`)・(`OpId::AtomicAdd`, `Route::Cpu`)・(`OpId::SmallMatmulF32`, `Route::Cpu`) 以外の組で、runner も `native_kernels()` も無く試しの実行が `Err` を返すときは `name` の `Unsupported` を返す。
    /// `run_f32_probe` の `Err` はそのまま返す。いずれも保持しない。その `Err` は選び方を中断してそのまま返る。
    /// `OpId::SmallMatmulF32` の `Route::Cpu` は判定を CPU で計算する。ほかの経路は `name` の `Unsupported` を返す（保持しない）。
    fn route_report(
        &self,
        op: OpId,
        opt_in: Option<OptIn>,
        name: &'static str,
    ) -> Result<RouteReport, ContractError> {
        let feature = match feature_of(op) {
            Ok(feature) => feature,
            Err(reason) => return Ok(no_route_report(op, reason)),
        };
        let judge = |route: Route| -> Result<DenormalJudgment, ContractError> {
            self.held
                .judge(op, route, |input| self.probe(op, route, input, name))
        };
        let effective = effective_opt_in(self.default_opt_in, opt_in);
        let query = self.device.query_ex(feature);
        let input = selection_input(op, effective, query);
        #[cfg(feature = "fault-injection")]
        let input = crate::select::SelectionInput {
            forced: self.ports.is_forced(op),
            ..input
        };
        // 差し込みのある組ではその値を返し、無い組は呼び手の判定の関数へ渡す。
        #[cfg(feature = "fault-injection")]
        let judge = {
            let ports = self.ports;
            move |route: Route| match ports.injected(op, route) {
                Some(j) => Ok(crate::hooks::judgment_of(j)),
                None => judge(route),
            }
        };
        let output = select_route(&input, judge)?;
        let report = build_report(&input, &output);
        #[cfg(feature = "fault-injection")]
        let report = self.ports.mark_injected_basis(report);
        Ok(with_documented(report, self.device.backend()))
    }

    /// `op` が経路を持つ操作で、device がロストへ移った後なら、その世代の `DeviceLost` を返す。2 つの問い合わせが呼ぶ。
    ///
    /// `Device::lost_generation` だけを読む。入口は呼ばない。
    fn check_query_device(&self, op: OpId) -> Result<(), ContractError> {
        if feature_of(op).is_ok()
            && let Some(generation) = self.device.lost_generation()
        {
            return Err(ContractError::DeviceLost { generation });
        }
        Ok(())
    }

    /// 入口を呼ぶ前に、同じ選び方で経路の報告を返す。FB-24。
    ///
    /// `Device::lost_generation` が `None` の間は、同じ device の値・同じ操作・同じ `opt_in` で入口を呼んだときと同じ報告を返す
    /// （入口が `Ok(Outcome::Unavailable { report })` か `Ok(Outcome::Ran { report })` を返す呼び出しでは `report` と等しい）。
    /// 経路が `None` の報告も、経路がある報告も `Ok`。
    /// `OpId::IntegerDotProduct`・`OpId::AtomicOutsideAdd` と `SEMANTICS_NOT_PRESERVABLE` の 3 つの値は `query_ex` を呼ばず、`opt_in` によらない同じ報告を `Ok` で返す。
    /// `OpId::SubgroupSumF32`・`OpId::AtomicAdd` の `Route::Native`・`Route::GpuEmulated` で、差し込みの無い経路に届く呼び出しは
    /// `Err(ContractError::Unsupported { op: "query_route", backend })` を返す
    /// （`backend` は `Device::backend()` の値）。ただし feature `native-blocking-wait` で device が `native_kernels()` を持つときは、
    /// 判定のために `run_f32_probe` を 1 回呼び、読み戻した値で判定する。その `Err`（`DeviceLost`、`run` の
    /// `Unsupported { op: <操作名> }` など）はそのまま返り、保持しない。
    /// `OpId::SubgroupSumF32`・`OpId::AtomicAdd` の `Route::Cpu` は判定を CPU で計算し、`f32_denormal` が
    /// `behavior: Preserve`・`basis: Observed` の報告を返す。
    /// `query_ex` を 1 回だけ呼ぶ。上の `run_f32_probe` による試しの実行を除き、下-1 の投入・確保・読み出しを呼ばない。
    /// `OpId::SmallMatmulF32`・`OpId::SmallMatmulF16` は `query_ex` を呼ばず `Err(ContractError::InvalidArgument(..))` を返す。
    ///
    /// `Device::lost_generation` が `Some(generation)` なら、経路を持つ操作には `query_ex` も試しの実行も呼ばず
    /// `Err(ContractError::DeviceLost { generation })` を返す。覚えた判定があっても同じ。経路を持たない 5 つの操作は
    /// 上のとおり `Ok`。`None` はロストと分かっていないことを表すだけで、device がまだ見つけていないロストは分からない。
    /// 入口はこの照らしを持たないので、ロストの device では入口が `Ok` を返し、問い合わせと答えが違うことがある。
    pub fn query_route(
        &self,
        op: OpId,
        opt_in: Option<OptIn>,
    ) -> Result<RouteReport, ContractError> {
        if op.is_small_matmul() {
            return Err(ContractError::InvalidArgument(
                "small matrix multiply needs matrix dimensions".to_string(),
            ));
        }
        self.check_query_device(op)?;
        self.route_report(op, opt_in, "query_route")
    }

    /// 小さな行列積の入口を呼ぶ前に、同じ選び方で経路の報告を返す。
    ///
    /// `Device::lost_generation` が `None` の間は、同じ値の `Exec`・同じ操作・同じ `opt_in`・同じ m・k・n で
    /// `small_matmul_f32`・`small_matmul_f16` が `Ok(Outcome::Unavailable { report })` を返すときの `report` と等しい。
    /// `Some(generation)` なら、下の引数の検査の後で、`query_ex` も判定の計算もせず
    /// `Err(ContractError::DeviceLost { generation })` を返す。入口はこの照らしを持たない。
    /// `op` が `OpId::SmallMatmulF32`・`OpId::SmallMatmulF16` 以外のとき、または m・k・n が入口と同じ検査
    /// （0・要素数とバイト数のあふれ・`max_buffer_bytes` の超過）に当たるときは、`query_ex` を呼ばず
    /// `Err(ContractError::InvalidArgument(..))` を返す。host の列の長さは受けないので照らさない。
    /// 検査を通れば `query_ex` を 1 回だけ呼び、下-1 の投入・確保・読み出しを呼ばない。
    /// `OpId::SmallMatmulF16` は経路が決まった報告も `Ok` で返す（入口は host の形の `Route::Cpu` だけ計算する）。
    /// `OpId::SmallMatmulF32` は `Route::Cpu` の判定を CPU で計算し、`f32_denormal` が
    /// `behavior: Preserve`・`basis: Observed` の報告を `Ok` で返す（入口が `Ran` を返すときの `report` と等しい）。
    /// `Route::GpuEmulated` に届くときは `Err(ContractError::Unsupported { op: "query_route_small_matmul", backend })` を返す。
    pub fn query_route_small_matmul(
        &self,
        op: OpId,
        opt_in: Option<OptIn>,
        m: u64,
        k: u64,
        n: u64,
    ) -> Result<RouteReport, ContractError> {
        check_matmul_lengths(op, m, k, n, self.device.limits().max_buffer_bytes)?;
        self.check_query_device(op)?;
        self.route_report(op, opt_in, "query_route_small_matmul")
    }

    /// 試しの実行を 1 回流して 3 つの出力を返す。runner を差した試験のビルドではそれを呼ぶ。
    /// feature `native-blocking-wait` で device が `native_kernels()` を持つとき、f32 の 2 操作の `Native`・`GpuEmulated` は
    /// `run_f32_probe` の出力を返し、その `Err` はそのまま返す。
    /// runner も `native_kernels()` も無ければ、(`OpId::SubgroupSumF32`, `Route::Cpu`) は入力を CPU の経路の f32 の総和の関数で、
    /// (`OpId::AtomicAdd`, `Route::Cpu`) は CPU の経路の atomic の加算の関数で、
    /// (`OpId::SmallMatmulF32`, `Route::Cpu`) は入力を 3 行 256 列の a・全部 1.0 の 256 行 1 列の b とみなした
    /// CPU の経路の行列積の関数で計算した 3 つの出力を返し、ほかの組は `name` の `Unsupported` を返す。
    fn probe(
        &self,
        op: OpId,
        route: Route,
        input: &crate::denormal::ProbeInput,
        name: &'static str,
    ) -> Result<[f32; 3], ContractError> {
        #[cfg(test)]
        if let Some(runner) = self.runner {
            return runner(op, route, input);
        }
        #[cfg(feature = "native-blocking-wait")]
        if let Some(request) = native_probe_request(op, route)
            && self.device.native_kernels().is_some()
        {
            let values =
                fandhe_silicon_core::native_kernel::run_f32_probe(self.device, &request, input)?;
            return <[f32; 3]>::try_from(values.as_slice()).map_err(|_| {
                ContractError::InvalidArgument("probe output length is not 3".to_string())
            });
        }
        match (op, route) {
            (OpId::SubgroupSumF32, Route::Cpu) => {
                let mut out = [0.0f32; 3];
                crate::cpu::subgroup_sum_f32(input, &mut out);
                Ok(out)
            }
            (OpId::AtomicAdd, Route::Cpu) => {
                let mut out = [0.0f32; 3];
                crate::cpu::atomic_add(input, &mut out);
                Ok(out)
            }
            (OpId::SmallMatmulF32, Route::Cpu) => {
                let b = [1.0f32; crate::denormal::BLOCK_LEN];
                let mut out = [0.0f32; 3];
                crate::cpu::small_matmul_f32(input, &b, crate::denormal::BLOCK_LEN, 1, &mut out);
                Ok(out)
            }
            _ => Err(self.unsupported(name)),
        }
    }

    fn unsupported(&self, op: &'static str) -> ContractError {
        ContractError::Unsupported {
            op,
            backend: self.device.backend(),
        }
    }

    /// f16 の融合積和。最初に `n` を検査し、`n` が 0、`n` × 2 が `u64` であふれる、
    /// device の `max_buffer_bytes` を超える、のどれかなら `Err(ContractError::InvalidArgument(..))` を返し
    /// 能力を問い合わせない。host の形で `a`・`b`・`c`・`out` の長さのどれかが `n` と違うときも同じ。
    /// 経路が `Route::Cpu` なら、要素ごとに f16 を f32 に広げて融合積和をとり f16 へ 1 回丸めた値を `out` に書き、
    /// `Ok(Outcome::Ran { report })` を返す。host の形では `memory()`・`queue()` を呼ばない。
    /// 経路が無ければ `Ok(Outcome::Unavailable { report })` を返し、列の中身は読まず出力に書かない。
    ///
    /// host の形で経路が `Route::Native`・`Route::GpuEmulated` のときは、feature `native-blocking-wait` で device が
    /// `native_kernels()` を持てば、入力・出力・印の buffer を確保して書き、`run` を 1 回呼び、完了の後に読み戻して
    /// `Ok(Outcome::Ran { report })` を返す。`out` に書くのは読み戻しと印の照らしが全部終わった後の 1 回だけで、
    /// `Err` のときは `out` を変えない。確保した buffer は成否によらず解放する。
    /// `n` が奇数のときは、確保と転送の長さを 4 の倍数へ切り上げ、余りは 0 にする（`run` に渡す `n` はそのまま）。
    /// 下-1 の `Err` はそのまま返し、ほかの経路でやり直さない
    /// （投入を断る門のある背後実装では `Unsupported { op: "submit", .. }`）。
    /// 印に経路の値が無ければ `Err(ContractError::BackendFailure { op: "f16_fma", .. })`、読み戻しの長さが違えば
    /// `op` が `"download_blocking"` の `BackendFailure` を返す。
    /// それ以外の経路が決まった呼び出し（`native_kernels()` を持たない device、feature の無いビルド）は
    /// `Err(ContractError::Unsupported { op: "f16_fma", .. })` を返す。
    ///
    /// device の形（feature `native-blocking-wait`）で経路が `Route::Native`・`Route::GpuEmulated` のときは、device が
    /// `native_kernels()` を持てば、印の buffer だけを確保し、渡された buffer をそのまま `run` に渡して 1 回走らせる。
    /// 入力と出力は host へ写さない。buffer の持ち主・用途・長さ・重なりは下-1 が照らし、その `Err` をそのまま返す。
    /// 下-1 のほかの `Err` もそのまま返し、ほかの経路でやり直さない
    /// （投入を断る門のある背後実装では `Unsupported { op: "submit", .. }`）。
    /// 印に経路の値が無ければ `op` が `"f16_fma"` の `BackendFailure` を返す。印の buffer は成否によらず解放する。
    /// `run` が始まった後の失敗では、`out` の中身を約束しない。投入の前に断られたときは変わらない。
    /// 転送をしないので `n` が奇数でもそのまま `run` に渡る。経路が `Route::Cpu` の device の形は、転送の長さを
    /// 4 の倍数に限る device では、同じ奇数の `n` が最初の読み出しで断られる。
    ///
    /// device の形（feature `native-blocking-wait`）で経路が `Route::Cpu` のときは、`a`・`b`・`c` の先頭 `n` × 2 バイトを
    /// device の `download_blocking` で読み、host で計算し、`out` の先頭 `n` × 2 バイトへ `upload` で 1 回書いてから戻る。
    /// 要素はリトルエンディアンで、`out` の残りは変えない。`queue()` は呼ばない。
    /// buffer の持ち主・用途・範囲と、投入が使っている buffer を受けるかは、device の `download_blocking`・`upload` が決め、
    /// その `Err` をそのまま返す。
    /// 読み出しか host の列の確保が `Err` なら `out` に書かない。`upload` が `Err` を返したときの `out` の中身は、
    /// その device の `upload` に従う。
    pub fn f16_fma(
        &self,
        opt_in: Option<OptIn>,
        n: u64,
        operands: F16FmaOperands<'_>,
    ) -> Result<Outcome, ContractError> {
        check_lengths(OpId::F16Fma, n, None, self.device.limits().max_buffer_bytes)?;
        match &operands {
            F16FmaOperands::Host { a, b, c, out } => {
                for len in [a.len(), b.len(), c.len(), out.len()] {
                    check_host_len(len, n)?;
                }
            }
            #[cfg(feature = "native-blocking-wait")]
            F16FmaOperands::Device { .. } => {}
        }
        let report = self.route_report(OpId::F16Fma, opt_in, "f16_fma")?;
        match (report.route, operands) {
            (None, _) => Ok(Outcome::Unavailable { report }),
            (Some(Route::Cpu), F16FmaOperands::Host { a, b, c, out }) => {
                crate::cpu::f16_fma(a, b, c, out);
                Ok(Outcome::Ran { report })
            }
            #[cfg(feature = "native-blocking-wait")]
            (Some(Route::Cpu), F16FmaOperands::Device { a, b, c, out }) => {
                crate::device_cpu::f16_fma(self.device, n, [a, b, c], out)?;
                Ok(Outcome::Ran { report })
            }
            #[cfg(feature = "native-blocking-wait")]
            (Some(route), F16FmaOperands::Host { a, b, c, out }) => {
                crate::device_gpu::f16_fma_host(self.device, route, n, [a, b, c], out)?;
                Ok(Outcome::Ran { report })
            }
            #[cfg(feature = "native-blocking-wait")]
            (Some(route), F16FmaOperands::Device { a, b, c, out }) => {
                crate::device_gpu::f16_fma_device(self.device, route, n, [a, b, c], out)?;
                Ok(Outcome::Ran { report })
            }
            #[cfg(not(feature = "native-blocking-wait"))]
            (Some(_), _) => Err(self.unsupported("f16_fma")),
        }
    }

    /// u32 の subgroup 総和。最初に `n` を検査し、`n` が 0、`n` × 4 が `u64` であふれる、
    /// device の `max_buffer_bytes` を超える、のどれかなら `Err(ContractError::InvalidArgument(..))` を返し
    /// 能力を問い合わせない。host の形で `x` の長さが `n` と、`out` の長さが `n` を 256 で割って切り上げた数と違えば
    /// `Err(ContractError::InvalidArgument(..))` を返し能力を問い合わせない。device の形は buffer の長さをここでは照らさない。
    /// 経路が `Route::Cpu` なら、`x` を 256 要素ずつのブロックに分け、ブロックごとに添字の順に足した値
    /// （u32 は 2^32 を法として）を `out` に書き、`Ok(Outcome::Ran { report })` を返す。host の形では `memory()`・`queue()` を呼ばない。
    /// 経路が無ければ `Ok(Outcome::Unavailable { report })` を返し、列の中身は読まず出力に書かない。
    ///
    /// 経路が `Route::Native`・`Route::GpuEmulated` のときの host の形と device の形の動きと失敗の返し方は
    /// [`Exec::f16_fma`] と同じ（`op` はこの入口の名前 `"subgroup_sum_u32"`）。それ以外の経路が決まった呼び出しは
    /// `Err(ContractError::Unsupported { op: "subgroup_sum_u32", .. })` を返す。
    ///
    /// device の形（feature `native-blocking-wait`）で経路が `Route::Cpu` のときは、`x` の先頭 `n` × 4 バイトを
    /// device の `download_blocking` で読み、host で計算し、`out` の先頭へ、`n` を 256 で割って切り上げた数 × 4 バイトを
    /// `upload` で 1 回書いてから戻る。
    /// 要素はリトルエンディアンで、`out` の残りは変えない。`queue()` は呼ばない。
    /// buffer の持ち主・用途・範囲と、投入が使っている buffer を受けるかは、device の `download_blocking`・`upload` が決め、
    /// その `Err` をそのまま返す。
    /// 読み出しか host の列の確保が `Err` なら `out` に書かない。`upload` が `Err` を返したときの `out` の中身は、
    /// その device の `upload` に従う。
    pub fn subgroup_sum_u32(
        &self,
        opt_in: Option<OptIn>,
        n: u64,
        operands: SubgroupSumU32Operands<'_>,
    ) -> Result<Outcome, ContractError> {
        check_lengths(
            OpId::SubgroupSumU32,
            n,
            None,
            self.device.limits().max_buffer_bytes,
        )?;
        match &operands {
            SubgroupSumU32Operands::Host { x, out } => {
                check_host_len(x.len(), n)?;
                check_host_len(out.len(), crate::length::subgroup_output_len(n))?;
            }
            #[cfg(feature = "native-blocking-wait")]
            SubgroupSumU32Operands::Device { .. } => {}
        }
        let report = self.route_report(OpId::SubgroupSumU32, opt_in, "subgroup_sum_u32")?;
        match (report.route, operands) {
            (None, _) => Ok(Outcome::Unavailable { report }),
            (Some(Route::Cpu), SubgroupSumU32Operands::Host { x, out }) => {
                crate::cpu::subgroup_sum_u32(x, out);
                Ok(Outcome::Ran { report })
            }
            #[cfg(feature = "native-blocking-wait")]
            (Some(Route::Cpu), SubgroupSumU32Operands::Device { x, out }) => {
                crate::device_cpu::subgroup_sum_u32(self.device, n, x, out)?;
                Ok(Outcome::Ran { report })
            }
            #[cfg(feature = "native-blocking-wait")]
            (Some(route), SubgroupSumU32Operands::Host { x, out }) => {
                crate::device_gpu::subgroup_sum_u32_host(self.device, route, n, x, out)?;
                Ok(Outcome::Ran { report })
            }
            #[cfg(feature = "native-blocking-wait")]
            (Some(route), SubgroupSumU32Operands::Device { x, out }) => {
                crate::device_gpu::subgroup_sum_u32_device(self.device, route, n, x, out)?;
                Ok(Outcome::Ran { report })
            }
            #[cfg(not(feature = "native-blocking-wait"))]
            (Some(_), _) => Err(self.unsupported("subgroup_sum_u32")),
        }
    }

    /// f32 の subgroup 総和。最初に `n` を検査し、`n` が 0、`n` × 4 が `u64` であふれる、
    /// device の `max_buffer_bytes` を超える、のどれかなら `Err(ContractError::InvalidArgument(..))` を返し
    /// 能力を問い合わせない。host の形で `x` の長さが `n` と、`out` の長さが `n` を 256 で割って切り上げた数と違えば
    /// `Err(ContractError::InvalidArgument(..))` を返し能力を問い合わせない。device の形は buffer の長さをここでは照らさない。
    /// 経路が `Route::Cpu` なら、`x` を 256 要素ずつのブロックに分け、ブロックごとに添字の順に +0.0 から
    /// f32 で足した値を `out` に書き、`Ok(Outcome::Ran { report })` を返す。host の形では `memory()`・`queue()` を呼ばない。
    /// 経路が無ければ `Ok(Outcome::Unavailable { report })` を返し、列の中身は読まず出力に書かない。
    /// 経路の選び方が f32 の非正規化数の判定を求め、`Route::Native`・`Route::GpuEmulated` で差し込みの無い経路に届く呼び出しは、
    /// device が `native_kernels()` を持たないか feature `native-blocking-wait` が無ければ
    /// `Err(ContractError::Unsupported { op: "subgroup_sum_f32", .. })` を返し、出力に書かない。
    /// feature `native-blocking-wait` で device が `native_kernels()` を持つときは、判定のために `run_f32_probe` を 1 回呼ぶ。
    /// その `Err`（`DeviceLost` など）はそのまま返り、保持せず出力に書かない。
    /// 判定が `Unknown` になれば次候補の `Route::Cpu` へ進むか `Outcome::Unavailable` になる。
    /// 判定で `Route::Native`・`Route::GpuEmulated` に決まったときの host の形と device の形の本体の動きと失敗の返し方は
    /// [`Exec::f16_fma`] と同じ（`op` はこの入口の名前 `"subgroup_sum_f32"`）。それ以外の経路が決まった呼び出しは
    /// `Err(ContractError::Unsupported { op: "subgroup_sum_f32", .. })` を返す。
    /// `Route::Cpu` は判定を CPU で計算して本体に届く。
    ///
    /// device の形（feature `native-blocking-wait`）で経路が `Route::Cpu` のときは、`x` の先頭 `n` × 4 バイトを
    /// device の `download_blocking` で読み、host で計算し、`out` の先頭へ、`n` を 256 で割って切り上げた数 × 4 バイトを
    /// `upload` で 1 回書いてから戻る。
    /// 要素はリトルエンディアンで、`out` の残りは変えない。`queue()` は呼ばない。
    /// buffer の持ち主・用途・範囲と、投入が使っている buffer を受けるかは、device の `download_blocking`・`upload` が決め、
    /// その `Err` をそのまま返す。
    /// 読み出しか host の列の確保が `Err` なら `out` に書かない。`upload` が `Err` を返したときの `out` の中身は、
    /// その device の `upload` に従う。
    pub fn subgroup_sum_f32(
        &self,
        opt_in: Option<OptIn>,
        n: u64,
        operands: SubgroupSumF32Operands<'_>,
    ) -> Result<Outcome, ContractError> {
        check_lengths(
            OpId::SubgroupSumF32,
            n,
            None,
            self.device.limits().max_buffer_bytes,
        )?;
        match &operands {
            SubgroupSumF32Operands::Host { x, out } => {
                check_host_len(x.len(), n)?;
                check_host_len(out.len(), crate::length::subgroup_output_len(n))?;
            }
            #[cfg(feature = "native-blocking-wait")]
            SubgroupSumF32Operands::Device { .. } => {}
        }
        let report = self.route_report(OpId::SubgroupSumF32, opt_in, "subgroup_sum_f32")?;
        match (report.route, operands) {
            (None, _) => Ok(Outcome::Unavailable { report }),
            (Some(Route::Cpu), SubgroupSumF32Operands::Host { x, out }) => {
                crate::cpu::subgroup_sum_f32(x, out);
                Ok(Outcome::Ran { report })
            }
            #[cfg(feature = "native-blocking-wait")]
            (Some(Route::Cpu), SubgroupSumF32Operands::Device { x, out }) => {
                crate::device_cpu::subgroup_sum_f32(self.device, n, x, out)?;
                Ok(Outcome::Ran { report })
            }
            #[cfg(feature = "native-blocking-wait")]
            (Some(route), SubgroupSumF32Operands::Host { x, out }) => {
                crate::device_gpu::subgroup_sum_f32_host(self.device, route, n, x, out)?;
                Ok(Outcome::Ran { report })
            }
            #[cfg(feature = "native-blocking-wait")]
            (Some(route), SubgroupSumF32Operands::Device { x, out }) => {
                crate::device_gpu::subgroup_sum_f32_device(self.device, route, n, x, out)?;
                Ok(Outcome::Ran { report })
            }
            #[cfg(not(feature = "native-blocking-wait"))]
            (Some(_), _) => Err(self.unsupported("subgroup_sum_f32")),
        }
    }

    /// atomic の f32 の加算。最初に `n`・`m` を検査し、`n` または `m` が 0、`n` × 4 または `m` × 4 が
    /// `u64` であふれる、device の `max_buffer_bytes` を超える、のどれかなら
    /// `Err(ContractError::InvalidArgument(..))` を返し能力を問い合わせない。
    /// host の形で `x` の長さが `n` と、`out` の長さが `m` と違う場合も `Err(ContractError::InvalidArgument(..))` を返し能力を問い合わせない。
    /// device の形は buffer の長さをここでは照らさない。経路が `Route::Cpu` なら、`out` の元の値によらず +0.0 から始めて
    /// `x` の要素を添字の昇順に `out` の添字 `i mod m` の要素へ f32 で足し、`Ok(Outcome::Ran { report })` を返す。
    /// host の形では `memory()`・`queue()` を呼ばない。経路が無ければ `Ok(Outcome::Unavailable { report })` を返し、
    /// 列の中身は読まず出力に書かない。
    /// 経路の選び方が f32 の非正規化数の判定を求め、`Route::Native`・`Route::GpuEmulated` で差し込みの無い経路に届く呼び出しは、
    /// device が `native_kernels()` を持たないか feature `native-blocking-wait` が無ければ
    /// `Err(ContractError::Unsupported { op: "atomic_add", .. })` を返し、出力に書かない。
    /// feature `native-blocking-wait` で device が `native_kernels()` を持つときは、判定のために `run_f32_probe` を 1 回呼ぶ。
    /// その `Err`（`DeviceLost` など）はそのまま返り、保持せず出力に書かない。
    /// 判定が `Unknown` になれば次候補の `Route::Cpu` へ進むか `Outcome::Unavailable` になる。
    /// 判定で `Route::Native`・`Route::GpuEmulated` に決まったときの host の形と device の形の本体の動きと失敗の返し方は
    /// [`Exec::f16_fma`] と同じ（`op` はこの入口の名前 `"atomic_add"`）。それ以外の経路が決まった呼び出しは
    /// `Err(ContractError::Unsupported { op: "atomic_add", .. })` を返す。
    /// `Route::Cpu` は判定を CPU で計算して本体に届く。
    ///
    /// device の形（feature `native-blocking-wait`）で経路が `Route::Cpu` のときは、`x` の先頭 `n` × 4 バイトを
    /// device の `download_blocking` で読み、host で計算し、`out` の先頭 `m` × 4 バイトへ `upload` で 1 回書いてから戻る。
    /// 要素はリトルエンディアンで、`out` の残りは変えない。`queue()` は呼ばない。
    /// buffer の持ち主・用途・範囲と、投入が使っている buffer を受けるかは、device の `download_blocking`・`upload` が決め、
    /// その `Err` をそのまま返す。
    /// 読み出しか host の列の確保が `Err` なら `out` に書かない。`upload` が `Err` を返したときの `out` の中身は、
    /// その device の `upload` に従う。
    pub fn atomic_add(
        &self,
        opt_in: Option<OptIn>,
        n: u64,
        m: u64,
        operands: AtomicAddOperands<'_>,
    ) -> Result<Outcome, ContractError> {
        check_lengths(
            OpId::AtomicAdd,
            n,
            Some(m),
            self.device.limits().max_buffer_bytes,
        )?;
        match &operands {
            AtomicAddOperands::Host { x, out } => {
                check_host_len(x.len(), n)?;
                check_host_len(out.len(), m)?;
            }
            #[cfg(feature = "native-blocking-wait")]
            AtomicAddOperands::Device { .. } => {}
        }
        let report = self.route_report(OpId::AtomicAdd, opt_in, "atomic_add")?;
        match (report.route, operands) {
            (None, _) => Ok(Outcome::Unavailable { report }),
            (Some(Route::Cpu), AtomicAddOperands::Host { x, out }) => {
                crate::cpu::atomic_add(x, out);
                Ok(Outcome::Ran { report })
            }
            #[cfg(feature = "native-blocking-wait")]
            (Some(Route::Cpu), AtomicAddOperands::Device { x, out }) => {
                crate::device_cpu::atomic_add(self.device, n, m, x, out)?;
                Ok(Outcome::Ran { report })
            }
            #[cfg(feature = "native-blocking-wait")]
            (Some(route), AtomicAddOperands::Host { x, out }) => {
                crate::device_gpu::atomic_add_host(self.device, route, n, m, x, out)?;
                Ok(Outcome::Ran { report })
            }
            #[cfg(feature = "native-blocking-wait")]
            (Some(route), AtomicAddOperands::Device { x, out }) => {
                crate::device_gpu::atomic_add_device(self.device, route, n, m, x, out)?;
                Ok(Outcome::Ran { report })
            }
            #[cfg(not(feature = "native-blocking-wait"))]
            (Some(_), _) => Err(self.unsupported("atomic_add")),
        }
    }

    /// f32 の小さな行列積（`c = a × b`。a は m 行 k 列、b は k 行 n 列、c は m 行 n 列）。最初に m・k・n を検査し、
    /// どれかが 0、行列の要素数かバイト数が `u64` であふれる、どれかの行列のバイト数が device の `max_buffer_bytes` を超える、
    /// のどれかなら `Err(ContractError::InvalidArgument(..))` を返し能力を問い合わせない。
    /// host の形で `a`・`b`・`c` の長さが m×k・k×n・m×n と違うときも同じ。device の形は buffer の長さを照らさない。
    /// 経路が無ければ `Ok(Outcome::Unavailable { report })` を返し、列の中身は読まず `c` に書かない。
    /// 経路が `Route::Cpu` で host の形なら、`c` の各要素を +0.0 から始めて k の昇順に f32 で `mul_add` して書き
    /// （`c` の元の値は読まない）、`Ok(Outcome::Ran { report })` を返す。host の形では `memory()`・`queue()` を呼ばない。
    /// device の形は経路が `Route::Cpu` に決まっても `Err(ContractError::Unsupported { op: "small_matmul_f32", .. })` を返し、buffer に触れない。
    /// ほかの経路が決まった呼び出しも同じ `Unsupported` を返し、`c` に書かない。
    pub fn small_matmul_f32(
        &self,
        opt_in: Option<OptIn>,
        m: u64,
        k: u64,
        n: u64,
        operands: SmallMatmulF32Operands<'_>,
    ) -> Result<Outcome, ContractError> {
        let op = OpId::SmallMatmulF32;
        let counts = check_matmul_lengths(op, m, k, n, self.device.limits().max_buffer_bytes)?;
        match &operands {
            SmallMatmulF32Operands::Host { a, b, c } => {
                for (len, expected) in [a.len(), b.len(), c.len()].into_iter().zip(counts) {
                    check_host_len(len, expected)?;
                }
            }
            #[cfg(feature = "native-blocking-wait")]
            SmallMatmulF32Operands::Device { .. } => {}
        }
        let report = self.route_report(op, opt_in, "small_matmul_f32")?;
        match (report.route, operands) {
            (None, _) => Ok(Outcome::Unavailable { report }),
            (Some(Route::Cpu), SmallMatmulF32Operands::Host { a, b, c }) => {
                let (k, n) = matmul_inner_dims(k, n)?;
                crate::cpu::small_matmul_f32(a, b, k, n, c);
                Ok(Outcome::Ran { report })
            }
            (Some(_), _) => Err(self.unsupported("small_matmul_f32")),
        }
    }

    /// f16 の小さな行列積（`c = a × b`。a は m 行 k 列、b は k 行 n 列、c は m 行 n 列）。最初に m・k・n を検査し、
    /// どれかが 0、行列の要素数かバイト数が `u64` であふれる、どれかの行列のバイト数が device の `max_buffer_bytes` を超える、
    /// のどれかなら `Err(ContractError::InvalidArgument(..))` を返し能力を問い合わせない。
    /// host の形で `a`・`b`・`c` の長さが m×k・k×n・m×n と違うときも同じ。device の形は buffer の長さを照らさない。
    /// 経路が無ければ `Ok(Outcome::Unavailable { report })` を返し、列の中身は読まず `c` に書かない。
    /// 経路が `Route::Cpu` で host の形なら、`c` の各要素を +0.0 から始めて k の昇順に、f16 を f32 へ広げた要素で `mul_add` して書き
    /// （`c` の元の値は読まない）、`Ok(Outcome::Ran { report })` を返す。host の形では `memory()`・`queue()` を呼ばない。
    /// device の形は経路が `Route::Cpu` に決まっても `Err(ContractError::Unsupported { op: "small_matmul_f16", .. })` を返し、buffer に触れない。
    /// ほかの経路が決まった呼び出しも同じ `Unsupported` を返し、`c` に書かない。
    pub fn small_matmul_f16(
        &self,
        opt_in: Option<OptIn>,
        m: u64,
        k: u64,
        n: u64,
        operands: SmallMatmulF16Operands<'_>,
    ) -> Result<Outcome, ContractError> {
        let op = OpId::SmallMatmulF16;
        let counts = check_matmul_lengths(op, m, k, n, self.device.limits().max_buffer_bytes)?;
        match &operands {
            SmallMatmulF16Operands::Host { a, b, c } => {
                for (len, expected) in [a.len(), b.len(), c.len()].into_iter().zip(counts) {
                    check_host_len(len, expected)?;
                }
            }
            #[cfg(feature = "native-blocking-wait")]
            SmallMatmulF16Operands::Device { .. } => {}
        }
        let report = self.route_report(op, opt_in, "small_matmul_f16")?;
        match (report.route, operands) {
            (None, _) => Ok(Outcome::Unavailable { report }),
            (Some(Route::Cpu), SmallMatmulF16Operands::Host { a, b, c }) => {
                let (k, n) = matmul_inner_dims(k, n)?;
                crate::cpu::small_matmul_f16(a, b, k, n, c);
                Ok(Outcome::Ran { report })
            }
            (Some(_), _) => Err(self.unsupported("small_matmul_f16")),
        }
    }

    /// 整数の内積。計算の経路を持たず、能力・`opt_in`・device の状態によらず
    /// `Ok(Outcome::Unavailable { report })` を返す。`report` は `query_route(OpId::IntegerDotProduct, opt_in)` と等しい。
    /// 能力を問い合わせず、代わりの計算もしない。
    pub fn integer_dot_product(&self, opt_in: Option<OptIn>) -> Result<Outcome, ContractError> {
        let _ = opt_in;
        Ok(Outcome::Unavailable {
            report: no_route_report(
                OpId::IntegerDotProduct,
                UnavailableReason::OutsideVocabulary,
            ),
        })
    }

    /// 加算のほかの atomic。計算の経路を持たず、能力・`opt_in`・device の状態によらず
    /// `Ok(Outcome::Unavailable { report })` を返す。`report` は `query_route(OpId::AtomicOutsideAdd, opt_in)` と等しい。
    /// 能力を問い合わせず、代わりの計算もしない。
    pub fn atomic_outside_add(&self, opt_in: Option<OptIn>) -> Result<Outcome, ContractError> {
        let _ = opt_in;
        Ok(Outcome::Unavailable {
            report: no_route_report(OpId::AtomicOutsideAdd, UnavailableReason::OutsideVocabulary),
        })
    }

    /// 外部との共有メモリ。能力・`opt_in`・device の状態によらず `Ok(Outcome::Unavailable { report })` を返す。
    /// `report` は `query_route(OpId::ExternalInteropSharedMemory, opt_in)` と等しい。能力を問い合わせず、代わりの計算もしない。
    pub fn external_interop_shared_memory(
        &self,
        opt_in: Option<OptIn>,
    ) -> Result<Outcome, ContractError> {
        let _ = opt_in;
        Ok(Outcome::Unavailable {
            report: no_route_report(
                OpId::ExternalInteropSharedMemory,
                UnavailableReason::SemanticsNotPreservable,
            ),
        })
    }

    /// ハードウェアのレイトレーシング。能力・`opt_in`・device の状態によらず `Ok(Outcome::Unavailable { report })` を返す。
    /// `report` は `query_route(OpId::HardwareRayTracing, opt_in)` と等しい。能力を問い合わせず、代わりの計算もしない。
    pub fn hardware_ray_tracing(&self, opt_in: Option<OptIn>) -> Result<Outcome, ContractError> {
        let _ = opt_in;
        Ok(Outcome::Unavailable {
            report: no_route_report(
                OpId::HardwareRayTracing,
                UnavailableReason::SemanticsNotPreservable,
            ),
        })
    }

    /// 統合メモリの共有。能力・`opt_in`・device の状態によらず `Ok(Outcome::Unavailable { report })` を返す。
    /// `report` は `query_route(OpId::UnifiedMemorySharing, opt_in)` と等しい。能力を問い合わせず、代わりの計算もしない。
    pub fn unified_memory_sharing(&self, opt_in: Option<OptIn>) -> Result<Outcome, ContractError> {
        let _ = opt_in;
        Ok(Outcome::Unavailable {
            report: no_route_report(
                OpId::UnifiedMemorySharing,
                UnavailableReason::SemanticsNotPreservable,
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::F32DenormalBasis;
    use crate::route::{SEMANTICS_NOT_PRESERVABLE, UnavailableReason};
    use fandhe_silicon_core::capability::{BackendKind, Capabilities, CapabilityLevel};
    use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::error::UnsupportedReason;
    use fandhe_silicon_core::stub_device::StubDevice;

    fn stub() -> StubDevice {
        StubDevice::new(DeviceRequest {
            backend: BackendKind::Metal,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::Shared,
        })
    }

    const fn opt(g: bool, c: bool) -> OptIn {
        OptIn {
            allow_gpu_emulated: g,
            allow_cpu: c,
        }
    }

    const ALL_OPT: [OptIn; 4] = [
        opt(false, false),
        opt(true, false),
        opt(false, true),
        opt(true, true),
    ];

    fn expect_unavailable(r: Result<Outcome, ContractError>, op: OpId) {
        let Ok(Outcome::Unavailable { report }) = r else {
            panic!("expected Unavailable");
        };
        assert_eq!(
            report,
            RouteReport {
                op,
                route: None,
                native_reason: Some(UnavailableReason::CapabilityUnsupported(Some(
                    UnsupportedReason::UnknownFeature
                ))),
                fallback_reason: Some(UnavailableReason::OptInNotGiven),
                observed_level: Some(CapabilityLevel::Unsupported),
                f32_denormal: None,
            }
        );
    }

    /// 3 つの入口の固定の報告の期待。
    fn three_entry_report(op: OpId) -> RouteReport {
        RouteReport {
            op,
            route: None,
            native_reason: Some(UnavailableReason::SemanticsNotPreservable),
            fallback_reason: Some(UnavailableReason::SemanticsNotPreservable),
            observed_level: None,
            f32_denormal: None,
        }
    }

    #[test]
    fn entry_input_carries_effective_opt_in() {
        let default = opt(true, false);
        let over = opt(false, true);
        let q = stub().query_ex(FEATURE_SUBGROUP);
        for call in [None, Some(over)] {
            let input = selection_input(OpId::SubgroupSumU32, effective_opt_in(default, call), q);
            assert_eq!(input.opt_in, call.unwrap_or(default));
        }
    }

    #[test]
    fn four_entries_without_override_are_unavailable() {
        let dev = stub();
        let exec = Exec::deny_by_default(&dev);
        let (mut o16, mut ou, mut of, mut oa) = ([7u16; 2], [7u32; 1], [7f32; 1], [7f32; 1]);
        let (a, x, y) = ([1u16; 2], [1u32; 2], [1f32; 2]);
        expect_unavailable(
            exec.f16_fma(
                None,
                2,
                F16FmaOperands::Host {
                    a: &a,
                    b: &a,
                    c: &a,
                    out: &mut o16,
                },
            ),
            OpId::F16Fma,
        );
        expect_unavailable(
            exec.subgroup_sum_u32(
                None,
                2,
                SubgroupSumU32Operands::Host {
                    x: &x,
                    out: &mut ou,
                },
            ),
            OpId::SubgroupSumU32,
        );
        expect_unavailable(
            exec.subgroup_sum_f32(
                None,
                2,
                SubgroupSumF32Operands::Host {
                    x: &y,
                    out: &mut of,
                },
            ),
            OpId::SubgroupSumF32,
        );
        expect_unavailable(
            exec.atomic_add(
                None,
                2,
                1,
                AtomicAddOperands::Host {
                    x: &y,
                    out: &mut oa,
                },
            ),
            OpId::AtomicAdd,
        );
        assert_eq!((o16, ou, of, oa), ([7; 2], [7; 1], [7.0; 1], [7.0; 1]));
    }

    #[test]
    fn atomic_add_with_cpu_override_runs_on_host() {
        let dev = stub();
        let exec = Exec::deny_by_default(&dev);
        let over = Some(opt(false, true));
        let mut oa = [7f32; 1];
        let y = [1f32; 2];
        let r = exec
            .atomic_add(
                over,
                2,
                1,
                AtomicAddOperands::Host {
                    x: &y,
                    out: &mut oa,
                },
            )
            .unwrap();
        let Outcome::Ran { report } = r else {
            panic!("expected Ran");
        };
        assert_eq!(report.route, Some(Route::Cpu));
        assert_eq!(report, exec.query_route(OpId::AtomicAdd, over).unwrap());
        assert_eq!(oa, [2.0]);
        let j = report.f32_denormal.expect("judgment");
        assert_eq!(j.behavior, F32DenormalBehavior::Preserve);
        assert_eq!(j.basis, F32DenormalBasis::Observed);
    }

    #[test]
    fn subgroup_sums_with_cpu_override_run_on_host() {
        let dev = stub();
        let exec = Exec::deny_by_default(&dev);
        let over = Some(opt(false, true));
        let (x, mut ou) = ([1u32; 2], [7u32; 1]);
        let r = exec
            .subgroup_sum_u32(
                over,
                2,
                SubgroupSumU32Operands::Host {
                    x: &x,
                    out: &mut ou,
                },
            )
            .unwrap();
        let Outcome::Ran { report } = r else {
            panic!("expected Ran");
        };
        assert_eq!(report.route, Some(Route::Cpu));
        assert_eq!(
            report,
            exec.query_route(OpId::SubgroupSumU32, over).unwrap()
        );
        assert_eq!(ou, [2]);
        let (y, mut of) = ([1f32; 2], [7f32; 1]);
        let r = exec.subgroup_sum_f32(
            over,
            2,
            SubgroupSumF32Operands::Host {
                x: &y,
                out: &mut of,
            },
        );
        let Ok(Outcome::Ran { report }) = r else {
            panic!("expected Ran");
        };
        assert_eq!(report.route, Some(Route::Cpu));
        assert_eq!(
            report,
            exec.query_route(OpId::SubgroupSumF32, over).unwrap()
        );
        assert_eq!(of, [2.0]);
        let j = report.f32_denormal.expect("judgment");
        assert_eq!(j.behavior, F32DenormalBehavior::Preserve);
        assert_eq!(j.basis, F32DenormalBasis::Observed);
    }

    #[test]
    fn cpu_judgment_is_kept_per_exec() {
        let dev = stub();
        let exec = Exec::deny_by_default(&dev);
        let over = Some(opt(false, true));
        let a = exec.query_route(OpId::SubgroupSumF32, over).unwrap();
        let b = exec.query_route(OpId::SubgroupSumF32, over).unwrap();
        let (x, mut out) = ([1.0f32; 2], [7.0f32; 1]);
        let r = exec.subgroup_sum_f32(
            over,
            2,
            SubgroupSumF32Operands::Host {
                x: &x,
                out: &mut out,
            },
        );
        let Ok(Outcome::Ran { report: c }) = r else {
            panic!("expected Ran");
        };
        assert_eq!(a, b);
        assert_eq!(b, c);
        assert_eq!(
            c.f32_denormal.expect("judgment").basis,
            F32DenormalBasis::Observed
        );
    }

    #[test]
    fn f16_fma_with_cpu_override_runs_on_host() {
        let dev = stub();
        let exec = Exec::deny_by_default(&dev);
        let over = Some(opt(false, true));
        let (a, mut out) = ([0x3C00u16; 2], [7u16; 2]);
        let got = exec
            .f16_fma(
                over,
                2,
                F16FmaOperands::Host {
                    a: &a,
                    b: &a,
                    c: &a,
                    out: &mut out,
                },
            )
            .unwrap();
        let Outcome::Ran { report } = got else {
            panic!("expected Ran, got {got:?}");
        };
        assert_eq!(report.route, Some(Route::Cpu));
        assert_eq!(report, exec.query_route(OpId::F16Fma, over).unwrap());
        assert_eq!(out, [0x4000; 2]);
    }

    #[test]
    fn three_entries_are_unavailable_for_any_opt_in() {
        let dev = stub();
        let exec = Exec::deny_by_default(&dev);
        for o in ALL_OPT.into_iter().map(Some).chain([None]) {
            for (r, op) in [
                (
                    exec.external_interop_shared_memory(o),
                    OpId::ExternalInteropSharedMemory,
                ),
                (exec.hardware_ray_tracing(o), OpId::HardwareRayTracing),
                (exec.unified_memory_sharing(o), OpId::UnifiedMemorySharing),
            ] {
                let Ok(Outcome::Unavailable { report }) = r else {
                    panic!("expected Unavailable");
                };
                assert_eq!(report, three_entry_report(op));
                assert_eq!(report, exec.query_route(op, o).unwrap());
            }
        }
    }

    #[test]
    fn query_route_equals_unavailable_report() {
        let dev = stub();
        let exec = Exec::deny_by_default(&dev);
        let (mut o16, mut ou, mut of, mut oa) = ([7u16; 2], [7u32; 1], [7f32; 1], [7f32; 1]);
        let (a, x, y) = ([1u16; 2], [1u32; 2], [1f32; 2]);
        let outs = [
            (
                OpId::F16Fma,
                exec.f16_fma(
                    None,
                    2,
                    F16FmaOperands::Host {
                        a: &a,
                        b: &a,
                        c: &a,
                        out: &mut o16,
                    },
                ),
            ),
            (
                OpId::SubgroupSumU32,
                exec.subgroup_sum_u32(
                    None,
                    2,
                    SubgroupSumU32Operands::Host {
                        x: &x,
                        out: &mut ou,
                    },
                ),
            ),
            (
                OpId::SubgroupSumF32,
                exec.subgroup_sum_f32(
                    None,
                    2,
                    SubgroupSumF32Operands::Host {
                        x: &y,
                        out: &mut of,
                    },
                ),
            ),
            (
                OpId::AtomicAdd,
                exec.atomic_add(
                    None,
                    2,
                    1,
                    AtomicAddOperands::Host {
                        x: &y,
                        out: &mut oa,
                    },
                ),
            ),
        ];
        for (op, entry) in outs {
            let Ok(Outcome::Unavailable { report }) = entry else {
                panic!("expected Unavailable");
            };
            let Ok(r) = exec.query_route(op, None) else {
                panic!("expected Ok");
            };
            assert_eq!(r, report);
        }
    }

    #[test]
    fn query_route_reports_fallback_route() {
        let dev = stub();
        let exec = Exec::deny_by_default(&dev);
        let over = Some(opt(false, true));
        for op in [
            OpId::F16Fma,
            OpId::SubgroupSumU32,
            OpId::SubgroupSumF32,
            OpId::AtomicAdd,
        ] {
            let Ok(r) = exec.query_route(op, over) else {
                panic!("expected Ok");
            };
            assert_eq!(r.route, Some(Route::Cpu));
            if matches!(op, OpId::SubgroupSumF32 | OpId::AtomicAdd) {
                let j = r.f32_denormal.expect("judgment");
                assert_eq!(j.behavior, F32DenormalBehavior::Preserve);
                assert_eq!(j.basis, F32DenormalBasis::Observed);
                assert_eq!(j.documented, None);
            } else {
                assert_eq!(r.f32_denormal, None);
            }
        }
    }

    #[test]
    fn query_route_keeps_default_opt_in() {
        let dev = stub();
        let ops = [
            OpId::F16Fma,
            OpId::SubgroupSumU32,
            OpId::SubgroupSumF32,
            OpId::AtomicAdd,
        ];
        for o in ALL_OPT {
            let exec = Exec::new(&dev, o);
            for op in ops {
                for over in ALL_OPT.into_iter().map(Some).chain([None]) {
                    let _ = exec.query_route(op, over);
                    assert_eq!(exec.default_opt_in(), o);
                }
            }
        }
    }

    #[test]
    fn default_opt_in_is_kept() {
        let dev = stub();
        for o in ALL_OPT {
            let exec = Exec::new(&dev, o);
            assert_eq!(exec.default_opt_in(), o);
            let _ = exec.hardware_ray_tracing(Some(opt(true, true)));
            assert_eq!(exec.default_opt_in(), o);
        }
        assert_eq!(
            Exec::deny_by_default(&dev).default_opt_in(),
            OptIn::default()
        );
    }

    #[test]
    fn entries_reject_lengths() {
        let dev = stub();
        let exec = Exec::deny_by_default(&dev);
        let (mut o16, mut ou, mut of, mut oa) = ([7u16; 1], [7u32; 1], [7f32; 1], [7f32; 1]);
        let (a, x, y) = ([1u16; 1], [1u32; 1], [1f32; 1]);
        let (mut e16, mut eu, mut ef, mut ea) = ([0u16; 0], [0u32; 0], [0f32; 0], [0f32; 0]);
        let bad =
            |r: Result<Outcome, ContractError>| matches!(r, Err(ContractError::InvalidArgument(_)));
        let h16 = (1u64 << 27) + 1;
        let hw = (1u64 << 26) + 1;
        // n = 0
        assert!(bad(exec.f16_fma(
            None,
            0,
            F16FmaOperands::Host {
                a: &[],
                b: &[],
                c: &[],
                out: &mut e16
            }
        )));
        assert!(bad(exec.subgroup_sum_u32(
            None,
            0,
            SubgroupSumU32Operands::Host {
                x: &[],
                out: &mut eu
            }
        )));
        assert!(bad(exec.subgroup_sum_f32(
            None,
            0,
            SubgroupSumF32Operands::Host {
                x: &[],
                out: &mut ef
            }
        )));
        assert!(bad(exec.atomic_add(
            None,
            0,
            1,
            AtomicAddOperands::Host {
                x: &[],
                out: &mut ea
            }
        )));
        // m = 0
        let (x8, mut o8) = ([1f32; 8], [7f32; 8]);
        assert!(bad(exec.atomic_add(
            None,
            8,
            0,
            AtomicAddOperands::Host {
                x: &x8,
                out: &mut o8
            }
        )));
        // n = u64::MAX、上限超え
        for (n16, nw) in [(u64::MAX, u64::MAX), (h16, hw)] {
            assert!(bad(exec.f16_fma(
                None,
                n16,
                F16FmaOperands::Host {
                    a: &a,
                    b: &a,
                    c: &a,
                    out: &mut o16
                }
            )));
            assert!(bad(exec.subgroup_sum_u32(
                None,
                nw,
                SubgroupSumU32Operands::Host {
                    x: &x,
                    out: &mut ou
                }
            )));
            assert!(bad(exec.subgroup_sum_f32(
                None,
                nw,
                SubgroupSumF32Operands::Host {
                    x: &y,
                    out: &mut of
                }
            )));
            assert!(bad(exec.atomic_add(
                None,
                nw,
                1,
                AtomicAddOperands::Host {
                    x: &y,
                    out: &mut oa
                }
            )));
        }
        assert!(bad(exec.atomic_add(
            None,
            1,
            hw,
            AtomicAddOperands::Host {
                x: &y,
                out: &mut oa
            }
        )));
    }

    /// 全 `OpId` を 1 か所に並べ、同じ並びから配列と `_` の無い `match` を作る（値が増えるとコンパイルで落ちる）。
    macro_rules! all_ops {
        ($($op:ident),* $(,)?) => {
            const ALL_OPS: &[OpId] = &[$(OpId::$op),*];

            fn lists_semantics_reason(op: OpId) -> bool {
                match op {
                    $(OpId::$op => matches!(
                        op,
                        OpId::ExternalInteropSharedMemory
                            | OpId::HardwareRayTracing
                            | OpId::UnifiedMemorySharing
                    ),)*
                }
            }
        };
    }
    all_ops!(
        F16Fma,
        SubgroupSumU32,
        SubgroupSumF32,
        AtomicAdd,
        IntegerDotProduct,
        AtomicOutsideAdd,
        ExternalInteropSharedMemory,
        HardwareRayTracing,
        UnifiedMemorySharing,
        SmallMatmulF32,
        SmallMatmulF16,
    );

    #[test]
    fn constant_lists_exactly_the_semantics_reason_ops() {
        let dev = stub();
        let exec = Exec::deny_by_default(&dev);
        for &op in ALL_OPS {
            let r = exec.route_report(op, None, "query_route").unwrap();
            let has_reason = r.native_reason == Some(UnavailableReason::SemanticsNotPreservable)
                && r.fallback_reason == Some(UnavailableReason::SemanticsNotPreservable);
            assert_eq!(has_reason, SEMANTICS_NOT_PRESERVABLE.contains(&op));
            assert_eq!(has_reason, lists_semantics_reason(op));
        }
    }
}

/// `Exec::force_unsupported` を `Exec` 越しに確かめる試験。feature `fault-injection` の下だけ。
#[cfg(all(test, feature = "fault-injection"))]
mod forced_tests {
    use super::*;
    use crate::route::UnavailableReason;
    use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel};
    use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::stub_device::StubDevice;

    fn stub() -> StubDevice {
        StubDevice::new(DeviceRequest {
            backend: BackendKind::Metal,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::Shared,
        })
    }

    const fn opt(g: bool, c: bool) -> OptIn {
        OptIn {
            allow_gpu_emulated: g,
            allow_cpu: c,
        }
    }

    const ALL_OPT: [OptIn; 4] = [
        opt(false, false),
        opt(true, false),
        opt(false, true),
        opt(true, true),
    ];

    const OPS: [OpId; 4] = [
        OpId::F16Fma,
        OpId::SubgroupSumU32,
        OpId::SubgroupSumF32,
        OpId::AtomicAdd,
    ];

    #[test]
    fn forced_entry_reports_actual_level() {
        let dev = stub();
        let plain = Exec::deny_by_default(&dev);
        let exec = Exec::deny_by_default(&dev).force_unsupported(OpId::F16Fma);
        let (mut o16, a) = ([7u16; 2], [1u16; 2]);
        let r = exec.f16_fma(
            None,
            2,
            F16FmaOperands::Host {
                a: &a,
                b: &a,
                c: &a,
                out: &mut o16,
            },
        );
        let Ok(Outcome::Unavailable { report }) = r else {
            panic!("expected Unavailable");
        };
        assert_eq!(
            report.native_reason,
            Some(UnavailableReason::ForcedUnsupported)
        );
        assert_eq!(report.observed_level, Some(CapabilityLevel::Unsupported));
        assert_eq!(o16, [7; 2]);
        assert_eq!(exec.query_route(OpId::F16Fma, None).ok(), Some(report));
        for op in &OPS[1..] {
            assert_eq!(
                exec.query_route(*op, None).ok(),
                plain.query_route(*op, None).ok()
            );
        }
    }

    #[test]
    fn force_does_not_touch_three_entries() {
        let dev = stub();
        for o in ALL_OPT.into_iter().map(Some).chain([None]) {
            let exec = OPS
                .into_iter()
                .fold(Exec::deny_by_default(&dev), |e, op| e.force_unsupported(op));
            for (r, op) in [
                (
                    exec.external_interop_shared_memory(o),
                    OpId::ExternalInteropSharedMemory,
                ),
                (exec.hardware_ray_tracing(o), OpId::HardwareRayTracing),
                (exec.unified_memory_sharing(o), OpId::UnifiedMemorySharing),
            ] {
                let Ok(Outcome::Unavailable { report }) = r else {
                    panic!("expected Unavailable");
                };
                assert_eq!(
                    report,
                    RouteReport {
                        op,
                        route: None,
                        native_reason: Some(UnavailableReason::SemanticsNotPreservable),
                        fallback_reason: Some(UnavailableReason::SemanticsNotPreservable),
                        observed_level: None,
                        f32_denormal: None,
                    }
                );
                assert_eq!(report, exec.query_route(op, o).unwrap());
            }
        }
    }

    #[test]
    fn force_keeps_default_opt_in() {
        let dev = stub();
        for o in ALL_OPT {
            let exec = OPS
                .into_iter()
                .fold(Exec::new(&dev, o), |e, op| e.force_unsupported(op));
            assert_eq!(exec.default_opt_in(), o);
        }
    }
}
/// `Exec::inject_denormal` を `Exec` 越しに確かめる試験。feature `fault-injection` の下だけ。
#[cfg(all(test, feature = "fault-injection"))]
mod injected_tests {
    use super::*;
    use crate::report::{
        DenormalInjection as Inj, F32DenormalBasis, F32DenormalBehavior, F32DenormalReport,
    };
    use crate::route::UnavailableReason;
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::error::UnsupportedReason;
    use fandhe_silicon_core::stub_device::StubDevice;

    fn stub() -> StubDevice {
        StubDevice::new(DeviceRequest {
            backend: BackendKind::Metal,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::Shared,
        })
    }

    const fn opt(g: bool, c: bool) -> OptIn {
        OptIn {
            allow_gpu_emulated: g,
            allow_cpu: c,
        }
    }

    const ALL_OPT: [OptIn; 4] = [
        opt(false, false),
        opt(true, false),
        opt(false, true),
        opt(true, true),
    ];

    const ROUTES: [Route; 3] = [Route::Native, Route::GpuEmulated, Route::Cpu];

    fn injected(behavior: F32DenormalBehavior) -> Option<F32DenormalReport> {
        Some(F32DenormalReport {
            behavior,
            basis: F32DenormalBasis::Injected,
            documented: None,
        })
    }

    #[test]
    fn injected_fallback_route_is_reported() {
        let dev = stub();
        let exec = Exec::new(&dev, opt(true, false)).inject_denormal(
            OpId::SubgroupSumF32,
            Route::GpuEmulated,
            Inj::FlushToZero,
        );
        let report = exec.query_route(OpId::SubgroupSumF32, None).unwrap();
        assert_eq!(report.route, Some(Route::GpuEmulated));
        assert_eq!(
            report.f32_denormal,
            injected(F32DenormalBehavior::FlushToZero)
        );
        assert_eq!(
            report.native_reason,
            Some(UnavailableReason::CapabilityUnsupported(Some(
                UnsupportedReason::UnknownFeature
            )))
        );
        let mut out = [7.0f32; 1];
        let x = [1.0f32; 2];
        let r = exec.subgroup_sum_f32(
            None,
            2,
            SubgroupSumF32Operands::Host {
                x: &x,
                out: &mut out,
            },
        );
        // 本体は device の口に届く。`StubDevice` の口は要求を記録するだけで印を書かない。
        #[cfg(feature = "native-blocking-wait")]
        {
            use fandhe_silicon_core::native_kernel::{
                NativeKernelOp, NativeKernelRequest, NativeKernelRoute,
            };
            assert!(matches!(
                r,
                Err(ContractError::BackendFailure {
                    op: "subgroup_sum_f32",
                    ..
                })
            ));
            assert_eq!(
                dev.native_kernel_requests(),
                vec![NativeKernelRequest {
                    op: NativeKernelOp::SubgroupSumF32,
                    route: NativeKernelRoute::GpuEmulated,
                    n: 2,
                    m: None,
                }]
            );
        }
        #[cfg(not(feature = "native-blocking-wait"))]
        assert!(matches!(
            r,
            Err(ContractError::Unsupported {
                op: "subgroup_sum_f32",
                ..
            })
        ));
        assert_eq!(out, [7.0; 1]);
    }

    #[test]
    fn injected_unknown_moves_to_next_route() {
        let dev = stub();
        let exec = Exec::new(&dev, opt(true, true))
            .inject_denormal(OpId::AtomicAdd, Route::GpuEmulated, Inj::Unknown)
            .inject_denormal(OpId::AtomicAdd, Route::Cpu, Inj::Preserve);
        let report = exec.query_route(OpId::AtomicAdd, None).unwrap();
        assert_eq!(report.route, Some(Route::Cpu));
        assert_eq!(report.f32_denormal, injected(F32DenormalBehavior::Preserve));
    }

    #[test]
    fn all_injected_unknown_is_unavailable() {
        let dev = stub();
        let exec = Exec::new(&dev, opt(true, true))
            .inject_denormal(OpId::AtomicAdd, Route::GpuEmulated, Inj::Unknown)
            .inject_denormal(OpId::AtomicAdd, Route::Cpu, Inj::Unknown);
        let report = exec.query_route(OpId::AtomicAdd, None).unwrap();
        assert_eq!(report.route, None);
        assert_eq!(
            report.fallback_reason,
            Some(UnavailableReason::F32DenormalBehaviorUnknown)
        );
        assert_eq!(report.f32_denormal, None);
        let mut out = [7.0f32; 1];
        let x = [1.0f32; 2];
        let r = exec.atomic_add(
            None,
            2,
            1,
            AtomicAddOperands::Host {
                x: &x,
                out: &mut out,
            },
        );
        assert!(matches!(r, Ok(Outcome::Unavailable { report: got }) if got == report));
        assert_eq!(out, [7.0; 1]);
    }

    #[cfg(feature = "native-blocking-wait")]
    #[test]
    fn uninjected_gpu_emulated_route_is_judged_on_device() {
        use fandhe_silicon_core::native_kernel::{
            NativeKernelOp, NativeKernelRequest, NativeKernelRoute,
        };
        for (op, kernel_op, m) in [
            (OpId::SubgroupSumF32, NativeKernelOp::SubgroupSumF32, None),
            (OpId::AtomicAdd, NativeKernelOp::AtomicAdd, Some(3)),
        ] {
            let dev = stub();
            let exec =
                Exec::new(&dev, opt(true, true)).inject_denormal(op, Route::Cpu, Inj::Unknown);
            let r = exec.query_route(op, None).unwrap();
            assert_eq!(r.route, Some(Route::GpuEmulated));
            let j = r.f32_denormal.expect("judgment");
            assert_eq!(j.behavior, F32DenormalBehavior::FlushToZero);
            assert_eq!(j.basis, F32DenormalBasis::Observed);
            assert_eq!(
                dev.native_kernel_requests(),
                vec![NativeKernelRequest {
                    op: kernel_op,
                    route: NativeKernelRoute::GpuEmulated,
                    n: 768,
                    m,
                }]
            );
        }
    }

    #[cfg(not(feature = "native-blocking-wait"))]
    #[test]
    fn uninjected_route_keeps_unsupported_error() {
        let dev = stub();
        for op in [OpId::SubgroupSumF32, OpId::AtomicAdd] {
            let exec =
                Exec::new(&dev, opt(true, true)).inject_denormal(op, Route::Cpu, Inj::Unknown);
            assert!(matches!(
                exec.query_route(op, None),
                Err(ContractError::Unsupported {
                    op: "query_route",
                    ..
                })
            ));
        }
    }

    #[test]
    fn uninjected_cpu_route_is_judged_on_host() {
        let dev = stub();
        for op in [OpId::SubgroupSumF32, OpId::AtomicAdd] {
            let exec = Exec::new(&dev, opt(true, true)).inject_denormal(
                op,
                Route::GpuEmulated,
                Inj::Unknown,
            );
            let r = exec.query_route(op, None).unwrap();
            assert_eq!(r.route, Some(Route::Cpu));
            let j = r.f32_denormal.expect("judgment");
            assert_eq!(j.behavior, F32DenormalBehavior::Preserve);
            assert_eq!(j.basis, F32DenormalBasis::Observed);
            assert_eq!(j.documented, None);
        }
    }

    #[test]
    fn injection_has_no_effect_without_judgment() {
        let dev = stub();
        for op in [OpId::F16Fma, OpId::SubgroupSumU32] {
            let with = ROUTES
                .into_iter()
                .fold(Exec::deny_by_default(&dev), |e, r| {
                    e.inject_denormal(op, r, Inj::FlushToZero)
                });
            let plain = Exec::deny_by_default(&dev);
            for o in ALL_OPT.into_iter().map(Some).chain([None]) {
                assert_eq!(with.query_route(op, o).ok(), plain.query_route(op, o).ok());
            }
        }
    }

    #[test]
    fn last_injection_wins() {
        let dev = stub();
        for (a, b, expected) in [
            (
                Inj::Preserve,
                Inj::FlushToZero,
                F32DenormalBehavior::FlushToZero,
            ),
            (
                Inj::FlushToZero,
                Inj::Preserve,
                F32DenormalBehavior::Preserve,
            ),
        ] {
            let exec = Exec::new(&dev, opt(true, false))
                .inject_denormal(OpId::AtomicAdd, Route::GpuEmulated, a)
                .inject_denormal(OpId::AtomicAdd, Route::GpuEmulated, b);
            let report = exec.query_route(OpId::AtomicAdd, None).unwrap();
            assert_eq!(report.f32_denormal, injected(expected));
        }
    }

    #[test]
    fn injection_with_force() {
        let dev = stub();
        for op in [OpId::SubgroupSumF32, OpId::AtomicAdd] {
            let build = |o| {
                Exec::new(&dev, o)
                    .force_unsupported(op)
                    .inject_denormal(op, Route::Native, Inj::Preserve)
                    .inject_denormal(op, Route::GpuEmulated, Inj::FlushToZero)
            };
            let report = build(opt(true, false)).query_route(op, None).unwrap();
            assert_eq!(report.route, Some(Route::GpuEmulated));
            assert_eq!(
                report.native_reason,
                Some(UnavailableReason::ForcedUnsupported)
            );
            assert_eq!(
                report.f32_denormal,
                injected(F32DenormalBehavior::FlushToZero)
            );
            let none = build(opt(false, false)).query_route(op, None).unwrap();
            assert_eq!(none.route, None);
            assert_eq!(none.fallback_reason, Some(UnavailableReason::OptInNotGiven));
            assert_eq!(none.f32_denormal, None);
        }
    }

    #[test]
    fn injection_keeps_default_opt_in() {
        let dev = stub();
        for o in ALL_OPT {
            let exec =
                Exec::new(&dev, o).inject_denormal(OpId::AtomicAdd, Route::Cpu, Inj::Preserve);
            assert_eq!(exec.default_opt_in(), o);
        }
    }

    /// 試験用の口は、計算の経路を持たない 2 つの操作に効かず、ほかの操作の報告も変えない。
    #[cfg(feature = "fault-injection")]
    #[test]
    fn test_ports_leave_no_route_ops_alone() {
        use crate::report::DenormalInjection as Inj;
        let dev = stub();
        let no_route = [OpId::IntegerDotProduct, OpId::AtomicOutsideAdd];
        let base = Exec::new(&dev, opt(true, true));
        let reports = |exec: &Exec<'_>| {
            let a = no_route.map(|op| {
                let Ok(Outcome::Unavailable { report }) = (match op {
                    OpId::IntegerDotProduct => exec.integer_dot_product(None),
                    _ => exec.atomic_outside_add(None),
                }) else {
                    panic!("expected Unavailable");
                };
                report
            });
            let b = [
                OpId::F16Fma,
                OpId::SubgroupSumU32,
                OpId::SubgroupSumF32,
                OpId::AtomicAdd,
            ]
            .map(|op| exec.query_route(op, None));
            (a, b)
        };
        let expected = reports(&base);
        for op in no_route {
            for route in [Route::Native, Route::GpuEmulated, Route::Cpu] {
                for j in [Inj::Preserve, Inj::FlushToZero, Inj::Unknown] {
                    let exec = Exec::new(&dev, opt(true, true))
                        .force_unsupported(op)
                        .inject_denormal(op, route, j);
                    assert_eq!(reports(&exec), expected);
                }
            }
        }
    }
}

/// 小さな行列積の 2 つの入口と `query_route` の拒否の分岐を `Exec` 越しに確かめる試験。
#[cfg(test)]
mod matmul_tests {
    use super::*;
    use crate::operands::{SmallMatmulF16Operands, SmallMatmulF32Operands};
    use fandhe_silicon_core::capability::{
        BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
    };
    use fandhe_silicon_core::device::{DeviceDiagnostics, DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::memory::MemoryOps;
    use fandhe_silicon_core::stub_device::StubDevice;
    use std::cell::Cell;

    /// `query_ex` の回数を数え、`query` の段階を選べる試験用の device。
    struct Counting {
        inner: StubDevice,
        level: CapabilityLevel,
        calls: Cell<u32>,
    }

    impl Counting {
        fn new(level: CapabilityLevel) -> Self {
            Self {
                inner: StubDevice::new(DeviceRequest {
                    backend: BackendKind::Metal,
                    profile: Profile::ComputeOnly,
                    ownership: DeviceOwnership::Shared,
                }),
                level,
                calls: Cell::new(0),
            }
        }
    }

    impl Capabilities for Counting {
        fn query(&self, _feature: FeatureId) -> CapabilityLevel {
            self.level
        }

        fn limits(&self) -> &LimitsTable {
            self.inner.limits()
        }

        fn query_ex(&self, _feature: FeatureId) -> CapabilityQuery {
            self.calls.set(self.calls.get() + 1);
            CapabilityQuery {
                level: self.level,
                unsupported_reason: None,
                evidence: None,
            }
        }
    }

    impl Device for Counting {
        fn errors(&self) -> &fandhe_silicon_core::error_scope::ErrorRouter {
            self.inner.errors()
        }

        fn internal_counters(&self) -> fandhe_silicon_core::allocator_report::InternalCounters {
            self.inner.internal_counters()
        }

        fn allocator_report(&self) -> fandhe_silicon_core::allocator_report::AllocatorReport {
            self.inner.allocator_report()
        }

        fn backend(&self) -> BackendKind {
            self.inner.backend()
        }

        fn ownership(&self) -> &DeviceOwnership {
            self.inner.ownership()
        }

        fn generation(&self) -> u64 {
            self.inner.generation()
        }

        fn memory(&self) -> &dyn MemoryOps {
            self.inner.memory()
        }

        fn queue(&self) -> &dyn fandhe_silicon_core::execution::CommandQueue {
            self.inner.queue()
        }

        fn diagnostics(&self) -> DeviceDiagnostics {
            self.inner.diagnostics()
        }
    }

    fn call_f32(
        exec: &Exec<'_>,
        opt_in: Option<OptIn>,
        dims: (u64, u64, u64),
        lens: (usize, usize, usize),
        c: &mut [f32],
    ) -> Result<Outcome, ContractError> {
        let (a, b) = (vec![1.0f32; lens.0], vec![1.0f32; lens.1]);
        let _ = lens.2;
        exec.small_matmul_f32(
            opt_in,
            dims.0,
            dims.1,
            dims.2,
            SmallMatmulF32Operands::Host { a: &a, b: &b, c },
        )
    }

    fn call_f16(
        exec: &Exec<'_>,
        opt_in: Option<OptIn>,
        dims: (u64, u64, u64),
        lens: (usize, usize, usize),
        c: &mut [f32],
    ) -> Result<Outcome, ContractError> {
        let (a, b) = (vec![1u16; lens.0], vec![1u16; lens.1]);
        let _ = lens.2;
        exec.small_matmul_f16(
            opt_in,
            dims.0,
            dims.1,
            dims.2,
            SmallMatmulF16Operands::Host { a: &a, b: &b, c },
        )
    }

    #[test]
    fn invalid_dims_and_host_lengths_are_rejected_before_query() {
        let dev = Counting::new(CapabilityLevel::S2);
        let exec = Exec::deny_by_default(&dev);
        let c = [7.0f32; 4];
        // m = 0・host の a の長さ違い・b の長さ違い・c の長さ違い。
        let cases = [
            ((0, 2, 2), (4, 4), 4),
            ((2, 2, 2), (3, 4), 4),
            ((2, 2, 2), (4, 5), 4),
            ((2, 2, 2), (4, 4), 3),
        ];
        for (dims, (la, lb), lc) in cases {
            let mut cc = c;
            let r32 = call_f32(&exec, None, dims, (la, lb, lc), &mut cc[..lc]);
            assert!(matches!(r32, Err(ContractError::InvalidArgument(_))));
            let r16 = call_f16(&exec, None, dims, (la, lb, lc), &mut cc[..lc]);
            assert!(matches!(r16, Err(ContractError::InvalidArgument(_))));
            assert_eq!(cc, c);
        }
        assert_eq!(dev.calls.get(), 0);
    }

    #[test]
    fn no_route_is_unavailable_with_one_query_and_c_untouched() {
        let dev = Counting::new(CapabilityLevel::Unsupported);
        let exec = Exec::deny_by_default(&dev);
        let mut c = [7.0f32; 4];
        let r = call_f32(&exec, None, (2, 2, 2), (4, 4, 4), &mut c);
        assert!(matches!(
            r,
            Ok(Outcome::Unavailable { ref report })
                if report.op == OpId::SmallMatmulF32 && report.route.is_none()
        ));
        assert_eq!(dev.calls.get(), 1);
        let r = call_f16(&exec, None, (2, 2, 2), (4, 4, 4), &mut c);
        assert!(matches!(
            r,
            Ok(Outcome::Unavailable { ref report })
                if report.op == OpId::SmallMatmulF16 && report.route.is_none()
        ));
        assert_eq!(dev.calls.get(), 2);
        assert_eq!(c, [7.0; 4]);
    }

    #[test]
    fn query_route_rejects_small_matmul_without_query() {
        let dev = Counting::new(CapabilityLevel::S2);
        let exec = Exec::deny_by_default(&dev);
        for op in [OpId::SmallMatmulF32, OpId::SmallMatmulF16] {
            let r = exec.query_route(op, None);
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))));
        }
        assert_eq!(dev.calls.get(), 0);
    }

    #[test]
    fn query_route_small_matmul_rejects_other_ops_without_query() {
        let dev = Counting::new(CapabilityLevel::S2);
        let exec = Exec::deny_by_default(&dev);
        for op in [
            OpId::F16Fma,
            OpId::SubgroupSumU32,
            OpId::SubgroupSumF32,
            OpId::AtomicAdd,
            OpId::IntegerDotProduct,
            OpId::AtomicOutsideAdd,
            OpId::ExternalInteropSharedMemory,
            OpId::HardwareRayTracing,
            OpId::UnifiedMemorySharing,
        ] {
            let r = exec.query_route_small_matmul(op, None, 2, 2, 2);
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))));
        }
        assert_eq!(dev.calls.get(), 0);
    }

    #[test]
    fn query_route_small_matmul_rejects_bad_dims_without_query() {
        let dev = Counting::new(CapabilityLevel::S2);
        let exec = Exec::deny_by_default(&dev);
        for op in [OpId::SmallMatmulF32, OpId::SmallMatmulF16] {
            for (m, k, n) in [(0, 2, 2), (u64::MAX, 2, 2)] {
                let r = exec.query_route_small_matmul(op, None, m, k, n);
                assert!(matches!(r, Err(ContractError::InvalidArgument(_))));
            }
        }
        assert_eq!(dev.calls.get(), 0);
    }

    #[test]
    fn query_route_small_matmul_equals_entry_report_without_opt_in() {
        let dev = Counting::new(CapabilityLevel::S2);
        let exec = Exec::deny_by_default(&dev);
        let mut c = [7.0f32; 4];
        let entry32 = call_f32(&exec, None, (2, 2, 2), (4, 4, 4), &mut c);
        let entry16 = call_f16(&exec, None, (2, 2, 2), (4, 4, 4), &mut c);
        let before = dev.calls.get();
        let q32 = exec
            .query_route_small_matmul(OpId::SmallMatmulF32, None, 2, 2, 2)
            .unwrap();
        assert_eq!(dev.calls.get(), before + 1);
        let q16 = exec
            .query_route_small_matmul(OpId::SmallMatmulF16, None, 2, 2, 2)
            .unwrap();
        assert_eq!(dev.calls.get(), before + 2);
        assert!(matches!(entry32, Ok(Outcome::Unavailable { report }) if report == q32));
        assert!(matches!(entry16, Ok(Outcome::Unavailable { report }) if report == q16));
        assert!(q32.route.is_none() && q16.route.is_none());
    }

    #[test]
    fn query_route_small_matmul_f16_reports_selected_route() {
        let dev = Counting::new(CapabilityLevel::S2);
        let exec = Exec::deny_by_default(&dev);
        let cpu = Some(OptIn {
            allow_gpu_emulated: false,
            allow_cpu: true,
        });
        let gpu = Some(OptIn {
            allow_gpu_emulated: true,
            allow_cpu: false,
        });
        let r = exec
            .query_route_small_matmul(OpId::SmallMatmulF16, cpu, 2, 2, 2)
            .unwrap();
        assert_eq!(r.route, Some(Route::Cpu));
        assert!(r.f32_denormal.is_none());
        let r = exec
            .query_route_small_matmul(OpId::SmallMatmulF16, gpu, 2, 2, 2)
            .unwrap();
        assert_eq!(r.route, Some(Route::GpuEmulated));
        assert!(r.f32_denormal.is_none());
    }

    #[test]
    fn query_route_small_matmul_f32_selected_route_is_unsupported() {
        let dev = Counting::new(CapabilityLevel::S2);
        let exec = Exec::deny_by_default(&dev);
        let opt_in = OptIn {
            allow_gpu_emulated: true,
            allow_cpu: false,
        };
        let r = exec.query_route_small_matmul(OpId::SmallMatmulF32, Some(opt_in), 2, 2, 2);
        assert!(matches!(
            r,
            Err(ContractError::Unsupported {
                op: "query_route_small_matmul",
                ..
            })
        ));
    }

    fn cpu_only() -> Option<OptIn> {
        Some(OptIn {
            allow_gpu_emulated: false,
            allow_cpu: true,
        })
    }

    #[test]
    fn cpu_only_f32_report_is_preserve_and_matches_query() {
        let dev = Counting::new(CapabilityLevel::S2);
        let exec = Exec::deny_by_default(&dev);
        let mut c = [7.0f32; 4];
        let r = call_f32(&exec, cpu_only(), (2, 2, 2), (4, 4, 4), &mut c);
        let Ok(Outcome::Ran { report }) = r else {
            panic!("expected Ran, got {r:?}");
        };
        assert_eq!(report.route, Some(Route::Cpu));
        let judged = report.f32_denormal.expect("f32 judgment");
        assert_eq!(judged.behavior, F32DenormalBehavior::Preserve);
        assert_eq!(judged.basis, crate::report::F32DenormalBasis::Observed);
        let q = exec
            .query_route_small_matmul(OpId::SmallMatmulF32, cpu_only(), 2, 2, 2)
            .unwrap();
        assert_eq!(q, report);
        assert_eq!(c, [2.0; 4]);
    }

    #[test]
    fn f32_judgment_runs_once_and_f16_never() {
        let dev = Counting::new(CapabilityLevel::S2);
        let calls = Cell::new(0u32);
        let runner = |_: OpId, _: Route, input: &crate::denormal::ProbeInput| {
            calls.set(calls.get() + 1);
            let mut out = [0.0f32; 3];
            crate::cpu::small_matmul_f32(input, &[1.0; 256], 256, 1, &mut out);
            Ok(out)
        };
        let exec = Exec::deny_by_default(&dev).with_probe(&runner);
        let mut c = [7.0f32; 4];
        for _ in 0..2 {
            let r = call_f32(&exec, cpu_only(), (2, 2, 2), (4, 4, 4), &mut c);
            assert!(matches!(r, Ok(Outcome::Ran { .. })));
        }
        exec.query_route_small_matmul(OpId::SmallMatmulF32, cpu_only(), 2, 2, 2)
            .unwrap();
        assert_eq!(calls.get(), 1);
        let r = call_f16(&exec, cpu_only(), (2, 2, 2), (4, 4, 4), &mut c);
        assert!(matches!(r, Ok(Outcome::Ran { .. })));
        assert_eq!(calls.get(), 1);
        let fresh = Exec::deny_by_default(&dev).with_probe(&runner);
        let r = call_f16(&fresh, cpu_only(), (2, 2, 2), (4, 4, 4), &mut c);
        assert!(matches!(r, Ok(Outcome::Ran { .. })));
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn gpu_emulated_only_is_unsupported_and_c_untouched() {
        let dev = Counting::new(CapabilityLevel::S2);
        let exec = Exec::deny_by_default(&dev);
        let gpu = Some(OptIn {
            allow_gpu_emulated: true,
            allow_cpu: false,
        });
        let mut c = [7.0f32; 4];
        let r = call_f32(&exec, gpu, (2, 2, 2), (4, 4, 4), &mut c);
        assert!(matches!(
            r,
            Err(ContractError::Unsupported {
                op: "small_matmul_f32",
                ..
            })
        ));
        let r = call_f16(&exec, gpu, (2, 2, 2), (4, 4, 4), &mut c);
        assert!(matches!(
            r,
            Err(ContractError::Unsupported {
                op: "small_matmul_f16",
                ..
            })
        ));
        let r = exec.query_route_small_matmul(OpId::SmallMatmulF32, gpu, 2, 2, 2);
        assert!(matches!(r, Err(ContractError::Unsupported { .. })));
        assert_eq!(c, [7.0; 4]);
    }
}
