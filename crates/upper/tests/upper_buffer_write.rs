//! 上の層のバッファへの書き込み・対応付け・解除が、下-1 の範囲・内容・失敗をそのまま受け渡すことの統合テスト（TASK-2391）。

use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::device_descriptor::Trace;
use fandhe_silicon_core::device_trace::__backend_begin_trace;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferUsage, MapMode};
use fandhe_silicon_core::scoped_device::__backend_scoped_with_trace;
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_upper::{Buffer, UpperDevice};

fn stub() -> StubDevice {
    StubDevice::new(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    })
}

/// 呼び出しの記録を付けた device と、記録の置き場。置き場は実行ごとに新しく作る（`target` の中に残る）。
fn traced(test: &str) -> (Box<dyn Device>, std::path::PathBuf) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "upper-buffer-write-{test}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir(&dir).expect("create a scratch directory");
    let trace = __backend_begin_trace(&Trace::Directory(dir.clone())).expect("begin");
    (
        __backend_scoped_with_trace(Box::new(stub()), trace),
        dir.join("fandhe-silicon-trace-1.txt"),
    )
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

fn create(dev: &dyn Device, byte_len: u64, usage: BufferUsage) -> Buffer {
    UpperDevice::new(dev)
        .create_buffer(byte_len, usage)
        .unwrap()
}

fn write(dev: &dyn Device, b: &Buffer, offset: u64, data: &[u8]) -> Result<(), ContractError> {
    UpperDevice::new(dev).queue().write_buffer(b, offset, data)
}

/// コールバックが 1 回呼ばれることを確かめて、その結果を返す。
fn map_write_async(
    dev: &dyn Device,
    b: &Buffer,
    offset: u64,
    len: u64,
) -> Result<(), ContractError> {
    let (tx, rx) = mpsc::channel();
    b.map_write_async(
        &UpperDevice::new(dev),
        offset,
        len,
        Box::new(move |result| tx.send(result).unwrap()),
    );
    let result = rx.recv_timeout(Duration::from_secs(10)).expect("callback");
    assert!(rx.try_recv().is_err(), "callback ran twice");
    result
}

fn contents(dev: &dyn Device, b: &Buffer, len: u64) -> Vec<u8> {
    let (tx, rx) = mpsc::channel();
    b.read_async(
        &UpperDevice::new(dev),
        0,
        len,
        Box::new(move |result| tx.send(result).unwrap()),
    );
    rx.recv_timeout(Duration::from_secs(10))
        .expect("callback")
        .unwrap()
}

#[test]
fn map_write_async_maps_in_the_write_direction_and_unmap_releases() {
    let (dev, path) = traced("map");
    let mut buffer = create(&*dev, 32, BufferUsage::MAP_WRITE);

    map_write_async(&*dev, &buffer, 8, 16).unwrap();

    let calls = lines(&path, "memory.map_async");
    assert_eq!(calls.len(), 1, "{calls:?}");
    let words: Vec<&str> = calls[0].split(' ').collect();
    assert_eq!(words[1], "ok", "{words:?}");
    for field in ["write=1", "offset=8", "bytes=16"] {
        assert!(words.contains(&field), "{words:?}");
    }

    let mapped = write(&*dev, &buffer, 0, &[1; 4]);
    assert!(
        matches!(mapped, Err(ContractError::InvalidArgument(_))),
        "{mapped:?}"
    );

    buffer.unmap(&UpperDevice::new(&*dev)).unwrap();
    let calls = lines(&path, "memory.unmap");
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0].split(' ').nth(1), Some("ok"), "{calls:?}");

    write(&*dev, &buffer, 0, &[1; 4]).unwrap();
}

#[test]
fn map_write_async_returns_the_contract_error_as_is() {
    let (dev, _path) = traced("map-err");
    let buffer = create(&*dev, 32, BufferUsage::MAP_WRITE);

    let upper = map_write_async(&*dev, &buffer, 24, 16).expect_err("out of range");

    let (tx, rx) = mpsc::channel();
    dev.memory().map_async(
        buffer.handle(),
        MapMode::Write,
        24,
        16,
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

#[test]
fn unmap_returns_the_contract_error_as_is() {
    let (dev, _path) = traced("unmap-err");
    let other = stub();
    let mut buffer = create(&other, 32, BufferUsage::MAP_WRITE);

    let upper = buffer
        .unmap(&UpperDevice::new(&*dev))
        .expect_err("foreign buffer");
    let direct = dev
        .memory()
        .unmap(buffer.handle_mut())
        .expect_err("foreign buffer");
    assert_eq!(upper, direct);
}

#[test]
fn write_buffer_passes_the_offset_and_bytes_through() {
    let (dev, path) = traced("write");
    let buffer = create(&*dev, 8, BufferUsage::STORAGE);
    let mut expected = contents(&*dev, &buffer, 8);

    write(&*dev, &buffer, 2, &[21, 22, 23, 24]).unwrap();

    expected[2..6].copy_from_slice(&[21, 22, 23, 24]);
    assert_eq!(contents(&*dev, &buffer, 8), expected);

    let calls = lines(&path, "memory.upload");
    assert_eq!(calls.len(), 1, "{calls:?}");
    let words: Vec<&str> = calls[0].split(' ').collect();
    assert_eq!(words[1], "ok", "{words:?}");
    for field in ["offset=2", "bytes=4"] {
        assert!(words.contains(&field), "{words:?}");
    }
    // 別の領域を確保せず、投入もしない。
    assert_eq!(lines(&path, "memory.allocate").len(), 1);
    assert!(lines(&path, "queue.submit").is_empty());
}

#[test]
fn write_buffer_returns_the_contract_error_as_is() {
    let (dev, _path) = traced("write-err");
    let buffer = create(&*dev, 8, BufferUsage::STORAGE);
    let before = contents(&*dev, &buffer, 8);

    let upper = write(&*dev, &buffer, 6, &[1; 4]).expect_err("out of range");
    let direct = dev
        .memory()
        .upload(buffer.handle(), 6, &[1; 4])
        .expect_err("out of range");
    assert_eq!(upper, direct);
    assert!(
        matches!(upper, ContractError::InvalidArgument(_)),
        "{upper:?}"
    );
    assert_eq!(contents(&*dev, &buffer, 8), before);
}
