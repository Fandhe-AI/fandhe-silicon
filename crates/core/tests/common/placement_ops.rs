//! `MemoryOps` の試験用の実装に、置き場つきの確保とそれに続く操作・ヒープの操作を足すマクロ（TASK-1814・TASK-1817 のポインタ）。
//!
//! 読む側は `#[macro_use]` と `#[path = ...]` で取り込み、`impl MemoryOps for ...` の中で呼ぶ。

/// `Result` を返す操作は `Unsupported` を返し、`release_heap` は何もしない。
#[allow(unused_macros)]
macro_rules! placement_ops_stub {
    () => {
        fn allocate_placed(
            &self,
            _: &fandhe_silicon_core::memory::AllocationDescriptor,
        ) -> Result<fandhe_silicon_core::memory::BufferHandle, fandhe_silicon_core::error::ContractError> {
            placement_ops_stub!(@refuse "allocate_placed")
        }

        fn is_write_combined(
            &self,
            _: &fandhe_silicon_core::memory::BufferHandle,
        ) -> Result<bool, fandhe_silicon_core::error::ContractError> {
            placement_ops_stub!(@refuse "is_write_combined")
        }

        fn prefetch_buffer(
            &self,
            _: &fandhe_silicon_core::memory::BufferHandle,
            _: u64,
            _: u64,
            _: fandhe_silicon_core::memory::MemoryLocation,
        ) -> Result<(), fandhe_silicon_core::error::ContractError> {
            placement_ops_stub!(@refuse "prefetch_buffer")
        }

        fn advise_buffer(
            &self,
            _: &fandhe_silicon_core::memory::BufferHandle,
            _: u64,
            _: u64,
            _: fandhe_silicon_core::memory::MemoryAdvice,
        ) -> Result<(), fandhe_silicon_core::error::ContractError> {
            placement_ops_stub!(@refuse "advise_buffer")
        }

        fn discard_buffer(
            &self,
            _: &fandhe_silicon_core::memory::BufferHandle,
            _: u64,
            _: u64,
        ) -> Result<(), fandhe_silicon_core::error::ContractError> {
            placement_ops_stub!(@refuse "discard_buffer")
        }

        fn discard_and_prefetch_buffer(
            &self,
            _: &fandhe_silicon_core::memory::BufferHandle,
            _: u64,
            _: u64,
            _: fandhe_silicon_core::memory::MemoryLocation,
        ) -> Result<(), fandhe_silicon_core::error::ContractError> {
            placement_ops_stub!(@refuse "discard_and_prefetch_buffer")
        }

        fn create_heap(
            &self,
            _: &fandhe_silicon_core::memory::HeapDescriptor,
        ) -> Result<fandhe_silicon_core::memory::HeapHandle, fandhe_silicon_core::error::ContractError> {
            placement_ops_stub!(@refuse "create_heap")
        }

        fn place_buffer(
            &self,
            _: &fandhe_silicon_core::memory::HeapHandle,
            _: u64,
            _: u64,
            _: fandhe_silicon_core::memory::BufferUsage,
        ) -> Result<fandhe_silicon_core::memory::BufferHandle, fandhe_silicon_core::error::ContractError> {
            placement_ops_stub!(@refuse "place_buffer")
        }

        fn heap_max_available(
            &self,
            _: &fandhe_silicon_core::memory::HeapHandle,
            _: u64,
        ) -> Result<u64, fandhe_silicon_core::error::ContractError> {
            placement_ops_stub!(@refuse "heap_max_available")
        }

        fn heap_purgeable_state(
            &self,
            _: &fandhe_silicon_core::memory::HeapHandle,
        ) -> Result<fandhe_silicon_core::memory::PurgeableState, fandhe_silicon_core::error::ContractError> {
            placement_ops_stub!(@refuse "heap_purgeable_state")
        }

        fn buffer_requirements(
            &self,
            _: u64,
            _: fandhe_silicon_core::memory::BufferUsage,
        ) -> Result<fandhe_silicon_core::memory::BufferRequirements, fandhe_silicon_core::error::ContractError> {
            placement_ops_stub!(@refuse "buffer_requirements")
        }

        fn dedicated_requirement(
            &self,
            _: u64,
            _: fandhe_silicon_core::memory::BufferUsage,
        ) -> Result<fandhe_silicon_core::memory::DedicatedRequirement, fandhe_silicon_core::error::ContractError> {
            placement_ops_stub!(@refuse "dedicated_requirement")
        }

        fn release_heap(&self, _: fandhe_silicon_core::memory::HeapHandle) {}
    };
    (@refuse $op:literal) => {
        Err(fandhe_silicon_core::error::ContractError::Unsupported {
            op: $op,
            backend: fandhe_silicon_core::capability::BackendKind::Cuda,
        })
    };
}

/// `Result` を返す操作を、式 `$memory` の同じ操作へ渡す。`$this` には `self` を渡す。
/// `release_heap` は足さない（式の中で `?` を使う呼び出し側があるので、呼び出し側が書く）。
/// `$op => $memory` の形では、式の中で `$op` が操作の名前になる。
#[allow(unused_macros)]
macro_rules! placement_ops_forward {
    ($this:ident, $memory:expr) => {
        placement_ops_forward!($this, _op => $memory);
    };
    ($this:ident, $op:ident => $memory:expr) => {
        fn allocate_placed(
            &$this,
            desc: &fandhe_silicon_core::memory::AllocationDescriptor,
        ) -> Result<fandhe_silicon_core::memory::BufferHandle, fandhe_silicon_core::error::ContractError> {
            let $op = "allocate_placed";
            $memory.allocate_placed(desc)
        }

        fn is_write_combined(
            &$this,
            buffer: &fandhe_silicon_core::memory::BufferHandle,
        ) -> Result<bool, fandhe_silicon_core::error::ContractError> {
            let $op = "is_write_combined";
            $memory.is_write_combined(buffer)
        }

        fn prefetch_buffer(
            &$this,
            buffer: &fandhe_silicon_core::memory::BufferHandle,
            offset: u64,
            size: u64,
            to: fandhe_silicon_core::memory::MemoryLocation,
        ) -> Result<(), fandhe_silicon_core::error::ContractError> {
            let $op = "prefetch_buffer";
            $memory.prefetch_buffer(buffer, offset, size, to)
        }

        fn advise_buffer(
            &$this,
            buffer: &fandhe_silicon_core::memory::BufferHandle,
            offset: u64,
            size: u64,
            advice: fandhe_silicon_core::memory::MemoryAdvice,
        ) -> Result<(), fandhe_silicon_core::error::ContractError> {
            let $op = "advise_buffer";
            $memory.advise_buffer(buffer, offset, size, advice)
        }

        fn discard_buffer(
            &$this,
            buffer: &fandhe_silicon_core::memory::BufferHandle,
            offset: u64,
            size: u64,
        ) -> Result<(), fandhe_silicon_core::error::ContractError> {
            let $op = "discard_buffer";
            $memory.discard_buffer(buffer, offset, size)
        }

        fn discard_and_prefetch_buffer(
            &$this,
            buffer: &fandhe_silicon_core::memory::BufferHandle,
            offset: u64,
            size: u64,
            to: fandhe_silicon_core::memory::MemoryLocation,
        ) -> Result<(), fandhe_silicon_core::error::ContractError> {
            let $op = "discard_and_prefetch_buffer";
            $memory.discard_and_prefetch_buffer(buffer, offset, size, to)
        }

        fn create_heap(
            &$this,
            desc: &fandhe_silicon_core::memory::HeapDescriptor,
        ) -> Result<fandhe_silicon_core::memory::HeapHandle, fandhe_silicon_core::error::ContractError> {
            let $op = "create_heap";
            $memory.create_heap(desc)
        }

        fn place_buffer(
            &$this,
            heap: &fandhe_silicon_core::memory::HeapHandle,
            offset: u64,
            byte_len: u64,
            usage: fandhe_silicon_core::memory::BufferUsage,
        ) -> Result<fandhe_silicon_core::memory::BufferHandle, fandhe_silicon_core::error::ContractError> {
            let $op = "place_buffer";
            $memory.place_buffer(heap, offset, byte_len, usage)
        }

        fn heap_max_available(
            &$this,
            heap: &fandhe_silicon_core::memory::HeapHandle,
            alignment: u64,
        ) -> Result<u64, fandhe_silicon_core::error::ContractError> {
            let $op = "heap_max_available";
            $memory.heap_max_available(heap, alignment)
        }

        fn heap_purgeable_state(
            &$this,
            heap: &fandhe_silicon_core::memory::HeapHandle,
        ) -> Result<fandhe_silicon_core::memory::PurgeableState, fandhe_silicon_core::error::ContractError> {
            let $op = "heap_purgeable_state";
            $memory.heap_purgeable_state(heap)
        }

        fn buffer_requirements(
            &$this,
            byte_len: u64,
            usage: fandhe_silicon_core::memory::BufferUsage,
        ) -> Result<fandhe_silicon_core::memory::BufferRequirements, fandhe_silicon_core::error::ContractError> {
            let $op = "buffer_requirements";
            $memory.buffer_requirements(byte_len, usage)
        }

        fn dedicated_requirement(
            &$this,
            byte_len: u64,
            usage: fandhe_silicon_core::memory::BufferUsage,
        ) -> Result<fandhe_silicon_core::memory::DedicatedRequirement, fandhe_silicon_core::error::ContractError> {
            let $op = "dedicated_requirement";
            $memory.dedicated_requirement(byte_len, usage)
        }
    };
}
