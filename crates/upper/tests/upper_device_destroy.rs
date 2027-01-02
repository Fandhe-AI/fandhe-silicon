//! 上の層の `UpperDevice::destroy` が下の層の device の破棄を 1 回呼ぶことの統合テスト（TASK-2386）。
//!
//! 試験用の device に呼び出しの記録を付け、記録の `device.destroy` の行を数える。GPU は要らない。

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::device_descriptor::Trace;
use fandhe_silicon_core::device_trace::__backend_begin_trace;
use fandhe_silicon_core::scoped_device::__backend_scoped_with_trace;
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_upper::UpperDevice;

/// 呼び出しの記録を付けた device と、記録の置き場。置き場は実行ごとに新しく作る（`target` の中に残る）。
fn traced(test: &str) -> (Box<dyn Device>, PathBuf) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "upper-device-destroy-{test}-{}-{nanos}",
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

/// 記録の中の `device.destroy` の行の数。
fn destroy_lines(path: &Path) -> usize {
    std::fs::read_to_string(path)
        .expect("read")
        .lines()
        .filter(|line| line.split(' ').next() == Some("device.destroy"))
        .count()
}

#[test]
fn destroy_calls_the_device_destroy_exactly_once() {
    let (device, path) = traced("once");
    let upper = UpperDevice::new(&*device);
    let _ = upper.poll();
    assert_eq!(destroy_lines(&path), 0);

    UpperDevice::destroy(device);
    assert_eq!(destroy_lines(&path), 1);
}

#[test]
fn dropping_the_box_records_no_destroy() {
    let (device, path) = traced("drop-box");
    drop(device);
    assert_eq!(destroy_lines(&path), 0);
}

#[test]
fn dropping_the_upper_values_records_no_destroy() {
    let (device, path) = traced("drop-upper");
    {
        let upper = UpperDevice::new(&*device);
        let _queue = upper.queue();
    }
    assert_eq!(destroy_lines(&path), 0);
}
