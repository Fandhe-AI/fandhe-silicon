//! 検証を有効にしたパイプラインを使う投入の、検証の報告の判定と文字列の組み立て（TASK-1570 のポインタ）。
//!
//! Metal は、報告を command buffer の状態にも `Error` にも出さず、ログにだけ残す。ログに件が入るのは、状態が
//! 完了になった後のことがある。そこで、確定の前に登録した完了の通知がログを読んで欄に置き、欄が埋まるまでは
//! 完了した command buffer を未完了と扱う。ログを読むのは通知だけで、待つ側は欄が埋まるのを期限つきで待つ。
//! この module は device に触らないので、OS に依らず試験する。
//!
//! 投入の状態を決める経路は、command buffer の状態を `ValidationWatch::judge` に通してから集める。
//! 表の錠はほかの錠を取らない葉で、完了の通知は欄だけを書き、表の錠を取らない。
//!
//! 表は command buffer を持たず、番地を鍵にする。番地が別の物に再利用されても古い欄に当たらないように、
//! 投入済みの表は、列が外れるたびに同じ錠の中で、どの未回収の列にも無い番地の登録を消させる。

#[cfg(any(test, feature = "shader-validation"))]
use std::cell::Cell;
#[cfg(any(test, feature = "shader-validation"))]
use std::collections::{HashMap, HashSet};
#[cfg(any(test, feature = "shader-validation"))]
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
#[cfg(any(test, feature = "shader-validation"))]
use std::time::{Duration, Instant};

use super::BufState;

/// ログを読んだ結果の欄。`None` は報告なし、`Some` は失敗の説明。1 回だけ書ける。
/// 「報告なし」を書くのは完了の通知だけ。
#[cfg(any(test, feature = "shader-validation"))]
pub(super) type ReportCell = OnceLock<Option<String>>;

/// ログを読めなかったときの説明。報告の有無が分からないので、失敗にする。
#[cfg(any(test, feature = "shader-validation"))]
pub(super) const UNREADABLE_REPORT: &str =
    "shader validation is enabled but its report could not be read";

/// 完了を待ち終えた側が、完了の通知の結果を待つ時間の上限。
///
/// 待つ列ごと（CPU の解決を済ませる待ちは、くり返しの 1 回ごと）に数える。破棄と、`Drop` が投入済みの列を
/// 待つ所は、全体で 1 つ。公開の待ち 1 回が複数の列を待つと、合計はこの値を超えうる。
#[cfg(feature = "shader-validation")]
pub(super) const REPORT_WAIT: Duration = Duration::from_secs(10);

/// 説明に文を載せる件数の上限。件の総数は別に載せる。
#[cfg(any(test, feature = "shader-validation"))]
pub(super) const REPORT_ENTRY_LIMIT: usize = 4;

/// 1 件の文の文字数の上限。
#[cfg(any(test, feature = "shader-validation"))]
const SENTENCE_LIMIT: usize = 200;

/// 文に残してよい、一重引用符の中の語（MSL の番地の空間の名前）。
#[cfg(any(test, feature = "shader-validation"))]
const ADDRESS_SPACES: [&str; 7] = [
    "device",
    "constant",
    "threadgroup",
    "thread",
    "threadgroup_imageblock",
    "ray_data",
    "object_data",
];

/// 番地の値の前で切った文の終わりに残る、値を導く語。
#[cfg(any(test, feature = "shader-validation"))]
const ADDRESS_LEAD: &str = " at GPU address";

/// 文の終わりの空白と区切り（句点・コロン・コンマ）を外す。
#[cfg(any(test, feature = "shader-validation"))]
fn trim_end_marks(sentence: &str) -> &str {
    sentence.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '.' | ':' | ','))
}

/// 番地の空間の名前でない物を囲む（または閉じていない）最初の一重引用符の位置。
#[cfg(any(test, feature = "shader-validation"))]
fn foreign_quote(line: &str) -> Option<usize> {
    let mut rest = 0;
    while let Some(open) = line[rest..].find('\'').map(|at| rest + at) {
        let Some(length) = line[open + 1..].find('\'') else {
            return Some(open);
        };
        let close = open + 1 + length;
        if !ADDRESS_SPACES.contains(&&line[open + 1..close]) {
            return Some(open);
        }
        rest = close + 1;
    }
    None
}

/// 1 件の説明のうち、種類を表す文だけを取り出す。
///
/// 1 行目を、二重引用符・番地の空間の名前でない一重引用符・山括弧・16 進の値・区切りの斜線・実行していた
/// 関数の節の、最初に現れる所で切る。
/// ラベル・関数名・アドレス・パス・ほかの行（確保の場所、パイプラインの識別子）は残さない。
/// 終わりの区切りと、値を失った `ADDRESS_LEAD` も外す。
#[cfg(any(test, feature = "shader-validation"))]
fn kind_sentence(description: &str) -> String {
    let line = description
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default();
    let cut = ["\"", "<", "0x", "/", ", executing "]
        .iter()
        .filter_map(|mark| line.find(mark))
        .chain(foreign_quote(line))
        .min()
        .unwrap_or(line.len());
    let sentence: String = line[..cut]
        .chars()
        .filter(|c| !c.is_control())
        .take(SENTENCE_LIMIT)
        .collect();
    let sentence = trim_end_marks(sentence.trim_start());
    let sentence = sentence
        .strip_suffix(ADDRESS_LEAD)
        .map_or(sentence, trim_end_marks);
    if sentence.is_empty() {
        "unreadable entry".to_owned()
    } else {
        sentence.to_owned()
    }
}

/// 読んだログから、失敗の説明を作る。報告が無ければ `None`。
///
/// `log` が `None` なら、ログの入れ物が読める形でなかったので、失敗の説明を返す。`Some` は件の総数と、
/// 先頭から `REPORT_ENTRY_LIMIT` 件までの説明（読めない件は `None`）。結果は `limit` バイトを超えない。
#[cfg(any(test, feature = "shader-validation"))]
pub(super) fn report_of_log(
    log: Option<(usize, Vec<Option<String>>)>,
    limit: usize,
) -> Option<String> {
    let Some((total, descriptions)) = log else {
        return Some(UNREADABLE_REPORT.to_owned());
    };
    if total == 0 {
        return None;
    }
    let sentences: Vec<String> = descriptions
        .iter()
        .take(REPORT_ENTRY_LIMIT)
        .map(|d| kind_sentence(d.as_deref().unwrap_or_default()))
        .collect();
    let mut message = format!(
        "shader validation reported {total} error(s): {}",
        sentences.join("; ")
    );
    let mut end = limit.min(message.len());
    while !message.is_char_boundary(end) {
        end -= 1;
    }
    message.truncate(end);
    Some(message)
}

#[cfg(any(test, feature = "shader-validation"))]
struct Watched {
    sequence: u64,
    cell: Arc<ReportCell>,
}

#[cfg(any(test, feature = "shader-validation"))]
struct Inner {
    /// command buffer の番地から、完了の通知を登録した物への表。
    watched: HashMap<usize, Watched>,
    /// 報告で失敗にした投入の通し番号から説明への表。件数は失敗の件数と同じ。
    reports: HashMap<u64, String>,
}

/// 検証の報告を待つ command buffer の表。`shader-validation` の無いビルドは何も持たず、状態を変えない。
pub(super) struct ValidationWatch {
    #[cfg(any(test, feature = "shader-validation"))]
    inner: Mutex<Inner>,
}

impl ValidationWatch {
    pub(super) fn new() -> Self {
        Self {
            #[cfg(any(test, feature = "shader-validation"))]
            inner: Mutex::new(Inner {
                watched: HashMap::new(),
                reports: HashMap::new(),
            }),
        }
    }

    /// command buffer の状態 `observed` に、報告の判定を掛ける。
    ///
    /// 登録の無い物と、完了でない物はそのまま（`Error` は報告より先に決まる）。完了した登録済みの物は、
    /// 欄が空なら未完了、報告があれば失敗にして投入の番号の説明を残し、無ければ完了。
    #[cfg(any(test, feature = "shader-validation"))]
    pub(super) fn judge(&self, key: usize, observed: BufState) -> BufState {
        if observed != BufState::Done {
            return observed;
        }
        let mut inner = self.lock();
        let Some((sequence, report)) = inner
            .watched
            .get(&key)
            .map(|w| (w.sequence, w.cell.get().cloned()))
        else {
            return observed;
        };
        match report {
            None => BufState::Running,
            Some(None) => BufState::Done,
            Some(Some(message)) => {
                inner.reports.entry(sequence).or_insert(message);
                BufState::Failed
            }
        }
    }

    #[cfg(not(any(test, feature = "shader-validation")))]
    pub(super) fn judge(&self, _key: usize, observed: BufState) -> BufState {
        observed
    }

    /// 完了を待ち終えた command buffer の欄を、完了の通知が書くまで待つ。登録の無い物と書き終えた物はすぐ戻る。
    ///
    /// 待つ時間は `budget` の残りまでで、使った分を引く。期限が切れたら、読めなかった報告を書いて失敗にする。
    /// 戻るときは、登録のある command buffer の欄は埋まっている。待つ間は表の錠を持たない。
    #[cfg(any(test, feature = "shader-validation"))]
    pub(super) fn seal(&self, key: usize, budget: &Cell<Duration>) {
        let cell = self.lock().watched.get(&key).map(|w| Arc::clone(&w.cell));
        let Some(cell) = cell else {
            return;
        };
        let started = Instant::now();
        while cell.get().is_none() {
            let left = budget.get().saturating_sub(started.elapsed());
            if left.is_zero() {
                // 通知が直前に書いていれば、何も変えない。
                let _ = cell.set(Some(UNREADABLE_REPORT.to_owned()));
                break;
            }
            std::thread::sleep(left.min(Duration::from_millis(1)));
        }
        budget.set(budget.get().saturating_sub(started.elapsed()));
    }

    /// 投入 `sequence` の command buffer を表に置き、完了の通知が書く欄を返す。
    #[cfg(any(test, feature = "shader-validation"))]
    pub(super) fn watch(&self, key: usize, sequence: u64) -> Arc<ReportCell> {
        let cell = Arc::new(ReportCell::new());
        self.lock().watched.insert(
            key,
            Watched {
                sequence,
                cell: Arc::clone(&cell),
            },
        );
        cell
    }

    /// `referenced` に無い登録を手放す。どの未回収の列にも無い command buffer は、もう状態を聞かれない。
    ///
    /// 投入済みの表の錠の中から呼ぶ（列の追加と登録の間に割り込まないため）。登録が無ければ `referenced` を読まない。
    #[cfg(any(test, feature = "shader-validation"))]
    pub(super) fn retain_referenced(&self, referenced: impl IntoIterator<Item = usize>) {
        let mut inner = self.lock();
        if inner.watched.is_empty() {
            return;
        }
        let referenced: HashSet<usize> = referenced.into_iter().collect();
        inner.watched.retain(|key, _| referenced.contains(key));
    }

    /// 登録の件数。
    #[cfg(test)]
    fn watched_len(&self) -> usize {
        self.lock().watched.len()
    }

    /// 投入 `sequence` を報告で失敗にしていれば、その説明。
    pub(super) fn report_of(&self, sequence: u64) -> Option<String> {
        #[cfg(any(test, feature = "shader-validation"))]
        {
            self.lock().reports.get(&sequence).cloned()
        }
        #[cfg(not(any(test, feature = "shader-validation")))]
        {
            let _ = sequence;
            None
        }
    }

    /// 表の錠を取る。更新は挿入と削除だけなので、汚れていても中身を使う。
    #[cfg(any(test, feature = "shader-validation"))]
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    const LIMIT: usize = 4096;
    const SAMPLE: &str = "Invalid load in 'device' or 'constant' address space at offset 80, executing compute function: \"read_past_end\" \nMTLBuffer: <no label>, length:64,  gpuAddress: 0x11000008c800, resident:Read Write\n\npipeline: \"(null)\", pipeline UID: \"C8F3\"\n\nMTLBuffer allocated here: /Users/someone/app";

    /// 種類の名前・報告の文（番地の後ろなど、切った先は含まない）・組み立てた後の文。
    pub(in super::super) const REPORTED_SENTENCES: [(&str, &str, &str); 5] = [
        (
            "write-past-end",
            "Invalid store in 'device' or 'constant' address space at offset 80",
            "Invalid store in 'device' or 'constant' address space at offset 80",
        ),
        (
            "null-buffer",
            "Invalid load in 'device' or 'constant' address space at GPU address",
            "Invalid load in 'device' or 'constant' address space",
        ),
        ("null-texture", "Null texture access", "Null texture access"),
        (
            "texture-type",
            "Invalid texture type MTLTextureType3D bound to shader, expected MTLTextureType2D.",
            "Invalid texture type MTLTextureType3D bound to shader, expected MTLTextureType2D",
        ),
        (
            "non-resident",
            "Invalid load in 'device' or 'constant' address space at offset 0",
            "Invalid load in 'device' or 'constant' address space at offset 0",
        ),
    ];

    fn watch() -> (ValidationWatch, Arc<ReportCell>) {
        let watch = ValidationWatch::new();
        let cell = watch.watch(1, 7);
        (watch, cell)
    }

    #[test]
    fn a_completed_buffer_stays_running_until_its_report_is_read() {
        let (watch, cell) = watch();
        assert_eq!(watch.judge(1, BufState::Done), BufState::Running);
        assert_eq!(watch.report_of(7), None);
        cell.set(None).expect("first");
        assert_eq!(watch.judge(1, BufState::Done), BufState::Done);
        assert_eq!(watch.report_of(7), None);
    }

    #[test]
    fn a_report_turns_the_completed_buffer_into_a_failure() {
        let (watch, cell) = watch();
        cell.set(Some("r".into())).expect("first");
        assert_eq!(watch.judge(1, BufState::Done), BufState::Failed);
        assert_eq!(watch.report_of(7).as_deref(), Some("r"));
        // 表から手放した後も、失敗にした投入の説明は残る。
        watch.retain_referenced([]);
        assert_eq!(watch.report_of(7).as_deref(), Some("r"));
    }

    #[test]
    fn a_running_or_errored_buffer_and_an_unwatched_buffer_are_unchanged() {
        let (watch, cell) = watch();
        for observed in [BufState::Running, BufState::Failed] {
            assert_eq!(watch.judge(1, observed), observed);
        }
        cell.set(Some("r".into())).expect("first");
        assert_eq!(watch.judge(1, BufState::Failed), BufState::Failed);
        assert_eq!(watch.report_of(7), None);
        assert_eq!(watch.judge(2, BufState::Done), BufState::Done);
    }

    #[test]
    fn a_wait_that_returns_first_keeps_the_later_notification() {
        for report in [Some("r".to_owned()), None] {
            let (watch, cell) = watch();
            let budget = Cell::new(Duration::from_secs(60));
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    std::thread::sleep(Duration::from_millis(20));
                    // 待つ間は表の錠を持たないので、ほかのスレッドは同じ表を聞ける。
                    assert_eq!(watch.judge(1, BufState::Done), BufState::Running);
                    cell.set(report.clone()).expect("the waiter must not write");
                });
                watch.seal(1, &budget);
            });
            let expected = match report {
                Some(_) => BufState::Failed,
                None => BufState::Done,
            };
            assert_eq!(watch.judge(1, BufState::Done), expected);
            assert_eq!(watch.report_of(7), report);
            assert!(budget.get() < Duration::from_secs(60));
        }
    }

    #[test]
    fn an_expired_wait_for_the_notification_fails_the_submission() {
        let (watch, cell) = watch();
        let second = watch.watch(2, 8);
        // 期限は、待つ物の全体で 1 つ。
        let budget = Cell::new(Duration::from_millis(3));
        watch.seal(1, &budget);
        assert_eq!(budget.get(), Duration::ZERO);
        watch.seal(2, &budget);
        for (key, sequence) in [(1, 7), (2, 8)] {
            assert_eq!(watch.judge(key, BufState::Done), BufState::Failed);
            assert_eq!(
                watch.report_of(sequence).as_deref(),
                Some(UNREADABLE_REPORT)
            );
        }
        assert!(cell.set(None).is_err());
        assert!(second.set(None).is_err());
    }

    #[test]
    fn sealing_does_not_wait_for_a_written_or_unknown_entry() {
        let (watch, cell) = watch();
        cell.set(None).expect("first");
        let budget = Cell::new(Duration::ZERO);
        for key in [1, 2] {
            watch.seal(key, &budget);
        }
        assert_eq!(watch.judge(1, BufState::Done), BufState::Done);
        assert_eq!(watch.judge(2, BufState::Done), BufState::Done);
        assert_eq!(watch.report_of(7), None);
    }

    #[test]
    fn reclaiming_releases_the_buffers_that_no_pending_group_holds() {
        use super::super::{Submissions, submission_state_of};
        use std::collections::BTreeMap;

        let watch = Arc::new(ValidationWatch::new());
        let first = watch.watch(1, 1);
        let second = watch.watch(2, 2);
        let classify = |group: &Vec<usize>| {
            submission_state_of(group.iter().map(|&key| watch.judge(key, BufState::Done)))
        };
        let mut subs: Submissions<Vec<usize>> = Submissions::new();
        let hook = Arc::clone(&watch);
        subs.on_release(move |pending: &BTreeMap<u64, Vec<usize>>| {
            hook.retain_referenced(pending.values().flatten().copied());
        });
        // 投入 2 は、投入 1 の command buffer を引き継ぐ。
        subs.pending.insert(1, vec![1]);
        subs.pending.insert(2, vec![2, 1]);
        subs.next_sequence = 3;
        first.set(None).expect("first");
        subs.reclaim(classify);
        // 投入 1 は回収したが、投入 2 の列がまだ持つので、番地 1 の登録は残る。
        assert_eq!(subs.watermark, 1);
        assert_eq!(watch.watched_len(), 2);
        second.set(Some("r".into())).expect("first");
        subs.reclaim(classify);
        assert_eq!(subs.watermark, 2);
        assert_eq!(watch.watched_len(), 0);
        // 回収で失敗にした投入の説明は残る。
        assert_eq!(watch.report_of(2).as_deref(), Some("r"));
    }

    #[test]
    fn a_panic_in_a_later_group_leaves_no_registration_of_the_released_one() {
        use super::super::{GroupState, Submissions};
        use std::collections::BTreeMap;
        use std::panic::{AssertUnwindSafe, catch_unwind};

        let watch = Arc::new(ValidationWatch::new());
        let _cells = [watch.watch(1, 1), watch.watch(2, 2)];
        let mut subs: Submissions<Vec<usize>> = Submissions::new();
        let hook = Arc::clone(&watch);
        subs.on_release(move |pending: &BTreeMap<u64, Vec<usize>>| {
            hook.retain_referenced(pending.values().flatten().copied());
        });
        subs.pending.insert(1, vec![1]);
        subs.pending.insert(2, vec![2]);
        subs.next_sequence = 3;
        let unwound = catch_unwind(AssertUnwindSafe(|| {
            subs.reclaim(|group| {
                assert_eq!(group, &vec![1], "the second group panics");
                GroupState::Completed
            });
        }));
        assert!(unwound.is_err());
        assert_eq!(subs.watermark, 1);
        assert_eq!(watch.watched_len(), 1);
    }

    #[test]
    fn an_expired_wait_and_a_callback_treat_an_unread_report_as_unfinished() {
        use super::super::{CompletionState, Submissions, poll_until, submission_state_of};
        use std::time::Duration;

        let watch = ValidationWatch::new();
        let cell = watch.watch(1, 1);
        // 鍵 1 は完了して欄が空、鍵 2 は走っている。
        let classify = |group: &Vec<usize>| {
            submission_state_of(group.iter().map(|&key| {
                let observed = if key == 2 {
                    BufState::Running
                } else {
                    BufState::Done
                };
                watch.judge(key, observed)
            }))
        };
        let mut subs: Submissions<Vec<usize>, u32> = Submissions::new();
        subs.pending.insert(1, vec![1]);
        subs.pending.insert(2, vec![2]);
        subs.next_sequence = 3;
        for sequence in [1, 2] {
            for limit in [Duration::ZERO, Duration::from_millis(3)] {
                assert_eq!(
                    poll_until(limit, || subs.reclaim_and_state_of(sequence, classify)),
                    None,
                    "sequence {sequence}"
                );
            }
        }
        assert_eq!(subs.register(1, 0, 0, 10, classify), None);
        assert!(subs.take_terminal(0, classify).is_empty());
        cell.set(None).expect("first");
        assert_eq!(
            subs.take_terminal(0, classify),
            vec![(10, 0, CompletionState::Complete)]
        );
        assert_eq!(
            poll_until(Duration::ZERO, || subs.reclaim_and_state_of(1, classify)),
            Some(CompletionState::Complete)
        );
    }

    #[test]
    fn a_submission_is_pending_until_its_report_is_read_and_dependents_fail_with_it() {
        use super::super::{CompletionStateEx, Submissions, submission_state_of};

        let watch = ValidationWatch::new();
        let cell = watch.watch(1, 1);
        let classify = |group: &Vec<usize>| {
            submission_state_of(group.iter().map(|&key| watch.judge(key, BufState::Done)))
        };
        let mut subs: Submissions<Vec<usize>> = Submissions::new();
        // 投入 2 は、投入 1 の command buffer を引き継ぐ。
        subs.pending.insert(1, vec![1]);
        subs.pending.insert(2, vec![2, 1]);
        subs.next_sequence = 3;
        for sequence in [1, 2] {
            assert_eq!(
                subs.reclaim_and_state_ex_of(sequence, classify),
                CompletionStateEx::Pending
            );
        }
        cell.set(Some("r".into())).expect("first");
        for sequence in [1, 2] {
            assert_eq!(
                subs.reclaim_and_state_ex_of(sequence, classify),
                CompletionStateEx::RuntimeError
            );
        }
        assert_eq!(watch.report_of(1).as_deref(), Some("r"));
        assert_eq!(watch.report_of(2), None);
    }

    #[test]
    fn retain_keeps_only_the_referenced_buffers() {
        let (watch, _cell) = watch();
        watch.retain_referenced([1]);
        assert_eq!(watch.judge(1, BufState::Done), BufState::Running);
        watch.retain_referenced([]);
        assert_eq!(watch.judge(1, BufState::Done), BufState::Done);
    }

    #[test]
    fn the_message_keeps_the_kind_and_drops_names_addresses_and_paths() {
        let message = report_of_log(Some((1, vec![Some(SAMPLE.into())])), LIMIT).expect("report");
        assert_eq!(
            message,
            "shader validation reported 1 error(s): Invalid load in 'device' or 'constant' address space at offset 80"
        );
        for text in [
            "a label <x>",
            "a label \"secret\"",
            "a label /private/x",
            "a label 0xdead",
        ] {
            assert_eq!(kind_sentence(text), "a label");
        }
        for text in [
            "a label 'secret'",
            "a label 'device_x'",
            "a label 'device",
            "a label 'device' 'secret'",
        ] {
            let expected = if text.ends_with("'device' 'secret'") {
                "a label 'device'"
            } else {
                "a label"
            };
            assert_eq!(kind_sentence(text), expected, "{text}");
        }
        assert_eq!(
            kind_sentence("load in 'threadgroup' and 'ray_data' space"),
            "load in 'threadgroup' and 'ray_data' space"
        );
        for text in ["", "\n \n", "\"only a name\""] {
            assert_eq!(kind_sentence(text), "unreadable entry");
        }
    }

    /// 種類の試験で出る 5 つの文（`REPORTED_SENTENCES`）と範囲外の読みの文に、名前・番地・パスを続けても、
    /// 種類の文だけが残る。後ろに続ける部分は、この試験が作った例。
    #[test]
    fn the_reported_sentences_end_before_names_addresses_and_paths() {
        let read = "Invalid load in 'device' or 'constant' address space at offset 80";
        let rest = SAMPLE.strip_prefix(read).expect("the first sentence");
        let sentences = REPORTED_SENTENCES
            .iter()
            .map(|(_, given, kept)| (*given, *kept))
            .chain([(read, read)]);
        for (given, kept) in sentences {
            assert_eq!(kind_sentence(given), kept);
            for tail in [
                rest,
                " 0x11000008c800, executing compute function: \"secret\"",
                ": 0x0.",
                " <secret>",
                " 'secret'",
                " \"secret\"",
                " /Users/secret/app",
                ".\nMTLBuffer: secret, gpuAddress: 0x11000008c800",
            ] {
                let entry = format!("{given}{tail}");
                assert_eq!(kind_sentence(&entry), kept, "{entry}");
            }
        }
        // 値を導く語は、文の終わりにあるときだけ外す。
        let kept = "load at GPU address space";
        assert_eq!(kind_sentence(kept), kept);
        assert_eq!(kind_sentence(" at GPU address 0x0"), "at GPU address");
        assert_eq!(kind_sentence("... 0x0"), "unreadable entry");
    }

    #[test]
    fn an_empty_log_is_no_report_and_an_unreadable_one_is_a_failure() {
        assert_eq!(report_of_log(Some((0, Vec::new())), LIMIT), None);
        assert_eq!(
            report_of_log(None, LIMIT).as_deref(),
            Some(UNREADABLE_REPORT)
        );
        assert_eq!(
            report_of_log(Some((1, vec![None])), LIMIT).as_deref(),
            Some("shader validation reported 1 error(s): unreadable entry")
        );
    }

    #[test]
    fn the_message_is_bounded_in_entries_and_bytes() {
        let many = vec![Some("k".to_owned()); REPORT_ENTRY_LIMIT + 3];
        let message = report_of_log(Some((100, many)), LIMIT).expect("report");
        assert_eq!(
            message,
            "shader validation reported 100 error(s): k; k; k; k"
        );
        let long = vec![Some("あ".repeat(1000)); REPORT_ENTRY_LIMIT];
        for limit in [0, 1, 50, 51, 52, LIMIT] {
            let message = report_of_log(Some((4, long.clone())), limit).expect("report");
            assert!(message.len() <= limit);
        }
    }
}
