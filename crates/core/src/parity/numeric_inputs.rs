//! 数値の入力の表と CPU の参照（spec TASK-2150 の 2/6）。
//!
//! 型（f16・f32・f64）・演算（加算・減算・乗算・積和・`min`・`max`・`clamp`・変換）ごとに、
//! 境界の値の全組・出力が非正規化数になる組・積和の丸めが 1 回と 2 回で違う組・変換の組を作り、
//! 各行に「非正規化数を保つ参照」と「±0 に置き換える参照」を持たせる。
//! 表は同じ seed から毎回同じバイト列になり、ファイルには置かない（[`NumericInputTable::sha256`] で照合する）。
//! 生成は libm を使わず、ビットの組み立てと基本演算だけで行う。f32 から i32・u32 への変換は、端に飽和してから零の方向へ丸める。

use super::binary16::{
    binary16_bits_to_f32, binary16_bits_to_f64, f32_to_binary16_bits, f64_to_binary16_bits,
};
use super::cpu_reference::ReferenceError;
use super::fallback_inputs::S_VALUES;
use super::fallback_reference::reference_f16_fma;
use super::gemm_inputs::SplitMix64;
use crate::hash::sha256_bytes;

/// 入力の型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NumericType {
    /// binary16（値は下位 16 ビット）。
    F16,
    /// binary32（値は下位 32 ビット）。
    F32,
    /// binary64。
    F64,
}

/// 変換の行き先。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConvertTarget {
    /// binary16。
    F16,
    /// binary32。
    F32,
    /// 8 ビットの符号つき正規化整数。
    Snorm8,
    /// 16 ビットの符号つき正規化整数。
    Snorm16,
    /// 8 ビットの符号なし正規化整数。
    Unorm8,
    /// 16 ビットの符号なし正規化整数。
    Unorm16,
    /// 32 ビットの符号つき整数。
    I32,
    /// 32 ビットの符号なし整数。
    U32,
}

/// 演算。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NumericOp {
    /// `a + b`。
    Add,
    /// `a - b`。
    Sub,
    /// `a * b`。
    Mul,
    /// `a * b + c`（丸めは 1 回）。
    Fma,
    /// 小さい方。
    Min,
    /// 大きい方。
    Max,
    /// `min(max(x, lo), hi)`。
    Clamp,
    /// 型の変換。
    Convert(ConvertTarget),
}

/// 行の群。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NumericGroup {
    /// 境界の 15 値の全組。
    Boundary,
    /// 入力が全て 0 でない正規化数で、保つ参照が 0 でない非正規化数になる組。
    OutputSubnormal,
    /// 入力が全て有限の正規化数で、丸め 1 回の参照と 2 回の参照のビットが違う組。
    FmaRounding,
    /// f32 から 7 つの行き先への変換の組。
    Conversion,
}

/// 表の生成に使う基の seed。群・演算・型の番号を足して生成器ごとの seed にする。
pub const NUMERIC_INPUT_SEED: u64 = 0xD1B5_4A32_D192_ED03;

/// [`NumericInputTable::sha256`] が返す値。
pub const NUMERIC_INPUT_TABLE_SHA256: [u8; 32] = [
    0xC6, 0x4F, 0x51, 0xF8, 0xA8, 0x3B, 0x4B, 0x96, 0xC7, 0xC1, 0xFA, 0x01, 0x07, 0x74, 0x32, 0xC3,
    0x0A, 0xFB, 0xC3, 0xA1, 0x5A, 0x67, 0xAD, 0x3A, 0x69, 0xBF, 0xB3, 0x7A, 0x74, 0x63, 0x91, 0x0C,
];

/// 出力側の flush の群と積和の群の、(演算, 型) ごとの行数。
const SELECTED_ROWS: usize = 64;
/// 候補を試す回数の上限。
const TRIAL_LIMIT: u64 = 1 << 20;
/// 1 行のバイト数。
const ROW_BYTES: usize = 53;
/// バイト列の頭（seed と行の数）のバイト数。
const HEADER_BYTES: usize = 16;

const F32_BOUNDARY: [u64; 15] = [
    0x0000_0000,
    0x8000_0000,
    0x0000_0001,
    0x8000_0001,
    0x007F_FFFF,
    0x807F_FFFF,
    0x0080_0000,
    0x8080_0000,
    0x3F80_0000,
    0xBF80_0000,
    0x7F7F_FFFF,
    0xFF7F_FFFF,
    0x7F80_0000,
    0xFF80_0000,
    0x7FC0_0000,
];

const F64_BOUNDARY: [u64; 15] = [
    0,
    0x8000_0000_0000_0000,
    1,
    0x8000_0000_0000_0001,
    0x000F_FFFF_FFFF_FFFF,
    0x800F_FFFF_FFFF_FFFF,
    0x0010_0000_0000_0000,
    0x8010_0000_0000_0000,
    0x3FF0_0000_0000_0000,
    0xBFF0_0000_0000_0000,
    0x7FEF_FFFF_FFFF_FFFF,
    0xFFEF_FFFF_FFFF_FFFF,
    0x7FF0_0000_0000_0000,
    0xFFF0_0000_0000_0000,
    0x7FF8_0000_0000_0000,
];

/// 変換の群の入力（f32 のビット列）。各値の直後に符号を反転した値が続く。
const CONVERSION_BASE: [u32; 20] = [
    0x0000_0000, // 0
    0x0000_0001, // 最小の非正規化数
    0x007F_FFFF, // 最大の非正規化数
    0x3300_0000, // 2^-25
    0x3340_0000, // 3 * 2^-26
    0x3380_0000, // 2^-24
    0x3880_0000, // 2^-14
    0x3F80_1000, // 1 + 2^-11
    0x3F80_3000, // 1 + 3 * 2^-11
    0x477F_E000, // 65504
    0x477F_EF00, // 65519
    0x477F_F000, // 65520
    0x7F7F_FFFF, // 最大の有限値
    0x7F80_0000, // +Inf
    0x7FC0_0000, // NaN
    0x3F00_0000, // 0.5
    0x3EFF_FFFF, // 0.5 の直下
    0x3F00_0001, // 0.5 の直上
    0x3F80_0000, // 1
    0x3FC0_0000, // 1.5
];

/// 整数への変換の群の入力（f32 のビット列）。各値の直後に符号を反転した値が続く。
const INT_CONVERSION_BASE: [u32; 13] = [
    0x0000_0000, // 0
    0x0000_0001, // 最小の非正規化数
    0x3F00_0000, // 0.5
    0x3F80_0000, // 1
    0x3FC0_0000, // 1.5
    0x4030_0000, // 2.75
    0x4EFF_FFFF, // 2147483520
    0x4F00_0000, // 2^31
    0x4F7F_FFFF, // 4294967040
    0x4F80_0000, // 2^32
    0x7F7F_FFFF, // 最大の有限値
    0x7F80_0000, // +Inf
    0x7FC0_0000, // NaN
];

/// 型ごとの境界の 15 値（ビット列）。
///
/// 並びは +0・-0・最小の非正規化数（正負）・最大の非正規化数（正負）・最小の正規化数（正負）・
/// ±1・最大の有限値（正負）・±Inf・NaN。f16 は `fallback_inputs::S_VALUES` と同じ並び。
///
/// ```
/// use fandhe_silicon_core::parity::fallback_inputs::S_VALUES;
/// use fandhe_silicon_core::parity::numeric_inputs::{boundary_values, NumericType};
///
/// let values = boundary_values(NumericType::F16);
/// for (got, want) in values.iter().zip(S_VALUES.iter()) {
///     assert_eq!(*got, u64::from(*want));
/// }
/// ```
#[must_use]
pub fn boundary_values(ty: NumericType) -> [u64; 15] {
    match ty {
        NumericType::F16 => {
            let mut out = [0u64; 15];
            for (slot, v) in out.iter_mut().zip(S_VALUES.iter()) {
                *slot = u64::from(*v);
            }
            out
        }
        NumericType::F32 => F32_BOUNDARY,
        NumericType::F64 => F64_BOUNDARY,
    }
}

/// 表の 1 行。引数と参照は u64 のビット列で持つ（f16 は下位 16 ビット・f32 は下位 32 ビット）。
///
/// snorm・unorm・i32 への変換の参照は、整数を i64 で作って `as u64` で持つ。u32 への変換の参照は `u64` で持つ。
/// 結果が NaN の参照は、型ごとの正規の静かな NaN（f16 `0x7E00`・f32 `0x7FC0_0000`・f64 `0x7FF8_0000_0000_0000`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NumericRow {
    op: NumericOp,
    ty: NumericType,
    group: NumericGroup,
    arg_count: u8,
    args: [u64; 3],
    keep: Option<u64>,
    flush: Option<u64>,
    double_rounded: Option<u64>,
    keep_zero_sign_free: bool,
    flush_zero_sign_free: bool,
    has_nan_operand: bool,
    clamp_bounds_inverted: bool,
}

impl NumericRow {
    /// 演算。
    #[must_use]
    pub fn op(&self) -> NumericOp {
        self.op
    }

    /// 入力の型。
    #[must_use]
    pub fn input_type(&self) -> NumericType {
        self.ty
    }

    /// 群。
    #[must_use]
    pub fn group(&self) -> NumericGroup {
        self.group
    }

    /// 引数。長さは演算の引数の数（変換 1・`min`・`max`・加減乗 2・積和と `clamp` 3）。
    #[must_use]
    pub fn args(&self) -> &[u64] {
        self.args.get(..usize::from(self.arg_count)).unwrap_or(&[])
    }

    /// 非正規化数を保つ参照。NaN を含む `min`・`max`・`clamp` と、lo > hi の `clamp` は `None`。
    #[must_use]
    pub fn keep(&self) -> Option<u64> {
        self.keep
    }

    /// 非正規化数を ±0 に置き換える参照。`keep` が `None` の行は `None`。
    #[must_use]
    pub fn flush(&self) -> Option<u64> {
        self.flush
    }

    /// 積和の丸めを 2 回にした参照。積和の群の行だけ `Some`。
    #[must_use]
    pub fn double_rounded(&self) -> Option<u64> {
        self.double_rounded
    }

    /// 保つ参照が零のとき、その零の符号を比べない行か。
    #[must_use]
    pub fn keep_zero_sign_free(&self) -> bool {
        self.keep_zero_sign_free
    }

    /// 落とす参照が零のとき、その零の符号を比べない行か。
    #[must_use]
    pub fn flush_zero_sign_free(&self) -> bool {
        self.flush_zero_sign_free
    }

    /// 引数に NaN があるか。
    #[must_use]
    pub fn has_nan_operand(&self) -> bool {
        self.has_nan_operand
    }

    /// `clamp` で lo と hi がどちらも NaN でなく lo > hi か。
    #[must_use]
    pub fn clamp_bounds_inverted(&self) -> bool {
        self.clamp_bounds_inverted
    }
}

/// 入力の表。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NumericInputTable {
    seed: u64,
    rows: Vec<NumericRow>,
}

impl NumericInputTable {
    /// 生成に使った基の seed。
    #[must_use]
    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// 行。並びは型（f16・f32・f64）・群（宣言の順）・演算（宣言の順）・引数の組の順。
    #[must_use]
    pub fn rows(&self) -> &[NumericRow] {
        &self.rows
    }

    /// 表のバイト列。
    ///
    /// 頭に seed と行の数（どちらも u64 の LE）。続けて 1 行 53 バイトを行の順に並べる。
    /// 1 行は、演算・型・群・引数の数（各 u8）、引数 3 つ（各 u64 の LE。使わない欄は 0）、
    /// 保つ参照・落とす参照・2 回丸めの参照（各 u64 の LE。無い欄は 0）、旗（u8）。
    /// 旗のビットは 0 保つ参照あり・1 落とす参照あり・2 2 回丸めの参照あり・3 保つ参照は零の符号を見ない・
    /// 4 落とす参照は零の符号を見ない・5 NaN の引数あり・6 `clamp` の lo > hi。
    ///
    /// 長さの計算があふれたら [`ReferenceError::SizeOverflow`]、確保に失敗したら
    /// [`ReferenceError::AllocationFailed`] を返す。
    pub fn to_bytes(&self) -> Result<Vec<u8>, ReferenceError> {
        let body = self
            .rows
            .len()
            .checked_mul(ROW_BYTES)
            .ok_or(ReferenceError::SizeOverflow)?;
        let total = body
            .checked_add(HEADER_BYTES)
            .ok_or(ReferenceError::SizeOverflow)?;
        let mut out = Vec::new();
        out.try_reserve_exact(total)?;
        out.extend_from_slice(&self.seed.to_le_bytes());
        out.extend_from_slice(&(self.rows.len() as u64).to_le_bytes());
        for row in &self.rows {
            out.push(op_number(row.op));
            out.push(type_number(row.ty));
            out.push(group_number(row.group));
            out.push(row.arg_count);
            for arg in row.args {
                out.extend_from_slice(&arg.to_le_bytes());
            }
            for r in [row.keep, row.flush, row.double_rounded] {
                out.extend_from_slice(&r.unwrap_or(0).to_le_bytes());
            }
            out.push(flag_byte(row));
        }
        Ok(out)
    }

    /// [`Self::to_bytes`] の SHA-256。
    pub fn sha256(&self) -> Result<[u8; 32], ReferenceError> {
        Ok(sha256_bytes(&self.to_bytes()?))
    }
}

/// 入力の表を作る。
///
/// 同じ seed から毎回同じ表になる。出力側の flush の群と積和の群は、候補を作って条件を満たす行だけを
/// (演算, 型) ごとに 64 行集める。候補は 1 組ごとに `1 << 20` 回までしか試さず、届かなければ
/// `ReferenceError::LengthMismatch`（`input` は群の名前、`expected` は 64）を返す。
///
/// ```
/// use fandhe_silicon_core::parity::cpu_reference::ReferenceError;
/// use fandhe_silicon_core::parity::numeric_inputs::{
///     numeric_input_table, NUMERIC_INPUT_SEED, NUMERIC_INPUT_TABLE_SHA256,
/// };
///
/// # fn main() -> Result<(), ReferenceError> {
/// let table = numeric_input_table()?;
/// assert_eq!(table.seed(), NUMERIC_INPUT_SEED);
/// assert_eq!(table.sha256()?, NUMERIC_INPUT_TABLE_SHA256);
/// # Ok(())
/// # }
/// ```
pub fn numeric_input_table() -> Result<NumericInputTable, ReferenceError> {
    let types = [NumericType::F16, NumericType::F32, NumericType::F64];
    let boundary = boundary_rows_per_type()?;
    let capacity = boundary
        .checked_mul(types.len())
        .and_then(|n| n.checked_add(SELECTED_ROWS * (14 + 3)))
        .and_then(|n| n.checked_add(CONVERSION_BASE.len() * 2 * 5))
        .and_then(|n| n.checked_add(INT_CONVERSION_BASE.len() * 2 * 2))
        .ok_or(ReferenceError::SizeOverflow)?;
    let mut rows = Vec::new();
    rows.try_reserve_exact(capacity)?;
    for ty in types {
        let convert = match ty {
            NumericType::F16 | NumericType::F64 => ConvertTarget::F32,
            NumericType::F32 => ConvertTarget::F16,
        };
        let ops = [
            NumericOp::Add,
            NumericOp::Sub,
            NumericOp::Mul,
            NumericOp::Fma,
            NumericOp::Min,
            NumericOp::Max,
            NumericOp::Clamp,
            NumericOp::Convert(convert),
        ];
        for op in ops {
            push_boundary_rows(&mut rows, op, ty);
        }
        for op in [
            NumericOp::Add,
            NumericOp::Sub,
            NumericOp::Mul,
            NumericOp::Fma,
        ] {
            collect_selected(&mut rows, NumericGroup::OutputSubnormal, op, ty)?;
        }
        if ty != NumericType::F16 {
            collect_selected(
                &mut rows,
                NumericGroup::OutputSubnormal,
                NumericOp::Convert(convert),
                ty,
            )?;
        }
        collect_selected(&mut rows, NumericGroup::FmaRounding, NumericOp::Fma, ty)?;
        if ty == NumericType::F32 {
            push_conversion_rows(&mut rows);
        }
    }
    Ok(NumericInputTable {
        seed: NUMERIC_INPUT_SEED,
        rows,
    })
}

/// 引数に NaN・±Inf・±0 のどれかがある境界の行と、積和の群の行か。
///
/// 判定は入力の型のビットで行う。
#[must_use]
pub fn fast_math_sensitive(row: &NumericRow) -> bool {
    match row.group {
        NumericGroup::FmaRounding => true,
        NumericGroup::Boundary => row
            .args()
            .iter()
            .any(|&a| is_nan(row.ty, a) || is_inf(row.ty, a) || is_zero(row.ty, a)),
        NumericGroup::OutputSubnormal | NumericGroup::Conversion => false,
    }
}

fn op_number(op: NumericOp) -> u8 {
    match op {
        NumericOp::Add => 0,
        NumericOp::Sub => 1,
        NumericOp::Mul => 2,
        NumericOp::Fma => 3,
        NumericOp::Min => 4,
        NumericOp::Max => 5,
        NumericOp::Clamp => 6,
        NumericOp::Convert(ConvertTarget::F16) => 7,
        NumericOp::Convert(ConvertTarget::F32) => 8,
        NumericOp::Convert(ConvertTarget::Snorm8) => 9,
        NumericOp::Convert(ConvertTarget::Snorm16) => 10,
        NumericOp::Convert(ConvertTarget::Unorm8) => 11,
        NumericOp::Convert(ConvertTarget::Unorm16) => 12,
        NumericOp::Convert(ConvertTarget::I32) => 13,
        NumericOp::Convert(ConvertTarget::U32) => 14,
    }
}

fn type_number(ty: NumericType) -> u8 {
    match ty {
        NumericType::F16 => 0,
        NumericType::F32 => 1,
        NumericType::F64 => 2,
    }
}

fn group_number(group: NumericGroup) -> u8 {
    match group {
        NumericGroup::Boundary => 0,
        NumericGroup::OutputSubnormal => 1,
        NumericGroup::FmaRounding => 2,
        NumericGroup::Conversion => 3,
    }
}

fn group_name(group: NumericGroup) -> &'static str {
    match group {
        NumericGroup::Boundary => "boundary",
        NumericGroup::OutputSubnormal => "output_subnormal",
        NumericGroup::FmaRounding => "fma_rounding",
        NumericGroup::Conversion => "conversion",
    }
}

fn arg_count(op: NumericOp) -> usize {
    match op {
        NumericOp::Convert(_) => 1,
        NumericOp::Add | NumericOp::Sub | NumericOp::Mul | NumericOp::Min | NumericOp::Max => 2,
        NumericOp::Fma | NumericOp::Clamp => 3,
    }
}

fn flag_byte(row: &NumericRow) -> u8 {
    let bits = [
        row.keep.is_some(),
        row.flush.is_some(),
        row.double_rounded.is_some(),
        row.keep_zero_sign_free,
        row.flush_zero_sign_free,
        row.has_nan_operand,
        row.clamp_bounds_inverted,
    ];
    bits.iter()
        .enumerate()
        .fold(0u8, |acc, (i, &b)| acc | (u8::from(b) << i))
}

// ---- 型ごとのビットの扱い -------------------------------------------------

fn man_bits(ty: NumericType) -> u32 {
    match ty {
        NumericType::F16 => 10,
        NumericType::F32 => 23,
        NumericType::F64 => 52,
    }
}

fn exp_bits(ty: NumericType) -> u32 {
    match ty {
        NumericType::F16 => 5,
        NumericType::F32 => 8,
        NumericType::F64 => 11,
    }
}

fn sign_mask(ty: NumericType) -> u64 {
    1u64 << (man_bits(ty) + exp_bits(ty))
}

fn exp_max(ty: NumericType) -> u64 {
    (1u64 << exp_bits(ty)) - 1
}

fn bias(ty: NumericType) -> i32 {
    (1i32 << (exp_bits(ty) - 1)) - 1
}

fn man_mask(ty: NumericType) -> u64 {
    (1u64 << man_bits(ty)) - 1
}

fn exp_field(ty: NumericType, bits: u64) -> u64 {
    (bits >> man_bits(ty)) & exp_max(ty)
}

fn is_nan(ty: NumericType, bits: u64) -> bool {
    exp_field(ty, bits) == exp_max(ty) && bits & man_mask(ty) != 0
}

fn is_inf(ty: NumericType, bits: u64) -> bool {
    exp_field(ty, bits) == exp_max(ty) && bits & man_mask(ty) == 0
}

fn is_zero(ty: NumericType, bits: u64) -> bool {
    bits & !sign_mask(ty) == 0
}

fn is_subnormal(ty: NumericType, bits: u64) -> bool {
    exp_field(ty, bits) == 0 && bits & man_mask(ty) != 0
}

fn is_normal(ty: NumericType, bits: u64) -> bool {
    let e = exp_field(ty, bits);
    e != 0 && e != exp_max(ty)
}

fn flush_bits(ty: NumericType, bits: u64) -> u64 {
    if is_subnormal(ty, bits) {
        bits & sign_mask(ty)
    } else {
        bits
    }
}

fn canonical_nan(ty: NumericType) -> u64 {
    (exp_max(ty) << man_bits(ty)) | (1u64 << (man_bits(ty) - 1))
}

/// 符号・指数（偏りなし）・小数部から正規化数のビット列を作る。指数は正規化数の範囲に収める。
fn pack(ty: NumericType, negative: bool, exp: i32, mantissa: u64) -> u64 {
    let biased = i64::from(exp) + i64::from(bias(ty));
    let biased = biased.clamp(1, exp_max(ty) as i64 - 1) as u64;
    let sign = if negative { sign_mask(ty) } else { 0 };
    sign | (biased << man_bits(ty)) | (mantissa & man_mask(ty))
}

fn to_f64(ty: NumericType, bits: u64) -> f64 {
    match ty {
        NumericType::F16 => binary16_bits_to_f64(bits as u16),
        NumericType::F32 => f64::from(f32::from_bits(bits as u32)),
        NumericType::F64 => f64::from_bits(bits),
    }
}

/// 演算の出力が浮動小数の型のときその型。整数への変換は `None`。
fn output_type(ty: NumericType, op: NumericOp) -> Option<NumericType> {
    match op {
        NumericOp::Convert(ConvertTarget::F16) => Some(NumericType::F16),
        NumericOp::Convert(ConvertTarget::F32) => Some(NumericType::F32),
        NumericOp::Convert(_) => None,
        _ => Some(ty),
    }
}

// ---- 参照の計算 -------------------------------------------------------------

/// f64 の結果を binary16 のビット列にする。NaN は binary16 の正準 NaN。
fn f64_to_f16_result(r: f64) -> u64 {
    if r.is_nan() {
        canonical_nan(NumericType::F16)
    } else {
        u64::from(f64_to_binary16_bits(r))
    }
}

fn binary(ty: NumericType, op: NumericOp, a: u64, b: u64) -> u64 {
    match ty {
        NumericType::F16 => {
            let (x, y) = (to_f64(ty, a), to_f64(ty, b));
            let r = match op {
                NumericOp::Sub => x - y,
                NumericOp::Mul => x * y,
                _ => x + y,
            };
            f64_to_f16_result(r)
        }
        NumericType::F32 => {
            let (x, y) = (f32::from_bits(a as u32), f32::from_bits(b as u32));
            let r = match op {
                NumericOp::Sub => x - y,
                NumericOp::Mul => x * y,
                _ => x + y,
            };
            if r.is_nan() {
                canonical_nan(ty)
            } else {
                u64::from(r.to_bits())
            }
        }
        NumericType::F64 => {
            let (x, y) = (f64::from_bits(a), f64::from_bits(b));
            let r = match op {
                NumericOp::Sub => x - y,
                NumericOp::Mul => x * y,
                _ => x + y,
            };
            if r.is_nan() {
                canonical_nan(ty)
            } else {
                r.to_bits()
            }
        }
    }
}

fn fma_single(ty: NumericType, a: u64, b: u64, c: u64) -> u64 {
    match ty {
        NumericType::F16 => u64::from(reference_f16_fma(a as u16, b as u16, c as u16)),
        NumericType::F32 => {
            let r = f32::from_bits(a as u32)
                .mul_add(f32::from_bits(b as u32), f32::from_bits(c as u32));
            if r.is_nan() {
                canonical_nan(ty)
            } else {
                u64::from(r.to_bits())
            }
        }
        NumericType::F64 => {
            let r = f64::from_bits(a).mul_add(f64::from_bits(b), f64::from_bits(c));
            if r.is_nan() {
                canonical_nan(ty)
            } else {
                r.to_bits()
            }
        }
    }
}

/// 積を 1 回丸めてから和をもう 1 回丸める。
fn fma_double(ty: NumericType, a: u64, b: u64, c: u64) -> u64 {
    match ty {
        NumericType::F16 => {
            let product = f64_to_binary16_bits(to_f64(ty, a) * to_f64(ty, b));
            let sum = binary16_bits_to_f64(product) + to_f64(ty, c);
            f64_to_f16_result(sum)
        }
        NumericType::F32 => {
            let product = f32::from_bits(a as u32) * f32::from_bits(b as u32);
            let r = product + f32::from_bits(c as u32);
            if r.is_nan() {
                canonical_nan(ty)
            } else {
                u64::from(r.to_bits())
            }
        }
        NumericType::F64 => {
            let product = f64::from_bits(a) * f64::from_bits(b);
            let r = product + f64::from_bits(c);
            if r.is_nan() {
                canonical_nan(ty)
            } else {
                r.to_bits()
            }
        }
    }
}

/// 積の丸めた値（積和の群の候補で、積を打ち消す引数を作るのに使う）。
fn rounded_product(ty: NumericType, a: u64, b: u64) -> u64 {
    match ty {
        NumericType::F16 => u64::from(f64_to_binary16_bits(to_f64(ty, a) * to_f64(ty, b))),
        NumericType::F32 => {
            u64::from((f32::from_bits(a as u32) * f32::from_bits(b as u32)).to_bits())
        }
        NumericType::F64 => (f64::from_bits(a) * f64::from_bits(b)).to_bits(),
    }
}

/// 小さい方（比較は数値で行い、等しければ最初の引数）。
fn min_bits(ty: NumericType, a: u64, b: u64) -> u64 {
    if to_f64(ty, b) < to_f64(ty, a) { b } else { a }
}

/// 大きい方（比較は数値で行い、等しければ最初の引数）。
fn max_bits(ty: NumericType, a: u64, b: u64) -> u64 {
    if to_f64(ty, b) > to_f64(ty, a) { b } else { a }
}

fn convert(ty: NumericType, target: ConvertTarget, a: u64) -> Option<u64> {
    match (ty, target) {
        (NumericType::F16, ConvertTarget::F32) => {
            let r = binary16_bits_to_f32(a as u16);
            Some(if r.is_nan() {
                canonical_nan(NumericType::F32)
            } else {
                u64::from(r.to_bits())
            })
        }
        (NumericType::F32, ConvertTarget::F16) => {
            let x = f32::from_bits(a as u32);
            Some(if x.is_nan() {
                canonical_nan(NumericType::F16)
            } else {
                u64::from(f32_to_binary16_bits(x))
            })
        }
        (NumericType::F64, ConvertTarget::F32) => {
            let r = f64::from_bits(a) as f32;
            Some(if r.is_nan() {
                canonical_nan(NumericType::F32)
            } else {
                u64::from(r.to_bits())
            })
        }
        (NumericType::F32, ConvertTarget::Snorm8) => Some(quantize(to_f64(ty, a), true, 8)),
        (NumericType::F32, ConvertTarget::Snorm16) => Some(quantize(to_f64(ty, a), true, 16)),
        (NumericType::F32, ConvertTarget::Unorm8) => Some(quantize(to_f64(ty, a), false, 8)),
        (NumericType::F32, ConvertTarget::Unorm16) => Some(quantize(to_f64(ty, a), false, 16)),
        (NumericType::F32, ConvertTarget::I32) => {
            Some(truncate_saturating(a, -2_147_483_648.0, 2_147_483_520.0) as u64)
        }
        (NumericType::F32, ConvertTarget::U32) => {
            Some(truncate_saturating(a, 0.0, 4_294_967_040.0) as u64)
        }
        _ => None,
    }
}

/// f32 のビット列を [lo, hi] に飽和させてから零の方向へ丸める。NaN は 0。
fn truncate_saturating(a: u64, lo: f64, hi: f64) -> i64 {
    if is_nan(NumericType::F32, a) {
        return 0;
    }
    let x = f64::from(f32::from_bits(a as u32));
    if x < lo {
        lo as i64
    } else if x > hi {
        hi as i64
    } else {
        x.trunc() as i64
    }
}

/// 正規化整数への変換。NaN は 0、範囲に飽和させ、倍率を f64 で掛けて最近接偶数に丸める。
fn quantize(x: f64, signed: bool, bits: u32) -> u64 {
    if x.is_nan() {
        return 0;
    }
    let lo = if signed { -1.0 } else { 0.0 };
    let y = if x < lo {
        lo
    } else if x > 1.0 {
        1.0
    } else {
        x
    };
    let scale = if signed {
        (1u64 << (bits - 1)) - 1
    } else {
        (1u64 << bits) - 1
    };
    (y * scale as f64).round_ties_even() as i64 as u64
}

/// 非正規化数を保つ参照。NaN を含む `min`・`max`・`clamp` は `None`。
fn evaluate(ty: NumericType, op: NumericOp, a: [u64; 3]) -> Option<u64> {
    match op {
        NumericOp::Add | NumericOp::Sub | NumericOp::Mul => Some(binary(ty, op, a[0], a[1])),
        NumericOp::Fma => Some(fma_single(ty, a[0], a[1], a[2])),
        NumericOp::Min | NumericOp::Max => {
            if is_nan(ty, a[0]) || is_nan(ty, a[1]) {
                return None;
            }
            Some(if op == NumericOp::Min {
                min_bits(ty, a[0], a[1])
            } else {
                max_bits(ty, a[0], a[1])
            })
        }
        NumericOp::Clamp => {
            if a.iter().any(|&v| is_nan(ty, v)) {
                return None;
            }
            Some(min_bits(ty, max_bits(ty, a[0], a[1]), a[2]))
        }
        NumericOp::Convert(target) => convert(ty, target, a[0]),
    }
}

/// 結果が零で、入力に +0 と -0 が混じるか。
fn zero_sign_free(ty: NumericType, args: &[u64], result: Option<u64>) -> bool {
    let Some(r) = result else {
        return false;
    };
    let positive = args.contains(&0);
    let negative = args.iter().any(|&v| v == sign_mask(ty));
    is_zero(ty, r) && positive && negative
}

fn build_row(op: NumericOp, ty: NumericType, group: NumericGroup, given: &[u64]) -> NumericRow {
    let n = arg_count(op);
    let mut args = [0u64; 3];
    for (slot, v) in args.iter_mut().zip(given.iter().take(n)) {
        *slot = *v;
    }
    let live = args.get(..n).unwrap_or(&[]);
    let has_nan_operand = live.iter().any(|&v| is_nan(ty, v));
    let clamp_bounds_inverted = op == NumericOp::Clamp
        && !is_nan(ty, args[1])
        && !is_nan(ty, args[2])
        && to_f64(ty, args[1]) > to_f64(ty, args[2]);

    let mut flushed = args;
    for v in &mut flushed {
        *v = flush_bits(ty, *v);
    }
    let (keep, flush) = if clamp_bounds_inverted {
        (None, None)
    } else {
        let keep = evaluate(ty, op, args);
        let flush = evaluate(ty, op, flushed)
            .map(|v| output_type(ty, op).map_or(v, |out| flush_bits(out, v)));
        (keep, flush)
    };
    let is_minmax = matches!(op, NumericOp::Min | NumericOp::Max | NumericOp::Clamp);
    let flushed_live = flushed.get(..n).unwrap_or(&[]);
    let keep_zero_sign_free = is_minmax && zero_sign_free(ty, live, keep);
    let flush_zero_sign_free = is_minmax && zero_sign_free(ty, flushed_live, flush);
    let double_rounded = if group == NumericGroup::FmaRounding {
        Some(fma_double(ty, args[0], args[1], args[2]))
    } else {
        None
    };
    NumericRow {
        op,
        ty,
        group,
        arg_count: n as u8,
        args,
        keep,
        flush,
        double_rounded,
        keep_zero_sign_free,
        flush_zero_sign_free,
        has_nan_operand,
        clamp_bounds_inverted,
    }
}

// ---- 行の生成 ---------------------------------------------------------------

/// 型ごとの境界の群の行数（変換 15 + 2 引数の 5 演算 × 225 + 3 引数の 2 演算 × 3375）。
fn boundary_rows_per_type() -> Result<usize, ReferenceError> {
    let n = boundary_values(NumericType::F32).len();
    let pow = |k: u32| n.checked_pow(k).ok_or(ReferenceError::SizeOverflow);
    let two = pow(2)?.checked_mul(5).ok_or(ReferenceError::SizeOverflow)?;
    let three = pow(3)?.checked_mul(2).ok_or(ReferenceError::SizeOverflow)?;
    n.checked_add(two)
        .and_then(|v| v.checked_add(three))
        .ok_or(ReferenceError::SizeOverflow)
}

/// 境界の 15 値の全組（引数の番号の辞書順）を行にして足す。
fn push_boundary_rows(rows: &mut Vec<NumericRow>, op: NumericOp, ty: NumericType) {
    let values = boundary_values(ty);
    let n = arg_count(op);
    let count = values.len().pow(n as u32);
    for index in 0..count {
        let mut args = [0u64; 3];
        let mut rest = index;
        for slot in (0..n).rev() {
            args[slot] = values[rest % values.len()];
            rest /= values.len();
        }
        rows.push(build_row(op, ty, NumericGroup::Boundary, &args));
    }
}

/// 変換の群の行（f32 の入力を値と符号反転の順に、行き先ごとに）を足す。
fn push_conversion_rows(rows: &mut Vec<NumericRow>) {
    let targets = [
        ConvertTarget::F16,
        ConvertTarget::Snorm8,
        ConvertTarget::Snorm16,
        ConvertTarget::Unorm8,
        ConvertTarget::Unorm16,
    ];
    for target in targets {
        for base in CONVERSION_BASE {
            for bits in [base, base ^ 0x8000_0000] {
                rows.push(build_row(
                    NumericOp::Convert(target),
                    NumericType::F32,
                    NumericGroup::Conversion,
                    &[u64::from(bits)],
                ));
            }
        }
    }
    for target in [ConvertTarget::I32, ConvertTarget::U32] {
        for base in INT_CONVERSION_BASE {
            for bits in [base, base ^ 0x8000_0000] {
                rows.push(build_row(
                    NumericOp::Convert(target),
                    NumericType::F32,
                    NumericGroup::Conversion,
                    &[u64::from(bits)],
                ));
            }
        }
    }
}

/// 候補の引数を作る。
fn candidate(
    group: NumericGroup,
    op: NumericOp,
    ty: NumericType,
    rng: &mut SplitMix64,
) -> [u64; 3] {
    let emin = 1 - bias(ty);
    let mut next = || rng.next_u64();
    let (r0, r1, r2, r3) = (next(), next(), next(), next());
    let sign_a = r0 & 1 == 1;
    let sign_b = r0 & 2 == 2;
    if group == NumericGroup::FmaRounding {
        let ea = (r2 % 7) as i32 - 3;
        let eb = (r3 % 7) as i32 - 3;
        let a = pack(ty, sign_a, ea, r1);
        let b = pack(ty, sign_b, eb, r1 >> 24);
        let product = rounded_product(ty, a, b);
        let magnitude = (product & !sign_mask(ty)).wrapping_add((r0 >> 8) % 4);
        let sign = if product & sign_mask(ty) == 0 {
            sign_mask(ty)
        } else {
            0
        };
        return [a, b, sign | magnitude];
    }
    match op {
        NumericOp::Add | NumericOp::Sub => {
            let sign_b = if op == NumericOp::Add {
                !sign_a
            } else {
                sign_a
            };
            [pack(ty, sign_a, emin, r1), pack(ty, sign_b, emin, r2), 0]
        }
        NumericOp::Mul => [pack(ty, sign_a, emin, r1), pack(ty, sign_b, -1, r2), 0],
        NumericOp::Fma => [
            pack(ty, sign_a, emin, r1),
            pack(ty, sign_b, 0, 0),
            pack(ty, sign_a == sign_b, emin, r2),
        ],
        NumericOp::Convert(ConvertTarget::F16) => {
            [pack(ty, sign_a, -24 + (r2 % 10) as i32, r1), 0, 0]
        }
        NumericOp::Convert(_) => [pack(ty, sign_a, -149 + (r2 % 23) as i32, r1), 0, 0],
        NumericOp::Min | NumericOp::Max | NumericOp::Clamp => [0; 3],
    }
}

/// 群の条件を満たす行か。
fn accepts(group: NumericGroup, row: &NumericRow) -> bool {
    let all_normal = row.args().iter().all(|&a| is_normal(row.ty, a));
    match group {
        NumericGroup::OutputSubnormal => {
            let out = output_type(row.ty, row.op);
            all_normal
                && match (out, row.keep) {
                    (Some(out), Some(k)) => is_subnormal(out, k),
                    _ => false,
                }
        }
        NumericGroup::FmaRounding => {
            all_normal && row.keep.is_some() && row.keep != row.double_rounded
        }
        NumericGroup::Boundary | NumericGroup::Conversion => true,
    }
}

/// 候補から条件を満たす行を 64 行集める。試行の上限に届いたら `LengthMismatch`。
fn collect_selected(
    rows: &mut Vec<NumericRow>,
    group: NumericGroup,
    op: NumericOp,
    ty: NumericType,
) -> Result<(), ReferenceError> {
    let offset = u64::from(group_number(group)) * 256
        + u64::from(op_number(op)) * 4
        + u64::from(type_number(ty));
    let mut rng = SplitMix64::new(NUMERIC_INPUT_SEED.wrapping_add(offset));
    let mut found = 0usize;
    let mut trials = 0u64;
    while found < SELECTED_ROWS && trials < TRIAL_LIMIT {
        trials += 1;
        let args = candidate(group, op, ty, &mut rng);
        let row = build_row(op, ty, group, &args);
        if accepts(group, &row) {
            rows.push(row);
            found += 1;
        }
    }
    if found < SELECTED_ROWS {
        return Err(ReferenceError::LengthMismatch {
            input: group_name(group),
            expected: SELECTED_ROWS,
            actual: found,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows_of(
        table: &NumericInputTable,
        group: NumericGroup,
        ty: NumericType,
    ) -> Vec<&NumericRow> {
        table
            .rows()
            .iter()
            .filter(|r| r.group() == group && r.input_type() == ty)
            .collect()
    }

    #[test]
    fn sha256_matches_constant() -> Result<(), ReferenceError> {
        let table = numeric_input_table()?;
        assert_eq!(table.sha256()?, NUMERIC_INPUT_TABLE_SHA256);
        Ok(())
    }

    #[test]
    fn two_generations_give_same_bytes() -> Result<(), ReferenceError> {
        let a = numeric_input_table()?.to_bytes()?;
        let b = numeric_input_table()?.to_bytes()?;
        assert_eq!(a, b);
        Ok(())
    }

    #[test]
    fn boundary_counts_and_inverted_clamp() -> Result<(), ReferenceError> {
        let table = numeric_input_table()?;
        for ty in [NumericType::F16, NumericType::F32, NumericType::F64] {
            let boundary = rows_of(&table, NumericGroup::Boundary, ty);
            assert_eq!(boundary.len(), 15 + 225 * 5 + 3375 * 2);

            let values = boundary_values(ty);
            let mut expected = 0usize;
            for &lo in &values {
                for &hi in &values {
                    if !is_nan(ty, lo) && !is_nan(ty, hi) && to_f64(ty, lo) > to_f64(ty, hi) {
                        expected += values.len();
                    }
                }
            }
            let inverted: Vec<_> = boundary
                .iter()
                .filter(|r| r.op() == NumericOp::Clamp && r.clamp_bounds_inverted())
                .collect();
            assert_eq!(inverted.len(), expected);
            assert_eq!(expected, 1350);
            for row in inverted {
                assert_eq!(row.keep(), None);
                assert_eq!(row.flush(), None);
            }
            assert!(
                boundary
                    .iter()
                    .filter(|r| r.op() != NumericOp::Clamp)
                    .all(|r| !r.clamp_bounds_inverted())
            );
        }
        Ok(())
    }

    #[test]
    fn selected_groups_meet_their_conditions() -> Result<(), ReferenceError> {
        let table = numeric_input_table()?;
        for row in table.rows() {
            let normal = row.args().iter().all(|&a| is_normal(row.input_type(), a));
            match row.group() {
                NumericGroup::OutputSubnormal => {
                    let out = output_type(row.input_type(), row.op());
                    assert!(normal);
                    assert!(matches!(
                        (out, row.keep()),
                        (Some(o), Some(k)) if is_subnormal(o, k)
                    ));
                }
                NumericGroup::FmaRounding => {
                    assert!(normal);
                    assert!(row.double_rounded().is_some());
                    assert_ne!(row.keep(), row.double_rounded());
                }
                NumericGroup::Boundary | NumericGroup::Conversion => {
                    assert_eq!(row.double_rounded(), None);
                }
            }
        }
        Ok(())
    }

    fn f32_row(op: NumericOp, args: &[u64]) -> NumericRow {
        build_row(op, NumericType::F32, NumericGroup::Boundary, args)
    }

    #[test]
    fn conversion_to_normalized_integers() {
        let conv = |t, a: u32| {
            f32_row(NumericOp::Convert(t), &[u64::from(a)])
                .keep()
                .unwrap_or(u64::MAX)
        };
        // 1.0 は飽和値、-1.0 は符号つきで負の飽和値、符号なしは 0。
        assert_eq!(conv(ConvertTarget::Snorm8, 0x3F80_0000), 127);
        assert_eq!(conv(ConvertTarget::Unorm8, 0x3F80_0000), 255);
        assert_eq!(conv(ConvertTarget::Snorm16, 0x3F80_0000), 32767);
        assert_eq!(conv(ConvertTarget::Unorm16, 0x3F80_0000), 65535);
        assert_eq!(conv(ConvertTarget::Snorm8, 0xBF80_0000), (-127i64) as u64);
        assert_eq!(conv(ConvertTarget::Unorm8, 0xBF80_0000), 0);
        // 範囲外は飽和する。
        assert_eq!(conv(ConvertTarget::Unorm8, 0x7F7F_FFFF), 255);
        // 0.5 * 127 = 63.5 と 0.5 * 255 = 127.5 は最近接偶数へ丸める。
        assert_eq!(conv(ConvertTarget::Snorm8, 0x3F00_0000), 64);
        assert_eq!(conv(ConvertTarget::Unorm8, 0x3F00_0000), 128);
        // NaN は 0。
        assert_eq!(conv(ConvertTarget::Snorm16, 0x7FC0_0000), 0);
    }

    #[test]
    fn conversion_to_32_bit_integers() {
        let conv = |t, a: u32| {
            f32_row(NumericOp::Convert(t), &[u64::from(a)])
                .keep()
                .unwrap_or(u64::MAX)
        };
        let i = |a: u32| conv(ConvertTarget::I32, a);
        let u = |a: u32| conv(ConvertTarget::U32, a);
        assert_eq!(i(0x0000_0001), 0);
        assert_eq!(i(0x3FC0_0000), 1);
        assert_eq!(i(0xBFC0_0000), (-1i64) as u64);
        assert_eq!(i(0x4030_0000), 2);
        assert_eq!(i(0xC030_0000), (-2i64) as u64);
        assert_eq!(i(0x4EFF_FFFF), 2_147_483_520);
        assert_eq!(i(0xCEFF_FFFF), (-2_147_483_520i64) as u64);
        assert_eq!(i(0x4F00_0000), 2_147_483_520);
        assert_eq!(i(0xCF00_0000), (-2_147_483_648i64) as u64);
        assert_eq!(i(0x4F80_0000), 2_147_483_520);
        assert_eq!(i(0x7F7F_FFFF), 2_147_483_520);
        assert_eq!(i(0xFF80_0000), (-2_147_483_648i64) as u64);
        assert_eq!(i(0x7F80_0000), 2_147_483_520);
        assert_eq!(i(0xFFC0_0000), 0);
        assert_eq!(u(0x3F00_0000), 0);
        assert_eq!(u(0x3F80_0000), 1);
        assert_eq!(u(0xBF80_0000), 0);
        assert_eq!(u(0x4030_0000), 2);
        assert_eq!(u(0xC030_0000), 0);
        assert_eq!(u(0x4F00_0000), 2_147_483_648);
        assert_eq!(u(0x4F7F_FFFF), 4_294_967_040);
        assert_eq!(u(0x4F80_0000), 4_294_967_040);
        assert_eq!(u(0x7F7F_FFFF), 4_294_967_040);
        assert_eq!(u(0x7F80_0000), 4_294_967_040);
        assert_eq!(u(0xFF7F_FFFF), 0);
        assert_eq!(u(0x7FC0_0000), 0);
    }

    #[test]
    fn flush_reference_removes_subnormals() {
        let sub = 0x007F_FFFFu64;
        let row = f32_row(NumericOp::Add, &[sub, 0]);
        assert_eq!(row.keep(), Some(sub));
        assert_eq!(row.flush(), Some(0));
        // 負の非正規化数は符号つきの 0 になる。
        let neg = f32_row(NumericOp::Add, &[sub | 0x8000_0000, 0x8000_0000]);
        assert_eq!(neg.flush(), Some(0x8000_0000));
    }

    #[test]
    fn row_flags() {
        let nan = f32_row(NumericOp::Add, &[0x7FC0_0000, 0x3F80_0000]);
        assert!(nan.has_nan_operand());
        let plain = f32_row(NumericOp::Add, &[0x3F80_0000, 0x3F80_0000]);
        assert!(!plain.has_nan_operand());
        assert!(!plain.keep_zero_sign_free());
        assert!(!plain.flush_zero_sign_free());
        // +0 と -0 の min は零の符号が実装で決まる。
        let zeros = f32_row(NumericOp::Min, &[0, 0x8000_0000]);
        assert!(zeros.keep_zero_sign_free());
        assert!(zeros.flush_zero_sign_free());
        // 加算は符号の自由度を持たない。
        assert!(!f32_row(NumericOp::Add, &[0, 0x8000_0000]).keep_zero_sign_free());
    }

    #[test]
    fn fast_math_sensitivity() {
        let ty = NumericType::F32;
        let row = |op, group, args: &[u64]| build_row(op, ty, group, args);
        assert!(fast_math_sensitive(&row(
            NumericOp::Add,
            NumericGroup::Boundary,
            &[0, 0x3F80_0000]
        )));
        assert!(fast_math_sensitive(&row(
            NumericOp::Add,
            NumericGroup::Boundary,
            &[0x7F80_0000, 0x3F80_0000]
        )));
        assert!(fast_math_sensitive(&row(
            NumericOp::Add,
            NumericGroup::Boundary,
            &[0x7FC0_0000, 0x3F80_0000]
        )));
        assert!(!fast_math_sensitive(&row(
            NumericOp::Add,
            NumericGroup::Boundary,
            &[0x3F80_0000, 0x3F80_0000]
        )));
        assert!(fast_math_sensitive(&row(
            NumericOp::Fma,
            NumericGroup::FmaRounding,
            &[0x3F80_0000; 3]
        )));
        assert!(!fast_math_sensitive(&row(
            NumericOp::Add,
            NumericGroup::OutputSubnormal,
            &[0, 0]
        )));
        assert!(!fast_math_sensitive(&row(
            NumericOp::Convert(ConvertTarget::F16),
            NumericGroup::Conversion,
            &[0]
        )));
    }
}
