//! ページロックしたホストのメモリ（`CpuVisible` の置き場）の下位の呼び出し（TASK-1816 のポインタ）。
//!
//! 確保と device の番地の取得の `unsafe` は、この module に閉じる。確保した物は [`HostMemory`] が持ち、この module の
//! 外からは、stream に積む命令に渡す view しか取れない。ホストの側の番地と読み書きの口は出さない。

use std::ops::Range;
use std::sync::Arc;

#[cfg(all(test, feature = "native-blocking-wait"))]
use cudarc::driver::DriverError;
use cudarc::driver::sys::{self, CUdeviceptr};
use cudarc::driver::{
    CudaEvent, CudaStream, DevicePtr, DevicePtrMut, DeviceSlice, PinnedHostSlice, SyncOnDrop,
};

use super::context::DeviceContext;
use super::library_call;
use super::status::DriverFailure;

/// ページロックしたホストの確保 1 つ。落とすと、`event` の同期を 1 回試してから解放する。
///
/// 同期が失敗しても解放は行い、失敗は device の記録に残す。同期を始める前から context に残っていた
/// 記録では同期を飛ばさず、その記録は同期の後に戻す。記録を取り出してから同期するまでの間に別のスレッドが記録した失敗では、
/// 同期は待たずに失敗しうる。
///
/// `event` が知るのは、この module の view を通した転送だけで、番地を渡したカーネルの終わりは知らない。device に載せた確保を
/// 落とすのは、stream に積んだ印の完了か同期を確かめた後に限る（`CudaDevice::settle_retiring`・`release_native` と、device の
/// `Drop`）。確保の途中の失敗では、GPU に番地を渡す前に `pinned` だけを落とす（`allocate_uninit`）。
pub(super) struct HostMemory {
    pinned: PinnedHostSlice<u8>,
    /// `pinned` の先頭を指す device の番地。0 でない。ここから `pinned` の長さの分が確保の全体に当たることは、
    /// `cuMemHostGetDevicePointer_v2` の返す番地の意味による。
    device_ptr: CUdeviceptr,
    /// 転送の後に記録し、別の stream の次の転送が先に待つ印。context が stream を足して使っていない間は、cudarc は記録しない。
    event: CudaEvent,
    stream: Arc<CudaStream>,
    /// `stream` を持つ device の context。値を返せない所の失敗を残す。
    context: Arc<DeviceContext>,
    /// 確保のときに渡した write-combined の指定。
    write_combined: bool,
}

/// 確保の中の範囲を読む view。作るのは [`HostMemory::try_slice`] だけ。
pub(super) struct HostView<'a> {
    /// `memory` の中の番地。
    ptr: CUdeviceptr,
    /// `ptr` から確保の終わりまでを超えない長さ。
    len: usize,
    memory: &'a HostMemory,
}

/// 確保の中の範囲へ書く view。作るのは [`HostMemory::try_slice_mut`] だけで、確保を排他で借りる。
pub(super) struct HostViewMut<'a> {
    ptr: CUdeviceptr,
    len: usize,
    memory: &'a mut HostMemory,
}

impl HostMemory {
    /// 長さ（バイト）。
    pub(super) fn len(&self) -> usize {
        self.pinned.len()
    }

    /// 確保のときに渡した write-combined の指定。
    pub(super) fn is_write_combined(&self) -> bool {
        self.write_combined
    }

    /// `range` を読む view。確保の外なら `None`。
    pub(super) fn try_slice(&self, range: Range<usize>) -> Option<HostView<'_>> {
        let (ptr, len) = span_of(self.device_ptr, self.len(), range)?;
        Some(HostView {
            ptr,
            len,
            memory: self,
        })
    }

    /// `range` へ書く view。確保の外なら `None`。
    pub(super) fn try_slice_mut(&mut self, range: Range<usize>) -> Option<HostViewMut<'_>> {
        let (ptr, len) = span_of(self.device_ptr, self.len(), range)?;
        Some(HostViewMut {
            ptr,
            len,
            memory: self,
        })
    }

    /// device の番地が、ホストの側の番地と同じ値か。番地は外へ出さない。
    #[cfg(all(test, feature = "native-blocking-wait"))]
    pub(super) fn shares_the_host_address(&self) -> Result<bool, DriverError> {
        Ok(self.pinned.as_ptr()?.addr() as u64 == self.device_ptr)
    }

    /// 確保の旗を下位の API から読む。
    #[cfg(all(test, feature = "native-blocking-wait"))]
    pub(super) fn driver_flags(&self) -> Result<u32, DriverError> {
        let host = self.pinned.as_ptr()?.cast_mut().cast();
        let mut flags = 0;
        // SAFETY: `host` は生きている確保 `pinned` の先頭で、呼び出しの間は `self` の借用が確保を生かす。`flags` は
        // この関数の局所の初期化済みの値。context は `as_ptr` がこのスレッドに結び付けている。
        let code = unsafe { sys::cuMemHostGetFlags(&mut flags, host) };
        code.result().map(|()| flags)
    }

    /// `stream` に、記録済みの転送を待たせる。落とすとこの後の転送を記録する値を返す。
    fn synced<'a>(&'a self, stream: &'a CudaStream) -> SyncOnDrop<'a> {
        // device の記録を見てこの待ちを飛ばすことはしない。飛ばすと、この後の命令の順序が崩れる。待ちの失敗は device の記録に
        // 残し、後の呼び出しが命令を積む前に返す。`cudarc` の記録の失敗で待たずに返るのは、直前の確かめの後に別の所が記録したときに限る。
        self.context.leave_failure(stream.wait(&self.event));
        SyncOnDrop::Record(Some((&self.event, stream)))
    }
}

impl Drop for HostMemory {
    fn drop(&mut self) {
        // `pinned` の `Drop` が待つのは自分の event だけなので、転送を記録した `event` はここで待つ。
        // 前の失敗の記録が残っていると、cudarc の同期は context をこのスレッドに結ばず、待たずに失敗を返す。先に取り出す。
        // 取り出した後に別のスレッドが記録した失敗は防げない。
        let earlier = self.context.take_given();
        let synced = self.event.synchronize();
        // 取り出した記録を戻す。device の記録には触っていない。同期の失敗は device の記録に残し、そこでは新しい方が残る。上の同期が
        // context を結べたときは、この後の `pinned` の `Drop` はその context で解放する。結べなかったときは解放が
        // 失敗しうる。固定したメモリが残りうるが、落とす前に GPU の仕事の終わりを確かめてあるので、使用中の解放にはならない。
        self.context.put_back_given(earlier);
        self.context.leave_failure(synced);
    }
}

/// `base` から `len` バイトの確保の中の `range` の、先頭の番地と長さ。確保の外か、番地があふれるなら `None`。
fn span_of(base: CUdeviceptr, len: usize, range: Range<usize>) -> Option<(CUdeviceptr, usize)> {
    let size = range.end.checked_sub(range.start)?;
    if range.end > len {
        return None;
    }
    // 終わりの番地もあふれないことを先に見る。
    base.checked_add(u64::try_from(len).ok()?)?;
    Some((base.checked_add(u64::try_from(range.start).ok()?)?, size))
}

/// 確保に渡す旗。device の番地を取るので `DEVICEMAP` を必ず付け、`WRITECOMBINED` は指定があるときだけ付ける。
fn allocation_flags(write_combined: bool) -> u32 {
    if write_combined {
        sys::CU_MEMHOSTALLOC_DEVICEMAP | sys::CU_MEMHOSTALLOC_WRITECOMBINED
    } else {
        sys::CU_MEMHOSTALLOC_DEVICEMAP
    }
}

/// `len` バイトのページロックしたホストのメモリを、`stream` の context で確保し、device の番地を取る。中身は決まらない。
///
/// 呼ぶ側は、返す前に全バイトを 0 にする。`len` は 0 でない。番地を取れなければ、確保を手放して失敗を返す。
pub(super) fn allocate_uninit(
    device_context: &Arc<DeviceContext>,
    stream: &Arc<CudaStream>,
    len: usize,
    write_combined: bool,
) -> Result<HostMemory, DriverFailure> {
    let context = stream.context();
    let event = device_context.after_record(|| context.new_event(None))?;
    // SAFETY: cudarc が書く条件は「確保した領域の中身が決まらない」だけ。`u8` はどのビットの並びも有効な値で、
    // `HostMemory` はホストの側の読み書きの口を出さない。中身は、呼ぶ側が全バイトを 0 にする仕事の終わりを
    // 確かめるまで、バッファとして渡らない。旗は cudarc の定数で、cudarc は旗の組み合わせに制限を置いていない。
    let mut pinned = device_context.after_record(|| unsafe {
        context.alloc_pinned_with_flags::<u8>(len, allocation_flags(write_combined))
    })?;
    // 何も記録していない event の同期の後に返る番地で、参照は作らない。
    let host = device_context.after_record(|| pinned.as_mut_ptr())?.cast();
    let mut device_ptr: CUdeviceptr = 0;
    // SAFETY: `host` は直前に `DEVICEMAP` を付けて確保した `pinned` の先頭で、呼び出しの間は `pinned` が生かす。
    // `device_ptr` はこの関数の局所の値で、呼び出しの間はほかから触らない。初期化してあるので、書かれなくても読める。
    // context は `alloc_pinned_with_flags` と `as_mut_ptr` がこのスレッドに結び付けている。旗の引数には 0 を渡す。
    // 関数が見つからないときは、呼ばずに `None` が返る。
    let status = unsafe { library_call::cuMemHostGetDevicePointer_v2(&mut device_ptr, host, 0) };
    DriverFailure::check("cuMemHostGetDevicePointer_v2", status)?;
    if device_ptr == 0 {
        return Err(sys::CUresult::CUDA_ERROR_INVALID_VALUE.into());
    }
    Ok(HostMemory {
        pinned,
        device_ptr,
        event,
        stream: Arc::clone(stream),
        context: Arc::clone(device_context),
        write_combined,
    })
}

impl DeviceSlice<u8> for HostView<'_> {
    fn len(&self) -> usize {
        self.len
    }

    fn stream(&self) -> &Arc<CudaStream> {
        &self.memory.stream
    }
}

// cudarc の命令は、返した番地から `len` バイトに触る。欄は非公開で、`span_of` が確保の中に照らした組しか入らず、
// view の借用が確保を生かす。
impl DevicePtr<u8> for HostView<'_> {
    fn device_ptr<'a>(&'a self, stream: &'a CudaStream) -> (CUdeviceptr, SyncOnDrop<'a>) {
        (self.ptr, self.memory.synced(stream))
    }
}

impl DeviceSlice<u8> for HostViewMut<'_> {
    fn len(&self) -> usize {
        self.len
    }

    fn stream(&self) -> &Arc<CudaStream> {
        &self.memory.stream
    }
}

// 番地と長さの組の条件は `HostView` と同じ。
impl DevicePtrMut<u8> for HostViewMut<'_> {
    fn device_ptr_mut<'a>(&'a mut self, stream: &'a CudaStream) -> (CUdeviceptr, SyncOnDrop<'a>) {
        (self.ptr, self.memory.synced(stream))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // TASK-1816 のポインタ。
    #[test]
    fn a_span_stays_inside_its_block_and_does_not_overflow() {
        assert_eq!(span_of(4096, 64, 0..64), Some((4096, 64)));
        assert_eq!(span_of(4096, 64, 8..12), Some((4104, 4)));
        assert_eq!(span_of(4096, 64, 64..64), Some((4160, 0)));
        #[allow(clippy::reversed_empty_ranges)]
        let reversed = 8..4;
        for range in [0..65, 65..65, reversed] {
            assert_eq!(span_of(4096, 64, range.clone()), None, "{range:?}");
        }
        // 確保の終わりの番地があふれるなら、中の範囲も渡さない。
        assert_eq!(span_of(u64::MAX - 63, 64, 0..4), None);
        assert_eq!(span_of(u64::MAX - 64, 64, 60..64), Some((u64::MAX - 4, 4)));
    }

    // TASK-1816 のポインタ。
    #[test]
    fn an_allocation_is_always_mapped_and_write_combined_only_on_request() {
        // `DEVICEMAP` は 2、`WRITECOMBINED` は 4。ほかの旗は付けない。
        assert_eq!(allocation_flags(false), 2);
        assert_eq!(allocation_flags(true), 2 | 4);
    }
}
