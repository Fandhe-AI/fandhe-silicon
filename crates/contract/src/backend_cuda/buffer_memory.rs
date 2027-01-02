//! バッファ 1 本の GPU のメモリ（TASK-352 のポインタ）。
//!
//! 読む口は共有の借用、書く口は排他の借用で受け、範囲の view は渡された関数の中だけで使わせる。
//! 範囲が外れたら何も積まずに `None`。`unsafe` を持たない。

use std::ops::Range;
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use cudarc::driver::{
    CudaSlice, CudaStream, CudaView, CudaViewMut, DevicePtr, DevicePtrMut, DeviceSlice, SyncOnDrop,
    UnifiedView, UnifiedViewMut, sys::CUdeviceptr,
};

use super::context::DeviceContext;
use super::host_memory::{HostMemory, HostView, HostViewMut};
use super::managed_memory::ManagedSlice;
use super::status::DriverFailure;
use crate::transient_region::TransientRange;

/// 一時資源の領域 1 つの下位の確保。領域の一覧と、その中に置いた一時資源が持つ。
///
/// 錠は命令を積む間だけ取る。その中では device の表の錠を取らない（取りうるのはロストの状態の錠だけ）。
/// 2 つ取るのは領域をまたぐコピーだけで、呼ぶ側がバッファの表の錠を持つので、逆の順に取る相手はいない。
pub(super) type Region = Arc<RwLock<CudaSlice<u8>>>;

/// 読む view。下位の確保の種類によらず、同じ命令に渡せる。
pub(super) enum View<'a> {
    Device(CudaView<'a, u8>),
    Managed(UnifiedView<'a, u8>),
    Host(HostView<'a>),
}

/// 書く view。
pub(super) enum ViewMut<'a> {
    Device(CudaViewMut<'a, u8>),
    Managed(UnifiedViewMut<'a, u8>),
    Host(HostViewMut<'a>),
}

impl DeviceSlice<u8> for View<'_> {
    fn len(&self) -> usize {
        match self {
            Self::Device(view) => view.len(),
            Self::Managed(view) => view.len(),
            Self::Host(view) => view.len(),
        }
    }

    fn stream(&self) -> &Arc<CudaStream> {
        match self {
            Self::Device(view) => view.stream(),
            Self::Managed(view) => view.stream(),
            Self::Host(view) => view.stream(),
        }
    }
}

impl DevicePtr<u8> for View<'_> {
    fn device_ptr<'a>(&'a self, stream: &'a CudaStream) -> (CUdeviceptr, SyncOnDrop<'a>) {
        match self {
            Self::Device(view) => view.device_ptr(stream),
            Self::Managed(view) => view.device_ptr(stream),
            Self::Host(view) => view.device_ptr(stream),
        }
    }
}

impl DeviceSlice<u8> for ViewMut<'_> {
    fn len(&self) -> usize {
        match self {
            Self::Device(view) => view.len(),
            Self::Managed(view) => view.len(),
            Self::Host(view) => view.len(),
        }
    }

    fn stream(&self) -> &Arc<CudaStream> {
        match self {
            Self::Device(view) => view.stream(),
            Self::Managed(view) => view.stream(),
            Self::Host(view) => view.stream(),
        }
    }
}

impl DevicePtrMut<u8> for ViewMut<'_> {
    fn device_ptr_mut<'a>(&'a mut self, stream: &'a CudaStream) -> (CUdeviceptr, SyncOnDrop<'a>) {
        match self {
            Self::Device(view) => view.device_ptr_mut(stream),
            Self::Managed(view) => view.device_ptr_mut(stream),
            Self::Host(view) => view.device_ptr_mut(stream),
        }
    }
}

/// バッファ 1 本のメモリ。
pub(super) enum BufferMemory {
    /// 下位の確保 1 つの全体。落とすと解放する。
    Own(CudaSlice<u8>),
    /// 一時資源。領域の中の場所 1 つ。落としても領域は残り、その場所は二度と渡らない。
    Placed(PlacedMemory),
    /// managed の確保 1 つの全体（`Unified` の置き場）。落とすと解放する。
    ///
    /// 解放は stream の順に積まれないので、落とすのは stream に積んだ印の完了か同期を確かめた後。
    Managed(ManagedSlice),
    /// ページロックしたホストの確保 1 つの全体（`CpuVisible` の置き場）。落とすと解放する。落としてよい時は `Managed` と同じ。
    Host(HostMemory),
}

/// 領域の中の、一時資源 1 つの場所。
pub(super) struct PlacedMemory {
    region: Region,
    range: TransientRange,
    start: usize,
    len: usize,
}

impl PlacedMemory {
    /// `region` の中の `range` の先頭から `len` バイト。位置が `usize` に入らなければ `None`。
    pub(super) fn new(region: Region, range: TransientRange, len: usize) -> Option<Self> {
        let start = usize::try_from(range.offset()).ok()?;
        start.checked_add(len)?;
        Some(Self {
            region,
            range,
            start,
            len,
        })
    }

    /// 領域への参照を落とし、場所の値だけを返す。
    pub(super) fn into_range(self) -> TransientRange {
        self.range
    }

    /// 場所の全体に書く view を `f` に渡す。
    pub(super) fn write_all<R>(&mut self, f: impl FnOnce(&mut ViewMut<'_>) -> R) -> Option<R> {
        let range = self.within(0..self.len)?;
        let mut region = self.lock_for_write();
        region
            .try_slice_mut(range)
            .map(|view| f(&mut ViewMut::Device(view)))
    }

    /// 場所の中の範囲を、領域の先頭からの範囲に直す。
    fn within(&self, range: Range<usize>) -> Option<Range<usize>> {
        range_in_region(self.start, self.len, range)
    }

    fn lock_for_read(&self) -> RwLockReadGuard<'_, CudaSlice<u8>> {
        self.region.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn lock_for_write(&self) -> RwLockWriteGuard<'_, CudaSlice<u8>> {
        self.region.write().unwrap_or_else(PoisonError::into_inner)
    }

    /// 場所の値。試験が読む。
    #[cfg(test)]
    pub(super) fn range(&self) -> &TransientRange {
        &self.range
    }
}

/// `start` から `len` バイトの場所の中の `range` を、領域の先頭からの範囲に直す。場所の外なら `None`。
fn range_in_region(start: usize, len: usize, range: Range<usize>) -> Option<Range<usize>> {
    if range.start > range.end || range.end > len {
        return None;
    }
    Some(start.checked_add(range.start)?..start.checked_add(range.end)?)
}

/// 同じ領域の中のコピーで、読む範囲と書く範囲を分ける位置。重なるなら `None`。
fn split_point(from: &Range<usize>, to: &Range<usize>) -> Option<usize> {
    if from.end <= to.start {
        Some(to.start)
    } else if to.end <= from.start {
        Some(from.start)
    } else {
        None
    }
}

impl BufferMemory {
    /// 長さ（バイト）。
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Own(slice) => slice.len(),
            Self::Placed(place) => place.len,
            Self::Managed(slice) => slice.len(),
            Self::Host(memory) => memory.len(),
        }
    }

    /// 領域の中の場所か。
    pub(super) fn is_placed(&self) -> bool {
        matches!(self, Self::Placed(_))
    }

    /// `range` を読む view を `f` に渡す。
    pub(super) fn read<R>(&self, range: Range<usize>, f: impl FnOnce(&View<'_>) -> R) -> Option<R> {
        match self {
            Self::Own(slice) => slice.try_slice(range).map(|view| f(&View::Device(view))),
            Self::Placed(place) => {
                let range = place.within(range)?;
                let region = place.lock_for_read();
                region.try_slice(range).map(|view| f(&View::Device(view)))
            }
            Self::Managed(slice) => slice.try_slice(range).map(|view| f(&View::Managed(view))),
            Self::Host(memory) => memory.try_slice(range).map(|view| f(&View::Host(view))),
        }
    }

    /// `range` へ書く view を `f` に渡す。
    pub(super) fn write<R>(
        &mut self,
        range: Range<usize>,
        f: impl FnOnce(&mut ViewMut<'_>) -> R,
    ) -> Option<R> {
        match self {
            Self::Own(slice) => slice
                .try_slice_mut(range)
                .map(|view| f(&mut ViewMut::Device(view))),
            Self::Placed(place) => {
                let range = place.within(range)?;
                let mut region = place.lock_for_write();
                region
                    .try_slice_mut(range)
                    .map(|view| f(&mut ViewMut::Device(view)))
            }
            Self::Managed(slice) => slice
                .try_slice_mut(range)
                .map(|view| f(&mut ViewMut::Managed(view))),
            Self::Host(memory) => memory
                .try_slice_mut(range)
                .map(|view| f(&mut ViewMut::Host(view))),
        }
    }

    /// `from` を `dst` の `to` へ写す命令を `stream` に積む。待たない。
    pub(super) fn copy_to(
        &self,
        from: Range<usize>,
        dst: &mut Self,
        to: Range<usize>,
        stream: &Arc<CudaStream>,
        context: &DeviceContext,
    ) -> Option<Result<(), DriverFailure>> {
        if let (Self::Placed(src), Self::Placed(dst)) = (self, &*dst)
            && Arc::ptr_eq(&src.region, &dst.region)
        {
            return copy_in_region(src, from, dst, to, stream, context);
        }
        self.read(from, |src| {
            dst.write(to, |target| {
                context.after_record(|| stream.memcpy_dtod(src, target))
            })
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

/// 同じ領域の 2 つの場所の間で写す。領域の錠は 1 つなので、1 度だけ取って 2 つに分ける。
fn copy_in_region(
    src: &PlacedMemory,
    from: Range<usize>,
    dst: &PlacedMemory,
    to: Range<usize>,
    stream: &Arc<CudaStream>,
    context: &DeviceContext,
) -> Option<Result<(), DriverFailure>> {
    let (from, to) = (src.within(from)?, dst.within(to)?);
    let mid = split_point(&from, &to)?;
    let mut region = dst.lock_for_write();
    let (mut low, mut high) = region.try_split_at_mut(mid)?;
    let after = |range: Range<usize>| range.start - mid..range.end - mid;
    if to.start == mid {
        let view = low.try_slice(from)?;
        let mut target = high.try_slice_mut(after(to))?;
        Some(context.after_record(|| stream.memcpy_dtod(&view, &mut target)))
    } else {
        let view = high.try_slice(after(from))?;
        let mut target = low.try_slice_mut(to)?;
        Some(context.after_record(|| stream.memcpy_dtod(&view, &mut target)))
    }
}

#[cfg(test)]
mod tests {
    use super::{range_in_region, split_point};

    #[test]
    fn a_range_stays_inside_its_place() {
        assert_eq!(range_in_region(256, 64, 0..64), Some(256..320));
        assert_eq!(range_in_region(256, 64, 8..8), Some(264..264));
        assert_eq!(range_in_region(256, 64, 0..65), None);
        assert_eq!(range_in_region(256, 64, 65..65), None);
        #[allow(clippy::reversed_empty_ranges)]
        let reversed = 8..4;
        assert_eq!(range_in_region(256, 64, reversed), None);
        assert_eq!(range_in_region(usize::MAX, 2, 1..2), None);
    }

    #[test]
    fn a_copy_in_one_region_is_split_between_the_two_ranges() {
        assert_eq!(split_point(&(0..64), &(256..320)), Some(256));
        assert_eq!(split_point(&(256..320), &(0..64)), Some(256));
        assert_eq!(split_point(&(0..64), &(64..128)), Some(64));
        assert_eq!(split_point(&(0..64), &(63..127)), None);
        assert_eq!(split_point(&(0..64), &(0..64)), None);
    }
}
