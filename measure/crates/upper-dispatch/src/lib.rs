//! 上の層を通す経路と下-1 を直接呼ぶ経路に同じ入力を流し、記録の時点の結果を比べる枠（TASK-2403）。
//!
//! どちらも同じ `DispatchInput`・同じカーネルの入力・同じ大きさのバッファから作り、投入はしない。
//! 契約の crate の型は使わず、共通の crate と上の層の公開の型だけを使う。

#![forbid(unsafe_code)]

pub mod cuda;
pub mod failures;

use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::dispatch_inputs::DispatchInput;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::PipelineInput;
use fandhe_silicon_upper::{
    BindGroup, BindGroupConst, BindGroupEntry, Buffer, ComputePipeline, UpperDevice,
};

/// 両方の経路に渡すスレッドグループの大きさ（共有メモリは空）。
pub const THREADS_PER_THREADGROUP: [u32; 3] = [1, 1, 1];

/// 1 回の流しの結果。パイプラインの handle は経路で違うので持たない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// パイプラインの作成の結果。
    pub create: Result<(), ContractError>,
    /// dispatch の記録の結果。作成が `Ok` のときだけ `Some`。
    pub dispatch: Option<Result<(), ContractError>>,
}

/// 比べる対象ではない準備の失敗。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupError {
    /// device が compute の口を持たない。
    NoCompute,
    /// 入力から dispatch_dims を作れない。
    NoDispatchDims,
    /// バッファの確保に失敗した。
    Allocate(ContractError),
}

/// 下-1 を直接呼んで流す。
///
/// - 前提: `device` は compute の口を持つ。
/// - 戻り値: 作成と dispatch の結果。投入はしない。
/// - エラー: 準備の失敗のみ。
pub fn run_direct(
    device: &dyn Device,
    input: &DispatchInput,
    kernel: PipelineInput<'_>,
) -> Result<Outcome, SetupError> {
    let compute = device.compute().ok_or(SetupError::NoCompute)?;
    let dims = input
        .dispatch_dims(device.limits().max_dispatch_dims)
        .ok_or(SetupError::NoDispatchDims)?;
    let layout = input.layout();
    let pipeline = match compute.create_pipeline_checked(kernel, &layout, input.declared) {
        Ok(p) => p,
        Err(e) => {
            return Ok(Outcome {
                create: Err(e),
                dispatch: None,
            });
        }
    };
    let handles = input
        .allocate_buffers(device.memory())
        .map_err(SetupError::Allocate)?;
    let result = {
        let bindings = input.bindings(&handles);
        let consts = input.constants();
        let mut encoder = device.queue().create_encoder();
        device.queue().dispatch_checked(
            &mut encoder,
            &pipeline,
            &bindings,
            &consts,
            input.declared,
            dims,
            THREADS_PER_THREADGROUP,
            &[],
        )
    };
    for h in handles {
        device.memory().free(h);
    }
    Ok(Outcome {
        create: Ok(()),
        dispatch: Some(result),
    })
}

/// 上の層（`UpperDevice` から `dispatch_workgroups` まで）を通して流す。
///
/// - 前提: `device` は compute の口を持つ。
/// - 戻り値: 作成と dispatch の結果。投入はしない。
/// - エラー: 準備の失敗のみ。
pub fn run_via_upper(
    device: &dyn Device,
    input: &DispatchInput,
    kernel: PipelineInput<'_>,
) -> Result<Outcome, SetupError> {
    let compute = device.compute().ok_or(SetupError::NoCompute)?;
    let dims = input
        .dispatch_dims(device.limits().max_dispatch_dims)
        .ok_or(SetupError::NoDispatchDims)?;
    let layout = input.layout();
    let pipeline = match ComputePipeline::create_checked(
        compute,
        kernel,
        &layout,
        input.declared,
        THREADS_PER_THREADGROUP,
        Vec::new(),
    ) {
        Ok(p) => p,
        Err(e) => {
            return Ok(Outcome {
                create: Err(e),
                dispatch: None,
            });
        }
    };
    let handles = input
        .allocate_buffers(device.memory())
        .map_err(SetupError::Allocate)?;
    let buffers: Vec<Buffer> = handles.into_iter().map(Buffer::from_handle).collect();
    let result = {
        let entries: Vec<BindGroupEntry<'_>> = input
            .buffers
            .iter()
            .zip(&buffers)
            .map(|(spec, buffer)| BindGroupEntry {
                slot: spec.slot,
                buffer,
                offset: spec.offset,
            })
            .collect();
        let consts: Vec<BindGroupConst<'_>> = input
            .constants
            .iter()
            .map(|c| BindGroupConst {
                slot: c.slot,
                bytes: c.bytes,
            })
            .collect();
        let group = BindGroup::new(&entries, &consts);
        let queue = UpperDevice::new(device).queue();
        let mut pass = queue
            .create_command_encoder()
            .begin_compute_pass()
            .set_pipeline(&pipeline)
            .set_bind_group(&group);
        let r = pass.dispatch_workgroups(dims);
        drop(pass.end());
        r
    };
    for b in buffers {
        device.memory().free(b.into_handle());
    }
    Ok(Outcome {
        create: Ok(()),
        dispatch: Some(result),
    })
}
