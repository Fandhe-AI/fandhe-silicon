//! 下-2 の公開のパスから小さな行列積の 2 つの入口を CPU の経路・host の形で呼び、core の入力の組と CPU の参照で
//! 出力を比べ、報告と `query_ex`・`memory`・`queue` の数えを確かめる（TASK-2174）。
//! 置き場の説明は docs/exec-small-matmul.md。

mod common;

use common::Scripted;
use fandhe_silicon_core::capability::{CapabilityLevel, CapabilityQuery};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::parity::fallback_compare::{
    compare_bits_f32, compare_relative_sum_f64_reference,
};
use fandhe_silicon_core::parity::small_matmul_inputs::{
    SMALL_MATMUL_SHAPES, SmallMatmulF16Kind, SmallMatmulF32Kind, SmallMatmulShape,
    generate_small_matmul_f16, generate_small_matmul_f32,
};
use fandhe_silicon_core::parity::small_matmul_reference::{
    SmallMatmulReference, reference_small_matmul_f16, reference_small_matmul_f32,
};
use fandhe_silicon_exec::{
    Exec, F32DenormalBasis, F32DenormalBehavior, OpId, OptIn, Outcome, Route, RouteReport,
    SmallMatmulF16Operands, SmallMatmulF32Operands, UnavailableReason,
};

const CPU_ONLY: OptIn = OptIn {
    allow_gpu_emulated: false,
    allow_cpu: true,
};

const LEVELS: [CapabilityLevel; 8] = [
    CapabilityLevel::Unsupported,
    CapabilityLevel::S0,
    CapabilityLevel::S1,
    CapabilityLevel::S2,
    CapabilityLevel::S3,
    CapabilityLevel::S4,
    CapabilityLevel::S5,
    CapabilityLevel::S6,
];

/// どの鍵にも `level` を答える device。
fn device(level: CapabilityLevel) -> Scripted {
    Scripted::answering(CapabilityQuery {
        level,
        unsupported_reason: None,
        evidence: None,
    })
}

/// 段階から期待する `native_reason`。
fn expected_native_reason(level: CapabilityLevel) -> UnavailableReason {
    use CapabilityLevel::*;
    match level {
        S2 | S3 | S4 | S5 | S6 => UnavailableReason::NativeShapesUnknown,
        Unsupported => UnavailableReason::CapabilityUnsupported(None),
        _ => UnavailableReason::CapabilityUnknown,
    }
}

fn dims(shape: SmallMatmulShape) -> (u64, u64, u64) {
    let wide = |v: usize| u64::try_from(v).expect("dimension fits u64");
    (wide(shape.m), wide(shape.k), wide(shape.n))
}

/// 呼ぶ前の c。元の値が計算に混ざれば参照との比べで外れるように NaN で埋める。
fn output(shape: SmallMatmulShape) -> Vec<f32> {
    vec![f32::NAN; shape.c_len().expect("c_len")]
}

/// `Ran` で経路が `Cpu` の報告を取り出す。
fn ran(result: Result<Outcome, ContractError>) -> RouteReport {
    match result {
        Ok(Outcome::Ran { report }) => {
            assert_eq!(report.route, Some(Route::Cpu));
            report
        }
        other => panic!("expected Ran: {other:?}"),
    }
}

fn run_f32(
    exec: &Exec<'_>,
    over: Option<OptIn>,
    shape: SmallMatmulShape,
    a: &[f32],
    b: &[f32],
) -> (RouteReport, Vec<f32>) {
    let (m, k, n) = dims(shape);
    let mut c = output(shape);
    let operands = SmallMatmulF32Operands::Host { a, b, c: &mut c };
    let report = ran(exec.small_matmul_f32(over, m, k, n, operands));
    (report, c)
}

fn run_f16(
    exec: &Exec<'_>,
    over: Option<OptIn>,
    shape: SmallMatmulShape,
    a: &[u16],
    b: &[u16],
) -> (RouteReport, Vec<f32>) {
    let (m, k, n) = dims(shape);
    let mut c = output(shape);
    let operands = SmallMatmulF16Operands::Host { a, b, c: &mut c };
    let report = ran(exec.small_matmul_f16(over, m, k, n, operands));
    (report, c)
}

/// f64 の参照と Σ|x| に対する相対の条件で、不一致が 0 であることを照らす。
fn assert_within_bound(reference: &SmallMatmulReference, actual: &[f32], tag: &str) {
    let mut margins = vec![0.0f64; reference.len()];
    let cmp = compare_relative_sum_f64_reference(
        reference.values(),
        actual,
        reference.abs_sums(),
        &mut margins,
    )
    .expect("compare");
    assert_eq!(cmp.compared(), actual.len(), "{tag}");
    assert!(
        cmp.is_match(),
        "{tag}: mismatched={} first={:?}",
        cmp.mismatched(),
        cmp.first_mismatch()
    );
}

/// 1 つの操作・段階・印の渡し方で入口と事前の問い合わせを呼び、報告の欄と数えを照らす。
fn check_report(op: OpId, level: CapabilityLevel, over: Option<OptIn>, shape: SmallMatmulShape) {
    let tag = format!("{op:?} {level:?} {over:?} {shape:?}");
    // 上書きが無いときは `Exec::new` の印、あるときは呼び出しごとの印だけで許す。
    let default = if over.is_none() {
        CPU_ONLY
    } else {
        OptIn {
            allow_gpu_emulated: false,
            allow_cpu: false,
        }
    };
    let dev = device(level);
    let exec = Exec::new(&dev, default);
    let report = if op == OpId::SmallMatmulF32 {
        let x = generate_small_matmul_f32(SmallMatmulF32Kind::General, shape).expect("inputs");
        run_f32(&exec, over, shape, x.a(), x.b()).0
    } else {
        let x = generate_small_matmul_f16(SmallMatmulF16Kind::General, shape).expect("inputs");
        run_f16(&exec, over, shape, x.a(), x.b()).0
    };
    assert_eq!(report.op, op, "{tag}");
    assert_eq!(
        report.native_reason,
        Some(expected_native_reason(level)),
        "{tag}"
    );
    assert_eq!(report.fallback_reason, None, "{tag}");
    assert_eq!(report.observed_level, Some(level), "{tag}");
    if op == OpId::SmallMatmulF32 {
        let denormal = report.f32_denormal.expect("f32 denormal report");
        assert_eq!(denormal.behavior, F32DenormalBehavior::Preserve, "{tag}");
        assert_eq!(denormal.basis, F32DenormalBasis::Observed, "{tag}");
    } else {
        assert_eq!(report.f32_denormal, None, "{tag}");
    }
    assert_eq!(dev.query_ex_calls(), 1, "{tag}");
    assert_eq!(dev.memory_calls(), 0, "{tag}");
    assert_eq!(dev.queue_calls(), 0, "{tag}");

    let (m, k, n) = dims(shape);
    let dev = device(level);
    let pre = Exec::new(&dev, default).query_route_small_matmul(op, over, m, k, n);
    assert_eq!(pre.expect("query"), report, "{tag}");
    assert_eq!(dev.query_ex_calls(), 1, "{tag}");
    assert_eq!(dev.memory_calls(), 0, "{tag}");
    assert_eq!(dev.queue_calls(), 0, "{tag}");
}

// FB-72
#[test]
fn cpu_only_runs_without_submission() {
    for shape in SMALL_MATMUL_SHAPES {
        for level in LEVELS {
            for op in [OpId::SmallMatmulF32, OpId::SmallMatmulF16] {
                for over in [None, Some(CPU_ONLY)] {
                    check_report(op, level, over, shape);
                }
            }
        }
    }
}

// FB-73
#[test]
fn f32_exact_outputs_match_bits() {
    let dev = device(CapabilityLevel::Unsupported);
    let exec = Exec::new(&dev, CPU_ONLY);
    for shape in SMALL_MATMUL_SHAPES {
        let inputs = generate_small_matmul_f32(SmallMatmulF32Kind::Exact, shape).expect("inputs");
        let reference =
            reference_small_matmul_f32(inputs.a(), inputs.b(), shape).expect("reference");
        let (_, c) = run_f32(&exec, None, shape, inputs.a(), inputs.b());
        let cmp = compare_bits_f32(&reference.rounded_f32().expect("rounded"), &c).expect("cmp");
        assert_eq!(cmp.compared(), c.len(), "{shape:?}");
        assert!(cmp.is_match(), "{shape:?}: {cmp:?}");
    }
}

/// `kind` の入力を全部の形で流し、相対の条件で照らす。
fn check_f32_kind(kind: SmallMatmulF32Kind) {
    let dev = device(CapabilityLevel::Unsupported);
    let exec = Exec::new(&dev, CPU_ONLY);
    for shape in SMALL_MATMUL_SHAPES {
        let inputs = generate_small_matmul_f32(kind, shape).expect("inputs");
        let reference =
            reference_small_matmul_f32(inputs.a(), inputs.b(), shape).expect("reference");
        let (_, c) = run_f32(&exec, None, shape, inputs.a(), inputs.b());
        assert_within_bound(&reference, &c, &format!("{} {shape:?}", kind.name()));
    }
}

// FB-74
#[test]
fn f32_general_is_within_relative_bound() {
    check_f32_kind(SmallMatmulF32Kind::General);
}

// FB-74
#[test]
fn f32_special_values_match() {
    check_f32_kind(SmallMatmulF32Kind::Special);
}

// FB-76
#[test]
fn f32_subnormal_inputs_are_kept() {
    let dev = device(CapabilityLevel::Unsupported);
    let exec = Exec::new(&dev, CPU_ONLY);
    let mut subnormal_outputs = 0;
    for shape in SMALL_MATMUL_SHAPES {
        let inputs = generate_small_matmul_f32(SmallMatmulF32Kind::Subnormal, shape).expect("in");
        assert!(inputs.a().iter().any(|x| x.is_subnormal()), "{shape:?}");
        // a の非正規化数はそのまま、b の非正規化数の要素は 1.0 に置き換えて流す。
        let b: Vec<f32> = inputs
            .b()
            .iter()
            .map(|&x| if x.is_subnormal() { 1.0 } else { x })
            .collect();
        let reference = reference_small_matmul_f32(inputs.a(), &b, shape).expect("reference");
        let (_, c) = run_f32(&exec, None, shape, inputs.a(), &b);
        assert_within_bound(&reference, &c, &format!("subnormal {shape:?}"));
        subnormal_outputs += c.iter().filter(|x| x.is_subnormal()).count();
    }
    assert!(subnormal_outputs > 0);
}

// FB-74
#[test]
fn f16_outputs_are_within_relative_bound() {
    let dev = device(CapabilityLevel::Unsupported);
    let exec = Exec::new(&dev, CPU_ONLY);
    for kind in SmallMatmulF16Kind::ALL {
        for shape in SMALL_MATMUL_SHAPES {
            let inputs = generate_small_matmul_f16(kind, shape).expect("inputs");
            let reference =
                reference_small_matmul_f16(inputs.a(), inputs.b(), shape).expect("reference");
            let (_, c) = run_f16(&exec, None, shape, inputs.a(), inputs.b());
            assert_within_bound(&reference, &c, &format!("{} {shape:?}", kind.name()));
        }
    }
}

// FB-75
#[test]
fn repeated_calls_are_bit_identical() {
    let bits = |c: &[f32]| c.iter().map(|v| v.to_bits()).collect::<Vec<u32>>();
    let dev = device(CapabilityLevel::Unsupported);
    let exec = Exec::new(&dev, CPU_ONLY);
    for shape in SMALL_MATMUL_SHAPES {
        let other_dev = device(CapabilityLevel::Unsupported);
        let other = Exec::new(&other_dev, CPU_ONLY);
        let x = generate_small_matmul_f32(SmallMatmulF32Kind::General, shape).expect("f32");
        let (report, c) = run_f32(&exec, None, shape, x.a(), x.b());
        for e in [&exec, &other] {
            let (r, again) = run_f32(e, None, shape, x.a(), x.b());
            assert_eq!(r, report, "{shape:?}");
            assert_eq!(bits(&again), bits(&c), "{shape:?}");
        }
        let x = generate_small_matmul_f16(SmallMatmulF16Kind::General, shape).expect("f16");
        let (report, c) = run_f16(&exec, None, shape, x.a(), x.b());
        for e in [&exec, &other] {
            let (r, again) = run_f16(e, None, shape, x.a(), x.b());
            assert_eq!(r, report, "{shape:?}");
            assert_eq!(bits(&again), bits(&c), "{shape:?}");
        }
    }
}
