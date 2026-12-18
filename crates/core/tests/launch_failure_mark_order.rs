//! ロストと起動の前の検査と印の順の試験（TASK-1576）。
//!
//! 公開のパスだけを使い、期待はリテラルで書く。

use std::cell::Cell;

use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, FeatureId};
use fandhe_silicon_core::error::{CompletionStateEx, ContractError, FailureClass};
use fandhe_silicon_core::launch_failure_mark::{
    LaunchFailureMarks, admit_launch, admit_submission,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};

const LEN: u64 = 64;

fn buffer(device_id: u64, id: u64) -> BufferHandle {
    BufferHandle::__backend_new(0, id, device_id, LEN, BufferUsage::STORAGE)
}

fn stopped(op: &'static str) -> Result<(), ContractError> {
    Err(ContractError::PropagatedFailure { op })
}

fn invalid_argument() -> ContractError {
    ContractError::InvalidArgument("bad".into())
}

fn capacity_exceeded() -> ContractError {
    ContractError::CapacityExceeded {
        op: "dispatch",
        backend: BackendKind::Cuda,
        capacity: 4,
    }
}

fn capability_insufficient() -> ContractError {
    ContractError::CapabilityInsufficient {
        feature: FeatureId("f"),
        required: CapabilityLevel::S3,
        actual: CapabilityLevel::S0,
    }
}

/// 検査の結果の 3 通り（失敗 2 種と成功）。
fn check_results() -> [Result<(), ContractError>; 3] {
    [Err(invalid_argument()), Err(capacity_exceeded()), Ok(())]
}

// ERR-84
#[test]
fn lost_returns_the_same_failure_for_every_call() {
    let lost = Err(ContractError::DeviceLost { generation: 7 });
    let calls = Cell::new(0u32);

    for with_mark in [true, false] {
        for result in check_results() {
            let marked = buffer(1, 1);
            let clean = buffer(1, 2);
            let mut marks = LaunchFailureMarks::new();
            if with_mark {
                marks.observe(CompletionStateEx::RuntimeError, [&marked]);
            }
            let got = admit_launch(
                Some(7),
                || {
                    calls.set(calls.get() + 1);
                    result
                },
                &mut marks,
                "dispatch",
                [&marked, &clean],
            );
            assert_eq!(got, lost);
            if with_mark {
                assert_eq!(marks.check_launch("after", [&clean]), Ok(()));
            }
        }
    }
    for with_mark in [true, false] {
        for result in check_results() {
            let marked = buffer(1, 1);
            let clean = buffer(1, 2);
            let mut marks = LaunchFailureMarks::new();
            if with_mark {
                marks.observe(CompletionStateEx::RuntimeError, [&marked]);
            }
            let got = admit_submission(
                Some(7),
                || {
                    calls.set(calls.get() + 1);
                    result
                },
                &mut marks,
                "submit",
                &[&[&marked], &[&clean]],
            );
            assert_eq!(got, lost);
            if with_mark {
                assert_eq!(marks.check_launch("after", [&clean]), Ok(()));
            }
        }
    }
    assert_eq!(calls.get(), 0);
}

// ERR-84
#[test]
fn pre_launch_check_failure_keeps_the_table() {
    let a = buffer(1, 1);
    let b = buffer(1, 2);
    let mut marks = LaunchFailureMarks::new();
    marks.observe(CompletionStateEx::RuntimeError, [&a]);

    let got = admit_launch(
        None,
        || Err(invalid_argument()),
        &mut marks,
        "dispatch",
        [&a, &b],
    );
    assert_eq!(got, Err(ContractError::InvalidArgument("bad".into())));
    assert_eq!(marks.check_launch("only-b", [&b]), Ok(()));
    assert_eq!(marks.check_launch("only-a", [&a]), stopped("only-a"));
}

// ERR-84
#[test]
fn pre_launch_check_failure_is_a_different_class() {
    let cases = [
        (invalid_argument(), FailureClass::Runtime),
        (capacity_exceeded(), FailureClass::Runtime),
        (capability_insufficient(), FailureClass::Capability),
    ];
    let lost_class = ContractError::DeviceLost { generation: 7 }.failure_class();
    assert_eq!(lost_class, FailureClass::DeviceLost);

    for (error, class) in cases {
        let clean = buffer(1, 1);
        let mut marks = LaunchFailureMarks::new();
        assert_eq!(error.failure_class(), class);
        assert_ne!(error.failure_class(), lost_class);

        let got = admit_launch(
            None,
            || Err(error.clone()),
            &mut marks,
            "dispatch",
            [&clean],
        );
        assert_eq!(got, Err(error));
        assert_eq!(
            admit_launch(None, || Ok(()), &mut marks, "dispatch", [&clean]),
            Ok(())
        );
    }
}

// ERR-84
#[test]
fn marks_are_checked_last() {
    let marked = buffer(1, 1);
    let clean = buffer(1, 2);
    let mut marks = LaunchFailureMarks::new();
    marks.observe(CompletionStateEx::RuntimeError, [&marked]);

    let calls = Cell::new(0u32);
    let got = admit_launch(
        None,
        || {
            calls.set(calls.get() + 1);
            Ok(())
        },
        &mut marks,
        "dispatch",
        [&marked],
    );
    assert_eq!(got, stopped("dispatch"));
    assert_eq!(got.unwrap_err().failure_class(), FailureClass::Runtime);
    assert_eq!(calls.get(), 1);

    let got = admit_launch(
        None,
        || Err(invalid_argument()),
        &mut marks,
        "dispatch",
        [&marked],
    );
    assert_eq!(got, Err(ContractError::InvalidArgument("bad".into())));
    let got = admit_launch(Some(7), || Ok(()), &mut marks, "dispatch", [&marked]);
    assert_eq!(got, Err(ContractError::DeviceLost { generation: 7 }));

    let launches: [&[&BufferHandle]; 2] = [&[&clean], &[&marked]];
    let got = admit_submission(None, || Ok(()), &mut marks, "submit", &launches);
    assert_eq!(got, stopped("submit"));
    let got = admit_submission(
        None,
        || Err(invalid_argument()),
        &mut marks,
        "submit",
        &launches,
    );
    assert_eq!(got, Err(ContractError::InvalidArgument("bad".into())));
    let got = admit_submission(Some(7), || Ok(()), &mut marks, "submit", &launches);
    assert_eq!(got, Err(ContractError::DeviceLost { generation: 7 }));
}

// ERR-83
#[test]
fn propagated_failure_fields_and_text() {
    let marked = BufferHandle::__backend_new(0, 4242, 31, 9876, BufferUsage::STORAGE);
    let mut marks = LaunchFailureMarks::new();
    marks.observe(CompletionStateEx::RuntimeError, [&marked]);

    let error = admit_launch(None, || Ok(()), &mut marks, "dispatch", [&marked]).unwrap_err();
    let text = error.to_string();
    let ContractError::PropagatedFailure { op } = error else {
        panic!("expected PropagatedFailure");
    };
    assert_eq!(op, "dispatch");
    assert_eq!(text, "skipped after a failed launch: dispatch");
    assert!(text.starts_with("skipped after a failed launch: "));
    assert!(!text.contains("4242"));
    assert!(!text.contains("9876"));
}
