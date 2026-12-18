//! 試験用の device と故障の差し込みから得た完了の値・世代で、失敗した起動の印を確かめる試験（TASK-1576）。
//!
//! 公開のパスだけを使い、完了の値は `poll_ex_with` の戻り値をそのまま表へ渡す。

use std::cell::Cell;

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::{CompletionStateEx, ContractError, DeviceLostReason};
use fandhe_silicon_core::fault::FaultHooks;
use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};
use fandhe_silicon_core::fault::stub::FaultStub;
use fandhe_silicon_core::launch_failure_mark::{LaunchFailureMarks, admit_launch};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::stub_device::StubDevice;

const LEN: u64 = 64;

fn device() -> StubDevice {
    StubDevice::new(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    })
}

fn script_runtime_error() -> FaultScript {
    FaultScript::RuntimeError {
        backend: BackendKind::Vulkan,
        detail: "synthetic".to_string(),
    }
}

fn alloc(d: &StubDevice) -> BufferHandle {
    d.memory()
        .allocate(LEN, BufferUsage::STORAGE)
        .expect("allocate")
}

/// 1 回投入し、包みの `poll_ex_with` が返す完了の値を得る。
fn complete(d: &FaultInjecting<StubDevice>) -> CompletionStateEx {
    let q = d.inner().queue();
    let token = q.submit(q.create_encoder(), &[]).expect("submit");
    d.poll_ex_with(|s| s.queue().poll_ex(token))
}

// ERR-83
#[test]
fn runtime_error_script_marks_bindings_and_full_rewrite_clears() {
    let d = FaultInjecting::new(device(), script_runtime_error());
    let (i, x, w, y) = (
        alloc(d.inner()),
        alloc(d.inner()),
        alloc(d.inner()),
        alloc(d.inner()),
    );
    let state = complete(&d);
    assert_eq!(state, CompletionStateEx::RuntimeError);
    let mut marks = LaunchFailureMarks::new();
    marks.observe(state, [&i, &x]);

    let stopped = Err(ContractError::PropagatedFailure { op: "successor" });
    assert_eq!(marks.check_launch("successor", [&x, &w, &y]), stopped);
    assert_eq!(marks.check_launch("successor", [&w]), stopped);

    d.inner()
        .memory()
        .upload(&x, 0, &[0u8; LEN as usize])
        .expect("upload");
    marks.on_upload(&x, 0, LEN as usize, LEN);
    assert_eq!(marks.check_launch("successor", [&x, &w, &y]), Ok(()));
    assert_eq!(marks.check_launch("successor", [&i]), stopped);

    // i を含む起動で、i から w・y へ印を伝える（x からの印は上の書き換えで消えている）。
    assert_eq!(marks.check_launch("successor", [&i, &w, &y]), stopped);
    assert_eq!(marks.check_launch("successor", [&w, &y]), stopped);

    // 根の印のある i を解放すると、i から伝わった印の w・y も表から除かれる。
    marks.on_free(&i);
    d.inner().memory().free(i);
    assert_eq!(marks.check_launch("successor", [&w, &y]), Ok(()));
}

// ERR-83
#[test]
fn completion_unknown_script_does_not_mark() {
    let d = FaultInjecting::new(device(), FaultScript::CompletionUnknown);
    let b = alloc(d.inner());
    let state = complete(&d);
    assert_eq!(state, CompletionStateEx::Unknown);
    let mut marks = LaunchFailureMarks::new();
    marks.observe(state, [&b]);
    assert_eq!(marks.check_launch("successor", [&b]), Ok(()));
}

// ERR-83
#[test]
fn pass_through_script_does_not_mark() {
    let d = FaultInjecting::new(device(), FaultScript::PassThrough);
    let b = alloc(d.inner());
    let state = complete(&d);
    assert_eq!(state, CompletionStateEx::Complete);
    let mut marks = LaunchFailureMarks::new();
    marks.observe(state, [&b]);
    assert_eq!(marks.check_launch("successor", [&b]), Ok(()));
}

// ERR-83
#[test]
fn marks_are_not_shared_across_devices() {
    let d1 = FaultInjecting::new(device(), script_runtime_error());
    let d2 = device();
    let a = alloc(d1.inner());
    let b = alloc(&d2);
    assert_eq!(a.__backend_id(), b.__backend_id());
    assert_ne!(a.__backend_device_id(), b.__backend_device_id());
    let mut marks = LaunchFailureMarks::new();
    marks.observe(complete(&d1), [&a]);
    assert_eq!(marks.check_launch("successor", [&b]), Ok(()));
    assert_eq!(
        marks.check_launch("successor", [&a]),
        Err(ContractError::PropagatedFailure { op: "successor" })
    );
}

// ERR-84
#[test]
fn simulated_loss_returns_device_lost_before_marks() {
    let stub = FaultStub::new();
    stub.simulate_device_lost(DeviceLostReason::Destroyed)
        .expect("simulate");
    assert!(stub.is_lost());

    let d = FaultInjecting::new(device(), script_runtime_error());
    let b = alloc(d.inner());
    let mut marks = LaunchFailureMarks::new();
    marks.observe(complete(&d), [&b]);

    let generation = d.inner().generation();
    let lost = stub.is_lost().then_some(generation);
    let calls = Cell::new(0u32);
    let result = admit_launch(
        lost,
        || {
            calls.set(calls.get() + 1);
            Ok(())
        },
        &mut marks,
        "successor",
        [&b],
    );
    assert_eq!(result, Err(ContractError::DeviceLost { generation }));
    assert_eq!(calls.get(), 0);

    let after = admit_launch(None, || Ok(()), &mut marks, "successor", [&b]);
    assert_eq!(
        after,
        Err(ContractError::PropagatedFailure { op: "successor" })
    );
}
