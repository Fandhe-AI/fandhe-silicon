//! `fold_device_poll`・`fold_instance_poll`・`wait_each` の規則を公開 API だけで確かめる試験（TASK-1879）。

use fandhe_silicon_core::error::CompletionStateEx as S;
use fandhe_silicon_core::execution::{fold_device_poll, fold_instance_poll};

/// 列と、並びを逆にした列の両方で `expected` になることを確かめる。
fn check_both_orders(states: &[S], expected: S) {
    assert_eq!(fold_device_poll(states.iter().copied()), expected);
    assert_eq!(fold_device_poll(states.iter().rev().copied()), expected);
}

// CMD-175
#[test]
fn fold_device_empty_is_complete() {
    assert_eq!(fold_device_poll([]), S::Complete);
}

// CMD-175
#[test]
fn fold_device_all_complete_is_complete() {
    check_both_orders(&[S::Complete, S::Complete, S::Complete], S::Complete);
}

// CMD-175
#[test]
fn fold_device_pending_beats_lost() {
    check_both_orders(&[S::Pending, S::Lost], S::Pending);
}

// CMD-175
#[test]
fn fold_device_lost_beats_unknown_and_runtime_error() {
    check_both_orders(&[S::Lost, S::Unknown, S::RuntimeError], S::Lost);
}

// CMD-175
#[test]
fn fold_device_unknown_beats_runtime_error() {
    check_both_orders(&[S::Unknown, S::RuntimeError], S::Unknown);
}

// CMD-175
#[test]
fn fold_device_runtime_error_beats_complete() {
    check_both_orders(&[S::RuntimeError, S::Complete], S::RuntimeError);
}

// CMD-175
#[test]
fn fold_instance_empty_is_complete() {
    assert_eq!(fold_instance_poll([]), S::Complete);
}

// CMD-175
#[test]
fn fold_instance_follows_the_same_order_as_fold_device() {
    let per_device: [&[S]; 4] = [
        &[S::Pending, S::Lost],
        &[S::Lost, S::Unknown, S::RuntimeError],
        &[S::Unknown, S::RuntimeError],
        &[S::RuntimeError, S::Complete],
    ];
    let values: Vec<S> = per_device
        .iter()
        .map(|states| fold_device_poll(states.iter().copied()))
        .collect();
    assert_eq!(values, [S::Pending, S::Lost, S::Unknown, S::RuntimeError]);
    for start in 0..values.len() {
        let tail = &values[start..];
        let expected = tail[0];
        assert_eq!(fold_instance_poll(tail.iter().copied()), expected);
        assert_eq!(fold_instance_poll(tail.iter().rev().copied()), expected);
        assert_eq!(
            fold_instance_poll(tail.iter().copied()),
            fold_device_poll(tail.iter().copied())
        );
    }
}

#[cfg(feature = "native-blocking-wait")]
mod wait {
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::error::ContractError;
    use fandhe_silicon_core::execution::wait_each;
    use std::time::Duration;

    /// 各要素に対する呼び出しを記録し、`fail` が返す失敗を返す。
    fn run(
        items: &[u32],
        timeout: Option<Duration>,
        fail: impl Fn(u32) -> Option<ContractError>,
    ) -> (Result<(), ContractError>, Vec<u32>, Vec<Option<Duration>>) {
        let mut seen = Vec::new();
        let mut remainings = Vec::new();
        let result = wait_each(items, timeout, |item, remaining| {
            seen.push(*item);
            remainings.push(remaining);
            fail(*item).map_or(Ok(()), Err)
        });
        (result, seen, remainings)
    }

    // CMD-175
    #[test]
    fn wait_each_all_ok_calls_each_once_in_order() {
        let (result, seen, _) = run(&[1, 2, 3], None, |_| None);
        assert_eq!(result, Ok(()));
        assert_eq!(seen, [1, 2, 3]);
    }

    // CMD-139
    #[test]
    fn wait_each_timeout_returns_at_once() {
        let (result, seen, _) = run(&[1, 2, 3], None, |i| {
            (i == 2).then_some(ContractError::Timeout)
        });
        assert_eq!(result, Err(ContractError::Timeout));
        assert_eq!(seen, [1, 2]);
    }

    // CMD-175
    #[test]
    fn wait_each_device_lost_returns_at_once() {
        let (result, seen, _) = run(&[1, 2, 3], None, |i| {
            (i == 2).then_some(ContractError::DeviceLost { generation: 3 })
        });
        assert_eq!(result, Err(ContractError::DeviceLost { generation: 3 }));
        assert_eq!(seen, [1, 2]);
    }

    // CMD-175
    #[test]
    fn wait_each_other_failures_keep_the_first_and_continue() {
        let (result, seen, _) = run(&[1, 2, 3], None, |i| match i {
            1 => Some(ContractError::InvalidArgument("first".to_string())),
            3 => Some(ContractError::BackendFailure {
                op: "wait",
                backend: BackendKind::Metal,
                detail: "later".to_string(),
            }),
            _ => None,
        });
        assert_eq!(
            result,
            Err(ContractError::InvalidArgument("first".to_string()))
        );
        assert_eq!(seen, [1, 2, 3]);
    }

    // CMD-175
    #[test]
    fn wait_each_immediate_failure_after_ordinary_failure_wins_and_stops() {
        let (result, seen, _) = run(&[1, 2, 3, 4], None, |i| match i {
            1 => Some(ContractError::InvalidArgument("first".to_string())),
            2 => Some(ContractError::Timeout),
            _ => None,
        });
        assert_eq!(result, Err(ContractError::Timeout));
        assert_eq!(seen, [1, 2]);

        let (result, seen, _) = run(&[1, 2, 3, 4], None, |i| match i {
            1 => Some(ContractError::InvalidArgument("first".to_string())),
            2 => Some(ContractError::DeviceLost { generation: 5 }),
            _ => None,
        });
        assert_eq!(result, Err(ContractError::DeviceLost { generation: 5 }));
        assert_eq!(seen, [1, 2]);
    }

    // CMD-175
    #[test]
    fn wait_each_none_timeout_passes_none() {
        let (_, _, remainings) = run(&[1, 2, 3], None, |_| None);
        assert_eq!(remainings, [None, None, None]);
    }

    // CMD-175
    #[test]
    fn wait_each_zero_timeout_passes_zero() {
        let (_, _, remainings) = run(&[1, 2, 3], Some(Duration::ZERO), |_| None);
        assert_eq!(remainings, [Some(Duration::ZERO); 3]);
    }

    // CMD-175
    #[test]
    fn wait_each_remaining_never_exceeds_the_timeout_and_never_grows() {
        let d = Duration::from_secs(3600);
        let (_, _, remainings) = run(&[1, 2, 3, 4], Some(d), |_| None);
        assert_eq!(remainings.len(), 4);
        let values: Vec<Duration> = remainings
            .iter()
            .map(|r| r.expect("a timeout was given"))
            .collect();
        assert!(values.iter().all(|v| *v <= d));
        assert!(values.windows(2).all(|w| w[1] <= w[0]));
    }

    // CMD-175
    #[test]
    fn wait_each_empty_is_ok_and_calls_nothing() {
        let mut calls = 0;
        let result = wait_each::<u32>(&[], None, |_, _| {
            calls += 1;
            Ok(())
        });
        assert_eq!(result, Ok(()));
        assert_eq!(calls, 0);
    }
}
