//! 門の行の形に特殊値の 13 ケースを置いた入力と、流して比べる枠の試験（TASK-1014 のポインタ）。
//!
//! device は使わない。大きな行は、置いた範囲（先頭の 17 行・16 列）だけの CPU 参照で確かめる。

use std::convert::Infallible;

use fandhe_silicon_core::parity::binary16::widen_binary16_slice;
use fandhe_silicon_core::parity::case_inputs::{CaseId, CaseInput, classify};
use fandhe_silicon_core::parity::cpu_reference::reference_gemm_f32;
use fandhe_silicon_core::parity::gemm_gate::{GateError, GateInputs, GateOutput};
use fandhe_silicon_core::parity::gemm_inputs::{
    GemmGateRow, GemmInputDtype, generate_f32, reference_for,
};
use fandhe_silicon_core::parity::gemm_special_inputs::{
    SPECIAL_CASES, generate_special_f32, run_special, special_region,
};

const ROWS: usize = 17;
const COLS: usize = 16;
const ODD: GemmGateRow = GemmGateRow::Odd37x41x53;
const DTYPES: [GemmInputDtype; 2] = [GemmInputDtype::F32, GemmInputDtype::F16Acc];

/// 先頭の `ROWS` 行・`COLS` 列だけの CPU 参照。
fn corner(row: GemmGateRow, a: &[f32], b: &[f32]) -> Vec<f32> {
    let (k, n) = (row.k(), row.n());
    let narrow: Vec<f32> = b
        .chunks_exact(n)
        .flat_map(|r| &r[..COLS])
        .copied()
        .collect();
    reference_gemm_f32(&a[..ROWS * k], &narrow, ROWS, k, COLS).expect("reference")
}

/// NaN は payload を見ずに 1 つの値にそろえたビット列。零の符号は残す。
fn bits(x: f32) -> u32 {
    if x.is_nan() {
        f32::NAN.to_bits()
    } else {
        x.to_bits()
    }
}

#[test]
fn the_crossing_element_has_the_bits_of_the_original_case_in_every_row_and_dtype() {
    for row in GemmGateRow::ALL {
        let special = generate_special_f32(row).expect("inputs");
        let half = special.to_binary16().expect("binary16");
        let widened = (
            widen_binary16_slice(half.a()).expect("a"),
            widen_binary16_slice(half.b()).expect("b"),
        );
        for (a, b) in [(special.a(), special.b()), (&widened.0, &widened.1)] {
            let placed = corner(row, a, b);
            let mut checked = 0;
            for case in SPECIAL_CASES {
                let Ok(CaseInput::Gemm(g)) = case.input() else {
                    panic!("gemm case");
                };
                if case == CaseId::G12 {
                    continue;
                }
                let original =
                    reference_gemm_f32(g.a(), g.b(), g.m(), g.k(), g.n()).expect("original");
                let at = special_region(case, row).expect("region");
                let x = placed[at.rows.start * COLS + at.cols.start];
                assert_eq!(bits(x), bits(original[0]), "{} {}", row.name(), case.name());
                assert_eq!(classify(x), g.design()[0]);
                checked += 1;
            }
            assert_eq!(checked, 12);
        }
    }
}

#[test]
fn the_infinity_rows_never_meet_a_zero_outside_the_placed_columns() {
    // 無限大と 0 の積は NaN になるので、`G12` の 2 行が掛ける B の行に、binary16 へ丸めても 0 が無いことを見る。
    for row in GemmGateRow::ALL {
        let half = generate_special_f32(row)
            .expect("inputs")
            .to_binary16()
            .expect("binary16");
        for b_row in half.b().chunks_exact(row.n()).skip(1).take(2) {
            assert!(
                b_row[12..].iter().all(|x| x & 0x7fff != 0),
                "{}",
                row.name()
            );
        }
    }
}

#[test]
fn no_original_case_has_a_negative_zero_reference() {
    for case in SPECIAL_CASES {
        let Ok(CaseInput::Gemm(g)) = case.input() else {
            panic!("gemm case");
        };
        let r = reference_gemm_f32(g.a(), g.b(), g.m(), g.k(), g.n()).expect("reference");
        assert!(r.iter().all(|x| x.to_bits() != (-0.0_f32).to_bits()));
    }
}

#[test]
fn regions_do_not_overlap_and_fit_the_smallest_row() {
    let mut rows_used = Vec::new();
    for case in SPECIAL_CASES {
        let r = special_region(case, ODD).expect("region");
        assert!(r.rows.end <= ODD.m() && r.cols.end <= ODD.n());
        rows_used.extend(r.rows);
    }
    assert_eq!(rows_used, (0..ROWS).collect::<Vec<_>>());
    assert!(special_region(CaseId::E1, ODD).is_none());
}

#[test]
fn values_outside_the_placed_rows_and_columns_are_the_gate_inputs() {
    let (gate, special) = (
        generate_f32(ODD).expect("gate"),
        generate_special_f32(ODD).expect("special"),
    );
    let (k, n) = (ODD.k(), ODD.n());
    assert_eq!(gate.a()[ROWS * k..], special.a()[ROWS * k..]);
    for (g, s) in gate.b().chunks_exact(n).zip(special.b().chunks_exact(n)) {
        assert_eq!(g[12..], s[12..]);
    }
    // 1 要素のケースの行と列は、先頭のケースの値の後がどれも `+0.0`。
    for (at, case) in SPECIAL_CASES.into_iter().enumerate().take(12) {
        let Ok(CaseInput::Gemm(g)) = case.input() else {
            panic!("gemm case");
        };
        for p in g.k()..k {
            assert_eq!(special.a()[at * k + p].to_bits(), 0);
            assert_eq!(special.b()[p * n + at].to_bits(), 0);
        }
    }
    // `G12` の行のうち、置き換えた 1 要素のほかは門の入力のまま。
    for row in 12..15 {
        for p in (0..k).filter(|p| *p != row - 12) {
            assert_eq!(gate.a()[row * k + p], special.a()[row * k + p]);
        }
    }
    // 置き換えた値はビットで見る（比べは零の符号を区別しないので、-0.0 はここでしか分からない）。
    for (row, value) in (12..).zip([f32::NAN, f32::INFINITY, f32::NEG_INFINITY]) {
        assert_eq!(bits(special.a()[row * k + row - 12]), bits(value));
    }
    for (row, value) in [(15, -0.0_f32), (16, 0.0)] {
        let placed = &special.a()[row * k..(row + 1) * k];
        assert!(
            placed.iter().all(|x| x.to_bits() == value.to_bits()),
            "row {row}"
        );
    }
}

/// 参照と同じ値を返す腕。
fn echo(dtype: GemmInputDtype) -> Vec<f32> {
    let special = generate_special_f32(ODD).expect("inputs");
    reference_for(ODD, dtype, &special)
        .expect("reference")
        .values()
        .to_vec()
}

#[test]
fn a_matching_arm_reports_every_case_and_the_non_finite_counts() {
    for dtype in DTYPES {
        let values = echo(dtype);
        let (nan, inf) = (
            values.iter().filter(|x| x.is_nan()).count(),
            values.iter().filter(|x| x.is_infinite()).count(),
        );
        let mut calls = 0;
        let result = run_special(ODD, dtype, |inputs| {
            calls += 1;
            assert_eq!(
                matches!(inputs, GateInputs::Binary16(_)),
                dtype == GemmInputDtype::F16Acc
            );
            Ok::<_, Infallible>(GateOutput::F32(values.clone()))
        })
        .expect("run");
        assert_eq!(calls, 1);
        assert!(result.is_match());
        assert_eq!(result.comparison().compared(), 37 * 41);
        assert_eq!((result.reference_nan(), result.reference_inf()), (nan, inf));
        // 1 要素のケース 8 個の有限でない値と `G12` の行だけでなく、交わる行と列の要素も数に入る。
        let single = |i: usize| values[i * 41 + i];
        assert_eq!((0..12).filter(|&i| !single(i).is_finite()).count(), 8);
        let crossing: Vec<f32> = values
            .iter()
            .enumerate()
            .filter(|&(at, _)| {
                let (i, j) = (at / 41, at % 41);
                !(12..ROWS).contains(&i) && !(i < 12 && i == j)
            })
            .map(|(_, &x)| x)
            .collect();
        assert!(crossing.iter().any(|x| x.is_nan()));
        assert!(crossing.iter().any(|x| x.is_infinite()));
        let counts: Vec<_> = result.cases().iter().map(|c| c.compared).collect();
        assert_eq!(counts, [vec![1; 12], vec![5 * 41]].concat());
        let text = result.to_string();
        assert_eq!(text.lines().count(), 14);
        assert!(text.contains(&format!("reference_nan={nan} reference_inf={inf} sha256=")));
        assert!(text.contains("case=g-12 compared=205 mismatches=0 reference_as_designed=true"));
    }
}

#[test]
fn a_wrong_element_is_counted_in_its_case_and_in_the_total() {
    let mut values = echo(GemmInputDtype::F32);
    // `G01` の要素を有限の値に、どのケースにも当たらない要素の 1 つを別の値にする。
    values[0] = 1.0;
    values[20 * 41 + 20] += 1.0;
    let result = run_special(ODD, GemmInputDtype::F32, |_| {
        Ok::<_, Infallible>(GateOutput::F32(values))
    })
    .expect("run");
    assert!(!result.is_match());
    assert_eq!(result.comparison().non_finite_mismatch(), 1);
    assert_eq!(result.comparison().exceeded(), 1);
    let wrong: Vec<_> = result.cases().iter().filter(|c| c.mismatches > 0).collect();
    assert_eq!(wrong.len(), 1);
    assert_eq!((wrong[0].case, wrong[0].mismatches), (CaseId::G01, 1));
}

#[test]
fn the_sign_of_zero_is_not_compared() {
    let mut values = echo(GemmInputDtype::F32);
    let mut flipped = 0;
    for x in values.iter_mut().filter(|x| **x == 0.0) {
        *x = -*x;
        flipped += 1;
    }
    assert!(flipped > 0);
    let result = run_special(ODD, GemmInputDtype::F32, |_| {
        Ok::<_, Infallible>(GateOutput::F32(values))
    })
    .expect("run");
    assert!(result.is_match());
}

#[test]
fn binary16_output_is_compared_with_the_rounded_reference() {
    let special = generate_special_f32(ODD).expect("inputs");
    let rounded = reference_for(ODD, GemmInputDtype::F16Acc, &special)
        .expect("reference")
        .rounded_to_binary16()
        .expect("binary16");
    let run = |dtype| {
        run_special(ODD, dtype, |_| {
            Ok::<_, Infallible>(GateOutput::Binary16(rounded.clone()))
        })
    };
    assert!(run(GemmInputDtype::F16Acc).expect("run").is_match());
    assert!(matches!(
        run(GemmInputDtype::F32),
        Err(GateError::OutputKindMismatch)
    ));
}

#[test]
fn a_failed_arm_and_a_short_output_are_errors() {
    assert!(matches!(
        run_special(ODD, GemmInputDtype::F32, |_| Err::<GateOutput, _>("arm")),
        Err(GateError::Arm("arm"))
    ));
    assert!(matches!(
        run_special(ODD, GemmInputDtype::F32, |_| Ok::<_, Infallible>(
            GateOutput::F32(vec![0.0; 3])
        )),
        Err(GateError::OutputLength {
            expected: 1517,
            actual: 3
        })
    ));
}
