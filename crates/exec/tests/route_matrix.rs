//! 4 つの操作の経路の選び方と、走らせる口の呼び出しを、表の形で照らす試験（TASK-934 のポインタ）。
//! feature `native-blocking-wait`・`fault-injection` のビルドにだけ在る（`Cargo.toml` の `[[test]]`）。
//!
//! 偽のカーネルの口を持つ `common::memory_probe::MemoryProbe` を使い、GPU を要らない。
//! opt-in の 4 通りと、そのまま・`force_unsupported`・鍵ごとの能力の差し替えの組を通す。
//! 期待する経路は `select` の選び方を読んで表に手で書き、コードの関数からは計算しない。
//! 本体の値の正しさ（端数・拒否・解放）は `device_gpu_host` が見るので、ここでは見ない。

#![cfg(all(feature = "native-blocking-wait", feature = "fault-injection"))]

mod common;
#[path = "../../core/tests/common/policy_mocks.rs"]
mod policy_mocks;

use common::memory_probe::{KernelScript, MemoryProbe};
use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, CapabilityQuery, FeatureId};
use fandhe_silicon_core::decision::{
    DataScale, Decision, DecisionInput, Residency, RouteCandidate, RouteOutput, ScalarKind, decide,
};
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::feature_key::{
    FEATURE_SHADER_F16, FEATURE_SHADER_FLOAT32_ATOMIC, FEATURE_SUBGROUP,
};
use fandhe_silicon_core::native_kernel::{NativeKernelOp, NativeKernelRoute};
use fandhe_silicon_exec::{
    AtomicAddOperands, Exec, F16FmaOperands, OpId, OptIn, Outcome, Route, RouteReport,
    SubgroupSumF32Operands, SubgroupSumU32Operands, UnavailableReason,
};
use policy_mocks::{Degrading, FailFastError, PrimarySlot, route_or_fail};

const N: usize = 1_000;
const M: usize = 64;
const BLOCKS: usize = 4;

const OPS: [OpId; 4] = [
    OpId::F16Fma,
    OpId::SubgroupSumU32,
    OpId::SubgroupSumF32,
    OpId::AtomicAdd,
];

const fn opt(g: bool, c: bool) -> OptIn {
    OptIn {
        allow_gpu_emulated: g,
        allow_cpu: c,
    }
}

/// opt-in の 4 通り。順は なし・G だけ・C だけ・両方 で、`State::routes` の欄の順と同じ。
const OPT_INS: [OptIn; 4] = [
    opt(false, false),
    opt(true, false),
    opt(false, true),
    opt(true, true),
];

const NATIVE: [Option<Route>; 4] = [Some(Route::Native); 4];
const FALLBACK: [Option<Route>; 4] = [
    None,
    Some(Route::GpuEmulated),
    Some(Route::Cpu),
    Some(Route::GpuEmulated),
];

/// 対象の操作の能力の状態の作り方。
#[derive(Clone, Copy, Debug)]
enum Setup {
    /// 全部の鍵がこの段階。
    AsIs,
    /// 全部の鍵が `S2` で、対象の操作に `force_unsupported` を当てる。
    Forced,
    /// 全部の鍵が `S2` で、対象の操作の鍵だけをこの段階に差し替える。
    Override,
}

/// 表の 1 行。期待は手で書いた値。
#[derive(Clone, Copy, Debug)]
struct State {
    setup: Setup,
    /// 対象の操作の報告の `observed_level`。
    level: CapabilityLevel,
    routes: [Option<Route>; 4],
    /// 経路が `Route::Native` でないときの `native_reason`。
    native_reason: Option<UnavailableReason>,
}

const STATES: [State; 6] = [
    State {
        setup: Setup::AsIs,
        level: CapabilityLevel::S2,
        routes: NATIVE,
        native_reason: None,
    },
    State {
        setup: Setup::AsIs,
        level: CapabilityLevel::S3,
        routes: NATIVE,
        native_reason: None,
    },
    State {
        setup: Setup::Forced,
        level: CapabilityLevel::S2,
        routes: FALLBACK,
        native_reason: Some(UnavailableReason::ForcedUnsupported),
    },
    State {
        setup: Setup::Override,
        level: CapabilityLevel::Unsupported,
        routes: FALLBACK,
        native_reason: Some(UnavailableReason::CapabilityUnsupported(Some(
            UnsupportedReason::NotSupported,
        ))),
    },
    State {
        setup: Setup::Override,
        level: CapabilityLevel::S0,
        routes: FALLBACK,
        native_reason: Some(UnavailableReason::CapabilityUnknown),
    },
    State {
        setup: Setup::Override,
        level: CapabilityLevel::S1,
        routes: FALLBACK,
        native_reason: Some(UnavailableReason::CapabilityUnknown),
    },
];

const fn query(level: CapabilityLevel) -> CapabilityQuery {
    let unsupported_reason = match level {
        CapabilityLevel::Unsupported => Some(UnsupportedReason::NotSupported),
        _ => None,
    };
    CapabilityQuery {
        level,
        unsupported_reason,
        evidence: None,
    }
}

/// 操作が引く能力の鍵。subgroup の 2 操作は同じ鍵。
fn key_of(op: OpId) -> FeatureId {
    match op {
        OpId::F16Fma => FEATURE_SHADER_F16,
        OpId::SubgroupSumU32 | OpId::SubgroupSumF32 => FEATURE_SUBGROUP,
        _ => FEATURE_SHADER_FLOAT32_ATOMIC,
    }
}

fn kernel_op(op: OpId) -> NativeKernelOp {
    match op {
        OpId::F16Fma => NativeKernelOp::F16Fma,
        OpId::SubgroupSumU32 => NativeKernelOp::SubgroupSumU32,
        OpId::SubgroupSumF32 => NativeKernelOp::SubgroupSumF32,
        _ => NativeKernelOp::AtomicAdd,
    }
}

/// 呼び出しの出力の列。呼ぶ前は番兵の値。
#[derive(Clone, Debug, PartialEq)]
enum Out {
    F16(Vec<u16>),
    U32(Vec<u32>),
    F32(Vec<f32>),
}

fn sentinel(op: OpId) -> Out {
    match op {
        OpId::F16Fma => Out::F16(vec![0xBEEF; N]),
        OpId::SubgroupSumU32 => Out::U32(vec![7; BLOCKS]),
        OpId::SubgroupSumF32 => Out::F32(vec![7.0; BLOCKS]),
        _ => Out::F32(vec![7.0; M]),
    }
}

/// `op` を host の形で呼び、入口の報告と、走ったかと、出力の列を返す。opt-in は `exec` の既定。
fn call(exec: &Exec<'_>, op: OpId) -> (RouteReport, bool, Out) {
    let mut out = sentinel(op);
    let n = N as u64;
    let result = match &mut out {
        Out::F16(out) => {
            let a = vec![0x3C00_u16; N];
            exec.f16_fma(
                None,
                n,
                F16FmaOperands::Host {
                    a: &a,
                    b: &a,
                    c: &a,
                    out,
                },
            )
        }
        Out::U32(out) => {
            let x = vec![3_u32; N];
            exec.subgroup_sum_u32(None, n, SubgroupSumU32Operands::Host { x: &x, out })
        }
        Out::F32(out) => {
            let x = vec![1.0_f32; N];
            if op == OpId::SubgroupSumF32 {
                exec.subgroup_sum_f32(None, n, SubgroupSumF32Operands::Host { x: &x, out })
            } else {
                exec.atomic_add(None, n, M as u64, AtomicAddOperands::Host { x: &x, out })
            }
        }
    };
    match result.unwrap() {
        Outcome::Ran { report } => (report, true, out),
        Outcome::Unavailable { report } => (report, false, out),
    }
}

/// 偽のカーネルの口が `route` の印を書くようにする。出力は書かないので、走れば 0 が写る。
fn script_for(probe: &MemoryProbe, route: Route) {
    let marker = match route {
        Route::Native => 0x4E,
        _ => 0x47,
    };
    probe.set_kernels(KernelScript {
        output: Vec::new(),
        marker: Some(marker),
    });
}

/// `op` を 1 回、問い合わせてから呼び、経路・報告の一致・口の呼び出し・出力を照らして報告を返す。
///
/// `expected` が `Route::Cpu` か無しのときは、問い合わせと入口を合わせた記録が空であることを見る。
/// `Route::Native`・`Route::GpuEmulated` のときは、f32 の 2 操作の非正規化数の判定が問い合わせで口を使うので、
/// その記録を捨ててから入口の呼び出しだけを数える。
fn check_call(
    probe: &MemoryProbe,
    exec: &Exec<'_>,
    op: OpId,
    expected: Option<Route>,
    ctx: &str,
) -> RouteReport {
    probe.take_runs();
    let gpu = match expected {
        Some(route @ (Route::Native | Route::GpuEmulated)) => Some(route),
        _ => None,
    };
    let queue_before = probe.queue_calls();
    let (report, ran, out) = match gpu {
        Some(route) => {
            // 判定の出力は全部 0 で、印は書かない。
            probe.set_kernels(KernelScript::default());
            let before = exec.query_route(op, None).unwrap();
            probe.take_runs();
            script_for(probe, route);
            let (report, ran, out) = call(exec, op);
            assert_eq!(before, report, "{ctx}: query_route");
            let runs = probe.take_runs();
            assert_eq!(runs.len(), 1, "{ctx}: runs");
            let route = match route {
                Route::Native => NativeKernelRoute::Native,
                _ => NativeKernelRoute::GpuEmulated,
            };
            assert_eq!(runs[0].request.route, route, "{ctx}: request route");
            assert_eq!(runs[0].request.op, kernel_op(op), "{ctx}: request op");
            (report, ran, out)
        }
        None => {
            // 口を持つ device のままで、1 回も呼ばれないことを見る。
            script_for(probe, Route::Native);
            let ((before, (report, ran, out)), calls) =
                probe.record(|| (exec.query_route(op, None).unwrap(), call(exec, op)));
            assert_eq!(before, report, "{ctx}: query_route");
            assert_eq!(calls, Vec::new(), "{ctx}: memory calls");
            assert_eq!(probe.queue_calls(), queue_before, "{ctx}: queue calls");
            assert_eq!(probe.take_runs().len(), 0, "{ctx}: runs");
            (report, ran, out)
        }
    };
    assert_eq!(report.op, op, "{ctx}");
    assert_eq!(report.route, expected, "{ctx}: route");
    assert_eq!(ran, expected.is_some(), "{ctx}: outcome");
    assert_eq!(out == sentinel(op), expected.is_none(), "{ctx}: output");
    assert_eq!(probe.live(), 0, "{ctx}: live buffers");
    report
}

#[test]
fn routes_follow_the_table_for_every_operation_and_opt_in() {
    let mut cells = 0;
    for target in OPS {
        for state in STATES {
            for (column, opt_in) in OPT_INS.into_iter().enumerate() {
                let ctx = format!("{target:?} {:?} {:?} {opt_in:?}", state.setup, state.level);
                let probe = MemoryProbe::new();
                probe.set_query(query(CapabilityLevel::S2));
                match state.setup {
                    Setup::AsIs => probe.set_query(query(state.level)),
                    Setup::Forced => {}
                    Setup::Override => probe.set_query_for(key_of(target), query(state.level)),
                }
                let mut exec = Exec::new(&probe, opt_in);
                if matches!(state.setup, Setup::Forced) {
                    exec = exec.force_unsupported(target);
                }
                let answers = || OPS.map(|op| probe.query_ex(key_of(op)));
                let before = answers();

                let expected = state.routes[column];
                let report = check_call(&probe, &exec, target, expected, &ctx);
                let native_reason = match expected {
                    Some(Route::Native) => None,
                    _ => state.native_reason,
                };
                assert_eq!(report.native_reason, native_reason, "{ctx}: native reason");
                let fallback_reason = match expected {
                    None => Some(UnavailableReason::OptInNotGiven),
                    Some(_) => None,
                };
                assert_eq!(report.fallback_reason, fallback_reason, "{ctx}: fallback");
                assert_eq!(report.observed_level, Some(state.level), "{ctx}: level");
                cells += 1;

                // ほかの 3 つの操作。鍵の差し替えは同じ鍵の操作にも効く。そのままの状態は全部の鍵が同じ段階。
                for other in OPS.into_iter().filter(|op| *op != target) {
                    let shares_key =
                        matches!(state.setup, Setup::Override) && key_of(other) == key_of(target);
                    let expected = if shares_key {
                        state.routes[column]
                    } else {
                        Some(Route::Native)
                    };
                    check_call(
                        &probe,
                        &exec,
                        other,
                        expected,
                        &format!("{ctx} -> {other:?}"),
                    );
                }

                assert_eq!(answers(), before, "{ctx}: capability answers");
            }
        }
    }
    assert_eq!(cells, 96);
}

/// 決定表の 1 件の結果と、2 つの模擬が受けた値。
type Policy = (Decision, Result<RouteCandidate, FailFastError>, PrimarySlot);

/// `level` をデータの規模 2 × 置き場 3 × 数の型 3 の入力で決定表に通し、2 つの模擬に渡す。
fn policies(feature: FeatureId, level: CapabilityLevel) -> (Vec<Policy>, Degrading) {
    let mut degrading = Degrading::default();
    let mut rows = Vec::new();
    for scale in [DataScale::Small, DataScale::Large] {
        for residency in [
            Residency::HostOnly,
            Residency::DeviceResident,
            Residency::Unified,
        ] {
            for scalar in [ScalarKind::F32, ScalarKind::F16, ScalarKind::I8] {
                let decision = decide(DecisionInput::new(level, scale, residency, scalar));
                rows.push((
                    decision,
                    route_or_fail(decision),
                    degrading.slot(feature, decision),
                ));
            }
        }
    }
    (rows, degrading)
}

#[test]
fn decision_and_both_policies_agree_under_every_opt_in() {
    // 段階と、18 件のうち経路の候補が出る件数。
    let levels = [
        (CapabilityLevel::Unsupported, 0),
        (CapabilityLevel::S0, 0),
        (CapabilityLevel::S1, 0),
        (CapabilityLevel::S2, 0),
        (CapabilityLevel::S3, 0),
        (CapabilityLevel::S4, 0),
        (CapabilityLevel::S5, 9),
        (CapabilityLevel::S6, 9),
    ];
    for (level, routed) in levels {
        for op in OPS {
            let mut first: Option<Vec<Policy>> = None;
            for opt_in in OPT_INS {
                let ctx = format!("{op:?} {level:?} {opt_in:?}");
                let probe = MemoryProbe::new();
                probe.set_query(query(level));
                probe.set_kernels(KernelScript::default());
                let exec = Exec::new(&probe, opt_in);
                let answer = probe.query_ex(key_of(op));

                // 決定表に渡すのは、下-2 の報告が持つ段階。
                let observed = exec.query_route(op, None).unwrap().observed_level.unwrap();
                assert_eq!(observed, level, "{ctx}");
                let (rows, degrading) = policies(key_of(op), observed);
                assert_eq!(rows.len(), 18, "{ctx}");
                let mut unavailable = Vec::new();
                for (decision, fail_fast, slot) in &rows {
                    match decision.output {
                        RouteOutput::Route(candidate) => {
                            assert_eq!(*fail_fast, Ok(candidate), "{ctx}");
                            assert_eq!(*slot, PrimarySlot::Route(candidate), "{ctx}");
                        }
                        _ => {
                            assert_eq!(*fail_fast, Err(FailFastError::NoRoute(*decision)), "{ctx}");
                            assert_eq!(*slot, PrimarySlot::Unavailable, "{ctx}");
                            unavailable.push(*decision);
                        }
                    }
                }
                assert_eq!(rows.len() - unavailable.len(), routed, "{ctx}");
                let events: Vec<Decision> = degrading.events().iter().map(|e| e.decision).collect();
                assert_eq!(events, unavailable, "{ctx}");

                // 入口を呼ぶ。走る経路には、その経路の印を書く口を用意する。
                if let Some(route) = exec.query_route(op, None).unwrap().route {
                    script_for(&probe, route);
                }
                let (report, _, _) = call(&exec, op);
                let after = report.observed_level.unwrap();
                assert_eq!(policies(key_of(op), after).0, rows, "{ctx}: after the call");
                assert_eq!(probe.query_ex(key_of(op)), answer, "{ctx}: answer");

                match &first {
                    Some(first) => assert_eq!(&rows, first, "{ctx}: opt-in"),
                    None => first = Some(rows),
                }
            }
        }
    }
}
