//! パイプラインのキャッシュの入れ物を作れない背後実装が返す口（TASK-506 のポインタ）。
//!
//! Vulkan と CUDA の device の `pipeline_caches` と `create_pipeline_reported` が使う。
//! 入れ物を扱う操作は、device の状態と引数を見ずに `Unsupported` を返す。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, ComputeOps, PipelineHandle, PipelineInput};
use fandhe_silicon_core::pipeline_cache::{
    CreationReport, PipelineCacheDescriptor, PipelineCacheHandle, PipelineCacheOps,
    PipelineCreationOptions,
};

/// 入れ物を作れない背後実装の `PipelineCacheOps`。値は `Unsupported` に載せる背後実装。
pub(crate) struct NoPipelineCache(pub(crate) BackendKind);

impl NoPipelineCache {
    fn unsupported(&self, op: &'static str) -> ContractError {
        ContractError::Unsupported {
            op,
            backend: self.0,
        }
    }

    /// `create_pipeline_reported` の本体。入れ物があれば作らずに断り、無ければ `create_pipeline` を 1 回呼ぶ。
    pub(crate) fn create_pipeline(
        &self,
        ops: &impl ComputeOps,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        options: &PipelineCreationOptions<'_>,
    ) -> Result<(PipelineHandle, CreationReport), ContractError> {
        if options.cache.is_some() {
            return Err(self.unsupported("create_pipeline_reported"));
        }
        let pipeline = ops.create_pipeline(input, layout)?;
        Ok((pipeline, CreationReport::new()))
    }
}

impl PipelineCacheOps for NoPipelineCache {
    fn create_cache(
        &self,
        _desc: &PipelineCacheDescriptor<'_>,
    ) -> Result<PipelineCacheHandle, ContractError> {
        Err(self.unsupported("create_cache"))
    }

    fn pipeline_cache_data(
        &self,
        _cache: &mut PipelineCacheHandle,
    ) -> Result<Vec<u8>, ContractError> {
        Err(self.unsupported("pipeline_cache_data"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fandhe_silicon_core::compute_extension::{ComputeExtensionValues, PipelineExtensionValues};
    use fandhe_silicon_core::execution::ThreadgroupMemory;
    use std::cell::Cell;

    /// `create_pipeline` の呼び出しを数え、決めた結果を返す。
    struct Counting {
        result: Result<u64, ContractError>,
        creates: Cell<u32>,
    }

    impl ComputeOps for Counting {
        fn create_pipeline(
            &self,
            _: PipelineInput<'_>,
            layout: &BindingLayout,
        ) -> Result<PipelineHandle, ContractError> {
            assert_eq!(layout.slots, [4]);
            self.creates.set(self.creates.get() + 1);
            self.result
                .clone()
                .map(|id| PipelineHandle::__backend_new(id, 1))
        }

        fn compute_extension_values(&self) -> ComputeExtensionValues {
            ComputeExtensionValues::new()
        }

        fn compute_pipeline_extension_values(
            &self,
            _: &PipelineHandle,
            _: [u32; 3],
            _: &[ThreadgroupMemory],
        ) -> Result<PipelineExtensionValues, ContractError> {
            Err(ContractError::DeviceMismatch)
        }

        fn pipeline_binding_layout(
            &self,
            _: &fandhe_silicon_core::execution::PipelineHandle,
        ) -> Result<
            fandhe_silicon_core::execution::BindingLayout,
            fandhe_silicon_core::error::ContractError,
        > {
            Err(fandhe_silicon_core::error::ContractError::DeviceMismatch)
        }

        fn pipeline_max_threads(&self, _: &PipelineHandle) -> Result<u32, ContractError> {
            Err(ContractError::DeviceMismatch)
        }
    }

    const BACKENDS: [BackendKind; 2] = [BackendKind::Vulkan, BackendKind::Cuda];

    fn create(
        backend: BackendKind,
        ops: &Counting,
        cache: Option<&PipelineCacheHandle>,
    ) -> Result<(u64, CreationReport), ContractError> {
        let mut options = PipelineCreationOptions::new();
        options.cache = cache;
        NoPipelineCache(backend)
            .create_pipeline(
                ops,
                PipelineInput::Msl {
                    source: "",
                    entry_point: "main",
                },
                &BindingLayout::new(vec![4]),
                &options,
            )
            .map(|(pipeline, report)| (pipeline.__backend_id(), report))
    }

    #[test]
    fn cache_operations_are_unsupported_with_their_own_names() {
        for backend in BACKENDS {
            let ops = NoPipelineCache(backend);
            let mut cache = PipelineCacheHandle::__backend_new(1, ());
            assert_eq!(
                ops.create_cache(&PipelineCacheDescriptor::new())
                    .map(|_| ()),
                Err(ContractError::Unsupported {
                    op: "create_cache",
                    backend
                })
            );
            assert_eq!(
                ops.pipeline_cache_data(&mut cache),
                Err(ContractError::Unsupported {
                    op: "pipeline_cache_data",
                    backend
                })
            );
        }
    }

    #[test]
    fn a_creation_with_a_cache_is_refused_without_creating() {
        for backend in BACKENDS {
            let ops = Counting {
                result: Ok(7),
                creates: Cell::new(0),
            };
            let cache = PipelineCacheHandle::__backend_new(1, ());
            assert_eq!(
                create(backend, &ops, Some(&cache)),
                Err(ContractError::Unsupported {
                    op: "create_pipeline_reported",
                    backend
                })
            );
            assert_eq!(ops.creates.get(), 0);
        }
    }

    #[test]
    fn a_creation_without_a_cache_passes_through_once() {
        for result in [Ok(7), Err(ContractError::DeviceLost { generation: 3 })] {
            let ops = Counting {
                result: result.clone(),
                creates: Cell::new(0),
            };
            assert_eq!(
                create(BackendKind::Vulkan, &ops, None),
                result.map(|id| (id, CreationReport::new()))
            );
            assert_eq!(ops.creates.get(), 1);
        }
    }
}
