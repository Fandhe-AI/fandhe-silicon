//! CUDA の協調行列の GEMM の試験が使う入力と参照を作る純粋な部品（TASK-88 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。5 つの形ごとに f16 に丸めた入力と v2 の特殊値、
//! 16 の倍数への詰め物と取り除き、CPU の参照、起動の形、little endian のバイト列、sha256 の行を作る。
//! 乱数の v1・v2 のほかに、f32 の足し込みに丸めが出ない整数の入力 `int` を作る。
//! 純粋な部品は device にも NVRTC にも触れない。`device` module は NVRTC で PTX にして `Ptx` のパイプラインで投入し、
//! 出力をファイルへ書き出す（値は比べない）。`#[ignore]` 付き。
//! `compare` module は書き出した出力を読み、詰め物を除いた M×N を CPU の参照と比べて行を出す
//! （device にも NVRTC にも触れない）。`#[ignore]` 付き。v1・v2 は長さの平方根に比例する許容、
//! `int` は完全一致で判定し、T1 の件数は行に残すだけで判定に使わない。
//! エラーは固定の英語の文言で、値・パスを含めない。

use std::fmt;

use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::parity::binary16::{round_slice_to_binary16, widen_binary16_slice};
use fandhe_silicon_core::parity::cpu_reference::reference_gemm_f32;
use fandhe_silicon_core::parity::gemm_inputs::{GEMM_INPUT_SEED, GemmGateRow, SplitMix64};
use fandhe_silicon_core::ptx_search::{MATRIX_MMA_INSTRUCTIONS, PtxSearchError, UnitKind, search};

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

/// 整数の入力の絶対値の下限。
pub(super) const INT_MIN_ABS: u8 = 32;
/// 整数の入力の絶対値の上限（下限から 32 個の値）。
pub(super) const INT_MAX_ABS: u8 = INT_MIN_ABS + 31;
/// 整数の入力の seed の流れの番号の始まり。乱数の入力が使う 1〜10 の次。
const INT_SEED_BASE: u64 = 11;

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
    /// 整数の入力の積の和が f32 で正確に持てる範囲を超える長さ。
    InexactInteger,
}

impl fmt::Display for PartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::SizeOverflow => "size overflow or allocation failure",
            Self::LengthMismatch => "length mismatch",
            Self::InvalidBytes => "byte length is not a multiple of 4",
            Self::ShapeTooSmall => "shape too small for the v2 special values",
            Self::Reference => "reference computation failed",
            Self::InexactInteger => "integer inputs are not exact at this length",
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
    /// 整数の値。f32 の足し込みに丸めが出ず、完全一致で比べる。
    Int,
}

impl Kind {
    /// 流す順。
    pub(super) const ALL: [Self; 3] = [Self::V1, Self::V2, Self::Int];

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::V1 => "v1",
            Self::V2 => "v2",
            Self::Int => "int",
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

/// 整数の入力の流れの seed。乱数の入力の流れと別にする。
pub(super) fn int_operand_seed(shape_index: usize, which: Operand) -> Result<u64, PartError> {
    let w = match which {
        Operand::A => 0u64,
        Operand::B => 1u64,
    };
    let n = u64::try_from(shape_index)
        .ok()
        .and_then(|v| v.checked_mul(2))
        .and_then(|v| v.checked_add(w))
        .and_then(|v| v.checked_add(INT_SEED_BASE))
        .ok_or(PartError::SizeOverflow)?;
    Ok(GEMM_INPUT_SEED ^ (n << 40))
}

/// 長さ `k` の積の和の絶対値の上限 `INT_MAX_ABS² × k` が 2^24 未満なら真。
pub(super) fn int_sums_are_exact(k: usize) -> bool {
    let max = usize::from(INT_MAX_ABS);
    (max * max).checked_mul(k).is_some_and(|sum| sum < 1 << 24)
}

/// seed の流れから、絶対値が `INT_MIN_ABS`〜`INT_MAX_ABS` の整数を行優先で `len` 個取る。
/// `alternate_by_column` が `Some(列数)` なら奇数番の列を負にする。`None` は全部正。
pub(super) fn int_values(
    seed: u64,
    len: usize,
    alternate_by_column: Option<usize>,
) -> Result<Vec<f32>, PartError> {
    if alternate_by_column == Some(0) && len > 0 {
        return Err(PartError::LengthMismatch);
    }
    let mut out = Vec::new();
    out.try_reserve_exact(len)
        .map_err(|_| PartError::SizeOverflow)?;
    let mut rng = SplitMix64::new(seed);
    out.extend((0..len).map(|i| {
        let low = (rng.next_u64() & 31) as u8;
        let value = f32::from(INT_MIN_ABS + low);
        match alternate_by_column {
            Some(cols) if (i % cols) % 2 == 1 => -value,
            _ => value,
        }
    }));
    Ok(out)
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
    let (a_raw, b_raw) = match kind {
        Kind::V1 | Kind::V2 => (
            signed_unit_values(operand_seed(shape_index, Operand::A)?, a_len)?,
            signed_unit_values(operand_seed(shape_index, Operand::B)?, b_len)?,
        ),
        Kind::Int => {
            if !int_sums_are_exact(k) {
                return Err(PartError::InexactInteger);
            }
            // B の符号を出力の列ごとにそろえ、1 つの出力に足す項を全部同じ符号にする。
            (
                int_values(int_operand_seed(shape_index, Operand::A)?, a_len, None)?,
                int_values(int_operand_seed(shape_index, Operand::B)?, b_len, Some(n))?,
            )
        }
    };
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
        Kind::Int => {
            let int = inputs(shape_index, Kind::Int)?;
            reference_v1(&int.a_f32, &int.b_f32, m, k, n)
        }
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

/// 直接に積む版の入口名。
pub(super) const DIRECT_ENTRY: &str = "coopmat_gemm_direct";
/// 16 刻みの部分和を要素ごとに足す版の入口名。
pub(super) const CHUNKED_ENTRY: &str = "coopmat_gemm_chunked";
/// NVRTC に渡す固定のオプション。
pub(super) const NVRTC_OPTIONS: [&str; 2] =
    ["--gpu-architecture=compute_121", "--frandom-seed=0x5eed"];
/// ヘッダの探索先を渡す環境変数の名前。
pub(super) const INCLUDE_DIR_ENV: &str = "FANDHE_CUDA_INCLUDE_DIR";
/// 探索先に要るヘッダ。
const REQUIRED_HEADER: &str = "mma.h";
/// PTX の見出しのうち、ツールキットの版を載せる行の頭。
const RELEASE_PREFIX: &str = "// Cuda compilation tools, release ";

/// 1 block が 1 warp で 16×16 の出力 tile を受け持ち、同じ accumulator に積み続ける。
/// 引数の順は slot 0〜5（`m`・`k`・`n` は 16 の倍数へ詰めた後の寸法）。
pub(super) const DIRECT_SOURCE: &str = concat!(
    "#include <mma.h>\n",
    "#include <cuda_fp16.h>\n",
    "extern \"C\" __global__ void coopmat_gemm_direct(const __half* a, const __half* b, float* c, unsigned int m, unsigned int k, unsigned int n) {\n",
    "    size_t row = (size_t)blockIdx.y * 16;\n",
    "    size_t col = (size_t)blockIdx.x * 16;\n",
    "    if (row >= m || col >= n) { return; }\n",
    "    nvcuda::wmma::fragment<nvcuda::wmma::matrix_a, 16, 16, 16, __half, nvcuda::wmma::row_major> fa;\n",
    "    nvcuda::wmma::fragment<nvcuda::wmma::matrix_b, 16, 16, 16, __half, nvcuda::wmma::row_major> fb;\n",
    "    nvcuda::wmma::fragment<nvcuda::wmma::accumulator, 16, 16, 16, float> acc;\n",
    "    nvcuda::wmma::fill_fragment(acc, 0.0f);\n",
    "    for (size_t p = 0; p < k; p += 16) {\n",
    "        nvcuda::wmma::load_matrix_sync(fa, a + row * k + p, k);\n",
    "        nvcuda::wmma::load_matrix_sync(fb, b + p * n + col, n);\n",
    "        nvcuda::wmma::mma_sync(acc, fa, fb, acc);\n",
    "    }\n",
    "    nvcuda::wmma::store_matrix_sync(c + row * n + col, acc, n, nvcuda::wmma::mem_row_major);\n",
    "}\n",
);

/// 配置と引数は直接の版と同じ。k の昇順の 16 刻みごとに部分和を作り、要素ごとに累積へ足す。
pub(super) const CHUNKED_SOURCE: &str = concat!(
    "#include <mma.h>\n",
    "#include <cuda_fp16.h>\n",
    "extern \"C\" __global__ void coopmat_gemm_chunked(const __half* a, const __half* b, float* c, unsigned int m, unsigned int k, unsigned int n) {\n",
    "    size_t row = (size_t)blockIdx.y * 16;\n",
    "    size_t col = (size_t)blockIdx.x * 16;\n",
    "    if (row >= m || col >= n) { return; }\n",
    "    nvcuda::wmma::fragment<nvcuda::wmma::matrix_a, 16, 16, 16, __half, nvcuda::wmma::row_major> fa;\n",
    "    nvcuda::wmma::fragment<nvcuda::wmma::matrix_b, 16, 16, 16, __half, nvcuda::wmma::row_major> fb;\n",
    "    nvcuda::wmma::fragment<nvcuda::wmma::accumulator, 16, 16, 16, float> zero;\n",
    "    nvcuda::wmma::fragment<nvcuda::wmma::accumulator, 16, 16, 16, float> part;\n",
    "    nvcuda::wmma::fragment<nvcuda::wmma::accumulator, 16, 16, 16, float> total;\n",
    "    nvcuda::wmma::fill_fragment(zero, 0.0f);\n",
    "    nvcuda::wmma::fill_fragment(total, 0.0f);\n",
    "    for (size_t p = 0; p < k; p += 16) {\n",
    "        nvcuda::wmma::load_matrix_sync(fa, a + row * k + p, k);\n",
    "        nvcuda::wmma::load_matrix_sync(fb, b + p * n + col, n);\n",
    "        nvcuda::wmma::mma_sync(part, fa, fb, zero);\n",
    "        for (int i = 0; i < part.num_elements; ++i) { total.x[i] = total.x[i] + part.x[i]; }\n",
    "    }\n",
    "    nvcuda::wmma::store_matrix_sync(c + row * n + col, total, n, nvcuda::wmma::mem_row_major);\n",
    "}\n",
);

/// ヘッダの探索先の検査の失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IncludeDirError {
    /// 値が無い、または空。
    Missing,
    /// UTF-8 でない。
    NotUnicode,
    /// 絶対パスでない。
    NotAbsolute,
    /// ディレクトリでない。
    NotADirectory,
    /// `mma.h` が通常のファイルとして無い。
    HeaderMissing,
}

impl fmt::Display for IncludeDirError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Missing => "include directory is not set",
            Self::NotUnicode => "include directory is not valid unicode",
            Self::NotAbsolute => "include directory is not an absolute path",
            Self::NotADirectory => "include directory is not a directory",
            Self::HeaderMissing => "include directory has no mma.h file",
        })
    }
}

/// 環境変数の値を探索先の文字列にする。ファイルシステムには触れない。
pub(super) fn include_dir_from_value(
    value: Option<&std::ffi::OsStr>,
) -> Result<String, IncludeDirError> {
    let value = value
        .filter(|v| !v.is_empty())
        .ok_or(IncludeDirError::Missing)?;
    let text = value.to_str().ok_or(IncludeDirError::NotUnicode)?;
    if !std::path::Path::new(text).is_absolute() {
        return Err(IncludeDirError::NotAbsolute);
    }
    Ok(text.to_string())
}

/// 探索先がディレクトリで、`mma.h` を通常のファイルとして持つことを確かめる。I/O の失敗は同じ種類に写す。
pub(super) fn check_include_dir(dir: &str) -> Result<(), IncludeDirError> {
    let is_dir = std::fs::metadata(dir).map(|m| m.is_dir()).unwrap_or(false);
    if !is_dir {
        return Err(IncludeDirError::NotADirectory);
    }
    let header = std::path::Path::new(dir).join(REQUIRED_HEADER);
    let is_file = std::fs::metadata(header)
        .map(|m| m.is_file())
        .unwrap_or(false);
    if is_file {
        Ok(())
    } else {
        Err(IncludeDirError::HeaderMissing)
    }
}

/// 固定のオプションと探索先 1 つの NVRTC のオプション。NVRTC は呼ばない。
pub(super) fn nvrtc_compile_options(include_dir: &str) -> cudarc::nvrtc::CompileOptions {
    cudarc::nvrtc::CompileOptions {
        options: NVRTC_OPTIONS.iter().map(|o| (*o).to_string()).collect(),
        include_paths: vec![include_dir.to_string()],
        ..cudarc::nvrtc::CompileOptions::default()
    }
}

/// PTX の検査の失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PtxCheckError {
    /// PTX のテキストを読み切れない。
    Unreadable,
    /// 入口名の本文のある `.entry` が無い。
    MissingEntry,
    /// 行列の積和の命令が 0 件。
    NoMatrixMma,
    /// ツールキットの版の行が無い。
    MissingRelease,
}

impl fmt::Display for PtxCheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unreadable => "ptx text is unreadable",
            Self::MissingEntry => "named entry with a body is missing",
            Self::NoMatrixMma => "no matrix mma instruction",
            Self::MissingRelease => "toolkit release line is missing",
        })
    }
}

/// PTX に入口名の `.entry` があり、関数の全体で行列の積和の命令が 1 件以上あることを確かめる。
pub(super) fn check_ptx(ptx: &str, entry: &str) -> Result<(), PtxCheckError> {
    let report = match search(ptx, &[MATRIX_MMA_INSTRUCTIONS]) {
        Ok(r) => r,
        Err(PtxSearchError::NoEntry) => return Err(PtxCheckError::MissingEntry),
        Err(_) => return Err(PtxCheckError::Unreadable),
    };
    if !report
        .units
        .iter()
        .any(|u| u.kind == UnitKind::Entry && u.name == entry)
    {
        return Err(PtxCheckError::MissingEntry);
    }
    match report.total(MATRIX_MMA_INSTRUCTIONS.id) {
        Some(n) if n >= 1 => Ok(()),
        _ => Err(PtxCheckError::NoMatrixMma),
    }
}

/// PTX の見出しからツールキットの版を取り出す。
pub(super) fn ptx_release(ptx: &str) -> Option<&str> {
    ptx.lines()
        .find_map(|line| line.strip_prefix(RELEASE_PREFIX))
        .and_then(|rest| rest.split(',').next())
        .map(str::trim)
        .filter(|v| !v.is_empty() && !v.contains(char::is_whitespace))
}

/// `kernel entry=… source_sha256=… ptx_sha256=… release=… options=…` の行。options は固定のオプションだけ。
pub(super) fn kernel_line(entry: &str, source: &str, ptx: &str) -> Result<String, PtxCheckError> {
    let release = ptx_release(ptx).ok_or(PtxCheckError::MissingRelease)?;
    Ok(format!(
        "kernel entry={entry} source_sha256={} ptx_sha256={} release={release} options={}",
        hex(&sha256_bytes(source.as_bytes())),
        hex(&sha256_bytes(ptx.as_bytes())),
        NVRTC_OPTIONS.join(","),
    ))
}

/// 出力先のディレクトリを渡す環境変数の名前。
pub(super) const OUTPUT_DIR_ENV: &str = "FANDHE_COOPMAT_OUTPUT_DIR";

/// 出力先の検査の失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OutputDirError {
    /// 値が無い、または空。
    Missing,
    /// UTF-8 でない。
    NotUnicode,
    /// 絶対パスでない。
    NotAbsolute,
    /// ディレクトリでない。
    NotADirectory,
}

impl fmt::Display for OutputDirError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Missing => "output directory is not set",
            Self::NotUnicode => "output directory is not valid unicode",
            Self::NotAbsolute => "output directory is not an absolute path",
            Self::NotADirectory => "output directory is not a directory",
        })
    }
}

/// 環境変数の値を出力先の文字列にする。ファイルシステムには触れない。
pub(super) fn output_dir_from_value(
    value: Option<&std::ffi::OsStr>,
) -> Result<String, OutputDirError> {
    let value = value
        .filter(|v| !v.is_empty())
        .ok_or(OutputDirError::Missing)?;
    let text = value.to_str().ok_or(OutputDirError::NotUnicode)?;
    if !std::path::Path::new(text).is_absolute() {
        return Err(OutputDirError::NotAbsolute);
    }
    Ok(text.to_string())
}

/// 出力先が既存のディレクトリであることを確かめる。I/O の失敗は同じ種類に写す。
pub(super) fn check_output_dir(dir: &str) -> Result<(), OutputDirError> {
    if std::fs::metadata(dir).map(|m| m.is_dir()).unwrap_or(false) {
        Ok(())
    } else {
        Err(OutputDirError::NotADirectory)
    }
}

/// 出力のファイル名 `<形>-<v1|v2|int>-<入口名>.f32`。
pub(super) fn output_file_name(shape: &str, kind: Kind, entry: &str) -> String {
    format!("{shape}-{}-{entry}.f32", kind.name())
}

/// 出力の書き出しの失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WriteError {
    /// 同じ名前のファイルが既にある。
    AlreadyExists,
    /// 名前の拒否、または書き出しの失敗。
    Io,
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::AlreadyExists => "output file already exists",
            Self::Io => "output file write failed",
        })
    }
}

/// `dir` の下に `name` を新しく作って `bytes` を書く。既にあれば上書きせず失敗にする。
/// 名前が空、または区切り・`..` を含むときは拒む。
pub(super) fn write_new_file(dir: &str, name: &str, bytes: &[u8]) -> Result<(), WriteError> {
    use std::io::Write as _;
    if name.is_empty() || name.contains(['/', '\\']) || name.contains("..") {
        return Err(WriteError::Io);
    }
    let path = std::path::Path::new(dir).join(name);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                WriteError::AlreadyExists
            } else {
                WriteError::Io
            }
        })?;
    file.write_all(bytes).map_err(|_| WriteError::Io)?;
    file.sync_all().map_err(|_| WriteError::Io)
}

/// 詰めた後の寸法・バイト数・カーネルに渡す定数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Padded {
    pub(super) m: usize,
    pub(super) k: usize,
    pub(super) n: usize,
    pub(super) a_bytes: usize,
    pub(super) b_bytes: usize,
    pub(super) c_len: usize,
    pub(super) c_bytes: usize,
    /// カーネルの定数の slot 3・4・5 に渡す `[m', k', n']`。
    pub(super) consts: [u32; 3],
}

/// 形の番号から、16 の倍数へ詰めた後の寸法とバイト数と定数を求める。確保はしない。
pub(super) fn padded(shape_index: usize) -> Result<Padded, PartError> {
    let shape = SHAPES.get(shape_index).ok_or(PartError::LengthMismatch)?;
    let (m, k, n) = (
        round_up_16(shape.m())?,
        round_up_16(shape.k())?,
        round_up_16(shape.n())?,
    );
    let mul = |x: usize, y: usize| x.checked_mul(y).ok_or(PartError::SizeOverflow);
    let to_u32 = |x: usize| u32::try_from(x).map_err(|_| PartError::SizeOverflow);
    let c_len = mul(m, n)?;
    Ok(Padded {
        m,
        k,
        n,
        a_bytes: mul(mul(m, k)?, 2)?,
        b_bytes: mul(mul(k, n)?, 2)?,
        c_len,
        c_bytes: mul(c_len, 4)?,
        consts: [to_u32(m)?, to_u32(k)?, to_u32(n)?],
    })
}
#[cfg(test)]
mod pure_tests {
    use super::*;
    use fandhe_silicon_core::parity::binary16::f32_to_binary16_bits;
    use fandhe_silicon_core::parity::sqrt_len_compare::reference_gemm_sums;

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
    fn int_operand_seeds_differ_from_the_random_streams() {
        assert_eq!(
            int_operand_seed(0, Operand::A),
            Ok(GEMM_INPUT_SEED ^ (11 << 40))
        );
        assert_eq!(
            int_operand_seed(4, Operand::B),
            Ok(GEMM_INPUT_SEED ^ (20 << 40))
        );
        let mut all = std::collections::BTreeSet::new();
        for i in 0..5 {
            for which in [Operand::A, Operand::B] {
                all.insert(operand_seed(i, which).unwrap());
                all.insert(int_operand_seed(i, which).unwrap());
            }
        }
        assert_eq!(all.len(), 20);
        assert_eq!(
            int_operand_seed(usize::MAX, Operand::A),
            Err(PartError::SizeOverflow)
        );
    }

    // ART-20
    #[test]
    fn int_inputs_are_in_range_exact_in_f16_and_one_sign_per_column() {
        for idx in [0, ODD] {
            let (k, n) = (SHAPES[idx].k(), SHAPES[idx].n());
            let inp = inputs(idx, Kind::Int).unwrap();
            assert_eq!(inp.a_f32.len(), SHAPES[idx].m() * k);
            assert_eq!(inp.b_f32.len(), k * n);
            for v in &inp.a_f32 {
                assert!((32.0..=63.0).contains(v) && v.fract() == 0.0, "{v}");
            }
            for (i, v) in inp.b_f32.iter().enumerate() {
                assert!((32.0..=63.0).contains(&v.abs()) && v.fract() == 0.0, "{v}");
                assert_eq!(v.is_sign_negative(), (i % n) % 2 == 1, "{i}");
            }
            // 32〜63 の整数は f16 で正確。生成した整数の値がそのまま f16 と f32 の写しに残る。
            let a_raw = int_values(
                int_operand_seed(idx, Operand::A).unwrap(),
                inp.a_f32.len(),
                None,
            )
            .unwrap();
            assert_eq!(bits(&inp.a_f32), bits(&a_raw));
            assert_eq!(
                bits(&widen_binary16_slice(&inp.a_f16).unwrap()),
                bits(&a_raw)
            );
            let b_raw = int_values(
                int_operand_seed(idx, Operand::B).unwrap(),
                inp.b_f32.len(),
                Some(n),
            )
            .unwrap();
            assert_eq!(
                bits(&widen_binary16_slice(&inp.b_f16).unwrap()),
                bits(&b_raw)
            );
            // 両端の値が実際に出る。
            let abs = |v: &[f32]| v.iter().map(|x| x.abs() as u32).collect::<Vec<_>>();
            for values in [abs(&inp.a_f32), abs(&inp.b_f32)] {
                assert_eq!(values.iter().min(), Some(&32));
                assert_eq!(values.iter().max(), Some(&63));
            }
        }
        assert_eq!(int_values(1, 1, Some(0)), Err(PartError::LengthMismatch));
    }

    // ART-20
    #[test]
    fn int_sums_are_exact_below_2_pow_24() {
        // 63 × 63 × 4227 = 16,776,963、63 × 63 × 4228 = 16,780,932、2^24 = 16,777,216。
        assert!(int_sums_are_exact(4096));
        assert!(int_sums_are_exact(4227));
        assert!(!int_sums_are_exact(4228));
        assert!(!int_sums_are_exact(usize::MAX));
        assert!(SHAPES.iter().all(|s| int_sums_are_exact(s.k())));
    }

    // ART-20
    #[test]
    fn int_reference_is_the_integer_product_in_f32_and_f64() {
        let shape = SHAPES[ODD];
        let (m, k, n) = (shape.m(), shape.k(), shape.n());
        let inp = inputs(ODD, Kind::Int).unwrap();
        let mut exact = Vec::new();
        for i in 0..m {
            for j in 0..n {
                let sum: i64 = (0..k)
                    .map(|p| inp.a_f32[i * k + p] as i64 * inp.b_f32[p * n + j] as i64)
                    .sum();
                exact.push(sum);
            }
        }
        let sums = reference_gemm_sums(&inp.a_f32, &inp.b_f32, m, k, n).unwrap();
        let single: Vec<i64> = sums.f32_values().iter().map(|&v| v as i64).collect();
        let double: Vec<i64> = sums.f64_values().iter().map(|&v| v as i64).collect();
        assert_eq!(single, exact);
        assert_eq!(double, exact);
        assert!(sums.f64_values().iter().all(|v| v.fract() == 0.0));
        assert_eq!(
            bits(&reference(ODD, Kind::Int).unwrap()),
            bits(sums.f32_values())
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

    const FAKE_PTX: &str = ".version 8.0\n.target sm_90\n// Cuda compilation tools, release 13.0, V13.0.48\n.visible .entry coopmat_gemm_direct(.param .u64 p)\n{\n    wmma.mma.sync.aligned.row.row.m16n16k16.f32.f32 {%f1}, {%r1}, {%r2}, {%f2};\n    ret;\n}\n";

    #[test]
    fn kernel_sources_declare_one_entry_each_and_include_the_wmma_headers() {
        for (entry, src) in [
            (DIRECT_ENTRY, DIRECT_SOURCE),
            (CHUNKED_ENTRY, CHUNKED_SOURCE),
        ] {
            let decl = format!("extern \"C\" __global__ void {entry}(");
            assert_eq!(src.matches(&decl).count(), 1);
            assert!(src.lines().any(|l| l == "#include <mma.h>"));
            assert!(src.lines().any(|l| l == "#include <cuda_fp16.h>"));
            assert!(src.contains("mem_row_major"));
        }
        assert!(DIRECT_SOURCE.contains("mma_sync(acc, fa, fb, acc)"));
        assert!(CHUNKED_SOURCE.contains("mma_sync(part, fa, fb, zero)"));
        assert!(CHUNKED_SOURCE.contains("num_elements"));
        assert_eq!(
            NVRTC_OPTIONS,
            ["--gpu-architecture=compute_121", "--frandom-seed=0x5eed"]
        );
    }

    #[test]
    fn include_dir_value_must_be_a_unicode_absolute_path() {
        use std::ffi::OsStr;
        assert_eq!(include_dir_from_value(None), Err(IncludeDirError::Missing));
        assert_eq!(
            include_dir_from_value(Some(OsStr::new(""))),
            Err(IncludeDirError::Missing)
        );
        assert_eq!(
            include_dir_from_value(Some(OsStr::new("rel/dir"))),
            Err(IncludeDirError::NotAbsolute)
        );
        let abs = std::env::temp_dir();
        let abs_text = abs.to_str().unwrap();
        assert_eq!(
            include_dir_from_value(Some(abs.as_os_str())),
            Ok(abs_text.to_string())
        );
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            assert_eq!(
                include_dir_from_value(Some(OsStr::from_bytes(&[0xff]))),
                Err(IncludeDirError::NotUnicode)
            );
        }
    }

    #[test]
    fn include_dir_must_be_a_directory_with_mma_h() {
        let dir = std::env::temp_dir().join(format!(
            "fandhe-silicon-coopmat-include-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir(&dir).unwrap();
        let text = dir.to_str().unwrap().to_string();
        assert_eq!(
            check_include_dir(&text),
            Err(IncludeDirError::HeaderMissing)
        );
        let header = dir.join(REQUIRED_HEADER);
        std::fs::write(&header, b"").unwrap();
        assert_eq!(check_include_dir(&text), Ok(()));
        let as_file = header.to_str().unwrap().to_string();
        assert_eq!(
            check_include_dir(&as_file),
            Err(IncludeDirError::NotADirectory)
        );
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            check_include_dir(&text),
            Err(IncludeDirError::NotADirectory)
        );
    }

    #[test]
    fn compile_options_carry_the_fixed_options_and_one_include_path() {
        let o = nvrtc_compile_options("/x");
        assert_eq!(o.options, NVRTC_OPTIONS.map(String::from).to_vec());
        assert_eq!(o.include_paths, vec!["/x".to_string()]);
    }

    // ART-22
    #[test]
    fn ptx_check_accepts_a_named_entry_with_a_matrix_mma_instruction() {
        assert_eq!(check_ptx(FAKE_PTX, DIRECT_ENTRY), Ok(()));
        let plain = FAKE_PTX.replace("wmma.mma.sync.aligned.row.row", "mma.sync.aligned");
        assert_eq!(check_ptx(&plain, DIRECT_ENTRY), Ok(()));
        let via_func = ".version 8.0\n.func helper()\n{\n    wmma.mma.sync.aligned.row.row.m16n16k16.f32.f32 {%f1}, {%r1}, {%r2}, {%f2};\n    ret;\n}\n.visible .entry coopmat_gemm_direct()\n{\n    call helper, ();\n    ret;\n}\n";
        assert_eq!(check_ptx(via_func, DIRECT_ENTRY), Ok(()));
    }

    // ART-22
    #[test]
    fn ptx_check_rejects_a_wrong_entry_no_mma_or_unreadable_text() {
        assert_eq!(
            check_ptx(FAKE_PTX, CHUNKED_ENTRY),
            Err(PtxCheckError::MissingEntry)
        );
        let none = ".version 8.0\n.visible .entry coopmat_gemm_direct()\n{\n    ret;\n}\n";
        assert_eq!(
            check_ptx(none, DIRECT_ENTRY),
            Err(PtxCheckError::NoMatrixMma)
        );
        let commented = ".visible .entry coopmat_gemm_direct()\n{\n    // wmma.mma.sync.aligned.m16n16k16 {%f1};\n    ret;\n}\n";
        assert_eq!(
            check_ptx(commented, DIRECT_ENTRY),
            Err(PtxCheckError::NoMatrixMma)
        );
        let open = ".visible .entry coopmat_gemm_direct()\n{\n    ret;\n";
        assert_eq!(
            check_ptx(open, DIRECT_ENTRY),
            Err(PtxCheckError::Unreadable)
        );
    }

    #[test]
    fn kernel_line_carries_entry_hashes_release_and_options() {
        assert_eq!(ptx_release(FAKE_PTX), Some("13.0"));
        let line = kernel_line(DIRECT_ENTRY, DIRECT_SOURCE, FAKE_PTX).unwrap();
        assert!(line.starts_with("kernel entry=coopmat_gemm_direct source_sha256="));
        let field = |name: &str| -> String {
            let key = format!(" {name}=");
            let at = line.find(&key).unwrap() + key.len();
            line[at..].split(' ').next().unwrap().to_string()
        };
        let src = field("source_sha256");
        let ptx = field("ptx_sha256");
        for h in [&src, &ptx] {
            assert_eq!(h.len(), 64);
            assert!(
                h.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            );
        }
        assert_eq!(src, hex(&sha256_bytes(DIRECT_SOURCE.as_bytes())));
        assert_eq!(ptx, hex(&sha256_bytes(FAKE_PTX.as_bytes())));
        assert!(line.contains(" release=13.0 "));
        assert!(line.ends_with("options=--gpu-architecture=compute_121,--frandom-seed=0x5eed"));
        assert_eq!(
            kernel_line(DIRECT_ENTRY, DIRECT_SOURCE, ".version 8.0\n"),
            Err(PtxCheckError::MissingRelease)
        );
    }

    #[test]
    fn output_dir_value_must_be_a_unicode_absolute_path() {
        use std::ffi::OsStr;
        assert_eq!(output_dir_from_value(None), Err(OutputDirError::Missing));
        assert_eq!(
            output_dir_from_value(Some(OsStr::new(""))),
            Err(OutputDirError::Missing)
        );
        assert_eq!(
            output_dir_from_value(Some(OsStr::new("relative/dir"))),
            Err(OutputDirError::NotAbsolute)
        );
        let abs = std::env::temp_dir();
        let text = abs.to_str().unwrap();
        assert_eq!(
            output_dir_from_value(Some(OsStr::new(text))),
            Ok(text.to_string())
        );
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            assert_eq!(
                output_dir_from_value(Some(OsStr::from_bytes(&[0xff]))),
                Err(OutputDirError::NotUnicode)
            );
        }
    }

    /// 一時ディレクトリを作る。呼び出し側が消す。
    fn scratch_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "fandhe-silicon-coopmat-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn output_dir_must_be_an_existing_directory() {
        let dir = scratch_dir("outdir");
        let text = dir.to_str().unwrap().to_string();
        assert_eq!(check_output_dir(&text), Ok(()));
        let file = dir.join("f");
        std::fs::write(&file, b"").unwrap();
        assert_eq!(
            check_output_dir(file.to_str().unwrap()),
            Err(OutputDirError::NotADirectory)
        );
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(check_output_dir(&text), Err(OutputDirError::NotADirectory));
    }

    #[test]
    fn output_file_name_joins_shape_kind_and_entry() {
        assert_eq!(
            output_file_name("sq512", Kind::V1, DIRECT_ENTRY),
            "sq512-v1-coopmat_gemm_direct.f32"
        );
        assert_eq!(
            output_file_name("odd37x41x53", Kind::V2, CHUNKED_ENTRY),
            "odd37x41x53-v2-coopmat_gemm_chunked.f32"
        );
        let mut names = std::collections::BTreeSet::new();
        for shape in SHAPES {
            for kind in Kind::ALL {
                for entry in [DIRECT_ENTRY, CHUNKED_ENTRY] {
                    let name = output_file_name(shape.name(), kind, entry);
                    assert!(!name.contains('/') && name.ends_with(".f32"));
                    names.insert(name);
                }
            }
        }
        assert_eq!(names.len(), 30);
        assert_eq!(
            output_file_name("sq512", Kind::Int, CHUNKED_ENTRY),
            "sq512-int-coopmat_gemm_chunked.f32"
        );
    }

    #[test]
    fn write_new_file_creates_the_file_and_refuses_to_overwrite() {
        let dir = scratch_dir("write");
        let text = dir.to_str().unwrap().to_string();
        assert_eq!(write_new_file(&text, "a.f32", &[1, 2, 3, 4]), Ok(()));
        assert_eq!(std::fs::read(dir.join("a.f32")).unwrap(), vec![1, 2, 3, 4]);
        assert_eq!(
            write_new_file(&text, "a.f32", &[9]),
            Err(WriteError::AlreadyExists)
        );
        assert_eq!(std::fs::read(dir.join("a.f32")).unwrap(), vec![1, 2, 3, 4]);
        for bad in ["../x", "a/b", "a\\b", "..", ""] {
            assert_eq!(write_new_file(&text, bad, &[0]), Err(WriteError::Io));
        }
        let missing = dir.join("none");
        assert_eq!(
            write_new_file(missing.to_str().unwrap(), "a.f32", &[0]),
            Err(WriteError::Io)
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn padded_dims_constants_and_bytes_follow_the_16_multiple_shape() {
        let odd = padded(ODD).unwrap();
        assert_eq!((odd.m, odd.k, odd.n), (48, 64, 48));
        assert_eq!(odd.consts, [48, 64, 48]);
        assert_eq!((odd.a_bytes, odd.b_bytes), (6144, 6144));
        assert_eq!((odd.c_len, odd.c_bytes), (2304, 9216));
        assert_eq!(padded(0).unwrap().consts, [512, 512, 512]);
        let big = padded(2).unwrap();
        assert_eq!((big.a_bytes, big.b_bytes), (32 << 20, 32 << 20));
        assert_eq!(big.c_bytes, 64 << 20);
        assert_eq!(padded(3).unwrap().consts, [4096, 4096, 1024]);
        assert_eq!(padded(5), Err(PartError::LengthMismatch));
    }
}

/// NVRTC で PTX を作り、`Ptx` のパイプラインで投入して出力を書き出す `#[ignore]` 付きの試験。
mod device {
    use std::sync::mpsc;
    use std::time::Duration;

    use cudarc::nvrtc::{CompileOptions, compile_ptx_with_opts};
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
    };
    use fandhe_silicon_core::error::{CompletionState, ContractError};
    use fandhe_silicon_core::execution::{
        Binding, BindingLayout, ConstantBinding, PipelineHandle, PipelineInput, ThreadgroupMemory,
    };
    use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};

    use super::{
        CHUNKED_ENTRY, CHUNKED_SOURCE, DIRECT_ENTRY, DIRECT_SOURCE, INCLUDE_DIR_ENV, Kind, Launch,
        OUTPUT_DIR_ENV, OutputDirError, PartError, SHAPES, WriteError, check_include_dir,
        check_output_dir, check_ptx, coopmat_launch, f32_from_le_bytes, f32_le_bytes,
        include_dir_from_value, input_lines, inputs, kernel_line, nvrtc_compile_options,
        output_dir_from_value, output_file_name, output_line, pad_u16, padded, u16_le_bytes,
        write_new_file,
    };
    use crate::backend_cuda::CudaDeviceProvider;

    /// NVRTC だけを呼ぶ試験の上限。
    const LIMIT: Duration = Duration::from_secs(120);
    /// 形ごとの上限（`SHAPES` の並び）。入力の生成と sha256 の host 側の仕事を含む。
    const SHAPE_LIMITS: [Duration; 5] = [
        Duration::from_secs(120),
        Duration::from_secs(600),
        Duration::from_secs(1800),
        Duration::from_secs(1800),
        Duration::from_secs(120),
    ];
    /// 1 回の投入の完了を待つ上限。
    const WAIT: Duration = Duration::from_secs(120);

    /// `body` を別のスレッドで流し、`limit` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
    fn within(limit: Duration, body: impl FnOnce() + Send + 'static) {
        let (sender, receiver) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            body();
            let _ = sender.send(());
        });
        match receiver.recv_timeout(limit) {
            Ok(()) => {
                let _ = handle.join();
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Err(payload) = handle.join() {
                    std::panic::resume_unwind(payload);
                }
                panic!("the test body ended without reporting");
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                panic!("the test body did not end within {limit:?}")
            }
        }
    }

    /// NVRTC で PTX のテキストにする。失敗は固定の文言で返し、ログは出さない。
    fn compile(source: &str, options: CompileOptions) -> Result<String, &'static str> {
        compile_ptx_with_opts(source, options)
            .map(|p| p.to_src())
            .map_err(|_| "NVRTC compilation failed")
    }

    /// 失敗した手順と、失敗を写した固定の種類の文字列。
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct RunError {
        step: &'static str,
        kind: &'static str,
    }

    impl std::fmt::Display for RunError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "run failed: step={} kind={}", self.step, self.kind)
        }
    }

    fn err(step: &'static str, kind: &'static str) -> RunError {
        RunError { step, kind }
    }

    fn part(step: &'static str, e: PartError) -> RunError {
        let kind = match e {
            PartError::SizeOverflow => "size-overflow",
            PartError::LengthMismatch => "length-mismatch",
            PartError::InvalidBytes => "invalid-bytes",
            PartError::ShapeTooSmall => "shape-too-small",
            PartError::Reference => "reference",
            PartError::InexactInteger => "inexact-integer",
        };
        err(step, kind)
    }

    fn write_err(e: WriteError) -> RunError {
        err(
            "write",
            match e {
                WriteError::AlreadyExists => "already-exists",
                WriteError::Io => "io",
            },
        )
    }

    /// 契約のエラーを、値を含まない固定の種類の文字列に写す。
    fn error_kind(e: &ContractError) -> &'static str {
        match e {
            ContractError::InvalidCombination(_) => "invalid-combination",
            ContractError::DeviceUnavailable(_) => "device-unavailable",
            ContractError::DeviceLost { .. } => "device-lost",
            ContractError::DeviceMismatch => "device-mismatch",
            ContractError::InvalidArgument(_) => "invalid-argument",
            ContractError::AllocationFailed { .. } => "allocation-failed",
            ContractError::ArtifactRejected { kind, .. } => match *kind {
                "module" => "artifact-rejected-module",
                "function" => "artifact-rejected-function",
                _ => "artifact-rejected",
            },
            ContractError::ValidationFailed(_) => "validation-failed",
            ContractError::Timeout => "timeout",
            ContractError::Unsupported { .. } => "unsupported",
            ContractError::CapabilityInsufficient { .. } => "capability-insufficient",
            ContractError::BackendFailure { .. } => "backend-failure",
            ContractError::CapacityExceeded { .. } => "capacity-exceeded",
            _ => "other",
        }
    }

    /// CUDA の device を 1 つ作る（ComputeOnly・ProductIndependent）。
    fn open_device() -> Result<Box<dyn Device>, RunError> {
        CudaDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Cuda,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .map_err(|e| err("request", error_kind(&e)))
    }

    fn usage() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    /// 確保する。確保したバッファは `held` に積み、添字を返す。
    fn alloc(
        device: &dyn Device,
        bytes: usize,
        held: &mut Vec<BufferHandle>,
    ) -> Result<usize, RunError> {
        let bytes = u64::try_from(bytes).map_err(|_| err("allocate", "size-overflow"))?;
        let buf = device
            .memory()
            .allocate(bytes, usage())
            .map_err(|e| err("allocate", error_kind(&e)))?;
        held.push(buf);
        Ok(held.len() - 1)
    }

    /// 確保して、`data` を書き込む。
    fn alloc_with(
        device: &dyn Device,
        data: &[u8],
        held: &mut Vec<BufferHandle>,
    ) -> Result<usize, RunError> {
        let id = alloc(device, data.len(), held)?;
        device
            .memory()
            .upload(&held[id], 0, data)
            .map_err(|e| err("upload", error_kind(&e)))?;
        Ok(id)
    }

    /// `Ptx` で、buffer 3 つ（slot 0〜2）と定数 3 つ（slot 3〜5）の配置のパイプラインを作る。
    fn create_ptx_pipeline(
        device: &dyn Device,
        ptx: &str,
        entry: &str,
    ) -> Result<PipelineHandle, RunError> {
        let compute = device
            .compute()
            .ok_or_else(|| err("compute", "no-compute"))?;
        compute
            .create_pipeline(
                PipelineInput::Ptx {
                    source: ptx,
                    entry_point: entry,
                },
                &BindingLayout::new(vec![0, 1, 2, 3, 4, 5]),
            )
            .map_err(|e| err("pipeline", error_kind(&e)))
    }

    /// 1 回投入して完了を待つ。`buffers` は A・B・C、`consts` は `[m', k', n']`。
    fn dispatch_wait(
        device: &dyn Device,
        pipeline: &PipelineHandle,
        launch: Launch,
        buffers: [&BufferHandle; 3],
        consts: [u32; 3],
    ) -> Result<(), RunError> {
        let bindings: Vec<Binding<'_>> = buffers
            .iter()
            .zip(0u32..)
            .map(|(buf, slot)| Binding::new(slot, buf, 0))
            .collect();
        let constant_bytes: Vec<[u8; 4]> = consts.iter().map(|c| c.to_ne_bytes()).collect();
        let constants: Vec<ConstantBinding<'_>> = constant_bytes
            .iter()
            .zip(3u32..)
            .map(|(bytes, slot)| ConstantBinding::new(slot, bytes))
            .collect();
        let tg: Vec<ThreadgroupMemory> = Vec::new();

        let queue = device.queue();
        let mut encoder = queue.create_encoder();
        queue
            .dispatch_ex(
                &mut encoder,
                pipeline,
                &bindings,
                &constants,
                launch.groups,
                launch.threads,
                &tg,
            )
            .map_err(|e| err("dispatch", error_kind(&e)))?;
        let token = queue
            .submit(encoder, &[])
            .map_err(|e| err("submit", error_kind(&e)))?;
        queue
            .wait_blocking(token, Some(WAIT))
            .map_err(|e| err("wait", error_kind(&e)))?;
        if queue.poll(token) != CompletionState::Complete {
            return Err(err("poll", "not-complete"));
        }
        Ok(())
    }

    /// 完了の確認の後にだけ呼ぶ。バッファの先頭から `len` バイトを読む。
    fn read_bytes(
        device: &dyn Device,
        buf: &BufferHandle,
        len: usize,
    ) -> Result<Vec<u8>, RunError> {
        let bytes = u64::try_from(len).map_err(|_| err("download", "size-overflow"))?;
        device
            .memory()
            .download_blocking(buf, 0, bytes)
            .map_err(|e| err("download", error_kind(&e)))
    }

    /// 1 つの値の種類を 2 つの入口で流して出力を書き出す。確保したバッファは成否に関わらず解放する。
    fn run_kind(
        device: &dyn Device,
        shape_index: usize,
        kind: Kind,
        pipelines: &[(&'static str, PipelineHandle); 2],
        out_dir: &str,
    ) -> Result<(), RunError> {
        let mut held: Vec<BufferHandle> = Vec::new();
        let result = kind_body(device, shape_index, kind, pipelines, out_dir, &mut held);
        for buf in held {
            device.memory().free(buf);
        }
        result
    }

    fn kind_body(
        device: &dyn Device,
        shape_index: usize,
        kind: Kind,
        pipelines: &[(&'static str, PipelineHandle); 2],
        out_dir: &str,
        held: &mut Vec<BufferHandle>,
    ) -> Result<(), RunError> {
        let shape = SHAPES
            .get(shape_index)
            .ok_or_else(|| err("shape", "length-mismatch"))?;
        let dims = padded(shape_index).map_err(|e| part("shape", e))?;
        let launch = coopmat_launch(shape.m(), shape.n()).map_err(|e| part("shape", e))?;
        let inp = inputs(shape_index, kind).map_err(|e| part("inputs", e))?;
        for line in input_lines(shape_index, kind, &inp).map_err(|e| part("inputs", e))? {
            println!("{line}");
        }
        let (a, a_rows, a_cols) =
            pad_u16(&inp.a_f16, shape.m(), shape.k()).map_err(|e| part("pad", e))?;
        let (b, b_rows, b_cols) =
            pad_u16(&inp.b_f16, shape.k(), shape.n()).map_err(|e| part("pad", e))?;
        if (a_rows, a_cols, b_rows, b_cols) != (dims.m, dims.k, dims.k, dims.n) {
            return Err(err("pad", "length-mismatch"));
        }
        let a_id = alloc_with(device, &u16_le_bytes(&a), held)?;
        let b_id = alloc_with(device, &u16_le_bytes(&b), held)?;
        for (entry, pipeline) in pipelines {
            // 入口ごとに別の C を確保し、前の入口の値を残さない。
            let c_id = alloc(device, dims.c_bytes, held)?;
            dispatch_wait(
                device,
                pipeline,
                launch,
                [&held[a_id], &held[b_id], &held[c_id]],
                dims.consts,
            )?;
            let bytes = read_bytes(device, &held[c_id], dims.c_bytes)?;
            if bytes.len() != dims.c_bytes {
                return Err(err("download", "length-mismatch"));
            }
            let values = f32_from_le_bytes(&bytes).map_err(|e| part("download", e))?;
            if values.len() != dims.c_len {
                return Err(err("download", "length-mismatch"));
            }
            let name = output_file_name(shape.name(), kind, entry);
            write_new_file(out_dir, &name, &f32_le_bytes(&values)).map_err(write_err)?;
            println!("{}", output_line(shape.name(), kind, entry, &values));
        }
        Ok(())
    }

    /// 1 つの形を、2 つの入口と v1・v2・int で流す。失敗は固定の文言で panic にする。
    fn run_shape(shape_index: usize) {
        let include_dir = include_dir_from_value(std::env::var_os(INCLUDE_DIR_ENV).as_deref())
            .unwrap_or_else(|e| panic!("{e}"));
        check_include_dir(&include_dir).unwrap_or_else(|e| panic!("{e}"));
        let out_dir = output_dir_from_value(std::env::var_os(OUTPUT_DIR_ENV).as_deref())
            .unwrap_or_else(|e: OutputDirError| panic!("{e}"));
        check_output_dir(&out_dir).unwrap_or_else(|e| panic!("{e}"));

        let mut ptxs: Vec<(&'static str, String)> = Vec::new();
        for (entry, source) in [
            (DIRECT_ENTRY, DIRECT_SOURCE),
            (CHUNKED_ENTRY, CHUNKED_SOURCE),
        ] {
            let ptx = compile(source, nvrtc_compile_options(&include_dir))
                .unwrap_or_else(|e| panic!("{e}"));
            check_ptx(&ptx, entry).unwrap_or_else(|e| panic!("{e}"));
            let line = kernel_line(entry, source, &ptx).unwrap_or_else(|e| panic!("{e}"));
            println!("{line}");
            ptxs.push((entry, ptx));
        }

        let device = open_device().unwrap_or_else(|e| panic!("{e}"));
        let mut pipelines = Vec::new();
        for (entry, ptx) in &ptxs {
            let pipeline =
                create_ptx_pipeline(device.as_ref(), ptx, entry).unwrap_or_else(|e| panic!("{e}"));
            pipelines.push((*entry, pipeline));
        }
        let pipelines: [(&'static str, PipelineHandle); 2] = pipelines
            .try_into()
            .unwrap_or_else(|_| panic!("pipeline count mismatch"));
        for kind in Kind::ALL {
            run_kind(device.as_ref(), shape_index, kind, &pipelines, &out_dir)
                .unwrap_or_else(|e| panic!("{e}"));
        }
    }

    // ART-22
    #[test]
    #[ignore = "requires a CUDA device"]
    fn nvrtc_ptx_of_the_two_kernels_carries_the_entry_and_a_matrix_mma_instruction() {
        within(LIMIT, || {
            let dir = include_dir_from_value(std::env::var_os(INCLUDE_DIR_ENV).as_deref())
                .unwrap_or_else(|e| panic!("{e}"));
            check_include_dir(&dir).unwrap_or_else(|e| panic!("{e}"));
            for (entry, source) in [
                (DIRECT_ENTRY, DIRECT_SOURCE),
                (CHUNKED_ENTRY, CHUNKED_SOURCE),
            ] {
                let ptx =
                    compile(source, nvrtc_compile_options(&dir)).unwrap_or_else(|e| panic!("{e}"));
                check_ptx(&ptx, entry).unwrap_or_else(|e| panic!("{e}"));
                let line = kernel_line(entry, source, &ptx).unwrap_or_else(|e| panic!("{e}"));
                println!("{line}");
            }
            println!("kernels total=2");
        });
    }

    // ART-20
    #[test]
    #[ignore = "requires a CUDA device"]
    fn ptx_pipelines_write_the_outputs_of_sq512() {
        within(SHAPE_LIMITS[0], || run_shape(0));
    }

    // ART-20
    #[test]
    #[ignore = "requires a CUDA device"]
    fn ptx_pipelines_write_the_outputs_of_sq2048() {
        within(SHAPE_LIMITS[1], || run_shape(1));
    }

    // ART-20
    #[test]
    #[ignore = "requires a CUDA device"]
    fn ptx_pipelines_write_the_outputs_of_sq4096() {
        within(SHAPE_LIMITS[2], || run_shape(2));
    }

    // ART-20
    #[test]
    #[ignore = "requires a CUDA device"]
    fn ptx_pipelines_write_the_outputs_of_rect4096x1024x4096() {
        within(SHAPE_LIMITS[3], || run_shape(3));
    }

    // ART-20
    #[test]
    #[ignore = "requires a CUDA device"]
    fn ptx_pipelines_write_the_outputs_of_odd37x41x53() {
        within(SHAPE_LIMITS[4], || run_shape(4));
    }
}
/// 書き出した出力を読み、詰め物を除いた M×N を CPU の参照と比べて行を出す。
/// - v1・v2: 長さの平方根に比例する許容（長さは詰め物の前の K）で判定する。T1 の件数は記録に残すだけ。
/// - int: f32 の参照との完全一致で判定する。
///
/// device にも NVRTC にも触れない。`#[ignore]` 付きの試験は出力のファイルを読む。
mod compare {
    use std::fmt;
    use std::io::Read as _;

    use fandhe_silicon_core::hash::sha256_bytes;
    use fandhe_silicon_core::parity::fallback_compare::{FallbackComparison, compare_bits_f32};
    use fandhe_silicon_core::parity::gemm_inputs::GemmGateRow;
    use fandhe_silicon_core::parity::special_values::{
        SpecialComparison, compare_f32_with_special_values,
    };
    use fandhe_silicon_core::parity::sqrt_len_compare::{
        SqrtLenComparison, compare_sqrt_len_abs_sum, reference_gemm_sums,
    };
    use fandhe_silicon_core::parity::tolerance::T1;

    use super::{
        CHUNKED_ENTRY, DIRECT_ENTRY, Kind, OUTPUT_DIR_ENV, PartError, SHAPES, V2_MIN_ROWS,
        check_output_dir, f32_from_le_bytes, f32_le_bytes, hex, inputs, output_dir_from_value,
        output_file_name, padded, unpad_f32,
    };

    /// 出力ファイルの読み取りの失敗。
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum ReadError {
        /// ファイルが無い。
        Missing,
        /// 通常のファイルでない。
        NotAFile,
        /// 大きさが期待と違う。
        LengthMismatch,
        /// 名前の拒否、または読み取りの失敗。
        Io,
    }

    impl fmt::Display for ReadError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(match self {
                Self::Missing => "output file is missing",
                Self::NotAFile => "output path is not a regular file",
                Self::LengthMismatch => "output file length mismatch",
                Self::Io => "output file read failed",
            })
        }
    }

    /// 比べの失敗。
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum CompareFailure {
        Read(ReadError),
        Part(PartError),
        /// 共通の比べの道具が失敗した（長さ違い・空）。
        Compare,
    }

    impl fmt::Display for CompareFailure {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                Self::Read(e) => e.fmt(f),
                Self::Part(e) => e.fmt(f),
                Self::Compare => f.write_str("comparison failed"),
            }
        }
    }

    impl From<ReadError> for CompareFailure {
        fn from(e: ReadError) -> Self {
            Self::Read(e)
        }
    }

    impl From<PartError> for CompareFailure {
        fn from(e: PartError) -> Self {
            Self::Part(e)
        }
    }

    /// `dir` の下の `name` を、大きさが `expected_bytes` のときだけ読む。
    /// 名前が空、または区切り・`..` を含むときは拒む。期待より多くは読まない。
    fn read_output(dir: &str, name: &str, expected_bytes: usize) -> Result<Vec<u8>, ReadError> {
        if name.is_empty() || name.contains(['/', '\\']) || name.contains("..") {
            return Err(ReadError::Io);
        }
        let path = std::path::Path::new(dir).join(name);
        let meta = std::fs::metadata(&path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                ReadError::Missing
            } else {
                ReadError::Io
            }
        })?;
        if !meta.is_file() {
            return Err(ReadError::NotAFile);
        }
        if usize::try_from(meta.len()).ok() != Some(expected_bytes) {
            return Err(ReadError::LengthMismatch);
        }
        let limit = u64::try_from(expected_bytes)
            .ok()
            .and_then(|n| n.checked_add(1))
            .ok_or(ReadError::Io)?;
        let file = std::fs::File::open(&path).map_err(|_| ReadError::Io)?;
        let mut bytes: Vec<u8> = Vec::new();
        bytes
            .try_reserve_exact(expected_bytes)
            .map_err(|_| ReadError::Io)?;
        file.take(limit)
            .read_to_end(&mut bytes)
            .map_err(|_| ReadError::Io)?;
        if bytes.len() != expected_bytes {
            return Err(ReadError::LengthMismatch);
        }
        Ok(bytes)
    }

    /// v1・v2 の 1 種類の参照（どれも M×N、行優先）。
    #[derive(Debug, Clone, PartialEq)]
    struct FloatReference {
        /// f32 で足した値（T1 の参照）。
        f32_values: Vec<f32>,
        /// f64 で足した値（許容の判定の参照）。
        f64_values: Vec<f64>,
        /// 出力ごとの Σ|a||b|。
        abs_sums: Vec<f64>,
    }

    /// 1 つの形の参照。
    struct ShapeReferences {
        v1: FloatReference,
        v2: FloatReference,
        int: Vec<f32>,
    }

    fn float_reference(
        a: &[f32],
        b: &[f32],
        m: usize,
        k: usize,
        n: usize,
    ) -> Result<FloatReference, PartError> {
        let (f32_values, f64_values, abs_sums) = reference_gemm_sums(a, b, m, k, n)
            .map_err(|_| PartError::Reference)?
            .into_parts();
        Ok(FloatReference {
            f32_values,
            f64_values,
            abs_sums,
        })
    }

    /// v1 の参照の先頭 5 行を、v2 の A の先頭 5 行から計算し直した値で差し替える。
    fn float_reference_v2_from_v1(
        v1: &FloatReference,
        a_v2_f32: &[f32],
        b_f32: &[f32],
        m: usize,
        k: usize,
        n: usize,
    ) -> Result<FloatReference, PartError> {
        if m < V2_MIN_ROWS {
            return Err(PartError::ShapeTooSmall);
        }
        let head_a = V2_MIN_ROWS.checked_mul(k).ok_or(PartError::SizeOverflow)?;
        let head_c = V2_MIN_ROWS.checked_mul(n).ok_or(PartError::SizeOverflow)?;
        if v1.f32_values.len() != m.checked_mul(n).ok_or(PartError::SizeOverflow)?
            || a_v2_f32.len() != m.checked_mul(k).ok_or(PartError::SizeOverflow)?
        {
            return Err(PartError::LengthMismatch);
        }
        let head = float_reference(&a_v2_f32[..head_a], b_f32, V2_MIN_ROWS, k, n)?;
        let mut out = v1.clone();
        out.f32_values[..head_c].copy_from_slice(&head.f32_values);
        out.f64_values[..head_c].copy_from_slice(&head.f64_values);
        out.abs_sums[..head_c].copy_from_slice(&head.abs_sums);
        Ok(out)
    }

    /// 詰めた M'×N' の出力のバイト列から左上の M×N を取り出す。
    fn actual_values(output_bytes: &[u8], m: usize, n: usize) -> Result<Vec<f32>, CompareFailure> {
        let padded_values = f32_from_le_bytes(output_bytes)?;
        Ok(unpad_f32(&padded_values, m, n)?)
    }

    /// v1・v2 の 1 本の出力の比べの結果。
    struct FloatComparison {
        /// 記録だけに使う。
        t1: SpecialComparison,
        /// 判定に使う。
        bound: SqrtLenComparison,
    }

    /// v1・v2 の出力を参照と比べる。`k` は詰め物の前の長さ。
    fn compare_output(
        reference: &FloatReference,
        output_bytes: &[u8],
        m: usize,
        k: usize,
        n: usize,
    ) -> Result<FloatComparison, CompareFailure> {
        let actual = actual_values(output_bytes, m, n)?;
        let t1 = compare_f32_with_special_values(&reference.f32_values, &actual, T1)
            .map_err(|_| CompareFailure::Compare)?;
        let bound =
            compare_sqrt_len_abs_sum(&reference.f64_values, &actual, &reference.abs_sums, k)
                .map_err(|_| CompareFailure::Compare)?;
        Ok(FloatComparison { t1, bound })
    }

    /// int の出力を参照と完全一致で比べる（零の符号は問わない）。
    fn compare_int_output(
        reference: &[f32],
        output_bytes: &[u8],
        m: usize,
        n: usize,
    ) -> Result<FallbackComparison, CompareFailure> {
        let actual = actual_values(output_bytes, m, n)?;
        compare_bits_f32(reference, &actual).map_err(|_| CompareFailure::Compare)
    }

    /// 比べの結果のラベル。
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Label {
        Ok,
        Ng,
    }

    impl Label {
        fn from_match(matched: bool) -> Self {
            if matched { Self::Ok } else { Self::Ng }
        }

        fn name(self) -> &'static str {
            match self {
                Self::Ok => "OK",
                Self::Ng => "NG",
            }
        }
    }

    /// v1・v2 の比べの行。`output_sha256` は M'×N' 全体のファイルのバイト列、`reference_sha256` は
    /// M×N の f32 の参照。`bound_max_at` は比が最大の要素の `行,列`。
    fn compare_line(
        shape: GemmGateRow,
        kind: Kind,
        entry: &str,
        cmp: &FloatComparison,
        reference: &FloatReference,
        output_bytes: &[u8],
    ) -> String {
        let (shape, k, n) = (shape.name(), shape.k(), shape.n());
        let max_at = match cmp.bound.max_ratio_at() {
            Some(i) if n > 0 => format!("{},{}", i / n, i % n),
            _ => "none".to_string(),
        };
        format!(
            "compare shape={shape} kind={} entry={entry} compared={} exceeded={} non_finite_mismatch={} t1_label={} bound=sqrt_len_abs_sum bound_k={k} bound_exceeded={} bound_non_finite_mismatch={} bound_max_ratio={:.6} bound_max_at={max_at} bound_label={} reference_sha256={} output_sha256={}",
            kind.name(),
            cmp.t1.compared(),
            cmp.t1.exceeded(),
            cmp.t1.non_finite_mismatch(),
            Label::from_match(cmp.t1.is_match()).name(),
            cmp.bound.exceeded(),
            cmp.bound.non_finite_mismatch(),
            cmp.bound.max_ratio(),
            Label::from_match(cmp.bound.is_match()).name(),
            hex(&sha256_bytes(&f32_le_bytes(&reference.f32_values))),
            hex(&sha256_bytes(output_bytes)),
        )
    }

    /// int の比べの行。sha256 の 2 欄は [`compare_line`] と同じ。
    fn int_compare_line(
        shape: &str,
        entry: &str,
        cmp: &FallbackComparison,
        reference: &[f32],
        output_bytes: &[u8],
    ) -> String {
        format!(
            "compare shape={shape} kind={} entry={entry} compared={} mismatched={} exact_label={} reference_sha256={} output_sha256={}",
            Kind::Int.name(),
            cmp.compared(),
            cmp.mismatched(),
            Label::from_match(cmp.is_match()).name(),
            hex(&sha256_bytes(&f32_le_bytes(reference))),
            hex(&sha256_bytes(output_bytes)),
        )
    }

    /// 形の v1・v2・int の参照（M×N）。v1 の参照は 1 回だけ作る。
    fn shape_references(shape_index: usize) -> Result<ShapeReferences, PartError> {
        let shape = *SHAPES.get(shape_index).ok_or(PartError::LengthMismatch)?;
        let (m, k, n) = (shape.m(), shape.k(), shape.n());
        let first = inputs(shape_index, Kind::V1)?;
        let v1 = float_reference(&first.a_f32, &first.b_f32, m, k, n)?;
        let second = inputs(shape_index, Kind::V2)?;
        let v2 = float_reference_v2_from_v1(&v1, &second.a_f32, &second.b_f32, m, k, n)?;
        let third = inputs(shape_index, Kind::Int)?;
        let int = float_reference(&third.a_f32, &third.b_f32, m, k, n)?.f32_values;
        Ok(ShapeReferences { v1, v2, int })
    }

    /// 1 つの形の v1・v2・int × 2 つの入口の出力を読んで比べ、(行, 判定のラベル) を
    /// v1・v2・int の順（各 direct・chunked）に返す。読み取りの失敗はその場で返す。
    fn compare_shape(
        shape_index: usize,
        dir: &str,
        refs: &ShapeReferences,
    ) -> Result<Vec<(String, Label)>, CompareFailure> {
        let shape = *SHAPES.get(shape_index).ok_or(PartError::LengthMismatch)?;
        let (m, k, n) = (shape.m(), shape.k(), shape.n());
        let c_bytes = padded(shape_index)?.c_bytes;
        let read = |kind: Kind, entry: &str| {
            read_output(dir, &output_file_name(shape.name(), kind, entry), c_bytes)
        };
        let mut rows = Vec::new();
        for (kind, reference) in [(Kind::V1, &refs.v1), (Kind::V2, &refs.v2)] {
            for entry in [DIRECT_ENTRY, CHUNKED_ENTRY] {
                let bytes = read(kind, entry)?;
                let cmp = compare_output(reference, &bytes, m, k, n)?;
                let line = compare_line(shape, kind, entry, &cmp, reference, &bytes);
                rows.push((line, Label::from_match(cmp.bound.is_match())));
            }
        }
        for entry in [DIRECT_ENTRY, CHUNKED_ENTRY] {
            let bytes = read(Kind::Int, entry)?;
            let cmp = compare_int_output(&refs.int, &bytes, m, n)?;
            let line = int_compare_line(shape.name(), entry, &cmp, &refs.int, &bytes);
            rows.push((line, Label::from_match(cmp.is_match())));
        }
        Ok(rows)
    }

    /// 出力先のファイルを読んで 1 つの形を比べる。全部の行を出してから、判定のラベルに `NG` が
    /// 1 つでもあれば失敗にする。
    fn run_compare(shape_index: usize) {
        let dir = output_dir_from_value(std::env::var_os(OUTPUT_DIR_ENV).as_deref())
            .unwrap_or_else(|e| panic!("{e}"));
        check_output_dir(&dir).unwrap_or_else(|e| panic!("{e}"));
        let refs = shape_references(shape_index).unwrap_or_else(|e| panic!("{e}"));
        let rows = compare_shape(shape_index, &dir, &refs).unwrap_or_else(|e| panic!("{e}"));
        for (line, _) in &rows {
            println!("{line}");
        }
        assert!(
            rows.iter().all(|(_, l)| *l == Label::Ok),
            "compare label NG"
        );
    }

    // ART-20
    #[test]
    #[ignore = "reads output files; run with --release"]
    fn written_outputs_of_sq512_match_the_reference() {
        run_compare(0);
    }

    // ART-20
    #[test]
    #[ignore = "reads output files; run with --release"]
    fn written_outputs_of_sq2048_match_the_reference() {
        run_compare(1);
    }

    // ART-20
    #[test]
    #[ignore = "reads output files; run with --release"]
    fn written_outputs_of_sq4096_match_the_reference() {
        run_compare(2);
    }

    // ART-20
    #[test]
    #[ignore = "reads output files; run with --release"]
    fn written_outputs_of_rect4096x1024x4096_match_the_reference() {
        run_compare(3);
    }

    // ART-20
    #[test]
    #[ignore = "reads output files; run with --release"]
    fn written_outputs_of_odd37x41x53_match_the_reference() {
        run_compare(4);
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::cuda_coopmat_device_tests::{reference, round_up_16};
        use fandhe_silicon_core::parity::binary16::{binary16_bits_to_f32, f32_to_binary16_bits};

        const ODD: usize = 4;

        /// 一時ディレクトリを作る。呼び出し側が消す。
        fn scratch_dir(tag: &str) -> std::path::PathBuf {
            let dir = std::env::temp_dir().join(format!(
                "fandhe-silicon-coopmat-compare-{tag}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ));
            std::fs::create_dir(&dir).unwrap();
            dir
        }

        /// M×N の値を M'×N' の左上へ置き、詰め物の位置を `fill` で埋めたバイト列にする。
        fn padded_bytes(values: &[f32], m: usize, n: usize, fill: f32) -> Vec<u8> {
            let (pm, pn) = (round_up_16(m).unwrap(), round_up_16(n).unwrap());
            let mut out = vec![fill; pm * pn];
            for r in 0..m {
                out[r * pn..r * pn + n].copy_from_slice(&values[r * n..(r + 1) * n]);
            }
            f32_le_bytes(&out)
        }

        /// 詰め物の前の (M, K, N)。
        fn odd_dims() -> (usize, usize, usize) {
            (SHAPES[ODD].m(), SHAPES[ODD].k(), SHAPES[ODD].n())
        }

        /// 有限な要素のうち、比 |f64(実測) − 参照| / 許容 が最大の (比, 添字) を試験の側で求める。
        fn largest_ratio(reference: &FloatReference, actual: &[f32], k: usize) -> (f64, usize) {
            let coefficient = 8.0 * (k as f64).sqrt() * 2f64.powi(-24);
            let mut best = (0.0f64, 0usize);
            for (i, &a) in actual.iter().enumerate() {
                let r = reference.f64_values[i];
                if r.is_finite() && a.is_finite() && reference.abs_sums[i] > 0.0 {
                    let ratio = (f64::from(a) - r).abs() / (coefficient * reference.abs_sums[i]);
                    if ratio > best.0 {
                        best = (ratio, i);
                    }
                }
            }
            best
        }

        #[test]
        fn compare_line_carries_counts_labels_and_the_two_sha256() {
            let (m, k, n) = odd_dims();
            let refs = shape_references(ODD).unwrap();
            let good = padded_bytes(&refs.v1.f32_values, m, n, 0.0);
            let cmp = compare_output(&refs.v1, &good, m, k, n).unwrap();
            let line = compare_line(SHAPES[ODD], Kind::V1, DIRECT_ENTRY, &cmp, &refs.v1, &good);
            let ref_hex = hex(&sha256_bytes(&f32_le_bytes(&refs.v1.f32_values)));
            let out_hex = hex(&sha256_bytes(&good));
            let (ratio, at) = largest_ratio(&refs.v1, &refs.v1.f32_values, 53);
            assert!(ratio > 0.0 && ratio < 1.0);
            let expected = format!(
                "compare shape=odd37x41x53 kind=v1 entry={DIRECT_ENTRY} compared={} exceeded=0 non_finite_mismatch=0 t1_label=OK bound=sqrt_len_abs_sum bound_k=53 bound_exceeded=0 bound_non_finite_mismatch=0 bound_max_ratio={ratio:.6} bound_max_at={},{} bound_label=OK reference_sha256={ref_hex} output_sha256={out_hex}",
                m * n,
                at / n,
                at % n,
            );
            assert_eq!(line, expected);
            for h in [&ref_hex, &out_hex] {
                assert_eq!(h.len(), 64);
                assert!(
                    h.bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                );
            }
            let mut bad_values = refs.v1.f32_values.clone();
            let finite = bad_values.iter().position(|v| v.is_finite()).unwrap();
            bad_values[finite] += 1.0e3;
            let bad = padded_bytes(&bad_values, m, n, 0.0);
            let cmp = compare_output(&refs.v1, &bad, m, k, n).unwrap();
            let line = compare_line(SHAPES[ODD], Kind::V1, CHUNKED_ENTRY, &cmp, &refs.v1, &bad);
            assert!(line.contains("exceeded=1 non_finite_mismatch=0 t1_label=NG "));
            assert!(line.contains("bound_exceeded=1 bound_non_finite_mismatch=0 "));
            assert!(line.contains("bound_label=NG "));
            assert!(line.contains(&format!("entry={CHUNKED_ENTRY} ")));
            assert!(line.contains(&hex(&sha256_bytes(&bad))));

            let int = padded_bytes(&refs.int, m, n, 0.0);
            let cmp = compare_int_output(&refs.int, &int, m, n).unwrap();
            let line = int_compare_line("odd37x41x53", DIRECT_ENTRY, &cmp, &refs.int, &int);
            let int_ref_hex = hex(&sha256_bytes(&f32_le_bytes(&refs.int)));
            assert_eq!(
                line,
                format!(
                    "compare shape=odd37x41x53 kind=int entry={DIRECT_ENTRY} compared={} mismatched=0 exact_label=OK reference_sha256={int_ref_hex} output_sha256={}",
                    m * n,
                    hex(&sha256_bytes(&int))
                )
            );
        }

        #[test]
        fn read_output_rejects_a_missing_file_a_directory_and_a_wrong_length() {
            let dir = scratch_dir("read");
            let text = dir.to_str().unwrap().to_string();
            std::fs::write(dir.join("ok.f32"), [7u8; 16]).unwrap();
            std::fs::write(dir.join("short.f32"), [7u8; 12]).unwrap();
            std::fs::write(dir.join("long.f32"), [7u8; 20]).unwrap();
            std::fs::write(dir.join("odd.f32"), [7u8; 18]).unwrap();
            std::fs::create_dir(dir.join("sub")).unwrap();
            assert_eq!(read_output(&text, "ok.f32", 16), Ok(vec![7u8; 16]));
            assert_eq!(read_output(&text, "none.f32", 16), Err(ReadError::Missing));
            assert_eq!(read_output(&text, "sub", 16), Err(ReadError::NotAFile));
            for name in ["short.f32", "long.f32", "odd.f32"] {
                assert_eq!(
                    read_output(&text, name, 16),
                    Err(ReadError::LengthMismatch),
                    "{name}"
                );
            }
            for name in ["../x", "a/b", "", "a\\b"] {
                assert_eq!(read_output(&text, name, 16), Err(ReadError::Io), "{name:?}");
            }
            std::fs::remove_dir_all(&dir).unwrap();
        }

        #[test]
        fn padded_output_matches_the_reference_and_one_element_off_is_ng() {
            let (m, k, n) = odd_dims();
            let refs = shape_references(ODD).unwrap();
            for reference in [&refs.v1, &refs.v2] {
                let values = &reference.f32_values;
                for fill in [f32::NAN, 1.0e30] {
                    let ok = padded_bytes(values, m, n, fill);
                    let cmp = compare_output(reference, &ok, m, k, n).unwrap();
                    assert_eq!(cmp.bound.compared(), m * n);
                    assert!(cmp.t1.is_match() && cmp.bound.is_match());
                }

                let finite = values.iter().position(|v| v.is_finite()).unwrap();
                let mut off = values.clone();
                off[finite] += 1.0e3;
                let bytes = padded_bytes(&off, m, n, 0.0);
                let cmp = compare_output(reference, &bytes, m, k, n).unwrap();
                assert_eq!((cmp.t1.exceeded(), cmp.bound.exceeded()), (1, 1));

                let mut nan = values.clone();
                nan[finite] = f32::NAN;
                let bytes = padded_bytes(&nan, m, n, 0.0);
                let cmp = compare_output(reference, &bytes, m, k, n).unwrap();
                assert_eq!(cmp.t1.non_finite_mismatch(), 1);
                assert_eq!(cmp.bound.non_finite_mismatch(), 1);
            }
            assert_eq!(
                compare_output(&refs.v1, &[0u8; 6], m, k, n).map(|_| ()),
                Err(CompareFailure::Part(PartError::InvalidBytes))
            );
            assert_eq!(
                compare_output(&refs.v1, &[0u8; 8], m, k, n).map(|_| ()),
                Err(CompareFailure::Part(PartError::LengthMismatch))
            );
        }

        #[test]
        fn v2_float_reference_matches_a_full_recompute() {
            let (m, k, n) = odd_dims();
            let refs = shape_references(ODD).unwrap();
            let v2 = inputs(ODD, Kind::V2).unwrap();
            let full = float_reference(&v2.a_f32, &v2.b_f32, m, k, n).unwrap();
            let bits32 = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
            let bits64 = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
            assert_eq!(bits32(&refs.v2.f32_values), bits32(&full.f32_values));
            assert_eq!(bits64(&refs.v2.f64_values), bits64(&full.f64_values));
            assert_eq!(bits64(&refs.v2.abs_sums), bits64(&full.abs_sums));
            assert_eq!(
                bits32(&refs.v2.f32_values),
                bits32(&reference(ODD, Kind::V2).unwrap())
            );
            assert!(refs.v2.f64_values[..n].iter().all(|v| v.is_nan()));
        }

        /// 1 つの形の 6 本の出力を `dir` に書く。
        fn write_shape(dir: &std::path::Path, refs: &ShapeReferences) {
            let (m, _, n) = odd_dims();
            for (kind, values) in [
                (Kind::V1, &refs.v1.f32_values),
                (Kind::V2, &refs.v2.f32_values),
                (Kind::Int, &refs.int),
            ] {
                for entry in [DIRECT_ENTRY, CHUNKED_ENTRY] {
                    write_values(dir, kind, entry, &padded_bytes(values, m, n, 0.0));
                }
            }
        }

        fn write_values(dir: &std::path::Path, kind: Kind, entry: &str, bytes: &[u8]) {
            let name = output_file_name("odd37x41x53", kind, entry);
            std::fs::write(dir.join(name), bytes).unwrap();
        }

        fn labels(rows: &[(String, Label)]) -> Vec<Label> {
            rows.iter().map(|(_, l)| *l).collect()
        }

        #[test]
        fn shape_compare_writes_six_rows_and_fails_on_a_missing_file() {
            let (m, _, n) = odd_dims();
            let refs = shape_references(ODD).unwrap();
            let dir = scratch_dir("shape");
            let text = dir.to_str().unwrap().to_string();
            write_shape(&dir, &refs);
            let rows = compare_shape(ODD, &text, &refs).unwrap();
            assert_eq!(labels(&rows), [Label::Ok; 6]);
            let order = [
                ("v1", DIRECT_ENTRY),
                ("v1", CHUNKED_ENTRY),
                ("v2", DIRECT_ENTRY),
                ("v2", CHUNKED_ENTRY),
                ("int", DIRECT_ENTRY),
                ("int", CHUNKED_ENTRY),
            ];
            for ((line, _), (kind, entry)) in rows.iter().zip(order) {
                assert!(
                    line.contains(&format!("kind={kind} entry={entry} ")),
                    "{line}"
                );
            }

            let mut off = refs.v2.f32_values.clone();
            let finite = off.iter().position(|v| v.is_finite()).unwrap();
            off[finite] += 1.0e3;
            let bytes = padded_bytes(&off, m, n, 0.0);
            write_values(&dir, Kind::V2, CHUNKED_ENTRY, &bytes);
            let rows = compare_shape(ODD, &text, &refs).unwrap();
            use Label::{Ng, Ok as Good};
            assert_eq!(labels(&rows), [Good, Good, Good, Ng, Good, Good]);

            let mut int_off = refs.int.clone();
            int_off[0] += 1.0;
            let bytes = padded_bytes(&int_off, m, n, 0.0);
            write_values(&dir, Kind::Int, CHUNKED_ENTRY, &bytes);
            let rows = compare_shape(ODD, &text, &refs).unwrap();
            assert_eq!(labels(&rows), [Good, Good, Good, Ng, Good, Ng]);

            std::fs::remove_file(dir.join(output_file_name(
                "odd37x41x53",
                Kind::Int,
                CHUNKED_ENTRY,
            )))
            .unwrap();
            assert_eq!(
                compare_shape(ODD, &text, &refs).map(|_| ()),
                Err(CompareFailure::Read(ReadError::Missing))
            );
            std::fs::remove_dir_all(&dir).unwrap();
        }

        /// 許容の内側で最も参照から離れる f32 と、その 1 つ外側の f32。長さは詰め物の前の 53。
        #[test]
        fn one_element_just_inside_the_bound_is_ok_and_just_outside_is_ng() {
            let (m, _, n) = odd_dims();
            let refs = shape_references(ODD).unwrap();
            let dir = scratch_dir("edge");
            let text = dir.to_str().unwrap().to_string();
            write_shape(&dir, &refs);
            for (kind, reference) in [(Kind::V1, &refs.v1), (Kind::V2, &refs.v2)] {
                // v2 の先頭 5 行は有限でない値と零なので、行 5 以降の要素を使う。
                let i = 5 * n + 1;
                let r = reference.f64_values[i];
                let tolerance = 8.0 * 53f64.sqrt() * 2f64.powi(-24) * reference.abs_sums[i];
                let mut inside = (r + tolerance) as f32;
                if f64::from(inside) - r > tolerance {
                    inside = inside.next_down();
                }
                let outside = inside.next_up();
                assert!(f64::from(inside) - r <= tolerance);
                assert!(f64::from(outside) - r > tolerance);
                // 詰め物の後の長さ 64 の許容なら外側も通る値であること。
                assert!(f64::from(outside) - r <= tolerance * (64f64 / 53.0).sqrt());
                for (value, expected) in [(inside, "bound_label=OK"), (outside, "bound_label=NG")] {
                    let mut values = reference.f32_values.clone();
                    values[i] = value;
                    let bytes = padded_bytes(&values, m, n, 0.0);
                    write_values(&dir, kind, DIRECT_ENTRY, &bytes);
                    let rows = compare_shape(ODD, &text, &refs).unwrap();
                    let row = if kind == Kind::V1 { 0 } else { 2 };
                    assert!(rows[row].0.contains(expected), "{}", rows[row].0);
                    assert_eq!(rows[row].1 == Label::Ok, value == inside);
                }
                let bytes = padded_bytes(&reference.f32_values, m, n, 0.0);
                write_values(&dir, kind, DIRECT_ENTRY, &bytes);
            }
            std::fs::remove_dir_all(&dir).unwrap();
        }

        /// 行の判定は許容のラベルで決め、T1 のラベルでは決めない。
        #[test]
        fn row_label_follows_the_bound_and_not_t1() {
            let mut refs = shape_references(ODD).unwrap();
            let dir = scratch_dir("t1");
            let text = dir.to_str().unwrap().to_string();
            write_shape(&dir, &refs);
            // T1 の参照だけをずらすと、T1 は NG、許容は OK。
            refs.v1.f32_values[0] += 1.0;
            let rows = compare_shape(ODD, &text, &refs).unwrap();
            assert!(rows[0].0.contains(" t1_label=NG "), "{}", rows[0].0);
            assert!(rows[0].0.contains(" bound_label=OK "), "{}", rows[0].0);
            assert_eq!(rows[0].1, Label::Ok);
            // 許容の参照だけをずらすと、T1 は OK、行は NG。
            refs.v1.f32_values[0] -= 1.0;
            refs.v1.f64_values[0] += 1.0;
            let rows = compare_shape(ODD, &text, &refs).unwrap();
            assert!(rows[0].0.contains(" t1_label=OK "), "{}", rows[0].0);
            assert!(rows[0].0.contains(" bound_label=NG "), "{}", rows[0].0);
            assert_eq!(rows[0].1, Label::Ng);
            std::fs::remove_dir_all(&dir).unwrap();
        }

        /// device を使わない陰性の確かめ。CPU の値から 1 項だけ引いた出力は NG。
        #[test]
        fn cpu_value_with_one_term_removed_is_ng() {
            let (m, k, n) = odd_dims();
            let refs = shape_references(ODD).unwrap();
            let inp = inputs(ODD, Kind::V1).unwrap();
            let term = |p: usize| inp.a_f32[p] * inp.b_f32[p * n];
            let largest = (0..k)
                .max_by(|&x, &y| term(x).abs().total_cmp(&term(y).abs()))
                .unwrap();
            let mut values = refs.v1.f32_values.clone();
            values[0] -= term(largest);
            let bytes = padded_bytes(&values, m, n, 0.0);
            let cmp = compare_output(&refs.v1, &bytes, m, k, n).unwrap();
            assert_eq!(cmp.bound.exceeded(), 1);
            assert_eq!(cmp.bound.max_ratio_at(), Some(0));
        }

        /// int の入力で、項の足し忘れ・f16 の足し込み・最下位の 1 つのずれがどれも NG になる。
        #[test]
        fn int_comparison_rejects_a_dropped_term_f16_accumulation_and_one_ulp() {
            let (m, k, n) = odd_dims();
            let refs = shape_references(ODD).unwrap();
            let inp = inputs(ODD, Kind::Int).unwrap();
            let mismatched = |values: &[f32]| {
                let bytes = padded_bytes(values, m, n, 0.0);
                compare_int_output(&refs.int, &bytes, m, n)
                    .unwrap()
                    .mismatched()
            };
            // 比べの参照は、int の入力の積和そのもの。
            let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
            assert_eq!(bits(&refs.int), bits(&reference(ODD, Kind::Int).unwrap()));
            assert_eq!(mismatched(&refs.int), 0);

            // 真ん中の 1 項を全要素で引く。0 の項が無いので全部変わる。
            let dropped: Vec<f32> = (0..m * n)
                .map(|c| {
                    let p = k / 2;
                    refs.int[c] - inp.a_f32[c / n * k + p] * inp.b_f32[p * n + c % n]
                })
                .collect();
            assert_eq!(mismatched(&dropped), m * n);

            // 足し込みを 1 項ごとに binary16 へ丸める。
            let to_f16 = |x: f32| binary16_bits_to_f32(f32_to_binary16_bits(x));
            let narrow: Vec<f32> = (0..m * n)
                .map(|c| {
                    (0..k).fold(0.0f32, |acc, p| {
                        to_f16(acc + inp.a_f32[c / n * k + p] * inp.b_f32[p * n + c % n])
                    })
                })
                .collect();
            assert!(mismatched(&narrow) > m * n / 2);

            let mut one_ulp = refs.int.clone();
            one_ulp[0] = one_ulp[0].next_up();
            assert_eq!(mismatched(&one_ulp), 1);
        }
    }
}
