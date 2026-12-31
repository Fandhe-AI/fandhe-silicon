//! 対応付けの操作と、確定で書く値の操作を使わない試験用の `MemoryOps` に、その操作をまとめて足す 2 つの macro
//! （TASK-2959・TASK-2965 のポインタ）。
//!
//! 読む側は `#[macro_use]` と `#[path = ...]` で取り込み、`impl MemoryOps for ...` の中で呼ぶ。

/// `map_async` は呼び出しの中で callback を 1 回呼び、4 つの操作はどれも `Unsupported` を返す。
macro_rules! map_ops_stub {
    () => {
        #[cfg(not(target_arch = "wasm32"))]
        fn map_async(
            &self,
            _: &fandhe_silicon_core::memory::BufferHandle,
            _: fandhe_silicon_core::memory::MapMode,
            _: u64,
            _: u64,
            callback: Box<
                dyn FnOnce(Result<(), fandhe_silicon_core::error::ContractError>) + Send,
            >,
        ) {
            callback(map_ops_stub!(@refuse "map_async"));
        }

        #[cfg(target_arch = "wasm32")]
        fn map_async(
            &self,
            _: &fandhe_silicon_core::memory::BufferHandle,
            _: fandhe_silicon_core::memory::MapMode,
            _: u64,
            _: u64,
            callback: Box<dyn FnOnce(Result<(), fandhe_silicon_core::error::ContractError>)>,
        ) {
            callback(map_ops_stub!(@refuse "map_async"));
        }

        fn unmap(
            &self,
            _: &mut fandhe_silicon_core::memory::BufferHandle,
        ) -> Result<(), fandhe_silicon_core::error::ContractError> {
            map_ops_stub!(@refuse "unmap")
        }

        fn mapped_range<'a>(
            &'a self,
            _: &'a fandhe_silicon_core::memory::BufferHandle,
            _: u64,
            _: u64,
        ) -> Result<
            fandhe_silicon_core::memory::MappedRange<'a>,
            fandhe_silicon_core::error::ContractError,
        > {
            map_ops_stub!(@refuse "mapped_range")
        }

        fn mapped_range_mut<'a>(
            &'a self,
            _: &'a mut fandhe_silicon_core::memory::BufferHandle,
            _: u64,
            _: u64,
        ) -> Result<
            fandhe_silicon_core::memory::MappedRangeMut<'a>,
            fandhe_silicon_core::error::ContractError,
        > {
            map_ops_stub!(@refuse "mapped_range_mut")
        }
    };
    (@refuse $op:literal) => {
        Err(fandhe_silicon_core::error::ContractError::Unsupported {
            op: $op,
            backend: fandhe_silicon_core::capability::BackendKind::Metal,
        })
    };
}

/// `write_buffer_with` と、その確定の口。どちらも `Unsupported` を返す。
macro_rules! staging_ops_stub {
    () => {
        fn write_buffer_with<'a>(
            &'a self,
            _: &'a fandhe_silicon_core::memory::BufferHandle,
            _: u64,
            _: u64,
        ) -> Result<
            fandhe_silicon_core::memory::StagingWrite<'a>,
            fandhe_silicon_core::error::ContractError,
        > {
            map_ops_stub!(@refuse "write_buffer_with")
        }

        fn finish_buffer_write(
            &self,
            _: &fandhe_silicon_core::memory::BufferHandle,
            _: u64,
            _: fandhe_silicon_core::memory::__BackendStagingRegion,
        ) -> Result<(), fandhe_silicon_core::error::ContractError> {
            map_ops_stub!(@refuse "write_buffer_with")
        }
    };
}
