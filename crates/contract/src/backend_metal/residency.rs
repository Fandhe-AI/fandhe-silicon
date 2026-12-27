//! 常駐の集合の表（TASK-1824 のポインタ）。判定は `ResidencyLedger` に任せ、通った変更だけを背後の集合に当てる。
//!
//! Metal の型を持たないので、どの OS でも試験できる。錠は持たず、`backend_metal.rs` が錠の中で呼ぶ。
//! 投入が参照する資源が使えるかの判定には関わらない。

use std::collections::BTreeMap;

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::ResidencyLedger;

use super::{InFlightUses, PendingReleases};

/// 1 つの投入に付けられる集合の数。
pub(super) const MAX_SETS_PER_SUBMISSION: u32 = 32;

/// 背後の集合 1 つへの操作。`B` は集合に入れる資源の参照。
pub(super) trait NativeSet<B> {
    /// 資源を足す。`commit` まで効かない。
    fn add(&self, buffer: &B);
    /// 資源を外す。`commit` まで効かない。
    fn remove(&self, buffer: &B);
    /// 足し引きを効かせる。
    fn commit(&self);
    /// 同じ実体なら同じになる値。
    fn address(buffer: &B) -> usize;
}

/// 背後の集合と、そこに入れた資源。
pub(super) struct Backing<S, B> {
    set: S,
    /// 入れた資源。鍵は資源の slot。
    members: BTreeMap<u64, B>,
    /// 実体ごとの、入れた slot の数。取り込んだバッファは、違う slot が同じ実体を指しうる。
    shares: BTreeMap<usize, usize>,
}

impl<B, S: NativeSet<B>> Backing<S, B> {
    fn put(&mut self, slot: u64, buffer: B) {
        let share = self.shares.entry(S::address(&buffer)).or_insert(0);
        *share += 1;
        if *share == 1 {
            self.set.add(&buffer);
        }
        self.members.insert(slot, buffer);
    }

    /// 入っていなければ `false`。
    fn take(&mut self, slot: u64) -> bool {
        let Some(buffer) = self.members.remove(&slot) else {
            return false;
        };
        let address = S::address(&buffer);
        if let Some(share) = self.shares.get_mut(&address) {
            *share -= 1;
            if *share == 0 {
                self.shares.remove(&address);
                self.set.remove(&buffer);
            }
        }
        true
    }
}

/// 解放していない集合 1 つ。
struct Live<S, B> {
    backing: Backing<S, B>,
    /// 足す変更を保留している資源。鍵は資源の slot。
    staged: BTreeMap<u64, B>,
    /// この集合を付けた投入。
    uses: InFlightUses,
}

/// device の常駐の集合の表。
pub(super) struct ResidencyTable<S, B> {
    ledger: ResidencyLedger,
    live: BTreeMap<u64, Live<S, B>>,
    /// 解放したが、付けた投入が終わっていない集合。
    released: PendingReleases<Backing<S, B>>,
}

impl<B: Clone, S: NativeSet<B>> ResidencyTable<S, B> {
    pub(super) fn new() -> Self {
        Self {
            ledger: ResidencyLedger::new(),
            live: BTreeMap::new(),
            released: PendingReleases::new(),
        }
    }

    /// `make` で背後の集合を作り、識別子を返す。`make` の失敗はそのまま返し、表に残さない。
    pub(super) fn create(
        &mut self,
        make: impl FnOnce() -> Result<S, ContractError>,
    ) -> Result<u64, ContractError> {
        let id = self.ledger.create_set()?;
        let set = make().inspect_err(|_| {
            self.ledger.release_set(id);
        })?;
        self.live.insert(
            id,
            Live {
                backing: Backing {
                    set,
                    members: BTreeMap::new(),
                    shares: BTreeMap::new(),
                },
                staged: BTreeMap::new(),
                uses: InFlightUses::default(),
            },
        );
        Ok(id)
    }

    /// 資源を足す変更を保留する。
    pub(super) fn add(
        &mut self,
        set: u64,
        slot: u64,
        byte_len: u64,
        buffer: &B,
    ) -> Result<(), ContractError> {
        self.ledger.add(set, slot, byte_len)?;
        self.stage(set, slot, buffer);
        Ok(())
    }

    /// `region_len` バイトの領域に置いた資源を足す変更を保留する。合計には領域の全長を 1 回だけ数える。
    pub(super) fn add_in_region(
        &mut self,
        set: u64,
        slot: u64,
        region: u64,
        region_len: u64,
        buffer: &B,
    ) -> Result<(), ContractError> {
        self.ledger.add_in_block(set, slot, region, region_len)?;
        self.stage(set, slot, buffer);
        Ok(())
    }

    /// 帳簿が受けた資源の参照を、確定まで持つ。
    fn stage(&mut self, set: u64, slot: u64, buffer: &B) {
        if let Some(live) = self.live.get_mut(&set) {
            live.staged.insert(slot, buffer.clone());
        }
    }

    /// 資源を外す変更を保留する。
    pub(super) fn remove(&mut self, set: u64, slot: u64) -> Result<(), ContractError> {
        self.ledger.remove(set, slot)?;
        if let Some(live) = self.live.get_mut(&set) {
            live.staged.remove(&slot);
        }
        Ok(())
    }

    /// 保留した変更を確定し、背後の集合に当てる。断ったときは背後の集合を触らない。
    pub(super) fn commit(&mut self, set: u64) -> Result<(), ContractError> {
        let change = self.ledger.commit(set)?;
        let Some(live) = self.live.get_mut(&set) else {
            return Ok(());
        };
        let mut staged = std::mem::take(&mut live.staged);
        if change.added.is_empty() && change.removed.is_empty() {
            return Ok(());
        }
        for slot in change.removed {
            live.backing.take(slot);
        }
        for slot in change.added {
            if let Some(buffer) = staged.remove(&slot) {
                live.backing.put(slot, buffer);
            }
        }
        live.backing.set.commit();
        Ok(())
    }

    /// 解放したが、付けた投入が終わっていない集合の数。
    #[cfg(test)]
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(super) fn released_len(&self) -> usize {
        self.released.len()
    }

    /// 解放していない集合の、背後の集合。
    pub(super) fn native(&self, set: u64) -> Option<&S> {
        self.live.get(&set).map(|live| &live.backing.set)
    }

    /// 確定した中身の合計の上限を変える。
    pub(super) fn set_limit(&mut self, limit: Option<u64>) -> Result<(), ContractError> {
        self.ledger.set_limit(limit)
    }

    /// 投入に付ける集合を照らし、同じ集合を 1 つにまとめた識別子を返す。表は変えない。
    ///
    /// 表に無い集合は `InvalidArgument`、`MAX_SETS_PER_SUBMISSION` を超えるなら `CapacityExceeded`。
    pub(super) fn attach(&self, sets: &[u64]) -> Result<Vec<u64>, ContractError> {
        self.ledger.attach(
            "submit_with_residency_sets",
            BackendKind::Metal,
            MAX_SETS_PER_SUBMISSION,
            sets,
        )
    }

    /// 集合を付けた投入の番号を足す。確定の前に呼ぶ。
    pub(super) fn add_use(&mut self, set: u64, sequence: u64, is_finished: impl Fn(u64) -> bool) {
        if let Some(live) = self.live.get_mut(&set) {
            live.uses.add(sequence, is_finished);
        }
    }

    /// 集合を外す。付けた投入が終わっていれば背後の集合を返す（錠の外で落とす）。終わっていなければ回収まで持つ。
    #[must_use]
    pub(super) fn release(
        &mut self,
        set: u64,
        is_finished: impl Fn(u64) -> bool,
    ) -> Option<Backing<S, B>> {
        self.ledger.release_set(set);
        let live = self.live.remove(&set)?;
        if live.uses.in_use(is_finished) {
            self.released.push(live.uses, live.backing);
            return None;
        }
        Some(live.backing)
    }

    /// 解放した集合のうち、付けた投入が全部終わったものを外して返す（錠の外で落とす）。
    #[must_use]
    pub(super) fn take_finished(
        &mut self,
        is_finished: impl Fn(u64) -> bool,
    ) -> Vec<Backing<S, B>> {
        self.released.take_finished(is_finished)
    }

    /// 手放す資源を、解放した集合も含む全集合から外して確定する。ほかの保留は確定しない。
    pub(super) fn retire(&mut self, slot: u64) {
        self.ledger.retire(slot);
        for live in self.live.values_mut() {
            live.staged.remove(&slot);
            if live.backing.take(slot) {
                live.backing.set.commit();
            }
        }
        for (_, backing) in &mut self.released.items {
            if backing.take(slot) {
                backing.set.commit();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeSet;
    use std::rc::Rc;

    use super::*;

    /// 背後の集合の代わり。`usize` を実体とし、足し引きは `commit` で効く。
    #[derive(Default)]
    struct Fake {
        next: BTreeSet<usize>,
        committed: BTreeSet<usize>,
        commits: u32,
    }

    type Shared = Rc<RefCell<Fake>>;
    type Table = ResidencyTable<Shared, usize>;

    impl NativeSet<usize> for Shared {
        fn add(&self, buffer: &usize) {
            assert!(self.borrow_mut().next.insert(*buffer), "added twice");
        }

        fn remove(&self, buffer: &usize) {
            assert!(self.borrow_mut().next.remove(buffer), "not in the set");
        }

        fn commit(&self) {
            let mut fake = self.borrow_mut();
            fake.committed = fake.next.clone();
            fake.commits += 1;
        }

        fn address(buffer: &usize) -> usize {
            *buffer
        }
    }

    fn create(table: &mut Table) -> (u64, Shared) {
        let native = Shared::default();
        let id = table.create(|| Ok(native.clone())).unwrap();
        (id, native)
    }

    fn content(native: &Shared) -> Vec<usize> {
        native.borrow().committed.iter().copied().collect()
    }

    fn is_invalid<T>(result: Result<T, ContractError>) -> bool {
        matches!(result, Err(ContractError::InvalidArgument(_)))
    }

    /// 足し引きは `commit` まで背後の集合に届かず、変更の無い `commit` は背後の集合を触らない。
    #[test]
    fn changes_reach_the_native_set_at_the_commit() {
        let mut table = Table::new();
        let (set, native) = create(&mut table);
        table.add(set, 1, 8, &101).unwrap();
        table.add(set, 2, 8, &102).unwrap();
        assert!(native.borrow().next.is_empty());
        table.commit(set).unwrap();
        assert_eq!(content(&native), [101, 102]);
        table.remove(set, 1).unwrap();
        table.add(set, 3, 8, &103).unwrap();
        assert_eq!(content(&native), [101, 102]);
        table.commit(set).unwrap();
        assert_eq!(content(&native), [102, 103]);
        table.remove(set, 2).unwrap();
        table.add(set, 2, 8, &102).unwrap();
        table.commit(set).unwrap();
        assert_eq!(content(&native), [102, 103]);
        assert_eq!(native.borrow().commits, 2);
    }

    /// 上限を超える確定は背後の集合を触らず、上限を上げてから確定すると保留した変更が届く。
    #[test]
    fn a_rejected_commit_leaves_the_native_set_and_the_held_changes() {
        let mut table = Table::new();
        let (set, native) = create(&mut table);
        table.set_limit(Some(15)).unwrap();
        table.add(set, 1, 8, &101).unwrap();
        table.commit(set).unwrap();
        table.add(set, 2, 8, &102).unwrap();
        assert!(is_invalid(table.commit(set)));
        assert_eq!(content(&native), [101]);
        assert_eq!(native.borrow().commits, 1);
        table.set_limit(Some(16)).unwrap();
        table.commit(set).unwrap();
        assert_eq!(content(&native), [101, 102]);
    }

    /// 同じ領域の資源は合計に全長で 1 回だけ数え、背後の集合には 1 つずつ入る。最後の 1 つを手放すと合計から外れる。
    #[test]
    fn a_region_is_counted_once_and_its_buffers_enter_one_by_one() {
        let mut table = Table::new();
        let (first, a) = create(&mut table);
        let (second, b) = create(&mut table);
        table.set_limit(Some(99)).unwrap();
        table.add_in_region(first, 1, 9, 100, &101).unwrap();
        assert!(is_invalid(table.commit(first)));
        assert!(content(&a).is_empty());
        table.set_limit(Some(100)).unwrap();
        table.add_in_region(first, 2, 9, 100, &102).unwrap();
        table.commit(first).unwrap();
        assert_eq!(content(&a), [101, 102]);
        table.add_in_region(second, 2, 9, 100, &102).unwrap();
        table.commit(second).unwrap();
        assert_eq!(content(&b), [102]);
        table.add(second, 3, 1, &103).unwrap();
        assert!(is_invalid(table.commit(second)));
        table.retire(2);
        assert_eq!(content(&a), [101]);
        assert!(content(&b).is_empty());
        assert!(is_invalid(table.set_limit(Some(99))));
        table.retire(1);
        table.set_limit(Some(1)).unwrap();
        table.commit(second).unwrap();
        assert_eq!(content(&b), [103]);
    }

    /// 背後の集合を作れなかったときは、そのエラーを返し、識別子を表に残さない。
    #[test]
    fn a_failed_creation_leaves_no_set() {
        let mut table = Table::new();
        let failure = ContractError::InvalidArgument("make".into());
        assert_eq!(table.create(|| Err(failure.clone())), Err(failure));
        assert!(table.live.is_empty());
        assert!(is_invalid(table.commit(1)));
        let (set, _) = create(&mut table);
        assert_eq!(set, 2);
    }

    /// 手放す資源は全集合から外れて確定し、ほかの保留は確定しない。入っていない集合は触らない。
    #[test]
    fn a_retired_buffer_leaves_every_set_and_other_changes_stay_held() {
        let mut table = Table::new();
        let (first, a) = create(&mut table);
        let (second, b) = create(&mut table);
        let (third, c) = create(&mut table);
        for set in [first, second] {
            table.add(set, 1, 8, &101).unwrap();
            table.add(set, 2, 8, &102).unwrap();
            table.commit(set).unwrap();
        }
        table.add(third, 1, 8, &101).unwrap();
        table.add(first, 3, 8, &103).unwrap();
        table.retire(1);
        assert_eq!(content(&a), [102]);
        assert_eq!(content(&b), [102]);
        // 保留の側にも、手放した資源の参照は残らない。
        assert!(table.live[&third].staged.is_empty());
        table.commit(third).unwrap();
        assert!(content(&c).is_empty());
        assert_eq!(c.borrow().commits, 0);
        table.commit(first).unwrap();
        assert_eq!(content(&a), [102, 103]);
    }

    /// 同じ実体を指す 2 つの slot は背後の集合に 1 回だけ入り、最後の 1 つが外れるまで残る。
    #[test]
    fn two_slots_of_one_allocation_leave_the_native_set_with_the_last_one() {
        let mut table = Table::new();
        let (set, native) = create(&mut table);
        table.add(set, 1, 8, &101).unwrap();
        table.add(set, 2, 8, &101).unwrap();
        table.commit(set).unwrap();
        assert_eq!(content(&native), [101]);
        table.retire(1);
        assert_eq!(content(&native), [101]);
        table.remove(set, 2).unwrap();
        table.commit(set).unwrap();
        assert!(content(&native).is_empty());
    }

    /// 投入に付いた集合は、解放しても終わるまで背後の集合が残り、手放す資源はそこからも外れる。
    #[test]
    fn a_released_set_is_kept_until_its_submission_ends() {
        let mut table = Table::new();
        let (set, native) = create(&mut table);
        table.add(set, 1, 8, &101).unwrap();
        table.add(set, 2, 8, &102).unwrap();
        table.commit(set).unwrap();
        table.add_use(set, 7, |_| false);
        assert!(table.release(set, |_| false).is_none());
        assert_eq!(table.released_len(), 1);
        assert!(is_invalid(table.attach(&[set])));
        table.retire(1);
        assert_eq!(content(&native), [102]);
        assert!(table.take_finished(|_| false).is_empty());
        assert_eq!(table.take_finished(|sequence| sequence == 7).len(), 1);
        assert_eq!(table.released_len(), 0);
    }

    /// 付ける数は 32 まで通り、33 で断る。同じ集合は 1 つに数える。
    #[test]
    fn a_submission_takes_32_sets_and_refuses_33() {
        let mut table = Table::new();
        let mut sets: Vec<u64> = (0..32).map(|_| create(&mut table).0).collect();
        sets.push(sets[0]);
        assert_eq!(table.attach(&sets), Ok(sets[..32].to_vec()));
        sets.push(create(&mut table).0);
        assert_eq!(
            table.attach(&sets),
            Err(ContractError::CapacityExceeded {
                op: "submit_with_residency_sets",
                backend: BackendKind::Metal,
                capacity: 32,
            })
        );
    }

    /// 解放した集合の識別子は使えず、投入に付けていない集合はその場で返る。
    #[test]
    fn a_released_set_is_unknown_and_returned_at_once() {
        let mut table = Table::new();
        let (set, _) = create(&mut table);
        assert!(table.native(set).is_some());
        assert!(table.release(set, |_| true).is_some());
        assert!(table.native(set).is_none());
        assert!(table.release(set, |_| true).is_none());
        assert!(is_invalid(table.add(set, 1, 8, &101)));
        assert!(is_invalid(table.remove(set, 1)));
        assert!(is_invalid(table.commit(set)));
    }
}
