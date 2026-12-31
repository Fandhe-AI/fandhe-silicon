//! 読み戻しの試験 `upper_buffer_read` と `upper_buffer_read_blocking` が共に使う補助（TASK-2391）。

use std::time::{SystemTime, UNIX_EPOCH};

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::device_descriptor::Trace;
use fandhe_silicon_core::device_trace::__backend_begin_trace;
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::scoped_device::__backend_scoped_with_trace;
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_upper::{Buffer, UpperDevice};

pub const DATA: [u8; 8] = [10, 11, 12, 13, 14, 15, 16, 17];

/// 呼び出しの記録を付けた device と、記録の置き場。置き場は実行ごとに新しく作る（`target` の中に残る）。
pub fn traced(test: &str) -> (Box<dyn Device>, std::path::PathBuf) {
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
pub fn filled(dev: &dyn Device) -> Buffer {
    let buffer = UpperDevice::new(dev)
        .create_buffer(8, BufferUsage::STORAGE)
        .unwrap();
    dev.memory().upload(buffer.handle(), 0, &DATA).unwrap();
    buffer
}

/// 記録の中の、名前が `name` の行。
pub fn lines(path: &std::path::Path, name: &str) -> Vec<String> {
    std::fs::read_to_string(path)
        .expect("read")
        .lines()
        .filter(|line| line.split(' ').next() == Some(name))
        .map(str::to_owned)
        .collect()
}

/// 行が、結果の語 `outcome` と、渡した範囲を持つこと。
pub fn assert_range(line: &str, outcome: &str, offset: u64, len: u64) {
    let words: Vec<&str> = line.split(' ').collect();
    assert_eq!(words[1], outcome, "{line}");
    assert!(
        words.contains(&format!("offset={offset}").as_str()),
        "{line}"
    );
    assert!(words.contains(&format!("bytes={len}").as_str()), "{line}");
}
