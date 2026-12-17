//! 上の層の下-2 の窓口 `UpperExec` を作る関数と既定の opt-in の統合テスト（TASK-2398）。
//!
//! 呼び出しを記録する試験用の device の上で、既定の値と契約の呼び出しの記録、CPU の経路の操作の出力を確かめる。
//! 既定と呼び出しごとの opt-in が、下-2 の `Exec` を直接呼んだ場合と同じ結果・出力・記録で届くことも確かめる。
//! 経路の報告・使えない理由・`Err`・計算の経路を持たない入口の `Unavailable` が、値のまま届くことも確かめる。

mod common;

use common::{Call, Overrides, Recorder};
use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, CapabilityQuery};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::feature_key::{
    FEATURE_SHADER_F16, FEATURE_SHADER_FLOAT32_ATOMIC, FEATURE_SUBGROUP,
};
use fandhe_silicon_exec::{
    AtomicAddOperands, Exec, F16FmaOperands, OpId, OptIn, Outcome, Route, SubgroupSumF32Operands,
    SubgroupSumU32Operands, UnavailableReason,
};
use fandhe_silicon_upper::{UpperDevice, UpperExec};

const COMBOS: [(bool, bool); 4] = [(false, false), (true, false), (false, true), (true, true)];

const fn opt_in(g: bool, c: bool) -> OptIn {
    OptIn {
        allow_gpu_emulated: g,
        allow_cpu: c,
    }
}

// UPPER-43
#[test]
fn exec_denies_by_default() {
    let rec = Recorder::new(Overrides::default());
    let exec = UpperDevice::new(&rec).exec();
    assert_eq!(
        exec.default_opt_in(),
        OptIn {
            allow_gpu_emulated: false,
            allow_cpu: false
        }
    );
    assert_eq!(exec.default_opt_in(), OptIn::default());
}

#[test]
fn exec_with_default_keeps_the_given_value() {
    let rec = Recorder::new(Overrides::default());
    let dev = UpperDevice::new(&rec);
    let execs: Vec<_> = COMBOS
        .iter()
        .map(|&(g, c)| dev.exec_with_default(opt_in(g, c)))
        .collect();
    for (exec, &(g, c)) in execs.iter().zip(COMBOS.iter()) {
        assert_eq!(exec.default_opt_in(), opt_in(g, c));
    }
}

#[test]
fn creating_exec_calls_no_contract_operation() {
    let rec = Recorder::new(Overrides::default());
    let dev = UpperDevice::new(&rec);
    let _ = dev.exec().default_opt_in();
    for &(g, c) in &COMBOS {
        let _ = dev.exec_with_default(opt_in(g, c)).default_opt_in();
    }
    assert!(rec.calls().is_empty());
}

fn assert_ran_on_cpu(
    outcome: Result<Outcome, fandhe_silicon_core::error::ContractError>,
    op: OpId,
) {
    match outcome {
        Ok(Outcome::Ran { report }) => {
            assert_eq!(report.op, op);
            assert_eq!(report.route, Some(Route::Cpu));
        }
        other => panic!("expected Ran, got {other:?}"),
    }
}

#[test]
fn cpu_route_operations_write_the_expected_values() {
    let rec = Recorder::new(Overrides::default());
    let exec = UpperDevice::new(&rec).exec();
    let only_cpu = Some(opt_in(false, true));

    let mut out = [0xFFFFu16; 2];
    let r = exec.f16_fma(
        only_cpu,
        2,
        F16FmaOperands::Host {
            a: &[0x3C00, 0x4000],
            b: &[0x4000, 0x4200],
            c: &[0x3C00, 0x3C00],
            out: &mut out,
        },
    );
    assert_ran_on_cpu(r, OpId::F16Fma);
    assert_eq!(out, [0x4200, 0x4700]);

    let mut out = [u32::MAX];
    let r = exec.subgroup_sum_u32(
        only_cpu,
        3,
        SubgroupSumU32Operands::Host {
            x: &[1, 2, 4],
            out: &mut out,
        },
    );
    assert_ran_on_cpu(r, OpId::SubgroupSumU32);
    assert_eq!(out, [7]);

    let mut out = [-1.0f32];
    let r = exec.subgroup_sum_f32(
        only_cpu,
        3,
        SubgroupSumF32Operands::Host {
            x: &[1.0, 2.5, 4.0],
            out: &mut out,
        },
    );
    assert_ran_on_cpu(r, OpId::SubgroupSumF32);
    assert_eq!(out, [7.5]);

    let mut out = [-1.0f32; 2];
    let r = exec.atomic_add(
        only_cpu,
        5,
        2,
        AtomicAddOperands::Host {
            x: &[1.0, 2.0, 3.0, 4.0, 5.0],
            out: &mut out,
        },
    );
    assert_ran_on_cpu(r, OpId::AtomicAdd);
    assert_eq!(out, [9.0, 6.0]);
}

#[test]
fn constant_unavailable_operations_report_no_route() {
    let rec = Recorder::new(Overrides::default());
    let exec = UpperDevice::new(&rec).exec();
    for &(g, c) in &COMBOS {
        let o = Some(opt_in(g, c));
        let cases = [
            (
                OpId::ExternalInteropSharedMemory,
                exec.external_interop_shared_memory(o),
            ),
            (OpId::HardwareRayTracing, exec.hardware_ray_tracing(o)),
            (OpId::UnifiedMemorySharing, exec.unified_memory_sharing(o)),
        ];
        for (op, outcome) in cases {
            match outcome {
                Ok(Outcome::Unavailable { report }) => {
                    assert_eq!(report.op, op);
                    assert_eq!(report.route, None);
                    assert_eq!(exec.query_route(op, o), Ok(report));
                }
                other => panic!("expected Unavailable, got {other:?}"),
            }
        }
    }
}

#[test]
fn query_route_matches_the_cpu_route_of_an_operation() {
    let rec = Recorder::new(Overrides::default());
    let exec = UpperDevice::new(&rec).exec();
    let report = exec
        .query_route(OpId::SubgroupSumU32, Some(opt_in(false, true)))
        .expect("query_route");
    assert_eq!(report.op, OpId::SubgroupSumU32);
    assert_eq!(report.route, Some(Route::Cpu));
}

#[test]
fn operation_errors_pass_through_unchanged() {
    let rec = Recorder::new(Overrides::default());
    let exec = UpperDevice::new(&rec).exec();
    let mut out = [0u16; 2];
    let r = exec.f16_fma(
        Some(opt_in(false, true)),
        3,
        F16FmaOperands::Host {
            a: &[0; 2],
            b: &[0; 2],
            c: &[0; 2],
            out: &mut out,
        },
    );
    assert!(r.is_err(), "length mismatch must be Err, got {r:?}");
}

fn query(level: CapabilityLevel, reason: Option<UnsupportedReason>) -> CapabilityQuery {
    CapabilityQuery {
        level,
        unsupported_reason: reason,
        evidence: None,
    }
}

fn unsupported() -> CapabilityQuery {
    query(
        CapabilityLevel::Unsupported,
        Some(UnsupportedReason::NotSupported),
    )
}

fn recorder_with(q: CapabilityQuery) -> Recorder {
    Recorder::new(Overrides {
        query_ex: Some(q),
        ..Overrides::default()
    })
}

/// 窓口と下-2 の `Exec` を同じ手順で呼ぶための包み。
enum Caller<'a> {
    Upper(UpperExec<'a>),
    Direct(Exec<'a>),
}

macro_rules! via {
    ($c:expr, $m:ident($($a:expr),*)) => {
        match $c {
            Caller::Upper(e) => e.$m($($a),*),
            Caller::Direct(e) => e.$m($($a),*),
        }
    };
}

const OPS: [&str; 4] = [
    "f16_fma",
    "subgroup_sum_u32",
    "subgroup_sum_f32",
    "atomic_add",
];
const OP_IDS: [OpId; 4] = [
    OpId::F16Fma,
    OpId::SubgroupSumU32,
    OpId::SubgroupSumF32,
    OpId::AtomicAdd,
];
/// `run_op` が各操作へ渡す要素数。
const ELEMENTS: [u64; 4] = [2, 3, 3, 5];
/// 呼び出しごとの上書きの 5 通り。
const OVERRIDES: [Option<OptIn>; 5] = [
    None,
    Some(opt_in(false, false)),
    Some(opt_in(true, false)),
    Some(opt_in(false, true)),
    Some(opt_in(true, true)),
];

/// 能力の問合せの差し替え 3 通り（非対応・S0・S2）。
fn levels() -> [CapabilityQuery; 3] {
    [
        unsupported(),
        query(CapabilityLevel::S0, None),
        query(CapabilityLevel::S2, None),
    ]
}

const FEATURES: [fandhe_silicon_core::capability::FeatureId; 4] = [
    FEATURE_SHADER_F16,
    FEATURE_SUBGROUP,
    FEATURE_SUBGROUP,
    FEATURE_SHADER_FLOAT32_ATOMIC,
];

/// 4 操作のうち `which` 番目を、番兵で埋めた出力で呼ぶ。出力はビット列で返す。
fn run_op(
    c: &Caller<'_>,
    which: usize,
    o: Option<OptIn>,
) -> (Result<Outcome, ContractError>, Vec<u32>) {
    run_op_n(c, which, o, ELEMENTS[which])
}

/// `run_op` の、要素数を指定できる形。列の長さは変えない。
fn run_op_n(
    c: &Caller<'_>,
    which: usize,
    o: Option<OptIn>,
    n: u64,
) -> (Result<Outcome, ContractError>, Vec<u32>) {
    match which {
        0 => {
            let mut out = [0xFFFFu16; 2];
            let r = via!(
                c,
                f16_fma(
                    o,
                    n,
                    F16FmaOperands::Host {
                        a: &[0x3C00, 0x4000],
                        b: &[0x4000, 0x4200],
                        c: &[0x3C00, 0x3C00],
                        out: &mut out,
                    }
                )
            );
            (r, out.iter().map(|&v| u32::from(v)).collect())
        }
        1 => {
            let mut out = [u32::MAX];
            let r = via!(
                c,
                subgroup_sum_u32(
                    o,
                    n,
                    SubgroupSumU32Operands::Host {
                        x: &[1, 2, 4],
                        out: &mut out,
                    }
                )
            );
            (r, out.to_vec())
        }
        2 => {
            let mut out = [-1.0f32];
            let r = via!(
                c,
                subgroup_sum_f32(
                    o,
                    n,
                    SubgroupSumF32Operands::Host {
                        x: &[1.0, 2.5, 4.0],
                        out: &mut out,
                    }
                )
            );
            (r, out.iter().map(|v| v.to_bits()).collect())
        }
        _ => {
            let mut out = [-1.0f32; 2];
            let r = via!(
                c,
                atomic_add(
                    o,
                    n,
                    2,
                    AtomicAddOperands::Host {
                        x: &[1.0, 2.0, 3.0, 4.0, 5.0],
                        out: &mut out,
                    }
                )
            );
            (r, out.iter().map(|v| v.to_bits()).collect())
        }
    }
}

fn sentinel(which: usize) -> Vec<u32> {
    match which {
        0 => vec![0xFFFF; 2],
        1 => vec![u32::MAX],
        2 => vec![(-1.0f32).to_bits()],
        _ => vec![(-1.0f32).to_bits(); 2],
    }
}

fn assert_denied(r: &Result<Outcome, ContractError>, label: &str) {
    match r {
        Ok(Outcome::Unavailable { report }) => {
            assert_eq!(report.route, None, "{label}");
            assert_eq!(
                report.fallback_reason,
                Some(UnavailableReason::OptInNotGiven),
                "{label}"
            );
        }
        other => panic!("{label}: expected Unavailable, got {other:?}"),
    }
}

// UPPER-39・UPPER-43
#[test]
fn default_exec_denies_fallback_without_override() {
    let rec = recorder_with(unsupported());
    let exec = Caller::Upper(UpperDevice::new(&rec).exec());
    for (which, name) in OPS.iter().enumerate() {
        let (r, out) = run_op(&exec, which, None);
        assert_denied(&r, name);
        assert_eq!(out, sentinel(which), "{name}: output must stay untouched");
    }
    assert!(
        !rec.calls().iter().any(|c| matches!(c, Call::Submit { .. })),
        "no submit expected"
    );
}

// UPPER-39・UPPER-43
#[test]
fn deny_override_never_runs_a_fallback() {
    for &(g, c) in &COMBOS {
        let rec = recorder_with(unsupported());
        let exec = Caller::Upper(UpperDevice::new(&rec).exec_with_default(opt_in(g, c)));
        for (which, name) in OPS.iter().enumerate() {
            let (r, out) = run_op(&exec, which, Some(opt_in(false, false)));
            let label = format!("{name} default=({g},{c})");
            assert_denied(&r, &label);
            assert_eq!(out, sentinel(which), "{label}: output must stay untouched");
        }
    }
}

// UPPER-41・UPPER-42
#[test]
fn opt_in_results_match_direct_exec() {
    let (mut unavailable, mut ran, mut failed) = (0, 0, 0);
    for &(dg, dc) in &COMBOS {
        for o in OVERRIDES {
            for (li, &q) in levels().iter().enumerate() {
                for (which, name) in OPS.iter().enumerate() {
                    let label = format!("op={name} default=({dg},{dc}) override={o:?} level#{li}");
                    let rec_u = recorder_with(q);
                    let rec_d = recorder_with(q);
                    let upper =
                        Caller::Upper(UpperDevice::new(&rec_u).exec_with_default(opt_in(dg, dc)));
                    let direct = Caller::Direct(Exec::new(&rec_d, opt_in(dg, dc)));
                    let (ru, ou) = run_op(&upper, which, o);
                    let (rd, od) = run_op(&direct, which, o);
                    assert_eq!(ru, rd, "{label}: result");
                    assert_eq!(ou, od, "{label}: output");
                    assert_eq!(rec_u.calls(), rec_d.calls(), "{label}: calls");
                    assert_eq!(
                        rec_u.calls(),
                        vec![Call::QueryEx {
                            feature: FEATURES[which]
                        }],
                        "{label}: calls"
                    );
                    match ru {
                        Ok(Outcome::Unavailable { .. }) => unavailable += 1,
                        Ok(Outcome::Ran { .. }) => ran += 1,
                        Err(_) => failed += 1,
                    }
                }
            }
        }
    }
    assert_eq!((unavailable, ran, failed), (40, 40, 160));
}

// UPPER-39・UPPER-43
#[test]
fn override_applies_to_one_call_only() {
    let rec = recorder_with(unsupported());
    let exec = UpperDevice::new(&rec).exec();
    let before = exec.default_opt_in();
    let caller = Caller::Upper(exec);
    let steps = [None, Some(opt_in(false, true)), None];
    let mut kinds = Vec::new();
    for o in steps {
        let (r, _) = run_op(&caller, 1, o);
        kinds.push(match r {
            Ok(Outcome::Unavailable { .. }) => "unavailable",
            Ok(Outcome::Ran { .. }) => "ran",
            Err(_) => "err",
        });
        if let Caller::Upper(e) = &caller {
            assert_eq!(e.default_opt_in(), before);
        }
    }
    assert_eq!(kinds, ["unavailable", "ran", "unavailable"]);
}

// UPPER-39・UPPER-43
#[test]
fn deny_override_wins_over_permissive_default() {
    let rec = recorder_with(unsupported());
    let caller = Caller::Upper(UpperDevice::new(&rec).exec_with_default(opt_in(false, true)));
    let (r, out) = run_op(&caller, 1, Some(opt_in(false, false)));
    assert_denied(&r, "deny override");
    assert_eq!(out, sentinel(1));
    let (r, out) = run_op(&caller, 1, None);
    match r {
        Ok(Outcome::Ran { report }) => assert_eq!(report.route, Some(Route::Cpu)),
        other => panic!("expected Ran, got {other:?}"),
    }
    assert_eq!(out, vec![7]);
}

// UPPER-41・UPPER-42
#[test]
fn query_route_reports_match_direct_exec() {
    // 内訳の並びは（なし・Native・GpuEmulated・Cpu・Err）。
    let mut counts = [0usize; 5];
    for &(dg, dc) in &COMBOS {
        for o in OVERRIDES {
            for (li, &q) in levels().iter().enumerate() {
                for (which, &op) in OP_IDS.iter().enumerate() {
                    let label = format!("op={op:?} default=({dg},{dc}) override={o:?} level#{li}");
                    let rec_u = recorder_with(q);
                    let rec_d = recorder_with(q);
                    let upper = UpperDevice::new(&rec_u).exec_with_default(opt_in(dg, dc));
                    let direct = Exec::new(&rec_d, opt_in(dg, dc));
                    let ru = upper.query_route(op, o);
                    let rd = direct.query_route(op, o);
                    assert_eq!(ru, rd, "{label}: report");
                    assert_eq!(rec_u.calls(), rec_d.calls(), "{label}: calls");
                    assert_eq!(
                        rec_u.calls(),
                        vec![Call::QueryEx {
                            feature: FEATURES[which]
                        }],
                        "{label}: calls"
                    );
                    let slot = match ru {
                        Ok(r) => match r.route {
                            None => 0,
                            Some(Route::Native) => 1,
                            Some(Route::GpuEmulated) => 2,
                            Some(Route::Cpu) => 3,
                        },
                        Err(_) => 4,
                    };
                    counts[slot] += 1;
                }
            }
        }
    }
    assert_eq!(counts, [40, 40, 40, 40, 80]);
}

// UPPER-41・UPPER-42
#[test]
fn query_route_reports_gpu_emulated_for_f16_fma() {
    let rec = recorder_with(unsupported());
    let exec = UpperDevice::new(&rec).exec();
    let report = exec
        .query_route(OpId::F16Fma, Some(opt_in(true, false)))
        .expect("query_route");
    assert_eq!(report.op, OpId::F16Fma);
    assert_eq!(report.route, Some(Route::GpuEmulated));
    assert_eq!(
        report.native_reason,
        Some(UnavailableReason::CapabilityUnsupported(Some(
            UnsupportedReason::NotSupported
        )))
    );
    assert_eq!(report.fallback_reason, None);
    assert_eq!(report.observed_level, Some(CapabilityLevel::Unsupported));
    assert_eq!(report.f32_denormal, None);
}

// UPPER-41・UPPER-42
#[test]
fn native_reason_and_observed_level_pass_through() {
    let unsupported_with = |reason| query(CapabilityLevel::Unsupported, reason);
    let cases = [
        (
            unsupported_with(Some(UnsupportedReason::NotSupported)),
            UnavailableReason::CapabilityUnsupported(Some(UnsupportedReason::NotSupported)),
            CapabilityLevel::Unsupported,
        ),
        (
            unsupported_with(Some(UnsupportedReason::NoApi)),
            UnavailableReason::CapabilityUnsupported(Some(UnsupportedReason::NoApi)),
            CapabilityLevel::Unsupported,
        ),
        (
            unsupported_with(Some(UnsupportedReason::ProvidedBySameGpu {
                backend: BackendKind::Vulkan,
            })),
            UnavailableReason::CapabilityUnsupported(Some(UnsupportedReason::ProvidedBySameGpu {
                backend: BackendKind::Vulkan,
            })),
            CapabilityLevel::Unsupported,
        ),
        (
            unsupported_with(None),
            UnavailableReason::CapabilityUnsupported(None),
            CapabilityLevel::Unsupported,
        ),
        (
            query(CapabilityLevel::S0, None),
            UnavailableReason::CapabilityUnknown,
            CapabilityLevel::S0,
        ),
        (
            query(CapabilityLevel::S1, None),
            UnavailableReason::CapabilityUnknown,
            CapabilityLevel::S1,
        ),
    ];
    let overrides = [
        (opt_in(false, false), None),
        (opt_in(false, true), Some(Route::Cpu)),
    ];
    for (q, native, level) in cases {
        for (o, route) in overrides {
            for (which, &op) in OP_IDS.iter().enumerate() {
                let label = format!("op={op:?} query={q:?} override={o:?}");
                let rec = recorder_with(q);
                let exec = UpperDevice::new(&rec).exec();
                let from_query = exec.query_route(op, Some(o)).expect("query_route");
                let caller = Caller::Upper(exec);
                let (r, _) = run_op(&caller, which, Some(o));
                let from_entry = match r {
                    Ok(outcome) => *outcome.report(),
                    other => panic!("{label}: expected Ok, got {other:?}"),
                };
                for (what, report) in [("query_route", from_query), ("entry", from_entry)] {
                    assert_eq!(report.op, op, "{label}: {what}");
                    assert_eq!(report.route, route, "{label}: {what}");
                    assert_eq!(report.native_reason, Some(native), "{label}: {what}");
                    assert_eq!(report.observed_level, Some(level), "{label}: {what}");
                }
            }
        }
    }
}

// UPPER-41・UPPER-42
#[test]
fn operation_reports_match_query_route() {
    let (mut matched, mut failed) = (0, 0);
    for &(dg, dc) in &COMBOS {
        for o in OVERRIDES {
            for (li, &q) in levels().iter().enumerate() {
                for (which, &op) in OP_IDS.iter().enumerate() {
                    let label = format!("op={op:?} default=({dg},{dc}) override={o:?} level#{li}");
                    let rec = recorder_with(q);
                    let exec = UpperDevice::new(&rec).exec_with_default(opt_in(dg, dc));
                    let from_query = exec.query_route(op, o);
                    let caller = Caller::Upper(exec);
                    let (r, _) = run_op(&caller, which, o);
                    match r {
                        Ok(outcome) => {
                            assert_eq!(from_query, Ok(*outcome.report()), "{label}");
                            match outcome {
                                Outcome::Ran { report } => {
                                    assert!(report.route.is_some(), "{label}")
                                }
                                Outcome::Unavailable { report } => {
                                    assert_eq!(report.route, None, "{label}");
                                }
                            }
                            matched += 1;
                        }
                        Err(_) => failed += 1,
                    }
                }
            }
        }
    }
    assert_eq!((matched, failed), (80, 160));
}

// UPPER-41・UPPER-42
#[test]
fn zero_elements_error_matches_direct_exec() {
    for &(dg, dc) in &COMBOS {
        for o in OVERRIDES {
            for (which, name) in OPS.iter().enumerate() {
                let label = format!("op={name} default=({dg},{dc}) override={o:?}");
                let rec_u = Recorder::new(Overrides::default());
                let rec_d = Recorder::new(Overrides::default());
                let upper =
                    Caller::Upper(UpperDevice::new(&rec_u).exec_with_default(opt_in(dg, dc)));
                let direct = Caller::Direct(Exec::new(&rec_d, opt_in(dg, dc)));
                let (ru, ou) = run_op_n(&upper, which, o, 0);
                let (rd, od) = run_op_n(&direct, which, o, 0);
                assert!(
                    matches!(ru, Err(ContractError::InvalidArgument(_))),
                    "{label}: {ru:?}"
                );
                assert_eq!(ru, rd, "{label}: result");
                assert_eq!(ou, sentinel(which), "{label}: output must stay untouched");
                assert_eq!(ou, od, "{label}: output");
                assert!(rec_u.calls().is_empty(), "{label}: calls");
                assert!(rec_d.calls().is_empty(), "{label}: calls");
            }
        }
    }
}

// UPPER-41・UPPER-42
#[test]
fn gpu_only_error_matches_direct_exec() {
    let gpu_only = Some(opt_in(true, false));
    for (which, name) in OPS.iter().enumerate() {
        let rec_u = recorder_with(unsupported());
        let rec_d = recorder_with(unsupported());
        let upper = Caller::Upper(UpperDevice::new(&rec_u).exec());
        let direct = Caller::Direct(Exec::deny_by_default(&rec_d));
        let (ru, ou) = run_op(&upper, which, gpu_only);
        let (rd, od) = run_op(&direct, which, gpu_only);
        assert_eq!(
            ru,
            Err(ContractError::Unsupported {
                op: name,
                backend: BackendKind::Metal
            }),
            "{name}"
        );
        assert_eq!(ru, rd, "{name}: result");
        assert_eq!(ou, sentinel(which), "{name}: output must stay untouched");
        assert_eq!(ou, od, "{name}: output");
    }
}

// UPPER-41・UPPER-42
#[test]
fn constant_unavailable_operations_ignore_opt_in_and_capability() {
    for &(dg, dc) in &COMBOS {
        for o in OVERRIDES {
            for q in [unsupported(), query(CapabilityLevel::S2, None)] {
                let rec = recorder_with(q);
                let exec = UpperDevice::new(&rec).exec_with_default(opt_in(dg, dc));
                let cases = [
                    (
                        OpId::ExternalInteropSharedMemory,
                        exec.external_interop_shared_memory(o),
                    ),
                    (OpId::HardwareRayTracing, exec.hardware_ray_tracing(o)),
                    (OpId::UnifiedMemorySharing, exec.unified_memory_sharing(o)),
                ];
                for (op, outcome) in cases {
                    let label = format!("op={op:?} default=({dg},{dc}) override={o:?} query={q:?}");
                    let Ok(Outcome::Unavailable { report }) = outcome else {
                        panic!("{label}: expected Unavailable, got {outcome:?}");
                    };
                    assert_eq!(report.op, op, "{label}");
                    assert_eq!(report.route, None, "{label}");
                    assert_eq!(
                        report.native_reason,
                        Some(UnavailableReason::SemanticsNotPreservable),
                        "{label}"
                    );
                    assert_eq!(
                        report.fallback_reason,
                        Some(UnavailableReason::SemanticsNotPreservable),
                        "{label}"
                    );
                    assert_eq!(report.observed_level, None, "{label}");
                }
                assert!(rec.calls().is_empty(), "calls must stay empty");
            }
        }
    }
}
