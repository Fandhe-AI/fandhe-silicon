//! 数値の入力の表の各行と実測のビット列を、値の記録として分類する（spec TASK-2150 の 3/6）。
//!
//! 合否は返さず、閾値も使わない。分類は「保つ参照・落とす参照・どちらでもない」、
//! 片方が NaN の `min`・`max`・`clamp` で返った値の種類、積和の丸めの回数の 3 つと、その集計。
//! 比べる幅は出力の型のビット幅で、参照と実測の両方に同じ幅の mask を掛けてから見る。

use super::binary16::binary16_bits_to_f64;
use super::numeric_inputs::{ConvertTarget, NumericGroup, NumericOp, NumericRow, NumericType};
use super::tolerance::CompareError;

/// 実測のビット列と参照の突き合わせの分類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BitClass {
    /// 非正規化数を保つ参照と一致した。
    Keep,
    /// 保つ参照とは一致せず、±0 に置き換える参照と一致した。
    Flush,
    /// どちらの参照とも一致しなかった。
    Neither,
}

/// 片方が NaN の `min`・`max`・`clamp` で返った値の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NanPropagation {
    /// NaN が返った。
    Nan,
    /// NaN でない引数のどれかと値が等しい値が返った。
    OtherOperand,
    /// 上のどちらでもない値が返った。
    Other,
}

/// 積和の丸めの回数の分類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FmaRoundingClass {
    /// 丸め 1 回の参照と一致した。
    Single,
    /// 丸め 2 回の参照と一致した。
    Double,
    /// どちらの参照とも一致しなかった。
    Neither,
}

/// [`tally_bits`] の集計。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BitTally {
    /// `Keep` の行の数。
    pub keep: usize,
    /// `Flush` の行の数。
    pub flush: usize,
    /// `Neither` の行の数。
    pub neither: usize,
    /// `Keep` の行のうち、二つの参照が同じビットだった行の数。
    pub coincident: usize,
}

/// 出力の形。
#[derive(Clone, Copy)]
enum Output {
    Float(NumericType),
    Int(u32),
}

fn output_of(row: &NumericRow) -> Output {
    match row.op() {
        NumericOp::Convert(ConvertTarget::F16) => Output::Float(NumericType::F16),
        NumericOp::Convert(ConvertTarget::F32) => Output::Float(NumericType::F32),
        NumericOp::Convert(ConvertTarget::Snorm8 | ConvertTarget::Unorm8) => Output::Int(8),
        NumericOp::Convert(ConvertTarget::Snorm16 | ConvertTarget::Unorm16) => Output::Int(16),
        NumericOp::Convert(ConvertTarget::I32 | ConvertTarget::U32) => Output::Int(32),
        _ => Output::Float(row.input_type()),
    }
}

fn width_mask(out: Output) -> u64 {
    match out {
        Output::Float(NumericType::F16) => 0xFFFF,
        Output::Float(NumericType::F32) => 0xFFFF_FFFF,
        Output::Float(NumericType::F64) => u64::MAX,
        Output::Int(n) => (1u64 << n) - 1,
    }
}

/// (指数の欄の幅, 小数部の欄の幅)。
fn field_widths(ty: NumericType) -> (u32, u32) {
    match ty {
        NumericType::F16 => (5, 10),
        NumericType::F32 => (8, 23),
        NumericType::F64 => (11, 52),
    }
}

fn is_nan(ty: NumericType, bits: u64) -> bool {
    let (e, m) = field_widths(ty);
    let exp = (bits >> m) & ((1u64 << e) - 1);
    let frac = bits & ((1u64 << m) - 1);
    exp == (1u64 << e) - 1 && frac != 0
}

fn is_zero(ty: NumericType, bits: u64) -> bool {
    let (e, m) = field_widths(ty);
    bits & ((1u64 << (e + m)) - 1) == 0
}

/// 参照と実測の一致。NaN は NaN どうしなら一致、旗が立つ零は符号を問わない。
fn matches(out: Output, reference: u64, actual: u64, zero_sign_free: bool) -> bool {
    let mask = width_mask(out);
    let (r, a) = (reference & mask, actual & mask);
    if let Output::Float(ty) = out {
        if is_nan(ty, r) {
            return is_nan(ty, a);
        }
        if zero_sign_free && is_zero(ty, r) {
            return is_zero(ty, a);
        }
    }
    r == a
}

fn to_f64(ty: NumericType, bits: u64) -> f64 {
    match ty {
        NumericType::F16 => binary16_bits_to_f64((bits & 0xFFFF) as u16),
        NumericType::F32 => f64::from(f32::from_bits((bits & 0xFFFF_FFFF) as u32)),
        NumericType::F64 => f64::from_bits(bits),
    }
}

/// 実測のビット列を、行の二つの参照と比べて分類する。
///
/// `keep()` が `None` の行は `None`。保つ参照を先に見て、一致すれば `Keep`。
/// 次に落とす参照と一致すれば `Flush`。どちらでもなければ `Neither`。
/// 参照が NaN のときは実測が NaN なら一致（payload と符号は見ない）。
/// 参照ごとの旗が立つときは、零の符号を見ない。
///
/// ```
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// use fandhe_silicon_core::parity::numeric_compare::*;
/// use fandhe_silicon_core::parity::numeric_inputs::*;
/// let table = numeric_input_table()?;
/// let row = table
///     .rows()
///     .iter()
///     .find(|r| {
///         r.op() == NumericOp::Add
///             && r.input_type() == NumericType::F32
///             && r.group() == NumericGroup::Boundary
///             && r.args() == [0x0000_0001, 0x0000_0000]
///     })
///     .ok_or("row not found")?;
/// assert_eq!(classify_bits(row, 0x0000_0001), Some(BitClass::Keep));
/// assert_eq!(classify_bits(row, 0x0000_0000), Some(BitClass::Flush));
/// assert_eq!(classify_bits(row, 0x3F80_0000), Some(BitClass::Neither));
/// # Ok(())
/// # }
/// ```
#[must_use]
pub fn classify_bits(row: &NumericRow, actual: u64) -> Option<BitClass> {
    let keep = row.keep()?;
    let out = output_of(row);
    if matches(out, keep, actual, row.keep_zero_sign_free()) {
        return Some(BitClass::Keep);
    }
    if let Some(flush) = row.flush()
        && matches(out, flush, actual, row.flush_zero_sign_free())
    {
        return Some(BitClass::Flush);
    }
    Some(BitClass::Neither)
}

/// 引数に NaN を持つ `min`・`max`・`clamp` の行で、返った値の種類を分類する。
///
/// それ以外の行は `None`。実測が NaN なら `Nan`、NaN でない引数のどれかと等しければ
/// `OtherOperand`（+0 と -0 は等しい）、どちらでもなければ `Other`。
///
/// ```
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// use fandhe_silicon_core::parity::numeric_compare::*;
/// use fandhe_silicon_core::parity::numeric_inputs::*;
/// let table = numeric_input_table()?;
/// let row = table
///     .rows()
///     .iter()
///     .find(|r| {
///         r.op() == NumericOp::Min
///             && r.input_type() == NumericType::F32
///             && r.args() == [0x7FC0_0000, 0x3F80_0000]
///     })
///     .ok_or("row not found")?;
/// assert_eq!(
///     classify_nan_propagation(row, 0x3F80_0000),
///     Some(NanPropagation::OtherOperand)
/// );
/// assert_eq!(
///     classify_nan_propagation(row, 0x7FC0_0000),
///     Some(NanPropagation::Nan)
/// );
/// # Ok(())
/// # }
/// ```
#[must_use]
pub fn classify_nan_propagation(row: &NumericRow, actual: u64) -> Option<NanPropagation> {
    if !matches!(row.op(), NumericOp::Min | NumericOp::Max | NumericOp::Clamp)
        || !row.has_nan_operand()
    {
        return None;
    }
    let ty = row.input_type();
    let actual = actual & width_mask(Output::Float(ty));
    if is_nan(ty, actual) {
        return Some(NanPropagation::Nan);
    }
    let value = to_f64(ty, actual);
    let equal = row.args().iter().any(|&arg| {
        let arg = arg & width_mask(Output::Float(ty));
        !is_nan(ty, arg) && to_f64(ty, arg) == value
    });
    Some(if equal {
        NanPropagation::OtherOperand
    } else {
        NanPropagation::Other
    })
}

/// 積和の群の行で、実測が丸め 1 回と 2 回のどちらの参照と一致するかを分類する。
///
/// 積和の群以外の行は `None`。参照が `None` のときは不一致として扱う。
///
/// ```
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// use fandhe_silicon_core::parity::numeric_compare::*;
/// use fandhe_silicon_core::parity::numeric_inputs::*;
/// let table = numeric_input_table()?;
/// let row = table
///     .rows()
///     .iter()
///     .find(|r| r.group() == NumericGroup::FmaRounding)
///     .ok_or("row not found")?;
/// let single = row.keep().ok_or("keep")?;
/// let double = row.double_rounded().ok_or("double")?;
/// assert_eq!(classify_fma_rounding(row, single), Some(FmaRoundingClass::Single));
/// assert_eq!(classify_fma_rounding(row, double), Some(FmaRoundingClass::Double));
/// # Ok(())
/// # }
/// ```
#[must_use]
pub fn classify_fma_rounding(row: &NumericRow, actual: u64) -> Option<FmaRoundingClass> {
    if row.group() != NumericGroup::FmaRounding {
        return None;
    }
    let out = output_of(row);
    let hit = |reference: Option<u64>| reference.is_some_and(|r| matches(out, r, actual, false));
    Some(if hit(row.keep()) {
        FmaRoundingClass::Single
    } else if hit(row.double_rounded()) {
        FmaRoundingClass::Double
    } else {
        FmaRoundingClass::Neither
    })
}

/// 渡した (演算, 型) の行だけを [`classify_bits`] で分類して数える。
///
/// 長さ違いは [`CompareError::LengthMismatch`]、長さ 0 は [`CompareError::EmptyInput`]
/// （長さ違いを先に見る）。`classify_bits` が `None` の行は数えない。確保はしない。
///
/// ```
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// use fandhe_silicon_core::parity::numeric_compare::*;
/// use fandhe_silicon_core::parity::numeric_inputs::*;
/// use fandhe_silicon_core::parity::tolerance::CompareError;
/// let table = numeric_input_table()?;
/// let r = tally_bits(table.rows(), &[0], NumericOp::Add, NumericType::F32);
/// assert!(matches!(r, Err(CompareError::LengthMismatch { .. })));
/// # Ok(())
/// # }
/// ```
pub fn tally_bits(
    rows: &[NumericRow],
    actual: &[u64],
    op: NumericOp,
    ty: NumericType,
) -> Result<BitTally, CompareError> {
    if rows.len() != actual.len() {
        return Err(CompareError::LengthMismatch {
            reference: rows.len(),
            actual: actual.len(),
        });
    }
    if rows.is_empty() {
        return Err(CompareError::EmptyInput);
    }
    let mut tally = BitTally::default();
    for (row, &value) in rows.iter().zip(actual) {
        if row.op() != op || row.input_type() != ty {
            continue;
        }
        // 各欄は行の数以下なので usize を超えないが、あふれても止まるよう飽和させる。
        match classify_bits(row, value) {
            Some(BitClass::Keep) => {
                tally.keep = tally.keep.saturating_add(1);
                if let (Some(k), Some(f)) = (row.keep(), row.flush()) {
                    let mask = width_mask(output_of(row));
                    if k & mask == f & mask {
                        tally.coincident = tally.coincident.saturating_add(1);
                    }
                }
            }
            Some(BitClass::Flush) => tally.flush = tally.flush.saturating_add(1),
            Some(BitClass::Neither) => tally.neither = tally.neither.saturating_add(1),
            None => {}
        }
    }
    Ok(tally)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parity::numeric_inputs::numeric_input_table;

    type R = Result<(), Box<dyn std::error::Error>>;

    fn find_row(
        pred: impl Fn(&NumericRow) -> bool,
    ) -> Result<NumericRow, Box<dyn std::error::Error>> {
        let table = numeric_input_table()?;
        table
            .rows()
            .iter()
            .find(|r| pred(r))
            .cloned()
            .ok_or_else(|| "row not found".into())
    }

    #[test]
    fn integer_row_accepts_sign_extended_and_raw_actual() -> R {
        let row = find_row(|r| {
            r.op() == NumericOp::Convert(ConvertTarget::Snorm8)
                && r.keep() == Some((-127i64) as u64)
        })?;
        assert_eq!(classify_bits(&row, (-127i64) as u64), Some(BitClass::Keep));
        assert_eq!(classify_bits(&row, 0x81), Some(BitClass::Keep));
        assert_eq!(classify_bits(&row, 0x7F), Some(BitClass::Neither));
        Ok(())
    }

    #[test]
    fn tally_error_order() -> R {
        let table = numeric_input_table()?;
        assert_eq!(
            tally_bits(table.rows(), &[0], NumericOp::Add, NumericType::F32),
            Err(CompareError::LengthMismatch {
                reference: table.rows().len(),
                actual: 1
            })
        );
        assert_eq!(
            tally_bits(&[], &[], NumericOp::Add, NumericType::F32),
            Err(CompareError::EmptyInput)
        );
        Ok(())
    }

    #[test]
    fn coincident_counts_only_equal_references() -> R {
        let same = find_row(|r| {
            r.op() == NumericOp::Add
                && r.input_type() == NumericType::F32
                && r.keep().is_some()
                && r.keep() == r.flush()
        })?;
        let differ = find_row(|r| {
            r.op() == NumericOp::Add
                && r.input_type() == NumericType::F32
                && r.keep().is_some()
                && r.flush().is_some()
                && r.keep() != r.flush()
        })?;
        let keep_same = same.keep().ok_or("keep")?;
        let keep_differ = differ.keep().ok_or("keep")?;
        let t = tally_bits(
            &[same, differ],
            &[keep_same, keep_differ],
            NumericOp::Add,
            NumericType::F32,
        )?;
        assert_eq!(
            t,
            BitTally {
                keep: 2,
                flush: 0,
                neither: 0,
                coincident: 1
            }
        );
        Ok(())
    }

    fn f32_row(
        pred: impl Fn(&NumericRow) -> bool,
    ) -> Result<NumericRow, Box<dyn std::error::Error>> {
        find_row(|r| r.input_type() == NumericType::F32 && pred(r))
    }

    #[test]
    fn nan_reference_ignores_payload_and_sign() -> R {
        let row = f32_row(|r| {
            r.op() == NumericOp::Add && r.keep().is_some_and(|k| is_nan(NumericType::F32, k))
        })?;
        assert_eq!(classify_bits(&row, 0x7FC0_0000), Some(BitClass::Keep));
        assert_eq!(classify_bits(&row, 0xFFA1_2345), Some(BitClass::Keep));
        assert_eq!(classify_bits(&row, 0x3F80_0000), Some(BitClass::Neither));
        Ok(())
    }

    #[test]
    fn zero_sign_is_ignored_only_with_flag() -> R {
        let free = f32_row(|r| {
            r.keep_zero_sign_free() && r.keep().is_some_and(|k| is_zero(NumericType::F32, k))
        })?;
        let k = free.keep().ok_or("keep")?;
        assert_eq!(classify_bits(&free, k ^ 0x8000_0000), Some(BitClass::Keep));
        let strict = f32_row(|r| {
            !r.keep_zero_sign_free() && r.keep().is_some_and(|k| is_zero(NumericType::F32, k))
        })?;
        let k = strict.keep().ok_or("keep")?;
        assert_ne!(
            classify_bits(&strict, k ^ 0x8000_0000),
            Some(BitClass::Keep)
        );
        Ok(())
    }

    #[test]
    fn row_without_keep_is_none() -> R {
        let row = find_row(|r| r.keep().is_none())?;
        assert_eq!(classify_bits(&row, 0), None);
        Ok(())
    }

    #[test]
    fn nan_propagation_other_and_none() -> R {
        let row = f32_row(|r| r.op() == NumericOp::Min && r.has_nan_operand())?;
        let operand_values: Vec<f32> = row
            .args()
            .iter()
            .filter(|&&a| !is_nan(NumericType::F32, a))
            .map(|&a| f32::from_bits(a as u32))
            .collect();
        let other = [1234.5f32, -777.25]
            .into_iter()
            .find(|v| !operand_values.contains(v))
            .ok_or("no candidate")?;
        assert_eq!(
            classify_nan_propagation(&row, u64::from(other.to_bits())),
            Some(NanPropagation::Other)
        );
        let add = f32_row(|r| r.op() == NumericOp::Add)?;
        assert_eq!(classify_nan_propagation(&add, 0), None);
        Ok(())
    }

    #[test]
    fn fma_neither_and_non_fma_none() -> R {
        let row = find_row(|r| r.group() == NumericGroup::FmaRounding)?;
        let single = row.keep().ok_or("keep")?;
        let double = row.double_rounded().ok_or("double")?;
        let other = (0u64..)
            .find(|v| *v != single && *v != double)
            .ok_or("no candidate")?;
        assert_eq!(
            classify_fma_rounding(&row, other),
            Some(FmaRoundingClass::Neither)
        );
        let add = f32_row(|r| r.op() == NumericOp::Add)?;
        assert_eq!(classify_fma_rounding(&add, 0), None);
        Ok(())
    }

    #[test]
    fn tally_filters_and_counts_flush_neither() -> R {
        let row = f32_row(|r| {
            r.op() == NumericOp::Add
                && r.keep().is_some()
                && r.flush().is_some()
                && r.keep() != r.flush()
        })?;
        let flush = row.flush().ok_or("flush")?;
        let keep = row.keep().ok_or("keep")?;
        let neither = (0u64..)
            .find(|v| *v != keep && *v != flush)
            .ok_or("no candidate")?;
        let off_type = find_row(|r| r.input_type() != NumericType::F32 && r.keep().is_some())?;
        let off_value = off_type.keep().ok_or("keep")?;
        let t = tally_bits(
            &[row, row, off_type],
            &[flush, neither, off_value],
            NumericOp::Add,
            NumericType::F32,
        )?;
        assert_eq!(
            t,
            BitTally {
                keep: 0,
                flush: 1,
                neither: 1,
                coincident: 0
            }
        );
        Ok(())
    }
}
