//! `MemoryOps` の試験用の実装に、置き場つきの確保と、それに続く操作の 6 つを足すマクロ（TASK-1814 のポインタ）。
//!
//! 読む側は `#[macro_use]` と `#[path = ...]` で取り込み、`impl MemoryOps for ...` の中で呼ぶ。

/// 6 つとも `Unsupported` を返す。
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
    };
    (@refuse $op:literal) => {
        Err(fandhe_silicon_core::error::ContractError::Unsupported {
            op: $op,
            backend: fandhe_silicon_core::capability::BackendKind::Cuda,
        })
    };
}

/// 6 つとも、式 `$memory` の同じ操作へ渡す。`$this` には `self` を渡す。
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
    };
}
