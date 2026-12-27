//! 常駐の集合の帳簿。集合の中身・確定・投入への付与の数・合計の上限を、device に触れずに判定する（TASK-1824 のポインタ）。
//!
//! どの操作も、`Err` を返したときは帳簿を変えない。錠は持たず、中身を変える操作は `&mut self` を取る。

use std::collections::{BTreeMap, BTreeSet};

use crate::capability::BackendKind;
use crate::error::ContractError;

/// 確定で中身に足した資源と、外した資源。どちらも資源の識別子の昇順で、同じ資源は両方に入らない。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResidencyChange {
    /// 足した資源。
    pub added: Vec<u64>,
    /// 外した資源。
    pub removed: Vec<u64>,
}

/// 1 つの集合の中身。
#[derive(Debug, Default)]
struct Entry {
    /// 確定した資源。
    committed: BTreeSet<u64>,
    /// 次の確定の後の資源。
    next: BTreeSet<u64>,
}

/// 合計に数える単位。同じ単位は 1 回だけ数える。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Unit {
    /// 資源そのもの。
    Resource(u64),
    /// 資源を置いたブロック。
    Block(u64),
}

/// 1 つの device の、常駐の集合の帳簿。
#[derive(Debug, Default)]
pub struct ResidencyLedger {
    last_set: u64,
    sets: BTreeMap<u64, Entry>,
    /// 帳簿に入った資源を数える単位と、単位の大きさ（バイト）。
    sizes: BTreeMap<u64, (Unit, u64)>,
    limit: Option<u64>,
}

fn invalid(message: &str) -> ContractError {
    ContractError::InvalidArgument(message.into())
}

fn unknown_set() -> ContractError {
    invalid("residency set handle is not known to this device")
}

impl ResidencyLedger {
    /// 集合も上限も無い帳簿を作る。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 空の集合を足し、識別子を返す。識別子は 1 からで、使い回さない。尽きたら `AllocationFailed`。
    pub fn create_set(&mut self) -> Result<u64, ContractError> {
        let id = self
            .last_set
            .checked_add(1)
            .ok_or(ContractError::AllocationFailed { requested_bytes: 0 })?;
        self.last_set = id;
        self.sets.insert(id, Entry::default());
        Ok(id)
    }

    /// 集合を帳簿から外す。無ければ `false`。
    pub fn release_set(&mut self, set: u64) -> bool {
        let Some(entry) = self.sets.remove(&set) else {
            return false;
        };
        self.drop_unused_sizes(entry.committed.union(&entry.next).copied());
        true
    }

    /// `byte_len` バイトの資源を足す変更を保留する。既に入っている資源なら何も変えない。
    ///
    /// 表に無い集合は `InvalidArgument`。資源がどれかの集合の確定した中身か保留にある間は、前に渡した
    /// 大きさと違う大きさと、[`add_in_block`](Self::add_in_block) で足した資源も `InvalidArgument`。
    /// どの集合からも外れた資源の大きさは覚えていない。
    pub fn add(&mut self, set: u64, resource: u64, byte_len: u64) -> Result<(), ContractError> {
        self.stage(set, resource, (Unit::Resource(resource), byte_len))
    }

    /// `block_bytes` バイトのブロックに置いた資源を足す変更を保留する。既に入っている資源なら何も変えない。
    ///
    /// 合計には資源の大きさでなくブロックの大きさを入れ、同じブロックは、いくつの資源・集合があっても 1 回だけ数える。
    /// ブロックの番号は、資源の識別子と同じ値でも別のものとして扱う。
    ///
    /// 表に無い集合は `InvalidArgument`。資源がどれかの集合の確定した中身か保留にある間は、前と違うブロックと、
    /// [`add`](Self::add) で足した資源も `InvalidArgument`。同じブロックの資源がどれか 1 つでもある間は、
    /// 前に渡したブロックの大きさと違う大きさも `InvalidArgument`。
    pub fn add_in_block(
        &mut self,
        set: u64,
        resource: u64,
        block: u64,
        block_bytes: u64,
    ) -> Result<(), ContractError> {
        let unit = Unit::Block(block);
        if self
            .sizes
            .values()
            .any(|&(held, bytes)| held == unit && bytes != block_bytes)
        {
            return Err(invalid("residency block size does not match"));
        }
        self.stage(set, resource, (unit, block_bytes))
    }

    /// 資源を足す変更を保留する。帳簿にある資源の単位か大きさが違えば断る。
    fn stage(&mut self, set: u64, resource: u64, size: (Unit, u64)) -> Result<(), ContractError> {
        let entry = self.sets.get_mut(&set).ok_or_else(unknown_set)?;
        if self.sizes.get(&resource).is_some_and(|&held| held != size) {
            return Err(invalid("residency resource size does not match"));
        }
        self.sizes.insert(resource, size);
        entry.next.insert(resource);
        Ok(())
    }

    /// 資源を外す変更を保留する。入っていない資源なら何も変えない。表に無い集合は `InvalidArgument`。
    pub fn remove(&mut self, set: u64, resource: u64) -> Result<(), ContractError> {
        let entry = self.sets.get_mut(&set).ok_or_else(unknown_set)?;
        entry.next.remove(&resource);
        self.drop_unused_sizes([resource]);
        Ok(())
    }

    /// 保留した変更を確定し、確定した中身に足した資源と外した資源を返す。
    ///
    /// 確定の後の合計が上限を超えるか、合計があふれるなら `InvalidArgument` で、確定した中身も保留も変えない。
    pub fn commit(&mut self, set: u64) -> Result<ResidencyChange, ContractError> {
        let entry = self.sets.get(&set).ok_or_else(unknown_set)?;
        let change = ResidencyChange {
            added: entry.next.difference(&entry.committed).copied().collect(),
            removed: entry.committed.difference(&entry.next).copied().collect(),
        };
        let total = self.total_with(Some((set, &entry.next)))?;
        if self.limit.is_some_and(|limit| total > limit) {
            return Err(invalid("residency sets would exceed the residency limit"));
        }
        if let Some(entry) = self.sets.get_mut(&set) {
            entry.committed.clone_from(&entry.next);
        }
        self.drop_unused_sizes(change.removed.iter().copied());
        Ok(change)
    }

    /// 確定した中身の合計の上限（バイト）を変える。`None` は上限なし。
    ///
    /// 今の合計より小さい上限は `InvalidArgument` で、前の上限のまま。
    pub fn set_limit(&mut self, limit: Option<u64>) -> Result<(), ContractError> {
        if let Some(limit) = limit
            && self.committed_bytes()? > limit
        {
            return Err(invalid(
                "residency limit is below the committed residency sets",
            ));
        }
        self.limit = limit;
        Ok(())
    }

    /// 全集合の確定した中身の合計（バイト）。いくつの集合に入っていても、同じ資源と同じブロックは 1 回だけ数える。
    pub fn committed_bytes(&self) -> Result<u64, ContractError> {
        self.total_with(None)
    }

    /// 1 つの投入に付ける集合を照らし、同じ集合を 1 つにまとめた識別子を、最初に現れた順で返す。
    ///
    /// 表に無い集合は `InvalidArgument`、まとめた数が `capacity` を超えるなら `CapacityExceeded`。
    pub fn attach(
        &self,
        op: &'static str,
        backend: BackendKind,
        capacity: u32,
        sets: &[u64],
    ) -> Result<Vec<u64>, ContractError> {
        let mut seen = BTreeSet::new();
        let mut attached = Vec::new();
        for &set in sets {
            if !self.sets.contains_key(&set) {
                return Err(unknown_set());
            }
            if seen.insert(set) {
                attached.push(set);
            }
        }
        if u32::try_from(attached.len()).map_or(true, |n| n > capacity) {
            return Err(ContractError::CapacityExceeded {
                op,
                backend,
                capacity,
            });
        }
        Ok(attached)
    }

    /// 資源を全集合の確定した中身と保留から外し、確定した中身に入れていた集合の識別子を昇順で返す。
    ///
    /// ほかの資源の保留は確定しない。
    pub fn retire(&mut self, resource: u64) -> Vec<u64> {
        let mut held = Vec::new();
        for (&set, entry) in &mut self.sets {
            entry.next.remove(&resource);
            if entry.committed.remove(&resource) {
                held.push(set);
            }
        }
        self.sizes.remove(&resource);
        held
    }

    /// 確定した中身の合計。`replaced` があれば、その集合の中身を渡した中身に置き換えて数える。
    fn total_with(&self, replaced: Option<(u64, &BTreeSet<u64>)>) -> Result<u64, ContractError> {
        let mut units = BTreeSet::new();
        for (&set, entry) in &self.sets {
            let content = match replaced {
                Some((id, content)) if id == set => content,
                _ => &entry.committed,
            };
            units.extend(content.iter().filter_map(|r| self.sizes.get(r)));
        }
        units
            .iter()
            .try_fold(0_u64, |sum, (_, bytes)| sum.checked_add(*bytes))
            .ok_or_else(|| invalid("residency set sizes overflow"))
    }

    /// 渡した資源のうち、どの集合にも入っていないものの大きさを捨てる。
    fn drop_unused_sizes(&mut self, resources: impl IntoIterator<Item = u64>) {
        for resource in resources {
            let used = self
                .sets
                .values()
                .any(|e| e.committed.contains(&resource) || e.next.contains(&resource));
            if !used {
                self.sizes.remove(&resource);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exhausted_identifiers_fail_and_change_nothing() {
        let mut ledger = ResidencyLedger::new();
        let set = ledger.create_set().unwrap();
        ledger.last_set = u64::MAX;
        assert_eq!(
            ledger.create_set(),
            Err(ContractError::AllocationFailed { requested_bytes: 0 })
        );
        assert_eq!(ledger.last_set, u64::MAX);
        assert_eq!(ledger.sets.keys().copied().collect::<Vec<_>>(), [set]);
    }
}
