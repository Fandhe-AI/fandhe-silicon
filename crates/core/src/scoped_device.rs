//! device を包む型の骨組み（TASK-140 のポインタ）。
//!
//! 包む型は非公開で、`Box<dyn Device>` を 1 つ持つ。`MemoryOps`・`CommandQueue`・`Capabilities` と、計算・テクスチャ・束縛・計測・パイプラインのキャッシュ・外部連携・ネイティブの操作・複素数の操作（`ops` module）と、feature `graphics` の描画の操作（`graphics` module）の method を
//! 中の同じ method へ 1 回だけ渡し、`Result` を返す操作が `Err` を返したら、同じ値の複製を `ErrorRouter` の範囲へ写す。
//! 記録のファイルを渡して包んだときは、その操作 1 つを 1 行で書く（TASK-1422 のポインタ）。呼び手へは値を変えずに返す。`run`・`poll`・`poll_ex` は返す前に、`ErrorRouter` の列に積まれた報告を配る。任意の口は中が `Some` のときだけ包みを返す。`trace_status` は記録の状態を返す（記録の無い包みは中の値）。届く口は `__backend_scoped`（包む）・`__backend_scoped_with_trace`（記録を付けて包む）・`__backend_with_flags`（旗を持たせる）・`__backend_unscoped`（外側の 1 段を外す）だけ。
//! 旗を持たせた包みは、WebGPU に無い操作と値を、中の device を呼ばずに `Unsupported` で拒む（`gate` module。TASK-2967 のポインタ）。

use crate::adapter::{FeatureLevel, FeatureLevelSupport};
use crate::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, KeyList, LimitsTable,
};
use crate::capability_entries::CapabilityEntries;
#[cfg(feature = "ext-interop")]
use crate::capability_extension_key::EXTERNAL_INTEROP;
use crate::capability_extension_key::MULTI_QUEUE;
use crate::capture::{CaptureDestination, CaptureRegion, DeviceCapture};
use crate::compute_extension::SyncCombination;
use crate::cuda_tile::TileEntry;
use crate::debug_capability_key::{CAPTURE_DEVICE, CAPTURE_REGION};
use crate::device::{
    Device, DeviceDiagnostics, DeviceOwnership, RegistryEntryId, TraceStatus, as_custom,
};
use crate::device_fingerprint::DeviceFingerprint;
use crate::device_trace::{Fields, TraceRecording};
use crate::error::{CompletionState, CompletionStateEx, ContractError, RetryPolicy};
use crate::error_scope::{ErrorFilter, ErrorRouter};
use crate::execution::{
    Binding, CheckedBindings, CommandEncoder, CommandQueue, ConstantBinding, DispatchOptions,
    GpuTiming, ImportedSemaphoreHandle, OperandSpec, PipelineHandle, QueueDescriptor, SubmitToken,
    ThreadgroupMemory,
};
use crate::instance_flags::InstanceFlags;
use crate::launch_attributes::{LaunchAttributes, launch_attribute_feature};
use crate::limit_value::LimitValueQuery;
use crate::memory::{
    __BackendStagingRegion, AllocationDescriptor, BufferHandle, BufferRequirements, BufferUsage,
    DedicatedRequirement, HeapDescriptor, HeapHandle, MEMORY_HEAP, MEMORY_PLACEMENT, MapMode,
    MappedRange, MappedRangeMut, MemoryAdvice, MemoryEvents, MemoryLocation, MemoryOps,
    MemoryReport, PurgeableState, RESIDENCY_LIMIT, RESIDENCY_PRIORITY, RESIDENCY_SET,
    ResidencyPriority, ResidencySetHandle, StagingWrite,
};
use crate::pipeline_input_kind::PipelineInputKinds;
use crate::texture_format::TextureFormat;
use crate::texture_format_features::TextureFormatFeatures;
use crate::thread_dispatch_key::DISPATCH_THREADS;
use crate::value_key::ValueKey;
use std::any::Any;
use std::sync::Arc;

/// 中の device を持つ包み。`Drop` は実装しない（`destroy` で欄を取り出すため）。
struct ScopedDevice {
    inner: Box<dyn Device>,
    /// 呼び出しの記録。`None` なら書かない。
    trace: Option<Arc<TraceRecording>>,
    /// instance の作成で受けた旗。`gate` module だけが読む。
    flags: InstanceFlags,
}

/// `inner` を包んだ device を返す。包みは `inner` の操作が返した `Err` を `inner.errors()` の範囲へ写す。
#[doc(hidden)]
pub fn __backend_scoped(inner: Box<dyn Device>) -> Box<dyn Device> {
    __backend_scoped_with_trace(inner, None)
}

/// `__backend_scoped` に、呼び出しの記録を付ける。`trace` は `__backend_begin_trace` が返した値をそのまま渡す。
///
/// 書くのは、`Result` を返す操作と、資源を作る・手放す操作と、device の破棄。
/// 能力の問合せ・`poll` 系・`on_complete`・`gpu_timing` など、状態を読むだけの操作は書かない。
/// 行は、中の device が答えた後、範囲への写しの後、報告の配送の前に書く。`download_async`・`map_async` は結果が届いた時点で書く。
#[doc(hidden)]
pub fn __backend_scoped_with_trace(
    inner: Box<dyn Device>,
    trace: Option<TraceRecording>,
) -> Box<dyn Device> {
    Box::new(ScopedDevice {
        inner,
        trace: trace.map(Arc::new),
        flags: InstanceFlags::empty(),
    })
}

/// `device` に instance の旗を持たせて返す。`STRICT_WEBGPU_COMPLIANCE` が無ければ `device` をそのまま返す。
///
/// `device` が既に包みなら、その包みの旗を置き換える。違えば 1 段だけ包む。どちらでも `__backend_unscoped` は中の device を返す。
/// 能力の問合せは旗で絞らず中の device へ渡す。問合せの絞りは、呼ぶ側が中の device に当てておくこと。
#[doc(hidden)]
pub fn __backend_with_flags(mut device: Box<dyn Device>, flags: InstanceFlags) -> Box<dyn Device> {
    if !flags.contains(InstanceFlags::STRICT_WEBGPU_COMPLIANCE) {
        return device;
    }
    let any: &mut dyn Any = &mut *device;
    if let Some(scoped) = any.downcast_mut::<ScopedDevice>() {
        scoped.flags = flags;
        return device;
    }
    Box::new(ScopedDevice {
        inner: device,
        trace: None,
        flags,
    })
}

/// `device` が `__backend_scoped` の返した包みなら中の device を、違えば `device` をそのまま返す。外側の 1 段だけを外す。
#[doc(hidden)]
pub fn __backend_unscoped(device: &dyn Device) -> &dyn Device {
    match as_custom::<ScopedDevice>(device) {
        Some(scoped) => &*scoped.inner,
        None => device,
    }
}

mod gate;
mod ops;

#[cfg(feature = "graphics")]
mod graphics;

impl ScopedDevice {
    /// 中の device の既定の列を、包みを通して呼ぶ値。
    fn default_queue(&self) -> ScopedQueue<'_> {
        ScopedQueue {
            device: self,
            added: None,
        }
    }

    /// 中の口が無くなったときの `Unsupported`。
    fn unsupported(&self, op: &'static str) -> ContractError {
        ContractError::Unsupported {
            op,
            backend: self.inner.backend(),
        }
    }

    /// 記録があるときだけ欄を組み立てる。渡した値を中へ移す前に呼ぶ。
    fn fields(&self, build: impl FnOnce() -> Fields) -> Option<Fields> {
        self.trace.as_ref().map(|_| build())
    }

    /// 記録があるときだけ 1 行を書く。`fields` が `None` なら何もしない。
    fn record(&self, op: &'static str, result: Result<(), &ContractError>, fields: Option<Fields>) {
        if let (Some(trace), Some(fields)) = (&self.trace, fields) {
            trace.__backend_record(op, result, &fields);
        }
    }

    /// `Result` を返す操作の共通の道。入口で保留の配送を行い、`Err` は値を変えずに返しつつ複製を範囲へ写す。
    /// 返す前に `ErrorRouter::deliver_reports` で、操作の間に積まれた報告を配る。
    /// 記録があれば、`fields` に、成功したときの値から `output` が作る欄を足して書く。
    /// `op` は中の device を包みの借用と同じ寿命で受けるので、device を借りた値も返せる。
    fn run<'d, T>(
        &'d self,
        name: &'static str,
        fields: Option<Fields>,
        op: impl FnOnce(&'d dyn Device) -> Result<T, ContractError>,
        output: impl FnOnce(&T) -> Fields,
    ) -> Result<T, ContractError> {
        let errors = self.inner.errors();
        errors.deliver_pending();
        let result = op(&*self.inner);
        if let Err(e) = &result {
            errors.record_returned(ErrorFilter::of(e), e);
        }
        if let Some(mut fields) = fields {
            if let Ok(value) = &result {
                fields.extend(output(value));
            }
            self.record(name, result.as_ref().map(|_| ()), Some(fields));
        }
        errors.deliver_reports();
        result
    }
}

/// 読み出しの欄。
fn download_fields(src: &BufferHandle, src_offset: u64, byte_len: u64) -> Fields {
    vec![
        ("src", src.__backend_id()),
        ("offset", src_offset),
        ("bytes", byte_len),
    ]
}

/// 書き込みの欄。
fn write_fields(dst: &BufferHandle, dst_offset: u64, byte_len: u64) -> Fields {
    vec![
        ("dst", dst.__backend_id()),
        ("offset", dst_offset),
        ("bytes", byte_len),
    ]
}

/// バッファの範囲の欄。
fn range_fields(buffer: &BufferHandle, offset: u64, size: u64) -> Fields {
    vec![
        ("buffer", buffer.__backend_id()),
        ("offset", offset),
        ("bytes", size),
    ]
}

/// 対応付けの欄。`write` は向きで、書き込みなら 1、読み出しなら 0。
fn map_fields(buffer: &BufferHandle, mode: MapMode, offset: u64, len: u64) -> Fields {
    vec![
        ("buffer", buffer.__backend_id()),
        ("write", u64::from(mode == MapMode::Write)),
        ("offset", offset),
        ("bytes", len),
    ]
}

/// 対応付けた範囲のビューの欄。
fn view_fields(buffer: &BufferHandle, offset: u64, len: u64) -> Fields {
    vec![
        ("buffer", buffer.__backend_id()),
        ("offset", offset),
        ("bytes", len),
    ]
}

/// 投入の欄。
fn submit_fields(commands: &[CommandEncoder], wait: &[ImportedSemaphoreHandle]) -> Fields {
    let encoders = commands.iter().map(|c| ("encoder", c.__backend_id()));
    let waits = wait.iter().map(|s| ("wait", s.__backend_id()));
    encoders.chain(waits).collect()
}

/// dispatch の欄。
fn dispatch_fields(
    encoder: &CommandEncoder,
    pipeline: &PipelineHandle,
    bindings: &[Binding<'_>],
    dispatch_dims: [u32; 3],
) -> Fields {
    let mut fields = vec![
        ("encoder", encoder.__backend_id()),
        ("pipeline", pipeline.__backend_id()),
        ("x", u64::from(dispatch_dims[0])),
        ("y", u64::from(dispatch_dims[1])),
        ("z", u64::from(dispatch_dims[2])),
    ];
    fields.extend(binding_fields(bindings));
    fields
}

/// 束縛の欄。`slot`・`buffer`・`offset` を束縛の数だけ繰り返す。
fn binding_fields(bindings: &[Binding<'_>]) -> impl Iterator<Item = (&'static str, u64)> {
    bindings.iter().flat_map(|b| {
        [
            ("slot", u64::from(b.slot)),
            ("buffer", b.buffer.__backend_id()),
            ("offset", b.offset),
        ]
    })
}

/// 定数の束縛とスレッドグループの欄。定数の中身は書かず、数だけを書く。
fn group_fields(
    consts: &[ConstantBinding<'_>],
    threads: [u32; 3],
    memory: &[ThreadgroupMemory],
) -> Fields {
    vec![
        ("constants", consts.len() as u64),
        ("threads_x", u64::from(threads[0])),
        ("threads_y", u64::from(threads[1])),
        ("threads_z", u64::from(threads[2])),
        ("threadgroup_memory", memory.len() as u64),
    ]
}

/// 起動の属性の欄。指定された属性だけを書く。
fn attribute_fields(attributes: &LaunchAttributes) -> Fields {
    let mut fields = Fields::new();
    if let Some([x, y, z]) = attributes.cluster_size() {
        fields.extend([
            ("cluster_x", u64::from(x)),
            ("cluster_y", u64::from(y)),
            ("cluster_z", u64::from(z)),
        ]);
    }
    if attributes.is_cooperative() {
        fields.push(("cooperative", 1));
    }
    fields
}

/// dispatch に添えた指定の欄。指定された値だけを書く。
fn option_fields(options: &DispatchOptions<'_>) -> Fields {
    let mut fields = Fields::new();
    if let Some(writes) = &options.timestamp_writes {
        fields.push(("query_set", writes.query_set.__backend_id()));
        let indices = [
            ("beginning_index", writes.beginning_index),
            ("end_index", writes.end_index),
        ];
        fields.extend(
            indices
                .into_iter()
                .filter_map(|(name, index)| Some((name, u64::from(index?)))),
        );
    }
    fields
}

impl Capabilities for ScopedDevice {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.inner.query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.inner.limits()
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        self.inner.query_ex(feature)
    }

    fn query_list(&self, list: KeyList) -> Vec<(FeatureId, CapabilityQuery)> {
        self.inner.query_list(list)
    }

    fn query_sync_combination(&self, combination: SyncCombination) -> CapabilityQuery {
        self.inner.query_sync_combination(combination)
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
}

impl MemoryOps for ScopedDevice {
    fn allocate(&self, byte_len: u64, usage: BufferUsage) -> Result<BufferHandle, ContractError> {
        let fields = self.fields(|| vec![("bytes", byte_len), ("usage", u64::from(usage.bits()))]);
        self.run(
            "memory.allocate",
            fields,
            |d| {
                self.gate_usage("allocate", usage)?;
                d.memory().allocate(byte_len, usage)
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn allocate_transient(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        let fields = self.fields(|| vec![("bytes", byte_len), ("usage", u64::from(usage.bits()))]);
        self.run(
            "memory.allocate_transient",
            fields,
            |d| {
                self.gate_usage("allocate_transient", usage)?;
                d.memory().allocate_transient(byte_len, usage)
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn upload(
        &self,
        dst: &BufferHandle,
        dst_offset: u64,
        bytes: &[u8],
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| write_fields(dst, dst_offset, bytes.len() as u64));
        self.run(
            "memory.upload",
            fields,
            |d| d.memory().upload(dst, dst_offset, bytes),
            |_| Vec::new(),
        )
    }

    /// 返す値の確定も、この包みの `finish_buffer_write` を通す。
    fn write_buffer_with<'a>(
        &'a self,
        dst: &'a BufferHandle,
        dst_offset: u64,
        size: u64,
    ) -> Result<StagingWrite<'a>, ContractError> {
        let fields = self.fields(|| write_fields(dst, dst_offset, size));
        let write = self.run(
            "memory.write_buffer_with",
            fields,
            |d| d.memory().write_buffer_with(dst, dst_offset, size),
            |_| Vec::new(),
        )?;
        Ok(write.__backend_rebind(self))
    }

    fn finish_buffer_write(
        &self,
        dst: &BufferHandle,
        dst_offset: u64,
        region: __BackendStagingRegion,
    ) -> Result<(), ContractError> {
        let size = region.as_slice().len() as u64;
        let fields = self.fields(|| write_fields(dst, dst_offset, size));
        self.run(
            "memory.finish_buffer_write",
            fields,
            |d| d.memory().finish_buffer_write(dst, dst_offset, region),
            |_| Vec::new(),
        )
    }

    #[cfg(feature = "native-blocking-wait")]
    fn download_blocking(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
    ) -> Result<Vec<u8>, ContractError> {
        let fields = self.fields(|| download_fields(src, src_offset, byte_len));
        self.run(
            "memory.download_blocking",
            fields,
            |d| d.memory().download_blocking(src, src_offset, byte_len),
            |_| Vec::new(),
        )
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn download_async(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
    ) {
        let callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send> = match &self.trace {
            Some(trace) => {
                let trace = Arc::clone(trace);
                let fields = download_fields(src, src_offset, byte_len);
                Box::new(move |result| {
                    let outcome = result.as_ref().map(|_| ());
                    trace.__backend_record("memory.download_async", outcome, &fields);
                    callback(result);
                })
            }
            None => callback,
        };
        self.inner
            .memory()
            .download_async(src, src_offset, byte_len, callback)
    }

    #[cfg(target_arch = "wasm32")]
    fn download_async(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>)>,
    ) {
        let callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>)> = match &self.trace {
            Some(trace) => {
                let trace = Arc::clone(trace);
                let fields = download_fields(src, src_offset, byte_len);
                Box::new(move |result| {
                    let outcome = result.as_ref().map(|_| ());
                    trace.__backend_record("memory.download_async", outcome, &fields);
                    callback(result);
                })
            }
            None => callback,
        };
        self.inner
            .memory()
            .download_async(src, src_offset, byte_len, callback)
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
        let callback: Box<dyn FnOnce(Result<(), ContractError>) + Send> = match &self.trace {
            Some(trace) => {
                let trace = Arc::clone(trace);
                let fields = map_fields(buffer, mode, offset, len);
                Box::new(move |result| {
                    let outcome = result.as_ref().map(|_| ());
                    trace.__backend_record("memory.map_async", outcome, &fields);
                    callback(result);
                })
            }
            None => callback,
        };
        self.inner
            .memory()
            .map_async(buffer, mode, offset, len, callback)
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
        let callback: Box<dyn FnOnce(Result<(), ContractError>)> = match &self.trace {
            Some(trace) => {
                let trace = Arc::clone(trace);
                let fields = map_fields(buffer, mode, offset, len);
                Box::new(move |result| {
                    let outcome = result.as_ref().map(|_| ());
                    trace.__backend_record("memory.map_async", outcome, &fields);
                    callback(result);
                })
            }
            None => callback,
        };
        self.inner
            .memory()
            .map_async(buffer, mode, offset, len, callback)
    }

    fn unmap(&self, buffer: &mut BufferHandle) -> Result<(), ContractError> {
        let fields = self.fields(|| vec![("buffer", buffer.__backend_id())]);
        self.run(
            "memory.unmap",
            fields,
            |d| d.memory().unmap(buffer),
            |_| Vec::new(),
        )
    }

    fn mapped_range<'a>(
        &'a self,
        buffer: &'a BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<MappedRange<'a>, ContractError> {
        let fields = self.fields(|| view_fields(buffer, offset, len));
        self.run(
            "memory.mapped_range",
            fields,
            |d| d.memory().mapped_range(buffer, offset, len),
            |_| Vec::new(),
        )
    }

    fn mapped_range_mut<'a>(
        &'a self,
        buffer: &'a mut BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<MappedRangeMut<'a>, ContractError> {
        let fields = self.fields(|| view_fields(buffer, offset, len));
        self.run(
            "memory.mapped_range_mut",
            fields,
            |d| d.memory().mapped_range_mut(buffer, offset, len),
            |_| Vec::new(),
        )
    }

    fn free(&self, buffer: BufferHandle) {
        let fields = self.fields(|| vec![("buffer", buffer.__backend_id())]);
        self.inner.memory().free(buffer);
        self.record("memory.free", Ok(()), fields);
    }

    fn destroy(&self, buffer: BufferHandle) {
        let fields = self.fields(|| vec![("buffer", buffer.__backend_id())]);
        self.inner.memory().destroy(buffer);
        self.record("memory.destroy", Ok(()), fields);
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
        let fields = self.fields(|| {
            vec![
                ("encoder", encoder.__backend_id()),
                ("src", src.__backend_id()),
                ("src_offset", src_offset),
                ("dst", dst.__backend_id()),
                ("dst_offset", dst_offset),
                ("bytes", size),
            ]
        });
        self.run(
            "memory.copy_buffer_to_buffer",
            fields,
            |d| {
                d.memory()
                    .copy_buffer_to_buffer(encoder, src, src_offset, dst, dst_offset, size)
            },
            |_| Vec::new(),
        )
    }

    fn clear_buffer(
        &self,
        encoder: &mut CommandEncoder,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            vec![
                ("encoder", encoder.__backend_id()),
                ("buffer", buffer.__backend_id()),
                ("offset", offset),
                ("bytes", size),
            ]
        });
        self.run(
            "memory.clear_buffer",
            fields,
            |d| d.memory().clear_buffer(encoder, buffer, offset, size),
            |_| Vec::new(),
        )
    }

    fn pending_release_count(&self) -> Option<u64> {
        self.inner.memory().pending_release_count()
    }

    fn allocate_placed(&self, desc: &AllocationDescriptor) -> Result<BufferHandle, ContractError> {
        let fields = self.fields(|| {
            vec![
                ("bytes", desc.byte_len()),
                ("usage", u64::from(desc.usage().bits())),
            ]
        });
        self.run(
            "memory.allocate_placed",
            fields,
            |d| {
                self.gate("allocate_placed", MEMORY_PLACEMENT)?;
                d.memory().allocate_placed(desc)
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn is_write_combined(&self, buffer: &BufferHandle) -> Result<bool, ContractError> {
        let fields = self.fields(|| vec![("buffer", buffer.__backend_id())]);
        self.run(
            "memory.is_write_combined",
            fields,
            |d| {
                self.gate("is_write_combined", MEMORY_PLACEMENT)?;
                d.memory().is_write_combined(buffer)
            },
            |_| Vec::new(),
        )
    }

    fn prefetch_buffer(
        &self,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
        to: MemoryLocation,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| range_fields(buffer, offset, size));
        self.run(
            "memory.prefetch_buffer",
            fields,
            |d| {
                self.gate("prefetch_buffer", MEMORY_PLACEMENT)?;
                d.memory().prefetch_buffer(buffer, offset, size, to)
            },
            |_| Vec::new(),
        )
    }

    fn advise_buffer(
        &self,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
        advice: MemoryAdvice,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| range_fields(buffer, offset, size));
        self.run(
            "memory.advise_buffer",
            fields,
            |d| {
                self.gate("advise_buffer", MEMORY_PLACEMENT)?;
                d.memory().advise_buffer(buffer, offset, size, advice)
            },
            |_| Vec::new(),
        )
    }

    fn discard_buffer(
        &self,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| range_fields(buffer, offset, size));
        self.run(
            "memory.discard_buffer",
            fields,
            |d| {
                self.gate("discard_buffer", MEMORY_PLACEMENT)?;
                d.memory().discard_buffer(buffer, offset, size)
            },
            |_| Vec::new(),
        )
    }

    fn discard_and_prefetch_buffer(
        &self,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
        to: MemoryLocation,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| range_fields(buffer, offset, size));
        self.run(
            "memory.discard_and_prefetch_buffer",
            fields,
            |d| {
                self.gate("discard_and_prefetch_buffer", MEMORY_PLACEMENT)?;
                d.memory()
                    .discard_and_prefetch_buffer(buffer, offset, size, to)
            },
            |_| Vec::new(),
        )
    }

    fn create_residency_set(&self) -> Result<ResidencySetHandle, ContractError> {
        let fields = self.fields(Vec::new);
        self.run(
            "memory.create_residency_set",
            fields,
            |d| {
                self.gate("create_residency_set", RESIDENCY_SET)?;
                d.memory().create_residency_set()
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn residency_set_add(
        &self,
        set: &ResidencySetHandle,
        buffer: &BufferHandle,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            vec![
                ("set", set.__backend_id()),
                ("buffer", buffer.__backend_id()),
            ]
        });
        self.run(
            "memory.residency_set_add",
            fields,
            |d| {
                self.gate("residency_set_add", RESIDENCY_SET)?;
                d.memory().residency_set_add(set, buffer)
            },
            |_| Vec::new(),
        )
    }

    fn residency_set_remove(
        &self,
        set: &ResidencySetHandle,
        buffer: &BufferHandle,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            vec![
                ("set", set.__backend_id()),
                ("buffer", buffer.__backend_id()),
            ]
        });
        self.run(
            "memory.residency_set_remove",
            fields,
            |d| {
                self.gate("residency_set_remove", RESIDENCY_SET)?;
                d.memory().residency_set_remove(set, buffer)
            },
            |_| Vec::new(),
        )
    }

    fn residency_set_commit(&self, set: &ResidencySetHandle) -> Result<(), ContractError> {
        let fields = self.fields(|| vec![("set", set.__backend_id())]);
        self.run(
            "memory.residency_set_commit",
            fields,
            |d| {
                self.gate("residency_set_commit", RESIDENCY_SET)?;
                d.memory().residency_set_commit(set)
            },
            |_| Vec::new(),
        )
    }

    fn release_residency_set(&self, set: ResidencySetHandle) {
        let fields = self.fields(|| vec![("set", set.__backend_id())]);
        self.inner.memory().release_residency_set(set);
        self.record("memory.release_residency_set", Ok(()), fields);
    }

    fn set_residency_priority(
        &self,
        buffer: &BufferHandle,
        priority: ResidencyPriority,
    ) -> Result<(), ContractError> {
        let fields = self.fields(|| {
            vec![
                ("buffer", buffer.__backend_id()),
                ("priority_bits", u64::from(priority.value().to_bits())),
            ]
        });
        self.run(
            "memory.set_residency_priority",
            fields,
            |d| {
                self.gate("set_residency_priority", RESIDENCY_PRIORITY)?;
                d.memory().set_residency_priority(buffer, priority)
            },
            |_| Vec::new(),
        )
    }

    fn set_residency_limit(&self, byte_len: Option<u64>) -> Result<(), ContractError> {
        let fields = self.fields(|| byte_len.map(|bytes| ("bytes", bytes)).into_iter().collect());
        self.run(
            "memory.set_residency_limit",
            fields,
            |d| {
                self.gate("set_residency_limit", RESIDENCY_LIMIT)?;
                d.memory().set_residency_limit(byte_len)
            },
            |_| Vec::new(),
        )
    }

    fn memory_report(&self) -> MemoryReport {
        self.inner.memory().memory_report()
    }

    fn reset_peak_memory(&self) {
        self.inner.memory().reset_peak_memory();
    }

    fn set_memory_limit(&self, limit: Option<u64>) -> Result<(), ContractError> {
        let fields = self.fields(|| limit.map(|bytes| ("bytes", bytes)).into_iter().collect());
        self.run(
            "memory.set_memory_limit",
            fields,
            |d| d.memory().set_memory_limit(limit),
            |()| Vec::new(),
        )
    }

    fn release_cached_memory(&self) -> Result<u64, ContractError> {
        self.run(
            "memory.release_cached_memory",
            self.fields(Vec::new),
            |d| d.memory().release_cached_memory(),
            |bytes| vec![("bytes", *bytes)],
        )
    }

    fn take_memory_events(&self) -> Result<MemoryEvents, ContractError> {
        self.run(
            "memory.take_memory_events",
            self.fields(Vec::new),
            |d| d.memory().take_memory_events(),
            |events| vec![("events", events.events().len() as u64)],
        )
    }

    fn create_heap(&self, desc: &HeapDescriptor) -> Result<HeapHandle, ContractError> {
        let fields = self.fields(|| {
            vec![
                ("bytes", desc.byte_len()),
                ("usage", u64::from(desc.usage().bits())),
            ]
        });
        self.run(
            "memory.create_heap",
            fields,
            |d| {
                self.gate("create_heap", MEMORY_HEAP)?;
                self.gate_usage("create_heap", desc.usage())?;
                d.memory().create_heap(desc)
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn place_buffer(
        &self,
        heap: &HeapHandle,
        offset: u64,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        let fields = self.fields(|| {
            vec![
                ("heap", heap.__backend_id()),
                ("offset", offset),
                ("bytes", byte_len),
                ("usage", u64::from(usage.bits())),
            ]
        });
        self.run(
            "memory.place_buffer",
            fields,
            |d| {
                self.gate("place_buffer", MEMORY_HEAP)?;
                self.gate_usage("place_buffer", usage)?;
                d.memory().place_buffer(heap, offset, byte_len, usage)
            },
            |v| vec![("id", v.__backend_id())],
        )
    }

    fn release_heap(&self, heap: HeapHandle) {
        let fields = self.fields(|| vec![("heap", heap.__backend_id())]);
        self.inner.memory().release_heap(heap);
        self.record("memory.release_heap", Ok(()), fields);
    }

    fn heap_max_available(&self, heap: &HeapHandle, alignment: u64) -> Result<u64, ContractError> {
        let fields = self.fields(|| vec![("heap", heap.__backend_id()), ("alignment", alignment)]);
        self.run(
            "memory.heap_max_available",
            fields,
            |d| {
                self.gate("heap_max_available", MEMORY_HEAP)?;
                d.memory().heap_max_available(heap, alignment)
            },
            |v| vec![("bytes", *v)],
        )
    }

    fn heap_purgeable_state(&self, heap: &HeapHandle) -> Result<PurgeableState, ContractError> {
        let fields = self.fields(|| vec![("heap", heap.__backend_id())]);
        self.run(
            "memory.heap_purgeable_state",
            fields,
            |d| {
                self.gate("heap_purgeable_state", MEMORY_HEAP)?;
                d.memory().heap_purgeable_state(heap)
            },
            |_| Vec::new(),
        )
    }

    fn buffer_requirements(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferRequirements, ContractError> {
        let fields = self.fields(|| vec![("bytes", byte_len), ("usage", u64::from(usage.bits()))]);
        self.run(
            "memory.buffer_requirements",
            fields,
            |d| {
                self.gate("buffer_requirements", MEMORY_HEAP)?;
                d.memory().buffer_requirements(byte_len, usage)
            },
            |v| vec![("size", v.size()), ("alignment", v.alignment())],
        )
    }

    fn dedicated_requirement(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<DedicatedRequirement, ContractError> {
        let fields = self.fields(|| vec![("bytes", byte_len), ("usage", u64::from(usage.bits()))]);
        self.run(
            "memory.dedicated_requirement",
            fields,
            |d| {
                self.gate("dedicated_requirement", MEMORY_HEAP)?;
                d.memory().dedicated_requirement(byte_len, usage)
            },
            |_| Vec::new(),
        )
    }
}

/// 包みを通した列。`added` が `None` なら中の device の既定の列。
///
/// 旗・記録・範囲は写さず、包みを借りて読む（`__backend_with_flags` が旗を後から置き換える）。
struct ScopedQueue<'a> {
    device: &'a ScopedDevice,
    added: Option<Box<dyn CommandQueue + 'a>>,
}

impl<'a> ScopedQueue<'a> {
    /// 中の列。
    fn target(&self) -> &dyn CommandQueue {
        match &self.added {
            Some(queue) => &**queue,
            None => self.device.inner.queue(),
        }
    }

    /// `ScopedDevice::run` を、中の列への呼び出しに使う。
    fn run<T>(
        &self,
        name: &'static str,
        fields: Option<Fields>,
        op: impl FnOnce(&dyn CommandQueue) -> Result<T, ContractError>,
        output: impl FnOnce(&T) -> Fields,
    ) -> Result<T, ContractError> {
        self.device.run(name, fields, |_| op(self.target()), output)
    }
}

impl CommandQueue for ScopedQueue<'_> {
    fn create_encoder(&self) -> CommandEncoder {
        let encoder = self.target().create_encoder();
        let fields = self.device.fields(|| vec![("id", encoder.__backend_id())]);
        self.device.record("queue.create_encoder", Ok(()), fields);
        encoder
    }

    fn submit(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        let fields = self
            .device
            .fields(|| submit_fields(std::slice::from_ref(&commands), wait));
        self.run(
            "queue.submit",
            fields,
            |queue| queue.submit(commands, wait),
            |v| vec![("sequence", v.sequence)],
        )
    }

    fn submit_many(
        &self,
        commands: Vec<CommandEncoder>,
        after: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        let fields = self.device.fields(|| {
            let mut fields = submit_fields(&commands, wait);
            fields.extend(after.iter().map(|t| ("after", t.sequence)));
            fields
        });
        self.run(
            "queue.submit_many",
            fields,
            |queue| queue.submit_many(commands, after, wait),
            |v| vec![("sequence", v.sequence)],
        )
    }

    fn submit_with_residency_sets(
        &self,
        commands: Vec<CommandEncoder>,
        after: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
        residency_sets: &[&ResidencySetHandle],
    ) -> Result<SubmitToken, ContractError> {
        let fields = self.device.fields(|| {
            let mut fields = submit_fields(&commands, wait);
            fields.extend(after.iter().map(|t| ("after", t.sequence)));
            fields.extend(residency_sets.iter().map(|s| ("set", s.__backend_id())));
            fields
        });
        self.run(
            "queue.submit_with_residency_sets",
            fields,
            |queue| {
                if !residency_sets.is_empty() {
                    self.device
                        .gate("submit_with_residency_sets", RESIDENCY_SET)?;
                }
                queue.submit_with_residency_sets(commands, after, wait, residency_sets)
            },
            |v| vec![("sequence", v.sequence)],
        )
    }

    fn poll(&self, token: SubmitToken) -> CompletionState {
        self.device.inner.errors().deliver_pending();
        let state = self.target().poll(token);
        self.device.inner.errors().deliver_reports();
        state
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState) + Send>) {
        self.target().on_complete(token, callback)
    }

    #[cfg(target_arch = "wasm32")]
    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState)>) {
        self.target().on_complete(token, callback)
    }

    #[cfg(feature = "native-blocking-wait")]
    fn wait_blocking(
        &self,
        token: SubmitToken,
        timeout: Option<std::time::Duration>,
    ) -> Result<(), ContractError> {
        let fields = self.device.fields(|| vec![("sequence", token.sequence)]);
        self.run(
            "queue.wait_blocking",
            fields,
            |queue| queue.wait_blocking(token, timeout),
            |_| Vec::new(),
        )
    }

    fn poll_ex(&self, token: SubmitToken) -> CompletionStateEx {
        self.device.inner.errors().deliver_pending();
        let state = self.target().poll_ex(token);
        self.device.inner.errors().deliver_reports();
        state
    }

    fn submit_ex(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
        retry: RetryPolicy,
    ) -> Result<SubmitToken, ContractError> {
        let fields = self
            .device
            .fields(|| submit_fields(std::slice::from_ref(&commands), wait));
        self.run(
            "queue.submit_ex",
            fields,
            |queue| queue.submit_ex(commands, wait, retry),
            |v| vec![("sequence", v.sequence)],
        )
    }

    #[cfg(feature = "ext-interop")]
    fn submit_exportable(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
        exportable: bool,
    ) -> Result<SubmitToken, ContractError> {
        let fields = self.device.fields(|| {
            let mut fields = submit_fields(std::slice::from_ref(&commands), wait);
            fields.push(("exportable", u64::from(exportable)));
            fields
        });
        self.run(
            "queue.submit_exportable",
            fields,
            |queue| {
                if exportable {
                    self.device.gate("submit_exportable", EXTERNAL_INTEROP)?;
                }
                queue.submit_exportable(commands, wait, exportable)
            },
            |v| vec![("sequence", v.sequence)],
        )
    }

    fn gpu_timing(&self, token: SubmitToken) -> GpuTiming {
        self.target().gpu_timing(token)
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
        let fields = self.device.fields(|| {
            let mut fields = dispatch_fields(encoder, pipeline, bindings, dispatch_dims);
            fields.extend(group_fields(
                consts,
                threads_per_threadgroup,
                threadgroup_memory,
            ));
            fields
        });
        self.run(
            "queue.dispatch_ex",
            fields,
            |queue| {
                queue.dispatch_ex(
                    encoder,
                    pipeline,
                    bindings,
                    consts,
                    dispatch_dims,
                    threads_per_threadgroup,
                    threadgroup_memory,
                )
            },
            |_| Vec::new(),
        )
    }

    fn dispatch(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        dispatch_dims: [u32; 3],
    ) -> Result<(), ContractError> {
        let fields = self
            .device
            .fields(|| dispatch_fields(encoder, pipeline, bindings, dispatch_dims));
        self.run(
            "queue.dispatch",
            fields,
            |queue| queue.dispatch(encoder, pipeline, bindings, dispatch_dims),
            |_| Vec::new(),
        )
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
        let fields = self.device.fields(|| {
            let mut fields = vec![
                ("encoder", encoder.__backend_id()),
                ("pipeline", pipeline.__backend_id()),
                ("indirect", indirect.__backend_id()),
                ("indirect_offset", indirect_offset),
            ];
            fields.extend(binding_fields(bindings));
            fields.extend(group_fields(
                consts,
                threads_per_threadgroup,
                threadgroup_memory,
            ));
            fields
        });
        self.run(
            "queue.dispatch_indirect_ex",
            fields,
            |queue| {
                queue.dispatch_indirect_ex(
                    encoder,
                    pipeline,
                    bindings,
                    consts,
                    indirect,
                    indirect_offset,
                    threads_per_threadgroup,
                    threadgroup_memory,
                )
            },
            |_| Vec::new(),
        )
    }

    fn set_encoder_label(
        &self,
        encoder: &mut CommandEncoder,
        label: &str,
    ) -> Result<(), ContractError> {
        // 記録には名前の中身を書かない。
        let fields = self
            .device
            .fields(|| vec![("encoder", encoder.__backend_id())]);
        self.run(
            "queue.set_encoder_label",
            fields,
            |queue| queue.set_encoder_label(encoder, label),
            |_| Vec::new(),
        )
    }

    fn begin_capture(
        &self,
        destination: &CaptureDestination,
    ) -> Result<CaptureRegion, ContractError> {
        // 記録には出力先を書かない。
        let fields = self.device.fields(Vec::new);
        self.run(
            "queue.begin_capture",
            fields,
            |queue| {
                self.device.gate("begin_capture", CAPTURE_REGION)?;
                queue.begin_capture(destination)
            },
            |_| Vec::new(),
        )
    }

    fn max_buffer_bytes(&self) -> u64 {
        self.target().max_buffer_bytes()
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
        let fields = self.device.fields(|| {
            let mut fields = dispatch_fields(encoder, pipeline, bindings, dispatch_dims);
            fields.extend(group_fields(
                consts,
                threads_per_threadgroup,
                threadgroup_memory,
            ));
            fields.push(("declared", declared.len() as u64));
            fields
        });
        self.run(
            "queue.dispatch_checked",
            fields,
            |queue| {
                queue.dispatch_checked(
                    encoder,
                    pipeline,
                    bindings,
                    consts,
                    declared,
                    dispatch_dims,
                    threads_per_threadgroup,
                    threadgroup_memory,
                )
            },
            |_| Vec::new(),
        )
    }

    fn check_bindings<'a>(
        &self,
        pipeline: &'a PipelineHandle,
        bindings: &'a [Binding<'a>],
        consts: &'a [ConstantBinding<'a>],
        declared: &[OperandSpec<'_>],
    ) -> Result<CheckedBindings<'a>, ContractError> {
        let fields = self.device.fields(|| {
            let mut fields = vec![("pipeline", pipeline.__backend_id())];
            fields.extend(binding_fields(bindings));
            fields.extend([
                ("constants", consts.len() as u64),
                ("declared", declared.len() as u64),
            ]);
            fields
        });
        self.run(
            "queue.check_bindings",
            fields,
            |queue| queue.check_bindings(pipeline, bindings, consts, declared),
            |_| Vec::new(),
        )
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
        let fields = self.device.fields(|| {
            let mut fields = dispatch_fields(encoder, pipeline, bindings, threads_per_grid);
            fields.extend(group_fields(
                consts,
                threads_per_threadgroup,
                threadgroup_memory,
            ));
            fields
        });
        self.run(
            "queue.dispatch_threads_ex",
            fields,
            |queue| {
                self.device.gate("dispatch_threads_ex", DISPATCH_THREADS)?;
                queue.dispatch_threads_ex(
                    encoder,
                    pipeline,
                    bindings,
                    consts,
                    threads_per_grid,
                    threads_per_threadgroup,
                    threadgroup_memory,
                )
            },
            |_| Vec::new(),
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
        let fields = self.device.fields(|| {
            let mut fields = dispatch_fields(
                encoder,
                checked.pipeline(),
                checked.bindings(),
                dispatch_dims,
            );
            fields.extend(group_fields(
                checked.constants(),
                threads_per_threadgroup,
                threadgroup_memory,
            ));
            fields
        });
        self.run(
            "queue.dispatch_prechecked",
            fields,
            |queue| {
                queue.dispatch_prechecked(
                    encoder,
                    checked,
                    dispatch_dims,
                    threads_per_threadgroup,
                    threadgroup_memory,
                )
            },
            |_| Vec::new(),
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
        let fields = self.device.fields(|| {
            let mut fields = dispatch_fields(encoder, pipeline, bindings, dispatch_dims);
            fields.extend(group_fields(
                consts,
                threads_per_threadgroup,
                threadgroup_memory,
            ));
            fields.extend(attribute_fields(attributes));
            fields
        });
        self.run(
            "queue.dispatch_with_attributes",
            fields,
            |queue| {
                for kind in attributes.kinds().iter() {
                    if let Some(feature) = launch_attribute_feature(kind) {
                        self.device.gate("dispatch_with_attributes", feature)?;
                    }
                }
                queue.dispatch_with_attributes(
                    encoder,
                    pipeline,
                    bindings,
                    consts,
                    dispatch_dims,
                    threads_per_threadgroup,
                    threadgroup_memory,
                    attributes,
                )
            },
            |_| Vec::new(),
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
        let fields = self.device.fields(|| {
            let mut fields = dispatch_fields(encoder, pipeline, bindings, dispatch_dims);
            fields.extend(group_fields(
                consts,
                threads_per_threadgroup,
                threadgroup_memory,
            ));
            fields.extend(option_fields(options));
            fields
        });
        self.run(
            "queue.dispatch_with_options",
            fields,
            |queue| {
                queue.dispatch_with_options(
                    encoder,
                    pipeline,
                    bindings,
                    consts,
                    dispatch_dims,
                    threads_per_threadgroup,
                    threadgroup_memory,
                    options,
                )
            },
            |_| Vec::new(),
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
        let fields = self.device.fields(|| {
            let mut fields = dispatch_fields(encoder, pipeline, bindings, dispatch_dims);
            fields.extend(group_fields(
                consts,
                threads_per_threadgroup,
                threadgroup_memory,
            ));
            fields.push(("declared", declared.len() as u64));
            fields.extend(option_fields(options));
            fields
        });
        self.run(
            "queue.dispatch_checked_with_options",
            fields,
            |queue| {
                queue.dispatch_checked_with_options(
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
            },
            |_| Vec::new(),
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
        let fields = self.device.fields(|| {
            let mut fields = dispatch_fields(
                encoder,
                checked.pipeline(),
                checked.bindings(),
                dispatch_dims,
            );
            fields.extend(group_fields(
                checked.constants(),
                threads_per_threadgroup,
                threadgroup_memory,
            ));
            fields.extend(option_fields(options));
            fields
        });
        self.run(
            "queue.dispatch_prechecked_with_options",
            fields,
            |queue| {
                queue.dispatch_prechecked_with_options(
                    encoder,
                    checked,
                    dispatch_dims,
                    threads_per_threadgroup,
                    threadgroup_memory,
                    options,
                )
            },
            |_| Vec::new(),
        )
    }
}

impl CommandQueue for ScopedDevice {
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
        residency_sets: &[&ResidencySetHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.default_queue()
            .submit_with_residency_sets(commands, after, wait, residency_sets)
    }

    fn poll(&self, token: SubmitToken) -> CompletionState {
        self.default_queue().poll(token)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState) + Send>) {
        self.default_queue().on_complete(token, callback)
    }

    #[cfg(target_arch = "wasm32")]
    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState)>) {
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

    fn poll_ex(&self, token: SubmitToken) -> CompletionStateEx {
        self.default_queue().poll_ex(token)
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

    fn gpu_timing(&self, token: SubmitToken) -> GpuTiming {
        self.default_queue().gpu_timing(token)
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

    fn set_encoder_label(
        &self,
        encoder: &mut CommandEncoder,
        label: &str,
    ) -> Result<(), ContractError> {
        self.default_queue().set_encoder_label(encoder, label)
    }

    fn begin_capture(
        &self,
        destination: &CaptureDestination,
    ) -> Result<CaptureRegion, ContractError> {
        self.default_queue().begin_capture(destination)
    }

    fn max_buffer_bytes(&self) -> u64 {
        self.default_queue().max_buffer_bytes()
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
}

impl Device for ScopedDevice {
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

    fn lost_notify(&self) -> Option<&dyn crate::device_lost::DeviceLostNotify> {
        self.inner.lost_notify()
    }

    fn feature_level_support(&self, level: FeatureLevel) -> FeatureLevelSupport {
        self.inner.feature_level_support(level)
    }

    fn accepted_pipeline_inputs(&self) -> PipelineInputKinds {
        self.gate_input_kinds(self.inner.accepted_pipeline_inputs())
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
        let added = self.run(
            "device.create_queue",
            self.fields(Vec::new),
            |d| {
                // WebGPU の queue は 1 つなので、厳しい旗の下では中の device を呼ぶ前に断る。
                self.gate("create_queue", MULTI_QUEUE)?;
                d.create_queue(descriptor)
            },
            |_| Vec::new(),
        )?;
        Ok(Box::new(ScopedQueue {
            device: self,
            added: Some(added),
        }))
    }

    fn poll_device(&self) -> CompletionStateEx {
        self.inner.errors().deliver_pending();
        let state = self.inner.poll_device();
        self.inner.errors().deliver_reports();
        state
    }

    #[cfg(feature = "native-blocking-wait")]
    fn wait_device(&self, timeout: Option<std::time::Duration>) -> Result<(), ContractError> {
        let fields = self.fields(Vec::new);
        self.run(
            "device.wait_device",
            fields,
            |d| d.wait_device(timeout),
            |_| Vec::new(),
        )
    }

    fn start_capture(
        &self,
        destination: &CaptureDestination,
    ) -> Result<DeviceCapture, ContractError> {
        // 記録には出力先を書かない。
        let fields = self.fields(Vec::new);
        self.run(
            "device.start_capture",
            fields,
            |d| {
                self.gate("start_capture", CAPTURE_DEVICE)?;
                d.start_capture(destination)
            },
            |_| Vec::new(),
        )
    }

    fn registry_entry_id(&self) -> Result<RegistryEntryId, ContractError> {
        // 記録には値を書かない。
        self.run(
            "device.registry_entry_id",
            self.fields(Vec::new),
            |d| d.registry_entry_id(),
            |_| Vec::new(),
        )
    }

    fn fingerprint(&self) -> Result<DeviceFingerprint, ContractError> {
        // 記録には値を書かない。
        self.run(
            "device.fingerprint",
            self.fields(Vec::new),
            |d| d.fingerprint(),
            |_| Vec::new(),
        )
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        self.inner.diagnostics()
    }

    fn errors(&self) -> &ErrorRouter {
        self.inner.errors()
    }

    fn internal_counters(&self) -> crate::allocator_report::InternalCounters {
        self.inner.internal_counters()
    }

    fn allocator_report(&self) -> crate::allocator_report::AllocatorReport {
        self.inner.allocator_report()
    }

    fn compute(&self) -> Option<&dyn crate::execution::ComputeOps> {
        self.inner
            .compute()
            .map(|_| self as &dyn crate::execution::ComputeOps)
    }

    #[cfg(feature = "graphics")]
    fn graphics(&self) -> Option<&dyn crate::graphics::GraphicsOps> {
        self.inner
            .graphics()
            .map(|_| self as &dyn crate::graphics::GraphicsOps)
    }

    #[cfg(feature = "ext-interop")]
    fn external_interop(&self) -> Option<&dyn crate::interop::ExternalInterop> {
        self.gate("external_interop", EXTERNAL_INTEROP).ok()?;
        self.inner
            .external_interop()
            .map(|_| self as &dyn crate::interop::ExternalInterop)
    }

    #[cfg(feature = "ext-interop")]
    fn physical_gpu_id(&self) -> Option<crate::interop::PhysicalGpuId> {
        self.inner.physical_gpu_id()
    }

    #[cfg(feature = "fault-injection")]
    fn fault_hooks(&self) -> Option<&dyn crate::fault::FaultHooks> {
        self.inner.fault_hooks()
    }

    fn textures(&self) -> Option<&dyn crate::texture::TextureOps> {
        self.inner
            .textures()
            .map(|_| self as &dyn crate::texture::TextureOps)
    }

    fn complex(&self) -> Option<&dyn crate::complex::ComplexOps> {
        self.inner
            .complex()
            .map(|_| self as &dyn crate::complex::ComplexOps)
    }

    fn query_sets(&self) -> Option<&dyn crate::query_set::QuerySetOps> {
        self.inner
            .query_sets()
            .map(|_| self as &dyn crate::query_set::QuerySetOps)
    }

    fn pipeline_caches(&self) -> Option<&dyn crate::pipeline_cache::PipelineCacheOps> {
        self.inner
            .pipeline_caches()
            .map(|_| self as &dyn crate::pipeline_cache::PipelineCacheOps)
    }

    fn bindings(&self) -> Option<&dyn crate::binding::BindingOps> {
        self.inner
            .bindings()
            .map(|_| self as &dyn crate::binding::BindingOps)
    }

    fn matrices(&self) -> Option<&dyn crate::matrix::MatrixOps> {
        self.inner
            .matrices()
            .map(|_| self as &dyn crate::matrix::MatrixOps)
    }

    fn diagnostic_messages(
        &self,
    ) -> Option<&dyn crate::diagnostic_message::DiagnosticMessageNotify> {
        self.inner.diagnostic_messages()
    }

    fn dropped_logs(&self) -> Option<&dyn crate::diagnostic_message::DroppedLogReport> {
        self.inner.dropped_logs()
    }

    #[cfg(feature = "native-blocking-wait")]
    fn native_kernels(&self) -> Option<&dyn crate::native_kernel::NativeKernelOps> {
        self.inner
            .native_kernels()
            .map(|_| self as &dyn crate::native_kernel::NativeKernelOps)
    }

    #[cfg(feature = "artifact-inspection")]
    fn artifact_hooks(&self) -> Option<&dyn crate::artifact::ArtifactHooks> {
        self.inner.artifact_hooks()
    }

    /// 記録の無い包みは中の値を返す（2 重に包んでも状態を失わない）。
    fn trace_status(&self) -> TraceStatus {
        match &self.trace {
            Some(trace) => trace
                .write_error()
                .map_or(TraceStatus::Recording, TraceStatus::Stopped),
            None => self.inner.trace_status(),
        }
    }

    fn destroy(self: Box<Self>) {
        let Self { inner, trace, .. } = *self;
        inner.destroy();
        if let Some(trace) = trace {
            trace.__backend_record("device.destroy", Ok(()), &[]);
        }
    }
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use super::*;
    use crate::device::{DeviceRequest, Profile};
    use crate::device_trace::unwritable_recording;
    use crate::stub_device::StubDevice;

    fn stub() -> Box<dyn Device> {
        Box::new(StubDevice::new(DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::Shared,
        }))
    }

    // TASK-1423 のポインタ
    #[test]
    fn a_stopped_recording_does_not_change_the_results() {
        let device = __backend_scoped_with_trace(stub(), Some(unwritable_recording()));
        assert_eq!(device.trace_status(), TraceStatus::Recording);

        let memory = device.memory();
        let buffer = memory
            .allocate(8, BufferUsage::STORAGE)
            .expect("the first allocation");
        let stopped = device.trace_status();
        assert!(matches!(stopped, TraceStatus::Stopped(_)), "{stopped:?}");

        assert_eq!(memory.upload(&buffer, 0, &[1; 8]), Ok(()));
        assert!(memory.allocate(8, BufferUsage::STORAGE).is_ok());
        let unrecorded = __backend_scoped(stub());
        let failures = |memory: &dyn MemoryOps| {
            let buffer = memory.allocate(8, BufferUsage::STORAGE).expect("allocate");
            [
                memory.allocate(u64::MAX, BufferUsage::STORAGE).err(),
                memory.upload(&buffer, 4, &[1; 8]).err(),
            ]
        };
        let want = failures(unrecorded.memory());
        assert!(want.iter().all(Option::is_some), "{want:?}");
        assert_eq!(failures(memory), want);
        assert_eq!(device.trace_status(), stopped);
    }

    #[test]
    fn fields_are_not_built_without_a_recording() {
        let device = ScopedDevice {
            inner: Box::new(StubDevice::new(DeviceRequest {
                backend: BackendKind::Vulkan,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::Shared,
            })),
            trace: None,
            flags: InstanceFlags::empty(),
        };
        assert!(device.fields(|| panic!("fields were built")).is_none());
    }
}
