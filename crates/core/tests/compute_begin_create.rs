//! `ComputeOps::begin_create_pipeline` と `build_parallelism` の公開テスト（TASK-1708 のポインタ）。
//!
//! 既定の本体、上書きした実装を `dyn` で引いたときの 4 つの結果、同期の作成との同じエラー、
//! ロストした device での開始、上書きした並列の数を確かめる。機材には触れない。

use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};

use fandhe_silicon_core::compute_extension::{ComputeExtensionValues, PipelineExtensionValues};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    BindingLayout, ComputeOps, PipelineHandle, PipelineInput, ThreadgroupMemory,
};
use fandhe_silicon_core::pipeline_build::{
    __BackendBuildJob, CancelCause, PipelineBuild, PipelineBuildError,
};

fn input() -> PipelineInput<'static> {
    PipelineInput::Wgsl {
        source: "s",
        entry_point: "main",
    }
}

fn layout() -> BindingLayout {
    BindingLayout::new(vec![0])
}

/// 試験の間に共有する仕込みと記録。
#[derive(Default)]
struct Shared {
    /// 作成（同期・仕事のどちらも）の呼び出し回数。
    creates: usize,
    /// 開始で組んだ仕事の数。
    jobs: usize,
    /// `Some` ならロストの世代。
    lost: Option<u64>,
    /// 作成が返す失敗。
    failure: Option<ContractError>,
}

type State = Arc<Mutex<Shared>>;

/// 同期の作成と仕事の `create` が通る、同じ作成の関数。
fn create(state: &State) -> Result<PipelineHandle, ContractError> {
    let mut s = state.lock().unwrap();
    s.creates += 1;
    match &s.failure {
        Some(e) => Err(e.clone()),
        None => Ok(PipelineHandle::__backend_new(7, 1)),
    }
}

struct Job(State);

impl __BackendBuildJob for Job {
    fn lost_generation(&self) -> Option<u64> {
        self.0.lock().unwrap().lost
    }

    fn create(
        &mut self,
        _: PipelineInput<'_>,
        _: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        create(&self.0)
    }

    fn discard(&mut self, _: PipelineHandle) {}
}

/// 必須の 4 つだけを実装した device。2 つの method は既定の本体のまま。
struct Minimal(State);

impl ComputeOps for Minimal {
    fn create_pipeline(
        &self,
        _: PipelineInput<'_>,
        _: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        create(&self.0)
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
        Ok(PipelineExtensionValues::new())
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
            backend: fandhe_silicon_core::capability::BackendKind::Vulkan,
        })
    }
}

/// 2 つの method を上書きした device。
struct Overriding {
    state: State,
    parallelism: u32,
}

impl ComputeOps for Overriding {
    fn create_pipeline(
        &self,
        _: PipelineInput<'_>,
        _: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        create(&self.state)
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
        Ok(PipelineExtensionValues::new())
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
            backend: fandhe_silicon_core::capability::BackendKind::Vulkan,
        })
    }

    fn begin_create_pipeline(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineBuild, ContractError> {
        let lost = self.state.lock().unwrap().lost;
        if let Some(generation) = lost {
            return Err(ContractError::DeviceLost { generation });
        }
        let job = Job(Arc::clone(&self.state));
        let build = PipelineBuild::__backend_new(&input, layout, Box::new(job))?;
        self.state.lock().unwrap().jobs += 1;
        Ok(build)
    }

    fn build_parallelism(&self) -> NonZeroU32 {
        NonZeroU32::new(self.parallelism).unwrap()
    }
}

fn overriding(parallelism: u32) -> (Overriding, State) {
    let state = State::default();
    let ops = Overriding {
        state: Arc::clone(&state),
        parallelism,
    };
    (ops, state)
}

// ART-157
#[test]
fn default_bodies_refuse_and_report_one() {
    let state = State::default();
    let ops = Minimal(Arc::clone(&state));
    let err = ops.begin_create_pipeline(input(), &layout()).err();
    assert_eq!(
        err,
        Some(ContractError::UnsupportedExtensionDefault {
            op: "begin_create_pipeline"
        })
    );
    assert_eq!(ops.build_parallelism(), NonZeroU32::MIN);
    assert_eq!(state.lock().unwrap().creates, 0);
}

// ART-157
#[test]
fn all_outcomes_are_reachable_through_dyn() {
    let (ops, state) = overriding(2);
    let dyn_ops: &dyn ComputeOps = &ops;

    let handle = dyn_ops
        .begin_create_pipeline(input(), &layout())
        .unwrap()
        .run()
        .unwrap();
    assert_eq!(handle.__backend_id(), 7);

    let failure = ContractError::AllocationFailed { requested_bytes: 9 };
    state.lock().unwrap().failure = Some(failure.clone());
    let got = dyn_ops
        .begin_create_pipeline(input(), &layout())
        .unwrap()
        .run()
        .err();
    assert_eq!(got, Some(PipelineBuildError::Failed(failure)));
    state.lock().unwrap().failure = None;

    let build = dyn_ops.begin_create_pipeline(input(), &layout()).unwrap();
    build.canceller().cancel();
    assert_eq!(
        build.run().err(),
        Some(PipelineBuildError::Cancelled(CancelCause::Requested))
    );

    // ロストは開始の後に起こす。
    let build = dyn_ops.begin_create_pipeline(input(), &layout()).unwrap();
    state.lock().unwrap().lost = Some(4);
    assert_eq!(
        build.run().err(),
        Some(PipelineBuildError::Cancelled(CancelCause::DeviceLost {
            generation: 4
        }))
    );
}

// ART-157
#[test]
fn sync_and_started_creation_report_the_same_error() {
    let (ops, state) = overriding(1);
    let rejected = ContractError::ArtifactRejected {
        kind: "pipeline",
        reason: "rejected".to_string(),
    };
    state.lock().unwrap().failure = Some(rejected);
    let sync = ops.create_pipeline(input(), &layout()).err().unwrap();
    let started = ops
        .begin_create_pipeline(input(), &layout())
        .unwrap()
        .run()
        .err();
    assert_eq!(started, Some(PipelineBuildError::Failed(sync)));
}

// ART-157
#[test]
fn starting_on_a_lost_device_fails() {
    let (ops, state) = overriding(1);
    state.lock().unwrap().lost = Some(3);
    let err = ops.begin_create_pipeline(input(), &layout()).err();
    assert_eq!(err, Some(ContractError::DeviceLost { generation: 3 }));
    assert_eq!(state.lock().unwrap().jobs, 0);
}

// ART-157
#[test]
fn overridden_parallelism_is_returned() {
    let (ops, _) = overriding(4);
    let dyn_ops: &dyn ComputeOps = &ops;
    assert_eq!(dyn_ops.build_parallelism().get(), 4);
}
