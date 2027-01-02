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

/// 記録の中の `name` の行がちょうど 1 つで、結果の語 `outcome` と `fields` を持つこと。
fn assert_one_call(path: &std::path::Path, name: &str, outcome: &str, fields: &[&str]) {
    let calls = lines(path, name);
    assert_eq!(calls.len(), 1, "{calls:?}");
    let words: Vec<&str> = calls[0].split(' ').collect();
    assert_eq!(words[1], outcome, "{words:?}");
    for field in fields {
        assert!(words.contains(field), "{words:?}");
    }
}

fn create(dev: &dyn Device, byte_len: u64, usage: BufferUsage) -> Buffer {
    UpperDevice::new(dev)
        .create_buffer(byte_len, usage)
        .unwrap()
}

fn write(dev: &dyn Device, b: &Buffer, offset: u64, data: &[u8]) -> Result<(), ContractError> {
    UpperDevice::new(dev).queue().write_buffer(b, offset, data)
}

/// `map_write_async` を呼び、コールバックが呼ばれることを確かめて結果を返す（2 回の呼び出しは `FnOnce` の型が防ぐ）。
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
    rx.recv_timeout(Duration::from_secs(10)).expect("callback")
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

    assert_one_call(
        &path,
        "memory.map_async",
        "ok",
        &["write=1", "offset=8", "bytes=16"],
    );

    let mapped = write(&*dev, &buffer, 0, &[1; 4]);
    assert!(
        matches!(mapped, Err(ContractError::InvalidArgument(_))),
        "{mapped:?}"
    );

    buffer.unmap(&UpperDevice::new(&*dev)).unwrap();
    assert_one_call(&path, "memory.unmap", "ok", &[]);

    write(&*dev, &buffer, 0, &[1; 4]).unwrap();
}

#[test]
fn map_write_async_returns_the_contract_error_as_is() {
    // 2 つ目は終端が `u64` であふれる範囲。
    for (name, offset, len) in [
        ("map-err-end", 24, 16),
        ("map-err-overflow", u64::MAX - 7, 16),
    ] {
        let (dev, path) = traced(name);
        let buffer = create(&*dev, 32, BufferUsage::MAP_WRITE);

        let upper = map_write_async(&*dev, &buffer, offset, len).expect_err("out of range");

        // 直の呼び出しも記録に載るので、その前に行を数える。
        assert_one_call(
            &path,
            "memory.map_async",
            "InvalidArgument",
            &[
                "write=1",
                &format!("offset={offset}"),
                &format!("bytes={len}"),
            ],
        );

        let (tx, rx) = mpsc::channel();
        dev.memory().map_async(
            buffer.handle(),
            MapMode::Write,
            offset,
            len,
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
}

#[test]
fn unmap_returns_the_contract_error_as_is() {
    let (dev, path) = traced("unmap-err");
    let other = stub();
    let mut buffer = create(&other, 32, BufferUsage::MAP_WRITE);

    let upper = buffer
        .unmap(&UpperDevice::new(&*dev))
        .expect_err("foreign buffer");
    // 直の呼び出しも記録に載るので、その前に行を数える。
    assert_one_call(&path, "memory.unmap", "DeviceMismatch", &[]);
    let direct = dev
        .memory()
        .unmap(buffer.handle_mut())
        .expect_err("foreign buffer");
    assert_eq!(upper, direct);
}

#[test]
fn write_buffer_passes_the_offset_and_bytes_through() {
    let (dev, path) = traced("write");
    let buffer = create(&*dev, 12, BufferUsage::STORAGE);
    let mut expected = contents(&*dev, &buffer, 12);

    write(&*dev, &buffer, 4, &[21, 22, 23, 24]).unwrap();

    expected[4..8].copy_from_slice(&[21, 22, 23, 24]);
    assert_eq!(contents(&*dev, &buffer, 12), expected);

    assert_one_call(&path, "memory.upload", "ok", &["offset=4", "bytes=4"]);
    // 別の領域を確保せず、投入もしない。
    assert_eq!(lines(&path, "memory.allocate").len(), 1);
    assert!(lines(&path, "queue.submit").is_empty());
}

#[test]
fn write_buffer_returns_the_contract_error_as_is() {
    // 2 つ目は終端が `u64` であふれる範囲。3 つ目は範囲の内で、位置が 4 の倍数でない。
    for (name, offset) in [
        ("write-err-end", 8),
        ("write-err-overflow", u64::MAX - 3),
        ("write-err-align", 2),
    ] {
        let (dev, path) = traced(name);
        let buffer = create(&*dev, 8, BufferUsage::STORAGE);
        let before = contents(&*dev, &buffer, 8);

        let upper = write(&*dev, &buffer, offset, &[1; 4]).expect_err("rejected");

        // 直の呼び出しも記録に載るので、その前に行を数える。
        assert_one_call(
            &path,
            "memory.upload",
            "InvalidArgument",
            &[&format!("offset={offset}"), "bytes=4"],
        );

        let direct = dev
            .memory()
            .upload(buffer.handle(), offset, &[1; 4])
            .expect_err("rejected");
        assert_eq!(upper, direct);
        assert!(
            matches!(upper, ContractError::InvalidArgument(_)),
            "{upper:?}"
        );
        assert_eq!(contents(&*dev, &buffer, 8), before);
    }
}

#[test]
fn mapped_range_mut_returns_a_writable_view_of_the_given_range() {
    let (dev, path) = traced("view");
    let mut buffer = create(&*dev, 32, BufferUsage::MAP_WRITE);
    map_write_async(&*dev, &buffer, 8, 16).unwrap();
    let upper = UpperDevice::new(&*dev);

    let mut view = buffer.mapped_range_mut(&upper, 16, 4).unwrap();
    assert_eq!(view.len(), 4);
    view.copy_from_slice(&[1, 2, 3, 4]).unwrap();
    assert_one_call(
        &path,
        "memory.mapped_range_mut",
        "ok",
        &["offset=16", "bytes=4"],
    );

    drop(view);
    buffer.unmap(&upper).unwrap();
}

#[test]
fn mapped_range_mut_returns_the_contract_error_as_is() {
    // 名前、対応付けるか、ビューの位置、長さ。対応付ける範囲は 8 から 16 バイト。
    for (name, map, offset, len) in [
        ("view-err-unmapped", false, 8, 4),
        ("view-err-outside", true, 16, 16),
        ("view-err-overflow", true, u64::MAX - 7, 16),
    ] {
        let (dev, path) = traced(name);
        let mut buffer = create(&*dev, 32, BufferUsage::MAP_WRITE);
        if map {
            map_write_async(&*dev, &buffer, 8, 16).unwrap();
        }

        let upper = buffer
            .mapped_range_mut(&UpperDevice::new(&*dev), offset, len)
            .map(|view| view.len())
            .expect_err(name);

        // 直の呼び出しも記録に載るので、その前に行を数える。
        assert_one_call(
            &path,
            "memory.mapped_range_mut",
            "InvalidArgument",
            &[&format!("offset={offset}"), &format!("bytes={len}")],
        );
        let direct = dev
            .memory()
            .mapped_range_mut(buffer.handle_mut(), offset, len)
            .map(|view| view.len())
            .expect_err(name);
        assert_eq!(upper, direct);
    }
}

#[test]
fn mapped_range_mut_on_another_device_returns_the_contract_error_as_is() {
    let owner = stub();
    let other = stub();
    let mut buffer = create(&owner, 32, BufferUsage::MAP_WRITE);
    map_write_async(&owner, &buffer, 0, 16).unwrap();

    let upper = buffer
        .mapped_range_mut(&UpperDevice::new(&other), 0, 4)
        .map(|view| view.len())
        .expect_err("device mismatch");
    let direct = other
        .memory()
        .mapped_range_mut(buffer.handle_mut(), 0, 4)
        .map(|view| view.len())
        .expect_err("device mismatch");

    assert_eq!(upper, direct);
    assert!(matches!(upper, ContractError::DeviceMismatch), "{upper:?}");
}

#[test]
fn unmap_is_rejected_after_a_view_is_forgotten() {
    let dev = stub();
    let mut buffer = create(&dev, 32, BufferUsage::MAP_WRITE);
    map_write_async(&dev, &buffer, 0, 16).unwrap();
    let upper = UpperDevice::new(&dev);

    std::mem::forget(buffer.mapped_range_mut(&upper, 0, 4).unwrap());

    let through_upper = buffer.unmap(&upper).expect_err("view is alive");
    let direct = dev
        .memory()
        .unmap(buffer.handle_mut())
        .expect_err("view is alive");
    assert_eq!(through_upper, direct);
}

/// 記録の中の、device の操作の行の名前の列。
fn call_names(path: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .expect("read")
        .lines()
        .filter_map(|line| line.split(' ').next())
        .filter(|name| name.contains('.'))
        .map(str::to_owned)
        .collect()
}

#[test]
fn write_buffer_with_writes_only_through_finish() {
    let (dev, path) = traced("staging");
    let buffer = create(&*dev, 8, BufferUsage::UPLOAD);
    let upper = UpperDevice::new(&*dev);
    let queue = upper.queue();

    let mut write = queue.write_buffer_with(&buffer, 4, 4).unwrap();
    write.copy_from_slice(&[1, 2, 3, 4]).unwrap();
    write.finish().unwrap();

    assert_one_call(
        &path,
        "memory.write_buffer_with",
        "ok",
        &["offset=4", "bytes=4"],
    );
    assert_one_call(
        &path,
        "memory.finish_buffer_write",
        "ok",
        &["offset=4", "bytes=4"],
    );
    // 確保は作成の 1 回だけで、`upload` も投入も無い。
    assert_eq!(
        call_names(&path),
        [
            "memory.allocate",
            "memory.write_buffer_with",
            "memory.finish_buffer_write",
        ]
    );
    assert_eq!(contents(&*dev, &buffer, 8), [0, 0, 0, 0, 1, 2, 3, 4]);
}

#[test]
fn write_buffer_with_dropped_without_finish_changes_nothing() {
    let dev = stub();
    let buffer = create(&dev, 8, BufferUsage::UPLOAD);
    write(&dev, &buffer, 0, &[7; 8]).unwrap();

    {
        let queue = UpperDevice::new(&dev).queue();
        let mut staged = queue.write_buffer_with(&buffer, 0, 8).unwrap();
        staged.copy_from_slice(&[1; 8]).unwrap();
    }

    assert_eq!(contents(&dev, &buffer, 8), [7; 8]);
}

#[test]
fn write_buffer_with_returns_the_contract_error_as_is() {
    // 名前、用途、位置、大きさ。バッファは 16 バイト。
    for (name, usage, offset, size) in [
        ("staging-err-range", BufferUsage::UPLOAD, 12, 8),
        ("staging-err-overflow", BufferUsage::UPLOAD, u64::MAX - 3, 8),
        ("staging-err-offset", BufferUsage::UPLOAD, 2, 4),
        ("staging-err-size", BufferUsage::UPLOAD, 0, 2),
        ("staging-err-usage", BufferUsage::STORAGE, 0, 4),
    ] {
        let (dev, path) = traced(name);
        let buffer = create(&*dev, 16, usage);

        let upper = UpperDevice::new(&*dev)
            .queue()
            .write_buffer_with(&buffer, offset, size)
            .map(|staged| staged.len())
            .expect_err(name);

        // 直の呼び出しも記録に載るので、その前に行を数える。
        assert_one_call(
            &path,
            "memory.write_buffer_with",
            "InvalidArgument",
            &[&format!("offset={offset}"), &format!("bytes={size}")],
        );
        let direct = dev
            .memory()
            .write_buffer_with(buffer.handle(), offset, size)
            .map(|staged| staged.len())
            .expect_err(name);
        assert_eq!(upper, direct, "{name}");
    }
}

#[test]
fn write_buffer_with_on_another_device_returns_the_contract_error_as_is() {
    let owner = stub();
    let other = stub();
    let buffer = create(&owner, 16, BufferUsage::UPLOAD);

    let upper = UpperDevice::new(&other)
        .queue()
        .write_buffer_with(&buffer, 0, 4)
        .map(|staged| staged.len())
        .expect_err("device mismatch");
    let direct = other
        .memory()
        .write_buffer_with(buffer.handle(), 0, 4)
        .map(|staged| staged.len())
        .expect_err("device mismatch");

    assert_eq!(upper, direct);
    assert!(matches!(upper, ContractError::DeviceMismatch), "{upper:?}");
}

#[test]
fn finish_returns_the_contract_error_when_the_buffer_is_mapped_in_between() {
    let dev = stub();
    let buffer = create(&dev, 16, BufferUsage::UPLOAD | BufferUsage::MAP_WRITE);
    write(&dev, &buffer, 0, &[7; 16]).unwrap();
    let upper_queue = UpperDevice::new(&dev).queue();

    let mut through_upper = upper_queue.write_buffer_with(&buffer, 0, 4).unwrap();
    let mut direct = dev
        .memory()
        .write_buffer_with(buffer.handle(), 0, 4)
        .unwrap();
    through_upper.copy_from_slice(&[1; 4]).unwrap();
    direct.copy_from_slice(&[1; 4]).unwrap();
    map_write_async(&dev, &buffer, 0, 16).unwrap();

    let upper = through_upper.finish().expect_err("mapped");
    assert_eq!(upper, direct.finish().expect_err("mapped"));
    assert!(
        matches!(upper, ContractError::InvalidArgument(_)),
        "{upper:?}"
    );

    let mut buffer = buffer;
    buffer.unmap(&UpperDevice::new(&dev)).unwrap();
    assert_eq!(contents(&dev, &buffer, 16), [7; 16]);
}
