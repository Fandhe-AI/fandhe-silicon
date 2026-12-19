//! 下-2 の公開のパスから小さな行列積の 2 つの入口と `Exec::query_route_small_matmul` を呼び、
//! 経路の報告の 6 欄・経路が決まった呼び出しの `Unsupported`・出力の列と数えの不変を確かめる（TASK-2171）。
//! 置き場の説明は docs/exec-small-matmul.md。

mod common;

use common::Scripted;
use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, CapabilityQuery};
use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::feature_key::{
    FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX, FEATURE_SHADER_F16, FEATURE_SUBGROUP,
};
use fandhe_silicon_core::route_evidence::{SENTINEL_BYTE, is_untouched};
use fandhe_silicon_exec::{
    Exec, OpId, OptIn, Outcome, Route, RouteReport, SmallMatmulF16Operands, SmallMatmulF32Operands,
    UnavailableReason,
};

const fn opt(g: bool, c: bool) -> OptIn {
    OptIn {
        allow_gpu_emulated: g,
        allow_cpu: c,
    }
}

const NONE: OptIn = opt(false, false);
const G_ONLY: OptIn = opt(true, false);
const C_ONLY: OptIn = opt(false, true);
const BOTH: OptIn = opt(true, true);

/// 呼び出しごとの上書き（`None` は既定のまま）。
const OVERRIDES: [Option<OptIn>; 5] = [None, Some(NONE), Some(G_ONLY), Some(C_ONLY), Some(BOTH)];
/// `Exec::new` に渡す既定の印。
const DEFAULTS: [OptIn; 4] = [NONE, G_ONLY, C_ONLY, BOTH];
/// 2 つの入口。
const OPS: [OpId; 2] = [OpId::SmallMatmulF32, OpId::SmallMatmulF16];
/// 形は (2, 3, 4)。
const SHAPE: (u64, u64, u64) = (2, 3, 4);
/// host の列の長さ（m×k・k×n・m×n）。
const LENS: [usize; 3] = [6, 12, 8];
const P32: u64 = 1 << 32;

fn q(level: CapabilityLevel, reason: Option<UnsupportedReason>) -> CapabilityQuery {
    CapabilityQuery {
        level,
        unsupported_reason: reason,
        evidence: None,
    }
}

/// 試験に使う能力の答えの全部（`Unsupported` は理由 5 通り）。
fn all_answers() -> Vec<CapabilityQuery> {
    use CapabilityLevel::*;
    let mut v: Vec<CapabilityQuery> = [S0, S1, S2, S3, S4, S5, S6]
        .into_iter()
        .map(|l| q(l, None))
        .collect();
    for reason in [
        None,
        Some(UnsupportedReason::NoApi),
        Some(UnsupportedReason::NotSupported),
        Some(UnsupportedReason::UnknownFeature),
        Some(UnsupportedReason::ProvidedBySameGpu {
            backend: BackendKind::Vulkan,
        }),
    ] {
        v.push(q(Unsupported, reason));
    }
    v
}

fn op_name(op: OpId) -> &'static str {
    match op {
        OpId::SmallMatmulF32 => "small_matmul_f32",
        _ => "small_matmul_f16",
    }
}

fn query_name(_: OpId) -> &'static str {
    "query_route_small_matmul"
}

/// 段階から期待する `native_reason`。
fn expected_native_reason(query: CapabilityQuery) -> UnavailableReason {
    use CapabilityLevel::*;
    match query.level {
        S2 | S3 | S4 | S5 | S6 => UnavailableReason::NativeShapesUnknown,
        Unsupported => UnavailableReason::CapabilityUnsupported(query.unsupported_reason),
        _ => UnavailableReason::CapabilityUnknown,
    }
}

/// 効く印。
fn effective(over: Option<OptIn>, d: OptIn) -> OptIn {
    over.unwrap_or(d)
}

/// 入口を 1 回呼び、結果と、出力の列 c が番兵のままかを返す。
fn call(exec: &Exec<'_>, op: OpId, over: Option<OptIn>) -> (Result<Outcome, ContractError>, bool) {
    let (m, k, n) = SHAPE;
    let sf = f32::from_bits(u32::from_ne_bytes([SENTINEL_BYTE; 4]));
    let mut c = vec![sf; LENS[2]];
    let result = match op {
        OpId::SmallMatmulF32 => {
            let a = vec![1.0f32; LENS[0]];
            let b = vec![1.0f32; LENS[1]];
            exec.small_matmul_f32(
                over,
                m,
                k,
                n,
                SmallMatmulF32Operands::Host {
                    a: &a,
                    b: &b,
                    c: &mut c,
                },
            )
        }
        OpId::SmallMatmulF16 => {
            let a = vec![1u16; LENS[0]];
            let b = vec![1u16; LENS[1]];
            exec.small_matmul_f16(
                over,
                m,
                k,
                n,
                SmallMatmulF16Operands::Host {
                    a: &a,
                    b: &b,
                    c: &mut c,
                },
            )
        }
        _ => unreachable!(),
    };
    let bytes: Vec<u8> = c.iter().flat_map(|v| v.to_bits().to_ne_bytes()).collect();
    (result, is_untouched(&bytes))
}

fn query_small(
    exec: &Exec<'_>,
    op: OpId,
    over: Option<OptIn>,
) -> Result<RouteReport, ContractError> {
    let (m, k, n) = SHAPE;
    exec.query_route_small_matmul(op, over, m, k, n)
}

/// 効く印が両方とも不許可のときの報告の 6 欄を照らす。
fn assert_unavailable_report(report: &RouteReport, op: OpId, query: CapabilityQuery, tag: &str) {
    assert_eq!(report.op, op, "{tag}");
    assert_eq!(report.route, None, "{tag}");
    assert_eq!(
        report.native_reason,
        Some(expected_native_reason(query)),
        "{tag}"
    );
    assert_eq!(
        report.fallback_reason,
        Some(UnavailableReason::OptInNotGiven),
        "{tag}"
    );
    assert_eq!(report.observed_level, Some(query.level), "{tag}");
    assert_eq!(report.f32_denormal, None, "{tag}");
}

fn assert_unsupported(r: &Result<Outcome, ContractError>, dev: &Scripted, name: &str, tag: &str) {
    match r {
        Err(ContractError::Unsupported { op, backend }) => {
            assert_eq!(*op, name, "{tag}");
            assert_eq!(*backend, dev.backend(), "{tag}");
        }
        other => panic!("{tag}: {other:?}"),
    }
}

#[test]
fn capability_key_is_the_only_input() {
    for op in OPS {
        // 行列積の鍵だけを S2 にした device。
        let dev = Scripted::overriding(
            FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX,
            q(CapabilityLevel::S2, None),
        );
        let exec = Exec::deny_by_default(&dev);
        let report = query_small(&exec, op, None).unwrap();
        assert_eq!(report.observed_level, Some(CapabilityLevel::S2), "{op:?}");
        assert_eq!(
            report.native_reason,
            Some(UnavailableReason::NativeShapesUnknown),
            "{op:?}"
        );
        assert_eq!(dev.query_ex_calls(), 1, "{op:?}");
        let (r, _) = call(&exec, op, None);
        match r {
            Ok(Outcome::Unavailable { report: r }) => {
                assert_eq!(r.observed_level, Some(CapabilityLevel::S2), "{op:?}");
                assert_eq!(
                    r.native_reason,
                    Some(UnavailableReason::NativeShapesUnknown),
                    "{op:?}"
                );
            }
            other => panic!("{op:?}: {other:?}"),
        }
        assert_eq!(dev.query_ex_calls(), 2, "{op:?}");

        // 別の鍵だけを S2 にした device は、行列積の鍵が内側の値のまま。
        for key in [FEATURE_SHADER_F16, FEATURE_SUBGROUP] {
            let dev = Scripted::overriding(key, q(CapabilityLevel::S2, None));
            let exec = Exec::deny_by_default(&dev);
            let (r, _) = call(&exec, op, None);
            let reports = [
                query_small(&exec, op, None).unwrap(),
                match r {
                    Ok(Outcome::Unavailable { report }) => report,
                    other => panic!("{op:?}: {other:?}"),
                },
            ];
            for report in reports {
                assert_eq!(
                    report.observed_level,
                    Some(CapabilityLevel::Unsupported),
                    "{op:?}"
                );
                assert_eq!(
                    report.native_reason,
                    Some(UnavailableReason::CapabilityUnsupported(Some(
                        UnsupportedReason::UnknownFeature
                    ))),
                    "{op:?}"
                );
            }
        }
    }
}

// FB-65
#[test]
fn no_opt_in_reports_unavailable() {
    for op in OPS {
        for query in all_answers() {
            for (over, d) in [(None, NONE), (Some(NONE), BOTH)] {
                let dev = Scripted::answering(query);
                let exec = Exec::new(&dev, d);
                let (r, untouched) = call(&exec, op, over);
                let tag = format!("{op:?} {query:?} {over:?} {d:?}");
                match r {
                    Ok(Outcome::Unavailable { report }) => {
                        assert_unavailable_report(&report, op, query, &tag);
                    }
                    other => panic!("{tag}: {other:?}"),
                }
                assert!(untouched, "{tag}");
                assert_eq!(dev.query_ex_calls(), 1, "{tag}");
                assert_eq!(dev.memory_calls(), 0, "{tag}");
                assert_eq!(dev.queue_calls(), 0, "{tag}");
            }
        }
    }
}

#[test]
fn usable_level_never_selects_native() {
    use CapabilityLevel::*;
    let mut gpu_emulated = 0;
    let mut cpu = 0;
    for level in [S2, S3, S4, S5, S6] {
        for op in OPS {
            for over in OVERRIDES {
                for d in DEFAULTS {
                    let query = q(level, None);
                    let dev = Scripted::answering(query);
                    let exec = Exec::new(&dev, d);
                    let (r, untouched) = call(&exec, op, over);
                    let tag = format!("{level:?} {op:?} {over:?} {d:?}");
                    let selected = effective(over, d) != NONE;
                    match r {
                        Ok(Outcome::Unavailable { report }) => {
                            assert!(untouched, "{tag}");
                            assert!(!selected, "{tag}");
                            assert_eq!(report.route, None, "{tag}");
                        }
                        Ok(Outcome::Ran { report }) => {
                            assert_eq!(effective(over, d), C_ONLY, "{tag}");
                            assert_eq!(report.route, Some(Route::Cpu), "{tag}");
                        }
                        Err(ContractError::Unsupported { .. }) => {
                            assert!(untouched, "{tag}");
                            assert!(selected, "{tag}");
                        }
                        other => panic!("{tag}: {other:?}"),
                    }
                    // 事前の問い合わせで、`Ok` の報告の経路を照らす。
                    let dev = Scripted::answering(query);
                    let exec = Exec::new(&dev, d);
                    if let Ok(report) = query_small(&exec, op, over) {
                        assert_ne!(report.route, Some(Route::Native), "{tag}");
                        assert_eq!(
                            report.native_reason,
                            Some(UnavailableReason::NativeShapesUnknown),
                            "{tag}"
                        );
                        assert_eq!(report.observed_level, Some(level), "{tag}");
                        match report.route {
                            Some(Route::GpuEmulated) => gpu_emulated += 1,
                            Some(Route::Cpu) => cpu += 1,
                            _ => {}
                        }
                    }
                }
            }
        }
    }
    assert!(gpu_emulated > 0 && cpu > 0, "{gpu_emulated} {cpu}");
}

#[test]
fn route_without_compute_is_an_error() {
    for query in all_answers() {
        for over in [G_ONLY, BOTH] {
            for op in OPS {
                let tag = format!("{op:?} {query:?} {over:?}");
                let dev = Scripted::answering(query);
                let exec = Exec::deny_by_default(&dev);
                let (r, untouched) = call(&exec, op, Some(over));
                assert_unsupported(&r, &dev, op_name(op), &tag);
                assert!(untouched, "{tag}");
                assert_eq!(dev.query_ex_calls(), 1, "{tag}");
                assert_eq!(dev.memory_calls(), 0, "{tag}");
                assert_eq!(dev.queue_calls(), 0, "{tag}");
            }
        }
    }
}

#[test]
fn query_matches_entry_report() {
    for query in all_answers() {
        for op in OPS {
            for over in OVERRIDES {
                for d in DEFAULTS {
                    let tag = format!("{op:?} {query:?} {over:?} {d:?}");
                    let dev = Scripted::answering(query);
                    let exec = Exec::new(&dev, d);
                    let (entry, _) = call(&exec, op, over);
                    assert_eq!(dev.query_ex_calls(), 1, "{tag}");

                    let dev2 = Scripted::answering(query);
                    let exec2 = Exec::new(&dev2, d);
                    let pre = query_small(&exec2, op, over);
                    assert_eq!(dev2.query_ex_calls(), 1, "{tag}");
                    assert_eq!(dev2.memory_calls(), 0, "{tag}");
                    assert_eq!(dev2.queue_calls(), 0, "{tag}");

                    match entry {
                        Ok(Outcome::Unavailable { report }) => {
                            assert_eq!(pre.unwrap(), report, "{tag}");
                        }
                        Ok(Outcome::Ran { report }) => {
                            assert_eq!(report.route, Some(Route::Cpu), "{tag}");
                            assert_eq!(pre.unwrap(), report, "{tag}");
                        }
                        Err(ContractError::Unsupported { .. }) => {
                            let e = effective(over, d);
                            if op == OpId::SmallMatmulF16 {
                                let report = pre.unwrap();
                                let want = if e.allow_gpu_emulated {
                                    Route::GpuEmulated
                                } else {
                                    Route::Cpu
                                };
                                assert_eq!(report.route, Some(want), "{tag}");
                                assert_eq!(report.fallback_reason, None, "{tag}");
                                assert_eq!(report.f32_denormal, None, "{tag}");
                            } else {
                                match pre {
                                    Err(ContractError::Unsupported { op: name, .. }) => {
                                        assert_eq!(name, query_name(op), "{tag}");
                                    }
                                    other => panic!("{tag}: {other:?}"),
                                }
                            }
                        }
                        other => panic!("{tag}: {other:?}"),
                    }
                }
            }
        }
    }
}

/// small_matmul_lengths.rs と同じ拒否される形 (操作, 形, 上限)。
fn rejected_shapes() -> Vec<(OpId, (u64, u64, u64), u64)> {
    let mut v = Vec::new();
    for op in OPS {
        for mask in 1u8..8 {
            let pick = |bit: u8| if mask & bit != 0 { 0 } else { 4 };
            v.push((op, (pick(1), pick(2), pick(4)), 64));
        }
        v.push((op, (0, u64::MAX, 1), u64::MAX));
        for shape in [(P32, P32, 1), (1, P32, P32), (P32, 1, P32)] {
            v.push((op, shape, u64::MAX));
        }
    }
    v.push((OpId::SmallMatmulF32, (1, 1 << 62, 1), u64::MAX));
    v.push((OpId::SmallMatmulF32, (1 << 62, 1, 1), u64::MAX));
    v.push((OpId::SmallMatmulF16, (1, 1 << 63, 1), u64::MAX));
    v.push((OpId::SmallMatmulF16, (1 << 62, 1, 1), u64::MAX));
    for (op, shape) in [
        (OpId::SmallMatmulF32, (4, 5, 3)),
        (OpId::SmallMatmulF32, (3, 5, 4)),
        (OpId::SmallMatmulF32, (5, 3, 4)),
        (OpId::SmallMatmulF16, (5, 7, 3)),
        (OpId::SmallMatmulF16, (3, 7, 5)),
        (OpId::SmallMatmulF16, (5, 3, 4)),
    ] {
        v.push((op, shape, 64));
    }
    v
}

#[test]
fn query_rejects_the_same_shapes() {
    for (op, (m, k, n), limit) in rejected_shapes() {
        for over in OVERRIDES {
            for d in DEFAULTS {
                let tag = format!("{op:?} {:?} {limit} {over:?} {d:?}", (m, k, n));
                let dev = Scripted::bare().with_max_buffer_bytes(limit);
                let exec = Exec::new(&dev, d);
                let r = exec.query_route_small_matmul(op, over, m, k, n);
                assert!(
                    matches!(r, Err(ContractError::InvalidArgument(_))),
                    "{tag}: {r:?}"
                );
                assert_eq!(dev.query_ex_calls(), 0, "{tag}");
                assert_eq!(dev.memory_calls(), 0, "{tag}");
                assert_eq!(dev.queue_calls(), 0, "{tag}");
            }
        }
    }
}

#[test]
fn query_route_rejects_matmul_ops() {
    let devices = [
        q(CapabilityLevel::S2, None),
        q(CapabilityLevel::Unsupported, None),
        q(CapabilityLevel::S0, None),
    ];
    for op in OPS {
        for over in OVERRIDES {
            for query in devices {
                let dev = Scripted::answering(query);
                let exec = Exec::deny_by_default(&dev);
                let r = exec.query_route(op, over);
                assert!(
                    matches!(r, Err(ContractError::InvalidArgument(_))),
                    "{op:?} {over:?} {query:?}: {r:?}"
                );
                assert_eq!(dev.query_ex_calls(), 0, "{op:?} {over:?} {query:?}");
            }
        }
    }

    // 行列積でない操作は、段階 Unsupported・印なしで今までどおり。
    let keyed = [
        OpId::F16Fma,
        OpId::SubgroupSumU32,
        OpId::SubgroupSumF32,
        OpId::AtomicAdd,
    ];
    let keyless = [
        OpId::IntegerDotProduct,
        OpId::AtomicOutsideAdd,
        OpId::ExternalInteropSharedMemory,
        OpId::HardwareRayTracing,
        OpId::UnifiedMemorySharing,
    ];
    for op in keyed {
        let dev = Scripted::answering(q(CapabilityLevel::Unsupported, None));
        let exec = Exec::deny_by_default(&dev);
        let report = exec.query_route(op, None).unwrap();
        assert_eq!(report.route, None, "{op:?}");
        assert_eq!(dev.query_ex_calls(), 1, "{op:?}");
    }
    for op in keyless {
        let dev = Scripted::answering(q(CapabilityLevel::Unsupported, None));
        let exec = Exec::deny_by_default(&dev);
        let report = exec.query_route(op, None).unwrap();
        assert_eq!(report.route, None, "{op:?}");
        assert_eq!(report.observed_level, None, "{op:?}");
        assert_eq!(dev.query_ex_calls(), 0, "{op:?}");
    }
}
