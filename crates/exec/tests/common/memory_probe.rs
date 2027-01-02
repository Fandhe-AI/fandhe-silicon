//! 下-2 が device の buffer に触れる呼び出しを記録し、失敗を差し込む試験用の device（TASK-260）。
//!
//! core の `StubDevice` を包む。`StubDevice` が照らさない用途（`DOWNLOAD`・`UPLOAD`）も、core の
//! `validate_usage_for_role` で照らす。feature `native-blocking-wait` のビルドにだけ在る。

#[macro_use]
#[path = "../../../core/tests/common/placement_ops.rs"]
mod placement_ops;

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{CommandEncoder, CommandQueue};
use fandhe_silicon_core::memory::{
    __BackendStagingRegion, BufferHandle, BufferUsage, MapMode, MappedRange, MappedRangeMut,
    MemoryOps, StagingWrite, UsageRole, validate_allocation_size, validate_usage_for_role,
};
use fandhe_silicon_core::native_kernel::{NativeKernelOps, NativeKernelRequest};
use fandhe_silicon_core::stub_device::StubDevice;
use std::cell::{Cell, RefCell};

/// 記録した `MemoryOps` の呼び出し。buffer は `BufferHandle` の番地ではなく背後実装の識別子で持つ。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemCall {
    /// `download_blocking`。
    Download {
        buffer: u64,
        offset: u64,
        byte_len: u64,
    },
    /// `upload`。
    Upload {
        buffer: u64,
        offset: u64,
        byte_len: u64,
    },
    /// ほかの操作（確保・解放・コピー・クリア・`download_async`）。
    Other(&'static str),
}

/// 偽のカーネルの口が書く値。
#[derive(Clone, Debug, Default)]
pub struct KernelScript {
    /// 出力の buffer の先頭へ書くバイト列。空なら書かない。
    pub output: Vec<u8>,
    /// 印の buffer へ書く値。`None` なら書かない。
    pub marker: Option<u32>,
}

/// 偽のカーネルの口が受けた 1 回の呼び出し。中身は書く前の値。
#[derive(Clone, Debug)]
pub struct KernelRun {
    pub request: NativeKernelRequest,
    pub inputs: Vec<Vec<u8>>,
    pub output: Vec<u8>,
    pub marker: Vec<u8>,
    /// 入力・出力・印の順の用途。
    pub usages: Vec<BufferUsage>,
}

/// 呼び出しを記録し、失敗を差し込む試験用の device。
pub struct MemoryProbe {
    inner: StubDevice,
    recording: Cell<bool>,
    calls: RefCell<Vec<MemCall>>,
    queue_calls: Cell<u32>,
    /// 記録を始めてから何番目の呼び出しを、どの値で失敗させるか。
    fail_at: RefCell<Option<(usize, ContractError)>>,
    /// `download_blocking` の返すバイト列の長さを差し替える。
    readback_len: Cell<Option<usize>>,
    /// `Some` のとき、`native_kernels()` を持ち、この値を書く。
    kernels: RefCell<Option<KernelScript>>,
    runs: RefCell<Vec<KernelRun>>,
    /// `Some` のとき、どの鍵の問合せにもこの値を返す。
    answer: Cell<Option<CapabilityQuery>>,
    /// `Some` のとき、この鍵の能力の問合せにだけ `answer` より先にこの値を返す。
    key_answer: Cell<Option<(FeatureId, CapabilityQuery)>>,
    /// 確保して、まだ解放していない buffer の数。
    live: Cell<usize>,
    /// `Some` のとき、`StubDevice` の上限の表の代わりにこれを返し、確保の大きさを照らす。
    limits: Option<LimitsTable>,
}

impl MemoryProbe {
    /// 能力の問合せに `StubDevice` の値を返す device を作る。
    pub fn new() -> Self {
        Self {
            inner: StubDevice::new(DeviceRequest {
                backend: BackendKind::Vulkan,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::Shared,
            }),
            recording: Cell::new(false),
            calls: RefCell::new(Vec::new()),
            queue_calls: Cell::new(0),
            fail_at: RefCell::new(None),
            readback_len: Cell::new(None),
            kernels: RefCell::new(None),
            runs: RefCell::new(Vec::new()),
            answer: Cell::new(None),
            key_answer: Cell::new(None),
            live: Cell::new(0),
            limits: None,
        }
    }

    /// 1 回の確保の上限を `max_buffer_bytes` にする。ほかの上限は変えない。
    pub fn set_max_buffer_bytes(&mut self, max_buffer_bytes: u64) {
        self.limits = Some(LimitsTable {
            max_buffer_bytes,
            ..*self.inner.limits()
        });
    }

    /// `native_kernels()` を持つようにする。呼び直すと書く値が変わる。
    pub fn set_kernels(&self, script: KernelScript) {
        *self.kernels.borrow_mut() = Some(script);
    }

    /// 偽のカーネルの口が受けた呼び出しを、取り出して空にする。
    pub fn take_runs(&self) -> Vec<KernelRun> {
        self.runs.borrow_mut().drain(..).collect()
    }

    /// どの鍵の能力の問合せにも `query` を返すようにする。
    pub fn set_query(&self, query: CapabilityQuery) {
        self.answer.set(Some(query));
    }

    /// `key` の能力の問合せにだけ `query` を返すようにする。ほかの鍵は [`Self::set_query`] の値のまま。
    /// 呼び直すと、鍵と値の組ごと置き換わる。
    pub fn set_query_for(&self, key: FeatureId, query: CapabilityQuery) {
        self.key_answer.set(Some((key, query)));
    }

    /// 確保して、まだ解放していない buffer の数。
    pub fn live(&self) -> usize {
        self.live.get()
    }

    /// `bytes` を入れた buffer を作る。用途の照らしを通さずに中身を入れる（記録しない）。
    /// 大きさが 4 の倍数でなければ、終わりの 1〜3 バイトには `upload` が届かず、0 のまま残る。
    pub fn buffer(&self, usage: BufferUsage, bytes: &[u8]) -> BufferHandle {
        let mem = self.inner.memory();
        let h = mem.allocate(bytes.len() as u64, usage).unwrap();
        mem.upload(&h, 0, &bytes[..bytes.len() / 4 * 4]).unwrap();
        h
    }

    /// 用途の照らしを通さずに、読み出しが届くバイト（4 の倍数の分）を全部読む（記録しない）。
    pub fn contents(&self, h: &BufferHandle) -> Vec<u8> {
        self.inner
            .memory()
            .download_blocking(h, 0, h.size() / 4 * 4)
            .unwrap()
    }

    /// `k` 番目（0 から）の呼び出しを `error` で失敗させる。
    pub fn fail_at(&self, k: usize, error: ContractError) {
        *self.fail_at.borrow_mut() = Some((k, error));
    }

    /// `download_blocking` の返すバイト列を、先頭から `len` バイト（足りなければ 0 で埋める）に変える。
    pub fn set_readback_len(&self, len: usize) {
        self.readback_len.set(Some(len));
    }

    /// `f` を呼ぶ間だけ記録し、戻りの値と呼び出しの列を返す。
    pub fn record<R>(&self, f: impl FnOnce() -> R) -> (R, Vec<MemCall>) {
        self.calls.borrow_mut().clear();
        self.recording.set(true);
        let r = f();
        self.recording.set(false);
        (r, self.calls.borrow().clone())
    }

    /// `queue` が呼ばれた回数。
    pub fn queue_calls(&self) -> u32 {
        self.queue_calls.get()
    }

    /// 呼び出しを記録し、差し込みの番なら失敗を返す。
    fn enter(&self, call: MemCall) -> Result<(), ContractError> {
        if !self.recording.get() {
            return Ok(());
        }
        let mut calls = self.calls.borrow_mut();
        let k = calls.len();
        calls.push(call);
        match &*self.fail_at.borrow() {
            Some((at, error)) if *at == k => Err(error.clone()),
            _ => Ok(()),
        }
    }
}

/// 対応付けと、確定で書く値の操作を持たない試験用の型が返す `Unsupported`。
fn map_unsupported(op: &'static str) -> ContractError {
    ContractError::Unsupported {
        op,
        backend: BackendKind::Metal,
    }
}

impl MemoryOps for MemoryProbe {
    fn allocate(&self, byte_len: u64, usage: BufferUsage) -> Result<BufferHandle, ContractError> {
        self.enter(MemCall::Other("allocate"))?;
        validate_allocation_size(byte_len, self.limits().max_buffer_bytes)?;
        let buffer = self.inner.memory().allocate(byte_len, usage)?;
        self.live.set(self.live.get() + 1);
        Ok(buffer)
    }

    fn allocate_transient(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        self.enter(MemCall::Other("allocate_transient"))?;
        self.inner.memory().allocate_transient(byte_len, usage)
    }

    fn upload(
        &self,
        dst: &BufferHandle,
        dst_offset: u64,
        bytes: &[u8],
    ) -> Result<(), ContractError> {
        self.enter(MemCall::Upload {
            buffer: dst.__backend_id(),
            offset: dst_offset,
            byte_len: bytes.len() as u64,
        })?;
        validate_usage_for_role(dst.usage(), UsageRole::UploadDestination)?;
        self.inner.memory().upload(dst, dst_offset, bytes)
    }

    fn download_blocking(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
    ) -> Result<Vec<u8>, ContractError> {
        self.enter(MemCall::Download {
            buffer: src.__backend_id(),
            offset: src_offset,
            byte_len,
        })?;
        validate_usage_for_role(src.usage(), UsageRole::ReadbackSource)?;
        let mut bytes = self
            .inner
            .memory()
            .download_blocking(src, src_offset, byte_len)?;
        if let Some(len) = self.readback_len.get() {
            bytes.resize(len, 0);
        }
        Ok(bytes)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn download_async(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
    ) {
        let _ = self.enter(MemCall::Other("download_async"));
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
        let _ = self.enter(MemCall::Other("download_async"));
        self.inner
            .memory()
            .download_async(src, src_offset, byte_len, callback);
    }

    fn free(&self, buffer: BufferHandle) {
        let _ = self.enter(MemCall::Other("free"));
        self.live.set(self.live.get().saturating_sub(1));
        self.inner.memory().free(buffer);
    }

    fn destroy(&self, buffer: BufferHandle) {
        let _ = self.enter(MemCall::Other("MemoryOps::destroy"));
        self.inner.memory().destroy(buffer);
    }

    fn copy_buffer_to_buffer(
        &self,
        encoder: &mut CommandEncoder,
        src: &BufferHandle,
        src_offset: u64,
        dst: &BufferHandle,
        dst_offset: u64,
        size: u64,
    ) -> Result<(), ContractError> {
        self.enter(MemCall::Other("copy_buffer_to_buffer"))?;
        self.inner
            .memory()
            .copy_buffer_to_buffer(encoder, src, src_offset, dst, dst_offset, size)
    }

    fn clear_buffer(
        &self,
        encoder: &mut CommandEncoder,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
    ) -> Result<(), ContractError> {
        self.enter(MemCall::Other("clear_buffer"))?;
        self.inner
            .memory()
            .clear_buffer(encoder, buffer, offset, size)
    }

    fn create_residency_set(
        &self,
    ) -> Result<fandhe_silicon_core::memory::ResidencySetHandle, ContractError> {
        self.enter(MemCall::Other("create_residency_set"))?;
        self.inner.memory().create_residency_set()
    }

    fn residency_set_add(
        &self,
        set: &fandhe_silicon_core::memory::ResidencySetHandle,
        buffer: &BufferHandle,
    ) -> Result<(), ContractError> {
        self.enter(MemCall::Other("residency_set_add"))?;
        self.inner.memory().residency_set_add(set, buffer)
    }

    fn residency_set_remove(
        &self,
        set: &fandhe_silicon_core::memory::ResidencySetHandle,
        buffer: &BufferHandle,
    ) -> Result<(), ContractError> {
        self.enter(MemCall::Other("residency_set_remove"))?;
        self.inner.memory().residency_set_remove(set, buffer)
    }

    fn residency_set_commit(
        &self,
        set: &fandhe_silicon_core::memory::ResidencySetHandle,
    ) -> Result<(), ContractError> {
        self.enter(MemCall::Other("residency_set_commit"))?;
        self.inner.memory().residency_set_commit(set)
    }

    fn release_residency_set(&self, set: fandhe_silicon_core::memory::ResidencySetHandle) {
        let _ = self.enter(MemCall::Other("release_residency_set"));
        self.inner.memory().release_residency_set(set)
    }

    fn release_heap(&self, heap: fandhe_silicon_core::memory::HeapHandle) {
        let _ = self.enter(MemCall::Other("release_heap"));
        self.inner.memory().release_heap(heap)
    }

    fn set_residency_priority(
        &self,
        buffer: &BufferHandle,
        priority: fandhe_silicon_core::memory::ResidencyPriority,
    ) -> Result<(), ContractError> {
        self.enter(MemCall::Other("set_residency_priority"))?;
        self.inner.memory().set_residency_priority(buffer, priority)
    }

    fn set_residency_limit(&self, byte_len: Option<u64>) -> Result<(), ContractError> {
        self.enter(MemCall::Other("set_residency_limit"))?;
        self.inner.memory().set_residency_limit(byte_len)
    }

    fn memory_report(&self) -> fandhe_silicon_core::memory::MemoryReport {
        self.inner.memory().memory_report()
    }

    fn reset_peak_memory(&self) {
        self.inner.memory().reset_peak_memory();
    }

    fn set_memory_limit(&self, limit: Option<u64>) -> Result<(), ContractError> {
        self.enter(MemCall::Other("set_memory_limit"))?;
        self.inner.memory().set_memory_limit(limit)
    }

    fn release_cached_memory(&self) -> Result<u64, ContractError> {
        self.enter(MemCall::Other("release_cached_memory"))?;
        self.inner.memory().release_cached_memory()
    }

    fn take_memory_events(
        &self,
    ) -> Result<fandhe_silicon_core::memory::MemoryEvents, ContractError> {
        self.enter(MemCall::Other("take_memory_events"))?;
        self.inner.memory().take_memory_events()
    }

    placement_ops_forward!(self, op => {
        self.enter(MemCall::Other(op))?;
        self.inner.memory()
    });

    #[cfg(not(target_arch = "wasm32"))]
    fn map_async(
        &self,
        _: &BufferHandle,
        _: MapMode,
        _: u64,
        _: u64,
        callback: Box<dyn FnOnce(Result<(), ContractError>) + Send>,
    ) {
        let entered = self.enter(MemCall::Other("map_async"));
        callback(entered.and(Err(map_unsupported("map_async"))));
    }

    #[cfg(target_arch = "wasm32")]
    fn map_async(
        &self,
        _: &BufferHandle,
        _: MapMode,
        _: u64,
        _: u64,
        callback: Box<dyn FnOnce(Result<(), ContractError>)>,
    ) {
        let entered = self.enter(MemCall::Other("map_async"));
        callback(entered.and(Err(map_unsupported("map_async"))));
    }

    fn write_buffer_with<'a>(
        &'a self,
        _: &'a BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<StagingWrite<'a>, ContractError> {
        self.enter(MemCall::Other("write_buffer_with"))?;
        Err(map_unsupported("write_buffer_with"))
    }

    fn finish_buffer_write(
        &self,
        _: &BufferHandle,
        _: u64,
        _: __BackendStagingRegion,
    ) -> Result<(), ContractError> {
        self.enter(MemCall::Other("finish_buffer_write"))?;
        Err(map_unsupported("write_buffer_with"))
    }

    fn unmap(&self, _: &mut BufferHandle) -> Result<(), ContractError> {
        self.enter(MemCall::Other("unmap"))?;
        Err(map_unsupported("unmap"))
    }

    fn mapped_range<'a>(
        &'a self,
        _: &'a BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<MappedRange<'a>, ContractError> {
        self.enter(MemCall::Other("mapped_range"))?;
        Err(map_unsupported("mapped_range"))
    }

    fn mapped_range_mut<'a>(
        &'a self,
        _: &'a mut BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<MappedRangeMut<'a>, ContractError> {
        self.enter(MemCall::Other("mapped_range_mut"))?;
        Err(map_unsupported("mapped_range_mut"))
    }
}

impl Capabilities for MemoryProbe {
    fn limits(&self) -> &LimitsTable {
        self.limits.as_ref().unwrap_or_else(|| self.inner.limits())
    }

    fn query(&self, f: FeatureId) -> CapabilityLevel {
        self.query_ex(f).level
    }

    fn query_ex(&self, f: FeatureId) -> CapabilityQuery {
        match self.key_answer.get() {
            Some((key, query)) if key == f => query,
            _ => self.answer.get().unwrap_or_else(|| self.inner.query_ex(f)),
        }
    }
}

impl Device for MemoryProbe {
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
        self.queue_calls.set(self.queue_calls.get() + 1);
        self.inner.queue()
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        self.inner.diagnostics()
    }

    fn native_kernels(&self) -> Option<&dyn NativeKernelOps> {
        if self.kernels.borrow().is_some() {
            Some(self)
        } else {
            None
        }
    }
}

/// 値の照らしは core の規則を通し、決めた出力と印を書く偽のカーネルの口。
impl NativeKernelOps for MemoryProbe {
    fn run(
        &self,
        request: &NativeKernelRequest,
        inputs: &[&BufferHandle],
        output: &BufferHandle,
        marker: &BufferHandle,
    ) -> Result<(), ContractError> {
        self.enter(MemCall::Other("run"))?;
        request.check_operands(inputs, output, marker, self.limits().max_buffer_bytes)?;
        let foreign = inputs
            .iter()
            .copied()
            .chain([output])
            .any(|b| b.__backend_device_id() != marker.__backend_device_id());
        if foreign {
            return Err(ContractError::DeviceMismatch);
        }
        self.runs.borrow_mut().push(KernelRun {
            request: *request,
            inputs: inputs.iter().map(|b| self.contents(b)).collect(),
            output: self.contents(output),
            marker: self.contents(marker),
            usages: inputs
                .iter()
                .copied()
                .chain([output, marker])
                .map(BufferHandle::usage)
                .collect(),
        });
        let script = self.kernels.borrow().clone().unwrap_or_default();
        let mem = self.inner.memory();
        if !script.output.is_empty() {
            mem.upload(output, 0, &script.output)?;
        }
        if let Some(value) = script.marker {
            mem.upload(marker, 0, &value.to_le_bytes())?;
        }
        Ok(())
    }
}
