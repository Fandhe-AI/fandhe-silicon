//! 数値の入力の表の外からの試験（spec TASK-2150 の 4/6）。
//! feature `test-support` の裏にだけ存在する公開の道具を対象にする。
//!
//! 期待は、リテラルか、この試験の中の独立した計算で書く。

use std::collections::HashSet;

use fandhe_silicon_core::parity::fallback_inputs::S_VALUES;
use fandhe_silicon_core::parity::numeric_inputs::{
    ConvertTarget, NumericGroup, NumericOp, NumericRow, NumericType, boundary_values,
    numeric_input_table,
};

const TYPES: [NumericType; 3] = [NumericType::F16, NumericType::F32, NumericType::F64];

/// (指数のビット数, 仮数のビット数)。
fn fmt(ty: NumericType) -> (u32, u32) {
    match ty {
        NumericType::F16 => (5, 10),
        NumericType::F32 => (8, 23),
        NumericType::F64 => (11, 52),
    }
}

fn parts(ty: NumericType, bits: u64) -> (u64, u64) {
    let (e, m) = fmt(ty);
    ((bits >> m) & ((1u64 << e) - 1), bits & ((1u64 << m) - 1))
}

fn is_nan(ty: NumericType, bits: u64) -> bool {
    let (e, _) = fmt(ty);
    let (ef, mf) = parts(ty, bits);
    ef == (1u64 << e) - 1 && mf != 0
}

fn is_zero(ty: NumericType, bits: u64) -> bool {
    parts(ty, bits) == (0, 0)
}

fn is_subnormal(ty: NumericType, bits: u64) -> bool {
    let (ef, mf) = parts(ty, bits);
    ef == 0 && mf != 0
}

fn is_normal(ty: NumericType, bits: u64) -> bool {
    let (e, _) = fmt(ty);
    let (ef, _) = parts(ty, bits);
    ef != 0 && ef != (1u64 << e) - 1
}

/// 出力の型。整数への変換は浮動小数ではないので `None`。
fn out_type(ty: NumericType, op: NumericOp) -> Option<NumericType> {
    match op {
        NumericOp::Convert(ConvertTarget::F16) => Some(NumericType::F16),
        NumericOp::Convert(ConvertTarget::F32) => Some(NumericType::F32),
        NumericOp::Convert(_) => None,
        _ => Some(ty),
    }
}

/// 大小を保つ順序のキー（NaN は渡さない）。±0 は等しい。
fn order_key(ty: NumericType, bits: u64) -> i128 {
    let (e, m) = fmt(ty);
    let sign = 1u64 << (e + m);
    let mag = i128::from(bits & !sign);
    if bits & sign != 0 { -mag } else { mag }
}

/// 有限値を (負か, 整数の仮数, 最下位ビットの指数) に分ける。
fn decompose(ty: NumericType, bits: u64) -> (bool, i128, i32) {
    let (e, m) = fmt(ty);
    let bias = (1i32 << (e - 1)) - 1;
    let (ef, mf) = parts(ty, bits);
    let neg = bits >> (e + m) != 0;
    if ef == 0 {
        (neg, i128::from(mf), 1 - bias - m as i32)
    } else {
        (
            neg,
            i128::from(mf | (1u64 << m)),
            ef as i32 - bias - m as i32,
        )
    }
}

fn signed_shift(v: i128, by: i32) -> Option<i128> {
    let by = u32::try_from(by).ok()?;
    let bits = 128 - v.unsigned_abs().leading_zeros();
    if bits + by > 125 {
        return None;
    }
    v.checked_shl(by)
}

/// a * b + c を正確に求め、型 `ty` へ最近接偶数で 1 回だけ丸める。
fn fma_once(ty: NumericType, a: u64, b: u64, c: u64) -> Option<u64> {
    let (e, m) = fmt(ty);
    let bias = (1i32 << (e - 1)) - 1;
    let (na, ma, ea) = decompose(ty, a);
    let (nb, mb, eb) = decompose(ty, b);
    let (nc, mc, ec) = decompose(ty, c);
    let mut prod = ma * mb;
    if na != nb {
        prod = -prod;
    }
    let pe = ea + eb;
    let cv = if nc { -mc } else { mc };
    let low = pe.min(ec);
    let n = signed_shift(prod, pe - low)?.checked_add(signed_shift(cv, ec - low)?)?;
    if n == 0 {
        return Some(0);
    }
    let sign_bit = if n < 0 { 1u64 << (e + m) } else { 0 };
    let mag = n.unsigned_abs();
    let msb = 127 - mag.leading_zeros() as i32;
    let emin = 1 - bias;
    let mut t = (msb + low - m as i32).max(emin - m as i32);
    let shift = t - low;
    let mut q = if shift <= 0 {
        mag << (-shift) as u32
    } else if shift >= 127 {
        0
    } else {
        let s = shift as u32;
        let q = mag >> s;
        let rem = mag & ((1u128 << s) - 1);
        let half = 1u128 << (s - 1);
        if rem > half || (rem == half && q & 1 == 1) {
            q + 1
        } else {
            q
        }
    };
    if q == 1u128 << (m + 1) {
        q >>= 1;
        t += 1;
    }
    if q == 0 {
        return Some(sign_bit);
    }
    let q = q as u64;
    if q < 1u64 << m {
        return Some(sign_bit | q);
    }
    let field = m as i32 + t + bias;
    if field >= (1i32 << e) - 1 {
        return Some(sign_bit | (((1u64 << e) - 1) << m));
    }
    Some(sign_bit | ((field as u64) << m) | (q & ((1u64 << m) - 1)))
}

fn rows_where(rows: &[NumericRow], f: impl Fn(&NumericRow) -> bool) -> Vec<&NumericRow> {
    rows.iter().filter(|r| f(r)).collect()
}

// PARITY-57
#[test]
fn boundary_values_are_fixed() {
    let f32_want: [u64; 15] = [
        0x0,
        0x8000_0000,
        0x1,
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
    let f64_want: [u64; 15] = [
        0x0,
        0x8000_0000_0000_0000,
        0x1,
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
    let f16_want: [u64; 15] = [
        0x0000, 0x8000, 0x0001, 0x8001, 0x03FF, 0x83FF, 0x0400, 0x8400, 0x3C00, 0xBC00, 0x7BFF,
        0xFBFF, 0x7C00, 0xFC00, 0x7E00,
    ];
    assert_eq!(boundary_values(NumericType::F32), f32_want);
    assert_eq!(boundary_values(NumericType::F64), f64_want);
    assert_eq!(boundary_values(NumericType::F16), f16_want);
    let from_s: Vec<u64> = S_VALUES.iter().map(|&v| u64::from(v)).collect();
    assert_eq!(boundary_values(NumericType::F16).to_vec(), from_s);
}

// PARITY-57
#[test]
fn boundary_rows_cover_all_tuples() {
    let table = numeric_input_table().unwrap();
    let rows = table.rows();
    for ty in TYPES {
        let convert = match ty {
            NumericType::F16 | NumericType::F64 => ConvertTarget::F32,
            NumericType::F32 => ConvertTarget::F16,
        };
        let ops: [(NumericOp, usize); 8] = [
            (NumericOp::Add, 2),
            (NumericOp::Sub, 2),
            (NumericOp::Mul, 2),
            (NumericOp::Fma, 3),
            (NumericOp::Min, 2),
            (NumericOp::Max, 2),
            (NumericOp::Clamp, 3),
            (NumericOp::Convert(convert), 1),
        ];
        let values = boundary_values(ty);
        let mut total = 0;
        for (op, arity) in ops {
            let got = rows_where(rows, |r| {
                r.group() == NumericGroup::Boundary && r.input_type() == ty && r.op() == op
            });
            let set: HashSet<Vec<u64>> = got.iter().map(|r| r.args().to_vec()).collect();
            assert_eq!(set.len(), got.len(), "{op:?} {ty:?} に重複がある");
            let mut want: HashSet<Vec<u64>> = HashSet::new();
            let count = 15usize.pow(arity as u32);
            for i in 0..count {
                let mut rest = i;
                let mut tuple = vec![0u64; arity];
                for slot in (0..arity).rev() {
                    tuple[slot] = values[rest % 15];
                    rest /= 15;
                }
                want.insert(tuple);
            }
            assert_eq!(set, want, "{op:?} {ty:?}");
            total += got.len();

            if op == NumericOp::Clamp {
                let inverted = |r: &NumericRow| {
                    let (lo, hi) = (r.args()[1], r.args()[2]);
                    !is_nan(ty, lo) && !is_nan(ty, hi) && order_key(ty, lo) > order_key(ty, hi)
                };
                let want_inverted = got.iter().filter(|r| inverted(r)).count();
                let got_inverted = got.iter().filter(|r| r.clamp_bounds_inverted()).count();
                assert_eq!(got_inverted, want_inverted, "{ty:?}");
                assert!(want_inverted > 0);
                for r in &got {
                    assert_eq!(r.clamp_bounds_inverted(), inverted(r));
                    if inverted(r) {
                        assert_eq!(r.keep(), None);
                        assert_eq!(r.flush(), None);
                    }
                }
            }
        }
        assert_eq!(total, 15 + 225 * 5 + 3375 * 2);
        assert_eq!(total, 7890);
        let all = rows_where(rows, |r| {
            r.group() == NumericGroup::Boundary && r.input_type() == ty
        });
        assert_eq!(all.len(), 7890);
    }
}

// PARITY-57
#[test]
fn flush_reference_zeroes_subnormals() {
    let table = numeric_input_table().unwrap();
    let rows = table.rows();
    let find = |ty: NumericType, op: NumericOp, args: &[u64]| -> NumericRow {
        let hit = rows_where(rows, |r| {
            r.group() == NumericGroup::Boundary
                && r.input_type() == ty
                && r.op() == op
                && r.args() == args
        });
        assert_eq!(hit.len(), 1);
        *hit[0]
    };
    let r = find(NumericType::F32, NumericOp::Add, &[0x0000_0001, 0x0]);
    assert_eq!((r.keep(), r.flush()), (Some(0x1), Some(0x0)));
    let r = find(
        NumericType::F32,
        NumericOp::Mul,
        &[0x8000_0001, 0x3F80_0000],
    );
    assert_eq!(
        (r.keep(), r.flush()),
        (Some(0x8000_0001), Some(0x8000_0000))
    );
    let r = find(NumericType::F16, NumericOp::Add, &[0x0001, 0x0000]);
    assert_eq!((r.keep(), r.flush()), (Some(0x0001), Some(0x0000)));
    let r = find(NumericType::F16, NumericOp::Mul, &[0x8001, 0x3C00]);
    assert_eq!(r.flush(), Some(0x8000));

    for r in rows {
        let Some(f) = r.flush() else { continue };
        if let Some(out) = out_type(r.input_type(), r.op()) {
            assert!(!is_subnormal(out, f), "{:?} {:?}", r.op(), r.args());
        }
    }
}

// PARITY-57
#[test]
fn output_subnormal_rows_have_normal_inputs() {
    let table = numeric_input_table().unwrap();
    let rows = table.rows();
    let sel = rows_where(rows, |r| r.group() == NumericGroup::OutputSubnormal);
    assert_eq!(sel.len(), 896);
    for r in &sel {
        let ty = r.input_type();
        assert!(r.args().iter().all(|&a| is_normal(ty, a)));
        let out = out_type(ty, r.op()).unwrap();
        let k = r.keep().unwrap();
        assert!(!is_zero(out, k) && is_subnormal(out, k));
    }
    let count = |op: NumericOp, ty: NumericType| {
        sel.iter()
            .filter(|r| r.op() == op && r.input_type() == ty)
            .count()
    };
    for ty in TYPES {
        for op in [
            NumericOp::Add,
            NumericOp::Sub,
            NumericOp::Mul,
            NumericOp::Fma,
        ] {
            assert_eq!(count(op, ty), 64, "{op:?} {ty:?}");
        }
        for op in [NumericOp::Min, NumericOp::Max, NumericOp::Clamp] {
            assert_eq!(count(op, ty), 0, "{op:?} {ty:?}");
        }
    }
    assert_eq!(
        count(NumericOp::Convert(ConvertTarget::F16), NumericType::F32),
        64
    );
    assert_eq!(
        count(NumericOp::Convert(ConvertTarget::F32), NumericType::F64),
        64
    );
    assert_eq!(
        count(NumericOp::Convert(ConvertTarget::F32), NumericType::F16),
        0
    );
}

// PARITY-54
#[test]
fn fma_rounding_rows_differ() {
    let table = numeric_input_table().unwrap();
    let rows = table.rows();
    for ty in TYPES {
        let sel = rows_where(rows, |r| {
            r.group() == NumericGroup::FmaRounding && r.input_type() == ty
        });
        assert_eq!(sel.len(), 64, "{ty:?}");
        let mut checked = 0;
        for r in &sel {
            assert_eq!(r.op(), NumericOp::Fma);
            let (keep, double) = (r.keep(), r.double_rounded());
            assert!(keep.is_some() && double.is_some());
            assert_ne!(keep, double);
            let a = r.args();
            if let Some(exact) = fma_once(ty, a[0], a[1], a[2]) {
                assert_eq!(keep, Some(exact), "{ty:?} {a:?}");
                checked += 1;
            }
        }
        assert_eq!(checked, 64, "{ty:?}");
    }
}

// PARITY-56
#[test]
fn conversion_rows_follow_rounding() {
    let table = numeric_input_table().unwrap();
    let rows = table.rows();
    let conv = |target: ConvertTarget, bits: u32| -> u64 {
        let hit = rows_where(rows, |r| {
            r.group() == NumericGroup::Conversion
                && r.op() == NumericOp::Convert(target)
                && r.args()[0] == u64::from(bits)
        });
        assert_eq!(hit.len(), 1, "{target:?} {bits:#x}");
        hit[0].keep().unwrap()
    };
    use ConvertTarget::{F16, Snorm8, Snorm16, Unorm8, Unorm16};
    assert_eq!(conv(F16, 0x3F80_1000), 0x3C00);
    assert_eq!(conv(F16, 0x3F80_3000), 0x3C02);
    assert_eq!(conv(F16, 65519.0_f32.to_bits()), 0x7BFF);
    assert_eq!(conv(F16, 65520.0_f32.to_bits()), 0x7C00);
    assert_eq!(conv(F16, 0x3300_0000), 0x0000);
    assert_eq!(conv(F16, 0x3340_0000), 0x0001);
    assert_eq!(conv(Snorm8, 0x7FC0_0000), 0);
    assert_eq!(conv(Unorm8, 0x7FC0_0000), 0);
    assert_eq!(conv(Snorm8, 1.5_f32.to_bits()), 127);
    assert_eq!(conv(Unorm16, 1.5_f32.to_bits()), 65535);
    assert_eq!(conv(Snorm16, (-1.5_f32).to_bits()), (-32767_i64) as u64);
    let half = 0.5_f32.to_bits();
    assert_eq!(conv(Snorm8, half), 64);
    assert_eq!(conv(Unorm8, half), 128);
    assert_eq!(conv(Snorm16, half), 16384);
    assert_eq!(conv(Unorm16, half), 32768);
    assert_eq!(conv(Snorm8, (-0.5_f32).to_bits()), (-64_i64) as u64);
    assert_eq!(conv(Snorm8, 0x3EFF_FFFF), 63);
    assert_eq!(conv(Snorm8, 0x3F00_0001), 64);
}
