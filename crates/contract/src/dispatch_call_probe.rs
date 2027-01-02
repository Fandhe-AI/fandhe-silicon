//! フローの試験が device に届けた呼び出し（確保・dispatch の記録・投入）を控える試験用の device と、
//! 控えを期待と照らす純粋な関数（TASK-433 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。`metal_flow_device_tests`・`metal_batch_topk_device_tests` の
//! device の試験が、フローを `&dyn Device` 越しに流した後で `CallProbe::finish` を呼ぶ。
//! 出力の行は、定数の値とハンドルの識別子を含まない。
//!
//! `CallProbe` は受けた `Device` を包む。`memory()`・`queue()` は包み自身を返し、それ以外の口は既定の本体のあるものも含めて
//! 内側の device へ渡すので、内側の上書きがそのまま働く。dispatch を記録する口（`dispatch_ex`・`dispatch`・`dispatch_checked`・
//! `dispatch_prechecked`・`dispatch_with_attributes`・`dispatch_threads_ex`・`dispatch_with_options`・`dispatch_checked_with_options`・
//! `dispatch_prechecked_with_options`）と
//! 投入する口（`submit`・`submit_many`・`submit_ex`・`submit_exportable`）は、渡すと同時に 1 件ずつ控える。
//! `dispatch_indirect_ex` も dispatch を記録する口として控える（引数のバッファは控えに含まない）。
//! 記録先へのコピーとクリアも控え、`check_calls` は 1 件でもあれば落とす。
//!
//! 背後実装の中から呼ばれた `allocate` は包みを通らない。`open` と `finish` が前後に 1 件ずつ確保を挟み、
//! 確保のたびに 1 つ進むハンドルの識別子が、その間で連番になることを照らして見分ける。
//! 置き場の 6 つの操作で控えるのは `allocate_placed` の確保だけで、`is_write_combined` と範囲の 4 操作は控えない。
//! ヒープの 7 つの操作で控えるのは `place_buffer` の確保だけ。
//! 確保として数えるのは `MemoryOps` の確保の操作のバッファだけで、`compute()`・`textures()`・`graphics()`・`external_interop()` が返す口で
//! 作る資源と、それらの口での記録・投入は、控えの外にある。

use std::cell::RefCell;

use fandhe_silicon_core::adapter::{FeatureLevel, FeatureLevelSupport};
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, KeyList, LimitsTable,
};
use fandhe_silicon_core::capability_entries::CapabilityEntries;
use fandhe_silicon_core::cuda_tile::TileEntry;
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, RegistryEntryId, TraceStatus,
};
use fandhe_silicon_core::device_fingerprint::DeviceFingerprint;
use fandhe_silicon_core::error::{CompletionState, CompletionStateEx, ContractError, RetryPolicy};
use fandhe_silicon_core::execution::{
    Binding, CheckedBindings, CommandEncoder, CommandQueue, ComputeOps, ConstantBinding,
    DispatchOptions, GpuTiming, ImportedSemaphoreHandle, OperandSpec, PipelineHandle,
    QueueDescriptor, SubmitToken, ThreadgroupMemory,
};
use fandhe_silicon_core::instance_flags::InstanceFlags;
use fandhe_silicon_core::launch_attributes::LaunchAttributes;
use fandhe_silicon_core::limit_value::LimitValueQuery;
use fandhe_silicon_core::memory::{
    __BackendStagingRegion, AllocationDescriptor, BufferHandle, BufferUsage, MapMode, MappedRange,
    MappedRangeMut, MemoryAdvice, MemoryLocation, MemoryOps, StagingWrite,
};
use fandhe_silicon_core::pipeline_input_kind::PipelineInputKinds;
use fandhe_silicon_core::test_frame::Verdict;
use fandhe_silicon_core::texture::TextureOps;
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_features::TextureFormatFeatures;
use fandhe_silicon_core::value_key::ValueKey;

/// 控えた呼び出し 1 件。並びは呼ばれた順。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Call {
    /// `open` の確保。`id` はハンドルの識別子（`Allocate`・`Close` も同じ）。
    Open { id: u64 },
    /// 通った確保。
    Allocate { id: u64 },
    /// 記録先へのコピーまたはクリア。
    Transfer,
    /// dispatch の記録。`accepted` は内側が `Ok` を返したか。
    Dispatch {
        /// 束縛の（slot, offset）の並び。
        bindings: Vec<(u32, u64)>,
        /// 定数の（slot, bytes）の並び。
        constants: Vec<(u32, Vec<u8>)>,
        accepted: bool,
    },
    /// 通った投入。
    Submit,
    /// `finish` の確保。
    Close { id: u64 },
}

/// 1 件の dispatch に期待する引数。束縛は slot 0 から `bindings` 個で、offset はどれも 0。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExpectedDispatch {
    pub(crate) bindings: u32,
    /// 定数の（slot, bytes）の並び。渡した順まで照らす。
    pub(crate) constants: Vec<(u32, Vec<u8>)>,
}

/// 控えが期待と違う点。番号は dispatch の 0 からの番号。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CallMismatch {
    /// dispatch の数。
    DispatchCount,
    /// 拒まれた dispatch。
    Rejected(usize),
    /// 束縛の slot・offset・個数。
    Bindings(usize),
    /// 定数の slot・bytes・個数・順。
    Constants(usize),
    /// 記録の後、その投入の前の確保。
    AllocationBeforeSubmit(usize),
    /// 投入されていない記録。
    NotSubmitted(usize),
    /// 先頭が `open` の確保でないか、末尾が `finish` の確保でない。
    NotBracketed,
    /// 記録先へのコピーまたはクリアがあった。
    Transfer,
    /// 包みを通った確保の数。
    AllocationCount,
    /// 包みを通らない確保があった（識別子が連番でない）。
    HiddenAllocation,
}

/// 控えを期待と照らし、最初に見つけた違いを返す。`shared` は、前の段の出力をそのまま束縛して使い回すバッファの数。
///
/// 照らす順: 先頭と末尾の確保、コピーとクリアが無いこと、dispatch の数、dispatch ごとの結果・束縛・定数・
/// 記録から投入までの間に確保が無いこと、確保の数が段の束縛の数の和から `shared` を引いた値であること、
/// 確保の識別子が先頭から末尾まで連番であること。
fn check_calls(
    calls: &[Call],
    shared: u32,
    expected: &[ExpectedDispatch],
) -> Result<(), CallMismatch> {
    if !matches!(calls, [Call::Open { .. }, .., Call::Close { .. }]) {
        return Err(CallMismatch::NotBracketed);
    }
    if calls.contains(&Call::Transfer) {
        return Err(CallMismatch::Transfer);
    }
    let dispatches: Vec<usize> = (0..calls.len())
        .filter(|&at| matches!(calls[at], Call::Dispatch { .. }))
        .collect();
    if dispatches.len() != expected.len() {
        return Err(CallMismatch::DispatchCount);
    }
    for (n, (&at, want)) in dispatches.iter().zip(expected).enumerate() {
        let Call::Dispatch {
            bindings,
            constants,
            accepted,
        } = &calls[at]
        else {
            return Err(CallMismatch::DispatchCount);
        };
        if !accepted {
            return Err(CallMismatch::Rejected(n));
        }
        if !bindings
            .iter()
            .copied()
            .eq((0..want.bindings).map(|slot| (slot, 0)))
        {
            return Err(CallMismatch::Bindings(n));
        }
        if *constants != want.constants {
            return Err(CallMismatch::Constants(n));
        }
        match calls[at + 1..]
            .iter()
            .find(|call| !matches!(call, Call::Dispatch { .. }))
        {
            Some(Call::Submit) => {}
            None | Some(Call::Close { .. }) => return Err(CallMismatch::NotSubmitted(n)),
            Some(_) => return Err(CallMismatch::AllocationBeforeSubmit(n)),
        }
    }
    let allocations = calls
        .iter()
        .filter(|call| matches!(call, Call::Allocate { .. }))
        .count();
    let buffers = expected
        .iter()
        .try_fold(0u32, |sum, want| sum.checked_add(want.bindings))
        .and_then(|sum| sum.checked_sub(shared))
        .and_then(|sum| usize::try_from(sum).ok());
    if buffers != Some(allocations) {
        return Err(CallMismatch::AllocationCount);
    }
    let ids: Vec<u64> = calls
        .iter()
        .filter_map(|call| match call {
            Call::Open { id } | Call::Allocate { id } | Call::Close { id } => Some(*id),
            _ => None,
        })
        .collect();
    if ids
        .windows(2)
        .any(|pair| pair[0].checked_add(1) != Some(pair[1]))
    {
        return Err(CallMismatch::HiddenAllocation);
    }
    Ok(())
}

/// 控えの要約の 1 行。定数は dispatch ごとの slot を `+` で、dispatch の間を `/` でつなぐ。
fn calls_line(calls: &[Call]) -> String {
    let allocations = calls
        .iter()
        .filter(|call| matches!(call, Call::Allocate { .. }))
        .count();
    let submits = calls.iter().filter(|call| **call == Call::Submit).count();
    let slots: Vec<String> = calls
        .iter()
        .filter_map(|call| match call {
            Call::Dispatch { constants, .. } => {
                let slots: Vec<String> =
                    constants.iter().map(|(slot, _)| slot.to_string()).collect();
                Some(slots.join("+"))
            }
            _ => None,
        })
        .collect();
    format!(
        "calls allocations={allocations} dispatches={} submits={submits} constant_slots={}",
        slots.len(),
        slots.join("/")
    )
}

/// 受けた device を包み、呼び出しを控えて内側へ渡す。控える口と控えの外の口は module の説明のとおり。
pub(crate) struct CallProbe {
    inner: Box<dyn Device>,
    calls: RefCell<Vec<Call>>,
}

impl CallProbe {
    /// 内側の device の既定の列を、控えを取って呼ぶ値。
    fn default_queue(&self) -> ProbeQueue<'_> {
        ProbeQueue {
            probe: self,
            added: None,
        }
    }

    /// device を包み、先頭の 1 件を確保して解放する。この後の包みを通らない確保は、識別子の飛びになる。
    pub(crate) fn open(inner: Box<dyn Device>) -> Result<Self, ContractError> {
        let id = marker_id(&*inner)?;
        Ok(Self {
            inner,
            calls: RefCell::new(vec![Call::Open { id }]),
        })
    }

    /// 末尾の 1 件を確保して解放し、控えを `check_calls` で照らす。控えの要約の行と、違えばその点を標準出力に出す。
    ///
    /// フローの投入の完了まで待った後に呼ぶ。`output` が `Match` でなければ、照らさず何も出さずに `output` を返す。
    pub(crate) fn finish(
        &self,
        output: Verdict,
        shared: u32,
        expected: &[ExpectedDispatch],
    ) -> Verdict {
        if output != Verdict::Match {
            return output;
        }
        match marker_id(&*self.inner) {
            Ok(id) => self.push(Call::Close { id }),
            Err(_) => {
                println!("call check failed: the closing allocation failed");
                return Verdict::Mismatch;
            }
        }
        let calls = self.calls.borrow();
        println!("{}", calls_line(&calls));
        match check_calls(&calls, shared, expected) {
            Ok(()) => Verdict::Match,
            Err(e) => {
                println!("call check failed: {e:?}");
                Verdict::Mismatch
            }
        }
    }

    /// ここまでに通った投入の数。
    pub(crate) fn submit_count(&self) -> usize {
        self.calls
            .borrow()
            .iter()
            .filter(|call| **call == Call::Submit)
            .count()
    }

    /// 内側が受けたかに関わらず、dispatch の記録を 1 件控える。
    fn recorded(
        &self,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        result: Result<(), ContractError>,
    ) -> Result<(), ContractError> {
        self.push(Call::Dispatch {
            bindings: bindings.iter().map(|b| (b.slot, b.offset)).collect(),
            constants: consts.iter().map(|c| (c.slot, c.bytes.to_vec())).collect(),
            accepted: result.is_ok(),
        });
        result
    }

    /// 通った投入を 1 件控える。
    fn submitted(
        &self,
        result: Result<SubmitToken, ContractError>,
    ) -> Result<SubmitToken, ContractError> {
        if result.is_ok() {
            self.push(Call::Submit);
        }
        result
    }

    fn push(&self, call: Call) {
        self.calls.borrow_mut().push(call);
    }
}

/// 4 バイトのバッファを 1 件確保して解放し、その識別子を返す。
fn marker_id(device: &dyn Device) -> Result<u64, ContractError> {
    let buffer = device.memory().allocate(4, BufferUsage::STORAGE)?;
    let id = buffer.__backend_id();
    device.memory().free(buffer);
    Ok(id)
}

impl Capabilities for CallProbe {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.inner.query(feature)
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        self.inner.query_ex(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.inner.limits()
    }

    fn query_list(&self, list: KeyList) -> Vec<(FeatureId, CapabilityQuery)> {
        self.inner.query_list(list)
    }

    fn texture_format_features(&self, format: TextureFormat) -> TextureFormatFeatures {
        self.inner.texture_format_features(format)
    }

    fn query_entries(&self, key: FeatureId) -> CapabilityEntries {
        self.inner.query_entries(key)
    }

    fn query_value(&self, key: ValueKey) -> LimitValueQuery {
        self.inner.query_value(key)
    }

    fn tile_entries(&self) -> Vec<TileEntry> {
        self.inner.tile_entries()
    }

    fn instance_flags_supported(&self) -> InstanceFlags {
        self.inner.instance_flags_supported()
    }

    fn query_sync_combination(
        &self,
        combination: fandhe_silicon_core::compute_extension::SyncCombination,
    ) -> CapabilityQuery {
        self.inner.query_sync_combination(combination)
    }
}

impl Device for CallProbe {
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

    fn lost_generation(&self) -> Option<u64> {
        self.inner.lost_generation()
    }

    fn lost_notify(&self) -> Option<&dyn fandhe_silicon_core::device_lost::DeviceLostNotify> {
        self.inner.lost_notify()
    }

    fn feature_level_support(&self, level: FeatureLevel) -> FeatureLevelSupport {
        self.inner.feature_level_support(level)
    }

    fn accepted_pipeline_inputs(&self) -> PipelineInputKinds {
        self.inner.accepted_pipeline_inputs()
    }

    fn wgsl_language_features(&self) -> &'static [&'static str] {
        self.inner.wgsl_language_features()
    }

    fn memory(&self) -> &dyn MemoryOps {
        self
    }

    fn queue(&self) -> &dyn CommandQueue {
        self
    }

    fn create_queue(
        &self,
        descriptor: &QueueDescriptor,
    ) -> Result<Box<dyn CommandQueue + '_>, ContractError> {
        let added = self.inner.create_queue(descriptor)?;
        Ok(Box::new(ProbeQueue {
            probe: self,
            added: Some(added),
        }))
    }

    fn compute(&self) -> Option<&dyn ComputeOps> {
        self.inner.compute()
    }

    fn trace_status(&self) -> TraceStatus {
        self.inner.trace_status()
    }

    fn poll_device(&self) -> CompletionStateEx {
        self.inner.poll_device()
    }

    #[cfg(feature = "native-blocking-wait")]
    fn wait_device(&self, timeout: Option<std::time::Duration>) -> Result<(), ContractError> {
        self.inner.wait_device(timeout)
    }

    fn start_capture(
        &self,
        destination: &fandhe_silicon_core::capture::CaptureDestination,
    ) -> Result<fandhe_silicon_core::capture::DeviceCapture, ContractError> {
        self.inner.start_capture(destination)
    }

    fn registry_entry_id(&self) -> Result<RegistryEntryId, ContractError> {
        self.inner.registry_entry_id()
    }

    fn fingerprint(&self) -> Result<DeviceFingerprint, ContractError> {
        self.inner.fingerprint()
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        self.inner.diagnostics()
    }

    #[cfg(feature = "graphics")]
    fn graphics(&self) -> Option<&dyn fandhe_silicon_core::graphics::GraphicsOps> {
        self.inner.graphics()
    }

    #[cfg(feature = "ext-interop")]
    fn external_interop(&self) -> Option<&dyn fandhe_silicon_core::interop::ExternalInterop> {
        self.inner.external_interop()
    }

    #[cfg(feature = "ext-interop")]
    fn physical_gpu_id(&self) -> Option<fandhe_silicon_core::interop::PhysicalGpuId> {
        self.inner.physical_gpu_id()
    }

    #[cfg(feature = "fault-injection")]
    fn fault_hooks(&self) -> Option<&dyn fandhe_silicon_core::fault::FaultHooks> {
        self.inner.fault_hooks()
    }

    fn textures(&self) -> Option<&dyn TextureOps> {
        self.inner.textures()
    }

    fn bindings(&self) -> Option<&dyn fandhe_silicon_core::binding::BindingOps> {
        self.inner.bindings()
    }

    fn matrices(&self) -> Option<&dyn fandhe_silicon_core::matrix::MatrixOps> {
        self.inner.matrices()
    }

    fn query_sets(&self) -> Option<&dyn fandhe_silicon_core::query_set::QuerySetOps> {
        self.inner.query_sets()
    }

    fn complex(&self) -> Option<&dyn fandhe_silicon_core::complex::ComplexOps> {
        self.inner.complex()
    }

    fn pipeline_caches(
        &self,
    ) -> Option<&dyn fandhe_silicon_core::pipeline_cache::PipelineCacheOps> {
        self.inner.pipeline_caches()
    }

    fn diagnostic_messages(
        &self,
    ) -> Option<&dyn fandhe_silicon_core::diagnostic_message::DiagnosticMessageNotify> {
        self.inner.diagnostic_messages()
    }

    fn dropped_logs(
        &self,
    ) -> Option<&dyn fandhe_silicon_core::diagnostic_message::DroppedLogReport> {
        self.inner.dropped_logs()
    }

    #[cfg(feature = "native-blocking-wait")]
    fn native_kernels(&self) -> Option<&dyn fandhe_silicon_core::native_kernel::NativeKernelOps> {
        self.inner.native_kernels()
    }

    #[cfg(feature = "artifact-inspection")]
    fn artifact_hooks(&self) -> Option<&dyn fandhe_silicon_core::artifact::ArtifactHooks> {
        self.inner.artifact_hooks()
    }

    fn destroy(self: Box<Self>) {
        self.inner.destroy();
    }
}

impl MemoryOps for CallProbe {
    fn allocate(&self, byte_len: u64, usage: BufferUsage) -> Result<BufferHandle, ContractError> {
        let buffer = self.inner.memory().allocate(byte_len, usage)?;
        self.push(Call::Allocate {
            id: buffer.__backend_id(),
        });
        Ok(buffer)
    }

    fn allocate_transient(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        let buffer = self.inner.memory().allocate_transient(byte_len, usage)?;
        self.push(Call::Allocate {
            id: buffer.__backend_id(),
        });
        Ok(buffer)
    }

    fn upload(
        &self,
        dst: &BufferHandle,
        dst_offset: u64,
        bytes: &[u8],
    ) -> Result<(), ContractError> {
        self.inner.memory().upload(dst, dst_offset, bytes)
    }

    /// 返す値の確定も、この包みの `finish_buffer_write` を通す。
    fn write_buffer_with<'a>(
        &'a self,
        dst: &'a BufferHandle,
        dst_offset: u64,
        size: u64,
    ) -> Result<StagingWrite<'a>, ContractError> {
        let write = self
            .inner
            .memory()
            .write_buffer_with(dst, dst_offset, size)?;
        Ok(write.__backend_rebind(self))
    }

    fn finish_buffer_write(
        &self,
        dst: &BufferHandle,
        dst_offset: u64,
        region: __BackendStagingRegion,
    ) -> Result<(), ContractError> {
        self.inner
            .memory()
            .finish_buffer_write(dst, dst_offset, region)
    }

    #[cfg(feature = "native-blocking-wait")]
    fn download_blocking(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
    ) -> Result<Vec<u8>, ContractError> {
        self.inner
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

    fn copy_buffer_to_buffer(
        &self,
        encoder: &mut CommandEncoder,
        src: &BufferHandle,
        src_offset: u64,
        dst: &BufferHandle,
        dst_offset: u64,
        size: u64,
    ) -> Result<(), ContractError> {
        self.push(Call::Transfer);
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
        self.push(Call::Transfer);
        self.inner
            .memory()
            .clear_buffer(encoder, buffer, offset, size)
    }

    fn pending_release_count(&self) -> Option<u64> {
        self.inner.memory().pending_release_count()
    }

    fn allocate_placed(&self, desc: &AllocationDescriptor) -> Result<BufferHandle, ContractError> {
        let buffer = self.inner.memory().allocate_placed(desc)?;
        self.push(Call::Allocate {
            id: buffer.__backend_id(),
        });
        Ok(buffer)
    }

    fn is_write_combined(&self, buffer: &BufferHandle) -> Result<bool, ContractError> {
        self.inner.memory().is_write_combined(buffer)
    }

    fn create_heap(
        &self,
        desc: &fandhe_silicon_core::memory::HeapDescriptor,
    ) -> Result<fandhe_silicon_core::memory::HeapHandle, ContractError> {
        self.inner.memory().create_heap(desc)
    }

    fn place_buffer(
        &self,
        heap: &fandhe_silicon_core::memory::HeapHandle,
        offset: u64,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        let buffer = self
            .inner
            .memory()
            .place_buffer(heap, offset, byte_len, usage)?;
        self.push(Call::Allocate {
            id: buffer.__backend_id(),
        });
        Ok(buffer)
    }

    fn release_heap(&self, heap: fandhe_silicon_core::memory::HeapHandle) {
        self.inner.memory().release_heap(heap)
    }

    fn heap_max_available(
        &self,
        heap: &fandhe_silicon_core::memory::HeapHandle,
        alignment: u64,
    ) -> Result<u64, ContractError> {
        self.inner.memory().heap_max_available(heap, alignment)
    }

    fn heap_purgeable_state(
        &self,
        heap: &fandhe_silicon_core::memory::HeapHandle,
    ) -> Result<fandhe_silicon_core::memory::PurgeableState, ContractError> {
        self.inner.memory().heap_purgeable_state(heap)
    }

    fn buffer_requirements(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<fandhe_silicon_core::memory::BufferRequirements, ContractError> {
        self.inner.memory().buffer_requirements(byte_len, usage)
    }

    fn dedicated_requirement(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<fandhe_silicon_core::memory::DedicatedRequirement, ContractError> {
        self.inner.memory().dedicated_requirement(byte_len, usage)
    }

    fn prefetch_buffer(
        &self,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
        to: MemoryLocation,
    ) -> Result<(), ContractError> {
        self.inner
            .memory()
            .prefetch_buffer(buffer, offset, size, to)
    }

    fn advise_buffer(
        &self,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
        advice: MemoryAdvice,
    ) -> Result<(), ContractError> {
        self.inner
            .memory()
            .advise_buffer(buffer, offset, size, advice)
    }

    fn discard_buffer(
        &self,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
    ) -> Result<(), ContractError> {
        self.inner.memory().discard_buffer(buffer, offset, size)
    }

    fn discard_and_prefetch_buffer(
        &self,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
        to: MemoryLocation,
    ) -> Result<(), ContractError> {
        self.inner
            .memory()
            .discard_and_prefetch_buffer(buffer, offset, size, to)
    }

    fn create_residency_set(
        &self,
    ) -> Result<fandhe_silicon_core::memory::ResidencySetHandle, ContractError> {
        self.inner.memory().create_residency_set()
    }

    fn residency_set_add(
        &self,
        set: &fandhe_silicon_core::memory::ResidencySetHandle,
        buffer: &BufferHandle,
    ) -> Result<(), ContractError> {
        self.inner.memory().residency_set_add(set, buffer)
    }

    fn residency_set_remove(
        &self,
        set: &fandhe_silicon_core::memory::ResidencySetHandle,
        buffer: &BufferHandle,
    ) -> Result<(), ContractError> {
        self.inner.memory().residency_set_remove(set, buffer)
    }

    fn residency_set_commit(
        &self,
        set: &fandhe_silicon_core::memory::ResidencySetHandle,
    ) -> Result<(), ContractError> {
        self.inner.memory().residency_set_commit(set)
    }

    fn release_residency_set(&self, set: fandhe_silicon_core::memory::ResidencySetHandle) {
        self.inner.memory().release_residency_set(set)
    }

    fn set_residency_priority(
        &self,
        buffer: &BufferHandle,
        priority: fandhe_silicon_core::memory::ResidencyPriority,
    ) -> Result<(), ContractError> {
        self.inner.memory().set_residency_priority(buffer, priority)
    }

    fn set_residency_limit(&self, byte_len: Option<u64>) -> Result<(), ContractError> {
        self.inner.memory().set_residency_limit(byte_len)
    }

    fn memory_report(&self) -> fandhe_silicon_core::memory::MemoryReport {
        self.inner.memory().memory_report()
    }

    fn reset_peak_memory(&self) {
        self.inner.memory().reset_peak_memory();
    }

    fn set_memory_limit(&self, limit: Option<u64>) -> Result<(), ContractError> {
        self.inner.memory().set_memory_limit(limit)
    }

    fn release_cached_memory(&self) -> Result<u64, ContractError> {
        self.inner.memory().release_cached_memory()
    }

    fn take_memory_events(
        &self,
    ) -> Result<fandhe_silicon_core::memory::MemoryEvents, ContractError> {
        self.inner.memory().take_memory_events()
    }

    fn map_async(
        &self,
        buffer: &BufferHandle,
        mode: MapMode,
        offset: u64,
        len: u64,
        callback: Box<dyn FnOnce(Result<(), ContractError>) + Send>,
    ) {
        self.inner
            .memory()
            .map_async(buffer, mode, offset, len, callback);
    }

    fn unmap(&self, buffer: &mut BufferHandle) -> Result<(), ContractError> {
        self.inner.memory().unmap(buffer)
    }

    fn mapped_range<'a>(
        &'a self,
        buffer: &'a BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<MappedRange<'a>, ContractError> {
        self.inner.memory().mapped_range(buffer, offset, len)
    }

    fn mapped_range_mut<'a>(
        &'a self,
        buffer: &'a mut BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<MappedRangeMut<'a>, ContractError> {
        self.inner.memory().mapped_range_mut(buffer, offset, len)
    }
}

/// 控えを取る列。`added` が `None` なら内側の device の既定の列。
struct ProbeQueue<'a> {
    probe: &'a CallProbe,
    added: Option<Box<dyn CommandQueue + 'a>>,
}

impl ProbeQueue<'_> {
    /// 内側の列。
    fn target(&self) -> &dyn CommandQueue {
        match &self.added {
            Some(queue) => &**queue,
            None => self.probe.inner.queue(),
        }
    }
}

impl CommandQueue for ProbeQueue<'_> {
    fn create_encoder(&self) -> CommandEncoder {
        self.target().create_encoder()
    }

    fn submit(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.probe.submitted(self.target().submit(commands, wait))
    }

    fn submit_many(
        &self,
        commands: Vec<CommandEncoder>,
        after: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.probe
            .submitted(self.target().submit_many(commands, after, wait))
    }

    fn submit_with_residency_sets(
        &self,
        commands: Vec<CommandEncoder>,
        after: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
        residency_sets: &[&fandhe_silicon_core::memory::ResidencySetHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.probe
            .submitted(self.target().submit_with_residency_sets(
                commands,
                after,
                wait,
                residency_sets,
            ))
    }

    fn submit_ex(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
        retry: RetryPolicy,
    ) -> Result<SubmitToken, ContractError> {
        self.probe
            .submitted(self.target().submit_ex(commands, wait, retry))
    }

    #[cfg(feature = "ext-interop")]
    fn submit_exportable(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
        exportable: bool,
    ) -> Result<SubmitToken, ContractError> {
        self.probe
            .submitted(self.target().submit_exportable(commands, wait, exportable))
    }

    fn poll(&self, token: SubmitToken) -> CompletionState {
        self.target().poll(token)
    }

    fn poll_ex(&self, token: SubmitToken) -> CompletionStateEx {
        self.target().poll_ex(token)
    }

    fn gpu_timing(&self, token: SubmitToken) -> GpuTiming {
        self.target().gpu_timing(token)
    }

    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState) + Send>) {
        self.target().on_complete(token, callback);
    }

    #[cfg(feature = "native-blocking-wait")]
    fn wait_blocking(
        &self,
        token: SubmitToken,
        timeout: Option<std::time::Duration>,
    ) -> Result<(), ContractError> {
        self.target().wait_blocking(token, timeout)
    }

    fn dispatch_ex(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        let result = self.target().dispatch_ex(
            encoder,
            pipeline,
            bindings,
            consts,
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
        );
        self.probe.recorded(bindings, consts, result)
    }

    fn dispatch(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        dispatch_dims: [u32; 3],
    ) -> Result<(), ContractError> {
        let result = self
            .target()
            .dispatch(encoder, pipeline, bindings, dispatch_dims);
        self.probe.recorded(bindings, &[], result)
    }

    fn dispatch_indirect_ex(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        indirect: &BufferHandle,
        indirect_offset: u64,
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        let result = self.target().dispatch_indirect_ex(
            encoder,
            pipeline,
            bindings,
            consts,
            indirect,
            indirect_offset,
            threads_per_threadgroup,
            threadgroup_memory,
        );
        self.probe.recorded(bindings, consts, result)
    }

    fn dispatch_checked(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        declared: &[OperandSpec<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        let result = self.target().dispatch_checked(
            encoder,
            pipeline,
            bindings,
            consts,
            declared,
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
        );
        self.probe.recorded(bindings, consts, result)
    }

    fn check_bindings<'a>(
        &self,
        pipeline: &'a PipelineHandle,
        bindings: &'a [Binding<'a>],
        consts: &'a [ConstantBinding<'a>],
        declared: &[OperandSpec<'_>],
    ) -> Result<CheckedBindings<'a>, ContractError> {
        self.target()
            .check_bindings(pipeline, bindings, consts, declared)
    }

    fn dispatch_threads_ex(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        threads_per_grid: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        let result = self.target().dispatch_threads_ex(
            encoder,
            pipeline,
            bindings,
            consts,
            threads_per_grid,
            threads_per_threadgroup,
            threadgroup_memory,
        );
        self.probe.recorded(bindings, consts, result)
    }

    fn dispatch_prechecked(
        &self,
        encoder: &mut CommandEncoder,
        checked: &CheckedBindings<'_>,
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        let result = self.target().dispatch_prechecked(
            encoder,
            checked,
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
        );
        self.probe
            .recorded(checked.bindings(), checked.constants(), result)
    }

    fn dispatch_with_attributes(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
        attributes: &LaunchAttributes,
    ) -> Result<(), ContractError> {
        let result = self.target().dispatch_with_attributes(
            encoder,
            pipeline,
            bindings,
            consts,
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
            attributes,
        );
        self.probe.recorded(bindings, consts, result)
    }

    fn dispatch_with_options(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
        options: &DispatchOptions<'_>,
    ) -> Result<(), ContractError> {
        let result = self.target().dispatch_with_options(
            encoder,
            pipeline,
            bindings,
            consts,
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
            options,
        );
        self.probe.recorded(bindings, consts, result)
    }

    fn dispatch_checked_with_options(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        declared: &[OperandSpec<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
        options: &DispatchOptions<'_>,
    ) -> Result<(), ContractError> {
        let result = self.target().dispatch_checked_with_options(
            encoder,
            pipeline,
            bindings,
            consts,
            declared,
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
            options,
        );
        self.probe.recorded(bindings, consts, result)
    }

    fn dispatch_prechecked_with_options(
        &self,
        encoder: &mut CommandEncoder,
        checked: &CheckedBindings<'_>,
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
        options: &DispatchOptions<'_>,
    ) -> Result<(), ContractError> {
        let result = self.target().dispatch_prechecked_with_options(
            encoder,
            checked,
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
            options,
        );
        self.probe
            .recorded(checked.bindings(), checked.constants(), result)
    }

    fn set_encoder_label(
        &self,
        encoder: &mut CommandEncoder,
        label: &str,
    ) -> Result<(), ContractError> {
        self.target().set_encoder_label(encoder, label)
    }

    fn begin_capture(
        &self,
        destination: &fandhe_silicon_core::capture::CaptureDestination,
    ) -> Result<fandhe_silicon_core::capture::CaptureRegion, ContractError> {
        self.target().begin_capture(destination)
    }

    fn max_buffer_bytes(&self) -> u64 {
        self.target().max_buffer_bytes()
    }
}

impl CommandQueue for CallProbe {
    fn create_encoder(&self) -> CommandEncoder {
        self.default_queue().create_encoder()
    }

    fn submit(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.default_queue().submit(commands, wait)
    }

    fn submit_many(
        &self,
        commands: Vec<CommandEncoder>,
        after: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.default_queue().submit_many(commands, after, wait)
    }

    fn submit_with_residency_sets(
        &self,
        commands: Vec<CommandEncoder>,
        after: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
        residency_sets: &[&fandhe_silicon_core::memory::ResidencySetHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.default_queue()
            .submit_with_residency_sets(commands, after, wait, residency_sets)
    }

    fn submit_ex(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
        retry: RetryPolicy,
    ) -> Result<SubmitToken, ContractError> {
        self.default_queue().submit_ex(commands, wait, retry)
    }

    #[cfg(feature = "ext-interop")]
    fn submit_exportable(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
        exportable: bool,
    ) -> Result<SubmitToken, ContractError> {
        self.default_queue()
            .submit_exportable(commands, wait, exportable)
    }

    fn poll(&self, token: SubmitToken) -> CompletionState {
        self.default_queue().poll(token)
    }

    fn poll_ex(&self, token: SubmitToken) -> CompletionStateEx {
        self.default_queue().poll_ex(token)
    }

    fn gpu_timing(&self, token: SubmitToken) -> GpuTiming {
        self.default_queue().gpu_timing(token)
    }

    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState) + Send>) {
        self.default_queue().on_complete(token, callback)
    }

    #[cfg(feature = "native-blocking-wait")]
    fn wait_blocking(
        &self,
        token: SubmitToken,
        timeout: Option<std::time::Duration>,
    ) -> Result<(), ContractError> {
        self.default_queue().wait_blocking(token, timeout)
    }

    fn dispatch_ex(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.default_queue().dispatch_ex(
            encoder,
            pipeline,
            bindings,
            consts,
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
        )
    }

    fn dispatch(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        dispatch_dims: [u32; 3],
    ) -> Result<(), ContractError> {
        self.default_queue()
            .dispatch(encoder, pipeline, bindings, dispatch_dims)
    }

    fn dispatch_indirect_ex(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        indirect: &BufferHandle,
        indirect_offset: u64,
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.default_queue().dispatch_indirect_ex(
            encoder,
            pipeline,
            bindings,
            consts,
            indirect,
            indirect_offset,
            threads_per_threadgroup,
            threadgroup_memory,
        )
    }

    fn dispatch_checked(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        declared: &[OperandSpec<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.default_queue().dispatch_checked(
            encoder,
            pipeline,
            bindings,
            consts,
            declared,
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
        )
    }

    fn check_bindings<'a>(
        &self,
        pipeline: &'a PipelineHandle,
        bindings: &'a [Binding<'a>],
        consts: &'a [ConstantBinding<'a>],
        declared: &[OperandSpec<'_>],
    ) -> Result<CheckedBindings<'a>, ContractError> {
        self.default_queue()
            .check_bindings(pipeline, bindings, consts, declared)
    }

    fn dispatch_threads_ex(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        threads_per_grid: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.default_queue().dispatch_threads_ex(
            encoder,
            pipeline,
            bindings,
            consts,
            threads_per_grid,
            threads_per_threadgroup,
            threadgroup_memory,
        )
    }

    fn dispatch_prechecked(
        &self,
        encoder: &mut CommandEncoder,
        checked: &CheckedBindings<'_>,
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.default_queue().dispatch_prechecked(
            encoder,
            checked,
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
        )
    }

    fn dispatch_with_attributes(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
        attributes: &LaunchAttributes,
    ) -> Result<(), ContractError> {
        self.default_queue().dispatch_with_attributes(
            encoder,
            pipeline,
            bindings,
            consts,
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
            attributes,
        )
    }

    fn dispatch_with_options(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
        options: &DispatchOptions<'_>,
    ) -> Result<(), ContractError> {
        self.default_queue().dispatch_with_options(
            encoder,
            pipeline,
            bindings,
            consts,
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
            options,
        )
    }

    fn dispatch_checked_with_options(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        declared: &[OperandSpec<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
        options: &DispatchOptions<'_>,
    ) -> Result<(), ContractError> {
        self.default_queue().dispatch_checked_with_options(
            encoder,
            pipeline,
            bindings,
            consts,
            declared,
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
            options,
        )
    }

    fn dispatch_prechecked_with_options(
        &self,
        encoder: &mut CommandEncoder,
        checked: &CheckedBindings<'_>,
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
        options: &DispatchOptions<'_>,
    ) -> Result<(), ContractError> {
        self.default_queue().dispatch_prechecked_with_options(
            encoder,
            checked,
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
            options,
        )
    }

    fn set_encoder_label(
        &self,
        encoder: &mut CommandEncoder,
        label: &str,
    ) -> Result<(), ContractError> {
        self.default_queue().set_encoder_label(encoder, label)
    }

    fn begin_capture(
        &self,
        destination: &fandhe_silicon_core::capture::CaptureDestination,
    ) -> Result<fandhe_silicon_core::capture::CaptureRegion, ContractError> {
        self.default_queue().begin_capture(destination)
    }

    fn max_buffer_bytes(&self) -> u64 {
        self.default_queue().max_buffer_bytes()
    }
}

#[cfg(test)]
mod pure_tests {
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::error::{CompletionState, ContractError, RetryPolicy};
    use fandhe_silicon_core::execution::{
        Binding, BindingLayout, ConstantBinding, DType, DispatchOptions, OperandSpec,
        PipelineInput, ThreadgroupMemory,
    };
    use fandhe_silicon_core::memory::BufferUsage;
    use fandhe_silicon_core::stub_device::StubDevice;
    use fandhe_silicon_core::test_frame::Verdict;

    use super::{Call, CallMismatch, CallProbe, ExpectedDispatch, calls_line, check_calls};

    fn probe() -> CallProbe {
        CallProbe::open(Box::new(StubDevice::new(DeviceRequest {
            backend: BackendKind::Metal,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })))
        .expect("open")
    }

    /// 1 件を確保して解放する。
    fn touch(device: &dyn Device) {
        let buffer = device
            .memory()
            .allocate(4, BufferUsage::STORAGE)
            .expect("allocate");
        device.memory().free(buffer);
    }

    fn dispatch(bindings: &[(u32, u64)], constants: &[(u32, &[u8])]) -> Call {
        Call::Dispatch {
            bindings: bindings.to_vec(),
            constants: constants.iter().map(|(s, b)| (*s, b.to_vec())).collect(),
            accepted: true,
        }
    }

    fn expected(bindings: u32, constants: &[(u32, &[u8])]) -> ExpectedDispatch {
        ExpectedDispatch {
            bindings,
            constants: constants.iter().map(|(s, b)| (*s, b.to_vec())).collect(),
        }
    }

    /// 3 つのバッファと、段ごとの投入 2 回の控え。
    fn good() -> (Vec<Call>, Vec<ExpectedDispatch>) {
        (
            vec![
                Call::Open { id: 4 },
                Call::Allocate { id: 5 },
                Call::Allocate { id: 6 },
                dispatch(&[(0, 0), (1, 0)], &[(2, &[1, 2]), (3, &[3])]),
                Call::Submit,
                Call::Allocate { id: 7 },
                dispatch(&[(0, 0)], &[(1, &[4])]),
                Call::Submit,
                Call::Close { id: 8 },
            ],
            vec![
                expected(2, &[(2, &[1, 2]), (3, &[3])]),
                expected(1, &[(1, &[4])]),
            ],
        )
    }

    #[test]
    fn matching_calls_pass_with_one_or_two_submits() {
        let (calls, want) = good();
        assert_eq!(check_calls(&calls, 0, &want), Ok(()));
        assert_eq!(
            calls_line(&calls),
            "calls allocations=3 dispatches=2 submits=2 constant_slots=2+3/1"
        );
        // 1 つの記録先に 2 件を続けて記録し、1 回で投入する形。
        let mut one = calls;
        let allocation = one.remove(5);
        one.remove(4);
        one.insert(3, allocation);
        assert_eq!(check_calls(&one, 0, &want), Ok(()));
        assert_eq!(
            calls_line(&one),
            "calls allocations=3 dispatches=2 submits=1 constant_slots=2+3/1"
        );
    }

    #[test]
    fn bindings_and_constants_are_compared_per_dispatch() {
        let (calls, want) = good();
        let constants: &[(u32, &[u8])] = &[(2, &[1, 2]), (3, &[3])];
        for (at, replacement, mismatch) in [
            (
                3,
                dispatch(&[(0, 0), (1, 4)], constants),
                CallMismatch::Bindings(0),
            ),
            (
                3,
                dispatch(&[(0, 0), (2, 0)], constants),
                CallMismatch::Bindings(0),
            ),
            (3, dispatch(&[(0, 0)], constants), CallMismatch::Bindings(0)),
            // 定数をバッファで渡す形（束縛が 1 つ増え、定数が減る）。
            (
                3,
                dispatch(&[(0, 0), (1, 0), (2, 0)], &constants[1..]),
                CallMismatch::Bindings(0),
            ),
            (
                3,
                dispatch(&[(0, 0), (1, 0)], &[constants[1], constants[0]]),
                CallMismatch::Constants(0),
            ),
            (6, dispatch(&[(0, 0)], &[]), CallMismatch::Constants(1)),
            (
                6,
                dispatch(&[(0, 0)], &[(0, &[4])]),
                CallMismatch::Constants(1),
            ),
            (
                6,
                dispatch(&[(0, 0)], &[(1, &[5])]),
                CallMismatch::Constants(1),
            ),
        ] {
            let mut changed = calls.clone();
            changed[at] = replacement;
            assert_eq!(check_calls(&changed, 0, &want), Err(mismatch));
        }
        assert_eq!(
            check_calls(&calls, 0, &want[..1]),
            Err(CallMismatch::DispatchCount)
        );
    }

    #[test]
    fn allocations_transfers_and_missing_submits_are_detected() {
        let (calls, want) = good();
        // 記録と投入の間の確保。
        let mut between = calls.clone();
        between.insert(4, Call::Allocate { id: 7 });
        assert_eq!(
            check_calls(&between, 0, &want),
            Err(CallMismatch::AllocationBeforeSubmit(0))
        );
        // 使い回すバッファがあるはずなら 1 件余分。束縛の数の和より多い使い回しも通らない。
        for shared in [1, 4] {
            assert_eq!(
                check_calls(&calls, shared, &want),
                Err(CallMismatch::AllocationCount)
            );
        }
        // 包みを通らない確保は、先頭の前・途中・末尾の前のどこでも識別子の飛びで落ちる。
        for at in [1, 5, 8] {
            let mut hidden = calls.clone();
            for call in &mut hidden[at..] {
                if let Call::Allocate { id } | Call::Close { id } = call {
                    *id += 1;
                }
            }
            assert_eq!(
                check_calls(&hidden, 0, &want),
                Err(CallMismatch::HiddenAllocation)
            );
        }
        for part in [&calls[1..], &calls[..8], &calls[..1], &[]] {
            assert_eq!(check_calls(part, 0, &want), Err(CallMismatch::NotBracketed));
        }
        let mut unsubmitted = calls.clone();
        unsubmitted.remove(7);
        assert_eq!(
            check_calls(&unsubmitted, 0, &want),
            Err(CallMismatch::NotSubmitted(1))
        );
        let mut transfer = calls;
        transfer.insert(1, Call::Transfer);
        assert_eq!(
            check_calls(&transfer, 0, &want),
            Err(CallMismatch::Transfer)
        );
    }

    #[test]
    fn every_recording_and_submitting_entry_is_recorded_once() {
        let probe = probe();
        let (memory, queue) = (probe.memory(), probe.queue());
        let pipeline = probe
            .compute()
            .expect("compute")
            .create_pipeline(
                PipelineInput::Msl {
                    source: "",
                    entry_point: "k",
                },
                &BindingLayout::new(vec![0, 1]),
            )
            .expect("pipeline");
        let buffer = memory.allocate(8, BufferUsage::STORAGE).expect("allocate");
        let mut encoder = queue.create_encoder();
        let bindings = [Binding::new(0, &buffer, 4)];
        let consts = [ConstantBinding::new(1, &[7, 8, 9, 10])];
        let declared = [0, 1].map(|slot| OperandSpec {
            slot,
            dtype: DType::F32,
            shape: &[1],
            stride: &[1],
            alignment: 4,
        });
        let tg = [ThreadgroupMemory::new(0, 16)];
        let one = [1, 1, 1];
        // 組を作る口は控えない。
        let Ok(checked) = queue.check_bindings(&pipeline, &bindings, &consts, &declared) else {
            panic!("the set passes the checks");
        };
        // 内側（試験用の device）は dispatch を受けない。包みはその結果をそのまま返す。
        for result in [
            queue.dispatch_ex(&mut encoder, &pipeline, &bindings, &consts, one, one, &tg),
            queue.dispatch(&mut encoder, &pipeline, &bindings, one),
            queue.dispatch_checked(
                &mut encoder,
                &pipeline,
                &bindings,
                &consts,
                &declared,
                one,
                one,
                &tg,
            ),
            queue.dispatch_prechecked(&mut encoder, &checked, one, one, &tg),
            queue.dispatch_with_attributes(
                &mut encoder,
                &pipeline,
                &bindings,
                &consts,
                one,
                one,
                &tg,
                &fandhe_silicon_core::launch_attributes::LaunchAttributes::new(),
            ),
        ] {
            assert!(
                matches!(
                    result,
                    Err(ContractError::Unsupported {
                        op: "dispatch_ex",
                        ..
                    })
                ),
                "{result:?}"
            );
        }
        // 内側は間接の dispatch を上書きしない。既定の本体の結果がそのまま返る。
        let result = queue.dispatch_indirect_ex(
            &mut encoder,
            &pipeline,
            &bindings,
            &consts,
            &buffer,
            0,
            one,
            &tg,
        );
        assert_eq!(
            result,
            Err(ContractError::UnsupportedExtensionDefault {
                op: "dispatch_indirect_ex"
            })
        );
        // 総スレッド数の口は `dispatch_ex` を通らず、内側の既定の本体の返しがそのまま戻る。
        assert_eq!(
            queue.dispatch_threads_ex(&mut encoder, &pipeline, &bindings, &consts, one, one, &tg),
            Err(ContractError::UnsupportedExtensionDefault {
                op: "dispatch_threads_ex"
            })
        );
        // 指定を受ける口も同じ。
        let options = DispatchOptions::new();
        for (op, result) in [
            (
                "dispatch_with_options",
                queue.dispatch_with_options(
                    &mut encoder,
                    &pipeline,
                    &bindings,
                    &consts,
                    one,
                    one,
                    &tg,
                    &options,
                ),
            ),
            (
                "dispatch_checked_with_options",
                queue.dispatch_checked_with_options(
                    &mut encoder,
                    &pipeline,
                    &bindings,
                    &consts,
                    &declared,
                    one,
                    one,
                    &tg,
                    &options,
                ),
            ),
            (
                "dispatch_prechecked_with_options",
                queue.dispatch_prechecked_with_options(
                    &mut encoder,
                    &checked,
                    one,
                    one,
                    &tg,
                    &options,
                ),
            ),
        ] {
            assert_eq!(
                result,
                Err(ContractError::UnsupportedExtensionDefault { op })
            );
        }
        let token = queue.submit(encoder, &[]).expect("submit");
        assert_eq!(queue.poll(token), CompletionState::Complete);
        // 最初の submit だけで投入の数が 1 になる。
        assert_eq!(probe.submit_count(), 1);
        queue
            .submit_many(vec![queue.create_encoder()], &[], &[])
            .expect("submit_many");
        queue
            .submit_ex(queue.create_encoder(), &[], RetryPolicy::NotIdempotent)
            .expect("submit_ex");
        #[cfg(feature = "ext-interop")]
        queue
            .submit_exportable(queue.create_encoder(), &[], false)
            .expect("submit_exportable");
        let mut encoder = queue.create_encoder();
        let _ = memory.clear_buffer(&mut encoder, &buffer, 0, 4);
        let _ = memory.copy_buffer_to_buffer(&mut encoder, &buffer, 0, &buffer, 4, 4);

        let rejected = |constants: Vec<(u32, Vec<u8>)>| Call::Dispatch {
            bindings: vec![(0, 4)],
            constants,
            accepted: false,
        };
        let mut want = vec![
            rejected(vec![(1, vec![7, 8, 9, 10])]),
            rejected(vec![]),
            rejected(vec![(1, vec![7, 8, 9, 10])]),
            rejected(vec![(1, vec![7, 8, 9, 10])]),
            rejected(vec![(1, vec![7, 8, 9, 10])]),
            rejected(vec![(1, vec![7, 8, 9, 10])]),
        ];
        // 指定を受ける 3 つの口も同じ形で 1 件ずつ控える。
        want.extend((0..3).map(|_| rejected(vec![(1, vec![7, 8, 9, 10])])));
        // 間接の dispatch も同じ形で 1 件控える。引数のバッファは控えに含まない。
        want.push(rejected(vec![(1, vec![7, 8, 9, 10])]));
        want.extend(vec![
            Call::Submit;
            if cfg!(feature = "ext-interop") { 4 } else { 3 }
        ]);
        want.extend([Call::Transfer, Call::Transfer]);
        let calls = probe.calls.borrow();
        assert!(matches!(
            calls[..2],
            [Call::Open { id }, Call::Allocate { id: next }] if next == id + 1
        ));
        assert_eq!(calls[2..], want);
        // 拒まれた dispatch だけの控えは落ちる。
        let bracketed = [
            Call::Open { id: 1 },
            calls[2].clone(),
            Call::Submit,
            Call::Close { id: 2 },
        ];
        assert_eq!(
            check_calls(&bracketed, 1, &[expected(1, &[(1, &[7, 8, 9, 10])])]),
            Err(CallMismatch::Rejected(0))
        );
    }

    #[test]
    fn an_allocation_inside_the_wrapped_device_shows_as_a_gap() {
        // 0 は先頭の確保の前、2 は末尾の確保の後に、包みを通らない確保を挟む。
        for hidden_at in 0..3 {
            let probe = probe();
            for step in 0..3 {
                if step == hidden_at {
                    touch(&*probe.inner);
                }
                if step < 2 {
                    touch(&probe);
                }
            }
            let want = [expected(2, &[])];
            probe.push(dispatch(&[(0, 0), (1, 0)], &[]));
            probe.push(Call::Submit);
            assert_eq!(probe.finish(Verdict::Match, 0, &want), Verdict::Mismatch);
            assert_eq!(
                check_calls(&probe.calls.borrow(), 0, &want),
                Err(CallMismatch::HiddenAllocation)
            );
        }
    }

    #[test]
    fn finish_checks_the_calls_only_when_the_output_matched() {
        let probe = probe();
        touch(&probe);
        touch(&probe);
        probe.push(dispatch(&[(0, 0), (1, 0)], &[]));
        probe.push(Call::Submit);
        let want = [expected(2, &[])];
        // 出力が合わなかった run は、控えに触れずに出力の判定を返す。
        let before = probe.calls.borrow().clone();
        assert_eq!(probe.finish(Verdict::Mismatch, 0, &[]), Verdict::Mismatch);
        assert_eq!(*probe.calls.borrow(), before);
        assert_eq!(probe.finish(Verdict::Match, 0, &want), Verdict::Match);
    }

    /// `head` で始まる行から行頭の `}` までの、コメントを除く行。
    fn block<'a>(source: &'a str, head: &str) -> Vec<&'a str> {
        let lines: Vec<&str> = source
            .lines()
            .skip_while(|line| !line.starts_with(head))
            .take_while(|line| *line != "}")
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect();
        assert!(!lines.is_empty(), "{head}");
        lines
    }

    /// 関数の宣言の行の名前。型と寿命の引数は含まない。
    fn fn_name(line: &str) -> Option<&str> {
        line.trim_start()
            .strip_prefix("fn ")?
            .split(['(', '<'])
            .next()
    }

    /// 共通の crate の trait に口が足されたら、既定の本体があっても包みに転送を足す。
    #[test]
    fn the_probe_forwards_every_method_of_the_traits() {
        let probe = include_str!("dispatch_call_probe.rs");
        for (name, source) in [
            ("Capabilities", include_str!("../../core/src/capability.rs")),
            ("Device", include_str!("../../core/src/device.rs")),
            ("MemoryOps", include_str!("../../core/src/memory/ops.rs")),
            (
                "CommandQueue",
                include_str!("../../core/src/execution/submit.rs"),
            ),
            // 追加の列の操作は、`ProbeQueue` が引いた列へ渡す。
            (
                "ProbeQueue",
                include_str!("../../core/src/execution/submit.rs"),
            ),
        ] {
            let (name, wrapper) = match name {
                "ProbeQueue" => ("CommandQueue", "ProbeQueue<'_>"),
                name => (name, "CallProbe"),
            };
            let declared = block(source, &format!("pub trait {name}"));
            let forwarded = block(probe, &format!("impl {name} for {wrapper}"));
            let starts: Vec<usize> = (0..forwarded.len())
                .filter(|&at| fn_name(forwarded[at]).is_some())
                .collect();
            for method in declared.iter().filter_map(|line| fn_name(line)) {
                let Some(n) = starts
                    .iter()
                    .position(|&at| fn_name(forwarded[at]) == Some(method))
                else {
                    panic!("{name}::{method} is not forwarded");
                };
                let end = starts.get(n + 1).copied().unwrap_or(forwarded.len());
                let body = forwarded[starts[n]..end].concat().replace(' ', "");
                // `memory()`・`queue()` だけは包み自身を返す。`CommandQueue` は、包みが既定の列の `ProbeQueue` に委ねる。
                let want = match (name, method) {
                    ("Device", "memory" | "queue") => "{self}".to_owned(),
                    ("MemoryOps", _) => format!("self.inner.memory().{method}("),
                    ("CommandQueue", _) if wrapper == "CallProbe" => {
                        format!("self.default_queue().{method}(")
                    }
                    ("CommandQueue", _) => format!("self.target().{method}("),
                    _ => format!("self.inner.{method}("),
                };
                assert!(body.contains(&want), "{name}::{method}");
            }
        }
    }

    /// 確定は中の device と同じ値を返すので、包みを通ったかは振る舞いでは見分けられない。付け替えはソースで照らす。
    #[test]
    fn a_staging_write_is_rebound_to_the_probe_and_reaches_the_inner_device() {
        let body = block(
            include_str!("dispatch_call_probe.rs"),
            "impl MemoryOps for CallProbe",
        )
        .into_iter()
        .skip_while(|line| fn_name(line) != Some("write_buffer_with"))
        .take_while(|line| *line != "    }")
        .collect::<String>()
        .replace(' ', "");
        assert!(body.ends_with("Ok(write.__backend_rebind(self))"), "{body}");

        let probe = probe();
        let memory = probe.memory();
        let buffer = memory.allocate(8, BufferUsage::UPLOAD).expect("allocate");
        let mut write = memory.write_buffer_with(&buffer, 4, 4).expect("write");
        write.copy_from_slice(&[1, 2, 3, 4]).expect("same length");
        assert_eq!(write.finish(), Ok(()));
        let (sender, receiver) = std::sync::mpsc::channel();
        let callback = Box::new(move |read| sender.send(read).expect("send"));
        memory.download_async(&buffer, 0, 8, callback);
        assert_eq!(receiver.recv(), Ok(Ok(vec![0, 0, 0, 0, 1, 2, 3, 4])));
    }

    /// 行が関数の宣言で始まれば、名前からの部分を返す。可視性と `unsafe`・`const`・`async`・`extern` の修飾を読み飛ばす。
    fn fn_declaration(line: &str) -> Option<&str> {
        let mut rest = line.trim_start();
        while !rest.starts_with("fn ") {
            let (word, tail) = rest.split_once(' ')?;
            let modifier = matches!(word, "pub" | "unsafe" | "const" | "async" | "extern")
                || word.starts_with("pub(")
                || (word.starts_with('"') && word.ends_with('"'));
            if !modifier {
                return None;
            }
            rest = tail.trim_start();
        }
        rest.strip_prefix("fn ")
    }

    /// `word` を含むコードの行（コメントの行を除く）ごとに、直前の関数の宣言を返す。
    fn enclosing_functions<'a>(source: &'a str, word: &str) -> Vec<&'a str> {
        let mut current = "";
        let mut found = Vec::new();
        for line in source.lines().map(str::trim_start) {
            if line.starts_with("//") {
                continue;
            }
            if let Some(declaration) = fn_declaration(line) {
                current = declaration;
            }
            if line.contains(word) {
                found.push(current);
            }
        }
        found
    }

    #[test]
    fn enclosing_functions_see_every_kind_of_declaration() {
        for head in [
            "fn",
            "pub fn",
            "pub(crate) fn",
            "pub(super) unsafe fn",
            "const fn",
            "async fn",
            "pub const unsafe extern \"C\" fn",
        ] {
            let source =
                format!("fn a() {{\n}}\n    {head} b(\n) {{\n    // hit\n    hit();\n}}\n");
            assert_eq!(enclosing_functions(&source, "hit"), vec!["b("], "{head}");
        }
        assert_eq!(
            enclosing_functions("fn a(\nconst X: fn () = hit;\npub struct S;\nhit", "hit"),
            vec!["a("; 2]
        );
    }

    #[test]
    fn the_backend_sets_constants_by_value_and_creates_buffers_only_in_allocate() {
        // `issue_buffer(` は `allocate` と `allocate_placed` の共通の本体。
        let source = include_str!("backend_metal.rs");
        assert_eq!(
            enclosing_functions(source, "setBytes"),
            vec!["set_constants("]
        );
        // `native_buffer(` は device の要る試験が取り込み用の物を作る部品（製品の経路ではない）。
        // `prepare_target_copy(` は描画先からバッファへの写しが使う中間のバッファを作る（dispatch の記録の経路ではない）。
        assert_eq!(
            enclosing_functions(source, "newBuffer"),
            vec!["native_buffer(", "prepare_target_copy(", "issue_buffer("]
        );
    }

    /// 追加の列の操作は、`target` が引いた列へだけ渡る（TASK-326 のポインタ）。
    #[test]
    fn the_probe_queue_calls_only_its_target() {
        let source = include_str!("dispatch_call_probe.rs");
        let head = concat!("impl CommandQueue for ", "ProbeQueue<'_> {");
        assert_eq!(source.matches(head).count(), 1);
        let rest = &source[source.find(head).expect("head")..];
        let body = &rest[..rest.find("\n}\n").expect("end of the block")];
        assert!(body.contains("self.target()"));
        assert!(!body.contains(".queue()"));
        assert!(!body.contains(".inner"));
    }
}
