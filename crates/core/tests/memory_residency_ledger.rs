//! 常駐の集合の帳簿の規則を、別の crate から確かめる（TASK-1824 のポインタ）。GPU には触れない。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{ResidencyChange, ResidencyLedger};

const CAPACITY: u32 = 32;

fn change(added: &[u64], removed: &[u64]) -> ResidencyChange {
    ResidencyChange {
        added: added.to_vec(),
        removed: removed.to_vec(),
    }
}

/// 空でない帳簿。集合 1 つに、資源 1（100 バイト）と資源 2（50 バイト）が確定している。
fn filled() -> (ResidencyLedger, u64) {
    let mut ledger = ResidencyLedger::new();
    let set = ledger.create_set().unwrap();
    assert_eq!(set, 1);
    ledger.add(set, 1, 100).unwrap();
    ledger.add(set, 2, 50).unwrap();
    assert_eq!(ledger.commit(set), Ok(change(&[1, 2], &[])));
    (ledger, set)
}

fn attach(ledger: &ResidencyLedger, sets: &[u64]) -> Result<Vec<u64>, ContractError> {
    ledger.attach("submit", BackendKind::Metal, CAPACITY, sets)
}

fn is_invalid<T: std::fmt::Debug>(result: Result<T, ContractError>) -> bool {
    matches!(result, Err(ContractError::InvalidArgument(_)))
}

#[test]
fn a_change_is_held_until_the_commit() {
    let (mut ledger, set) = filled();
    ledger.remove(set, 1).unwrap();
    ledger.add(set, 3, 7).unwrap();
    assert_eq!(ledger.committed_bytes(), Ok(150));
    assert_eq!(ledger.commit(set), Ok(change(&[3], &[1])));
    assert_eq!(ledger.committed_bytes(), Ok(57));
    assert_eq!(ledger.commit(set), Ok(change(&[], &[])));
}

#[test]
fn a_repeated_add_and_a_missing_remove_change_nothing() {
    let (mut ledger, set) = filled();
    ledger.add(set, 1, 100).unwrap();
    ledger.remove(set, 9).unwrap();
    assert_eq!(ledger.commit(set), Ok(change(&[], &[])));
    assert_eq!(ledger.committed_bytes(), Ok(150));
}

#[test]
fn the_last_change_before_the_commit_wins() {
    let (mut ledger, set) = filled();
    ledger.add(set, 3, 7).unwrap();
    ledger.remove(set, 3).unwrap();
    ledger.remove(set, 1).unwrap();
    ledger.add(set, 1, 100).unwrap();
    assert_eq!(ledger.commit(set), Ok(change(&[], &[])));
}

#[test]
fn a_resource_in_two_sets_is_counted_once() {
    let (mut ledger, _) = filled();
    let other = ledger.create_set().unwrap();
    ledger.add(other, 1, 100).unwrap();
    ledger.add(other, 3, 7).unwrap();
    assert_eq!(ledger.commit(other), Ok(change(&[1, 3], &[])));
    assert_eq!(ledger.committed_bytes(), Ok(157));
}

#[test]
fn a_size_that_does_not_match_is_rejected() {
    let (mut ledger, set) = filled();
    assert!(is_invalid(ledger.add(set, 1, 101)));
    // 確定した中身に残る間は、外す変更を保留しても前の大きさを覚えている。
    ledger.remove(set, 1).unwrap();
    assert!(is_invalid(ledger.add(set, 1, 101)));
    // どの集合にも入っていない資源の大きさは残らない。
    ledger.commit(set).unwrap();
    assert_eq!(ledger.add(set, 1, 101), Ok(()));
    // 保留にだけ入れていた資源は、外した時点で大きさを忘れる。
    ledger.add(set, 3, 7).unwrap();
    ledger.remove(set, 3).unwrap();
    assert_eq!(ledger.add(set, 3, 8), Ok(()));
}

#[test]
fn a_size_is_kept_while_another_set_holds_the_resource() {
    // 片方の集合から外す変更を確定しても、集合ごと解放しても、もう片方が持つ資源の大きさは残る。
    for (release, total) in [(false, 150), (true, 100)] {
        let (mut ledger, first) = filled();
        let second = ledger.create_set().unwrap();
        assert!(is_invalid(ledger.add(second, 1, 101)));
        ledger.add(second, 1, 100).unwrap();
        ledger.commit(second).unwrap();
        if release {
            assert!(ledger.release_set(first));
        } else {
            ledger.remove(first, 1).unwrap();
            assert_eq!(ledger.commit(first), Ok(change(&[], &[1])));
        }
        assert_eq!(ledger.committed_bytes(), Ok(total));
        let third = ledger.create_set().unwrap();
        assert!(is_invalid(ledger.add(third, 1, 101)));
        assert_eq!(ledger.add(third, 1, 100), Ok(()));
    }
}

#[test]
fn a_size_is_kept_while_another_set_only_holds_the_change() {
    let (mut ledger, first) = filled();
    let second = ledger.create_set().unwrap();
    ledger.add(second, 1, 100).unwrap();
    assert!(ledger.release_set(first));
    assert_eq!(ledger.committed_bytes(), Ok(0));
    assert!(is_invalid(ledger.add(second, 1, 101)));
    assert_eq!(ledger.commit(second), Ok(change(&[1], &[])));
    assert_eq!(ledger.committed_bytes(), Ok(100));
}

#[test]
fn an_unknown_set_is_rejected_by_every_operation() {
    let (mut ledger, set) = filled();
    for unknown in [0, set + 1, u64::MAX] {
        assert!(is_invalid(ledger.add(unknown, 1, 100)));
        assert!(is_invalid(ledger.remove(unknown, 1)));
        assert!(is_invalid(ledger.commit(unknown)));
        assert!(is_invalid(attach(&ledger, &[set, unknown])));
        assert!(!ledger.release_set(unknown));
    }
    assert_eq!(ledger.committed_bytes(), Ok(150));
}

#[test]
fn a_released_set_is_unknown_and_its_identifier_is_not_reused() {
    let (mut ledger, set) = filled();
    assert!(ledger.release_set(set));
    assert!(!ledger.release_set(set));
    assert!(is_invalid(ledger.commit(set)));
    assert_eq!(ledger.committed_bytes(), Ok(0));
    assert_ne!(ledger.create_set().unwrap(), set);
}

#[test]
fn releasing_a_set_forgets_the_sizes_of_its_resources() {
    let (mut ledger, set) = filled();
    assert!(ledger.release_set(set));
    let other = ledger.create_set().unwrap();
    assert_eq!(ledger.add(other, 1, 101), Ok(()));
}

#[test]
fn a_submission_takes_exactly_the_capacity() {
    let mut ledger = ResidencyLedger::new();
    let sets: Vec<u64> = (0..=CAPACITY)
        .map(|_| ledger.create_set().unwrap())
        .collect();
    let (_, full) = sets.split_last().unwrap();
    assert_eq!(attach(&ledger, full), Ok(full.to_vec()));
    assert_eq!(
        attach(&ledger, &sets),
        Err(ContractError::CapacityExceeded {
            op: "submit",
            backend: BackendKind::Metal,
            capacity: CAPACITY,
        })
    );
    assert_eq!(attach(&ledger, &[]), Ok(Vec::new()));
}

#[test]
fn a_set_given_twice_takes_one_place() {
    let mut ledger = ResidencyLedger::new();
    let sets: Vec<u64> = (0..CAPACITY)
        .map(|_| ledger.create_set().unwrap())
        .collect();
    let twice: Vec<u64> = sets.iter().rev().chain(&sets).copied().collect();
    let first_seen: Vec<u64> = sets.iter().rev().copied().collect();
    assert_eq!(attach(&ledger, &twice), Ok(first_seen));
}

#[test]
fn a_commit_over_the_limit_changes_nothing() {
    let (mut ledger, set) = filled();
    ledger.set_limit(Some(160)).unwrap();
    ledger.add(set, 3, 11).unwrap();
    assert!(is_invalid(ledger.commit(set)));
    assert_eq!(ledger.committed_bytes(), Ok(150));
    // 保留は残っている。ほかの資源を外せば、同じ保留のまま通る。
    ledger.remove(set, 2).unwrap();
    assert_eq!(ledger.commit(set), Ok(change(&[3], &[2])));
    assert_eq!(ledger.committed_bytes(), Ok(111));
}

#[test]
fn a_total_equal_to_the_limit_is_accepted() {
    let (mut ledger, set) = filled();
    ledger.set_limit(Some(150)).unwrap();
    assert_eq!(ledger.commit(set), Ok(change(&[], &[])));
    ledger.set_limit(Some(157)).unwrap();
    ledger.add(set, 3, 7).unwrap();
    assert_eq!(ledger.commit(set), Ok(change(&[3], &[])));
}

#[test]
fn a_limit_below_the_total_keeps_the_previous_limit() {
    let (mut ledger, set) = filled();
    ledger.set_limit(Some(155)).unwrap();
    assert!(is_invalid(ledger.set_limit(Some(149))));
    assert!(is_invalid(ledger.set_limit(Some(0))));
    ledger.add(set, 3, 5).unwrap();
    assert_eq!(ledger.commit(set), Ok(change(&[3], &[])));
    ledger.add(set, 4, 1).unwrap();
    assert!(is_invalid(ledger.commit(set)));
    ledger.set_limit(None).unwrap();
    assert_eq!(ledger.commit(set), Ok(change(&[4], &[])));
}

#[test]
fn a_total_that_overflows_is_rejected_without_a_limit() {
    let (mut ledger, set) = filled();
    ledger.add(set, 3, u64::MAX - 150).unwrap();
    assert_eq!(ledger.commit(set), Ok(change(&[3], &[])));
    assert_eq!(ledger.committed_bytes(), Ok(u64::MAX));
    let other = ledger.create_set().unwrap();
    ledger.add(other, 4, 1).unwrap();
    assert!(is_invalid(ledger.commit(other)));
    assert_eq!(ledger.committed_bytes(), Ok(u64::MAX));
}

#[test]
fn a_retired_resource_leaves_every_set_and_keeps_the_held_changes() {
    let (mut ledger, first) = filled();
    let second = ledger.create_set().unwrap();
    ledger.add(second, 1, 100).unwrap();
    ledger.commit(second).unwrap();
    let third = ledger.create_set().unwrap();
    ledger.add(third, 1, 100).unwrap();
    ledger.add(first, 3, 7).unwrap();
    // 保留にだけ入れていた集合は返らない。
    assert_eq!(ledger.retire(1), [first, second]);
    assert_eq!(ledger.committed_bytes(), Ok(50));
    assert_eq!(ledger.retire(1), []);
    assert_eq!(ledger.commit(third), Ok(change(&[], &[])));
    assert_eq!(ledger.commit(first), Ok(change(&[3], &[])));
    // 同じ番号の別の資源は、前の大きさに縛られない。
    assert_eq!(ledger.add(second, 1, 8), Ok(()));
}
