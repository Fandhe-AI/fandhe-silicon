//! managed のメモリ（`Unified` の置き場）の下位の呼び出し（TASK-1816 のポインタ）。
//!
//! この背後実装で、ホストからも指せるメモリを確保する `unsafe` は、この module に閉じる。確保した物は
//! [`ManagedSlice`] が持ち、この module の外からは、stream に積む命令に渡す view しか取れない。ホストの側の
//! 読み書きの口（`as_slice` ほか）は出さない。

use std::ops::Range;
use std::sync::Arc;

use cudarc::driver::{CudaContext, DriverError, UnifiedSlice, UnifiedView, UnifiedViewMut};

/// managed の確保 1 つ。落とすと解放する。
pub(super) struct ManagedSlice(UnifiedSlice<u8>);

impl ManagedSlice {
    /// 長さ（バイト）。
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    /// `range` を読む view。確保の外なら `None`。
    pub(super) fn try_slice(&self, range: Range<usize>) -> Option<UnifiedView<'_, u8>> {
        self.0.try_slice(range)
    }

    /// `range` へ書く view。確保の外なら `None`。
    pub(super) fn try_slice_mut(&mut self, range: Range<usize>) -> Option<UnifiedViewMut<'_, u8>> {
        self.0.try_slice_mut(range)
    }
}

/// `len` バイトの managed のメモリを、どの stream からも使える形で確保する。中身は決まらない。
///
/// 呼ぶ側は、返す前に全バイトを 0 にする。`len` は 0 でない。
pub(super) fn allocate_uninit(
    context: &Arc<CudaContext>,
    len: usize,
) -> Result<ManagedSlice, DriverError> {
    // cudarc の `alloc_unified` は、確保の前に context を結び付けない。
    context.bind_to_thread()?;
    // SAFETY: `u8` はどのビットの並びも有効な値なので、中身が決まらないことで不正な値はできない。要素の大きさは
    // 1 で、バイト数の掛け算はあふれない。返す型は、ホストの側の読み書きの口を出さない。
    let slice = unsafe { context.alloc_unified::<u8>(len, true) }?;
    Ok(ManagedSlice(slice))
}
