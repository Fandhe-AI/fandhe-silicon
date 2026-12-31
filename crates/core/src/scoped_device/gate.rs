//! 旗を持たせた `ScopedDevice` が、WebGPU に無い操作と値を拒む所（TASK-2967 のポインタ）。
//!
//! 操作ごとに機能 ID を 1 つ引き、拒むかは問合せの絞りと同じ `strict_gate` の判定だけで決める。操作の側に別の表は持たない。
//! 呼び出し元は包みの各操作で、中の device を呼ぶ前に照らす。旗が無ければ何も拒まない。
//!
//! `dispatch_threads_ex` と `pipeline_max_threads` は、`thread_dispatch_key` の機能 ID で照らす（TASK-2070 のポインタ）。
//!
//! 常駐の操作は、集合・合計の上限・優先度の 3 つの機能 ID で照らす。集合を付ける投入は、集合の列が空でないときだけ照らす（TASK-1826 のポインタ）。
//!
//! 置き場を指定した確保と、それに続く操作（`MemoryOps` の 6 つ）は、WebGPU に無いので、置き場の機能 ID の 1 つで照らす。
//! どの背後実装も実行しない操作も同じ機能 ID で照らす（`Unified` のバッファは、置き場を指定した確保からしか作れない）（TASK-1814 のポインタ）。
//! 明示のヒープと大きさの問合せの操作（`Result` を返す 6 つ）はヒープの機能 ID で照らし、`create_heap` と `place_buffer` は用途も照らす（TASK-1817 のポインタ）。
//!
//! ここで照らさないもの: mesh の描画 4 つ・`begin_pipeline_statistics_query`・`PipelineStatistics` の query set の作成は、中の device へそのまま渡す（`crates/contract` の背後実装は `Unsupported` を返す）。作成の指定・dispatch の指定の値も中の device へそのまま渡す（どの操作も既定の本体は断る）。`BindingOps` の 3 操作も、記述子の値を中の device へそのまま渡す。描画パイプラインの記述子は、成果物の種類のほかの欄（`cache`・`multiview_mask` など）を中の device へそのまま渡す。`NativeKernelOps::run` が要る機能は、中の device が走らせる前に自分の `query_ex` で照らす。
//! mesh の描画・統計の問合せ・指定を受ける操作のどれかを実行できる背後実装を足すときは、ここに照らしを足す。
//!
//! 列の追加: `create_queue` は鍵 `cap:MULTI_QUEUE` に照らし、旗の下では `Unsupported`。旗の無い device の追加の列の操作は、既定の列と同じ照らしを通る（TASK-326 のポインタ）。

use super::ScopedDevice;
use crate::capability::FeatureId;
use crate::capability_extension_key::EXTERNAL_INTEROP;
use crate::error::ContractError;
use crate::execution::PipelineInput;
use crate::feature_key::{
    FEATURE_EXPERIMENTAL_RAY_QUERY, FEATURE_MAPPABLE_PRIMARY_BUFFERS, FEATURE_PASSTHROUGH_SHADERS,
};
#[cfg(feature = "graphics")]
use crate::graphics::ShaderModuleSource;
use crate::memory::BufferUsage;
use crate::pipeline_input_kind::{PipelineInputKind, PipelineInputKinds};
use crate::strict_gate::is_gated;

/// WebGPU が受けるシェーダーの入力か。
fn is_wgsl(kind: PipelineInputKind) -> bool {
    matches!(
        kind,
        PipelineInputKind::Wgsl | PipelineInputKind::WgslWithOptions
    )
}

/// 対応付けの用途に、WebGPU が併用を認めない用途が付いているか。
///
/// 認めるのは、`MAP_READ` に `UPLOAD`（コピーの先）、`MAP_WRITE` に `DOWNLOAD`（コピーの元）だけ。
fn is_mappable_primary(usage: BufferUsage) -> bool {
    let beyond =
        |map: BufferUsage, copy: BufferUsage| usage.contains(map) && !(map | copy).contains(usage);
    beyond(BufferUsage::MAP_READ, BufferUsage::UPLOAD)
        || beyond(BufferUsage::MAP_WRITE, BufferUsage::DOWNLOAD)
}

impl ScopedDevice {
    /// 旗が `feature` を絞るとき、`op` の `Unsupported` を返す。
    pub(super) fn gate(&self, op: &'static str, feature: FeatureId) -> Result<(), ContractError> {
        if is_gated(self.flags, feature) {
            Err(self.unsupported(op))
        } else {
            Ok(())
        }
    }

    /// WGSL でない入力を `FEATURE_PASSTHROUGH_SHADERS` に照らす。
    pub(super) fn gate_input(
        &self,
        op: &'static str,
        input: &PipelineInput<'_>,
    ) -> Result<(), ContractError> {
        self.gate_kind(op, input.kind())
    }

    /// 記述子の成果物を、[`Self::gate_input`] と同じ判定で照らす。
    #[cfg(feature = "graphics")]
    pub(super) fn gate_module(
        &self,
        op: &'static str,
        module: &ShaderModuleSource<'_>,
    ) -> Result<(), ContractError> {
        self.gate_kind(op, module.kind())
    }

    fn gate_kind(&self, op: &'static str, kind: PipelineInputKind) -> Result<(), ContractError> {
        if is_wgsl(kind) {
            return Ok(());
        }
        self.gate(op, FEATURE_PASSTHROUGH_SHADERS)
    }

    /// 受け付ける入力の種類から、`gate_input` が拒む種類を除く。
    pub(super) fn gate_input_kinds(&self, kinds: PipelineInputKinds) -> PipelineInputKinds {
        if !is_gated(self.flags, FEATURE_PASSTHROUGH_SHADERS) {
            return kinds;
        }
        kinds
            .iter()
            .filter(|kind| is_wgsl(*kind))
            .fold(PipelineInputKinds::new(), PipelineInputKinds::with)
    }

    /// WebGPU に無い用途と用途の組み合わせを、機能 ID に照らす。
    pub(super) fn gate_usage(
        &self,
        op: &'static str,
        usage: BufferUsage,
    ) -> Result<(), ContractError> {
        if usage.contains(BufferUsage::EXPORTABLE)
            || usage.contains(BufferUsage::EXPORTABLE_DMA_BUF)
        {
            self.gate(op, EXTERNAL_INTEROP)?;
        }
        if usage.contains(BufferUsage::BLAS_INPUT) || usage.contains(BufferUsage::TLAS_INPUT) {
            self.gate(op, FEATURE_EXPERIMENTAL_RAY_QUERY)?;
        }
        if is_mappable_primary(usage) {
            self.gate(op, FEATURE_MAPPABLE_PRIMARY_BUFFERS)?;
        }
        Ok(())
    }
}
