//! 検証を有効にしたパイプラインを使う投入の、検証の報告の判定と文字列の組み立て（TASK-1570 のポインタ）。
//!
//! Metal は、報告を command buffer の状態にも `Error` にも出さず、ログにだけ残す。ログに件が入るのは、状態が
//! 完了になった後のことがある。そこで、確定の前に登録した完了の通知がログを読んで欄に置き、欄が埋まるまでは
//! 完了した command buffer を未完了と扱う。この module は device に触らないので、OS に依らず試験する。
//!
//! 投入の状態を決める経路は、command buffer の状態を `ValidationWatch::judge` に通してから集める。
//! 表の錠はほかの錠を取らない葉で、完了の通知は欄だけを書き、表の錠を取らない。

#[cfg(any(test, feature = "shader-validation"))]
use std::collections::{HashMap, HashSet};
use std::marker::PhantomData;
#[cfg(any(test, feature = "shader-validation"))]
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use super::BufState;

/// 完了の通知が書く欄。`None` は報告なし、`Some` は報告の説明。1 回だけ書ける。
#[cfg(any(test, feature = "shader-validation"))]
pub(super) type ReportCell = OnceLock<Option<String>>;

/// ログを読めなかったときの説明。報告の有無が分からないので、失敗にする。
#[cfg(any(test, feature = "shader-validation"))]
pub(super) const UNREADABLE_REPORT: &str =
    "shader validation is enabled but its report could not be read";

/// 説明に文を載せる件数の上限。件の総数は別に載せる。
#[cfg(any(test, feature = "shader-validation"))]
pub(super) const REPORT_ENTRY_LIMIT: usize = 4;

/// 1 件の文の文字数の上限。
#[cfg(any(test, feature = "shader-validation"))]
const SENTENCE_LIMIT: usize = 200;

/// 1 件の説明のうち、種類を表す文だけを取り出す。
///
/// 1 行目を、引用符・山括弧・16 進の値・区切りの斜線・実行していた関数の節の、最初に現れる所で切る。
/// ラベル・関数名・アドレス・パス・ほかの行（確保の場所、パイプラインの識別子）は残さない。
#[cfg(any(test, feature = "shader-validation"))]
fn kind_sentence(description: &str) -> String {
    let line = description
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default();
    let cut = ["\"", "<", "0x", "/", ", executing "]
        .iter()
        .filter_map(|mark| line.find(mark))
        .min()
        .unwrap_or(line.len());
    let sentence: String = line[..cut]
        .chars()
        .filter(|c| !c.is_control())
        .take(SENTENCE_LIMIT)
        .collect();
    let sentence = sentence
        .trim()
        .trim_end_matches([':', ','])
        .trim_end()
        .to_owned();
    if sentence.is_empty() {
        "unreadable entry".to_owned()
    } else {
        sentence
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
struct Watched<B> {
    /// 鍵（番地）が別の物に再利用されないように持つ。
    _buffer: B,
    sequence: u64,
    cell: Arc<ReportCell>,
}

#[cfg(any(test, feature = "shader-validation"))]
struct Inner<B> {
    /// command buffer の番地から、完了の通知を登録した物への表。
    watched: HashMap<usize, Watched<B>>,
    /// 報告で失敗にした投入の通し番号から説明への表。件数は失敗の件数と同じ。
    reports: HashMap<u64, String>,
}

/// 検証の報告を待つ command buffer の表。`shader-validation` の無いビルドは何も持たず、状態を変えない。
pub(super) struct ValidationWatch<B> {
    #[cfg(any(test, feature = "shader-validation"))]
    inner: Mutex<Inner<B>>,
    _buffer: PhantomData<B>,
}

impl<B> ValidationWatch<B> {
    pub(super) fn new() -> Self {
        Self {
            #[cfg(any(test, feature = "shader-validation"))]
            inner: Mutex::new(Inner {
                watched: HashMap::new(),
                reports: HashMap::new(),
            }),
            _buffer: PhantomData,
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

    /// 完了を待ち終えた command buffer の欄が空なら、`read` の結果で埋める。
    ///
    /// 待ちが完了の通知より先に戻っても、報告の無い投入を失敗にしない。`read` は表の錠を持たずに呼ぶ。
    /// 通知と同時に書いても、先に書いた方が残り、どちらも同じ読み方の結果になる。
    #[cfg(any(test, feature = "shader-validation"))]
    pub(super) fn seal(&self, key: usize, read: impl FnOnce() -> Option<String>) {
        let cell = self.lock().watched.get(&key).map(|w| Arc::clone(&w.cell));
        if let Some(cell) = cell
            && cell.get().is_none()
        {
            // 通知が先に書いていれば、何も変えない。
            let _ = cell.set(read());
        }
    }

    /// 投入 `sequence` の command buffer を表に置き、完了の通知が書く欄を返す。
    #[cfg(any(test, feature = "shader-validation"))]
    pub(super) fn watch(&self, key: usize, buffer: B, sequence: u64) -> Arc<ReportCell> {
        let cell = Arc::new(ReportCell::new());
        self.lock().watched.insert(
            key,
            Watched {
                _buffer: buffer,
                sequence,
                cell: Arc::clone(&cell),
            },
        );
        cell
    }

    /// `referenced` に無い登録を手放す。どの未回収の列にも無い command buffer は、もう状態を聞かれない。
    #[cfg(any(test, feature = "shader-validation"))]
    pub(super) fn retain(&self, referenced: &HashSet<usize>) {
        self.lock()
            .watched
            .retain(|key, _| referenced.contains(key));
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
    fn lock(&self) -> MutexGuard<'_, Inner<B>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: usize = 4096;
    const SAMPLE: &str = "Invalid load in 'device' or 'constant' address space at offset 80, executing compute function: \"read_past_end\" \nMTLBuffer: <no label>, length:64,  gpuAddress: 0x11000008c800, resident:Read Write\n\npipeline: \"(null)\", pipeline UID: \"C8F3\"\n\nMTLBuffer allocated here: /Users/someone/app";

    fn watch() -> (ValidationWatch<()>, Arc<ReportCell>) {
        let watch = ValidationWatch::new();
        let cell = watch.watch(1, (), 7);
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
        watch.retain(&HashSet::new());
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
    fn a_wait_that_returns_before_the_notification_reads_the_log_itself() {
        // 待ちが先に戻り、通知が後から来る。待った側が読んだ結果が残る。
        let (watch, cell) = watch();
        watch.seal(1, || {
            // 読む間は表の錠を持たないので、同じ表を聞ける。
            assert_eq!(watch.judge(1, BufState::Done), BufState::Running);
            None
        });
        assert_eq!(watch.judge(1, BufState::Done), BufState::Done);
        assert!(cell.set(Some("late".into())).is_err());
        assert_eq!(watch.judge(1, BufState::Done), BufState::Done);

        let (watch, cell) = self::watch();
        watch.seal(1, || Some("r".into()));
        assert!(cell.set(None).is_err());
        assert_eq!(watch.judge(1, BufState::Done), BufState::Failed);
        assert_eq!(watch.report_of(7).as_deref(), Some("r"));
    }

    #[test]
    fn sealing_does_not_read_a_written_or_unknown_entry() {
        let (watch, cell) = watch();
        cell.set(None).expect("first");
        for key in [1, 2] {
            watch.seal(key, || panic!("must not read"));
        }
        assert_eq!(watch.judge(1, BufState::Done), BufState::Done);
    }

    #[test]
    fn an_expired_wait_and_a_callback_treat_an_unread_report_as_unfinished() {
        use super::super::{CompletionState, Submissions, poll_until, submission_state_of};
        use std::time::Duration;

        let watch: ValidationWatch<()> = ValidationWatch::new();
        let cell = watch.watch(1, (), 1);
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

        let watch: ValidationWatch<()> = ValidationWatch::new();
        let cell = watch.watch(1, (), 1);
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
        watch.retain(&HashSet::from([1]));
        assert_eq!(watch.judge(1, BufState::Done), BufState::Running);
        watch.retain(&HashSet::new());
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
        for text in ["", "\n \n", "\"only a name\""] {
            assert_eq!(kind_sentence(text), "unreadable entry");
        }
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
