//! `PipelineBuild` の完了と失敗を、外の crate が組んだ試験の仕事で確かめる公開テスト（TASK-1708 のポインタ）。
//!
//! 仕事は `create`・`discard`・箱の破棄を、起きた順に共有の状態へ記録する。feature なしで動く。
//! 取り消しとロストの試験も、同じ仕事で行う。

use std::error::Error;
use std::sync::{Arc, Mutex, MutexGuard};

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    BindingLayout, CudaCOptions, FunctionConstant, FunctionConstantValue, MslFloatFunctions,
    MslMathMode, PipelineHandle, PipelineInput,
};
use fandhe_silicon_core::pipeline_build::{
    __BackendBuildJob, CancelCause, PipelineBuild, PipelineBuildError,
};
use fandhe_silicon_core::shader_runtime_checks::{ShaderRuntimeChecks, WgslOptions};

const DEVICE_ID: u64 = 40;

/// 仕事に起きたこと。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Event {
    Create,
    /// `discard` に渡った識別子。
    Discard(u64),
    /// 箱が落ちた。
    Drop,
}

/// `create` の途中で 1 回だけ呼ぶ閉包。
type DuringCreate = Box<dyn FnOnce() + Send>;

/// 仕事と試験が共有する仕込みと記録。
#[derive(Default)]
struct State {
    /// `lost_generation` が返す値。
    lost: Option<u64>,
    /// `Some` なら `create` がこの値で失敗する。
    failure: Option<ContractError>,
    during_create: Option<DuringCreate>,
    /// 起きた順の記録。
    events: Vec<Event>,
    /// `create` が受けた入力の `Debug` の表記と配置。
    received: Option<(String, BindingLayout)>,
}

/// 試験の側に残る、共有の状態への口。
#[derive(Clone, Default)]
struct Probe(Arc<Mutex<State>>);

impl Probe {
    fn failing(error: ContractError) -> Self {
        let probe = Self::default();
        probe.state().failure = Some(error);
        probe
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().expect("probe state must not be poisoned")
    }

    fn events(&self) -> Vec<Event> {
        self.state().events.clone()
    }

    /// `id` のパイプラインを作る仕事を組む。
    fn build(&self, id: u64, input: &PipelineInput<'_>, layout: &BindingLayout) -> PipelineBuild {
        let job = Box::new(TestJob {
            id,
            probe: self.clone(),
        });
        PipelineBuild::__backend_new(input, layout, job).expect("copying the input must succeed")
    }

    /// 入力の中身を見ない試験のための短い形。
    fn build_default(&self, id: u64) -> PipelineBuild {
        let input = PipelineInput::Msl {
            source: "src",
            entry_point: "main",
        };
        self.build(id, &input, &BindingLayout::new(vec![0]))
    }
}

struct TestJob {
    id: u64,
    probe: Probe,
}

impl __BackendBuildJob for TestJob {
    fn lost_generation(&self) -> Option<u64> {
        self.probe.state().lost
    }

    fn create(
        &mut self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        let during_create = {
            let mut state = self.probe.state();
            state.events.push(Event::Create);
            state.received = Some((format!("{input:?}"), layout.clone()));
            state.during_create.take()
        };
        // 閉包が状態を書けるように、ロックを手放してから呼ぶ。
        if let Some(call) = during_create {
            call();
        }
        match self.probe.state().failure.clone() {
            Some(error) => Err(error),
            None => Ok(PipelineHandle::__backend_new(self.id, DEVICE_ID)),
        }
    }

    fn discard(&mut self, pipeline: PipelineHandle) {
        let event = Event::Discard(pipeline.__backend_id());
        self.probe.state().events.push(event);
    }
}

impl Drop for TestJob {
    fn drop(&mut self) {
        self.probe.state().events.push(Event::Drop);
    }
}

#[test]
fn starting_does_not_create() {
    let probe = Probe::default();
    let build = probe.build_default(7);
    assert_eq!(probe.events(), []);
    drop(build);
}

// ART-157
#[test]
fn completed_build_returns_the_created_pipeline() {
    let probe = Probe::default();
    let pipeline = probe.build_default(7).run().expect("build must complete");
    assert_eq!(pipeline.__backend_id(), 7);
    assert_eq!(pipeline.__backend_device_id(), DEVICE_ID);
    assert_eq!(probe.events(), [Event::Create, Event::Drop]);
}

// ART-157
#[test]
fn failed_build_returns_the_same_error() {
    let errors = [
        ContractError::ArtifactRejected {
            kind: "msl",
            reason: "line 1".to_owned(),
        },
        ContractError::InvalidArgument("entry point".to_owned()),
        ContractError::BackendFailure {
            op: "create_pipeline",
            backend: BackendKind::Vulkan,
            detail: "code -3".to_owned(),
        },
        ContractError::AllocationFailed {
            requested_bytes: 4096,
        },
        ContractError::Unsupported {
            op: "create_pipeline",
            backend: BackendKind::Cuda,
        },
    ];
    for error in errors {
        let probe = Probe::failing(error.clone());
        let got = probe.build_default(7).run().expect_err("build must fail");
        assert_eq!(got, PipelineBuildError::Failed(error));
        assert_eq!(probe.events(), [Event::Create, Event::Drop]);
    }
}

/// 12 種類の入力を順に渡す。借用元はこの関数を抜けると落ちる。
fn with_each_input(mut visit: impl FnMut(&PipelineInput<'_>)) {
    let (source, entry_point) = (String::from("source text"), String::from("entry"));
    let (source, entry_point) = (source.as_str(), entry_point.as_str());
    let words = vec![0x0723_0203_u32, 1, 2];
    let bytes = vec![0x44_u8, 0x58, 0x42, 0x43];
    let library = vec![0x4d_u8, 0x54, 0x4c, 0x42];
    let function_constants = vec![
        FunctionConstant {
            index: 1,
            value: FunctionConstantValue::U32(7),
        },
        FunctionConstant {
            index: 2,
            value: FunctionConstantValue::Bool(true),
        },
    ];
    let include_dirs = [String::from("include/a"), String::from("include/b")];
    let include_paths = [include_dirs[0].as_str(), include_dirs[1].as_str()];
    let inputs = [
        PipelineInput::Msl {
            source,
            entry_point,
        },
        PipelineInput::SpirV {
            words: &words,
            entry_point,
        },
        PipelineInput::CudaC {
            source,
            entry_point,
        },
        PipelineInput::Ptx {
            source,
            entry_point,
        },
        PipelineInput::Dxil {
            bytes: &bytes,
            entry_point,
        },
        PipelineInput::Wgsl {
            source,
            entry_point,
        },
        PipelineInput::MslSpecialized {
            source,
            entry_point,
            function_constants: &function_constants,
        },
        PipelineInput::MslWithOptions {
            source,
            entry_point,
            math_mode: MslMathMode::Fast,
        },
        PipelineInput::MslSpecializedWithOptions {
            source,
            entry_point,
            function_constants: &function_constants,
            math_mode: MslMathMode::Safe,
            float_functions: MslFloatFunctions::Precise,
        },
        PipelineInput::CudaCWithOptions {
            source,
            entry_point,
            options: CudaCOptions::new()
                .with_include_paths(&include_paths)
                .with_fmad(false)
                .with_seed(5),
        },
        PipelineInput::WgslWithOptions {
            source,
            entry_point,
            options: WgslOptions::new()
                .with_runtime_checks(ShaderRuntimeChecks::checked().with_bounds_checks(false)),
        },
        PipelineInput::Metallib {
            bytes: &library,
            entry_point,
        },
    ];
    for input in &inputs {
        visit(input);
    }
}

// ART-157
#[test]
fn run_uses_copies_after_the_originals_are_dropped() {
    let mut started = Vec::new();
    with_each_input(|input| {
        let probe = Probe::default();
        let build = probe.build(7, input, &BindingLayout::new(vec![0, 3, 9]));
        started.push((probe, build, format!("{input:?}")));
    });
    assert_eq!(started.len(), 12);
    for (probe, build, expected) in started {
        build.run().expect("build must complete");
        let received = probe.state().received.take();
        assert_eq!(
            received,
            Some((expected, BindingLayout::new(vec![0, 3, 9])))
        );
    }
}

// ART-157
#[test]
fn failure_of_one_build_does_not_affect_another() {
    let error = ContractError::InvalidArgument("entry point".to_owned());
    let failing = Probe::failing(error.clone());
    let passing = Probe::default();
    let (first, second) = (failing.build_default(1), passing.build_default(2));
    assert_eq!(
        first.run().expect_err("build must fail"),
        PipelineBuildError::Failed(error)
    );
    let pipeline = second.run().expect("build must complete");
    assert_eq!(pipeline.__backend_id(), 2);
    assert_eq!(failing.events(), [Event::Create, Event::Drop]);
    assert_eq!(passing.events(), [Event::Create, Event::Drop]);
}

// ART-157
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn create_runs_on_the_thread_that_calls_run() {
    let probe = Probe::default();
    let created_on = Arc::new(Mutex::new(None));
    let record = Arc::clone(&created_on);
    probe.state().during_create = Some(Box::new(move || {
        *record.lock().expect("record must not be poisoned") = Some(std::thread::current().id());
    }));
    let build = probe.build_default(7);
    let (ran_on, result) = std::thread::spawn(move || (std::thread::current().id(), build.run()))
        .join()
        .expect("thread must not panic");
    assert_eq!(result.expect("build must complete").__backend_id(), 7);
    assert_ne!(ran_on, std::thread::current().id());
    assert_eq!(
        *created_on.lock().expect("record must not be poisoned"),
        Some(ran_on)
    );
    assert_eq!(probe.events(), [Event::Create, Event::Drop]);
}

#[test]
fn display_and_source_of_each_error() {
    let inner = ContractError::InvalidArgument("entry point".to_owned());
    let failed = PipelineBuildError::Failed(inner.clone());
    assert_eq!(failed.to_string(), "pipeline build failed");
    let source = failed.source().expect("Failed must have a source");
    assert_eq!(source.downcast_ref::<ContractError>(), Some(&inner));

    let requested = PipelineBuildError::Cancelled(CancelCause::Requested);
    assert_eq!(requested.to_string(), "pipeline build cancelled by request");
    assert!(requested.source().is_none());

    let lost = PipelineBuildError::Cancelled(CancelCause::DeviceLost { generation: 3 });
    assert_eq!(
        lost.to_string(),
        "pipeline build cancelled by device loss (generation 3)"
    );
    assert!(lost.source().is_none());
}

/// `create` の途中で 1 回だけ `call` を走らせる仕込み。
fn during_create(probe: &Probe, call: impl FnOnce() + Send + 'static) {
    probe.state().during_create = Some(Box::new(call));
}

/// `create` の途中で、世代 `generation` のロストを起こす仕込み。
fn lose_during_create(probe: &Probe, generation: u64) {
    let target = probe.clone();
    during_create(probe, move || target.state().lost = Some(generation));
}

/// 取り消されるはずの仕事を走らせ、原因を返す。
fn run_cancelled(build: PipelineBuild) -> CancelCause {
    match build.run().expect_err("build must be cancelled") {
        PipelineBuildError::Cancelled(cause) => cause,
        other => panic!("expected Cancelled, got {other:?}"),
    }
}

fn backend_failure() -> ContractError {
    ContractError::BackendFailure {
        op: "create_pipeline",
        backend: BackendKind::Vulkan,
        detail: "code -3".to_owned(),
    }
}

// ART-157
#[test]
fn cancel_before_run_skips_create() {
    let probe = Probe::default();
    let build = probe.build_default(7);
    build.canceller().cancel();
    assert_eq!(run_cancelled(build), CancelCause::Requested);
    assert_eq!(probe.events(), [Event::Drop]);
}

// ART-157
#[test]
fn cancel_during_create_discards_the_created_pipeline() {
    let probe = Probe::default();
    let build = probe.build_default(7);
    let canceller = build.canceller();
    during_create(&probe, move || canceller.cancel());
    assert_eq!(run_cancelled(build), CancelCause::Requested);
    assert_eq!(
        probe.events(),
        [Event::Create, Event::Discard(7), Event::Drop]
    );
}

// ART-157
#[test]
fn cancel_during_failing_create_reports_the_request() {
    let probe = Probe::failing(backend_failure());
    let build = probe.build_default(7);
    let canceller = build.canceller();
    during_create(&probe, move || canceller.cancel());
    assert_eq!(run_cancelled(build), CancelCause::Requested);
    assert_eq!(probe.events(), [Event::Create, Event::Drop]);
}

// ART-157
#[test]
fn cancel_after_run_returned_changes_nothing() {
    let probe = Probe::default();
    let build = probe.build_default(7);
    let canceller = build.canceller();
    let pipeline = build.run().expect("build must complete");
    canceller.cancel();
    assert_eq!(pipeline.__backend_id(), 7);
    assert_eq!(probe.events(), [Event::Create, Event::Drop]);
}

// ART-157
#[test]
fn cloned_and_repeated_cancel_equal_one_cancel() {
    let before = Probe::default();
    let build = before.build_default(7);
    let canceller = build.canceller();
    canceller.clone().cancel();
    canceller.cancel();
    assert_eq!(run_cancelled(build), CancelCause::Requested);
    assert_eq!(before.events(), [Event::Drop]);

    let during = Probe::default();
    let build = during.build_default(8);
    let canceller = build.canceller();
    during_create(&during, move || {
        canceller.clone().cancel();
        canceller.cancel();
    });
    assert_eq!(run_cancelled(build), CancelCause::Requested);
    assert_eq!(
        during.events(),
        [Event::Create, Event::Discard(8), Event::Drop]
    );
}

// ART-157
#[test]
fn loss_before_run_cancels_without_request() {
    let probe = Probe::default();
    let build = probe.build_default(7);
    probe.state().lost = Some(3);
    assert_eq!(
        run_cancelled(build),
        CancelCause::DeviceLost { generation: 3 }
    );
    assert_eq!(probe.events(), [Event::Drop]);
}

// ART-157
#[test]
fn loss_during_create_discards_the_created_pipeline() {
    let probe = Probe::default();
    let build = probe.build_default(7);
    lose_during_create(&probe, 5);
    assert_eq!(
        run_cancelled(build),
        CancelCause::DeviceLost { generation: 5 }
    );
    assert_eq!(
        probe.events(),
        [Event::Create, Event::Discard(7), Event::Drop]
    );
}

// ART-157
#[test]
fn loss_during_failing_create_reports_the_loss() {
    let probe = Probe::failing(backend_failure());
    let build = probe.build_default(7);
    lose_during_create(&probe, 5);
    assert_eq!(
        run_cancelled(build),
        CancelCause::DeviceLost { generation: 5 }
    );
    assert_eq!(probe.events(), [Event::Create, Event::Drop]);
}

// ART-157
#[test]
fn device_lost_error_from_create_is_a_cancellation() {
    let probe = Probe::failing(ContractError::DeviceLost { generation: 9 });
    let build = probe.build_default(7);
    assert_eq!(
        run_cancelled(build),
        CancelCause::DeviceLost { generation: 9 }
    );
    assert_eq!(probe.state().lost, None);
    assert_eq!(probe.events(), [Event::Create, Event::Drop]);
}

// ART-157
#[test]
fn loss_takes_priority_over_a_request() {
    let before = Probe::default();
    let build = before.build_default(7);
    build.canceller().cancel();
    before.state().lost = Some(3);
    assert_eq!(
        run_cancelled(build),
        CancelCause::DeviceLost { generation: 3 }
    );
    assert_eq!(before.events(), [Event::Drop]);

    let during = Probe::default();
    let build = during.build_default(8);
    let (canceller, target) = (build.canceller(), during.clone());
    during_create(&during, move || {
        canceller.cancel();
        target.state().lost = Some(5);
    });
    assert_eq!(
        run_cancelled(build),
        CancelCause::DeviceLost { generation: 5 }
    );
    assert_eq!(
        during.events(),
        [Event::Create, Event::Discard(8), Event::Drop]
    );
}

// ART-157
#[test]
fn dropping_without_run_only_drops_the_job() {
    let probe = Probe::default();
    let build = probe.build_default(7);
    let canceller = build.canceller();
    drop(build);
    canceller.cancel();
    assert_eq!(probe.events(), [Event::Drop]);
}

// ART-157
#[test]
fn cancelling_one_build_does_not_affect_others() {
    let probe = Probe::default();
    let first = probe.build_default(1);
    let second = probe.build_default(2);
    let third = probe.build_default(3);

    let completed = first.run().expect("build must complete");
    assert_eq!(completed.__backend_id(), 1);

    let canceller = second.canceller();
    during_create(&probe, move || canceller.cancel());
    assert_eq!(run_cancelled(second), CancelCause::Requested);

    let pipeline = third.run().expect("build must complete");
    assert_eq!(pipeline.__backend_id(), 3);
    assert_eq!(
        probe.events(),
        [
            Event::Create,
            Event::Drop,
            Event::Create,
            Event::Discard(2),
            Event::Drop,
            Event::Create,
            Event::Drop,
        ]
    );
}
