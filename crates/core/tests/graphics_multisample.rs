//! マルチサンプルの状態の型と検査の関数を、外の crate から公開のパスだけで確かめる統合テスト（TASK-2231）。
//!
//! 期待はリテラルか、この試験の中の独立した述語で書く。`InvalidArgument` は文言の頭も照らす。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::graphics::{
    MultisampleState, check_multisample_count_match, check_multisample_state,
};

const BAD_COUNT: &str = "multisample count must be a power of two in 1..=32";
const A2C_NEEDS_MULTI: &str = "multisample alpha_to_coverage requires count greater than 1";
const MASK_BIT_ZERO: &str = "multisample mask bit 0 must be set when count is 1";
const COUNT_MISMATCH: &str = "multisample count of the pipeline does not match the render pass";

/// 既定の値から 3 欄を書き換えた状態を作る。
fn state(count: u32, mask: u64, a2c: bool) -> MultisampleState {
    let mut s = MultisampleState::new();
    s.count = count;
    s.mask = mask;
    s.alpha_to_coverage_enabled = a2c;
    s
}

/// `InvalidArgument` で、文言が `head` で始まることを照らす。
fn assert_rejected(r: Result<(), ContractError>, head: &str, case: &str) {
    match r {
        Err(ContractError::InvalidArgument(m)) => {
            assert!(m.starts_with(head), "{case}: message {m:?}");
        }
        other => panic!("{case}: expected InvalidArgument, got {other:?}"),
    }
}

// REND-132
#[test]
fn default_state_values() {
    let n = MultisampleState::new();
    let d = MultisampleState::default();
    for s in [n, d] {
        assert_eq!(s.count, 1);
        assert_eq!(s.mask, u64::MAX);
        assert!(!s.alpha_to_coverage_enabled);
    }
    assert_eq!(n, d);
}

// REND-132
#[test]
fn fields_hold_written_values() {
    let s = state(8, 0b1010, true);
    assert_eq!(s.count, 8);
    assert_eq!(s.mask, 0b1010);
    assert!(s.alpha_to_coverage_enabled);
    assert_ne!(s, MultisampleState::default());
}

// REND-133
#[test]
fn count_domain() {
    let ok: Vec<u32> = (0..=64)
        .filter(|&c| check_multisample_state(&state(c, u64::MAX, false)).is_ok())
        .collect();
    assert_eq!(ok, [1, 2, 4, 8, 16, 32]);
    for c in (0..=64).filter(|c| !ok.contains(c)) {
        assert_rejected(
            check_multisample_state(&state(c, u64::MAX, false)),
            BAD_COUNT,
            &format!("count {c}"),
        );
    }
}

// REND-135
#[test]
fn alpha_to_coverage_needs_multisample() {
    assert_rejected(
        check_multisample_state(&state(1, u64::MAX, true)),
        A2C_NEEDS_MULTI,
        "count 1",
    );
    for c in [2, 4, 8, 16, 32] {
        assert_eq!(
            check_multisample_state(&state(c, u64::MAX, true)),
            Ok(()),
            "count {c}"
        );
    }
}

// REND-134
#[test]
fn count_one_needs_mask_bit_zero() {
    for m in [0, !1u64] {
        assert_rejected(
            check_multisample_state(&state(1, m, false)),
            MASK_BIT_ZERO,
            &format!("mask {m:#x}"),
        );
    }
    for m in [1, u64::MAX] {
        assert_eq!(
            check_multisample_state(&state(1, m, false)),
            Ok(()),
            "mask {m:#x}"
        );
    }
}

// REND-134
#[test]
fn mask_bits_are_not_checked_for_multisample() {
    for m in [0, 0b1000_0000, 1u64 << 63, u64::MAX] {
        assert_eq!(
            check_multisample_state(&state(4, m, false)),
            Ok(()),
            "mask {m:#x}"
        );
    }
}

// REND-132
#[test]
fn first_broken_rule_is_returned() {
    assert_rejected(
        check_multisample_state(&state(1, 0, true)),
        A2C_NEEDS_MULTI,
        "count 1",
    );
    assert_rejected(
        check_multisample_state(&state(3, 0, true)),
        BAD_COUNT,
        "count 3",
    );
}

// REND-133
#[test]
fn pipeline_and_pass_counts_must_match() {
    for (p, q) in [(1, 1), (4, 4), (32, 32)] {
        assert_eq!(check_multisample_count_match(p, q), Ok(()), "{p} vs {q}");
    }
    for (p, q) in [(1, 4), (4, 1), (2, 8)] {
        assert_rejected(
            check_multisample_count_match(p, q),
            COUNT_MISMATCH,
            &format!("{p} vs {q}"),
        );
    }
}
