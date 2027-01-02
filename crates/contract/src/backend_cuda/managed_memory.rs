//! managed のメモリ（`Unified` の置き場）の下位の呼び出し（TASK-1816 のポインタ）。
//!
//! この背後実装で、ホストからも指せるメモリを確保・移動・助言する `unsafe` は、この module に閉じる。確保した物は
//! [`ManagedSlice`] が持ち、この module の外からは、stream に積む命令に渡す view しか取れない。ホストの側の
//! 読み書きの口（`as_slice` ほか）は出さない。

use std::ops::Range;
use std::sync::Arc;

use cudarc::driver::sys::{CUmem_advise, CUmemLocation, CUmemLocationType_enum as LocationType};
use cudarc::driver::{
    CudaContext, CudaStream, DevicePtr, DriverError, UnifiedSlice, UnifiedView, UnifiedViewMut,
};
use fandhe_silicon_core::memory::{MemoryAdvice, MemoryLocation};

use super::library_call;
use super::status::DriverFailure;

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

/// `to` の側を指す、下位の API の場所。`ordinal` は device の番号。
fn location_of(to: MemoryLocation, ordinal: i32) -> CUmemLocation {
    match to {
        MemoryLocation::Device => CUmemLocation {
            type_: LocationType::CU_MEM_LOCATION_TYPE_DEVICE,
            id: ordinal,
        },
        MemoryLocation::Host => CUmemLocation {
            type_: LocationType::CU_MEM_LOCATION_TYPE_HOST,
            id: 0,
        },
    }
}

/// 助言を下位の API の値と場所に直す。知らない助言は `None`。
fn advice_of(advice: MemoryAdvice, ordinal: i32) -> Option<(CUmem_advise, CUmemLocation)> {
    let device = || location_of(MemoryLocation::Device, ordinal);
    match advice {
        MemoryAdvice::ReadMostly => Some((CUmem_advise::CU_MEM_ADVISE_SET_READ_MOSTLY, device())),
        MemoryAdvice::PreferredLocation(to) => Some((
            CUmem_advise::CU_MEM_ADVISE_SET_PREFERRED_LOCATION,
            location_of(to, ordinal),
        )),
        MemoryAdvice::AccessedByDevice => {
            Some((CUmem_advise::CU_MEM_ADVISE_SET_ACCESSED_BY, device()))
        }
        _ => None,
    }
}

/// `memory` の `range` を `to` の側へ移す命令を `stream` に積む。待たない。`range` が確保の外なら、何も積まずに `None`。
pub(super) fn prefetch(
    memory: &ManagedSlice,
    range: Range<usize>,
    to: MemoryLocation,
    stream: &CudaStream,
) -> Option<Result<(), DriverFailure>> {
    let view = memory.try_slice(range)?;
    let context = stream.context();
    if let Err(e) = context.bind_to_thread() {
        return Some(Err(e.into()));
    }
    let location = location_of(to, i32::try_from(context.ordinal()).ok()?);
    let (address, _record) = view.device_ptr(stream);
    // SAFETY: `address` から `view.len()` バイトは、`try_slice` が確かめた、生きている managed の確保 `memory` の中で、
    // 呼び出しの間は借用が確保を生かす。`stream` は同じ context の生きている stream。命令は中身を変えず、Rust の
    // 参照を作らない。解放は、この stream に後から積む印の完了か同期を確かめてからなので、積んだ命令が解放の後に
    // 触ることはない。下位の API の引数は範囲で、ここは確保の中に照らした範囲を渡す。
    // 旗の引数には 0 を渡す。
    let status = unsafe {
        library_call::cuMemPrefetchAsync_v2(address, view.len(), location, 0, stream.cu_stream())
    };
    Some(DriverFailure::check("cuMemPrefetchAsync_v2", status))
}

/// `memory` の `range` の使われ方を助言する。中身は動かさない。`range` が確保の外か、知らない助言なら `None`。
pub(super) fn advise(
    memory: &ManagedSlice,
    range: Range<usize>,
    advice: MemoryAdvice,
    stream: &CudaStream,
) -> Option<Result<(), DriverFailure>> {
    let view = memory.try_slice(range)?;
    let context = stream.context();
    if let Err(e) = context.bind_to_thread() {
        return Some(Err(e.into()));
    }
    let (advice, location) = advice_of(advice, i32::try_from(context.ordinal()).ok()?)?;
    let (address, _record) = view.device_ptr(stream);
    // SAFETY: `address` から `view.len()` バイトは、`try_slice` が確かめた、生きている managed の確保 `memory` の中で、
    // 呼び出しの間は借用が確保を生かす。助言は中身を変えず、Rust の参照を作らない。下位の API の引数は範囲で、
    // ここは確保の中に照らした範囲を渡す。
    let status = unsafe { library_call::cuMemAdvise_v2(address, view.len(), advice, location) };
    Some(DriverFailure::check("cuMemAdvise_v2", status))
}

#[cfg(test)]
mod tests {
    use super::*;

    // TASK-1816 のポインタ。
    #[test]
    fn each_advice_maps_to_its_set_value_and_location() {
        // 番号は 0 でない値にして、ホストの側の 0 と取り違えないようにする。
        const ORDINAL: i32 = 3;
        let device = (LocationType::CU_MEM_LOCATION_TYPE_DEVICE, ORDINAL);
        let host = (LocationType::CU_MEM_LOCATION_TYPE_HOST, 0);
        for (advice, value, location) in [
            (
                MemoryAdvice::ReadMostly,
                CUmem_advise::CU_MEM_ADVISE_SET_READ_MOSTLY,
                device,
            ),
            (
                MemoryAdvice::PreferredLocation(MemoryLocation::Device),
                CUmem_advise::CU_MEM_ADVISE_SET_PREFERRED_LOCATION,
                device,
            ),
            (
                MemoryAdvice::PreferredLocation(MemoryLocation::Host),
                CUmem_advise::CU_MEM_ADVISE_SET_PREFERRED_LOCATION,
                host,
            ),
            (
                MemoryAdvice::AccessedByDevice,
                CUmem_advise::CU_MEM_ADVISE_SET_ACCESSED_BY,
                device,
            ),
        ] {
            let got = advice_of(advice, ORDINAL).map(|(v, at)| (v, (at.type_, at.id)));
            assert_eq!(got, Some((value, location)), "{advice:?}");
        }
    }
}
