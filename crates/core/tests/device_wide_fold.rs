//! `fold_device_poll`・`fold_instance_poll`・`wait_each` の分岐を公開 API だけで確かめる試験（TASK-1879 のポインタ）。

use fandhe_silicon_core::error::CompletionStateEx as S;
use fandhe_silicon_core::execution::{fold_device_poll, fold_instance_poll};

const ORDER: [S; 5] = [
    S::Pending,
    S::Lost,
    S::Unknown,
    S::RuntimeError,
    S::Complete,
];

#[test]
fn empty_input_is_complete() {
    assert_eq!(fold_device_poll([]), S::Complete);
    assert_eq!(fold_instance_poll([]), S::Complete);
}

#[test]
fn rank_order_holds_for_every_pair() {
    for (i, a) in ORDER.iter().enumerate() {
        for (j, b) in ORDER.iter().enumerate() {
            let want = ORDER[i.min(j)];
            assert_eq!(fold_device_poll([*a, *b]), want, "{a:?} と {b:?}");
            assert_eq!(fold_instance_poll([*b, *a]), want, "{b:?} と {a:?}");
        }
    }
}

#[test]
fn single_values_are_returned_as_is() {
    for s in ORDER {
        assert_eq!(fold_device_poll([s]), s);
    }
}

#[test]
fn pending_wins_anywhere_in_the_list() {
    assert_eq!(
        fold_device_poll([S::Lost, S::Complete, S::Pending, S::Unknown]),
        S::Pending
    );
}

#[cfg(feature = "native-blocking-wait")]
mod wait {
    use fandhe_silicon_core::error::ContractError;
    use fandhe_silicon_core::execution::wait_each;
    use std::time::Duration;

    #[test]
    fn empty_slice_is_ok_without_calling_wait() {
        let mut calls = 0;
        let r = wait_each::<u8>(&[], None, |_, _| {
            calls += 1;
            Ok(())
        });
        assert_eq!(r, Ok(()));
        assert_eq!(calls, 0);
    }

    #[test]
    fn device_lost_short_circuits() {
        let mut calls = 0;
        let r = wait_each(&[1, 2, 3], None, |i, _| {
            calls += 1;
            if *i == 2 {
                Err(ContractError::DeviceLost { generation: 7 })
            } else {
                Ok(())
            }
        });
        assert_eq!(r, Err(ContractError::DeviceLost { generation: 7 }));
        assert_eq!(calls, 2);
    }

    #[test]
    fn device_lost_wins_over_earlier_non_fatal_error() {
        let r = wait_each(&[1, 2], None, |i, _| {
            if *i == 1 {
                Err(ContractError::DeviceMismatch)
            } else {
                Err(ContractError::DeviceLost { generation: 1 })
            }
        });
        assert_eq!(r, Err(ContractError::DeviceLost { generation: 1 }));
    }

    #[test]
    fn first_non_fatal_error_is_kept_and_rest_still_run() {
        let mut calls = 0;
        let r = wait_each(&[1, 2, 3, 4], None, |i, _| {
            calls += 1;
            match *i {
                2 => Err(ContractError::DeviceMismatch),
                3 => Err(ContractError::InvalidArgument("later".into())),
                _ => Ok(()),
            }
        });
        assert_eq!(r, Err(ContractError::DeviceMismatch));
        assert_eq!(calls, 4);
    }

    #[test]
    fn none_timeout_is_passed_as_none() {
        let r = wait_each(&[1, 2], None, |_, rem| {
            assert_eq!(rem, None);
            Ok(())
        });
        assert_eq!(r, Ok(()));
    }

    #[test]
    fn remaining_shrinks_and_saturates_at_zero() {
        let mut seen = Vec::new();
        let r = wait_each(&[1, 2, 3], Some(Duration::from_millis(30)), |_, rem| {
            seen.push(rem.expect("Some"));
            std::thread::sleep(Duration::from_millis(40));
            Ok(())
        });
        assert_eq!(r, Ok(()));
        assert!(seen[0] <= Duration::from_millis(30));
        assert_eq!(seen[1], Duration::ZERO);
        assert_eq!(seen[2], Duration::ZERO);
    }

    #[test]
    fn zero_timeout_passes_zero() {
        let r = wait_each(&[1], Some(Duration::ZERO), |_, rem| {
            assert_eq!(rem, Some(Duration::ZERO));
            Ok(())
        });
        assert_eq!(r, Ok(()));
    }
}
