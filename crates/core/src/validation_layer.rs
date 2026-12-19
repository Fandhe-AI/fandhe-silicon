//! device を包む検証の層の型（TASK-1563 のポインタ）。feature `api-validation` の裏。
//!
//! 呼び手が明示に包んだときだけ働く。この段の層は、`Capabilities` と `Device` の全 method を中の device の同じ method へ渡すだけで、用途の検査はしない。
//! 層は安全の検査の代わりにならない。中の device の常時の検査はそのまま働く。

use crate::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, KeyList, LimitsTable,
};
use crate::capability_entries::CapabilityEntries;
use crate::compute_extension::SyncCombination;
use crate::device::{Device, DeviceDiagnostics, DeviceOwnership};
use crate::error::CompletionStateEx;
#[cfg(feature = "native-blocking-wait")]
use crate::error::ContractError;
use crate::error_scope::ErrorRouter;
use crate::limit_value::LimitValueQuery;
use crate::memory::MemoryOps;
use crate::pipeline_input_kind::PipelineInputKinds;
use crate::texture_format::TextureFormat;
use crate::texture_format_features::TextureFormatFeatures;
use crate::value_key::ValueKey;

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
}

impl ValidationLayer {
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
        Self { inner }
    }

    /// 包みを外して中の device を返す。
    #[must_use]
    pub fn into_inner(self) -> Box<dyn Device> {
        self.inner
    }

    /// 中の device を借りる。
    #[must_use]
    pub fn inner(&self) -> &dyn Device {
        &*self.inner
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

    fn accepted_pipeline_inputs(&self) -> PipelineInputKinds {
        self.inner.accepted_pipeline_inputs()
    }

    fn memory(&self) -> &dyn MemoryOps {
        self.inner.memory()
    }

    fn queue(&self) -> &dyn crate::execution::CommandQueue {
        self.inner.queue()
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        self.inner.diagnostics()
    }

    fn errors(&self) -> &ErrorRouter {
        self.inner.errors()
    }

    fn compute(&self) -> Option<&dyn crate::execution::ComputeOps> {
        self.inner.compute()
    }

    #[cfg(feature = "graphics")]
    fn graphics(&self) -> Option<&dyn crate::graphics::GraphicsOps> {
        self.inner.graphics()
    }

    #[cfg(feature = "ext-interop")]
    fn external_interop(&self) -> Option<&dyn crate::interop::ExternalInterop> {
        self.inner.external_interop()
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

    fn query_sets(&self) -> Option<&dyn crate::query_set::QuerySetOps> {
        self.inner.query_sets()
    }

    #[cfg(feature = "native-blocking-wait")]
    fn native_kernels(&self) -> Option<&dyn crate::native_kernel::NativeKernelOps> {
        self.inner.native_kernels()
    }

    #[cfg(feature = "artifact-inspection")]
    fn artifact_hooks(&self) -> Option<&dyn crate::artifact::ArtifactHooks> {
        self.inner.artifact_hooks()
    }

    fn poll_device(&self) -> CompletionStateEx {
        self.inner.poll_device()
    }

    #[cfg(feature = "native-blocking-wait")]
    fn wait_device(&self, timeout: Option<std::time::Duration>) -> Result<(), ContractError> {
        self.inner.wait_device(timeout)
    }

    fn destroy(self: Box<Self>) {
        let Self { inner } = *self;
        inner.destroy();
    }
}
