//! 協調行列の GEMM の MSL を `MslWithOptions`（`MslMathMode::Safe`）で流す試験の、device に触らない部品と純粋な試験（TASK-984 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。8×8 のタイルを simdgroup が受け持つ GEMM の MSL・
//! 8 の倍数への詰め物・起動の形・宣言・定数のバイト列・出力の行の組み立てを持ち、どの OS でも流れる。
//! エラーは固定の英語の文言で、値・パスを含めない。

use std::fmt;

use fandhe_silicon_core::execution::{DType, OperandSpec};
use fandhe_silicon_core::parity::gemm_inputs::GemmGateRow;

/// 協調行列の GEMM の入口名。
const COOPMAT_ENTRY: &str = "coopmat_gemm_f32";

/// 8×8 のタイルを 1 つの simdgroup が受け持ち、`k` を 8 ずつ進めて積和する協調行列の GEMM。形は 8 の倍数に限る。
const COOPMAT_GEMM_MSL: &str = "#include <metal_stdlib>\n\
        #include <metal_simdgroup_matrix>\n\
        using namespace metal;\n\
        struct Dims { uint m; uint k; uint n; };\n\
        kernel void coopmat_gemm_f32(device const float* a [[buffer(0)]],\n\
                                    device const float* b [[buffer(1)]],\n\
                                    device float* c [[buffer(2)]],\n\
                                    constant Dims& dims [[buffer(3)]],\n\
                                    uint2 tile [[threadgroup_position_in_grid]]) {\n\
            uint row = tile.y * 8;\n\
            uint col = tile.x * 8;\n\
            simdgroup_float8x8 acc = make_filled_simdgroup_matrix<float, 8, 8>(0.0f);\n\
            for (uint i = 0; i < dims.k; i += 8) {\n\
                simdgroup_float8x8 ma;\n\
                simdgroup_float8x8 mb;\n\
                simdgroup_load(ma, a + row * dims.k + i, dims.k);\n\
                simdgroup_load(mb, b + i * dims.n + col, dims.n);\n\
                simdgroup_multiply_accumulate(acc, ma, mb, acc);\n\
            }\n\
            simdgroup_store(acc, c + row * dims.n + col, dims.n);\n\
        }\n";

/// タイルの一辺。
const TILE: usize = 8;
/// 1 つの simdgroup のスレッド数。
const SIMD_THREADS: u32 = 32;
/// 宣言の alignment（f32・u32 の幅）。
const ALIGNMENT: u32 = 4;

/// 部品の失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PartError {
    /// 要素数・添字が各型に収まらない。
    SizeOverflow,
    /// 列の長さ・寸法が期待と違う。
    LengthMismatch,
}

impl fmt::Display for PartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            Self::SizeOverflow => "size exceeds the supported range",
            Self::LengthMismatch => "sequence length does not match",
        };
        f.write_str(msg)
    }
}

/// 8 の倍数へ切り上げる。あふれたら `SizeOverflow`。
fn pad8(x: usize) -> Result<usize, PartError> {
    x.div_ceil(TILE)
        .checked_mul(TILE)
        .ok_or(PartError::SizeOverflow)
}

/// `rows`×`cols` の行優先の行列を、右と下を 0 で埋めて `rows_p`×`cols_p` にする。
fn pad_matrix(
    values: &[f32],
    rows: usize,
    cols: usize,
    rows_p: usize,
    cols_p: usize,
) -> Result<Vec<f32>, PartError> {
    let len = rows.checked_mul(cols).ok_or(PartError::SizeOverflow)?;
    let len_p = rows_p.checked_mul(cols_p).ok_or(PartError::SizeOverflow)?;
    if len != values.len() || rows > rows_p || cols > cols_p {
        return Err(PartError::LengthMismatch);
    }
    let mut out = vec![0.0f32; len_p];
    if cols == 0 {
        return Ok(out);
    }
    for (r, row) in values.chunks_exact(cols).enumerate() {
        out[r * cols_p..r * cols_p + cols].copy_from_slice(row);
    }
    Ok(out)
}

/// 詰めた `rows_p`×`cols_p` の行列から先頭の `rows`×`cols` を行優先で取り出す。
fn unpad_matrix(
    c: &[f32],
    rows: usize,
    cols: usize,
    rows_p: usize,
    cols_p: usize,
) -> Result<Vec<f32>, PartError> {
    let len_p = rows_p.checked_mul(cols_p).ok_or(PartError::SizeOverflow)?;
    if c.len() != len_p || rows > rows_p || cols > cols_p {
        return Err(PartError::LengthMismatch);
    }
    let mut out = Vec::with_capacity(rows.checked_mul(cols).ok_or(PartError::SizeOverflow)?);
    for r in 0..rows {
        out.extend_from_slice(&c[r * cols_p..r * cols_p + cols]);
    }
    Ok(out)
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

/// 起動の形。x が列のタイル数、y が行のタイル数で、threadgroup は 1 つの simdgroup。
fn launch(m: usize, k: usize, n: usize) -> Result<Launch, PartError> {
    pad8(k)?;
    Ok(Launch {
        groups: [to_u32(pad8(n)? / TILE)?, to_u32(pad8(m)? / TILE)?, 1],
        threads: [SIMD_THREADS, 1, 1],
    })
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

/// 宣言の組。slot 0〜2 が A・B・C（詰めた寸法）、slot 3 が `[m', k', n']` の定数。
#[derive(Debug, Clone, PartialEq, Eq)]
struct Declared {
    operands: Vec<Operand>,
}

impl Declared {
    /// 宣言の slot の並び。`BindingLayout` はこの並びそのものを使う。
    fn layout(&self) -> Vec<u32> {
        self.operands.iter().map(|o| o.slot).collect()
    }

    /// `OperandSpec` の並び。
    fn specs(&self) -> Vec<OperandSpec<'_>> {
        self.operands.iter().map(Operand::spec).collect()
    }
}

fn declared(m: usize, k: usize, n: usize) -> Result<Declared, PartError> {
    let (mp, kp, np) = (pad8(m)?, pad8(k)?, pad8(n)?);
    Ok(Declared {
        operands: vec![
            Operand::new(0, DType::F32, &[mp, kp], &[kp, 1])?,
            Operand::new(1, DType::F32, &[kp, np], &[np, 1])?,
            Operand::new(2, DType::F32, &[mp, np], &[np, 1])?,
            Operand::new(3, DType::U32, &[3], &[1])?,
        ],
    })
}

/// 定数 `[m', k', n']` の native endian の `u32` の並び（12 バイト）。
fn dims_bytes(m: usize, k: usize, n: usize) -> Result<Vec<u8>, PartError> {
    let words = [to_u32(pad8(m)?)?, to_u32(pad8(k)?)?, to_u32(pad8(n)?)?];
    Ok(words.iter().flat_map(|v| v.to_ne_bytes()).collect())
}

/// 入力の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Input {
    First,
    Special,
}

impl Input {
    fn name(self) -> &'static str {
        match self {
            Self::First => "first",
            Self::Special => "special",
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 1 入力の結果の行。比べた要素数・外れた要素数・出力のバイト列の sha256。
fn result_line(
    row: GemmGateRow,
    input: Input,
    compared: usize,
    mismatch: usize,
    digest: &[u8; 32],
) -> String {
    format!(
        "coopmat case={}/{} compared={compared} mismatch={mismatch} sha256={}",
        row.name(),
        input.name(),
        hex(digest)
    )
}

/// 条件を満たしたケースの数の行。
fn matched_line(matched: usize, total: usize) -> String {
    format!("cases matched={matched}/{total}")
}

#[cfg(test)]
mod pure_tests {
    use fandhe_silicon_core::execution::DType;
    use fandhe_silicon_core::hash::sha256_bytes;
    use fandhe_silicon_core::parity::gemm_inputs::GemmGateRow;

    use super::{
        COOPMAT_ENTRY, COOPMAT_GEMM_MSL, Input, Launch, PartError, declared, dims_bytes, launch,
        matched_line, pad_matrix, pad8, result_line, unpad_matrix,
    };

    fn sample(len: usize) -> Vec<f32> {
        (0..len).map(|i| (i % 251) as f32 + 1.0).collect()
    }

    #[test]
    fn pad8_rounds_up_to_multiples_of_eight() {
        let cases = [
            (0, 0),
            (1, 8),
            (8, 8),
            (9, 16),
            (37, 40),
            (41, 48),
            (53, 56),
        ];
        for (x, want) in cases {
            assert_eq!(pad8(x), Ok(want));
        }
        assert_eq!(pad8(usize::MAX), Err(PartError::SizeOverflow));
    }

    #[test]
    fn pad_then_unpad_restores_each_matrix_and_zero_fills_the_padding() {
        for row in GemmGateRow::ALL {
            let (m, k, n) = (row.m(), row.k(), row.n());
            for (rows, cols) in [(m, k), (k, n), (m, n)] {
                let (rp, cp) = (pad8(rows).unwrap(), pad8(cols).unwrap());
                let values = sample(rows * cols);
                let padded = pad_matrix(&values, rows, cols, rp, cp).unwrap();
                assert_eq!(padded.len(), rp * cp);
                for r in 0..rp {
                    for c in 0..cp {
                        if r >= rows || c >= cols {
                            assert_eq!(padded[r * cp + c], 0.0);
                        }
                    }
                }
                assert_eq!(unpad_matrix(&padded, rows, cols, rp, cp).unwrap(), values);
            }
        }
    }

    #[test]
    fn pad_and_unpad_reject_mismatched_lengths_and_inverted_extents() {
        let v = sample(6);
        assert_eq!(pad_matrix(&v, 2, 4, 8, 8), Err(PartError::LengthMismatch));
        assert_eq!(pad_matrix(&v, 2, 3, 1, 8), Err(PartError::LengthMismatch));
        assert_eq!(pad_matrix(&v, 2, 3, 8, 2), Err(PartError::LengthMismatch));
        assert_eq!(
            unpad_matrix(&sample(63), 2, 3, 8, 8),
            Err(PartError::LengthMismatch)
        );
        assert_eq!(
            unpad_matrix(&sample(64), 9, 3, 8, 8),
            Err(PartError::LengthMismatch)
        );
        assert_eq!(
            unpad_matrix(&sample(64), 2, 9, 8, 8),
            Err(PartError::LengthMismatch)
        );
    }

    #[test]
    fn launch_covers_each_row_with_one_simdgroup_per_tile() {
        let l = |groups| Launch {
            groups,
            threads: [32, 1, 1],
        };
        assert_eq!(launch(512, 512, 512), Ok(l([64, 64, 1])));
        assert_eq!(launch(2048, 2048, 2048), Ok(l([256, 256, 1])));
        assert_eq!(launch(4096, 4096, 4096), Ok(l([512, 512, 1])));
        assert_eq!(launch(4096, 4096, 1024), Ok(l([128, 512, 1])));
        assert_eq!(launch(37, 53, 41), Ok(l([6, 5, 1])));
        assert_eq!(launch(usize::MAX, 8, 8), Err(PartError::SizeOverflow));
        assert_eq!(launch(8, usize::MAX, 8), Err(PartError::SizeOverflow));
        assert_eq!(launch(8, 8, usize::MAX), Err(PartError::SizeOverflow));
    }

    #[test]
    fn declared_uses_padded_extents_and_dims_bytes_carry_them() {
        for row in GemmGateRow::ALL {
            let (m, k, n) = (row.m(), row.k(), row.n());
            let (mp, kp, np) = (
                pad8(m).unwrap() as u64,
                pad8(k).unwrap() as u64,
                pad8(n).unwrap() as u64,
            );
            let d = declared(m, k, n).unwrap();
            assert_eq!(d.layout(), vec![0, 1, 2, 3]);
            let specs = d.specs();
            let want: [(DType, Vec<u64>, Vec<i64>); 4] = [
                (DType::F32, vec![mp, kp], vec![kp as i64, 1]),
                (DType::F32, vec![kp, np], vec![np as i64, 1]),
                (DType::F32, vec![mp, np], vec![np as i64, 1]),
                (DType::U32, vec![3], vec![1]),
            ];
            for (i, (spec, (dtype, shape, stride))) in specs.iter().zip(want).enumerate() {
                assert_eq!(spec.slot, i as u32);
                assert_eq!(spec.dtype, dtype);
                assert_eq!(spec.shape, shape.as_slice());
                assert_eq!(spec.stride, stride.as_slice());
                assert_eq!(spec.alignment, 4);
            }
            let bytes = dims_bytes(m, k, n).unwrap();
            assert_eq!(bytes.len(), 12);
            let (chunks, rest) = bytes.as_chunks::<4>();
            assert!(rest.is_empty());
            let words: Vec<u64> = chunks
                .iter()
                .map(|w| u64::from(u32::from_ne_bytes(*w)))
                .collect();
            assert_eq!(words, vec![mp, kp, np]);
        }
        let odd = declared(37, 53, 41).unwrap();
        let s = odd.specs();
        assert_eq!(s[0].shape, [40u64, 56]);
        assert_eq!(s[0].stride, [56i64, 1]);
        assert_eq!(s[1].shape, [56u64, 48]);
        assert_eq!(s[1].stride, [48i64, 1]);
        assert_eq!(s[2].shape, [40u64, 48]);
        assert_eq!(s[2].stride, [48i64, 1]);
    }

    #[test]
    fn msl_declares_the_entry_once_and_uses_the_matrix_multiply() {
        let decl = format!("kernel void {COOPMAT_ENTRY}(");
        assert_eq!(COOPMAT_GEMM_MSL.matches(decl.as_str()).count(), 1);
        assert!(COOPMAT_GEMM_MSL.contains("simdgroup_multiply_accumulate"));
        assert_eq!(COOPMAT_ENTRY, "coopmat_gemm_f32");
    }

    #[test]
    fn lines_have_fixed_text() {
        let digest = sha256_bytes(b"");
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert_eq!(
            result_line(GemmGateRow::Sq512, Input::First, 262144, 0, &digest),
            format!("coopmat case=sq512/first compared=262144 mismatch=0 sha256={empty}")
        );
        assert_eq!(
            result_line(GemmGateRow::Odd37x41x53, Input::Special, 1517, 2, &digest),
            format!("coopmat case=odd37x41x53/special compared=1517 mismatch=2 sha256={empty}")
        );
        assert_eq!(matched_line(10, 10), "cases matched=10/10");
        assert_eq!(
            PartError::SizeOverflow.to_string(),
            "size exceeds the supported range"
        );
        assert_eq!(
            PartError::LengthMismatch.to_string(),
            "sequence length does not match"
        );
    }

    /// 文字列リテラルの継ぎ目と空白を取り除く。
    fn normalize(text: &str) -> String {
        text.replace("\\n", "")
            .chars()
            .filter(|c| *c != '\\' && !c.is_whitespace())
            .collect()
    }

    #[test]
    fn msl_matches_the_one_in_the_metallib_route_tests() {
        let source = include_str!("backend_metal.rs");
        let start_mark = "const COOPMAT_GEMM_MSL: &str = \"";
        assert_eq!(source.matches(start_mark).count(), 1);
        let after = &source[source.find(start_mark).unwrap() + start_mark.len()..];
        let end = after.find("\";").expect("end of the literal");
        let theirs = normalize(&after[..end]);
        assert!(!theirs.is_empty());
        assert!(theirs.contains("simdgroup_multiply_accumulate"));
        assert_eq!(theirs, normalize(COOPMAT_GEMM_MSL));
    }
}
/// 協調行列の GEMM の MSL を `create_pipeline_checked`（`MslWithOptions`・`Safe`）で作り、
/// `dispatch_checked` で投入して CPU の参照と比べる、`#[ignore]` 付きの試験（TASK-984 のポインタ）。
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
        Binding, BindingLayout, ConstantBinding, MslMathMode, PipelineInput,
    };
    use fandhe_silicon_core::hash::sha256_bytes;
    use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
    use fandhe_silicon_core::parity::binary16::widen_binary16_slice;
    use fandhe_silicon_core::parity::case_inputs::{OutputClass, classify};
    use fandhe_silicon_core::parity::cpu_reference::reference_gemm_f32;
    use fandhe_silicon_core::parity::gemm_inputs::{
        GemmGateRow, GemmInputDtype, generate_f32, reference_for,
    };
    use fandhe_silicon_core::parity::special_values::compare_f32_with_special_values;
    use fandhe_silicon_core::parity::tolerance::T1;

    use super::{
        COOPMAT_ENTRY, COOPMAT_GEMM_MSL, Input, PartError, declared, dims_bytes, launch,
        matched_line, pad_matrix, pad8, result_line, unpad_matrix,
    };
    use crate::backend_metal::MetalDeviceProvider;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(900);
    /// 1 回の投入の完了を待つ上限。
    const WAIT: Duration = Duration::from_secs(120);
    /// 最大の出力の行列（4096×4096 の f32）のバイト数。
    const LARGEST_C_BYTES: u64 = 4096 * 4096 * 4;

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

    /// f32 の列を native endian のバイト列にする。
    fn f32_ne_bytes(values: &[f32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_ne_bytes()).collect()
    }

    /// native endian のバイト列を f32 の列にする。端数があれば `LengthMismatch`。
    fn f32_from_ne_bytes(bytes: &[u8]) -> Result<Vec<f32>, PartError> {
        let (chunks, rest) = bytes.as_chunks::<4>();
        if !rest.is_empty() {
            return Err(PartError::LengthMismatch);
        }
        Ok(chunks.iter().map(|c| f32::from_ne_bytes(*c)).collect())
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

    /// 1 入力の結果。
    struct InputResult {
        compared: usize,
        mismatch: usize,
        first_mismatch: Option<usize>,
        digest: [u8; 32],
        reference_at_first: Option<f32>,
        actual_at_first: Option<f32>,
    }

    /// 1 入力を流して参照と比べる。確保したバッファは成否に関わらず解放する。
    fn run_input(
        device: &dyn Device,
        row: GemmGateRow,
        a: &[f32],
        b: &[f32],
        reference: &[f32],
    ) -> Result<InputResult, RunError> {
        let mut held: Vec<BufferHandle> = Vec::new();
        let result = input_body(device, row, a, b, reference, &mut held);
        for buf in held {
            device.memory().free(buf);
        }
        result
    }

    fn input_body(
        device: &dyn Device,
        row: GemmGateRow,
        a: &[f32],
        b: &[f32],
        reference: &[f32],
        held: &mut Vec<BufferHandle>,
    ) -> Result<InputResult, RunError> {
        let (m, k, n) = (row.m(), row.k(), row.n());
        let (mp, kp, np) = (
            pad8(m).map_err(|e| part("shape", e))?,
            pad8(k).map_err(|e| part("shape", e))?,
            pad8(n).map_err(|e| part("shape", e))?,
        );
        let decl = declared(m, k, n).map_err(|e| part("shape", e))?;
        let launch = launch(m, k, n).map_err(|e| part("shape", e))?;
        let dims = dims_bytes(m, k, n).map_err(|e| part("shape", e))?;
        let c_len = mp
            .checked_mul(np)
            .and_then(|len| len.checked_mul(4))
            .ok_or_else(|| err("shape", "size-overflow"))?;

        let compute = device
            .compute()
            .ok_or_else(|| err("compute", "no-compute"))?;
        let pipeline = compute
            .create_pipeline_checked(
                PipelineInput::MslWithOptions {
                    source: COOPMAT_GEMM_MSL,
                    entry_point: COOPMAT_ENTRY,
                    math_mode: MslMathMode::Safe,
                },
                &BindingLayout::new(decl.layout()),
                &decl.specs(),
            )
            .map_err(|e| err("pipeline", error_kind(&e)))?;

        let pa = pad_matrix(a, m, k, mp, kp).map_err(|e| part("pad", e))?;
        let pb = pad_matrix(b, k, n, kp, np).map_err(|e| part("pad", e))?;
        let ia = alloc_with(device, &pa, held)?;
        let ib = alloc_with(device, &pb, held)?;
        let ic = alloc(device, c_len, held)?;

        let bindings = [
            Binding::new(0, &held[ia], 0),
            Binding::new(1, &held[ib], 0),
            Binding::new(2, &held[ic], 0),
        ];
        let consts = [ConstantBinding::new(3, &dims)];
        let queue = device.queue();
        let mut encoder = queue.create_encoder();
        queue
            .dispatch_checked(
                &mut encoder,
                &pipeline,
                &bindings,
                &consts,
                &decl.specs(),
                launch.groups,
                launch.threads,
                &[],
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

        let c_bytes = u64::try_from(c_len).map_err(|_| err("download", "size-overflow"))?;
        let raw = device
            .memory()
            .download_blocking(&held[ic], 0, c_bytes)
            .map_err(|e| err("download", error_kind(&e)))?;
        let padded = f32_from_ne_bytes(&raw).map_err(|e| part("convert", e))?;
        let actual = unpad_matrix(&padded, m, n, mp, np).map_err(|e| part("convert", e))?;
        let cmp = compare_f32_with_special_values(reference, &actual, T1)
            .map_err(|_| err("compare", "compare-failed"))?;
        let first = cmp.first_mismatch();
        Ok(InputResult {
            compared: cmp.compared(),
            mismatch: cmp.exceeded() + cmp.non_finite_mismatch(),
            first_mismatch: first,
            digest: sha256_bytes(&f32_ne_bytes(&actual)),
            reference_at_first: first.and_then(|i| reference.get(i).copied()),
            actual_at_first: first.and_then(|i| actual.get(i).copied()),
        })
    }

    /// 出力の行を出す。外れた要素が無ければ真。
    fn report(row: GemmGateRow, input: Input, r: &InputResult) -> bool {
        println!(
            "{}",
            result_line(row, input, r.compared, r.mismatch, &r.digest)
        );
        if r.mismatch != 0 {
            println!(
                "coopmat case={}/{} first_mismatch={:?} reference={:?} actual={:?}",
                row.name(),
                input.name(),
                r.first_mismatch,
                r.reference_at_first,
                r.actual_at_first
            );
        }
        r.mismatch == 0
    }

    /// 1 入力を流して行を出す。流せなかったら固定の文言を出して失敗にする。
    fn run_or_fail(
        row: GemmGateRow,
        input: Input,
        device: &dyn Device,
        a: &[f32],
        b: &[f32],
        reference: &[f32],
    ) -> bool {
        match run_input(device, row, a, b, reference) {
            Ok(r) => report(row, input, &r),
            Err(e) => {
                println!("coopmat case={}/{} {e}", row.name(), input.name());
                panic!("coopmat case failed to run");
            }
        }
    }

    /// 1 つの行について、1 つ目の入力と特殊値を置いた入力を流して比べる。
    fn run_row(row: GemmGateRow) {
        let device = match open_device() {
            Ok(d) => d,
            Err(e) => panic!("{e}"),
        };
        let limit = device.limits().max_buffer_bytes;
        if limit < LARGEST_C_BYTES {
            println!("max_buffer_bytes={limit} required={LARGEST_C_BYTES}");
            panic!("the device buffer limit is below the largest output");
        }
        let (m, k, n) = (row.m(), row.k(), row.n());

        let inputs = generate_f32(row).expect("inputs");
        let half = inputs.to_binary16().expect("binary16 inputs");
        let a = widen_binary16_slice(half.a()).expect("widen a");
        let b = widen_binary16_slice(half.b()).expect("widen b");
        let reference = reference_for(row, GemmInputDtype::F16Acc, &inputs).expect("reference");
        let mut matched = 0usize;
        if run_or_fail(row, Input::First, &*device, &a, &b, reference.values()) {
            matched += 1;
        }

        let mut a2 = a.clone();
        let specials = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -0.0];
        for (r, v) in specials.into_iter().enumerate() {
            *a2.get_mut(r * k).expect("row has a first column") = v;
        }
        let reference2 = reference_gemm_f32(&a2, &b, m, k, n).expect("reference");
        for class in [OutputClass::Nan, OutputClass::PosInf, OutputClass::NegInf] {
            assert!(
                reference2.iter().any(|&x| classify(x) == class),
                "{}: no {class:?} in the reference",
                row.name()
            );
        }
        if run_or_fail(row, Input::Special, &*device, &a2, &b, &reference2) {
            matched += 1;
        }
        println!("{}", matched_line(matched, 2));
        assert_eq!(matched, 2, "{}: mismatching elements remain", row.name());
    }

    // 項目 ID のポインタ: PARITY-32
    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn coopmat_gemm_from_msl_with_safe_math_matches_the_cpu_reference_for_sq512() {
        within(|| run_row(GemmGateRow::Sq512));
    }

    // 項目 ID のポインタ: PARITY-32
    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn coopmat_gemm_from_msl_with_safe_math_matches_the_cpu_reference_for_sq2048() {
        within(|| run_row(GemmGateRow::Sq2048));
    }

    // 項目 ID のポインタ: PARITY-32
    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn coopmat_gemm_from_msl_with_safe_math_matches_the_cpu_reference_for_sq4096() {
        within(|| run_row(GemmGateRow::Sq4096));
    }

    // 項目 ID のポインタ: PARITY-32
    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn coopmat_gemm_from_msl_with_safe_math_matches_the_cpu_reference_for_rect4096x1024x4096() {
        within(|| run_row(GemmGateRow::Rect4096x1024x4096));
    }

    // 項目 ID のポインタ: PARITY-32
    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn coopmat_gemm_from_msl_with_safe_math_matches_the_cpu_reference_for_odd37x41x53() {
        within(|| run_row(GemmGateRow::Odd37x41x53));
    }
}
