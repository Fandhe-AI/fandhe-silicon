//! `cpu_ops` の `gemm_simd` に NaN・±Inf・±0 の入力を流し、`gemm_scalar` と規則で比べる外の試験（TASK-2448 のポインタ）。
//! feature `cpu-ops` と `test-support` が有効な組でだけ走る。入力は `CaseId::G01`〜`G13` と `CaseId::E1`（TASK-977 のポインタ）、
//! 比べは `compare_f32_with_special_values`（TASK-25 のポインタ）。aarch64 の `neon` が有効なビルドでは NEON 版を通り、
//! ほかのビルドでは `gemm_scalar` と同じ計算を通る。

use fandhe_silicon_contract::cpu_ops::{CpuOps, DefaultCpuOps};
use fandhe_silicon_core::parity::case_inputs::{CaseId, CaseInput, GemmCase, classify};
use fandhe_silicon_core::parity::special_values::compare_f32_with_special_values;
use fandhe_silicon_core::parity::tolerance::T1;

/// 出力を埋める番兵のビット列。
const SENTINEL_BITS: u32 = 0x7fc0_beef;

/// 流す 14 ケースと (m, k, n)。
const CASES: [(CaseId, usize, usize, usize); 14] = [
    (CaseId::G01, 1, 4, 1),
    (CaseId::G02, 1, 4, 1),
    (CaseId::G03, 1, 4, 1),
    (CaseId::G04, 1, 4, 1),
    (CaseId::G05, 1, 4, 1),
    (CaseId::G06, 1, 4, 1),
    (CaseId::G07, 1, 4, 1),
    (CaseId::G08, 1, 4, 1),
    (CaseId::G09, 1, 4, 1),
    (CaseId::G10, 1, 1, 1),
    (CaseId::G11, 1, 4, 1),
    (CaseId::G12, 37, 53, 41),
    (CaseId::G13, 1, 4, 1),
    (CaseId::E1, 37, 53, 41),
];

fn gemm_case(id: CaseId) -> GemmCase {
    let CaseInput::Gemm(g) = id.input().unwrap() else {
        panic!("{} is not gemm", id.name())
    };
    g
}

/// 出力を番兵で埋めてから `gemm_simd`（`simd` が真）か `gemm_scalar` を呼ぶ。
fn run(g: &GemmCase, simd: bool) -> Vec<f32> {
    let mut out = vec![f32::from_bits(SENTINEL_BITS); g.m() * g.n()];
    let result = if simd {
        DefaultCpuOps.gemm_simd(g.a(), g.b(), g.m(), g.k(), g.n(), &mut out)
    } else {
        DefaultCpuOps.gemm_scalar(g.a(), g.b(), g.m(), g.k(), g.n(), &mut out)
    };
    result.unwrap();
    out
}

/// 14 ケースの入力の形が (m, k, n) の表のとおり。
#[test]
fn special_gemm_inputs_have_the_expected_shapes() {
    for (id, m, k, n) in CASES {
        let g = gemm_case(id);
        assert_eq!((g.m(), g.k(), g.n()), (m, k, n), "{}", id.name());
        assert_eq!(g.a().len(), m * k, "{}", id.name());
        assert_eq!(g.b().len(), k * n, "{}", id.name());
        assert_eq!(g.design().len(), m * n, "{}", id.name());
    }
}

/// `gemm_simd` が出力の全要素を書き、各要素の区分が設計の区分と同じ（CPU-8）。
#[test]
fn gemm_simd_output_classes_match_design() {
    for (id, _, _, _) in CASES {
        let g = gemm_case(id);
        let out = run(&g, true);
        assert_eq!(out.len(), g.design().len(), "{}", id.name());
        for (i, (x, want)) in out.iter().zip(g.design()).enumerate() {
            assert_ne!(x.to_bits(), SENTINEL_BITS, "{} [{i}]", id.name());
            assert_eq!(classify(*x), *want, "{} [{i}]", id.name());
        }
    }
}

/// `gemm_simd` の出力が `gemm_scalar` の出力と規則で一致する。
#[test]
fn gemm_simd_matches_scalar_by_rule() {
    for (id, _, _, _) in CASES {
        let g = gemm_case(id);
        let scalar = run(&g, false);
        let simd = run(&g, true);
        let cmp = compare_f32_with_special_values(&scalar, &simd, T1).unwrap();
        assert_eq!(cmp.compared(), g.m() * g.n(), "{}", id.name());
        assert_eq!(cmp.exceeded(), 0, "{}", id.name());
        assert_eq!(cmp.non_finite_mismatch(), 0, "{}", id.name());
        assert!(cmp.is_match(), "{}", id.name());
    }
}

/// `gemm_simd` の出力が CPU 参照と規則で一致する。
#[test]
fn gemm_simd_matches_case_reference_by_rule() {
    for (id, _, _, _) in CASES {
        let g = gemm_case(id);
        let reference = id.reference().unwrap();
        let reference = reference.as_f32().unwrap();
        let simd = run(&g, true);
        let cmp = compare_f32_with_special_values(reference, &simd, T1).unwrap();
        assert_eq!(cmp.compared(), g.m() * g.n(), "{}", id.name());
        assert_eq!(cmp.exceeded(), 0, "{}", id.name());
        assert_eq!(cmp.non_finite_mismatch(), 0, "{}", id.name());
        assert!(cmp.is_match(), "{}", id.name());
    }
}

/// 比べの陽性対照: NaN を `+0.0` に、+Inf を -Inf に置き換えた出力は、規則でも区分でも一致しない。
#[test]
fn rule_detects_replaced_simd_output() {
    for (id, replaced) in [
        (CaseId::G05, 0.0_f32),
        (CaseId::G02, f32::NEG_INFINITY),
        (CaseId::G12, 0.0_f32),
    ] {
        let g = gemm_case(id);
        let scalar = run(&g, false);
        let mut simd = run(&g, true);
        simd[0] = replaced;
        let cmp = compare_f32_with_special_values(&scalar, &simd, T1).unwrap();
        assert_eq!(cmp.non_finite_mismatch(), 1, "{}", id.name());
        assert!(!cmp.is_match(), "{}", id.name());
        assert_ne!(classify(simd[0]), g.design()[0], "{}", id.name());
    }
}
