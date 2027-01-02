//! device を包む検証の層の型（TASK-1563 のポインタ）。feature `api-validation` の裏。
//!
//! 呼び手が明示に包んだときだけ働く。`Capabilities` と `Device` の method は中の device の同じ method へ渡す。
//! `memory()`・`queue()` は層自身を返し、`query_sets()`・`external_interop()`・`graphics()` は中が `Some` のとき層自身を返す。
//! この 5 つの口の操作は、確保の時に申告された用途と操作の役割が食い違えば、
//! 中を呼ばずに `ContractError::ValidationFailed` を返す。
//! 層が用途を知らない handle（包む前に作った物など）は照らさず中へ渡す。
//! 層は安全の検査の代わりにならない。中の device の常時の検査はそのまま働く。

use crate::adapter::{FeatureLevel, FeatureLevelSupport};
use crate::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, KeyList, LimitsTable,
};
use crate::capability_entries::CapabilityEntries;
use crate::compute_extension::SyncCombination;
use crate::cuda_tile::TileEntry;
use crate::device::{Device, DeviceDiagnostics, DeviceOwnership, RegistryEntryId, TraceStatus};
use crate::device_fingerprint::DeviceFingerprint;
use crate::error::CompletionStateEx;
use crate::error::ContractError;
use crate::error_scope::{ErrorFilter, ErrorRouter};
use crate::instance_flags::InstanceFlags;
use crate::limit_value::LimitValueQuery;
use crate::memory::{BufferHandle, BufferUsage, MemoryOps, UsageRole, validate_usage_for_role};
use crate::pipeline_input_kind::PipelineInputKinds;
use crate::texture_format::TextureFormat;
use crate::texture_format_features::TextureFormatFeatures;
use crate::value_key::ValueKey;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

/// 中の device を持つ検証の層。`Drop` は実装しない（`into_inner`・`destroy` で欄を取り出すため）。
///
/// 外から構造体式では作れない。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::device::Device;
/// use fandhe_silicon_core::validation_layer::ValidationLayer;
///
/// fn build(b: Box<dyn Device>, other: ValidationLayer) -> ValidationLayer {
///     ValidationLayer { inner: b, ..other }
/// }
/// ```
pub struct ValidationLayer {
    inner: Box<dyn Device>,
    /// 確保の時に申告された用途。鍵は handle の（device の識別子・世代・識別子）。
    usages: RefCell<HashMap<UsageKey, BufferUsage>>,
    /// 包んだ時に読んだ中の device の世代。
    generation_at_wrap: u64,
    /// 中の device のロストを見たら立て、戻さない。
    lost_seen: Cell<bool>,
}

/// 用途の表の鍵。
type UsageKey = (u64, u64, u64);

mod ops;

#[cfg(feature = "graphics")]
mod graphics;

impl ValidationLayer {
    /// 中の device の既定の列を、層を通して呼ぶ値。
    fn default_queue(&self) -> ops::ValidationQueue<'_> {
        ops::ValidationQueue {
            layer: self,
            added: None,
        }
    }

    /// `inner` を包む。
    ///
    /// ```
    /// use fandhe_silicon_core::device::Device;
    /// use fandhe_silicon_core::validation_layer::ValidationLayer;
    ///
    /// fn wrap_and_unwrap(device: Box<dyn Device>) -> Box<dyn Device> {
    ///     let layer = ValidationLayer::new(device);
    ///     let _inside: &dyn Device = layer.inner();
    ///     layer.into_inner()
    /// }
    /// ```
    #[must_use]
    pub fn new(inner: Box<dyn Device>) -> Self {
        let generation_at_wrap = inner.generation();
        Self {
            inner,
            usages: RefCell::default(),
            generation_at_wrap,
            lost_seen: Cell::new(false),
        }
    }

    /// 包みを外して中の device を返す。
    #[must_use]
    pub fn into_inner(self) -> Box<dyn Device> {
        let Self { inner, .. } = self;
        inner
    }

    /// 中の device を借りる。
    #[must_use]
    pub fn inner(&self) -> &dyn Device {
        &*self.inner
    }

    /// handle の用途の表の鍵。
    fn key(buffer: &BufferHandle) -> UsageKey {
        (
            buffer.__backend_device_id(),
            buffer.__backend_generation(),
            buffer.__backend_id(),
        )
    }

    /// 検査を飛ばして中へ渡す状態か。中の世代が包んだ時と違うか、ロストを見ている。
    fn skip_checks(&self) -> bool {
        self.lost_seen.get() || self.inner.generation() != self.generation_at_wrap
    }

    /// `items` を並びの順に照らし、最初に食い違った 1 件で `ValidationFailed` を返す。表に無い handle は飛ばす。
    fn check<'a>(
        &self,
        op: &'static str,
        items: impl IntoIterator<Item = (&'a BufferHandle, UsageRole)>,
    ) -> Result<(), ContractError> {
        for (buffer, role) in items {
            let declared = self.usages.borrow().get(&Self::key(buffer)).copied();
            let Some(declared) = declared else { continue };
            if let Err(e) = validate_usage_for_role(declared, role) {
                let message = match e {
                    ContractError::InvalidArgument(m) => m,
                    other => other.to_string(),
                };
                return Err(ContractError::ValidationFailed(format!("{op}: {message}")));
            }
        }
        Ok(())
    }

    /// 層が作った `Err` の複製を、呼んだスレッドの開いた範囲へ 1 回写して返す。
    fn layer_error(&self, error: ContractError) -> ContractError {
        self.inner
            .errors()
            .record_returned(ErrorFilter::of(&error), &error);
        error
    }

    /// 中の口が無くなったときの `Unsupported`。範囲へ写してから返す。
    fn missing(&self, op: &'static str) -> ContractError {
        self.layer_error(ContractError::Unsupported {
            op,
            backend: self.inner.backend(),
        })
    }

    /// 中を 1 回呼ぶ。`DeviceLost` の世代が呼んだ後の中の世代と同じなら、ロストを覚える。値はそのまま返す。
    fn call<'d, T>(
        &'d self,
        f: impl FnOnce(&'d dyn Device) -> Result<T, ContractError>,
    ) -> Result<T, ContractError> {
        let result = f(&*self.inner);
        if let Err(ContractError::DeviceLost { generation }) = &result
            && *generation == self.inner.generation()
        {
            self.lost_seen.set(true);
        }
        result
    }

    /// 描画の口が無くなったときに返す、拒否つきの記録先。device の識別子は 0 にする。
    #[cfg(feature = "graphics")]
    fn missing_encoder(&self, op: &'static str) -> crate::graphics::RenderEncoder {
        crate::graphics::RenderEncoder::__backend_new_rejected(
            self.inner.generation(),
            0,
            0,
            self.missing(op),
        )
    }

    /// 用途を照らしてから中を呼ぶ。食い違えば中を呼ばない。
    fn checked<'a, 'd, T>(
        &'d self,
        op: &'static str,
        items: impl IntoIterator<Item = (&'a BufferHandle, UsageRole)>,
        f: impl FnOnce(&'d dyn Device) -> Result<T, ContractError>,
    ) -> Result<T, ContractError> {
        if !self.skip_checks()
            && let Err(e) = self.check(op, items)
        {
            return Err(self.layer_error(e));
        }
        self.call(f)
    }
}

impl Capabilities for ValidationLayer {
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

impl Device for ValidationLayer {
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
        self.inner.accepted_pipeline_inputs()
    }

    fn wgsl_language_features(&self) -> &'static [&'static str] {
        self.inner.wgsl_language_features()
    }

    fn memory(&self) -> &dyn MemoryOps {
        self
    }

    fn queue(&self) -> &dyn crate::execution::CommandQueue {
        self
    }

    fn create_queue(
        &self,
        descriptor: &crate::execution::QueueDescriptor,
    ) -> Result<Box<dyn crate::execution::CommandQueue + '_>, ContractError> {
        let added = self.call(|_| self.inner.create_queue(descriptor))?;
        Ok(Box::new(ops::ValidationQueue {
            layer: self,
            added: Some(added),
        }))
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
        self.inner.compute()
    }

    #[cfg(feature = "graphics")]
    fn graphics(&self) -> Option<&dyn crate::graphics::GraphicsOps> {
        self.inner
            .graphics()
            .map(|_| self as &dyn crate::graphics::GraphicsOps)
    }

    #[cfg(feature = "ext-interop")]
    fn external_interop(&self) -> Option<&dyn crate::interop::ExternalInterop> {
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
        self.inner.textures()
    }

    fn bindings(&self) -> Option<&dyn crate::binding::BindingOps> {
        self.inner.bindings()
    }

    fn matrices(&self) -> Option<&dyn crate::matrix::MatrixOps> {
        self.inner.matrices()
    }

    fn query_sets(&self) -> Option<&dyn crate::query_set::QuerySetOps> {
        self.inner
            .query_sets()
            .map(|_| self as &dyn crate::query_set::QuerySetOps)
    }

    fn pipeline_caches(&self) -> Option<&dyn crate::pipeline_cache::PipelineCacheOps> {
        self.inner.pipeline_caches()
    }

    fn complex(&self) -> Option<&dyn crate::complex::ComplexOps> {
        self.inner.complex()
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
        self.inner.native_kernels()
    }

    #[cfg(feature = "artifact-inspection")]
    fn artifact_hooks(&self) -> Option<&dyn crate::artifact::ArtifactHooks> {
        self.inner.artifact_hooks()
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
        destination: &crate::capture::CaptureDestination,
    ) -> Result<crate::capture::DeviceCapture, ContractError> {
        self.inner.start_capture(destination)
    }

    fn registry_entry_id(&self) -> Result<RegistryEntryId, ContractError> {
        self.inner.registry_entry_id()
    }

    fn fingerprint(&self) -> Result<DeviceFingerprint, ContractError> {
        self.inner.fingerprint()
    }

    fn destroy(self: Box<Self>) {
        let Self { inner, .. } = *self;
        inner.destroy();
    }
}
