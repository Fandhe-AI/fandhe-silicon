//! 書き込み用のビューの書く口の拒否・列の長さ・`Debug` に中身が出ないことを、
//! 外の crate から公開のパスで確かめる統合テスト（TASK-1797 の 6/8）。
//!
//! 長さの違うコピー・範囲の外の添字が `InvalidArgument` になること、
//! 列の長さと残りの数が合うことを確かめる。
//! 拒否の文言の字句は固定せず、`matches!` と `==` だけで比べる。

use core::mem::MaybeUninit;

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::MappedRangeMut;

fn is_invalid<T>(r: &Result<T, ContractError>) -> bool {
    matches!(r, Err(ContractError::InvalidArgument(_)))
}

// MEM-112
#[test]
fn copy_from_slice_rejects_length_mismatch() {
    let mut bytes = [MaybeUninit::<u8>::uninit(); 8];
    let mut view = MappedRangeMut::__backend_new(&mut bytes);
    assert!(is_invalid(&view.copy_from_slice(&[0; 7])));
    assert!(is_invalid(&view.copy_from_slice(&[0; 9])));
    assert!(is_invalid(&view.copy_from_slice(&[])));
    assert_eq!(view.copy_from_slice(&[1; 8]), Ok(()));
    assert_eq!(view.len(), 8);
}

// MEM-112
#[test]
fn copy_from_slice_on_empty_view() {
    let mut bytes: [MaybeUninit<u8>; 0] = [];
    let mut view = MappedRangeMut::__backend_new(&mut bytes);
    assert_eq!(view.copy_from_slice(&[]), Ok(()));
    assert!(is_invalid(&view.copy_from_slice(&[1])));
}

// MEM-112
#[test]
fn write_at_rejects_out_of_bounds_index() {
    let mut bytes = [MaybeUninit::<u8>::uninit(); 4];
    let mut view = MappedRangeMut::__backend_new(&mut bytes);
    assert_eq!(view.write_at(0, 1), Ok(()));
    assert_eq!(view.write_at(3, 1), Ok(()));
    assert!(is_invalid(&view.write_at(4, 1)));
    assert!(is_invalid(&view.write_at(u64::MAX, 1)));

    let mut empty: [MaybeUninit<u8>; 0] = [];
    let mut view = MappedRangeMut::__backend_new(&mut empty);
    assert!(is_invalid(&view.write_at(0, 1)));
}

// MEM-112
#[test]
fn write_at_in_slice_is_bounded_by_child_len() {
    let mut bytes = [MaybeUninit::<u8>::uninit(); 8];
    let mut view = MappedRangeMut::__backend_new(&mut bytes);
    let mut child = view.slice(2, 4).unwrap();
    assert_eq!(child.write_at(3, 1), Ok(()));
    assert!(is_invalid(&child.write_at(4, 1)));
}

// MEM-112
#[test]
fn iter_mut_len_matches_view_len() {
    for n in [0usize, 1, 8] {
        let mut bytes = vec![MaybeUninit::<u8>::uninit(); n];
        let mut view = MappedRangeMut::__backend_new(&mut bytes);
        let expected = view.len();
        assert_eq!(view.iter_mut().len() as u64, expected);
    }
}

// MEM-112
#[test]
fn iter_mut_remaining_count_shrinks() {
    let mut bytes = [MaybeUninit::<u8>::uninit(); 3];
    let mut view = MappedRangeMut::__backend_new(&mut bytes);
    let mut it = view.iter_mut();
    assert_eq!(it.size_hint(), (3, Some(3)));
    for left in (0..3).rev() {
        it.next().unwrap().write(5);
        assert_eq!(it.len(), left);
    }
    assert!(it.next().is_none());
}

// MEM-112
#[test]
fn debug_does_not_show_written_bytes() {
    let mut bytes = [MaybeUninit::<u8>::uninit(); 2];
    let mut view = MappedRangeMut::__backend_new(&mut bytes);
    view.copy_from_slice(&[0xC7, 0xC7]).unwrap();
    let shown = format!("{view:?}");
    assert_eq!(shown, "MappedRangeMut { len: 2 }");
    let mut it = view.iter_mut();
    let before = format!("{it:?}");
    assert_eq!(before, "MappedRangeMutIter { remaining: 2 }");
    let byte = it.next().unwrap();
    let byte_shown = format!("{byte:?}");
    assert_eq!(byte_shown, "MappedByteMut { .. }");
    byte.write(0xC7);
    let after = format!("{it:?}");
    assert_eq!(after, "MappedRangeMutIter { remaining: 1 }");
    for s in [&shown, &before, &byte_shown, &after] {
        assert!(!s.contains("199") && !s.contains("c7") && !s.contains("C7"));
    }
}
