//! 経路が `Route::Native`・`Route::GpuEmulated` に決まった入口が、device のカーネルで計算する本体の置き場
//! （`docs/spec/05-tasks.md` の TASK-933）。
//!
//! `Exec` の入口（`entry`）から呼ばれ、下-1 の `native_kernels()` の `run` を 1 回呼ぶ。
//! feature `native-blocking-wait` のビルドにだけ在る。
//!
//! - `native_kernels()` を持たない device には、入口の名前の `Unsupported` を返し、`memory()` を呼ばない。
//! - 下-1 の `Err` はそのまま返し、ほかの経路でやり直さない。
//! - device の形は、渡された buffer をそのまま `run` に渡し、印の buffer だけを確保する。持ち主・用途・長さ・重なりは下-1 が照らす。
//! - 確保した buffer は、成功でも失敗でも全部 `free` する。使用中の buffer の守りは下-1 が持つ。
//! - カーネルが印の buffer に経路の値を書いていなければ、結果を返さず `BackendFailure` にする。

use crate::device_cpu::reserve;
use crate::route::Route;
use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MemoryOps};
use fandhe_silicon_core::native_kernel::{
    MARKER_BYTES, NativeKernelOp, NativeKernelOps, NativeKernelRequest, NativeKernelRoute,
};

/// 下-1 の転送の位置と長さの単位のバイト数。
const TRANSFER_UNIT: u64 = 4;

/// host の列の形の f16 の融合積和。入口が長さを照らした後に呼ぶ。
pub(crate) fn f16_fma_host(
    device: &dyn Device,
    route: Route,
    n: u64,
    inputs: [&[u16]; 3],
    out: &mut [u16],
) -> Result<(), ContractError> {
    Kernel::new(device, route, NativeKernelOp::F16Fma, n, None)?.run_host(
        &inputs,
        out,
        u16::to_le_bytes,
        u16::from_le_bytes,
    )
}

/// host の列の形の u32 の subgroup の総和。入口が長さを照らした後に呼ぶ。
pub(crate) fn subgroup_sum_u32_host(
    device: &dyn Device,
    route: Route,
    n: u64,
    x: &[u32],
    out: &mut [u32],
) -> Result<(), ContractError> {
    Kernel::new(device, route, NativeKernelOp::SubgroupSumU32, n, None)?.run_host(
        &[x],
        out,
        u32::to_le_bytes,
        u32::from_le_bytes,
    )
}

/// host の列の形の f32 の subgroup の総和。非正規化数の判定は入口が済ませている。
pub(crate) fn subgroup_sum_f32_host(
    device: &dyn Device,
    route: Route,
    n: u64,
    x: &[f32],
    out: &mut [f32],
) -> Result<(), ContractError> {
    Kernel::new(device, route, NativeKernelOp::SubgroupSumF32, n, None)?.run_host(
        &[x],
        out,
        f32::to_le_bytes,
        f32::from_le_bytes,
    )
}

/// host の列の形の atomic の f32 の加算。非正規化数の判定は入口が済ませている。
pub(crate) fn atomic_add_host(
    device: &dyn Device,
    route: Route,
    n: u64,
    m: u64,
    x: &[f32],
    out: &mut [f32],
) -> Result<(), ContractError> {
    Kernel::new(device, route, NativeKernelOp::AtomicAdd, n, Some(m))?.run_host(
        &[x],
        out,
        f32::to_le_bytes,
        f32::from_le_bytes,
    )
}

/// device の buffer の形の f16 の融合積和。`n` が奇数でも、そのまま `run` に渡す。
///
/// 入口は 4 つの buffer の排他の借用を、この関数が戻るまで持つ。
pub(crate) fn f16_fma_device(
    device: &dyn Device,
    route: Route,
    n: u64,
    [a, b, c]: [&BufferHandle; 3],
    out: &BufferHandle,
) -> Result<(), ContractError> {
    Kernel::new(device, route, NativeKernelOp::F16Fma, n, None)?.run_device(&[a, b, c], out)
}

/// device の buffer の形の u32 の subgroup の総和。
///
/// 入口は 2 つの buffer の排他の借用を、この関数が戻るまで持つ。
pub(crate) fn subgroup_sum_u32_device(
    device: &dyn Device,
    route: Route,
    n: u64,
    x: &BufferHandle,
    out: &BufferHandle,
) -> Result<(), ContractError> {
    Kernel::new(device, route, NativeKernelOp::SubgroupSumU32, n, None)?.run_device(&[x], out)
}

/// device の buffer の形の f32 の subgroup の総和。非正規化数の判定は入口が済ませている。
///
/// 入口は 2 つの buffer の排他の借用を、この関数が戻るまで持つ。
pub(crate) fn subgroup_sum_f32_device(
    device: &dyn Device,
    route: Route,
    n: u64,
    x: &BufferHandle,
    out: &BufferHandle,
) -> Result<(), ContractError> {
    Kernel::new(device, route, NativeKernelOp::SubgroupSumF32, n, None)?.run_device(&[x], out)
}

/// device の buffer の形の atomic の f32 の加算。非正規化数の判定は入口が済ませている。
///
/// 入口は 2 つの buffer の排他の借用を、この関数が戻るまで持つ。
pub(crate) fn atomic_add_device(
    device: &dyn Device,
    route: Route,
    n: u64,
    m: u64,
    x: &BufferHandle,
    out: &BufferHandle,
) -> Result<(), ContractError> {
    Kernel::new(device, route, NativeKernelOp::AtomicAdd, n, Some(m))?.run_device(&[x], out)
}

/// 確保する buffer の用途。host の形の列と印に使う。
fn usage() -> BufferUsage {
    BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
}

/// 1 回の呼び出しで使う下-1 の口と要求の値。
struct Kernel<'d> {
    device: &'d dyn Device,
    memory: &'d dyn MemoryOps,
    ops: &'d dyn NativeKernelOps,
    request: NativeKernelRequest,
}

impl<'d> Kernel<'d> {
    /// `native_kernels()` を持たない device と、GPU でない経路は、操作の名前の `Unsupported` にする。
    fn new(
        device: &'d dyn Device,
        route: Route,
        op: NativeKernelOp,
        n: u64,
        m: Option<u64>,
    ) -> Result<Self, ContractError> {
        let unsupported = || ContractError::Unsupported {
            op: op.name(),
            backend: device.backend(),
        };
        let route = match route {
            Route::Native => NativeKernelRoute::Native,
            Route::GpuEmulated => NativeKernelRoute::GpuEmulated,
            Route::Cpu => return Err(unsupported()),
        };
        let ops = device.native_kernels().ok_or_else(unsupported)?;
        Ok(Self {
            device,
            memory: device.memory(),
            ops,
            request: NativeKernelRequest { op, route, n, m },
        })
    }

    /// host の列を buffer へ移して走らせ、印と長さを照らした後に `out` へ 1 回だけ写す。
    ///
    /// `inputs` の各列は `n` 要素、`out` は操作の出力の数で、入口が照らしている。`Err` のとき `out` は変えない。
    fn run_host<T: Copy, const N: usize>(
        &self,
        inputs: &[&[T]],
        out: &mut [T],
        encode: fn(T) -> [u8; N],
        decode: fn([u8; N]) -> T,
    ) -> Result<(), ContractError> {
        let mut buffers = Vec::with_capacity(inputs.len() + 2);
        let result = self.run_with_buffers(inputs, out.len(), encode, &mut buffers);
        for buffer in buffers {
            self.memory.free(buffer);
        }
        let bytes = result?;
        let (words, _) = bytes.as_chunks::<N>();
        for (value, word) in out.iter_mut().zip(words) {
            *value = decode(*word);
        }
        Ok(())
    }

    /// 渡された buffer のまま走らせ、印を照らす。確保するのは印の buffer だけで、成否によらず解放する。
    ///
    /// `run` が始まった後の `Err` では、`output` の中身は決まらない。
    fn run_device(
        &self,
        inputs: &[&BufferHandle],
        output: &BufferHandle,
    ) -> Result<(), ContractError> {
        let marker = self.memory.allocate(MARKER_BYTES, usage())?;
        let result = self.run_checked(inputs, output, &marker);
        self.memory.free(marker);
        result
    }

    /// 印の buffer を 0 で埋め、`run` を 1 回呼び、印を照らす。
    fn run_checked(
        &self,
        inputs: &[&BufferHandle],
        output: &BufferHandle,
        marker: &BufferHandle,
    ) -> Result<(), ContractError> {
        self.memory.upload(marker, 0, &zeroed(MARKER_BYTES)?)?;
        self.ops.run(&self.request, inputs, output, marker)?;
        self.check_marker(marker)
    }

    /// 確保・書き込み・実行・印の照らし・読み戻しを行い、出力のバイト列（余りを含む）を返す。
    ///
    /// 確保した buffer は成否によらず `buffers` に残る。並びは入力・出力・印。
    fn run_with_buffers<T: Copy, const N: usize>(
        &self,
        inputs: &[&[T]],
        out_len: usize,
        encode: fn(T) -> [u8; N],
        buffers: &mut Vec<BufferHandle>,
    ) -> Result<Vec<u8>, ContractError> {
        let in_bytes = transfer_len(self.request.n, N)?;
        let out_bytes = transfer_len(out_len as u64, N)?;
        for _ in inputs {
            buffers.push(self.memory.allocate(in_bytes, usage())?);
        }
        buffers.push(self.memory.allocate(out_bytes, usage())?);
        buffers.push(self.memory.allocate(MARKER_BYTES, usage())?);
        let [input_bufs @ .., output, marker] = buffers.as_slice() else {
            return Err(ContractError::InvalidArgument(
                "buffers are not allocated".to_string(),
            ));
        };
        for (buffer, values) in input_bufs.iter().zip(inputs) {
            let mut bytes = zeroed(in_bytes)?;
            let (words, _) = bytes.as_chunks_mut::<N>();
            for (word, value) in words.iter_mut().zip(*values) {
                *word = encode(*value);
            }
            self.memory.upload(buffer, 0, &bytes)?;
        }
        self.memory.upload(output, 0, &zeroed(out_bytes)?)?;
        let input_refs: Vec<&BufferHandle> = input_bufs.iter().collect();
        self.run_checked(&input_refs, output, marker)?;
        self.download(output, out_bytes)
    }

    /// 印の buffer を読み、経路の値と違えば `BackendFailure` を返す。
    fn check_marker(&self, marker: &BufferHandle) -> Result<(), ContractError> {
        let bytes = self.download(marker, MARKER_BYTES)?;
        let expected = self.request.route.marker();
        if bytes != expected.to_le_bytes() {
            return Err(self.failure(
                self.request.op.name(),
                format!("kernel did not write the route marker {expected:#x}"),
            ));
        }
        Ok(())
    }

    /// `buffer` の先頭 `len` バイトを読む。返った長さが違えば `BackendFailure`。
    fn download(&self, buffer: &BufferHandle, len: u64) -> Result<Vec<u8>, ContractError> {
        let bytes = self.memory.download_blocking(buffer, 0, len)?;
        if u64::try_from(bytes.len()) != Ok(len) {
            return Err(self.failure(
                "download_blocking",
                format!("returned {} bytes, expected {len}", bytes.len()),
            ));
        }
        Ok(bytes)
    }

    fn failure(&self, op: &'static str, detail: String) -> ContractError {
        ContractError::BackendFailure {
            op,
            backend: self.device.backend(),
            detail,
        }
    }
}

/// `count` 要素 × `elem` バイトを、転送の単位の倍数へ切り上げた長さ。
fn transfer_len(count: u64, elem: usize) -> Result<u64, ContractError> {
    crate::length::byte_len(count, elem as u64)?
        .checked_next_multiple_of(TRANSFER_UNIT)
        .ok_or_else(|| {
            ContractError::InvalidArgument("required byte length overflows u64".to_string())
        })
}

/// 長さ `len` の 0 のバイト列。確保できなければ `AllocationFailed`。
fn zeroed(len: u64) -> Result<Vec<u8>, ContractError> {
    let n = usize::try_from(len).map_err(|_| ContractError::AllocationFailed {
        requested_bytes: len,
    })?;
    let mut bytes = reserve(n)?;
    bytes.resize(n, 0);
    Ok(bytes)
}
