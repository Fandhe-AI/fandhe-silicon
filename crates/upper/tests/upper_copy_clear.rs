//! 上の層の記録先のコピー・クリアが、渡した値と下-1 の戻り値をそのまま受け渡すことの統合テスト（TASK-2394）。

use std::time::{SystemTime, UNIX_EPOCH};

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::device_descriptor::Trace;
use fandhe_silicon_core::device_trace::__backend_begin_trace;
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::scoped_device::__backend_scoped_with_trace;
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_upper::{Buffer, UpperDevice};

/// 呼び出しの記録を付けた device と、記録の置き場。置き場は実行ごとに新しく作る（`target` の中に残る）。
fn traced(test: &str) -> (Box<dyn Device>, std::path::PathBuf) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "upper-copy-clear-{test}-{}-{nanos}",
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

/// 記録の中の `name` の行がちょうど 1 つで、`fields` を持つこと。
fn assert_one_call(path: &std::path::Path, name: &str, fields: &[String]) {
    let text = std::fs::read_to_string(path).expect("read");
    let calls: Vec<&str> = text
        .lines()
        .filter(|line| line.split(' ').next() == Some(name))
        .collect();
    assert_eq!(calls.len(), 1, "{calls:?}");
    let words: Vec<&str> = calls[0].split(' ').collect();
    for field in fields {
        assert!(words.contains(&field.as_str()), "{field}: {words:?}");
    }
}

fn create(dev: &dyn Device) -> Buffer {
    UpperDevice::new(dev)
        .create_buffer(64, BufferUsage::STORAGE)
        .unwrap()
}

#[test]
fn copy_buffer_to_buffer_passes_the_arguments_and_returns_the_contract_value() {
    let (dev, path) = traced("copy");
    let src = create(&*dev);
    let dst = create(&*dev);
    let mut encoder = UpperDevice::new(&*dev).queue().create_command_encoder();

    let upper = encoder.copy_buffer_to_buffer(&src, 4, &dst, 8, 16);

    // 直の呼び出しも記録に載るので、その前に行を数える。
    assert_one_call(
        &path,
        "memory.copy_buffer_to_buffer",
        &[
            format!("src={}", src.handle().__backend_id()),
            "src_offset=4".to_owned(),
            format!("dst={}", dst.handle().__backend_id()),
            "dst_offset=8".to_owned(),
            "bytes=16".to_owned(),
        ],
    );

    let mut direct_encoder = dev.queue().create_encoder();
    let direct = dev.memory().copy_buffer_to_buffer(
        &mut direct_encoder,
        src.handle(),
        4,
        dst.handle(),
        8,
        16,
    );
    assert_eq!(upper, direct);
}

#[test]
fn clear_buffer_passes_the_arguments_and_returns_the_contract_value() {
    let (dev, path) = traced("clear");
    let buffer = create(&*dev);
    let mut encoder = UpperDevice::new(&*dev).queue().create_command_encoder();

    let upper = encoder.clear_buffer(&buffer, 4, 16);

    // 直の呼び出しも記録に載るので、その前に行を数える。
    assert_one_call(
        &path,
        "memory.clear_buffer",
        &[
            format!("buffer={}", buffer.handle().__backend_id()),
            "offset=4".to_owned(),
            "bytes=16".to_owned(),
        ],
    );

    let mut direct_encoder = dev.queue().create_encoder();
    let direct = dev
        .memory()
        .clear_buffer(&mut direct_encoder, buffer.handle(), 4, 16);
    assert_eq!(upper, direct);
}
