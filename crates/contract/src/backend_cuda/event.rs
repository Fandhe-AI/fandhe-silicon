//! 完了の印（event）（TASK-2974）。
//!
//! stream に記録して、終わりの問い合わせ・待ち・時刻の差に使う。driver の関数を直に呼び、状態の値を整数で受ける。
//! 確保の順序の印（`host_memory` と `cudarc` の型の中）は `cudarc` の型のままで、ここでは扱わない。
//!
//! 呼ぶ前の記録の扱いは道で分ける。利用者の操作の道は device の記録と `cudarc` の記録の両方を見る。名前が
//! `_for_release` の口は、終わりの確かめと解放の道が使い、`cudarc` の記録だけを見て device の記録を残す。

use std::sync::Arc;

use cudarc::driver::CudaStream;

use super::context::DeviceContext;
use super::library_call;
use super::status::DriverFailure;

/// event 1 つ。落とすと破棄する。
pub(super) struct DeviceEvent {
    /// driver の event の番地。整数で持ち、呼ぶときだけ戻す。
    handle: usize,
    /// event を作った context。破棄まで context を生かす。
    context: Arc<DeviceContext>,
}

impl DeviceEvent {
    /// 何も記録していない event を作る。`timed` が偽なら時刻を取らない。呼ぶ前に 2 つの記録を見る。
    pub(super) fn unrecorded(
        context: &Arc<DeviceContext>,
        timed: bool,
    ) -> Result<Self, DriverFailure> {
        context.bind_current_thread()?;
        Self::create(context, timed)
    }

    /// event を作り、`stream` の今までの仕事を記録する。呼ぶ前に 2 つの記録を見る。
    pub(super) fn mark(
        context: &Arc<DeviceContext>,
        stream: &CudaStream,
        timed: bool,
    ) -> Result<Self, DriverFailure> {
        let event = Self::unrecorded(context, timed)?;
        event.record_current(stream)?;
        Ok(event)
    }

    /// 解放の道の [`Self::mark`]。時刻は取らない。device の記録は取り出さない。
    pub(super) fn mark_for_release(
        context: &Arc<DeviceContext>,
        stream: &CudaStream,
    ) -> Result<Self, DriverFailure> {
        context.bind_for_release()?;
        let event = Self::create(context, false)?;
        event.record_current(stream)?;
        Ok(event)
    }

    /// `stream` の今までの仕事を記録し直す。呼ぶ前に 2 つの記録を見る。
    pub(super) fn record_on(&self, stream: &CudaStream) -> Result<(), DriverFailure> {
        self.context.bind_current_thread()?;
        self.record_current(stream)
    }

    /// 記録した仕事の終わりを待つ。呼ぶ前に 2 つの記録を見る。
    pub(super) fn wait_complete(&self) -> Result<(), DriverFailure> {
        self.context.bind_current_thread()?;
        self.wait_current()
    }

    /// 終わりの確かめの道の [`Self::wait_complete`]。device の記録は取り出さない。
    pub(super) fn wait_complete_for_release(&self) -> Result<(), DriverFailure> {
        self.context.bind_for_release()?;
        self.wait_current()
    }

    /// 記録した仕事が終わったかを、待たずに問い合わせる。失敗の記録は見ず、context も結び付けない。
    pub(super) fn query_complete(&self) -> Result<bool, DriverFailure> {
        // SAFETY: 条件は、番地が生きた event であることだけ（driver の資料は、問い合わせに今の context を挙げて
        // いない）。`handle` は `create` が作った event で、`self` が生きる間は破棄されない。関数が見つからないときは、
        // 呼ばずに `None` が返る。
        let status = unsafe { library_call::cuEventQuery(self.handle()) };
        completion_of(status)
    }

    /// driver の関数に渡す番地。`self` が生きる間だけ有効。
    pub(super) fn handle(&self) -> cudarc::driver::sys::CUevent {
        self.handle as cudarc::driver::sys::CUevent
    }

    /// 今のスレッドに結んだ context で event を作る。
    fn create(context: &Arc<DeviceContext>, timed: bool) -> Result<Self, DriverFailure> {
        let flags = if timed {
            cudarc::driver::sys::CUevent_flags::CU_EVENT_DEFAULT
        } else {
            cudarc::driver::sys::CUevent_flags::CU_EVENT_DISABLE_TIMING
        };
        let mut handle: cudarc::driver::sys::CUevent = std::ptr::null_mut();
        // SAFETY: 出力のポインタはこの関数の局所の値で、driver は書くだけで保持しない。呼ぶ側が context を今の
        // スレッドに結んでいる。関数が見つからないときは、呼ばずに `None` が返る。
        let status = unsafe { library_call::cuEventCreate(&raw mut handle, flags as u32) };
        DriverFailure::check("cuEventCreate", status)?;
        Ok(Self {
            handle: handle as usize,
            context: Arc::clone(context),
        })
    }

    /// 今のスレッドに結んだ context で、`stream` の仕事を記録する。
    fn record_current(&self, stream: &CudaStream) -> Result<(), DriverFailure> {
        // 別の context の stream は、driver へ渡さずに断る。
        if stream.context().cu_ctx() != self.context.cudarc().cu_ctx() {
            return Err(cudarc::driver::sys::CUresult::CUDA_ERROR_INVALID_CONTEXT.into());
        }
        // SAFETY: `handle` は `self` が持つ生きた event。stream は借用の間生きていて、上で同じ context の物と確かめた。
        // 呼ぶ側が context を今のスレッドに結んでいる。関数が見つからないときは、呼ばずに `None` が返る。
        let status = unsafe { library_call::cuEventRecord(self.handle(), stream.cu_stream()) };
        DriverFailure::check("cuEventRecord", status)
    }

    fn wait_current(&self) -> Result<(), DriverFailure> {
        // SAFETY: `handle` は `self` が持つ生きた event。呼ぶ側が context を今のスレッドに結んでいる。関数が
        // 見つからないときは、呼ばずに `None` が返る。
        let status = unsafe { library_call::cuEventSynchronize(self.handle()) };
        DriverFailure::check("cuEventSynchronize", status)
    }
}

impl Drop for DeviceEvent {
    fn drop(&mut self) {
        // 破棄は解放の道なので、記録を取り出さない。失敗は device の記録に残し、後の呼び出しが返す。結び付けに
        // 失敗しても破棄は呼ぶ。
        self.context
            .leave_failure(self.context.bind_without_taking());
        // SAFETY: `handle` は `create` が作った event で、破棄はここの 1 回だけ。この後は使わない。`self.context` の
        // `Arc` が context を生かす。結び付けに失敗していても、driver は状態の値で断るだけで、番地は有効なまま。
        // 完了の前の破棄は driver の資料が許し、資源は完了の後に解放される。関数が見つからないときは、呼ばずに
        // `None` が返る。
        let status = unsafe { library_call::cuEventDestroy_v2(self.handle()) };
        self.context
            .leave_failure(DriverFailure::check("cuEventDestroy_v2", status));
    }
}

/// `cuEventQuery` の状態の値の読み方。成功は完了、`CUDA_ERROR_NOT_READY` は未完了、ほかは失敗。
fn completion_of(status: Option<u32>) -> Result<bool, DriverFailure> {
    let not_ready = cudarc::driver::sys::CUresult::CUDA_ERROR_NOT_READY as u32;
    if status == Some(not_ready) {
        return Ok(false);
    }
    DriverFailure::check("cuEventQuery", status)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use cudarc::driver::sys::CUresult;

    use super::*;

    // TASK-2974
    #[test]
    fn a_query_status_reads_as_complete_pending_or_failed() {
        let status = |value: CUresult| Some(value as u32);
        assert_eq!(completion_of(status(CUresult::CUDA_SUCCESS)), Ok(true));
        assert_eq!(
            completion_of(status(CUresult::CUDA_ERROR_NOT_READY)),
            Ok(false)
        );
        let failed = CUresult::CUDA_ERROR_LAUNCH_FAILED;
        assert_eq!(completion_of(status(failed)), Err(failed.into()));
        assert!(completion_of(None).is_err());
    }
}
