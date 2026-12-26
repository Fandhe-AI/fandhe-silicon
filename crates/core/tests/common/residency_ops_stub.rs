//! 常駐の操作を使わない試験用の `MemoryOps` に、その操作をまとめて足す macro（TASK-1826 のポインタ）。

/// `impl MemoryOps` の中に置く。`Result` を返す操作は `Unsupported`、解放は何もしない。
macro_rules! residency_ops_stub {
    () => {
        fn create_residency_set(
            &self,
        ) -> Result<fandhe_silicon_core::memory::ResidencySetHandle, ContractError> {
            residency_ops_stub!(@refuse "create_residency_set")
        }

        fn residency_set_add(
            &self,
            _: &fandhe_silicon_core::memory::ResidencySetHandle,
            _: &fandhe_silicon_core::memory::BufferHandle,
        ) -> Result<(), ContractError> {
            residency_ops_stub!(@refuse "residency_set_add")
        }

        fn residency_set_remove(
            &self,
            _: &fandhe_silicon_core::memory::ResidencySetHandle,
            _: &fandhe_silicon_core::memory::BufferHandle,
        ) -> Result<(), ContractError> {
            residency_ops_stub!(@refuse "residency_set_remove")
        }

        fn residency_set_commit(
            &self,
            _: &fandhe_silicon_core::memory::ResidencySetHandle,
        ) -> Result<(), ContractError> {
            residency_ops_stub!(@refuse "residency_set_commit")
        }

        fn release_residency_set(&self, _: fandhe_silicon_core::memory::ResidencySetHandle) {}

        fn set_residency_priority(
            &self,
            _: &fandhe_silicon_core::memory::BufferHandle,
            _: fandhe_silicon_core::memory::ResidencyPriority,
        ) -> Result<(), ContractError> {
            residency_ops_stub!(@refuse "set_residency_priority")
        }

        fn set_residency_limit(&self, _: Option<u64>) -> Result<(), ContractError> {
            residency_ops_stub!(@refuse "set_residency_limit")
        }
    };
    (@refuse $op:literal) => {
        Err(ContractError::Unsupported {
            op: $op,
            backend: fandhe_silicon_core::capability::BackendKind::Cuda,
        })
    };
}
