//! CUDA の `CudaC` の入力から作ったパイプラインで、GEMM→加算→Relu とバッチの積和→部分 Top-k を投入する
//! device の要る試験と、その純粋な部品（TASK-525 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。このファイルの CUDA C の 5 つのカーネル（ヘッダを読まない）を
//! `PipelineInput::CudaC` で作り、確保したバッファの上で 1 つの記録先に dispatch を続けて記録して 1 回で投入し、
//! 完了の後に出力を読み戻して CPU の参照と比べる。入力の生成・参照・候補の併合・起動の形・定数のバイト列・
//! 出力の行の組み立てはどこでも流れる純粋な部分で、device の部分は `device` module にあり、`#[ignore]` 付き。
//! エラーは固定の英語の文言で、値を含めない。

use std::fmt;

use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::parity::cpu_reference::{ReferenceError, reference_gemm_f32};
use fandhe_silicon_core::parity::gemm_inputs::SplitMix64;
use fandhe_silicon_core::parity::topk::TopKEntry;

/// GEMM の入口名。
const GEMM_ENTRY: &str = "gemm_tiled";
/// 要素ごとの加算の入口名。
const ADD_ENTRY: &str = "ew_add_f32";
/// 要素ごとの Relu の入口名。
const RELU_ENTRY: &str = "ew_relu_f32";
/// クエリ×文書の内積の入口名。
const SCORES_ENTRY: &str = "batch_scores";
/// クエリごとの部分 Top-k の入口名。
const TOPK_ENTRY: &str = "batch_topk_partial";

/// GEMM と内積の block の一辺のスレッド数。
const TILE: u32 = 16;
/// 要素ごとの演算の block のスレッド数。
const EW_THREADS: u32 = 256;
/// 部分 Top-k の block のスレッド数（クエリ 1 本に 1 block）。
const TOPK_THREADS: u32 = 256;
/// 部分 Top-k の件数。
const TOP_K: usize = 10;
/// 部分 Top-k のカーネルが持てる件数の上限。
const MAX_K: usize = 16;
/// 部分 Top-k が埋まらない枠に書く文書の番号。
const SENTINEL_INDEX: u32 = u32::MAX;

/// 加算の第 2 項を作る擬似乱数の seed。
const ADDEND_SEED: u64 = 0x5EED_0A11_0000_0001;
/// クエリと文書を作る擬似乱数の seed。
const INPUT_SEED: u64 = 0x5EED_0B47_0000_0001;

/// `c (m×n) = a (m×k) * b (k×n)`。スレッドが 1 要素を持ち、0 から `k` の昇順に `fmaf` で積む。
/// 引数は slot 0〜2 のバッファと、slot 3 の `GemmDims`（`m`・`n`・`k` の順の `unsigned int`）。
const GEMM_SOURCE: &str = r#"
struct GemmDims {
    unsigned int m;
    unsigned int n;
    unsigned int k;
};

extern "C" __global__ void gemm_tiled(const float* a, const float* b, float* c, GemmDims d) {
    unsigned int col = blockIdx.x * blockDim.x + threadIdx.x;
    unsigned int row = blockIdx.y * blockDim.y + threadIdx.y;
    if (row < d.m && col < d.n) {
        float acc = 0.0f;
        for (unsigned int p = 0; p < d.k; ++p) {
            acc = fmaf(a[row * d.k + p], b[p * d.n + col], acc);
        }
        c[row * d.n + col] = acc;
    }
}
"#;

/// `out[i] = a[i] + b[i]`。引数は slot 0〜2 のバッファと、slot 3 の要素数。
const ADD_SOURCE: &str = r#"
extern "C" __global__ void ew_add_f32(const float* a, const float* b, float* out, unsigned int numel) {
    unsigned int i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i < numel) {
        out[i] = a[i] + b[i];
    }
}
"#;

/// `out[i]` は `input[i] > 0` ならその値、それ以外は `+0.0`。引数は slot 0〜1 のバッファと、slot 2 の要素数。
const RELU_SOURCE: &str = r#"
extern "C" __global__ void ew_relu_f32(const float* input, float* out, unsigned int numel) {
    unsigned int i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i < numel) {
        float x = input[i];
        out[i] = x > 0.0f ? x : 0.0f;
    }
}
"#;

/// `scores[q * n_docs + doc]` はクエリ `q` と文書 `doc` の内積で、0 から `dim` の昇順に `fmaf` で積む。
/// 引数は slot 0〜2 のバッファと、slot 3 の `ScoreDims`（`n_docs`・`dim`・`n_queries` の順の `unsigned int`）。
const SCORES_SOURCE: &str = r#"
struct ScoreDims {
    unsigned int n_docs;
    unsigned int dim;
    unsigned int n_queries;
};

extern "C" __global__ void batch_scores(const float* queries, const float* docs, float* scores, ScoreDims p) {
    unsigned int doc = blockIdx.x * blockDim.x + threadIdx.x;
    unsigned int q = blockIdx.y * blockDim.y + threadIdx.y;
    if (doc < p.n_docs && q < p.n_queries) {
        float acc = 0.0f;
        for (unsigned int d = 0; d < p.dim; ++d) {
            acc = fmaf(queries[q * p.dim + d], docs[doc * p.dim + d], acc);
        }
        scores[q * p.n_docs + doc] = acc;
    }
}
"#;

/// block `q` がクエリ `q` の得点の行を持ち、スレッド `t` は文書 `t`, `t + blockDim.x`, … のうち有限の得点から
/// 全順序の降順・同点は文書の番号の昇順に `k` 件を選んで、`(q * blockDim.x + t) * k` から書く。足りない枠は
/// 得点 `-inf`・番号 `0xffffffff`。引数は slot 0〜2 のバッファと、slot 3 の `TopkDims`（`n_docs`・`k` の順の
/// `unsigned int`）。
const TOPK_SOURCE: &str = r#"
#define MAX_K 16

struct TopkDims {
    unsigned int n_docs;
    unsigned int k;
};

__device__ unsigned int order_key(float x) {
    unsigned int u = __float_as_uint(x);
    return (u & 0x80000000u) ? ~u : (u | 0x80000000u);
}

__device__ bool finite_bits(float x) {
    return (__float_as_uint(x) & 0x7f800000u) != 0x7f800000u;
}

extern "C" __global__ void batch_topk_partial(const float* scores, float* cand_vals, unsigned int* cand_idx, TopkDims p) {
    unsigned int q = blockIdx.x;
    unsigned int t = threadIdx.x;
    unsigned int k = p.k < MAX_K ? p.k : MAX_K;
    if (k == 0) {
        return;
    }
    float vals[MAX_K];
    unsigned int keys[MAX_K];
    unsigned int idxs[MAX_K];
    unsigned int count = 0;
    const float* row = scores + q * p.n_docs;
    for (unsigned int doc = t; doc < p.n_docs; doc += blockDim.x) {
        float v = row[doc];
        if (!finite_bits(v)) {
            continue;
        }
        unsigned int key = order_key(v);
        unsigned int pos = count;
        if (count == k) {
            if (!(key > keys[k - 1])) {
                continue;
            }
            pos = k - 1;
        } else {
            count += 1;
        }
        while (pos > 0 && key > keys[pos - 1]) {
            vals[pos] = vals[pos - 1];
            keys[pos] = keys[pos - 1];
            idxs[pos] = idxs[pos - 1];
            pos -= 1;
        }
        vals[pos] = v;
        keys[pos] = key;
        idxs[pos] = doc;
    }
    unsigned int base = (q * blockDim.x + t) * k;
    for (unsigned int j = 0; j < k; ++j) {
        if (j < count) {
            cand_vals[base + j] = vals[j];
            cand_idx[base + j] = idxs[j];
        } else {
            cand_vals[base + j] = __uint_as_float(0xff800000u);
            cand_idx[base + j] = 0xffffffffu;
        }
    }
}
"#;

/// 部品の失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PartError {
    /// 要素数・添字が `u32` に収まらない。
    SizeOverflow,
    /// 規模の次元に 0 がある。
    EmptyScale,
    /// 列の長さが期待と違う。
    LengthMismatch,
    /// `k` が 1 以上 `MAX_K` 以下でない。
    InvalidK,
    /// バイト列の長さが 4 の倍数でない。
    InvalidBytes,
    /// 参照の確保に失敗した。
    AllocationFailed,
}

impl fmt::Display for PartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            Self::SizeOverflow => "size exceeds the supported range",
            Self::EmptyScale => "scale has a zero dimension",
            Self::LengthMismatch => "sequence length does not match",
            Self::InvalidK => "k is outside the supported range",
            Self::InvalidBytes => "byte length is not a multiple of four",
            Self::AllocationFailed => "reference allocation failed",
        };
        f.write_str(msg)
    }
}

/// バッチの積和の規模（文書の数・次元・クエリの数）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Scale {
    n_docs: usize,
    dim: usize,
    n_queries: usize,
}

/// 小さい方の規模。
const SMALL: Scale = Scale {
    n_docs: 20_000,
    dim: 128,
    n_queries: 64,
};
/// 大きい方の規模。
const LARGE: Scale = Scale {
    n_docs: 100_000,
    dim: 128,
    n_queries: 64,
};

impl Scale {
    /// 次元に 0 が無く、`k` が範囲の中で、カーネルが使う積がどれも `u32` に収まることを照らす。
    fn check(&self, k: usize) -> Result<(), PartError> {
        if self.n_docs == 0 || self.dim == 0 || self.n_queries == 0 {
            return Err(PartError::EmptyScale);
        }
        check_k(k)?;
        let products = [
            self.n_queries.checked_mul(self.dim),
            self.n_docs.checked_mul(self.dim),
            self.n_queries.checked_mul(self.n_docs),
            self.n_queries
                .checked_mul(TOPK_THREADS as usize)
                .and_then(|v| v.checked_mul(k)),
        ];
        for p in products {
            let p = p.ok_or(PartError::SizeOverflow)?;
            to_u32(p)?;
        }
        Ok(())
    }

    fn query_len(&self) -> Result<usize, PartError> {
        self.n_queries
            .checked_mul(self.dim)
            .ok_or(PartError::SizeOverflow)
    }

    fn doc_len(&self) -> Result<usize, PartError> {
        self.n_docs
            .checked_mul(self.dim)
            .ok_or(PartError::SizeOverflow)
    }

    fn score_len(&self) -> Result<usize, PartError> {
        self.n_queries
            .checked_mul(self.n_docs)
            .ok_or(PartError::SizeOverflow)
    }

    fn candidate_len(&self, k: usize) -> Result<usize, PartError> {
        (TOPK_THREADS as usize)
            .checked_mul(k)
            .and_then(|v| v.checked_mul(self.n_queries))
            .ok_or(PartError::SizeOverflow)
    }

    /// 出力の行に使う `<文書の数>:<次元>:<クエリの数>`。
    fn label(&self) -> String {
        format!("{}:{}:{}", self.n_docs, self.dim, self.n_queries)
    }
}

fn check_k(k: usize) -> Result<(), PartError> {
    if k == 0 || k > MAX_K {
        return Err(PartError::InvalidK);
    }
    Ok(())
}

fn to_u32(x: usize) -> Result<u32, PartError> {
    u32::try_from(x).map_err(|_| PartError::SizeOverflow)
}

/// 1 回の起動の形。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Launch {
    groups: [u32; 3],
    threads: [u32; 3],
}

/// GEMM の起動の形。x が列（`n`）、y が行（`m`）で、block は `TILE`×`TILE`。
fn gemm_launch(m: usize, n: usize) -> Result<Launch, PartError> {
    Ok(Launch {
        groups: [to_u32(n)?.div_ceil(TILE), to_u32(m)?.div_ceil(TILE), 1],
        threads: [TILE, TILE, 1],
    })
}

/// 要素ごとの演算の起動の形。長さ 0 は `LengthMismatch`。
fn elementwise_launch(len: usize) -> Result<Launch, PartError> {
    let len = to_u32(len)?;
    if len == 0 {
        return Err(PartError::LengthMismatch);
    }
    Ok(Launch {
        groups: [len.div_ceil(EW_THREADS), 1, 1],
        threads: [EW_THREADS, 1, 1],
    })
}

/// 内積の起動の形。x が文書、y がクエリで、block は `TILE`×`TILE`。
fn scores_launch(scale: Scale) -> Result<Launch, PartError> {
    scale.check(1)?;
    Ok(Launch {
        groups: [
            to_u32(scale.n_docs)?.div_ceil(TILE),
            to_u32(scale.n_queries)?.div_ceil(TILE),
            1,
        ],
        threads: [TILE, TILE, 1],
    })
}

/// 部分 Top-k の起動の形。クエリ 1 本に `TOPK_THREADS` スレッドの block 1 つ。
fn topk_launch(scale: Scale, k: usize) -> Result<Launch, PartError> {
    scale.check(k)?;
    Ok(Launch {
        groups: [to_u32(scale.n_queries)?, 1, 1],
        threads: [TOPK_THREADS, 1, 1],
    })
}

/// 定数 1 個のバイト列（`u32` を並びの順に native endian で詰める）。
fn u32_ne_bytes(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_ne_bytes()).collect()
}

/// GEMM の定数（`m`・`n`・`k`）。カーネルが使う添字の積（`m*k`・`k*n`・`m*n`）も `u32` に収まることを照らす。
fn gemm_dims(m: usize, k: usize, n: usize) -> Result<Vec<u8>, PartError> {
    for p in [m.checked_mul(k), k.checked_mul(n), m.checked_mul(n)] {
        to_u32(p.ok_or(PartError::SizeOverflow)?)?;
    }
    Ok(u32_ne_bytes(&[to_u32(m)?, to_u32(n)?, to_u32(k)?]))
}

/// 内積の定数（`n_docs`・`dim`・`n_queries`）。
fn score_dims(scale: Scale) -> Result<Vec<u8>, PartError> {
    scale.check(1)?;
    Ok(u32_ne_bytes(&[
        to_u32(scale.n_docs)?,
        to_u32(scale.dim)?,
        to_u32(scale.n_queries)?,
    ]))
}

/// 部分 Top-k の定数（`n_docs`・`k`）。
fn topk_dims(scale: Scale, k: usize) -> Result<Vec<u8>, PartError> {
    scale.check(k)?;
    Ok(u32_ne_bytes(&[to_u32(scale.n_docs)?, to_u32(k)?]))
}

fn f32_ne_bytes(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_ne_bytes()).collect()
}

fn f32_from_ne_bytes(bytes: &[u8]) -> Result<Vec<f32>, PartError> {
    let (words, rest) = bytes.as_chunks::<4>();
    if !rest.is_empty() {
        return Err(PartError::InvalidBytes);
    }
    Ok(words.iter().map(|w| f32::from_ne_bytes(*w)).collect())
}

fn u32_from_ne_bytes(bytes: &[u8]) -> Result<Vec<u32>, PartError> {
    let (words, rest) = bytes.as_chunks::<4>();
    if !rest.is_empty() {
        return Err(PartError::InvalidBytes);
    }
    Ok(words.iter().map(|w| u32::from_ne_bytes(*w)).collect())
}

/// 加算の第 2 項（`len` 要素）。`ADDEND_SEED` の擬似乱数で作る。
fn addend(len: usize) -> Vec<f32> {
    let mut rng = SplitMix64::new(ADDEND_SEED);
    (0..len).map(|_| rng.next_signed_unit_f32()).collect()
}

/// GEMM→加算→Relu の 3 段の CPU の参照。
#[derive(Debug, Clone, PartialEq)]
struct FlowReference {
    gemm: Vec<f32>,
    add: Vec<f32>,
    relu: Vec<f32>,
}

/// GEMM は共通の crate の `reference_gemm_f32`（`k` の昇順の `mul_add`）、加算は `g + a`、Relu は `x > 0` ならその値、
/// それ以外は `+0.0`。
fn flow_reference(
    a: &[f32],
    b: &[f32],
    m: usize,
    k: usize,
    n: usize,
    second: &[f32],
) -> Result<FlowReference, PartError> {
    let gemm = reference_gemm_f32(a, b, m, k, n).map_err(|e| match e {
        ReferenceError::AllocationFailed => PartError::AllocationFailed,
        ReferenceError::SizeOverflow => PartError::SizeOverflow,
        _ => PartError::LengthMismatch,
    })?;
    if second.len() != gemm.len() {
        return Err(PartError::LengthMismatch);
    }
    let add: Vec<f32> = gemm.iter().zip(second).map(|(g, s)| g + s).collect();
    let relu = add.iter().map(|&x| if x > 0.0 { x } else { 0.0 }).collect();
    Ok(FlowReference { gemm, add, relu })
}

/// クエリと文書の入力。
#[derive(Debug, Clone, PartialEq)]
struct BatchInputs {
    queries: Vec<f32>,
    docs: Vec<f32>,
}

/// `INPUT_SEED` の擬似乱数で、クエリ（`n_queries`×`dim`）の後に文書（`n_docs`×`dim`）を作る。
fn generate_inputs(scale: Scale) -> Result<BatchInputs, PartError> {
    let q_len = scale.query_len()?;
    let d_len = scale.doc_len()?;
    let mut rng = SplitMix64::new(INPUT_SEED);
    let queries: Vec<f32> = (0..q_len).map(|_| rng.next_signed_unit_f32()).collect();
    let docs: Vec<f32> = (0..d_len).map(|_| rng.next_signed_unit_f32()).collect();
    Ok(BatchInputs { queries, docs })
}

/// 得点の CPU の参照。クエリごと・文書ごとに、0 から `dim` の昇順に `mul_add` で積む。
fn reference_scores(scale: Scale, inputs: &BatchInputs) -> Result<Vec<f32>, PartError> {
    scale.check(1)?;
    if inputs.queries.len() != scale.query_len()? || inputs.docs.len() != scale.doc_len()? {
        return Err(PartError::LengthMismatch);
    }
    let mut out = Vec::with_capacity(scale.score_len()?);
    for q in inputs.queries.chunks_exact(scale.dim) {
        for doc in inputs.docs.chunks_exact(scale.dim) {
            let mut acc = 0.0f32;
            for (&x, &y) in q.iter().zip(doc) {
                acc = x.mul_add(y, acc);
            }
            out.push(acc);
        }
    }
    Ok(out)
}

/// 部分 Top-k の候補の枠をクエリごとに併合する。有限でない得点と `SENTINEL_INDEX` の枠を外し、得点の降順
/// （`total_cmp`）・同点は文書の番号の昇順に並べて、先頭 `k` 件を返す。
fn merge_candidates(
    vals: &[f32],
    idx: &[u32],
    n_queries: usize,
    k: usize,
) -> Result<Vec<Vec<TopKEntry>>, PartError> {
    check_k(k)?;
    let stride = (TOPK_THREADS as usize)
        .checked_mul(k)
        .ok_or(PartError::SizeOverflow)?;
    let total = stride
        .checked_mul(n_queries)
        .ok_or(PartError::SizeOverflow)?;
    if vals.len() != total || idx.len() != total {
        return Err(PartError::LengthMismatch);
    }
    let mut rows = Vec::with_capacity(n_queries);
    for (v_row, i_row) in vals.chunks_exact(stride).zip(idx.chunks_exact(stride)) {
        let mut entries: Vec<TopKEntry> = v_row
            .iter()
            .zip(i_row)
            .filter(|(v, i)| v.is_finite() && **i != SENTINEL_INDEX)
            .map(|(v, i)| TopKEntry::new(*i, *v))
            .collect();
        entries.sort_unstable_by(|a, b| {
            b.score()
                .total_cmp(&a.score())
                .then(a.slot().cmp(&b.slot()))
        });
        entries.truncate(k);
        rows.push(entries);
    }
    Ok(rows)
}

/// 2 つの列の差の絶対値の最大。長さが違えば `None`、差が NaN なら `+inf`。
fn max_abs_diff(a: &[f32], b: &[f32]) -> Option<f32> {
    if a.len() != b.len() {
        return None;
    }
    let mut max = 0.0f32;
    for (x, y) in a.iter().zip(b) {
        let d = (x - y).abs();
        if d.is_nan() {
            return Some(f32::INFINITY);
        }
        max = max.max(d);
    }
    Some(max)
}

/// f32 の列の出力のバイト列（要素ごとの little endian の 4 バイト）。
fn f32_le_bytes(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// u32 の列の出力のバイト列（要素ごとの little endian の 4 バイト）。
fn u32_le_bytes(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 出力 1 つの行。`tag` の後に、要素数・バイト数・バイト列の sha256。
fn output_line(tag: &str, len: usize, bytes: &[u8]) -> String {
    format!(
        "output {tag} len={len} bytes={} sha256={}",
        bytes.len(),
        hex(&sha256_bytes(bytes))
    )
}

#[cfg(test)]
mod pure_tests {
    use fandhe_silicon_core::parity::gemm_inputs::{GemmGateRow, SplitMix64, generate_f32};

    use super::{
        ADD_ENTRY, ADD_SOURCE, ADDEND_SEED, EW_THREADS, GEMM_ENTRY, GEMM_SOURCE, INPUT_SEED, LARGE,
        Launch, MAX_K, PartError, RELU_ENTRY, RELU_SOURCE, SCORES_ENTRY, SCORES_SOURCE,
        SENTINEL_INDEX, SMALL, Scale, TILE, TOP_K, TOPK_ENTRY, TOPK_SOURCE, TOPK_THREADS, addend,
        elementwise_launch, f32_from_ne_bytes, f32_le_bytes, f32_ne_bytes, flow_reference,
        gemm_dims, gemm_launch, generate_inputs, max_abs_diff, merge_candidates, output_line,
        reference_scores, score_dims, scores_launch, topk_dims, topk_launch, u32_from_ne_bytes,
        u32_le_bytes,
    };

    fn words(bytes: &[u8]) -> Vec<u32> {
        u32_from_ne_bytes(bytes).expect("words")
    }

    #[test]
    fn flow_rows_have_their_input_and_addend_lengths() {
        for (row, (m, n, k)) in [
            (GemmGateRow::Odd37x41x53, (37, 41, 53)),
            (GemmGateRow::Sq512, (512, 512, 512)),
            (GemmGateRow::Sq2048, (2048, 2048, 2048)),
        ] {
            assert_eq!((row.m(), row.n(), row.k()), (m, n, k));
            let inputs = generate_f32(row).expect("inputs");
            assert_eq!((inputs.a().len(), inputs.b().len()), (m * k, k * n));
        }
        let second = addend(1517);
        assert_eq!(second.len(), 1517);
        let mut rng = SplitMix64::new(ADDEND_SEED);
        let head: Vec<u32> = (0..3)
            .map(|_| rng.next_signed_unit_f32().to_bits())
            .collect();
        assert_eq!(
            second[..3].iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            head
        );
        assert_eq!(addend(1517), second);
    }

    #[test]
    fn gemm_launch_covers_columns_and_rows_with_16x16_blocks() {
        assert_eq!(
            gemm_launch(37, 41),
            Ok(Launch {
                groups: [3, 3, 1],
                threads: [TILE, TILE, 1],
            })
        );
        assert_eq!(gemm_launch(512, 512).map(|l| l.groups), Ok([32, 32, 1]));
        assert_eq!(gemm_launch(2048, 2048).map(|l| l.groups), Ok([128, 128, 1]));
        assert_eq!(gemm_launch(usize::MAX, 1), Err(PartError::SizeOverflow));
    }

    #[test]
    fn elementwise_launch_uses_256_threads_and_rejects_zero() {
        assert_eq!(
            elementwise_launch(1517),
            Ok(Launch {
                groups: [6, 1, 1],
                threads: [EW_THREADS, 1, 1],
            })
        );
        assert_eq!(
            elementwise_launch(262_144).map(|l| l.groups),
            Ok([1024, 1, 1])
        );
        assert_eq!(
            elementwise_launch(4_194_304).map(|l| l.groups),
            Ok([16384, 1, 1])
        );
        assert_eq!(elementwise_launch(0), Err(PartError::LengthMismatch));
        assert_eq!(elementwise_launch(usize::MAX), Err(PartError::SizeOverflow));
    }

    #[test]
    fn batch_launch_shapes_and_scale_checks() {
        assert_eq!(
            scores_launch(SMALL),
            Ok(Launch {
                groups: [1250, 4, 1],
                threads: [TILE, TILE, 1],
            })
        );
        assert_eq!(scores_launch(LARGE).map(|l| l.groups), Ok([6250, 4, 1]));
        assert_eq!(
            topk_launch(LARGE, TOP_K),
            Ok(Launch {
                groups: [64, 1, 1],
                threads: [TOPK_THREADS, 1, 1],
            })
        );
        assert_eq!(topk_launch(SMALL, 0), Err(PartError::InvalidK));
        assert_eq!(topk_launch(SMALL, MAX_K + 1), Err(PartError::InvalidK));
        let empty = Scale {
            n_docs: 0,
            dim: 128,
            n_queries: 64,
        };
        assert_eq!(scores_launch(empty), Err(PartError::EmptyScale));
        let wide = Scale {
            n_docs: usize::MAX,
            dim: 1,
            n_queries: 1,
        };
        assert_eq!(scores_launch(wide), Err(PartError::SizeOverflow));
        assert_eq!(
            (SMALL.label().as_str(), LARGE.label().as_str()),
            ("20000:128:64", "100000:128:64")
        );
    }

    #[test]
    fn each_dispatch_takes_one_constant_of_packed_u32() {
        assert_eq!(
            words(&gemm_dims(37, 53, 41).expect("gemm")),
            vec![37, 41, 53]
        );
        assert_eq!(gemm_dims(37, 53, 41).map(|b| b.len()), Ok(12));
        assert_eq!(
            words(&score_dims(LARGE).expect("scores")),
            vec![100_000, 128, 64]
        );
        assert_eq!(
            words(&topk_dims(SMALL, TOP_K).expect("topk")),
            vec![20_000, 10]
        );
        assert_eq!(topk_dims(SMALL, 0), Err(PartError::InvalidK));
        assert_eq!(gemm_dims(usize::MAX, 1, 1), Err(PartError::SizeOverflow));
        assert_eq!(gemm_dims(65_536, 65_536, 1), Err(PartError::SizeOverflow));
        assert_eq!(gemm_dims(1, 65_536, 65_536), Err(PartError::SizeOverflow));
    }

    #[test]
    fn flow_reference_is_ascending_mul_add_then_add_then_relu() {
        let e = 2.0f32.powi(-13);
        let a = [1.0 + e, 1.0, -3.0, 0.5];
        let b = [1.0 + e, 2.0, -1.0, -4.0];
        let second = [-1.0, 0.0, 6.0, -1.0];
        let got = flow_reference(&a, &b, 2, 2, 2, &second).expect("reference");
        let ascending =
            |i: usize, j: usize| a[i * 2 + 1].mul_add(b[2 + j], a[i * 2].mul_add(b[j], 0.0));
        assert_eq!(
            got.gemm.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            [
                ascending(0, 0),
                ascending(0, 1),
                ascending(1, 0),
                ascending(1, 1)
            ]
            .iter()
            .map(|v| v.to_bits())
            .collect::<Vec<_>>()
        );
        // 0 から昇順に積むと 2^-12 で、逆の順に積むと 2^-12 + 2^-26 になる。
        assert_eq!(got.gemm[0].to_bits(), 2.0f32.powi(-12).to_bits());
        assert_ne!(
            got.gemm[0].to_bits(),
            a[0].mul_add(b[0], a[1].mul_add(b[2], 0.0)).to_bits()
        );
        for i in 0..4 {
            assert_eq!(got.add[i].to_bits(), (got.gemm[i] + second[i]).to_bits());
        }
        assert!(got.add[2] > 0.0);
        assert_eq!(got.relu[2].to_bits(), got.add[2].to_bits());
        for i in [0, 1, 3] {
            assert!(got.add[i] < 0.0);
            assert_eq!(got.relu[i].to_bits(), 0.0f32.to_bits());
        }
        let nan = flow_reference(&[f32::NAN], &[1.0], 1, 1, 1, &[0.0]).expect("nan");
        assert_eq!(nan.relu[0].to_bits(), 0.0f32.to_bits());
        let neg_zero = flow_reference(&[0.0], &[1.0], 1, 1, 1, &[-0.0]).expect("zero");
        assert_eq!(neg_zero.relu[0].to_bits(), 0.0f32.to_bits());
        assert_eq!(
            flow_reference(&a, &b, 2, 2, 2, &second[..3]),
            Err(PartError::LengthMismatch)
        );
        assert_eq!(
            flow_reference(&a[..3], &b, 2, 2, 2, &second),
            Err(PartError::LengthMismatch)
        );
    }

    #[test]
    fn scores_reference_and_inputs_are_deterministic() {
        let tiny = Scale {
            n_docs: 2,
            dim: 2,
            n_queries: 1,
        };
        let e = 2.0f32.powi(-13);
        let inputs = super::BatchInputs {
            queries: vec![1.0 + e, 1.0],
            docs: vec![1.0 + e, -1.0, 2.0, 3.0],
        };
        let got = reference_scores(tiny, &inputs).expect("scores");
        let want0 = 1.0f32.mul_add(-1.0, (1.0f32 + e).mul_add(1.0 + e, 0.0));
        let want1 = 1.0f32.mul_add(3.0, (1.0f32 + e).mul_add(2.0, 0.0));
        assert_eq!(
            got.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            vec![want0.to_bits(), want1.to_bits()]
        );
        let short = super::BatchInputs {
            queries: vec![1.0],
            docs: vec![1.0, 2.0, 3.0, 4.0],
        };
        assert_eq!(
            reference_scores(tiny, &short),
            Err(PartError::LengthMismatch)
        );
        let small = generate_inputs(SMALL).expect("inputs");
        assert_eq!(
            (small.queries.len(), small.docs.len()),
            (64 * 128, 20_000 * 128)
        );
        let mut rng = SplitMix64::new(INPUT_SEED);
        assert_eq!(
            small.queries[0].to_bits(),
            rng.next_signed_unit_f32().to_bits()
        );
        assert_eq!(generate_inputs(SMALL), Ok(small));
    }

    #[test]
    fn merge_candidates_drops_sentinels_and_orders_by_total_order_then_index() {
        let k = 2;
        let stride = TOPK_THREADS as usize * k;
        let mut vals = vec![f32::NEG_INFINITY; stride];
        let mut idx = vec![SENTINEL_INDEX; stride];
        vals[0] = 0.0;
        idx[0] = 7;
        vals[2] = -0.0;
        idx[2] = 1;
        vals[4] = 0.0;
        idx[4] = 3;
        vals[6] = f32::NAN;
        idx[6] = 0;
        let got = merge_candidates(&vals, &idx, 1, k).expect("merge");
        assert_eq!(
            got[0]
                .iter()
                .map(|e| (e.slot(), e.score_bits()))
                .collect::<Vec<_>>(),
            vec![(3, 0.0f32.to_bits()), (7, 0.0f32.to_bits())]
        );
        assert_eq!(
            merge_candidates(&vals[..stride - 1], &idx, 1, k).err(),
            Some(PartError::LengthMismatch)
        );
        assert_eq!(
            merge_candidates(&vals, &idx, 1, 0).err(),
            Some(PartError::InvalidK)
        );
        assert_eq!(
            merge_candidates(&vals, &idx, 1, 1).err(),
            Some(PartError::LengthMismatch)
        );
    }

    #[test]
    fn byte_conversions_and_the_output_line() {
        let values = [1.5_f32, -0.0, f32::NAN, f32::INFINITY];
        let back = f32_from_ne_bytes(&f32_ne_bytes(&values)).expect("f32");
        assert_eq!(
            back.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            values.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
        );
        assert_eq!(f32_from_ne_bytes(&[0, 0, 0]), Err(PartError::InvalidBytes));
        assert_eq!(u32_from_ne_bytes(&[0, 0]), Err(PartError::InvalidBytes));
        let bytes = f32_le_bytes(&[1.0, -0.0]);
        assert_eq!(bytes, vec![0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00, 0x80]);
        assert_eq!(
            output_line("flow=a shape=odd37x41x53 stage=gemm", 2, &bytes),
            "output flow=a shape=odd37x41x53 stage=gemm len=2 bytes=8 sha256=0cd40d287b3669a987311a242f957a55c86c626a988a6f0136e0b627684c9fdb"
        );
        assert_eq!(
            u32_le_bytes(&[1, SENTINEL_INDEX]),
            vec![1, 0, 0, 0, 0xff, 0xff, 0xff, 0xff]
        );
        assert_eq!(max_abs_diff(&[1.0, 2.0], &[1.0, 2.5]), Some(0.5));
        assert_eq!(max_abs_diff(&[1.0], &[f32::NAN]), Some(f32::INFINITY));
        assert_eq!(max_abs_diff(&[1.0], &[]), None);
    }

    #[test]
    fn kernel_sources_declare_their_entries_without_headers() {
        for (source, entry) in [
            (GEMM_SOURCE, GEMM_ENTRY),
            (ADD_SOURCE, ADD_ENTRY),
            (RELU_SOURCE, RELU_ENTRY),
            (SCORES_SOURCE, SCORES_ENTRY),
            (TOPK_SOURCE, TOPK_ENTRY),
        ] {
            let decl = format!("extern \"C\" __global__ void {entry}(");
            assert_eq!(source.matches(decl.as_str()).count(), 1, "{entry}");
            assert_eq!(source.matches("extern \"C\"").count(), 1, "{entry}");
            assert_eq!(source.matches("#include").count(), 0, "{entry}");
        }
        assert_eq!(
            [GEMM_ENTRY, ADD_ENTRY, RELU_ENTRY, SCORES_ENTRY, TOPK_ENTRY],
            [
                "gemm_tiled",
                "ew_add_f32",
                "ew_relu_f32",
                "batch_scores",
                "batch_topk_partial"
            ]
        );
        assert_eq!(TOPK_SOURCE.matches("#define MAX_K 16").count(), 1);
        assert_eq!(MAX_K, 16);
    }
}

/// device に投入して待ち、出力を読む部分と、それを使う `#[ignore]` 付きの試験。
mod device {
    use std::sync::mpsc;
    use std::time::Duration;

    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
    };
    use fandhe_silicon_core::error::{CompletionState, ContractError};
    use fandhe_silicon_core::execution::{
        Binding, BindingLayout, CommandEncoder, ConstantBinding, PipelineHandle, PipelineInput,
        ThreadgroupMemory,
    };
    use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
    use fandhe_silicon_core::parity::gemm_inputs::{GemmGateRow, GemmInputsF32, generate_f32};
    use fandhe_silicon_core::parity::tolerance::{T1, compare_f32};
    use fandhe_silicon_core::parity::topk::{compare_topk, reference_topk_f32};
    use fandhe_silicon_core::test_frame::{
        Declaration, Label, MachineCombination, RunResult, RunSetting, Subject, Verdict,
        judge_and_export,
    };

    use super::{
        ADD_ENTRY, ADD_SOURCE, BatchInputs, FlowReference, GEMM_ENTRY, GEMM_SOURCE, LARGE, Launch,
        PartError, RELU_ENTRY, RELU_SOURCE, SCORES_ENTRY, SCORES_SOURCE, SMALL, Scale, TOP_K,
        TOPK_ENTRY, TOPK_SOURCE, addend, elementwise_launch, f32_from_ne_bytes, f32_le_bytes,
        f32_ne_bytes, flow_reference, gemm_dims, gemm_launch, generate_inputs, max_abs_diff,
        merge_candidates, output_line, reference_scores, score_dims, scores_launch, topk_dims,
        topk_launch, u32_from_ne_bytes, u32_le_bytes,
    };
    use crate::backend_cuda::CudaDeviceProvider;

    /// 各試験の device の部分（device の作成から最後の比べまで）の上限。入力と CPU の参照はその前に作る。
    const LIMIT: Duration = Duration::from_secs(60);
    /// 1 回の投入の完了を待つ上限。
    const WAIT: Duration = Duration::from_secs(10);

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
            PartError::EmptyScale => "empty-scale",
            PartError::LengthMismatch => "length-mismatch",
            PartError::InvalidK => "invalid-k",
            PartError::InvalidBytes => "invalid-bytes",
            PartError::AllocationFailed => "allocation-failed",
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
                "cuda-c" => "artifact-rejected-cuda-c",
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

    /// `CudaC` でパイプラインを作る。配置は slot 0 から `slots - 1` まで（束縛の後ろに定数 1 個）。
    fn pipeline(
        device: &dyn Device,
        source: &str,
        entry: &str,
        slots: u32,
    ) -> Result<PipelineHandle, RunError> {
        let compute = device
            .compute()
            .ok_or_else(|| err("compute", "no-compute"))?;
        compute
            .create_pipeline(
                PipelineInput::CudaC {
                    source,
                    entry_point: entry,
                },
                &BindingLayout::new((0..slots).collect()),
            )
            .map_err(|e| err("pipeline", error_kind(&e)))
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

    /// 4 バイトの要素 `len` 個を収めるバイト数。
    fn word_bytes(step: &'static str, len: usize) -> Result<usize, RunError> {
        len.checked_mul(4).ok_or_else(|| err(step, "size-overflow"))
    }

    /// 1 件の dispatch を記録先に積む。束縛の slot は `buffers` の並びの番号で、定数 1 個はその直後の slot。
    fn record(
        device: &dyn Device,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        buffers: &[&BufferHandle],
        constant: &[u8],
        launch: Launch,
    ) -> Result<(), RunError> {
        let bindings: Vec<Binding<'_>> = buffers
            .iter()
            .zip(0u32..)
            .map(|(buf, slot)| Binding::new(slot, buf, 0))
            .collect();
        let slot = u32::try_from(buffers.len()).map_err(|_| err("layout", "size-overflow"))?;
        let consts = [ConstantBinding::new(slot, constant)];
        let tg: Vec<ThreadgroupMemory> = Vec::new();
        device
            .queue()
            .dispatch_ex(
                encoder,
                pipeline,
                &bindings,
                &consts,
                launch.groups,
                launch.threads,
                &tg,
            )
            .map_err(|e| err("dispatch", error_kind(&e)))
    }

    /// 記録先を投入し、`WAIT` まで完了を待って、完了していることを確かめる。
    fn submit_and_wait(device: &dyn Device, encoder: CommandEncoder) -> Result<(), RunError> {
        let queue = device.queue();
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

    fn read_f32(device: &dyn Device, buf: &BufferHandle, len: usize) -> Result<Vec<f32>, RunError> {
        let bytes = word_bytes("download", len)?;
        f32_from_ne_bytes(&read_bytes(device, buf, bytes)?).map_err(|e| part("convert", e))
    }

    fn read_u32(device: &dyn Device, buf: &BufferHandle, len: usize) -> Result<Vec<u32>, RunError> {
        let bytes = word_bytes("download", len)?;
        u32_from_ne_bytes(&read_bytes(device, buf, bytes)?).map_err(|e| part("convert", e))
    }

    /// GEMM→加算→Relu の 3 段の出力。
    struct FlowOutputs {
        gemm: Vec<f32>,
        add: Vec<f32>,
        relu: Vec<f32>,
    }

    /// GEMM→加算→Relu を流す。確保したバッファは成否に関わらず解放する。
    fn run_flow(
        device: &dyn Device,
        row: GemmGateRow,
        inputs: &GemmInputsF32,
        second: &[f32],
    ) -> Result<FlowOutputs, RunError> {
        let mut held: Vec<BufferHandle> = Vec::new();
        let result = flow_body(device, row, inputs, second, &mut held);
        for buf in held {
            device.memory().free(buf);
        }
        result
    }

    /// 6 つのバッファ（`a`・`b`・GEMM の出力・第 2 項・加算の出力・Relu の出力）を確保し、3 つの dispatch を
    /// 1 つの記録先に続けて記録して 1 回で投入する。途中では読み戻さず、完了の後に 3 つの出力を読む。
    fn flow_body(
        device: &dyn Device,
        row: GemmGateRow,
        inputs: &GemmInputsF32,
        second: &[f32],
        held: &mut Vec<BufferHandle>,
    ) -> Result<FlowOutputs, RunError> {
        let len = row
            .m()
            .checked_mul(row.n())
            .ok_or_else(|| err("shape", "size-overflow"))?;
        if second.len() != len {
            return Err(part("shape", PartError::LengthMismatch));
        }
        let gemm_l = gemm_launch(row.m(), row.n()).map_err(|e| part("shape", e))?;
        let ew_l = elementwise_launch(len).map_err(|e| part("shape", e))?;
        let dims = gemm_dims(row.m(), row.k(), row.n()).map_err(|e| part("shape", e))?;
        let numel = super::to_u32(len)
            .map(|n| n.to_ne_bytes())
            .map_err(|e| part("shape", e))?;
        let out_bytes = word_bytes("shape", len)?;

        let gemm_p = pipeline(device, GEMM_SOURCE, GEMM_ENTRY, 4)?;
        let add_p = pipeline(device, ADD_SOURCE, ADD_ENTRY, 4)?;
        let relu_p = pipeline(device, RELU_SOURCE, RELU_ENTRY, 3)?;

        let a = alloc_with(device, inputs.a(), held)?;
        let b = alloc_with(device, inputs.b(), held)?;
        let c = alloc(device, out_bytes, held)?;
        let s = alloc_with(device, second, held)?;
        let d = alloc(device, out_bytes, held)?;
        let r = alloc(device, out_bytes, held)?;

        let mut encoder = device.queue().create_encoder();
        record(
            device,
            &mut encoder,
            &gemm_p,
            &[&held[a], &held[b], &held[c]],
            &dims,
            gemm_l,
        )?;
        record(
            device,
            &mut encoder,
            &add_p,
            &[&held[c], &held[s], &held[d]],
            &numel,
            ew_l,
        )?;
        record(
            device,
            &mut encoder,
            &relu_p,
            &[&held[d], &held[r]],
            &numel,
            ew_l,
        )?;
        submit_and_wait(device, encoder)?;
        Ok(FlowOutputs {
            gemm: read_f32(device, &held[c], len)?,
            add: read_f32(device, &held[d], len)?,
            relu: read_f32(device, &held[r], len)?,
        })
    }

    /// バッチの積和→部分 Top-k の出力（得点と候補の枠）。
    struct BatchOutputs {
        scores: Vec<f32>,
        cand_vals: Vec<f32>,
        cand_idx: Vec<u32>,
    }

    /// バッチの積和→部分 Top-k を流す。確保したバッファは成否に関わらず解放する。
    fn run_batch(
        device: &dyn Device,
        scale: Scale,
        inputs: &BatchInputs,
    ) -> Result<BatchOutputs, RunError> {
        let mut held: Vec<BufferHandle> = Vec::new();
        let result = batch_body(device, scale, inputs, &mut held);
        for buf in held {
            device.memory().free(buf);
        }
        result
    }

    /// 5 つのバッファ（クエリ・文書・得点・候補の得点・候補の番号）を確保し、2 つの dispatch を 1 つの記録先に
    /// 続けて記録して 1 回で投入する。途中では読み戻さず、完了の後に得点と候補の枠を読む。
    fn batch_body(
        device: &dyn Device,
        scale: Scale,
        inputs: &BatchInputs,
        held: &mut Vec<BufferHandle>,
    ) -> Result<BatchOutputs, RunError> {
        let score_l = scores_launch(scale).map_err(|e| part("shape", e))?;
        let topk_l = topk_launch(scale, TOP_K).map_err(|e| part("shape", e))?;
        let s_dims = score_dims(scale).map_err(|e| part("shape", e))?;
        let t_dims = topk_dims(scale, TOP_K).map_err(|e| part("shape", e))?;
        let score_len = scale.score_len().map_err(|e| part("shape", e))?;
        let cand_len = scale.candidate_len(TOP_K).map_err(|e| part("shape", e))?;
        let score_bytes = word_bytes("shape", score_len)?;
        let cand_bytes = word_bytes("shape", cand_len)?;

        let scores_p = pipeline(device, SCORES_SOURCE, SCORES_ENTRY, 4)?;
        let topk_p = pipeline(device, TOPK_SOURCE, TOPK_ENTRY, 4)?;

        let q = alloc_with(device, &inputs.queries, held)?;
        let d = alloc_with(device, &inputs.docs, held)?;
        let s = alloc(device, score_bytes, held)?;
        let v = alloc(device, cand_bytes, held)?;
        let i = alloc(device, cand_bytes, held)?;

        let mut encoder = device.queue().create_encoder();
        record(
            device,
            &mut encoder,
            &scores_p,
            &[&held[q], &held[d], &held[s]],
            &s_dims,
            score_l,
        )?;
        record(
            device,
            &mut encoder,
            &topk_p,
            &[&held[s], &held[v], &held[i]],
            &t_dims,
            topk_l,
        )?;
        submit_and_wait(device, encoder)?;
        Ok(BatchOutputs {
            scores: read_f32(device, &held[s], score_len)?,
            cand_vals: read_f32(device, &held[v], cand_len)?,
            cand_idx: read_u32(device, &held[i], cand_len)?,
        })
    }

    fn subject(test_id: &str, behavior: &str, thresholds: &[&str]) -> Subject {
        Subject::from_parts(test_id, &[behavior], thresholds).expect("subject")
    }

    /// 試験の枠で判定して書き出し、OK でなければ失敗にする。
    fn judge(subject: &Subject, body: impl FnOnce() -> Verdict) {
        let declaration =
            Declaration::from_parts(&[MachineCombination::CudaNodeB], &[]).expect("declaration");
        let setting = RunSetting::from_env();
        let outcome = judge_and_export(subject, &declaration, &setting, |_| {
            RunResult::Verdict(body())
        })
        .expect("export failed");
        assert_eq!(outcome.label(), &Label::Ok);
    }

    /// 1 つの形状の GEMM→加算→Relu を流し、3 段の出力がどれも CPU の参照と T-1 で一致するときだけ `Match`。
    /// 段ごとに比べの行と出力の行を出す。入力と参照は上限の外で作る。
    fn flow_case(test_id: &'static str, row: GemmGateRow) {
        let inputs = generate_f32(row).expect("inputs");
        let second = addend(row.m() * row.n());
        let expected: FlowReference =
            flow_reference(inputs.a(), inputs.b(), row.m(), row.k(), row.n(), &second)
                .expect("reference");
        within(move || {
            judge(&subject(test_id, "ART-80", &["t-1"]), || {
                let device = match open_device() {
                    Ok(d) => d,
                    Err(e) => {
                        println!("{e}");
                        return Verdict::Mismatch;
                    }
                };
                let out = match run_flow(&*device, row, &inputs, &second) {
                    Ok(o) => o,
                    Err(e) => {
                        println!("{e}");
                        return Verdict::Mismatch;
                    }
                };
                let mut all = Verdict::Match;
                for (stage, want, got) in [
                    ("gemm", &expected.gemm, &out.gemm),
                    ("add", &expected.add, &out.add),
                    ("relu", &expected.relu, &out.relu),
                ] {
                    let v = match compare_f32(want, got, T1) {
                        Ok(cmp) => Verdict::from(&cmp),
                        Err(_) => Verdict::Mismatch,
                    };
                    let tag = format!("flow=a shape={} stage={stage}", row.name());
                    println!(
                        "{tag} len={} max_abs_diff={:?} verdict={v:?}",
                        got.len(),
                        max_abs_diff(want, got)
                    );
                    println!("{}", output_line(&tag, got.len(), &f32_le_bytes(got)));
                    if v != Verdict::Match {
                        all = Verdict::Mismatch;
                    }
                }
                all
            });
        });
    }

    /// 1 つの規模のバッチの積和→部分 Top-k を流す。得点が CPU の参照と T-1 で一致し、候補の併合がクエリごとに
    /// 同じ GPU の得点の全量からの Top-k とビット同一（T-2）で、全クエリがそろうときだけ `Match`。
    /// 比べの行と、得点・候補の番号・候補の得点の出力の行を出す。入力と参照は上限の外で作る。
    fn batch_case(test_id: &'static str, scale: Scale) {
        let inputs = generate_inputs(scale).expect("inputs");
        let expected = reference_scores(scale, &inputs).expect("reference scores");
        within(move || {
            judge(&subject(test_id, "ART-80", &["t-1", "t-2"]), || {
                let device = match open_device() {
                    Ok(d) => d,
                    Err(e) => {
                        println!("{e}");
                        return Verdict::Mismatch;
                    }
                };
                let out = match run_batch(&*device, scale, &inputs) {
                    Ok(o) => o,
                    Err(e) => {
                        println!("{e}");
                        return Verdict::Mismatch;
                    }
                };
                let tag = format!("flow=b scale={}", scale.label());
                for (kind, len, bytes) in [
                    ("scores", out.scores.len(), f32_le_bytes(&out.scores)),
                    (
                        "candidates_idx",
                        out.cand_idx.len(),
                        u32_le_bytes(&out.cand_idx),
                    ),
                    (
                        "candidates_score",
                        out.cand_vals.len(),
                        f32_le_bytes(&out.cand_vals),
                    ),
                ] {
                    println!(
                        "{}",
                        output_line(&format!("{tag} kind={kind}"), len, &bytes)
                    );
                }
                let scores_v = match compare_f32(&expected, &out.scores, T1) {
                    Ok(cmp) => Verdict::from(&cmp),
                    Err(_) => Verdict::Mismatch,
                };
                let merged =
                    match merge_candidates(&out.cand_vals, &out.cand_idx, scale.n_queries, TOP_K) {
                        Ok(m) => m,
                        Err(e) => {
                            println!("merge failed: {e}");
                            return Verdict::Mismatch;
                        }
                    };
                let mut matched = 0usize;
                for (q, got) in merged.iter().enumerate() {
                    let Some(row) = out.scores.get(q * scale.n_docs..(q + 1) * scale.n_docs) else {
                        continue;
                    };
                    let Ok(want) = reference_topk_f32(row, TOP_K) else {
                        continue;
                    };
                    if let Ok(cmp) = compare_topk(&want, got)
                        && cmp.is_match()
                    {
                        matched += 1;
                    }
                }
                let topk_ok = matched == scale.n_queries && merged.len() == scale.n_queries;
                let verdict = if scores_v == Verdict::Match && topk_ok {
                    Verdict::Match
                } else {
                    Verdict::Mismatch
                };
                println!(
                    "{tag} k={TOP_K} scores_max_abs_diff={:?} topk_matched={matched}/{} verdict={verdict:?}",
                    max_abs_diff(&expected, &out.scores),
                    scale.n_queries
                );
                verdict
            });
        });
    }

    // ART-80
    /// 37×41×53 の GEMM→加算→Relu の 3 段が CPU の参照と一致する。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn cudac_gemm_add_relu_odd_matches_reference() {
        flow_case("cuda_cudac_flow_a_odd", GemmGateRow::Odd37x41x53);
    }

    // ART-80
    /// 512×512×512 の GEMM→加算→Relu の 3 段が CPU の参照と一致する。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn cudac_gemm_add_relu_sq512_matches_reference() {
        flow_case("cuda_cudac_flow_a_sq512", GemmGateRow::Sq512);
    }

    // ART-80
    /// 2048×2048×2048 の GEMM→加算→Relu の 3 段が CPU の参照と一致する。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn cudac_gemm_add_relu_sq2048_matches_reference() {
        flow_case("cuda_cudac_flow_a_sq2048", GemmGateRow::Sq2048);
    }

    // ART-80
    /// 文書 20000・次元 128・クエリ 64 の得点と部分 Top-k が参照と一致する。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn cudac_scores_and_topk_small_match_reference() {
        batch_case("cuda_cudac_flow_b_small", SMALL);
    }

    // ART-80
    /// 文書 100000・次元 128・クエリ 64 の得点と部分 Top-k が参照と一致する。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn cudac_scores_and_topk_large_match_reference() {
        batch_case("cuda_cudac_flow_b_large", LARGE);
    }
}
