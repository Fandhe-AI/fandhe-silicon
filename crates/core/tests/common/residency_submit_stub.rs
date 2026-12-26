//! 常駐の集合を使わない試験用の `CommandQueue` に、集合を付ける投入の操作を足す macro（TASK-1826 のポインタ）。

/// `impl CommandQueue` の中に置く。集合の列が空なら `submit_many` に渡し、空でなければ `Unsupported`。
macro_rules! residency_submit_stub {
    () => {
        fn submit_with_residency_sets(
            &self,
            commands: Vec<fandhe_silicon_core::execution::CommandEncoder>,
            after: &[fandhe_silicon_core::execution::SubmitToken],
            wait: &[fandhe_silicon_core::execution::ImportedSemaphoreHandle],
            residency_sets: &[&fandhe_silicon_core::memory::ResidencySetHandle],
        ) -> Result<
            fandhe_silicon_core::execution::SubmitToken,
            fandhe_silicon_core::error::ContractError,
        > {
            if residency_sets.is_empty() {
                return self.submit_many(commands, after, wait);
            }
            Err(fandhe_silicon_core::error::ContractError::Unsupported {
                op: "submit_with_residency_sets",
                backend: fandhe_silicon_core::capability::BackendKind::Cuda,
            })
        }
    };
}
