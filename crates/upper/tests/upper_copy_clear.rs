//! 上の層の記録先のコピー・クリアが、渡した値と下-1 の戻り値をそのまま受け渡すことの統合テスト（TASK-2394）。
//!
//! `StubDevice` は引数を見ず `Unsupported` を返すので、ほかの戻り値は `Scripted` で差し替える。
//! 引数と呼び出しの回数は、呼び出しの記録で見る。

#[macro_use]
#[path = "../../core/tests/common/residency_ops_stub.rs"]
mod residency_ops_stub;

#[macro_use]
#[path = "../../core/tests/common/memory_report_ops_stub.rs"]
mod memory_report_ops_stub;

#[macro_use]
#[path = "../../core/tests/common/placement_ops.rs"]
mod placement_ops;

#[macro_use]
#[path = "../../core/tests/common/map_ops_stub.rs"]
mod map_ops_stub;

use std::time::{SystemTime, UNIX_EPOCH};

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceRequest, Profile,
};
use fandhe_silicon_core::device_descriptor::Trace;
use fandhe_silicon_core::device_trace::__backend_begin_trace;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{CommandEncoder, CommandQueue};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MemoryOps};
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

/// `StubDevice` に呼び出しの記録を付ける。
fn traced(test: &str) -> (Box<dyn Device>, std::path::PathBuf) {
    traced_with(test, Box::new(stub()))
}

/// 呼び出しの記録を付けた device と、記録の置き場。置き場は実行ごとに新しく作る（`target` の中に残る）。
fn traced_with(test: &str, inner: Box<dyn Device>) -> (Box<dyn Device>, std::path::PathBuf) {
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
    (
        __backend_scoped_with_trace(inner, trace),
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

/// 別の device のバッファ。`create` で作るバッファと識別子が重ならないように、先に 2 つ確保する。
fn create_foreign() -> Buffer {
    let other = stub();
    let _first = create(&other);
    let _second = create(&other);
    create(&other)
}

/// コピーとクリアの戻り値を差し替えた device。ほかは `StubDevice` へ渡す。
struct Scripted {
    inner: StubDevice,
    memory: ScriptedMemory,
}

impl Scripted {
    fn new(result: Result<(), ContractError>) -> Self {
        Self {
            inner: stub(),
            memory: ScriptedMemory { result },
        }
    }
}

impl Capabilities for Scripted {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.inner.query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.inner.limits()
    }
}

impl Device for Scripted {
    fn errors(&self) -> &fandhe_silicon_core::error_scope::ErrorRouter {
        self.inner.errors()
    }

    fn internal_counters(&self) -> fandhe_silicon_core::allocator_report::InternalCounters {
        self.inner.internal_counters()
    }

    fn allocator_report(&self) -> fandhe_silicon_core::allocator_report::AllocatorReport {
        self.inner.allocator_report()
    }

    fn backend(&self) -> BackendKind {
        self.inner.backend()
    }

    fn ownership(&self) -> &DeviceOwnership {
        self.inner.ownership()
    }

    fn generation(&self) -> u64 {
        self.inner.generation()
    }

    fn memory(&self) -> &dyn MemoryOps {
        &self.memory
    }

    fn queue(&self) -> &dyn CommandQueue {
        self.inner.queue()
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        self.inner.diagnostics()
    }
}

/// コピーとクリアが `result` を返す `MemoryOps`。引数は見ない。
struct ScriptedMemory {
    result: Result<(), ContractError>,
}

impl MemoryOps for ScriptedMemory {
    residency_ops_stub!();
    memory_report_ops_stub!();
    placement_ops_stub!();
    map_ops_stub!();
    staging_ops_stub!();

    fn copy_buffer_to_buffer(
        &self,
        _: &mut CommandEncoder,
        _: &BufferHandle,
        _: u64,
        _: &BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<(), ContractError> {
        self.result.clone()
    }

    fn clear_buffer(
        &self,
        _: &mut CommandEncoder,
        _: &BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<(), ContractError> {
        self.result.clone()
    }

    fn allocate(&self, _: u64, _: BufferUsage) -> Result<BufferHandle, ContractError> {
        unreachable!()
    }

    fn allocate_transient(&self, _: u64, _: BufferUsage) -> Result<BufferHandle, ContractError> {
        unreachable!()
    }

    fn upload(&self, _: &BufferHandle, _: u64, _: &[u8]) -> Result<(), ContractError> {
        unreachable!()
    }

    #[cfg(feature = "native-blocking-wait")]
    fn download_blocking(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<Vec<u8>, ContractError> {
        unreachable!()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn download_async(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
        _: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
    ) {
        unreachable!()
    }

    #[cfg(target_arch = "wasm32")]
    fn download_async(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
        _: Box<dyn FnOnce(Result<Vec<u8>, ContractError>)>,
    ) {
        unreachable!()
    }

    fn free(&self, _: BufferHandle) {
        unreachable!()
    }

    fn destroy(&self, _: BufferHandle) {
        unreachable!()
    }
}

/// 差し替える戻り値。文字列は、上の層が作り直した値と区別できる固有のものにする。
fn scripted_results() -> [Result<(), ContractError>; 3] {
    [
        Ok(()),
        Err(ContractError::DeviceMismatch),
        Err(ContractError::InvalidArgument(
            "scripted value 19532".to_owned(),
        )),
    ]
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

#[test]
fn copy_buffer_to_buffer_returns_each_contract_value_as_is() {
    for (case, expected) in scripted_results().into_iter().enumerate() {
        let (dev, path) = traced_with(
            &format!("copy-scripted-{case}"),
            Box::new(Scripted::new(expected.clone())),
        );
        let plain = stub();
        let src = create(&plain);
        let dst = create(&plain);
        let mut encoder = UpperDevice::new(&*dev).queue().create_command_encoder();

        let upper = encoder.copy_buffer_to_buffer(&src, 4, &dst, 8, 16);

        assert_eq!(upper, expected);
        assert_one_call(&path, "memory.copy_buffer_to_buffer", &[]);
    }
}

#[test]
fn clear_buffer_returns_each_contract_value_as_is() {
    for (case, expected) in scripted_results().into_iter().enumerate() {
        let (dev, path) = traced_with(
            &format!("clear-scripted-{case}"),
            Box::new(Scripted::new(expected.clone())),
        );
        let buffer = create(&stub());
        let mut encoder = UpperDevice::new(&*dev).queue().create_command_encoder();

        let upper = encoder.clear_buffer(&buffer, 4, 16);

        assert_eq!(upper, expected);
        assert_one_call(&path, "memory.clear_buffer", &[]);
    }
}

#[test]
fn copy_buffer_to_buffer_does_not_check_the_arguments_itself() {
    // (名前, src が別の device, dst が別の device, src_offset, dst_offset, size)
    let cases = [
        ("foreign-src", true, false, 0, 0, 16),
        ("foreign-dst", false, true, 0, 0, 16),
        ("out-of-range", false, false, 60, 56, 32),
        ("overflow", false, false, u64::MAX, u64::MAX - 1, 2),
    ];
    for (name, foreign_src, foreign_dst, src_offset, dst_offset, size) in cases {
        let (dev, path) = traced(&format!("copy-{name}"));
        let pick = |foreign: bool| {
            if foreign {
                create_foreign()
            } else {
                create(&*dev)
            }
        };
        let src = pick(foreign_src);
        let dst = pick(foreign_dst);
        assert_ne!(src.handle().__backend_id(), dst.handle().__backend_id());
        let queue = UpperDevice::new(&*dev).queue();
        let mut encoder = queue.create_command_encoder();

        let upper = encoder.copy_buffer_to_buffer(&src, src_offset, &dst, dst_offset, size);

        // 直の呼び出しも記録に載るので、その前に行を数える。
        assert_one_call(
            &path,
            "memory.copy_buffer_to_buffer",
            &[
                format!("src={}", src.handle().__backend_id()),
                format!("src_offset={src_offset}"),
                format!("dst={}", dst.handle().__backend_id()),
                format!("dst_offset={dst_offset}"),
                format!("bytes={size}"),
            ],
        );

        let mut direct_encoder = dev.queue().create_encoder();
        let direct = dev.memory().copy_buffer_to_buffer(
            &mut direct_encoder,
            src.handle(),
            src_offset,
            dst.handle(),
            dst_offset,
            size,
        );
        assert_eq!(upper, direct, "{name}");

        queue.submit(encoder.finish()).expect("submit");
    }
}

#[test]
fn clear_buffer_does_not_check_the_arguments_itself() {
    // (名前, 別の device, offset, size)
    let cases = [
        ("foreign", true, 0, 16),
        ("out-of-range", false, 60, 32),
        ("overflow", false, u64::MAX, 2),
    ];
    for (name, foreign, offset, size) in cases {
        let (dev, path) = traced(&format!("clear-{name}"));
        let buffer = if foreign {
            create_foreign()
        } else {
            create(&*dev)
        };
        let queue = UpperDevice::new(&*dev).queue();
        let mut encoder = queue.create_command_encoder();

        let upper = encoder.clear_buffer(&buffer, offset, size);

        // 直の呼び出しも記録に載るので、その前に行を数える。
        assert_one_call(
            &path,
            "memory.clear_buffer",
            &[
                format!("buffer={}", buffer.handle().__backend_id()),
                format!("offset={offset}"),
                format!("bytes={size}"),
            ],
        );

        let mut direct_encoder = dev.queue().create_encoder();
        let direct = dev
            .memory()
            .clear_buffer(&mut direct_encoder, buffer.handle(), offset, size);
        assert_eq!(upper, direct, "{name}");

        queue.submit(encoder.finish()).expect("submit");
    }
}
