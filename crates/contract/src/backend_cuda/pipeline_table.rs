//! device が持つパイプラインの表（TASK-1774 のポインタ）。driver に触らず、`unsafe` を持たない。
//!
//! 表は device の `Mutex` の中にあり、錠の順は、バッファの表、投入済みの表、この表。
//! feature `hot-reload` のビルドでは、中身を台帳（`ArtifactUses`）だけが持つ。差し替えた後の古い中身も、使う記録先と投入が
//! 無くなるまで番号で引ける。使い終えた中身のモジュールは列 `unloading` に移し、`unload_idle` だけが落とす。

#[cfg(not(feature = "hot-reload"))]
use std::collections::BTreeMap;
#[cfg(feature = "hot-reload")]
use std::panic::{AssertUnwindSafe, catch_unwind};
#[cfg(feature = "hot-reload")]
use std::sync::Arc;

#[cfg(feature = "hot-reload")]
use fandhe_silicon_core::error::CompletionStateEx;
use fandhe_silicon_core::error::ContractError;

use super::BACKEND;
#[cfg(feature = "hot-reload")]
use crate::pipeline_artifacts::ArtifactUses;
#[cfg(feature = "hot-reload")]
pub(super) use crate::pipeline_artifacts::HandedOver;

/// dispatch が走らせる中身の鍵。記録・起動・出どころの照らしが、同じ鍵で引く。
///
/// feature `hot-reload` のビルドでは、差し替えのたびに変わる成果物の番号。
#[cfg(feature = "hot-reload")]
pub(super) type RunKey = fandhe_silicon_core::execution::ArtifactNumber;

/// dispatch が走らせる中身の鍵。中身が替わらないので、パイプラインの識別子。
#[cfg(not(feature = "hot-reload"))]
pub(super) type RunKey = u64;

/// 表の中身。
pub(super) trait HoldsModule {
    type Module;

    /// モジュールの持ち分だけを残し、ほかを落とす。使い終えた中身に使う。
    #[cfg(feature = "hot-reload")]
    fn into_module(self) -> Arc<Self::Module>;
}

#[cfg(feature = "hot-reload")]
type Contents<E> = ArtifactUses<E>;
#[cfg(not(feature = "hot-reload"))]
type Contents<E> = BTreeMap<u64, E>;

/// パイプラインの表。識別子は 1 から払い出し、再利用しない。
///
/// 落とすと、持っている中身とモジュールを全部落とす。device の `Drop` が、stream の同期を確かめた後にだけ落とす。
pub(super) struct PipelineTable<E: HoldsModule> {
    last_id: u64,
    map: Contents<E>,
    /// 使い終えた中身のモジュール。表からはもう引けないので、読み手が持つ写しは減るだけで増えない。
    #[cfg(feature = "hot-reload")]
    unloading: Vec<Arc<E::Module>>,
}

impl<E: HoldsModule> Default for PipelineTable<E> {
    fn default() -> Self {
        Self {
            last_id: 0,
            map: Contents::default(),
            #[cfg(feature = "hot-reload")]
            unloading: Vec::new(),
        }
    }
}

impl<E: HoldsModule> PipelineTable<E> {
    /// 次の識別子を払い出して中身を入れ、識別子を返す。番号が尽きていれば `BackendFailure` で、表は変えない。
    pub(super) fn register(&mut self, entry: E) -> Result<u64, ContractError> {
        let id = self
            .last_id
            .checked_add(1)
            .ok_or_else(|| exhausted("pipeline id space is exhausted"))?;
        self.insert(id, entry)?;
        self.last_id = id;
        Ok(id)
    }

    /// 最後に払い出した識別子。無ければ 0。
    #[cfg(test)]
    pub(super) const fn last_id(&self) -> u64 {
        self.last_id
    }
}

fn exhausted(detail: &str) -> ContractError {
    ContractError::BackendFailure {
        op: "create_pipeline",
        backend: BACKEND,
        detail: detail.into(),
    }
}

/// `unload_idle` が、落とす前後に device へ頼む事。錠の中で呼ばれるので、どれも利用者の関数を呼ばない。
#[cfg(feature = "hot-reload")]
pub(super) trait UnloadCalls {
    /// 回収の前から context に残っていた失敗の記録。
    type Record;
    /// 回収の間に起きた失敗。
    type Failure;

    /// device がロストしているか。
    fn is_lost(&self) -> bool;
    /// 前の操作が context に残した記録を取り出す。sticky error なら、device をロストへ移して `None`。
    fn take_earlier(&self) -> Option<Self::Record>;
    /// 取り出した記録を context に戻す。次に context を使う操作が受け取る。
    fn put_back(&self, earlier: Self::Record);
    /// device の context を今のスレッドに結ぶ。
    fn bind(&self) -> Result<(), Self::Failure>;
    /// モジュールを落とした後に context に残る失敗を取り出す。sticky error なら device をロストへ移す。
    fn take_failure(&self) -> Option<Self::Failure>;
    /// 戻り値の経路が無い失敗を、報告の列に積む。
    fn report(&self, failure: Self::Failure);
}

/// 差し替えた後の中身も番号で引ける形。
#[cfg(feature = "hot-reload")]
impl<E: HoldsModule> PipelineTable<E> {
    fn insert(&mut self, id: u64, entry: E) -> Result<(), ContractError> {
        self.map
            .insert(id, entry)
            .map(drop)
            .map_err(|_| exhausted("the pipeline artifact cannot be stored"))
    }

    /// 識別子のいまの中身と、その鍵。表に無ければ `None`。
    pub(super) fn current(&self, id: u64) -> Option<(RunKey, &E)> {
        self.map.current(id)
    }

    /// 鍵の中身。差し替えた後の古い中身も、使い終えるまで引ける。
    pub(super) fn entry(&self, key: RunKey) -> Option<&E> {
        self.map.get(key)
    }

    /// 記録先 `encoder` が鍵 `key` の中身を使うと覚える。`id` のいまの中身が `key` でなければ、何も覚えずに偽。
    pub(super) fn record(&mut self, encoder: u64, id: u64, key: RunKey) -> bool {
        self.current(id).is_some_and(|(current, _)| current == key)
            && self.map.record(encoder, id).is_some()
    }

    /// 記録先 `encoders` が使う中身を、1 回の投入の分に付け替える。stream に 1 つ目の命令を積む前に呼ぶ。
    pub(super) fn hand_over(&mut self, encoders: &[u64]) -> Result<HandedOver, ContractError> {
        self.map.hand_over(BACKEND, encoders)
    }

    /// 付け替えた分を、投入の通し番号と結ぶ。番号を払い出した投入だけを渡す。
    pub(super) fn issued(&mut self, handed: HandedOver, sequence: u64) {
        self.map.issued(handed, sequence);
    }

    /// いまの中身を置き換える。表に無いか、番号が尽きていれば、渡した物をそのまま返す。
    pub(super) fn replace(&mut self, id: u64, entry: E) -> Result<(), E> {
        self.map.replace(id, entry).map(drop)
    }

    /// 置き換えられ、モジュールをまだ落としていない中身の数。
    pub(super) fn pending(&self) -> u64 {
        self.map.pending() + self.unloading.len() as u64
    }

    /// 閉じた記録先と終わった投入の分を外し、使う側の無くなった古い中身のモジュールを `unloading` に移す。何も外さない。
    ///
    /// `state_of` は通し番号の投入の状態。積んだ仕事の全部が終わったと確かめた番号にだけ `Complete` と答える。
    pub(super) fn collect(
        &mut self,
        closed: Vec<u64>,
        state_of: impl Fn(u64) -> CompletionStateEx,
    ) {
        self.map.settle(closed, state_of);
        self.unloading
            .extend(self.map.take_released().into_iter().map(E::into_module));
    }

    /// `unloading` のうち、読み手の残らないモジュールを落とす。読み手が持つ物は残し、次の回に見る。
    ///
    /// ロストしているか、context を結べなければ、1 つも落とさない。失敗の記録は context に 1 つで、ほかのスレッドの操作と共有する。
    /// 残っていると context を結べないので、前の操作が残した記録は落とす前に取り出して控え、どこで終わっても戻す。
    /// 結べなかった失敗と、落とした後に残る失敗は、前の記録と混ぜずに報告する。控えている間に並行する操作が残した失敗は、
    /// ここの失敗として報告されることがあり、並行する操作がここの失敗を受け取ることもある。
    pub(super) fn unload_idle(&mut self, calls: &impl UnloadCalls) {
        if self.unloading.is_empty() || calls.is_lost() {
            return;
        }
        let earlier = calls.take_earlier();
        if !calls.is_lost() {
            let failure = match calls.bind() {
                Ok(()) => {
                    self.drop_unshared();
                    calls.take_failure()
                }
                Err(failure) => Some(failure),
            };
            if let Some(failure) = failure {
                calls.report(failure);
            }
        }
        if let Some(earlier) = earlier {
            calls.put_back(earlier);
        }
    }

    /// `unloading` のうち、持ち分が 1 つだけのモジュールを落とす。context を結んでから呼ぶ。
    fn drop_unshared(&mut self) {
        for module in std::mem::take(&mut self.unloading) {
            match Arc::try_unwrap(module) {
                Ok(module) => {
                    if let Err(payload) = catch_unwind(AssertUnwindSafe(|| drop(module))) {
                        super::discard_panic(payload);
                    }
                }
                Err(held) => self.unloading.push(held),
            }
        }
    }

    /// 表が持つ中身の数。差し替えた後の古い中身も数える。
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.map.held()
    }

    #[cfg(all(test, feature = "native-blocking-wait"))]
    pub(super) fn current_mut(&mut self, id: u64) -> Option<&mut E> {
        let (key, _) = self.map.current(id)?;
        self.map.get_mut(key)
    }
}

/// 付け替えの印。中身が替わらないビルドでは、付け替える物が無い。
#[cfg(not(feature = "hot-reload"))]
pub(super) struct HandedOver;

/// 中身が替わらない形。鍵は識別子。
#[cfg(not(feature = "hot-reload"))]
impl<E: HoldsModule> PipelineTable<E> {
    fn insert(&mut self, id: u64, entry: E) -> Result<(), ContractError> {
        self.map.insert(id, entry);
        Ok(())
    }

    /// 識別子の中身と、その鍵。表に無ければ `None`。
    pub(super) fn current(&self, id: u64) -> Option<(RunKey, &E)> {
        self.map.get(&id).map(|entry| (id, entry))
    }

    /// 鍵の中身。表に無ければ `None`。
    pub(super) fn entry(&self, key: RunKey) -> Option<&E> {
        self.map.get(&key)
    }

    pub(super) fn record(&mut self, _encoder: u64, id: u64, key: RunKey) -> bool {
        id == key
    }

    pub(super) fn hand_over(&mut self, _encoders: &[u64]) -> Result<HandedOver, ContractError> {
        Ok(HandedOver)
    }

    pub(super) fn issued(&mut self, _handed: HandedOver, _sequence: u64) {}

    /// 表が持つ中身の数。
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.map.len()
    }

    #[cfg(all(test, feature = "native-blocking-wait"))]
    pub(super) fn current_mut(&mut self, id: u64) -> Option<&mut E> {
        self.map.get_mut(&id)
    }
}

/// `n` 番目の鍵。記録を直に組む試験が使う。1 から 8 まで。
#[cfg(test)]
pub(super) fn run_key(n: usize) -> RunKey {
    #[cfg(feature = "hot-reload")]
    {
        crate::pipeline_artifacts::artifact_numbers::<8>()[n - 1]
    }
    #[cfg(not(feature = "hot-reload"))]
    {
        n as u64
    }
}

/// 識別子の払い出しと、鍵の照らし。feature `hot-reload` の有無によらず流れる。
#[cfg(test)]
mod id_tests {
    use super::*;

    struct Entry(&'static str);

    impl HoldsModule for Entry {
        type Module = ();

        #[cfg(feature = "hot-reload")]
        fn into_module(self) -> Arc<()> {
            Arc::new(())
        }
    }

    fn name_of(table: &PipelineTable<Entry>, id: u64) -> Option<&'static str> {
        let (key, entry) = table.current(id)?;
        assert_eq!(table.entry(key).map(|entry| entry.0), Some(entry.0));
        Some(entry.0)
    }

    /// 1 から順に払い出し、0 と払い出していない識別子は引けない。尽きれば `BackendFailure` で、表は変わらない。
    #[test]
    fn ids_start_at_one_and_run_out_without_changing_the_table() {
        let mut table = PipelineTable::default();
        assert_eq!((table.last_id(), table.len()), (0, 0));
        assert_eq!(table.register(Entry("a")), Ok(1));
        assert_eq!(table.register(Entry("b")), Ok(2));
        assert_eq!(
            [0, 1, 2, 3].map(|id| name_of(&table, id)),
            [None, Some("a"), Some("b"), None]
        );
        table.last_id = u64::MAX;
        assert!(matches!(
            table.register(Entry("c")),
            Err(ContractError::BackendFailure {
                op: "create_pipeline",
                ..
            })
        ));
        assert_eq!((table.last_id(), table.len()), (u64::MAX, 2));
        assert_eq!(name_of(&table, 1), Some("a"));
    }

    /// 記録は、その識別子のいまの中身の鍵だけを受ける。
    #[test]
    fn a_record_takes_only_the_key_of_its_own_pipeline() {
        let mut table = PipelineTable::default();
        for name in ["a", "b"] {
            assert!(table.register(Entry(name)).is_ok());
        }
        let [first, second] = [1, 2].map(|id| table.current(id).expect("registered").0);
        assert!(table.record(7, 1, first));
        assert!(!table.record(7, 1, second));
        assert!(!table.record(7, 2, first));
    }
}

/// 偽の中身とモジュールで、付け替えから外すまでを照らす試験。driver に触らない。
#[cfg(all(test, feature = "hot-reload"))]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::sync::Mutex;

    use CompletionStateEx::{Complete, Lost, Pending, Unknown};

    use super::*;

    type Log = Arc<Mutex<Vec<&'static str>>>;

    /// 落ちた時に名前を控えるモジュール。
    struct Module(&'static str, Log);

    impl Drop for Module {
        fn drop(&mut self) {
            self.1.lock().unwrap().push(self.0);
        }
    }

    /// 関数の写しにあたる 1 つと、モジュールの欄の 1 つで、同じモジュールを 2 回持つ中身。
    struct Entry {
        _function: Arc<Module>,
        module: Arc<Module>,
    }

    impl HoldsModule for Entry {
        type Module = Module;

        fn into_module(self) -> Arc<Module> {
            self.module
        }
    }

    /// 呼ばれた順を控える device の代わり。
    struct Calls {
        log: Log,
        lost: Cell<bool>,
        binds: Cell<bool>,
        /// context に残る記録。`STICKY` は sticky error の代わり。
        record: Cell<Option<&'static str>>,
        /// モジュールを落とした時に残る記録。
        on_unload: Cell<Option<&'static str>>,
        reported: RefCell<Vec<&'static str>>,
    }

    const STICKY: &str = "sticky";

    impl Calls {
        /// 記録を取り出す。`STICKY` ならロストへ移る。
        fn take(&self) -> Option<&'static str> {
            let taken = self.record.take();
            if taken == Some(STICKY) {
                self.lost.set(true);
                return None;
            }
            taken
        }
    }

    impl UnloadCalls for Calls {
        type Record = &'static str;
        type Failure = &'static str;

        fn is_lost(&self) -> bool {
            self.lost.get()
        }

        fn take_earlier(&self) -> Option<&'static str> {
            self.log.lock().unwrap().push("take");
            self.take()
        }

        fn put_back(&self, earlier: &'static str) {
            self.record.set(Some(earlier));
        }

        /// 記録が残っていると、結べずにそれを失敗として返す。
        fn bind(&self) -> Result<(), &'static str> {
            self.log.lock().unwrap().push("bind");
            match self.record.take() {
                Some(record) => Err(record),
                None if self.binds.get() => Ok(()),
                None => Err("bind"),
            }
        }

        fn take_failure(&self) -> Option<&'static str> {
            self.log.lock().unwrap().push("take");
            if let Some(left) = self.on_unload.take() {
                self.record.set(Some(left));
            }
            self.take()
        }

        fn report(&self, failure: &'static str) {
            self.reported.borrow_mut().push(failure);
        }
    }

    /// パイプライン 1 に `a` を置いた表。
    struct Bench {
        table: PipelineTable<Entry>,
        calls: Calls,
        log: Log,
    }

    impl Bench {
        fn new() -> Self {
            let log = Log::default();
            let mut bench = Self {
                table: PipelineTable::default(),
                calls: Calls {
                    log: Arc::clone(&log),
                    lost: Cell::new(false),
                    binds: Cell::new(true),
                    record: Cell::new(None),
                    on_unload: Cell::new(None),
                    reported: RefCell::default(),
                },
                log,
            };
            let first = bench.entry("a");
            assert_eq!(bench.table.register(first), Ok(1));
            bench
        }

        fn entry(&self, name: &'static str) -> Entry {
            let module = Arc::new(Module(name, Arc::clone(&self.log)));
            Entry {
                _function: Arc::clone(&module),
                module,
            }
        }

        fn replace(&mut self, name: &'static str) {
            let entry = self.entry(name);
            assert!(self.table.replace(1, entry).is_ok());
        }

        /// いまの中身の記録を足し、その鍵を返す。
        fn record(&mut self, encoder: u64) -> RunKey {
            let (key, _) = self.table.current(1).expect("registered");
            assert!(self.table.record(encoder, 1, key));
            key
        }

        fn name_of(&self, key: RunKey) -> Option<&'static str> {
            self.table.entry(key).map(|entry| entry.module.0)
        }

        /// 回収 1 回分の呼び出しと、その間に落ちたモジュールの並び。
        fn release(
            &mut self,
            closed: &[u64],
            state_of: impl Fn(u64) -> CompletionStateEx,
        ) -> Vec<&'static str> {
            self.table.collect(closed.to_vec(), state_of);
            assert_eq!(self.taken(), [""; 0], "collecting unloads nothing");
            self.table.unload_idle(&self.calls);
            self.taken()
        }

        fn taken(&self) -> Vec<&'static str> {
            std::mem::take(&mut *self.log.lock().unwrap())
        }
    }

    const NOTHING: [&str; 0] = [];

    /// 投入が終わるまで、記録の時の中身を同じ鍵で引ける。終わった後に 1 回だけ、context を結んでから外す。
    #[test]
    fn a_replaced_artifact_is_unloaded_once_its_submission_has_finished() {
        let mut b = Bench::new();
        let old = b.record(7);
        b.replace("b");
        assert_eq!(b.name_of(old), Some("a"));
        let new = b.record(8);
        assert_eq!(b.name_of(new), Some("b"));
        let handed = b.table.hand_over(&[7]).expect("numbers remain");
        assert_eq!(b.release(&[7], |_| Complete), NOTHING);
        b.table.issued(handed, 4);
        for state in [Pending, Pending] {
            assert_eq!(b.release(&[], |_| state), NOTHING);
            assert_eq!((b.name_of(old), b.table.pending()), (Some("a"), 1));
        }
        let asked = RefCell::new(Vec::new());
        let calls = b.release(&[], |sequence| {
            asked.borrow_mut().push(sequence);
            Complete
        });
        assert_eq!(calls, ["take", "bind", "a", "take"]);
        assert_eq!(asked.into_inner(), [4]);
        assert_eq!((b.name_of(old), b.table.pending()), (None, 0));
        assert_eq!(b.release(&[], |_| Complete), NOTHING);
        assert_eq!(b.name_of(new), Some("b"));
    }

    /// 終わったと確かめられない投入と、番号と結ばずに終わった投入の中身は、後の投入が終わっても外れない。
    #[test]
    fn a_submission_without_a_confirmed_end_keeps_its_artifact() {
        for answer in [None, Some(Lost), Some(Unknown)] {
            let mut b = Bench::new();
            let old = b.record(1);
            let handed = b.table.hand_over(&[1]).expect("numbers remain");
            if answer.is_some() {
                b.table.issued(handed, 1);
            }
            b.replace("b");
            // 失敗した投入は通し番号を使わないので、次の投入が同じ番号を使う。
            let next = if answer.is_some() { 2 } else { 1 };
            b.record(2);
            let handed = b.table.hand_over(&[2]).expect("numbers remain");
            b.table.issued(handed, next);
            b.replace("c");
            let state_of = |sequence| match answer {
                Some(state) if sequence == 1 => state,
                _ => Complete,
            };
            let calls = b.release(&[1, 2], state_of);
            assert_eq!(calls, ["take", "bind", "b", "take"], "{answer:?}");
            assert_eq!(b.name_of(old), Some("a"), "{answer:?}");
            assert_eq!(b.release(&[], |_| Complete), NOTHING, "{answer:?}");
            assert_eq!(b.table.pending(), 1, "{answer:?}");
        }
    }

    /// 投入せずに閉じた記録先は、閉じたと控えた後の回収で手放す。付け替えた後に控えても、投入の分は外れない。
    #[test]
    fn a_closed_encoder_lets_go_only_of_what_was_not_handed_over() {
        let mut b = Bench::new();
        b.record(1);
        b.record(2);
        let handed = b.table.hand_over(&[1]).expect("numbers remain");
        b.table.issued(handed, 1);
        b.replace("b");
        assert_eq!(b.release(&[1], |_| Pending), NOTHING);
        assert_eq!(b.release(&[], |_| Complete), NOTHING);
        let calls = b.release(&[2], |_| Complete);
        assert_eq!(calls, ["take", "bind", "a", "take"]);
    }

    /// 照らした後に中身が替わっていれば記録を断り、断った記録先の分では何も残らない。
    #[test]
    fn a_record_is_refused_when_the_contents_changed_after_the_check() {
        let mut b = Bench::new();
        let (checked, _) = b.table.current(1).expect("registered");
        b.replace("b");
        assert!(!b.table.record(5, 1, checked));
        assert!(!b.table.record(5, 2, checked));
        let calls = b.release(&[], |_| Pending);
        assert_eq!(calls, ["take", "bind", "a", "take"]);
    }

    /// 読み手が写しを持つ間は外さない。読み手の側で最後の持ち分が落ちることも無い。
    #[test]
    fn a_reader_delays_the_unload_and_never_drops_the_last_share() {
        let mut b = Bench::new();
        let (_, entry) = b.table.current(1).expect("registered");
        let reader = Arc::clone(&entry.module);
        b.replace("b");
        let calls = b.release(&[], |_| Complete);
        assert_eq!(calls, ["take", "bind", "take"]);
        assert_eq!(b.table.pending(), 1);
        drop(reader);
        assert_eq!(b.taken(), NOTHING, "the table still holds a share");
        let calls = b.release(&[], |_| Complete);
        assert_eq!(calls, ["take", "bind", "a", "take"]);
        assert_eq!(b.table.pending(), 0);
    }

    /// 1 件を読み手が持っていても、ほかの物は外す。
    #[test]
    fn one_held_module_does_not_keep_the_others() {
        let mut b = Bench::new();
        let (_, entry) = b.table.current(1).expect("registered");
        let reader = Arc::clone(&entry.module);
        b.replace("b");
        b.replace("c");
        let calls = b.release(&[], |_| Complete);
        assert_eq!(calls, ["take", "bind", "b", "take"]);
        assert_eq!(b.table.pending(), 1);
        drop(reader);
    }

    /// 前の操作が残した記録は、外した後も、結べずに終わった後も context に残る。自分の失敗として報告しない。
    #[test]
    fn an_earlier_record_stays_in_the_context() {
        for (binds, reported) in [(true, &[] as &[&str]), (false, &["bind"])] {
            let mut b = Bench::new();
            b.replace("b");
            b.calls.binds.set(binds);
            b.calls.record.set(Some("earlier"));
            b.release(&[], |_| Complete);
            assert_eq!(b.table.pending(), u64::from(!binds));
            assert_eq!(b.calls.record.take(), Some("earlier"), "{binds}");
            assert_eq!(*b.calls.reported.borrow(), reported, "{binds}");
        }
    }

    /// sticky error の記録は、ロストへ移して戻さない。前の記録でも、外した時に残った物でも同じで、報告もしない。
    #[test]
    fn a_sticky_record_loses_the_device_and_is_not_put_back() {
        for on_unload in [false, true] {
            let mut b = Bench::new();
            b.replace("b");
            let slot = if on_unload {
                &b.calls.on_unload
            } else {
                &b.calls.record
            };
            slot.set(Some(STICKY));
            b.release(&[], |_| Complete);
            assert!(b.calls.lost.get(), "{on_unload}");
            assert_eq!(b.calls.record.take(), None, "{on_unload}");
            assert_eq!(*b.calls.reported.borrow(), NOTHING, "{on_unload}");
            assert_eq!(b.table.pending(), u64::from(!on_unload));
        }
    }

    /// 外した時に残った失敗は 1 回だけ報告し、context には残さない。前の記録があれば、それだけを戻す。
    #[test]
    fn a_failed_unload_is_reported_apart_from_the_earlier_record() {
        for earlier in [None, Some("earlier")] {
            let mut b = Bench::new();
            b.replace("b");
            b.calls.record.set(earlier);
            b.calls.on_unload.set(Some("unload"));
            b.release(&[], |_| Complete);
            b.release(&[], |_| Complete);
            assert_eq!(*b.calls.reported.borrow(), ["unload"], "{earlier:?}");
            assert_eq!(b.calls.record.take(), earlier);
            assert_eq!(b.table.pending(), 0);
        }
    }

    /// ロストしていれば device に触らず、前の記録でロストすれば結ばない。結べなければ外さず、次の回に外す。
    #[test]
    fn nothing_is_unloaded_on_a_lost_device_or_without_the_context() {
        let mut b = Bench::new();
        b.replace("b");
        b.calls.lost.set(true);
        assert_eq!(b.release(&[], |_| Complete), NOTHING);
        b.calls.lost.set(false);
        b.calls.record.set(Some(STICKY));
        assert_eq!(b.release(&[], |_| Complete), ["take"]);
        assert!(b.calls.lost.get());
        b.calls.lost.set(false);
        b.calls.binds.set(false);
        assert_eq!(b.release(&[], |_| Complete), ["take", "bind"]);
        assert_eq!(b.table.pending(), 1);
        b.calls.binds.set(true);
        let calls = b.release(&[], |_| Complete);
        assert_eq!(calls, ["take", "bind", "a", "take"]);
    }

    /// 表に無い識別子の差し替えは、渡した中身をそのまま返し、表も数も変えない。
    #[test]
    fn a_refused_replacement_returns_the_contents() {
        let mut b = Bench::new();
        let entry = b.entry("b");
        let returned = b.table.replace(2, entry).expect_err("not registered");
        assert_eq!(b.taken(), NOTHING);
        drop(returned);
        assert_eq!(b.taken(), ["b"]);
        assert_eq!((b.table.len(), b.table.pending()), (1, 0));
    }

    /// 表を落とすと、いまの中身・使用中の古い中身・外す前のモジュールが 1 回ずつ落ちる。
    #[test]
    fn dropping_the_table_drops_every_module_once() {
        let mut b = Bench::new();
        b.replace("b");
        b.calls.binds.set(false);
        assert_eq!(b.release(&[], |_| Complete), ["take", "bind"]);
        b.record(1);
        let _unbound = b.table.hand_over(&[1]).expect("numbers remain");
        b.replace("c");
        drop(std::mem::take(&mut b.table));
        let mut names = b.taken();
        names.sort_unstable();
        assert_eq!(names, ["a", "b", "c"]);
    }
}
