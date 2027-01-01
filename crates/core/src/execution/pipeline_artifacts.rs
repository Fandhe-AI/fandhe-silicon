//! 差し替えたパイプラインの古い成果物を、使い終えるまで持っておく台帳（TASK-1771 のポインタ）。feature `hot-reload` の下だけで公開する。
//!
//! どのパイプラインがどの成果物を指すか、どの記録先と投入がどの成果物を使うかを覚え、破棄してよい物を答える。
//! 使う側は成果物を番号（[`ArtifactNumber`]）で覚え、[`PipelineArtifactLedger::get`] で引く。
//! device には触れない。錠は持たず、中身を変える操作は `&mut self` を取る。
//!
//! 使い終えたことは、使う側が [`PipelineArtifactLedger::close`]・[`PipelineArtifactLedger::finish`] で知らせる。
//! 知らせの来ない物は、[`PipelineArtifactLedger::drain`] まで持ち続ける。

use std::collections::{BTreeMap, BTreeSet};

/// 成果物の番号。台帳ごとに 1 から順に振り、使い回さない。
///
/// 欄は非公開で、作る口は台帳だけ。
///
/// ```compile_fail,E0423
/// use fandhe_silicon_core::execution::ArtifactNumber;
/// let _ = ArtifactNumber(1);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ArtifactNumber(u64);

/// 記録先の識別子ごとの、使っている成果物の番号。
type EncoderRefs = BTreeMap<u64, BTreeSet<ArtifactNumber>>;

/// 1 つの device の、パイプラインの成果物の台帳。
///
/// `A` は、1 つの成果物と、差し替えで一緒に替わる値をまとめた型。使う側が決める。
///
/// # 成果物が外れる条件
///
/// [`Self::replace`] で置き換えられた成果物を、[`Self::record`] した記録先と [`Self::submit`] した投入が
/// 1 つも使わなくなったら、[`Self::take_released`] が返す。記録先は [`Self::close`]、投入は [`Self::finish`] で外れる。
///
/// 投入の番号は、1 つの台帳の中で投入ごとに別の値にし、失敗した投入の番号も使い回さない。
/// 同じ番号を渡した投入は、1 回の `finish` でまとめて外れる。背後実装の番号が失敗で進まないなら、台帳に渡す番号を別に振る。
///
/// # 呼ぶ順
///
/// 1. dispatch を記録するときに [`Self::record`] を呼び、返った番号を控える
/// 2. 投入では、命令を 1 つも渡さないうちに [`Self::submit`] を呼ぶ
/// 3. 控えた番号を [`Self::get`] で引き、その成果物で起動する。どちらかが `None` なら起動しない
/// 4. 投入の全部が完了したと確かめたら [`Self::finish`] を呼ぶ。投入が途中で失敗したときと panic したときは呼ばない
///
/// [`Self::close`] は、命令を 1 つも渡していないと分かる記録先にだけ要る。2 を先に済ませた記録先では、
/// 後から `close` が来ても、投入に付け替えた分は外れない。
///
/// # 破棄と錠
///
/// 参照の判定・取り出し・破棄は、台帳を守る同じ錠の中で行う。呼び手は、台帳を守る錠を持ったまま、
/// [`Self::take_released`]・[`Self::drain`] が返した物を破棄する。`A` の `Drop` で同じ錠を取らない。
///
/// 台帳を落とすと、使っている投入があっても、持っている成果物の全部を破棄する。落とす前に確かめる事は [`Self::drain`] と同じ。
///
/// ```
/// use fandhe_silicon_core::execution::PipelineArtifactLedger;
/// use std::sync::Mutex;
///
/// let ledger = Mutex::new(PipelineArtifactLedger::new());
/// let mut held = ledger.lock().unwrap();
/// held.insert(1, "old").unwrap();
/// held.record(5, 1).unwrap();
/// held.replace(1, "new").unwrap();
/// held.submit(&[5], 9);
/// assert!(held.take_released().is_empty());
/// // 投入 9 の全部が完了したと確かめてから呼ぶ。
/// held.finish(9);
/// let released = held.take_released();
/// assert_eq!(released, ["old"]);
/// // 錠を持ったまま破棄する。
/// drop(released);
/// drop(held);
/// ```
#[derive(Debug)]
pub struct PipelineArtifactLedger<A> {
    /// 最後に振った番号。
    last: u64,
    /// パイプラインの識別子ごとの、いまの成果物の番号。
    current: BTreeMap<u64, ArtifactNumber>,
    /// 持っている成果物の全部。
    artifacts: BTreeMap<ArtifactNumber, A>,
    /// `replace` で置き換えられ、`take_released` がまだ返していない番号。
    retired: BTreeSet<ArtifactNumber>,
    /// `submit` の前の記録先が使う番号。
    recording: EncoderRefs,
    /// `close` を呼んだ記録先。`recording` からは次の `take_released` で消す。
    closed: BTreeSet<u64>,
    /// 投入が使う番号。同じ記録先をもう一度渡されたときに引けるように、記録先ごとに分ける。
    submitted: BTreeMap<u64, EncoderRefs>,
}

impl<A> Default for PipelineArtifactLedger<A> {
    fn default() -> Self {
        Self::new()
    }
}

impl<A> PipelineArtifactLedger<A> {
    /// 空の台帳を作る。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            last: 0,
            current: BTreeMap::new(),
            artifacts: BTreeMap::new(),
            retired: BTreeSet::new(),
            recording: BTreeMap::new(),
            closed: BTreeSet::new(),
            submitted: BTreeMap::new(),
        }
    }

    /// `pipeline` の最初の成果物を登録し、番号を返す。
    ///
    /// # Errors
    ///
    /// `pipeline` が登録されているか、次の番号が `u64` に収まらなければ、`artifact` をそのまま返す。台帳は元のまま。
    pub fn insert(&mut self, pipeline: u64, artifact: A) -> Result<ArtifactNumber, A> {
        if self.current.contains_key(&pipeline) {
            return Err(artifact);
        }
        let number = self.store(artifact)?;
        self.current.insert(pipeline, number);
        Ok(number)
    }

    /// `pipeline` の成果物を置き換え、新しい番号を返す。前の成果物はここでは破棄しない。
    ///
    /// # Errors
    ///
    /// `pipeline` が登録されていないか、次の番号が `u64` に収まらなければ、`artifact` をそのまま返す。台帳は元のまま。
    pub fn replace(&mut self, pipeline: u64, artifact: A) -> Result<ArtifactNumber, A> {
        let Some(&old) = self.current.get(&pipeline) else {
            return Err(artifact);
        };
        let number = self.store(artifact)?;
        self.current.insert(pipeline, number);
        self.retired.insert(old);
        Ok(number)
    }

    /// 番号を 1 つ進めて成果物を置く。尽きていれば何も変えない。
    fn store(&mut self, artifact: A) -> Result<ArtifactNumber, A> {
        let Some(next) = self.last.checked_add(1) else {
            return Err(artifact);
        };
        self.last = next;
        let number = ArtifactNumber(next);
        self.artifacts.insert(number, artifact);
        Ok(number)
    }

    /// `pipeline` のいまの成果物の番号。使う側には数えない。登録が無ければ `None`。
    #[must_use]
    pub fn current(&self, pipeline: u64) -> Option<ArtifactNumber> {
        self.current.get(&pipeline).copied()
    }

    /// 記録先 `encoder` が `pipeline` のいまの成果物を使うことを覚え、その番号を返す。登録が無ければ、何も覚えずに `None`。
    ///
    /// 後で [`Self::replace`] を呼んでも、覚えた番号は替わらない。
    ///
    /// この dispatch が走らせる成果物は、返った番号を [`Self::get`] で引く。[`Self::current`] で引いた番号や、投入のときに
    /// `pipeline` から引き直した番号を使わない。使う側に数えるのは、返った番号だけ。ここか `get` が `None` なら起動しない。
    pub fn record(&mut self, encoder: u64, pipeline: u64) -> Option<ArtifactNumber> {
        let number = self.current(pipeline)?;
        self.closed.remove(&encoder);
        self.recording.entry(encoder).or_default().insert(number);
        Some(number)
    }

    /// 番号から成果物を引く。[`Self::replace`] で置き換えられた物も引ける。[`Self::take_released`]・[`Self::drain`] が返した後は `None`。
    #[must_use]
    pub fn get(&self, number: ArtifactNumber) -> Option<&A> {
        self.artifacts.get(&number)
    }

    /// [`Self::get`] の、書き換えられる版。
    pub fn get_mut(&mut self, number: ArtifactNumber) -> Option<&mut A> {
        self.artifacts.get_mut(&number)
    }

    /// 記録先 `encoders` が使う成果物を、投入 `sequence` が使う物に付け替える。
    ///
    /// 付け替えはこの呼び出しの中で終わる。錠を持って呼べば、ほかのスレッドが途中を見て成果物を取り出すことは無い。
    /// 背後実装に 1 つ目の命令を渡す前に呼ぶ。記録先の [`Self::close`] よりも前になる。呼んだ後に投入が失敗しても、
    /// 渡した命令は走り続けることがあるので、付け替えを戻さず、[`Self::finish`] も呼ばない。panic したときも同じ。
    /// `sequence` は、失敗した投入の分も含めて、台帳の中で投入ごとに別の値にする。
    ///
    /// - 何も使っていない記録先は無視する。
    /// - `sequence` が前の呼び出しと同じなら、前の分に足す。
    /// - `encoders` の記録先が、`finish` の来ていない別の投入にもあれば、その分も `sequence` に足す。別の投入の側も残る。
    /// - `close` の後でも、次の [`Self::take_released`] の前なら付け替える。その後では付け替える物が無く、成果物が先に外れうる。
    pub fn submit(&mut self, encoders: &[u64], sequence: u64) {
        let mut moved = EncoderRefs::new();
        for encoder in encoders {
            let mut numbers: BTreeSet<ArtifactNumber> = self
                .submitted
                .values()
                .filter_map(|refs| refs.get(encoder))
                .flatten()
                .copied()
                .collect();
            self.closed.remove(encoder);
            numbers.extend(self.recording.remove(encoder).into_iter().flatten());
            if !numbers.is_empty() {
                moved.entry(*encoder).or_default().extend(numbers);
            }
        }
        if moved.is_empty() {
            return;
        }
        let refs = self.submitted.entry(sequence).or_default();
        for (encoder, numbers) in moved {
            refs.entry(encoder).or_default().extend(numbers);
        }
    }

    /// 記録先 `encoder` がもう投入されないことを知らせる。次の [`Self::take_released`] から、使う側に数えない。
    ///
    /// 記録先の命令を 1 つも背後実装に渡していないと分かるときだけ呼ぶ。渡したか分からない記録先では呼ばない。
    /// 渡す前に `submit` を呼んであれば、記録先の `Drop` などから後で呼んでもよい。
    /// [`Self::submit`] で投入に付け替えた分には効かない。記録の無い番号と、重ねた呼び出しは無視する。
    pub fn close(&mut self, encoder: u64) {
        if self.recording.contains_key(&encoder) {
            self.closed.insert(encoder);
        }
    }

    /// 投入 `sequence` が終わったことを知らせる。ほかの番号の投入には、大小によらず効かない。渡していない番号は無視する。
    ///
    /// 投入の全部が完了したと確かめたときだけ呼ぶ。投入の一部が失敗しても、残りが実行中のことがあるので、
    /// 失敗・不明・ロストでは呼ばない。投入済みの一覧から外れたことや、完了の番号が進んだことだけでは呼ばない。
    /// 呼ばない間は、その投入が使う成果物を [`Self::take_released`] は返さない。
    ///
    /// その番号の [`Self::submit`] の後に呼ぶ。前に呼んでも何も外れず、後から `submit` した分は [`Self::drain`] まで残る。
    pub fn finish(&mut self, sequence: u64) {
        self.submitted.remove(&sequence);
    }

    /// 置き換えられ、使う記録先も投入も残っていない成果物を、番号の順に取り出す。
    ///
    /// 呼び手は、台帳を守る錠を持ったまま、返った物を破棄する。`A` の `Drop` で同じ錠を取らない。
    #[must_use = "drop the returned artifacts while the lock that guards the ledger is held"]
    pub fn take_released(&mut self) -> Vec<A> {
        for encoder in std::mem::take(&mut self.closed) {
            self.recording.remove(&encoder);
        }
        if self.retired.is_empty() {
            return Vec::new();
        }
        let used: BTreeSet<ArtifactNumber> = self
            .recording
            .values()
            .chain(self.submitted.values().flat_map(BTreeMap::values))
            .flatten()
            .copied()
            .collect();
        let free: Vec<ArtifactNumber> = self.retired.difference(&used).copied().collect();
        free.into_iter()
            .filter_map(|number| {
                self.retired.remove(&number);
                self.artifacts.remove(&number)
            })
            .collect()
    }

    /// [`Self::replace`] で置き換えられ、[`Self::take_released`] がまだ返していない成果物の数。`close`・`finish` だけでは減らない。
    #[must_use]
    pub fn pending(&self) -> u64 {
        self.retired.len() as u64
    }

    /// 持っている成果物の全部を番号の順に取り出し、登録と使う側の控えを空にする。device の破棄で使う。
    ///
    /// 使っている投入があっても取り出すので、呼び手は、device の待ち行列に積んだ仕事の全部が終わったことを先に確かめる。
    /// 途中で失敗した投入の命令が残りうるので、番号を返した投入の完了だけでは足りない。確かめられなければ、`drain` を呼ばず、
    /// 成果物を破棄しないまま台帳ごと残す（`std::mem::forget` など）。
    /// 破棄と錠の扱いは [`Self::take_released`] と同じ。後から足す成果物の番号は、前の続きから振る。
    #[must_use = "drop the returned artifacts while the lock that guards the ledger is held"]
    pub fn drain(&mut self) -> Vec<A> {
        self.current.clear();
        self.retired.clear();
        self.recording.clear();
        self.closed.clear();
        self.submitted.clear();
        std::mem::take(&mut self.artifacts).into_values().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// 破棄された順に名前を控える成果物。
    struct Tracked {
        name: &'static str,
        dropped: Rc<RefCell<Vec<&'static str>>>,
    }

    impl Drop for Tracked {
        fn drop(&mut self) {
            self.dropped.borrow_mut().push(self.name);
        }
    }

    /// 台帳と、破棄の控え。
    struct Bench {
        ledger: PipelineArtifactLedger<Tracked>,
        dropped: Rc<RefCell<Vec<&'static str>>>,
    }

    impl Bench {
        /// パイプライン 1 に `a` を置いた台帳。
        fn new() -> Self {
            let mut bench = Self {
                ledger: PipelineArtifactLedger::new(),
                dropped: Rc::default(),
            };
            let a = bench.artifact("a");
            assert_eq!(bench.ledger.insert(1, a).ok(), Some(ArtifactNumber(1)));
            bench
        }

        fn artifact(&self, name: &'static str) -> Tracked {
            Tracked {
                name,
                dropped: Rc::clone(&self.dropped),
            }
        }

        fn replace(&mut self, name: &'static str) -> ArtifactNumber {
            let artifact = self.artifact(name);
            self.ledger.replace(1, artifact).ok().expect("replaced")
        }

        /// 取り出した物の名前。取り出した物はここで破棄する。
        fn take(&mut self) -> Vec<&'static str> {
            self.ledger.take_released().iter().map(|a| a.name).collect()
        }

        fn name(&self, number: u64) -> Option<&'static str> {
            self.ledger.get(ArtifactNumber(number)).map(|a| a.name)
        }

        fn dropped(&self) -> Vec<&'static str> {
            self.dropped.borrow().clone()
        }

        /// 取り出しても何も出ず、`count` 件が待っている。
        fn assert_waiting(&mut self, count: u64) {
            assert_eq!(self.take(), [""; 0]);
            assert_eq!(self.ledger.pending(), count);
        }
    }

    #[test]
    fn numbers_start_at_one_and_a_known_pipeline_is_not_inserted_again() {
        let mut b = Bench::new();
        let again = b.artifact("again");
        let returned = b.ledger.insert(1, again).expect_err("returned");
        assert_eq!(returned.name, "again");
        assert_eq!(b.ledger.current(1), Some(ArtifactNumber(1)));
        let other = b.artifact("other");
        assert_eq!(b.ledger.insert(2, other).ok(), Some(ArtifactNumber(2)));
        assert_eq!(b.ledger.pending(), 0);
        assert_eq!(b.dropped(), [""; 0]);
    }

    #[test]
    fn a_replaced_artifact_is_kept_until_it_is_taken() {
        let mut b = Bench::new();
        assert_eq!(b.replace("b"), ArtifactNumber(2));
        assert_eq!(b.ledger.current(1), Some(ArtifactNumber(2)));
        // 外れた後も、取り出すまで番号から引ける。
        assert_eq!((b.name(1), b.name(2)), (Some("a"), Some("b")));
        b.ledger.get_mut(ArtifactNumber(1)).expect("kept").name = "a2";
        assert_eq!(b.ledger.pending(), 1);
        assert_eq!(b.dropped(), [""; 0]);
        assert_eq!(b.take(), ["a2"]);
        assert_eq!(b.dropped(), ["a2"]);
        assert_eq!((b.name(1), b.name(2)), (None, Some("b")));
        b.assert_waiting(0);
        assert_eq!(b.dropped(), ["a2"]);
    }

    #[test]
    fn replacing_an_unknown_pipeline_returns_the_artifact_and_changes_nothing() {
        let mut b = Bench::new();
        let given = b.artifact("given");
        let returned = b.ledger.replace(2, given).expect_err("returned");
        assert_eq!(returned.name, "given");
        assert_eq!(b.ledger.current(2), None);
        assert_eq!(b.ledger.current(1), Some(ArtifactNumber(1)));
        assert_eq!(b.replace("b"), ArtifactNumber(2));
    }

    #[test]
    fn a_reference_moves_from_the_encoder_to_the_submission_without_a_gap() {
        let mut b = Bench::new();
        assert_eq!(b.ledger.record(5, 1), Some(ArtifactNumber(1)));
        b.replace("b");
        b.assert_waiting(1);
        b.ledger.submit(&[5], 9);
        b.assert_waiting(1);
        // 投入した記録先の破棄が後から来る。
        b.ledger.close(5);
        b.assert_waiting(1);
        b.ledger.close(5);
        b.assert_waiting(1);
        assert_eq!(b.name(1), Some("a"));
        b.ledger.finish(9);
        assert_eq!(b.ledger.pending(), 1);
        assert_eq!(b.take(), ["a"]);
        assert_eq!(b.ledger.pending(), 0);
    }

    #[test]
    fn an_encoder_keeps_the_artifacts_of_both_sides_of_a_replacement() {
        let mut b = Bench::new();
        assert_eq!(b.ledger.record(5, 1), Some(ArtifactNumber(1)));
        b.replace("b");
        assert_eq!(b.ledger.record(5, 1), Some(ArtifactNumber(2)));
        b.replace("c");
        b.ledger.submit(&[5], 9);
        b.assert_waiting(2);
        b.ledger.finish(9);
        assert_eq!(b.take(), ["a", "b"]);
    }

    #[test]
    fn using_an_artifact_twice_in_one_encoder_keeps_it_for_the_whole_submission() {
        let mut b = Bench::new();
        assert_eq!(b.ledger.record(5, 1), b.ledger.record(5, 1));
        b.replace("b");
        b.ledger.submit(&[5, 5], 9);
        b.assert_waiting(1);
        b.ledger.finish(9);
        assert_eq!(b.take(), ["a"]);
    }

    #[test]
    fn an_artifact_waits_for_every_encoder_and_submission_that_uses_it() {
        let mut b = Bench::new();
        for encoder in [5, 6, 7] {
            b.ledger.record(encoder, 1);
        }
        b.replace("b");
        b.ledger.submit(&[5], 9);
        b.ledger.submit(&[6], 10);
        b.ledger.finish(9);
        b.assert_waiting(1);
        b.ledger.finish(10);
        b.assert_waiting(1);
        b.ledger.close(7);
        assert_eq!(b.take(), ["a"]);
    }

    #[test]
    fn submitting_the_same_encoder_twice_waits_for_both_submissions() {
        for (first, second) in [(9, 10), (10, 9)] {
            let mut b = Bench::new();
            b.ledger.record(5, 1);
            b.replace("b");
            b.ledger.submit(&[5], 9);
            b.ledger.submit(&[5], 10);
            b.ledger.finish(first);
            b.assert_waiting(1);
            b.ledger.finish(second);
            assert_eq!(b.take(), ["a"]);
        }
    }

    #[test]
    fn reusing_a_submission_number_adds_to_its_references() {
        let mut b = Bench::new();
        b.ledger.record(5, 1);
        b.replace("b");
        b.ledger.record(6, 1);
        b.replace("c");
        b.ledger.submit(&[5], 9);
        b.ledger.submit(&[6], 9);
        b.ledger.submit(&[5], 9);
        b.assert_waiting(2);
        b.ledger.finish(9);
        assert_eq!(b.take(), ["a", "b"]);
    }

    #[test]
    fn unknown_numbers_change_nothing() {
        let mut b = Bench::new();
        b.ledger.record(5, 1);
        b.ledger.record(6, 1);
        b.replace("b");
        b.ledger.submit(&[6], 9);
        assert_eq!(b.ledger.record(7, 2), None);
        b.ledger.submit(&[7, 8], 11);
        b.ledger.submit(&[], 12);
        b.ledger.close(8);
        b.ledger.close(1);
        for sequence in [0, 8, 10, 11, 12, u64::MAX] {
            b.ledger.finish(sequence);
        }
        b.assert_waiting(1);
        assert_eq!(b.name(0), None);
        assert_eq!(b.name(3), None);
        assert!(b.ledger.get_mut(ArtifactNumber(3)).is_none());
        b.ledger.close(5);
        b.assert_waiting(1);
        b.ledger.finish(9);
        assert_eq!(b.take(), ["a"]);
    }

    #[test]
    fn a_closed_encoder_lets_go_at_the_next_collection() {
        let mut b = Bench::new();
        b.ledger.record(5, 1);
        b.replace("b");
        b.ledger.close(5);
        b.ledger.close(5);
        assert_eq!(b.ledger.pending(), 1);
        assert_eq!(b.dropped(), [""; 0]);
        assert_eq!(b.take(), ["a"]);
        b.ledger.close(5);
        b.assert_waiting(0);
    }

    #[test]
    fn a_submission_after_the_close_keeps_the_references_until_a_collection() {
        let mut b = Bench::new();
        b.ledger.record(5, 1);
        b.replace("b");
        b.ledger.close(5);
        b.ledger.submit(&[5], 9);
        b.assert_waiting(1);
        b.ledger.finish(9);
        assert_eq!(b.take(), ["a"]);
    }

    /// 先に呼んだ `finish` は、後の `submit` に効かない。
    #[test]
    fn finishing_before_the_submission_leaves_it_until_the_drain() {
        let mut b = Bench::new();
        b.ledger.record(5, 1);
        b.replace("b");
        b.ledger.finish(9);
        b.ledger.submit(&[5], 9);
        b.assert_waiting(1);
        assert_eq!(b.ledger.drain().len(), 2);
    }

    /// 回収の後には引き継ぐ参照が無い。ほかの投入の参照は残る。
    #[test]
    fn a_submission_after_the_close_and_a_collection_adds_nothing_and_frees_nothing() {
        let mut b = Bench::new();
        b.ledger.record(5, 1);
        b.ledger.record(6, 1);
        b.replace("b");
        b.ledger.submit(&[6], 9);
        b.ledger.close(5);
        b.assert_waiting(1);
        b.ledger.submit(&[5], 10);
        b.ledger.finish(10);
        b.assert_waiting(1);
        b.ledger.finish(9);
        assert_eq!(b.take(), ["a"]);
    }

    #[test]
    fn recording_again_after_the_close_keeps_all_references() {
        let mut b = Bench::new();
        b.ledger.record(5, 1);
        b.replace("b");
        b.ledger.close(5);
        b.ledger.record(5, 1);
        b.replace("c");
        b.assert_waiting(2);
        b.ledger.close(5);
        assert_eq!(b.take(), ["a", "b"]);
    }

    #[test]
    fn finishing_releases_only_that_submission_in_any_order() {
        for order in [[9, 10, 11], [11, 10, 9], [10, 11, 9]] {
            let mut b = Bench::new();
            for (sequence, next) in [(9, "b"), (10, "c"), (11, "d")] {
                b.ledger.record(sequence + 100, 1);
                b.ledger.submit(&[sequence + 100], sequence);
                b.replace(next);
            }
            b.assert_waiting(3);
            for (left, sequence) in (0..3).rev().zip(order) {
                b.ledger.finish(sequence);
                assert_eq!(b.take(), [["a", "b", "c"][sequence as usize - 9]]);
                assert_eq!(b.ledger.pending(), left);
            }
        }
    }

    /// `finish` の来ない投入の分は、後の投入の `finish` では外れない。
    #[test]
    fn a_submission_that_is_never_finished_keeps_its_artifacts() {
        let mut b = Bench::new();
        b.ledger.record(5, 1);
        b.ledger.submit(&[5], 9);
        b.replace("b");
        for sequence in 10..20 {
            b.ledger.record(sequence, 1);
            b.ledger.submit(&[sequence], sequence);
            b.ledger.finish(sequence);
            b.assert_waiting(1);
        }
        assert_eq!(b.dropped(), [""; 0]);
    }

    #[test]
    fn a_current_artifact_is_never_taken() {
        let mut b = Bench::new();
        b.ledger.record(5, 1);
        b.ledger.submit(&[5], 9);
        b.ledger.finish(9);
        b.assert_waiting(0);
        assert_eq!(b.name(1), Some("a"));
    }

    #[test]
    fn exhausted_numbers_return_the_artifact_and_change_nothing() {
        let mut b = Bench::new();
        b.ledger.last = u64::MAX - 1;
        b.ledger.record(5, 1);
        assert_eq!(b.replace("last"), ArtifactNumber(u64::MAX));
        for _ in 0..2 {
            let given = b.artifact("given");
            let returned = b.ledger.replace(1, given).expect_err("returned");
            assert_eq!(returned.name, "given");
            drop(returned);
            let given = b.artifact("new");
            let returned = b.ledger.insert(2, given).expect_err("returned");
            assert_eq!(returned.name, "new");
        }
        assert_eq!(b.dropped(), ["given", "new", "given", "new"]);
        assert_eq!(b.ledger.current(1), Some(ArtifactNumber(u64::MAX)));
        assert_eq!(b.ledger.current(2), None);
        assert_eq!(b.name(u64::MAX), Some("last"));
        assert_eq!((b.name(0), b.name(1)), (None, Some("a")));
        b.assert_waiting(1);
        b.ledger.close(5);
        assert_eq!(b.take(), ["a"]);
    }

    #[test]
    fn drain_returns_everything_once_and_goes_on_with_new_numbers() {
        let mut b = Bench::new();
        b.ledger.record(5, 1);
        b.ledger.submit(&[5], 9);
        b.replace("b");
        b.ledger.record(6, 1);
        let all = b.ledger.drain();
        assert_eq!(b.dropped(), [""; 0]);
        assert_eq!(all.iter().map(|a| a.name).collect::<Vec<_>>(), ["a", "b"]);
        drop(all);
        assert_eq!(b.dropped(), ["a", "b"]);
        assert!(b.ledger.drain().is_empty());
        assert_eq!(b.ledger.pending(), 0);
        assert_eq!(b.ledger.current(1), None);
        let c = b.artifact("c");
        assert_eq!(b.ledger.insert(1, c).ok(), Some(ArtifactNumber(3)));
        // 前の参照は残っていない。
        b.replace("d");
        assert_eq!(b.take(), ["c"]);
    }

    #[test]
    fn dropping_the_ledger_drops_each_artifact_once() {
        let mut b = Bench::new();
        b.ledger.record(5, 1);
        b.replace("b");
        let Bench { ledger, dropped } = b;
        drop(ledger);
        assert_eq!(*dropped.borrow(), ["a", "b"]);
    }

    /// 記録先の一生。1 つの記録先は 1 回だけ投入するか捨てる。
    #[derive(Clone, Copy, PartialEq)]
    enum State {
        Open,
        Submitted(u64),
        Done,
    }

    /// 決まった乱数の列で操作を並べ、使っている成果物が外れず、使っていない古い成果物が残らないことを照らす。
    #[test]
    fn random_operations_release_exactly_the_unused_artifacts() {
        let mut ledger = PipelineArtifactLedger::new();
        // 成果物の値は番号と同じ。表の中身・記録先ごとの使った番号・外れて残っている番号を別に持つ。
        let mut table = [0_u64; 3];
        let mut encoders: Vec<(BTreeSet<u64>, State)> = Vec::new();
        let mut waiting = BTreeSet::new();
        let mut made = 0;
        for (pipeline, slot) in table.iter_mut().enumerate() {
            made += 1;
            *slot = made;
            assert!(ledger.insert(pipeline as u64, made).is_ok());
        }
        let mut seed = 0x2545_F491_4F6C_DD1D_u64;
        let mut pick = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let (mut sequence, mut released) = (0, 0);
        for _ in 0..4000 {
            let pipeline = pick(3) as usize;
            let chosen = pick(encoders.len().max(1) as u64) as usize;
            match pick(6) {
                0 => encoders.push((BTreeSet::new(), State::Open)),
                1 => {
                    made += 1;
                    assert!(ledger.replace(pipeline as u64, made).is_ok());
                    waiting.insert(std::mem::replace(&mut table[pipeline], made));
                }
                2 | 3 => {
                    if let Some((used, State::Open)) = encoders.get_mut(chosen) {
                        let number = ledger.record(chosen as u64, pipeline as u64);
                        assert_eq!(number, Some(ArtifactNumber(table[pipeline])));
                        used.insert(table[pipeline]);
                    }
                }
                4 => {
                    if let Some((_, state @ State::Open)) = encoders.get_mut(chosen) {
                        if pick(4) == 0 {
                            *state = State::Done;
                        } else {
                            sequence += 1;
                            ledger.submit(&[chosen as u64], sequence);
                            *state = State::Submitted(sequence);
                        }
                        ledger.close(chosen as u64);
                    }
                }
                _ => {
                    if let Some((_, state)) = encoders.get_mut(chosen)
                        && let State::Submitted(number) = *state
                    {
                        ledger.finish(number);
                        *state = State::Done;
                    }
                }
            }
            let used: BTreeSet<u64> = encoders
                .iter()
                .filter(|(_, state)| *state != State::Done)
                .flat_map(|(used, _)| used.iter().copied())
                .collect();
            assert_eq!(ledger.pending(), waiting.len() as u64);
            let want: Vec<u64> = waiting.difference(&used).copied().collect();
            assert_eq!(ledger.take_released(), want);
            waiting.retain(|number| used.contains(number));
            released += want.len();
        }
        assert!(released > 100, "{released}");
    }
}
