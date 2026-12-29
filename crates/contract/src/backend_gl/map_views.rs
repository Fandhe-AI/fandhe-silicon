//! GL の CPU 側のメモリと、そのビュー（TASK-2648 のポインタ）。
//!
//! ビューが指すのは `HostMemory` の中身だけで、GL のドライバーが返す番地は扱わない。GL は呼ばない。
//! この module の `unsafe` は、番地と長さからビューのスライスを作る所だけに置く。
//!
//! その根拠は、この module の中のことと、台帳（`crate::map_ledger`）と共通の crate のビューの型のことにある。
//! `HostMemory` の中の `Vec` と台帳は、外から触れない。
//!
//! - この module: 範囲は、貸す前に `Vec` の長さに照らす。貸している間は、ほかの参照を作る口（`bytes`・`bytes_mut`）を
//!   拒み、`HostMemory` を落としても `Vec` は解放せずに残す。
//! - 台帳: 書き込み用の貸し出しは 1 つだけで、貸し出しが戻るまで項目を消さない。
//! - `MappedRange`・`MappedRangeMut`: ビューは、自分の借用より長く生きる参照を渡さない。

use std::mem::MaybeUninit;
use std::sync::Arc;

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{MapMode, MappedRange, MappedRangeMut};

use crate::map_ledger::MapLedger;

/// バッファ 1 つの、大きさの変わらない CPU 側のメモリ。中身の番地は動かない。
pub(super) struct HostMemory {
    bytes: Vec<u8>,
    /// このメモリの貸し出しを数える台帳と、そこでのバッファの番号。作った後は替えない。
    maps: Arc<MapLedger>,
    buffer: u64,
}

/// ビューを貸している間に、メモリを触ろうとした。
fn lent() -> ContractError {
    ContractError::InvalidArgument("a view of the buffer is still alive".to_owned())
}

impl HostMemory {
    /// `bytes` を `buffer` の CPU 側のメモリにする。貸し出しは `maps` で数える。
    pub(super) fn new(bytes: Vec<u8>, maps: Arc<MapLedger>, buffer: u64) -> Self {
        Self {
            bytes,
            maps,
            buffer,
        }
    }

    /// 中身。ビューを貸している間は `InvalidArgument`。
    pub(super) fn bytes(&self) -> Result<&[u8], ContractError> {
        if self.maps.is_lent(self.buffer) {
            return Err(lent());
        }
        Ok(&self.bytes)
    }

    /// `bytes` の、書き換える版。
    pub(super) fn bytes_mut(&mut self) -> Result<&mut [u8], ContractError> {
        if self.maps.is_lent(self.buffer) {
            return Err(lent());
        }
        Ok(&mut self.bytes)
    }

    /// 大きさが 0 か。中身を読まないので、ビューを貸していても呼べる。
    pub(super) fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// バッファの `offset` から `len` バイトの、先頭の番地とバイト数。`origin` は、このメモリの先頭のバッファの中の位置。
    ///
    /// メモリの外なら `InvalidArgument`。番地を作るだけで、参照は作らないので、先に作ったビューは無効にならない。
    fn span(
        &mut self,
        origin: u64,
        offset: u64,
        len: u64,
    ) -> Result<(*mut u8, usize), ContractError> {
        let found = offset.checked_sub(origin).and_then(|start| {
            let start = usize::try_from(start).ok()?;
            let count = usize::try_from(len).ok()?;
            let end = start.checked_add(count)?;
            (end <= self.bytes.len()).then_some((start, count))
        });
        let Some((start, count)) = found else {
            return Err(ContractError::InvalidArgument(
                "range is outside the mapped memory".to_owned(),
            ));
        };
        Ok((self.bytes.as_mut_ptr().wrapping_add(start), count))
    }

    /// 読み取り用の向きで対応付けた範囲の中を貸す。`origin`・`offset` はバッファの中の位置。
    ///
    /// 返すビューの寿命にどれを選んでもよい。貸し出しが戻るまで中身は残り、ビューは自分の借用より長く生きる参照を渡さない。
    pub(super) fn lend<'a>(
        &mut self,
        origin: u64,
        offset: u64,
        len: u64,
    ) -> Result<MappedRange<'a>, ContractError> {
        // 失敗しうることは貸す前に済ませる。貸した後に失敗すると、貸し出しが戻らない。
        let (start, count) = self.span(origin, offset, len)?;
        let loan = self.maps.lend(self.buffer, MapMode::Read, offset, len)?;
        // SAFETY: `span` が `start` から `count` バイトを `Vec<u8>` の長さの中に照らしたので、null でなく、1 つの確保の
        // 中にある。全部のバイトは初期化済み（`Vec<u8>` の要素）。`Vec` は作った後に大きさを変えず、外へ出さない。
        // 貸し出しが戻るまで、(1) 台帳は書き込み用のビューを貸さず、(2) `bytes`・`bytes_mut` は参照を作らず、
        // (3) `Drop` は解放しない（台帳は、貸し出しのある対応付けを消さない）。貸し出しはビューの `Drop` だけが戻し、
        // ビューが渡す参照はビューの借用より長く生きない。
        let bytes: &'a [u8] = unsafe { std::slice::from_raw_parts(start, count) };
        Ok(MappedRange::__backend_new_lent(
            bytes,
            self.maps.clone(),
            loan,
        ))
    }

    /// 書き込み用の向きで対応付けた範囲の中を貸す。引数は `lend` と同じ。
    pub(super) fn lend_mut<'a>(
        &mut self,
        origin: u64,
        offset: u64,
        len: u64,
    ) -> Result<MappedRangeMut<'a>, ContractError> {
        let (start, count) = self.span(origin, offset, len)?;
        let loan = self.maps.lend(self.buffer, MapMode::Write, offset, len)?;
        // SAFETY: `start` と `count` の根拠は `lend` と同じ。書き込み用の貸し出しがある間、台帳は同じバッファのほかの
        // ビューを貸さず、`bytes`・`bytes_mut` も参照を作らないので、この範囲を指す Rust の参照はこの 1 つだけ。
        // 要素は `MaybeUninit<u8>` で、初期化の状態に前提を置かない（ビューの口は `u8` を書くだけで、未初期化の値は書けない）。
        let bytes: &'a mut [MaybeUninit<u8>] =
            unsafe { std::slice::from_raw_parts_mut(start.cast::<MaybeUninit<u8>>(), count) };
        Ok(MappedRangeMut::__backend_new_lent(
            bytes,
            self.maps.clone(),
            loan,
        ))
    }
}

impl Drop for HostMemory {
    /// 貸したままのビューがあれば、`Vec` を解放せずに残す。
    fn drop(&mut self) {
        if self.maps.is_lent(self.buffer) {
            std::mem::forget(std::mem::take(&mut self.bytes));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 番号 1 のバッファの、`len` バイトのメモリ。`offset` から `mapped` バイトを対応付けてある。
    fn mapped(mode: MapMode, len: usize, offset: u64, mapped: u64) -> HostMemory {
        let maps = Arc::new(MapLedger::default());
        let ticket = maps.begin(1, mode, offset, mapped).unwrap();
        assert!(maps.complete(1, ticket));
        HostMemory::new(vec![7; len], maps, 1)
    }

    #[test]
    fn a_memory_dropped_while_lent_is_not_freed() {
        let mut memory = mapped(MapMode::Read, 16, 0, 16);
        let view = memory.lend(0, 8, 8).unwrap();
        drop(memory);
        assert_eq!(view[..], [7; 8]);
    }

    #[test]
    fn a_range_outside_the_memory_is_refused_before_lending() {
        // 台帳の範囲の中でも、メモリの外は貸さない。
        let mut memory = mapped(MapMode::Write, 8, 0, 16);
        for (origin, offset, len) in [(0, 8, 8), (8, 0, 8), (0, 0, 16)] {
            assert!(memory.lend_mut(origin, offset, len).is_err());
        }
        assert!(!memory.maps.is_lent(1));
        assert_eq!(memory.bytes().unwrap(), [7; 8]);
    }

    #[test]
    fn the_memory_is_not_readable_while_a_view_is_alive() {
        let mut memory = mapped(MapMode::Write, 16, 0, 16);
        let mut view = memory.lend_mut(0, 0, 8).unwrap();
        assert!(memory.lend_mut(0, 8, 8).is_err());
        assert!(memory.bytes().is_err());
        assert!(memory.bytes_mut().is_err());
        view.copy_from_slice(&[1; 8]).unwrap();
        drop(view);
        assert_eq!(memory.bytes().unwrap()[..9], [1, 1, 1, 1, 1, 1, 1, 1, 7]);
    }
}
