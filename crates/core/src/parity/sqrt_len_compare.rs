//! 長さ K の平方根に比例する許容で、f32 の行列積の出力を f64 の参照と比べる道具（spec TASK-88 のポインタのみ）。
//!
//! 許容は `8 × √K × 2^-24 × Σ|a||b|`。係数は長さ K だけで決まり、呼び手は選べない。
//! 符号が混ざる決まった入力のためのもの。同じ符号の項が長く続く入力には使わない
//! （丸めの誤差が一方向に積もり、昇順に正しく足した f32 の和でも許容を超える）。
//! feature `test-support` の裏にだけ公開される。背後実装の出力を比べる試験から呼ばれる。

use super::cpu_reference::ReferenceError;
use super::fallback_compare::{OrderVerdict, judge_order_f64_reference};
use super::tolerance::CompareError;

/// 係数の定数倍。
const FACTOR: f64 = 8.0;
/// f32 の単位丸め `2^-24`。
const F32_UNIT_ROUNDOFF: f64 = 1.0 / 16_777_216.0;

/// 長さ `k` の係数 `8 × √k × 2^-24`。`k` は詰め物の前の、足し込む項の数。
pub fn sqrt_len_coefficient(k: usize) -> f64 {
    FACTOR * (k as f64).sqrt() * F32_UNIT_ROUNDOFF
}

/// 1 回の走査で作った参照の 3 本（どれも `m×n` の行優先）。
#[derive(Debug, Clone, PartialEq)]
pub struct GemmSumReference {
    f32_values: Vec<f32>,
    f64_values: Vec<f64>,
    abs_sums: Vec<f64>,
}

impl GemmSumReference {
    /// f32 で足した値。[`super::cpu_reference::reference_gemm_f32`] とビット同一。
    pub fn f32_values(&self) -> &[f32] {
        &self.f32_values
    }

    /// f64 で足した値（f32 に丸めない）。
    pub fn f64_values(&self) -> &[f64] {
        &self.f64_values
    }

    /// 出力ごとの `Σ|a||b|`。
    pub fn abs_sums(&self) -> &[f64] {
        &self.abs_sums
    }

    /// (f32 の和, f64 の和, `Σ|a||b|`) に分解する。
    pub fn into_parts(self) -> (Vec<f32>, Vec<f64>, Vec<f64>) {
        (self.f32_values, self.f64_values, self.abs_sums)
    }
}

/// `len` 個の既定値の列。確保に失敗すれば `AllocationFailed`。
fn zeros<T: Clone + Default>(len: usize) -> Result<Vec<T>, ReferenceError> {
    let mut out = Vec::new();
    out.try_reserve_exact(len)?;
    out.resize(len, T::default());
    Ok(out)
}

/// `a (m×k) * b (k×n)` の f32 の和・f64 の和・`Σ|a||b|` を 1 回の走査で作る。
///
/// - 走査は `a` の行を固定して `b` の行を横に足し込む順。出力 1 個から見た足す順は `k` の昇順。
/// - f32 の和は `mul_add`、f64 の和は f64 へ広げた値の積を足す。
/// - エラー: 長さ違いは `LengthMismatch`、次元の積のあふれは `SizeOverflow`、確保の失敗は
///   `AllocationFailed`。検査が済むまで確保も添字アクセスもしない。
///
/// ```
/// use fandhe_silicon_core::parity::sqrt_len_compare::reference_gemm_sums;
///
/// let r = reference_gemm_sums(&[1.0, 2.0, 3.0, -4.0], &[5.0, 6.0, 7.0, 8.0], 2, 2, 2).unwrap();
/// assert_eq!(r.f32_values(), &[19.0, 22.0, -13.0, -14.0]);
/// assert_eq!(r.f64_values(), &[19.0, 22.0, -13.0, -14.0]);
/// assert_eq!(r.abs_sums(), &[19.0, 22.0, 43.0, 50.0]);
/// ```
pub fn reference_gemm_sums(
    a: &[f32],
    b: &[f32],
    m: usize,
    k: usize,
    n: usize,
) -> Result<GemmSumReference, ReferenceError> {
    let a_len = m.checked_mul(k).ok_or(ReferenceError::SizeOverflow)?;
    let b_len = k.checked_mul(n).ok_or(ReferenceError::SizeOverflow)?;
    let c_len = m.checked_mul(n).ok_or(ReferenceError::SizeOverflow)?;
    for (input, expected, actual) in [("a", a_len, a.len()), ("b", b_len, b.len())] {
        if actual != expected {
            return Err(ReferenceError::LengthMismatch {
                input,
                expected,
                actual,
            });
        }
    }
    let mut f32_values: Vec<f32> = zeros(c_len)?;
    let mut f64_values: Vec<f64> = zeros(c_len)?;
    let mut abs_sums: Vec<f64> = zeros(c_len)?;
    // 足す項が無ければ、出力は全部 +0.0 のまま。
    if c_len > 0 && k > 0 {
        let rows = f32_values
            .chunks_exact_mut(n)
            .zip(f64_values.chunks_exact_mut(n))
            .zip(abs_sums.chunks_exact_mut(n));
        for (((row32, row64), row_abs), a_row) in rows.zip(a.chunks_exact(k)) {
            for (&x, b_row) in a_row.iter().zip(b.chunks_exact(n)) {
                let outs = row32.iter_mut().zip(row64.iter_mut()).zip(&mut *row_abs);
                for (((acc32, acc64), acc_abs), &y) in outs.zip(b_row) {
                    *acc32 = x.mul_add(y, *acc32);
                    let p = f64::from(x) * f64::from(y);
                    *acc64 += p;
                    *acc_abs += p.abs();
                }
            }
        }
    }
    Ok(GemmSumReference {
        f32_values,
        f64_values,
        abs_sums,
    })
}

/// [`compare_sqrt_len_abs_sum`] の集計。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SqrtLenComparison {
    compared: usize,
    exceeded: usize,
    non_finite_mismatch: usize,
    max_ratio: f64,
    max_ratio_at: Option<usize>,
}

impl SqrtLenComparison {
    /// 比べた要素数。
    pub fn compared(&self) -> usize {
        self.compared
    }

    /// 差が許容を超えた要素数。
    pub fn exceeded(&self) -> usize {
        self.exceeded
    }

    /// 有限でない値が食い違った要素数。
    pub fn non_finite_mismatch(&self) -> usize {
        self.non_finite_mismatch
    }

    /// 差を許容で割った値の最大。差が 0 なら 0、許容が 0 で差があれば +Inf。
    /// 有限でない値が絡む要素と、両方が零の要素は含めない。含める要素が無ければ 0。
    pub fn max_ratio(&self) -> f64 {
        self.max_ratio
    }

    /// [`Self::max_ratio`] の要素の添字（同じ値なら小さい添字）。比が 0 より大きい要素が無ければ `None`。
    pub fn max_ratio_at(&self) -> Option<usize> {
        self.max_ratio_at
    }

    /// 外れも有限でない値の食い違いも無いときだけ真。
    pub fn is_match(&self) -> bool {
        self.exceeded == 0 && self.non_finite_mismatch == 0
    }
}

/// f32 の出力を、f64 の参照と `|f64(実測) − 参照| ≤ 8√k·2^-24 × Σ|a||b|` で要素ごとに比べる。
///
/// - 境目は含む（等しければ一致）。有限でない値と零は [`judge_order_f64_reference`] の順で先に決める。
/// - `k` は詰め物の前の長さ。`abs_sums` が有限でない・負の要素と、許容の積が溢れる要素は、前段で
///   決まらなければ外れにする。
/// - エラー: 長さの違いは `LengthMismatch`（`actual` の側、`abs_sums` の側の順）、長さ 0 は
///   `EmptyInput`。確保はしない。
/// - 同じ符号の項が長く続く入力には使わない（モジュールの説明）。
pub fn compare_sqrt_len_abs_sum(
    reference: &[f64],
    actual: &[f32],
    abs_sums: &[f64],
    k: usize,
) -> Result<SqrtLenComparison, CompareError> {
    for other in [actual.len(), abs_sums.len()] {
        if other != reference.len() {
            return Err(CompareError::LengthMismatch {
                reference: reference.len(),
                actual: other,
            });
        }
    }
    if reference.is_empty() {
        return Err(CompareError::EmptyInput);
    }
    let coefficient = sqrt_len_coefficient(k);
    let mut result = SqrtLenComparison {
        compared: reference.len(),
        exceeded: 0,
        non_finite_mismatch: 0,
        max_ratio: 0.0,
        max_ratio_at: None,
    };
    for (i, ((&r, &a), &s)) in reference.iter().zip(actual).zip(abs_sums).enumerate() {
        match judge_order_f64_reference(r, a) {
            OrderVerdict::BothNan | OrderVerdict::SameInfinity | OrderVerdict::BothZero => continue,
            OrderVerdict::NonFiniteMismatch => {
                result.non_finite_mismatch += 1;
                continue;
            }
            OrderVerdict::Numeric => {}
        }
        let error = (f64::from(a) - r).abs();
        let bound = coefficient * s;
        // 積が溢れて +Inf になった許容は、どの差も通してしまうので使わない。
        let usable = s >= 0.0 && bound.is_finite();
        let within = usable && error <= bound;
        if !within {
            result.exceeded += 1;
        }
        let ratio = if usable && error == 0.0 {
            0.0
        } else if usable && bound > 0.0 {
            error / bound
        } else {
            f64::INFINITY
        };
        if ratio > result.max_ratio {
            result.max_ratio = ratio;
            result.max_ratio_at = Some(i);
        }
    }
    Ok(result)
}
