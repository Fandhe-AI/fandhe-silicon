//! 上の層のバッファの待つ版の読み戻し `read_blocking` の統合テスト（TASK-2391）。
//! feature `native-blocking-wait` の下でだけ組む（`Cargo.toml` の `[[test]]`）。

mod buffer_read;

use buffer_read::{DATA, assert_range, filled, lines, traced};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_upper::UpperDevice;

#[test]
fn read_blocking_passes_the_range_and_contents() {
    let (dev, path) = traced("blocking-ok");
    let buffer = filled(&*dev);

    let bytes = buffer.read_blocking(&UpperDevice::new(&*dev), 2, 4);
    assert_eq!(bytes.unwrap(), DATA[2..6]);

    let calls = lines(&path, "memory.download_blocking");
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_range(&calls[0], "ok", 2, 4);
    assert!(lines(&path, "memory.download_async").is_empty());
}

#[test]
fn read_blocking_returns_the_contract_error_as_is() {
    let (dev, path) = traced("blocking-err");
    let buffer = filled(&*dev);

    let upper = buffer
        .read_blocking(&UpperDevice::new(&*dev), 4, 8)
        .expect_err("out of range");

    // 直の呼び出しも記録に載るので、その前に行を数える。
    let calls = lines(&path, "memory.download_blocking");
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_range(&calls[0], "InvalidArgument", 4, 8);

    let direct = dev
        .memory()
        .download_blocking(buffer.handle(), 4, 8)
        .expect_err("out of range");
    assert_eq!(upper, direct);
    assert!(
        matches!(upper, ContractError::InvalidArgument(_)),
        "{upper:?}"
    );
}
