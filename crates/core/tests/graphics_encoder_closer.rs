//! `RenderEncoder` を破棄したときに背後実装の hook が呼ばれる回数と、渡る識別子を確かめる公開テスト（TASK-872 のポインタ）。
//!
//! hook は `CommandEncoder` と同じ `__BackendSharedEncoderCloser`。機材には触れない。

use std::sync::{Arc, Mutex};

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::__BackendSharedEncoderCloser;
use fandhe_silicon_core::graphics::RenderEncoder;

/// `close` に渡った識別子を順に持つ hook。
#[derive(Default)]
struct Closed(Mutex<Vec<u64>>);

impl Closed {
    fn ids(&self) -> Vec<u64> {
        self.0.lock().expect("lock").clone()
    }
}

impl __BackendSharedEncoderCloser for Closed {
    fn close(&self, id: u64) {
        self.0.lock().expect("lock").push(id);
    }
}

fn encoder(id: u64, closed: &Arc<Closed>) -> RenderEncoder {
    let closer: Arc<dyn __BackendSharedEncoderCloser> = closed.clone();
    RenderEncoder::__backend_new_shared(5, id, 1, closer)
}

#[test]
fn dropping_an_encoder_closes_its_own_id_once() {
    let closed = Arc::new(Closed::default());
    let first = encoder(3, &closed);
    let second = encoder(4, &closed);
    assert_eq!(first.__backend_generation(), 5);
    assert_eq!(first.__backend_id(), 3);
    assert_eq!(first.__backend_device_id(), 1);
    assert_eq!(first.__backend_rejected(), None);
    assert_eq!(closed.ids(), []);
    drop(second);
    assert_eq!(closed.ids(), [4]);
    drop(first);
    assert_eq!(closed.ids(), [4, 3]);
    // 記録先は hook の複製を残さない。
    assert_eq!(Arc::strong_count(&closed), 1);
}

#[test]
fn a_disarmed_encoder_does_not_close() {
    let closed = Arc::new(Closed::default());
    let mut encoder = encoder(3, &closed);
    encoder.__backend_disarm_closer();
    assert_eq!(Arc::strong_count(&closed), 1);
    drop(encoder);
    assert_eq!(closed.ids(), []);
}

#[test]
fn debug_keeps_the_fields_and_leaves_out_the_hook() {
    let closed = Arc::new(Closed::default());
    let armed = format!("{:?}", encoder(3, &closed));
    assert_eq!(
        armed,
        concat!(
            "RenderEncoder { generation: 5, id: 3, device_id: 1, rejected: None, ",
            "open_groups: 0, used_queries: {}, .. }"
        )
    );
    let rejected = RenderEncoder::__backend_new_rejected(5, 0, 1, ContractError::DeviceMismatch);
    assert!(format!("{rejected:?}").contains("rejected: Some(DeviceMismatch)"));
}

/// 型 `T` が `Send + Sync` であることをコンパイル時に要求する。
fn require_send_sync<T: Send + Sync>(value: T) -> T {
    value
}

#[test]
fn an_encoder_with_a_hook_is_send_and_sync() {
    let closed = Arc::new(Closed::default());
    drop(require_send_sync(encoder(3, &closed)));
    assert_eq!(closed.ids(), [3]);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn an_encoder_dropped_on_another_thread_closes_there() {
    let closed = Arc::new(Closed::default());
    let encoder = encoder(7, &closed);
    std::thread::spawn(move || drop(encoder))
        .join()
        .expect("thread must not panic");
    assert_eq!(closed.ids(), [7]);
}
