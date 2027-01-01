//! device を包む型をまたぐ公開テスト（TASK-140 のポインタのみ）。
//!
//! 全 method を自分で持つ試験用の device を `__backend_scoped` で包み、失敗の写しが 1 件だけであること、
//! 成功では写さないこと、種類の振り分け、スレッド、口と hooks の除外、入口での配送、再入、panic を確かめる。機材には触れない。

mod scoped_device;

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::error_scope::{
    ErrorFilter, ErrorRouter, ErrorScope, ErrorScopes, UncapturedErrorNotify,
};
use fandhe_silicon_core::execution::SubmitToken;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MapMode};
use fandhe_silicon_core::scoped_device::__backend_scoped;

use scoped_device::{Counted, Failable, Log, failable, others};

/// `Result` を返す操作の件数。
fn failable_ops() -> usize {
    79 + 2 * usize::from(cfg!(feature = "shader-validation"))
        + 2 * usize::from(cfg!(feature = "hot-reload"))
        + 3 * usize::from(cfg!(feature = "native-blocking-wait"))
        + 14 * usize::from(cfg!(feature = "ext-interop"))
        + 3 * usize::from(cfg!(all(feature = "ext-interop", unix)))
        + 32 * usize::from(cfg!(feature = "graphics"))
}

fn alloc_failed() -> ContractError {
    ContractError::AllocationFailed { requested_bytes: 8 }
}

/// 3 種類の範囲を、検証・メモリ不足・内部の順に開く。
fn open_all(router: &ErrorRouter) -> [ErrorScope<'_>; 3] {
    [
        router.push_error_scope(ErrorFilter::Validation),
        router.push_error_scope(ErrorFilter::OutOfMemory),
        router.push_error_scope(ErrorFilter::Internal),
    ]
}

/// 内側から順に `pop` し、開いた順の結果を返す。
fn pop_all(scopes: [ErrorScope<'_>; 3]) -> [Option<ContractError>; 3] {
    let [validation, memory, internal] = scopes;
    let internal = internal.pop().expect("pop internal");
    let memory = memory.pop().expect("pop memory");
    let validation = validation.pop().expect("pop validation");
    [validation, memory, internal]
}

/// 値を 1 件持つ範囲を落として、次の呼び出しで渡す列に 1 件置く。
fn leave_pending(device: &dyn Device) {
    let error = alloc_failed();
    let scope = device.errors().push_error_scope(ErrorFilter::OutOfMemory);
    device
        .errors()
        .record_returned(ErrorFilter::of(&error), &error);
    drop(scope);
}

fn token() -> SubmitToken {
    SubmitToken::__backend_new(1, 101, 1)
}

thread_local! {
    /// 登録した関数の中から読む、呼び出し順の記録。
    static LOG: RefCell<Option<Log>> = const { RefCell::new(None) };
    /// 関数の中から呼ぶ device。
    static TARGET: Cell<Option<&'static dyn Device>> = const { Cell::new(None) };
    /// true の間、関数の次の呼び出しは panic する。
    static PANICS: Cell<bool> = const { Cell::new(false) };
}

fn log_callback(log: &Log) {
    LOG.with(|l| *l.borrow_mut() = Some(std::rc::Rc::clone(log)));
}

fn push_log(name: &'static str) {
    LOG.with(|l| {
        l.borrow().as_ref().expect("log").borrow_mut().push(name);
    });
}

// DEV-174
#[test]
fn every_operation_copies_one_failure_once() {
    let (inner, _, _) = Counted::new(Some(alloc_failed()));
    let device = __backend_scoped(Box::new(inner));
    let mut names = Vec::new();
    for (name, call) in failable() {
        let scope = device.errors().push_error_scope(ErrorFilter::OutOfMemory);
        assert_eq!(call(&*device), Err(alloc_failed()), "returned by {name}");
        drop(scope);
        assert_eq!(
            device.errors().take_uncaptured_errors(),
            (vec![alloc_failed()], 0),
            "copied by {name}"
        );
        names.push(name);
    }
    assert_eq!(names.len(), failable_ops());
    let mut sorted = names.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), names.len(), "operation names are distinct");
    #[cfg(all(
        feature = "graphics",
        feature = "ext-interop",
        feature = "native-blocking-wait"
    ))]
    assert_eq!(
        names.len(),
        128 + 3 * usize::from(cfg!(unix))
            + 2 * usize::from(cfg!(feature = "shader-validation"))
            + 2 * usize::from(cfg!(feature = "hot-reload"))
    );
}

// DEV-174
#[test]
fn success_copies_nothing() {
    let (inner, _, _) = Counted::new(None);
    let device = __backend_scoped(Box::new(inner));
    let scopes = open_all(device.errors());
    for (name, call) in failable() {
        assert_eq!(call(&*device), Ok(()), "returned by {name}");
    }
    assert_eq!(pop_all(scopes), [None, None, None]);
    assert_eq!(device.errors().take_uncaptured_errors(), (vec![], 0));
}

/// TASK-2965 のポインタ。
#[test]
fn a_failed_finish_of_a_staging_write_is_copied_once() {
    let (inner, ops, _) = Counted::new(None);
    let finish_fail = std::rc::Rc::clone(&inner.finish_fail);
    let device = __backend_scoped(Box::new(inner));
    let buffer = BufferHandle::__backend_new(1, 21, 1, 64, BufferUsage::UPLOAD);
    let memory = device.memory();
    let scope = device.errors().push_error_scope(ErrorFilter::Validation);
    let write = memory.write_buffer_with(&buffer, 0, 4).expect("write");
    assert_eq!(scope.pop(), Ok(None));

    let error = ContractError::InvalidArgument("x".into());
    *finish_fail.borrow_mut() = Some(error.clone());
    let scope = device.errors().push_error_scope(ErrorFilter::Validation);
    assert_eq!(write.finish(), Err(error.clone()));
    assert_eq!(scope.suppressed_count(), 0);
    assert_eq!(scope.pop(), Ok(Some(error)));
    assert_eq!(device.errors().take_uncaptured_errors(), (vec![], 0));

    *finish_fail.borrow_mut() = None;
    let write = memory.write_buffer_with(&buffer, 0, 4).expect("write");
    let scopes = open_all(device.errors());
    assert_eq!(write.finish(), Ok(()));
    assert_eq!(pop_all(scopes), [None, None, None]);
    assert_eq!(device.errors().take_uncaptured_errors(), (vec![], 0));

    // 手放した値は、確定の口を呼ばない。
    drop(memory.write_buffer_with(&buffer, 0, 4).expect("write"));
    let finished = |name: &&&str| **name == "finish_buffer_write";
    assert_eq!(ops.borrow().iter().filter(finished).count(), 2);
}

// DEV-174
#[test]
fn kinds_follow_the_filter() {
    use ContractError as E;
    let cases: Vec<(ContractError, [bool; 3])> = vec![
        (E::InvalidArgument("x".into()), [true, false, false]),
        (
            E::Unsupported {
                op: "x",
                backend: BackendKind::Vulkan,
            },
            [true, false, false],
        ),
        (
            E::UnsupportedExtensionDefault { op: "x" },
            [true, false, false],
        ),
        (alloc_failed(), [false, true, false]),
        (
            E::BackendFailure {
                op: "x",
                backend: BackendKind::Vulkan,
                detail: "d".into(),
            },
            [false, false, true],
        ),
        (
            E::CapacityExceeded {
                op: "x",
                backend: BackendKind::Vulkan,
                capacity: 1,
            },
            [false, false, true],
        ),
        (E::DeviceLost { generation: 1 }, [false, false, false]),
        (E::Timeout, [false, false, false]),
        (E::DeviceUnavailable("x".into()), [false, false, false]),
    ];
    for (error, expected) in cases {
        let (inner, _, _) = Counted::new(Some(error.clone()));
        let device = __backend_scoped(Box::new(inner));
        let scopes = open_all(device.errors());
        let got = device.memory().allocate(1, BufferUsage::STORAGE).err();
        assert_eq!(got, Some(error.clone()), "returned {error:?}");
        let popped = pop_all(scopes);
        for (i, slot) in popped.iter().enumerate() {
            let want = expected[i].then(|| error.clone());
            assert_eq!(*slot, want, "scope {i} for {error:?}");
        }
    }
}

// DEV-174
#[test]
fn no_scope_leaves_nothing_behind() {
    let (inner, _, _) = Counted::new(Some(alloc_failed()));
    let device = __backend_scoped(Box::new(inner));
    for (name, call) in failable() {
        assert_eq!(call(&*device), Err(alloc_failed()), "returned by {name}");
    }
    assert_eq!(device.errors().take_uncaptured_errors(), (vec![], 0));

    let (inner, _, _) = Counted::new(Some(alloc_failed()));
    let device = __backend_scoped(Box::new(inner));
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&calls);
    device
        .errors()
        .set_uncaptured_error_callback(Box::new(move |_| {
            seen.fetch_add(1, Ordering::SeqCst);
        }));
    for (name, call) in failable() {
        assert_eq!(call(&*device), Err(alloc_failed()), "returned by {name}");
    }
    let _ = device.queue().poll(token());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

// DEV-174
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn scopes_belong_to_the_calling_thread() {
    let (inner, _, _) = Counted::new(Some(alloc_failed()));
    let device = __backend_scoped(Box::new(inner));
    let router = device.errors();
    std::thread::scope(|s| {
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<()>();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        s.spawn(move || {
            let scope = router.push_error_scope(ErrorFilter::OutOfMemory);
            ready_tx.send(()).unwrap();
            let _ = done_rx.recv();
            assert_eq!(scope.pop(), Ok(None));
        });
        ready_rx.recv().unwrap();
        let scope = router.push_error_scope(ErrorFilter::OutOfMemory);
        assert_eq!(
            device.memory().allocate(1, BufferUsage::STORAGE).err(),
            Some(alloc_failed())
        );
        assert_eq!(scope.pop(), Ok(Some(alloc_failed())));
        done_tx.send(()).unwrap();
    });
}

// DEV-174
#[test]
fn the_download_callback_error_is_not_copied() {
    let (inner, _, _) = Counted::new(Some(alloc_failed()));
    let device = __backend_scoped(Box::new(inner));
    let scopes = open_all(device.errors());
    let got = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&got);
    let buffer = BufferHandle::__backend_new(1, 11, 1, 8, BufferUsage::STORAGE);
    device.memory().download_async(
        &buffer,
        0,
        4,
        Box::new(move |r| sink.lock().unwrap().push(r)),
    );
    assert_eq!(*got.lock().unwrap(), vec![Err(alloc_failed())]);
    assert_eq!(pop_all(scopes), [None, None, None]);
    assert_eq!(device.errors().take_uncaptured_errors(), (vec![], 0));
}

// TASK-2959
#[test]
fn the_map_callback_error_is_not_copied() {
    let (inner, _, _) = Counted::new(Some(alloc_failed()));
    let device = __backend_scoped(Box::new(inner));
    let scopes = open_all(device.errors());
    let got = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&got);
    let buffer = BufferHandle::__backend_new(1, 11, 1, 8, BufferUsage::MAP_READ);
    device.memory().map_async(
        &buffer,
        MapMode::Read,
        0,
        4,
        Box::new(move |r| sink.lock().unwrap().push(r)),
    );
    assert_eq!(*got.lock().unwrap(), vec![Err(alloc_failed())]);
    assert_eq!(pop_all(scopes), [None, None, None]);
    assert_eq!(device.errors().take_uncaptured_errors(), (vec![], 0));
}

// ART-157
#[test]
fn a_failed_build_run_is_not_copied() {
    use fandhe_silicon_core::execution::{BindingLayout, PipelineInput};
    use fandhe_silicon_core::pipeline_build::PipelineBuildError;

    let (mut inner, _, _) = Counted::new(None);
    inner.build_failure = Some(alloc_failed());
    let device = __backend_scoped(Box::new(inner));
    let scopes = open_all(device.errors());
    let input = PipelineInput::Wgsl {
        source: "s",
        entry_point: "main",
    };
    let build = device
        .compute()
        .unwrap()
        .begin_create_pipeline(input, &BindingLayout::new(vec![0]))
        .expect("the start succeeds");
    assert!(matches!(
        build.run(),
        Err(PipelineBuildError::Failed(e)) if e == alloc_failed()
    ));
    assert_eq!(pop_all(scopes), [None, None, None]);
    assert_eq!(device.errors().take_uncaptured_errors(), (vec![], 0));
}

// DEV-174
#[cfg(any(feature = "fault-injection", feature = "artifact-inspection"))]
#[test]
fn hooks_are_not_copied() {
    let (mut inner, _, _) = Counted::new(Some(alloc_failed()));
    inner.hooks = true;
    let device = __backend_scoped(Box::new(inner));
    let scopes = open_all(device.errors());

    #[cfg(feature = "fault-injection")]
    {
        use fandhe_silicon_core::error::DeviceLostReason;
        let hooks = device.fault_hooks().expect("fault hooks");
        assert!(
            hooks
                .simulate_device_lost(DeviceLostReason::Unknown)
                .is_err()
        );
        assert!(hooks.arm_gate().is_err());
        assert!(hooks.open_gate().is_err());
        assert!(hooks.simulate_runtime_error("d".into()).is_err());
        assert!(hooks.simulate_validation_report("d".into()).is_err());
    }
    #[cfg(feature = "artifact-inspection")]
    {
        use fandhe_silicon_core::execution::MslMathMode;
        let path = std::path::Path::new("unused");
        let hooks = device.artifact_hooks().expect("artifact hooks");
        assert!(
            hooks
                .compile_and_write_binary_archive("s", "e", MslMathMode::Safe, path)
                .is_err()
        );
        assert!(
            hooks
                .create_pipeline_from_archive_path("s", "e", MslMathMode::Safe, path, false)
                .is_err()
        );
        assert!(
            hooks
                .create_pipeline_checked_from_metallib(path, "e", &[])
                .is_err()
        );
        assert!(
            hooks
                .create_pipeline_checked_from_archive_path(
                    "s",
                    "e",
                    MslMathMode::Safe,
                    path,
                    false,
                    &[]
                )
                .is_err()
        );
    }

    assert_eq!(pop_all(scopes), [None, None, None]);
    assert_eq!(device.errors().take_uncaptured_errors(), (vec![], 0));
}

/// 値を 1 件置いた device と、呼び出し順の記録を返す。関数は呼ばれたら `"callback"` を積む。
fn device_with_pending(fail: bool) -> (Box<dyn Device>, Log) {
    let (inner, ops, _) = Counted::new(fail.then(alloc_failed));
    let device = __backend_scoped(Box::new(inner));
    log_callback(&ops);
    device
        .errors()
        .set_uncaptured_error_callback(Box::new(|_| push_log("callback")));
    leave_pending(&*device);
    assert!(ops.borrow().is_empty());
    (device, ops)
}

// DEV-173
#[test]
fn pending_values_are_delivered_at_the_entry() {
    let entries: Vec<Failable> = failable();
    for (name, call) in &entries {
        let (device, ops) = device_with_pending(false);
        let _ = call(&*device);
        assert_eq!(*ops.borrow(), vec!["callback", *name], "first {name}");
        ops.borrow_mut().clear();
        let _ = call(&*device);
        assert_eq!(*ops.borrow(), vec![*name], "second {name}");
    }
    for (name, call) in others() {
        let (device, ops) = device_with_pending(false);
        call(&*device);
        if matches!(name, "poll" | "poll_ex") {
            assert_eq!(*ops.borrow(), vec!["callback", name], "first {name}");
            ops.borrow_mut().clear();
            call(&*device);
            assert_eq!(*ops.borrow(), vec![name], "second {name}");
        } else {
            assert_eq!(*ops.borrow(), vec![name], "other {name}");
        }
    }
}

// DEV-173
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_callback_can_call_the_same_device() {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for (name, call) in failable() {
            let (inner, ops, _) = Counted::new(None);
            log_callback(&ops);
            let device: &'static dyn Device = Box::leak(__backend_scoped(Box::new(inner)));
            TARGET.with(|t| t.set(Some(device)));
            device.errors().set_uncaptured_error_callback(Box::new(|_| {
                push_log("callback");
                let target = TARGET.with(Cell::get).expect("target");
                let _ = target.memory().allocate(1, BufferUsage::STORAGE);
            }));
            leave_pending(device);
            let _ = call(device);
            assert_eq!(
                *ops.borrow(),
                vec!["callback", "allocate", name],
                "re-entered from {name}"
            );
        }
        tx.send(()).unwrap();
    });
    assert!(rx.recv_timeout(std::time::Duration::from_secs(30)).is_ok());
}

// DEV-173
#[test]
fn a_panicking_callback_does_not_reach_the_inner_device() {
    for use_poll in [false, true] {
        let (inner, ops, _) = Counted::new(None);
        let device = __backend_scoped(Box::new(inner));
        PANICS.with(|p| p.set(true));
        device.errors().set_uncaptured_error_callback(Box::new(|_| {
            if PANICS.with(|p| p.replace(false)) {
                panic!("callback panic");
            }
        }));
        leave_pending(&*device);
        let result = catch_unwind(AssertUnwindSafe(|| {
            if use_poll {
                let _ = device.queue().poll(token());
            } else {
                let _ = device.memory().allocate(1, BufferUsage::STORAGE);
            }
        }));
        assert!(
            result.is_err(),
            "panic reaches the caller (poll: {use_poll})"
        );
        assert!(
            ops.borrow().is_empty(),
            "inner untouched (poll: {use_poll})"
        );
        assert!(device.memory().allocate(1, BufferUsage::STORAGE).is_ok());
        assert_eq!(*ops.borrow(), vec!["allocate"]);
    }
}
