//! 門の行の形に特殊値の 13 ケースを置いた入力と、それを 1 回流して比べる枠（TASK-1014 のポインタ）。
//!
//! 門の行の入力（[`super::gemm_inputs::generate_f32`]）の一部を、[`super::case_inputs`] の `G01`〜`G13` に当たる値で
//! 置き換える。出力の 1 要素だけのケースは、ケースごとに A の 1 行と B の 1 列を使い、先頭にケースの値、残りに `+0.0` を
//! 置く。その行と列の交わる要素の CPU 参照は、元のケースの CPU 参照と同じ値になる。`G12` は、その次の 5 行に、
//! 元のケースと同じ 5 種類の置き換え（列 0 の NaN・列 1 の +Inf・列 2 の -Inf・全列の -0.0・全列の +0.0）をする。
//!
//! 比べは有限でない値の規則つきの `T1`（[`super::special_values`]）で、零の符号は区別しない。元の 13 ケースの
//! CPU 参照は初期値 `+0.0` から積み上げるので、-0.0 は出ない。
//! ケースの行と門の入力の列、門の入力の行とケースの列が交わる要素にも、有限でない値が出る。その数は、参照の全要素で数えて返す。
//! device には触れない。背後実装の試験から呼ばれる。

use std::fmt;
use std::ops::Range;

use super::binary16::widen_binary16_slice;
use super::case_inputs::{CaseId, CaseInput, classify};
use super::cpu_reference::ReferenceError;
use super::gemm_gate::{GateError, GateInputs, GateOutput};
use super::gemm_inputs::{GemmGateRow, GemmInputDtype, GemmInputsF32, generate_f32, reference_for};
use super::special_values::{SpecialComparison, compare_f32_with_special_values};
use super::tolerance::T1;
use crate::hash::sha256_bytes;

/// 置くケース。この順で行と列を割り当てる。
pub const SPECIAL_CASES: [CaseId; 13] = [
    CaseId::G01,
    CaseId::G02,
    CaseId::G03,
    CaseId::G04,
    CaseId::G05,
    CaseId::G06,
    CaseId::G07,
    CaseId::G08,
    CaseId::G09,
    CaseId::G10,
    CaseId::G11,
    CaseId::G13,
    CaseId::G12,
];

/// 出力が 1 要素のケースの数。`G12` の行はこの番号から始まる。
const SINGLE_CASES: usize = 12;
/// `G12` が使う行の数。
const G12_ROWS: usize = 5;

/// ケースが使う出力の範囲。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecialRegion {
    /// 出力の行。
    pub rows: Range<usize>,
    /// 出力の列。
    pub cols: Range<usize>,
}

/// ケースの不一致を数える出力の範囲。`G01`〜`G13` でないケースは `None`。
///
/// 1 要素のケースは交わる 1 要素、`G12` は 5 行の全列。
pub fn special_region(case: CaseId, row: GemmGateRow) -> Option<SpecialRegion> {
    let at = SPECIAL_CASES.iter().position(|&c| c == case)?;
    Some(if case == CaseId::G12 {
        SpecialRegion {
            rows: at..at + G12_ROWS,
            cols: 0..row.n(),
        }
    } else {
        SpecialRegion {
            rows: at..at + 1,
            cols: at..at + 1,
        }
    })
}

/// 門の行の入力に 13 ケースを置いた f32 の入力を作る。
pub fn generate_special_f32(row: GemmGateRow) -> Result<GemmInputsF32, ReferenceError> {
    let (k, n) = (row.k(), row.n());
    let mut inputs = generate_f32(row)?;
    let (a, b) = inputs.parts_mut();
    for (at, case) in SPECIAL_CASES.into_iter().enumerate().take(SINGLE_CASES) {
        let CaseInput::Gemm(g) = case.input()? else {
            continue;
        };
        for p in 0..k {
            // 行の形は 17 行・12 列・k=4 以上なので、どの添字も A・B の長さの中にある。
            a[at * k + p] = g.a().get(p).copied().unwrap_or(0.0);
            b[p * n + at] = g.b().get(p).copied().unwrap_or(0.0);
        }
    }
    for (col, value) in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY]
        .into_iter()
        .enumerate()
    {
        a[(SINGLE_CASES + col) * k + col] = value;
    }
    for (offset, value) in [(3, -0.0), (4, 0.0)] {
        let start = (SINGLE_CASES + offset) * k;
        a[start..start + k].fill(value);
    }
    Ok(inputs)
}

/// ケース 1 つの数え。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecialCaseCount {
    /// ケース。
    pub case: CaseId,
    /// 比べた要素の数。
    pub compared: usize,
    /// 不一致の要素の数。
    pub mismatches: usize,
    /// 範囲の CPU 参照の区分が、元のケースの設計の区分のとおりか。
    pub reference_as_designed: bool,
}

/// 1 回流した結果。
#[derive(Debug, Clone, PartialEq)]
pub struct SpecialRunResult {
    row: GemmGateRow,
    dtype: GemmInputDtype,
    comparison: SpecialComparison,
    cases: Vec<SpecialCaseCount>,
    reference_nan: usize,
    reference_inf: usize,
    output_sha256: [u8; 32],
}

impl SpecialRunResult {
    /// 出力の全要素の比べの集計。
    pub fn comparison(&self) -> &SpecialComparison {
        &self.comparison
    }

    /// ケースごとの数え（[`SPECIAL_CASES`] の順）。
    pub fn cases(&self) -> &[SpecialCaseCount] {
        &self.cases
    }

    /// CPU 参照の全要素のうち NaN の数。
    pub fn reference_nan(&self) -> usize {
        self.reference_nan
    }

    /// CPU 参照の全要素のうち ±Inf の数。
    pub fn reference_inf(&self) -> usize {
        self.reference_inf
    }

    /// 出力の sha256（要素をリトルエンディアンで並べたバイト列の値）。
    pub fn output_sha256(&self) -> [u8; 32] {
        self.output_sha256
    }

    /// 全要素が一致し、どのケースの参照も設計の区分のとおりか。
    pub fn is_match(&self) -> bool {
        self.comparison.is_match()
            && self
                .cases
                .iter()
                .all(|c| c.mismatches == 0 && c.reference_as_designed)
    }
}

impl fmt::Display for SpecialRunResult {
    /// 1 行目に全要素の数え、続けてケースごとに 1 行。
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (row, dtype) = (self.row.name(), self.dtype.name());
        write!(
            f,
            "special row={row} dtype={dtype} compared={} exceeded={} non_finite_mismatch={} reference_nan={} reference_inf={} sha256=",
            self.comparison.compared(),
            self.comparison.exceeded(),
            self.comparison.non_finite_mismatch(),
            self.reference_nan,
            self.reference_inf,
        )?;
        for b in self.output_sha256 {
            write!(f, "{b:02x}")?;
        }
        for c in &self.cases {
            write!(
                f,
                "\nspecial-case row={row} dtype={dtype} case={} compared={} mismatches={} reference_as_designed={}",
                c.case.name(),
                c.compared,
                c.mismatches,
                c.reference_as_designed
            )?;
        }
        Ok(())
    }
}

/// `case` の範囲を `reference`・`actual`（M×N、行優先）から数える。
fn count_case(
    case: CaseId,
    row: GemmGateRow,
    b: &[f32],
    reference: &[f32],
    actual: &[f32],
) -> Result<Option<SpecialCaseCount>, ReferenceError> {
    use super::case_inputs::OutputClass as C;
    let (Some(region), CaseInput::Gemm(g)) = (special_region(case, row), case.input()?) else {
        return Ok(None);
    };
    let n = row.n();
    let mut count = SpecialCaseCount {
        case,
        compared: 0,
        mismatches: 0,
        reference_as_designed: true,
    };
    for i in region.rows.clone() {
        for j in region.cols.clone() {
            let (r, x) = (reference[i * n + j], actual[i * n + j]);
            count.compared += 1;
            let same = compare_f32_with_special_values(&[r], &[x], T1).is_ok_and(|c| c.is_match());
            count.mismatches += usize::from(!same);
            let expected = if case != CaseId::G12 {
                g.design().first().copied()
            } else if j < SINGLE_CASES {
                // 1 要素のケースの列では、B の値が元のケースと違うので区分を決めない。
                None
            } else {
                // 行 1・2 の無限大の向きは、掛ける B の要素の符号で決まる。
                let offset = i - region.rows.start;
                let positive = b.get(offset * n + j).is_some_and(|v| *v > 0.0);
                Some(match offset {
                    0 => C::Nan,
                    1 | 2 if positive == (offset == 1) => C::PosInf,
                    1 | 2 => C::NegInf,
                    _ => C::Zero,
                })
            };
            if expected.is_some_and(|e| e != classify(r)) {
                count.reference_as_designed = false;
            }
        }
    }
    Ok(Some(count))
}

/// 13 ケースを置いた入力を作り、`submit` を 1 回だけ呼び、CPU 参照と比べる。
///
/// 出力が binary16 のときは、参照を binary16 へ 1 回だけ丸めた値と比べる。`F32` の入力に binary16 の出力は
/// [`GateError::OutputKindMismatch`]、出力の長さが M×N と違えば [`GateError::OutputLength`]。
pub fn run_special<E>(
    row: GemmGateRow,
    dtype: GemmInputDtype,
    submit: impl FnOnce(&GateInputs) -> Result<GateOutput, E>,
) -> Result<SpecialRunResult, GateError<E>> {
    let expected = row
        .m()
        .checked_mul(row.n())
        .ok_or(GateError::Reference(ReferenceError::SizeOverflow))?;
    let special = generate_special_f32(row).map_err(GateError::Reference)?;
    let reference = reference_for(row, dtype, &special).map_err(GateError::Reference)?;
    let inputs = match dtype {
        GemmInputDtype::F32 => GateInputs::F32(special.clone()),
        GemmInputDtype::F16Acc => {
            GateInputs::Binary16(special.to_binary16().map_err(GateError::Reference)?)
        }
    };
    let output = submit(&inputs).map_err(GateError::Arm)?;
    let actual_len = match &output {
        GateOutput::F32(v) => v.len(),
        GateOutput::Binary16(v) => v.len(),
    };
    if actual_len != expected {
        return Err(GateError::OutputLength {
            expected,
            actual: actual_len,
        });
    }
    let (reference, actual, bytes) = match output {
        GateOutput::F32(v) => {
            let bytes: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
            (reference.values().to_vec(), v, bytes)
        }
        GateOutput::Binary16(_) if dtype == GemmInputDtype::F32 => {
            return Err(GateError::OutputKindMismatch);
        }
        GateOutput::Binary16(v) => (
            reference
                .rounded_to_binary16_widened()
                .map_err(GateError::Reference)?,
            widen_binary16_slice(&v).map_err(GateError::Reference)?,
            v.iter().flat_map(|x| x.to_le_bytes()).collect(),
        ),
    };
    let comparison =
        compare_f32_with_special_values(&reference, &actual, T1).map_err(GateError::Compare)?;
    let mut cases = Vec::new();
    for case in SPECIAL_CASES {
        let count = count_case(case, row, special.b(), &reference, &actual)
            .map_err(GateError::Reference)?;
        cases.extend(count);
    }
    Ok(SpecialRunResult {
        row,
        dtype,
        comparison,
        cases,
        reference_nan: reference.iter().filter(|x| x.is_nan()).count(),
        reference_inf: reference.iter().filter(|x| x.is_infinite()).count(),
        output_sha256: sha256_bytes(&bytes),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reference_off_the_design_is_reported() {
        let row = GemmGateRow::Odd37x41x53;
        let special = generate_special_f32(row).expect("inputs");
        let reference = reference_for(row, GemmInputDtype::F32, &special).expect("reference");
        let n = row.n();
        for (case, at) in [
            (CaseId::G01, 0),
            (CaseId::G12, SINGLE_CASES * n + 20),
            (CaseId::G12, (SINGLE_CASES + 1) * n + 20),
            (CaseId::G12, (SINGLE_CASES + 4) * n + 20),
        ] {
            let mut values = reference.values().to_vec();
            let count = |v: &[f32]| {
                count_case(case, row, special.b(), v, v)
                    .expect("case")
                    .expect("gemm")
            };
            assert!(count(&values).reference_as_designed);
            // 無限大は符号を変え、ほかは有限の値にする。どちらも元の区分から外れる。
            values[at] = if values[at].is_infinite() {
                -values[at]
            } else {
                1.0
            };
            let wrong = count(&values);
            assert!(!wrong.reference_as_designed);
            assert_eq!(wrong.mismatches, 0);
        }
    }
}
