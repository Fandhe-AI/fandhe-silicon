//! `cpu_ops` の `gemm_scalar`・`gemm_simd` に m・k・n のいずれかが 0 の入力を当て、出力を字面の期待とビットで比べる外の試験（TASK-2449 のポインタ）。
//! feature `cpu-ops` と `test-support` が有効な組でだけ走る。neon の版を名指す 1 本は aarch64 で `neon` が有効なビルドでだけコンパイルされる。
//! 入力の生成器は `fandhe_silicon_core::parity::gemm_inputs`。

use fandhe_silicon_contract::cpu_ops::{CpuOps, DefaultCpuOps, ReferenceCpuOps};
use fandhe_silicon_core::parity::gemm_inputs::{GEMM_INPUT_SEED, SplitMix64};

/// 出力を埋める番兵のビット列。
const SENTINEL_BITS: u32 = 0x7fc0_beef;

/// 0 を含む入力の寸法と、期待する出力の語数。
struct Case {
    name: &'static str,
    m: usize,
    k: usize,
    n: usize,
    out_words: usize,
}

const CASES: [Case; 8] = [
    Case {
        name: "m0",
        m: 0,
        k: 3,
        n: 2,
        out_words: 0,
    },
    Case {
        name: "n0",
        m: 2,
        k: 3,
        n: 0,
        out_words: 0,
    },
    Case {
        name: "k0",
        m: 2,
        k: 0,
        n: 3,
        out_words: 6,
    },
    Case {
        name: "m0-k0",
        m: 0,
        k: 0,
        n: 2,
        out_words: 0,
    },
    Case {
        name: "k0-n0",
        m: 2,
        k: 0,
        n: 0,
        out_words: 0,
    },
    Case {
        name: "m0-n0",
        m: 0,
        k: 3,
        n: 0,
        out_words: 0,
    },
    Case {
        name: "m0-k0-n0",
        m: 0,
        k: 0,
        n: 0,
        out_words: 0,
    },
    Case {
        name: "k0-wide",
        m: 5,
        k: 0,
        n: 7,
        out_words: 35,
    },
];

struct Gemm {
    case: &'static Case,
    a: Vec<f32>,
    b: Vec<f32>,
}

fn inputs() -> Vec<Gemm> {
    CASES
        .iter()
        .map(|case| {
            let mut rng = SplitMix64::new(GEMM_INPUT_SEED);
            let a = (0..case.m * case.k)
                .map(|_| rng.next_signed_unit_f32())
                .collect();
            let b = (0..case.k * case.n)
                .map(|_| rng.next_signed_unit_f32())
                .collect();
            Gemm { case, a, b }
        })
        .collect()
}

/// 期待のビット列。m×n が正なら全語が `+0.0`、0 なら空。
fn expected_bits(c: &Case) -> Vec<u32> {
    vec![0x0000_0000_u32; c.out_words]
}

fn bits(v: &[f32]) -> Vec<u32> {
    v.iter().map(|x| x.to_bits()).collect()
}

fn run(ops: &impl CpuOps, g: &Gemm, simd: bool) -> Vec<f32> {
    let c = g.case;
    let mut out = vec![f32::from_bits(SENTINEL_BITS); c.m * c.n];
    let r = if simd {
        ops.gemm_simd(&g.a, &g.b, c.m, c.k, c.n, &mut out)
    } else {
        ops.gemm_scalar(&g.a, &g.b, c.m, c.k, c.n, &mut out)
    };
    assert!(r.is_ok(), "{}: gemm returned {:?}", c.name, r);
    out
}

fn check(ops: &impl CpuOps, simd: bool) {
    for g in inputs() {
        let out = run(ops, &g, simd);
        assert_eq!(
            bits(&out),
            expected_bits(g.case),
            "{} (simd={simd})",
            g.case.name
        );
    }
}

// CPU-9
#[test]
fn zero_dim_inputs_have_the_expected_shapes() {
    let gs = inputs();
    assert_eq!(gs.len(), 8);
    for g in &gs {
        let c = g.case;
        assert_eq!(g.a.len(), c.m * c.k, "{}", c.name);
        assert_eq!(g.b.len(), c.k * c.n, "{}", c.name);
        assert!(c.m == 0 || c.k == 0 || c.n == 0, "{}", c.name);
        assert_eq!(c.out_words, c.m * c.n, "{}", c.name);
    }
    for (i, x) in CASES.iter().enumerate() {
        for y in &CASES[i + 1..] {
            assert_ne!(x.name, y.name);
        }
    }
}

// CPU-9
#[test]
fn gemm_scalar_zero_dims_match_the_expected_bits() {
    check(&DefaultCpuOps, false);
}

// CPU-9
#[test]
fn gemm_simd_zero_dims_match_the_expected_bits() {
    check(&DefaultCpuOps, true);
}

// CPU-9
#[test]
fn reference_cpu_ops_zero_dims_match_the_expected_bits() {
    check(&ReferenceCpuOps, false);
    check(&ReferenceCpuOps, true);
}

// CPU-9
#[test]
fn gemm_scalar_and_gemm_simd_are_bit_identical_on_zero_dims() {
    for g in inputs() {
        let s = run(&DefaultCpuOps, &g, false);
        let v = run(&DefaultCpuOps, &g, true);
        assert_eq!(bits(&s), bits(&v), "{}", g.case.name);
    }
}

// CPU-9
#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
#[test]
fn neon_gemm_simd_zero_dims_match_the_expected_bits() {
    check(&DefaultCpuOps, true);
}
