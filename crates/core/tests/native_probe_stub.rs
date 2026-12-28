//! device の `native_kernels()` と `memory()` だけで f32 の小さな確かめを流す関数 `run_f32_probe` の公開テスト（TASK-1347）。
#![cfg(all(feature = "test-support", feature = "native-blocking-wait"))]

#[macro_use]
#[path = "common/memory_report_ops_stub.rs"]
mod memory_report_ops_stub;

#[macro_use]
#[path = "common/placement_ops.rs"]
mod placement_ops;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{CommandEncoder, CommandQueue};
use fandhe_silicon_core::memory::{
    BufferHandle, BufferUsage, MapMode, MappedRange, MappedRangeMut, MemoryOps,
};
use fandhe_silicon_core::native_kernel::{
    NativeKernelOp, NativeKernelOps, NativeKernelRequest, NativeKernelRoute, run_f32_probe,
};
use fandhe_silicon_core::stub_device::StubDevice;

fn stub(profile: Profile) -> &'static StubDevice {
    Box::leak(Box::new(StubDevice::new(DeviceRequest {
        backend: BackendKind::Metal,
        profile,
        ownership: DeviceOwnership::ProductIndependent,
    })))
}

/// 内側の `MemoryOps` へ渡し、成功した確保と解放の数を数える。
struct CountingMemory {
    inner: &'static dyn MemoryOps,
    allocs: Arc<AtomicUsize>,
    frees: Arc<AtomicUsize>,
}

/// 対応付けを持たない試験用の型が返す `Unsupported`。
fn map_unsupported(op: &'static str) -> ContractError {
    ContractError::Unsupported {
        op,
        backend: BackendKind::Metal,
    }
}

impl MemoryOps for CountingMemory {
    fn copy_buffer_to_buffer(
        &self,
        encoder: &mut CommandEncoder,
        src: &BufferHandle,
        src_offset: u64,
        dst: &BufferHandle,
        dst_offset: u64,
        size: u64,
    ) -> Result<(), ContractError> {
        self.inner
            .copy_buffer_to_buffer(encoder, src, src_offset, dst, dst_offset, size)
    }

    fn clear_buffer(
        &self,
        encoder: &mut CommandEncoder,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
    ) -> Result<(), ContractError> {
        self.inner.clear_buffer(encoder, buffer, offset, size)
    }

    fn allocate(&self, byte_len: u64, usage: BufferUsage) -> Result<BufferHandle, ContractError> {
        let b = self.inner.allocate(byte_len, usage)?;
        self.allocs.fetch_add(1, Ordering::SeqCst);
        Ok(b)
    }

    fn allocate_transient(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        self.allocate(byte_len, usage)
    }

    fn upload(&self, dst: &BufferHandle, off: u64, bytes: &[u8]) -> Result<(), ContractError> {
        self.inner.upload(dst, off, bytes)
    }

    fn download_blocking(
        &self,
        src: &BufferHandle,
        off: u64,
        len: u64,
    ) -> Result<Vec<u8>, ContractError> {
        self.inner.download_blocking(src, off, len)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn download_async(
        &self,
        src: &BufferHandle,
        off: u64,
        len: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
    ) {
        self.inner.download_async(src, off, len, callback);
    }

    #[cfg(target_arch = "wasm32")]
    fn download_async(
        &self,
        src: &BufferHandle,
        off: u64,
        len: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>)>,
    ) {
        self.inner.download_async(src, off, len, callback);
    }

    fn free(&self, buffer: BufferHandle) {
        self.frees.fetch_add(1, Ordering::SeqCst);
        self.inner.free(buffer);
    }

    fn destroy(&self, buffer: BufferHandle) {
        self.frees.fetch_add(1, Ordering::SeqCst);
        self.inner.destroy(buffer);
    }

    fn create_residency_set(
        &self,
    ) -> Result<fandhe_silicon_core::memory::ResidencySetHandle, ContractError> {
        self.inner.create_residency_set()
    }

    fn residency_set_add(
        &self,
        set: &fandhe_silicon_core::memory::ResidencySetHandle,
        buffer: &BufferHandle,
    ) -> Result<(), ContractError> {
        self.inner.residency_set_add(set, buffer)
    }

    fn residency_set_remove(
        &self,
        set: &fandhe_silicon_core::memory::ResidencySetHandle,
        buffer: &BufferHandle,
    ) -> Result<(), ContractError> {
        self.inner.residency_set_remove(set, buffer)
    }

    fn residency_set_commit(
        &self,
        set: &fandhe_silicon_core::memory::ResidencySetHandle,
    ) -> Result<(), ContractError> {
        self.inner.residency_set_commit(set)
    }

    fn release_residency_set(&self, set: fandhe_silicon_core::memory::ResidencySetHandle) {
        self.inner.release_residency_set(set)
    }

    fn set_residency_priority(
        &self,
        buffer: &BufferHandle,
        priority: fandhe_silicon_core::memory::ResidencyPriority,
    ) -> Result<(), ContractError> {
        self.inner.set_residency_priority(buffer, priority)
    }

    fn set_residency_limit(&self, byte_len: Option<u64>) -> Result<(), ContractError> {
        self.inner.set_residency_limit(byte_len)
    }

    memory_report_ops_stub!();

    placement_ops_stub!();

    #[cfg(not(target_arch = "wasm32"))]
    fn map_async(
        &self,
        _: &BufferHandle,
        _: MapMode,
        _: u64,
        _: u64,
        callback: Box<dyn FnOnce(Result<(), ContractError>) + Send>,
    ) {
        callback(Err(map_unsupported("map_async")));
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
        callback(Err(map_unsupported("map_async")));
    }

    fn unmap(&self, _: &mut BufferHandle) -> Result<(), ContractError> {
        Err(map_unsupported("unmap"))
    }

    fn mapped_range<'a>(
        &'a self,
        _: &'a BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<MappedRange<'a>, ContractError> {
        Err(map_unsupported("mapped_range"))
    }

    fn mapped_range_mut<'a>(
        &'a self,
        _: &'a mut BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<MappedRangeMut<'a>, ContractError> {
        Err(map_unsupported("mapped_range_mut"))
    }
}

/// `StubDevice` を包み、`memory()` だけを数える口に差し替える。
struct CountingDevice {
    inner: &'static StubDevice,
    memory: CountingMemory,
}

impl CountingDevice {
    fn new(profile: Profile) -> Self {
        let inner = stub(profile);
        Self {
            inner,
            memory: CountingMemory {
                inner: inner.memory(),
                allocs: Arc::new(AtomicUsize::new(0)),
                frees: Arc::new(AtomicUsize::new(0)),
            },
        }
    }

    fn counts(&self) -> (usize, usize) {
        (
            self.memory.allocs.load(Ordering::SeqCst),
            self.memory.frees.load(Ordering::SeqCst),
        )
    }
}

impl Capabilities for CountingDevice {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.inner.query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.inner.limits()
    }
}

impl Device for CountingDevice {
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

    fn native_kernels(&self) -> Option<&dyn NativeKernelOps> {
        self.inner.native_kernels()
    }
}

fn req(
    op: NativeKernelOp,
    route: NativeKernelRoute,
    n: u64,
    m: Option<u64>,
) -> NativeKernelRequest {
    NativeKernelRequest { op, route, n, m }
}

fn input(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| f32::from_bits((i % 256) as u32 + 1))
        .collect()
}

fn f32_ops() -> [(NativeKernelOp, Option<u64>); 2] {
    [
        (NativeKernelOp::SubgroupSumF32, None),
        (NativeKernelOp::AtomicAdd, Some(3)),
    ]
}

fn assert_invalid(r: Result<Vec<f32>, ContractError>, needle: &str) {
    match r {
        Err(ContractError::InvalidArgument(m)) => assert!(m.contains(needle), "{m}"),
        other => panic!("expected InvalidArgument({needle}), got {other:?}"),
    }
}

#[test]
fn gpu_emulated_runs_and_returns_zeros() {
    for profile in [Profile::ComputeOnly, Profile::Graphics] {
        for (op, m) in f32_ops() {
            let d = CountingDevice::new(profile);
            let r = req(op, NativeKernelRoute::GpuEmulated, 768, m);
            let out = run_f32_probe(&d, &r, &input(768)).expect("run");
            assert_eq!(out.len(), 3);
            assert!(out.iter().all(|v| v.to_bits() == 0));
            assert_eq!(d.inner.native_kernel_requests(), vec![r]);
            assert_eq!(d.counts(), (3, 3));
        }
    }
}

#[test]
fn native_returns_unsupported_from_run() {
    for (op, m) in f32_ops() {
        let d = CountingDevice::new(Profile::ComputeOnly);
        let r = req(op, NativeKernelRoute::Native, 768, m);
        match run_f32_probe(&d, &r, &input(768)) {
            Err(ContractError::Unsupported { op: name, .. }) => assert_eq!(name, op.name()),
            other => panic!("unexpected {other:?}"),
        }
        assert!(d.inner.native_kernel_requests().is_empty());
        assert_eq!(d.counts(), (3, 3));
    }
}

#[test]
fn bad_requests_are_rejected_without_touching_the_device() {
    let g = NativeKernelRoute::GpuEmulated;
    let cases: Vec<(NativeKernelRequest, Vec<f32>, &str)> = vec![
        (
            req(NativeKernelOp::F16Fma, g, 4, None),
            input(4),
            "not an f32",
        ),
        (
            req(NativeKernelOp::SubgroupSumU32, g, 4, None),
            input(4),
            "not an f32",
        ),
        (
            req(NativeKernelOp::SubgroupSumF32, g, 0, None),
            vec![],
            "n must be positive",
        ),
        (
            req(NativeKernelOp::SubgroupSumF32, g, 4, None),
            input(3),
            "input length",
        ),
        (
            req(NativeKernelOp::AtomicAdd, g, 4, None),
            input(4),
            "requires m",
        ),
        (
            req(NativeKernelOp::SubgroupSumF32, g, 4, Some(1)),
            input(4),
            "only valid",
        ),
        (
            req(NativeKernelOp::AtomicAdd, g, 4, Some(0)),
            input(4),
            "m must be positive",
        ),
        (
            req(NativeKernelOp::SubgroupSumF32, g, u64::MAX / 2, None),
            vec![],
            "input length",
        ),
        (
            req(NativeKernelOp::AtomicAdd, g, 768, Some(u64::MAX / 2)),
            input(768),
            "output byte size overflows",
        ),
    ];
    for (r, inp, needle) in cases {
        let d = CountingDevice::new(Profile::ComputeOnly);
        assert_invalid(run_f32_probe(&d, &r, &inp), needle);
        assert!(d.inner.native_kernel_requests().is_empty());
        assert_eq!(d.counts(), (0, 0));
    }
}

#[test]
fn cpu_only_is_unsupported_before_allocation() {
    let d = CountingDevice::new(Profile::CpuOnly);
    let r = req(
        NativeKernelOp::SubgroupSumF32,
        NativeKernelRoute::GpuEmulated,
        4,
        None,
    );
    match run_f32_probe(&d, &r, &input(4)) {
        Err(ContractError::Unsupported { op, backend }) => {
            assert_eq!(op, "subgroup_sum_f32");
            assert_eq!(backend, BackendKind::Metal);
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(d.counts(), (0, 0));
}

#[test]
fn cpu_only_bad_request_is_invalid_argument() {
    let d = CountingDevice::new(Profile::CpuOnly);
    let r = req(
        NativeKernelOp::F16Fma,
        NativeKernelRoute::GpuEmulated,
        4,
        None,
    );
    assert_invalid(run_f32_probe(&d, &r, &input(4)), "not an f32");
    let r = req(
        NativeKernelOp::SubgroupSumF32,
        NativeKernelRoute::GpuEmulated,
        0,
        None,
    );
    assert_invalid(run_f32_probe(&d, &r, &[]), "n must be positive");
}

#[test]
fn lost_is_returned_unchanged_and_buffers_freed() {
    let d = CountingDevice::new(Profile::ComputeOnly);
    d.inner.simulate_native_kernels_lost();
    let r = req(
        NativeKernelOp::SubgroupSumF32,
        NativeKernelRoute::GpuEmulated,
        768,
        None,
    );
    match run_f32_probe(&d, &r, &input(768)) {
        Err(ContractError::DeviceLost { generation, .. }) => {
            assert_eq!(generation, d.generation());
        }
        other => panic!("unexpected {other:?}"),
    }
    assert!(d.inner.native_kernel_requests().is_empty());
    assert_eq!(d.counts(), (3, 3));
}

#[test]
fn partial_allocation_failure_frees_allocated() {
    let d = CountingDevice::new(Profile::ComputeOnly);
    // スタブの確保の上限を device から取り、f32 の出力が上限を 1 要素超える m にする。
    let m = d.limits().max_buffer_bytes / 4 + 1;
    let r = req(
        NativeKernelOp::AtomicAdd,
        NativeKernelRoute::GpuEmulated,
        768,
        Some(m),
    );
    let res = run_f32_probe(&d, &r, &input(768));
    assert!(res.is_err(), "{res:?}");
    assert!(d.inner.native_kernel_requests().is_empty());
    assert_eq!(d.counts(), (1, 1));
}
