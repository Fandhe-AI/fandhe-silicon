//! 別のプロセスへ渡すイベントとメモリの export のハンドル（TASK-2129 のポインタ）。
//!
//! メモリのハンドルは unix だけにあり、fd を必ず 1 つ持つ。`into_fd` を呼ばずに drop すると fd は閉じる。
//! どちらのハンドルも `Clone`・`Copy` を実装せず、`into_*` が値を消費する。
//! `__backend_new` は safe なので誰でも呼べる。この crate は欄の値も fd の指す物も検査しない。

use super::PhysicalGpuId;
use std::fmt;
#[cfg(unix)]
use std::os::fd::OwnedFd;

/// export したイベントのハンドル。64 バイトの値を持つ。
///
/// `Debug` は 64 バイトを出さない。
///
/// 複製する書き方は、`clone` が存在しないためコンパイルできない。
///
/// ```compile_fail,E0599
/// use fandhe_silicon_core::interop::IpcEventHandle;
///
/// let handle = IpcEventHandle::__backend_new([0; 64], None);
/// let _copy = handle.clone();
/// ```
pub struct IpcEventHandle {
    bytes: [u8; 64],
    source_gpu: Option<PhysicalGpuId>,
}

impl IpcEventHandle {
    /// 背後実装がハンドルを作る。値は検査しない。
    #[doc(hidden)]
    pub fn __backend_new(bytes: [u8; 64], source_gpu: Option<PhysicalGpuId>) -> Self {
        Self { bytes, source_gpu }
    }

    /// export 元の物理 GPU の識別子を読む。値を持たなければ `None`。
    #[doc(hidden)]
    pub fn __backend_source_gpu(&self) -> Option<&PhysicalGpuId> {
        self.source_gpu.as_ref()
    }

    /// ハンドルを消費して 64 バイトを取り出す。
    pub fn into_bytes(self) -> [u8; 64] {
        self.bytes
    }
}

impl fmt::Debug for IpcEventHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IpcEventHandle")
            .field("source_gpu", &self.source_gpu)
            .finish_non_exhaustive()
    }
}

/// export したメモリの、別のプロセスと共有できるハンドル。
///
/// 複製する書き方は、`clone` が存在しないためコンパイルできない。
///
/// ```compile_fail,E0599
/// use fandhe_silicon_core::interop::ShareableMemoryHandle;
///
/// let fd = std::fs::File::open("/dev/null").expect("open").into();
/// let handle = ShareableMemoryHandle::__backend_new(fd, 16, 4096, None);
/// let _copy = handle.clone();
/// ```
#[cfg(unix)]
#[derive(Debug)]
pub struct ShareableMemoryHandle {
    fd: OwnedFd,
    byte_len: u64,
    allocation_size: u64,
    source_gpu: Option<PhysicalGpuId>,
}

#[cfg(unix)]
impl ShareableMemoryHandle {
    /// 背後実装がハンドルを作る。fd の所有はハンドルに移る。値は検査しない。
    #[doc(hidden)]
    pub fn __backend_new(
        fd: OwnedFd,
        byte_len: u64,
        allocation_size: u64,
        source_gpu: Option<PhysicalGpuId>,
    ) -> Self {
        Self {
            fd,
            byte_len,
            allocation_size,
            source_gpu,
        }
    }

    /// export 元の物理 GPU の識別子を読む。値を持たなければ `None`。
    #[doc(hidden)]
    pub fn __backend_source_gpu(&self) -> Option<&PhysicalGpuId> {
        self.source_gpu.as_ref()
    }

    /// バッファの長さ（バイト）。
    pub fn byte_len(&self) -> u64 {
        self.byte_len
    }

    /// 元の確保の大きさ（バイト）。
    pub fn allocation_size(&self) -> u64 {
        self.allocation_size
    }

    /// ハンドルを消費して fd を取り出す。以後の fd は呼び手が持つ。
    pub fn into_fd(self) -> OwnedFd {
        self.fd
    }
}
