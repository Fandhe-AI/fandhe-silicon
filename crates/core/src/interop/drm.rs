//! DRM の並べ方（format modifier）・ノード番号の問合せの結果の型と、dma-buf の export のハンドル（TASK-2129 のポインタ）。
//!
//! ハンドルと plane の配置の型は unix だけにある。
//! ハンドルは fd を必ず 1 つ持ち、`Clone`・`Copy` を実装しない。`into_fd` を呼ばずに drop すると fd は閉じる。
//! `__backend_new` は safe なので誰でも呼べる。この crate は欄の値も fd の指す物も検査しない。

#[cfg(unix)]
use std::os::fd::OwnedFd;

/// DRM の並べ方 1 つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct DrmFormatModifier {
    /// DRM の format modifier の値。
    pub modifier: u64,
    /// その並べ方での plane の数。
    pub plane_count: u32,
}

impl DrmFormatModifier {
    /// 欄の順に値を受けて作る。値は検査しない。
    pub const fn new(modifier: u64, plane_count: u32) -> Self {
        Self {
            modifier,
            plane_count,
        }
    }
}

/// DRM のノードの device 番号。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct DrmDeviceNumber {
    /// major 番号。
    pub major: i64,
    /// minor 番号。
    pub minor: i64,
}

impl DrmDeviceNumber {
    /// 欄の順に値を受けて作る。値は検査しない。
    pub const fn new(major: i64, minor: i64) -> Self {
        Self { major, minor }
    }
}

/// device に対応する DRM のノード。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct DrmNode {
    /// primary ノードの番号。無ければ `None`。
    pub primary: Option<DrmDeviceNumber>,
    /// render ノードの番号。無ければ `None`。
    pub render: Option<DrmDeviceNumber>,
}

impl DrmNode {
    /// 欄の順に値を受けて作る。
    pub const fn new(primary: Option<DrmDeviceNumber>, render: Option<DrmDeviceNumber>) -> Self {
        Self { primary, render }
    }
}

/// DRM の並べ方を持つ画像の plane 1 つの配置。
#[cfg(unix)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct DrmPlaneLayout {
    /// fd の指すメモリの先頭から plane までの位置（バイト）。
    pub offset: u64,
    /// 行の間隔（バイト）。
    pub row_pitch: u64,
    /// plane の大きさ（バイト）。
    pub size: u64,
}

#[cfg(unix)]
impl DrmPlaneLayout {
    /// 欄の順に値を受けて作る。値は検査しない。
    pub const fn new(offset: u64, row_pitch: u64, size: u64) -> Self {
        Self {
            offset,
            row_pitch,
            size,
        }
    }
}

/// export したバッファの dma-buf のハンドル。
///
/// 複製する書き方は、`clone` が存在しないためコンパイルできない。
///
/// ```compile_fail,E0599
/// use fandhe_silicon_core::interop::ExternalDmaBufHandle;
///
/// let fd = std::fs::File::open("/dev/null").expect("open").into();
/// let handle = ExternalDmaBufHandle::__backend_new(fd, 16, 4096);
/// let _copy = handle.clone();
/// ```
#[cfg(unix)]
#[derive(Debug)]
pub struct ExternalDmaBufHandle {
    fd: OwnedFd,
    byte_len: u64,
    allocation_size: u64,
}

#[cfg(unix)]
impl ExternalDmaBufHandle {
    /// 背後実装がハンドルを作る。fd の所有はハンドルに移る。値は検査しない。
    #[doc(hidden)]
    pub fn __backend_new(fd: OwnedFd, byte_len: u64, allocation_size: u64) -> Self {
        Self {
            fd,
            byte_len,
            allocation_size,
        }
    }

    /// バッファの長さ（バイト）。
    pub fn byte_len(&self) -> u64 {
        self.byte_len
    }

    /// dma-buf の元の確保の大きさ（バイト）。
    pub fn allocation_size(&self) -> u64 {
        self.allocation_size
    }

    /// ハンドルを消費して fd を取り出す。以後の fd は呼び手が持つ。
    pub fn into_fd(self) -> OwnedFd {
        self.fd
    }
}

/// export した DRM の並べ方を持つ画像のハンドル。
///
/// 複製する書き方は、`clone` が存在しないためコンパイルできない。
///
/// ```compile_fail,E0599
/// use fandhe_silicon_core::interop::ExternalDrmImageHandle;
///
/// let fd = std::fs::File::open("/dev/null").expect("open").into();
/// let handle = ExternalDrmImageHandle::__backend_new(fd, 0, Vec::new());
/// let _copy = handle.clone();
/// ```
#[cfg(unix)]
#[derive(Debug)]
pub struct ExternalDrmImageHandle {
    fd: OwnedFd,
    modifier: u64,
    planes: Vec<DrmPlaneLayout>,
}

#[cfg(unix)]
impl ExternalDrmImageHandle {
    /// 背後実装がハンドルを作る。fd の所有はハンドルに移る。値は検査しない。
    #[doc(hidden)]
    pub fn __backend_new(fd: OwnedFd, modifier: u64, planes: Vec<DrmPlaneLayout>) -> Self {
        Self {
            fd,
            modifier,
            planes,
        }
    }

    /// 画像の並べ方（DRM の format modifier の値）。
    pub fn modifier(&self) -> u64 {
        self.modifier
    }

    /// plane の配置。
    pub fn planes(&self) -> &[DrmPlaneLayout] {
        &self.planes
    }

    /// ハンドルを消費して fd を取り出す。以後の fd は呼び手が持つ。
    pub fn into_fd(self) -> OwnedFd {
        self.fd
    }
}
