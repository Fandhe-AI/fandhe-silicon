//! CUDA の協調行列の GEMM の試験が使う入力と参照を作る純粋な部品（TASK-88 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。5 つの形ごとに f16 に丸めた入力と v2 の特殊値、
//! 16 の倍数への詰め物と取り除き、CPU の参照、起動の形、little endian のバイト列、sha256 の行を作る。
//! どれも device に触れず、エラーは固定の英語の文言で値を含めない。

use std::fmt;

use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::parity::binary16::{round_slice_to_binary16, widen_binary16_slice};
use fandhe_silicon_core::parity::cpu_reference::reference_gemm_f32;
use fandhe_silicon_core::parity::gemm_inputs::{GEMM_INPUT_SEED, GemmGateRow, SplitMix64};

/// 形の一辺をそろえる単位（協調行列の tile の一辺）。
const TILE: usize = 16;
/// 1 つの warp のスレッド数。
const WARP_THREADS: u32 = 32;
/// v2 の特殊値に要る最小の行数。
const V2_MIN_ROWS: usize = 5;
/// v2 の特殊値に要る最小の列数。
const V2_MIN_COLS: usize = 3;
/// 静かな NaN。
const F16_NAN: u16 = 0x7e00;
/// 正の無限大。
const F16_POS_INF: u16 = 0x7c00;
/// 負の無限大。
const F16_NEG_INF: u16 = 0xfc00;
/// 負のゼロ。
const F16_NEG_ZERO: u16 = 0x8000;
/// 正のゼロ。
const F16_POS_ZERO: u16 = 0x0000;

/// 部品の失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PartError {
    /// 積・切り上げ・変換のあふれ、または確保の失敗。
    SizeOverflow,
    /// 列の長さが期待と違う。
    LengthMismatch,
    /// バイト列の長さが 4 の倍数でない。
    InvalidBytes,
    /// v2 の特殊値を置くには形が小さい。
    ShapeTooSmall,
    /// 共通の参照の道具が失敗した。
    Reference,
}

impl fmt::Display for PartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::SizeOverflow => "size overflow or allocation failure",
            Self::LengthMismatch => "length mismatch",
            Self::InvalidBytes => "byte length is not a multiple of 4",
            Self::ShapeTooSmall => "shape too small for the v2 special values",
            Self::Reference => "reference computation failed",
        })
    }
}

/// 門の 5 つの形。番号は並びの位置。
pub(super) const SHAPES: [GemmGateRow; 5] = GemmGateRow::ALL;

/// 値の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// 特殊値なし。
    V1,
    /// A に NaN・±Inf・±0 を置く。
    V2,
}

impl Kind {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::V1 => "v1",
            Self::V2 => "v2",
        }
    }
}

/// 入力の行列。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Operand {
    A,
    B,
}

/// 4 つの入力の名前。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum InputName {
    AF32,
    BF32,
    AF16,
    BF16,
}

impl InputName {
    fn name(self) -> &'static str {
        match self {
            Self::AF32 => "a_f32",
            Self::BF32 => "b_f32",
            Self::AF16 => "a_f16",
            Self::BF16 => "b_f16",
        }
    }
}

/// 形と行列から流れごとの seed を作る。
pub(super) fn operand_seed(shape_index: usize, which: Operand) -> Result<u64, PartError> {
    let w = match which {
        Operand::A => 0usize,
        Operand::B => 1usize,
    };
    let n = shape_index
        .checked_mul(2)
        .and_then(|v| v.checked_add(w))
        .and_then(|v| v.checked_add(1))
        .ok_or(PartError::SizeOverflow)?;
    let n = u64::try_from(n).map_err(|_| PartError::SizeOverflow)?;
    Ok(GEMM_INPUT_SEED ^ (n << 40))
}

/// seed の流れから `[-1, 1)` の f32 を行優先で `len` 個取る。
pub(super) fn signed_unit_values(seed: u64, len: usize) -> Result<Vec<f32>, PartError> {
    let mut out = Vec::new();
    out.try_reserve_exact(len)
        .map_err(|_| PartError::SizeOverflow)?;
    let mut rng = SplitMix64::new(seed);
    out.extend((0..len).map(|_| rng.next_signed_unit_f32()));
    Ok(out)
}

/// 1 つの形・種類の入力（詰め物の前の並び）。
#[derive(Debug, Clone, PartialEq)]
pub(super) struct CoopmatInputs {
    pub(super) a_f16: Vec<u16>,
    pub(super) b_f16: Vec<u16>,
    pub(super) a_f32: Vec<f32>,
    pub(super) b_f32: Vec<f32>,
}

/// v2 の特殊値を A の f16 に置く。
pub(super) fn apply_v2_specials(a_f16: &mut [u16], m: usize, k: usize) -> Result<(), PartError> {
    if m < V2_MIN_ROWS || k < V2_MIN_COLS {
        return Err(PartError::ShapeTooSmall);
    }
    if a_f16.len() != m.checked_mul(k).ok_or(PartError::SizeOverflow)? {
        return Err(PartError::LengthMismatch);
    }
    a_f16[0] = F16_NAN;
    a_f16[k + 1] = F16_POS_INF;
    a_f16[2 * k + 2] = F16_NEG_INF;
    a_f16[3 * k..4 * k].fill(F16_NEG_ZERO);
    a_f16[4 * k..5 * k].fill(F16_POS_ZERO);
    Ok(())
}

/// 形の番号と種類から入力を作る。
pub(super) fn inputs(shape_index: usize, kind: Kind) -> Result<CoopmatInputs, PartError> {
    let shape = *SHAPES.get(shape_index).ok_or(PartError::LengthMismatch)?;
    let (m, k, n) = (shape.m(), shape.k(), shape.n());
    let a_len = m.checked_mul(k).ok_or(PartError::SizeOverflow)?;
    let b_len = k.checked_mul(n).ok_or(PartError::SizeOverflow)?;
    let a_raw = signed_unit_values(operand_seed(shape_index, Operand::A)?, a_len)?;
    let b_raw = signed_unit_values(operand_seed(shape_index, Operand::B)?, b_len)?;
    let mut a_f16 = round_slice_to_binary16(&a_raw).map_err(|_| PartError::Reference)?;
    let b_f16 = round_slice_to_binary16(&b_raw).map_err(|_| PartError::Reference)?;
    if kind == Kind::V2 {
        apply_v2_specials(&mut a_f16, m, k)?;
    }
    let a_f32 = widen_binary16_slice(&a_f16).map_err(|_| PartError::Reference)?;
    let b_f32 = widen_binary16_slice(&b_f16).map_err(|_| PartError::Reference)?;
    Ok(CoopmatInputs {
        a_f16,
        b_f16,
        a_f32,
        b_f32,
    })
}

/// 16 の倍数へ切り上げる。
pub(super) fn round_up_16(x: usize) -> Result<usize, PartError> {
    x.checked_add(TILE - 1)
        .map(|v| v / TILE * TILE)
        .ok_or(PartError::SizeOverflow)
}

/// 行優先の rows×cols を 16 の倍数の形へ広げ、増えた所を 0x0000 で埋める。戻りは (値, 行数, 列数)。
pub(super) fn pad_u16(
    src: &[u16],
    rows: usize,
    cols: usize,
) -> Result<(Vec<u16>, usize, usize), PartError> {
    if src.len() != rows.checked_mul(cols).ok_or(PartError::SizeOverflow)? {
        return Err(PartError::LengthMismatch);
    }
    let (pr, pc) = (round_up_16(rows)?, round_up_16(cols)?);
    let total = pr.checked_mul(pc).ok_or(PartError::SizeOverflow)?;
    let mut out = Vec::new();
    out.try_reserve_exact(total)
        .map_err(|_| PartError::SizeOverflow)?;
    out.resize(total, 0u16);
    if cols > 0 {
        for (r, row) in src.chunks_exact(cols).enumerate() {
            out[r * pc..r * pc + cols].copy_from_slice(row);
        }
    }
    Ok((out, pr, pc))
}

/// 詰めた M'×N' の出力から左上の M×N を取り出す。
pub(super) fn unpad_f32(src: &[f32], m: usize, n: usize) -> Result<Vec<f32>, PartError> {
    let (pm, pn) = (round_up_16(m)?, round_up_16(n)?);
    if src.len() != pm.checked_mul(pn).ok_or(PartError::SizeOverflow)? {
        return Err(PartError::LengthMismatch);
    }
    let mut out = Vec::new();
    out.try_reserve_exact(m.checked_mul(n).ok_or(PartError::SizeOverflow)?)
        .map_err(|_| PartError::SizeOverflow)?;
    for r in 0..m {
        out.extend_from_slice(&src[r * pn..r * pn + n]);
    }
    Ok(out)
}

/// v1 の参照。
pub(super) fn reference_v1(
    a_f32: &[f32],
    b_f32: &[f32],
    m: usize,
    k: usize,
    n: usize,
) -> Result<Vec<f32>, PartError> {
    reference_gemm_f32(a_f32, b_f32, m, k, n).map_err(|_| PartError::Reference)
}

/// v1 の参照の先頭 5 行を、v2 の A の先頭 5 行から計算し直した値で差し替える。
pub(super) fn reference_v2_from_v1(
    v1_ref: &[f32],
    a_v2_f32: &[f32],
    b_f32: &[f32],
    m: usize,
    k: usize,
    n: usize,
) -> Result<Vec<f32>, PartError> {
    if m < V2_MIN_ROWS {
        return Err(PartError::ShapeTooSmall);
    }
    let head_a = V2_MIN_ROWS.checked_mul(k).ok_or(PartError::SizeOverflow)?;
    let head_c = V2_MIN_ROWS.checked_mul(n).ok_or(PartError::SizeOverflow)?;
    if v1_ref.len() != m.checked_mul(n).ok_or(PartError::SizeOverflow)?
        || a_v2_f32.len() != m.checked_mul(k).ok_or(PartError::SizeOverflow)?
    {
        return Err(PartError::LengthMismatch);
    }
    let head = reference_gemm_f32(&a_v2_f32[..head_a], b_f32, V2_MIN_ROWS, k, n)
        .map_err(|_| PartError::Reference)?;
    let mut out: Vec<f32> = Vec::new();
    out.try_reserve_exact(v1_ref.len())
        .map_err(|_| PartError::SizeOverflow)?;
    out.extend_from_slice(v1_ref);
    out[..head_c].copy_from_slice(&head);
    Ok(out)
}

/// 形の番号と種類の参照（M×N、行優先）。
pub(super) fn reference(shape_index: usize, kind: Kind) -> Result<Vec<f32>, PartError> {
    let shape = *SHAPES.get(shape_index).ok_or(PartError::LengthMismatch)?;
    let (m, k, n) = (shape.m(), shape.k(), shape.n());
    let v1 = inputs(shape_index, Kind::V1)?;
    let v1_ref = reference_v1(&v1.a_f32, &v1.b_f32, m, k, n)?;
    match kind {
        Kind::V1 => Ok(v1_ref),
        Kind::V2 => {
            let v2 = inputs(shape_index, Kind::V2)?;
            reference_v2_from_v1(&v1_ref, &v2.a_f32, &v2.b_f32, m, k, n)
        }
    }
}

/// 起動の形。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Launch {
    pub(super) groups: [u32; 3],
    pub(super) threads: [u32; 3],
}

/// 16×16 の tile ごとに 1 warp を割り当てる起動の形。寸法だけで求める。
pub(super) fn coopmat_launch(m: usize, n: usize) -> Result<Launch, PartError> {
    let gx = u32::try_from(round_up_16(n)? / TILE).map_err(|_| PartError::SizeOverflow)?;
    let gy = u32::try_from(round_up_16(m)? / TILE).map_err(|_| PartError::SizeOverflow)?;
    Ok(Launch {
        groups: [gx, gy, 1],
        threads: [WARP_THREADS, 1, 1],
    })
}

/// u16 の列の little endian のバイト列。
pub(super) fn u16_le_bytes(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// f32 の列の little endian のバイト列。
pub(super) fn f32_le_bytes(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// little endian のバイト列から f32 の列へ戻す。
pub(super) fn f32_from_le_bytes(bytes: &[u8]) -> Result<Vec<f32>, PartError> {
    let (words, rest) = bytes.as_chunks::<4>();
    if !rest.is_empty() {
        return Err(PartError::InvalidBytes);
    }
    let mut out: Vec<f32> = Vec::new();
    out.try_reserve_exact(words.len())
        .map_err(|_| PartError::SizeOverflow)?;
    out.extend(words.iter().map(|w| f32::from_bits(u32::from_le_bytes(*w))));
    Ok(out)
}

/// 小文字の 16 進。
pub(super) fn hex(bytes: &[u8]) -> String {
    use fmt::Write as _;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// 入力 1 本の行。
pub(super) fn input_line(
    shape: &str,
    kind: Kind,
    name: InputName,
    len: usize,
    bytes: &[u8],
) -> String {
    format!(
        "input shape={shape} kind={} name={} len={len} sha256={}",
        kind.name(),
        name.name(),
        hex(&sha256_bytes(bytes))
    )
}

/// 4 つの入力の行（a_f32・b_f32・a_f16・b_f16 の順）。
pub(super) fn input_lines(
    shape_index: usize,
    kind: Kind,
    inp: &CoopmatInputs,
) -> Result<Vec<String>, PartError> {
    let shape = SHAPES
        .get(shape_index)
        .ok_or(PartError::LengthMismatch)?
        .name();
    Ok(vec![
        input_line(
            shape,
            kind,
            InputName::AF32,
            inp.a_f32.len(),
            &f32_le_bytes(&inp.a_f32),
        ),
        input_line(
            shape,
            kind,
            InputName::BF32,
            inp.b_f32.len(),
            &f32_le_bytes(&inp.b_f32),
        ),
        input_line(
            shape,
            kind,
            InputName::AF16,
            inp.a_f16.len(),
            &u16_le_bytes(&inp.a_f16),
        ),
        input_line(
            shape,
            kind,
            InputName::BF16,
            inp.b_f16.len(),
            &u16_le_bytes(&inp.b_f16),
        ),
    ])
}

/// 出力の行。
pub(super) fn output_line(shape: &str, kind: Kind, entry: &str, values: &[f32]) -> String {
    format!(
        "output shape={shape} kind={} entry={entry} len={} sha256={}",
        kind.name(),
        values.len(),
        hex(&sha256_bytes(&f32_le_bytes(values)))
    )
}

#[cfg(test)]
mod pure_tests {
    use super::*;
    use fandhe_silicon_core::parity::binary16::f32_to_binary16_bits;

    const ODD: usize = 4;

    fn bits(v: &[f32]) -> Vec<u32> {
        v.iter().map(|x| x.to_bits()).collect()
    }

    #[test]
    fn shapes_are_the_five_gate_rows_in_order() {
        let got: Vec<_> = SHAPES
            .iter()
            .map(|s| (s.name(), s.m(), s.n(), s.k()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("sq512", 512, 512, 512),
                ("sq2048", 2048, 2048, 2048),
                ("sq4096", 4096, 4096, 4096),
                ("rect4096x1024x4096", 4096, 1024, 4096),
                ("odd37x41x53", 37, 41, 53),
            ]
        );
    }

    #[test]
    fn operand_seeds_xor_the_shape_and_operand_number_shifted_by_40() {
        assert_eq!(operand_seed(0, Operand::A), Ok(GEMM_INPUT_SEED ^ (1 << 40)));
        assert_eq!(operand_seed(0, Operand::B), Ok(GEMM_INPUT_SEED ^ (2 << 40)));
        assert_eq!(
            operand_seed(4, Operand::B),
            Ok(GEMM_INPUT_SEED ^ (10 << 40))
        );
        let mut all = Vec::new();
        for i in 0..5 {
            all.push(operand_seed(i, Operand::A).unwrap());
            all.push(operand_seed(i, Operand::B).unwrap());
        }
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), 10);
        assert_eq!(
            operand_seed(usize::MAX, Operand::A),
            Err(PartError::SizeOverflow)
        );
    }

    // ART-20
    #[test]
    fn values_are_drawn_row_major_from_one_stream_per_operand() {
        let inp = inputs(ODD, Kind::V1).unwrap();
        assert_eq!(inp.a_f32.len(), 37 * 53);
        assert_eq!(inp.b_f32.len(), 53 * 41);
        let a_seed = operand_seed(ODD, Operand::A).unwrap();
        let b_seed = operand_seed(ODD, Operand::B).unwrap();
        let a_raw = signed_unit_values(a_seed, 37 * 53).unwrap();
        let b_raw = signed_unit_values(b_seed, 53 * 41).unwrap();
        let mut rng = SplitMix64::new(a_seed);
        assert_eq!(a_raw[0].to_bits(), rng.next_signed_unit_f32().to_bits());
        let mut rng = SplitMix64::new(b_seed);
        assert_eq!(b_raw[0].to_bits(), rng.next_signed_unit_f32().to_bits());
        assert_ne!(a_raw[0].to_bits(), b_raw[0].to_bits());
        let mut rng = SplitMix64::new(a_seed);
        rng.skip(37 * 53 - 1);
        assert_eq!(
            a_raw[37 * 53 - 1].to_bits(),
            rng.next_signed_unit_f32().to_bits()
        );
    }

    #[test]
    fn f16_rounding_and_f32_copy_round_trip_exactly() {
        for idx in [0usize, ODD] {
            let inp = inputs(idx, Kind::V1).unwrap();
            let raw = signed_unit_values(operand_seed(idx, Operand::A).unwrap(), inp.a_f32.len())
                .unwrap();
            for (r, bits) in raw.iter().zip(&inp.a_f16) {
                assert_eq!(f32_to_binary16_bits(*r), *bits);
            }
            for (w, bits) in inp.a_f32.iter().zip(&inp.a_f16) {
                assert_eq!(f32_to_binary16_bits(*w), *bits);
            }
            for (w, bits) in inp.b_f32.iter().zip(&inp.b_f16) {
                assert_eq!(f32_to_binary16_bits(*w), *bits);
            }
        }
    }

    #[test]
    fn v2_places_nan_infinities_and_signed_zero_rows_on_a_only() {
        for idx in [0usize, ODD] {
            let k = SHAPES[idx].k();
            let v1 = inputs(idx, Kind::V1).unwrap();
            let v2 = inputs(idx, Kind::V2).unwrap();
            assert_eq!(v2.a_f16[0], 0x7e00);
            assert_eq!(v2.a_f16[k + 1], 0x7c00);
            assert_eq!(v2.a_f16[2 * k + 2], 0xfc00);
            assert!(v2.a_f16[3 * k..4 * k].iter().all(|&b| b == 0x8000));
            assert!(v2.a_f16[4 * k..5 * k].iter().all(|&b| b == 0x0000));
            assert!(v2.a_f32[0].is_nan());
            assert_eq!(v2.a_f32[k + 1].to_bits(), f32::INFINITY.to_bits());
            assert_eq!(v2.a_f32[2 * k + 2].to_bits(), f32::NEG_INFINITY.to_bits());
            assert_eq!(v2.a_f32[3 * k].to_bits(), (-0.0f32).to_bits());
            assert_eq!(v2.a_f32[4 * k].to_bits(), 0.0f32.to_bits());
            let mut changed = 0;
            for (i, (x, y)) in v1.a_f16.iter().zip(&v2.a_f16).enumerate() {
                if x != y {
                    changed += 1;
                    assert!(i < 5 * k);
                }
            }
            assert!(changed > 0);
            assert_eq!(v1.b_f16, v2.b_f16);
            assert_eq!(v1.b_f32, v2.b_f32);
        }
    }

    #[test]
    fn v2_rejects_a_shape_with_fewer_than_5_rows_or_3_columns() {
        assert_eq!(
            apply_v2_specials(&mut [0u16; 12], 4, 3),
            Err(PartError::ShapeTooSmall)
        );
        assert_eq!(
            apply_v2_specials(&mut [0u16; 10], 5, 2),
            Err(PartError::ShapeTooSmall)
        );
        assert_eq!(
            apply_v2_specials(&mut [0u16; 14], 5, 3),
            Err(PartError::LengthMismatch)
        );
        assert_eq!(apply_v2_specials(&mut [0u16; 15], 5, 3), Ok(()));
    }

    #[test]
    fn padding_rounds_up_to_16_and_fills_zero() {
        assert_eq!(round_up_16(0), Ok(0));
        assert_eq!(round_up_16(16), Ok(16));
        assert_eq!(round_up_16(37), Ok(48));
        assert_eq!(round_up_16(usize::MAX), Err(PartError::SizeOverflow));
        let inp = inputs(ODD, Kind::V1).unwrap();
        let (a, pm, pk) = pad_u16(&inp.a_f16, 37, 53).unwrap();
        assert_eq!((pm, pk, a.len()), (48, 64, 48 * 64));
        let (b, pk2, pn) = pad_u16(&inp.b_f16, 53, 41).unwrap();
        assert_eq!((pk2, pn, b.len()), (64, 48, 64 * 48));
        for r in 0..48 {
            for c in 0..64 {
                let want = if r < 37 && c < 53 {
                    inp.a_f16[r * 53 + c]
                } else {
                    0
                };
                assert_eq!(a[r * 64 + c], want);
            }
        }
        let square: Vec<u16> = (0..256).collect();
        assert_eq!(pad_u16(&square, 16, 16), Ok((square.clone(), 16, 16)));
        assert_eq!(pad_u16(&square, 15, 16), Err(PartError::LengthMismatch));
        assert_eq!(pad_u16(&[], usize::MAX, 2), Err(PartError::SizeOverflow));
    }

    #[test]
    fn unpadding_takes_the_top_left_m_by_n() {
        let src: Vec<f32> = (0..32 * 16).map(|v| v as f32).collect();
        let got = unpad_f32(&src, 17, 3).unwrap();
        assert_eq!(got.len(), 51);
        assert_eq!(got[0], 0.0);
        assert_eq!(got[3], 16.0);
        assert_eq!(got[50], (16 * 16 + 2) as f32);
        assert_eq!(unpad_f32(&src[1..], 17, 3), Err(PartError::LengthMismatch));
    }

    #[test]
    fn v2_reference_replaces_rows_0_to_4_and_matches_a_full_recompute() {
        let (m, k, n) = (37, 53, 41);
        let v1 = inputs(ODD, Kind::V1).unwrap();
        let v2 = inputs(ODD, Kind::V2).unwrap();
        let v1_ref = reference_v1(&v1.a_f32, &v1.b_f32, m, k, n).unwrap();
        let got = reference(ODD, Kind::V2).unwrap();
        let full = reference_v1(&v2.a_f32, &v2.b_f32, m, k, n).unwrap();
        assert_eq!(bits(&got), bits(&full));
        assert_eq!(bits(&got[5 * n..]), bits(&v1_ref[5 * n..]));
        assert_eq!(bits(&reference(ODD, Kind::V1).unwrap()), bits(&v1_ref));
        assert!(got[0].is_nan());

        let a: Vec<f32> = (0..6 * 3).map(|v| v as f32).collect();
        let b: Vec<f32> = (0..3 * 2).map(|v| v as f32).collect();
        let base = reference_v1(&a, &b, 6, 3, 2).unwrap();
        let mut a2 = a.clone();
        a2[0] = f32::NAN;
        let swapped = reference_v2_from_v1(&base, &a2, &b, 6, 3, 2).unwrap();
        let full = reference_v1(&a2, &b, 6, 3, 2).unwrap();
        assert_eq!(bits(&swapped), bits(&full));
        assert_eq!(
            reference_v2_from_v1(&base[1..], &a2, &b, 6, 3, 2),
            Err(PartError::LengthMismatch)
        );
        assert_eq!(
            reference_v2_from_v1(&base, &a2, &b, 4, 3, 2),
            Err(PartError::ShapeTooSmall)
        );
    }

    #[test]
    fn launch_covers_the_padded_output_with_one_warp_per_16x16_tile() {
        let launch = |i: usize| coopmat_launch(SHAPES[i].m(), SHAPES[i].n()).unwrap();
        assert_eq!(
            launch(ODD),
            Launch {
                groups: [3, 3, 1],
                threads: [32, 1, 1]
            }
        );
        assert_eq!(launch(0).groups, [32, 32, 1]);
        assert_eq!(launch(2).groups, [256, 256, 1]);
        assert_eq!(launch(3).groups, [64, 256, 1]);
        assert_eq!(launch(1).threads, [32, 1, 1]);
        assert_eq!(coopmat_launch(usize::MAX, 16), Err(PartError::SizeOverflow));
    }

    #[test]
    fn byte_conversions_are_little_endian_and_reject_a_partial_word() {
        assert_eq!(
            u16_le_bytes(&[0x1234, 0x00ff]),
            vec![0x34, 0x12, 0xff, 0x00]
        );
        assert_eq!(f32_le_bytes(&[1.0]), vec![0x00, 0x00, 0x80, 0x3f]);
        let vals = [f32::NAN, -0.0, 1.5, f32::NEG_INFINITY];
        let back = f32_from_le_bytes(&f32_le_bytes(&vals)).unwrap();
        assert_eq!(bits(&back), bits(&vals));
        assert_eq!(f32_from_le_bytes(&[0, 0, 0]), Err(PartError::InvalidBytes));
        assert_eq!(f32_from_le_bytes(&[]), Ok(Vec::new()));
    }

    #[test]
    fn input_and_output_lines_carry_the_shape_kind_name_len_and_sha256() {
        let inp = inputs(ODD, Kind::V2).unwrap();
        let lines = input_lines(ODD, Kind::V2, &inp).unwrap();
        let names = ["a_f32", "b_f32", "a_f16", "b_f16"];
        let lens = [37 * 53, 53 * 41, 37 * 53, 53 * 41];
        for ((line, name), len) in lines.iter().zip(names).zip(lens) {
            let prefix = format!("input shape=odd37x41x53 kind=v2 name={name} len={len} sha256=");
            let digest = line.strip_prefix(&prefix).expect("prefix");
            assert_eq!(digest.len(), 64);
            assert!(
                digest
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            );
        }
        let want = hex(&sha256_bytes(&f32_le_bytes(&inp.a_f32)));
        assert!(lines[0].ends_with(&want));
        let want = hex(&sha256_bytes(&u16_le_bytes(&inp.b_f16)));
        assert!(lines[3].ends_with(&want));
        let vals = [1.0f32, 2.0];
        let out = output_line("sq512", Kind::V1, "wmma_main", &vals);
        let want = format!(
            "output shape=sq512 kind=v1 entry=wmma_main len=2 sha256={}",
            hex(&sha256_bytes(&f32_le_bytes(&vals)))
        );
        assert_eq!(out, want);
        assert_eq!(hex(&[0x0a, 0xff]), "0aff");
    }
}
