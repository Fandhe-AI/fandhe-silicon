//! パイプラインのキャッシュの入れ物の値と、指定を添えた作成の既定の本体を、別の crate から固定する公開テスト（TASK-506）。

use std::cell::Cell;
use std::rc::Rc;

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::compute_extension::{ComputeExtensionValues, PipelineExtensionValues};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    BindingLayout, ComputeOps, PipelineHandle, PipelineInput, ThreadgroupMemory,
};
use fandhe_silicon_core::pipeline_cache::{
    CreationReport, PipelineCacheHandle, PipelineCreationOptions,
};

/// 必須の method だけを持ち、`create_pipeline` の呼び出しを数える。
struct Required {
    result: Result<u64, ContractError>,
    creates: Cell<u32>,
}

impl ComputeOps for Required {
    fn create_pipeline(
        &self,
        _: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        assert_eq!(layout.slots, [3, 5]);
        self.creates.set(self.creates.get() + 1);
        self.result
            .clone()
            .map(|id| PipelineHandle::__backend_new(id, 2))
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
        Err(ContractError::Unsupported {
            op: "compute_pipeline_extension_values",
            backend: BackendKind::Vulkan,
        })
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
        Err(ContractError::Unsupported {
            op: "pipeline_max_threads",
            backend: BackendKind::Vulkan,
        })
    }
}

fn create(
    ops: &Required,
    options: &PipelineCreationOptions<'_>,
) -> Result<(u64, CreationReport), ContractError> {
    let input = PipelineInput::Msl {
        source: "",
        entry_point: "main",
    };
    ops.create_pipeline_reported(input, &BindingLayout::new(vec![3, 5]), options)
        .map(|(pipeline, report)| (pipeline.__backend_id(), report))
}

#[test]
fn the_default_creates_once_without_a_cache_and_reports_nothing() {
    for result in [Ok(7), Err(ContractError::DeviceMismatch)] {
        let ops = Required {
            result: result.clone(),
            creates: Cell::new(0),
        };
        assert_eq!(
            create(&ops, &PipelineCreationOptions::new()),
            result.map(|id| (id, CreationReport::new()))
        );
        assert_eq!(ops.creates.get(), 1);
    }
}

#[test]
fn the_default_refuses_a_cache_without_creating() {
    let ops = Required {
        result: Ok(7),
        creates: Cell::new(0),
    };
    let cache = PipelineCacheHandle::__backend_new(2, ());
    let mut options = PipelineCreationOptions::new();
    options.cache = Some(&cache);
    assert_eq!(
        create(&ops, &options),
        Err(ContractError::UnsupportedExtensionDefault {
            op: "create_pipeline_reported"
        })
    );
    assert_eq!(ops.creates.get(), 0);
}

#[test]
fn the_handle_owns_its_contents_and_hides_them() {
    let contents = Rc::new("secret");
    let cache = PipelineCacheHandle::__backend_new(9, Rc::clone(&contents));
    assert_eq!(cache.__backend_device_id(), 9);
    assert_eq!(
        cache.__backend_contents::<Rc<&str>>(),
        Some(&Rc::new("secret"))
    );
    assert!(cache.__backend_contents::<u64>().is_none());
    assert_eq!(format!("{cache:?}"), "PipelineCacheHandle(..)");
    assert_eq!(Rc::strong_count(&contents), 2);
    drop(cache);
    assert_eq!(Rc::strong_count(&contents), 1);
}
