//! 小さな行列積の試験の入力と形の表（spec TASK-2172 のポインタのみ）。
//!
//! 結果の一致を確かめる試験から呼ばれる。feature `test-support` の裏にだけ公開される。
//! 入力は固定 seed の [`super::gemm_inputs::SplitMix64`] からその場で作り、同じ seed から同じ列になる。
//! 型は f32 と、binary16 のビット列の a・b（積和と c は f32）の 2 つ。並びは行優先で隙間なし。
//! 製品の経路からは参照しない。

use super::cpu_reference::ReferenceError;
use super::gemm_inputs::{GEMM_INPUT_SEED, SplitMix64};

/// 行列積の形。a は `m×k`、b は `k×n`、c は `m×n`（いずれも行優先で隙間なし）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SmallMatmulShape {
    /// a と c の行数。
    pub m: usize,
    /// a の列数と b の行数。
    pub k: usize,
    /// b と c の列数。
    pub n: usize,
}

impl SmallMatmulShape {
    /// a の要素数 `m*k`。積が `usize` に収まらなければ [`ReferenceError::SizeOverflow`]。
    pub fn a_len(self) -> Result<usize, ReferenceError> {
        self.m
            .checked_mul(self.k)
            .ok_or(ReferenceError::SizeOverflow)
    }

    /// b の要素数 `k*n`。積が `usize` に収まらなければ [`ReferenceError::SizeOverflow`]。
    pub fn b_len(self) -> Result<usize, ReferenceError> {
        self.k
            .checked_mul(self.n)
            .ok_or(ReferenceError::SizeOverflow)
    }

    /// c の要素数 `m*n`。積が `usize` に収まらなければ [`ReferenceError::SizeOverflow`]。
    pub fn c_len(self) -> Result<usize, ReferenceError> {
        self.m
            .checked_mul(self.n)
            .ok_or(ReferenceError::SizeOverflow)
    }
}

const fn shape(m: usize, k: usize, n: usize) -> SmallMatmulShape {
    SmallMatmulShape { m, k, n }
}

/// 形の表（12 通り。`(m, k, n)` の順）。
///
/// 各次元が 8 の倍数の形（3）、次元に 1 を含む形（4）、1 を含まず 8 の倍数でない次元を持つ形（5）。k の最大は 64。
pub const SMALL_MATMUL_SHAPES: [SmallMatmulShape; 12] = [
    shape(1, 1, 1),
    shape(1, 8, 8),
    shape(8, 1, 8),
    shape(8, 8, 1),
    shape(8, 8, 8),
    shape(16, 16, 16),
    shape(8, 64, 8),
    shape(7, 8, 8),
    shape(8, 7, 8),
    shape(8, 8, 7),
    shape(9, 9, 9),
    shape(15, 17, 13),
];

/// 入力の生成に使う基の seed。種類の番号と形を足して使う。
pub const SMALL_MATMUL_INPUT_SEED: u64 = GEMM_INPUT_SEED;

/// 整数の入力の絶対値の上限（`Exact` は -16〜16 の整数）。
pub const SMALL_MATMUL_INT_LIMIT: i64 = 16;

/// f32 の特別値の並び（NaN・+Inf・-Inf・+0・-0）。
const SPECIAL_F32: [f32; 5] = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -0.0];

/// binary16 の特別値の並び（`SPECIAL_F32` と同じ順）。
const SPECIAL_F16: [u16; 5] = [0x7E00, 0x7C00, 0xFC00, 0x0000, 0x8000];

/// 種類の番号・形から seed を作る（番号 `<< 48`・m `<< 32`・k `<< 16`・n を足す）。
///
/// 種類・形が違えば値が違うことは、[`SMALL_MATMUL_SHAPES`] の範囲でだけ保証する。
fn seed_from(number: u64, shape: SmallMatmulShape) -> u64 {
    SMALL_MATMUL_INPUT_SEED
        .wrapping_add(number << 48)
        .wrapping_add((shape.m as u64) << 32)
        .wrapping_add((shape.k as u64) << 16)
        .wrapping_add(shape.n as u64)
}

/// f32 の入力の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SmallMatmulF32Kind {
    /// -16〜16 の整数。表の形の範囲で、出力ごとの Σ|a·b| が 2^24 未満。
    Exact,
    /// `[-1, 1)` の一様な値。
    General,
    /// `Exact` と同じ値の一部を NaN・±Inf・±0 に置き換えたもの。
    Special,
    /// 非正規化数と -1・0・1 の混ざり。a の先頭は必ず非正規化数。
    Subnormal,
}

impl SmallMatmulF32Kind {
    /// 4 つの種類すべて。
    pub const ALL: [Self; 4] = [Self::Exact, Self::General, Self::Special, Self::Subnormal];

    /// 種類の名前。
    pub const fn name(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::General => "general",
            Self::Special => "special",
            Self::Subnormal => "subnormal",
        }
    }

    const fn number(self) -> u64 {
        match self {
            Self::Exact => 1,
            Self::General => 2,
            Self::Special => 3,
            Self::Subnormal => 4,
        }
    }

    /// この種類と形の入力を作る seed。
    pub fn seed_for(self, shape: SmallMatmulShape) -> u64 {
        seed_from(self.number(), shape)
    }
}

/// binary16 の入力の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SmallMatmulF16Kind {
    /// `[-1, 1)` の一様な値を binary16 に丸めたもの。
    General,
    /// `General` の値の一部を NaN・±Inf・±0 に置き換えたもの。
    Special,
}

impl SmallMatmulF16Kind {
    /// 2 つの種類すべて。
    pub const ALL: [Self; 2] = [Self::General, Self::Special];

    /// 種類の名前。
    pub const fn name(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Special => "special",
        }
    }

    const fn number(self) -> u64 {
        match self {
            Self::General => 5,
            Self::Special => 6,
        }
    }

    /// この種類と形の入力を作る seed。
    pub fn seed_for(self, shape: SmallMatmulShape) -> u64 {
        seed_from(self.number(), shape)
    }
}

/// f32 の入力 a・b と形。
#[derive(Debug, Clone, PartialEq)]
pub struct SmallMatmulInputsF32 {
    shape: SmallMatmulShape,
    a: Vec<f32>,
    b: Vec<f32>,
}

impl SmallMatmulInputsF32 {
    /// 形。
    pub fn shape(&self) -> SmallMatmulShape {
        self.shape
    }

    /// a（`m×k`、行優先）。
    pub fn a(&self) -> &[f32] {
        &self.a
    }

    /// b（`k×n`、行優先）。
    pub fn b(&self) -> &[f32] {
        &self.b
    }
}

/// binary16 のビット列の入力 a・b と形。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmallMatmulInputsF16 {
    shape: SmallMatmulShape,
    a: Vec<u16>,
    b: Vec<u16>,
}

impl SmallMatmulInputsF16 {
    /// 形。
    pub fn shape(&self) -> SmallMatmulShape {
        self.shape
    }

    /// a（`m×k`、行優先、binary16 のビット列）。
    pub fn a(&self) -> &[u16] {
        &self.a
    }

    /// b（`k×n`、行優先、binary16 のビット列）。
    pub fn b(&self) -> &[u16] {
        &self.b
    }
}

/// 長さ `len` の列を確保する（失敗は `AllocationFailed`）。
fn alloc<T>(len: usize) -> Result<Vec<T>, ReferenceError> {
    let mut v = Vec::new();
    v.try_reserve_exact(len)?;
    Ok(v)
}

/// a・b の長さを形と照らす。順は `a_len` → `b_len` → `c_len` のあふれ → a の長さ → b の長さ。
///
/// 検査の前に確保も添字アクセスもしない。次元 0 は拒まない。
pub(super) fn check_operand_lengths(
    a_len: usize,
    b_len: usize,
    shape: SmallMatmulShape,
) -> Result<(), ReferenceError> {
    let expected_a = shape.a_len()?;
    let expected_b = shape.b_len()?;
    shape.c_len()?;
    if a_len != expected_a {
        return Err(ReferenceError::LengthMismatch {
            input: "a",
            expected: expected_a,
            actual: a_len,
        });
    }
    if b_len != expected_b {
        return Err(ReferenceError::LengthMismatch {
            input: "b",
            expected: expected_b,
            actual: b_len,
        });
    }
    Ok(())
}

/// -16〜16 の整数を f32 で 1 つ引く。
fn draw_int(rng: &mut SplitMix64) -> f32 {
    let limit = SMALL_MATMUL_INT_LIMIT;
    ((rng.next_u64() % (2 * limit as u64 + 1)) as i64 - limit) as f32
}

/// f32 の入力を作る。確保に失敗すれば `AllocationFailed`、形のあふれは `SizeOverflow`。
///
/// a の添字の順、続いて b の添字の順に、1 要素ごとに引く。
/// `Special` は `Exact` と同じ引き方のあと、a の添字 t が 7 の倍数の要素と、b の添字 t が `t % 11 == 3` の要素を特別値に置き換える。
pub fn generate_small_matmul_f32(
    kind: SmallMatmulF32Kind,
    shape: SmallMatmulShape,
) -> Result<SmallMatmulInputsF32, ReferenceError> {
    let a_len = shape.a_len()?;
    let b_len = shape.b_len()?;
    shape.c_len()?;
    let mut a: Vec<f32> = alloc(a_len)?;
    let mut b: Vec<f32> = alloc(b_len)?;
    let mut rng = SplitMix64::new(kind.seed_for(shape));
    for (len, out) in [(a_len, &mut a), (b_len, &mut b)] {
        for _ in 0..len {
            out.push(match kind {
                SmallMatmulF32Kind::Exact | SmallMatmulF32Kind::Special => draw_int(&mut rng),
                SmallMatmulF32Kind::General => rng.next_signed_unit_f32(),
                SmallMatmulF32Kind::Subnormal => draw_subnormal_mix(&mut rng),
            });
        }
    }
    match kind {
        SmallMatmulF32Kind::Special => {
            for (t, x) in a.iter_mut().enumerate() {
                if t % 7 == 0 {
                    *x = SPECIAL_F32[(t / 7) % 5];
                }
            }
            for (t, x) in b.iter_mut().enumerate() {
                if t % 11 == 3 {
                    *x = SPECIAL_F32[(t / 11 + 2) % 5];
                }
            }
        }
        SmallMatmulF32Kind::Subnormal => {
            if let Some(first) = a.first_mut()
                && !first.is_subnormal()
            {
                *first = f32::from_bits(1);
            }
        }
        SmallMatmulF32Kind::Exact | SmallMatmulF32Kind::General => {}
    }
    Ok(SmallMatmulInputsF32 { shape, a, b })
}

/// `Subnormal` の 1 要素。1 回の `next_u64` から、非正規化数か -1・0・1 のどれかを作る。
fn draw_subnormal_mix(rng: &mut SplitMix64) -> f32 {
    let r = rng.next_u64();
    if r & 3 == 0 {
        let sign = ((r >> 63) as u32) << 31;
        let frac = 1 + ((r >> 32) % ((1u64 << 23) - 1)) as u32;
        f32::from_bits(sign | frac)
    } else {
        (((r >> 2) % 3) as i64 - 1) as f32
    }
}

/// binary16 の入力を作る。確保に失敗すれば `AllocationFailed`、形のあふれは `SizeOverflow`。
///
/// 値の引き方は f32 の `General` と同じで、binary16 に丸めたビット列にする。
/// `Special` は置き換えの添字の規則が f32 の `Special` と同じ。
pub fn generate_small_matmul_f16(
    kind: SmallMatmulF16Kind,
    shape: SmallMatmulShape,
) -> Result<SmallMatmulInputsF16, ReferenceError> {
    use super::binary16::f32_to_binary16_bits;
    let a_len = shape.a_len()?;
    let b_len = shape.b_len()?;
    shape.c_len()?;
    let mut a: Vec<u16> = alloc(a_len)?;
    let mut b: Vec<u16> = alloc(b_len)?;
    let mut rng = SplitMix64::new(kind.seed_for(shape));
    for (len, out) in [(a_len, &mut a), (b_len, &mut b)] {
        for _ in 0..len {
            out.push(f32_to_binary16_bits(rng.next_signed_unit_f32()));
        }
    }
    if kind == SmallMatmulF16Kind::Special {
        for (t, x) in a.iter_mut().enumerate() {
            if t % 7 == 0 {
                *x = SPECIAL_F16[(t / 7) % 5];
            }
        }
        for (t, x) in b.iter_mut().enumerate() {
            if t % 11 == 3 {
                *x = SPECIAL_F16[(t / 11 + 2) % 5];
            }
        }
    }
    Ok(SmallMatmulInputsF16 { shape, a, b })
}

/// 入力が「厳密に表せる」ときだけ `Ok(true)`。
///
/// 長さの検査（[`SmallMatmulShape`] の `a_len`・`b_len`・`c_len` のあふれ、a、b の順）のあと、
/// a・b の要素がどれも有限の整数値で、出力ごとの Σ|a·b| が 2^24 未満なら真。-0.0 は 0 とみなす。
///
/// ```
/// use fandhe_silicon_core::parity::small_matmul_inputs::{
///     SMALL_MATMUL_SHAPES, SmallMatmulF32Kind, SmallMatmulShape, generate_small_matmul_f32,
///     is_exact_f32_input,
/// };
///
/// assert_eq!(SMALL_MATMUL_SHAPES.len(), 12);
/// let shape = SmallMatmulShape { m: 2, k: 3, n: 2 };
/// let inputs = generate_small_matmul_f32(SmallMatmulF32Kind::Exact, shape).unwrap();
/// assert!(is_exact_f32_input(inputs.a(), inputs.b(), shape).unwrap());
/// ```
pub fn is_exact_f32_input(
    a: &[f32],
    b: &[f32],
    shape: SmallMatmulShape,
) -> Result<bool, ReferenceError> {
    check_operand_lengths(a.len(), b.len(), shape)?;
    if !a.iter().chain(b).all(|x| x.is_finite() && x.fract() == 0.0) {
        return Ok(false);
    }
    // どれかの次元が 0 なら足す項が無いので、巨大な他の次元を回らずに真を返す。
    if shape.m == 0 || shape.k == 0 || shape.n == 0 {
        return Ok(true);
    }
    // 2^24 未満の整数の和は f64 で厳密。f32 どうしの積も f64 で厳密なので、超えた時点で偽にする。
    let limit = f64::from(1u32 << 24);
    for i in 0..shape.m {
        for j in 0..shape.n {
            let mut sum = 0.0f64;
            for l in 0..shape.k {
                sum += (f64::from(a[i * shape.k + l]) * f64::from(b[l * shape.n + j])).abs();
                if sum >= limit {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::super::binary16::binary16_bits_to_f64;
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn seeds_differ_across_shapes_and_kinds() {
        let mut seen = HashSet::new();
        for shape in SMALL_MATMUL_SHAPES {
            for kind in SmallMatmulF32Kind::ALL {
                assert!(seen.insert(kind.seed_for(shape)));
            }
            for kind in SmallMatmulF16Kind::ALL {
                assert!(seen.insert(kind.seed_for(shape)));
            }
        }
        assert_eq!(seen.len(), 12 * 6);
    }

    #[test]
    fn special_values_correspond_between_f32_and_f16() {
        for (x, bits) in SPECIAL_F32.iter().zip(SPECIAL_F16) {
            let wide = f64::from(*x);
            let half = binary16_bits_to_f64(bits);
            assert_eq!(wide.is_nan(), half.is_nan());
            if !wide.is_nan() {
                assert_eq!(wide.to_bits(), half.to_bits());
            }
        }
    }
}
