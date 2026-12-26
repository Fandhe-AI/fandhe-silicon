//! 区画の範囲の並びと、方針ごとの置き方・戻し方（非公開）。
//!
//! 範囲は `Live`・`Released`・`Zeroing` を経て戻される。空きは並びに載らない隙間として表し、
//! 並びに載っている間は次の `allocate` の候補にならない。位置・大きさの計算はすべて
//! `checked_*` で行い、あふれる候補は「入らない」として扱う。

use crate::error::ContractError;

/// 戻し方の種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReturnOrder {
    Linear,
    Stack,
    Ring,
    FirstFit,
}

/// 範囲の状態。`Retired` は戻す操作を終え、戻し方の順がそろうのを待つ印。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EntryState {
    Live,
    Released,
    Zeroing,
    Retired,
}

#[derive(Debug)]
struct Entry {
    id: u64,
    offset: u64,
    size: u64,
    state: EntryState,
}

impl Entry {
    fn end(&self) -> Option<u64> {
        self.offset.checked_add(self.size)
    }
}

/// 範囲の並び。Linear・Stack・Ring は取った順、FirstFit は位置の昇順に持つ。
/// `upper` は上端から積んだ範囲を取った順に持つ（位置は降順）。
#[derive(Debug)]
pub(crate) struct RangeSet {
    capacity: u64,
    order: ReturnOrder,
    entries: Vec<Entry>,
    upper: Vec<Entry>,
    next_id: u64,
}

fn align_up(value: u64, alignment: u64) -> Option<u64> {
    let mask = alignment - 1;
    value.checked_add(mask).map(|v| v & !mask)
}

fn foreign() -> ContractError {
    ContractError::InvalidArgument("range belongs to another table".to_string())
}

/// 整列が 0 でない 2 の冪かを照らす。
fn check_alignment(alignment: u64) -> Result<(), ContractError> {
    if !alignment.is_power_of_two() {
        return Err(ContractError::InvalidArgument(format!(
            "alignment must be a nonzero power of two: {alignment:?}"
        )));
    }
    Ok(())
}

/// 大きさと整列の引数を照らす。
fn check_request(size: u64, alignment: u64) -> Result<(), ContractError> {
    if size == 0 {
        return Err(ContractError::InvalidArgument(
            "allocation size must not be zero".to_string(),
        ));
    }
    check_alignment(alignment)?;
    if size.checked_add(alignment - 1).is_none() {
        return Err(ContractError::InvalidArgument(format!(
            "allocation range overflows: size {size:?}, alignment {alignment:?}"
        )));
    }
    Ok(())
}

impl RangeSet {
    pub(crate) fn new(capacity: u64, order: ReturnOrder) -> Self {
        Self {
            capacity,
            order,
            entries: Vec::new(),
            upper: Vec::new(),
            next_id: 1,
        }
    }

    /// 範囲を 1 つ取る。誤りのときは並びを変えない。
    pub(crate) fn allocate(
        &mut self,
        size: u64,
        alignment: u64,
    ) -> Result<(u64, u64), ContractError> {
        check_request(size, alignment)?;
        let (index, offset) =
            self.find_place(size, alignment)
                .ok_or(ContractError::AllocationFailed {
                    requested_bytes: size,
                })?;
        Ok((self.insert_live(index, offset, size), offset))
    }

    /// `[offset, offset + size)` を取る（`FirstFit` の並びだけ）。誤りのときは並びを変えない。
    ///
    /// 並びに載っている範囲は、どの状態でも重なりとして断る。
    pub(crate) fn allocate_at(
        &mut self,
        offset: u64,
        size: u64,
        alignment: u64,
    ) -> Result<u64, ContractError> {
        self.require_first_fit("placing at an offset")?;
        check_request(size, alignment)?;
        if !offset.is_multiple_of(alignment) {
            return Err(ContractError::InvalidArgument(format!(
                "offset {offset} is not a multiple of the alignment {alignment}"
            )));
        }
        let Some(end) = offset.checked_add(size).filter(|e| *e <= self.capacity) else {
            return Err(ContractError::InvalidArgument(format!(
                "range at offset {offset} of size {size} does not fit in {} bytes",
                self.capacity
            )));
        };
        let index = self.entries.partition_point(|e| e.offset < offset);
        let (before, after) = self.entries.split_at(index);
        let free = before
            .last()
            .is_none_or(|e| e.end().is_some_and(|e| e <= offset))
            && after.first().is_none_or(|e| end <= e.offset);
        if !free {
            return Err(ContractError::InvalidArgument(format!(
                "range at offset {offset} of size {size} overlaps a range that is not free"
            )));
        }
        Ok(self.insert_live(index, offset, size))
    }

    /// `alignment` の倍数に始まる、最も長い空きの大きさ（`FirstFit` の並びだけ）。無ければ 0。
    pub(crate) fn largest_free(&self, alignment: u64) -> Result<u64, ContractError> {
        self.require_first_fit("the largest free size")?;
        check_alignment(alignment)?;
        let starts = core::iter::once(Some(0)).chain(self.entries.iter().map(Entry::end));
        let ends = self
            .entries
            .iter()
            .map(|e| e.offset)
            .chain(core::iter::once(self.capacity));
        Ok(starts
            .zip(ends)
            .filter_map(|(start, end)| end.checked_sub(align_up(start?, alignment)?))
            .max()
            .unwrap_or(0))
    }

    fn require_first_fit(&self, what: &str) -> Result<(), ContractError> {
        if self.order == ReturnOrder::FirstFit {
            return Ok(());
        }
        Err(ContractError::InvalidArgument(format!(
            "{what} requires the long-lived strategy"
        )))
    }

    /// 生きている範囲を並びの `index` に足し、番号を返す。
    fn insert_live(&mut self, index: usize, offset: u64, size: u64) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        let entry = Entry {
            id,
            offset,
            size,
            state: EntryState::Live,
        };
        if index >= self.entries.len() {
            self.entries.push(entry);
        } else {
            self.entries.insert(index, entry);
        }
        id
    }

    /// `from` の状態の範囲を `to` へ進める。合う範囲が無いときは並びを変えない。
    pub(crate) fn advance(
        &mut self,
        id: u64,
        from: EntryState,
        to: EntryState,
    ) -> Result<(), ContractError> {
        match self
            .entries
            .iter_mut()
            .find(|e| e.id == id && e.state == from)
        {
            Some(entry) => {
                entry.state = to;
                Ok(())
            }
            None => Err(foreign()),
        }
    }

    /// 解放待ちの範囲の数。ゼロ化中と、ゼロ化を終えて順を待つ範囲は含まない。
    pub(crate) fn released_count(&self) -> u64 {
        self.entries
            .iter()
            .filter(|e| e.state == EntryState::Released)
            .count() as u64
    }

    /// ゼロ化を終えた範囲を戻す。戻し方の順がそろった分だけ空きになる。
    pub(crate) fn retire(&mut self, id: u64) -> Result<(), ContractError> {
        let Some(position) = self
            .entries
            .iter()
            .position(|e| e.id == id && e.state == EntryState::Zeroing)
        else {
            return Err(foreign());
        };
        if self.order == ReturnOrder::FirstFit {
            self.entries.remove(position);
            return Ok(());
        }
        if let Some(entry) = self.entries.get_mut(position) {
            entry.state = EntryState::Retired;
        }
        self.settle();
        Ok(())
    }

    /// 上端から範囲を 1 つ取る（`Stack` の並びだけ）。誤りのときは並びを変えない。
    pub(crate) fn allocate_upper(
        &mut self,
        size: u64,
        alignment: u64,
    ) -> Result<(u64, u64), ContractError> {
        if self.order != ReturnOrder::Stack {
            return Err(ContractError::InvalidArgument(
                "upper end requires the linear strategy".to_string(),
            ));
        }
        check_request(size, alignment)?;
        let failed = ContractError::AllocationFailed {
            requested_bytes: size,
        };
        let start = self
            .upper_floor()
            .checked_sub(size)
            .map(|v| v & !(alignment - 1))
            .ok_or_else(|| failed.clone())?;
        let lower_top = match self.entries.last() {
            None => 0,
            Some(last) => last.end().ok_or_else(|| failed.clone())?,
        };
        if start < lower_top {
            return Err(failed);
        }
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.upper.push(Entry {
            id,
            offset: start,
            size,
            state: EntryState::Live,
        });
        Ok((id, start))
    }

    /// 生きている範囲を直接戻す。`FirstFit` は直ちに空きにし、それ以外は印を付けて順を待つ。
    pub(crate) fn free(&mut self, id: u64) -> Result<(), ContractError> {
        if let Some(position) = self
            .entries
            .iter()
            .position(|e| e.id == id && e.state == EntryState::Live)
        {
            if self.order == ReturnOrder::FirstFit {
                self.entries.remove(position);
                return Ok(());
            }
            if let Some(entry) = self.entries.get_mut(position) {
                entry.state = EntryState::Retired;
            }
            self.settle();
            return Ok(());
        }
        if let Some(entry) = self
            .upper
            .iter_mut()
            .find(|e| e.id == id && e.state == EntryState::Live)
        {
            entry.state = EntryState::Retired;
            while self
                .upper
                .last()
                .is_some_and(|e| e.state == EntryState::Retired)
            {
                self.upper.pop();
            }
            return Ok(());
        }
        Err(foreign())
    }

    /// 上端の積みの底。上端が空なら容量。
    fn upper_floor(&self) -> u64 {
        self.upper.last().map_or(self.capacity, |e| e.offset)
    }

    /// `Retired` の範囲のうち、戻し方の順がそろった分を並びから外す。
    fn settle(&mut self) {
        match self.order {
            ReturnOrder::Linear => {
                if self.entries.iter().all(|e| e.state == EntryState::Retired) {
                    self.entries.clear();
                }
            }
            ReturnOrder::Stack => {
                while self
                    .entries
                    .last()
                    .is_some_and(|e| e.state == EntryState::Retired)
                {
                    self.entries.pop();
                }
            }
            ReturnOrder::Ring => {
                let k = self
                    .entries
                    .iter()
                    .take_while(|e| e.state == EntryState::Retired)
                    .count();
                self.entries.drain(..k);
            }
            ReturnOrder::FirstFit => {}
        }
    }

    /// 置く位置と、並びへ挿す添字を返す。
    fn find_place(&self, size: u64, alignment: u64) -> Option<(usize, u64)> {
        let len = self.entries.len();
        let fits = |start: u64, limit: u64| start.checked_add(size).is_some_and(|e| e <= limit);
        match self.order {
            ReturnOrder::Linear | ReturnOrder::Stack => {
                let start = match self.entries.last() {
                    None => 0,
                    Some(last) => align_up(last.end()?, alignment)?,
                };
                fits(start, self.upper_floor()).then_some((len, start))
            }
            ReturnOrder::Ring => {
                let (Some(oldest), Some(latest)) = (self.entries.first(), self.entries.last())
                else {
                    return fits(0, self.capacity).then_some((0, 0));
                };
                let after = align_up(latest.end()?, alignment);
                if latest.offset >= oldest.offset {
                    if let Some(start) = after
                        && fits(start, self.capacity)
                    {
                        return Some((len, start));
                    }
                    fits(0, oldest.offset).then_some((len, 0))
                } else {
                    let start = after?;
                    fits(start, oldest.offset).then_some((len, start))
                }
            }
            ReturnOrder::FirstFit => {
                let mut prev_end = 0u64;
                for (index, entry) in self.entries.iter().enumerate() {
                    if let Some(start) = align_up(prev_end, alignment)
                        && fits(start, entry.offset)
                    {
                        return Some((index, start));
                    }
                    prev_end = entry.end()?;
                }
                let start = align_up(prev_end, alignment)?;
                fits(start, self.capacity).then_some((len, start))
            }
        }
    }
}
