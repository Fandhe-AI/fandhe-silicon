//! N・G のカーネルを走らせる口の型と trait（TASK-933）。
//!
//! feature `native-blocking-wait` を有効にしたビルドにだけある。操作と経路は値で渡し、メソッドは [`NativeKernelOps::run`] の 1 つ。
//! 値の検査は device に触らない純粋関数 [`NativeKernelRequest::check_operands`] に置き、背後実装と試験用の device が同じ規則を使う。
//! 要素のバイト数は f16 が 2、u32・f32 が 4。バッファは先頭から使う。
//! [`run_f32_probe`] は device の `native_kernels()` と `memory()` だけで f32 の要求を 1 回走らせて出力を返す（TASK-1347）。

use crate::capability::FeatureId;
use crate::device::Device;
use crate::error::ContractError;
use crate::feature_key::{FEATURE_SHADER_F16, FEATURE_SHADER_FLOAT32_ATOMIC, FEATURE_SUBGROUP};
use crate::memory::{BufferHandle, BufferUsage, MemoryOps, validate_allocation_size};

/// 印のバッファの大きさ（u32 1 個）のバイト数。
pub const MARKER_BYTES: u64 = 4;

/// 和の操作が出力 1 要素にまとめる入力の要素数。
pub const SUM_BLOCK_ELEMS: u64 = 256;

/// 走らせる操作。
///
/// 外の crate の `match` には `_` の腕が要る。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::native_kernel::NativeKernelOp;
/// fn name(o: NativeKernelOp) -> &'static str {
///     match o {
///         NativeKernelOp::F16Fma => "f16",
///         NativeKernelOp::SubgroupSumU32 => "u32",
///         NativeKernelOp::SubgroupSumF32 => "f32",
///         NativeKernelOp::AtomicAdd => "atomic",
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NativeKernelOp {
    /// f16 の積和。
    F16Fma,
    /// u32 の subgroup の総和。
    SubgroupSumU32,
    /// f32 の subgroup の総和。
    SubgroupSumF32,
    /// f32 の atomic の加算。
    AtomicAdd,
}

impl NativeKernelOp {
    /// 失敗の `Unsupported { op, .. }` に載せる名前。
    pub const fn name(self) -> &'static str {
        match self {
            Self::F16Fma => "f16_fma",
            Self::SubgroupSumU32 => "subgroup_sum_u32",
            Self::SubgroupSumF32 => "subgroup_sum_f32",
            Self::AtomicAdd => "atomic_add",
        }
    }

    /// 走らせられるかを決める能力の問合せの鍵。
    pub const fn feature(self) -> FeatureId {
        match self {
            Self::F16Fma => FEATURE_SHADER_F16,
            Self::SubgroupSumU32 | Self::SubgroupSumF32 => FEATURE_SUBGROUP,
            Self::AtomicAdd => FEATURE_SHADER_FLOAT32_ATOMIC,
        }
    }

    /// 入力のバッファの本数。f16 の積和は 3（a・b・c）、ほかは 1。
    pub const fn input_count(self) -> usize {
        match self {
            Self::F16Fma => 3,
            Self::SubgroupSumU32 | Self::SubgroupSumF32 | Self::AtomicAdd => 1,
        }
    }

    /// 入力・出力の要素 1 個のバイト数。
    const fn elem_bytes(self) -> u64 {
        match self {
            Self::F16Fma => 2,
            Self::SubgroupSumU32 | Self::SubgroupSumF32 | Self::AtomicAdd => 4,
        }
    }
}

/// 走らせる経路。
///
/// 外の crate の `match` には `_` の腕が要る。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::native_kernel::NativeKernelRoute;
/// fn name(r: NativeKernelRoute) -> &'static str {
///     match r {
///         NativeKernelRoute::Native => "n",
///         NativeKernelRoute::GpuEmulated => "g",
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NativeKernelRoute {
    /// チップの命令で走らせる。
    Native,
    /// チップ上の別の命令で再現して走らせる。
    GpuEmulated,
}

impl NativeKernelRoute {
    /// カーネルが印のバッファへ書く値。`Native` は `0x4E`、`GpuEmulated` は `0x47`。
    pub const fn marker(self) -> u32 {
        match self {
            Self::Native => 0x4E,
            Self::GpuEmulated => 0x47,
        }
    }
}

/// 走らせる要求の値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeKernelRequest {
    /// 操作。
    pub op: NativeKernelOp,
    /// 経路。
    pub route: NativeKernelRoute,
    /// 入力の要素数。
    pub n: u64,
    /// 出力の要素数。`AtomicAdd` のときだけ `Some`。
    pub m: Option<u64>,
}

fn invalid(msg: &str) -> ContractError {
    ContractError::InvalidArgument(msg.to_string())
}

/// 2 つのハンドルが同じバッファを指すとき `true`。
///
/// 世代・識別子・device の識別子の 3 つで照らす。大きさと用途は見ない。識別子は device ごとの番号なので、
/// device の識別子が違えば別のバッファ。
fn same_buffer(a: &BufferHandle, b: &BufferHandle) -> bool {
    a.__backend_generation() == b.__backend_generation()
        && a.__backend_id() == b.__backend_id()
        && a.__backend_device_id() == b.__backend_device_id()
}

impl NativeKernelRequest {
    /// 出力の要素数。f16 の積和は `n`、総和は `n` を 256 で切り上げた数、atomic の加算は `m`。
    ///
    /// `m` が `AtomicAdd` のときだけ `Some` という規則に外れると `InvalidArgument`。
    pub fn output_len(&self) -> Result<u64, ContractError> {
        match (self.op, self.m) {
            (NativeKernelOp::AtomicAdd, Some(m)) => Ok(m),
            (NativeKernelOp::AtomicAdd, None) => Err(invalid("atomic add requires m")),
            (_, Some(_)) => Err(invalid("m is only valid for atomic add")),
            (NativeKernelOp::F16Fma, None) => Ok(self.n),
            (NativeKernelOp::SubgroupSumU32 | NativeKernelOp::SubgroupSumF32, None) => {
                Ok(self.n.div_ceil(SUM_BLOCK_ELEMS))
            }
        }
    }

    /// 要求の値とバッファの本数・大きさを device に触らず検査する。
    ///
    /// 順は、`m` の有無、`n == 0`、`m == Some(0)`、バイト数のあふれ、`max_buffer_bytes` の超過、入力の本数、
    /// 入力・出力・印の大きさの不足、出力か印がほかの引数と同じバッファ。外れは全て `InvalidArgument`。
    /// 入力どうしが同じバッファなのは通す。
    pub fn check_operands(
        &self,
        inputs: &[&BufferHandle],
        output: &BufferHandle,
        marker: &BufferHandle,
        max_buffer_bytes: u64,
    ) -> Result<(), ContractError> {
        let out_len = self.output_len()?;
        if self.n == 0 {
            return Err(invalid("n must be positive"));
        }
        if self.m == Some(0) {
            return Err(invalid("m must be positive"));
        }
        let elem = self.op.elem_bytes();
        let in_bytes = self
            .n
            .checked_mul(elem)
            .ok_or_else(|| invalid("input byte size overflows"))?;
        let out_bytes = out_len
            .checked_mul(elem)
            .ok_or_else(|| invalid("output byte size overflows"))?;
        validate_allocation_size(in_bytes, max_buffer_bytes)?;
        validate_allocation_size(out_bytes, max_buffer_bytes)?;
        if inputs.len() != self.op.input_count() {
            return Err(invalid("input buffer count does not match the operation"));
        }
        if inputs.iter().any(|b| b.size() < in_bytes) {
            return Err(invalid("input buffer is smaller than the input"));
        }
        if output.size() < out_bytes {
            return Err(invalid("output buffer is smaller than the output"));
        }
        if marker.size() < MARKER_BYTES {
            return Err(invalid("marker buffer is smaller than 4 bytes"));
        }
        if inputs.iter().any(|b| same_buffer(b, output)) {
            return Err(invalid("output buffer is also an input buffer"));
        }
        if same_buffer(marker, output) || inputs.iter().any(|b| same_buffer(b, marker)) {
            return Err(invalid("marker buffer is also an input or output buffer"));
        }
        Ok(())
    }
}

/// N・G のカーネルを走らせる操作の集まり。
pub trait NativeKernelOps {
    /// 要求のカーネルを 1 回走らせ、投入の完了を確かめてから戻る。
    ///
    /// - 前提: 印のバッファは呼び出し側が確保し、0 で埋めて渡す。buffer は先頭から使う。呼び出し側が排他の借用を持つ。
    /// - 戻り値: 完了後に `Ok(())`。印には経路の [`NativeKernelRoute::marker`] の値が 1 回書かれる。
    /// - エラー: 照らす順は、ロストで `DeviceLost`、値で `InvalidArgument`（[`NativeKernelRequest::check_operands`] と同じ規則）、
    ///   別の device のバッファで `DeviceMismatch`、走らせられない経路で `Unsupported { op: request.op.name(), .. }`。
    ///   エラーのとき投入せず、出力と印に触れない。
    fn run(
        &self,
        request: &NativeKernelRequest,
        inputs: &[&BufferHandle],
        output: &BufferHandle,
        marker: &BufferHandle,
    ) -> Result<(), ContractError>;
}

/// 長さ `len` の 0 のバイト列を、ホストの確保の失敗で abort せずに作る。
fn zero_bytes(len: u64) -> Result<Vec<u8>, ContractError> {
    let failed = || ContractError::AllocationFailed {
        requested_bytes: len,
    };
    let n = usize::try_from(len).map_err(|_| failed())?;
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_| failed())?;
    v.resize(n, 0);
    Ok(v)
}

/// f32 の列をリトルエンディアンのバイト列にする。確保の失敗は abort せず `AllocationFailed` で返す。
fn f32s_to_bytes(input: &[f32]) -> Result<Vec<u8>, ContractError> {
    let len = (input.len() as u64).saturating_mul(4);
    let failed = || ContractError::AllocationFailed {
        requested_bytes: len,
    };
    let n = input.len().checked_mul(4).ok_or_else(failed)?;
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_| failed())?;
    for x in input {
        v.extend_from_slice(&x.to_le_bytes());
    }
    Ok(v)
}

/// 確保・書き込み・実行・取り出しを行う。確保した buffer は成否によらず `buffers` に残る。
fn run_with_buffers(
    memory: &dyn MemoryOps,
    ops: &dyn NativeKernelOps,
    request: &NativeKernelRequest,
    input: &[f32],
    sizes: [u64; 2],
    buffers: &mut Vec<BufferHandle>,
) -> Result<Vec<f32>, ContractError> {
    let [in_bytes, out_bytes] = sizes;
    let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    for bytes in [in_bytes, out_bytes, MARKER_BYTES] {
        buffers.push(memory.allocate(bytes, usage)?);
    }
    let [input_buf, output_buf, marker_buf] = buffers.as_slice() else {
        return Err(invalid("buffers are not allocated"));
    };
    let bytes = f32s_to_bytes(input)?;
    memory.upload(input_buf, 0, &bytes)?;
    memory.upload(output_buf, 0, &zero_bytes(out_bytes)?)?;
    memory.upload(marker_buf, 0, &zero_bytes(MARKER_BYTES)?)?;
    ops.run(request, &[input_buf], output_buf, marker_buf)?;
    let out = memory.download_blocking(output_buf, 0, out_bytes)?;
    if u64::try_from(out.len()).ok() != Some(out_bytes) {
        return Err(invalid("downloaded byte size does not match the output"));
    }
    let (chunks, _) = out.as_chunks::<4>();
    let failed = || ContractError::AllocationFailed {
        requested_bytes: out_bytes,
    };
    let mut values = Vec::new();
    values
        .try_reserve_exact(chunks.len())
        .map_err(|_| failed())?;
    values.extend(chunks.iter().map(|c| f32::from_le_bytes(*c)));
    Ok(values)
}

/// f32 の小さな確かめを device の `native_kernels()` と `memory()` だけで 1 回流し、出力を返す。
///
/// - 前提: 操作は `SubgroupSumF32` か `AtomicAdd`。`input.len()` は `request.n` と等しい。
/// - 戻り値: 出力の `output_len()` 個の f32。buffer は成否によらず解放する。
/// - エラー: 値の外れは device に触れず `InvalidArgument`。`native_kernels()` が無ければ `Unsupported`。`run` の失敗はそのまま返す。
///
/// 照らす順と試験は `docs/native-probe.md`。
pub fn run_f32_probe(
    device: &dyn Device,
    request: &NativeKernelRequest,
    input: &[f32],
) -> Result<Vec<f32>, ContractError> {
    if !matches!(
        request.op,
        NativeKernelOp::SubgroupSumF32 | NativeKernelOp::AtomicAdd
    ) {
        return Err(invalid("operation is not an f32 operation"));
    }
    let out_len = request.output_len()?;
    if request.n == 0 {
        return Err(invalid("n must be positive"));
    }
    if request.m == Some(0) {
        return Err(invalid("m must be positive"));
    }
    if u64::try_from(input.len()).ok() != Some(request.n) {
        return Err(invalid("input length does not match n"));
    }
    let elem = request.op.elem_bytes();
    let in_bytes = request
        .n
        .checked_mul(elem)
        .ok_or_else(|| invalid("input byte size overflows"))?;
    let out_bytes = out_len
        .checked_mul(elem)
        .ok_or_else(|| invalid("output byte size overflows"))?;
    let Some(ops) = device.native_kernels() else {
        return Err(ContractError::Unsupported {
            op: request.op.name(),
            backend: device.backend(),
        });
    };
    let memory = device.memory();
    let mut buffers = Vec::with_capacity(3);
    let result = run_with_buffers(
        memory,
        ops,
        request,
        input,
        [in_bytes, out_bytes],
        &mut buffers,
    );
    for b in buffers.drain(..) {
        memory.free(b);
    }
    result
}
