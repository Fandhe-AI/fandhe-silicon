//! 上の層の `Queue::write_buffer` と `StagingWrite::finish` の後に投入したコピーが、書いた内容を読むことの統合テスト（TASK-2391）。
//!
//! `StubDevice` はコピーを `Unsupported` で返すので、記録した分を `submit` の呼び出しの中で実行する `Deferred` で包む。
//! 記録の時点では実行しないので、投入の後へ遅れた書き込みは、コピーの結果に現れない。

#[macro_use]
#[path = "../../core/tests/common/residency_ops_stub.rs"]
mod residency_ops_stub;

#[macro_use]
#[path = "../../core/tests/common/memory_report_ops_stub.rs"]
mod memory_report_ops_stub;

#[macro_use]
#[path = "../../core/tests/common/placement_ops.rs"]
mod placement_ops;

// このファイルが持つ `staging_ops_stub!` は使わない（値を返す口は `StubDevice` へ渡す）。
#[allow(unused_macros)]
#[macro_use]
#[path = "../../core/tests/common/map_ops_stub.rs"]
mod map_ops_stub;

use std::sync::{Mutex, mpsc};

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{CompletionState, ContractError};
use fandhe_silicon_core::execution::{
    Binding, CommandEncoder, CommandQueue, ConstantBinding, ImportedSemaphoreHandle,
    PipelineHandle, SubmitToken, ThreadgroupMemory,
};
use fandhe_silicon_core::memory::{
    __BackendStagingRegion, BufferHandle, BufferUsage, MemoryOps, ResidencySetHandle, StagingWrite,
};
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_upper::{Buffer, Queue, UpperDevice};

/// 記録した 1 つのコピー。
struct Copy {
    encoder: u64,
    src: BufferHandle,
    src_offset: u64,
    dst: BufferHandle,
    dst_offset: u64,
    size: u64,
}

/// コピーを投入の時に実行する試験用の device。ほかは `StubDevice` へ渡す。
struct Deferred {
    inner: StubDevice,
    recorded: Mutex<Vec<Copy>>,
}

impl Deferred {
    fn new() -> Self {
        Self {
            inner: StubDevice::new(DeviceRequest {
                backend: BackendKind::Metal,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::Shared,
            }),
            recorded: Mutex::new(Vec::new()),
        }
    }

    /// `encoder` に記録したコピーを、記録した順に、いまの内容で実行する。
    fn execute(&self, encoder: u64) {
        let (run, rest): (Vec<Copy>, Vec<Copy>) = self
            .recorded
            .lock()
            .unwrap()
            .drain(..)
            .partition(|c| c.encoder == encoder);
        self.recorded.lock().unwrap().extend(rest);
        for c in run {
            let (tx, rx) = mpsc::channel();
            self.inner.memory().download_async(
                &c.src,
                c.src_offset,
                c.size,
                Box::new(move |r| tx.send(r).unwrap()),
            );
            let bytes = rx.try_recv().unwrap().unwrap();
            self.inner
                .memory()
                .upload(&c.dst, c.dst_offset, &bytes)
                .unwrap();
        }
    }
}

/// 同じ確保を指すハンドルを作る。`BufferHandle` は `Clone` を持たず、記録は借りた値より長く生きる。
fn same(h: &BufferHandle) -> BufferHandle {
    BufferHandle::__backend_new(
        h.__backend_generation(),
        h.__backend_id(),
        h.__backend_device_id(),
        h.size(),
        h.usage(),
    )
}

impl Capabilities for Deferred {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.inner.query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.inner.limits()
    }
}

impl Device for Deferred {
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
        self
    }

    fn queue(&self) -> &dyn CommandQueue {
        self
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        self.inner.diagnostics()
    }
}

impl MemoryOps for Deferred {
    residency_ops_stub!();
    memory_report_ops_stub!();
    placement_ops_stub!();
    map_ops_stub!();

    fn copy_buffer_to_buffer(
        &self,
        encoder: &mut CommandEncoder,
        src: &BufferHandle,
        src_offset: u64,
        dst: &BufferHandle,
        dst_offset: u64,
        size: u64,
    ) -> Result<(), ContractError> {
        self.recorded.lock().unwrap().push(Copy {
            encoder: encoder.__backend_id(),
            src: same(src),
            src_offset,
            dst: same(dst),
            dst_offset,
            size,
        });
        Ok(())
    }

    fn clear_buffer(
        &self,
        _: &mut CommandEncoder,
        _: &BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<(), ContractError> {
        unreachable!()
    }

    fn allocate(&self, byte_len: u64, usage: BufferUsage) -> Result<BufferHandle, ContractError> {
        self.inner.memory().allocate(byte_len, usage)
    }

    fn allocate_transient(&self, _: u64, _: BufferUsage) -> Result<BufferHandle, ContractError> {
        unreachable!()
    }

    fn upload(&self, dst: &BufferHandle, at: u64, bytes: &[u8]) -> Result<(), ContractError> {
        self.inner.memory().upload(dst, at, bytes)
    }

    fn write_buffer_with<'a>(
        &'a self,
        dst: &'a BufferHandle,
        dst_offset: u64,
        size: u64,
    ) -> Result<StagingWrite<'a>, ContractError> {
        self.inner.memory().write_buffer_with(dst, dst_offset, size)
    }

    // `write_buffer_with` が返す値は `StubDevice` の口へ確定するので、ここは通らない。
    fn finish_buffer_write(
        &self,
        _: &BufferHandle,
        _: u64,
        _: __BackendStagingRegion,
    ) -> Result<(), ContractError> {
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
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
    ) {
        self.inner
            .memory()
            .download_async(src, src_offset, byte_len, callback);
    }

    #[cfg(target_arch = "wasm32")]
    fn download_async(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>)>,
    ) {
        self.inner
            .memory()
            .download_async(src, src_offset, byte_len, callback);
    }

    fn free(&self, buffer: BufferHandle) {
        self.inner.memory().free(buffer);
    }

    fn destroy(&self, buffer: BufferHandle) {
        self.inner.memory().destroy(buffer);
    }
}

impl CommandQueue for Deferred {
    fn create_encoder(&self) -> CommandEncoder {
        self.inner.queue().create_encoder()
    }

    fn submit(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        let encoder = commands.__backend_id();
        let token = self.inner.queue().submit(commands, wait)?;
        self.execute(encoder);
        Ok(token)
    }

    fn submit_many(
        &self,
        _: Vec<CommandEncoder>,
        _: &[SubmitToken],
        _: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        unreachable!()
    }

    fn submit_with_residency_sets(
        &self,
        _: Vec<CommandEncoder>,
        _: &[SubmitToken],
        _: &[ImportedSemaphoreHandle],
        _: &[&ResidencySetHandle],
    ) -> Result<SubmitToken, ContractError> {
        unreachable!()
    }

    fn poll(&self, _: SubmitToken) -> CompletionState {
        unreachable!()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn on_complete(&self, _: SubmitToken, _: Box<dyn FnOnce(CompletionState) + Send>) {
        unreachable!()
    }

    #[cfg(target_arch = "wasm32")]
    fn on_complete(&self, _: SubmitToken, _: Box<dyn FnOnce(CompletionState)>) {
        unreachable!()
    }

    #[cfg(feature = "native-blocking-wait")]
    fn wait_blocking(
        &self,
        _: SubmitToken,
        _: Option<std::time::Duration>,
    ) -> Result<(), ContractError> {
        unreachable!()
    }

    fn dispatch_ex(
        &self,
        _: &mut CommandEncoder,
        _: &PipelineHandle,
        _: &[Binding<'_>],
        _: &[ConstantBinding<'_>],
        _: [u32; 3],
        _: [u32; 3],
        _: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        unreachable!()
    }

    fn max_buffer_bytes(&self) -> u64 {
        unreachable!()
    }
}

fn contents(dev: &Deferred, buffer: &Buffer) -> Vec<u8> {
    let (tx, rx) = mpsc::channel();
    buffer.read_async(
        &UpperDevice::new(dev),
        0,
        8,
        Box::new(move |r| tx.send(r).unwrap()),
    );
    rx.try_recv().unwrap().unwrap()
}

/// `write` で前の内容を書いてコピーを投入し、次の内容を書いてから別のコピーを投入する。
/// 先のコピーは前の内容を、後のコピーは次の内容を読むことを確かめる。
fn later_submission_reads_the_write(write: impl Fn(&Queue<'_>, &Buffer, [u8; 8])) {
    const OLD: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 8];
    const NEW: [u8; 8] = [11, 12, 13, 14, 15, 16, 17, 18];

    let dev = Deferred::new();
    let upper = UpperDevice::new(&dev);
    let queue = upper.queue();
    let create = || upper.create_buffer(8, BufferUsage::UPLOAD).unwrap();
    let (src, before, after) = (create(), create(), create());
    let submit_copy = |dst: &Buffer| {
        let mut encoder = queue.create_command_encoder();
        encoder.copy_buffer_to_buffer(&src, 0, dst, 0, 8).unwrap();
        let commands = encoder.finish();
        // 記録しただけでは実行しない。
        assert_eq!(contents(&dev, dst), [0; 8]);
        queue.submit(commands).unwrap();
    };

    write(&queue, &src, OLD);
    submit_copy(&before);
    write(&queue, &src, NEW);
    submit_copy(&after);

    assert_eq!(contents(&dev, &before), OLD);
    assert_eq!(contents(&dev, &after), NEW);
}

#[test]
fn a_copy_submitted_after_write_buffer_reads_the_written_bytes() {
    later_submission_reads_the_write(|queue, buffer, data| {
        queue.write_buffer(buffer, 0, &data).unwrap();
    });
}

#[test]
fn a_copy_submitted_after_finish_reads_the_written_bytes() {
    later_submission_reads_the_write(|queue, buffer, data| {
        let mut write = queue.write_buffer_with(buffer, 0, 8).unwrap();
        write.copy_from_slice(&data).unwrap();
        write.finish().unwrap();
    });
}
