//! 上の層の下-2 の窓口 `UpperExec` を作る関数と既定の opt-in の統合テスト（TASK-2398）。
//!
//! 呼び出しを記録する試験用の device の上で、既定の値と契約の呼び出しの記録、CPU の経路の操作の出力を確かめる。
//! 既定と呼び出しごとの opt-in が、下-2 の `Exec` を直接呼んだ場合と同じ結果・出力・記録で届くことも確かめる。

mod common;

use common::{Call, Overrides, Recorder};
use fandhe_silicon_core::capability::{CapabilityLevel, CapabilityQuery};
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

fn opt_in(g: bool, c: bool) -> OptIn {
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
    match which {
        0 => {
            let mut out = [0xFFFFu16; 2];
            let r = via!(
                c,
                f16_fma(
                    o,
                    2,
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
                    3,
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
                    3,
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
                    5,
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
    let levels = [
        unsupported(),
        query(CapabilityLevel::S0, None),
        query(CapabilityLevel::S2, None),
    ];
    let overrides: [Option<OptIn>; 5] = [
        None,
        Some(opt_in(false, false)),
        Some(opt_in(true, false)),
        Some(opt_in(false, true)),
        Some(opt_in(true, true)),
    ];
    let (mut unavailable, mut ran, mut failed) = (0, 0, 0);
    for &(dg, dc) in &COMBOS {
        for o in overrides {
            for (li, &q) in levels.iter().enumerate() {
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
