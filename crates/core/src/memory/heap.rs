//! 明示のヒープと、バッファに要る大きさの問合せが受け渡す型（TASK-1817 のポインタ）。
//!
//! `MemoryOps` のヒープの操作が受け渡す型だけを置く。メモリを確保する処理はここに無い。

use super::BufferUsage;

/// ヒープを作る記述子。欄は非公開で、値は検査しない。
///
/// ```
/// use fandhe_silicon_core::memory::{BufferUsage, HeapDescriptor};
///
/// let desc = HeapDescriptor::new(4096, BufferUsage::STORAGE);
/// assert_eq!((desc.byte_len(), desc.usage()), (4096, BufferUsage::STORAGE));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HeapDescriptor {
    byte_len: u64,
    usage: BufferUsage,
}

impl HeapDescriptor {
    /// 大きさと、置くバッファの用途の集合から作る。
    pub const fn new(byte_len: u64, usage: BufferUsage) -> Self {
        Self { byte_len, usage }
    }

    /// 作ったときの大きさ（バイト）。
    pub const fn byte_len(&self) -> u64 {
        self.byte_len
    }

    /// 作ったときの用途の集合。
    pub const fn usage(&self) -> BufferUsage {
        self.usage
    }
}

/// ヒープのハンドル。
///
/// 作るのは背後実装だけで、`Clone`・`Copy` を持たない。中身の番号は公開しない。
///
/// 欄は非公開なので、外から組み立てられない。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::memory::HeapHandle;
/// let _ = HeapHandle { generation: 5, id: 3, device_id: 1 };
/// ```
///
/// `clone` は呼べない。
///
/// ```compile_fail,E0599
/// use fandhe_silicon_core::memory::HeapHandle;
/// let heap = HeapHandle::__backend_new(5, 3, 1);
/// let _ = heap.clone();
/// ```
///
/// 解放に渡したヒープは、もう使えない。
///
/// ```compile_fail,E0382
/// use fandhe_silicon_core::memory::{BufferUsage, HeapHandle, MemoryOps};
///
/// fn f(ops: &dyn MemoryOps, heap: HeapHandle) {
///     ops.release_heap(heap);
///     let _ = ops.place_buffer(&heap, 0, 64, BufferUsage::STORAGE);
/// }
/// ```
#[derive(Debug)]
pub struct HeapHandle {
    generation: u64,
    id: u64,
    device_id: u64,
}

impl HeapHandle {
    /// 背後実装向けの組み立ての口。検査はしない。
    #[doc(hidden)]
    pub fn __backend_new(generation: u64, id: u64, device_id: u64) -> Self {
        Self {
            generation,
            id,
            device_id,
        }
    }

    /// 背後実装向けの読み出しの口（世代）。
    #[doc(hidden)]
    pub fn __backend_generation(&self) -> u64 {
        self.generation
    }

    /// 背後実装向けの読み出しの口（識別子）。
    #[doc(hidden)]
    pub fn __backend_id(&self) -> u64 {
        self.id
    }

    /// 背後実装向けの読み出しの口（所属する device の識別子）。
    #[doc(hidden)]
    pub fn __backend_device_id(&self) -> u64 {
        self.device_id
    }
}

/// バッファに要る大きさと整列。作るのは背後実装。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::memory::BufferRequirements;
/// let _ = BufferRequirements { size: 64, alignment: 16 };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BufferRequirements {
    size: u64,
    alignment: u64,
}

impl BufferRequirements {
    /// 背後実装向けの組み立ての口。検査はしない。
    #[doc(hidden)]
    pub const fn __backend_new(size: u64, alignment: u64) -> Self {
        Self { size, alignment }
    }

    /// 要る大きさ（バイト）。
    pub const fn size(&self) -> u64 {
        self.size
    }

    /// 要る整列（バイト）。
    pub const fn alignment(&self) -> u64 {
        self.alignment
    }
}

/// ヒープの purgeable の状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PurgeableState {
    /// 中身を捨ててはならない。
    NonVolatile,
    /// 中身を捨ててよい。
    Volatile,
    /// 中身を捨てた。
    Empty,
}

/// バッファに専用の確保が要るかの答え。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DedicatedRequirement {
    /// 専用の確保が要る。
    Required,
    /// 専用の確保を勧める。
    Preferred,
    /// 専用の確保は要らない。
    NotRequired,
}
