//! バッファの置き場の値・置き場つきの確保の記述子・組の検査（TASK-1814 のポインタ）。
//!
//! `MemoryOps` の `prefetch_buffer`・`advise_buffer` に渡す値も置く。
//! 検査は純粋関数で、背後実装の API は呼ばず、確保もしない。背後実装が扱う置き場は、背後実装ごとに違う。

use super::BufferUsage;
use crate::error::ContractError;

/// バッファの置き場。値は 4 つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MemoryPlacement {
    /// CPU から読み書きできるメモリ。
    CpuVisible,
    /// GPU だけが読み書きするメモリ。
    GpuOnly,
    /// タイルの上だけにあり、メモリの裏付けを持たない。描画の添付のための値。
    TileOnly,
    /// CPU と GPU が、写しを挟まずに同じ確保を使うメモリ。
    Unified,
}

impl MemoryPlacement {
    /// CPU から読み書きできる置き場（`CpuVisible`・`Unified`）なら `true`。
    ///
    /// ```
    /// use fandhe_silicon_core::memory::MemoryPlacement;
    ///
    /// assert!(MemoryPlacement::Unified.is_cpu_visible());
    /// assert!(!MemoryPlacement::GpuOnly.is_cpu_visible());
    /// ```
    pub const fn is_cpu_visible(self) -> bool {
        matches!(self, Self::CpuVisible | Self::Unified)
    }
}

/// メモリの側。`prefetch_buffer`・`discard_and_prefetch_buffer`・`advise_buffer` に渡す。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MemoryLocation {
    /// バッファを確保した device。
    Device,
    /// ホスト。
    Host,
}

/// `Unified` の置き場のバッファの使われ方の助言。`advise_buffer` に渡す。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MemoryAdvice {
    /// ほとんど読むだけ。
    ReadMostly,
    /// 中身を置きたい側。
    PreferredLocation(MemoryLocation),
    /// バッファを確保した device が使う。
    AccessedByDevice,
}

/// 置き場を指定する確保の記述子。
///
/// 欄は非公開で、`new` と `with_*` で組み立てる。`new` が受けない指定は、どれも「指定しない」になる。
///
/// ```
/// use fandhe_silicon_core::memory::{AllocationDescriptor, BufferUsage, MemoryPlacement};
///
/// let desc = AllocationDescriptor::new(256, BufferUsage::UPLOAD, MemoryPlacement::CpuVisible)
///     .with_write_combined(true);
/// assert_eq!((desc.byte_len(), desc.write_combined()), (256, true));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AllocationDescriptor {
    byte_len: u64,
    usage: BufferUsage,
    placement: MemoryPlacement,
    write_combined: bool,
    within_budget: bool,
}

impl AllocationDescriptor {
    /// 大きさ・用途・置き場から作る。write-combined と予算の指定はしない。値は検査しない。
    pub const fn new(byte_len: u64, usage: BufferUsage, placement: MemoryPlacement) -> Self {
        Self {
            byte_len,
            usage,
            placement,
            write_combined: false,
            within_budget: false,
        }
    }

    /// CPU からの書き込みを write-combined にするかを替える。
    ///
    /// CPU が順に書くだけのバッファのための指定で、CPU からの読み出しは遅くなりうる。内容の意味は変わらない。
    #[must_use]
    pub const fn with_write_combined(mut self, write_combined: bool) -> Self {
        self.write_combined = write_combined;
        self
    }

    /// 予算を超えるなら確保を失敗させるかを替える。
    ///
    /// 指定した確保は、呼んだ時点の予算と使用量で照らす（[`check_memory_budget`](super::check_memory_budget)）。
    /// 予算か使用量を読めない device は、指定を無視せずに失敗を返す。後から他の確保で予算を超えないことは約束しない。
    ///
    /// ```
    /// use fandhe_silicon_core::memory::{AllocationDescriptor, BufferUsage, MemoryPlacement};
    ///
    /// let desc = AllocationDescriptor::new(16, BufferUsage::STORAGE, MemoryPlacement::CpuVisible);
    /// assert!(!desc.within_budget());
    /// assert!(desc.with_within_budget(true).within_budget());
    /// ```
    #[must_use]
    pub const fn with_within_budget(mut self, within_budget: bool) -> Self {
        self.within_budget = within_budget;
        self
    }

    /// 大きさ（バイト）。
    pub const fn byte_len(&self) -> u64 {
        self.byte_len
    }

    /// 用途。
    pub const fn usage(&self) -> BufferUsage {
        self.usage
    }

    /// 置き場。
    pub const fn placement(&self) -> MemoryPlacement {
        self.placement
    }

    /// CPU からの書き込みを write-combined にするか。
    pub const fn write_combined(&self) -> bool {
        self.write_combined
    }

    /// 予算を超えるなら確保を失敗させるか。
    pub const fn within_budget(&self) -> bool {
        self.within_budget
    }
}

/// 置き場と、write-combined の指定・用途の組を検査する。大きさと、背後実装が扱う置き場かは見ない。
///
/// # Errors
///
/// 次のどちらかは `InvalidArgument`。
///
/// - CPU から読み書きできない置き場（`GpuOnly`・`TileOnly`）に write-combined を指定した
/// - `GpuOnly` に、ホストの経路を持つ用途（`UPLOAD`・`DOWNLOAD`・`MAP_READ`・`MAP_WRITE`）を申告した
///
/// ```
/// use fandhe_silicon_core::memory::{
///     AllocationDescriptor, BufferUsage, MemoryPlacement, validate_placement,
/// };
///
/// let gpu = |usage| AllocationDescriptor::new(16, usage, MemoryPlacement::GpuOnly);
/// assert!(validate_placement(&gpu(BufferUsage::STORAGE)).is_ok());
/// assert!(validate_placement(&gpu(BufferUsage::STORAGE | BufferUsage::UPLOAD)).is_err());
/// ```
pub fn validate_placement(desc: &AllocationDescriptor) -> Result<(), ContractError> {
    let refused = |message: &str| Err(ContractError::InvalidArgument(message.into()));
    if desc.write_combined && !desc.placement.is_cpu_visible() {
        return refused("write-combined needs a CPU-visible or unified placement");
    }
    let host_path = [
        BufferUsage::UPLOAD,
        BufferUsage::DOWNLOAD,
        BufferUsage::MAP_READ,
        BufferUsage::MAP_WRITE,
    ];
    if desc.placement == MemoryPlacement::GpuOnly
        && host_path.iter().any(|usage| desc.usage.contains(*usage))
    {
        return refused(
            "a GPU-only placement does not take UPLOAD, DOWNLOAD, MAP_READ or MAP_WRITE",
        );
    }
    Ok(())
}
