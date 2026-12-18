//! 戻し先つきで作ったビューを落としたときの `release` の呼び出しの回数、`slice` の子、
//! 別スレッドへ移して落としたとき、書き込み用の型の `Send` / `Sync` を、
//! 外の crate から公開のパスで確かめる統合テスト（TASK-1797 の 7/8）。
//!
//! 戻し先は試験の中だけで作り、受けた番号を積んで並びと回数を比べる。

use core::mem::MaybeUninit;
use std::sync::{Arc, Mutex};

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{
    __BackendMapLender, MappedByteMut, MappedRange, MappedRangeMut, MappedRangeMutIter,
};

struct Recorder(Mutex<Vec<u64>>);

impl Recorder {
    fn new() -> Arc<Self> {
        Arc::new(Self(Mutex::new(Vec::new())))
    }

    fn calls(&self) -> Vec<u64> {
        self.0.lock().unwrap().clone()
    }
}

impl __BackendMapLender for Recorder {
    fn release(&self, loan: u64) {
        self.0.lock().unwrap().push(loan);
    }
}

fn is_invalid<T>(r: &Result<T, ContractError>) -> bool {
    matches!(r, Err(ContractError::InvalidArgument(_)))
}

#[test]
fn write_view_drop_releases_once() {
    let rec = Recorder::new();
    let mut bytes = [MaybeUninit::<u8>::uninit(); 8];
    let view = MappedRangeMut::__backend_new_lent(&mut bytes, rec.clone(), 7);
    assert!(rec.calls().is_empty());
    drop(view);
    assert_eq!(rec.calls(), vec![7]);
    assert_eq!(Arc::strong_count(&rec), 1);
}

#[test]
fn read_view_drop_releases_once() {
    let rec = Recorder::new();
    let bytes = [1u8; 8];
    let view = MappedRange::__backend_new_lent(&bytes, rec.clone(), 9);
    assert!(rec.calls().is_empty());
    drop(view);
    assert_eq!(rec.calls(), vec![9]);
    assert_eq!(Arc::strong_count(&rec), 1);
}

#[test]
fn slice_child_drop_does_not_release() {
    let rec = Recorder::new();
    let mut bytes = [MaybeUninit::<u8>::uninit(); 8];
    let mut view = MappedRangeMut::__backend_new_lent(&mut bytes, rec.clone(), 3);
    let child = view.slice(2, 4).unwrap();
    drop(child);
    assert!(rec.calls().is_empty());
    drop(view);
    assert_eq!(rec.calls(), vec![3]);
}

// MEM-117
#[test]
fn view_moved_to_another_thread_releases_once() {
    let rec = Recorder::new();
    let mut bytes = [MaybeUninit::<u8>::uninit(); 8];
    let view = MappedRangeMut::__backend_new_lent(&mut bytes, rec.clone(), 5);
    std::thread::scope(|s| {
        s.spawn(move || {
            let mut view = view;
            assert_eq!(view.write_at(0, 1), Ok(()));
            assert!(is_invalid(&view.write_at(8, 1)));
            drop(view);
        })
        .join()
        .unwrap();
    });
    assert_eq!(rec.calls(), vec![5]);
}

#[test]
fn plain_views_never_release() {
    let rec = Recorder::new();
    let mut bytes = [MaybeUninit::<u8>::uninit(); 8];
    let mut view = MappedRangeMut::__backend_new(&mut bytes);
    drop(view.slice(0, 4).unwrap());
    drop(view);
    drop(MappedRange::__backend_new(&[1u8, 2]));
    assert!(rec.calls().is_empty());
    assert_eq!(Arc::strong_count(&rec), 1);
}

#[test]
fn forgotten_view_never_releases() {
    let rec = Recorder::new();
    let mut bytes = [MaybeUninit::<u8>::uninit(); 4];
    let wview = MappedRangeMut::__backend_new_lent(&mut bytes, rec.clone(), 1);
    std::mem::forget(wview);
    let rbytes = [0u8; 4];
    let rview = MappedRange::__backend_new_lent(&rbytes, rec.clone(), 2);
    std::mem::forget(rview);
    assert!(rec.calls().is_empty());
    assert_eq!(Arc::strong_count(&rec), 3);
}

// MEM-117
#[test]
fn write_side_types_are_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<MappedRangeMut<'static>>();
    assert_send_sync::<MappedRangeMutIter<'static>>();
    assert_send_sync::<MappedByteMut<'static>>();
}
