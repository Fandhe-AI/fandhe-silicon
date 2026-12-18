//! 上の層の `UpperDevice::poll`・`UpperDevice::wait` が、契約の `poll_device`・`wait_device` を
//! ちょうど 1 回呼び、引数と結果を値のまま渡すことの統合テスト（TASK-2397）。
//!
//! 呼び出しを記録する試験用の device を使う。`wait` の試験は feature `native-blocking-wait` の下でだけ組む。

mod common;

use common::{Call, Overrides, Recorder};
use fandhe_silicon_core::error::CompletionStateEx;
use fandhe_silicon_upper::UpperDevice;

#[test]
fn device_poll_delegates_once_and_returns_value_as_is() {
    let dev = Recorder::new(Overrides {
        poll_device: Some(CompletionStateEx::Lost),
        ..Overrides::default()
    });
    assert_eq!(UpperDevice::new(&dev).poll(), CompletionStateEx::Lost);
    assert_eq!(dev.calls(), vec![Call::PollDevice]);
}

#[cfg(feature = "native-blocking-wait")]
#[test]
fn device_wait_passes_timeout_and_returns_result_as_is() {
    use std::time::Duration;

    use fandhe_silicon_core::error::ContractError;

    let err = ContractError::InvalidArgument("injected".to_string());
    let dev = Recorder::new(Overrides {
        wait_device: Some(err.clone()),
        ..Overrides::default()
    });
    let upper = UpperDevice::new(&dev);
    let timeout = Some(Duration::from_millis(5));
    assert_eq!(upper.wait(timeout), Err(err));
    assert_eq!(dev.calls(), vec![Call::WaitDevice { timeout }]);

    let dev = Recorder::new(Overrides::default());
    let upper = UpperDevice::new(&dev);
    // 差し替えが無ければ、試験用の device の結果を値のまま返す。
    assert_eq!(upper.wait(None), Ok(()));
    assert_eq!(dev.calls(), vec![Call::WaitDevice { timeout: None }]);
}
