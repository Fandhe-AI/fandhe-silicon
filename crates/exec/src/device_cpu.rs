//! 経路が `Route::Cpu` に決まった入口が、device の buffer の列で計算する本体の置き場（`docs/spec/05-tasks.md` の TASK-260）。
//!
//! `Exec` の入口（`entry`）から呼ばれ、入力を下-1 の `download_blocking` で読み、`cpu` の関数で計算し、
//! 下-1 の `upload` で出力へ書き戻す。feature `native-blocking-wait` のビルドにだけ在る。
//!
//! - 入力を全部読み終えて計算してから、出力に 1 回だけ書く。途中で失敗したら出力に触れずに返る。
//! - 要素は buffer の先頭から、リトルエンディアンのバイト列として読み書きする。
//! - ハンドルの `size()`・`usage()` は読まない。持ち主・用途・範囲と、使用中の buffer を受けるかは下-1 が決め、その `Err` をそのまま返す。
//! - 下-1 の `queue()`・確保・解放は呼ばない。

use crate::length::{byte_len, subgroup_output_len};
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};

/// f16 の融合積和。`a`・`b`・`c` の先頭 `n` 要素を読み、`cpu::f16_fma` の結果を `out` の先頭 `n` 要素に書く。
///
/// 入口は 4 つの buffer の排他の借用を、この関数が戻るまで持つ。
pub(crate) fn f16_fma(
    device: &dyn Device,
    n: u64,
    [a, b, c]: [&BufferHandle; 3],
    out: &BufferHandle,
) -> Result<(), ContractError> {
    let columns = Columns::new(device);
    let a = columns.read(a, n, u16::from_le_bytes)?;
    let b = columns.read(b, n, u16::from_le_bytes)?;
    let c = columns.read(c, n, u16::from_le_bytes)?;
    let mut values = reserve(a.len())?;
    values.resize(a.len(), 0u16);
    crate::cpu::f16_fma(&a, &b, &c, &mut values);
    columns.write(out, &values, u16::to_le_bytes)
}

/// u32 の subgroup の総和。`x` の先頭 `n` 要素を読み、`cpu::subgroup_sum_u32` の結果を `out` の先頭に
/// 256 要素ごとに 1 つ書く。
/// 入口は 2 つの buffer の排他の借用を、この関数が戻るまで持つ。
pub(crate) fn subgroup_sum_u32(
    device: &dyn Device,
    n: u64,
    x: &BufferHandle,
    out: &BufferHandle,
) -> Result<(), ContractError> {
    let columns = Columns::new(device);
    let x = columns.read(x, n, u32::from_le_bytes)?;
    let mut sums = zeros(subgroup_output_len(n))?;
    crate::cpu::subgroup_sum_u32(&x, &mut sums);
    columns.write(out, &sums, u32::to_le_bytes)
}

/// f32 の subgroup の総和。`x` の先頭 `n` 要素を読み、`cpu::subgroup_sum_f32` の結果を `out` の先頭に
/// 256 要素ごとに 1 つ書く。非正規化数の判定は入口が済ませている。
/// 入口は 2 つの buffer の排他の借用を、この関数が戻るまで持つ。
pub(crate) fn subgroup_sum_f32(
    device: &dyn Device,
    n: u64,
    x: &BufferHandle,
    out: &BufferHandle,
) -> Result<(), ContractError> {
    let columns = Columns::new(device);
    let x = columns.read(x, n, f32::from_le_bytes)?;
    let mut sums = zeros(subgroup_output_len(n))?;
    crate::cpu::subgroup_sum_f32(&x, &mut sums);
    columns.write(out, &sums, f32::to_le_bytes)
}

/// atomic の f32 の加算。`x` の先頭 `n` 要素を読み、`cpu::atomic_add` の結果を `out` の先頭 `m` 要素に書く。
/// `out` の元の値は読まない。非正規化数の判定は入口が済ませている。
/// 入口は 2 つの buffer の排他の借用を、この関数が戻るまで持つ。
pub(crate) fn atomic_add(
    device: &dyn Device,
    n: u64,
    m: u64,
    x: &BufferHandle,
    out: &BufferHandle,
) -> Result<(), ContractError> {
    let columns = Columns::new(device);
    let x = columns.read(x, n, f32::from_le_bytes)?;
    let mut sums = zeros(m)?;
    crate::cpu::atomic_add(&x, &mut sums);
    columns.write(out, &sums, f32::to_le_bytes)
}

/// 1 つの device の buffer と host の列の間の移し。
struct Columns<'d> {
    memory: &'d dyn MemoryOps,
    backend: BackendKind,
}

impl<'d> Columns<'d> {
    fn new(device: &'d dyn Device) -> Self {
        Self {
            memory: device.memory(),
            backend: device.backend(),
        }
    }

    /// `src` の先頭から `count` 要素を読む。1 要素は `N` バイトで、`decode` が値にする。
    ///
    /// 返ったバイト列の長さが頼んだ長さと違えば `BackendFailure`（短い列を切り詰めて使わない）。
    /// host の列は読み出しが通った後に確保する。
    fn read<T, const N: usize>(
        &self,
        src: &BufferHandle,
        count: u64,
        decode: fn([u8; N]) -> T,
    ) -> Result<Vec<T>, ContractError> {
        let expected = byte_len(count, N as u64)?;
        let bytes = self.memory.download_blocking(src, 0, expected)?;
        if u64::try_from(bytes.len()) != Ok(expected) {
            return Err(ContractError::BackendFailure {
                op: "download_blocking",
                backend: self.backend,
                detail: format!("returned {} bytes, expected {expected}", bytes.len()),
            });
        }
        let (words, _) = bytes.as_chunks::<N>();
        let mut values = reserve(words.len())?;
        values.extend(words.iter().map(|word| decode(*word)));
        Ok(values)
    }

    /// `values` を `encode` で `N` バイトずつにし、`dst` の先頭へ 1 回の `upload` で書く。
    fn write<T: Copy, const N: usize>(
        &self,
        dst: &BufferHandle,
        values: &[T],
        encode: fn(T) -> [u8; N],
    ) -> Result<(), ContractError> {
        let mut bytes = reserve(values.len().saturating_mul(N))?;
        for value in values {
            bytes.extend_from_slice(&encode(*value));
        }
        self.memory.upload(dst, 0, &bytes)
    }
}

/// `len` 要素ぶんの空の列を確保する。確保できなければ `AllocationFailed`。
pub(crate) fn reserve<T>(len: usize) -> Result<Vec<T>, ContractError> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(len)
        .map_err(|_| ContractError::AllocationFailed {
            requested_bytes: (len as u64).saturating_mul(size_of::<T>() as u64),
        })?;
    Ok(values)
}

/// 既定の値（0）が `count` 個の列を作る。`usize` に入らない数と、確保できない数は `AllocationFailed`。
fn zeros<T: Clone + Default>(count: u64) -> Result<Vec<T>, ContractError> {
    let len = usize::try_from(count).map_err(|_| ContractError::AllocationFailed {
        requested_bytes: count.saturating_mul(size_of::<T>() as u64),
    })?;
    let mut values = reserve(len)?;
    values.resize(len, T::default());
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_allocation_failure_is_an_error() {
        assert_eq!(
            reserve::<u16>(usize::MAX),
            Err(ContractError::AllocationFailed {
                requested_bytes: (usize::MAX as u64).saturating_mul(2),
            })
        );
        assert!(reserve::<u16>(4).is_ok_and(|v| v.is_empty() && v.capacity() >= 4));
        assert_eq!(
            zeros::<f32>(u64::MAX / 4),
            Err(ContractError::AllocationFailed {
                requested_bytes: u64::MAX / 4 * 4,
            })
        );
        assert_eq!(zeros::<u32>(3), Ok(vec![0; 3]));
    }
}
