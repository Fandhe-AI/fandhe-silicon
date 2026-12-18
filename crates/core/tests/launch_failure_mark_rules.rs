//! 失敗した起動の印の付け方・伝わり方・消し方の試験（TASK-1576）。
//!
//! 公開のパスだけを使い、期待はリテラルで書く。

use fandhe_silicon_core::error::{CompletionStateEx, ContractError};
use fandhe_silicon_core::launch_failure_mark::LaunchFailureMarks;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};

const LEN: u64 = 64;

fn buffer(device_id: u64, id: u64) -> BufferHandle {
    BufferHandle::__backend_new(0, id, device_id, LEN, BufferUsage::STORAGE)
}

/// 読み取りだけの入力のバッファ（`STORAGE` を持たない）。
fn read_only_buffer(device_id: u64, id: u64) -> BufferHandle {
    BufferHandle::__backend_new(0, id, device_id, LEN, BufferUsage::UNIFORM)
}

fn full_upload(marks: &mut LaunchFailureMarks, target: &BufferHandle) {
    marks.on_upload(target, 0, 64, LEN);
}

fn stopped(op: &'static str) -> Result<(), ContractError> {
    Err(ContractError::PropagatedFailure { op })
}

// ERR-83
#[test]
fn failed_launch_blocks_successor_and_rewrite_unblocks_it() {
    let input = read_only_buffer(1, 1);
    let output = buffer(1, 2);
    let scratch = buffer(1, 3);
    let other = buffer(1, 4);
    let mut marks = LaunchFailureMarks::new();

    marks.observe(CompletionStateEx::RuntimeError, [&input, &output]);
    assert_eq!(
        marks.check_launch("successor", [&output, &scratch, &other]),
        stopped("successor")
    );
    full_upload(&mut marks, &output);
    assert_eq!(
        marks.check_launch("successor", [&output, &scratch, &other]),
        Ok(())
    );
}

// ERR-83
#[test]
fn stopped_launch_propagates_to_all_its_bindings() {
    let input = read_only_buffer(1, 1);
    let output = buffer(1, 2);
    let scratch = buffer(1, 3);
    let other = buffer(1, 4);
    let mut marks = LaunchFailureMarks::new();

    marks.observe(CompletionStateEx::RuntimeError, [&input, &output]);
    assert_eq!(
        marks.check_launch("first", [&output, &scratch, &other]),
        stopped("first")
    );
    assert_eq!(
        marks.check_launch("only-scratch", [&scratch]),
        stopped("only-scratch")
    );
    assert_eq!(
        marks.check_launch("only-other", [&other]),
        stopped("only-other")
    );

    full_upload(&mut marks, &output);
    assert_eq!(marks.check_launch("only-scratch", [&scratch]), Ok(()));
    assert_eq!(marks.check_launch("only-other", [&other]), Ok(()));
}

// ERR-83
#[test]
fn input_of_failed_launch_keeps_its_own_mark() {
    let input = read_only_buffer(1, 1);
    let output = buffer(1, 2);
    let scratch = buffer(1, 3);
    let mut marks = LaunchFailureMarks::new();

    marks.observe(CompletionStateEx::RuntimeError, [&input, &output]);
    assert_eq!(
        marks.check_launch("with-input", [&output, &scratch, &input]),
        stopped("with-input")
    );

    full_upload(&mut marks, &output);
    assert_eq!(
        marks.check_launch("with-input", [&output, &scratch, &input]),
        stopped("with-input")
    );

    full_upload(&mut marks, &input);
    assert_eq!(
        marks.check_launch("with-input", [&output, &scratch, &input]),
        Ok(())
    );
}

// ERR-83
#[test]
fn partial_upload_does_not_clear() {
    let target = buffer(1, 1);
    let mut marks = LaunchFailureMarks::new();
    marks.observe(CompletionStateEx::RuntimeError, [&target]);

    marks.on_upload(&target, 8, 64, LEN);
    assert_eq!(marks.check_launch("offset", [&target]), stopped("offset"));
    marks.on_upload(&target, 0, 32, LEN);
    assert_eq!(marks.check_launch("short", [&target]), stopped("short"));
    marks.on_upload(&target, 0, 128, LEN);
    assert_eq!(marks.check_launch("long", [&target]), stopped("long"));

    marks.on_upload(&target, 0, 64, LEN);
    assert_eq!(marks.check_launch("full", [&target]), Ok(()));
}

// ERR-83
#[test]
fn only_runtime_error_marks() {
    let states = [
        CompletionStateEx::Complete,
        CompletionStateEx::Pending,
        CompletionStateEx::Lost,
        CompletionStateEx::Unknown,
    ];
    for state in states {
        let target = buffer(1, 1);
        let mut marks = LaunchFailureMarks::new();
        marks.observe(state, [&target]);
        assert_eq!(marks.check_launch("after-state", [&target]), Ok(()));
    }
}

// ERR-83
#[test]
fn submission_with_one_marked_launch_is_stopped_whole() {
    let marked = buffer(1, 1);
    let second = buffer(1, 2);
    let third = buffer(1, 3);
    let mut marks = LaunchFailureMarks::new();
    marks.observe(CompletionStateEx::RuntimeError, [&marked]);

    let launches: [&[&BufferHandle]; 3] = [&[&marked], &[&second], &[&third]];
    assert_eq!(
        marks.check_submission("submit", &launches),
        stopped("submit")
    );
    assert_eq!(marks.check_launch("later", [&second]), stopped("later"));
    assert_eq!(marks.check_launch("later", [&third]), stopped("later"));
}

// ERR-83
#[test]
fn free_clears_and_forgets() {
    let root = buffer(1, 1);
    let scratch = buffer(1, 2);
    let other = buffer(1, 3);
    let mut marks = LaunchFailureMarks::new();
    marks.observe(CompletionStateEx::RuntimeError, [&root]);
    assert_eq!(
        marks.check_launch("propagate", [&root, &scratch, &other]),
        stopped("propagate")
    );

    marks.on_free(&root);
    assert_eq!(marks.check_launch("after-free", [&scratch, &other]), Ok(()));
}

// ERR-83
#[test]
fn handles_of_other_devices_are_distinct() {
    let first_device = buffer(1, 7);
    let second_device = buffer(2, 7);
    let mut marks = LaunchFailureMarks::new();
    marks.observe(CompletionStateEx::RuntimeError, [&first_device]);

    assert_eq!(marks.check_launch("other-device", [&second_device]), Ok(()));
    assert_eq!(
        marks.check_launch("same-device", [&first_device]),
        stopped("same-device")
    );
}
