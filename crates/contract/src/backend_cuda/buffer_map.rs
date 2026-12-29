//! バッファの対応付けで CPU に貸す写しと、その貸し出し（TASK-349 のポインタ）。
//!
//! CPU に貸すのは、バッファの範囲を写した host のメモリだけで、device のメモリは貸さない。
//! この型は driver を呼ばず、錠も自分の物だけを取る。ビューの安全は、この型の中だけで成り立つ。

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::mem::MaybeUninit;
use std::ops::Range;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{__BackendMapLender, MapMode, MappedRange, MappedRangeMut};

use crate::map_ledger::MapLedger;

/// `map_async` に渡された callback。
pub(super) type MapCallback = Box<dyn FnOnce(Result<(), ContractError>) + Send>;

/// 写しが届くのを待つ対応付け。
struct Waiting<D> {
    /// `MapLedger::begin` が返した番号。
    ticket: u64,
    mode: MapMode,
    offset: u64,
    /// 対応付ける長さ。届いた写しの長さと照らす。
    len: u64,
    device: D,
    callback: MapCallback,
}

/// 対応付け中のバッファの範囲の写し。
struct HostCopy<D> {
    /// 貸している間は長さも容量も変えない。貸し出しは、この領域の先頭からのポインタで行う。
    bytes: Vec<u8>,
    mode: MapMode,
    /// 写しの先頭の、バッファの先頭からの位置。
    offset: u64,
    /// バッファの実体。手放したバッファの実体を、ビューが全部戻るまで残すために持つ。
    _device: D,
}

impl<D> HostCopy<D> {
    /// バッファの先頭から数えた範囲を、写しの中の範囲に直す。
    fn part(&self, offset: u64, len: u64) -> Option<Range<usize>> {
        let start = usize::try_from(offset.checked_sub(self.offset)?).ok()?;
        let end = start.checked_add(usize::try_from(len).ok()?)?;
        (end <= self.bytes.len()).then_some(start..end)
    }
}

struct MapTable<D> {
    waiting: HashMap<u64, Waiting<D>>,
    copies: HashMap<u64, HostCopy<D>>,
}

/// `BufferMaps::begin_unmap` の結果。
pub(super) enum Unmapping {
    /// もう対応付けていない。
    Done,
    /// 番号 `ticket` の待ちを取り消した。callback には、錠を放してから拒否の値を渡す。
    Cancelled { callback: MapCallback, ticket: u64 },
    /// 書き込みの向きの写し。device のメモリへ書き戻し、その成否を `end_write_back` に渡す。
    WriteBack { bytes: Vec<u8>, offset: u64 },
}

/// device の対応付けの全部。鍵はバッファの識別子（device の中で使い回さない）。`D` はバッファの実体の持ち主。
///
/// ビューは戻し先としてこの値を `Arc` で持つので、落とさないビューが残れば、写しは device を落とした後も解放されない。
/// 写しの出し入れと貸し出しは `table` の錠の中で行い、`ledger` の錠はその内側でだけ取る。
/// 外した `D` と callback は、`table` の錠を放してから落とすか呼び手に返す（どちらの `Drop` もこの型に触れてよい）。
pub(super) struct BufferMaps<D> {
    table: Mutex<MapTable<D>>,
    ledger: MapLedger,
}

impl<D> Default for BufferMaps<D> {
    fn default() -> Self {
        Self {
            table: Mutex::new(MapTable {
                waiting: HashMap::new(),
                copies: HashMap::new(),
            }),
            ledger: MapLedger::default(),
        }
    }
}

impl<D> BufferMaps<D> {
    fn lock(&self) -> MutexGuard<'_, MapTable<D>> {
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 読み出しを始めてよいか。対応付けのための読み出しは、番号の対応付けがまだ待ちの間のときだけ。ほかの読み出しはいつも真。
    pub(super) fn wants_read(&self, id: u64, mapping: Option<u64>) -> bool {
        mapping.is_none_or(|ticket| self.ledger.is_waiting(id, ticket))
    }

    /// 待ちの間と対応付け中は `InvalidArgument`。
    pub(super) fn check_not_mapped(&self, id: u64) -> Result<(), ContractError> {
        self.ledger.check_not_mapped(id)
    }

    /// 対応付けの待ちを始めて番号を返す。成功したときだけ `callback` を引き取る。
    pub(super) fn begin(
        &self,
        id: u64,
        mode: MapMode,
        range: (u64, u64),
        device: D,
        callback: &mut Option<MapCallback>,
    ) -> Result<u64, ContractError> {
        let mut table = self.lock();
        let (offset, len) = range;
        let ticket = self.ledger.begin(id, mode, offset, len)?;
        let Some(callback) = callback.take() else {
            self.ledger.abort(id, ticket);
            return Err(ContractError::InvalidArgument(
                "the callback was already taken".into(),
            ));
        };
        table.waiting.insert(
            id,
            Waiting {
                ticket,
                mode,
                offset,
                len,
                device,
                callback,
            },
        );
        Ok(ticket)
    }

    /// 番号 `ticket` の待ちに結果を渡し、callback と渡す値を返す。取り消した待ちと、もう終えた待ちでは `None`。
    ///
    /// callback はここか `begin_unmap`・`release`・`clear` の 1 か所でしか取り出せないので、呼ばれるのは 1 回だけになる。
    /// 写しの長さが対応付ける長さと違えば、対応付けを消して失敗の値を渡す。
    pub(super) fn settle(
        &self,
        id: u64,
        ticket: u64,
        result: Result<Vec<u8>, ContractError>,
    ) -> Option<(MapCallback, Result<(), ContractError>)> {
        // 使わなかった `D` の受け皿。錠より先に宣言して、錠を放した後に落とす。
        let _unused;
        let mut table = self.lock();
        let Entry::Occupied(waiting) = table.waiting.entry(id) else {
            return None;
        };
        if waiting.get().ticket != ticket {
            return None;
        }
        let Waiting {
            mode,
            offset,
            len,
            device,
            callback,
            ..
        } = waiting.remove();
        // 長さの違う写しを持つと、解除の書き戻しが対応付けた範囲の外まで送る。
        let bytes = result.and_then(|bytes| {
            if u64::try_from(bytes.len()) == Ok(len) {
                Ok(bytes)
            } else {
                Err(wrong_length())
            }
        });
        let bytes = match bytes {
            Ok(bytes) => bytes,
            Err(e) => {
                self.ledger.abort(id, ticket);
                _unused = device;
                return Some((callback, Err(e)));
            }
        };
        // 貸しているかもしれない写しを置き換えない。
        let Entry::Vacant(place) = table.copies.entry(id) else {
            self.ledger.abort(id, ticket);
            _unused = device;
            return Some((callback, Err(cancelled_map())));
        };
        if !self.ledger.complete(id, ticket) {
            _unused = device;
            return Some((callback, Err(cancelled_map())));
        }
        place.insert(HostCopy {
            bytes,
            mode,
            offset,
            _device: device,
        });
        Some((callback, Ok(())))
    }

    /// 対応付けの解除を始める。ビューが戻っていなければ `InvalidArgument` で何も変えない。
    ///
    /// 書き込みの向きの写しは所有ごと渡す。戻すまでの間は貸す写しが無いので、ビューは貸さない。
    pub(super) fn begin_unmap(&self, id: u64) -> Result<Unmapping, ContractError> {
        let mut table = self.lock();
        if let Some(waiting) = table.waiting.remove(&id) {
            self.ledger.abort(id, waiting.ticket);
            drop(table);
            return Ok(Unmapping::Cancelled {
                callback: waiting.callback,
                ticket: waiting.ticket,
            });
        }
        if self.ledger.is_lent(id) {
            return Err(ContractError::InvalidArgument(
                "a view of the buffer is still alive".into(),
            ));
        }
        let Some(copy) = table.copies.remove(&id) else {
            // 対応付けが残っていて写しが無いのは、別の呼び出しが書き戻している間だけ。
            return self
                .ledger
                .check_not_mapped(id)
                .map(|()| Unmapping::Done)
                .map_err(|_| ContractError::InvalidArgument("buffer is being unmapped".into()));
        };
        let ended = match copy.mode {
            MapMode::Write => Ok(()),
            MapMode::Read => self.ledger.unmap(id),
        };
        drop(table);
        ended?;
        Ok(match copy.mode {
            MapMode::Write => Unmapping::WriteBack {
                bytes: copy.bytes,
                offset: copy.offset,
            },
            MapMode::Read => Unmapping::Done,
        })
    }

    /// 書き戻しの成否 `sent` を受けて解除を終える。成功なら対応付けを消す。
    ///
    /// 失敗なら写しを戻して対応付け中のままにし、その失敗を返す。その間に手放されていれば写しを捨てる。
    pub(super) fn end_write_back(
        &self,
        id: u64,
        bytes: Vec<u8>,
        offset: u64,
        device: Option<D>,
        sent: Result<(), ContractError>,
    ) -> Result<(), ContractError> {
        let mut table = self.lock();
        if sent.is_ok() {
            return self.ledger.unmap(id);
        }
        // `device` を動かすのは条件の最後だけ。戻さないときは、引数として錠の後に落ちる。
        if self.ledger.check_not_mapped(id).is_err()
            && let Entry::Vacant(place) = table.copies.entry(id)
            && let Some(device) = device
        {
            place.insert(HostCopy {
                bytes,
                mode: MapMode::Write,
                offset,
                _device: device,
            });
        }
        sent
    }

    /// バッファの手放し（`free`・`destroy`）で呼ぶ。待ちがあれば取り消して callback を返す。
    ///
    /// ビューを貸していなければ写しを消す。貸していれば残し、全部戻った後の `sweep` が消す。
    pub(super) fn release(&self, id: u64) -> Option<MapCallback> {
        let mut table = self.lock();
        let waiting = table.waiting.remove(&id);
        let removed = if self.ledger.discard(id) {
            None
        } else {
            table.copies.remove(&id)
        };
        drop(table);
        drop(removed);
        waiting.map(|waiting| waiting.callback)
    }

    /// 手放したバッファの写しのうち、ビューが全部戻ったものを消す。回収の点が呼ぶ。
    pub(super) fn sweep(&self) {
        let mut table = self.lock();
        let removed: Vec<_> = table
            .copies
            .extract_if(|id, _| self.ledger.check_not_mapped(*id).is_ok())
            .collect();
        drop(table);
        drop(removed);
    }

    /// device の `Drop` で呼ぶ。待ちと、ビューを貸していない写しを全部消し、バッファの実体の持ち分を手放す。
    /// 残っていた待ちの callback を返す。呼び手が、錠を持たずに 1 回ずつ呼ぶ。
    ///
    /// 残すのは、落とさないビューが指す写しだけ。その写しは、ビューが持つ `Arc` と一緒に残り続ける。
    #[must_use]
    pub(super) fn clear(&self) -> Vec<MapCallback> {
        let mut table = self.lock();
        let waiting: Vec<_> = table.waiting.drain().collect();
        for (id, waiting) in &waiting {
            self.ledger.abort(*id, waiting.ticket);
        }
        let removed: Vec<_> = table
            .copies
            .extract_if(|id, _| !self.ledger.is_lent(*id))
            .collect();
        drop(table);
        drop(removed);
        waiting
            .into_iter()
            .map(|(_, waiting)| waiting.callback)
            .collect()
    }
}

impl<D: Send + 'static> BufferMaps<D> {
    /// 読み取り用のビューを 1 つ貸す。`offset` はバッファの先頭から数える。
    pub(super) fn lend<'a>(
        self: &'a Arc<Self>,
        id: u64,
        offset: u64,
        len: u64,
    ) -> Result<MappedRange<'a>, ContractError> {
        let (pointer, count, loan) = {
            let table = self.lock();
            let loan = self.ledger.lend(id, MapMode::Read, offset, len)?;
            let part = table
                .copies
                .get(&id)
                .and_then(|copy| copy.bytes.get(copy.part(offset, len)?));
            let Some(part) = part else {
                self.ledger.release(loan);
                return Err(missing_copy());
            };
            (part.as_ptr(), part.len(), loan)
        };
        // SAFETY: `pointer` と `count` は、写しの `Vec<u8>` の初期化済みの要素の中の部分スライスから取ったので、null でなく、
        // 整列と長さと 1 つの確保の中にあることが成り立つ。`loan` が戻るまで、この領域は解放も移動も書き込みもされない。
        // (1) 写しを外すか所有ごと渡すのは `begin_unmap`・`release`・`sweep`・`clear` だけで、どれも `table` の錠の中で、`ledger` が
        // 貸し出し中と答える間は外さない。(2) `settle` と `end_write_back` は空いた場所にだけ入れ、置き換えない。(3) 写しの要素への可変の参照を作るのは
        // `lend_mut` だけで、読み取り用を貸している間は `ledger` が断る。表の再配置は `Vec` の値を動かすだけで、領域は動かさない。
        // `loan` を戻すのは、ここで作るビューの `Drop` だけである。落とさないビューは `Arc` を持ち続け、この値と写しは device を
        // 落とした後も残る。返す寿命は `self` の借用に結ぶ。
        let bytes: &'a [u8] = unsafe { std::slice::from_raw_parts(pointer, count) };
        let lender: Arc<dyn __BackendMapLender> = self.clone();
        Ok(MappedRange::__backend_new_lent(bytes, lender, loan))
    }

    /// 書き込み用のビューを貸す。同じバッファのほかのビューが戻っていなければ `InvalidArgument`。
    pub(super) fn lend_mut<'a>(
        self: &'a Arc<Self>,
        id: u64,
        offset: u64,
        len: u64,
    ) -> Result<MappedRangeMut<'a>, ContractError> {
        let (pointer, count, loan) = {
            let mut table = self.lock();
            // 可変の参照を作る前に数える。ほかのビューが生きていれば、ここで断る。
            let loan = self.ledger.lend(id, MapMode::Write, offset, len)?;
            let part = table.copies.get_mut(&id).and_then(|copy| {
                let range = copy.part(offset, len)?;
                copy.bytes.get_mut(range)
            });
            let Some(part) = part else {
                self.ledger.release(loan);
                return Err(missing_copy());
            };
            (part.as_mut_ptr(), part.len(), loan)
        };
        let pointer = pointer.cast::<MaybeUninit<u8>>();
        // SAFETY: 位置・長さ・生きている間の根拠は `lend` と同じ。排他は `ledger` の数えに置く。`loan` が戻るまで、同じバッファの
        // ビューは読み取り用も書き込み用も貸さず、写しの要素に触れる道は無いので、この範囲を指す参照はこの 1 つだけである。
        // 要素は `MaybeUninit<u8>` で `u8` と大きさと整列が同じ。ビューは `u8` の書き込みしか出さないので、初期化済みのまま残る。
        let bytes: &'a mut [MaybeUninit<u8>] =
            unsafe { std::slice::from_raw_parts_mut(pointer, count) };
        let lender: Arc<dyn __BackendMapLender> = self.clone();
        Ok(MappedRangeMut::__backend_new_lent(bytes, lender, loan))
    }
}

impl<D: Send> __BackendMapLender for BufferMaps<D> {
    /// 数えを戻すだけ。写しもバッファの実体も、ここでは落とさない。
    fn release(&self, loan: u64) {
        self.ledger.release(loan);
    }
}

/// 対応付けの読み出しの項目や領域の写しを手に持っている数の、番号ごとの表。
///
/// 持つ側は、元の表から取り出すときに `hold` で自分の番号の数を足し、戻すか終えた後に `HeldRead` を落とす。
/// 取り消し（`take_cancelled`）は、自分の番号の数が 0 になるのだけを待つ。ほかの操作はこの表で待たない。
/// 持ったまま利用者の callback を呼ばないので、callback の中の取り消しは自分を待たない。
/// 錠の順は、項目の一覧、この表。
#[derive(Default)]
pub(super) struct MapReads {
    state: Mutex<HeldState>,
    released: Condvar,
}

#[derive(Default)]
struct HeldState {
    held: BTreeMap<u64, usize>,
    /// 取り消しの途中の番号。新しく持たせない。
    cancelling: BTreeSet<u64>,
    /// 試験専用。取り消しが待ちに入った番号。
    #[cfg(test)]
    parked: BTreeSet<u64>,
}

/// 手に持っている 1 件。落とすと数を減らし、取り消しの待ちを起こす。番号の無い読み出しは数えない。
pub(super) struct HeldRead<'a> {
    reads: &'a MapReads,
    mapping: Option<u64>,
}

impl Drop for HeldRead<'_> {
    fn drop(&mut self) {
        let Some(ticket) = self.mapping else {
            return;
        };
        let mut state = self.reads.lock();
        if let Some(count) = state.held.get_mut(&ticket) {
            *count -= 1;
            if *count == 0 {
                state.held.remove(&ticket);
                self.reads.released.notify_all();
            }
        }
    }
}

impl MapReads {
    fn lock(&self) -> MutexGuard<'_, HeldState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 番号 `mapping` の読み出しを手に持つ。取り消しの途中の番号は `None`。待たない。
    pub(super) fn hold(&self, mapping: Option<u64>) -> Option<HeldRead<'_>> {
        if let Some(ticket) = mapping {
            let mut state = self.lock();
            if state.cancelling.contains(&ticket) {
                return None;
            }
            *state.held.entry(ticket).or_insert(0) += 1;
        }
        Some(HeldRead {
            reads: self,
            mapping,
        })
    }

    /// `items` から `wanted` の項目を、持った印を付けて取り出す。取り消しの途中の番号の項目は残す。待たない。
    ///
    /// 取り出しと数の足しは `items` の錠の中で行うので、取り消しが「一覧にも手元にも無い」と見る間は無い。
    pub(super) fn take_held<T>(
        &self,
        items: &Mutex<Vec<T>>,
        mapping_of: impl Fn(&T) -> Option<u64>,
        wanted: impl Fn(&T) -> bool,
    ) -> Vec<(T, HeldRead<'_>)> {
        let mut guard = items.lock().unwrap_or_else(PoisonError::into_inner);
        let mut taken = Vec::new();
        let mut kept = Vec::new();
        for item in std::mem::take(&mut *guard) {
            match wanted(&item)
                .then(|| self.hold(mapping_of(&item)))
                .flatten()
            {
                Some(held) => taken.push((item, held)),
                None => kept.push(item),
            }
        }
        *guard = kept;
        taken
    }

    /// 番号 `ticket` を持つ側が全部落とすのを待ち、`items` に残る番号 `ticket` の項目を取り出す。
    ///
    /// 呼ぶ側は、台帳で取り消した後に、どの錠も持たずに呼ぶ。ほかの番号を持つ側は待たない。
    pub(super) fn take_cancelled<T>(
        &self,
        items: &Mutex<Vec<T>>,
        ticket: u64,
        mapping_of: impl Fn(&T) -> Option<u64>,
    ) -> Vec<T> {
        let mut state = self.lock();
        state.cancelling.insert(ticket);
        while state.held.contains_key(&ticket) {
            #[cfg(test)]
            state.parked.insert(ticket);
            state = self
                .released
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        drop(state);
        let taken = super::take_of_mapping(
            &mut items.lock().unwrap_or_else(PoisonError::into_inner),
            ticket,
            mapping_of,
        );
        self.lock().cancelling.remove(&ticket);
        taken
    }

    /// 試験専用。番号 `ticket` の取り消しが待ちに入ったか。
    #[cfg(test)]
    fn is_parked(&self, ticket: u64) -> bool {
        self.lock().parked.contains(&ticket)
    }
}

/// 待ちを取り消した対応付けの callback に渡す値。
pub(super) fn cancelled_map() -> ContractError {
    ContractError::InvalidArgument("map_async: the mapping was cancelled".into())
}

fn wrong_length() -> ContractError {
    ContractError::BackendFailure {
        op: "map_async",
        backend: BackendKind::Cuda,
        detail: "the copy length does not match the mapped range".into(),
    }
}

fn missing_copy() -> ContractError {
    ContractError::InvalidArgument("buffer is being unmapped".into())
}

/// 写しと貸し出しの試験。device を使わない。
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Weak;

    type Maps = Arc<BufferMaps<Arc<()>>>;

    fn invalid<T>(r: &Result<T, ContractError>) -> bool {
        matches!(r, Err(ContractError::InvalidArgument(_)))
    }

    fn ignore() -> Option<MapCallback> {
        Some(Box::new(|_| {}))
    }

    fn ramp() -> Vec<u8> {
        (0..32).collect()
    }

    fn begin(maps: &Maps, id: u64, mode: MapMode, device: &Arc<()>) -> u64 {
        maps.begin(id, mode, (8, 32), Arc::clone(device), &mut ignore())
            .expect("begin")
    }

    /// 識別子 `id` のバッファの 8 バイト目から 32 バイトを、0 から始まる連番の写しで対応付ける。
    fn mapped(maps: &Maps, id: u64, mode: MapMode, device: &Arc<()>) {
        let ticket = begin(maps, id, mode, device);
        let (_, value) = maps.settle(id, ticket, Ok(ramp())).expect("settle");
        assert_eq!(value, Ok(()));
    }

    #[test]
    fn a_view_counts_its_offset_from_the_start_of_the_buffer() {
        let maps = Maps::default();
        mapped(&maps, 1, MapMode::Read, &Arc::new(()));
        assert_eq!(&maps.lend(1, 8, 32).expect("all")[..], &ramp()[..]);
        let part = maps.lend(1, 24, 8).expect("part");
        assert_eq!(&part[..], &ramp()[16..24]);
        assert!(maps.lend(1, 40, 0).expect("empty").is_empty());
        for (offset, len) in [(0, 8), (32, 16), (48, 0), (u64::MAX - 7, 8)] {
            assert!(invalid(&maps.lend(1, offset, len).map(drop)));
        }
        assert!(invalid(&maps.lend_mut(1, 8, 32).map(drop)));
        assert!(invalid(&maps.lend(2, 8, 32).map(drop)));
    }

    #[test]
    fn written_bytes_come_back_when_the_mapping_ends() {
        let maps = Maps::default();
        mapped(&maps, 1, MapMode::Write, &Arc::new(()));
        assert!(invalid(&maps.lend(1, 8, 32).map(drop)));
        {
            let mut view = maps.lend_mut(1, 16, 8).expect("view");
            assert!(invalid(&maps.lend_mut(1, 24, 8).map(drop)));
            view.copy_from_slice(&[9; 8]).expect("copy");
        }
        let Ok(Unmapping::WriteBack { bytes, offset }) = maps.begin_unmap(1) else {
            panic!("a written mapping must be written back");
        };
        let mut expected = ramp();
        expected[8..16].fill(9);
        assert_eq!((&bytes, offset), (&expected, 8));
        assert_eq!(maps.end_write_back(1, bytes, offset, None, Ok(())), Ok(()));
        assert!(maps.check_not_mapped(1).is_ok());
        assert!(matches!(maps.begin_unmap(1), Ok(Unmapping::Done)));
    }

    #[test]
    fn a_failed_write_back_keeps_the_mapping_and_the_copy() {
        let maps = Maps::default();
        let failed = || Err(ContractError::InvalidArgument("write back".into()));
        let device = Arc::new(());
        mapped(&maps, 1, MapMode::Write, &device);
        let Ok(Unmapping::WriteBack { bytes, offset }) = maps.begin_unmap(1) else {
            panic!("a written mapping must be written back");
        };
        assert_eq!(Arc::strong_count(&device), 1);
        assert!(invalid(&maps.lend_mut(1, 8, 32).map(drop)));
        assert!(invalid(&maps.begin_unmap(1).map(drop)));
        assert!(invalid(&maps.check_not_mapped(1)));
        // 失敗した書き戻しの後は、同じ中身で対応付け中に戻る。
        let kept = Some(Arc::clone(&device));
        assert_eq!(
            maps.end_write_back(1, bytes, offset, kept, failed()),
            failed()
        );
        assert!(invalid(&maps.check_not_mapped(1)));
        drop(maps.lend_mut(1, 8, 32).expect("lent again"));
        let Ok(Unmapping::WriteBack { bytes, offset }) = maps.begin_unmap(1) else {
            panic!("the copy must be kept");
        };
        assert_eq!(bytes, ramp());
        // 書き戻しの間に手放したバッファの写しは戻さない。
        assert!(maps.release(1).is_none());
        let kept = Some(Arc::clone(&device));
        assert_eq!(
            maps.end_write_back(1, bytes, offset, kept, failed()),
            failed()
        );
        assert_eq!(Arc::strong_count(&device), 1);
    }

    #[test]
    fn a_lent_copy_is_neither_replaced_nor_removed() {
        let maps = Maps::default();
        let device = Arc::new(());
        let ticket = begin(&maps, 1, MapMode::Read, &device);
        assert!(invalid(&maps.lend(1, 8, 32).map(drop)));
        assert!(maps.settle(1, ticket + 1, Ok(vec![1; 32])).is_none());
        assert!(maps.settle(1, ticket, Ok(ramp())).is_some());
        let view = maps.lend(1, 8, 32).expect("view");
        assert!(maps.settle(1, ticket, Ok(vec![1; 32])).is_none());
        assert!(invalid(&maps.begin_unmap(1).map(drop)));
        maps.sweep();
        assert!(maps.release(1).is_none());
        maps.sweep();
        assert_eq!(&view[..], &ramp()[..]);
        assert_eq!(Arc::strong_count(&device), 2);
        // 写しと実体を落とすのは、ビューの `Drop` ではなく、その後の `sweep`。
        drop(view);
        assert_eq!(Arc::strong_count(&device), 2);
        maps.sweep();
        assert_eq!(Arc::strong_count(&device), 1);
    }

    #[test]
    fn a_released_buffer_without_views_drops_its_copy_at_once() {
        let maps = Maps::default();
        let device = Arc::new(());
        mapped(&maps, 1, MapMode::Write, &device);
        assert_eq!(Arc::strong_count(&device), 2);
        assert!(maps.release(1).is_none());
        assert_eq!(Arc::strong_count(&device), 1);
        assert!(maps.check_not_mapped(1).is_ok());
    }

    #[test]
    fn a_waiting_mapping_ends_once() {
        let maps = Maps::default();
        let device = Arc::new(());
        let (sender, received) = std::sync::mpsc::channel();
        let mut callback: Option<MapCallback> =
            Some(Box::new(move |r| sender.send(r).expect("send")));
        let ticket = maps
            .begin(
                1,
                MapMode::Read,
                (8, 32),
                Arc::clone(&device),
                &mut callback,
            )
            .expect("begin");
        let Ok(Unmapping::Cancelled { callback, .. }) = maps.begin_unmap(1) else {
            panic!("a waiting mapping must be cancelled");
        };
        assert!(maps.settle(1, ticket, Ok(ramp())).is_none());
        assert!(received.try_recv().is_err());
        callback(Err(cancelled_map()));
        assert_eq!(received.try_recv(), Ok(Err(cancelled_map())));
        let ticket = begin(&maps, 1, MapMode::Read, &device);
        assert!(maps.release(1).is_some());
        assert!(maps.settle(1, ticket, Ok(ramp())).is_none());
        let ticket = begin(&maps, 1, MapMode::Read, &device);
        let lost = ContractError::DeviceLost { generation: 3 };
        let (_, value) = maps.settle(1, ticket, Err(lost.clone())).expect("failed");
        assert_eq!(value, Err(lost));
        assert!(maps.check_not_mapped(1).is_ok());
        assert_eq!(Arc::strong_count(&device), 1);
    }

    #[test]
    fn an_unmapped_buffer_can_be_used_and_mapped_again() {
        let maps = Maps::default();
        let device = Arc::new(());
        mapped(&maps, 1, MapMode::Read, &device);
        assert!(matches!(maps.begin_unmap(1), Ok(Unmapping::Done)));
        assert!(maps.check_not_mapped(1).is_ok());
        assert_eq!(Arc::strong_count(&device), 1);
        assert!(invalid(&maps.lend(1, 8, 32).map(drop)));
        mapped(&maps, 1, MapMode::Read, &device);
        assert!(maps.lend(1, 8, 32).is_ok());
    }

    #[test]
    fn a_refused_begin_leaves_the_callback() {
        let maps = Maps::default();
        let device = Arc::new(());
        mapped(&maps, 1, MapMode::Read, &device);
        let mut callback = ignore();
        let again = maps.begin(1, MapMode::Read, (8, 8), device, &mut callback);
        assert!(invalid(&again));
        assert!(callback.is_some());
        assert!(maps.lend(1, 8, 32).is_ok());
    }

    /// 取り出した項目が持つ物。番号・領域の写し・読み出しの印。
    struct Item<'a> {
        ticket: u64,
        _slice: Arc<()>,
        _mark: super::super::ReadbackMark<'a>,
    }

    /// 止まらないことを確かめる待ちの期限。過ぎたら落とす。合否は時間の長さで決めない。
    const LIMIT: std::time::Duration = std::time::Duration::from_secs(20);

    #[test]
    fn cancelling_waits_only_for_holders_of_its_own_ticket() {
        use super::super::{ReadbackMark, ReadbackMarks};
        // 待ちが戻らない壊れ方でも落ちて終わるように、join は結果を受け取った後にだけ行い、使う物は手放さない。
        let reads: &'static MapReads = Box::leak(Box::default());
        let marks: &'static Mutex<ReadbackMarks> = Box::leak(Box::default());
        let slice = Arc::new(());
        let item = |ticket: u64| Item {
            ticket,
            _slice: Arc::clone(&slice),
            _mark: ReadbackMark::for_read(marks, ticket, Some(ticket)),
        };
        let items: &'static Mutex<Vec<Item<'static>>> =
            Box::leak(Box::new(Mutex::new(vec![item(1)])));
        let ticket_of = |item: &Item<'_>| Some(item.ticket);
        // 回収の側が番号 1 の項目を手に持つ。
        let mut held = reads.take_held(items, ticket_of, |_| true);
        assert_eq!(held.len(), 1);
        let (sender, returned) = std::sync::mpsc::channel();
        let first = std::thread::spawn(move || {
            let taken = reads.take_cancelled(items, 1, |item| Some(item.ticket));
            let count = taken.len();
            drop(taken);
            sender.send(count).expect("send");
        });
        // (a) 待ちに入るまで、戻らないことを見る。
        let started = std::time::Instant::now();
        while !reads.is_parked(1) {
            assert!(returned.try_recv().is_err(), "returned while held");
            assert!(started.elapsed() < LIMIT, "timed out");
            std::thread::yield_now();
        }
        assert!(returned.try_recv().is_err());
        // (c) その間も、別の番号の取り消しと、回収の取り出しは止まらない。
        items.lock().expect("items").push(item(2));
        items.lock().expect("items").push(item(3));
        let (other, done) = std::sync::mpsc::channel();
        let second = std::thread::spawn(move || {
            let cancelled = reads
                .take_cancelled(items, 3, |item| Some(item.ticket))
                .len();
            let collected = reads.take_held(items, |item| Some(item.ticket), |_| true);
            let tickets: Vec<_> = collected.iter().map(|(item, _)| item.ticket).collect();
            drop(collected);
            other.send((cancelled, tickets)).expect("send");
        });
        assert_eq!(done.recv_timeout(LIMIT), Ok((1, vec![2])));
        // 取り消しの途中の番号は、新しく持てない。
        assert!(reads.hold(Some(1)).is_none());
        // (b) 持つ側が項目を戻して落とすと戻り、項目を取り出す。
        let (item, guard) = held.pop().expect("held");
        items.lock().expect("items").push(item);
        drop(guard);
        assert_eq!(returned.recv_timeout(LIMIT), Ok(1));
        // 結果を受け取れた後なので、どちらも終わる。
        first.join().expect("first");
        second.join().expect("second");
        assert!(items.lock().expect("items").is_empty());
        assert_eq!(marks.lock().expect("marks").first_marked(&[1, 2, 3]), None);
        assert_eq!(Arc::strong_count(&slice), 1);
    }

    #[test]
    fn a_view_returns_from_another_thread() {
        let maps = Maps::default();
        mapped(&maps, 1, MapMode::Write, &Arc::new(()));
        let mut view = maps.lend_mut(1, 8, 32).expect("view");
        std::thread::scope(|scope| {
            scope.spawn(move || view.copy_from_slice(&[5; 32]).expect("copy"));
        });
        let Ok(Unmapping::WriteBack { bytes, .. }) = maps.begin_unmap(1) else {
            panic!("the view must be back");
        };
        assert_eq!(bytes, [5; 32]);
    }

    #[test]
    fn clearing_keeps_only_the_copies_that_are_lent() {
        let maps = Maps::default();
        let [waiting, mapped_only, lent] = [(); 3].map(Arc::new);
        begin(&maps, 1, MapMode::Read, &waiting);
        mapped(&maps, 2, MapMode::Write, &mapped_only);
        mapped(&maps, 3, MapMode::Read, &lent);
        let view = maps.lend(3, 8, 32).expect("view");
        assert_eq!(maps.clear().len(), 1);
        let counts = [&waiting, &mapped_only, &lent].map(Arc::strong_count);
        assert_eq!(counts, [1, 1, 2]);
        assert_eq!(&view[..], &ramp()[..]);
    }

    #[test]
    fn a_forgotten_view_keeps_the_copy_alive() {
        let maps = Maps::default();
        let device = Arc::new(());
        mapped(&maps, 1, MapMode::Read, &device);
        std::mem::forget(maps.lend(1, 8, 32).expect("view"));
        assert!(invalid(&maps.begin_unmap(1).map(drop)));
        assert!(maps.release(1).is_none());
        maps.sweep();
        let kept: Weak<_> = Arc::downgrade(&maps);
        drop(maps);
        assert!(kept.upgrade().is_some());
        assert_eq!(Arc::strong_count(&device), 2);
    }

    #[test]
    fn a_copy_of_another_length_ends_the_mapping_with_a_failure() {
        for len in [0, 31, 33] {
            let maps = Maps::default();
            let device = Arc::new(());
            let ticket = begin(&maps, 1, MapMode::Write, &device);
            let (_, value) = maps.settle(1, ticket, Ok(vec![0; len])).expect("settle");
            assert_eq!(value, Err(wrong_length()), "{len}");
            assert!(maps.check_not_mapped(1).is_ok());
            assert!(invalid(&maps.lend_mut(1, 8, 32).map(drop)));
            assert!(matches!(maps.begin_unmap(1), Ok(Unmapping::Done)));
            assert_eq!(Arc::strong_count(&device), 1);
        }
    }

    #[test]
    fn clearing_hands_back_the_callbacks_of_the_waiting_mappings() {
        let maps = Maps::default();
        let device = Arc::new(());
        let called = Arc::new(Mutex::new(0));
        for id in [1, 2] {
            let count = Arc::clone(&called);
            let mut callback: Option<MapCallback> = Some(Box::new(move |_| {
                *count.lock().expect("count") += 1;
            }));
            maps.begin(
                id,
                MapMode::Read,
                (8, 32),
                Arc::clone(&device),
                &mut callback,
            )
            .expect("begin");
        }
        let left = maps.clear();
        assert_eq!(*called.lock().expect("count"), 0);
        assert_eq!(left.len(), 2);
        for callback in left {
            callback(Err(cancelled_map()));
        }
        assert_eq!(*called.lock().expect("count"), 2);
        assert_eq!(Arc::strong_count(&device), 1);
        assert!(maps.check_not_mapped(1).is_ok());
        assert!(maps.clear().is_empty());
    }

    #[test]
    fn a_write_view_keeps_the_copy_from_being_ended_or_removed() {
        let maps = Maps::default();
        let device = Arc::new(());
        mapped(&maps, 1, MapMode::Write, &device);
        let mut view = maps.lend_mut(1, 8, 32).expect("view");
        assert!(invalid(&maps.begin_unmap(1).map(drop)));
        maps.sweep();
        assert!(maps.release(1).is_none());
        maps.sweep();
        assert!(maps.clear().is_empty());
        assert_eq!(Arc::strong_count(&device), 2);
        view.copy_from_slice(&[9; 32]).expect("still writable");
        drop(view);
        maps.sweep();
        assert_eq!(Arc::strong_count(&device), 1);
    }

    /// バッファの実体の代わり。落ちるときに、表の錠が空いていたかを控える。
    struct Probe {
        maps: Weak<BufferMaps<Probe>>,
        free: Arc<Mutex<Vec<bool>>>,
    }

    impl Drop for Probe {
        fn drop(&mut self) {
            if let Some(maps) = self.maps.upgrade() {
                let free = maps.table.try_lock().is_ok();
                self.free.lock().expect("log").push(free);
            }
        }
    }

    #[test]
    fn the_buffer_memory_is_dropped_outside_the_lock() {
        let maps = Arc::new(BufferMaps::<Probe>::default());
        let free: Arc<Mutex<Vec<bool>>> = Arc::default();
        let probe = || Probe {
            maps: Arc::downgrade(&maps),
            free: Arc::clone(&free),
        };
        let begin = |id, mode| {
            maps.begin(id, mode, (8, 32), probe(), &mut ignore())
                .expect("begin")
        };
        let mapped = |id, mode| {
            let ticket = begin(id, mode);
            drop(maps.settle(id, ticket, Ok(ramp())));
        };
        // 落ちた回数が 1 ずつ増えることで、どの道が落としたかを分ける。
        let dropped = |count: usize, path: &str| {
            let log = free.lock().expect("log");
            assert_eq!(log.len(), count, "{path}");
            assert!(log.iter().all(|free| *free), "{path}");
        };
        let ticket = begin(1, MapMode::Read);
        drop(maps.settle(1, ticket, Err(cancelled_map())));
        dropped(1, "settle with a failure");
        let ticket = begin(2, MapMode::Read);
        drop(maps.settle(2, ticket, Ok(Vec::new())));
        dropped(2, "settle with a wrong length");
        begin(3, MapMode::Read);
        drop(maps.begin_unmap(3));
        dropped(3, "unmap while waiting");
        mapped(4, MapMode::Read);
        drop(maps.begin_unmap(4));
        dropped(4, "unmap of a read mapping");
        mapped(5, MapMode::Write);
        drop(maps.begin_unmap(5));
        dropped(5, "unmap of a write mapping");
        // 書き戻しの間に手放すと、戻す先が無いので、渡した実体は捨てる。
        drop(maps.release(5));
        maps.end_write_back(5, ramp(), 8, Some(probe()), Err(cancelled_map()))
            .expect_err("the failure comes back");
        dropped(6, "write back after the mapping ended");
        begin(6, MapMode::Read);
        drop(maps.release(6));
        dropped(7, "release while waiting");
        mapped(7, MapMode::Read);
        drop(maps.release(7));
        dropped(8, "release of a mapping");
        mapped(8, MapMode::Read);
        let view = maps.lend(8, 8, 32).expect("view");
        drop(maps.release(8));
        drop(view);
        maps.sweep();
        dropped(9, "sweep");
        begin(9, MapMode::Read);
        mapped(10, MapMode::Read);
        drop(maps.clear());
        dropped(11, "clear");
    }

    /// ビューを値で受けて落とし、同じ関数の中で写しを解放する。ビューの型が参照を欄にそのまま持つと、引数の参照が
    /// 生きている間の解放になる（Miri が検出する形）。
    fn drop_then_sweep(maps: &Maps, view: MappedRange<'_>) {
        drop(view);
        maps.sweep();
    }

    /// `drop_then_sweep` の書き込み用。
    fn drop_then_sweep_mut(maps: &Maps, view: MappedRangeMut<'_>) {
        drop(view);
        maps.sweep();
    }

    #[test]
    fn a_view_passed_by_value_can_be_dropped_before_its_copy_is_swept() {
        let maps = Maps::default();
        let device = Arc::new(());
        mapped(&maps, 1, MapMode::Read, &device);
        let view = maps.lend(1, 8, 32).expect("view");
        assert!(maps.release(1).is_none());
        drop_then_sweep(&maps, view);
        assert_eq!(Arc::strong_count(&device), 1);

        mapped(&maps, 2, MapMode::Write, &device);
        let view = maps.lend_mut(2, 8, 32).expect("view");
        assert!(maps.release(2).is_none());
        drop_then_sweep_mut(&maps, view);
        assert_eq!(Arc::strong_count(&device), 1);
    }
}
