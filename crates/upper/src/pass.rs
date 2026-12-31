//! 上の層の compute のパス（`lib.rs` から `pub use` される）。
//!
//! `encoder.rs` の `CommandEncoder::begin_compute_pass` が契約の記録先を受け渡して始め、`end` で記録先へ戻す。
//! パイプラインと束縛の組が渡されたかを 3 つの型で分け、`dispatch_workgroups` は 2 つとも渡された型にだけ置く。
//! dispatch の記録はためず、呼び出しのたびに契約の `CommandQueue::dispatch_checked` へ渡す。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::query_set::QuerySetOps;

use crate::bind_group::BindGroup;
use crate::encoder::{CommandEncoder, Recording};
use crate::pipeline::ComputePipeline;
use crate::query_set::QuerySet;

/// `CommandEncoder::begin_compute_pass` で始めた compute のパス。契約の記録先を値で持つ。
///
/// パスを始めた後は元の記録先を使えない。
///
/// ```compile_fail,E0382
/// use fandhe_silicon_core::device::Device;
/// use fandhe_silicon_upper::UpperDevice;
///
/// fn probe(dev: &dyn Device) {
///     let q = UpperDevice::new(dev).queue();
///     let enc = q.create_command_encoder();
///     let _pass = enc.begin_compute_pass();
///     let _buf = enc.finish();
/// }
/// ```
///
/// パイプラインを渡す前に `dispatch_workgroups` は呼べない。
///
/// ```compile_fail,E0599
/// use fandhe_silicon_upper::ComputePass;
///
/// fn probe(mut pass: ComputePass<'_>) {
///     let _ = pass.dispatch_workgroups([1, 1, 1]);
/// }
/// ```
///
/// `end` で記録先へ戻し、`finish` して投入できる。
///
/// ```no_run
/// use fandhe_silicon_core::device::Device;
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_upper::UpperDevice;
///
/// fn probe(dev: &dyn Device) -> Result<(), ContractError> {
///     let q = UpperDevice::new(dev).queue();
///     let buf = q.create_command_encoder().begin_compute_pass().end().finish();
///     let _ = q.submit(buf)?;
///     Ok(())
/// }
/// ```
#[must_use]
#[derive(Debug)]
pub struct ComputePass<'d> {
    recording: Recording<'d>,
}

impl<'d> ComputePass<'d> {
    /// 記録先を包む。`CommandEncoder::begin_compute_pass` から呼ぶ。
    pub(crate) fn from_recording(recording: Recording<'d>) -> Self {
        Self { recording }
    }

    /// パイプラインを渡す。値を移すだけで、契約の操作は呼ばず、失敗しない。
    pub fn set_pipeline<'p>(
        self,
        pipeline: &'p ComputePipeline<'p>,
    ) -> ComputePassWithPipeline<'d, 'p> {
        ComputePassWithPipeline {
            recording: self.recording,
            pipeline,
        }
    }

    /// 契約の `write_timestamp` を 1 回呼び、結果を値のまま返す。
    ///
    /// # Errors
    ///
    /// 契約の操作が返した値。
    pub fn write_timestamp(
        &mut self,
        query_sets: &dyn QuerySetOps,
        set: &QuerySet,
        index: u32,
    ) -> Result<(), ContractError> {
        self.recording.write_timestamp(query_sets, set, index)
    }

    /// パスを終え、記録先へ戻す。中の値を移すだけで、契約の操作は呼ばず、失敗しない。
    pub fn end(self) -> CommandEncoder<'d> {
        CommandEncoder::from_recording(self.recording)
    }
}

/// パイプラインを渡した compute のパス。束縛の組はまだ渡していない。
///
/// 束縛の組を渡す前に `dispatch_workgroups` は呼べない。
///
/// ```compile_fail,E0599
/// use fandhe_silicon_upper::ComputePassWithPipeline;
///
/// fn probe(mut pass: ComputePassWithPipeline<'_, '_>) {
///     let _ = pass.dispatch_workgroups([1, 1, 1]);
/// }
/// ```
#[must_use]
#[derive(Debug)]
pub struct ComputePassWithPipeline<'d, 'p> {
    recording: Recording<'d>,
    pipeline: &'p ComputePipeline<'p>,
}

impl<'d, 'p> ComputePassWithPipeline<'d, 'p> {
    /// パイプラインを差し替える。値を移すだけで、契約の操作は呼ばず、失敗しない。
    pub fn set_pipeline<'p2>(
        self,
        pipeline: &'p2 ComputePipeline<'p2>,
    ) -> ComputePassWithPipeline<'d, 'p2> {
        ComputePassWithPipeline {
            recording: self.recording,
            pipeline,
        }
    }

    /// 束縛の組を渡す。値を移すだけで、契約の操作は呼ばず、失敗しない。
    pub fn set_bind_group<'b>(self, bind_group: &'b BindGroup<'b>) -> ComputePassReady<'d, 'p, 'b> {
        ComputePassReady {
            recording: self.recording,
            pipeline: self.pipeline,
            bind_group,
        }
    }

    /// 契約の `write_timestamp` を 1 回呼び、結果を値のまま返す。
    ///
    /// # Errors
    ///
    /// 契約の操作が返した値。
    pub fn write_timestamp(
        &mut self,
        query_sets: &dyn QuerySetOps,
        set: &QuerySet,
        index: u32,
    ) -> Result<(), ContractError> {
        self.recording.write_timestamp(query_sets, set, index)
    }

    /// パスを終え、記録先へ戻す。中の値を移すだけで、契約の操作は呼ばず、失敗しない。
    pub fn end(self) -> CommandEncoder<'d> {
        CommandEncoder::from_recording(self.recording)
    }
}

/// パイプラインと束縛の組を渡した compute のパス。`dispatch_workgroups` を呼べるのはこの型だけ。
///
/// 型が示すのは 2 つの値が渡されたことまでで、宣言と束縛が合うかは契約の `dispatch_checked` が照らす。
///
/// ```no_run
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_upper::{BindGroup, CommandEncoder, ComputePipeline};
///
/// fn probe<'d>(
///     encoder: CommandEncoder<'d>,
///     pipeline: &ComputePipeline<'_>,
///     groups: [&BindGroup<'_>; 2],
/// ) -> Result<CommandEncoder<'d>, ContractError> {
///     let pass = encoder.begin_compute_pass().set_pipeline(pipeline);
///     let mut pass = pass.set_bind_group(groups[0]);
///     pass.dispatch_workgroups([4, 1, 1])?;
///     let mut pass = pass.set_bind_group(groups[1]);
///     pass.dispatch_workgroups([4, 1, 1])?;
///     Ok(pass.end())
/// }
/// ```
#[must_use]
#[derive(Debug)]
pub struct ComputePassReady<'d, 'p, 'b> {
    recording: Recording<'d>,
    pipeline: &'p ComputePipeline<'p>,
    bind_group: &'b BindGroup<'b>,
}

impl<'d, 'p, 'b> ComputePassReady<'d, 'p, 'b> {
    /// パイプラインだけを差し替え、束縛の組は保つ。値を移すだけで、契約の操作は呼ばず、失敗しない。
    pub fn set_pipeline<'p2>(
        self,
        pipeline: &'p2 ComputePipeline<'p2>,
    ) -> ComputePassReady<'d, 'p2, 'b> {
        ComputePassReady {
            recording: self.recording,
            pipeline,
            bind_group: self.bind_group,
        }
    }

    /// 束縛の組だけを差し替え、パイプラインは保つ。値を移すだけで、契約の操作は呼ばず、失敗しない。
    pub fn set_bind_group<'b2>(
        self,
        bind_group: &'b2 BindGroup<'b2>,
    ) -> ComputePassReady<'d, 'p, 'b2> {
        ComputePassReady {
            recording: self.recording,
            pipeline: self.pipeline,
            bind_group,
        }
    }

    /// 契約の `dispatch_checked` をその場で 1 回呼び、結果を値のまま返す。
    ///
    /// 渡すのは、パイプラインの宣言・スレッドグループの大きさ・共有メモリと、束縛の組の束縛・定数と、`dispatch_dims`。
    /// `Err` の後もパスは使え、次の呼び出しもそのまま契約へ渡る。
    pub fn dispatch_workgroups(&mut self, dispatch_dims: [u32; 3]) -> Result<(), ContractError> {
        self.recording.device.queue().dispatch_checked(
            &mut self.recording.inner,
            &self.pipeline.handle,
            &self.bind_group.bindings,
            &self.bind_group.consts,
            self.pipeline.declared,
            dispatch_dims,
            self.pipeline.threads_per_threadgroup,
            &self.pipeline.threadgroup_memory,
        )
    }

    /// 契約の `write_timestamp` を 1 回呼び、結果を値のまま返す。
    ///
    /// # Errors
    ///
    /// 契約の操作が返した値。
    pub fn write_timestamp(
        &mut self,
        query_sets: &dyn QuerySetOps,
        set: &QuerySet,
        index: u32,
    ) -> Result<(), ContractError> {
        self.recording.write_timestamp(query_sets, set, index)
    }

    /// パスを終え、記録先へ戻す。中の値を移すだけで、契約の操作は呼ばず、失敗しない。
    pub fn end(self) -> CommandEncoder<'d> {
        CommandEncoder::from_recording(self.recording)
    }
}
