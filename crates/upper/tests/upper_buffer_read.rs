//! 上の層のバッファの読み戻しが、下-1 の範囲・内容・失敗をそのまま受け渡すことの統合テスト（TASK-2391）。

mod buffer_read;

use std::sync::mpsc;
use std::time::Duration;

use buffer_read::{DATA, assert_range, filled, lines, traced};
use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_upper::{Buffer, UpperDevice};

/// `read_async` を呼び、コールバックが 1 回呼ばれることを確かめて結果を返す。
fn read_async(
    dev: &dyn Device,
    b: &Buffer,
    offset: u64,
    len: u64,
) -> Result<Vec<u8>, ContractError> {
    let (tx, rx) = mpsc::channel();
    b.read_async(
        &UpperDevice::new(dev),
        offset,
        len,
        Box::new(move |result| tx.send(result).unwrap()),
    );
    let result = rx.recv_timeout(Duration::from_secs(10)).expect("callback");
    assert!(rx.try_recv().is_err(), "callback ran twice");
    result
}

#[test]
fn read_async_passes_the_range_and_contents() {
    let (dev, path) = traced("async-ok");
    let buffer = filled(&*dev);

    assert_eq!(read_async(&*dev, &buffer, 2, 4).unwrap(), DATA[2..6]);

    let calls = lines(&path, "memory.download_async");
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_range(&calls[0], "ok", 2, 4);
    assert!(lines(&path, "memory.download_blocking").is_empty());
}

#[test]
fn read_async_returns_the_contract_error_as_is() {
    let (dev, path) = traced("async-err");
    let buffer = filled(&*dev);

    let upper = read_async(&*dev, &buffer, 4, 8).expect_err("out of range");

    // 直の呼び出しも記録に載るので、その前に行を数える。
    let calls = lines(&path, "memory.download_async");
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_range(&calls[0], "InvalidArgument", 4, 8);

    let (tx, rx) = mpsc::channel();
    dev.memory().download_async(
        buffer.handle(),
        4,
        8,
        Box::new(move |result| tx.send(result).unwrap()),
    );
    let direct = rx
        .recv_timeout(Duration::from_secs(10))
        .expect("callback")
        .expect_err("out of range");
    assert_eq!(upper, direct);
    assert!(
        matches!(upper, ContractError::InvalidArgument(_)),
        "{upper:?}"
    );
}
