//! `MemoryOps` の試験用の実装に、メモリの報告と上限の操作を足すマクロ（TASK-1827 のポインタ）。
//!
//! 読む側は `#[macro_use]` と `#[path = ...]` で取り込み、`impl MemoryOps for ...` の中で呼ぶ。

/// 量はどれも 0、heap の一覧は空、`Result` を返す操作は `Unsupported`。
macro_rules! memory_report_ops_stub {
    () => {
        fn memory_report(&self) -> fandhe_silicon_core::memory::MemoryReport {
            fandhe_silicon_core::memory::MemoryReport::new(
                Vec::new(),
                fandhe_silicon_core::memory::HeldMemory::default(),
                0,
            )
        }

        fn reset_peak_memory(&self) {}

        fn set_memory_limit(
            &self,
            _: Option<u64>,
        ) -> Result<(), fandhe_silicon_core::error::ContractError> {
            memory_report_ops_stub!(@refuse "set_memory_limit")
        }

        fn release_cached_memory(
            &self,
        ) -> Result<u64, fandhe_silicon_core::error::ContractError> {
            memory_report_ops_stub!(@refuse "release_cached_memory")
        }

        fn take_memory_events(
            &self,
        ) -> Result<
            fandhe_silicon_core::memory::MemoryEvents,
            fandhe_silicon_core::error::ContractError,
        > {
            memory_report_ops_stub!(@refuse "take_memory_events")
        }
    };
    (@refuse $op:literal) => {
        Err(fandhe_silicon_core::error::ContractError::Unsupported {
            op: $op,
            backend: fandhe_silicon_core::capability::BackendKind::Cuda,
        })
    };
}
