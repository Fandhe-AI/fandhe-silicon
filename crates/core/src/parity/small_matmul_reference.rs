//! 小さな行列積の CPU の参照（spec TASK-2172 のポインタのみ）。
//!
//! 結果の一致を確かめる試験から呼ばれる。feature `test-support` の裏にだけ公開される。
//! 参照は a・b を f64 へ正確に広げた積を、k の昇順に f64 で足す。f32 には丸めない。
//! 出力ごとに、足した積の絶対値の和（Σ|x|）も f64 で返す。
//! どの関数も、長さの検査（`a_len` → `b_len` → `c_len` のあふれ → a の長さ → b の長さ）の前に確保も添字アクセスもしない。

use super::binary16::binary16_bits_to_f64;
use super::cpu_reference::ReferenceError;
use super::fallback_compare::flush_subnormal_f32;
use super::small_matmul_inputs::{SmallMatmulShape, check_operand_lengths};

/// f64 の参照の値と、出力ごとの Σ|x|。
#[derive(Debug, Clone, PartialEq)]
pub struct SmallMatmulReference {
    values: Vec<f64>,
    abs_sums: Vec<f64>,
}

impl SmallMatmulReference {
    /// 出力ごとの参照の値（f32 に丸めない f64 の和）。
    pub fn values(&self) -> &[f64] {
        &self.values
    }

    /// 出力ごとの Σ|x|。
    pub fn abs_sums(&self) -> &[f64] {
        &self.abs_sums
    }

    /// 出力の要素数。
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// 出力が空かどうか。
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// 各値を f32 へ 1 回丸めた列。`compare_bits_f32` に渡せる。確保に失敗すれば `AllocationFailed`。
    pub fn rounded_f32(&self) -> Result<Vec<f32>, ReferenceError> {
        let mut out = Vec::new();
        out.try_reserve_exact(self.values.len())?;
        out.extend(self.values.iter().map(|&v| v as f32));
        Ok(out)
    }
}

/// 要素を f64 へ広げる関数で、出力ごとの積和と Σ|x| を作る共通の本体。
fn reference_with<T: Copy>(
    a: &[T],
    b: &[T],
    shape: SmallMatmulShape,
    widen: fn(T) -> f64,
) -> Result<SmallMatmulReference, ReferenceError> {
    check_operand_lengths(a.len(), b.len(), shape)?;
    let c_len = shape.c_len()?;
    let mut values = Vec::new();
    values.try_reserve_exact(c_len)?;
    let mut abs_sums = Vec::new();
    abs_sums.try_reserve_exact(c_len)?;
    for i in 0..shape.m {
        for j in 0..shape.n {
            let mut sum = 0.0f64;
            let mut abs_sum = 0.0f64;
            for l in 0..shape.k {
                let p = widen(a[i * shape.k + l]) * widen(b[l * shape.n + j]);
                sum += p;
                abs_sum += p.abs();
            }
            values.push(sum);
            abs_sums.push(abs_sum);
        }
    }
    Ok(SmallMatmulReference { values, abs_sums })
}

/// f32 の入力の参照。長さが合わなければ `LengthMismatch`、形があふれれば `SizeOverflow`。
///
/// ```
/// use fandhe_silicon_core::parity::small_matmul_inputs::SmallMatmulShape;
/// use fandhe_silicon_core::parity::small_matmul_reference::reference_small_matmul_f32;
///
/// let shape = SmallMatmulShape { m: 2, k: 2, n: 2 };
/// let r = reference_small_matmul_f32(&[1.0, 2.0, 3.0, -4.0], &[5.0, 6.0, 7.0, 8.0], shape).unwrap();
/// assert_eq!(r.values(), &[19.0, 22.0, -13.0, -14.0]);
/// assert_eq!(r.abs_sums(), &[19.0, 22.0, 43.0, 50.0]);
/// ```
pub fn reference_small_matmul_f32(
    a: &[f32],
    b: &[f32],
    shape: SmallMatmulShape,
) -> Result<SmallMatmulReference, ReferenceError> {
    reference_with(a, b, shape, f64::from)
}

/// binary16 のビット列の入力の参照（積和は f64）。エラーは [`reference_small_matmul_f32`] と同じ。
pub fn reference_small_matmul_f16(
    a: &[u16],
    b: &[u16],
    shape: SmallMatmulShape,
) -> Result<SmallMatmulReference, ReferenceError> {
    reference_with(a, b, shape, binary16_bits_to_f64)
}

/// 0 に落とす参照が定まる入力のときだけ `Ok(true)`。
///
/// すべての (i, l, j) の積 p について、a か b が非正規化数なら「p が 0、または有限で |p| < 2^-126」のときだけ可。
/// どちらも非正規化数でなければ「p が有限・0 でない・|p| < 2^-126」のときだけ不可。1 つでも不可なら偽。
/// 長さの検査は [`reference_small_matmul_f32`] と同じ。
pub fn flush_reference_defined_f32(
    a: &[f32],
    b: &[f32],
    shape: SmallMatmulShape,
) -> Result<bool, ReferenceError> {
    check_operand_lengths(a.len(), b.len(), shape)?;
    shape.c_len()?;
    // どれかの次元が 0 なら調べる積が無いので、巨大な他の次元を回らずに真を返す。
    if shape.m == 0 || shape.k == 0 || shape.n == 0 {
        return Ok(true);
    }
    let min_normal = f64::from(f32::MIN_POSITIVE);
    for i in 0..shape.m {
        for l in 0..shape.k {
            let x = a[i * shape.k + l];
            for j in 0..shape.n {
                let y = b[l * shape.n + j];
                let p = f64::from(x) * f64::from(y);
                let tiny = p.is_finite() && p.abs() < min_normal;
                let ok = if x.is_subnormal() || y.is_subnormal() {
                    p == 0.0 || tiny
                } else {
                    !(tiny && p != 0.0)
                };
                if !ok {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

/// 非正規化数を 0 に落とす参照の値（f32）と Σ|x|（置き換えの後の積）。
#[derive(Debug, Clone, PartialEq)]
pub struct SmallMatmulFlushReference {
    values: Vec<f32>,
    abs_sums: Vec<f64>,
}

impl SmallMatmulFlushReference {
    /// 出力ごとの参照の値。`compare_relative_sum_f32` の `reference` に渡せる。
    pub fn values(&self) -> &[f32] {
        &self.values
    }

    /// 出力ごとの Σ|x|。
    pub fn abs_sums(&self) -> &[f64] {
        &self.abs_sums
    }

    /// 出力の要素数。
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// 出力が空かどうか。
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

/// 非正規化数を 0 に落とす参照。[`flush_reference_defined_f32`] が偽なら `Ok(None)`。
///
/// 真なら、非正規化数の入力を +0 に置き換えて f64 で積和し、f32 へ 1 回丸め、丸めた値が非正規化数なら +0 にする。
///
/// ```
/// use fandhe_silicon_core::parity::small_matmul_inputs::SmallMatmulShape;
/// use fandhe_silicon_core::parity::small_matmul_reference::reference_small_matmul_f32_flush;
///
/// let shape = SmallMatmulShape { m: 1, k: 1, n: 1 };
/// let none = reference_small_matmul_f32_flush(&[2f32.powi(-100)], &[2f32.powi(-30)], shape).unwrap();
/// assert!(none.is_none());
/// ```
pub fn reference_small_matmul_f32_flush(
    a: &[f32],
    b: &[f32],
    shape: SmallMatmulShape,
) -> Result<Option<SmallMatmulFlushReference>, ReferenceError> {
    if !flush_reference_defined_f32(a, b, shape)? {
        return Ok(None);
    }
    let c_len = shape.c_len()?;
    let mut values = Vec::new();
    values.try_reserve_exact(c_len)?;
    let mut abs_sums = Vec::new();
    abs_sums.try_reserve_exact(c_len)?;
    for i in 0..shape.m {
        for j in 0..shape.n {
            let mut sum = 0.0f64;
            let mut abs_sum = 0.0f64;
            for l in 0..shape.k {
                let x = flush_subnormal_f32(a[i * shape.k + l]);
                let y = flush_subnormal_f32(b[l * shape.n + j]);
                let p = f64::from(x) * f64::from(y);
                sum += p;
                abs_sum += p.abs();
            }
            values.push(flush_subnormal_f32(sum as f32));
            abs_sums.push(abs_sum);
        }
    }
    Ok(Some(SmallMatmulFlushReference { values, abs_sums }))
}
