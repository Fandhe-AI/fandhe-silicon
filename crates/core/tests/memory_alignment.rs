//! 整列の値・向きの型・整列の検査を、外の crate から公開のパスで確かめる統合テスト
//! （TASK-1797 の 5/8）。
//!
//! 倍数の入力が通ること、倍数でない offset・長さが `InvalidArgument` になること、
//! 長さ 0 が通ること、`u64` の上端でもあふれないことを確かめる。
//! 拒否の文言の字句は固定せず、`==` と `matches!` だけで比べる。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{
    COPY_BUFFER_ALIGNMENT, MAP_ALIGNMENT, MapMode, validate_copy_alignment, validate_map_alignment,
};

fn is_invalid<T>(r: &Result<T, ContractError>) -> bool {
    matches!(r, Err(ContractError::InvalidArgument(_)))
}

// MEM-113
#[test]
fn copy_buffer_alignment_is_four() {
    assert_eq!(COPY_BUFFER_ALIGNMENT, 4);
}

// MEM-114
#[test]
fn map_alignment_is_eight() {
    assert_eq!(MAP_ALIGNMENT, 8);
}

// MEM-113
#[test]
fn copy_alignment_accepts_multiples() {
    assert_eq!(validate_copy_alignment(0, 0), Ok(()));
    assert_eq!(validate_copy_alignment(4, 8), Ok(()));
}

// MEM-113
#[test]
fn copy_alignment_rejects_non_multiple_offset_and_length() {
    assert!(is_invalid(&validate_copy_alignment(2, 4)));
    assert!(is_invalid(&validate_copy_alignment(0, 3)));
}

// MEM-113
#[test]
fn copy_alignment_near_u64_max_does_not_overflow() {
    assert_eq!(validate_copy_alignment(u64::MAX - 3, 4), Ok(()));
}

// MEM-113
#[test]
fn copy_alignment_rejects_u64_max() {
    assert!(is_invalid(&validate_copy_alignment(u64::MAX, 4)));
    assert!(is_invalid(&validate_copy_alignment(0, u64::MAX)));
}

// MEM-114
#[test]
fn map_alignment_accepts_multiples() {
    assert_eq!(validate_map_alignment(8, 4), Ok(()));
}

// MEM-114
#[test]
fn map_alignment_rejects_offset_not_multiple_of_eight() {
    assert!(is_invalid(&validate_map_alignment(4, 4)));
}

// MEM-114
#[test]
fn map_alignment_rejects_length_not_multiple_of_four() {
    assert!(is_invalid(&validate_map_alignment(8, 6)));
}

// MEM-114
#[test]
fn map_alignment_near_u64_max_does_not_overflow() {
    assert_eq!(validate_map_alignment(u64::MAX - 7, 4), Ok(()));
    assert_eq!(validate_map_alignment(0, u64::MAX - 3), Ok(()));
}

// MEM-114
#[test]
fn map_alignment_rejects_u64_max() {
    assert!(is_invalid(&validate_map_alignment(u64::MAX, 4)));
    assert!(is_invalid(&validate_map_alignment(8, u64::MAX)));
}

// MEM-114
#[test]
fn map_alignment_accepts_zero_length() {
    assert_eq!(validate_map_alignment(8, 0), Ok(()));
    assert_eq!(validate_map_alignment(0, 0), Ok(()));
}

#[test]
fn map_mode_values_differ() {
    assert_ne!(MapMode::Read, MapMode::Write);
    // 2 値で閉じていること（ワイルドカードなしの網羅）。
    for m in [MapMode::Read, MapMode::Write] {
        match m {
            MapMode::Read | MapMode::Write => {}
        }
    }
}
