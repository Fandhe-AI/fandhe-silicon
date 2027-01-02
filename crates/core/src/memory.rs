//! 3 段で受け渡すメモリまわりの共通の部品の置き場。
//!
//! バッファの用途・ハンドル・メモリ操作のトレイト（TASK-308 のポインタ）と、
//! バッファの引数検査の純粋関数を置く。引数検査は背後実装の `upload`・`download`・確保が
//! 呼び出す前に使う想定で、背後実装の API は呼ばず、確保もしない（TASK-309 のポインタ）。
//! 上の層の用途の 12 値と契約の `BufferUsage` の対応表（`BufferUsageKind`）と、用途と操作の対応の検査の純粋関数
//! （`validate_usage_for_role`）も置く（TASK-1796 のポインタ）。
//! ハンドルからは確保した大きさと用途を読める（TASK-310 のポインタ）。
//! バッファの部分範囲の型（`BufferSlice`）と、ハンドルから範囲を作る口、範囲・全体を
//! `binding` の束縛の値へ写す口も置く（TASK-311 のポインタ）。
//! 書き込み用のビューの型（`MappedRangeMut`）も置く（TASK-312 のポインタ）。
//! コピーと対応付けの整列の値・対応付けの向きの型（`MapMode`）・整列の検査の純粋関数も置く（TASK-1797 のポインタ）。
//! 割り当ての方針の値（`PoolStrategy`）と範囲の表（`PoolRangeTable`）・表から取った範囲の値も置く（TASK-1799 のポインタ）。
//! device のメモリの使用量・予算・上限の報告の型（`MemoryReport`）も置く（TASK-1827 のポインタ）。
//! device に依らない仮想 allocator（`VirtualBlock`）と、そこから取った範囲の値も置く（TASK-1799 のポインタ）。
//! 常駐の能力の鍵の定数と一覧（`RESIDENCY_CAPABILITY_KEYS`）も置く（TASK-1826 のポインタ）。
//! バッファの置き場の値（`MemoryPlacement`）・置き場つきの確保の記述子（`AllocationDescriptor`）・組の検査の純粋関数と、
//! 統合メモリの能力の鍵も置く（TASK-1814 のポインタ）。
//! 常駐の集合のハンドル（`ResidencySetHandle`）と常駐の優先度の値（`ResidencyPriority`）も置く（TASK-1826 のポインタ）。
//! 常駐の集合の帳簿（`ResidencyLedger`）も置く（TASK-1824 のポインタ）。
//! 明示のヒープと大きさの問合せの型（`HeapHandle` ほか）と、ヒープの能力の鍵も置く（TASK-1817 のポインタ）。
//! 書き込み専用のホストの領域と、その一部へ書くだけの値（`StagingSlice`）・確定したときだけ宛先へ書く値（`StagingWrite`）も置く（TASK-2965 のポインタ）。

mod alignment;
mod buffer;
mod buffer_check;
mod capability_key;
mod heap;
mod mapped_range;
mod ops;
mod placement;
mod pool_range;
mod range_set;
mod residency;
mod residency_ledger;
mod slice;
mod staging;
mod usage_check;
mod usage_mapping;
mod usage_report;
mod virtual_block;

pub use alignment::{
    COPY_BUFFER_ALIGNMENT, MAP_ALIGNMENT, MapMode, validate_copy_alignment, validate_map_alignment,
};
pub(crate) use buffer::same_buffer;
pub use buffer::{BufferHandle, BufferUsage};
pub use buffer_check::{validate_allocation_size, validate_buffer_range};
pub use capability_key::{
    MANAGED_MEMORY_EXPLICIT_ONLY, MANAGED_MEMORY_HARDWARE_COHERENT, MANAGED_MEMORY_KEYS,
    MANAGED_MEMORY_LIMITED, MANAGED_MEMORY_SOFTWARE_COHERENT, MEMORY_HEAP, MEMORY_PLACEMENT,
    PAGEABLE_DEVICE_MEMORY, RESIDENCY_CAPABILITY_KEYS, RESIDENCY_LIMIT, RESIDENCY_PRIORITY,
    RESIDENCY_SET, UNIFIED_MEMORY,
};
pub use heap::{
    BufferRequirements, DedicatedRequirement, HeapDescriptor, HeapHandle, PurgeableState,
};
pub use mapped_range::{
    __BackendMapLender, MappedByteMut, MappedRange, MappedRangeMut, MappedRangeMutIter,
};
pub use ops::MemoryOps;
pub use placement::{
    AllocationDescriptor, MemoryAdvice, MemoryLocation, MemoryPlacement, validate_placement,
};
pub use pool_range::{PoolRange, PoolRangeTable, PoolStrategy, ReleasedRange, ZeroingRange};
pub use residency::{ResidencyPriority, ResidencySetHandle};
pub use residency_ledger::{ResidencyChange, ResidencyLedger};
pub use slice::BufferSlice;
pub use staging::{__BackendStagingRegion, StagingSlice, StagingWrite};
pub use usage_check::{UsageRole, validate_usage_for_role};
pub use usage_mapping::BufferUsageKind;
pub use usage_report::{
    HeapKinds, HeapReport, HeldMemory, MemoryEvent, MemoryEventKind, MemoryEvents, MemoryReport,
    MemoryValue, check_memory_budget, check_memory_limit,
};
pub use virtual_block::{VirtualAllocation, VirtualBlock, VirtualEnd, VirtualStrategy};
