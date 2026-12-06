//! Metal の背後実装の device の queue に完了不明の差し込みを被せ、`wait_blocking` の `Timeout` と、
//! 100 ミリ秒以上たった後の `poll_ex` の `Unknown` を公開の `Device` から照らす試験（TASK-279 のポインタ）。
//!
//! どの試験も device に触るので ignore の属性を付ける。macOS 以外では 0 件になる。
//! どの試験も本体を別のスレッドで流し、上限の時間を過ぎたら失敗とする。
//! 完了不明の筋書きは内側の queue を呼ばずに値を返すので、内側の呼び出しの数と、
//! 差し込みの無い筋書きの値も照らして、差し込みが効いていることを確かめる。
//! device に投入した作業は、試験の終わりまでに本物の queue で完了まで待つ。
#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::{MetalDefaultDeviceNoneProvider, MetalDeviceProvider};
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{
    CompletionState, CompletionStateEx, ContractError, DeviceLostReason, FailureClass,
};
use fandhe_silicon_core::execution::SubmitToken;
use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};
use fandhe_silicon_core::fault::{FaultHooks, HookFault, inject};
use fandhe_silicon_core::feature_key::FEATURE_SHADER_FLOAT32_ATOMIC;
use fandhe_silicon_core::memory::BufferUsage;
use std::cell::Cell;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// 待ちの上限と、投入からの経過の下限。
const HUNDRED_MS: Duration = Duration::from_millis(100);

/// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
fn within(body: impl FnOnce() + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        body();
        let _ = sender.send(());
    });
    match receiver.recv_timeout(LIMIT) {
        Ok(()) => {
            let _ = handle.join();
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            if let Err(payload) = handle.join() {
                std::panic::resume_unwind(payload);
            }
            panic!("the test body ended without reporting");
        }
        Err(mpsc::RecvTimeoutError::Timeout) => {
            panic!("the test body did not end within {LIMIT:?}")
        }
    }
}

fn compute_only() -> DeviceRequest {
    DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }
}

fn new_device() -> Box<dyn Device> {
    match MetalDeviceProvider::request(compute_only()) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

/// 公開の `Device` を借り、能力の問合せをそのまま渡す。デコレータの内側に置く。
struct Real<'a>(&'a dyn Device);

impl Capabilities for Real<'_> {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.0.query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.0.limits()
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        self.0.query_ex(feature)
    }
}

fn hooks(device: &dyn Device) -> &dyn FaultHooks {
    match device.fault_hooks() {
        Some(h) => h,
        None => panic!("the Metal device has no fault hooks"),
    }
}

/// 空の記録先を device の queue に投入して印を返す。
fn submit_empty(device: &dyn Device) -> SubmitToken {
    let queue = device.queue();
    match queue.submit(queue.create_encoder(), &[]) {
        Ok(t) => t,
        Err(e) => panic!("submit failed: {e:?}"),
    }
}

// ERR-12, ERR-20, ERR-22, ERR-25
/// 完了不明の筋書きの `wait_blocking(token, Some(100ms))` は内側を呼ばずに `Timeout` を返す。差し込みの無い筋書きの同じ呼び出しは、
/// 完了している投入に `Ok(())`。同じ device の能力不足の模擬・初期化の失敗・実行時エラー・ロストの値とは、値も種類も互いに異なる。
/// ロストの後の `poll`・`poll_ex` は `Lost`。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_completion_unknown_wait_is_distinct_from_the_other_failures_over_the_metal_device() {
    within(|| {
        let device = new_device();
        let device = device.as_ref();
        let queue = device.queue();

        let token = submit_empty(device);
        assert_eq!(queue.wait_blocking(token, None), Ok(()));

        let pass_calls = Cell::new(0);
        let passed = FaultInjecting::new(queue, FaultScript::PassThrough).wait_blocking_with(|q| {
            pass_calls.set(pass_calls.get() + 1);
            q.wait_blocking(token, Some(HUNDRED_MS))
        });
        assert_eq!(passed, Ok(()));
        assert_eq!(pass_calls.get(), 1);

        let unknown_calls = Cell::new(0);
        let waited =
            FaultInjecting::new(queue, FaultScript::CompletionUnknown).wait_blocking_with(|q| {
                unknown_calls.set(unknown_calls.get() + 1);
                q.wait_blocking(token, Some(HUNDRED_MS))
            });
        assert_eq!(waited, Err(ContractError::Timeout));
        assert_eq!(unknown_calls.get(), 0);
        let timeout = ContractError::Timeout;

        let capability = FaultInjecting::new(
            Real(device),
            FaultScript::CapabilityInsufficient {
                feature: FEATURE_SHADER_FLOAT32_ATOMIC,
                required: CapabilityLevel::S2,
            },
        )
        .create_pipeline_with(|_| Ok(()));
        let capability = capability.expect_err("the injected shortage must fail the creation");
        assert!(matches!(
            capability,
            ContractError::CapabilityInsufficient { .. }
        ));

        let initialization = match MetalDefaultDeviceNoneProvider::request(compute_only()) {
            Ok(_) => panic!("the injected request must fail"),
            Err(e) => e,
        };
        assert!(matches!(
            initialization,
            ContractError::DeviceUnavailable(_)
        ));

        let runtime = FaultInjecting::new(
            queue,
            FaultScript::RuntimeError {
                backend: BackendKind::Metal,
                detail: "injected".into(),
            },
        )
        .poll_ex_with(|q| q.poll_ex(token));
        assert_eq!(runtime, CompletionStateEx::RuntimeError);

        assert_eq!(
            inject(
                device.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown)
            ),
            Ok(())
        );
        let lost = device
            .memory()
            .allocate(16, BufferUsage::STORAGE)
            .map(|_| ())
            .expect_err("the device is lost");
        assert_eq!(
            lost,
            ContractError::DeviceLost {
                generation: device.generation()
            }
        );
        let lost_state = queue.poll_ex(token);
        assert_eq!(lost_state, CompletionStateEx::Lost);
        assert_eq!(queue.poll(token), CompletionState::Lost);

        for other in [&capability, &initialization, &lost] {
            assert_ne!(&timeout, other);
        }
        let classes = [
            timeout.failure_class(),
            capability.failure_class(),
            initialization.failure_class(),
            runtime
                .failure_class()
                .expect("a runtime error has a class"),
            lost_state
                .failure_class()
                .expect("a lost state has a class"),
        ];
        assert_eq!(
            classes,
            [
                FailureClass::CompletionUnknown,
                FailureClass::Capability,
                FailureClass::Initialization,
                FailureClass::Runtime,
                FailureClass::DeviceLost,
            ]
        );
        for (i, a) in classes.iter().enumerate() {
            for b in &classes[i + 1..] {
                assert_ne!(a, b);
            }
        }
    });
}

// ERR-26
/// 門で止めた投入に完了不明の筋書きを被せると、投入の直後も 100 ミリ秒以上たった後も `poll_ex` は `Unknown`。
/// 差し込みの無い筋書きの `poll_ex` は、投入の直後は `Pending`、100 ミリ秒以上たった後は `Pending` か `Complete` で、門を開けて完了を待つと `Complete`。
/// 完了不明の筋書きは、内側が完了した後も `Unknown` を返す。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_completion_unknown_poll_ex_stays_unknown_after_the_wait_limit_over_the_metal_device() {
    within(|| {
        // 門が自動に開くまでの時間より短い、投入直後の 2 回の境。
        const EARLY: Duration = Duration::from_millis(250);

        let device = new_device();
        let device = device.as_ref();
        let queue = device.queue();
        let pass = FaultInjecting::new(queue, FaultScript::PassThrough);
        let unknown = FaultInjecting::new(queue, FaultScript::CompletionUnknown);

        assert_eq!(hooks(device).arm_gate(), Ok(()));
        let token = submit_empty(device);
        // 経過は、投入が戻ってからの時間で数える。
        let submitted = Instant::now();

        assert_eq!(
            unknown.poll_ex_with(|q| q.poll_ex(token)),
            CompletionStateEx::Unknown
        );
        assert_eq!(
            pass.poll_ex_with(|q| q.poll_ex(token)),
            CompletionStateEx::Pending
        );
        let early = submitted.elapsed();
        assert!(early < EARLY, "the first two polls took {early:?}");

        while submitted.elapsed() < HUNDRED_MS {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(submitted.elapsed() >= HUNDRED_MS);

        let inner_calls = Cell::new(0);
        let after_limit = unknown.poll_ex_with(|q| {
            inner_calls.set(inner_calls.get() + 1);
            q.poll_ex(token)
        });
        assert_eq!(after_limit, CompletionStateEx::Unknown);
        assert_eq!(inner_calls.get(), 0);
        // 門は一定の時間で自動に開くので、100 ミリ秒以上たった後の内側は `Pending` か `Complete` のどちらでもよい。`Unknown` にはならない。
        for inner in [
            pass.poll_ex_with(|q| q.poll_ex(token)),
            queue.poll_ex(token),
        ] {
            assert!(
                matches!(
                    inner,
                    CompletionStateEx::Pending | CompletionStateEx::Complete
                ),
                "{inner:?}"
            );
        }
        assert_eq!(
            after_limit.failure_class(),
            Some(FailureClass::CompletionUnknown)
        );
        assert_ne!(after_limit, CompletionStateEx::Pending);
        assert_ne!(after_limit, CompletionStateEx::Complete);

        assert_eq!(hooks(device).open_gate(), Ok(()));
        assert_eq!(queue.wait_blocking(token, None), Ok(()));
        assert_eq!(
            pass.poll_ex_with(|q| q.poll_ex(token)),
            CompletionStateEx::Complete
        );
        assert_eq!(
            unknown.poll_ex_with(|q| q.poll_ex(token)),
            CompletionStateEx::Unknown
        );
    });
}
