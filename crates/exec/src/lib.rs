//! fandhe-silicon の下-2 crate（共通の操作と代わりの実行）。
//!
//! `fandhe-silicon-core` の共通型だけに依存し、下-1 の背後実装を共通型経由で呼び出す。
//! 能力が無い場合の代わりの実行もここで扱う。
//!
//! 公開の型は opt-in の印 [`OptIn`]、経路 [`Route`]、操作の識別子 [`OpId`]、
//! 使えない理由 [`UnavailableReason`]、
//! 経路の報告 [`RouteReport`]（f32 の非正規化数の項 [`F32DenormalReport`]・
//! [`F32DenormalBehavior`]・[`F32DenormalBasis`]）、結果の値 [`Outcome`]、
//! 列の渡し方 [`F16FmaOperands`]・[`SubgroupSumU32Operands`]・[`SubgroupSumF32Operands`]・
//! [`AtomicAddOperands`]、
//! device を借りて既定の印を持つ下-2 の値 [`Exec`] とその 7 つの入口（`docs/spec/05-tasks.md` の TASK-919）、
//! 入口を呼ぶ前に経路の報告を返す `Exec::query_route`（同 TASK-920）。
//! 4 つの入口は最初に要素数と出力の数を検査する（同 TASK-924）。
//! `Exec::f16_fma` は CPU の経路で host の列に計算する（同 TASK-930）。
//! `Exec::subgroup_sum_u32`・`Exec::subgroup_sum_f32` も CPU の経路で host の列に計算する（同 TASK-931）。
//! `Exec::atomic_add` も CPU の経路で host の列に計算する（同 TASK-932）。
//! feature `native-blocking-wait` の下では、4 つの入口は CPU の経路で device の buffer の列も読み出して計算し書き戻す（同 TASK-260）。
//! 同じ feature の下で、経路が `Native`・`GpuEmulated` の host の列と device の列は、device の `native_kernels()` で走らせる（同 TASK-933）。
//! feature `fault-injection` の下では、指定した操作で `Native` を候補に入れない `Exec::force_unsupported` と
//! 理由の値 `UnavailableReason::ForcedUnsupported` を持つ（同 TASK-921）。
//! 同じ feature の下で、`Exec::inject_denormal` と判定の値 `DenormalInjection`、
//! 報告の根拠の値 `F32DenormalBasis::Injected` も持つ（同 TASK-921）。
//! 計算の経路を持たない 2 つの入口 `Exec::integer_dot_product`・`Exec::atomic_outside_add` と理由の値 `UnavailableReason::OutsideVocabulary` も持つ（同 TASK-927）。
//! 3 つの入口 `Exec::external_interop_shared_memory`・`Exec::hardware_ray_tracing`・`Exec::unified_memory_sharing` は報告つきの `Ok(Outcome::Unavailable { .. })` を返し、識別子の一覧 `SEMANTICS_NOT_PRESERVABLE` を持つ（同 TASK-926）。
//! 小さな行列積の 2 つの入口 `Exec::small_matmul_f32`・`Exec::small_matmul_f16` と列の型
//! [`SmallMatmulF32Operands`]・[`SmallMatmulF16Operands`] も持つ（同 TASK-2171）。
//! 事前の問い合わせ `Exec::query_route_small_matmul` は、m・k・n を受けてこの 2 つの入口の経路の報告を返す（同 TASK-2171）。
#![forbid(unsafe_code)]

mod binary16;
mod cpu;
mod denormal;
#[cfg(test)]
mod denormal_tests;
#[cfg(feature = "native-blocking-wait")]
mod device_cpu;
#[cfg(feature = "native-blocking-wait")]
mod device_gpu;
mod entry;
#[cfg(feature = "fault-injection")]
mod hooks;
mod length;
mod operands;
mod opt_in;
mod report;
mod route;
mod select;

pub use entry::Exec;
pub use operands::{
    AtomicAddOperands, F16FmaOperands, SmallMatmulF16Operands, SmallMatmulF32Operands,
    SubgroupSumF32Operands, SubgroupSumU32Operands,
};
pub use opt_in::OptIn;
#[cfg(feature = "fault-injection")]
pub use report::DenormalInjection;
pub use report::{F32DenormalBasis, F32DenormalBehavior, F32DenormalReport, Outcome, RouteReport};
pub use route::{OpId, Route, UnavailableReason};

pub use route::SEMANTICS_NOT_PRESERVABLE;
