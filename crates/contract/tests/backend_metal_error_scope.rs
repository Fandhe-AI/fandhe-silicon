//! Metal の device で、エラーの範囲が `Validation`・`OutOfMemory`・`Internal` の 3 種類を捕捉することの試験（TASK-1451 のポインタ）。
//!
//! device に触らない 1 本は全 OS で流れる。device に触る 4 本は macOS だけで、`#[ignore]` を付ける。
//! device に触る試験は本体を別のスレッドで流し、上限の時間を過ぎたら失敗とする。
#![cfg(not(target_arch = "wasm32"))]

#[macro_use]
#[path = "../../core/tests/common/placement_ops.rs"]
mod placement_ops;

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::error_scope::{ErrorFilter, ErrorRouter, ErrorScope, ErrorScopes};
use fandhe_silicon_core::execution::{CommandEncoder, CommandQueue};
use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};
use fandhe_silicon_core::memory::{
    BufferHandle, BufferUsage, MapMode, MappedRange, MappedRangeMut, MemoryOps,
};
use fandhe_silicon_core::scoped_device::{__backend_scoped, __backend_unscoped};
use fandhe_silicon_core::stub_device::StubDevice;

fn request(backend: BackendKind) -> DeviceRequest {
    DeviceRequest {
        backend,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }
}

/// 確保だけを失敗にする device。ほかの操作と `errors()` は中の device へ渡す。
struct FailingAllocation {
    inner: Box<dyn Device>,
    script: FaultInjecting<()>,
}

impl FailingAllocation {
    /// `inner` を、確保だけが失敗する device にして包む。
    fn scoped(inner: Box<dyn Device>) -> Box<dyn Device> {
        __backend_scoped(Box::new(Self {
            inner,
            script: FaultInjecting::new((), FaultScript::AllocationFails),
        }))
    }

    /// 操作を渡す先。包みなら 1 段外す。
    fn target(&self) -> &dyn Device {
        __backend_unscoped(&*self.inner)
    }
}

/// 対応付けを持たない試験用の型が返す `Unsupported`。
fn map_unsupported(op: &'static str) -> ContractError {
    ContractError::Unsupported {
        op,
        backend: BackendKind::Metal,
    }
}

impl MemoryOps for FailingAllocation {
    fn allocate(&self, byte_len: u64, usage: BufferUsage) -> Result<BufferHandle, ContractError> {
        self.script.allocate_with(byte_len, |(), len| {
            self.target().memory().allocate(len, usage)
        })
    }

    fn allocate_transient(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        self.script.allocate_with(byte_len, |(), len| {
            self.target().memory().allocate_transient(len, usage)
        })
    }

    fn upload(
        &self,
        dst: &BufferHandle,
        dst_offset: u64,
        bytes: &[u8],
    ) -> Result<(), ContractError> {
        self.target().memory().upload(dst, dst_offset, bytes)
    }

    fn download_blocking(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
    ) -> Result<Vec<u8>, ContractError> {
        self.target()
            .memory()
            .download_blocking(src, src_offset, byte_len)
    }

    fn download_async(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
    ) {
        self.target()
            .memory()
            .download_async(src, src_offset, byte_len, callback);
    }

    fn free(&self, buffer: BufferHandle) {
        self.target().memory().free(buffer);
    }

    fn destroy(&self, buffer: BufferHandle) {
        self.target().memory().destroy(buffer);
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
        self.target()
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
        self.target()
            .memory()
            .clear_buffer(encoder, buffer, offset, size)
    }

    fn pending_release_count(&self) -> Option<u64> {
        self.target().memory().pending_release_count()
    }

    fn create_residency_set(
        &self,
    ) -> Result<fandhe_silicon_core::memory::ResidencySetHandle, ContractError> {
        self.target().memory().create_residency_set()
    }

    fn residency_set_add(
        &self,
        set: &fandhe_silicon_core::memory::ResidencySetHandle,
        buffer: &BufferHandle,
    ) -> Result<(), ContractError> {
        self.target().memory().residency_set_add(set, buffer)
    }

    fn residency_set_remove(
        &self,
        set: &fandhe_silicon_core::memory::ResidencySetHandle,
        buffer: &BufferHandle,
    ) -> Result<(), ContractError> {
        self.target().memory().residency_set_remove(set, buffer)
    }

    fn residency_set_commit(
        &self,
        set: &fandhe_silicon_core::memory::ResidencySetHandle,
    ) -> Result<(), ContractError> {
        self.target().memory().residency_set_commit(set)
    }

    fn release_residency_set(&self, set: fandhe_silicon_core::memory::ResidencySetHandle) {
        self.target().memory().release_residency_set(set)
    }

    fn set_residency_priority(
        &self,
        buffer: &BufferHandle,
        priority: fandhe_silicon_core::memory::ResidencyPriority,
    ) -> Result<(), ContractError> {
        self.target()
            .memory()
            .set_residency_priority(buffer, priority)
    }

    fn set_residency_limit(&self, byte_len: Option<u64>) -> Result<(), ContractError> {
        self.target().memory().set_residency_limit(byte_len)
    }

    fn memory_report(&self) -> fandhe_silicon_core::memory::MemoryReport {
        self.target().memory().memory_report()
    }

    fn reset_peak_memory(&self) {
        self.target().memory().reset_peak_memory();
    }

    fn set_memory_limit(&self, limit: Option<u64>) -> Result<(), ContractError> {
        self.target().memory().set_memory_limit(limit)
    }

    fn release_cached_memory(&self) -> Result<u64, ContractError> {
        self.target().memory().release_cached_memory()
    }

    fn take_memory_events(
        &self,
    ) -> Result<fandhe_silicon_core::memory::MemoryEvents, ContractError> {
        self.target().memory().take_memory_events()
    }

    placement_ops_forward!(self, self.target().memory());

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

impl Capabilities for FailingAllocation {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.target().query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.target().limits()
    }
}

impl Device for FailingAllocation {
    fn backend(&self) -> BackendKind {
        self.target().backend()
    }

    fn ownership(&self) -> &DeviceOwnership {
        self.target().ownership()
    }

    fn generation(&self) -> u64 {
        self.target().generation()
    }

    fn memory(&self) -> &dyn MemoryOps {
        self
    }

    fn queue(&self) -> &dyn CommandQueue {
        self.target().queue()
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        self.target().diagnostics()
    }

    fn errors(&self) -> &ErrorRouter {
        self.target().errors()
    }

    fn internal_counters(&self) -> fandhe_silicon_core::allocator_report::InternalCounters {
        self.target().internal_counters()
    }

    fn allocator_report(&self) -> fandhe_silicon_core::allocator_report::AllocatorReport {
        self.target().allocator_report()
    }
}

/// 範囲 1 つが閉じたときの値と、数えた残りの件数。
type Closed = (Option<ContractError>, u64);

/// 3 つの範囲を閉じた値。
#[derive(Debug, PartialEq)]
struct Caught {
    validation: Closed,
    out_of_memory: Closed,
    internal: Closed,
}

/// 3 種類の範囲を開いて `body` を呼び、内側から閉じる。
fn caught<R>(device: &dyn Device, body: impl FnOnce() -> R) -> (R, Caught) {
    fn close(scope: ErrorScope<'_>) -> Closed {
        let suppressed = scope.suppressed_count();
        (scope.pop().expect("the innermost scope"), suppressed)
    }
    let errors = device.errors();
    let validation = errors.push_error_scope(ErrorFilter::Validation);
    let out_of_memory = errors.push_error_scope(ErrorFilter::OutOfMemory);
    let internal = errors.push_error_scope(ErrorFilter::Internal);
    let returned = body();
    let internal = close(internal);
    let out_of_memory = close(out_of_memory);
    let validation = close(validation);
    (
        returned,
        Caught {
            validation,
            out_of_memory,
            internal,
        },
    )
}

// DEV-304
#[test]
fn only_the_allocation_scope_captures_a_failed_allocation() {
    let device = FailingAllocation::scoped(Box::new(StubDevice::new(request(BackendKind::Metal))));
    let (returned, scopes) = caught(device.as_ref(), || {
        device
            .memory()
            .allocate(64, BufferUsage::STORAGE)
            .map(|_| ())
    });
    let error = returned.expect_err("the allocation is made to fail");
    assert_eq!(
        error,
        ContractError::AllocationFailed {
            requested_bytes: 64
        }
    );
    assert_eq!(ErrorFilter::of(&error), Some(ErrorFilter::OutOfMemory));
    assert_eq!(
        scopes,
        Caught {
            validation: (None, 0),
            out_of_memory: (Some(error), 0),
            internal: (None, 0),
        }
    );
}

#[cfg(target_os = "macos")]
mod device_tests {
    use super::{Caught, FailingAllocation, caught, request};
    use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{Device, DeviceProvider};
    use fandhe_silicon_core::error::ContractError;
    use fandhe_silicon_core::error_scope::{ErrorFilter, UncapturedErrorNotify};
    use fandhe_silicon_core::execution::{BindingLayout, PipelineInput, SubmitToken};
    use fandhe_silicon_core::fault::{HookFault, inject};
    use fandhe_silicon_core::memory::BufferUsage;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    /// 試験 1 本の上限。
    const LIMIT: Duration = Duration::from_secs(30);

    /// 失敗を起こす呼び出し。
    type Call<'a> = dyn Fn() -> Result<(), ContractError> + 'a;

    /// 起こしたエラーの説明。
    const INJECTED: &str = "injected";

    /// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
    fn within(body: impl FnOnce() + Send + 'static) {
        let (sender, receiver) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            body();
            let _ = sender.send(());
        });
        match receiver.recv_timeout(LIMIT) {
            Ok(()) => {
                let _ = handle.join();
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Err(payload) = handle.join() {
                    std::panic::resume_unwind(payload);
                }
                panic!("the test body ended without reporting");
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                panic!("the test body did not end within {LIMIT:?}")
            }
        }
    }

    fn new_device() -> Box<dyn Device> {
        match MetalDeviceProvider::request(request(BackendKind::Metal)) {
            Ok(d) => d,
            Err(e) => panic!("request failed: {e:?}"),
        }
    }

    /// 空の記録先を投入して、投入の印を返す。
    fn submit_empty(device: &dyn Device) -> SubmitToken {
        let queue = device.queue();
        match queue.submit(queue.create_encoder(), &[]) {
            Ok(t) => t,
            Err(e) => panic!("submit failed: {e:?}"),
        }
    }

    fn storage() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    // DEV-303
    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn rejected_calls_are_captured_by_the_validation_scope() {
        within(|| {
            let device = new_device();
            let other = new_device();
            let buffer = device.memory().allocate(16, storage()).expect("allocate");
            let foreign = other.memory().allocate(16, storage()).expect("allocate");
            let overrun = [0u8; 16];

            let zero_length = || device.memory().allocate(0, storage()).map(|_| ());
            let past_the_end = || device.memory().upload(&buffer, 4, &overrun);
            let other_owner = || device.memory().upload(&foreign, 0, &overrun[..4]);
            let broken_source = || {
                device
                    .compute()
                    .expect("compute")
                    .create_pipeline(
                        PipelineInput::Msl {
                            source: "kernel void k( {",
                            entry_point: "k",
                        },
                        &BindingLayout::new(vec![0]),
                    )
                    .map(|_| ())
            };

            let calls: [(&str, &Call<'_>); 4] = [
                ("zero length", &zero_length),
                ("past the end", &past_the_end),
                ("other owner", &other_owner),
                ("broken source", &broken_source),
            ];
            for (name, call) in calls {
                let (returned, scopes) = caught(device.as_ref(), call);
                let error = returned.expect_err(name);
                assert_eq!(
                    ErrorFilter::of(&error),
                    Some(ErrorFilter::Validation),
                    "{name}"
                );
                assert_eq!(
                    scopes,
                    Caught {
                        validation: (Some(error), 0),
                        out_of_memory: (None, 0),
                        internal: (None, 0),
                    },
                    "{name}"
                );
            }

            let ((first, second), scopes) =
                caught(device.as_ref(), || (zero_length(), past_the_end()));
            let first = first.expect_err("first");
            second.expect_err("second");
            assert_eq!(
                scopes,
                Caught {
                    validation: (Some(first), 1),
                    out_of_memory: (None, 0),
                    internal: (None, 0),
                }
            );

            device.memory().free(buffer);
            other.memory().free(foreign);
        });
    }

    // DEV-304
    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn a_failed_allocation_is_captured_by_the_out_of_memory_scope() {
        within(|| {
            let provider = new_device();
            let buffer = provider.memory().allocate(16, storage()).expect("allocate");
            let device = FailingAllocation::scoped(provider);

            let (returned, scopes) = caught(device.as_ref(), || {
                device
                    .memory()
                    .allocate(64, BufferUsage::STORAGE)
                    .map(|_| ())
            });
            let error = returned.expect_err("the allocation is made to fail");
            assert_eq!(
                error,
                ContractError::AllocationFailed {
                    requested_bytes: 64
                }
            );
            assert_eq!(ErrorFilter::of(&error), Some(ErrorFilter::OutOfMemory));
            assert_eq!(
                scopes,
                Caught {
                    validation: (None, 0),
                    out_of_memory: (Some(error), 0),
                    internal: (None, 0),
                }
            );

            let payload: Vec<u8> = (1..=16).collect();
            let (round_trip, scopes) = caught(device.as_ref(), || {
                device.memory().upload(&buffer, 0, &payload)?;
                device.memory().download_blocking(&buffer, 0, 16)
            });
            assert_eq!(round_trip.expect("round trip"), payload);
            assert_eq!(
                scopes,
                Caught {
                    validation: (None, 0),
                    out_of_memory: (None, 0),
                    internal: (None, 0),
                }
            );
            device.memory().free(buffer);
        });
    }

    // DEV-305
    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn a_failed_submission_is_captured_by_the_internal_scope() {
        within(|| {
            let device = new_device();
            let queue = device.queue();
            let generation = device.generation();
            let (waited, scopes) = caught(device.as_ref(), || {
                assert_eq!(
                    inject(
                        device.fault_hooks(),
                        HookFault::RuntimeError(INJECTED.into())
                    ),
                    Ok(())
                );
                let token = submit_empty(device.as_ref());
                queue.wait_blocking(token, None)
            });
            let error = waited.expect_err("the submission is made to fail");
            assert_eq!(
                error,
                ContractError::BackendFailure {
                    op: "wait_blocking",
                    backend: BackendKind::Metal,
                    detail: INJECTED.into(),
                }
            );
            assert_eq!(ErrorFilter::of(&error), Some(ErrorFilter::Internal));
            assert_eq!(
                scopes,
                Caught {
                    validation: (None, 0),
                    out_of_memory: (None, 0),
                    internal: (Some(error), 0),
                }
            );
            assert_eq!(device.generation(), generation);
            let next = submit_empty(device.as_ref());
            assert_eq!(queue.wait_blocking(next, None), Ok(()));
        });
    }

    // DEV-303
    // DEV-305
    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn errors_outside_a_scope_are_only_returned() {
        within(|| {
            let device = new_device();
            let queue = device.queue();
            let calls = Arc::new(AtomicUsize::new(0));
            let (earlier, _) = device.errors().take_uncaptured_errors();
            assert!(earlier.is_empty());
            let counter = Arc::clone(&calls);
            device
                .errors()
                .set_uncaptured_error_callback(Box::new(move |_| {
                    counter.fetch_add(1, Ordering::SeqCst);
                }));

            let rejected = |device: &dyn Device| {
                device
                    .memory()
                    .allocate(0, storage())
                    .expect_err("zero length")
            };
            let failed = |device: &dyn Device| {
                assert_eq!(
                    inject(
                        device.fault_hooks(),
                        HookFault::RuntimeError(INJECTED.into())
                    ),
                    Ok(())
                );
                let token = submit_empty(device);
                queue
                    .wait_blocking(token, None)
                    .expect_err("the submission is made to fail")
            };

            let before = (rejected(device.as_ref()), failed(device.as_ref()));
            assert_eq!(ErrorFilter::of(&before.0), Some(ErrorFilter::Validation));
            assert_eq!(ErrorFilter::of(&before.1), Some(ErrorFilter::Internal));

            let ((), scopes) = caught(device.as_ref(), || ());
            assert_eq!(
                scopes,
                Caught {
                    validation: (None, 0),
                    out_of_memory: (None, 0),
                    internal: (None, 0),
                }
            );

            let after = (rejected(device.as_ref()), failed(device.as_ref()));
            assert_eq!(ErrorFilter::of(&after.0), Some(ErrorFilter::Validation));
            assert_eq!(ErrorFilter::of(&after.1), Some(ErrorFilter::Internal));

            assert_eq!(device.errors().take_uncaptured_errors(), (vec![], 0));
            assert_eq!(calls.load(Ordering::SeqCst), 0);
        });
    }
}
