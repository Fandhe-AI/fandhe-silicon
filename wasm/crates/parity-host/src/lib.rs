//! GEMM と部分 Top-k の 3 ケースずつ、要素ごと演算の 3 ケース、-0.0 を含む部分 Top-k の 6 ケース、特殊値の GEMM の 14 ケースの入力と、
//! host の `DefaultCpuOps::gemm_scalar`・`topk_partial_scalar`・`elementwise_scalar` の出力、特殊値の GEMM の CPU 参照をファイルに書く
//! host 側の道具（spec TASK-994・PARITY-20・TASK-996・TASK-997・TASK-2451 のポインタ）。
//! 特殊値の GEMM の 14 ケース、特殊値の要素ごと演算の 2 ケース、`topk-e-3` の 1 ケースは spec TASK-999 のポインタ。番兵が出る部分 Top-k の 1 ケースは spec TASK-2451 のポインタ。
//!
//! 別 workspace `wasm/` の member。`scripts/wasm-node-check.sh` が Node で glue の出力と比べるときに読むファイルを、
//! `wasm-parity-host gen <dir>` が `<dir>` に書く。入力の生成器は `fandhe-silicon-core` の `parity::gemm_inputs`・
//! `parity::case_inputs`（`test-support` の裏）、参照は `fandhe-silicon-contract` の `DefaultCpuOps` を使う。
//!
//! 書くファイルは GEMM の 3 ケースそれぞれの `.a.bin`・`.b.bin`・`.native-scalar.bin`（f32 のリトルエンディアン。
//! aarch64 で `neon` が有効なビルドでは `DefaultCpuOps::gemm_simd` の出力の `.native-neon.bin` も書き、manifest に
//! `native_neon_file`・`native_neon_sha256` を足す。TASK-995）、
//! 部分 Top-k の 3 ケースそれぞれの `.scores.bin`（f32 のリトルエンディアン）・`.native-scalar.bin`
//! （1 件が、スロット番号の u32、スコアの f32 のビット列の順のリトルエンディアン 8 バイト）、
//! 要素ごと演算の 3 ケースそれぞれの `.input.bin`・`.native-scalar.bin`（f32 のリトルエンディアン。
//! aarch64 で `neon` が有効なビルドでは `DefaultCpuOps::elementwise_simd` の出力の `.native-neon.bin` も書き、manifest に
//! `native_neon_file`・`native_neon_sha256` を足す。TASK-997）、
//! -0.0 を含む部分 Top-k の 6 ケースそれぞれの `.scores.bin`・`.native-scalar.bin`（部分 Top-k の 3 ケースと同じ形）と、
//! 特殊値の GEMM の 14 ケース（core の `CaseId::G01`〜`G13`・`E1`）それぞれの `.a.bin`・`.b.bin`・`.native-scalar.bin`・
//! `.cpu-reference.bin`（f32 のリトルエンディアン。最後は core の CPU 参照）と、
//! 特殊値の要素ごと演算の 2 ケース（core の `CaseId::E2` の入力）それぞれの `.input.bin`・`.native-scalar.bin`・`.cpu-reference.bin`
//! （f32 のリトルエンディアン。最後は `Relu` が core の CPU 参照、`AddScalar` が入力に定数を足した式の列）と、
//! `topk-e-3`（core の `CaseId::E3` の入力）の `.scores.bin`・`.native-scalar.bin`（部分 Top-k の 3 ケースと同じ形）と、
//! `topk-pad-after-one-finite`（core の `PAD_POSITION_INPUTS` の入力）の `.scores.bin`・`.native-scalar.bin`（部分 Top-k の 3 ケースと同じ形）と、
//! 行列積の和の順の確かめの 3 ケース（`order-gemm-*`）それぞれの `.a.bin`・`.b.bin`・`.native-scalar.bin`・`.cpu-reference.bin`・
//! `.simd128-order.bin`（f32 のリトルエンディアン。4 つ目は core の CPU 参照、5 つ目は [`simd128_order`] の出力。spec TASK-2447 のポインタ）と、
//! 0 次元の GEMM の 8 ケース（`zero-gemm-*`。TASK-2449 のポインタ）それぞれの `.a.bin`・`.b.bin`・`.native-scalar.bin`
//! （語数 0 のものは長さ 0。aarch64 で `neon` が有効なビルドでは `.native-neon.bin` も書く）と、
//! 連鎖（行列と query に `gemm_scalar`、続けて `topk_partial_scalar`。`chain-*`。TASK-1000 のポインタ）の `.a.bin`（行列）・`.b.bin`（query）・
//! `.native-scalar.bin`（部分 Top-k と同じ 8 バイトの記録）と、
//! 各ファイルの sha256 を持つ `manifest.json`。既存のファイルは上書きしない。

use std::ffi::OsString;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use fandhe_silicon_contract::cpu_ops::{CpuOps, DefaultCpuOps, UnaryElementwiseOp};
use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::parity::case_inputs::{CaseId, CaseInput, additional_topk_inputs};
use fandhe_silicon_core::parity::cpu_reference::reference_gemm_f32;
use fandhe_silicon_core::parity::gemm_inputs::{
    GEMM_INPUT_SEED, GemmGateRow, SplitMix64, generate_f32,
};
use fandhe_silicon_core::parity::topk_inputs::PAD_POSITION_INPUTS;

/// ケースの入力の出どころ。
#[derive(Debug, Clone, Copy)]
pub enum GemmCaseSource {
    /// 1 辺が `usize` の正方のケース。ケースごとに新しい生成器から `a`、続けて `b` を取る。
    Square(usize),
    /// 生成器の行から作るケース。
    GateRow(GemmGateRow),
    /// 1 辺が `usize` の正方のケース。新しい生成器を `u64` の数だけ進めてから `a`、続けて `b` を取る。
    SquareFrom(usize, u64),
}

/// ケースの表の 1 行。
#[derive(Debug, Clone, Copy)]
pub struct GemmCaseSpec {
    /// ファイル名の前半になるケース名（`[a-z0-9.-]` だけ）。
    pub name: &'static str,
    /// 入力の出どころ。
    pub source: GemmCaseSource,
}

/// 書き出す 3 ケース（64³・256³・37×41×53）。
pub const GEMM_CASES: [GemmCaseSpec; 3] = [
    GemmCaseSpec {
        name: "gemm-64",
        source: GemmCaseSource::Square(64),
    },
    GemmCaseSpec {
        name: "gemm-256",
        source: GemmCaseSource::Square(256),
    },
    GemmCaseSpec {
        name: "gemm-37x41x53",
        source: GemmCaseSource::GateRow(GemmGateRow::Odd37x41x53),
    },
];

/// 1 ケースの入力。`a` は m×k、`b` は k×n（行優先）。
#[derive(Debug, Clone)]
pub struct GemmCase {
    /// ケース名。
    pub name: &'static str,
    /// 行数。
    pub m: usize,
    /// 内積の長さ。
    pub k: usize,
    /// 列数。
    pub n: usize,
    /// 左の行列。
    pub a: Vec<f32>,
    /// 右の行列。
    pub b: Vec<f32>,
}

/// 実行の失敗。`Display` は固定の英語の文言で、パスの値を含まない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenError {
    /// 引数が `gen <dir>` の形でない。
    Usage,
    /// 出力先のディレクトリが無い。
    MissingDirectory,
    /// 書く予定の名前のファイルが既にある。
    FileExists,
    /// ファイルを書けなかった。
    WriteFailed,
    /// 入力を作れなかった。
    InputFailed,
    /// 出力・入力の列をバイト列に変換できなかった（長さの溢れか確保の失敗）。
    EncodeFailed,
    /// 参照の計算が `Err` を返した。
    NativeFailed,
    /// `gemm_simd` の参照の計算が `Err` を返した。
    NativeNeonFailed,
    /// 部分 Top-k の参照の計算が `Err` を返した。
    NativeTopkFailed,
    /// 要素ごと演算の参照の計算が `Err` を返した。
    NativeElementwiseFailed,
    /// `elementwise_simd` の参照の計算が `Err` を返した。
    NativeElementwiseNeonFailed,
    /// core の CPU 参照を作れなかった（`Err`、または f32 の出力でない）。
    CpuReferenceFailed,
    /// 0 次元の GEMM の出力が、空または全語 `+0.0` の期待と違う。
    ZeroDimsOutputMismatch,
}

impl fmt::Display for GenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            GenError::Usage => "usage: wasm-parity-host gen <dir>",
            GenError::MissingDirectory => "error: output directory does not exist",
            GenError::FileExists => "error: output file already exists",
            GenError::WriteFailed => "error: cannot write output file",
            GenError::InputFailed => "error: cannot generate inputs",
            GenError::EncodeFailed => "error: cannot encode outputs",
            GenError::NativeFailed => "error: native gemm_scalar failed",
            GenError::NativeNeonFailed => "error: native gemm_simd failed",
            GenError::NativeTopkFailed => "error: native topk_partial_scalar failed",
            GenError::NativeElementwiseFailed => "error: native elementwise_scalar failed",
            GenError::NativeElementwiseNeonFailed => "error: native elementwise_simd failed",
            GenError::CpuReferenceFailed => "error: cpu reference failed",
            GenError::ZeroDimsOutputMismatch => "error: zero-dimension gemm output is not all +0.0",
        };
        f.write_str(text)
    }
}

impl std::error::Error for GenError {}

/// 長さ `x * y` を返す。溢れたら入力を作れないものとして扱う。
fn checked_len(x: usize, y: usize) -> Result<usize, GenError> {
    x.checked_mul(y).ok_or(GenError::InputFailed)
}

/// 値 `value` を `len` 個並べた列を作る。確保できなければ `err` を返す（確保の失敗で panic しない）。
fn try_filled<T: Copy>(value: T, len: usize, err: GenError) -> Result<Vec<T>, GenError> {
    let mut v = Vec::new();
    v.try_reserve_exact(len).map_err(|_| err)?;
    v.resize(len, value);
    Ok(v)
}

/// 生成器から `len` 個の値を取る。確保できなければ入力を作れないものとして扱う。
fn try_square_values(rng: &mut SplitMix64, len: usize) -> Result<Vec<f32>, GenError> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(len)
        .map_err(|_| GenError::InputFailed)?;
    values.extend((0..len).map(|_| rng.next_signed_unit_f32()));
    Ok(values)
}

/// 表の 1 行から入力を作る。
pub fn build_case(spec: &GemmCaseSpec) -> Result<GemmCase, GenError> {
    match spec.source {
        GemmCaseSource::Square(size) => {
            let len = checked_len(size, size)?;
            let mut rng = SplitMix64::new(GEMM_INPUT_SEED);
            let a = try_square_values(&mut rng, len)?;
            let b = try_square_values(&mut rng, len)?;
            Ok(GemmCase {
                name: spec.name,
                m: size,
                k: size,
                n: size,
                a,
                b,
            })
        }
        GemmCaseSource::SquareFrom(size, skip) => {
            let len = checked_len(size, size)?;
            let mut rng = SplitMix64::new(GEMM_INPUT_SEED);
            rng.skip(skip);
            let a = try_square_values(&mut rng, len)?;
            let b = try_square_values(&mut rng, len)?;
            Ok(GemmCase {
                name: spec.name,
                m: size,
                k: size,
                n: size,
                a,
                b,
            })
        }
        GemmCaseSource::GateRow(row) => {
            let inputs = generate_f32(row).map_err(|_| GenError::InputFailed)?;
            Ok(GemmCase {
                name: spec.name,
                m: row.m(),
                k: row.k(),
                n: row.n(),
                a: inputs.a().to_vec(),
                b: inputs.b().to_vec(),
            })
        }
    }
}

/// 3 ケースの入力を作る。
pub fn build_cases() -> Result<Vec<GemmCase>, GenError> {
    GEMM_CASES.iter().map(build_case).collect()
}

/// 行列積の和の順の確かめの 3 ケース（64³・256³・37×41×53。spec TASK-2447 のポインタ）。256³ は生成器の
/// `2 * 64 * 64` 語の後から取る。
pub const GEMM_ORDER_CASES: [GemmCaseSpec; 3] = [
    GemmCaseSpec {
        name: "order-gemm-64",
        source: GemmCaseSource::Square(64),
    },
    GemmCaseSpec {
        name: "order-gemm-256",
        source: GemmCaseSource::SquareFrom(256, 2 * 64 * 64),
    },
    GemmCaseSpec {
        name: "order-gemm-37x41x53",
        source: GemmCaseSource::GateRow(GemmGateRow::Odd37x41x53),
    },
];

/// 行列積の和の順の確かめの 3 ケースの入力を作る。
pub fn build_order_cases() -> Result<Vec<GemmCase>, GenError> {
    GEMM_ORDER_CASES.iter().map(build_case).collect()
}

/// 各出力を、k を 4 つずつ 4 レーンの積と和（別の演算）で積み、4 レーンを先頭から順に足し、端数の k は昇順の
/// `f32::mul_add` で足した値（m×n）を host で返す（spec TASK-2447 のポインタ）。
/// 製品の `cpu_ops` を呼ばずに書いた式で、wasm32 の simd128 のビルドの `gemm_simd` の出力と語ごとのビットで比べる参照。
/// 長さが合わない入力は `Err`、出力を確保できない寸法は `Err(GenError::InputFailed)`。
pub fn simd128_order(case: &GemmCase) -> Result<Vec<f32>, GenError> {
    let (m, k, n) = (case.m, case.k, case.n);
    let out_len = checked_len(m, n)?;
    if case.a.len() != checked_len(m, k)? || case.b.len() != checked_len(k, n)? {
        return Err(GenError::InputFailed);
    }
    if out_len == 0 {
        // 出力が空なら繰り返す行が無い（m が巨大でも k = n = 0 などで空の出力をすぐ返す）。
        return Ok(Vec::new());
    }
    let k4 = k - k % 4;
    let mut out = try_filled(0.0f32, out_len, GenError::InputFailed)?;
    for i in 0..m {
        for j in 0..n {
            let mut lanes = [0.0f32; 4];
            for p in (0..k4).step_by(4) {
                for (q, lane) in lanes.iter_mut().enumerate() {
                    let product = case.a[i * k + p + q] * case.b[(p + q) * n + j];
                    *lane += product;
                }
            }
            let mut sum = ((lanes[0] + lanes[1]) + lanes[2]) + lanes[3];
            for p in k4..k {
                sum = case.a[i * k + p].mul_add(case.b[p * n + j], sum);
            }
            out[i * n + j] = sum;
        }
    }
    Ok(out)
}

/// core の CPU 参照（`reference_gemm_f32`）の出力（m×n）を返す。`Err` は `CpuReferenceFailed`。
pub fn gemm_cpu_reference(case: &GemmCase) -> Result<Vec<f32>, GenError> {
    reference_gemm_f32(&case.a, &case.b, case.m, case.k, case.n)
        .map_err(|_| GenError::CpuReferenceFailed)
}

/// `DefaultCpuOps::gemm_scalar` の出力（m×n）を返す。
pub fn native_scalar(case: &GemmCase) -> Result<Vec<f32>, GenError> {
    let mut out = try_filled(0.0f32, checked_len(case.m, case.n)?, GenError::NativeFailed)?;
    DefaultCpuOps
        .gemm_scalar(&case.a, &case.b, case.m, case.k, case.n, &mut out)
        .map_err(|_| GenError::NativeFailed)?;
    Ok(out)
}

/// `DefaultCpuOps::gemm_simd` の出力（m×n）を返す。aarch64 で `neon` が有効なビルドでだけ在る
/// （`native-neon` の参照。TASK-995）。
#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
pub fn native_neon(case: &GemmCase) -> Result<Vec<f32>, GenError> {
    let mut out = try_filled(
        0.0f32,
        checked_len(case.m, case.n)?,
        GenError::NativeNeonFailed,
    )?;
    DefaultCpuOps
        .gemm_simd(&case.a, &case.b, case.m, case.k, case.n, &mut out)
        .map_err(|_| GenError::NativeNeonFailed)?;
    Ok(out)
}

/// `native-neon` の参照のファイルと manifest の 2 行（`native_neon_file`・`native_neon_sha256`）。
/// aarch64 で `neon` が有効なビルドでだけ `Some` を返す。
#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
fn neon_reference(case: &GemmCase) -> Result<Option<(OutFile, [String; 2])>, GenError> {
    let bytes = f32_le_bytes(&native_neon(case)?)?;
    let name = format!("{}.native-neon.bin", case.name);
    let lines = [
        format!("      \"native_neon_file\": \"{name}\""),
        format!(
            "      \"native_neon_sha256\": \"{}\"",
            hex(&sha256_bytes(&bytes))
        ),
    ];
    Ok(Some((OutFile { name, bytes }, lines)))
}

/// `native-neon` の参照を持たないビルドでは、ファイルも鍵も書かない。
#[cfg(not(all(target_arch = "aarch64", target_feature = "neon")))]
fn neon_reference(_case: &GemmCase) -> Result<Option<(OutFile, [String; 2])>, GenError> {
    Ok(None)
}

/// 部分 Top-k のケースの入力の作り方。どれもケースごとに新しい `SplitMix64::new(GEMM_INPUT_SEED)` から作る。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopkInput {
    /// `next_signed_unit_f32` を件数だけ取る。
    Batch,
    /// 添字 `i` が `i % 10 == 3` なら `0.0`（生成器を進めない）、それ以外は `((next_u64() >> 61) as f32) + 1.0`。
    Ties,
    /// `Batch` と同じ列の添字 5・17・30・77 を、NaN・負の NaN（`0xffc0_0000`）・`+Inf`・`-Inf` に置く。
    NonFinite,
}

/// 部分 Top-k のケースの表の 1 行。
#[derive(Debug, Clone, Copy)]
pub struct TopkCaseSpec {
    /// ファイル名の前半になるケース名（`[a-z0-9.-]` だけ）。
    pub name: &'static str,
    /// スコアの件数。
    pub len: usize,
    /// 取り出す件数。
    pub k: usize,
    /// 入力の作り方。
    pub input: TopkInput,
}

/// 書き出す部分 Top-k の 3 ケース（spec PARITY-22 のポインタ）。
pub const TOPK_CASES: [TopkCaseSpec; 3] = [
    TopkCaseSpec {
        name: "topk-batch",
        len: 20_000,
        k: 64,
        input: TopkInput::Batch,
    },
    TopkCaseSpec {
        name: "topk-ties",
        len: 200,
        k: 10,
        input: TopkInput::Ties,
    },
    TopkCaseSpec {
        name: "topk-nonfinite",
        len: 200,
        k: 10,
        input: TopkInput::NonFinite,
    },
];

/// 部分 Top-k の 1 ケースの入力。
#[derive(Debug, Clone)]
pub struct TopkCase {
    /// ケース名。
    pub name: &'static str,
    /// 取り出す件数。
    pub k: usize,
    /// スコアの列。
    pub scores: Vec<f32>,
}

/// `TopkInput::NonFinite` で差し込む（添字, ビット列）。
const NON_FINITE_SLOTS: [(usize, u32); 4] = [
    (5, 0x7fc0_0000),
    (17, 0xffc0_0000),
    (30, 0x7f80_0000),
    (77, 0xff80_0000),
];

/// 表の 1 行から部分 Top-k の入力を作る。
pub fn build_topk_case(spec: &TopkCaseSpec) -> Result<TopkCase, GenError> {
    let mut rng = SplitMix64::new(GEMM_INPUT_SEED);
    let mut scores: Vec<f32> = match spec.input {
        TopkInput::Batch | TopkInput::NonFinite => try_square_values(&mut rng, spec.len)?,
        TopkInput::Ties => {
            let mut values = Vec::new();
            values
                .try_reserve_exact(spec.len)
                .map_err(|_| GenError::InputFailed)?;
            for i in 0..spec.len {
                values.push(if i % 10 == 3 {
                    0.0
                } else {
                    ((rng.next_u64() >> 61) as f32) + 1.0
                });
            }
            values
        }
    };
    if spec.input == TopkInput::NonFinite {
        for (index, word) in NON_FINITE_SLOTS {
            *scores.get_mut(index).ok_or(GenError::InputFailed)? = f32::from_bits(word);
        }
    }
    Ok(TopkCase {
        name: spec.name,
        k: spec.k,
        scores,
    })
}

/// 部分 Top-k の 3 ケースの入力を作る。
pub fn build_topk_cases() -> Result<Vec<TopkCase>, GenError> {
    TOPK_CASES.iter().map(build_topk_case).collect()
}

/// -0.0 を含む部分 Top-k のケースの入力の出どころ。
#[derive(Debug, Clone, Copy)]
pub enum SignedZeroSource {
    /// core の `CaseId::E4` の入力。
    CaseE4,
    /// core の `CaseId::E4` の入力のスコアに、指定した k を組み合わせたもの。
    CaseE4WithK(usize),
    /// core の `additional_topk_inputs()` のうち、同じ名前の入力。
    Additional(&'static str),
}

/// -0.0 を含む部分 Top-k のケースの表の 1 行。
#[derive(Debug, Clone, Copy)]
pub struct SignedZeroCaseSpec {
    /// ファイル名の前半になるケース名（`[a-z0-9.-]` だけ）。
    pub name: &'static str,
    /// 入力の出どころ。
    pub source: SignedZeroSource,
}

/// 書き出す -0.0 を含む部分 Top-k の 6 ケース（CPU-13）。長さと k は出どころの入力から取る。
pub const SIGNED_ZERO_CASES: [SignedZeroCaseSpec; 6] = [
    SignedZeroCaseSpec {
        name: "topk-e-4",
        source: SignedZeroSource::CaseE4,
    },
    SignedZeroCaseSpec {
        name: "topk-signed-zero-adjacent",
        source: SignedZeroSource::Additional("signed_zero_adjacent"),
    },
    SignedZeroCaseSpec {
        name: "topk-signed-zero-separated",
        source: SignedZeroSource::Additional("signed_zero_separated"),
    },
    SignedZeroCaseSpec {
        name: "topk-signed-zero-cut-at-k",
        source: SignedZeroSource::Additional("signed_zero_cut_at_k"),
    },
    SignedZeroCaseSpec {
        name: "topk-signed-zero-repeated",
        source: SignedZeroSource::Additional("signed_zero_repeated"),
    },
    // `topk-e-4` は長さ 16・k=8 で出力が全部 1.0 になり ±0 が入らない。同じ入力で k=13 にすると、
    // 1.0 の 11 件に続いて +0.0（スロット 4）と -0.0（スロット 3）の両方が出力に入る。
    SignedZeroCaseSpec {
        name: "topk-e-4-k-13",
        source: SignedZeroSource::CaseE4WithK(13),
    },
];

/// 表の 1 行から、core の入力をそのまま使って部分 Top-k の入力を作る。
pub fn build_signed_zero_case(spec: &SignedZeroCaseSpec) -> Result<TopkCase, GenError> {
    match spec.source {
        SignedZeroSource::CaseE4 => match CaseId::E4.input() {
            Ok(CaseInput::TopK { scores, k }) => Ok(TopkCase {
                name: spec.name,
                k,
                scores,
            }),
            _ => Err(GenError::InputFailed),
        },
        SignedZeroSource::CaseE4WithK(k) => match CaseId::E4.input() {
            Ok(CaseInput::TopK { scores, .. }) => Ok(TopkCase {
                name: spec.name,
                k,
                scores,
            }),
            _ => Err(GenError::InputFailed),
        },
        SignedZeroSource::Additional(name) => {
            let input = additional_topk_inputs()
                .iter()
                .find(|i| i.name() == name)
                .ok_or(GenError::InputFailed)?;
            Ok(TopkCase {
                name: spec.name,
                k: input.k(),
                scores: input.scores().to_vec(),
            })
        }
    }
}

/// -0.0 を含む部分 Top-k の 6 ケースの入力を作る。
pub fn build_signed_zero_cases() -> Result<Vec<TopkCase>, GenError> {
    SIGNED_ZERO_CASES
        .iter()
        .map(build_signed_zero_case)
        .collect()
}

/// `DefaultCpuOps::topk_partial_scalar` の出力（長さ k の（スロット番号, スコア））を返す。
pub fn native_topk(case: &TopkCase) -> Result<Vec<(u32, f32)>, GenError> {
    let mut out = try_filled((0_u32, 0.0_f32), case.k, GenError::NativeTopkFailed)?;
    DefaultCpuOps
        .topk_partial_scalar(&case.scores, case.k, &mut out)
        .map_err(|_| GenError::NativeTopkFailed)?;
    Ok(out)
}

/// 特殊値の GEMM のケースの表の 1 行。
#[derive(Debug, Clone, Copy)]
pub struct GemmSpecialCaseSpec {
    /// ファイル名の前半になるケース名（`[a-z0-9.-]` だけ）。
    pub name: &'static str,
    /// 入力と CPU 参照の出どころの core のケース。
    pub id: CaseId,
}

/// 書き出す特殊値の GEMM の 14 ケース（`CaseId::G01`〜`G13`・`E1`。spec PARITY-25 のポインタ）。
pub const GEMM_SPECIAL_CASES: [GemmSpecialCaseSpec; 14] = [
    GemmSpecialCaseSpec {
        name: "special-gemm-g-01",
        id: CaseId::G01,
    },
    GemmSpecialCaseSpec {
        name: "special-gemm-g-02",
        id: CaseId::G02,
    },
    GemmSpecialCaseSpec {
        name: "special-gemm-g-03",
        id: CaseId::G03,
    },
    GemmSpecialCaseSpec {
        name: "special-gemm-g-04",
        id: CaseId::G04,
    },
    GemmSpecialCaseSpec {
        name: "special-gemm-g-05",
        id: CaseId::G05,
    },
    GemmSpecialCaseSpec {
        name: "special-gemm-g-06",
        id: CaseId::G06,
    },
    GemmSpecialCaseSpec {
        name: "special-gemm-g-07",
        id: CaseId::G07,
    },
    GemmSpecialCaseSpec {
        name: "special-gemm-g-08",
        id: CaseId::G08,
    },
    GemmSpecialCaseSpec {
        name: "special-gemm-g-09",
        id: CaseId::G09,
    },
    GemmSpecialCaseSpec {
        name: "special-gemm-g-10",
        id: CaseId::G10,
    },
    GemmSpecialCaseSpec {
        name: "special-gemm-g-11",
        id: CaseId::G11,
    },
    GemmSpecialCaseSpec {
        name: "special-gemm-g-12",
        id: CaseId::G12,
    },
    GemmSpecialCaseSpec {
        name: "special-gemm-g-13",
        id: CaseId::G13,
    },
    GemmSpecialCaseSpec {
        name: "special-gemm-e-1",
        id: CaseId::E1,
    },
];

/// 表の 1 行から、core の入力をそのまま使って GEMM の入力を作る。GEMM の入力でなければ `InputFailed`。
pub fn build_gemm_special_case(spec: &GemmSpecialCaseSpec) -> Result<GemmCase, GenError> {
    match spec.id.input() {
        Ok(CaseInput::Gemm(g)) => Ok(GemmCase {
            name: spec.name,
            m: g.m(),
            k: g.k(),
            n: g.n(),
            a: g.a().to_vec(),
            b: g.b().to_vec(),
        }),
        _ => Err(GenError::InputFailed),
    }
}

/// 特殊値の GEMM の 14 ケースの入力を作る。
pub fn build_gemm_special_cases() -> Result<Vec<GemmCase>, GenError> {
    GEMM_SPECIAL_CASES
        .iter()
        .map(build_gemm_special_case)
        .collect()
}

/// core の CPU 参照（`CaseId::reference`）の f32 の出力（m×n）を返す。`Err` と f32 でない出力は `CpuReferenceFailed`。
pub fn gemm_special_cpu_reference(spec: &GemmSpecialCaseSpec) -> Result<Vec<f32>, GenError> {
    let out = spec
        .id
        .reference()
        .map_err(|_| GenError::CpuReferenceFailed)?;
    out.as_f32()
        .map(<[f32]>::to_vec)
        .ok_or(GenError::CpuReferenceFailed)
}

/// 要素ごと演算のケースの入力の件数。
pub const ELEMENTWISE_LEN: usize = 1_000_003;

/// 要素ごと演算のケースの表の 1 行。
#[derive(Debug, Clone, Copy)]
pub struct ElementwiseCaseSpec {
    /// ファイル名の前半になるケース名（`[a-z0-9.-]` だけ）。
    pub name: &'static str,
    /// 参照に渡す演算。
    pub op: UnaryElementwiseOp,
    /// glue の export に渡す演算の番号。
    pub op_code: u32,
    /// glue の export に渡す定数の f32 のビット列。
    pub c_bits: u32,
}

/// 書き出す要素ごと演算の 3 ケース（spec PARITY-23 のポインタ）。
///
/// 3 つ目は 0.5 以外の定数（f32 で丸めが起きる 0.1）の `AddScalar`。定数が 0.5 に固定された誤りを値の比べで拾う（TASK-997 のポインタ）。
pub const ELEMENTWISE_CASES: [ElementwiseCaseSpec; 3] = [
    ElementwiseCaseSpec {
        name: "elementwise-relu",
        op: UnaryElementwiseOp::Relu,
        op_code: 0,
        c_bits: 0x0000_0000,
    },
    ElementwiseCaseSpec {
        name: "elementwise-add-scalar",
        op: UnaryElementwiseOp::AddScalar(0.5),
        op_code: 1,
        c_bits: 0.5_f32.to_bits(),
    },
    ElementwiseCaseSpec {
        name: "elementwise-add-scalar-c-0-1",
        op: UnaryElementwiseOp::AddScalar(0.1),
        op_code: 1,
        c_bits: 0x3dcc_cccd,
    },
];

/// 要素ごと演算の 1 ケースの入力。
#[derive(Debug, Clone)]
pub struct ElementwiseCase {
    /// ケース名。
    pub name: &'static str,
    /// 参照に渡す演算。
    pub op: UnaryElementwiseOp,
    /// glue の export に渡す演算の番号。
    pub op_code: u32,
    /// glue の export に渡す定数の f32 のビット列。
    pub c_bits: u32,
    /// 入力の列。
    pub input: Vec<f32>,
}

/// 表の 1 行から要素ごと演算の入力を作る。
///
/// ケースごとに新しい `SplitMix64::new(GEMM_INPUT_SEED)` の `next_signed_unit_f32` を順に取り、
/// `0.0` と等しい値は入れずに引き直して `ELEMENTWISE_LEN` 個にする。
pub fn build_elementwise_case(spec: &ElementwiseCaseSpec) -> ElementwiseCase {
    let mut rng = SplitMix64::new(GEMM_INPUT_SEED);
    let mut input = Vec::with_capacity(ELEMENTWISE_LEN);
    while input.len() < ELEMENTWISE_LEN {
        let x = rng.next_signed_unit_f32();
        if x != 0.0 {
            input.push(x);
        }
    }
    ElementwiseCase {
        name: spec.name,
        op: spec.op,
        op_code: spec.op_code,
        c_bits: spec.c_bits,
        input,
    }
}

/// 要素ごと演算の 3 ケースの入力を作る。
pub fn build_elementwise_cases() -> Result<Vec<ElementwiseCase>, GenError> {
    Ok(ELEMENTWISE_CASES
        .iter()
        .map(build_elementwise_case)
        .collect())
}

/// `DefaultCpuOps::elementwise_scalar` の出力（入力と同じ長さ）を返す。
pub fn native_elementwise(case: &ElementwiseCase) -> Result<Vec<f32>, GenError> {
    let mut out = try_filled(0.0_f32, case.input.len(), GenError::NativeElementwiseFailed)?;
    DefaultCpuOps
        .elementwise_scalar(case.op, &case.input, &mut out)
        .map_err(|_| GenError::NativeElementwiseFailed)?;
    Ok(out)
}

/// `DefaultCpuOps::elementwise_simd` の出力（入力と同じ長さ）を返す。aarch64 で `neon` が有効なビルドでだけ在る
/// （要素ごと演算の `native-neon` の参照。TASK-997）。
#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
pub fn native_elementwise_neon(case: &ElementwiseCase) -> Result<Vec<f32>, GenError> {
    let mut out = try_filled(
        0.0_f32,
        case.input.len(),
        GenError::NativeElementwiseNeonFailed,
    )?;
    DefaultCpuOps
        .elementwise_simd(case.op, &case.input, &mut out)
        .map_err(|_| GenError::NativeElementwiseNeonFailed)?;
    Ok(out)
}

/// 要素ごと演算の `native-neon` の参照のファイルと manifest の 2 行（`native_neon_file`・`native_neon_sha256`）。
/// aarch64 で `neon` が有効なビルドでだけ `Some` を返す。
#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
fn elementwise_neon_reference(
    case: &ElementwiseCase,
) -> Result<Option<(OutFile, [String; 2])>, GenError> {
    let bytes = f32_le_bytes(&native_elementwise_neon(case)?)?;
    let name = format!("{}.native-neon.bin", case.name);
    let lines = [
        format!("      \"native_neon_file\": \"{name}\""),
        format!(
            "      \"native_neon_sha256\": \"{}\"",
            hex(&sha256_bytes(&bytes))
        ),
    ];
    Ok(Some((OutFile { name, bytes }, lines)))
}

/// `native-neon` の参照を持たないビルドでは、ファイルも鍵も書かない。
#[cfg(not(all(target_arch = "aarch64", target_feature = "neon")))]
fn elementwise_neon_reference(
    _case: &ElementwiseCase,
) -> Result<Option<(OutFile, [String; 2])>, GenError> {
    Ok(None)
}

/// 特殊値の要素ごと演算のケースの表の 1 行。
#[derive(Debug, Clone, Copy)]
pub struct ElementwiseSpecialCaseSpec {
    /// ファイル名の前半になるケース名（`[a-z0-9.-]` だけ）。
    pub name: &'static str,
    /// 入力の出どころの core のケース。
    pub id: CaseId,
    /// 参照に渡す演算。
    pub op: UnaryElementwiseOp,
    /// glue の export に渡す演算の番号。
    pub op_code: u32,
    /// glue の export に渡す定数の f32 のビット列。
    pub c_bits: u32,
}

/// 書き出す特殊値の要素ごと演算の 2 ケース（入力はどちらも core の `CaseId::E2`）。
pub const ELEMENTWISE_SPECIAL_CASES: [ElementwiseSpecialCaseSpec; 2] = [
    ElementwiseSpecialCaseSpec {
        name: "special-elementwise-relu-e-2",
        id: CaseId::E2,
        op: UnaryElementwiseOp::Relu,
        op_code: 0,
        c_bits: 0x0000_0000,
    },
    ElementwiseSpecialCaseSpec {
        name: "special-elementwise-add-scalar-e-2",
        id: CaseId::E2,
        op: UnaryElementwiseOp::AddScalar(0.5),
        op_code: 1,
        c_bits: 0.5_f32.to_bits(),
    },
];

/// 表の 1 行から、core の入力をそのまま使って要素ごと演算の入力を作る。`Relu` の入力でなければ `InputFailed`。
pub fn build_elementwise_special_case(
    spec: &ElementwiseSpecialCaseSpec,
) -> Result<ElementwiseCase, GenError> {
    match spec.id.input() {
        Ok(CaseInput::Relu(input)) => Ok(ElementwiseCase {
            name: spec.name,
            op: spec.op,
            op_code: spec.op_code,
            c_bits: spec.c_bits,
            input,
        }),
        _ => Err(GenError::InputFailed),
    }
}

/// 特殊値の要素ごと演算の 2 ケースの入力を作る。
pub fn build_elementwise_special_cases() -> Result<Vec<ElementwiseCase>, GenError> {
    ELEMENTWISE_SPECIAL_CASES
        .iter()
        .map(build_elementwise_special_case)
        .collect()
}

/// CPU 参照の出力を返す。
///
/// `Relu` は core の CPU 参照（`CaseId::reference`）の f32 の出力。`Err` と f32 でない出力は `CpuReferenceFailed`。
/// `AddScalar(c)` は `input` の各要素に `c` を足した列。
pub fn elementwise_special_cpu_reference(
    spec: &ElementwiseSpecialCaseSpec,
    input: &[f32],
) -> Result<Vec<f32>, GenError> {
    match spec.op {
        UnaryElementwiseOp::Relu => {
            let out = spec
                .id
                .reference()
                .map_err(|_| GenError::CpuReferenceFailed)?;
            out.as_f32()
                .map(<[f32]>::to_vec)
                .ok_or(GenError::CpuReferenceFailed)
        }
        UnaryElementwiseOp::AddScalar(c) => {
            let mut out = Vec::new();
            out.try_reserve_exact(input.len())
                .map_err(|_| GenError::CpuReferenceFailed)?;
            out.extend(input.iter().map(|&x| x + c));
            Ok(out)
        }
        _ => Err(GenError::CpuReferenceFailed),
    }
}

/// `topk-e-3` のケースの表の 1 行。
#[derive(Debug, Clone, Copy)]
pub struct TopkE3CaseSpec {
    /// ファイル名の前半になるケース名（`[a-z0-9.-]` だけ）。
    pub name: &'static str,
    /// 入力の出どころの core のケース。
    pub id: CaseId,
}

/// 書き出す `topk-e-3` の 1 ケース（入力は core の `CaseId::E3`）。
pub const TOPK_E3_CASES: [TopkE3CaseSpec; 1] = [TopkE3CaseSpec {
    name: "topk-e-3",
    id: CaseId::E3,
}];

/// 表の 1 行から、core の入力をそのまま使って部分 Top-k の入力を作る。部分 Top-k の入力でなければ `InputFailed`。
pub fn build_topk_e3_case(spec: &TopkE3CaseSpec) -> Result<TopkCase, GenError> {
    match spec.id.input() {
        Ok(CaseInput::TopK { scores, k }) => Ok(TopkCase {
            name: spec.name,
            k,
            scores,
        }),
        _ => Err(GenError::InputFailed),
    }
}

/// `topk-e-3` の 1 ケースの入力を作る。
pub fn build_topk_e3_cases() -> Result<Vec<TopkCase>, GenError> {
    TOPK_E3_CASES.iter().map(build_topk_e3_case).collect()
}

/// 番兵が出力に現れる部分 Top-k のケースの表の 1 行。
#[derive(Debug, Clone, Copy)]
pub struct TopkSentinelCaseSpec {
    /// ファイル名の前半になるケース名（`[a-z0-9.-]` だけ）。
    pub name: &'static str,
    /// core の `PAD_POSITION_INPUTS` の中の入力の名前。
    pub input_name: &'static str,
}

/// 書き出す番兵が出る部分 Top-k の 1 ケース。有限のスコアが 1 件で k が 3 なので、出力の残り 2 件が番兵になる（TASK-2451 のポインタ）。
pub const TOPK_SENTINEL_CASES: [TopkSentinelCaseSpec; 1] = [TopkSentinelCaseSpec {
    name: "topk-pad-after-one-finite",
    input_name: "pad_after_one_finite",
}];

/// 表の 1 行から、core の `PAD_POSITION_INPUTS` の入力をそのまま使って部分 Top-k の入力を作る。名前が無ければ `InputFailed`。
pub fn build_topk_sentinel_case(spec: &TopkSentinelCaseSpec) -> Result<TopkCase, GenError> {
    let input = PAD_POSITION_INPUTS
        .iter()
        .find(|i| i.name() == spec.input_name)
        .ok_or(GenError::InputFailed)?;
    Ok(TopkCase {
        name: spec.name,
        k: input.k(),
        scores: input.scores().to_vec(),
    })
}

/// 番兵が出る部分 Top-k の 1 ケースの入力を作る。
pub fn build_topk_sentinel_cases() -> Result<Vec<TopkCase>, GenError> {
    TOPK_SENTINEL_CASES
        .iter()
        .map(build_topk_sentinel_case)
        .collect()
}

/// 部分 Top-k の出力を、1 件ごとにスロット番号の 4 バイト、スコアのビット列の 4 バイトの順の
/// リトルエンディアンのバイト列にする。
/// 長さの掛け算が溢れるか確保できなければ `Err(GenError::EncodeFailed)`。
pub fn topk_record_bytes(records: &[(u32, f32)]) -> Result<Vec<u8>, GenError> {
    let len = checked_len(records.len(), 8).map_err(|_| GenError::EncodeFailed)?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len)
        .map_err(|_| GenError::EncodeFailed)?;
    for (slot, score) in records {
        bytes.extend_from_slice(&slot.to_le_bytes());
        bytes.extend_from_slice(&score.to_bits().to_le_bytes());
    }
    Ok(bytes)
}

/// 0 次元の GEMM のケースの表の 1 行。
#[derive(Debug, Clone, Copy)]
pub struct GemmZeroCaseSpec {
    /// ファイル名の前半になるケース名（`[a-z0-9.-]` だけ）。
    pub name: &'static str,
    /// 行数。
    pub m: usize,
    /// 内積の長さ。
    pub k: usize,
    /// 列数。
    pub n: usize,
}

/// 書き出す 0 次元の 8 ケース（TASK-2449 のポインタ）。少なくとも 1 つの寸法が 0。
pub const GEMM_ZERO_CASES: [GemmZeroCaseSpec; 8] = [
    GemmZeroCaseSpec {
        name: "zero-gemm-m0",
        m: 0,
        k: 3,
        n: 2,
    },
    GemmZeroCaseSpec {
        name: "zero-gemm-n0",
        m: 2,
        k: 3,
        n: 0,
    },
    GemmZeroCaseSpec {
        name: "zero-gemm-k0",
        m: 2,
        k: 0,
        n: 3,
    },
    GemmZeroCaseSpec {
        name: "zero-gemm-m0-k0",
        m: 0,
        k: 0,
        n: 2,
    },
    GemmZeroCaseSpec {
        name: "zero-gemm-k0-n0",
        m: 2,
        k: 0,
        n: 0,
    },
    GemmZeroCaseSpec {
        name: "zero-gemm-m0-n0",
        m: 0,
        k: 3,
        n: 0,
    },
    GemmZeroCaseSpec {
        name: "zero-gemm-m0-k0-n0",
        m: 0,
        k: 0,
        n: 0,
    },
    GemmZeroCaseSpec {
        name: "zero-gemm-k0-wide",
        m: 5,
        k: 0,
        n: 7,
    },
];

/// 表の 1 行から入力を作る。新しい `SplitMix64::new(GEMM_INPUT_SEED)` から `a`、続けて `b` を取る（語数 0 なら空）。
pub fn build_gemm_zero_case(spec: &GemmZeroCaseSpec) -> Result<GemmCase, GenError> {
    let mut rng = SplitMix64::new(GEMM_INPUT_SEED);
    let a = try_square_values(&mut rng, checked_len(spec.m, spec.k)?)?;
    let b = try_square_values(&mut rng, checked_len(spec.k, spec.n)?)?;
    Ok(GemmCase {
        name: spec.name,
        m: spec.m,
        k: spec.k,
        n: spec.n,
        a,
        b,
    })
}

/// [`GEMM_ZERO_CASES`] の全ケースの入力を作る。
pub fn build_gemm_zero_cases() -> Result<Vec<GemmCase>, GenError> {
    GEMM_ZERO_CASES.iter().map(build_gemm_zero_case).collect()
}

/// 出力が、長さ m×n で全語が `+0.0` のビット列（`0x0000_0000`）のときだけ `Ok`。
/// 期待は長さとビットの字面で置き、GEMM や参照の関数を呼んで作らない。
pub fn check_gemm_zero_output(m: usize, n: usize, out: &[f32]) -> Result<(), GenError> {
    if out.len() != checked_len(m, n)? || out.iter().any(|v| v.to_bits() != 0x0000_0000) {
        return Err(GenError::ZeroDimsOutputMismatch);
    }
    Ok(())
}

/// 出力を番兵 `0x7fc0_beef` で埋めて `gemm_simd`（`simd` が真）か `gemm_scalar` を呼び、
/// 字面の期待と照らして出力を返す。
fn zero_dims_run(case: &GemmCase, simd: bool) -> Result<Vec<f32>, GenError> {
    let err = if simd {
        GenError::NativeNeonFailed
    } else {
        GenError::NativeFailed
    };
    let mut out = try_filled(
        f32::from_bits(0x7fc0_beef),
        checked_len(case.m, case.n)?,
        err,
    )?;
    let result = if simd {
        DefaultCpuOps.gemm_simd(&case.a, &case.b, case.m, case.k, case.n, &mut out)
    } else {
        DefaultCpuOps.gemm_scalar(&case.a, &case.b, case.m, case.k, case.n, &mut out)
    };
    result.map_err(|_| err)?;
    check_gemm_zero_output(case.m, case.n, &out)?;
    Ok(out)
}

/// 0 次元のケースの `native-neon` の参照のファイルと manifest の 2 行。
/// aarch64 で `neon` が有効なビルドでだけ `Some` を返す。
#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
fn zero_dims_neon_reference(case: &GemmCase) -> Result<Option<(OutFile, [String; 2])>, GenError> {
    let bytes = f32_le_bytes(&zero_dims_run(case, true)?)?;
    let name = format!("{}.native-neon.bin", case.name);
    let lines = [
        format!("      \"native_neon_file\": \"{name}\""),
        format!(
            "      \"native_neon_sha256\": \"{}\"",
            hex(&sha256_bytes(&bytes))
        ),
    ];
    Ok(Some((OutFile { name, bytes }, lines)))
}

/// `native-neon` の参照を持たないビルドでは、ファイルも鍵も書かない。
#[cfg(not(all(target_arch = "aarch64", target_feature = "neon")))]
fn zero_dims_neon_reference(_case: &GemmCase) -> Result<Option<(OutFile, [String; 2])>, GenError> {
    Ok(None)
}

/// 連鎖のケースの表の 1 行（TASK-1000 のポインタ）。
#[derive(Debug, Clone, Copy)]
pub struct ChainCaseSpec {
    /// ファイル名の前半になるケース名（`chain-` で始まる `[a-z0-9-]` だけ）。
    pub name: &'static str,
    /// 行列の行数（スコアの件数）。
    pub m: usize,
    /// 内積の次元（query の語数）。
    pub k: usize,
    /// 取り出す件数。
    pub top_k: usize,
}

/// 書き出す連鎖のケース（行列 20000 × 128 と query の積から上位 64 件）。
pub const CHAIN_CASES: [ChainCaseSpec; 1] = [ChainCaseSpec {
    name: "chain-gemm-topk",
    m: 20_000,
    k: 128,
    top_k: 64,
}];

/// 連鎖の入力の読み始めの位置（37×41×53 の行の B の直後）。
pub fn chain_input_start() -> Result<u64, GenError> {
    let row = GemmGateRow::Odd37x41x53;
    let b_len = row.b_len().map_err(|_| GenError::InputFailed)?;
    let b_len = u64::try_from(b_len).map_err(|_| GenError::InputFailed)?;
    row.b_offset()
        .checked_add(b_len)
        .ok_or(GenError::InputFailed)
}

/// 連鎖の 1 ケースの入力。
#[derive(Debug, Clone)]
pub struct ChainCase {
    /// ケース名。
    pub name: &'static str,
    /// 行列の行数。
    pub m: usize,
    /// 内積の次元。
    pub k: usize,
    /// 取り出す件数。
    pub top_k: usize,
    /// 行列（`m` × `k`、行優先）。
    pub matrix: Vec<f32>,
    /// query（`k` 語）。
    pub query: Vec<f32>,
}

/// 表の 1 行から連鎖の入力を作る。生成器を読み始めの位置まで進め、query、続けて行列を取る。
pub fn build_chain_case(spec: &ChainCaseSpec) -> Result<ChainCase, GenError> {
    let len = checked_len(spec.m, spec.k)?;
    let mut rng = SplitMix64::new(GEMM_INPUT_SEED);
    rng.skip(chain_input_start()?);
    let query = try_square_values(&mut rng, spec.k)?;
    let matrix = try_square_values(&mut rng, len)?;
    Ok(ChainCase {
        name: spec.name,
        m: spec.m,
        k: spec.k,
        top_k: spec.top_k,
        matrix,
        query,
    })
}

/// 連鎖のケースの入力を作る。
pub fn build_chain_cases() -> Result<Vec<ChainCase>, GenError> {
    CHAIN_CASES.iter().map(build_chain_case).collect()
}

/// `gemm_scalar`（n=1）の出力を `topk_partial_scalar` へ渡した出力（長さ `top_k` の（スロット番号, スコア））を返す。
pub fn native_chain(case: &ChainCase) -> Result<Vec<(u32, f32)>, GenError> {
    let mut scores = try_filled(0.0_f32, case.m, GenError::NativeFailed)?;
    DefaultCpuOps
        .gemm_scalar(&case.matrix, &case.query, case.m, case.k, 1, &mut scores)
        .map_err(|_| GenError::NativeFailed)?;
    let mut out = try_filled((0_u32, 0.0_f32), case.top_k, GenError::NativeTopkFailed)?;
    DefaultCpuOps
        .topk_partial_scalar(&scores, case.top_k, &mut out)
        .map_err(|_| GenError::NativeTopkFailed)?;
    Ok(out)
}

/// f32 の列を、添字の順のリトルエンディアンのバイト列にする。
/// 長さの掛け算が溢れるか確保できなければ `Err(GenError::EncodeFailed)`。
pub fn f32_le_bytes(values: &[f32]) -> Result<Vec<u8>, GenError> {
    let len = checked_len(values.len(), 4).map_err(|_| GenError::EncodeFailed)?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len)
        .map_err(|_| GenError::EncodeFailed)?;
    for v in values {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    Ok(bytes)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
}

/// 書く 1 ファイル（名前と中身）。
struct OutFile {
    name: String,
    bytes: Vec<u8>,
}

/// 1 ケースのファイル（GEMM と 0 次元の GEMM は 3、要素ごと演算は 2〔どちらも `native-neon` の参照を書くビルドでは 1 つ多い〕、特殊値の GEMM は 4、特殊値の要素ごと演算は 3、部分 Top-k は 2）と、manifest の 1 要素の文字列。
struct CaseOutput {
    files: Vec<OutFile>,
    manifest_entry: String,
}

fn case_output(case: &GemmCase) -> Result<CaseOutput, GenError> {
    gemm_output_with(case, "gemm", native_scalar(case)?, neon_reference(case)?)
}

/// 0 次元の GEMM の 1 ケースの出力。参照は番兵で埋めた出力から作り、字面の期待と照らしてから書く。
fn gemm_zero_case_output(case: &GemmCase) -> Result<CaseOutput, GenError> {
    let native = zero_dims_run(case, false)?;
    gemm_output_with(case, "gemm-zero", native, zero_dims_neon_reference(case)?)
}

fn gemm_output_with(
    case: &GemmCase,
    kind: &str,
    native: Vec<f32>,
    neon: Option<(OutFile, [String; 2])>,
) -> Result<CaseOutput, GenError> {
    let a_file = format!("{}.a.bin", case.name);
    let b_file = format!("{}.b.bin", case.name);
    let n_file = format!("{}.native-scalar.bin", case.name);
    let a_bytes = f32_le_bytes(&case.a)?;
    let b_bytes = f32_le_bytes(&case.b)?;
    let n_bytes = f32_le_bytes(&native)?;
    let mut lines = vec![
        format!("      \"name\": \"{}\"", case.name),
        format!("      \"kind\": \"{kind}\""),
        format!("      \"m\": {}", case.m),
        format!("      \"k\": {}", case.k),
        format!("      \"n\": {}", case.n),
        format!("      \"a_file\": \"{a_file}\""),
        format!("      \"b_file\": \"{b_file}\""),
        format!("      \"native_scalar_file\": \"{n_file}\""),
    ];
    if let Some((_, neon_lines)) = &neon {
        lines.push(neon_lines[0].clone());
    }
    lines.push(format!(
        "      \"a_sha256\": \"{}\"",
        hex(&sha256_bytes(&a_bytes))
    ));
    lines.push(format!(
        "      \"b_sha256\": \"{}\"",
        hex(&sha256_bytes(&b_bytes))
    ));
    lines.push(format!(
        "      \"native_scalar_sha256\": \"{}\"",
        hex(&sha256_bytes(&n_bytes))
    ));
    if let Some((_, neon_lines)) = &neon {
        lines.push(neon_lines[1].clone());
    }
    let entry = format!("    {{\n{}\n    }}", lines.join(",\n"));
    let mut files = vec![
        OutFile {
            name: a_file,
            bytes: a_bytes,
        },
        OutFile {
            name: b_file,
            bytes: b_bytes,
        },
        OutFile {
            name: n_file,
            bytes: n_bytes,
        },
    ];
    if let Some((file, _)) = neon {
        files.push(file);
    }
    Ok(CaseOutput {
        files,
        manifest_entry: entry,
    })
}

fn gemm_special_case_output(spec: &GemmSpecialCaseSpec) -> Result<CaseOutput, GenError> {
    let case = build_gemm_special_case(spec)?;
    let native = native_scalar(&case)?;
    let reference = gemm_special_cpu_reference(spec)?;
    let a_file = format!("{}.a.bin", case.name);
    let b_file = format!("{}.b.bin", case.name);
    let n_file = format!("{}.native-scalar.bin", case.name);
    let r_file = format!("{}.cpu-reference.bin", case.name);
    let a_bytes = f32_le_bytes(&case.a)?;
    let b_bytes = f32_le_bytes(&case.b)?;
    let n_bytes = f32_le_bytes(&native)?;
    let r_bytes = f32_le_bytes(&reference)?;
    let entry = [
        "    {".to_string(),
        format!("      \"name\": \"{}\",", case.name),
        "      \"kind\": \"gemm-special\",".to_string(),
        format!("      \"m\": {},", case.m),
        format!("      \"k\": {},", case.k),
        format!("      \"n\": {},", case.n),
        format!("      \"a_file\": \"{a_file}\","),
        format!("      \"b_file\": \"{b_file}\","),
        format!("      \"native_scalar_file\": \"{n_file}\","),
        format!("      \"cpu_reference_file\": \"{r_file}\","),
        format!("      \"a_sha256\": \"{}\",", hex(&sha256_bytes(&a_bytes))),
        format!("      \"b_sha256\": \"{}\",", hex(&sha256_bytes(&b_bytes))),
        format!(
            "      \"native_scalar_sha256\": \"{}\",",
            hex(&sha256_bytes(&n_bytes))
        ),
        format!(
            "      \"cpu_reference_sha256\": \"{}\"",
            hex(&sha256_bytes(&r_bytes))
        ),
        "    }".to_string(),
    ]
    .join("\n");
    Ok(CaseOutput {
        files: vec![
            OutFile {
                name: a_file,
                bytes: a_bytes,
            },
            OutFile {
                name: b_file,
                bytes: b_bytes,
            },
            OutFile {
                name: n_file,
                bytes: n_bytes,
            },
            OutFile {
                name: r_file,
                bytes: r_bytes,
            },
        ],
        manifest_entry: entry,
    })
}

fn gemm_order_case_output(case: &GemmCase) -> Result<CaseOutput, GenError> {
    let native = native_scalar(case)?;
    let reference = gemm_cpu_reference(case)?;
    let order = simd128_order(case)?;
    let a_file = format!("{}.a.bin", case.name);
    let b_file = format!("{}.b.bin", case.name);
    let n_file = format!("{}.native-scalar.bin", case.name);
    let r_file = format!("{}.cpu-reference.bin", case.name);
    let o_file = format!("{}.simd128-order.bin", case.name);
    let a_bytes = f32_le_bytes(&case.a)?;
    let b_bytes = f32_le_bytes(&case.b)?;
    let n_bytes = f32_le_bytes(&native)?;
    let r_bytes = f32_le_bytes(&reference)?;
    let o_bytes = f32_le_bytes(&order)?;
    let entry = [
        "    {".to_string(),
        format!("      \"name\": \"{}\",", case.name),
        "      \"kind\": \"gemm-order\",".to_string(),
        format!("      \"m\": {},", case.m),
        format!("      \"k\": {},", case.k),
        format!("      \"n\": {},", case.n),
        format!("      \"a_file\": \"{a_file}\","),
        format!("      \"b_file\": \"{b_file}\","),
        format!("      \"native_scalar_file\": \"{n_file}\","),
        format!("      \"cpu_reference_file\": \"{r_file}\","),
        format!("      \"simd128_order_file\": \"{o_file}\","),
        format!("      \"a_sha256\": \"{}\",", hex(&sha256_bytes(&a_bytes))),
        format!("      \"b_sha256\": \"{}\",", hex(&sha256_bytes(&b_bytes))),
        format!(
            "      \"native_scalar_sha256\": \"{}\",",
            hex(&sha256_bytes(&n_bytes))
        ),
        format!(
            "      \"cpu_reference_sha256\": \"{}\",",
            hex(&sha256_bytes(&r_bytes))
        ),
        format!(
            "      \"simd128_order_sha256\": \"{}\"",
            hex(&sha256_bytes(&o_bytes))
        ),
        "    }".to_string(),
    ]
    .join("\n");
    Ok(CaseOutput {
        files: vec![
            OutFile {
                name: a_file,
                bytes: a_bytes,
            },
            OutFile {
                name: b_file,
                bytes: b_bytes,
            },
            OutFile {
                name: n_file,
                bytes: n_bytes,
            },
            OutFile {
                name: r_file,
                bytes: r_bytes,
            },
            OutFile {
                name: o_file,
                bytes: o_bytes,
            },
        ],
        manifest_entry: entry,
    })
}

fn topk_case_output(case: &TopkCase) -> Result<CaseOutput, GenError> {
    let native = native_topk(case)?;
    let scores_file = format!("{}.scores.bin", case.name);
    let n_file = format!("{}.native-scalar.bin", case.name);
    let scores_bytes = f32_le_bytes(&case.scores)?;
    let n_bytes = topk_record_bytes(&native)?;
    let entry = [
        "    {".to_string(),
        format!("      \"name\": \"{}\",", case.name),
        "      \"kind\": \"topk\",".to_string(),
        format!("      \"n\": {},", case.scores.len()),
        format!("      \"k\": {},", case.k),
        format!("      \"scores_file\": \"{scores_file}\","),
        format!("      \"native_scalar_file\": \"{n_file}\","),
        format!(
            "      \"scores_sha256\": \"{}\",",
            hex(&sha256_bytes(&scores_bytes))
        ),
        format!(
            "      \"native_scalar_sha256\": \"{}\"",
            hex(&sha256_bytes(&n_bytes))
        ),
        "    }".to_string(),
    ]
    .join("\n");
    Ok(CaseOutput {
        files: vec![
            OutFile {
                name: scores_file,
                bytes: scores_bytes,
            },
            OutFile {
                name: n_file,
                bytes: n_bytes,
            },
        ],
        manifest_entry: entry,
    })
}

/// 連鎖の 1 ケースの出力（`.a.bin` が行列、`.b.bin` が query、`.native-scalar.bin` が 8 バイトの記録の列）。
fn chain_case_output(case: &ChainCase) -> Result<CaseOutput, GenError> {
    let native = native_chain(case)?;
    let a_file = format!("{}.a.bin", case.name);
    let b_file = format!("{}.b.bin", case.name);
    let n_file = format!("{}.native-scalar.bin", case.name);
    let a_bytes = f32_le_bytes(&case.matrix)?;
    let b_bytes = f32_le_bytes(&case.query)?;
    let n_bytes = topk_record_bytes(&native)?;
    let entry = [
        "    {".to_string(),
        format!("      \"name\": \"{}\",", case.name),
        "      \"kind\": \"chain\",".to_string(),
        format!("      \"m\": {},", case.m),
        format!("      \"k\": {},", case.k),
        format!("      \"top_k\": {},", case.top_k),
        format!("      \"a_file\": \"{a_file}\","),
        format!("      \"b_file\": \"{b_file}\","),
        format!("      \"native_scalar_file\": \"{n_file}\","),
        format!("      \"a_sha256\": \"{}\",", hex(&sha256_bytes(&a_bytes))),
        format!("      \"b_sha256\": \"{}\",", hex(&sha256_bytes(&b_bytes))),
        format!(
            "      \"native_scalar_sha256\": \"{}\"",
            hex(&sha256_bytes(&n_bytes))
        ),
        "    }".to_string(),
    ]
    .join("\n");
    Ok(CaseOutput {
        files: vec![
            OutFile {
                name: a_file,
                bytes: a_bytes,
            },
            OutFile {
                name: b_file,
                bytes: b_bytes,
            },
            OutFile {
                name: n_file,
                bytes: n_bytes,
            },
        ],
        manifest_entry: entry,
    })
}

fn elementwise_case_output(case: &ElementwiseCase) -> Result<CaseOutput, GenError> {
    let native = native_elementwise(case)?;
    let input_file = format!("{}.input.bin", case.name);
    let n_file = format!("{}.native-scalar.bin", case.name);
    let input_bytes = f32_le_bytes(&case.input)?;
    let n_bytes = f32_le_bytes(&native)?;
    let neon = elementwise_neon_reference(case)?;
    let mut lines = vec![
        format!("      \"name\": \"{}\"", case.name),
        "      \"kind\": \"elementwise\"".to_string(),
        format!("      \"n\": {}", case.input.len()),
        format!("      \"op_code\": {}", case.op_code),
        format!("      \"c_bits\": \"{:08x}\"", case.c_bits),
        format!("      \"input_file\": \"{input_file}\""),
        format!("      \"native_scalar_file\": \"{n_file}\""),
    ];
    if let Some((_, neon_lines)) = &neon {
        lines.push(neon_lines[0].clone());
    }
    lines.push(format!(
        "      \"input_sha256\": \"{}\"",
        hex(&sha256_bytes(&input_bytes))
    ));
    lines.push(format!(
        "      \"native_scalar_sha256\": \"{}\"",
        hex(&sha256_bytes(&n_bytes))
    ));
    if let Some((_, neon_lines)) = &neon {
        lines.push(neon_lines[1].clone());
    }
    let entry = format!("    {{\n{}\n    }}", lines.join(",\n"));
    let mut files = vec![
        OutFile {
            name: input_file,
            bytes: input_bytes,
        },
        OutFile {
            name: n_file,
            bytes: n_bytes,
        },
    ];
    if let Some((file, _)) = neon {
        files.push(file);
    }
    Ok(CaseOutput {
        files,
        manifest_entry: entry,
    })
}

fn elementwise_special_case_output(
    spec: &ElementwiseSpecialCaseSpec,
) -> Result<CaseOutput, GenError> {
    let case = build_elementwise_special_case(spec)?;
    let native = native_elementwise(&case)?;
    let reference = elementwise_special_cpu_reference(spec, &case.input)?;
    let input_file = format!("{}.input.bin", case.name);
    let n_file = format!("{}.native-scalar.bin", case.name);
    let r_file = format!("{}.cpu-reference.bin", case.name);
    let input_bytes = f32_le_bytes(&case.input)?;
    let n_bytes = f32_le_bytes(&native)?;
    let r_bytes = f32_le_bytes(&reference)?;
    let entry = [
        "    {".to_string(),
        format!("      \"name\": \"{}\",", case.name),
        "      \"kind\": \"elementwise-special\",".to_string(),
        format!("      \"n\": {},", case.input.len()),
        format!("      \"op_code\": {},", case.op_code),
        format!("      \"c_bits\": \"{:08x}\",", case.c_bits),
        format!("      \"input_file\": \"{input_file}\","),
        format!("      \"native_scalar_file\": \"{n_file}\","),
        format!("      \"cpu_reference_file\": \"{r_file}\","),
        format!(
            "      \"input_sha256\": \"{}\",",
            hex(&sha256_bytes(&input_bytes))
        ),
        format!(
            "      \"native_scalar_sha256\": \"{}\",",
            hex(&sha256_bytes(&n_bytes))
        ),
        format!(
            "      \"cpu_reference_sha256\": \"{}\"",
            hex(&sha256_bytes(&r_bytes))
        ),
        "    }".to_string(),
    ]
    .join("\n");
    Ok(CaseOutput {
        files: vec![
            OutFile {
                name: input_file,
                bytes: input_bytes,
            },
            OutFile {
                name: n_file,
                bytes: n_bytes,
            },
            OutFile {
                name: r_file,
                bytes: r_bytes,
            },
        ],
        manifest_entry: entry,
    })
}

/// 同名のものが（シンボリックリンクを含め）あるか。
fn exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

/// 新しいファイルとして書く。既にあれば `FileExists`。
fn write_new(path: &Path, bytes: &[u8]) -> Result<(), GenError> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                GenError::FileExists
            } else {
                GenError::WriteFailed
            }
        })?;
    file.write_all(bytes).map_err(|_| GenError::WriteFailed)
}

/// `dir` に GEMM と部分 Top-k の 3 ケースずつ、要素ごと演算の 3 ケース、-0.0 を含む部分 Top-k の 6 ケース、特殊値の GEMM の 14 ケース、特殊値の要素ごと演算の 2 ケース、`topk-e-3` と番兵が出る部分 Top-k の 1 ケース、0 次元の GEMM の 8 ケース（`zero-gemm-*`。TASK-2449 のポインタ）、行列積の和の順の確かめの 3 ケース、連鎖の 1 ケース（`chain-*`。TASK-1000 のポインタ）の入力・参照・`manifest.json` を書く。
///
/// 入力と参照を全部作ってから、書く名前の不在を確かめ、`.bin`、最後に `manifest.json` の順に書く。
pub fn generate(dir: &Path) -> Result<(), GenError> {
    if !fs::metadata(dir).map(|m| m.is_dir()).unwrap_or(false) {
        return Err(GenError::MissingDirectory);
    }
    let mut outputs = build_cases()?
        .iter()
        .map(case_output)
        .collect::<Result<Vec<_>, _>>()?;
    for case in &build_topk_cases()? {
        outputs.push(topk_case_output(case)?);
    }
    for case in &build_elementwise_cases()? {
        outputs.push(elementwise_case_output(case)?);
    }
    for case in &build_signed_zero_cases()? {
        outputs.push(topk_case_output(case)?);
    }
    for spec in &GEMM_SPECIAL_CASES {
        outputs.push(gemm_special_case_output(spec)?);
    }
    for spec in &ELEMENTWISE_SPECIAL_CASES {
        outputs.push(elementwise_special_case_output(spec)?);
    }
    for case in &build_topk_e3_cases()? {
        outputs.push(topk_case_output(case)?);
    }
    for case in &build_topk_sentinel_cases()? {
        outputs.push(topk_case_output(case)?);
    }
    for case in &build_gemm_zero_cases()? {
        outputs.push(gemm_zero_case_output(case)?);
    }
    for case in &build_chain_cases()? {
        outputs.push(chain_case_output(case)?);
    }
    for case in &build_order_cases()? {
        outputs.push(gemm_order_case_output(case)?);
    }

    let manifest = format!(
        "{{\n  \"cases\": [\n{}\n  ]\n}}\n",
        outputs
            .iter()
            .map(|o| o.manifest_entry.as_str())
            .collect::<Vec<_>>()
            .join(",\n")
    );
    let manifest_path: PathBuf = dir.join("manifest.json");
    let targets: Vec<PathBuf> = outputs
        .iter()
        .flat_map(|o| o.files.iter().map(|f| dir.join(&f.name)))
        .chain(std::iter::once(manifest_path.clone()))
        .collect();
    if targets.iter().any(|p| exists(p)) {
        return Err(GenError::FileExists);
    }
    for output in &outputs {
        for file in &output.files {
            write_new(&dir.join(&file.name), &file.bytes)?;
        }
    }
    write_new(&manifest_path, manifest.as_bytes())
}

/// 実行の入口。`args` は実行ファイル名を除いた列で、ちょうど `gen <dir>` の 2 つを受ける。
pub fn run(args: &[OsString]) -> Result<(), GenError> {
    match args {
        [cmd, dir] if cmd == "gen" => generate(Path::new(dir)),
        _ => Err(GenError::Usage),
    }
}
