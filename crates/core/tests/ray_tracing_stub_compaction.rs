//! 加速構造のスタブの BLAS の圧縮の準備・問合せ・圧縮の順（TASK-685）。

use std::sync::{Arc, Mutex};

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::{ContractError, DeviceLostReason};
use fandhe_silicon_core::fault::ray_tracing::{PrepareCallback, RayTracingSupport, StubRayTracing};
use fandhe_silicon_core::fault::{HookFault, inject};
use fandhe_silicon_core::ray_tracing::BlasHandle;

const DEVICE_ID: u64 = 7;
const LOST: ContractError = ContractError::DeviceLost { generation: 1 };

type Seen = Vec<Result<(), ContractError>>;

/// callback が受けた値を呼ばれた順に積む記録。
#[derive(Clone)]
struct Recorder {
    stub: Arc<StubRayTracing>,
    seen: Arc<Mutex<Seen>>,
}

impl Recorder {
    fn new(stub: &Arc<StubRayTracing>) -> Self {
        Self {
            stub: Arc::clone(stub),
            seen: Arc::default(),
        }
    }

    /// 呼ばれると錠を取る callback。錠を持ったまま呼ばれると、ここから戻らない。
    fn callback(&self) -> PrepareCallback {
        let this = self.clone();
        Box::new(move |result| {
            let _count = this.stub.created_count();
            this.seen.lock().unwrap().push(result);
        })
    }

    fn seen(&self) -> Seen {
        self.seen.lock().unwrap().clone()
    }
}

fn stub_of(support: RayTracingSupport) -> Arc<StubRayTracing> {
    Arc::new(StubRayTracing::new(BackendKind::Metal, support, DEVICE_ID))
}

fn available() -> Arc<StubRayTracing> {
    stub_of(RayTracingSupport::Available)
}

fn create(stub: &StubRayTracing) -> BlasHandle {
    stub.create_blas(true, || Ok(())).unwrap()
}

/// 構築を投入して終わらせた BLAS。
fn built(stub: &StubRayTracing) -> BlasHandle {
    let blas = create(stub);
    stub.submit_build(&blas).unwrap();
    stub.end_build(&blas, Ok(64)).unwrap();
    blas
}

fn lose(stub: &StubRayTracing) {
    inject(Some(stub), HookFault::DeviceLost(DeviceLostReason::Unknown)).unwrap();
}

/// `InvalidArgument` を 1 回だけ受けた。
fn refused_once(seen: &Seen) -> bool {
    matches!(seen.as_slice(), [Err(ContractError::InvalidArgument(_))])
}

#[test]
fn ready_is_true_only_after_the_preparation_ends() {
    let stub = available();
    let blas = create(&stub);
    let record = Recorder::new(&stub);
    stub.submit_build(&blas).unwrap();
    assert_eq!(stub.ready_for_compaction(&blas), Ok(false));
    stub.prepare_compaction(&blas, record.callback());
    assert_eq!(stub.ready_for_compaction(&blas), Ok(false));
    stub.poll();
    stub.end_build(&blas, Ok(64)).unwrap();
    assert_eq!(stub.ready_for_compaction(&blas), Ok(false));
    assert_eq!(record.seen(), []);
    stub.poll();
    assert_eq!(record.seen(), [Ok(())]);
    assert_eq!(stub.ready_for_compaction(&blas), Ok(true));
    stub.poll();
    assert_eq!(record.seen(), [Ok(())]);
}

#[test]
fn the_callback_sees_a_ready_blas() {
    // `true` は `prepare_compaction` の中で、`false` は `poll` の中で呼ばれる経路。
    for finished_first in [false, true] {
        let stub = available();
        let blas = create(&stub);
        stub.submit_build(&blas).unwrap();
        if finished_first {
            stub.end_build(&blas, Ok(64)).unwrap();
        }
        let blas = Arc::new(blas);
        let answers = Arc::new(Mutex::new(Vec::new()));
        let (inner_stub, inner_blas, inner) =
            (Arc::clone(&stub), Arc::clone(&blas), Arc::clone(&answers));
        stub.prepare_compaction(
            &blas,
            Box::new(move |result| {
                let ready = inner_stub.ready_for_compaction(&inner_blas);
                inner.lock().unwrap().push((result, ready));
            }),
        );
        if !finished_first {
            stub.end_build(&blas, Ok(64)).unwrap();
        }
        stub.poll();
        stub.poll();
        assert_eq!(*answers.lock().unwrap(), [(Ok(()), Ok(true))]);
    }
}

#[test]
fn a_finished_build_answers_at_once() {
    let stub = available();
    let blas = built(&stub);
    let record = Recorder::new(&stub);
    stub.prepare_compaction(&blas, record.callback());
    assert_eq!(record.seen(), [Ok(())]);
    stub.poll();
    assert_eq!(record.seen(), [Ok(())]);
}

#[test]
fn a_blas_that_cannot_be_compacted_is_refused() {
    let stub = available();
    let unbuilt = create(&stub);
    let not_allowed = stub.create_blas(false, || Ok(())).unwrap();
    stub.submit_build(&not_allowed).unwrap();
    stub.end_build(&not_allowed, Ok(64)).unwrap();
    let source = built(&stub);
    let source_record = Recorder::new(&stub);
    stub.prepare_compaction(&source, source_record.callback());
    assert_eq!(source_record.seen(), [Ok(())]);
    let compacted = stub.compact(&source).unwrap();

    for blas in [&unbuilt, &not_allowed, &compacted] {
        let record = Recorder::new(&stub);
        stub.prepare_compaction(blas, record.callback());
        assert!(refused_once(&record.seen()), "{:?}", record.seen());
        assert_eq!(stub.ready_for_compaction(blas), Ok(false));
        stub.poll();
        assert!(refused_once(&record.seen()), "{:?}", record.seen());
    }
}

#[test]
fn preparing_twice_is_refused_and_keeps_the_first() {
    let stub = available();
    let blas = create(&stub);
    stub.submit_build(&blas).unwrap();
    let first = Recorder::new(&stub);
    let while_waiting = Recorder::new(&stub);
    stub.prepare_compaction(&blas, first.callback());
    stub.prepare_compaction(&blas, while_waiting.callback());
    assert!(refused_once(&while_waiting.seen()));
    assert_eq!(first.seen(), []);
    stub.end_build(&blas, Ok(64)).unwrap();
    stub.poll();
    assert_eq!(first.seen(), [Ok(())]);

    let when_ready = Recorder::new(&stub);
    stub.prepare_compaction(&blas, when_ready.callback());
    assert!(refused_once(&when_ready.seen()));
    assert_eq!(stub.ready_for_compaction(&blas), Ok(true));
    stub.poll();
    assert_eq!(first.seen(), [Ok(())]);
    assert!(refused_once(&while_waiting.seen()));
    assert!(refused_once(&when_ready.seen()));
}

#[test]
fn a_new_build_or_a_release_cancels_the_wait() {
    let stub = available();
    let blas = create(&stub);
    stub.submit_build(&blas).unwrap();
    let rebuilt = Recorder::new(&stub);
    stub.prepare_compaction(&blas, rebuilt.callback());
    stub.submit_build(&blas).unwrap();
    assert!(refused_once(&rebuilt.seen()));

    let released = Recorder::new(&stub);
    stub.prepare_compaction(&blas, released.callback());
    assert_eq!(released.seen(), []);
    stub.free_blas(blas);
    assert!(refused_once(&released.seen()));
    stub.poll();
    assert!(refused_once(&rebuilt.seen()));
    assert!(refused_once(&released.seen()));

    let ready = built(&stub);
    let record = Recorder::new(&stub);
    stub.prepare_compaction(&ready, record.callback());
    assert_eq!(stub.ready_for_compaction(&ready), Ok(true));
    stub.submit_build(&ready).unwrap();
    assert_eq!(stub.ready_for_compaction(&ready), Ok(false));
    stub.poll();
    assert_eq!(record.seen(), [Ok(())]);
}

#[test]
fn a_failed_build_gives_the_same_error_each_time() {
    let validation = ContractError::ValidationFailed("bad geometry".to_string());
    let failure = ContractError::BackendFailure {
        op: "submit",
        backend: BackendKind::Metal,
        detail: "injected".to_string(),
    };
    for size in [Err(validation), Err(failure), Ok(0)] {
        let stub = available();
        let blas = create(&stub);
        stub.submit_build(&blas).unwrap();
        let record = Recorder::new(&stub);
        stub.prepare_compaction(&blas, record.callback());
        stub.end_build(&blas, size.clone()).unwrap();
        stub.poll();
        stub.prepare_compaction(&blas, record.callback());
        // 失敗した構築への準備は、呼び出しの中で答える。
        assert_eq!(record.seen().len(), 2);
        assert_eq!(stub.ready_for_compaction(&blas), Ok(false));
        stub.poll();

        let seen = record.seen();
        assert_eq!(seen.len(), 2, "{seen:?}");
        assert_eq!(seen[0], seen[1]);
        match size {
            Err(error) => assert_eq!(seen[0], Err(error)),
            Ok(_) => assert!(
                matches!(
                    seen[0],
                    Err(ContractError::BackendFailure {
                        op: "prepare_compaction",
                        backend: BackendKind::Metal,
                        ..
                    })
                ),
                "{seen:?}"
            ),
        }

        stub.submit_build(&blas).unwrap();
        stub.end_build(&blas, Ok(64)).unwrap();
        let next = Recorder::new(&stub);
        stub.prepare_compaction(&blas, next.callback());
        assert_eq!(next.seen(), [Ok(())]);
    }
}

#[test]
fn handles_are_checked_by_their_owner() {
    let stub = available();
    let blas = built(&stub);
    let (generation, id) = (blas.__backend_generation(), blas.__backend_id());
    let other_device = BlasHandle::__backend_new(generation, id, DEVICE_ID + 1);
    let other_generation = BlasHandle::__backend_new(generation + 1, id, DEVICE_ID);
    let unknown_id = BlasHandle::__backend_new(generation, id + 100, DEVICE_ID);

    let record = Recorder::new(&stub);
    stub.prepare_compaction(&other_device, record.callback());
    assert_eq!(record.seen(), [Err(ContractError::DeviceMismatch)]);
    assert_eq!(
        stub.ready_for_compaction(&other_device),
        Err(ContractError::DeviceMismatch)
    );
    assert_eq!(
        stub.compact(&other_device).unwrap_err(),
        ContractError::DeviceMismatch
    );
    assert_eq!(
        stub.submit_build(&other_device),
        Err(ContractError::DeviceMismatch)
    );
    for handle in [&other_generation, &unknown_id] {
        let record = Recorder::new(&stub);
        stub.prepare_compaction(handle, record.callback());
        assert!(refused_once(&record.seen()), "{:?}", record.seen());
        assert!(matches!(
            stub.ready_for_compaction(handle),
            Err(ContractError::InvalidArgument(_))
        ));
    }
    assert_eq!(stub.ready_for_compaction(&blas), Ok(false));

    // 本物の BLAS の構築を待たせ、断った `end_build` がそれを終わらせないことも見る。
    stub.submit_build(&blas).unwrap();
    assert_eq!(
        stub.end_build(&other_device, Ok(64)),
        Err(ContractError::DeviceMismatch)
    );
    for handle in [&other_generation, &unknown_id] {
        assert!(matches!(
            stub.submit_build(handle),
            Err(ContractError::InvalidArgument(_))
        ));
        assert!(matches!(
            stub.end_build(handle, Ok(64)),
            Err(ContractError::InvalidArgument(_))
        ));
    }
    stub.end_build(&blas, Ok(64)).unwrap();
}

#[test]
fn a_lost_device_answers_once() {
    let stub = available();
    let blas = create(&stub);
    stub.submit_build(&blas).unwrap();
    let waiting = Recorder::new(&stub);
    stub.prepare_compaction(&blas, waiting.callback());
    lose(&stub);
    assert_eq!(waiting.seen(), []);
    stub.poll();
    assert_eq!(waiting.seen(), [Err(LOST)]);

    let after = Recorder::new(&stub);
    stub.prepare_compaction(&blas, after.callback());
    assert_eq!(after.seen(), [Err(LOST)]);
    assert_eq!(stub.ready_for_compaction(&blas), Err(LOST));
    assert_eq!(stub.compact(&blas).unwrap_err(), LOST);
    assert_eq!(stub.submit_build(&blas), Err(LOST));
    assert_eq!(stub.end_build(&blas, Ok(64)), Err(LOST));
    stub.poll();
    assert_eq!(waiting.seen(), [Err(LOST)]);
    assert_eq!(after.seen(), [Err(LOST)]);
}

/// `count` 個の BLAS に、構築を投入してから準備を待たせる。
fn waiting_blases(stub: &Arc<StubRayTracing>, count: usize) -> Vec<(BlasHandle, Recorder)> {
    (0..count)
        .map(|_| {
            let blas = create(stub);
            stub.submit_build(&blas).unwrap();
            let record = Recorder::new(stub);
            stub.prepare_compaction(&blas, record.callback());
            (blas, record)
        })
        .collect()
}

#[test]
fn one_poll_answers_every_waiting_blas() {
    let stub = available();
    let waiting = waiting_blases(&stub, 3);
    for (blas, record) in &waiting {
        stub.end_build(blas, Ok(64)).unwrap();
        assert_eq!(record.seen(), []);
    }
    stub.poll();
    for (_, record) in &waiting {
        assert_eq!(record.seen(), [Ok(())]);
    }
    stub.poll();
    for (_, record) in &waiting {
        assert_eq!(record.seen(), [Ok(())]);
    }
}

#[test]
fn one_poll_after_a_loss_answers_every_waiting_blas() {
    let stub = available();
    let waiting = waiting_blases(&stub, 3);
    lose(&stub);
    for (_, record) in &waiting {
        assert_eq!(record.seen(), []);
    }
    stub.poll();
    for (_, record) in &waiting {
        assert_eq!(record.seen(), [Err(LOST)]);
    }
    stub.poll();
    for (_, record) in &waiting {
        assert_eq!(record.seen(), [Err(LOST)]);
    }
}

#[test]
fn a_release_after_a_loss_answers_before_the_poll() {
    let stub = available();
    let mut waiting = waiting_blases(&stub, 2);
    let (kept, kept_record) = waiting.pop().unwrap();
    let (released, released_record) = waiting.pop().unwrap();
    lose(&stub);
    stub.free_blas(released);
    assert!(
        refused_once(&released_record.seen()),
        "{:?}",
        released_record.seen()
    );
    assert_eq!(kept_record.seen(), []);
    stub.poll();
    assert!(
        refused_once(&released_record.seen()),
        "{:?}",
        released_record.seen()
    );
    assert_eq!(kept_record.seen(), [Err(LOST)]);
    assert_eq!(stub.ready_for_compaction(&kept), Err(LOST));
}

#[test]
fn devices_without_compaction_refuse_both_calls() {
    for support in [
        RayTracingSupport::WithoutCompaction,
        RayTracingSupport::NotSupported,
        RayTracingSupport::NotEnabled,
        RayTracingSupport::SameGpuVulkan,
    ] {
        let stub = stub_of(support);
        // 別の device の handle でも、種類による不在が先。
        let other_device = BlasHandle::__backend_new(1, 1, DEVICE_ID + 1);
        let record = Recorder::new(&stub);
        stub.prepare_compaction(&other_device, record.callback());
        assert_eq!(
            record.seen(),
            [Err(ContractError::Unsupported {
                op: "prepare_compaction",
                backend: BackendKind::Metal,
            })],
            "{support:?}"
        );
        assert_eq!(
            stub.ready_for_compaction(&other_device),
            Err(ContractError::Unsupported {
                op: "ready_for_compaction",
                backend: BackendKind::Metal,
            }),
            "{support:?}"
        );
        assert_eq!(
            stub.compact(&other_device).unwrap_err(),
            ContractError::Unsupported {
                op: "compact",
                backend: BackendKind::Metal,
            },
            "{support:?}"
        );

        // 模擬のロストは、種類による不在より先。
        lose(&stub);
        let record = Recorder::new(&stub);
        stub.prepare_compaction(&other_device, record.callback());
        assert_eq!(record.seen(), [Err(LOST)], "{support:?}");
        assert_eq!(
            stub.ready_for_compaction(&other_device),
            Err(LOST),
            "{support:?}"
        );
        assert_eq!(
            stub.compact(&other_device).unwrap_err(),
            LOST,
            "{support:?}"
        );
    }
}

#[test]
fn builds_are_refused_only_where_creation_is() {
    let without = stub_of(RayTracingSupport::WithoutCompaction);
    built(&without);
    for support in [
        RayTracingSupport::NotSupported,
        RayTracingSupport::NotEnabled,
        RayTracingSupport::SameGpuVulkan,
    ] {
        let stub = stub_of(support);
        let handle = BlasHandle::__backend_new(1, 1, DEVICE_ID);
        let unsupported = |op| ContractError::Unsupported {
            op,
            backend: BackendKind::Metal,
        };
        assert_eq!(
            stub.submit_build(&handle),
            Err(unsupported("submit_build")),
            "{support:?}"
        );
        assert_eq!(
            stub.end_build(&handle, Ok(64)),
            Err(unsupported("end_build")),
            "{support:?}"
        );
    }
}

#[test]
fn compaction_needs_a_ready_blas() {
    let stub = available();
    let blas = built(&stub);
    assert!(matches!(
        stub.compact(&blas),
        Err(ContractError::InvalidArgument(_))
    ));
    assert_eq!(stub.created_count(), 1);

    let record = Recorder::new(&stub);
    stub.prepare_compaction(&blas, record.callback());
    let compacted = stub.compact(&blas).unwrap();
    assert_ne!(compacted.__backend_id(), blas.__backend_id());
    assert_eq!(stub.created_count(), 2);
    assert_eq!(stub.ready_for_compaction(&blas), Ok(true));
    assert_eq!(stub.ready_for_compaction(&compacted), Ok(false));
    assert_eq!(record.seen(), [Ok(())]);
}

#[test]
fn a_build_ends_only_once() {
    let stub = available();
    let blas = create(&stub);
    assert!(matches!(
        stub.end_build(&blas, Ok(64)),
        Err(ContractError::InvalidArgument(_))
    ));
    stub.submit_build(&blas).unwrap();
    stub.end_build(&blas, Ok(64)).unwrap();
    assert!(matches!(
        stub.end_build(&blas, Ok(0)),
        Err(ContractError::InvalidArgument(_))
    ));
    let record = Recorder::new(&stub);
    stub.prepare_compaction(&blas, record.callback());
    assert_eq!(record.seen(), [Ok(())]);
}
