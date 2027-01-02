//! 数学モード `Safe` の MSL で作った 3 演算の 17 ケースと、事前にコンパイルした成果物との出力の一致の device の要る試験と、その純粋な部品（TASK-486 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。このファイルの MSL の 3 つのカーネルを `MslWithOptions`
//! （`MslMathMode::Safe`）で作ったパイプラインに 17 ケースの入力（`parity::case_inputs`）を流し、CPU の参照と比べる。
//! さらに、同じソースから事前にコンパイルした成果物で作ったパイプラインの出力と、出力のバイト列を 17 ケースすべてで比べる。
//! 起動の形・宣言と定数のバイト列・バイト列の変換・Top-k の取り出し・出力の行の組み立ては、どの OS でも流れる純粋な部分である。
//! device の部分は macOS で `native-blocking-wait` を有効にしたビルドの `device` module にあり、`#[ignore]` 付きである。
//! 成果物の経路を使う 2 本は、feature `artifact-inspection` のビルドにだけ入る。
//! 1 回の投入の完了は 60 秒まで、各試験の本体は 600 秒まで待つ。エラーは固定の英語の文言で、値・パスを含めない。

use std::fmt;

use fandhe_silicon_core::execution::{DType, OperandSpec};
use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::parity::case_inputs::{CaseInput, CaseOutput};
use fandhe_silicon_core::parity::topk::TopKEntry;

/// GEMM の入口名。
const GEMM_ENTRY: &str = "gemm_f32";
/// Relu の入口名。
const RELU_ENTRY: &str = "relu_f32";
/// 部分 Top-k の入口名。
const TOPK_ENTRY: &str = "topk_f32";

/// GEMM の threadgroup の一辺。
const GEMM_TILE: u32 = 8;
/// Relu の threadgroup のスレッド数。
const RELU_THREADS: u32 = 64;

/// 宣言の alignment（f32・u32 の幅）。
const ALIGNMENT: u32 = 4;

/// 行列積。各要素は 0 から `k` の昇順に `fma` で積む。
const GEMM_MSL: &str = "#include <metal_stdlib>\n\
        using namespace metal;\n\
        struct GemmDims { uint m; uint k; uint n; };\n\
        kernel void gemm_f32(device const float* a [[buffer(0)]],\n\
        device const float* b [[buffer(1)]],\n\
        device float* c [[buffer(2)]],\n\
        constant GemmDims& dims [[buffer(3)]],\n\
        uint2 gid [[thread_position_in_grid]]) {\n\
        uint col = gid.x;\n\
        uint row = gid.y;\n\
        if (row >= dims.m || col >= dims.n) { return; }\n\
        float acc = 0.0f;\n\
        for (uint i = 0; i < dims.k; i++) {\n\
        acc = fma(a[row * dims.k + i], b[i * dims.n + col], acc);\n\
        }\n\
        c[row * dims.n + col] = acc;\n\
        }\n";

/// ReLU。`x > 0` ならそのまま、そうでなければ 0。
const RELU_MSL: &str = "#include <metal_stdlib>\n\
        using namespace metal;\n\
        kernel void relu_f32(device const float* x [[buffer(0)]],\n\
        device float* y [[buffer(1)]],\n\
        constant uint& len [[buffer(2)]],\n\
        uint gid [[thread_position_in_grid]]) {\n\
        if (gid >= len) { return; }\n\
        y[gid] = x[gid] > 0.0f ? x[gid] : 0.0f;\n\
        }\n";

/// 部分 Top-k。スレッド 0 だけが選ぶ。有限でないスコアは外し、f32 の全順序の降順（同点は添字の昇順）で
/// 先頭 `min(k, 有限の件数)` 件と件数を書く。
const TOPK_MSL: &str = "#include <metal_stdlib>\n\
        using namespace metal;\n\
        struct TopkParams { uint len; uint k; };\n\
        static int order_key(float s) {\n\
        int v = as_type<int>(s);\n\
        if (v < 0) { v ^= 0x7fffffff; }\n\
        return v;\n\
        }\n\
        kernel void topk_f32(device const float* scores [[buffer(0)]],\n\
        device uint* out_slots [[buffer(1)]],\n\
        device float* out_scores [[buffer(2)]],\n\
        device uint* out_count [[buffer(3)]],\n\
        constant TopkParams& params [[buffer(4)]],\n\
        uint gid [[thread_position_in_grid]]) {\n\
        if (gid != 0) { return; }\n\
        uint finite = 0;\n\
        for (uint i = 0; i < params.len; i++) {\n\
        if (isfinite(scores[i])) { finite++; }\n\
        }\n\
        uint want = min(params.k, finite);\n\
        int prev_key = 0;\n\
        uint prev_idx = 0;\n\
        for (uint r = 0; r < want; r++) {\n\
        bool found = false;\n\
        int best_key = 0;\n\
        uint best_idx = 0;\n\
        for (uint i = 0; i < params.len; i++) {\n\
        float s = scores[i];\n\
        if (!isfinite(s)) { continue; }\n\
        int key = order_key(s);\n\
        if (r > 0 && !(key < prev_key || (key == prev_key && i > prev_idx))) { continue; }\n\
        if (!found || key > best_key) {\n\
        found = true;\n\
        best_key = key;\n\
        best_idx = i;\n\
        }\n\
        }\n\
        out_slots[r] = best_idx;\n\
        out_scores[r] = scores[best_idx];\n\
        prev_key = best_key;\n\
        prev_idx = best_idx;\n\
        }\n\
        out_count[0] = want;\n\
        }\n";

/// 部品の失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PartError {
    /// 要素数・添字が各型に収まらない。
    SizeOverflow,
    /// 列の長さが期待と違う。
    LengthMismatch,
    /// バイト列の長さが 4 の倍数でない。
    InvalidBytes,
    /// 取り出す件数が枠の長さを超える。
    CountOutOfRange,
}

impl fmt::Display for PartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            Self::SizeOverflow => "size exceeds the supported range",
            Self::LengthMismatch => "sequence length does not match",
            Self::InvalidBytes => "byte length is not a multiple of four",
            Self::CountOutOfRange => "count exceeds the number of slots",
        };
        f.write_str(msg)
    }
}

/// 3 つのカーネル。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kernel {
    Gemm,
    Relu,
    Topk,
}

impl Kernel {
    /// カーネルの MSL のソース。
    pub(crate) fn source(self) -> &'static str {
        match self {
            Self::Gemm => GEMM_MSL,
            Self::Relu => RELU_MSL,
            Self::Topk => TOPK_MSL,
        }
    }

    /// カーネルの入口名。
    pub(crate) fn entry(self) -> &'static str {
        match self {
            Self::Gemm => GEMM_ENTRY,
            Self::Relu => RELU_ENTRY,
            Self::Topk => TOPK_ENTRY,
        }
    }
}

/// 1 回の起動の形。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Launch {
    pub(crate) groups: [u32; 3],
    pub(crate) threads: [u32; 3],
}

fn to_u32(x: usize) -> Result<u32, PartError> {
    u32::try_from(x).map_err(|_| PartError::SizeOverflow)
}

fn to_u64(x: usize) -> Result<u64, PartError> {
    u64::try_from(x).map_err(|_| PartError::SizeOverflow)
}

fn to_i64(x: usize) -> Result<i64, PartError> {
    i64::try_from(x).map_err(|_| PartError::SizeOverflow)
}

/// `len` を `tile` ごとに覆う threadgroup の数。
fn groups_for(len: usize, tile: u32) -> Result<u32, PartError> {
    Ok(to_u32(len)?.div_ceil(tile))
}

/// GEMM の起動の形。x が列（`n`）、y が行（`m`）で、threadgroup は `GEMM_TILE`×`GEMM_TILE`。
fn gemm_launch(m: usize, n: usize) -> Result<Launch, PartError> {
    Ok(Launch {
        groups: [groups_for(n, GEMM_TILE)?, groups_for(m, GEMM_TILE)?, 1],
        threads: [GEMM_TILE, GEMM_TILE, 1],
    })
}

/// Relu の起動の形。
fn relu_launch(len: usize) -> Result<Launch, PartError> {
    Ok(Launch {
        groups: [groups_for(len, RELU_THREADS)?, 1, 1],
        threads: [RELU_THREADS, 1, 1],
    })
}

/// 部分 Top-k の起動の形（1 threadgroup・1 スレッド）。
fn topk_launch() -> Launch {
    Launch {
        groups: [1, 1, 1],
        threads: [1, 1, 1],
    }
}

pub(crate) fn f32_ne_bytes(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_ne_bytes()).collect()
}

fn u32_ne_bytes(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_ne_bytes()).collect()
}

pub(crate) fn f32_from_ne_bytes(bytes: &[u8]) -> Result<Vec<f32>, PartError> {
    let (words, rest) = bytes.as_chunks::<4>();
    if !rest.is_empty() {
        return Err(PartError::InvalidBytes);
    }
    Ok(words.iter().map(|w| f32::from_ne_bytes(*w)).collect())
}

pub(crate) fn u32_from_ne_bytes(bytes: &[u8]) -> Result<Vec<u32>, PartError> {
    let (words, rest) = bytes.as_chunks::<4>();
    if !rest.is_empty() {
        return Err(PartError::InvalidBytes);
    }
    Ok(words.iter().map(|w| u32::from_ne_bytes(*w)).collect())
}

/// 部分 Top-k の出力の枠から、先頭 `count` 件だけを取り出す。件数の後ろの枠は読まない。
fn topk_entries(slots: &[u32], scores: &[f32], count: usize) -> Result<Vec<TopKEntry>, PartError> {
    if slots.len() != scores.len() {
        return Err(PartError::LengthMismatch);
    }
    if count > slots.len() {
        return Err(PartError::CountOutOfRange);
    }
    Ok(slots[..count]
        .iter()
        .zip(&scores[..count])
        .map(|(&slot, &score)| TopKEntry::new(slot, score))
        .collect())
}

/// 宣言 1 件分の値（`OperandSpec` の借用の元）。
#[derive(Debug, Clone, PartialEq, Eq)]
struct Operand {
    slot: u32,
    dtype: DType,
    shape: Vec<u64>,
    stride: Vec<i64>,
}

impl Operand {
    fn new(slot: u32, dtype: DType, shape: &[usize], stride: &[usize]) -> Result<Self, PartError> {
        Ok(Self {
            slot,
            dtype,
            shape: shape.iter().map(|&s| to_u64(s)).collect::<Result<_, _>>()?,
            stride: stride
                .iter()
                .map(|&s| to_i64(s))
                .collect::<Result<_, _>>()?,
        })
    }

    fn spec(&self) -> OperandSpec<'_> {
        OperandSpec {
            slot: self.slot,
            dtype: self.dtype,
            shape: &self.shape,
            stride: &self.stride,
            alignment: ALIGNMENT,
        }
    }
}

/// 1 ケースを流すのに要る、カーネル・起動の形・宣言・定数のバイト列。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Plan {
    pub(crate) kernel: Kernel,
    pub(crate) launch: Launch,
    /// 宣言。バッファの slot の後ろに定数の slot が続く。
    operands: Vec<Operand>,
    /// 定数の slot。
    pub(crate) const_slot: u32,
    /// 定数のバイト列（native endian の u32 の並び）。
    pub(crate) const_bytes: Vec<u8>,
}

impl Plan {
    /// 宣言の slot の並び。`BindingLayout` はこの並びそのものを使う。
    pub(crate) fn layout(&self) -> Vec<u32> {
        self.operands.iter().map(|o| o.slot).collect()
    }

    /// `OperandSpec` の並び。
    pub(crate) fn specs(&self) -> Vec<OperandSpec<'_>> {
        self.operands.iter().map(Operand::spec).collect()
    }
}

/// ケースの入力から、流し方の組を作る。
pub(crate) fn plan(input: &CaseInput) -> Result<Plan, PartError> {
    match input {
        CaseInput::Gemm(g) => {
            let (m, k, n) = (g.m(), g.k(), g.n());
            Ok(Plan {
                kernel: Kernel::Gemm,
                launch: gemm_launch(m, n)?,
                operands: vec![
                    Operand::new(0, DType::F32, &[m, k], &[k, 1])?,
                    Operand::new(1, DType::F32, &[k, n], &[n, 1])?,
                    Operand::new(2, DType::F32, &[m, n], &[n, 1])?,
                    Operand::new(3, DType::U32, &[3], &[1])?,
                ],
                const_slot: 3,
                const_bytes: u32_ne_bytes(&[to_u32(m)?, to_u32(k)?, to_u32(n)?]),
            })
        }
        CaseInput::Relu(values) => {
            let len = values.len();
            Ok(Plan {
                kernel: Kernel::Relu,
                launch: relu_launch(len)?,
                operands: vec![
                    Operand::new(0, DType::F32, &[len], &[1])?,
                    Operand::new(1, DType::F32, &[len], &[1])?,
                    Operand::new(2, DType::U32, &[1], &[1])?,
                ],
                const_slot: 2,
                const_bytes: u32_ne_bytes(&[to_u32(len)?]),
            })
        }
        CaseInput::TopK { scores, k } => {
            let (len, k) = (scores.len(), *k);
            Ok(Plan {
                kernel: Kernel::Topk,
                launch: topk_launch(),
                operands: vec![
                    Operand::new(0, DType::F32, &[len], &[1])?,
                    Operand::new(1, DType::U32, &[k], &[1])?,
                    Operand::new(2, DType::F32, &[k], &[1])?,
                    Operand::new(3, DType::U32, &[1], &[1])?,
                    Operand::new(4, DType::U32, &[2], &[1])?,
                ],
                const_slot: 4,
                const_bytes: u32_ne_bytes(&[to_u32(len)?, to_u32(k)?]),
            })
        }
    }
}

/// 出力のバイト列。f32 の列は各要素の little endian の 4 バイト、Top-k は 1 件ごとにスロットとスコアのビット列の
/// little endian の 4 バイトずつ。
pub(crate) fn output_bytes(output: &CaseOutput) -> Vec<u8> {
    match output {
        CaseOutput::F32(values) => values.iter().flat_map(|v| v.to_le_bytes()).collect(),
        CaseOutput::TopK(entries) => entries
            .iter()
            .flat_map(|e| {
                let mut b = [0u8; 8];
                b[..4].copy_from_slice(&e.slot().to_le_bytes());
                b[4..].copy_from_slice(&e.score_bits().to_le_bytes());
                b
            })
            .collect(),
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 1 ケースの出力の行。ケースの名前、要素数、出力のバイト列の sha256 と、バイト列そのものの 16 進。
fn output_line(case: &str, output: &CaseOutput) -> String {
    let bytes = output_bytes(output);
    format!(
        "output case={case} len={} sha256={} bytes={}",
        output.len(),
        hex(&sha256_bytes(&bytes)),
        hex(&bytes)
    )
}

/// 2 つの経路の出力のバイト列が同じかどうかを、1 ケースごとに出す行。
fn identical_line(case: &str, sha256_hex: &str, same: bool) -> String {
    format!("identical case={case} sha256={sha256_hex} same={same}")
}

/// 条件を満たしたケースの数の行。
fn matched_line(matched: usize, total: usize) -> String {
    format!("cases matched={matched}/{total}")
}

/// 宣言のバッファ 1 要素のバイト数（f32・u32）。
pub(crate) const ELEMENT_BYTES: u64 = 4;

/// 宣言のうち定数の slot を除いたバッファのバイト数の合計。積と和があふれたら `SizeOverflow`。
pub(crate) fn declared_buffer_bytes(plan: &Plan) -> Result<u64, PartError> {
    let mut total: u64 = 0;
    for operand in plan.operands.iter().filter(|o| o.slot != plan.const_slot) {
        let elements = operand
            .shape
            .iter()
            .try_fold(1u64, |acc, &d| acc.checked_mul(d))
            .ok_or(PartError::SizeOverflow)?;
        let bytes = elements
            .checked_mul(ELEMENT_BYTES)
            .ok_or(PartError::SizeOverflow)?;
        total = total.checked_add(bytes).ok_or(PartError::SizeOverflow)?;
    }
    Ok(total)
}

/// 参照と実測の誤差の集計。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ErrorStats {
    /// 比べた組の数。
    pub(crate) compared: usize,
    /// ビット列が食い違った組の数。
    pub(crate) bit_mismatch: usize,
    /// 有限どうしの組の絶対誤差の最大。
    pub(crate) max_abs: f64,
    /// 有限どうしの組の相対誤差の最大。参照が 0 で絶対誤差が正なら無限大。
    pub(crate) max_rel: f64,
}

/// 食い違った組が有限どうしなら、絶対誤差と相対誤差の最大を更新する。
fn update_finite_errors(stats: &mut ErrorStats, reference: f32, actual: f32) {
    if !(reference.is_finite() && actual.is_finite()) {
        return;
    }
    let (r, a) = (f64::from(reference), f64::from(actual));
    let abs = (a - r).abs();
    let rel = if r != 0.0 {
        abs / r.abs()
    } else if abs > 0.0 {
        f64::INFINITY
    } else {
        0.0
    };
    stats.max_abs = stats.max_abs.max(abs);
    stats.max_rel = stats.max_rel.max(rel);
}

/// 同じ型の 2 つの出力を組ごとに比べて集計する。長さまたは型が違えば `LengthMismatch`。
/// f32 は両方 NaN なら payload を問わず食い違いに数えない。Top-k はスロットとスコアのビット列で比べる。
pub(crate) fn error_stats(
    reference: &CaseOutput,
    actual: &CaseOutput,
) -> Result<ErrorStats, PartError> {
    let mut stats = ErrorStats {
        compared: 0,
        bit_mismatch: 0,
        max_abs: 0.0,
        max_rel: 0.0,
    };
    match (reference, actual) {
        (CaseOutput::F32(r), CaseOutput::F32(a)) => {
            if r.len() != a.len() {
                return Err(PartError::LengthMismatch);
            }
            for (&rv, &av) in r.iter().zip(a) {
                stats.compared += 1;
                if rv.to_bits() == av.to_bits() || (rv.is_nan() && av.is_nan()) {
                    continue;
                }
                stats.bit_mismatch += 1;
                update_finite_errors(&mut stats, rv, av);
            }
        }
        (CaseOutput::TopK(r), CaseOutput::TopK(a)) => {
            if r.len() != a.len() {
                return Err(PartError::LengthMismatch);
            }
            for (re, ae) in r.iter().zip(a) {
                stats.compared += 1;
                if re.slot() == ae.slot() && re.score_bits() == ae.score_bits() {
                    continue;
                }
                stats.bit_mismatch += 1;
                update_finite_errors(&mut stats, re.score(), ae.score());
            }
        }
        _ => return Err(PartError::LengthMismatch),
    }
    Ok(stats)
}

/// 追加の Top-k の入力を、-0.0 のビットを保ったまま流す入力へ写す。
pub(crate) fn additional_case_input(
    input: &fandhe_silicon_core::parity::topk_inputs::TopKInput,
) -> CaseInput {
    CaseInput::TopK {
        scores: input.scores().to_vec(),
        k: input.k(),
    }
}

/// 1 ケースの誤差の行。
pub(crate) fn errors_line(case: &str, stats: &ErrorStats) -> String {
    format!(
        "errors case={case} compared={} bit_mismatch={} max_abs={:e} max_rel={:e}",
        stats.compared, stats.bit_mismatch, stats.max_abs, stats.max_rel
    )
}

/// 1 ケースの確保のバイト数の行。
pub(crate) fn alloc_line(case: &str, bytes: u64) -> String {
    format!("alloc case={case} bytes={bytes}")
}

/// 確保のバイト数の最大の行。
pub(crate) fn max_alloc_line(bytes: u64) -> String {
    format!("alloc max_bytes={bytes}")
}

#[cfg(test)]
mod pure_tests {
    use fandhe_silicon_core::execution::DType;
    use fandhe_silicon_core::parity::case_inputs::{
        CaseId, CaseInput, CaseOutput, total_output_len,
    };
    use fandhe_silicon_core::parity::topk::TopKEntry;

    use super::{
        ALIGNMENT, GEMM_ENTRY, GEMM_MSL, GEMM_TILE, Kernel, Launch, PartError, RELU_ENTRY,
        RELU_MSL, RELU_THREADS, TOPK_ENTRY, TOPK_MSL, f32_from_ne_bytes, f32_ne_bytes, gemm_launch,
        hex, identical_line, matched_line, output_bytes, output_line, plan, relu_launch,
        topk_entries, topk_launch, u32_from_ne_bytes, u32_ne_bytes,
    };

    #[test]
    fn the_17_cases_are_14_gemm_1_relu_and_2_topk_with_3096_outputs() {
        let (mut gemm, mut relu, mut topk) = (0, 0, 0);
        for id in CaseId::ALL {
            match id.input().expect("input") {
                CaseInput::Gemm(_) => gemm += 1,
                CaseInput::Relu(_) => relu += 1,
                CaseInput::TopK { .. } => topk += 1,
            }
        }
        assert_eq!((gemm, relu, topk), (14, 1, 2));
        assert_eq!(total_output_len(), Ok(3096));
    }

    #[test]
    fn gemm_launch_covers_each_case_with_8x8_threadgroups() {
        let mut shapes: Vec<[u32; 3]> = Vec::new();
        for id in CaseId::ALL {
            let CaseInput::Gemm(g) = id.input().expect("input") else {
                continue;
            };
            let launch = gemm_launch(g.m(), g.n()).expect("launch");
            assert_eq!(launch.threads, [GEMM_TILE, GEMM_TILE, 1]);
            let [x, y, z] = launch.groups;
            assert_eq!(z, 1);
            assert!(x as usize * GEMM_TILE as usize >= g.n());
            assert!((x as usize - 1) * (GEMM_TILE as usize) < g.n());
            assert!(y as usize * GEMM_TILE as usize >= g.m());
            assert!((y as usize - 1) * (GEMM_TILE as usize) < g.m());
            shapes.push(launch.groups);
        }
        assert_eq!(shapes.len(), 14);
    }

    #[test]
    fn relu_and_topk_launch_shapes() {
        assert_eq!(
            relu_launch(37),
            Ok(Launch {
                groups: [1, 1, 1],
                threads: [RELU_THREADS, 1, 1],
            })
        );
        assert_eq!(relu_launch(65).map(|l| l.groups), Ok([2, 1, 1]));
        assert_eq!(
            topk_launch(),
            Launch {
                groups: [1, 1, 1],
                threads: [1, 1, 1],
            }
        );
        assert_eq!(relu_launch(usize::MAX), Err(PartError::SizeOverflow));
        assert_eq!(gemm_launch(1, usize::MAX), Err(PartError::SizeOverflow));
    }

    #[test]
    fn byte_conversions_round_trip_and_reject_a_partial_word() {
        let values = [1.5_f32, -0.0, f32::NAN, f32::INFINITY];
        let bytes = f32_ne_bytes(&values);
        let back = f32_from_ne_bytes(&bytes).expect("f32");
        assert_eq!(
            back.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            values.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
        );
        assert_eq!(f32_from_ne_bytes(&bytes[..3]), Err(PartError::InvalidBytes));
        let words = [7_u32, u32::MAX];
        assert_eq!(u32_from_ne_bytes(&u32_ne_bytes(&words)), Ok(words.to_vec()));
        assert_eq!(u32_from_ne_bytes(&[0, 0]), Err(PartError::InvalidBytes));
    }

    #[test]
    fn topk_entries_take_the_head_and_do_not_read_after_the_count() {
        let slots = [4_u32, 1, u32::MAX];
        let scores = [2.0_f32, -0.0, f32::NAN];
        let got = topk_entries(&slots, &scores, 2).expect("entries");
        assert_eq!(
            got.iter()
                .map(|e| (e.slot(), e.score_bits()))
                .collect::<Vec<_>>(),
            vec![(4, 2.0_f32.to_bits()), (1, (-0.0_f32).to_bits())]
        );
        assert_eq!(topk_entries(&slots, &scores, 0).map(|v| v.len()), Ok(0));
        assert_eq!(topk_entries(&slots, &scores, 3).map(|v| v.len()), Ok(3));
        assert_eq!(
            topk_entries(&slots, &scores[..2], 2).map(|v| v.len()),
            Err(PartError::LengthMismatch)
        );
        assert_eq!(
            topk_entries(&slots, &scores, 4).map(|v| v.len()),
            Err(PartError::CountOutOfRange)
        );
    }

    #[test]
    fn output_lines_have_fixed_shapes() {
        let f = CaseOutput::F32(vec![1.0, -0.0]);
        assert_eq!(hex(&output_bytes(&f)), "0000803f00000080");
        assert_eq!(
            output_line("e-2", &f),
            "output case=e-2 len=2 sha256=0cd40d287b3669a987311a242f957a55c86c626a988a6f0136e0b627684c9fdb bytes=0000803f00000080"
        );
        let t = CaseOutput::TopK(vec![TopKEntry::new(3, 0.5)]);
        assert_eq!(hex(&output_bytes(&t)), "030000000000003f");
        assert_eq!(
            identical_line("g-01", "ab", true),
            "identical case=g-01 sha256=ab same=true"
        );
        assert_eq!(
            identical_line("g-01", "ab", false),
            "identical case=g-01 sha256=ab same=false"
        );
        assert_eq!(matched_line(16, 17), "cases matched=16/17");
    }

    #[test]
    fn part_errors_have_fixed_messages() {
        assert_eq!(
            PartError::SizeOverflow.to_string(),
            "size exceeds the supported range"
        );
        assert_eq!(
            PartError::LengthMismatch.to_string(),
            "sequence length does not match"
        );
        assert_eq!(
            PartError::InvalidBytes.to_string(),
            "byte length is not a multiple of four"
        );
        assert_eq!(
            PartError::CountOutOfRange.to_string(),
            "count exceeds the number of slots"
        );
    }

    #[test]
    fn each_source_declares_its_entry_once() {
        for (kernel, source, entry) in [
            (Kernel::Gemm, GEMM_MSL, GEMM_ENTRY),
            (Kernel::Relu, RELU_MSL, RELU_ENTRY),
            (Kernel::Topk, TOPK_MSL, TOPK_ENTRY),
        ] {
            let decl = format!("kernel void {entry}(");
            assert_eq!(source.matches(decl.as_str()).count(), 1, "{entry}");
            assert_eq!(kernel.source(), source);
            assert_eq!(kernel.entry(), entry);
        }
    }

    #[test]
    fn every_case_has_a_plan_whose_layout_is_its_declared_slots() {
        for id in CaseId::ALL {
            let input = id.input().expect("input");
            let p = plan(&input).expect("plan");
            let slots: Vec<u32> = (0..u32::try_from(p.operands.len()).expect("len")).collect();
            assert_eq!(p.layout(), slots, "{}", id.name());
            let last = p.operands.last().expect("last");
            assert_eq!(last.slot, p.const_slot, "{}", id.name());
            assert_eq!(last.dtype, DType::U32, "{}", id.name());
            let specs = p.specs();
            assert_eq!(specs.len(), p.operands.len());
            assert!(specs.iter().all(|s| s.alignment == ALIGNMENT));
            assert!(
                specs
                    .iter()
                    .zip(&p.operands)
                    .all(|(s, o)| s.slot == o.slot && s.shape == o.shape && s.stride == o.stride)
            );
            let (kernel, operand_count, const_len, launch) = match &input {
                CaseInput::Gemm(g) => (
                    Kernel::Gemm,
                    4,
                    12,
                    gemm_launch(g.m(), g.n()).expect("launch"),
                ),
                CaseInput::Relu(v) => (Kernel::Relu, 3, 4, relu_launch(v.len()).expect("launch")),
                CaseInput::TopK { .. } => (Kernel::Topk, 5, 8, topk_launch()),
            };
            assert_eq!(p.kernel, kernel, "{}", id.name());
            assert_eq!(p.operands.len(), operand_count, "{}", id.name());
            assert_eq!(p.const_bytes.len(), const_len, "{}", id.name());
            assert_eq!(p.launch, launch, "{}", id.name());
        }
    }

    #[test]
    fn declared_shapes_and_constants_follow_the_input() {
        for id in CaseId::ALL {
            match id.input().expect("input") {
                CaseInput::Gemm(g) => {
                    let (m, k, n) = (g.m() as u64, g.k() as u64, g.n() as u64);
                    let p = plan(&CaseInput::Gemm(g)).expect("plan");
                    assert_eq!(p.operands[0].shape, vec![m, k]);
                    assert_eq!(p.operands[0].stride, vec![k as i64, 1]);
                    assert_eq!(p.operands[1].shape, vec![k, n]);
                    assert_eq!(p.operands[1].stride, vec![n as i64, 1]);
                    assert_eq!(p.operands[2].shape, vec![m, n]);
                    assert_eq!(p.operands[2].stride, vec![n as i64, 1]);
                    assert_eq!(p.operands[3].shape, vec![3]);
                    assert_eq!(
                        u32_from_ne_bytes(&p.const_bytes),
                        Ok(vec![m as u32, k as u32, n as u32])
                    );
                }
                CaseInput::Relu(values) => {
                    let len = values.len() as u64;
                    let p = plan(&CaseInput::Relu(values)).expect("plan");
                    assert_eq!(p.operands[0].shape, vec![len]);
                    assert_eq!(p.operands[1].shape, vec![len]);
                    assert_eq!(p.operands[2].shape, vec![1]);
                    assert_eq!(u32_from_ne_bytes(&p.const_bytes), Ok(vec![len as u32]));
                }
                CaseInput::TopK { scores, k } => {
                    let len = scores.len() as u64;
                    let p = plan(&CaseInput::TopK { scores, k }).expect("plan");
                    assert_eq!(p.operands[0].shape, vec![len]);
                    assert_eq!(p.operands[1].shape, vec![k as u64]);
                    assert_eq!(p.operands[2].shape, vec![k as u64]);
                    assert_eq!(p.operands[3].shape, vec![1]);
                    assert_eq!(p.operands[4].shape, vec![2]);
                    assert_eq!(
                        u32_from_ne_bytes(&p.const_bytes),
                        Ok(vec![len as u32, k as u32])
                    );
                }
            }
        }
    }

    use super::{
        ELEMENT_BYTES, ErrorStats, additional_case_input, alloc_line, declared_buffer_bytes,
        error_stats, errors_line, max_alloc_line,
    };
    use fandhe_silicon_core::parity::case_inputs::additional_topk_inputs;

    fn expected_bytes(input: &CaseInput) -> u64 {
        let e = ELEMENT_BYTES;
        match input {
            CaseInput::Gemm(g) => (g.m() * g.k() + g.k() * g.n() + g.m() * g.n()) as u64 * e,
            CaseInput::Relu(v) => v.len() as u64 * 2 * e,
            CaseInput::TopK { scores, k } => (scores.len() + 2 * k + 1) as u64 * e,
        }
    }

    #[test]
    fn declared_buffer_bytes_match_the_input_and_peak_at_22604() {
        let mut max = 0;
        for id in CaseId::ALL {
            let input = id.input().expect("input");
            let bytes = declared_buffer_bytes(&plan(&input).expect("plan")).expect("bytes");
            assert_eq!(bytes, expected_bytes(&input), "{}", id.name());
            let fixed = match id.name() {
                "g-10" => Some(12),
                "g-01" => Some(36),
                "e-2" => Some(296),
                "e-3" => Some(192),
                "e-4" => Some(132),
                "g-12" | "e-1" => Some(22604),
                _ => None,
            };
            if let Some(f) = fixed {
                assert_eq!(bytes, f, "{}", id.name());
            }
            max = max.max(bytes);
        }
        assert_eq!(max, 22604);
        let extra: Vec<(&str, u64)> = additional_topk_inputs()
            .iter()
            .map(|i| {
                let p = plan(&additional_case_input(i)).expect("plan");
                (i.name(), declared_buffer_bytes(&p).expect("bytes"))
            })
            .collect();
        assert_eq!(
            extra,
            vec![
                ("signed_zero_adjacent", 28),
                ("signed_zero_separated", 52),
                ("signed_zero_cut_at_k", 32),
                ("signed_zero_repeated", 52),
            ]
        );
    }

    #[test]
    fn declared_buffer_bytes_reports_overflow() {
        let mut p = plan(&CaseInput::Relu(vec![1.0])).expect("plan");
        p.operands[0].shape = vec![u64::MAX, 2];
        assert_eq!(declared_buffer_bytes(&p), Err(PartError::SizeOverflow));
        p.operands[0].shape = vec![u64::MAX / 2];
        assert_eq!(declared_buffer_bytes(&p), Err(PartError::SizeOverflow));
        p.operands[0].shape = vec![u64::MAX / 4];
        p.operands[1].shape = vec![u64::MAX / 4];
        assert_eq!(declared_buffer_bytes(&p), Err(PartError::SizeOverflow));
    }

    #[test]
    fn error_stats_count_bit_mismatches_and_finite_errors() {
        let f = |v: &[f32]| CaseOutput::F32(v.to_vec());
        let same = error_stats(&f(&[1.0, -2.0]), &f(&[1.0, -2.0])).expect("stats");
        assert_eq!(
            same,
            ErrorStats {
                compared: 2,
                bit_mismatch: 0,
                max_abs: 0.0,
                max_rel: 0.0
            }
        );
        let zero = error_stats(&f(&[0.0]), &f(&[-0.0])).expect("stats");
        assert_eq!((zero.bit_mismatch, zero.max_abs), (1, 0.0));
        let nan_a = f32::from_bits(0x7fc0_0000);
        let nan_b = f32::from_bits(0x7fc0_0001);
        let nan = error_stats(&f(&[nan_a]), &f(&[nan_b])).expect("stats");
        assert_eq!(nan.bit_mismatch, 0);
        let half = error_stats(&f(&[1.0]), &f(&[1.5])).expect("stats");
        assert_eq!(
            (half.bit_mismatch, half.max_abs, half.max_rel),
            (1, 0.5, 0.5)
        );
        let inf = error_stats(&f(&[0.0]), &f(&[1.0])).expect("stats");
        assert_eq!((inf.max_abs, inf.max_rel), (1.0, f64::INFINITY));
        assert_eq!(
            error_stats(&f(&[1.0]), &f(&[1.0, 2.0])),
            Err(PartError::LengthMismatch)
        );
        let t = |s: u32, v: f32| CaseOutput::TopK(vec![TopKEntry::new(s, v)]);
        assert_eq!(
            error_stats(&t(1, 1.0), &CaseOutput::F32(vec![1.0])),
            Err(PartError::LengthMismatch)
        );
        assert_eq!(
            error_stats(&t(1, 1.0), &t(1, 1.0))
                .expect("stats")
                .bit_mismatch,
            0
        );
        assert_eq!(
            error_stats(&t(1, 1.0), &t(2, 1.0))
                .expect("stats")
                .bit_mismatch,
            1
        );
        let bits = error_stats(&t(1, 0.0), &t(1, -0.0)).expect("stats");
        assert_eq!((bits.bit_mismatch, bits.max_abs), (1, 0.0));
        let nan_top = error_stats(&t(1, nan_a), &t(1, nan_b)).expect("stats");
        assert_eq!(nan_top.bit_mismatch, 1);
    }

    #[test]
    fn additional_case_input_keeps_scores_k_and_signed_zero() {
        let inputs = additional_topk_inputs();
        let names: Vec<&str> = inputs.iter().map(|i| i.name()).collect();
        assert_eq!(
            names,
            [
                "signed_zero_adjacent",
                "signed_zero_separated",
                "signed_zero_cut_at_k",
                "signed_zero_repeated"
            ]
        );
        for i in inputs {
            let CaseInput::TopK { scores, k } = additional_case_input(i) else {
                panic!("not top-k");
            };
            assert_eq!(k, i.k());
            let a: Vec<u32> = scores.iter().map(|s| s.to_bits()).collect();
            let b: Vec<u32> = i.scores().iter().map(|s| s.to_bits()).collect();
            assert_eq!(a, b);
            assert!(scores.iter().any(|s| *s == 0.0 && s.is_sign_negative()));
            let p = plan(&additional_case_input(i)).expect("plan");
            assert_eq!(p.kernel, Kernel::Topk);
        }
    }

    #[test]
    fn errors_and_alloc_lines_have_fixed_shapes() {
        let zero = ErrorStats {
            compared: 3,
            bit_mismatch: 0,
            max_abs: 0.0,
            max_rel: 0.0,
        };
        assert_eq!(
            errors_line("g-01", &zero),
            "errors case=g-01 compared=3 bit_mismatch=0 max_abs=0e0 max_rel=0e0"
        );
        let some = ErrorStats {
            compared: 2,
            bit_mismatch: 1,
            max_abs: 0.5,
            max_rel: f64::INFINITY,
        };
        assert_eq!(
            errors_line("e-2", &some),
            "errors case=e-2 compared=2 bit_mismatch=1 max_abs=5e-1 max_rel=inf"
        );
        assert_eq!(alloc_line("g-12", 22604), "alloc case=g-12 bytes=22604");
        assert_eq!(max_alloc_line(22604), "alloc max_bytes=22604");
    }
}

/// device に投入して待ち、出力を読む部分と、それを使う `#[ignore]` 付きの試験。
#[cfg(all(target_os = "macos", feature = "native-blocking-wait"))]
mod device {
    use std::sync::mpsc;
    use std::time::Duration;

    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
    };
    use fandhe_silicon_core::error::{CompletionState, ContractError};
    use fandhe_silicon_core::execution::{
        Binding, BindingLayout, ConstantBinding, MslMathMode, PipelineHandle, PipelineInput,
        ThreadgroupMemory,
    };
    use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
    use fandhe_silicon_core::parity::case_inputs::{CaseId, CaseInput, CaseOutput};
    use fandhe_silicon_core::parity::special_values::compare_f32_with_special_values;
    use fandhe_silicon_core::parity::tolerance::T1;
    use fandhe_silicon_core::parity::topk::compare_topk;
    use fandhe_silicon_core::test_frame::{
        Declaration, Label, MachineCombination, RunResult, RunSetting, Subject, Verdict,
        judge_and_export,
    };

    use super::{
        PartError, Plan, f32_from_ne_bytes, f32_ne_bytes, matched_line, output_line, plan,
        topk_entries, u32_from_ne_bytes,
    };
    use crate::backend_metal::MetalDeviceProvider;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(600);
    /// 1 回の投入の完了を待つ上限。
    const WAIT: Duration = Duration::from_secs(60);

    /// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
    fn within(body: impl FnOnce() + Send + 'static) {
        let (sender, receiver) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            body();
            let _ = sender.send(());
        });
        match receiver.recv_timeout(LIMIT) {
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
                panic!("the test body did not end within {LIMIT:?}")
            }
        }
    }

    /// 失敗した手順と、契約のエラーを写した固定の種類の文字列。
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
            PartError::CountOutOfRange => "count-out-of-range",
        };
        err(step, kind)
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
                "msl" => "artifact-rejected-msl",
                "compute-pipeline" => "artifact-rejected-pipeline",
                "metallib" => "artifact-rejected-library",
                _ => "artifact-rejected",
            },
            ContractError::ValidationFailed(_) => "validation-failed",
            ContractError::Timeout => "timeout",
            ContractError::Unsupported { .. } => "unsupported",
            ContractError::CapabilityInsufficient { .. } => "capability-insufficient",
            ContractError::DeviceIdentityMismatch { .. } => "device-identity-mismatch",
            ContractError::UnsupportedExtensionDefault { .. } => "unsupported-extension-default",
            ContractError::BackendFailure { .. } => "backend-failure",
            ContractError::CapacityExceeded { .. } => "capacity-exceeded",
            _ => "other",
        }
    }

    /// パイプラインを作って投入する経路。
    enum Route {
        /// `create_pipeline`（`MslWithOptions`・`Safe`）と、宣言を照らさない投入。
        Plain,
        /// `create_pipeline_checked`（`MslWithOptions`・`Safe`）と、宣言を照らす投入。
        #[cfg(feature = "artifact-inspection")]
        Checked,
        /// 事前にコンパイルした成果物から作ったパイプラインと、宣言を照らす投入。
        #[cfg(feature = "artifact-inspection")]
        Precompiled(precompiled::Libs),
        /// 事前にコンパイルした成果物のバイト列を `create_pipeline_checked` の `Metallib` に渡して作ったパイプラインと、宣言を照らす投入。
        #[cfg(feature = "artifact-inspection")]
        Bytes(precompiled::LibBytes),
    }

    /// Metal の device を 1 つ作る（ComputeOnly・ProductIndependent）。
    fn open_device() -> Result<Box<dyn Device>, RunError> {
        MetalDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Metal,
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
        data: &[f32],
        held: &mut Vec<BufferHandle>,
    ) -> Result<usize, RunError> {
        let bytes = f32_ne_bytes(data);
        let id = alloc(device, bytes.len(), held)?;
        device
            .memory()
            .upload(&held[id], 0, &bytes)
            .map_err(|e| err("upload", error_kind(&e)))?;
        Ok(id)
    }

    /// `route` でパイプラインを作る。layout は宣言の slot の並びそのもの。
    fn make_pipeline(
        device: &dyn Device,
        route: &Route,
        plan: &Plan,
    ) -> Result<PipelineHandle, RunError> {
        let compute = device
            .compute()
            .ok_or_else(|| err("compute", "no-compute"))?;
        let layout = BindingLayout::new(plan.layout());
        let input = PipelineInput::MslWithOptions {
            source: plan.kernel.source(),
            entry_point: plan.kernel.entry(),
            math_mode: MslMathMode::Safe,
        };
        let created = match route {
            Route::Plain => compute.create_pipeline(input, &layout),
            #[cfg(feature = "artifact-inspection")]
            Route::Checked => compute.create_pipeline_checked(input, &layout, &plan.specs()),
            #[cfg(feature = "artifact-inspection")]
            Route::Precompiled(libs) => {
                let hooks = device
                    .artifact_hooks()
                    .ok_or_else(|| err("hooks", "no-hooks"))?;
                hooks.create_pipeline_checked_from_metallib(
                    libs.path(plan.kernel),
                    plan.kernel.entry(),
                    &plan.specs(),
                )
            }
            #[cfg(feature = "artifact-inspection")]
            Route::Bytes(libs) => compute.create_pipeline_checked(
                PipelineInput::Metallib {
                    bytes: libs.of(plan.kernel),
                    entry_point: plan.kernel.entry(),
                },
                &layout,
                &plan.specs(),
            ),
        };
        created.map_err(|e| err("pipeline", error_kind(&e)))
    }

    /// 1 回投入して完了を待つ。バッファの slot は `buffers` の並びの番号で、定数の slot は `plan` の値。
    fn dispatch_once(
        device: &dyn Device,
        route: &Route,
        plan: &Plan,
        pipeline: &PipelineHandle,
        buffers: &[&BufferHandle],
    ) -> Result<(), RunError> {
        let bindings: Vec<Binding<'_>> = buffers
            .iter()
            .zip(0u32..)
            .map(|(buf, slot)| Binding::new(slot, buf, 0))
            .collect();
        let consts = [ConstantBinding::new(plan.const_slot, &plan.const_bytes)];
        let tg: Vec<ThreadgroupMemory> = Vec::new();

        let queue = device.queue();
        let mut encoder = queue.create_encoder();
        let dispatched = match route {
            Route::Plain => queue.dispatch_ex(
                &mut encoder,
                pipeline,
                &bindings,
                &consts,
                plan.launch.groups,
                plan.launch.threads,
                &tg,
            ),
            #[cfg(feature = "artifact-inspection")]
            Route::Checked | Route::Precompiled(_) | Route::Bytes(_) => queue.dispatch_checked(
                &mut encoder,
                pipeline,
                &bindings,
                &consts,
                &plan.specs(),
                plan.launch.groups,
                plan.launch.threads,
                &tg,
            ),
        };
        dispatched.map_err(|e| err("dispatch", error_kind(&e)))?;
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

    /// 1 ケースを流して出力を返す。確保したバッファは成否に関わらず解放する。
    fn run_case(
        device: &dyn Device,
        route: &Route,
        input: &CaseInput,
    ) -> Result<CaseOutput, RunError> {
        let mut held: Vec<BufferHandle> = Vec::new();
        let result = case_body(device, route, input, &mut held);
        for buf in held {
            device.memory().free(buf);
        }
        result
    }

    fn case_body(
        device: &dyn Device,
        route: &Route,
        input: &CaseInput,
        held: &mut Vec<BufferHandle>,
    ) -> Result<CaseOutput, RunError> {
        let plan = plan(input).map_err(|e| part("shape", e))?;
        let pipeline = make_pipeline(device, route, &plan)?;
        match input {
            CaseInput::Gemm(g) => {
                let c_bytes = g
                    .m()
                    .checked_mul(g.n())
                    .and_then(|len| len.checked_mul(4))
                    .ok_or_else(|| err("shape", "size-overflow"))?;
                let a = alloc_with(device, g.a(), held)?;
                let b = alloc_with(device, g.b(), held)?;
                let c = alloc(device, c_bytes, held)?;
                dispatch_once(
                    device,
                    route,
                    &plan,
                    &pipeline,
                    &[&held[a], &held[b], &held[c]],
                )?;
                let out = f32_from_ne_bytes(&read_bytes(device, &held[c], c_bytes)?)
                    .map_err(|e| part("convert", e))?;
                Ok(CaseOutput::F32(out))
            }
            CaseInput::Relu(values) => {
                let bytes = values
                    .len()
                    .checked_mul(4)
                    .ok_or_else(|| err("shape", "size-overflow"))?;
                let inp = alloc_with(device, values, held)?;
                let out = alloc(device, bytes, held)?;
                dispatch_once(device, route, &plan, &pipeline, &[&held[inp], &held[out]])?;
                let got = f32_from_ne_bytes(&read_bytes(device, &held[out], bytes)?)
                    .map_err(|e| part("convert", e))?;
                Ok(CaseOutput::F32(got))
            }
            CaseInput::TopK { scores, k } => {
                let bytes = k
                    .checked_mul(4)
                    .ok_or_else(|| err("shape", "size-overflow"))?;
                let inp = alloc_with(device, scores, held)?;
                let slots = alloc(device, bytes, held)?;
                let values = alloc(device, bytes, held)?;
                let count = alloc(device, 4, held)?;
                dispatch_once(
                    device,
                    route,
                    &plan,
                    &pipeline,
                    &[&held[inp], &held[slots], &held[values], &held[count]],
                )?;
                let counted = u32_from_ne_bytes(&read_bytes(device, &held[count], 4)?)
                    .map_err(|e| part("convert", e))?;
                let n = counted
                    .first()
                    .copied()
                    .and_then(|c| usize::try_from(c).ok())
                    .ok_or_else(|| err("convert", "size-overflow"))?;
                let slot_words = u32_from_ne_bytes(&read_bytes(device, &held[slots], bytes)?)
                    .map_err(|e| part("convert", e))?;
                let score_words = f32_from_ne_bytes(&read_bytes(device, &held[values], bytes)?)
                    .map_err(|e| part("convert", e))?;
                let entries =
                    topk_entries(&slot_words, &score_words, n).map_err(|e| part("convert", e))?;
                Ok(CaseOutput::TopK(entries))
            }
        }
    }

    /// 参照と出力を比べる。f32 の列は `T1` と NaN・±Inf・±0 の規則、Top-k はスロットとスコアのビット列。
    fn compare(reference: &CaseOutput, actual: &CaseOutput) -> Verdict {
        match (reference, actual) {
            (CaseOutput::F32(r), CaseOutput::F32(a)) => {
                match compare_f32_with_special_values(r, a, T1) {
                    Ok(cmp) => Verdict::from(&cmp),
                    Err(_) => Verdict::Mismatch,
                }
            }
            (CaseOutput::TopK(r), CaseOutput::TopK(a)) => match compare_topk(r, a) {
                Ok(cmp) => Verdict::from(&cmp),
                Err(_) => Verdict::Mismatch,
            },
            _ => Verdict::Mismatch,
        }
    }

    /// 17 ケースを流し、ケースごとの判定と出力を返す。失敗したケースの出力は `None`。
    fn run_all(device: &dyn Device, route: &Route) -> Vec<(CaseId, Verdict, Option<CaseOutput>)> {
        let mut rows = Vec::new();
        for id in CaseId::ALL {
            let (Ok(input), Ok(reference)) = (id.input(), id.reference()) else {
                println!("case={} reference failed", id.name());
                rows.push((id, Verdict::Mismatch, None));
                continue;
            };
            match run_case(device, route, &input) {
                Ok(actual) => {
                    let verdict = compare(&reference, &actual);
                    println!(
                        "case={} len={} verdict={verdict:?}",
                        id.name(),
                        actual.len()
                    );
                    rows.push((id, verdict, Some(actual)));
                }
                Err(e) => {
                    println!("case={} {e}", id.name());
                    rows.push((id, Verdict::Mismatch, None));
                }
            }
        }
        rows
    }

    fn subject(test_id: &str, behavior: &str) -> Subject {
        Subject::from_parts(test_id, &[behavior], &["t-1", "t-2"]).expect("subject")
    }

    /// 試験の枠で判定して書き出し、OK でなければ失敗にする。
    fn judge(subject: &Subject, body: impl FnOnce() -> Verdict) {
        let declaration =
            Declaration::from_parts(&[MachineCombination::MetalMacMini], &[]).expect("declaration");
        let setting = RunSetting::from_env();
        let outcome = judge_and_export(subject, &declaration, &setting, |_| {
            RunResult::Verdict(body())
        })
        .expect("export failed");
        assert_eq!(outcome.label(), &Label::Ok);
    }

    /// `Safe` の MSL から作ったパイプラインで 17 ケースを流し、全ケースで作成と投入が通って CPU の参照と一致する。
    /// ケースごとの出力の行と、一致したケースの数の行を出す。
    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn safe_msl_runs_the_17_cases_and_matches_the_reference() {
        // 項目 ID のポインタ: ART-81
        within(|| {
            judge(&subject("options_safe_msl_17_cases", "ART-81"), || {
                let device = match open_device() {
                    Ok(d) => d,
                    Err(e) => {
                        println!("{e}");
                        return Verdict::Mismatch;
                    }
                };
                let rows = run_all(&*device, &Route::Plain);
                for (id, _, output) in &rows {
                    if let Some(output) = output {
                        println!("{}", output_line(id.name(), output));
                    }
                }
                let matched = rows.iter().filter(|r| r.1 == Verdict::Match).count();
                println!("{}", matched_line(matched, CaseId::ALL.len()));
                if matched == CaseId::ALL.len() {
                    Verdict::Match
                } else {
                    Verdict::Mismatch
                }
            });
        });
    }

    /// 事前にコンパイルした成果物の経路との比べ。
    #[cfg(feature = "artifact-inspection")]
    mod precompiled {
        use std::path::{Path, PathBuf};
        use std::sync::atomic::{AtomicU64, Ordering};

        use fandhe_silicon_core::hash::sha256_bytes;

        use super::super::{
            GEMM_MSL, Kernel, RELU_MSL, TOPK_MSL, hex, identical_line, matched_line, output_bytes,
        };
        use super::checked::run_17_strict;
        use super::{
            CaseId, Route, Verdict, compare, judge, open_device, run_case, subject, within,
        };

        static NEXT_SCRATCH: AtomicU64 = AtomicU64::new(0);

        /// 試験ごとに新しく作る一時のディレクトリ。`Drop` で中身ごと消す。
        struct ScratchDir {
            path: PathBuf,
        }

        impl ScratchDir {
            fn new(tag: &str) -> Self {
                let n = NEXT_SCRATCH.fetch_add(1, Ordering::Relaxed);
                let path = std::env::temp_dir().join(format!(
                    "metal-options-parity-tests-{}-{}-{}",
                    std::process::id(),
                    tag,
                    n
                ));
                std::fs::create_dir(&path).expect("create scratch dir");
                Self { path }
            }

            fn path(&self) -> &Path {
                &self.path
            }
        }

        impl Drop for ScratchDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.path);
            }
        }

        /// 3 つのカーネルの事前にコンパイルした成果物のパス。
        pub(super) struct Libs {
            gemm: PathBuf,
            relu: PathBuf,
            topk: PathBuf,
        }

        impl Libs {
            /// `kernel` の成果物のパス。
            pub(super) fn path(&self, kernel: Kernel) -> &Path {
                match kernel {
                    Kernel::Gemm => &self.gemm,
                    Kernel::Relu => &self.relu,
                    Kernel::Topk => &self.topk,
                }
            }
        }

        /// 3 つのカーネルの事前にコンパイルした成果物のバイト列。
        pub(super) struct LibBytes {
            gemm: Vec<u8>,
            relu: Vec<u8>,
            topk: Vec<u8>,
        }

        impl LibBytes {
            fn read(libs: &Libs) -> Self {
                let read = |kernel| std::fs::read(libs.path(kernel)).expect("read library");
                Self {
                    gemm: read(Kernel::Gemm),
                    relu: read(Kernel::Relu),
                    topk: read(Kernel::Topk),
                }
            }

            /// `kernel` の成果物のバイト列。
            pub(super) fn of(&self, kernel: Kernel) -> &[u8] {
                match kernel {
                    Kernel::Gemm => &self.gemm,
                    Kernel::Relu => &self.relu,
                    Kernel::Topk => &self.topk,
                }
            }
        }

        /// `source` を `.metal` に書いて成果物にし、`.metal` と `.air` を消して成果物のパスを返す。
        fn build_library(dir: &ScratchDir, name: &str, source: &str) -> PathBuf {
            let metal = dir.path().join(format!("{name}.metal"));
            let air = dir.path().join(format!("{name}.air"));
            let lib = dir.path().join(format!("{name}.metallib"));
            std::fs::write(&metal, source).expect("write metal source");
            let compiled = std::process::Command::new("/usr/bin/xcrun")
                .args([
                    "-sdk",
                    "macosx",
                    "metal",
                    "-c",
                    "-fmetal-math-mode=safe",
                    "-o",
                ])
                .arg(&air)
                .arg(&metal)
                .output()
                .expect("run xcrun metal");
            assert!(
                compiled.status.success(),
                "metal failed: {}",
                String::from_utf8_lossy(&compiled.stderr)
            );
            let linked = std::process::Command::new("/usr/bin/xcrun")
                .args(["-sdk", "macosx", "metallib", "-o"])
                .arg(&lib)
                .arg(&air)
                .output()
                .expect("run xcrun metallib");
            assert!(
                linked.status.success(),
                "metallib failed: {}",
                String::from_utf8_lossy(&linked.stderr)
            );
            std::fs::remove_file(&metal).expect("remove metal source");
            std::fs::remove_file(&air).expect("remove air");
            lib
        }

        /// 3 つのソースから成果物を作る。
        fn build_libs(dir: &ScratchDir) -> Libs {
            Libs {
                gemm: build_library(dir, "gemm", GEMM_MSL),
                relu: build_library(dir, "relu", RELU_MSL),
                topk: build_library(dir, "topk", TOPK_MSL),
            }
        }

        /// `front` の経路と成果物の経路で 17 ケースを流し、出力のバイト列が全ケースで同じで、
        /// かつ `front` の出力が CPU の参照と一致したときだけ `Match` にする。
        fn compare_with_precompiled(test_id: &'static str, behavior: &'static str, front: Route) {
            within(move || {
                judge(&subject(test_id, behavior), move || {
                    let device = match open_device() {
                        Ok(d) => d,
                        Err(e) => {
                            println!("{e}");
                            return Verdict::Mismatch;
                        }
                    };
                    let dir = ScratchDir::new("routes");
                    let after = Route::Precompiled(build_libs(&dir));
                    let mut matched = 0;
                    for id in CaseId::ALL {
                        let (Ok(input), Ok(reference)) = (id.input(), id.reference()) else {
                            println!("case={} reference failed", id.name());
                            println!(
                                "{}",
                                identical_line(id.name(), &hex(&sha256_bytes(&[])), false)
                            );
                            continue;
                        };
                        let first = run_case(&*device, &front, &input);
                        let second = run_case(&*device, &after, &input);
                        let (sha, same, agrees) = match (&first, &second) {
                            (Ok(a), Ok(b)) => {
                                let bytes = output_bytes(a);
                                let same = bytes == output_bytes(b);
                                let agrees = compare(&reference, a) == Verdict::Match;
                                (hex(&sha256_bytes(&bytes)), same, agrees)
                            }
                            _ => {
                                for e in [&first, &second]
                                    .into_iter()
                                    .filter_map(|r| r.as_ref().err())
                                {
                                    println!("case={} {e}", id.name());
                                }
                                (hex(&sha256_bytes(&[])), false, false)
                            }
                        };
                        println!("{}", identical_line(id.name(), &sha, same));
                        if same && agrees {
                            matched += 1;
                        }
                    }
                    println!("{}", matched_line(matched, CaseId::ALL.len()));
                    if matched == CaseId::ALL.len() {
                        Verdict::Match
                    } else {
                        Verdict::Mismatch
                    }
                })
            });
        }

        /// `create_pipeline` で作った出力と、事前にコンパイルした成果物から作った出力のバイト列が、17 ケースすべてで同じになる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn safe_msl_and_the_precompiled_library_give_identical_bits_via_create_pipeline() {
            // 項目 ID のポインタ: ART-81
            compare_with_precompiled(
                "options_safe_msl_identical_bits_create_pipeline",
                "ART-81",
                Route::Plain,
            );
        }

        /// `create_pipeline_checked` で作った出力と、事前にコンパイルした成果物から作った出力のバイト列が、17 ケースすべてで同じになる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn safe_msl_and_the_precompiled_library_give_identical_bits_via_create_pipeline_checked() {
            // 項目 ID のポインタ: ART-3
            compare_with_precompiled(
                "options_safe_msl_identical_bits_create_pipeline_checked",
                "ART-3",
                Route::Checked,
            );
        }

        /// 事前にコンパイルした成果物から作ったパイプラインで 17 ケースを流し、
        /// 全ケースで CPU の参照と一致して誤差が 0 になる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn safe_metallib_runs_the_17_cases_with_zero_error() {
            // 項目 ID のポインタ: PARITY-8
            within(|| {
                judge(&subject("options_metallib_17_cases", "PARITY-8"), || {
                    let device = match open_device() {
                        Ok(d) => d,
                        Err(e) => {
                            println!("{e}");
                            return Verdict::Mismatch;
                        }
                    };
                    let dir = ScratchDir::new("metallib");
                    let route = Route::Precompiled(build_libs(&dir));
                    run_17_strict(&*device, &route)
                })
            });
        }

        /// 成果物のバイト列だけを `create_pipeline_checked` に渡して 17 ケースを流し、全ケースで CPU の参照と一致して
        /// 誤差が 0 になる。元のファイルは、読んだ後、作る前に消す。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn metallib_bytes_run_the_17_cases_with_zero_error() {
            // 項目 ID のポインタ: ART-58
            within(|| {
                judge(
                    &subject("options_metallib_bytes_17_cases", "ART-58"),
                    || {
                        let device = match open_device() {
                            Ok(d) => d,
                            Err(e) => {
                                println!("{e}");
                                return Verdict::Mismatch;
                            }
                        };
                        let dir = ScratchDir::new("metallib-bytes");
                        let bytes = LibBytes::read(&build_libs(&dir));
                        drop(dir);
                        run_17_strict(&*device, &Route::Bytes(bytes))
                    },
                )
            });
        }
    }
    /// `create_pipeline_checked` の経路の試験。
    #[cfg(feature = "artifact-inspection")]
    mod checked {
        use fandhe_silicon_core::parity::case_inputs::additional_topk_inputs;

        use super::super::{
            additional_case_input, alloc_line, declared_buffer_bytes, error_stats, errors_line,
            matched_line, max_alloc_line, output_bytes, output_line, plan,
        };
        use super::{
            CaseId, CaseOutput, Device, Route, Verdict, compare, judge, open_device, run_case,
            subject, within,
        };

        /// 17 ケースを流し、ケースごとに出力・誤差・確保の行を出す。
        /// 全ケースで `compare` が一致し、誤差の 3 つの値がすべて 0 のときだけ `Match` を返す。
        /// 流せなかったケースと参照が作れなかったケースは、エラーの行を出して数えない。
        pub(super) fn run_17_strict(device: &dyn Device, route: &Route) -> Verdict {
            let mut matched = 0usize;
            let mut max_bytes = 0u64;
            for id in CaseId::ALL {
                let name = id.name();
                let (Ok(input), Ok(reference)) = (id.input(), id.reference()) else {
                    println!("case={name} reference failed");
                    continue;
                };
                let bytes = match plan(&input).and_then(|p| declared_buffer_bytes(&p)) {
                    Ok(b) => b,
                    Err(e) => {
                        println!("case={name} {e}");
                        continue;
                    }
                };
                max_bytes = max_bytes.max(bytes);
                let actual = match run_case(device, route, &input) {
                    Ok(a) => a,
                    Err(e) => {
                        println!("case={name} {e}");
                        continue;
                    }
                };
                let verdict = compare(&reference, &actual);
                println!("{}", output_line(name, &actual));
                let stats = match error_stats(&reference, &actual) {
                    Ok(s) => s,
                    Err(e) => {
                        println!("case={name} {e}");
                        continue;
                    }
                };
                println!("{}", errors_line(name, &stats));
                println!("{}", alloc_line(name, bytes));
                if verdict == Verdict::Match
                    && stats.bit_mismatch == 0
                    && stats.max_abs == 0.0
                    && stats.max_rel == 0.0
                {
                    matched += 1;
                }
            }
            println!("{}", max_alloc_line(max_bytes));
            println!("{}", matched_line(matched, CaseId::ALL.len()));
            if matched == CaseId::ALL.len() {
                Verdict::Match
            } else {
                Verdict::Mismatch
            }
        }

        /// `create_pipeline_checked` の経路で 17 ケースを流し、全ケースで CPU の参照と一致して誤差が 0 になる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn safe_msl_checked_runs_the_17_cases_with_zero_error() {
            // 項目 ID のポインタ: PARITY-7
            within(|| {
                judge(
                    &subject("options_safe_msl_checked_17_cases", "PARITY-7"),
                    || {
                        let device = match open_device() {
                            Ok(d) => d,
                            Err(e) => {
                                println!("{e}");
                                return Verdict::Mismatch;
                            }
                        };
                        run_17_strict(&*device, &Route::Checked)
                    },
                );
            });
        }

        /// `create_pipeline_checked` の経路で -0.0 を含む追加の Top-k の入力 4 件を流し、
        /// 期待の並びと出力のバイト列が全件で同じになる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn safe_msl_checked_orders_signed_zero_topk_inputs() {
            // 項目 ID のポインタ: PARITY-4
            within(|| {
                judge(
                    &subject("options_safe_msl_checked_signed_zero_topk", "PARITY-4"),
                    || {
                        let device = match open_device() {
                            Ok(d) => d,
                            Err(e) => {
                                println!("{e}");
                                return Verdict::Mismatch;
                            }
                        };
                        let inputs = additional_topk_inputs();
                        let mut matched = 0usize;
                        for i in inputs {
                            let input = additional_case_input(i);
                            let expected = CaseOutput::TopK(i.expected());
                            match run_case(&*device, &Route::Checked, &input) {
                                Ok(actual) => {
                                    println!("{}", output_line(i.name(), &actual));
                                    if compare(&expected, &actual) == Verdict::Match
                                        && output_bytes(&actual) == output_bytes(&expected)
                                    {
                                        matched += 1;
                                    }
                                }
                                Err(e) => println!("case={} {e}", i.name()),
                            }
                        }
                        println!("{}", matched_line(matched, inputs.len()));
                        if inputs.len() == 4 && matched == inputs.len() {
                            Verdict::Match
                        } else {
                            Verdict::Mismatch
                        }
                    },
                );
            });
        }
    }
}
