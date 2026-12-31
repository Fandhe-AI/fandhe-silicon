//! 同一 GPU の拒否の後に、相互運用の 8 操作が呼ばれないことを呼び出しの計数で確かめる公開テスト（TASK-753）。
//!
//! 計数つきのスタブはこのファイルの中だけにあり、公開 API ではない。機材には触れない。
//! 数えるもの: 照らし付きの 4 つの入口を呼んだ後の `ExternalInterop` の 8 操作の呼び出し回数。
//! あわせて、拒否と一致の後の `MemoryOps` の呼び出し回数を数える。

#[macro_use]
#[path = "common/placement_ops.rs"]
mod placement_ops;

use std::cell::Cell;

use fandhe_silicon_core::error::{ContractError, IdentityMismatchReason};
use fandhe_silicon_core::execution::{ImportedSemaphoreHandle, SubmitToken};
use fandhe_silicon_core::interop::{
    ExternalImageDescriptor, ExternalImageFormat, ExternalImageHandle, ExternalImageLayout,
    ExternalImageTiling, ExternalInterop, ExternalMemoryHandle, ExternalSemaphoreHandle,
    ImportedImageHandle, PhysicalGpuId, import_image_checked, import_memory_checked,
    import_semaphore_checked, import_semaphore_timeline_checked,
};
use fandhe_silicon_core::memory::{
    __BackendStagingRegion, BufferHandle, BufferUsage, MapMode, MappedRange, MappedRangeMut,
    StagingWrite,
};

/// 8 操作それぞれの呼び出しを数え、数えるだけの `Err` を返すスタブ。
struct CountingBackend {
    export_memory_calls: Cell<u32>,
    import_memory_calls: Cell<u32>,
    export_semaphore_calls: Cell<u32>,
    import_semaphore_calls: Cell<u32>,
    export_image_calls: Cell<u32>,
    import_image_calls: Cell<u32>,
    export_semaphore_timeline_calls: Cell<u32>,
    import_semaphore_timeline_calls: Cell<u32>,
    /// `MemoryOps` の全メソッドの呼び出し回数の合計。
    memory_calls: Cell<u32>,
}

impl CountingBackend {
    fn new() -> Self {
        Self {
            export_memory_calls: Cell::new(0),
            import_memory_calls: Cell::new(0),
            export_semaphore_calls: Cell::new(0),
            import_semaphore_calls: Cell::new(0),
            export_image_calls: Cell::new(0),
            import_image_calls: Cell::new(0),
            export_semaphore_timeline_calls: Cell::new(0),
            import_semaphore_timeline_calls: Cell::new(0),
            memory_calls: Cell::new(0),
        }
    }

    /// `MemoryOps` の呼び出しの合計を返す。
    fn memory_total(&self) -> u32 {
        self.memory_calls.get()
    }

    /// 8 操作の呼び出し回数を `[export_memory, import_memory, export_semaphore, import_semaphore,
    /// export_image, import_image, export_semaphore_timeline, import_semaphore_timeline]` の順で返す。
    fn counts(&self) -> [u32; 8] {
        [
            self.export_memory_calls.get(),
            self.import_memory_calls.get(),
            self.export_semaphore_calls.get(),
            self.import_semaphore_calls.get(),
            self.export_image_calls.get(),
            self.import_image_calls.get(),
            self.export_semaphore_timeline_calls.get(),
            self.import_semaphore_timeline_calls.get(),
        ]
    }
}

/// 計数に 1 を足す。
fn bump(cell: &Cell<u32>) {
    cell.set(cell.get() + 1);
}

fn unsupported(op: &'static str) -> ContractError {
    ContractError::UnsupportedExtensionDefault { op }
}

impl ExternalInterop for CountingBackend {
    fn export_memory(&self, _: &BufferHandle) -> Result<ExternalMemoryHandle, ContractError> {
        bump(&self.export_memory_calls);
        Err(unsupported("export_memory"))
    }

    fn import_memory(
        &self,
        _: ExternalMemoryHandle,
        _: u64,
        _: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        bump(&self.import_memory_calls);
        Err(unsupported("import_memory"))
    }

    fn export_semaphore(&self, _: SubmitToken) -> Result<ExternalSemaphoreHandle, ContractError> {
        bump(&self.export_semaphore_calls);
        Err(unsupported("export_semaphore"))
    }

    fn import_semaphore(
        &self,
        _: ExternalSemaphoreHandle,
    ) -> Result<ImportedSemaphoreHandle, ContractError> {
        bump(&self.import_semaphore_calls);
        Err(unsupported("import_semaphore"))
    }

    fn export_image(
        &self,
        _: ExternalImageDescriptor,
    ) -> Result<ExternalImageHandle, ContractError> {
        bump(&self.export_image_calls);
        Err(unsupported("export_image"))
    }

    fn import_image(
        &self,
        _: ExternalImageHandle,
        _: ExternalImageDescriptor,
    ) -> Result<ImportedImageHandle, ContractError> {
        bump(&self.import_image_calls);
        Err(unsupported("import_image"))
    }

    fn export_semaphore_timeline(
        &self,
        _: SubmitToken,
    ) -> Result<(ExternalSemaphoreHandle, u64), ContractError> {
        bump(&self.export_semaphore_timeline_calls);
        Err(unsupported("export_semaphore_timeline"))
    }

    fn import_semaphore_timeline(
        &self,
        _: ExternalSemaphoreHandle,
        _: u64,
    ) -> Result<ImportedSemaphoreHandle, ContractError> {
        bump(&self.import_semaphore_timeline_calls);
        Err(unsupported("import_semaphore_timeline"))
    }
}

impl fandhe_silicon_core::memory::MemoryOps for CountingBackend {
    fn copy_buffer_to_buffer(
        &self,
        _encoder: &mut fandhe_silicon_core::execution::CommandEncoder,
        _src: &BufferHandle,
        _src_offset: u64,
        _dst: &BufferHandle,
        _dst_offset: u64,
        _size: u64,
    ) -> Result<(), ContractError> {
        bump(&self.memory_calls);
        Ok(())
    }

    fn clear_buffer(
        &self,
        _encoder: &mut fandhe_silicon_core::execution::CommandEncoder,
        _buffer: &BufferHandle,
        _offset: u64,
        _size: u64,
    ) -> Result<(), ContractError> {
        bump(&self.memory_calls);
        Ok(())
    }

    fn allocate(&self, byte_len: u64, usage: BufferUsage) -> Result<BufferHandle, ContractError> {
        bump(&self.memory_calls);
        Ok(BufferHandle::__backend_new(0, 1, 1, byte_len, usage))
    }

    fn allocate_transient(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        self.allocate(byte_len, usage)
    }

    fn upload(&self, _: &BufferHandle, _: u64, _: &[u8]) -> Result<(), ContractError> {
        bump(&self.memory_calls);
        Ok(())
    }

    #[cfg(feature = "native-blocking-wait")]
    fn download_blocking(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<Vec<u8>, ContractError> {
        bump(&self.memory_calls);
        Ok(Vec::new())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn download_async(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
    ) {
        bump(&self.memory_calls);
        callback(Ok(Vec::new()));
    }

    #[cfg(target_arch = "wasm32")]
    fn download_async(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>)>,
    ) {
        bump(&self.memory_calls);
        callback(Ok(Vec::new()));
    }

    fn free(&self, _: BufferHandle) {
        bump(&self.memory_calls);
    }

    fn destroy(&self, _: BufferHandle) {
        bump(&self.memory_calls);
    }

    fn pending_release_count(&self) -> Option<u64> {
        bump(&self.memory_calls);
        None
    }

    fn create_residency_set(
        &self,
    ) -> Result<fandhe_silicon_core::memory::ResidencySetHandle, ContractError> {
        bump(&self.memory_calls);
        Err(unsupported("create_residency_set"))
    }

    fn residency_set_add(
        &self,
        _: &fandhe_silicon_core::memory::ResidencySetHandle,
        _: &BufferHandle,
    ) -> Result<(), ContractError> {
        bump(&self.memory_calls);
        Err(unsupported("residency_set_add"))
    }

    fn residency_set_remove(
        &self,
        _: &fandhe_silicon_core::memory::ResidencySetHandle,
        _: &BufferHandle,
    ) -> Result<(), ContractError> {
        bump(&self.memory_calls);
        Err(unsupported("residency_set_remove"))
    }

    fn residency_set_commit(
        &self,
        _: &fandhe_silicon_core::memory::ResidencySetHandle,
    ) -> Result<(), ContractError> {
        bump(&self.memory_calls);
        Err(unsupported("residency_set_commit"))
    }

    fn release_residency_set(&self, _: fandhe_silicon_core::memory::ResidencySetHandle) {
        bump(&self.memory_calls);
    }

    fn set_residency_priority(
        &self,
        _: &BufferHandle,
        _: fandhe_silicon_core::memory::ResidencyPriority,
    ) -> Result<(), ContractError> {
        bump(&self.memory_calls);
        Err(unsupported("set_residency_priority"))
    }

    fn set_residency_limit(&self, _: Option<u64>) -> Result<(), ContractError> {
        bump(&self.memory_calls);
        Err(unsupported("set_residency_limit"))
    }

    fn memory_report(&self) -> fandhe_silicon_core::memory::MemoryReport {
        bump(&self.memory_calls);
        fandhe_silicon_core::memory::MemoryReport::new(
            Vec::new(),
            fandhe_silicon_core::memory::HeldMemory::default(),
            0,
        )
    }

    fn reset_peak_memory(&self) {
        bump(&self.memory_calls);
    }

    fn set_memory_limit(&self, _: Option<u64>) -> Result<(), ContractError> {
        bump(&self.memory_calls);
        Err(unsupported("set_memory_limit"))
    }

    fn release_cached_memory(&self) -> Result<u64, ContractError> {
        bump(&self.memory_calls);
        Err(unsupported("release_cached_memory"))
    }

    fn take_memory_events(
        &self,
    ) -> Result<fandhe_silicon_core::memory::MemoryEvents, ContractError> {
        bump(&self.memory_calls);
        Err(unsupported("take_memory_events"))
    }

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
        bump(&self.memory_calls);
        callback(Err(unsupported("map_async")));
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
        bump(&self.memory_calls);
        callback(Err(unsupported("map_async")));
    }

    fn write_buffer_with<'a>(
        &'a self,
        _: &'a BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<StagingWrite<'a>, ContractError> {
        bump(&self.memory_calls);
        Err(unsupported("write_buffer_with"))
    }

    fn finish_buffer_write(
        &self,
        _: &BufferHandle,
        _: u64,
        _: __BackendStagingRegion,
    ) -> Result<(), ContractError> {
        bump(&self.memory_calls);
        Err(unsupported("write_buffer_with"))
    }

    fn unmap(&self, _: &mut BufferHandle) -> Result<(), ContractError> {
        bump(&self.memory_calls);
        Err(unsupported("unmap"))
    }

    fn mapped_range<'a>(
        &'a self,
        _: &'a BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<MappedRange<'a>, ContractError> {
        bump(&self.memory_calls);
        Err(unsupported("mapped_range"))
    }

    fn mapped_range_mut<'a>(
        &'a self,
        _: &'a mut BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<MappedRangeMut<'a>, ContractError> {
        bump(&self.memory_calls);
        Err(unsupported("mapped_range_mut"))
    }
}

fn gpu() -> PhysicalGpuId {
    PhysicalGpuId {
        device_uuid: [7; 16],
        driver_uuid: Some([9; 16]),
    }
}

fn mismatch(reason: IdentityMismatchReason) -> ContractError {
    ContractError::DeviceIdentityMismatch { reason }
}

fn desc() -> ExternalImageDescriptor {
    ExternalImageDescriptor {
        format: ExternalImageFormat::Rgba8Unorm,
        extent: [4, 4, 1],
        tiling: ExternalImageTiling::Optimal,
        initial_layout: ExternalImageLayout::Undefined,
        dedicated: None,
    }
}

/// 4 つの照らし付きの入口を、同じ識別子の組で順に呼ぶ。戻りは `[memory, image, semaphore, timeline]` の順。
fn call_all_entries(
    backend: &CountingBackend,
    source: Option<&PhysicalGpuId>,
    target: Option<&PhysicalGpuId>,
) -> [Result<(), ContractError>; 4] {
    let memory = ExternalMemoryHandle::__backend_new(1, false, source.copied());
    [
        import_memory_checked(backend, target, memory, 32, BufferUsage::STORAGE).map(|_| ()),
        import_image_checked(
            backend,
            source,
            target,
            ExternalImageHandle::__backend_new(2, false),
            desc(),
        )
        .map(|_| ()),
        import_semaphore_checked(
            backend,
            source,
            target,
            ExternalSemaphoreHandle::__backend_new(3, false),
        )
        .map(|_| ()),
        import_semaphore_timeline_checked(
            backend,
            source,
            target,
            ExternalSemaphoreHandle::__backend_new(4, true),
            7,
        )
        .map(|_| ()),
    ]
}

/// 4 つの入口が拒否の `Err` を返し、8 操作とも 0 回であることを確かめる。
fn assert_rejected_without_calls(
    backend: &CountingBackend,
    results: [Result<(), ContractError>; 4],
    reason: IdentityMismatchReason,
) {
    for result in results {
        assert_eq!(result.unwrap_err(), mismatch(reason));
    }
    assert_eq!(backend.counts(), [0; 8]);
}

// INTEROP-11, INTEROP-67
/// `Mismatch` の拒否では、4 つの入口とも 8 操作を 1 つも呼ばない。
#[test]
fn a_mismatch_rejection_calls_none_of_the_eight_operations() {
    let backend = CountingBackend::new();
    let source = gpu();
    let mut target = gpu();
    target.device_uuid[0] ^= 1;
    let results = call_all_entries(&backend, Some(&source), Some(&target));
    assert_rejected_without_calls(&backend, results, IdentityMismatchReason::Mismatch);
}

// INTEROP-11, INTEROP-67
/// 取り込み先が `None` の `Undeterminable` の拒否でも、8 操作を 1 つも呼ばない。
#[test]
fn an_undeterminable_target_rejection_calls_none_of_the_eight_operations() {
    let backend = CountingBackend::new();
    let source = gpu();
    let results = call_all_entries(&backend, Some(&source), None);
    assert_rejected_without_calls(&backend, results, IdentityMismatchReason::Undeterminable);
}

// INTEROP-11, INTEROP-67
/// export 元が `None` の `Undeterminable` の拒否でも、8 操作を 1 つも呼ばない。
#[test]
fn an_undeterminable_source_rejection_calls_none_of_the_eight_operations() {
    let backend = CountingBackend::new();
    let target = gpu();
    let results = call_all_entries(&backend, None, Some(&target));
    assert_rejected_without_calls(&backend, results, IdentityMismatchReason::Undeterminable);
}

// INTEROP-11, INTEROP-67
/// 一致では、各入口が自分の取り込みだけを 1 回呼び、ほかの 7 操作は 0 回。
#[test]
fn a_match_calls_only_the_import_of_its_own_entry() {
    let g = gpu();

    let backend = CountingBackend::new();
    let memory = ExternalMemoryHandle::__backend_new(1, false, Some(g));
    let result = import_memory_checked(&backend, Some(&g), memory, 32, BufferUsage::STORAGE);
    assert_eq!(result.unwrap_err(), unsupported("import_memory"));
    assert_eq!(backend.counts(), [0, 1, 0, 0, 0, 0, 0, 0]);

    let backend = CountingBackend::new();
    let result = import_image_checked(
        &backend,
        Some(&g),
        Some(&g),
        ExternalImageHandle::__backend_new(2, false),
        desc(),
    );
    assert_eq!(result.unwrap_err(), unsupported("import_image"));
    assert_eq!(backend.counts(), [0, 0, 0, 0, 0, 1, 0, 0]);

    let backend = CountingBackend::new();
    let result = import_semaphore_checked(
        &backend,
        Some(&g),
        Some(&g),
        ExternalSemaphoreHandle::__backend_new(3, false),
    );
    assert_eq!(result.unwrap_err(), unsupported("import_semaphore"));
    assert_eq!(backend.counts(), [0, 0, 0, 1, 0, 0, 0, 0]);

    let backend = CountingBackend::new();
    let result = import_semaphore_timeline_checked(
        &backend,
        Some(&g),
        Some(&g),
        ExternalSemaphoreHandle::__backend_new(4, true),
        7,
    );
    assert_eq!(
        result.unwrap_err(),
        unsupported("import_semaphore_timeline")
    );
    assert_eq!(backend.counts(), [0, 0, 0, 0, 0, 0, 0, 1]);
}

// INTEROP-11, INTEROP-67
/// 拒否の 3 通りのどれでも、コピーの経路（`MemoryOps`）へ切り替えず、8 操作も呼ばない。
#[test]
fn a_rejection_does_not_switch_to_the_copy_path() {
    let g = gpu();
    let mut other = gpu();
    other.device_uuid[0] ^= 1;
    let cases = [
        (Some(&g), Some(&other), IdentityMismatchReason::Mismatch),
        (Some(&g), None, IdentityMismatchReason::Undeterminable),
        (None, Some(&g), IdentityMismatchReason::Undeterminable),
    ];
    for (source, target, reason) in cases {
        let backend = CountingBackend::new();
        let results = call_all_entries(&backend, source, target);
        assert_rejected_without_calls(&backend, results, reason);
        assert_eq!(backend.memory_total(), 0);
    }
}

// INTEROP-11, INTEROP-67
/// 一致でも、呼ばれるのは入口ごとの取り込み 1 回だけで、`MemoryOps` は呼ばない。
#[test]
fn a_match_does_not_use_the_copy_path() {
    let backend = CountingBackend::new();
    let g = gpu();
    let results = call_all_entries(&backend, Some(&g), Some(&g));
    let [memory, image, semaphore, timeline] = results;
    assert_eq!(memory.unwrap_err(), unsupported("import_memory"));
    assert_eq!(image.unwrap_err(), unsupported("import_image"));
    assert_eq!(semaphore.unwrap_err(), unsupported("import_semaphore"));
    assert_eq!(
        timeline.unwrap_err(),
        unsupported("import_semaphore_timeline")
    );
    assert_eq!(backend.counts(), [0, 1, 0, 1, 0, 1, 0, 1]);
    assert_eq!(backend.memory_total(), 0);
}
