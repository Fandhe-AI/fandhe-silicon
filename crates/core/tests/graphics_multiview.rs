//! `ViewMask` を外の crate から公開のパスだけで確かめる試験（TASK-2203）。

use std::collections::HashSet;

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::graphics::ViewMask;

/// 拒否の結果から `InvalidArgument` の文言を取り出す。
fn rejected_message(r: Result<ViewMask, ContractError>) -> String {
    match r {
        Err(ContractError::InvalidArgument(m)) => m,
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}

// REND-103
#[test]
fn view_count_builds_full_masks() {
    for n in 1u32..=32 {
        let m = ViewMask::from_view_count(n).expect("count in range");
        assert_eq!(u64::from(m.bits()), (1u64 << n) - 1, "n = {n}");
        assert_eq!(m.view_count(), n, "n = {n}");
        assert_eq!(m.highest_view(), Some(n - 1), "n = {n}");
        assert!(m.is_full(), "n = {n}");
    }
}

// REND-103
#[test]
fn view_count_out_of_range_is_rejected() {
    for n in [0u32, 33, 64, u32::MAX] {
        let m = rejected_message(ViewMask::from_view_count(n));
        assert!(
            m.starts_with("view count must be in 1..=32"),
            "n = {n}: {m}"
        );
    }
}

// REND-106
#[test]
fn bits_are_kept_and_read() {
    let table: [(u32, u32, Option<u32>, bool); 5] = [
        (0, 0, None, false),
        (1, 1, Some(0), true),
        (0b101, 2, Some(2), false),
        (0x8000_0000, 1, Some(31), false),
        (u32::MAX, 32, Some(31), true),
    ];
    for (bits, count, highest, full) in table {
        let m = ViewMask::from_bits(bits);
        assert_eq!(m.bits(), bits);
        assert_eq!(m.view_count(), count, "bits = {bits:#b}");
        assert_eq!(m.highest_view(), highest, "bits = {bits:#b}");
        assert_eq!(m.is_full(), full, "bits = {bits:#b}");
    }
}

// REND-104
#[test]
fn masks_compare_by_bits() {
    let a = ViewMask::from_bits(3);
    let b = ViewMask::from_view_count(2).expect("count in range");
    assert_eq!(a, b);
    let set: HashSet<ViewMask> = [a, b].into_iter().collect();
    assert_eq!(set.len(), 1);
    assert_ne!(ViewMask::from_bits(0b011), ViewMask::from_bits(0b101));
}
