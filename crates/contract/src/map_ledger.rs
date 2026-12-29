//! バッファの対応付けの状態と、ビューの貸し出しの数え（TASK-323・TASK-349・TASK-2648 のポインタ）。
//!
//! 下位の API は呼ばず、`unsafe` を持たない。
//!
//! 背後実装の `unsafe`（ビューのスライスを作る所。GL の `map_views`）は、この台帳の次の 2 つに拠る。変えるときは、
//! 背後実装の `// SAFETY:` も見直すこと。
//!
//! - 書き込み用の貸し出しは 1 つのバッファに同時に 1 つだけで、読み取り用と混ぜない。
//! - 貸し出しが戻るまで、そのバッファの項目を消さない（`is_lent` は、戻るまで真を返し続ける）。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{__BackendMapLender, MapMode, validate_map_alignment};
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

/// 対応付け 1 件の状態。
struct Mapping {
    /// `begin` が払い出す番号。解除の後に同じバッファを対応付け直したものと区別する。
    ticket: u64,
    mode: MapMode,
    offset: u64,
    len: u64,
    /// 使った投入の完了を待っている。ビューは貸さない。
    waiting: bool,
    /// 戻っていない読み取り用のビューの数。
    readers: u64,
    /// 書き込み用のビューが戻っていない。
    writer: bool,
    /// バッファが手放された。貸し出しが全部戻ったら項目を消す。
    released: bool,
}

impl Mapping {
    fn is_lent(&self) -> bool {
        self.writer || self.readers > 0
    }
}

#[derive(Default)]
struct MapState {
    /// バッファの `slot` から対応付けへの表。
    mappings: HashMap<u64, Mapping>,
    /// 貸し出しの番号から、slot と書き込み用かの組への表。
    loans: HashMap<u64, (u64, bool)>,
    /// 最後に払い出した番号。対応付けと貸し出しで共有し、使い回さない。
    last: u64,
}

impl MapState {
    fn issue(&mut self) -> Result<u64, ContractError> {
        self.last = self.last.checked_add(1).ok_or_else(|| {
            ContractError::InvalidArgument("mapping numbers are exhausted".into())
        })?;
        Ok(self.last)
    }
}

/// 対応付けと、ビューの貸し出しの数え。鍵 `slot` は背後実装が決める番号で、
/// バッファの表と解放の保留の一覧にある間、バッファごとに一意なもの。
///
/// ビューの戻し先は `Arc` で持つ（別のスレッドで落としてもよい）。下位の API の物は持たない。
/// 戻しは数えを減らすだけで、バッファの手放しは device の回収の点が行う。
/// 中の錠は葉で、持ったままほかの錠を取らない。
#[derive(Default)]
pub(crate) struct MapLedger {
    state: Mutex<MapState>,
}

impl MapLedger {
    fn lock(&self) -> MutexGuard<'_, MapState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 対応付けの待ちを始め、番号を返す。待ちの間か対応付け中なら `InvalidArgument`。
    pub(crate) fn begin(
        &self,
        slot: u64,
        mode: MapMode,
        offset: u64,
        len: u64,
    ) -> Result<u64, ContractError> {
        let mut state = self.lock();
        if state.mappings.contains_key(&slot) {
            return Err(ContractError::InvalidArgument(
                "buffer is already mapped or has a mapping pending".into(),
            ));
        }
        let ticket = state.issue()?;
        state.mappings.insert(
            slot,
            Mapping {
                ticket,
                mode,
                offset,
                len,
                waiting: true,
                readers: 0,
                writer: false,
                released: false,
            },
        );
        Ok(ticket)
    }

    /// 番号 `ticket` の待ちを終えて対応付け中にする。解除・手放しで消えていれば偽。
    pub(crate) fn complete(&self, slot: u64, ticket: u64) -> bool {
        match self.lock().mappings.get_mut(&slot) {
            Some(m) if m.ticket == ticket && !m.released => {
                m.waiting = false;
                true
            }
            _ => false,
        }
    }

    /// 番号 `ticket` の対応付けが、まだ待ちの間にあるか。待ちを終える前の仕事（読み戻し）をするかの判定が使う。
    #[cfg(all(
        any(feature = "backend-gl", feature = "backend-cuda"),
        not(target_arch = "wasm32")
    ))]
    pub(crate) fn is_waiting(&self, slot: u64, ticket: u64) -> bool {
        self.lock()
            .mappings
            .get(&slot)
            .is_some_and(|m| m.ticket == ticket && m.waiting && !m.released)
    }

    /// 番号 `ticket` の待ちを取り下げる。
    pub(crate) fn abort(&self, slot: u64, ticket: u64) {
        let mut state = self.lock();
        if state
            .mappings
            .get(&slot)
            .is_some_and(|m| m.ticket == ticket && m.waiting)
        {
            state.mappings.remove(&slot);
        }
    }

    /// 待ちの間と対応付け中は `InvalidArgument`。`upload`・`download_*` と投入が使う。
    pub(crate) fn check_not_mapped(&self, slot: u64) -> Result<(), ContractError> {
        if self.lock().mappings.contains_key(&slot) {
            return Err(ContractError::InvalidArgument(
                "buffer is mapped or has a mapping pending".into(),
            ));
        }
        Ok(())
    }

    /// 対応付けを解く。対応付けていなければ何もしない。ビューが戻っていなければ `InvalidArgument` で変えない。
    pub(crate) fn unmap(&self, slot: u64) -> Result<(), ContractError> {
        let mut state = self.lock();
        if state.mappings.get(&slot).is_some_and(Mapping::is_lent) {
            return Err(ContractError::InvalidArgument(
                "a view of the buffer is still alive".into(),
            ));
        }
        state.mappings.remove(&slot);
        Ok(())
    }

    /// 対応付けを照らしてから、ビューを 1 つ貸して番号を返す。
    ///
    /// 照らす順は、対応付け中で向きが合い、対応付けた範囲の中であること、整列、貸し出しの数え。
    /// 読み取り用は同時に複数、書き込み用は 1 つだけで、混ぜない。
    pub(crate) fn lend(
        &self,
        slot: u64,
        mode: MapMode,
        offset: u64,
        len: u64,
    ) -> Result<u64, ContractError> {
        let mut state = self.lock();
        let inside = state.mappings.get(&slot).is_some_and(|m| {
            !m.waiting
                && !m.released
                && m.mode == mode
                && offset >= m.offset
                && offset
                    .checked_add(len)
                    .zip(m.offset.checked_add(m.len))
                    .is_some_and(|(end, mapped_end)| end <= mapped_end)
        });
        if !inside {
            return Err(ContractError::InvalidArgument(
                "range is not inside a mapping of the requested direction".into(),
            ));
        }
        validate_map_alignment(offset, len)?;
        let writes = mode == MapMode::Write;
        let loan = state.issue()?;
        let Some(m) = state.mappings.get_mut(&slot) else {
            return Err(ContractError::InvalidArgument(
                "buffer is not mapped".into(),
            ));
        };
        if m.writer || (writes && m.readers > 0) {
            return Err(ContractError::InvalidArgument(
                "a conflicting view of the buffer is still alive".into(),
            ));
        }
        if writes {
            m.writer = true;
        } else {
            m.readers = m.readers.checked_add(1).ok_or_else(|| {
                ContractError::InvalidArgument("too many views of the buffer".into())
            })?;
        }
        state.loans.insert(loan, (slot, writes));
        Ok(loan)
    }

    /// バッファの手放し（`free`・`destroy`）で呼ぶ。ビューが戻っていなければ真を返し、
    /// 呼び出し側は実体の手放しを遅らせる。戻っていれば対応付けを消して偽を返す。
    pub(crate) fn discard(&self, slot: u64) -> bool {
        let mut state = self.lock();
        match state.mappings.get_mut(&slot) {
            Some(m) if m.is_lent() => {
                m.released = true;
                true
            }
            Some(_) => {
                state.mappings.remove(&slot);
                false
            }
            None => false,
        }
    }

    /// ビューが戻っていないか。実体を手放せるかの判定が使う。
    pub(crate) fn is_lent(&self, slot: u64) -> bool {
        self.lock()
            .mappings
            .get(&slot)
            .is_some_and(Mapping::is_lent)
    }
}

impl __BackendMapLender for MapLedger {
    /// 貸し出しを 1 つ戻す。知らない番号と戻し済みの番号では何もしない。panic しない。
    fn release(&self, loan: u64) {
        let mut state = self.lock();
        let Some((slot, writes)) = state.loans.remove(&loan) else {
            return;
        };
        let Some(m) = state.mappings.get_mut(&slot) else {
            return;
        };
        if writes {
            m.writer = false;
        } else {
            m.readers = m.readers.saturating_sub(1);
        }
        if m.released && !m.is_lent() {
            state.mappings.remove(&slot);
        }
    }
}

/// 対応付けの状態と貸し出しの数えの試験。device を使わない。
#[cfg(test)]
mod tests {
    use super::*;

    fn invalid<T>(r: Result<T, ContractError>) -> bool {
        matches!(r, Err(ContractError::InvalidArgument(_)))
    }

    /// `slot` を対応付け中にする。
    fn mapped(ledger: &MapLedger, slot: u64, mode: MapMode) {
        let ticket = ledger.begin(slot, mode, 8, 16).expect("begin");
        assert!(ledger.complete(slot, ticket));
    }

    #[test]
    fn a_waiting_mapping_blocks_use_and_lends_nothing() {
        let ledger = MapLedger::default();
        let ticket = ledger.begin(1, MapMode::Read, 0, 8).expect("begin");
        assert!(invalid(ledger.check_not_mapped(1)));
        assert!(invalid(ledger.begin(1, MapMode::Read, 0, 8)));
        assert!(invalid(ledger.lend(1, MapMode::Read, 0, 8)));
        assert!(ledger.check_not_mapped(2).is_ok());
        ledger.abort(1, ticket);
        assert!(ledger.check_not_mapped(1).is_ok());
        assert!(!ledger.complete(1, ticket));
    }

    #[test]
    fn a_stale_ticket_does_not_complete_a_later_mapping() {
        let ledger = MapLedger::default();
        let first = ledger.begin(1, MapMode::Read, 0, 8).expect("begin");
        assert!(ledger.unmap(1).is_ok());
        let second = ledger.begin(1, MapMode::Read, 0, 8).expect("begin again");
        assert!(!ledger.complete(1, first));
        assert!(invalid(ledger.lend(1, MapMode::Read, 0, 8)));
        ledger.abort(1, first);
        assert!(ledger.complete(1, second));
        assert!(ledger.lend(1, MapMode::Read, 0, 8).is_ok());
    }

    #[cfg(all(feature = "backend-gl", not(target_arch = "wasm32")))]
    #[test]
    fn only_the_current_pending_ticket_is_waiting() {
        let ledger = MapLedger::default();
        let first = ledger.begin(1, MapMode::Read, 0, 8).expect("begin");
        assert!(ledger.is_waiting(1, first));
        assert!(!ledger.is_waiting(2, first));
        assert!(ledger.unmap(1).is_ok());
        assert!(!ledger.is_waiting(1, first));
        let second = ledger.begin(1, MapMode::Read, 0, 8).expect("begin again");
        assert!(!ledger.is_waiting(1, first));
        assert!(ledger.complete(1, second));
        assert!(!ledger.is_waiting(1, second));
    }

    #[test]
    fn views_are_checked_against_direction_range_and_alignment() {
        let ledger = MapLedger::default();
        mapped(&ledger, 1, MapMode::Read);
        assert!(invalid(ledger.lend(1, MapMode::Write, 8, 16)));
        assert!(invalid(ledger.lend(1, MapMode::Read, 0, 8)));
        assert!(invalid(ledger.lend(1, MapMode::Read, 16, 16)));
        assert!(invalid(ledger.lend(1, MapMode::Read, u64::MAX, 8)));
        assert!(invalid(ledger.lend(1, MapMode::Read, 12, 4)));
        assert!(invalid(ledger.lend(1, MapMode::Read, 8, 2)));
        assert!(invalid(ledger.lend(2, MapMode::Read, 8, 8)));
        assert!(!ledger.is_lent(1));
        assert!(ledger.lend(1, MapMode::Read, 16, 8).is_ok());
    }

    #[test]
    fn readers_share_and_a_writer_is_alone() {
        let ledger = MapLedger::default();
        mapped(&ledger, 1, MapMode::Read);
        let a = ledger.lend(1, MapMode::Read, 8, 8).expect("a");
        let b = ledger.lend(1, MapMode::Read, 8, 8).expect("b");
        assert!(invalid(ledger.unmap(1)));
        ledger.release(a);
        ledger.release(a);
        assert!(ledger.is_lent(1), "a returned number counts once");
        ledger.release(b);
        ledger.release(9999);
        assert!(!ledger.is_lent(1));
        assert!(ledger.unmap(1).is_ok());
        assert!(ledger.unmap(1).is_ok());

        mapped(&ledger, 1, MapMode::Write);
        let w = ledger.lend(1, MapMode::Write, 8, 8).expect("writer");
        assert!(invalid(ledger.lend(1, MapMode::Write, 16, 8)));
        ledger.release(w);
        assert!(ledger.lend(1, MapMode::Write, 8, 8).is_ok());
    }

    #[test]
    fn a_discarded_buffer_is_held_until_every_view_returns() {
        let ledger = MapLedger::default();
        mapped(&ledger, 1, MapMode::Read);
        let a = ledger.lend(1, MapMode::Read, 8, 8).expect("a");
        let b = ledger.lend(1, MapMode::Read, 8, 8).expect("b");
        assert!(ledger.discard(1));
        assert!(invalid(ledger.lend(1, MapMode::Read, 8, 8)));
        assert!(invalid(ledger.check_not_mapped(1)));
        ledger.release(a);
        assert!(ledger.is_lent(1));
        ledger.release(b);
        assert!(!ledger.is_lent(1));
        assert!(ledger.check_not_mapped(1).is_ok());

        mapped(&ledger, 2, MapMode::Write);
        assert!(!ledger.discard(2));
        assert!(ledger.check_not_mapped(2).is_ok());
        assert!(!ledger.discard(3));
    }

    #[test]
    fn a_view_returns_from_another_thread() {
        let ledger = std::sync::Arc::new(MapLedger::default());
        mapped(&ledger, 1, MapMode::Read);
        let loan = ledger.lend(1, MapMode::Read, 8, 8).expect("loan");
        let lender: std::sync::Arc<dyn __BackendMapLender> = ledger.clone();
        std::thread::spawn(move || lender.release(loan))
            .join()
            .expect("join");
        assert!(!ledger.is_lent(1));
    }
}
