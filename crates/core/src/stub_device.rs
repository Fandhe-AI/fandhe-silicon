//! feature `test-support` を有効にしたときだけ公開される、試験用の device と provider。
//!
//! GPU も背後実装も使わず、ホストのメモリだけで `Device`・`MemoryOps`・`CommandQueue` を満たす（TASK-156 のポインタ）。
//! 製品の経路からは使わない。メモリ・投入・compute・描画の口は本 module の中の非公開の型で、`StubDevice` 越しにだけ届く。
//!
//! `Device::compute()` は要求のプロファイルで答えが変わる。`CpuOnly` は `None`、`ComputeOnly`・`Graphics` は `Some` を返す
//! （所有形態によらない。TASK-2956 のポインタ）。
//!
//! `Device::textures()` も要求のプロファイルで答えが変わる。`CpuOnly` は `None`、`ComputeOnly`・`Graphics` は `Some` を返す
//! （所有形態によらない。TASK-150 のポインタ）。
//!
//! `Device::bindings()` は `CpuOnly` が `None`、`ComputeOnly`・`Graphics` が `Some` を返す。3 操作は照らさずに値を作る（TASK-152 のポインタ）。
//!
//! `Device::matrices()` は `bindings()` と同じ答え方をする。写しは記録の時に検査し、投入の時に CPU で写す。一時の記憶は
//! 投入を登録した後か、記録を投入せずに捨てたときに手放す（TASK-2754 のポインタ）。
//!
//! `Device::query_sets()` はどのプロファイルでも `Some` を返す。作れるのは `Timestamp` の組だけで、周期は固定の `1.0`。
//! 解決を含む投入は、`poll`・`wait_blocking` が完了を返すまで解決先を確かめていない状態にし、その間の解決の投入の再度の使用と
//! ホストの読み書きは `InvalidArgument` で拒む（dispatch の束縛やコピーが使うバッファは台帳に照らさない）（TASK-609 のポインタ）。
//!
//! `upload` と `download_*` は、範囲の次に、位置と長さが 4 の倍数かを照らす（長さ 0 でも位置を照らす。TASK-1780 のポインタ）。
//! 確保の大きさは制限しないので、4 の倍数でない大きさのバッファの末尾には届かない。
//!
//! バッファの対応付けは、呼び出しの中で済ませてからコールバックを呼ぶ。読み取り用のビューは、対応付けた範囲の写しを貸す。
//! 書き込み用のビューは 0 で埋めた別の置き場を貸し、書いた値はバッファに入らない。このため、書き込み用のビューを貸したことがある
//! バッファの `download_*` と読み出しの向きの対応付けは、`free`・`destroy` まで `Unsupported` を返す（TASK-2959 のポインタ）。
//!
//! feature `graphics` のビルドでは `Device::graphics()` も要求のプロファイルで答えが変わる。`CpuOnly`・`ComputeOnly` は `None`、
//! `Graphics` は `Some` を返す（所有形態によらない。TASK-837 のポインタ）。描画の口は描画先の handle とパイプラインの
//! device の識別子を `render_target::check_render_target_device` などで照らす（TASK-375・TEX-12 のポインタ）。
//!
//! パイプラインを作る操作の能力の要求を受ける版（`create_pipeline_with_requirements` ほか）は、宣言を照らし、
//! device の能力の問合せの値（`StubCaps`）に当ててから印を払い出し、印に要求の列を持たせる。
//! compute の記録の操作（`dispatch_ex`）と描画の記録の操作（`draw`・`draw_ex`）は、印が持つ要求の列を同じ値に当て直す（TASK-2961 のポインタ）。
//! 描画パスの状態を設定する操作（`set_pipeline` ほか）は当て直さない。

mod matrix;

use std::collections::{HashMap, HashSet};
use std::mem::MaybeUninit;
#[cfg(feature = "native-blocking-wait")]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use crate::allocator_report::{
    AllocationReport, AllocatorReport, InternalCounters, MemoryBlockReport, ResourceKind,
};
use crate::binding::{
    BindGroup, BindGroupDescriptor, BindGroupLayout, BindGroupLayoutDescriptor, BindingOps,
    PipelineLayout, PipelineLayoutDescriptor,
};
use crate::capability::{
    API_ADAPTER_AS_CUSTOM, API_ADAPTER_FROM_CUSTOM, API_DEVICE_AS_CUSTOM, API_DEVICE_FROM_CUSTOM,
    API_INSTANCE_AS_CUSTOM, API_INSTANCE_FROM_CORE, API_INSTANCE_FROM_CUSTOM,
    API_INSTANCE_WGSL_LANGUAGE_FEATURES, API_RENDER_PASS_AS_CUSTOM, API_RENDER_PIPELINE_AS_CUSTOM,
    BackendKind, CORE_PORT_UNSUPPORTED, CUSTOM_PORT_AVAILABLE, Capabilities, CapabilityLevel,
    CapabilityQuery, FeatureId, LimitsTable, WEBGPU_DEVICE_PORT, WEBGPU_HANDLE_PORT,
    WEBGPU_PORT_UNSUPPORTED,
};
use crate::capability_requirement::{Requirement, check_requirements, merge_requirements};
use crate::capability_table::{FeatureRow, query_from_table};
use crate::complex::{
    ComplexBuffer, ComplexOp, ComplexOps, ComplexPrecision, validate_complex_operands,
};
use crate::compute_extension::{
    ComputeExtensionValues, PipelineExtensionValues, checked_launch_totals,
};
use crate::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use crate::error::{CompletionState, CompletionStateEx, ContractError, UnsupportedReason};
use crate::execution::fold_device_poll;
#[cfg(feature = "native-blocking-wait")]
use crate::execution::wait_each;
use crate::execution::{
    __BackendSharedEncoderCloser, __backend_next_encoder_id, Binding, BindingLayout,
    CommandEncoder, CommandQueue, ComputeOps, ConstantBinding, ImportedSemaphoreHandle,
    PipelineHandle, PipelineInput, QUERY_SIZE, SubmitToken, ThreadgroupMemory,
    validate_query_resolve, validate_query_set_count,
};
use crate::feature_key::FEATURE_MAPPABLE_PRIMARY_BUFFERS;
#[cfg(feature = "graphics")]
use crate::graphics::check_query_use;
#[cfg(feature = "graphics")]
use crate::graphics::{
    DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat,
    RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport, check_debug_label,
};
use crate::memory::{
    __BackendMapLender, __BackendStagingRegion, AllocationDescriptor, BufferHandle,
    BufferRequirements, BufferUsage, DedicatedRequirement, HeapDescriptor, HeapHandle, HeldMemory,
    MEMORY_PLACEMENT, MapMode, MappedRange, MappedRangeMut, MemoryAdvice, MemoryEvents,
    MemoryLocation, MemoryOps, MemoryPlacement, MemoryReport, PurgeableState, ResidencyPriority,
    ResidencySetHandle, StagingWrite, UsageRole, check_memory_budget, check_memory_limit,
    validate_allocation_size, validate_buffer_range, validate_copy_alignment,
    validate_map_alignment, validate_placement, validate_usage_for_role,
};
#[cfg(feature = "native-blocking-wait")]
use crate::native_kernel::{NativeKernelOps, NativeKernelRequest, NativeKernelRoute};
use crate::pipeline_input_kind::PipelineInputKinds;
use crate::query_set::{
    QuerySetDescriptor, QuerySetHandle, QuerySetOps, QueryType, RecordedUse, ResolveLedger,
};
#[cfg(feature = "graphics")]
use crate::render_target::{RenderTargetHandle, check_render_target_device};
use crate::sampler::{
    SAMPLER_SEPARATE_MIN_MAG_FILTER, SamplerDescriptor, SamplerHandle, check_sampler_descriptor,
};
use crate::shader_runtime_checks::__backend_check_wgsl_options;
use crate::texture::{
    ExternalTexture, ExternalTextureDescriptor, ExternalTexturePlane, ResolvedTextureView,
    TextureDescriptor, TextureDimension, TextureExtent, TextureHandle, TextureOps, TextureUsage,
    TextureView, TextureViewDescriptor, resolve_texture_view, validate_external_texture_descriptor,
    validate_external_texture_planes,
};
use crate::texture_format::TextureFormat;
use crate::texture_format_features::{TextureFormatFeature, TextureFormatFeatures};
use crate::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;

/// 作って破棄していない組の識別子から種類と個数への表。問合せの組の口と描画の口が共有する。
type LiveQuerySets = Arc<Mutex<HashMap<u64, (QueryType, u32)>>>;

/// 組の handle を表に照らす。別の device は `DeviceMismatch`、世代・表・種類・個数の違いは `InvalidArgument`。
fn check_live_query_set(
    device_id: u64,
    live: &HashMap<u64, (QueryType, u32)>,
    set: &QuerySetHandle,
) -> Result<(), ContractError> {
    if set.__backend_device_id() != device_id {
        return Err(ContractError::DeviceMismatch);
    }
    if set.__backend_generation() != device_id {
        return Err(ContractError::InvalidArgument(
            "query set handle generation does not match".to_string(),
        ));
    }
    match live.get(&set.__backend_id()) {
        Some(&(ty, count)) if ty == set.ty() && count == set.count() => Ok(()),
        _ => Err(ContractError::InvalidArgument(
            "query set handle is not live".to_string(),
        )),
    }
}

/// 試験用の device の上限の表。確保の上限だけ持ち、dispatch・テクスチャは 0。
const LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 1 << 28,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

/// 形式の問合せの鍵（`TEXTURE_FORMAT_QUERY_KEYS`）の件数。表の長さに使う。
const TEXTURE_FORMAT_KEY_COUNT: usize = TEXTURE_FORMAT_QUERY_KEYS.len();

/// 形式の問合せの鍵の行に持たせる値。`Unsupported`・理由 `NotSupported`・根拠なし。
const TEXTURE_FORMAT_ROW_QUERY: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::NotSupported),
    evidence: None,
};

/// 形式の問合せの鍵ごとの行。鍵は `TEXTURE_FORMAT_QUERY_KEYS` の並びのまま。
/// `StubDevice::query_ex` が `query_from_table` で引く。
static TEXTURE_FORMAT_QUERY_TABLE: [FeatureRow<CapabilityQuery>; TEXTURE_FORMAT_KEY_COUNT] =
    texture_format_query_table();

/// 鍵の一覧から `TEXTURE_FORMAT_QUERY_TABLE` の行を作る。鍵を手で書き写さないための関数。
const fn texture_format_query_table() -> [FeatureRow<CapabilityQuery>; TEXTURE_FORMAT_KEY_COUNT] {
    let mut rows = [FeatureRow {
        feature: FeatureId(""),
        rule: TEXTURE_FORMAT_ROW_QUERY,
        source: "stub",
    }; TEXTURE_FORMAT_KEY_COUNT];
    let mut i = 0;
    while i < TEXTURE_FORMAT_KEY_COUNT {
        rows[i].feature = TEXTURE_FORMAT_QUERY_KEYS[i];
        i += 1;
    }
    rows
}

/// device の識別子の源。device の世代とハンドル・印の `device_id` に同じ値を使う。
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// 識別子を 1 つ払い出す。尽きたら `u64::MAX` を返す（panic しない）。
fn next_id() -> u64 {
    let mut current = NEXT_ID.load(Ordering::Relaxed);
    loop {
        let Some(next) = current.checked_add(1) else {
            return u64::MAX;
        };
        match NEXT_ID.compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return current,
            Err(actual) => current = actual,
        }
    }
}

/// 錠を取る。毒化していても中身を使い続ける。
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// バッファの表。
struct Buffers {
    next_id: u64,
    map: HashMap<u64, Vec<u8>>,
    /// 確保のときに記録した用途。
    usages: HashMap<u64, BufferUsage>,
    /// 置き場を指定した確保の write-combined の指定。指定しない確保は載せない。
    write_combined: HashMap<u64, bool>,
    /// 確保と解放の数。
    counters: InternalCounters,
    /// 確保の長さの和の最大。
    peak: u64,
    /// 使用量の上限。
    limit: Option<u64>,
    /// 対応付け中のバッファの対応付け。
    mappings: HashMap<u64, StubMapping>,
    /// 書き込み用のビューを貸したことがあるバッファ。書いた値はこの表の中身に入らないので、以後の読み出しを断る。
    write_lent: HashSet<u64>,
    /// 貸し出しの番号から、貸したバッファの識別子への表。
    loans: HashMap<u64, u64>,
    next_loan: u64,
}

/// 1 つのバッファの対応付け。
struct StubMapping {
    mode: MapMode,
    offset: u64,
    len: u64,
    /// 戻っていないビューの数。
    lent: u64,
    /// 対応付けた範囲の写しの `ReadCopies` の中の位置。最初に読み取り用のビューを貸すときに作る。
    copy: Option<usize>,
}

impl Buffers {
    /// 確保の長さの和。
    fn held(&self) -> u64 {
        self.map.values().map(|data| data.len() as u64).sum()
    }

    /// 貸し出しを 1 つ数え、その番号を返す。番号が尽きたら何も変えずに `AllocationFailed`。
    fn lend(&mut self, id: u64, len: u64) -> Result<u64, ContractError> {
        let failed = || ContractError::AllocationFailed {
            requested_bytes: len,
        };
        let loan = self.next_loan;
        let next = loan.checked_add(1).ok_or_else(failed)?;
        let Some(mapping) = self.mappings.get_mut(&id) else {
            return Err(invalid_argument("buffer is not mapped"));
        };
        mapping.lent = mapping.lent.checked_add(1).ok_or_else(failed)?;
        self.next_loan = next;
        self.loans.insert(loan, id);
        Ok(loan)
    }
}

/// 対応付け中のバッファを `InvalidArgument` で断る。
fn check_not_mapped(mappings: &HashMap<u64, StubMapping>, id: u64) -> Result<(), ContractError> {
    if mappings.contains_key(&id) {
        return Err(invalid_argument("buffer is mapped"));
    }
    Ok(())
}

/// ビューの貸し出しの戻し先。知らない番号と戻し済みの番号では何もしない。
struct ViewLender(Arc<Mutex<Buffers>>);

impl __BackendMapLender for ViewLender {
    fn release(&self, loan: u64) {
        let mut buffers = lock(&self.0);
        let Some(id) = buffers.loans.remove(&loan) else {
            return;
        };
        if let Some(mapping) = buffers.mappings.get_mut(&id) {
            mapping.lent = mapping.lent.saturating_sub(1);
        }
    }
}

/// 読み取り用のビューに貸す写しの置き場。足すだけで外さないので、錠を持たずに device の借用の寿命で貸せる。
/// 写しは device を落とすときに解放する。
#[derive(Default)]
struct ReadCopies {
    first: OnceLock<Box<ReadCopy>>,
}

struct ReadCopy {
    bytes: Box<[u8]>,
    next: OnceLock<Box<ReadCopy>>,
}

impl ReadCopies {
    /// 写しを末尾に足し、その位置を返す。
    fn push(&self, bytes: Box<[u8]>) -> usize {
        let mut node = Box::new(ReadCopy {
            bytes,
            next: OnceLock::new(),
        });
        let mut slot = &self.first;
        let mut index = 0;
        loop {
            while let Some(used) = slot.get() {
                slot = &used.next;
                index += 1;
            }
            match slot.set(node) {
                Ok(()) => return index,
                Err(back) => node = back,
            }
        }
    }

    fn get(&self, index: usize) -> Option<&[u8]> {
        let mut node = self.first.get()?;
        for _ in 0..index {
            node = node.next.get()?;
        }
        Some(&node.bytes)
    }
}

impl Drop for ReadCopies {
    /// 前から 1 つずつ外す。連なりの長さだけ再帰しないため。
    fn drop(&mut self) {
        let mut next = self.first.take();
        while let Some(mut node) = next {
            next = node.next.take();
        }
    }
}

fn invalid_argument(message: &str) -> ContractError {
    ContractError::InvalidArgument(message.to_string())
}

/// ホストのメモリで動く `MemoryOps`。`StubDevice` が持つ。
struct StubMemory {
    backend: BackendKind,
    id: u64,
    buffers: Arc<Mutex<Buffers>>,
    /// 解決先の台帳。錠は `buffers` の後に取る。
    ledger: Arc<Mutex<ResolveLedger>>,
    read_copies: ReadCopies,
}

impl StubMemory {
    fn new(backend: BackendKind, id: u64, ledger: Arc<Mutex<ResolveLedger>>) -> Self {
        Self {
            backend,
            id,
            buffers: Arc::new(Mutex::new(Buffers {
                next_id: 1,
                map: HashMap::new(),
                usages: HashMap::new(),
                write_combined: HashMap::new(),
                counters: InternalCounters::new(),
                peak: 0,
                limit: None,
                mappings: HashMap::new(),
                write_lent: HashSet::new(),
                loans: HashMap::new(),
                next_loan: 1,
            })),
            ledger,
            read_copies: ReadCopies::default(),
        }
    }

    /// 扱わない操作の値。
    fn unsupported(&self, op: &'static str) -> ContractError {
        ContractError::Unsupported {
            op,
            backend: self.backend,
        }
    }

    /// 自分の払い出したハンドルなら表・用途・対応付け・台帳から外す。別の device・解放済みは何もしない。
    /// 貸し出し中でも外す。後から戻った貸し出しは、番号が表に無いので何もしない。
    fn release_buffer(&self, buffer: BufferHandle) {
        let mut guard = lock(&self.buffers);
        if self.check(&mut guard.map, &buffer).is_ok() {
            remove_buffer(&mut guard, &self.ledger, buffer.__backend_id());
        }
    }

    /// ハンドルが自分の払い出したものか照合し、表の中の記録を返す。
    fn check<'a>(
        &self,
        map: &'a mut HashMap<u64, Vec<u8>>,
        handle: &BufferHandle,
    ) -> Result<&'a mut Vec<u8>, ContractError> {
        if handle.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        let Some(data) = map.get_mut(&handle.__backend_id()) else {
            return Err(ContractError::InvalidArgument(
                "buffer handle is not live".to_string(),
            ));
        };
        if handle.__backend_generation() != self.id {
            return Err(ContractError::InvalidArgument(
                "buffer handle generation does not match".to_string(),
            ));
        }
        if u64::try_from(data.len()).ok() != Some(handle.size()) {
            return Err(ContractError::InvalidArgument(
                "buffer handle size does not match".to_string(),
            ));
        }
        Ok(data)
    }

    /// 対応付けの範囲と状態を照らし、通れば対応付け中にする。`map_async` の 2 版が共有する。
    fn begin_map(
        &self,
        buffer: &BufferHandle,
        mode: MapMode,
        offset: u64,
        len: u64,
    ) -> Result<(), ContractError> {
        let id = buffer.__backend_id();
        let mut guard = lock(&self.buffers);
        let alloc_len = self.check(&mut guard.map, buffer)?.len();
        let declared = guard.usages.get(&id).copied();
        let role = match mode {
            MapMode::Read => UsageRole::MapRead,
            MapMode::Write => UsageRole::MapWrite,
        };
        validate_usage_for_role(declared.unwrap_or(BufferUsage::empty()), role)?;
        validate_buffer_range(offset, len, u64::try_from(alloc_len).unwrap_or(u64::MAX))?;
        validate_map_alignment(offset, len)?;
        lock(&self.ledger).check_host_access(id)?;
        check_not_mapped(&guard.mappings, id)?;
        if mode == MapMode::Read && guard.write_lent.contains(&id) {
            return Err(self.unsupported("map_async"));
        }
        let mapping = StubMapping {
            mode,
            offset,
            len,
            lent: 0,
            copy: None,
        };
        guard.mappings.insert(id, mapping);
        Ok(())
    }

    /// ビューの範囲を対応付けに照らし、対応付けた範囲の先頭からの位置を返す。`offset` はバッファの先頭からの位置。
    fn check_view(
        mapping: Option<&StubMapping>,
        mode: MapMode,
        offset: u64,
        len: u64,
    ) -> Result<u64, ContractError> {
        let Some(mapping) = mapping else {
            return Err(invalid_argument("buffer is not mapped"));
        };
        if mapping.mode != mode {
            return Err(invalid_argument("buffer is mapped for the other direction"));
        }
        let Some(relative) = offset.checked_sub(mapping.offset) else {
            return Err(invalid_argument("view starts before the mapped range"));
        };
        validate_buffer_range(relative, len, mapping.len)?;
        validate_map_alignment(offset, len)?;
        Ok(relative)
    }

    /// 対応付けた範囲の写しの位置を返す。無ければ作る。
    fn read_copy(&self, buffers: &mut Buffers, id: u64) -> Result<usize, ContractError> {
        let (Some(mapping), Some(data)) = (buffers.mappings.get_mut(&id), buffers.map.get(&id))
        else {
            return Err(invalid_argument("buffer is not mapped"));
        };
        if let Some(index) = mapping.copy {
            return Ok(index);
        }
        let bytes = copy_range(data, mapping.offset, mapping.len)?.into_boxed_slice();
        let index = self.read_copies.push(bytes);
        mapping.copy = Some(index);
        Ok(index)
    }

    /// 範囲と、位置と長さが 4 の倍数かを照らして読み出す。`download_*` が共有し、`op` はその名前。
    fn read_range(
        &self,
        op: &'static str,
        src: &BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<Vec<u8>, ContractError> {
        let id = src.__backend_id();
        let mut guard = lock(&self.buffers);
        let buffers = &mut *guard;
        let data = self.check(&mut buffers.map, src)?;
        lock(&self.ledger).check_host_access(id)?;
        check_not_mapped(&buffers.mappings, id)?;
        let alloc_len = u64::try_from(data.len()).unwrap_or(u64::MAX);
        validate_buffer_range(offset, len, alloc_len)?;
        validate_copy_alignment(offset, len)?;
        if buffers.write_lent.contains(&id) {
            return Err(self.unsupported(op));
        }
        copy_range(data, offset, len)
    }

    /// `write_buffer_with` と、その確定が共有する照らし。通れば書き先の範囲を返す。
    fn staging_target<'a>(
        &self,
        buffers: &'a mut Buffers,
        dst: &BufferHandle,
        dst_offset: u64,
        len: u64,
    ) -> Result<&'a mut [u8], ContractError> {
        let id = dst.__backend_id();
        let data = self.check(&mut buffers.map, dst)?;
        let declared = buffers.usages.get(&id).copied();
        validate_usage_for_role(
            declared.unwrap_or(BufferUsage::empty()),
            UsageRole::UploadDestination,
        )?;
        lock(&self.ledger).check_host_access(id)?;
        check_not_mapped(&buffers.mappings, id)?;
        let alloc_len = u64::try_from(data.len()).unwrap_or(u64::MAX);
        validate_buffer_range(dst_offset, len, alloc_len)?;
        validate_copy_alignment(dst_offset, len)?;
        usize::try_from(dst_offset)
            .ok()
            .zip(usize::try_from(len).ok())
            .and_then(|(start, len)| data.get_mut(start..start.checked_add(len)?))
            .ok_or_else(|| invalid_argument("range is outside the buffer"))
    }
}

/// `data` の `offset` から `len` バイト。範囲の外は `InvalidArgument`。
fn range_of(data: &[u8], offset: u64, len: u64) -> Result<&[u8], ContractError> {
    usize::try_from(offset)
        .ok()
        .zip(usize::try_from(len).ok())
        .and_then(|(start, len)| data.get(start..start.checked_add(len)?))
        .ok_or_else(|| invalid_argument("range is outside the buffer"))
}

/// `data` の範囲を新しい列へ写す。範囲の外は `InvalidArgument`、確保できなければ `AllocationFailed`。
fn copy_range(data: &[u8], offset: u64, len: u64) -> Result<Vec<u8>, ContractError> {
    let slice = range_of(data, offset, len)?;
    let mut out = Vec::new();
    out.try_reserve_exact(slice.len())
        .map_err(|_| ContractError::AllocationFailed {
            requested_bytes: len,
        })?;
    out.extend_from_slice(slice);
    Ok(out)
}

/// `value` を `len` 個並べた列。確保できなければ `AllocationFailed`。
fn filled<T: Copy>(len: u64, value: T) -> Result<Vec<T>, ContractError> {
    let failed = || ContractError::AllocationFailed {
        requested_bytes: len.saturating_mul(size_of::<T>() as u64),
    };
    let len = usize::try_from(len).map_err(|_| failed())?;
    let mut out = Vec::new();
    out.try_reserve_exact(len).map_err(|_| failed())?;
    out.resize(len, value);
    Ok(out)
}

impl MemoryOps for StubMemory {
    fn copy_buffer_to_buffer(
        &self,
        _encoder: &mut CommandEncoder,
        _src: &BufferHandle,
        _src_offset: u64,
        _dst: &BufferHandle,
        _dst_offset: u64,
        _size: u64,
    ) -> Result<(), ContractError> {
        Err(ContractError::Unsupported {
            op: "copy_buffer_to_buffer",
            backend: self.backend,
        })
    }

    fn clear_buffer(
        &self,
        _encoder: &mut CommandEncoder,
        _buffer: &BufferHandle,
        _offset: u64,
        _size: u64,
    ) -> Result<(), ContractError> {
        Err(ContractError::Unsupported {
            op: "clear_buffer",
            backend: self.backend,
        })
    }

    fn allocate(&self, byte_len: u64, usage: BufferUsage) -> Result<BufferHandle, ContractError> {
        validate_allocation_size(byte_len, LIMITS.max_buffer_bytes)?;
        let failed = || ContractError::AllocationFailed {
            requested_bytes: byte_len,
        };
        let len = usize::try_from(byte_len).map_err(|_| failed())?;
        let mut guard = lock(&self.buffers);
        check_memory_limit(guard.held(), byte_len, guard.limit, byte_len)?;
        let mut data = Vec::new();
        data.try_reserve_exact(len).map_err(|_| failed())?;
        data.resize(len, 0);
        let id = guard.next_id;
        guard.next_id = id.checked_add(1).ok_or_else(failed)?;
        guard.map.insert(id, data);
        guard.usages.insert(id, usage);
        guard
            .counters
            .record_allocate(ResourceKind::Buffer, Some(byte_len));
        guard.peak = guard.peak.max(guard.held());
        Ok(BufferHandle::__backend_new(
            self.id, id, self.id, byte_len, usage,
        ))
    }

    /// ふつうの確保と同じに扱う。解放した場所は使い回さない。
    fn allocate_transient(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        self.allocate(byte_len, usage)
    }

    fn upload(
        &self,
        dst: &BufferHandle,
        dst_offset: u64,
        bytes: &[u8],
    ) -> Result<(), ContractError> {
        let mut guard = lock(&self.buffers);
        let buffers = &mut *guard;
        let data = self.check(&mut buffers.map, dst)?;
        lock(&self.ledger).check_host_access(dst.__backend_id())?;
        check_not_mapped(&buffers.mappings, dst.__backend_id())?;
        let len = u64::try_from(bytes.len())
            .map_err(|_| ContractError::InvalidArgument("upload length overflows".to_string()))?;
        let alloc_len = u64::try_from(data.len()).unwrap_or(u64::MAX);
        validate_buffer_range(dst_offset, len, alloc_len)?;
        validate_copy_alignment(dst_offset, len)?;
        let out_of_range =
            || ContractError::InvalidArgument("range is outside the buffer".to_string());
        let start = usize::try_from(dst_offset).map_err(|_| out_of_range())?;
        let end = start.checked_add(bytes.len()).ok_or_else(out_of_range)?;
        let Some(slice) = data.get_mut(start..end) else {
            return Err(out_of_range());
        };
        slice.copy_from_slice(bytes);
        Ok(())
    }

    fn write_buffer_with<'a>(
        &'a self,
        dst: &'a BufferHandle,
        dst_offset: u64,
        size: u64,
    ) -> Result<StagingWrite<'a>, ContractError> {
        self.staging_target(&mut lock(&self.buffers), dst, dst_offset, size)?;
        let region = __BackendStagingRegion::new(size)?;
        Ok(StagingWrite::__backend_new(self, dst, dst_offset, region))
    }

    fn finish_buffer_write(
        &self,
        dst: &BufferHandle,
        dst_offset: u64,
        region: __BackendStagingRegion,
    ) -> Result<(), ContractError> {
        let bytes = region.as_slice();
        let len = u64::try_from(bytes.len())
            .map_err(|_| invalid_argument("staging region length overflows"))?;
        let mut guard = lock(&self.buffers);
        self.staging_target(&mut guard, dst, dst_offset, len)?
            .copy_from_slice(bytes);
        Ok(())
    }

    #[cfg(feature = "native-blocking-wait")]
    fn download_blocking(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
    ) -> Result<Vec<u8>, ContractError> {
        self.read_range("download_blocking", src, src_offset, byte_len)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn download_async(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
    ) {
        let result = self.read_range("download_async", src, src_offset, byte_len);
        callback(result);
    }

    #[cfg(target_arch = "wasm32")]
    fn download_async(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>)>,
    ) {
        let result = self.read_range("download_async", src, src_offset, byte_len);
        callback(result);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn map_async(
        &self,
        buffer: &BufferHandle,
        mode: MapMode,
        offset: u64,
        len: u64,
        callback: Box<dyn FnOnce(Result<(), ContractError>) + Send>,
    ) {
        let result = self.begin_map(buffer, mode, offset, len);
        callback(result);
    }

    #[cfg(target_arch = "wasm32")]
    fn map_async(
        &self,
        buffer: &BufferHandle,
        mode: MapMode,
        offset: u64,
        len: u64,
        callback: Box<dyn FnOnce(Result<(), ContractError>)>,
    ) {
        let result = self.begin_map(buffer, mode, offset, len);
        callback(result);
    }

    fn unmap(&self, buffer: &mut BufferHandle) -> Result<(), ContractError> {
        let id = buffer.__backend_id();
        let mut guard = lock(&self.buffers);
        self.check(&mut guard.map, buffer)?;
        if guard.mappings.get(&id).is_some_and(|m| m.lent > 0) {
            return Err(invalid_argument("a view of the buffer is still alive"));
        }
        guard.mappings.remove(&id);
        Ok(())
    }

    fn mapped_range<'a>(
        &'a self,
        buffer: &'a BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<MappedRange<'a>, ContractError> {
        let id = buffer.__backend_id();
        let mut guard = lock(&self.buffers);
        self.check(&mut guard.map, buffer)?;
        let start = Self::check_view(guard.mappings.get(&id), MapMode::Read, offset, len)?;
        let index = self.read_copy(&mut guard, id)?;
        let bytes = range_of(self.read_copies.get(index).unwrap_or(&[]), start, len)?;
        let loan = guard.lend(id, len)?;
        drop(guard);
        let lender = Arc::new(ViewLender(Arc::clone(&self.buffers)));
        Ok(MappedRange::__backend_new_lent(bytes, lender, loan))
    }

    /// 0 で埋めた新しい置き場を貸す。書いた値はバッファの中身に入れず、このバッファの以後の読み出しを断る。
    ///
    /// 置き場（`len` バイト）は取得ごとに 1 つ残り、device を落としても解放されない。
    fn mapped_range_mut<'a>(
        &'a self,
        buffer: &'a mut BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<MappedRangeMut<'a>, ContractError> {
        let id = buffer.__backend_id();
        let mut guard = lock(&self.buffers);
        self.check(&mut guard.map, buffer)?;
        let mapping = guard.mappings.get(&id);
        Self::check_view(mapping, MapMode::Write, offset, len)?;
        if mapping.is_some_and(|m| m.lent > 0) {
            return Err(invalid_argument(
                "a write view of the buffer is still alive",
            ));
        }
        let bytes = filled(len, MaybeUninit::new(0u8))?;
        let loan = guard.lend(id, len)?;
        guard.write_lent.insert(id);
        drop(guard);
        let lender = Arc::new(ViewLender(Arc::clone(&self.buffers)));
        let bytes = Box::leak(bytes.into_boxed_slice());
        Ok(MappedRangeMut::__backend_new_lent(bytes, lender, loan))
    }

    fn free(&self, buffer: BufferHandle) {
        self.release_buffer(buffer);
    }

    fn destroy(&self, buffer: BufferHandle) {
        self.release_buffer(buffer);
    }

    /// 扱う置き場は `CpuVisible` だけ。write-combined の指定は、値を覚えるだけで動きは変わらない。
    /// この device は heap を持たないので、予算の指定がある確保は、使用量の上限を照らした後に必ず失敗する。
    fn allocate_placed(&self, desc: &AllocationDescriptor) -> Result<BufferHandle, ContractError> {
        validate_allocation_size(desc.byte_len(), LIMITS.max_buffer_bytes)?;
        validate_placement(desc)?;
        if desc.placement() != MemoryPlacement::CpuVisible {
            return Err(self.unsupported("allocate_placed"));
        }
        if desc.within_budget() {
            // 上限の拒否を先に返す。錠は報告を作る前に放す。
            {
                let guard = lock(&self.buffers);
                let len = desc.byte_len();
                check_memory_limit(guard.held(), len, guard.limit, len)?;
            }
            let report = self.memory_report();
            check_memory_budget(
                report.total_budget(),
                report.total_usage(),
                desc.byte_len(),
                desc.byte_len(),
                "allocate_placed",
                self.backend,
            )?;
        }
        let buffer = self.allocate(desc.byte_len(), desc.usage())?;
        lock(&self.buffers)
            .write_combined
            .insert(buffer.__backend_id(), desc.write_combined());
        Ok(buffer)
    }

    fn is_write_combined(&self, buffer: &BufferHandle) -> Result<bool, ContractError> {
        let mut guard = lock(&self.buffers);
        self.check(&mut guard.map, buffer)?;
        guard
            .write_combined
            .get(&buffer.__backend_id())
            .copied()
            .ok_or_else(|| {
                ContractError::InvalidArgument(
                    "buffer was not allocated with a CPU-visible or unified placement".into(),
                )
            })
    }

    fn prefetch_buffer(
        &self,
        _buffer: &BufferHandle,
        _offset: u64,
        _size: u64,
        _to: MemoryLocation,
    ) -> Result<(), ContractError> {
        Err(self.unsupported("prefetch_buffer"))
    }

    fn advise_buffer(
        &self,
        _buffer: &BufferHandle,
        _offset: u64,
        _size: u64,
        _advice: MemoryAdvice,
    ) -> Result<(), ContractError> {
        Err(self.unsupported("advise_buffer"))
    }

    fn discard_buffer(
        &self,
        _buffer: &BufferHandle,
        _offset: u64,
        _size: u64,
    ) -> Result<(), ContractError> {
        Err(self.unsupported("discard_buffer"))
    }

    fn discard_and_prefetch_buffer(
        &self,
        _buffer: &BufferHandle,
        _offset: u64,
        _size: u64,
        _to: MemoryLocation,
    ) -> Result<(), ContractError> {
        Err(self.unsupported("discard_and_prefetch_buffer"))
    }

    fn create_residency_set(&self) -> Result<ResidencySetHandle, ContractError> {
        Err(ContractError::Unsupported {
            op: "create_residency_set",
            backend: self.backend,
        })
    }

    fn residency_set_add(
        &self,
        _: &ResidencySetHandle,
        _: &BufferHandle,
    ) -> Result<(), ContractError> {
        Err(ContractError::Unsupported {
            op: "residency_set_add",
            backend: self.backend,
        })
    }

    fn residency_set_remove(
        &self,
        _: &ResidencySetHandle,
        _: &BufferHandle,
    ) -> Result<(), ContractError> {
        Err(ContractError::Unsupported {
            op: "residency_set_remove",
            backend: self.backend,
        })
    }

    fn residency_set_commit(&self, _: &ResidencySetHandle) -> Result<(), ContractError> {
        Err(ContractError::Unsupported {
            op: "residency_set_commit",
            backend: self.backend,
        })
    }

    fn release_residency_set(&self, _: ResidencySetHandle) {}

    fn create_heap(&self, _: &HeapDescriptor) -> Result<HeapHandle, ContractError> {
        Err(self.unsupported("create_heap"))
    }

    fn place_buffer(
        &self,
        _: &HeapHandle,
        _: u64,
        _: u64,
        _: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        Err(self.unsupported("place_buffer"))
    }

    fn release_heap(&self, _: HeapHandle) {}

    fn heap_max_available(&self, _: &HeapHandle, _: u64) -> Result<u64, ContractError> {
        Err(self.unsupported("heap_max_available"))
    }

    fn heap_purgeable_state(&self, _: &HeapHandle) -> Result<PurgeableState, ContractError> {
        Err(self.unsupported("heap_purgeable_state"))
    }

    fn buffer_requirements(
        &self,
        _: u64,
        _: BufferUsage,
    ) -> Result<BufferRequirements, ContractError> {
        Err(self.unsupported("buffer_requirements"))
    }

    fn dedicated_requirement(
        &self,
        _: u64,
        _: BufferUsage,
    ) -> Result<DedicatedRequirement, ContractError> {
        Err(self.unsupported("dedicated_requirement"))
    }

    fn set_residency_priority(
        &self,
        _: &BufferHandle,
        _: ResidencyPriority,
    ) -> Result<(), ContractError> {
        Err(ContractError::Unsupported {
            op: "set_residency_priority",
            backend: self.backend,
        })
    }

    fn set_residency_limit(&self, _: Option<u64>) -> Result<(), ContractError> {
        Err(ContractError::Unsupported {
            op: "set_residency_limit",
            backend: self.backend,
        })
    }

    /// 再利用の空きは持たない。heap の一覧は空。
    fn memory_report(&self) -> MemoryReport {
        let guard = lock(&self.buffers);
        let held = HeldMemory::new(guard.held(), 0, guard.peak, guard.limit);
        MemoryReport::new(Vec::new(), held, LIMITS.max_buffer_bytes)
    }

    fn reset_peak_memory(&self) {
        let mut guard = lock(&self.buffers);
        guard.peak = guard.held();
    }

    fn set_memory_limit(&self, limit: Option<u64>) -> Result<(), ContractError> {
        lock(&self.buffers).limit = limit;
        Ok(())
    }

    fn release_cached_memory(&self) -> Result<u64, ContractError> {
        Ok(0)
    }

    fn take_memory_events(&self) -> Result<MemoryEvents, ContractError> {
        Err(ContractError::Unsupported {
            op: "take_memory_events",
            backend: self.backend,
        })
    }
}

/// 開いている記録先の集合。破棄時の hook を兼ねる。
struct OpenEncoders {
    ids: Mutex<HashSet<u64>>,
    /// 記録先ごとの問合せの組の記録。
    records: Mutex<HashMap<u64, Vec<StubQueryRecord>>>,
    /// 記録先ごとの行列の記録と一時の記憶。
    matrices: Mutex<HashMap<u64, matrix::StubMatrixRecording>>,
    /// 一時の記憶を手放すための、`StubMemory` と共有する表。
    buffers: Arc<Mutex<Buffers>>,
    ledger: Arc<Mutex<ResolveLedger>>,
}

/// 記録先に積んだ問合せの組の記録。
#[derive(Clone, Copy)]
enum StubQueryRecord {
    Timestamp,
    Resolve { destination: u64 },
}

impl OpenEncoders {
    /// 全部が開いていて重複が無いときだけ、まとめて閉じる。
    fn claim(&self, ids: &[u64]) -> Result<(), ContractError> {
        let mut set = lock(&self.ids);
        let mut seen = HashSet::new();
        for id in ids {
            if !set.contains(id) || !seen.insert(*id) {
                return Err(ContractError::InvalidArgument(
                    "command encoder is not open on this queue".to_string(),
                ));
            }
        }
        for id in ids {
            set.remove(id);
        }
        Ok(())
    }
}

impl __BackendSharedEncoderCloser for OpenEncoders {
    fn close(&self, id: u64) {
        lock(&self.ids).remove(&id);
        lock(&self.records).remove(&id);
        let recording = lock(&self.matrices).remove(&id);
        if let Some(mut recording) = recording {
            self.release(recording.take_temporaries());
        }
    }
}

impl OpenEncoders {
    /// 一時の記憶を手放す。表と台帳の錠を持たずに呼ぶ。
    fn release(&self, temporaries: Vec<BufferHandle>) {
        let mut buffers = lock(&self.buffers);
        for handle in temporaries {
            remove_buffer(&mut buffers, &self.ledger, handle.__backend_id());
        }
    }
}

/// 確保の表・用途・対応付け・台帳から 1 つ外す。表の錠を持つ側が呼ぶ。
fn remove_buffer(buffers: &mut Buffers, ledger: &Mutex<ResolveLedger>, id: u64) {
    if let Some(data) = buffers.map.remove(&id) {
        buffers.counters.record_free(ResourceKind::Buffer);
        buffers
            .counters
            .record_lower_release(ResourceKind::Buffer, data.len() as u64);
    }
    buffers.usages.remove(&id);
    buffers.write_combined.remove(&id);
    buffers.mappings.remove(&id);
    buffers.write_lent.remove(&id);
    buffers.loans.retain(|_, lent| *lent != id);
    lock(ledger).release(id);
}

/// 投入のために表から取り出した行列の記録。破棄で一時の記憶を手放す。
struct TakenMatrices<'a> {
    open: &'a OpenEncoders,
    recordings: Vec<matrix::StubMatrixRecording>,
}

impl Drop for TakenMatrices<'_> {
    fn drop(&mut self) {
        for recording in &mut self.recordings {
            self.open.release(recording.take_temporaries());
        }
    }
}

/// 投入の印を 1 つ払い出す。queue と描画の口が同じ源を共有し、尽きたら `BackendFailure { op, .. }` を返す。
fn issue_token(
    sequence: &AtomicU64,
    backend: BackendKind,
    id: u64,
    op: &'static str,
) -> Result<SubmitToken, ContractError> {
    let mut current = sequence.load(Ordering::Relaxed);
    loop {
        let Some(next) = current.checked_add(1) else {
            return Err(ContractError::BackendFailure {
                op,
                backend,
                detail: "submission sequence space is exhausted".to_string(),
            });
        };
        match sequence.compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return Ok(SubmitToken::__backend_new(id, current, id)),
            Err(actual) => current = actual,
        }
    }
}

/// 投入を即時に完了済みとして扱う `CommandQueue`。`StubDevice` が持つ。
struct StubQueue {
    backend: BackendKind,
    id: u64,
    open: Arc<OpenEncoders>,
    next_sequence: Arc<AtomicU64>,
    /// `StubMemory` と共有するバッファの表。錠は `ledger` より先に取る。
    buffers: Arc<Mutex<Buffers>>,
    ledger: Arc<Mutex<ResolveLedger>>,
}

impl StubQueue {
    fn new(
        backend: BackendKind,
        id: u64,
        buffers: Arc<Mutex<Buffers>>,
        ledger: Arc<Mutex<ResolveLedger>>,
    ) -> Self {
        Self {
            backend,
            id,
            open: Arc::new(OpenEncoders {
                ids: Mutex::new(HashSet::new()),
                records: Mutex::new(HashMap::new()),
                matrices: Mutex::new(HashMap::new()),
                buffers: Arc::clone(&buffers),
                ledger: Arc::clone(&ledger),
            }),
            next_sequence: Arc::new(AtomicU64::new(1)),
            buffers,
            ledger,
        }
    }

    /// 渡した記録先の問合せの組の記録を取り出し、台帳に照らし、通ったら投入の印を得て
    /// 解決先を登録する。検査・印の発行・登録は同じ台帳の錠の下で行い、並行する投入が
    /// 同じ解決先で両方とも検査を通ることを防ぐ。拒むときは記録を捨てる。
    /// 対応付け中の解決先は `InvalidArgument` で拒む。登録までバッファの表の錠を持ち、間に対応付けられることを防ぐ。
    /// `before_issue` は検査を通った後、印の発行の前に呼ぶ。
    fn check_and_issue(
        &self,
        ids: &[u64],
        before_issue: impl FnOnce(),
    ) -> Result<SubmitToken, ContractError> {
        let mut uses = Vec::new();
        {
            let mut records = lock(&self.open.records);
            for id in ids {
                for r in records.remove(id).unwrap_or_default() {
                    if let StubQueryRecord::Resolve { destination } = r {
                        uses.push(destination);
                    }
                }
            }
        }
        let recorded: Vec<RecordedUse<'_>> = uses
            .iter()
            .map(|d| RecordedUse::Resolve { destination: *d })
            .collect();
        // この関数を抜けるどの道でも、一時の記憶を手放す。錠より先に宣言し、錠を放した後に破棄させる。
        let mut matrices = TakenMatrices {
            open: &self.open,
            recordings: Vec::new(),
        };
        {
            let mut table = lock(&self.open.matrices);
            matrices
                .recordings
                .extend(ids.iter().filter_map(|id| table.remove(id)));
        }
        let mut buffers = lock(&self.buffers);
        for d in &uses {
            check_not_mapped(&buffers.mappings, *d)?;
        }
        for recording in &matrices.recordings {
            recording.check(&buffers, self.backend)?;
        }
        let mut ledger = lock(&self.ledger);
        ledger.check_submission(&recorded)?;
        before_issue();
        let token = self.issue()?;
        for d in &uses {
            ledger.register_resolve(*d, token.sequence);
        }
        for recording in &matrices.recordings {
            recording.run(&mut buffers.map);
        }
        Ok(token)
    }

    /// 投入の印を 1 つ払い出す。
    fn issue(&self) -> Result<SubmitToken, ContractError> {
        issue_token(&self.next_sequence, self.backend, self.id, "submit")
    }

    /// 印が自分の device のものか照合する。
    fn check_token(&self, token: &SubmitToken) -> Result<(), ContractError> {
        if token.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        if token.generation != self.id {
            return Err(ContractError::DeviceLost {
                generation: token.generation,
            });
        }
        if token.sequence == 0 || token.sequence >= self.next_sequence.load(Ordering::Relaxed) {
            return Err(ContractError::InvalidArgument(
                "submit token sequence was not issued by this queue".to_string(),
            ));
        }
        Ok(())
    }
}

impl CommandQueue for StubQueue {
    fn create_encoder(&self) -> CommandEncoder {
        match __backend_next_encoder_id() {
            Some(id) => {
                lock(&self.open.ids).insert(id);
                CommandEncoder::__backend_new_shared(
                    id,
                    self.open.clone() as Arc<dyn __BackendSharedEncoderCloser>,
                )
            }
            None => CommandEncoder::__backend_new(0, None),
        }
    }

    fn submit(
        &self,
        mut commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        if !wait.is_empty() {
            return Err(ContractError::Unsupported {
                op: "submit(wait)",
                backend: self.backend,
            });
        }
        let id = commands.__backend_id();
        self.open.claim(&[id])?;
        self.check_and_issue(&[id], || commands.__backend_disarm_closer())
    }

    fn submit_many(
        &self,
        mut commands: Vec<CommandEncoder>,
        after: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        if commands.is_empty() {
            return Err(ContractError::InvalidArgument(
                "submit_many requires at least one command encoder".to_string(),
            ));
        }
        if !wait.is_empty() {
            return Err(ContractError::Unsupported {
                op: "submit_many(wait)",
                backend: self.backend,
            });
        }
        for token in after {
            self.check_token(token)?;
        }
        let ids: Vec<u64> = commands.iter().map(|c| c.__backend_id()).collect();
        self.open.claim(&ids)?;
        self.check_and_issue(&ids, || {
            for c in &mut commands {
                c.__backend_disarm_closer();
            }
        })
    }

    fn submit_with_residency_sets(
        &self,
        commands: Vec<CommandEncoder>,
        after: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
        residency_sets: &[&ResidencySetHandle],
    ) -> Result<SubmitToken, ContractError> {
        if residency_sets.is_empty() {
            return self.submit_many(commands, after, wait);
        }
        Err(ContractError::Unsupported {
            op: "submit_with_residency_sets",
            backend: self.backend,
        })
    }

    fn poll(&self, token: SubmitToken) -> CompletionState {
        if token.__backend_device_id() != self.id
            || token.generation != self.id
            || token.sequence == 0
            || token.sequence >= self.next_sequence.load(Ordering::Relaxed)
        {
            return CompletionState::Lost;
        }
        lock(&self.ledger).observe_poll(token.sequence, CompletionState::Complete);
        CompletionState::Complete
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState) + Send>) {
        let state = self.poll(token);
        callback(state);
    }

    #[cfg(target_arch = "wasm32")]
    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState)>) {
        let state = self.poll(token);
        callback(state);
    }

    #[cfg(feature = "native-blocking-wait")]
    fn wait_blocking(
        &self,
        token: SubmitToken,
        _timeout: Option<std::time::Duration>,
    ) -> Result<(), ContractError> {
        // 印の検査は `poll` が Lost を返す条件と同じ `check_token` に一本化している。
        // Lost になる印は、ここで種類別のエラー（DeviceMismatch / DeviceLost / InvalidArgument）になる。
        self.check_token(&token)?;
        debug_assert_eq!(self.poll(token), CompletionState::Complete);
        lock(&self.ledger).observe_completion_result(token.sequence, &Ok(()));
        Ok(())
    }

    /// パイプラインの印が持つ能力の要求の列を `StubCaps` に当て、満たさなければその
    /// `CapabilityInsufficient` を返す。通れば `Unsupported` を返す。
    fn dispatch_ex(
        &self,
        _encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        _bindings: &[Binding<'_>],
        _consts: &[ConstantBinding<'_>],
        _dispatch_dims: [u32; 3],
        _threads_per_threadgroup: [u32; 3],
        _threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        check_requirements(&StubCaps, pipeline.__backend_requirements())?;
        Err(ContractError::Unsupported {
            op: "dispatch_ex",
            backend: self.backend,
        })
    }

    /// `limits()` の `max_buffer_bytes` と同じ値を返す。
    fn max_buffer_bytes(&self) -> u64 {
        LIMITS.max_buffer_bytes
    }
}

/// パイプラインの印を払い出す `ComputeOps`。`StubDevice` が持つ。
///
/// 成果物と slot の並びは、`WgslWithOptions` の選択のほかは検査も解釈もしない。印の device の識別子は device の `generation()` と同じ値で、
/// 通し番号は device ごとに 1 から増える。尽きたら `BackendFailure { op: "create_pipeline", .. }` を返す（panic しない）。
/// 番号の源は描画の口と分け合い、compute と描画のパイプラインの番号は重ならない。
struct StubCompute {
    backend: BackendKind,
    id: u64,
    /// 通し番号の源。`StubGraphics::with_serials` で描画の口と共有する。
    next_pipeline: Arc<AtomicU64>,
    extension_values: ComputeExtensionValues,
    pipeline_extension_values: Option<PipelineExtensionValues>,
    /// compute のパイプラインの番号から、作ったときの配置の写しへの表。
    binding_layouts: Mutex<HashMap<u64, BindingLayout>>,
}

impl StubCompute {
    fn new(backend: BackendKind, id: u64) -> Self {
        Self {
            backend,
            id,
            next_pipeline: Arc::new(AtomicU64::new(1)),
            extension_values: ComputeExtensionValues::new(),
            pipeline_extension_values: None,
            binding_layouts: Mutex::new(HashMap::new()),
        }
    }
}

impl StubCompute {
    /// 通し番号を 1 つ払い出す。尽きたら `BackendFailure { op: "create_pipeline", .. }`。
    fn next_serial(&self) -> Result<u64, ContractError> {
        let mut current = self.next_pipeline.load(Ordering::Relaxed);
        loop {
            let Some(next) = current.checked_add(1) else {
                return Err(ContractError::BackendFailure {
                    op: "create_pipeline",
                    backend: self.backend,
                    detail: "pipeline id space is exhausted".to_string(),
                });
            };
            match self.next_pipeline.compare_exchange_weak(
                current,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => return Ok(current),
                Err(actual) => current = actual,
            }
        }
    }
}

impl ComputeOps for StubCompute {
    fn create_pipeline(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        check_wgsl_options(&input)?;
        let serial = self.next_serial()?;
        lock(&self.binding_layouts).insert(serial, layout.clone());
        Ok(PipelineHandle::__backend_new(serial, self.id))
    }

    /// 作成の時に表へ置いた配置の写しを返す。この device はロストの状態を持たない。
    fn pipeline_binding_layout(
        &self,
        pipeline: &PipelineHandle,
    ) -> Result<BindingLayout, ContractError> {
        if pipeline.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        lock(&self.binding_layouts)
            .get(&pipeline.__backend_id())
            .cloned()
            .ok_or_else(|| {
                ContractError::InvalidArgument(
                    "pipeline_binding_layout: unknown pipeline".to_string(),
                )
            })
    }

    /// 設定された値（既定は全欄が値なしで集合が空）をそのまま返す。
    fn compute_extension_values(&self) -> ComputeExtensionValues {
        self.extension_values
    }

    /// 設定が無ければ入力を見ずに `Unsupported`。設定があれば `checked_launch_totals` で溢れを見て、
    /// 溢れは `InvalidArgument`、通れば設定された値をそのまま返す。パイプラインの印は読まない。
    fn compute_pipeline_extension_values(
        &self,
        _pipeline: &PipelineHandle,
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<PipelineExtensionValues, ContractError> {
        let Some(values) = self.pipeline_extension_values else {
            return Err(ContractError::Unsupported {
                op: "compute_pipeline_extension_values",
                backend: self.backend,
            });
        };
        checked_launch_totals(threads_per_threadgroup, threadgroup_memory)?;
        Ok(values)
    }

    /// 値を持たない。引数を読まずに `Unsupported` を返す。
    fn pipeline_max_threads(&self, _: &PipelineHandle) -> Result<u32, ContractError> {
        Err(ContractError::Unsupported {
            op: "pipeline_max_threads",
            backend: self.backend,
        })
    }

    /// 宣言を照らし（`InvalidArgument`）、`StubCaps` に当て（`CapabilityInsufficient`）、通れば通し番号を払い出して
    /// 要求の列を持つ印を返す。拒否では通し番号は進まない。成果物は `WgslWithOptions` の選択のほかは読まず、配置は写しを表に置く。
    fn create_pipeline_with_requirements(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        requirements: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        check_wgsl_options(&input)?;
        let merged = checked_requirements(requirements)?;
        let serial = self.next_serial()?;
        lock(&self.binding_layouts).insert(serial, layout.clone());
        Ok(PipelineHandle::__backend_new_with_requirements(
            serial, self.id, merged,
        ))
    }
}

/// `WgslWithOptions` の選択だけを照らす。ほかの種類は読まない。
fn check_wgsl_options(input: &PipelineInput<'_>) -> Result<(), ContractError> {
    match input {
        PipelineInput::WgslWithOptions { options, .. } => __backend_check_wgsl_options(options),
        _ => Ok(()),
    }
}

/// 宣言をまとめ（表で引く要求は無い）、`StubCaps` に当てた列を返す。
fn checked_requirements(requirements: &[Requirement]) -> Result<Vec<Requirement>, ContractError> {
    let merged = merge_requirements(&[], requirements)?;
    check_requirements(&StubCaps, &merged)?;
    Ok(merged)
}

/// 引数だけを照らす `ComplexOps`。`StubDevice` が持つ。
struct StubComplex {
    backend: BackendKind,
}

impl ComplexOps for StubComplex {
    fn record_complex(
        &self,
        _encoder: &mut CommandEncoder,
        op: ComplexOp,
        precision: ComplexPrecision,
        elements: u64,
        inputs: &[ComplexBuffer<'_>],
        output: ComplexBuffer<'_>,
    ) -> Result<(), ContractError> {
        validate_complex_operands(op, precision, elements, inputs, output)?;
        Err(ContractError::Unsupported {
            op: "record_complex",
            backend: self.backend,
        })
    }
}

/// 束縛の値を作る `BindingOps`。`StubDevice` が持つ。
///
/// 記述子は照らさず、値の device の識別子は device の `generation()` と同じ値。
struct StubBindings {
    id: u64,
}

impl BindingOps for StubBindings {
    fn create_bind_group_layout(
        &self,
        desc: &BindGroupLayoutDescriptor<'_>,
    ) -> Result<BindGroupLayout, ContractError> {
        Ok(BindGroupLayout::__backend_new(self.id, desc))
    }

    fn create_pipeline_layout(
        &self,
        desc: &PipelineLayoutDescriptor<'_>,
    ) -> Result<PipelineLayout, ContractError> {
        Ok(PipelineLayout::__backend_new(self.id, desc))
    }

    fn create_bind_group<'a>(
        &self,
        desc: &BindGroupDescriptor<'a>,
    ) -> Result<BindGroup<'a>, ContractError> {
        Ok(BindGroup::__backend_new(self.id, desc.layout, desc.entries))
    }
}

/// テクスチャを作ったときの記述子の値。view の検査の正で、`label` は持たない。
struct StubTextureRecord {
    dimension: TextureDimension,
    size: TextureExtent,
    mip_level_count: u32,
    sample_count: u32,
    format: TextureFormat,
    usage: TextureUsage,
    view_formats: Vec<TextureFormat>,
}

impl StubTextureRecord {
    fn new(desc: &TextureDescriptor<'_>) -> Self {
        Self {
            dimension: desc.dimension,
            size: desc.size,
            mip_level_count: desc.mip_level_count,
            sample_count: desc.sample_count,
            format: desc.format,
            usage: desc.usage,
            view_formats: desc.view_formats.to_vec(),
        }
    }

    fn descriptor(&self) -> TextureDescriptor<'_> {
        TextureDescriptor {
            label: None,
            dimension: self.dimension,
            size: self.size,
            mip_level_count: self.mip_level_count,
            sample_count: self.sample_count,
            format: self.format,
            usage: self.usage,
            view_formats: &self.view_formats,
        }
    }
}

/// view を作ったときの記録。外部テクスチャの平面の照らしの正。
struct StubViewRecord {
    texture_id: u64,
    view: ResolvedTextureView,
}

/// テクスチャの handle を払い出す `TextureOps`。`StubDevice` が持つ。
///
/// 記述子は検査せず、handle の device の識別子と世代は device の `generation()` と同じ値で、
/// 通し番号は device ごとに 1 から増える。尽きたら `BackendFailure { op: "create_texture", .. }` を返す（panic しない）。
/// 作ったテクスチャを表に持ち、`destroy_texture` で表から除く。別 device の handle・作っていない handle の破棄は何もしない。
/// `destroy_view` は view の記録を除く。破棄した識別子は再び払い出さない。
/// `create_view` は別の device の handle を `DeviceMismatch`、世代違いと表に無い handle を `InvalidArgument` とし、
/// 作成時の記録に `resolve_texture_view` を当てる。view の番号は 1 から増え、尽きたら
/// `BackendFailure { op: "create_view", .. }` を返す。
/// `create_external_texture` は平面の device、view と元のテクスチャの表、記述子、平面の順に照らし、作成時の記録で判定する。
/// 形式の能力は固定で `Filterable` が `S2`。番号は 1 から増え、尽きたら `BackendFailure` を返す。
/// `destroy_texture` はそのテクスチャを元に持つ view と外部テクスチャの項目も除く。
/// `create_sampler` は `check_sampler_descriptor` を要る段階 `S1` で通し、通らなければ番号を進めずにそのエラーを返す。
/// handle の device の識別子と世代は `generation()` と同じ値で、
/// 通し番号はテクスチャとは別に device ごとに 1 から増える。尽きたら `BackendFailure { op: "create_sampler", .. }` を返す（panic しない）。
struct StubTextures {
    backend: BackendKind,
    id: u64,
    next_texture: AtomicU64,
    /// サンプラーの通し番号の源（テクスチャとは別）。
    next_sampler: AtomicU64,
    /// view の通し番号の源（テクスチャ・サンプラーとは別）。
    next_view: AtomicU64,
    /// 作って破棄していないテクスチャの識別子と、作成時の記録。
    live: Mutex<HashMap<u64, StubTextureRecord>>,
    /// 作って破棄していない view の記録。錠は `live` → `views` → `externals` の順に取る。
    views: Mutex<HashMap<u64, StubViewRecord>>,
    /// 作って破棄していない外部テクスチャと、その平面の元のテクスチャの識別子。
    externals: Mutex<HashMap<u64, Vec<u64>>>,
    /// 外部テクスチャの通し番号の源（ほかの番号とは別）。
    next_external: AtomicU64,
}

impl StubTextures {
    fn new(backend: BackendKind, id: u64) -> Self {
        Self {
            backend,
            id,
            next_texture: AtomicU64::new(1),
            next_sampler: AtomicU64::new(1),
            next_view: AtomicU64::new(1),
            live: Mutex::new(HashMap::new()),
            views: Mutex::new(HashMap::new()),
            externals: Mutex::new(HashMap::new()),
            next_external: AtomicU64::new(1),
        }
    }
}

/// 平面の照らしに使う固定の形式の能力。試験用の device は形式の鍵に非対応と答えるので問合せから引かない。
fn stub_plane_features() -> Result<TextureFormatFeatures, ContractError> {
    TextureFormatFeatures::new(
        CREATE_OPERATION_QUERY,
        &[(TextureFormatFeature::Filterable, CREATE_OPERATION_QUERY)],
    )
}

impl TextureOps for StubTextures {
    fn create_texture(&self, desc: &TextureDescriptor<'_>) -> Result<TextureHandle, ContractError> {
        let mut current = self.next_texture.load(Ordering::Relaxed);
        loop {
            let Some(next) = current.checked_add(1) else {
                return Err(ContractError::BackendFailure {
                    op: "create_texture",
                    backend: self.backend,
                    detail: "texture id space is exhausted".to_string(),
                });
            };
            match self.next_texture.compare_exchange_weak(
                current,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => {
                    lock(&self.live).insert(current, StubTextureRecord::new(desc));
                    return Ok(TextureHandle::__backend_new(
                        self.id, current, self.id, desc,
                    ));
                }
                Err(actual) => current = actual,
            }
        }
    }

    fn destroy_texture(&self, texture: TextureHandle) {
        if texture.__backend_device_id() == self.id && texture.__backend_generation() == self.id {
            let id = texture.__backend_id();
            let mut live = lock(&self.live);
            if live.remove(&id).is_some() {
                lock(&self.views).retain(|_, record| record.texture_id != id);
                lock(&self.externals).retain(|_, sources| !sources.contains(&id));
            }
        }
    }

    fn create_view<'t>(
        &self,
        texture: &'t TextureHandle,
        desc: &TextureViewDescriptor,
    ) -> Result<TextureView<'t>, ContractError> {
        if texture.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        // 記録を入れ終わるまで `live` を持ち、間に元が破棄されないようにする。
        let live = lock(&self.live);
        let record = live
            .get(&texture.__backend_id())
            .filter(|_| texture.__backend_generation() == self.id)
            .ok_or_else(|| {
                ContractError::InvalidArgument("texture handle is not live".to_string())
            })?;
        let resolved = resolve_texture_view(&record.descriptor(), desc, &StubCaps)?;
        let view_id = self
            .next_view
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |next| {
                next.checked_add(1)
            })
            .map_err(|_| ContractError::BackendFailure {
                op: "create_view",
                backend: self.backend,
                detail: "texture view id space is exhausted".to_string(),
            })?;
        lock(&self.views).insert(
            view_id,
            StubViewRecord {
                texture_id: texture.__backend_id(),
                view: resolved,
            },
        );
        Ok(TextureView::__backend_new(
            texture, self.id, view_id, self.id,
        ))
    }

    fn destroy_view<'t>(&self, view: TextureView<'t>) {
        if view.__backend_device_id() == self.id && view.__backend_generation() == self.id {
            lock(&self.views).remove(&view.__backend_id());
        }
    }

    fn create_external_texture<'v>(
        &self,
        desc: &ExternalTextureDescriptor<'_>,
        planes: &[&'v TextureView<'v>],
    ) -> Result<ExternalTexture<'v>, ContractError> {
        if planes.iter().any(|view| {
            view.__backend_device_id() != self.id || view.texture().__backend_device_id() != self.id
        }) {
            return Err(ContractError::DeviceMismatch);
        }
        let live = lock(&self.live);
        let views = lock(&self.views);
        let mut records = Vec::with_capacity(planes.len());
        for view in planes {
            let texture = view.texture();
            let found = views
                .get(&view.__backend_id())
                .filter(|record| {
                    view.__backend_generation() == self.id
                        && texture.__backend_generation() == self.id
                        && record.texture_id == texture.__backend_id()
                })
                .and_then(|record| Some((record, live.get(&record.texture_id)?)));
            let Some(found) = found else {
                return Err(ContractError::InvalidArgument(
                    "texture view is not live".to_string(),
                ));
            };
            records.push(found);
        }
        validate_external_texture_descriptor(desc, planes.len())?;
        let features = stub_plane_features()?;
        let checked: Vec<_> = records
            .iter()
            .map(|(view, texture)| {
                ExternalTexturePlane::new(view.view, texture.sample_count, features)
            })
            .collect();
        validate_external_texture_planes(desc.format, &checked)?;
        let id = self
            .next_external
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |next| {
                next.checked_add(1)
            })
            .map_err(|_| ContractError::BackendFailure {
                op: "create_external_texture",
                backend: self.backend,
                detail: "external texture id space is exhausted".to_string(),
            })?;
        let sources = records.iter().map(|(view, _)| view.texture_id).collect();
        lock(&self.externals).insert(id, sources);
        Ok(ExternalTexture::__backend_new(planes, self.id, id, self.id))
    }

    fn destroy_external_texture(&self, texture: ExternalTexture<'_>) {
        if texture.__backend_device_id() == self.id && texture.__backend_generation() == self.id {
            lock(&self.externals).remove(&texture.__backend_id());
        }
    }

    fn create_sampler(&self, desc: &SamplerDescriptor<'_>) -> Result<SamplerHandle, ContractError> {
        // 番号を払い出す前に照らし、拒んだときは状態を変えない。
        check_sampler_descriptor(desc, &StubCaps, |_| CapabilityLevel::S1)?;
        let mut current = self.next_sampler.load(Ordering::Relaxed);
        loop {
            let Some(next) = current.checked_add(1) else {
                return Err(ContractError::BackendFailure {
                    op: "create_sampler",
                    backend: self.backend,
                    detail: "sampler id space is exhausted".to_string(),
                });
            };
            match self.next_sampler.compare_exchange_weak(
                current,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => return Ok(SamplerHandle::__backend_new(self.id, current, self.id)),
                Err(actual) => current = actual,
            }
        }
    }
}

/// 問合せの組の `QuerySetOps`。`StubDevice` が持つ。
///
/// 作れるのは `Timestamp` だけで、ほかの種類は `Unsupported`。識別子は 1 から払い出し、再利用しない
/// （尽きたら `AllocationFailed`）。handle の世代と device の識別子は device の `generation()` と同じ値。
/// `timestamp_period` は固定の `1.0`。書き込みと解決は記録先に記録を積み、投入の時点で台帳に照らす（TASK-609 のポインタ）。
struct StubQuerySets {
    backend: BackendKind,
    id: u64,
    next_set: AtomicU64,
    /// 作って破棄していない組の種類と個数。
    live: LiveQuerySets,
    open: Arc<OpenEncoders>,
    buffers: Arc<Mutex<Buffers>>,
    ledger: Arc<Mutex<ResolveLedger>>,
}

impl StubQuerySets {
    fn new(
        backend: BackendKind,
        id: u64,
        open: Arc<OpenEncoders>,
        buffers: Arc<Mutex<Buffers>>,
        ledger: Arc<Mutex<ResolveLedger>>,
    ) -> Self {
        Self {
            backend,
            id,
            next_set: AtomicU64::new(1),
            live: Arc::new(Mutex::new(HashMap::new())),
            open,
            buffers,
            ledger,
        }
    }

    fn invalid(msg: &str) -> ContractError {
        ContractError::InvalidArgument(msg.to_string())
    }

    /// 記録先がこの queue で開いているか照らす。
    fn check_encoder(&self, encoder: &CommandEncoder) -> Result<(), ContractError> {
        if lock(&self.open.ids).contains(&encoder.__backend_id()) {
            Ok(())
        } else {
            Err(Self::invalid("command encoder is not open on this queue"))
        }
    }

    /// 組の handle を照らす。別の device は `DeviceMismatch`、世代・表・種類・個数の違いは `InvalidArgument`。
    fn check_set(&self, set: &QuerySetHandle) -> Result<(), ContractError> {
        check_live_query_set(self.id, &lock(&self.live), set)
    }

    fn push_record(&self, encoder: &mut CommandEncoder, record: StubQueryRecord) {
        lock(&self.open.records)
            .entry(encoder.__backend_id())
            .or_default()
            .push(record);
        encoder.__backend_record();
    }
}

impl QuerySetOps for StubQuerySets {
    fn create_query_set(
        &self,
        desc: &QuerySetDescriptor<'_>,
    ) -> Result<QuerySetHandle, ContractError> {
        validate_query_set_count(desc.count)?;
        if desc.ty != QueryType::Timestamp {
            return Err(ContractError::Unsupported {
                op: "create_query_set",
                backend: self.backend,
            });
        }
        let mut current = self.next_set.load(Ordering::Relaxed);
        loop {
            let Some(next) = current.checked_add(1) else {
                return Err(ContractError::AllocationFailed {
                    requested_bytes: u64::from(desc.count).saturating_mul(QUERY_SIZE),
                });
            };
            match self.next_set.compare_exchange_weak(
                current,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => {
                    lock(&self.live).insert(current, (desc.ty, desc.count));
                    return Ok(QuerySetHandle::__backend_new(
                        self.id, current, self.id, desc.ty, desc.count,
                    ));
                }
                Err(actual) => current = actual,
            }
        }
    }

    fn write_timestamp(
        &self,
        encoder: &mut CommandEncoder,
        query_set: &QuerySetHandle,
        query_index: u32,
    ) -> Result<(), ContractError> {
        self.check_encoder(encoder)?;
        self.check_set(query_set)?;
        if query_set.ty() != QueryType::Timestamp || query_index >= query_set.count() {
            return Err(Self::invalid("timestamp query index is out of range"));
        }
        self.push_record(encoder, StubQueryRecord::Timestamp);
        Ok(())
    }

    fn resolve_query_set(
        &self,
        encoder: &mut CommandEncoder,
        query_set: &QuerySetHandle,
        first_query: u32,
        query_count: u32,
        destination: &BufferHandle,
        destination_offset: u64,
    ) -> Result<(), ContractError> {
        self.check_encoder(encoder)?;
        self.check_set(query_set)?;
        if destination.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        let dst_id = destination.__backend_id();
        let (len, usage) = {
            let guard = lock(&self.buffers);
            let Some(data) = guard.map.get(&dst_id) else {
                return Err(Self::invalid("buffer handle is not live"));
            };
            if destination.__backend_generation() != self.id {
                return Err(Self::invalid("buffer handle generation does not match"));
            }
            let len = u64::try_from(data.len()).unwrap_or(u64::MAX);
            if len != destination.size() {
                return Err(Self::invalid("buffer handle size does not match"));
            }
            (len, guard.usages.get(&dst_id).copied())
        };
        validate_usage_for_role(
            usage.unwrap_or(BufferUsage::empty()),
            UsageRole::QueryResolveDestination,
        )?;
        validate_query_resolve(
            query_set.count(),
            QUERY_SIZE,
            first_query,
            query_count,
            len,
            destination_offset,
        )?;
        if query_count == 0 {
            return Ok(());
        }
        let uses = [RecordedUse::Resolve {
            destination: dst_id,
        }];
        lock(&self.ledger).check_submission(&uses)?;
        self.push_record(
            encoder,
            StubQueryRecord::Resolve {
                destination: dst_id,
            },
        );
        Ok(())
    }

    fn destroy(&self, query_set: QuerySetHandle) {
        if query_set.__backend_device_id() == self.id && query_set.__backend_generation() == self.id
        {
            lock(&self.live).remove(&query_set.__backend_id());
        }
    }

    fn timestamp_period(&self) -> Result<f64, ContractError> {
        Ok(1.0)
    }
}
/// 記録先の識別子から、その記録先が使う描画先の識別子の列への表。`RenderEncoder` の破棄時の hook を兼ねる。
#[cfg(feature = "graphics")]
#[derive(Default)]
struct RecordedTargets(Mutex<HashMap<u64, Vec<u64>>>);

#[cfg(feature = "graphics")]
impl __BackendSharedEncoderCloser for RecordedTargets {
    fn close(&self, id: u64) {
        lock(&self.0).remove(&id);
    }
}

/// 描画の操作を満たす `GraphicsOps`。`StubDevice` が feature `graphics` のビルドで持つ。
///
/// 入力・配置・形式・大きさは、入力の `WgslWithOptions` の選択のほかは検査も解釈もせず、印の device の識別子は device の `generation()` と同じ値にする。
/// パイプライン・描画先・記録先の通し番号は、compute のパイプラインと分け合う 1 つの源から 1 から増え、尽きたら `BackendFailure` を返す（panic しない）。
/// 作ったパイプラインの配置の写しを番号の表に持つ。`render_pipeline_binding_layout` は、印の device の識別子（違えば `DeviceMismatch`）、表（無ければ `InvalidArgument`）の順に照らし、写しを返す。
/// 描画先の handle（`create_render_encoder*` の描画先、`copy_target_to_buffer` の描画先）と `draw`・`draw_ex` のパイプラインは
/// `check_render_target_device` などで device の識別子を照らし、違えば `DeviceMismatch` を返す。
/// `create_render_encoder*` は通し番号を取らず、`DeviceMismatch` を持つ識別子 `0` の記録先を返し、
/// `draw`・`draw_ex`・`submit_render` がその値を返す。照合を通ったときの `draw`・`draw_ex`・`copy_target_to_buffer` は何もせず `Unsupported` を返す。
/// 能力の要求を受ける 2 つの作る操作は、宣言を照らして能力の問合せの値に当ててから通し番号を取り、印に要求の列を持たせる。
/// `draw`・`draw_ex` は上の照らしの後に印の要求の列を当て直し、満たさなければその `CapabilityInsufficient` を返す（TASK-2961 のポインタ）。
/// 描画パスの状態を設定する 8 操作（`set_pipeline` ほか）は、記録先の照合（`set_pipeline` はパイプラインの device の識別子も）を通ると何もせず `Unsupported` を返す。引数の値は照らさない。
/// `set_bind_group` は、記録先、組と組の配置の device の識別子の順に照らし、違えば `DeviceMismatch`、通れば何もせず `Unsupported` を返す。番号・組の項目・動的なオフセットの値は照らさない。
/// mesh shader の描画の 4 操作（`draw_mesh_tasks` ほか）は、引数を照らさず何もせず `Unsupported` を返す。
/// `write_timestamp` は記録先、組、種類と添字、同じ（組, 添字）の 2 回目の順に照らし、通れば何も記録せず `Ok` を返す。
/// `begin_pipeline_statistics_query` は記録先を照らした後に `Unsupported` を返す。
/// `submit_render` は、記録先が使った組が破棄されていれば印を払い出さず `InvalidArgument` を返す。
/// `submit_render` の印は `CommandQueue::poll` で `Complete` になる。
/// 作っていない描画先・破棄した描画先を渡すと `InvalidArgument` を返す（記録先の生成ではその値を持つ記録先を返す）。
/// 破棄した描画先を使う記録先を `draw`・`draw_ex`・`submit_render` に渡すと `InvalidArgument` を返す。別の device で作った記録先を `draw`・`draw_ex`・`submit_render` に渡すと `DeviceMismatch` を返す。
/// 記録先の分の記録は、`submit_render` に渡したときと、渡さずに捨てたときに消える。
/// 別の device の描画先の破棄は何もしない。
/// `create_render_pipeline_with_descriptor` は記述子を照らさず、通し番号を使わずに `Unsupported` を返す。
#[cfg(feature = "graphics")]
struct StubGraphics {
    backend: BackendKind,
    id: u64,
    /// 通し番号の源。`with_serials` で compute の口と共有する。
    next_serial: Arc<AtomicU64>,
    sequence: Arc<AtomicU64>,
    /// 生きている描画先の識別子。
    targets: Mutex<HashSet<u64>>,
    /// 開いている記録先の表。記録先が hook として `Arc` の複製を持つ。
    recorded: Arc<RecordedTargets>,
    /// 問合せの組の表。`with_query_sets` で device の表と共有する。
    query_sets: LiveQuerySets,
    /// 描画パイプラインの番号から、作ったときの配置の写しへの表。
    layouts: Mutex<HashMap<u64, BindingLayout>>,
}

#[cfg(feature = "graphics")]
impl StubGraphics {
    fn new(backend: BackendKind, id: u64, sequence: Arc<AtomicU64>) -> Self {
        Self {
            backend,
            id,
            next_serial: Arc::new(AtomicU64::new(1)),
            sequence,
            targets: Mutex::new(HashSet::new()),
            recorded: Arc::new(RecordedTargets::default()),
            query_sets: Arc::new(Mutex::new(HashMap::new())),
            layouts: Mutex::new(HashMap::new()),
        }
    }

    /// 通し番号の源を、compute の口の源に差し替える。
    fn with_serials(mut self, serials: Arc<AtomicU64>) -> Self {
        self.next_serial = serials;
        self
    }

    /// 問合せの組の表を device の表に差し替える。
    fn with_query_sets(mut self, live: LiveQuerySets) -> Self {
        self.query_sets = live;
        self
    }

    fn is_live(&self, target: &RenderTargetHandle) -> bool {
        lock(&self.targets).contains(&target.__backend_id())
    }

    fn not_live() -> ContractError {
        ContractError::InvalidArgument("render target is not live".to_string())
    }

    /// device の識別子の照合の後に、描画先が生きていることを照らす。
    fn check_target(&self, target: &RenderTargetHandle) -> Result<(), ContractError> {
        check_render_target_device(target, self.id, self.id, false)?;
        if self.is_live(target) {
            Ok(())
        } else {
            Err(Self::not_live())
        }
    }

    /// 通し番号を 1 つ取る。尽きたら `None`。
    fn next(&self) -> Option<u64> {
        let mut current = self.next_serial.load(Ordering::Relaxed);
        loop {
            let next = current.checked_add(1)?;
            match self.next_serial.compare_exchange_weak(
                current,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => return Some(current),
                Err(actual) => current = actual,
            }
        }
    }

    fn exhausted(&self, op: &'static str) -> ContractError {
        ContractError::BackendFailure {
            op,
            backend: self.backend,
            detail: "graphics id space is exhausted".to_string(),
        }
    }

    /// 通し番号を払い出し、配置の写しを表に置いて印を返す。尽きたら表は変わらない。
    fn pipeline(
        &self,
        op: &'static str,
        layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        let serial = self.next().ok_or_else(|| self.exhausted(op))?;
        lock(&self.layouts).insert(serial, layout.clone());
        Ok(PipelineHandle::__backend_new(serial, self.id))
    }

    /// 宣言をまとめて `StubCaps` に当て、通れば `pipeline` と同じく払い出して、要求の列を持つ印を返す。
    /// 拒否では通し番号は進まない。
    fn pipeline_requiring(
        &self,
        op: &'static str,
        layout: &BindingLayout,
        requirements: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        let merged = checked_requirements(requirements)?;
        let serial = self.next().ok_or_else(|| self.exhausted(op))?;
        lock(&self.layouts).insert(serial, layout.clone());
        Ok(PipelineHandle::__backend_new_with_requirements(
            serial, self.id, merged,
        ))
    }

    fn target(&self, op: &'static str) -> Result<RenderTargetHandle, ContractError> {
        let serial = self.next().ok_or_else(|| self.exhausted(op))?;
        Ok(RenderTargetHandle::__backend_new(self.id, serial, self.id))
    }

    /// 描画先を 1 つ作って表に入れる。
    fn live_target(&self, op: &'static str) -> Result<RenderTargetHandle, ContractError> {
        let handle = self.target(op)?;
        lock(&self.targets).insert(handle.__backend_id());
        Ok(handle)
    }

    /// `targets` を順に照らし、最初の不一致の値を持つ識別子 `0` の記録先を返す。通れば `encoder(op)`。
    fn checked_encoder(&self, targets: &[&RenderTargetHandle], op: &'static str) -> RenderEncoder {
        for target in targets {
            if let Err(e) = self.check_target(target) {
                return RenderEncoder::__backend_new_rejected(self.id, 0, self.id, e);
            }
        }
        let encoder = self.encoder(op);
        if encoder.__backend_rejected().is_none() {
            let ids = targets.iter().map(|t| t.__backend_id()).collect();
            lock(&self.recorded.0).insert(encoder.__backend_id(), ids);
        }
        encoder
    }

    /// 記録先が持つ拒否の値、パイプラインの device の識別子の不一致、記録先の device の識別子と世代、
    /// 描画先の生存の順に照らす。能力の要求の再検証は含まない（`draw`・`draw_ex` が `check_draw_requirements` で行う）。
    fn check_draw(
        &self,
        encoder: &RenderEncoder,
        pipeline: &PipelineHandle,
    ) -> Result<(), ContractError> {
        if let Some(err) = encoder.__backend_rejected() {
            return Err(err.clone());
        }
        if pipeline.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        if encoder.__backend_device_id() != self.id || encoder.__backend_generation() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        self.check_recorded_live(encoder)
    }

    /// `draw`・`draw_ex` だけが行う、パイプラインの印が持つ能力の要求の列（`StubCaps` に当てる）の再検証。
    fn check_draw_requirements(
        &self,
        encoder: &RenderEncoder,
        pipeline: &PipelineHandle,
    ) -> Result<(), ContractError> {
        self.check_draw(encoder, pipeline)?;
        check_requirements(&StubCaps, pipeline.__backend_requirements())
    }

    /// 記録先が使う描画先がすべて生きていることを照らす（破棄済みは `InvalidArgument`）。
    fn check_recorded_live(&self, encoder: &RenderEncoder) -> Result<(), ContractError> {
        if let Some(ids) = lock(&self.recorded.0).get(&encoder.__backend_id()) {
            let targets = lock(&self.targets);
            if ids.iter().any(|id| !targets.contains(id)) {
                return Err(Self::not_live());
            }
        }
        Ok(())
    }

    /// 状態を設定する操作の共通の照合。記録先の拒否の値、device の識別子と世代、描画先の生存の順に照らす。
    fn check_encoder(&self, encoder: &RenderEncoder) -> Result<(), ContractError> {
        if let Some(err) = encoder.__backend_rejected() {
            return Err(err.clone());
        }
        if encoder.__backend_device_id() != self.id || encoder.__backend_generation() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        self.check_recorded_live(encoder)
    }

    fn encoder(&self, op: &'static str) -> RenderEncoder {
        match self.next() {
            Some(serial) => RenderEncoder::__backend_new_shared(
                self.id,
                serial,
                self.id,
                self.recorded.clone() as Arc<dyn __BackendSharedEncoderCloser>,
            ),
            None => RenderEncoder::__backend_new_rejected(self.id, 0, self.id, self.exhausted(op)),
        }
    }
}

#[cfg(feature = "graphics")]
impl GraphicsOps for StubGraphics {
    fn create_render_pipeline(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        check_wgsl_options(&vs)?;
        check_wgsl_options(&fs)?;
        self.pipeline("create_render_pipeline", layout)
    }

    fn create_render_pipeline_with_depth(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        layout: &BindingLayout,
        _depth_format: DepthFormat,
    ) -> Result<PipelineHandle, ContractError> {
        check_wgsl_options(&vs)?;
        check_wgsl_options(&fs)?;
        self.pipeline("create_render_pipeline_with_depth", layout)
    }

    fn create_render_pipeline_with_requirements(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        layout: &BindingLayout,
        requirements: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        check_wgsl_options(&vs)?;
        check_wgsl_options(&fs)?;
        self.pipeline_requiring(
            "create_render_pipeline_with_requirements",
            layout,
            requirements,
        )
    }

    fn create_render_pipeline_with_depth_and_requirements(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        layout: &BindingLayout,
        _depth_format: DepthFormat,
        requirements: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        check_wgsl_options(&vs)?;
        check_wgsl_options(&fs)?;
        self.pipeline_requiring(
            "create_render_pipeline_with_depth_and_requirements",
            layout,
            requirements,
        )
    }

    fn create_render_pipeline_with_descriptor(
        &self,
        _desc: &RenderPipelineDescriptor<'_>,
    ) -> Result<PipelineHandle, ContractError> {
        Err(ContractError::Unsupported {
            op: "create_render_pipeline_with_descriptor",
            backend: self.backend,
        })
    }

    fn render_pipeline_binding_layout(
        &self,
        pipeline: &PipelineHandle,
    ) -> Result<BindingLayout, ContractError> {
        if pipeline.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        lock(&self.layouts)
            .get(&pipeline.__backend_id())
            .cloned()
            .ok_or_else(|| {
                ContractError::InvalidArgument(
                    "render_pipeline_binding_layout: unknown render pipeline handle".to_string(),
                )
            })
    }

    fn create_offscreen_target(
        &self,
        _width: u32,
        _height: u32,
        _format: PixelFormat,
    ) -> Result<RenderTargetHandle, ContractError> {
        self.live_target("create_offscreen_target")
    }

    fn create_offscreen_target_with_depth(
        &self,
        _width: u32,
        _height: u32,
        _color_format: PixelFormat,
        _depth: DepthConfig,
    ) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> {
        let op = "create_offscreen_target_with_depth";
        let color = self.target(op)?;
        let depth_target = self.target(op)?;
        let mut targets = lock(&self.targets);
        targets.insert(color.__backend_id());
        targets.insert(depth_target.__backend_id());
        Ok((color, depth_target))
    }

    fn destroy_offscreen_target(&self, target: RenderTargetHandle) {
        if check_render_target_device(&target, self.id, self.id, false).is_ok() {
            lock(&self.targets).remove(&target.__backend_id());
        }
    }

    fn create_render_encoder(&self, target: &RenderTargetHandle) -> RenderEncoder {
        self.checked_encoder(&[target], "create_render_encoder")
    }

    fn create_render_encoder_with_depth(
        &self,
        target: &RenderTargetHandle,
        depth_target: &RenderTargetHandle,
        _clear_color: [f32; 4],
    ) -> RenderEncoder {
        self.checked_encoder(&[target, depth_target], "create_render_encoder_with_depth")
    }

    fn draw(
        &self,
        encoder: &mut RenderEncoder,
        pipeline: &PipelineHandle,
        _vertex_buffer: &BufferHandle,
        _vertex_count: u32,
    ) -> Result<(), ContractError> {
        self.check_draw_requirements(encoder, pipeline)?;
        Err(ContractError::Unsupported {
            op: "draw",
            backend: self.backend,
        })
    }

    fn draw_ex(
        &self,
        encoder: &mut RenderEncoder,
        pipeline: &PipelineHandle,
        _vertex_buffer: &BufferHandle,
        _vertex_count: u32,
        _vertex_constants: &[ConstantBinding<'_>],
    ) -> Result<(), ContractError> {
        self.check_draw_requirements(encoder, pipeline)?;
        Err(ContractError::Unsupported {
            op: "draw_ex",
            backend: self.backend,
        })
    }

    fn set_pipeline(
        &self,
        encoder: &mut RenderEncoder,
        pipeline: &PipelineHandle,
    ) -> Result<(), ContractError> {
        self.check_draw(encoder, pipeline)?;
        Err(ContractError::Unsupported {
            op: "set_pipeline",
            backend: self.backend,
        })
    }

    fn set_vertex_buffer(
        &self,
        encoder: &mut RenderEncoder,
        _slot: u32,
        _buffer: &BufferHandle,
        _offset: u64,
        _size: Option<u64>,
    ) -> Result<(), ContractError> {
        self.check_encoder(encoder)?;
        Err(ContractError::Unsupported {
            op: "set_vertex_buffer",
            backend: self.backend,
        })
    }

    fn set_index_buffer(
        &self,
        encoder: &mut RenderEncoder,
        _buffer: &BufferHandle,
        _format: IndexFormat,
        _offset: u64,
        _size: Option<u64>,
    ) -> Result<(), ContractError> {
        self.check_encoder(encoder)?;
        Err(ContractError::Unsupported {
            op: "set_index_buffer",
            backend: self.backend,
        })
    }

    fn set_immediates(
        &self,
        encoder: &mut RenderEncoder,
        _offset: u32,
        _data: &[u8],
    ) -> Result<(), ContractError> {
        self.check_encoder(encoder)?;
        Err(ContractError::Unsupported {
            op: "set_immediates",
            backend: self.backend,
        })
    }

    fn set_bind_group(
        &self,
        encoder: &mut RenderEncoder,
        _index: u32,
        group: &BindGroup<'_>,
        _dynamic_offsets: &[u32],
    ) -> Result<(), ContractError> {
        self.check_encoder(encoder)?;
        if group.__backend_device_id() != self.id || group.layout().__backend_device_id() != self.id
        {
            return Err(ContractError::DeviceMismatch);
        }
        Err(ContractError::Unsupported {
            op: "set_bind_group",
            backend: self.backend,
        })
    }

    fn set_viewport(
        &self,
        encoder: &mut RenderEncoder,
        _viewport: Viewport,
    ) -> Result<(), ContractError> {
        self.check_encoder(encoder)?;
        Err(ContractError::Unsupported {
            op: "set_viewport",
            backend: self.backend,
        })
    }

    fn set_scissor_rect(
        &self,
        encoder: &mut RenderEncoder,
        _rect: ScissorRect,
    ) -> Result<(), ContractError> {
        self.check_encoder(encoder)?;
        Err(ContractError::Unsupported {
            op: "set_scissor_rect",
            backend: self.backend,
        })
    }

    fn set_blend_constant(
        &self,
        encoder: &mut RenderEncoder,
        _color: [f32; 4],
    ) -> Result<(), ContractError> {
        self.check_encoder(encoder)?;
        Err(ContractError::Unsupported {
            op: "set_blend_constant",
            backend: self.backend,
        })
    }

    fn set_stencil_reference(
        &self,
        encoder: &mut RenderEncoder,
        _reference: u32,
    ) -> Result<(), ContractError> {
        self.check_encoder(encoder)?;
        Err(ContractError::Unsupported {
            op: "set_stencil_reference",
            backend: self.backend,
        })
    }

    fn draw_range(
        &self,
        encoder: &mut RenderEncoder,
        _range: DrawRange,
    ) -> Result<(), ContractError> {
        self.check_encoder(encoder)?;
        Err(ContractError::Unsupported {
            op: "draw_range",
            backend: self.backend,
        })
    }

    fn draw_indexed(
        &self,
        encoder: &mut RenderEncoder,
        _range: IndexedDrawRange,
    ) -> Result<(), ContractError> {
        self.check_encoder(encoder)?;
        Err(ContractError::Unsupported {
            op: "draw_indexed",
            backend: self.backend,
        })
    }

    fn draw_mesh_tasks(
        &self,
        _encoder: &mut RenderEncoder,
        _group_count: [u32; 3],
    ) -> Result<(), ContractError> {
        Err(ContractError::Unsupported {
            op: "draw_mesh_tasks",
            backend: self.backend,
        })
    }

    fn draw_mesh_tasks_indirect(
        &self,
        _encoder: &mut RenderEncoder,
        _indirect: &BufferHandle,
        _indirect_offset: u64,
    ) -> Result<(), ContractError> {
        Err(ContractError::Unsupported {
            op: "draw_mesh_tasks_indirect",
            backend: self.backend,
        })
    }

    fn multi_draw_mesh_tasks_indirect(
        &self,
        _encoder: &mut RenderEncoder,
        _indirect: &BufferHandle,
        _indirect_offset: u64,
        _count: u32,
    ) -> Result<(), ContractError> {
        Err(ContractError::Unsupported {
            op: "multi_draw_mesh_tasks_indirect",
            backend: self.backend,
        })
    }

    fn multi_draw_mesh_tasks_indirect_count(
        &self,
        _encoder: &mut RenderEncoder,
        _indirect: &BufferHandle,
        _indirect_offset: u64,
        _count_buffer: &BufferHandle,
        _count_offset: u64,
        _max_count: u32,
    ) -> Result<(), ContractError> {
        Err(ContractError::Unsupported {
            op: "multi_draw_mesh_tasks_indirect_count",
            backend: self.backend,
        })
    }

    fn insert_debug_marker(
        &self,
        encoder: &mut RenderEncoder,
        label: &str,
    ) -> Result<(), ContractError> {
        self.check_encoder(encoder)?;
        check_debug_label(label)?;
        Ok(())
    }

    fn push_debug_group(
        &self,
        encoder: &mut RenderEncoder,
        label: &str,
    ) -> Result<(), ContractError> {
        self.check_encoder(encoder)?;
        check_debug_label(label)?;
        encoder.__backend_push_group()
    }

    fn pop_debug_group(&self, encoder: &mut RenderEncoder) -> Result<(), ContractError> {
        self.check_encoder(encoder)?;
        encoder.__backend_pop_group()
    }

    fn write_timestamp(
        &self,
        encoder: &mut RenderEncoder,
        query_set: &QuerySetHandle,
        index: u32,
    ) -> Result<(), ContractError> {
        self.check_encoder(encoder)?;
        check_live_query_set(self.id, &lock(&self.query_sets), query_set)?;
        check_query_use(query_set, QueryType::Timestamp, index)?;
        encoder.__backend_use_query(query_set.__backend_id(), index)
    }

    fn begin_pipeline_statistics_query(
        &self,
        encoder: &mut RenderEncoder,
        _query_set: &QuerySetHandle,
        _index: u32,
    ) -> Result<(), ContractError> {
        self.check_encoder(encoder)?;
        Err(ContractError::Unsupported {
            op: "begin_pipeline_statistics_query",
            backend: self.backend,
        })
    }

    fn submit_render(
        &self,
        encoder: RenderEncoder,
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        if let Some(err) = encoder.__backend_rejected() {
            return Err(err.clone());
        }
        if encoder.__backend_device_id() != self.id || encoder.__backend_generation() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        let recorded = lock(&self.recorded.0).remove(&encoder.__backend_id());
        if let Some(ids) = recorded {
            let targets = lock(&self.targets);
            if ids.iter().any(|id| !targets.contains(id)) {
                return Err(Self::not_live());
            }
        }
        let live_sets = lock(&self.query_sets);
        if encoder
            .__backend_used_query_set_ids()
            .iter()
            .any(|id| !live_sets.contains_key(id))
        {
            return Err(ContractError::InvalidArgument(
                "a query set used by the encoder was destroyed".to_string(),
            ));
        }
        if !wait.is_empty() {
            return Err(ContractError::Unsupported {
                op: "submit_render(wait)",
                backend: self.backend,
            });
        }
        let token = issue_token(&self.sequence, self.backend, self.id, "submit_render");
        drop(live_sets);
        token
    }

    fn copy_target_to_buffer(
        &self,
        _encoder: &mut CommandEncoder,
        target: &RenderTargetHandle,
        _dst: &BufferHandle,
        _dst_offset: u64,
    ) -> Result<(), ContractError> {
        self.check_target(target)?;
        Err(ContractError::Unsupported {
            op: "copy_target_to_buffer",
            backend: self.backend,
        })
    }
}

/// N・G のカーネルを走らせる口の `NativeKernelOps`。`StubDevice` が持つ。
///
/// 投入の代わりに要求の値を記録し、バッファの中身には触れない。
#[cfg(feature = "native-blocking-wait")]
struct StubNativeKernels {
    backend: BackendKind,
    id: u64,
    lost: AtomicBool,
    records: Mutex<Vec<NativeKernelRequest>>,
}

#[cfg(feature = "native-blocking-wait")]
impl NativeKernelOps for StubNativeKernels {
    fn run(
        &self,
        request: &NativeKernelRequest,
        inputs: &[&BufferHandle],
        output: &BufferHandle,
        marker: &BufferHandle,
    ) -> Result<(), ContractError> {
        if self.lost.load(Ordering::SeqCst) {
            return Err(ContractError::DeviceLost {
                generation: self.id,
            });
        }
        request.check_operands(inputs, output, marker, LIMITS.max_buffer_bytes)?;
        let foreign = inputs
            .iter()
            .copied()
            .chain([output, marker])
            .any(|b| b.__backend_device_id() != self.id);
        if foreign {
            return Err(ContractError::DeviceMismatch);
        }
        if request.route == NativeKernelRoute::Native {
            let level = StubCaps.query_ex(request.op.feature()).level;
            if !matches!(
                level,
                CapabilityLevel::S2
                    | CapabilityLevel::S3
                    | CapabilityLevel::S4
                    | CapabilityLevel::S5
                    | CapabilityLevel::S6
            ) {
                return Err(ContractError::Unsupported {
                    op: request.op.name(),
                    backend: self.backend,
                });
            }
        }
        lock(&self.records).push(*request);
        Ok(())
    }
}

/// GPU も背後実装も使わない試験用の device。
///
/// 要求の `backend` と所有形態をそのまま持つ。
/// 能力問合せは `query` が `query_ex` と同じ段階を返し、`query_ex` は鍵で返す値が変わる。
/// WebGPU の口の 2 鍵には `WEBGPU_PORT_UNSUPPORTED`、custom の device の 2 鍵と描画パイプライン・描画パスの 2 鍵（`check_render_custom_ports` を通す）と adapter・instance の 4 鍵（`check_instance_custom_ports` を通す）には `CUSTOM_PORT_AVAILABLE`、`API_INSTANCE_FROM_CORE` には `CORE_PORT_UNSUPPORTED`、置き場を指定した確保の鍵（`MEMORY_PLACEMENT`）には `CUSTOM_PORT_AVAILABLE`、束縛の組・束縛の組の配置・パイプラインの配置の 3 鍵（`check_binding_custom_ports` を通す）とネイティブの物を受け渡す instance の 2 鍵には `NATIVE_PORT_NO_API`、device の 3 鍵には `NATIVE_PORT_NOT_BUILT`、形式の問合せの鍵には `Unsupported`・理由 `NotSupported`・根拠なし、
/// それ以外の鍵には `UNLISTED_FEATURE_QUERY` を返す。テクスチャとサンプラーを作る操作の行の 2 つの鍵（`API_DEVICE_CREATE_TEXTURE`・`API_DEVICE_CREATE_SAMPLER`）と `SAMPLER_SEPARATE_MIN_MAG_FILTER`・`FEATURE_MAPPABLE_PRIMARY_BUFFERS` には、プロファイルによらず段階 `S2`・理由なし・根拠なしを返す。
/// メモリはホストの `Vec<u8>`、投入は即時に完了済みとして扱う。
/// `compute()` は要求の `profile` で変わり、`CpuOnly` は `None`、`ComputeOnly`・`Graphics` は `Some` を返す。
/// `Some` の `create_pipeline` は、`WgslWithOptions` の選択のほかは `Ok(PipelineHandle)` を返し、印の device の識別子は `generation()` と等しい。
/// `textures()` も `profile` で変わり、`CpuOnly` は `None`、`ComputeOnly`・`Graphics` は `Some` を返す。
/// `Some` の `create_texture` は記述子を検査せず `Ok(TextureHandle)` を返し、handle の device の識別子は `generation()` と等しい。
/// `Some` の `destroy_texture` は作ったテクスチャを表から除き、別 device・作っていないテクスチャの破棄は何もしない。`destroy_view` は view の記録を除く。
/// `Some` の `create_external_texture` は作成時の記録で平面を照らし、`destroy_external_texture` は作った項目を除く。
/// `Some` の `create_sampler` は記述子を `check_sampler_descriptor` に通し、通れば `Ok(SamplerHandle)` を返す。handle の device の識別子は `generation()` と等しい。
///
/// `bindings()` も `profile` で変わり、`CpuOnly` は `None`、`ComputeOnly`・`Graphics` は `Some` を返す。
/// `Some` の 3 操作は記述子を照らさず `Ok` を返し、値の device の識別子は `generation()` と等しい。
///
/// feature `graphics` のビルドでは `graphics()` も `profile` で変わり、`CpuOnly`・`ComputeOnly` は `None`、`Graphics` は `Some` を返す。
/// `Some` の描画パイプライン・描画先の生成は、入力の `WgslWithOptions` の選択のほかは入力を検査せず `Ok` を返し、印の device の識別子は `generation()` と等しい。
/// 記述子を受ける `create_render_pipeline_with_descriptor` はこれと別で、記述子を照らさず、通し番号を使わずに `Unsupported` を返す。
/// `render_pipeline_binding_layout` は作ったときの配置の写しを返し、描画パイプラインでない印（compute のパイプラインを含む）は `InvalidArgument` で拒む。
/// 別 device の描画先やパイプラインを渡すと `DeviceMismatch` を返す（記録先の生成では、その値を持つ記録先を返す）。
/// `submit_render` の印は `queue()` の `poll` で `Complete` になる。照合を通った `draw`・`draw_ex`・`copy_target_to_buffer` と、
/// 待ちつきの `submit_render` は `Unsupported` を返す。通し番号が尽きたら `BackendFailure` を返す（記録先は拒否の値を持つ）。
/// 作っていない描画先・破棄した描画先を渡すと `InvalidArgument` を返す。破棄した描画先を使う記録先を `draw`・`draw_ex`・`submit_render` に渡しても同じ。別 device で作った記録先を `draw`・`draw_ex`・`submit_render` に渡すと `DeviceMismatch` を返す。
/// 描画パスの状態を設定する 8 操作（`set_pipeline` ほか）は、記録先の照合を通ると何もせず `Unsupported` を返し、引数の値は照らさない。
/// `set_bind_group` は、記録先、組と組の配置の device の識別子の順に照らし、違えば `DeviceMismatch`、通れば何もせず `Unsupported` を返す。番号・組の項目・動的なオフセットの値は照らさない。
/// mesh shader の描画の 4 操作（`draw_mesh_tasks` ほか）は、引数を照らさず何もせず `Unsupported` を返す。
///
/// `complex()` も `profile` で変わり、`CpuOnly` は `None`、`ComputeOnly`・`Graphics` は `Some` を返す。
/// `Some` の `record_complex` は `validate_complex_operands` で引数を照らし、通った要求は計算も記録もせず `Unsupported` を返す。
/// 能力の問合せの答えより引数の検査が先。
///
/// feature `native-blocking-wait` のビルドでは `native_kernels()` も `profile` で変わり、`CpuOnly` は `None`、`ComputeOnly`・`Graphics` は `Some` を返す。
/// `Some` の `run` はロスト、値、別 device のバッファ、経路 `Native` の非対応の順に照らす。
/// 試験用の device の `Native` は能力の問合せが非対応を返すので常に `Unsupported`。通った要求は投入せず記録に積む。
pub struct StubDevice {
    backend: BackendKind,
    ownership: DeviceOwnership,
    profile: Profile,
    id: u64,
    memory: StubMemory,
    queue: StubQueue,
    compute: StubCompute,
    textures: StubTextures,
    bindings: StubBindings,
    complex: StubComplex,
    query_sets: StubQuerySets,
    errors: crate::error_scope::ErrorRouter,
    #[cfg(feature = "native-blocking-wait")]
    native_kernels: StubNativeKernels,
    #[cfg(feature = "graphics")]
    graphics: StubGraphics,
}

impl StubDevice {
    /// 要求から device を作る。組み合わせの検査はせず、どの要求でも成功する。
    pub fn new(req: DeviceRequest) -> Self {
        let id = next_id();
        let ledger = Arc::new(Mutex::new(ResolveLedger::new()));
        let memory = StubMemory::new(req.backend, id, Arc::clone(&ledger));
        let buffers = Arc::clone(&memory.buffers);
        let queue = StubQueue::new(req.backend, id, buffers, Arc::clone(&ledger));
        let query_sets = StubQuerySets::new(
            req.backend,
            id,
            Arc::clone(&queue.open),
            Arc::clone(&memory.buffers),
            ledger,
        );
        let compute = StubCompute::new(req.backend, id);
        #[cfg(feature = "graphics")]
        let graphics = StubGraphics::new(req.backend, id, Arc::clone(&queue.next_sequence))
            .with_serials(Arc::clone(&compute.next_pipeline))
            .with_query_sets(Arc::clone(&query_sets.live));
        Self {
            backend: req.backend,
            ownership: req.ownership,
            profile: req.profile,
            id,
            memory,
            queue,
            compute,
            textures: StubTextures::new(req.backend, id),
            bindings: StubBindings { id },
            complex: StubComplex {
                backend: req.backend,
            },
            query_sets,
            errors: crate::error_scope::ErrorRouter::new(),
            #[cfg(feature = "native-blocking-wait")]
            native_kernels: StubNativeKernels {
                backend: req.backend,
                id,
                lost: AtomicBool::new(false),
                records: Mutex::new(Vec::new()),
            },
            #[cfg(feature = "graphics")]
            graphics,
        }
    }

    /// `ComputeOps::compute_extension_values` が返す値を設定する。ほかの動きは変えない。
    pub fn with_compute_extension_values(mut self, values: ComputeExtensionValues) -> Self {
        self.compute.extension_values = values;
        self
    }

    /// `ComputeOps::compute_pipeline_extension_values` が返す値を設定する。ほかの動きは変えない。
    pub fn with_compute_pipeline_extension_values(
        mut self,
        values: PipelineExtensionValues,
    ) -> Self {
        self.compute.pipeline_extension_values = Some(values);
        self
    }

    /// N・G のカーネルを走らせる口の答えだけをロストにする。ほかの口は変えない。
    #[cfg(feature = "native-blocking-wait")]
    pub fn simulate_native_kernels_lost(&self) {
        self.native_kernels.lost.store(true, Ordering::SeqCst);
    }

    /// N・G のカーネルを走らせる口が投入の代わりに積んだ要求の写し。
    #[cfg(feature = "native-blocking-wait")]
    pub fn native_kernel_requests(&self) -> Vec<NativeKernelRequest> {
        lock(&self.native_kernels.records).clone()
    }
}

/// テクスチャとサンプラーを作る操作・違うフィルタのサンプラー・バッファの対応付けの鍵に `query_ex` が返す値（段階 `S2`・理由なし・根拠なし）。
const CREATE_OPERATION_QUERY: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S2,
    unsupported_reason: None,
    evidence: None,
};

/// 試験用の device の能力の問合せの値。どの device・プロファイルでも同じ値を返す。
///
/// `StubDevice` の `Capabilities` と、パイプラインを作る操作・記録の操作の要求の照らしが共に使う。
struct StubCaps;

impl Capabilities for StubCaps {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.query_ex(feature).level
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        if feature == WEBGPU_DEVICE_PORT || feature == WEBGPU_HANDLE_PORT {
            return WEBGPU_PORT_UNSUPPORTED;
        }
        if feature == API_DEVICE_AS_CUSTOM
            || feature == API_DEVICE_FROM_CUSTOM
            || feature == API_RENDER_PIPELINE_AS_CUSTOM
            || feature == API_RENDER_PASS_AS_CUSTOM
            || feature == API_ADAPTER_AS_CUSTOM
            || feature == API_ADAPTER_FROM_CUSTOM
            || feature == API_INSTANCE_AS_CUSTOM
            || feature == API_INSTANCE_FROM_CUSTOM
            || feature == API_INSTANCE_WGSL_LANGUAGE_FEATURES
        {
            return CUSTOM_PORT_AVAILABLE;
        }
        if feature == API_INSTANCE_FROM_CORE {
            return CORE_PORT_UNSUPPORTED;
        }
        if feature == MEMORY_PLACEMENT {
            return CUSTOM_PORT_AVAILABLE;
        }
        if feature == crate::capability::API_INSTANCE_FROM_HAL
            || feature == crate::capability::API_INSTANCE_AS_HAL
            || feature == crate::capability::API_BIND_GROUP_AS_CUSTOM
            || feature == crate::capability::API_BIND_GROUP_LAYOUT_AS_CUSTOM
            || feature == crate::capability::API_PIPELINE_LAYOUT_AS_CUSTOM
        {
            return crate::capability::NATIVE_PORT_NO_API;
        }
        if feature == crate::capability::API_DEVICE_AS_HAL
            || feature == crate::capability::API_DEVICE_CREATE_TEXTURE_FROM_HAL
            || feature == crate::capability::API_DEVICE_CREATE_BUFFER_FROM_HAL
        {
            return crate::capability::NATIVE_PORT_NOT_BUILT;
        }
        if feature == crate::capability::API_DEVICE_CREATE_TEXTURE
            || feature == crate::capability::API_DEVICE_CREATE_SAMPLER
            || feature == SAMPLER_SEPARATE_MIN_MAG_FILTER
            || feature == FEATURE_MAPPABLE_PRIMARY_BUFFERS
        {
            return CREATE_OPERATION_QUERY;
        }
        query_from_table(&TEXTURE_FORMAT_QUERY_TABLE, feature, |q| *q)
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

impl Capabilities for StubDevice {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        StubCaps.query(feature)
    }

    /// WebGPU の口の 2 つの鍵には背後実装と同じ値（`WEBGPU_PORT_UNSUPPORTED`）を返し、
    /// 共通の検査 `check_webgpu_ports` を通す。custom の 3 つの鍵には決めた値（`CUSTOM_PORT_AVAILABLE`・`CORE_PORT_UNSUPPORTED`）を返し、`check_custom_ports` を通す。置き場を指定した確保の鍵（`MEMORY_PLACEMENT`）には `CUSTOM_PORT_AVAILABLE` を返す。描画パイプラインと描画パスの 2 鍵にも `CUSTOM_PORT_AVAILABLE` を返し、`check_render_custom_ports` を通す。adapter と instance の 4 鍵にも `CUSTOM_PORT_AVAILABLE` を返し、`check_instance_custom_ports` を通す。束縛の組・束縛の組の配置・パイプラインの配置の 3 鍵には `NATIVE_PORT_NO_API` を返し、`check_binding_custom_ports` を通す。ネイティブの物を受け渡す 5 鍵には `NATIVE_PORT_NO_API`（instance）・`NATIVE_PORT_NOT_BUILT`（device）を返す。形式の問合せの鍵（`TEXTURE_FORMAT_QUERY_KEYS`）には
    /// `Unsupported`・理由 `NotSupported`・根拠なしを返す。それ以外の鍵には `UNLISTED_FEATURE_QUERY` を返す。テクスチャとサンプラーを作る操作の行の 2 つの鍵と `SAMPLER_SEPARATE_MIN_MAG_FILTER`・`FEATURE_MAPPABLE_PRIMARY_BUFFERS` にはプロファイルによらず段階 `S2`・理由なし・根拠なしを返す。
    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        StubCaps.query_ex(feature)
    }

    fn limits(&self) -> &LimitsTable {
        StubCaps.limits()
    }
}

/// `PipelineInput` の全種類。`PipelineInputKind::ALL` から作る。
/// 呼び先の `PipelineInputKinds::all` と、この module 全体と同じ feature 条件を明示する。
#[cfg(feature = "test-support")]
const ALL_PIPELINE_INPUT_KINDS: PipelineInputKinds = PipelineInputKinds::all();

impl Device for StubDevice {
    fn errors(&self) -> &crate::error_scope::ErrorRouter {
        &self.errors
    }

    /// 遅延解放の件数は `pending_release_count` と同じく `None`。
    fn internal_counters(&self) -> InternalCounters {
        lock(&self.memory.buffers).counters.clone()
    }

    /// 1 つのバッファを 1 つのブロックとして、識別子の順に載せる。
    fn allocator_report(&self) -> AllocatorReport {
        let guard = lock(&self.memory.buffers);
        let mut live: Vec<(u64, u64)> = guard
            .map
            .iter()
            .map(|(id, data)| (*id, data.len() as u64))
            .collect();
        live.sort_unstable();
        let allocations = live.iter().enumerate();
        AllocatorReport::new(
            allocations
                .map(|(block, (_, size))| AllocationReport::new(*size, block))
                .collect(),
            live.iter()
                .map(|(_, size)| MemoryBlockReport::new(*size, *size))
                .collect(),
        )
    }

    fn backend(&self) -> BackendKind {
        self.backend
    }

    fn ownership(&self) -> &DeviceOwnership {
        &self.ownership
    }

    fn generation(&self) -> u64 {
        self.id
    }

    /// この device はロストの状態を持たないので常に `None`。
    /// N・G のカーネルの口の答えだけをロストにする `simulate_native_kernels_lost` の後も変わらない。
    fn lost_generation(&self) -> Option<u64> {
        None
    }

    /// 入力の種類を照らさないので、`compute()` があれば 12 種の全部、なければ空を返す。
    fn accepted_pipeline_inputs(&self) -> PipelineInputKinds {
        match self.compute() {
            Some(_) => ALL_PIPELINE_INPUT_KINDS,
            None => PipelineInputKinds::new(),
        }
    }

    fn memory(&self) -> &dyn MemoryOps {
        &self.memory
    }

    fn queue(&self) -> &dyn CommandQueue {
        &self.queue
    }

    fn compute(&self) -> Option<&dyn ComputeOps> {
        match self.profile {
            Profile::CpuOnly => None,
            Profile::ComputeOnly | Profile::Graphics => Some(&self.compute),
        }
    }

    fn textures(&self) -> Option<&dyn TextureOps> {
        match self.profile {
            Profile::CpuOnly => None,
            Profile::ComputeOnly | Profile::Graphics => Some(&self.textures),
        }
    }

    fn bindings(&self) -> Option<&dyn BindingOps> {
        match self.profile {
            Profile::CpuOnly => None,
            Profile::ComputeOnly | Profile::Graphics => Some(&self.bindings),
        }
    }

    fn matrices(&self) -> Option<&dyn crate::matrix::MatrixOps> {
        match self.profile {
            Profile::CpuOnly => None,
            Profile::ComputeOnly | Profile::Graphics => Some(self),
        }
    }

    fn complex(&self) -> Option<&dyn ComplexOps> {
        match self.profile {
            Profile::CpuOnly => None,
            Profile::ComputeOnly | Profile::Graphics => Some(&self.complex),
        }
    }

    fn query_sets(&self) -> Option<&dyn QuerySetOps> {
        Some(&self.query_sets)
    }

    #[cfg(feature = "native-blocking-wait")]
    fn native_kernels(&self) -> Option<&dyn NativeKernelOps> {
        match self.profile {
            Profile::CpuOnly => None,
            Profile::ComputeOnly | Profile::Graphics => Some(&self.native_kernels),
        }
    }

    #[cfg(feature = "graphics")]
    fn graphics(&self) -> Option<&dyn GraphicsOps> {
        match self.profile {
            Profile::CpuOnly => None,
            Profile::ComputeOnly => None,
            Profile::Graphics => Some(&self.graphics),
        }
    }

    fn poll_device(&self) -> CompletionStateEx {
        // StubDevice の投入はその場で終わる（未完了の列を持たない）ので、空の列を渡して
        // 常に Complete になる。未完了の列を持つ背後実装は、その列を fold_device_poll へ渡す。
        fold_device_poll(core::iter::empty())
    }

    #[cfg(feature = "native-blocking-wait")]
    fn wait_device(&self, timeout: Option<std::time::Duration>) -> Result<(), ContractError> {
        // 投入はその場で終わるので待つ対象は無く、常に Ok になる（poll_device と同じ不変条件）。
        let pending: [SubmitToken; 0] = [];
        wait_each(&pending, timeout, |token, remaining| {
            self.queue.wait_blocking(*token, remaining)
        })
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        DeviceDiagnostics {
            adapter_name: "stub".to_string(),
            backend_name: "stub",
        }
    }
}

/// `StubDevice` を返す provider。どの要求にも `Ok` を返す。
#[derive(Debug, Clone, Copy, Default)]
pub struct StubDeviceProvider;

impl DeviceProvider for StubDeviceProvider {
    fn request(req: DeviceRequest) -> Result<Box<dyn Device>, ContractError> {
        Ok(Box::new(StubDevice::new(req)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{API_DEVICE_CREATE_SAMPLER, API_DEVICE_CREATE_TEXTURE};
    use crate::texture::{ExternalTextureFormat, TextureDimension, TextureExtent, TextureUsage};
    use crate::texture_format::TextureFormat;

    fn request() -> DeviceRequest {
        DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::Shared,
        }
    }

    #[test]
    fn poll_device_is_complete_when_nothing_pending() {
        let device = StubDevice::new(request());
        assert_eq!(device.poll_device(), CompletionStateEx::Complete);
    }

    #[cfg(feature = "native-blocking-wait")]
    #[test]
    fn wait_device_returns_ok_when_nothing_pending() {
        let device = StubDevice::new(request());
        assert!(device.wait_device(None).is_ok());
        assert!(
            device
                .wait_device(Some(std::time::Duration::from_millis(1)))
                .is_ok()
        );
    }

    use crate::capability_table::UNLISTED_FEATURE_QUERY;
    use crate::capability_table_check::{check_table_keys, check_table_queries};

    fn table_device() -> StubDevice {
        StubDevice::new(request())
    }

    #[test]
    fn texture_format_table_follows_query_key_list() {
        assert_eq!(
            TEXTURE_FORMAT_QUERY_TABLE.len(),
            TEXTURE_FORMAT_QUERY_KEYS.len()
        );
        for (row, key) in TEXTURE_FORMAT_QUERY_TABLE
            .iter()
            .zip(TEXTURE_FORMAT_QUERY_KEYS)
        {
            assert_eq!(row.feature, *key);
            assert_eq!(row.source, "stub");
        }
    }

    #[test]
    fn texture_format_table_keys_and_queries_pass_shared_checks() {
        assert_eq!(
            check_table_keys(&TEXTURE_FORMAT_QUERY_TABLE, TEXTURE_FORMAT_QUERY_KEYS),
            Ok(())
        );
        assert_eq!(
            check_table_queries(
                &TEXTURE_FORMAT_QUERY_TABLE,
                TEXTURE_FORMAT_QUERY_KEYS,
                |q| *q
            ),
            Ok(())
        );
    }

    #[test]
    fn query_ex_returns_row_value_for_texture_format_keys() {
        let device = table_device();
        for key in TEXTURE_FORMAT_QUERY_KEYS {
            let q = device.query_ex(*key);
            assert_eq!(q.level, CapabilityLevel::Unsupported);
            assert_eq!(q.unsupported_reason, Some(UnsupportedReason::NotSupported));
            assert_eq!(q.evidence, None);
            assert_ne!(q, UNLISTED_FEATURE_QUERY);
        }
    }

    #[test]
    fn query_ex_returns_unlisted_value_for_keys_without_rows() {
        let device = table_device();
        for key in ["texformat:Astc", "", "any-feature"] {
            assert_eq!(device.query_ex(FeatureId(key)), UNLISTED_FEATURE_QUERY);
        }
    }

    #[test]
    fn query_level_matches_query_ex_level() {
        let device = table_device();
        let mut keys: Vec<FeatureId> = TEXTURE_FORMAT_QUERY_KEYS.to_vec();
        keys.extend([
            FeatureId("texformat:Astc"),
            FeatureId("any-feature"),
            WEBGPU_DEVICE_PORT,
            WEBGPU_HANDLE_PORT,
        ]);
        for key in keys {
            assert_eq!(device.query(key), device.query_ex(key).level);
        }
    }

    #[test]
    fn webgpu_port_keys_are_not_texture_format_keys() {
        let device = table_device();
        for key in [WEBGPU_DEVICE_PORT, WEBGPU_HANDLE_PORT] {
            assert!(!TEXTURE_FORMAT_QUERY_KEYS.contains(&key));
            assert_eq!(device.query_ex(key), WEBGPU_PORT_UNSUPPORTED);
        }
    }

    // DEV-153
    // DEV-154
    #[test]
    fn create_operation_keys_answer_s2_for_every_profile() {
        let expected = CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: None,
        };
        for profile in [Profile::CpuOnly, Profile::ComputeOnly, Profile::Graphics] {
            let device = StubDevice::new(DeviceRequest {
                profile,
                ..request()
            });
            for key in [API_DEVICE_CREATE_TEXTURE, API_DEVICE_CREATE_SAMPLER] {
                assert_eq!(device.query_ex(key), expected);
                assert_eq!(device.query(key), CapabilityLevel::S2);
            }
        }
    }

    // DEV-153
    // DEV-154
    #[test]
    fn create_operation_keys_are_not_format_or_webgpu_keys() {
        assert_ne!(API_DEVICE_CREATE_TEXTURE, API_DEVICE_CREATE_SAMPLER);
        for key in [API_DEVICE_CREATE_TEXTURE, API_DEVICE_CREATE_SAMPLER] {
            assert!(!TEXTURE_FORMAT_QUERY_KEYS.contains(&key));
            assert_ne!(key, WEBGPU_DEVICE_PORT);
            assert_ne!(key, WEBGPU_HANDLE_PORT);
        }
    }

    #[test]
    fn compute_extension_values_default_and_configured() {
        use crate::compute_extension::{LaunchAttributeKind, LaunchAttributeKinds};
        let req = request;
        let plain = StubDevice::new(req());
        assert_eq!(
            plain.compute().expect("compute").compute_extension_values(),
            ComputeExtensionValues::new()
        );
        let values = ComputeExtensionValues::new()
            .with_max_cluster_size(4)
            .with_launch_attribute_kinds(
                LaunchAttributeKinds::empty().with(LaunchAttributeKind::DependentLaunch),
            );
        let dev = StubDevice::new(req()).with_compute_extension_values(values);
        assert_eq!(
            dev.compute().expect("compute").compute_extension_values(),
            values
        );
        let layout = BindingLayout::new(vec![]);
        let input = || PipelineInput::Msl {
            source: "",
            entry_point: "main",
        };
        let a = dev
            .compute()
            .expect("compute")
            .create_pipeline(input(), &layout)
            .expect("a");
        let b = plain
            .compute()
            .expect("compute")
            .create_pipeline(input(), &layout)
            .expect("b");
        assert_eq!(a.__backend_id(), b.__backend_id());
    }

    #[test]
    fn compute_pipeline_extension_values_default_and_configured() {
        use crate::capability::Capabilities;
        use crate::capability_table::UNLISTED_FEATURE_QUERY;
        use crate::compute_extension::{MemoryOrder, MemoryScope, SyncCombination, SyncOperation};
        let plain = StubDevice::new(request());
        let layout = BindingLayout::new(vec![]);
        let input = || PipelineInput::Msl {
            source: "",
            entry_point: "main",
        };
        let pipe = plain
            .compute()
            .expect("compute")
            .create_pipeline(input(), &layout)
            .expect("pipeline");
        let unsupported = |r: Result<PipelineExtensionValues, ContractError>| {
            matches!(
                r,
                Err(ContractError::Unsupported {
                    op: "compute_pipeline_extension_values",
                    ..
                })
            )
        };
        let c = plain.compute().expect("compute");
        assert!(unsupported(c.compute_pipeline_extension_values(
            &pipe,
            [1, 1, 1],
            &[]
        )));
        assert!(unsupported(c.compute_pipeline_extension_values(
            &pipe,
            [u32::MAX; 3],
            &[]
        )));

        let values = PipelineExtensionValues::new()
            .with_max_cooperative_groups(0)
            .with_max_cluster_size(4);
        let dev = StubDevice::new(request()).with_compute_pipeline_extension_values(values);
        let c = dev.compute().expect("compute");
        assert_eq!(
            c.compute_pipeline_extension_values(&pipe, [2, 2, 2], &[]),
            Ok(values)
        );
        let next = c.create_pipeline(input(), &layout).expect("next");
        assert_eq!(next.__backend_id(), pipe.__backend_id());

        // 積の境界: ちょうど u64::MAX は通り、2^64 は溢れる。
        assert_eq!(
            c.compute_pipeline_extension_values(&pipe, [u32::MAX, 641, 6_700_417], &[]),
            Ok(values)
        );
        assert!(matches!(
            c.compute_pipeline_extension_values(&pipe, [1 << 31, 1 << 31, 4], &[]),
            Err(ContractError::InvalidArgument(_))
        ));
        // 合計の境界: u32::MAX は通り、超えると溢れる。
        assert_eq!(
            c.compute_pipeline_extension_values(
                &pipe,
                [1, 1, 1],
                &[ThreadgroupMemory::new(0, u32::MAX)]
            ),
            Ok(values)
        );
        assert!(matches!(
            c.compute_pipeline_extension_values(
                &pipe,
                [1, 1, 1],
                &[
                    ThreadgroupMemory::new(0, u32::MAX),
                    ThreadgroupMemory::new(1, 1)
                ]
            ),
            Err(ContractError::InvalidArgument(_))
        ));

        let combination = SyncCombination {
            operation: SyncOperation::Barrier,
            scope: MemoryScope::Workgroup,
            order: MemoryOrder::AcqRel,
        };
        assert_eq!(
            dev.query_sync_combination(combination),
            UNLISTED_FEATURE_QUERY
        );
    }

    #[test]
    fn create_pipeline_reports_exhausted_id_space() {
        let compute = StubCompute::new(BackendKind::Vulkan, 5);
        compute.next_pipeline.store(u64::MAX - 1, Ordering::Relaxed);
        let input = || PipelineInput::Msl {
            source: "",
            entry_point: "main",
        };
        let layout = BindingLayout::new(vec![]);
        let handle = compute.create_pipeline(input(), &layout).expect("pipeline");
        assert_eq!(handle.__backend_id(), u64::MAX - 1);
        assert_eq!(handle.__backend_device_id(), 5);
        assert!(matches!(
            compute.create_pipeline(input(), &layout),
            Err(ContractError::BackendFailure {
                op: "create_pipeline",
                ..
            })
        ));
    }

    fn texture_desc() -> TextureDescriptor<'static> {
        TextureDescriptor::new(
            TextureDimension::D2,
            TextureExtent {
                width: 4,
                height: 4,
                depth_or_array_layers: 1,
            },
            TextureFormat::Rgba8Unorm,
            TextureUsage::TEXTURE_BINDING,
        )
    }

    fn request_with(profile: Profile) -> DeviceRequest {
        DeviceRequest {
            profile,
            ..request()
        }
    }

    #[test]
    fn textures_is_none_for_cpu_only() {
        let device = StubDevice::new(request_with(Profile::CpuOnly));
        assert!(device.textures().is_none());
    }

    #[test]
    fn textures_is_some_for_compute_only_and_graphics() {
        for profile in [Profile::ComputeOnly, Profile::Graphics] {
            let device = StubDevice::new(request_with(profile));
            assert!(device.textures().is_some());
        }
    }

    // DEV-153: 通し番号は 1 から増え、device の識別子と世代は generation() と等しい。
    #[test]
    fn create_texture_numbers_from_one_and_uses_generation() {
        let device = StubDevice::new(request());
        let textures = device.textures().expect("textures");
        let desc = texture_desc();
        let a = textures.create_texture(&desc).expect("a");
        let b = textures.create_texture(&desc).expect("b");
        assert_eq!(a.__backend_id(), 1);
        assert_eq!(b.__backend_id(), 2);
        for h in [&a, &b] {
            assert_eq!(h.__backend_device_id(), device.generation());
            assert_eq!(h.__backend_generation(), device.generation());
        }
    }

    #[test]
    fn create_texture_reports_exhausted_id_space() {
        let textures = StubTextures::new(BackendKind::Vulkan, 5);
        textures.next_texture.store(u64::MAX - 1, Ordering::Relaxed);
        let desc = texture_desc();
        let handle = textures.create_texture(&desc).expect("texture");
        assert_eq!(handle.__backend_id(), u64::MAX - 1);
        assert_eq!(handle.__backend_device_id(), 5);
        assert!(matches!(
            textures.create_texture(&desc),
            Err(ContractError::BackendFailure {
                op: "create_texture",
                ..
            })
        ));
    }

    // TEX-19
    #[test]
    fn destroy_texture_removes_own_entry() {
        let textures = StubTextures::new(BackendKind::Vulkan, 5);
        let h = textures.create_texture(&texture_desc()).expect("texture");
        let id = h.__backend_id();
        assert!(lock(&textures.live).contains_key(&id));
        textures.destroy_texture(h);
        assert!(!lock(&textures.live).contains_key(&id));
    }

    // TEX-19
    #[test]
    fn destroy_texture_of_other_device_keeps_own_entry() {
        let textures = StubTextures::new(BackendKind::Vulkan, 5);
        let desc = texture_desc();
        let h = textures.create_texture(&desc).expect("texture");
        let id = h.__backend_id();
        textures.destroy_texture(TextureHandle::__backend_new(9, id, 9, &desc));
        assert!(lock(&textures.live).contains_key(&id));
    }

    // TEX-19
    #[test]
    fn destroy_texture_with_other_generation_keeps_own_entry() {
        let textures = StubTextures::new(BackendKind::Vulkan, 5);
        let desc = texture_desc();
        let h = textures.create_texture(&desc).expect("texture");
        let id = h.__backend_id();
        textures.destroy_texture(TextureHandle::__backend_new(5, id, 9, &desc));
        assert!(lock(&textures.live).contains_key(&id));
    }

    // TEX-19
    #[test]
    fn destroy_texture_with_other_device_id_keeps_own_entry() {
        let textures = StubTextures::new(BackendKind::Vulkan, 5);
        let desc = texture_desc();
        let h = textures.create_texture(&desc).expect("texture");
        let id = h.__backend_id();
        textures.destroy_texture(TextureHandle::__backend_new(9, id, 5, &desc));
        assert!(lock(&textures.live).contains_key(&id));
    }

    // TEX-19
    #[test]
    fn destroy_unknown_texture_keeps_entries() {
        let textures = StubTextures::new(BackendKind::Vulkan, 5);
        let desc = texture_desc();
        let h = textures.create_texture(&desc).expect("texture");
        let id = h.__backend_id();
        textures.destroy_texture(TextureHandle::__backend_new(5, id + 100, 5, &desc));
        let live = lock(&textures.live);
        assert_eq!(live.len(), 1);
        assert!(live.contains_key(&id));
    }

    // TEX-19
    #[test]
    fn destroy_view_keeps_texture_entry() {
        let textures = StubTextures::new(BackendKind::Vulkan, 5);
        let h = textures.create_texture(&texture_desc()).expect("texture");
        let view = TextureView::__backend_new(&h, 5, 1, 5);
        textures.destroy_view(view);
        assert!(lock(&textures.live).contains_key(&h.__backend_id()));
    }

    // TEX-19
    #[test]
    fn destroyed_texture_id_is_not_reused() {
        let textures = StubTextures::new(BackendKind::Vulkan, 5);
        let desc = texture_desc();
        let first = textures.create_texture(&desc).expect("texture");
        let first_id = first.__backend_id();
        textures.destroy_texture(first);
        let second = textures.create_texture(&desc).expect("texture");
        assert_ne!(second.__backend_id(), first_id);
    }

    // TASK-372: view の番号は 1 からで、テクスチャ・サンプラーとは別の源。
    #[test]
    fn view_numbering_is_separate_from_textures_and_samplers() {
        let textures = StubTextures::new(BackendKind::Vulkan, 5);
        let desc = texture_desc();
        textures.create_texture(&desc).expect("texture");
        textures
            .create_sampler(&SamplerDescriptor::default())
            .expect("sampler");
        let h = textures.create_texture(&desc).expect("texture");
        let view = textures
            .create_view(&h, &TextureViewDescriptor::new())
            .expect("view");
        assert_eq!(view.__backend_id(), 1);
    }

    // TASK-372
    #[test]
    fn create_view_reports_exhausted_id_space() {
        let textures = StubTextures::new(BackendKind::Vulkan, 5);
        textures.next_view.store(u64::MAX - 1, Ordering::Relaxed);
        let h = textures.create_texture(&texture_desc()).expect("texture");
        let desc = TextureViewDescriptor::new();
        let view = textures.create_view(&h, &desc).expect("view");
        assert_eq!(view.__backend_id(), u64::MAX - 1);
        assert!(matches!(
            textures.create_view(&h, &desc),
            Err(ContractError::BackendFailure {
                op: "create_view",
                ..
            })
        ));
    }

    fn external_desc() -> ExternalTextureDescriptor<'static> {
        ExternalTextureDescriptor::new(ExternalTextureFormat::Rgba)
    }

    // TASK-373: 番号は 1 からで、ほかの番号とは別の源。尽きたら失敗する。
    #[test]
    fn external_numbering_is_separate_and_reports_exhaustion() {
        let textures = StubTextures::new(BackendKind::Vulkan, 5);
        let h = textures.create_texture(&texture_desc()).expect("texture");
        let view = textures
            .create_view(&h, &TextureViewDescriptor::new())
            .expect("view");
        let desc = external_desc();
        let first = textures
            .create_external_texture(&desc, &[&view])
            .expect("external");
        assert_eq!(first.__backend_id(), 1);
        textures
            .next_external
            .store(u64::MAX - 1, Ordering::Relaxed);
        textures
            .create_external_texture(&desc, &[&view])
            .expect("external");
        assert!(matches!(
            textures.create_external_texture(&desc, &[&view]),
            Err(ContractError::BackendFailure {
                op: "create_external_texture",
                ..
            })
        ));
    }

    // TASK-373: view の破棄では残り、元のテクスチャの破棄で消える。
    #[test]
    fn external_entry_is_removed_with_source_texture_not_with_view() {
        let textures = StubTextures::new(BackendKind::Vulkan, 5);
        let h = textures.create_texture(&texture_desc()).expect("texture");
        let view = textures
            .create_view(&h, &TextureViewDescriptor::new())
            .expect("view");
        textures
            .create_external_texture(&external_desc(), &[&view])
            .expect("external");
        textures.destroy_view(view);
        assert!(lock(&textures.views).is_empty());
        assert_eq!(lock(&textures.externals).len(), 1);
        textures.destroy_texture(h);
        assert!(lock(&textures.externals).is_empty());
    }

    // TASK-373: 先頭でない平面の元のテクスチャの破棄でも消える。
    #[test]
    fn external_entry_is_removed_with_any_source_texture() {
        let textures = StubTextures::new(BackendKind::Vulkan, 5);
        let plane = |format| {
            let mut desc = texture_desc();
            desc.format = format;
            textures.create_texture(&desc).expect("texture")
        };
        let (y, uv) = (
            plane(TextureFormat::R8Unorm),
            plane(TextureFormat::Rg8Unorm),
        );
        let y_view = textures
            .create_view(&y, &TextureViewDescriptor::new())
            .expect("view");
        let uv_view = textures
            .create_view(&uv, &TextureViewDescriptor::new())
            .expect("view");
        let desc = ExternalTextureDescriptor::new(ExternalTextureFormat::Nv12);
        textures
            .create_external_texture(&desc, &[&y_view, &uv_view])
            .expect("external");
        textures.destroy_view(y_view);
        textures.destroy_view(uv_view);
        assert_eq!(lock(&textures.externals).len(), 1);
        textures.destroy_texture(uv);
        assert!(lock(&textures.externals).is_empty());
    }

    // TASK-373: 別の device を名乗る値の破棄は何もしない。
    #[test]
    fn destroy_external_of_other_device_keeps_own_entry() {
        let textures = StubTextures::new(BackendKind::Vulkan, 5);
        let h = textures.create_texture(&texture_desc()).expect("texture");
        let view = textures
            .create_view(&h, &TextureViewDescriptor::new())
            .expect("view");
        let e = textures
            .create_external_texture(&external_desc(), &[&view])
            .expect("external");
        let id = e.__backend_id();
        textures.destroy_external_texture(ExternalTexture::__backend_new(&[], 9, id, 9));
        textures.destroy_external_texture(ExternalTexture::__backend_new(&[], 5, id, 9));
        textures.destroy_external_texture(ExternalTexture::__backend_new(&[], 9, id, 5));
        assert_eq!(lock(&textures.externals).len(), 1);
        textures.destroy_external_texture(e);
        assert!(lock(&textures.externals).is_empty());
    }

    // DEV-154: 通し番号は 1 から増え、device の識別子と世代は generation() と同じ値。
    #[test]
    fn create_sampler_numbers_from_one_and_uses_generation() {
        let device = StubDevice::new(request());
        let textures = device.textures().expect("textures");
        let desc = SamplerDescriptor::default();
        let first = textures.create_sampler(&desc).expect("sampler");
        let second = textures.create_sampler(&desc).expect("sampler");
        assert_eq!(first.__backend_id(), 1);
        assert_eq!(second.__backend_id(), 2);
        assert_eq!(first.__backend_device_id(), device.generation());
        assert_eq!(first.__backend_generation(), device.generation());
    }

    // DEV-154: サンプラーの通し番号はテクスチャとは別の源。
    #[test]
    fn sampler_numbering_is_separate_from_textures() {
        let textures = StubTextures::new(BackendKind::Vulkan, 5);
        textures.create_texture(&texture_desc()).expect("texture");
        let sampler = textures
            .create_sampler(&SamplerDescriptor::default())
            .expect("sampler");
        assert_eq!(sampler.__backend_id(), 1);
    }

    // DEV-154: サンプラーを先に作っても、テクスチャの最初の通し番号は 1 のまま。
    #[test]
    fn texture_numbering_is_unaffected_by_earlier_samplers() {
        let textures = StubTextures::new(BackendKind::Vulkan, 5);
        textures
            .create_sampler(&SamplerDescriptor::default())
            .expect("sampler");
        let texture = textures.create_texture(&texture_desc()).expect("texture");
        assert_eq!(texture.__backend_id(), 1);
    }

    // TASK-373
    #[test]
    fn rejected_sampler_does_not_advance_the_counter() {
        let textures = StubTextures::new(BackendKind::Vulkan, 5);
        let desc = SamplerDescriptor {
            anisotropy_clamp: 0,
            ..SamplerDescriptor::default()
        };
        assert!(textures.create_sampler(&desc).is_err());
        assert_eq!(textures.next_sampler.load(Ordering::Relaxed), 1);
    }

    // DEV-154: 通し番号が尽きたら panic せず BackendFailure を返す。
    #[test]
    fn create_sampler_reports_exhausted_id_space() {
        let textures = StubTextures::new(BackendKind::Vulkan, 5);
        textures.next_sampler.store(u64::MAX - 1, Ordering::Relaxed);
        let desc = SamplerDescriptor::default();
        let handle = textures.create_sampler(&desc).expect("sampler");
        assert_eq!(handle.__backend_id(), u64::MAX - 1);
        assert_eq!(handle.__backend_device_id(), 5);
        assert!(matches!(
            textures.create_sampler(&desc),
            Err(ContractError::BackendFailure {
                op: "create_sampler",
                ..
            })
        ));
    }

    #[test]
    fn create_query_set_reports_exhausted_id_space() {
        let sets = StubDevice::new(request());
        sets.query_sets
            .next_set
            .store(u64::MAX - 1, Ordering::Relaxed);
        let desc = QuerySetDescriptor::new(QueryType::Timestamp, 4);
        let h = sets.query_sets.create_query_set(&desc).expect("set");
        assert_eq!(h.__backend_id(), u64::MAX - 1);
        assert!(matches!(
            sets.query_sets.create_query_set(&desc),
            Err(ContractError::AllocationFailed {
                requested_bytes: 32
            })
        ));
    }

    #[test]
    fn a_write_area_that_cannot_be_reserved_is_an_allocation_failure() {
        let failed = Err(ContractError::AllocationFailed {
            requested_bytes: u64::MAX,
        });
        assert_eq!(filled(u64::MAX, 0u8), failed);
        let len = u64::MAX / 4;
        let failed = Err(ContractError::AllocationFailed {
            requested_bytes: len * 4,
        });
        assert_eq!(filled(len, 0u32), failed);
        assert_eq!(filled(3, 7u8), Ok(vec![7; 3]));
    }

    #[test]
    fn free_drops_ledger_entry() {
        let d = StubDevice::new(request());
        let buf = d
            .memory
            .allocate(64, BufferUsage::QUERY_RESOLVE)
            .expect("buffer");
        lock(&d.memory.ledger).register_resolve(buf.__backend_id(), 1);
        let id = buf.__backend_id();
        d.memory.free(buf);
        assert_eq!(lock(&d.memory.ledger).state(id), None);
    }

    #[cfg(feature = "graphics")]
    fn pipeline_input() -> PipelineInput<'static> {
        PipelineInput::Msl {
            source: "",
            entry_point: "main",
        }
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn graphics_create_reports_exhausted_id_space() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        g.next_serial.store(u64::MAX - 1, Ordering::Relaxed);
        let layout = BindingLayout::new(vec![]);
        let handle = g
            .create_render_pipeline(pipeline_input(), pipeline_input(), &layout)
            .expect("pipeline");
        assert_eq!(handle.__backend_id(), u64::MAX - 1);
        assert_eq!(handle.__backend_device_id(), 5);
        assert!(matches!(
            g.create_render_pipeline(pipeline_input(), pipeline_input(), &layout),
            Err(ContractError::BackendFailure {
                op: "create_render_pipeline",
                ..
            })
        ));
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn render_encoder_carries_backend_failure_when_ids_are_exhausted() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let target = g
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        g.next_serial.store(u64::MAX - 1, Ordering::Relaxed);
        let first = g.create_render_encoder(&target);
        assert_eq!(first.__backend_rejected(), None);
        let second = g.create_render_encoder(&target);
        assert!(matches!(
            second.__backend_rejected(),
            Some(ContractError::BackendFailure {
                op: "create_render_encoder",
                ..
            })
        ));
        assert!(matches!(
            g.submit_render(second, &[]),
            Err(ContractError::BackendFailure {
                op: "create_render_encoder",
                ..
            })
        ));
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn destroyed_target_is_removed_from_table() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let t = g
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        assert!(g.is_live(&t));
        let copy = RenderTargetHandle::__backend_new(5, t.__backend_id(), 5);
        g.destroy_offscreen_target(t);
        assert!(!g.is_live(&copy));
        assert!(matches!(
            g.create_render_encoder(&copy).__backend_rejected(),
            Some(ContractError::InvalidArgument(_))
        ));
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn destroying_other_device_handle_keeps_own_target() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let t = g
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        g.destroy_offscreen_target(RenderTargetHandle::__backend_new(9, t.__backend_id(), 9));
        assert!(g.is_live(&t));
    }

    #[cfg(feature = "graphics")]
    fn is_invalid_argument(r: Result<(), ContractError>) -> bool {
        matches!(r, Err(ContractError::InvalidArgument(_)))
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn submit_render_rejects_encoder_whose_target_was_destroyed() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let t = g
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        let copy = RenderTargetHandle::__backend_new(5, t.__backend_id(), 5);
        let encoder = g.create_render_encoder(&copy);
        assert_eq!(encoder.__backend_rejected(), None);
        g.destroy_offscreen_target(t);
        assert!(matches!(
            g.submit_render(encoder, &[]),
            Err(ContractError::InvalidArgument(_))
        ));
    }

    /// 記録先を捨てると、その記録先の分だけが表から消える。拒否の記録先は表に入らない。
    #[cfg(feature = "graphics")]
    #[test]
    fn dropping_a_render_encoder_clears_only_its_own_record() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let t = g
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        let open = || {
            let mut ids: Vec<u64> = lock(&g.recorded.0).keys().copied().collect();
            ids.sort_unstable();
            ids
        };
        let first = g.create_render_encoder(&t);
        let second = g.create_render_encoder(&t);
        let (a, b) = (first.__backend_id(), second.__backend_id());
        assert_eq!(open(), [a, b]);
        drop(g.create_render_encoder(&RenderTargetHandle::__backend_new(5, 99, 5)));
        assert_eq!(open(), [a, b]);
        drop(first);
        assert_eq!(open(), [b]);
        assert!(g.submit_render(second, &[]).is_ok());
        assert_eq!(open(), []);
        // device を先に破棄しても、残した記録先は捨てられる。
        let left = g.create_render_encoder(&t);
        let table = Arc::clone(&g.recorded);
        drop(g);
        assert_eq!(lock(&table.0).len(), 1);
        drop(left);
        assert!(lock(&table.0).is_empty());
    }

    /// 包む型を通して作った記録先も、捨てたときと `submit_render` に渡したときに、中の device の表から消える。
    #[cfg(feature = "graphics")]
    #[test]
    fn wrapped_devices_pass_the_encoder_with_its_hook() {
        type Wrap = fn(Box<dyn Device>) -> Box<dyn Device>;
        let wraps: &[Wrap] = &[
            crate::scoped_device::__backend_scoped,
            #[cfg(feature = "api-validation")]
            |inner| Box::new(crate::validation_layer::ValidationLayer::new(inner)),
        ];
        for wrap in wraps {
            let stub = StubDevice::new(DeviceRequest {
                backend: BackendKind::Vulkan,
                profile: Profile::Graphics,
                ownership: DeviceOwnership::ProductIndependent,
            });
            let table = Arc::clone(&stub.graphics.recorded);
            let device = wrap(Box::new(stub));
            let ops = device.graphics().expect("graphics");
            let target = ops
                .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
                .expect("target");
            let dropped = ops.create_render_encoder(&target);
            let submitted = ops.create_render_encoder(&target);
            assert_eq!(lock(&table.0).len(), 2);
            drop(dropped);
            assert_eq!(lock(&table.0).len(), 1);
            assert!(ops.submit_render(submitted, &[]).is_ok());
            assert!(lock(&table.0).is_empty());
        }
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn draw_rejects_foreign_encoder_before_looking_up_table() {
        let a = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let b = StubGraphics::new(BackendKind::Vulkan, 6, Arc::new(AtomicU64::new(1)));
        let ta = a
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target a");
        let tb = b
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target b");
        let _ea = a.create_render_encoder(&ta);
        let mut eb = b.create_render_encoder(&tb);
        let pipeline = PipelineHandle::__backend_new(1, 5);
        let buf = BufferHandle::__backend_new(5, 1, 1, 16, BufferUsage::VERTEX);
        a.destroy_offscreen_target(ta);
        assert!(matches!(
            a.draw(&mut eb, &pipeline, &buf, 3),
            Err(ContractError::DeviceMismatch)
        ));
        assert!(matches!(
            a.draw_ex(&mut eb, &pipeline, &buf, 3, &[]),
            Err(ContractError::DeviceMismatch)
        ));
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn submit_render_rejects_foreign_encoder_without_touching_table() {
        let a = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let b = StubGraphics::new(BackendKind::Vulkan, 6, Arc::new(AtomicU64::new(1)));
        let ta = a
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target a");
        let tb = b
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target b");
        let ea = a.create_render_encoder(&ta);
        let eb = b.create_render_encoder(&tb);
        assert_eq!(ea.__backend_id(), eb.__backend_id());
        assert!(matches!(
            a.submit_render(eb, &[]),
            Err(ContractError::DeviceMismatch)
        ));
        a.destroy_offscreen_target(ta);
        assert!(matches!(
            a.submit_render(ea, &[]),
            Err(ContractError::InvalidArgument(_))
        ));
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn draw_rejects_encoder_whose_target_was_destroyed() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let t = g
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        let copy = RenderTargetHandle::__backend_new(5, t.__backend_id(), 5);
        let mut enc = g.create_render_encoder(&copy);
        g.destroy_offscreen_target(t);
        let buf = BufferHandle::__backend_new(5, 1, 5, 4, BufferUsage::STORAGE);
        let pipeline = PipelineHandle::__backend_new(1, 5);
        assert!(is_invalid_argument(g.draw(&mut enc, &pipeline, &buf, 3)));
        assert!(is_invalid_argument(g.draw_ex(
            &mut enc,
            &pipeline,
            &buf,
            3,
            &[]
        )));
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn copy_and_draw_reject_destroyed_and_unknown_targets() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let live = g
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        let copy = RenderTargetHandle::__backend_new(5, live.__backend_id(), 5);
        let unknown = RenderTargetHandle::__backend_new(5, 9999, 5);
        g.destroy_offscreen_target(live);
        let buf = BufferHandle::__backend_new(5, 1, 5, 4, BufferUsage::STORAGE);
        let pipeline = PipelineHandle::__backend_new(1, 5);
        let mut cmd = CommandEncoder::__backend_new(0, None);
        for t in [&copy, &unknown] {
            assert!(is_invalid_argument(
                g.copy_target_to_buffer(&mut cmd, t, &buf, 0)
            ));
            let mut enc = g.create_render_encoder(t);
            assert!(is_invalid_argument(g.draw(&mut enc, &pipeline, &buf, 3)));
            assert!(is_invalid_argument(g.draw_ex(
                &mut enc,
                &pipeline,
                &buf,
                3,
                &[]
            )));
        }
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn unknown_target_gives_rejected_encoder() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let unknown = RenderTargetHandle::__backend_new(5, 9999, 5);
        assert!(matches!(
            g.create_render_encoder(&unknown).__backend_rejected(),
            Some(ContractError::InvalidArgument(_))
        ));
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn depth_pair_targets_can_each_be_destroyed() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let make = || {
            g.create_offscreen_target_with_depth(
                1,
                1,
                PixelFormat::Rgba8Unorm,
                DepthConfig {
                    format: DepthFormat::Depth32Float,
                    clear_value: 1.0,
                    compare: crate::graphics::CompareFunction::Less,
                    write_enabled: true,
                },
            )
            .expect("pair")
        };
        let (color, depth) = make();
        let color_copy = RenderTargetHandle::__backend_new(5, color.__backend_id(), 5);
        let depth_copy = RenderTargetHandle::__backend_new(5, depth.__backend_id(), 5);
        assert!(g.is_live(&color_copy) && g.is_live(&depth_copy));
        g.destroy_offscreen_target(depth);
        assert!(g.is_live(&color_copy));
        assert!(!g.is_live(&depth_copy));
        g.destroy_offscreen_target(color);
        assert!(!g.is_live(&color_copy));
        let (c2, d2) = make();
        assert!(g.is_live(&c2) && g.is_live(&d2));
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn destroyed_ids_are_not_reused() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let a = g
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        let first = a.__backend_id();
        g.destroy_offscreen_target(a);
        let b = g
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        assert_ne!(b.__backend_id(), first);
    }

    /// 8 つの状態の操作を同じ記録先・パイプラインで呼び、（操作名, 結果）を返す。
    #[cfg(feature = "graphics")]
    fn call_state_ops(
        g: &StubGraphics,
        enc: &mut RenderEncoder,
        pipeline: &PipelineHandle,
    ) -> Vec<(&'static str, Result<(), ContractError>)> {
        let buf = BufferHandle::__backend_new(5, 1, 5, 4, BufferUsage::STORAGE);
        let viewport = Viewport {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let rect = ScissorRect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        };
        vec![
            ("set_pipeline", g.set_pipeline(enc, pipeline)),
            (
                "set_vertex_buffer",
                g.set_vertex_buffer(enc, 0, &buf, 0, None),
            ),
            (
                "set_index_buffer",
                g.set_index_buffer(enc, &buf, IndexFormat::Uint16, 0, None),
            ),
            ("set_immediates", g.set_immediates(enc, 0, &[1, 2, 3, 4])),
            ("set_viewport", g.set_viewport(enc, viewport)),
            ("set_scissor_rect", g.set_scissor_rect(enc, rect)),
            ("set_blend_constant", g.set_blend_constant(enc, [0.0; 4])),
            ("set_stencil_reference", g.set_stencil_reference(enc, 0)),
        ]
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn state_ops_on_live_encoder_return_unsupported_with_op_name() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let target = g
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        let mut enc = g.create_render_encoder(&target);
        let pipeline = PipelineHandle::__backend_new(1, 5);
        let results = call_state_ops(&g, &mut enc, &pipeline);
        assert_eq!(results.len(), 8);
        for (name, r) in results {
            assert!(
                matches!(r, Err(ContractError::Unsupported { op, .. }) if op == name),
                "{name}"
            );
        }
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn state_ops_reject_encoder_carrying_a_rejection() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let foreign = RenderTargetHandle::__backend_new(9, 1, 9);
        let mut enc = g.create_render_encoder(&foreign);
        assert!(enc.__backend_rejected().is_some());
        let pipeline = PipelineHandle::__backend_new(1, 5);
        for (name, r) in call_state_ops(&g, &mut enc, &pipeline) {
            assert!(matches!(r, Err(ContractError::DeviceMismatch)), "{name}");
        }
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn state_ops_reject_encoder_of_another_device() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let other = StubGraphics::new(BackendKind::Vulkan, 6, Arc::new(AtomicU64::new(1)));
        let target = other
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        let mut enc = other.create_render_encoder(&target);
        let pipeline = PipelineHandle::__backend_new(1, 5);
        for (name, r) in call_state_ops(&g, &mut enc, &pipeline) {
            assert!(matches!(r, Err(ContractError::DeviceMismatch)), "{name}");
        }
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn state_ops_reject_encoder_of_destroyed_target() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let target = g
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        let mut enc = g.create_render_encoder(&target);
        g.destroy_offscreen_target(target);
        let pipeline = PipelineHandle::__backend_new(1, 5);
        for (name, r) in call_state_ops(&g, &mut enc, &pipeline) {
            assert!(is_invalid_argument(r), "{name}");
        }
    }

    /// 3 つのデバッグ用の操作を同じ記録先で呼ぶ。
    #[cfg(feature = "graphics")]
    fn call_debug_ops(
        g: &StubGraphics,
        enc: &mut RenderEncoder,
    ) -> Vec<(&'static str, Result<(), ContractError>)> {
        vec![
            ("insert_debug_marker", g.insert_debug_marker(enc, "m")),
            ("push_debug_group", g.push_debug_group(enc, "g")),
            ("pop_debug_group", g.pop_debug_group(enc)),
        ]
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn debug_ops_accept_live_encoder_and_count_groups() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let target = g
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        let mut enc = g.create_render_encoder(&target);
        assert!(g.insert_debug_marker(&mut enc, "").is_ok());
        assert_eq!(enc.__backend_open_groups(), 0);
        assert!(g.push_debug_group(&mut enc, "g").is_ok());
        assert_eq!(enc.__backend_open_groups(), 1);
        assert!(g.pop_debug_group(&mut enc).is_ok());
        assert_eq!(enc.__backend_open_groups(), 0);
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn debug_ops_reject_bad_label_and_unmatched_pop_without_changing_count() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let target = g
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        let mut enc = g.create_render_encoder(&target);
        assert!(is_invalid_argument(g.pop_debug_group(&mut enc)));
        assert!(is_invalid_argument(g.push_debug_group(&mut enc, "a\0b")));
        assert!(is_invalid_argument(g.insert_debug_marker(&mut enc, "a\0b")));
        assert_eq!(enc.__backend_open_groups(), 0);
        assert!(g.push_debug_group(&mut enc, "ok").is_ok());
        assert!(is_invalid_argument(g.push_debug_group(&mut enc, "\0")));
        assert_eq!(enc.__backend_open_groups(), 1);
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn debug_ops_reject_encoder_carrying_a_rejection() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let foreign = RenderTargetHandle::__backend_new(9, 1, 9);
        let mut enc = g.create_render_encoder(&foreign);
        for (name, r) in call_debug_ops(&g, &mut enc) {
            assert!(matches!(r, Err(ContractError::DeviceMismatch)), "{name}");
        }
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn debug_ops_reject_encoder_of_another_device() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let other = StubGraphics::new(BackendKind::Vulkan, 6, Arc::new(AtomicU64::new(1)));
        let target = other
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        let mut enc = other.create_render_encoder(&target);
        for (name, r) in call_debug_ops(&g, &mut enc) {
            assert!(matches!(r, Err(ContractError::DeviceMismatch)), "{name}");
        }
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn debug_ops_reject_encoder_of_destroyed_target() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let target = g
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        let mut enc = g.create_render_encoder(&target);
        g.destroy_offscreen_target(target);
        for (name, r) in call_debug_ops(&g, &mut enc) {
            assert!(is_invalid_argument(r), "{name}");
        }
    }

    /// mesh shader の描画の 4 操作を同じ記録先で呼び、（操作名, 結果）を返す。
    #[cfg(feature = "graphics")]
    fn call_mesh_ops(
        g: &StubGraphics,
        enc: &mut RenderEncoder,
    ) -> Vec<(&'static str, Result<(), ContractError>)> {
        let buf = BufferHandle::__backend_new(5, 1, 5, 4, BufferUsage::STORAGE);
        vec![
            ("draw_mesh_tasks", g.draw_mesh_tasks(enc, [1, 1, 1])),
            (
                "draw_mesh_tasks_indirect",
                g.draw_mesh_tasks_indirect(enc, &buf, 0),
            ),
            (
                "multi_draw_mesh_tasks_indirect",
                g.multi_draw_mesh_tasks_indirect(enc, &buf, 0, 1),
            ),
            (
                "multi_draw_mesh_tasks_indirect_count",
                g.multi_draw_mesh_tasks_indirect_count(enc, &buf, 0, &buf, 0, 1),
            ),
        ]
    }

    #[cfg(feature = "graphics")]
    fn assert_mesh_ops_unsupported(results: Vec<(&'static str, Result<(), ContractError>)>) {
        assert_eq!(results.len(), 4);
        for (name, r) in results {
            assert!(
                matches!(r, Err(ContractError::Unsupported { op, .. }) if op == name),
                "{name}"
            );
        }
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn mesh_ops_on_live_encoder_return_unsupported_with_op_name() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let target = g
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        let mut enc = g.create_render_encoder(&target);
        assert_mesh_ops_unsupported(call_mesh_ops(&g, &mut enc));
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn mesh_ops_ignore_encoder_carrying_a_rejection() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let foreign = RenderTargetHandle::__backend_new(9, 1, 9);
        let mut enc = g.create_render_encoder(&foreign);
        assert!(enc.__backend_rejected().is_some());
        assert_mesh_ops_unsupported(call_mesh_ops(&g, &mut enc));
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn mesh_ops_ignore_encoder_of_another_device() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let other = StubGraphics::new(BackendKind::Vulkan, 6, Arc::new(AtomicU64::new(1)));
        let target = other
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        let mut enc = other.create_render_encoder(&target);
        assert_mesh_ops_unsupported(call_mesh_ops(&g, &mut enc));
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn mesh_ops_ignore_encoder_of_destroyed_target() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let target = g
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        let mut enc = g.create_render_encoder(&target);
        g.destroy_offscreen_target(target);
        assert_mesh_ops_unsupported(call_mesh_ops(&g, &mut enc));
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn set_pipeline_rejects_pipeline_of_another_device() {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        let target = g
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        let mut enc = g.create_render_encoder(&target);
        let foreign = PipelineHandle::__backend_new(1, 9);
        assert!(matches!(
            g.set_pipeline(&mut enc, &foreign),
            Err(ContractError::DeviceMismatch)
        ));
    }

    #[test]
    fn stub_device_request_returns_ok_and_echoes_backend_and_ownership() {
        let device = StubDeviceProvider::request(request()).expect("device");
        assert_eq!(device.backend(), BackendKind::Vulkan);
        assert!(matches!(device.ownership(), DeviceOwnership::Shared));
    }

    #[test]
    fn stub_device_round_trip_allocate_upload_download() {
        let device = StubDeviceProvider::request(request()).expect("device");
        let mem = device.memory();
        let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let buf = mem.allocate(8, usage).expect("alloc");
        mem.upload(&buf, 4, &[1, 2, 3, 4]).expect("upload");
        type Downloaded = Vec<Result<Vec<u8>, ContractError>>;
        let slot: Arc<Mutex<Downloaded>> = Arc::default();
        let sink = Arc::clone(&slot);
        mem.download_async(
            &buf,
            0,
            8,
            Box::new(move |r| sink.lock().expect("lock").push(r)),
        );
        let got = slot.lock().expect("lock");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].as_ref().expect("ok"), &[0, 0, 0, 0, 1, 2, 3, 4]);
    }

    #[test]
    fn submit_many_rejects_out_of_range_sequence_without_claiming() {
        let device = StubDeviceProvider::request(request()).expect("device");
        let queue = device.queue();
        let token = queue.submit(queue.create_encoder(), &[]).expect("submit");
        for bad in [0, u64::MAX, token.sequence + 1] {
            let mut forged = token;
            forged.sequence = bad;
            let enc = queue.create_encoder();
            let r = queue.submit_many(vec![enc], &[forged], &[]);
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{bad}");
        }
        // 記録先は claim されておらず、新しい encoder で正常に投入できる。
        queue
            .submit_many(vec![queue.create_encoder()], &[token], &[])
            .expect("valid after");
    }

    #[cfg(feature = "native-blocking-wait")]
    #[test]
    fn wait_blocking_errors_match_poll_lost_tokens() {
        let device = StubDeviceProvider::request(request()).expect("device");
        let queue = device.queue();
        let token = queue.submit(queue.create_encoder(), &[]).expect("submit");
        assert_eq!(queue.poll(token), CompletionState::Complete);
        assert!(queue.wait_blocking(token, None).is_ok());
        // poll が Lost を返す印は、wait_blocking では種類別のエラーになる。
        let mut bad_seq = token;
        bad_seq.sequence = 0;
        let mut bad_gen = token;
        bad_gen.generation = token.generation.wrapping_add(1);
        for forged in [bad_seq, bad_gen] {
            assert_eq!(queue.poll(forged), CompletionState::Lost);
        }
        assert!(matches!(
            queue.wait_blocking(bad_seq, None),
            Err(ContractError::InvalidArgument(_))
        ));
        assert!(matches!(
            queue.wait_blocking(bad_gen, None),
            Err(ContractError::DeviceLost { .. })
        ));
        let other = StubDeviceProvider::request(request()).expect("device");
        let foreign = other
            .queue()
            .submit(other.queue().create_encoder(), &[])
            .expect("submit");
        assert_eq!(queue.poll(foreign), CompletionState::Lost);
        assert!(matches!(
            queue.wait_blocking(foreign, None),
            Err(ContractError::DeviceMismatch)
        ));
    }

    #[test]
    fn stub_device_is_send_and_sync() {
        // wasm32 では `ErrorRouter` が `Send`・`Sync` でないので、この確かめは外す。
        #[cfg(not(target_arch = "wasm32"))]
        {
            fn assert_send_sync<T: Send + Sync>() {}
            assert_send_sync::<StubDevice>();
        }
    }

    /// タイムスタンプの試験の組み立て。device の識別子 5 の描画の口、表に入れた組、生きた記録先。
    #[cfg(feature = "graphics")]
    fn query_fixture(count: u32) -> (StubGraphics, QuerySetHandle, RenderEncoder) {
        let g = StubGraphics::new(BackendKind::Vulkan, 5, Arc::new(AtomicU64::new(1)));
        lock(&g.query_sets).insert(1, (QueryType::Timestamp, count));
        let set = QuerySetHandle::__backend_new(5, 1, 5, QueryType::Timestamp, count);
        let t = g
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        let copy = RenderTargetHandle::__backend_new(5, t.__backend_id(), 5);
        let enc = g.create_render_encoder(&copy);
        assert_eq!(enc.__backend_rejected(), None);
        (g, set, enc)
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn write_timestamp_counts_each_set_and_index_once() {
        let (g, set, mut enc) = query_fixture(4);
        assert!(g.write_timestamp(&mut enc, &set, 0).is_ok());
        assert!(is_invalid_argument(g.write_timestamp(&mut enc, &set, 0)));
        assert!(g.write_timestamp(&mut enc, &set, 1).is_ok());
        assert!(is_invalid_argument(g.write_timestamp(&mut enc, &set, 4)));
        assert!(g.write_timestamp(&mut enc, &set, 2).is_ok());
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn write_timestamp_rejects_bad_sets() {
        let (g, set, mut enc) = query_fixture(4);
        lock(&g.query_sets).insert(2, (QueryType::Occlusion, 4));
        let occlusion = QuerySetHandle::__backend_new(5, 2, 5, QueryType::Occlusion, 4);
        assert!(is_invalid_argument(
            g.write_timestamp(&mut enc, &occlusion, 0)
        ));
        let foreign = QuerySetHandle::__backend_new(6, 1, 6, QueryType::Timestamp, 4);
        assert!(matches!(
            g.write_timestamp(&mut enc, &foreign, 0),
            Err(ContractError::DeviceMismatch)
        ));
        let missing = QuerySetHandle::__backend_new(5, 9, 5, QueryType::Timestamp, 4);
        assert!(is_invalid_argument(
            g.write_timestamp(&mut enc, &missing, 0)
        ));
        let stale = QuerySetHandle::__backend_new(4, 1, 5, QueryType::Timestamp, 4);
        assert!(is_invalid_argument(g.write_timestamp(&mut enc, &stale, 0)));
        assert!(g.write_timestamp(&mut enc, &set, 0).is_ok());
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn query_ops_check_the_encoder_first() {
        let (g, set, _) = query_fixture(4);
        let bad = QuerySetHandle::__backend_new(5, 9, 5, QueryType::Timestamp, 4);
        let foreign_target = RenderTargetHandle::__backend_new(9, 1, 9);
        let mut rejected = g.create_render_encoder(&foreign_target);
        let expected = rejected.__backend_rejected().cloned();
        assert!(expected.is_some());
        assert_eq!(g.write_timestamp(&mut rejected, &set, 0).err(), expected);
        assert_eq!(
            g.begin_pipeline_statistics_query(&mut rejected, &set, 0)
                .err(),
            expected
        );

        let other = StubGraphics::new(BackendKind::Vulkan, 6, Arc::new(AtomicU64::new(1)));
        let ot = other
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        let mut foreign = other.create_render_encoder(&RenderTargetHandle::__backend_new(
            6,
            ot.__backend_id(),
            6,
        ));
        assert!(matches!(
            g.write_timestamp(&mut foreign, &set, 0),
            Err(ContractError::DeviceMismatch)
        ));
        assert!(matches!(
            g.begin_pipeline_statistics_query(&mut foreign, &set, 0),
            Err(ContractError::DeviceMismatch)
        ));

        let t = g
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        let mut dead =
            g.create_render_encoder(&RenderTargetHandle::__backend_new(5, t.__backend_id(), 5));
        g.destroy_offscreen_target(t);
        let viewport = Viewport {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let same = g.set_viewport(&mut dead, viewport).err();
        assert!(matches!(same, Some(ContractError::InvalidArgument(_))));
        assert_eq!(g.write_timestamp(&mut dead, &bad, 0).err(), same);
        assert_eq!(
            g.begin_pipeline_statistics_query(&mut dead, &set, 0).err(),
            same
        );
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn begin_pipeline_statistics_query_is_unsupported() {
        let (g, set, mut enc) = query_fixture(4);
        for index in [0, 3, 99] {
            assert!(matches!(
                g.begin_pipeline_statistics_query(&mut enc, &set, index),
                Err(ContractError::Unsupported {
                    op: "begin_pipeline_statistics_query",
                    ..
                })
            ));
        }
        assert!(g.write_timestamp(&mut enc, &set, 0).is_ok());
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn submit_render_checks_used_sets_are_alive() {
        let (g, set, mut enc) = query_fixture(4);
        assert!(g.write_timestamp(&mut enc, &set, 0).is_ok());
        let first = g.submit_render(enc, &[]).expect("live set");

        let (g2, set2, mut enc2) = query_fixture(4);
        assert!(g2.write_timestamp(&mut enc2, &set2, 0).is_ok());
        lock(&g2.query_sets).remove(&1);
        match g2.submit_render(enc2, &[]) {
            Err(ContractError::InvalidArgument(m)) => assert!(!m.is_empty()),
            other => panic!("unexpected: {other:?}"),
        }

        let (g3, _, plain) = query_fixture(4);
        assert!(g3.submit_render(plain, &[]).is_ok());
        assert_eq!(first.sequence, 1);
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn rejected_submit_does_not_issue_a_token() {
        let (g, set, mut a) = query_fixture(4);
        let t = g
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        let mut b =
            g.create_render_encoder(&RenderTargetHandle::__backend_new(5, t.__backend_id(), 5));
        lock(&g.query_sets).insert(2, (QueryType::Timestamp, 4));
        let set_b = QuerySetHandle::__backend_new(5, 2, 5, QueryType::Timestamp, 4);
        assert!(g.write_timestamp(&mut a, &set, 0).is_ok());
        assert!(g.write_timestamp(&mut b, &set_b, 0).is_ok());
        lock(&g.query_sets).remove(&1);
        assert!(is_invalid_argument(g.submit_render(a, &[]).map(|_| ())));
        let ok = g.submit_render(b, &[]).expect("other set is alive");
        assert_eq!(ok.sequence, 1);
        let next =
            g.create_render_encoder(&RenderTargetHandle::__backend_new(5, t.__backend_id(), 5));
        assert_eq!(g.submit_render(next, &[]).expect("next").sequence, 2);
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn device_shares_query_set_table_with_graphics() {
        let device = StubDevice::new(DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::Graphics,
            ownership: DeviceOwnership::Shared,
        });
        let sets = device.query_sets().expect("query sets");
        let g = device.graphics().expect("graphics");
        let set = sets
            .create_query_set(&QuerySetDescriptor::new(QueryType::Timestamp, 4))
            .expect("set");
        let target = g
            .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
            .expect("target");
        let mut enc = g.create_render_encoder(&target);
        assert!(g.write_timestamp(&mut enc, &set, 0).is_ok());
        sets.destroy(set);
        assert!(is_invalid_argument(g.submit_render(enc, &[]).map(|_| ())));
    }
}
