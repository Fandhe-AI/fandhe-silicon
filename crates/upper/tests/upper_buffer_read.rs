//! 上の層のバッファの読み戻しが、下-1 の範囲・内容・失敗をそのまま受け渡すことの統合テスト（TASK-2391）。

use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::device_descriptor::Trace;
use fandhe_silicon_core::device_trace::__backend_begin_trace;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::scoped_device::__backend_scoped_with_trace;
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_upper::{Buffer, UpperDevice};

const DATA: [u8; 8] = [10, 11, 12, 13, 14, 15, 16, 17];

/// 呼び出しの記録を付けた device と、記録の置き場。置き場は実行ごとに新しく作る（`target` の中に残る）。
fn traced(test: &str) -> (Box<dyn Device>, std::path::PathBuf) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "upper-buffer-read-{test}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir(&dir).expect("create a scratch directory");
    let trace = __backend_begin_trace(&Trace::Directory(dir.clone())).expect("begin");
    let stub = StubDevice::new(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    });
    (
        __backend_scoped_with_trace(Box::new(stub), trace),
        dir.join("fandhe-silicon-trace-1.txt"),
    )
}

/// `DATA` を書き込んだバッファ。
fn filled(dev: &dyn Device) -> Buffer {
    let buffer = UpperDevice::new(dev)
        .create_buffer(8, BufferUsage::STORAGE)
        .unwrap();
    dev.memory().upload(buffer.handle(), 0, &DATA).unwrap();
    buffer
}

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
    rx.recv_timeout(Duration::from_secs(10)).expect("callback")
}

/// 記録の中の、名前が `name` の行。
fn lines(path: &std::path::Path, name: &str) -> Vec<String> {
    std::fs::read_to_string(path)
        .expect("read")
        .lines()
        .filter(|line| line.split(' ').next() == Some(name))
        .map(str::to_owned)
        .collect()
}

/// 行が、成功で、渡した範囲を持つこと。
fn assert_ok_range(line: &str, offset: u64, len: u64) {
    let words: Vec<&str> = line.split(' ').collect();
    assert_eq!(words[1], "ok", "{line}");
    assert!(
        words.contains(&format!("offset={offset}").as_str()),
        "{line}"
    );
    assert!(words.contains(&format!("bytes={len}").as_str()), "{line}");
}

#[test]
fn read_async_passes_the_range_and_contents() {
    let (dev, path) = traced("async-ok");
    let buffer = filled(&*dev);

    assert_eq!(read_async(&*dev, &buffer, 2, 4).unwrap(), DATA[2..6]);

    let calls = lines(&path, "memory.download_async");
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_ok_range(&calls[0], 2, 4);
    assert!(lines(&path, "memory.download_blocking").is_empty());
}

#[test]
fn read_async_returns_the_contract_error_as_is() {
    let (dev, _path) = traced("async-err");
    let buffer = filled(&*dev);

    let upper = read_async(&*dev, &buffer, 4, 8).expect_err("out of range");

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
}

#[cfg(feature = "native-blocking-wait")]
#[test]
fn read_blocking_passes_the_range_and_contents() {
    let (dev, path) = traced("blocking-ok");
    let buffer = filled(&*dev);

    let bytes = buffer.read_blocking(&UpperDevice::new(&*dev), 2, 4);
    assert_eq!(bytes.unwrap(), DATA[2..6]);

    let calls = lines(&path, "memory.download_blocking");
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_ok_range(&calls[0], 2, 4);
    assert!(lines(&path, "memory.download_async").is_empty());
}

#[cfg(feature = "native-blocking-wait")]
#[test]
fn read_blocking_returns_the_contract_error_as_is() {
    let (dev, _path) = traced("blocking-err");
    let buffer = filled(&*dev);

    let upper = buffer
        .read_blocking(&UpperDevice::new(&*dev), 4, 8)
        .expect_err("out of range");
    let direct = dev
        .memory()
        .download_blocking(buffer.handle(), 4, 8)
        .expect_err("out of range");
    assert_eq!(upper, direct);
}
