//! バッファ 1 本の GPU のメモリ（TASK-352 のポインタ）。
//!
//! 読む口は共有の借用、書く口は排他の借用で受け、範囲の view は渡された関数の中だけで使わせる。
//! 範囲が外れたら何も積まずに `None`。`unsafe` を持たない。

use std::ops::Range;
use std::sync::Arc;

use cudarc::driver::{
    CudaSlice, CudaStream, CudaView, CudaViewMut, DevicePtr, DriverError, sys::CUdeviceptr,
};

/// バッファ 1 本のメモリ。落とすと、持っている下位の確保を解放する。
pub(super) enum BufferMemory {
    /// 下位の確保 1 つの全体。
    Own(CudaSlice<u8>),
}

impl BufferMemory {
    /// 長さ（バイト）。
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Own(slice) => slice.len(),
        }
    }

    /// `range` を読む view を `f` に渡す。
    pub(super) fn read<R>(
        &self,
        range: Range<usize>,
        f: impl FnOnce(&CudaView<'_, u8>) -> R,
    ) -> Option<R> {
        match self {
            Self::Own(slice) => slice.try_slice(range).map(|view| f(&view)),
        }
    }

    /// `range` へ書く view を `f` に渡す。
    pub(super) fn write<R>(
        &mut self,
        range: Range<usize>,
        f: impl FnOnce(&mut CudaViewMut<'_, u8>) -> R,
    ) -> Option<R> {
        match self {
            Self::Own(slice) => slice.try_slice_mut(range).map(|mut view| f(&mut view)),
        }
    }

    /// `from` を `dst` の `to` へ写す命令を `stream` に積む。待たない。
    pub(super) fn copy_to(
        &self,
        from: Range<usize>,
        dst: &mut Self,
        to: Range<usize>,
        stream: &Arc<CudaStream>,
    ) -> Option<Result<(), DriverError>> {
        self.read(from, |src| {
            dst.write(to, |target| stream.memcpy_dtod(src, target))
        })?
    }

    /// 先頭のアドレス。`stream` での読みとして cudarc に伝える。
    pub(super) fn device_ptr(&self, stream: &CudaStream) -> Option<CUdeviceptr> {
        self.read(0..self.len(), |view| {
            let (base, _record) = view.device_ptr(stream);
            base
        })
    }
}
