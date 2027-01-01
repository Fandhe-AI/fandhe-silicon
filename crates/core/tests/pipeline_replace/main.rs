//! パイプラインの中身の差し替えの振る舞いを、代役の device で確かめる公開テスト（TASK-1771 のポインタ）。
//!
//! 代役は `device` モジュール。投入は `Control::complete` を呼ぶまで `Pending` で、走った値と破棄の控えを assert する。

mod device;

use fandhe_silicon_core::capability::CapabilityLevel;
use fandhe_silicon_core::capability_requirement::Requirement;
use fandhe_silicon_core::compile_diagnostic::DiagnosticSeverity;
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::{CompletionStateEx, ContractError};
use fandhe_silicon_core::execution::{
    BindingLayout, CommandEncoder, ComputeOps, DType, OperandSpec, PipelineHandle, PipelineInput,
    SubmitToken,
};
use fandhe_silicon_core::memory::MEMORY_PLACEMENT;
use fandhe_silicon_core::pipeline_replace_key::PIPELINE_REPLACE;
use fandhe_silicon_core::scoped_device::__backend_scoped;
use fandhe_silicon_core::shader_runtime_checks::{ShaderRuntimeChecks, WgslOptions};
use fandhe_silicon_core::stub_device::StubDevice;

use device::{BROKEN, Control, ReplaceDevice};

/// 代役と、よく使う操作。
struct Bench {
    device: ReplaceDevice,
    control: Control,
}

fn wgsl(source: &str) -> PipelineInput<'_> {
    PipelineInput::Wgsl {
        source,
        entry_point: "main",
    }
}

fn layout() -> BindingLayout {
    BindingLayout::new(vec![0])
}

fn declared(slot: u32) -> [OperandSpec<'static>; 1] {
    [OperandSpec {
        slot,
        dtype: DType::F32,
        shape: &[4],
        stride: &[1],
        alignment: 4,
    }]
}

impl Bench {
    fn new() -> Self {
        let (device, control) = ReplaceDevice::new();
        Self { device, control }
    }

    fn compute(&self) -> &dyn ComputeOps {
        self.device.compute().expect("compute")
    }

    fn create(&self, source: &str) -> PipelineHandle {
        self.compute()
            .create_pipeline(wgsl(source), &layout())
            .expect("created")
    }

    fn replace(&self, pipeline: &mut PipelineHandle, source: &str) {
        assert_eq!(
            self.compute().replace_pipeline(pipeline, wgsl(source)),
            Ok(())
        );
    }

    fn dispatch(&self, encoder: &mut CommandEncoder, pipeline: &PipelineHandle) {
        let recorded = self
            .device
            .queue()
            .dispatch(encoder, pipeline, &[], [1, 1, 1]);
        assert_eq!(recorded, Ok(()));
    }

    /// 1 回の dispatch を記録した記録先。
    fn recorded(&self, pipeline: &PipelineHandle) -> CommandEncoder {
        let mut encoder = self.device.queue().create_encoder();
        self.dispatch(&mut encoder, pipeline);
        encoder
    }

    fn submit(&self, encoder: CommandEncoder) -> SubmitToken {
        self.device.queue().submit(encoder, &[]).expect("submitted")
    }

    /// 完了させて回収まで進め、走った値を返す。
    fn finish(&self, token: SubmitToken) -> Vec<Option<u64>> {
        self.control.complete(token);
        assert_eq!(
            self.device.queue().poll_ex(token),
            CompletionStateEx::Complete
        );
        self.control.ran(token)
    }

    /// 1 回の dispatch を最後まで走らせた値。
    fn run(&self, pipeline: &PipelineHandle) -> u64 {
        let token = self.submit(self.recorded(pipeline));
        match self.finish(token)[..] {
            [Some(value)] => value,
            ref other => panic!("{other:?}"),
        }
    }

    /// `source` で別のパイプラインを作り、走らせた値。
    fn fresh(&self, source: &str) -> u64 {
        self.run(&self.create(source))
    }

    fn pending(&self) -> u64 {
        self.compute()
            .pending_pipeline_release_count()
            .expect("count")
    }

    /// 破棄した成果物の値。
    fn dropped(&self) -> Vec<u64> {
        self.control.drops().iter().map(|d| d.value).collect()
    }
}

// ART-193
#[test]
fn a_dispatch_after_the_replacement_runs_the_new_input() {
    let b = Bench::new();
    let (old, new) = (b.fresh("old"), b.fresh("new"));
    assert_ne!(old, new);
    let mut pipeline = b.create("old");
    assert_eq!(b.run(&pipeline), old);
    b.replace(&mut pipeline, "new");
    assert_eq!(b.run(&pipeline), new);

    assert_eq!(
        b.compute()
            .replace_pipeline_checked(&mut pipeline, wgsl("old"), &declared(0)),
        Ok(())
    );
    assert_eq!(b.run(&pipeline), old);
}

// ART-193
#[test]
fn a_replacement_does_not_change_the_handle() {
    let b = Bench::new();
    let requirement = Requirement {
        feature: MEMORY_PLACEMENT,
        required: CapabilityLevel::S2,
    };
    let mut pipeline = b
        .compute()
        .create_pipeline_with_requirements(wgsl("old"), &layout(), &[requirement])
        .expect("created");
    let (id, device) = (pipeline.__backend_id(), pipeline.__backend_device_id());
    b.replace(&mut pipeline, "new");
    assert_eq!(pipeline.__backend_id(), id);
    assert_eq!(pipeline.__backend_device_id(), device);
    assert_eq!(pipeline.__backend_requirements(), [requirement]);
}

// ART-194
#[test]
fn a_submission_in_flight_finishes_with_the_old_artifact() {
    let b = Bench::new();
    let old = b.fresh("old");
    let mut pipeline = b.create("old");
    let token = b.submit(b.recorded(&pipeline));
    b.replace(&mut pipeline, "new");
    assert_eq!(b.pending(), 1);
    assert_eq!(b.device.queue().poll_ex(token), CompletionStateEx::Pending);
    assert_eq!(b.pending(), 1);
    assert!(b.dropped().is_empty());

    b.control.complete(token);
    assert_eq!(b.control.ran(token), [Some(old)]);
    // 完了しただけでは外れない。数の取得は回収しない。
    assert_eq!((b.pending(), b.pending()), (1, 1));
    assert!(b.dropped().is_empty());
    assert_eq!(b.device.queue().poll_ex(token), CompletionStateEx::Complete);
    assert_eq!(b.pending(), 0);
    assert_eq!(b.dropped(), [old]);
}

// ART-194
#[test]
fn a_dispatch_recorded_before_the_replacement_runs_the_old_artifact() {
    let b = Bench::new();
    let old = b.fresh("old");
    let mut pipeline = b.create("old");
    let encoder = b.recorded(&pipeline);
    b.replace(&mut pipeline, "new");
    assert_eq!(b.pending(), 1);
    let token = b.submit(encoder);
    assert_eq!(b.pending(), 1);
    assert!(b.dropped().is_empty());
    assert_eq!(b.finish(token), [Some(old)]);
    assert_eq!(b.pending(), 0);
}

// ART-194
#[test]
fn one_encoder_runs_each_dispatch_with_the_artifact_of_its_time() {
    let b = Bench::new();
    let (old, new) = (b.fresh("old"), b.fresh("new"));
    let mut pipeline = b.create("old");
    let mut encoder = b.recorded(&pipeline);
    b.replace(&mut pipeline, "new");
    b.dispatch(&mut encoder, &pipeline);
    b.replace(&mut pipeline, "last");
    let token = b.submit(encoder);
    assert_eq!(b.pending(), 2);
    assert_eq!(b.finish(token), [Some(old), Some(new)]);
    assert_eq!(b.pending(), 0);
}

// ART-194
#[test]
fn each_generation_waits_only_for_its_own_submission() {
    const SOURCES: [&str; 4] = ["a", "b", "c", "d"];
    for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0]] {
        let b = Bench::new();
        let values = SOURCES.map(|source| b.fresh(source));
        let mut pipeline = b.create("a");
        let tokens = [1, 2, 3].map(|next| {
            let token = b.submit(b.recorded(&pipeline));
            b.replace(&mut pipeline, SOURCES[next]);
            token
        });
        assert_eq!(b.pending(), 3);
        for (left, index) in (0..3).rev().zip(order) {
            assert_eq!(b.finish(tokens[index]), [Some(values[index])]);
            assert_eq!(b.pending(), left);
            assert_eq!(b.dropped().last(), Some(&values[index]));
        }
        assert_eq!(b.dropped().len(), 3);
        assert_eq!(b.run(&pipeline), values[3]);
    }
}

// ART-194
#[test]
fn a_discarded_encoder_lets_go_without_a_submission() {
    let b = Bench::new();
    let old = b.fresh("old");
    let mut pipeline = b.create("old");
    let encoder = b.recorded(&pipeline);
    b.replace(&mut pipeline, "new");
    b.replace(&mut pipeline, "last");
    // "new" はどこからも参照されず、差し替えの中で外れる。
    assert_eq!(b.pending(), 1);
    drop(encoder);
    assert_eq!(b.pending(), 1);
    assert!(!b.dropped().contains(&old));
    b.replace(&mut pipeline, "last");
    assert_eq!(b.pending(), 0);
    assert!(b.dropped().contains(&old));
}

// ART-194
#[test]
fn an_unused_artifact_is_released_inside_the_replacement() {
    let b = Bench::new();
    let mut pipeline = b.create("a");
    for (count, source) in ["b", "c", "d"].into_iter().enumerate() {
        assert_eq!(b.dropped().len(), count);
        b.replace(&mut pipeline, source);
        assert_eq!(b.pending(), 0);
    }
    assert_eq!(b.dropped().len(), 3);
}

// ART-194
#[test]
fn a_submission_without_a_confirmed_completion_keeps_the_old_artifact() {
    for state in [
        CompletionStateEx::Unknown,
        CompletionStateEx::RuntimeError,
        CompletionStateEx::Lost,
    ] {
        let b = Bench::new();
        let mut pipeline = b.create("old");
        let token = b.submit(b.recorded(&pipeline));
        b.replace(&mut pipeline, "new");
        b.control.fail(token, state);
        assert_eq!(b.device.queue().poll_ex(token), state);
        assert_eq!(b.pending(), 1, "{state:?}");
        // 後の投入が完了しても、番号が進んだだけでは外れない。
        b.run(&pipeline);
        assert_eq!(b.device.queue().poll_ex(token), state);
        assert_eq!(b.pending(), 1, "{state:?}");
        assert!(b.dropped().is_empty(), "{state:?}");
    }
}

// ART-194
#[test]
fn a_submission_that_fails_midway_keeps_the_old_artifact_until_the_device_is_dropped() {
    let b = Bench::new();
    let (old, new) = (b.fresh("old"), b.fresh("new"));
    let mut pipeline = b.create("old");
    let encoder = b.recorded(&pipeline);
    b.control.fail_while_submitting();
    assert!(matches!(
        b.device.queue().submit(encoder, &[]),
        Err(ContractError::BackendFailure { op: "submit", .. })
    ));
    b.replace(&mut pipeline, "new");
    assert_eq!(b.pending(), 1);
    // 後の投入が完了し、次の差し替えが回収しても、失敗した投入の分は残る。
    assert_eq!(b.run(&pipeline), new);
    assert_eq!(b.pending(), 1);
    b.replace(&mut pipeline, "last");
    assert_eq!(b.pending(), 1);
    assert_eq!(b.dropped(), [new]);

    let Bench { device, control } = b;
    drop(device);
    let drops = control.drops();
    // 表に残る 3 件（`fresh` の 2 件と "last"）と、失敗した投入の "old"。
    assert_eq!(drops.len(), 5);
    assert_eq!(drops.iter().filter(|d| d.value == old).count(), 2);
}

// ART-194
#[test]
fn a_lost_device_keeps_the_artifacts_of_its_submissions() {
    let b = Bench::new();
    let mut pipeline = b.create("old");
    let token = b.submit(b.recorded(&pipeline));
    b.replace(&mut pipeline, "new");
    b.control.lose();
    assert_eq!(b.device.queue().poll_ex(token), CompletionStateEx::Lost);
    assert_eq!(b.pending(), 1);
    assert!(b.dropped().is_empty());
    let Bench { device, control } = b;
    drop(device);
    assert_eq!(control.drops().len(), 2);
}

/// 拒まれる 2 種類の入力。作成の失敗の値が違う。
fn rejected() -> [fn() -> PipelineInput<'static>; 2] {
    [
        || wgsl(BROKEN),
        || PipelineInput::WgslWithOptions {
            source: "new",
            entry_point: "main",
            options: WgslOptions::new()
                .with_runtime_checks(ShaderRuntimeChecks::checked().with_loop_bounding(false)),
        },
    ]
}

// ART-195
#[test]
fn a_failed_replacement_returns_the_creation_error_and_changes_nothing() {
    let b = Bench::new();
    let old = b.fresh("old");
    let mut pipeline = b.create("old");
    let token = b.submit(b.recorded(&pipeline));
    let id = pipeline.__backend_id();
    let mut seen = Vec::new();
    for input in rejected() {
        let want = b.compute().create_pipeline(input(), &layout()).unwrap_err();
        for _ in 0..2 {
            assert_eq!(
                b.compute().replace_pipeline(&mut pipeline, input()),
                Err(want.clone())
            );
            assert_eq!(
                b.compute()
                    .replace_pipeline_checked(&mut pipeline, input(), &declared(0)),
                Err(want.clone())
            );
        }
        seen.push(want);
    }
    assert!(matches!(
        seen[..],
        [
            ContractError::ArtifactRejected { .. },
            ContractError::InvalidCombination(_)
        ]
    ));
    assert_eq!(b.pending(), 0);
    assert!(b.dropped().is_empty());
    assert_eq!(pipeline.__backend_id(), id);
    assert_eq!(b.finish(token), [Some(old)]);
    assert_eq!(b.run(&pipeline), old);

    // 失敗の後でも、受けられる入力には差し替えられる。
    b.replace(&mut pipeline, "new");
    assert_eq!(b.run(&pipeline), b.fresh("new"));
}

// ART-195
#[test]
fn the_diagnostics_of_a_rejected_input_are_read_with_the_same_input_and_layout() {
    let b = Bench::new();
    let mut pipeline = b.create("old");
    let result = b.compute().replace_pipeline(&mut pipeline, wgsl(BROKEN));
    assert!(matches!(
        result,
        Err(ContractError::ArtifactRejected { .. })
    ));
    let errors = |source| {
        b.compute()
            .compile_diagnostics(wgsl(source), &layout())
            .expect("diagnostics")
            .iter()
            .filter(|d| d.severity == DiagnosticSeverity::Error)
            .count()
    };
    assert_eq!(errors(BROKEN), 1);
    assert_eq!(errors("new"), 0);
}

#[test]
fn a_checked_replacement_is_checked_against_the_layout_of_the_creation() {
    let b = Bench::new();
    let old = b.fresh("old");
    let mut pipeline = b.create("old");
    let [first] = declared(0);
    let [second] = declared(1);
    for bad in [&[first, second][..], &[]] {
        let want = b
            .compute()
            .create_pipeline_checked(wgsl("new"), &layout(), bad)
            .unwrap_err();
        assert!(matches!(want, ContractError::InvalidArgument(_)));
        assert_eq!(
            b.compute()
                .replace_pipeline_checked(&mut pipeline, wgsl("new"), bad),
            Err(want)
        );
    }
    assert_eq!(b.pending(), 0);
    assert_eq!(b.run(&pipeline), old);
}

#[test]
fn a_forged_or_foreign_handle_is_refused_and_changes_nothing() {
    let (b, other) = (Bench::new(), Bench::new());
    let old = b.fresh("old");
    let pipeline = b.create("old");
    let device = pipeline.__backend_device_id();
    let mut forged = PipelineHandle::__backend_new(u64::MAX, device);
    let mut foreign = other.create("old");
    for source in ["new", BROKEN] {
        assert!(matches!(
            b.compute().replace_pipeline(&mut forged, wgsl(source)),
            Err(ContractError::InvalidArgument(_))
        ));
        assert_eq!(
            b.compute().replace_pipeline(&mut foreign, wgsl(source)),
            Err(ContractError::DeviceMismatch)
        );
    }
    b.control.lose();
    assert_eq!(
        b.compute().replace_pipeline(&mut foreign, wgsl("new")),
        Err(ContractError::DeviceLost {
            generation: b.device.generation()
        })
    );
    assert_eq!((b.pending(), other.pending()), (0, 0));
    assert!(b.dropped().is_empty());
    assert_eq!(other.run(&foreign), old);
}

#[test]
fn a_device_lost_while_building_keeps_the_table() {
    let b = Bench::new();
    let mut pipeline = b.create("old");
    b.control.lose_while_building();
    assert_eq!(
        b.compute().replace_pipeline(&mut pipeline, wgsl("new")),
        Err(ContractError::DeviceLost {
            generation: b.device.generation()
        })
    );
    // 作った物だけが手放され、表の成果物は残る。
    assert_eq!(b.dropped().len(), 1);
    assert_eq!(b.pending(), 0);
    let Bench { device, control } = b;
    drop(device);
    assert_eq!(control.drops().len(), 2);
}

#[test]
fn a_device_without_the_replacement_returns_the_default() {
    let device = StubDevice::new(DeviceRequest {
        backend: fandhe_silicon_core::capability::BackendKind::Vulkan,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    });
    let compute = device.compute().expect("compute");
    let mut pipeline = compute
        .create_pipeline(wgsl("old"), &layout())
        .expect("created");
    assert_eq!(
        compute.replace_pipeline(&mut pipeline, wgsl("new")),
        Err(ContractError::UnsupportedExtensionDefault {
            op: "replace_pipeline"
        })
    );
    assert_eq!(compute.pending_pipeline_release_count(), None);
}

/// 取り出した成果物は、台帳を守る錠が握られたまま破棄される。device の破棄でも同じ。
#[test]
fn every_released_artifact_is_dropped_under_the_ledger_lock() {
    let b = Bench::new();
    let mut pipeline = b.create("a");
    b.replace(&mut pipeline, "b"); // 差し替えの中の回収
    let token = b.submit(b.recorded(&pipeline));
    b.replace(&mut pipeline, "c");
    b.finish(token); // 完了の確かめでの回収
    let encoder = b.recorded(&pipeline);
    b.replace(&mut pipeline, "d");
    drop(encoder);
    b.submit(b.device.queue().create_encoder()); // 投入での回収
    assert_eq!(b.pending(), 0);
    assert_eq!(b.dropped().len(), 3);
    let held = b.submit(b.recorded(&pipeline));
    b.replace(&mut pipeline, "e");
    assert_eq!(b.device.queue().poll_ex(held), CompletionStateEx::Pending);

    let Bench { device, control } = b;
    drop(device); // device の破棄で残りの 2 件
    let drops = control.drops();
    assert_eq!(drops.len(), 5);
    assert!(drops.iter().all(|d| d.locked), "{drops:?}");
}

/// 記録・投入・完了と差し替えが別のスレッドで重なっても、記録した成果物は完了まで残る。
///
/// 記録する側は、差し替える側と同じ番号の handle を別に作って使う。記録のたびに、差し替えが 1 回終わったという返事を待ってから
/// 投入するので、投入する成果物はいつも置き換えられた後の物になる。その後の投入と完了の間も、差し替えは止まらない。
// wasm32 では `ErrorRouter` が `Sync` でないので、別のスレッドと device を分け合えない。
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn replacements_on_another_thread_never_take_an_artifact_in_use() {
    use std::sync::mpsc::{TryRecvError, channel};

    const ROUNDS: usize = 300;
    let b = Bench::new();
    let mut pipeline = b.create("x");
    let twin =
        PipelineHandle::__backend_new(pipeline.__backend_id(), pipeline.__backend_device_id());
    let (ask, asked) = channel();
    let (answer, answered) = channel();
    let mut replaced = 0;
    std::thread::scope(|scope| {
        let b = &b;
        // どちらのスレッドが落ちても、相手は切れた channel を見て終わる。
        scope.spawn(move || {
            for _ in 0..ROUNDS {
                let encoder = b.recorded(&twin);
                ask.send(()).expect("the replacing thread is running");
                answered.recv().expect("the replacing thread is running");
                let token = b.submit(encoder);
                let ran = b.finish(token);
                assert!(matches!(ran[..], [Some(_)]), "{ran:?}");
            }
        });
        loop {
            let request = asked.try_recv();
            if request == Err(TryRecvError::Disconnected) {
                break;
            }
            b.replace(&mut pipeline, ["y", "x"][replaced % 2]);
            replaced += 1;
            // 投入する側が落ちていれば、次の周で終わる。
            if request.is_ok() && answer.send(()).is_err() {
                break;
            }
        }
    });
    b.run(&pipeline);
    assert_eq!(b.pending(), 0);
    let drops = b.control.drops();
    assert!(replaced >= ROUNDS);
    assert_eq!(drops.len(), replaced);
    assert!(drops.iter().all(|d| d.locked));
}

#[test]
fn a_scoped_device_replaces_through_the_wrapper() {
    let (device, control) = ReplaceDevice::new();
    let device = __backend_scoped(Box::new(device));
    assert_eq!(device.query(PIPELINE_REPLACE), CapabilityLevel::S2);
    let compute = device.compute().expect("compute");
    let mut pipeline = compute
        .create_pipeline(wgsl("old"), &layout())
        .expect("created");
    let queue = device.queue();
    let mut encoder = queue.create_encoder();
    assert_eq!(
        queue.dispatch(&mut encoder, &pipeline, &[], [1, 1, 1]),
        Ok(())
    );
    let token = queue.submit(encoder, &[]).expect("submitted");
    assert_eq!(compute.replace_pipeline(&mut pipeline, wgsl("new")), Ok(()));
    assert_eq!(compute.pending_pipeline_release_count(), Some(1));
    assert_eq!(
        compute.replace_pipeline(&mut pipeline, wgsl(BROKEN)),
        Err(ContractError::ArtifactRejected {
            kind: "source",
            reason: "the source has a broken mark".into()
        })
    );
    control.complete(token);
    assert_eq!(queue.poll_ex(token), CompletionStateEx::Complete);
    assert_eq!(compute.pending_pipeline_release_count(), Some(0));
    assert_eq!(control.drops().len(), 1);
}
