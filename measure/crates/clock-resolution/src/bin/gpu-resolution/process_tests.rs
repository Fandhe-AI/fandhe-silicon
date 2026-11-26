//! 子の終了の待ち（`process::drive`）と回収（`process::reap_bounded`）の試験（TASK-2950・Issue #8400 のポインタ）。
//!
//! 注入した操作の列で、どの経路でも「回収」が「シグナル」より前に来ないことと、時間の上限を縛る。
//! 実物の `ps`・`/bin/kill` を使う試験は Unix だけで流れる。

use crate::process::{
    ChildState, CleanupFault, FailureStage, HELPER_TIMEOUT, Observation, Ops, Outcome, POLL_STEP,
    Signal, count_live_in_group, drive, parse_ps_stat,
};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// 記録する操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    Observe(Duration),
    Signal(Signal, Duration),
    KillLeader,
    GroupLive(Duration),
    Reap(Duration),
    Sleep(Duration),
}

/// 台本どおりに答える操作。時刻は `offsets` があればその値（足りなければ最後）、無ければ呼び出しごとに `step` ずつ進む。
struct Fake {
    base: Instant,
    offsets: Vec<Duration>,
    step: Duration,
    calls: usize,
    observations: VecDeque<Observation>,
    group_live: VecDeque<Option<usize>>,
    kill_ok: bool,
    term_ok: bool,
    reap: Option<bool>,
    /// 標準出力が上限を超えたと分かっているかの台本。尽きたら `false`。
    over_limit: VecDeque<bool>,
    events: Vec<Event>,
}

impl Fake {
    fn new(observations: &[Observation], offsets_ms: &[u64]) -> Self {
        Self {
            base: Instant::now(),
            offsets: offsets_ms
                .iter()
                .map(|ms| Duration::from_millis(*ms))
                .collect(),
            step: Duration::ZERO,
            calls: 0,
            observations: observations.iter().copied().collect(),
            group_live: VecDeque::new(),
            kill_ok: true,
            term_ok: true,
            reap: Some(true),
            over_limit: VecDeque::new(),
            events: Vec::new(),
        }
    }
}

impl Ops for Fake {
    fn now(&mut self) -> Instant {
        let i = self.calls;
        self.calls += 1;
        if self.offsets.is_empty() {
            return self.base + self.step * u32::try_from(i).unwrap();
        }
        self.base + self.offsets[i.min(self.offsets.len() - 1)]
    }
    fn observe(&mut self, deadline: Instant) -> Observation {
        self.events.push(Event::Observe(
            deadline.saturating_duration_since(self.base),
        ));
        self.observations.pop_front().unwrap_or(Observation::Zombie)
    }
    fn signal(&mut self, signal: Signal, limit: Duration) -> bool {
        self.events.push(Event::Signal(signal, limit));
        match signal {
            Signal::Term => self.term_ok,
            Signal::Kill => self.kill_ok,
        }
    }
    fn kill_leader(&mut self) {
        self.events.push(Event::KillLeader);
    }
    fn group_live(&mut self, deadline: Instant) -> Option<usize> {
        self.events.push(Event::GroupLive(
            deadline.saturating_duration_since(self.base),
        ));
        // 台本が尽きたらグループは止まっている。
        self.group_live.pop_front().unwrap_or(Some(0))
    }
    fn reap(&mut self, limit: Duration) -> Option<bool> {
        self.events.push(Event::Reap(limit));
        self.reap
    }
    fn output_over_limit(&mut self) -> bool {
        self.over_limit.pop_front().unwrap_or(false)
    }
    fn sleep(&mut self, duration: Duration) {
        self.events.push(Event::Sleep(duration));
    }
}

/// 実物の子を起動する試験を、プロセスの中で 1 つずつ流すための共有の錠。
///
/// macOS の std は `pipe2` が無いので、パイプを `pipe()` で作ってから close-on-exec を付ける（2 回の呼び出しで、
/// 原子的でない）。`Command` の起動は `posix_spawn` で、`POSIX_SPAWN_CLOEXEC_DEFAULT` は付けない。このため、
/// 別のスレッドが子を起動する瞬間にパイプを作っていると、書き込み端がその子に漏れうる。漏れた先が長生きの子
/// （`sleep` など）だと、標準出力の EOF がその子の終わりまで来ない。試験は既定で並行に流れるので、子を起動する試験は
/// この錠を持って直列にする。本番の bin は 1 つのスレッドから順に子を起動するので、この競合には当たらない
/// （そのため `process.rs` には錠を置かない）。
///
/// 同じスレッドが既に持っているときは取り直さず、何もしない印を返す（錠を持つ試験の中から、錠を取る部品
/// 〔試験の一時ディレクトリの確認〕を呼んでも止まらない）。
///
/// 錠を取ったら、本番の入口（`run_bounded`）と同じく、子を回収できること（`SIGCHLD` が無視されていない）を確かめ、
/// できなければ試験を落とす。試験が直接起動した子の pid・グループの ID へシグナルを送る試験も、この錠を取るので、
/// 自動で回収されて再利用された ID へシグナルを送らない。
pub(crate) fn real_process_guard() -> ProcessGuard {
    take_real_process_guard(true)
}

/// [`real_process_guard`] の、子を回収できることを確かめない版。`SIGCHLD` を無視した環境で本番の入口が子を
/// 起動しないことを確かめる内側の実行だけが使う（その実行は、直接起動した子の ID へシグナルを送らない）。
#[cfg(target_os = "linux")]
fn real_process_guard_without_reap_check() -> ProcessGuard {
    take_real_process_guard(false)
}

fn take_real_process_guard(check_reapable: bool) -> ProcessGuard {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    if HELD.with(std::cell::Cell::get) {
        return ProcessGuard(None);
    }
    // 別の試験が panic して錠が汚れていても、直列にする目的には影響しないので中身を使う。
    let guard = LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    #[cfg(unix)]
    assert!(
        !check_reapable
            || crate::process::children_are_reapable(
                std::time::Instant::now() + std::time::Duration::from_secs(10)
            ),
        "children must be reapable (SIGCHLD must not be ignored) before a test starts real processes"
    );
    // Unix 以外は子を起動する試験が流れないので、確かめない。
    #[cfg(not(unix))]
    let _ = check_reapable;
    HELD.with(|held| held.set(true));
    ProcessGuard(Some(guard))
}

thread_local! {
    /// このスレッドが [`real_process_guard`] の錠を持っているか。
    static HELD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// [`real_process_guard`] が返す印。錠を取ったときだけ中身を持ち、落とすときに持っている印を外してから錠を放す。
pub(crate) struct ProcessGuard(Option<std::sync::MutexGuard<'static, ()>>);

impl Drop for ProcessGuard {
    fn drop(&mut self) {
        if self.0.is_some() {
            HELD.with(|held| held.set(false));
        }
    }
}

const GRACE: Duration = Duration::from_millis(1000);

/// 回収の後にシグナルが来ない（最後のシグナルが最初の回収より前）。
fn signals_precede_reaping(events: &[Event]) -> bool {
    let last_signal = events
        .iter()
        .rposition(|e| matches!(e, Event::Signal(..) | Event::KillLeader));
    let first_reap = events.iter().position(|e| matches!(e, Event::Reap(_)));
    match (last_signal, first_reap) {
        (Some(s), Some(r)) => s < r,
        _ => true,
    }
}

/// `Fake` で `drive` を流し、結果と操作の列を返す。期限は `base` から 10 秒後。
fn run(mut fake: Fake) -> (Outcome, Vec<Event>) {
    let deadline = fake.base + Duration::from_secs(10);
    let outcome = drive(&mut fake, deadline, GRACE);
    (outcome, fake.events)
}

/// `events` 全体が止める段の列（`TERM`・猶予・`KILL`・1 回以上のグループの停止の確認〔間の待ちを含む〕・回収）か。
///
/// 確認の期限の値は、確認の試験（`a_stop_checks_the_group_with_the_absolute_end_before_reaping`）が確かめる。
fn is_stop(events: &[Event]) -> bool {
    let head = [
        Event::Signal(Signal::Term, HELPER_TIMEOUT),
        Event::Sleep(GRACE),
        Event::Signal(Signal::Kill, HELPER_TIMEOUT),
    ];
    let Some(rest) = events.strip_prefix(&head[..]) else {
        return false;
    };
    let Some((last, check)) = rest.split_last() else {
        return false;
    };
    *last == Event::Reap(HELPER_TIMEOUT)
        && check.iter().any(|e| matches!(e, Event::GroupLive(_)))
        && check
            .iter()
            .all(|e| matches!(e, Event::GroupLive(_) | Event::Sleep(_)))
}

/// `events` が止める段の列で終わるか（最後の `TERM` から後が止める段の列）。
fn ends_with_stop(events: &[Event]) -> bool {
    events
        .iter()
        .rposition(|e| *e == Event::Signal(Signal::Term, HELPER_TIMEOUT))
        .is_some_and(|at| is_stop(&events[at..]))
}

#[test]
fn a_clean_exit_goes_through_observe_signal_group_check_reap_in_that_order() {
    let fake = Fake::new(&[Observation::Running, Observation::Zombie], &[0]);
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Exited { success: true });
    assert_eq!(
        events,
        [
            Event::Observe(HELPER_TIMEOUT),
            Event::Sleep(POLL_STEP),
            Event::Observe(HELPER_TIMEOUT),
            Event::Signal(Signal::Kill, HELPER_TIMEOUT),
            Event::GroupLive(HELPER_TIMEOUT),
            Event::Reap(HELPER_TIMEOUT),
        ]
    );
    assert!(signals_precede_reaping(&events));
}

#[test]
fn a_nonzero_or_signalled_exit_takes_the_same_path_and_is_a_failed_exit() {
    let mut fake = Fake::new(&[Observation::Zombie], &[0]);
    fake.reap = Some(false);
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Exited { success: false });
    assert_eq!(
        events,
        [
            Event::Observe(HELPER_TIMEOUT),
            Event::Signal(Signal::Kill, HELPER_TIMEOUT),
            Event::GroupLive(HELPER_TIMEOUT),
            Event::Reap(HELPER_TIMEOUT),
        ]
    );
    assert!(signals_precede_reaping(&events));
}

#[test]
fn a_failing_kill_after_the_zombie_does_not_turn_a_clean_exit_into_a_failure() {
    let mut fake = Fake::new(&[Observation::Zombie], &[0]);
    fake.kill_ok = false;
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Exited { success: true });
    assert!(!events.contains(&Event::KillLeader));
    assert!(signals_precede_reaping(&events));
}

#[test]
fn a_success_waits_until_the_group_has_no_live_process() {
    let mut fake = Fake::new(&[Observation::Zombie], &[0]);
    fake.group_live = [Some(2), Some(1), Some(0)].into();
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Exited { success: true });
    assert_eq!(
        events,
        [
            Event::Observe(HELPER_TIMEOUT),
            Event::Signal(Signal::Kill, HELPER_TIMEOUT),
            Event::GroupLive(HELPER_TIMEOUT),
            Event::Sleep(POLL_STEP),
            Event::GroupLive(HELPER_TIMEOUT),
            Event::Sleep(POLL_STEP),
            Event::GroupLive(HELPER_TIMEOUT),
            Event::Reap(HELPER_TIMEOUT),
        ]
    );
    assert!(signals_precede_reaping(&events));
}

#[test]
fn a_stopped_result_received_after_the_check_deadline_is_not_accepted() {
    // 時刻の列: 期限判定 0、`Z` の後 0、確認の終わりの基準 0、確認の先頭 0、`group_live` の後に取り直した 3000 ms。
    // `group_live` は「止まった」を返すが、その時点で確認の期限（2 秒）を過ぎているので、確かめたことにしない。
    let mut fake = Fake::new(&[Observation::Zombie], &[0, 0, 0, 0, 3_000]);
    fake.group_live = [Some(0)].into();
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Failed(FailureStage::GroupStop, None));
    assert!(ends_with_stop(&events), "{events:?}");
    assert!(signals_precede_reaping(&events));
}

#[test]
fn a_helper_is_given_the_absolute_end_of_the_check() {
    // 補助へ渡すのは、確認の終わり（基準の時刻から 2 秒）の絶対の期限で、補助の中で作り直した期限ではない。
    let mut fake = Fake::new(&[Observation::Zombie], &[0]);
    fake.group_live = [Some(0)].into();
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Exited { success: true });
    assert!(
        events.contains(&Event::GroupLive(HELPER_TIMEOUT)),
        "{events:?}"
    );
}

#[test]
fn a_group_that_never_stops_fails_through_the_stop_stage() {
    // 時計は呼び出しごとに 700 ms 進む。グループは止まらず、2 秒の上限で失敗する。止める段の `KILL` の後も止まらないので、
    // 後始末でもグループの停止を確かめられなかったことを添える。
    let mut fake = Fake::new(&[Observation::Zombie], &[]);
    fake.step = Duration::from_millis(700);
    fake.group_live = std::iter::repeat_n(Some(1), 10).collect();
    let (outcome, events) = run(fake);
    assert_eq!(
        outcome,
        Outcome::Failed(FailureStage::GroupStop, Some(CleanupFault::GroupStop))
    );
    assert!(ends_with_stop(&events), "{events:?}");
    assert!(signals_precede_reaping(&events));
}

#[test]
fn a_ps_that_cannot_count_the_group_fails_through_the_stop_stage() {
    let mut fake = Fake::new(&[Observation::Zombie], &[0]);
    fake.group_live = [None].into();
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Failed(FailureStage::GroupStop, None));
    assert!(ends_with_stop(&events), "{events:?}");
    assert!(signals_precede_reaping(&events));
}

#[test]
fn the_group_check_gives_up_without_sleeping_when_the_clock_passed_its_end_during_a_helper() {
    // 時刻の列: 期限判定 0、`Z` の後 0、確認の終わりの基準 0、確認の先頭 0、`group_live` の後に取り直した 3000 ms。
    let mut fake = Fake::new(&[Observation::Zombie], &[0, 0, 0, 0, 3_000]);
    fake.group_live = [Some(1)].into();
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Failed(FailureStage::GroupStop, None));
    // 取り直した時刻が確認の期限を過ぎているので、待たずに止める段へ進む（`Sleep(POLL_STEP)` が無い）。
    assert!(!events.contains(&Event::Sleep(POLL_STEP)), "{events:?}");
    assert!(ends_with_stop(&events), "{events:?}");
    assert!(signals_precede_reaping(&events));
}

#[test]
fn an_unreapable_leader_after_the_group_stopped_is_a_failure() {
    let mut fake = Fake::new(&[Observation::Zombie], &[0]);
    fake.reap = None;
    let (outcome, _) = run(fake);
    assert_eq!(outcome, Outcome::Failed(FailureStage::Reap, None));
}

#[test]
fn an_expired_deadline_stops_with_term_grace_kill_and_the_group_check_then_reaps() {
    // 1 回目の時刻は期限内、観測の後は期限の後。
    let fake = Fake::new(&[Observation::Running], &[0, 10_001]);
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Failed(FailureStage::Expired, None));
    assert_eq!(events[0], Event::Observe(HELPER_TIMEOUT));
    assert!(is_stop(&events[1..]), "{events:?}");
    assert!(signals_precede_reaping(&events));
}

#[test]
fn an_output_over_the_limit_stops_the_running_child_without_waiting_for_the_deadline() {
    // 観測を 2 回した後に、標準出力が上限を超えたと分かる。期限（10 秒）を待たずに止める段へ進む。
    let mut fake = Fake::new(&[Observation::Running, Observation::Running], &[0]);
    fake.over_limit = [false, true].into();
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Failed(FailureStage::OutputLimit, None));
    assert_eq!(
        events[..3],
        [
            Event::Observe(HELPER_TIMEOUT),
            Event::Sleep(POLL_STEP),
            Event::Observe(HELPER_TIMEOUT),
        ]
    );
    assert!(is_stop(&events[3..]), "{events:?}");
    assert!(signals_precede_reaping(&events));
}

#[test]
fn a_zombie_seen_after_the_deadline_is_stopped_unreaped_and_fails() {
    // `Z` を見た後の時刻が期限を過ぎている（`Z` と期限の競合）。
    let fake = Fake::new(&[Observation::Zombie], &[0, 10_000]);
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Failed(FailureStage::Expired, None));
    assert_eq!(events[0], Event::Observe(HELPER_TIMEOUT));
    assert!(is_stop(&events[1..]), "{events:?}");
    assert!(signals_precede_reaping(&events));
}

#[test]
fn an_unobservable_child_is_stopped_like_a_timeout() {
    let fake = Fake::new(&[Observation::Unobservable], &[0]);
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Failed(FailureStage::Unobservable, None));
    assert_eq!(events[0], Event::Observe(HELPER_TIMEOUT));
    assert!(is_stop(&events[1..]), "{events:?}");
    assert!(signals_precede_reaping(&events));
}

#[test]
fn a_transient_state_is_observed_again_like_a_running_child() {
    // `?NE` を見ても止めず、`Running` と同じに待って観測し直す。次に `Z` を見れば正常に終わる。
    let fake = Fake::new(&[Observation::Transient, Observation::Zombie], &[0]);
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Exited { success: true });
    assert_eq!(
        events[..3],
        [
            Event::Observe(HELPER_TIMEOUT),
            Event::Sleep(POLL_STEP),
            Event::Observe(HELPER_TIMEOUT),
        ]
    );
    assert!(
        !events.contains(&Event::Signal(Signal::Term, HELPER_TIMEOUT)),
        "{events:?}"
    );
    assert!(signals_precede_reaping(&events));
}

#[test]
fn a_transient_state_that_never_settles_is_stopped_by_the_deadline() {
    // 遷移の途中が続いても期限は効く。観測の後の時刻が期限を過ぎていれば、止める段へ進む。
    let fake = Fake::new(&[Observation::Transient], &[0, 10_001]);
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Failed(FailureStage::Expired, None));
    assert_eq!(events[0], Event::Observe(HELPER_TIMEOUT));
    assert!(is_stop(&events[1..]), "{events:?}");
    assert!(signals_precede_reaping(&events));
}

#[test]
fn a_failing_group_signal_falls_back_to_killing_the_leader_before_reaping() {
    let mut fake = Fake::new(&[Observation::Unobservable], &[0]);
    fake.term_ok = false;
    fake.kill_ok = false;
    let (outcome, events) = run(fake);
    // 落ちた段は元のまま、グループへの `KILL` を送れなかったことを後始末の失敗として添える。
    assert_eq!(
        outcome,
        Outcome::Failed(FailureStage::Unobservable, Some(CleanupFault::GroupKill))
    );
    assert_eq!(
        events,
        [
            Event::Observe(HELPER_TIMEOUT),
            Event::Signal(Signal::Term, HELPER_TIMEOUT),
            Event::Signal(Signal::Kill, HELPER_TIMEOUT),
            Event::KillLeader,
            Event::Reap(HELPER_TIMEOUT),
        ]
    );
    assert!(signals_precede_reaping(&events));
}

#[test]
fn a_stop_that_cannot_reap_keeps_the_original_stage_and_reports_the_cleanup() {
    // グループへの `KILL` は送れたが回収できない。
    let mut fake = Fake::new(&[Observation::Running], &[0, 10_001]);
    fake.reap = None;
    let (outcome, events) = run(fake);
    assert_eq!(
        outcome,
        Outcome::Failed(FailureStage::Expired, Some(CleanupFault::Reap))
    );
    assert!(is_stop(&events[1..]), "{events:?}");
    // グループへの `KILL` も送れず、回収もできない。
    let mut fake = Fake::new(&[Observation::Unobservable], &[0]);
    fake.kill_ok = false;
    fake.reap = None;
    let (outcome, events) = run(fake);
    assert_eq!(
        outcome,
        Outcome::Failed(
            FailureStage::Unobservable,
            Some(CleanupFault::GroupKillAndReap)
        )
    );
    assert!(events.contains(&Event::KillLeader), "{events:?}");
    assert!(signals_precede_reaping(&events));
}

#[test]
fn a_stop_checks_the_group_with_the_absolute_end_before_reaping() {
    // 時刻は 0 のまま。`KILL` の後、回収の前に、確認の終わり（今 + 2 秒）を補助に渡してグループの停止を確かめる。
    let fake = Fake::new(&[Observation::Unobservable], &[0]);
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Failed(FailureStage::Unobservable, None));
    assert_eq!(
        events,
        [
            Event::Observe(HELPER_TIMEOUT),
            Event::Signal(Signal::Term, HELPER_TIMEOUT),
            Event::Sleep(GRACE),
            Event::Signal(Signal::Kill, HELPER_TIMEOUT),
            Event::GroupLive(HELPER_TIMEOUT),
            Event::Reap(HELPER_TIMEOUT),
        ]
    );
}

#[test]
fn a_group_not_confirmed_stopped_after_the_kill_is_a_cleanup_fault() {
    // `KILL` は送れたが、確認の上限の内にグループに `Z` 以外が居なくならない。落ちた段は元のまま、後始末の失敗を添える。
    for (reap, cleanup) in [
        (Some(true), CleanupFault::GroupStop),
        (None, CleanupFault::GroupStopAndReap),
    ] {
        let mut fake = Fake::new(&[Observation::Unobservable], &[]);
        fake.step = Duration::from_millis(700);
        fake.group_live = std::iter::repeat_n(Some(1), 20).collect();
        fake.reap = reap;
        let (outcome, events) = run(fake);
        assert_eq!(
            outcome,
            Outcome::Failed(FailureStage::Unobservable, Some(cleanup))
        );
        assert!(is_stop(&events[1..]), "{events:?}");
        assert!(signals_precede_reaping(&events));
    }
    // 数えられないときも、停止を確かめられなかったことにする。
    let mut fake = Fake::new(&[Observation::Unobservable], &[0]);
    fake.group_live = [None].into();
    let (outcome, _) = run(fake);
    assert_eq!(
        outcome,
        Outcome::Failed(FailureStage::Unobservable, Some(CleanupFault::GroupStop))
    );
}

#[test]
fn a_stop_that_reaps_a_nonzero_exit_has_no_cleanup_fault() {
    // 止めた子の終了コードは見ない。回収できれば後始末の失敗は無い。
    let mut fake = Fake::new(&[Observation::Running], &[0, 10_001]);
    fake.reap = Some(false);
    let (outcome, _) = run(fake);
    assert_eq!(outcome, Outcome::Failed(FailureStage::Expired, None));
}

#[test]
fn helper_time_limits_are_the_smaller_of_two_seconds_and_the_time_left() {
    // 時刻の列: 1 回目 9500 ms（残り 500 ms）、観測の後に取り直した 9990 ms（残り 10 ms）、以降 9990 ms。
    let fake = Fake::new(
        &[Observation::Running, Observation::Zombie],
        &[9_500, 9_990, 9_990, 9_990],
    );
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Exited { success: true });
    // 観測へ渡すのは絶対の期限で、1 回の上限（2 秒）と全体の期限（10 秒）の早い方（ここでは全体の期限）。
    assert_eq!(events[0], Event::Observe(Duration::from_secs(10)));
    // 待ちの長さは、観測の後に取り直した時刻から計算する（残り 10 ms）。
    assert_eq!(events[1], Event::Sleep(Duration::from_millis(10)));
    // 2 回目も同じ絶対の期限（作り直さない）。
    assert_eq!(events[2], Event::Observe(Duration::from_secs(10)));
    // `Z` の後の `KILL` と回収の上限は残り時間でなく固定（残りが数 ms でも送れる）。
    assert_eq!(events[3], Event::Signal(Signal::Kill, HELPER_TIMEOUT));
    assert_eq!(events.last(), Some(&Event::Reap(HELPER_TIMEOUT)));
}

#[test]
fn an_unobservable_result_received_after_the_deadline_is_an_expiry_not_unobservable() {
    // 観測の後に取り直した時刻が期限を過ぎている。結果が観測できなかったでも、期限切れとして止める。
    let fake = Fake::new(&[Observation::Unobservable], &[0, 10_001]);
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Failed(FailureStage::Expired, None));
    assert_eq!(events[0], Event::Observe(HELPER_TIMEOUT));
    assert!(is_stop(&events[1..]), "{events:?}");
}

#[test]
fn an_observation_is_given_the_earlier_of_the_helper_limit_and_the_overall_deadline() {
    // 全体の期限の残りが 2 秒より長ければ、観測の期限は 2 秒先。
    let fake = Fake::new(&[Observation::Zombie], &[0]);
    let (_, events) = run(fake);
    assert_eq!(events[0], Event::Observe(HELPER_TIMEOUT));
}

#[test]
fn no_helper_runs_when_no_time_is_left() {
    // 最初の時刻がもう期限。観測を流さず、期限切れの経路（止める段）へ進む。
    let fake = Fake::new(&[Observation::Zombie], &[10_000]);
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Failed(FailureStage::Expired, None));
    assert!(is_stop(&events), "{events:?}");
}

#[test]
fn the_state_of_a_child_is_read_from_the_first_letter_of_the_ps_output() {
    assert_eq!(parse_ps_stat(b"Z   \n"), ChildState::Zombie);
    assert_eq!(parse_ps_stat(b"Z+\n"), ChildState::Zombie);
    assert_eq!(parse_ps_stat(b"S   \n"), ChildState::Running);
    assert_eq!(parse_ps_stat(b"R+\n"), ChildState::Running);
    // 遷移の途中の状態（macOS の `ps` が出す値）は、読めない形と区別する。
    assert_eq!(parse_ps_stat(b"?NE \n"), ChildState::Transient);
    assert_eq!(parse_ps_stat(b" ?\n"), ChildState::Transient);
    for unreadable in [&b""[..], b"  \n", b"z\n", b"1\n", &[0xff, 0xfe]] {
        assert_eq!(parse_ps_stat(unreadable), ChildState::Unreadable);
    }
}

#[test]
fn live_processes_of_a_group_are_counted_from_the_ps_listing() {
    let listing = b"  100 Ss\n  200 S\n  200 Z\n  200 R+\n  300 Z\n  200 S+\n";
    assert_eq!(count_live_in_group(listing, 200), Some(3));
    assert_eq!(count_live_in_group(listing, 300), Some(0));
    // 対象のグループの行が無い出力は、グループを見られていないので数えない。
    assert_eq!(count_live_in_group(listing, 999), None);
    assert_eq!(count_live_in_group(b"", 200), None);
    assert_eq!(count_live_in_group(b"  100 Ss\n  300 Z\n", 200), None);
    // 遷移の途中（`?` で始まる）の行は `Z` 以外として数える（止まっていない扱い）。
    assert_eq!(count_live_in_group(b"  200 ?NE\n  200 Z\n", 200), Some(1));
    // 生きた行だけの出力（`KILL` の直後でリーダーがまだ `Z` でない）はグループが見えているので、その数を返す
    // （0 にはならず、止める段の確認は待って数え直す）。
    assert_eq!(count_live_in_group(b"  200 S\n  200 R+\n", 200), Some(2));
    for unreadable in [&b"200\n"[..], b"x S\n", b"200 S\nbad\n", &[0xff, 0xfe]] {
        assert_eq!(count_live_in_group(unreadable, 200), None);
    }
}

#[cfg(unix)]
pub(crate) mod real {
    use super::*;
    use crate::process::{
        Reap, RunFailure, reap_bounded, reaped_in_time, run_bounded, status_in_time,
    };
    use crate::test_dir::TempDir;
    use std::path::Path;
    use std::process::{Command, Stdio};

    fn sh(script: &str, timeout: Duration) -> Result<Vec<u8>, crate::process::RunFailure> {
        sh_with(script, &[], timeout)
    }

    /// `sh` の、スクリプトに位置引数（`$1`・`$2`…）を渡す版。パスはスクリプトの文字列に埋め込まず、引数で渡して
    /// シェルの側で二重引用符付きで展開する（パスに引用符が含まれても壊れない）。
    fn sh_with(
        script: &str,
        args: &[&Path],
        timeout: Duration,
    ) -> Result<Vec<u8>, crate::process::RunFailure> {
        let mut argv: Vec<&str> = vec!["-c", script, "sh"];
        argv.extend(
            args.iter()
                .map(|p| p.to_str().expect("test paths are UTF-8")),
        );
        run_bounded(
            Path::new("/bin/sh"),
            &argv,
            timeout,
            Duration::from_millis(100),
            1024,
        )
    }

    /// `ps -o stat= -p <pid>` の結果。動いている（または `Z`）なら状態、無ければ `None`。
    ///
    /// 終了コード 0 は状態の行、終了コード 1 で標準出力も標準エラーも空なら、その pid の process は無い。
    /// それ以外（起動できない・別の終了コード・エラーの出力）は観測の失敗として試験を落とす（無いことと取り違えない）。
    pub(crate) fn ps_stat(pid: &str) -> Option<String> {
        let out = Command::new("ps")
            .args(["-o", "stat=", "-p", pid.trim()])
            .output()
            .expect("cannot run ps");
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        match out.status.code() {
            Some(0) => Some(stdout),
            Some(1) if stdout.is_empty() && out.stderr.is_empty() => None,
            _ => panic!(
                "ps could not observe {pid}: {:?} {}",
                out.status,
                String::from_utf8_lossy(&out.stderr)
            ),
        }
    }

    /// `pid` の process が動いていない（無い、または `Z`）ことを、短い期限の中で繰り返し確かめる。
    fn stopped(pid: &str) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            // 観測の失敗は `ps_stat` が試験を落とす（無いことと取り違えない）。
            if ps_stat(pid).is_none_or(|stat| stat.starts_with('Z')) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// 未回収のリーダーだけが残るグループへ `/bin/kill` を送った終了コードは環境で違う（失敗しうる）。
    /// どちらでも、`drive` は回収の前に送った結果を見ないので、正常終了は失敗に化けない。
    #[test]
    fn a_clean_exit_stays_a_success_whatever_kill_reports_for_a_zombie_only_group() {
        let _serial = super::real_process_guard();
        assert_eq!(sh("printf ok", Duration::from_secs(10)), Ok(b"ok".to_vec()));
    }

    /// リーダーが終わって孫が残る probe は、孫が止まってから成功になる（孫は標準出力を持たない）。
    #[test]
    fn a_leader_that_exits_leaving_a_grandchild_succeeds_only_after_the_grandchild_stops() {
        let _serial = super::real_process_guard();
        let dir = TempDir::new("orphan");
        let pid_file = dir.0.join("grand");
        let script = "sleep 30 >/dev/null 2>&1 &\necho $! > \"$1\"\nprintf ok";
        assert_eq!(
            sh_with(script, &[&pid_file], Duration::from_secs(10)),
            Ok(b"ok".to_vec())
        );
        let pid = std::fs::read_to_string(&pid_file).unwrap();
        assert!(stopped(&pid), "the grandchild is still running");
    }

    /// 標準出力を継承した孫が残る probe でも、終了の観測とグループの停止が先に済み、孫が止まって標準出力が閉じるので、
    /// 時間切れにならずに成功になる（標準出力の EOF を待ってから終了を見ると、孫が持つ間は時間切れになる）。
    #[test]
    fn a_grandchild_holding_stdout_does_not_make_a_clean_probe_time_out() {
        let _serial = super::real_process_guard();
        let dir = TempDir::new("holder");
        let pid_file = dir.0.join("grand");
        let script = "sleep 30 &\necho $! > \"$1\"\nprintf ok";
        let started = Instant::now();
        assert_eq!(
            sh_with(script, &[&pid_file], Duration::from_secs(20)),
            Ok(b"ok".to_vec())
        );
        assert!(started.elapsed() < Duration::from_secs(10));
        let pid = std::fs::read_to_string(&pid_file).unwrap();
        assert!(stopped(&pid), "the grandchild is still running");
    }

    /// 出力が上限を超える probe は、読み取りが止まっても失敗で返り、子が書き込みで詰まって残らない。
    #[test]
    fn a_probe_that_writes_more_than_the_limit_fails_and_does_not_hang() {
        let _serial = super::real_process_guard();
        let started = Instant::now();
        // 読み取り側が上限に達して閉じると、子は `SIGPIPE` で非ゼロで終わる。上限を超えたことを報告する。
        assert_eq!(
            sh("yes", Duration::from_secs(10)),
            Err(RunFailure(FailureStage::OutputLimit, None))
        );
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    /// 上限を超えて書いた後も動き続ける probe は、期限を待たずに止めて、上限を超えたことを報告する。
    #[test]
    fn a_probe_that_keeps_running_after_writing_over_the_limit_is_stopped_early() {
        let _serial = super::real_process_guard();
        let started = Instant::now();
        // 書いた量はパイプに収まるので、書き込みで詰まらずに 30 秒眠り続ける。
        assert_eq!(
            sh(
                "head -c 2048 /dev/zero; exec /bin/sleep 30",
                Duration::from_secs(20)
            ),
            Err(RunFailure(FailureStage::OutputLimit, None))
        );
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    /// 出力を持ったままグループを抜けた子孫（新しいセッション）が残ると、読み取りスレッドは読み取りで止まったまま
    /// 失敗で返る。切り離したスレッドを待たずにプロセスが終わることを、別プロセスで確かめる
    /// （失敗するとプロセスが終わり、読み取りスレッドと FD はそこで解放される、という前提）。
    #[test]
    fn a_stuck_reader_thread_does_not_keep_the_process_alive() {
        let _serial = super::real_process_guard();
        const MARKER: &str = "FANDHE_PROCESS_STUCK_READER_INNER";
        const STUCK_READER: &str = "a_stuck_reader_thread_does_not_keep_the_process_alive";
        if let Some(dir) = std::env::var_os(MARKER) {
            // 孫が新しいセッションに移ってから、リーダーが終わる（移る前だとグループへの `KILL` で止まってしまう）。
            let ready = Path::new(&dir).join("ready");
            // 準備完了の印は、既にある名前を拒んで作る（`O_EXCL`。引き継いだ環境変数の先の既存のファイルを上書きしない）。
            let start = "perl -e 'use POSIX; use Fcntl; POSIX::setsid(); sysopen(F, $ARGV[0], O_WRONLY|O_CREAT|O_EXCL, 0600) or exit 1; print F $$; close(F); exec q(sleep), q(8)' \"$1\" &";
            let wait = "while [ ! -e \"$1\" ]; do sleep 0.05; done";
            let script = format!("{start}\n{wait}\nprintf ok");
            let started = Instant::now();
            let result = sh_with(&script, &[&ready], Duration::from_secs(10));
            let elapsed = started.elapsed();
            assert_eq!(result, Err(RunFailure(FailureStage::OutputTimeout, None)));
            // 読み取り待ちの失敗の経路を通った（出力の受け取りの上限の 2 秒を待った）ときだけ成功にする。
            // 別の理由（入口の確認・起動・時間切れ）で早く失敗した場合は、ここで落ちる。
            assert!(
                elapsed >= Duration::from_millis(1900),
                "failed before the reader wait: {elapsed:?}"
            );
            // 準備完了のファイルができ、孫が新しいセッションに移っている（孫自身がグループのリーダー）。
            let pid = std::fs::read_to_string(&ready)
                .expect("the ready file must exist")
                .trim()
                .to_owned();
            assert!(!pid.is_empty(), "the ready file is empty");
            let pgid = Command::new("ps")
                .args(["-o", "pgid=", "-p", &pid])
                .output()
                .unwrap();
            assert_eq!(
                String::from_utf8_lossy(&pgid.stdout).trim(),
                pid,
                "the grandchild did not move to its own group"
            );
            // libtest は `test <名前> ... ` を改行なしで先に出すので、印を独立した行にするため改行から書く。
            println!("\n{}", inner_done(MARKER, STUCK_READER));
            return;
        }
        // 孫を作るのに perl（POSIX 付き）を使う。無い環境では前提を明示して失敗にする。
        let perl = Command::new("perl")
            .args(["-e", "use POSIX; exit 0"])
            .status();
        assert!(
            perl.is_ok_and(|s| s.success()),
            "this test needs perl with POSIX to start a grandchild in a new session"
        );
        let dir = TempDir::new("stuck-reader");
        let started = Instant::now();
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                &format!("process_tests::real::{STUCK_READER}"),
                "--test-threads=1",
                "--nocapture",
            ])
            .env(MARKER, &dir.0)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
            .wait_with_output()
            .unwrap();
        assert_inner_ran(&output, MARKER, STUCK_READER);
        // 孫は 8 秒眠る。プロセスはそれを待たずに、出力の受け取りの上限（2 秒）の後に終わる。
        assert!(started.elapsed() < Duration::from_secs(7));
    }

    /// 親が `SIGINT`・`SIGTERM`・`SIGKILL` で終わっても、長い probe のグループが決めた時間の内に居なくなる。
    ///
    /// 親は、この試験のバイナリ自身を子として起動し直したもの（内側）。内側が長い probe を起動して pid を書いた後、
    /// 外側が内側を終わらせ、probe のグループ（包みがグループの先頭で、グループの ID は包みの pid）が消えることを見る。
    /// 見張りは親の死を標準入力の EOF で知り、グループへ `TERM`、1 秒の後に `KILL` を送る。
    fn parent_death_case(test_name: &str, signal: Option<&str>) {
        const MARKER: &str = "FANDHE_PROCESS_PARENT_DEATH_INNER";
        if let Some(dir) = std::env::var_os(MARKER) {
            let pid_file = Path::new(&dir).join("probe-pid");
            // 外側に終わらされるまで戻らない。戻ったとき（60 秒の後）の結果は見ない。
            let _ = sh_with(
                // 既にある名前は上書きしない（`set -C`。引き継いだ環境変数の先の既存のファイルに書かない）。
                "set -C\necho $$ > \"$1\"\nsleep 60",
                &[&pid_file],
                Duration::from_secs(60),
            );
            return;
        }
        let dir = TempDir::new(test_name);
        let pid_file = dir.0.join("probe-pid");
        // 内側の `SIGINT`・`SIGTERM` の扱いを既定に戻してから起動し直す（バックグラウンドのジョブから流されると
        // `SIGINT` の無視が継承され、シグナルで終わらなくなる）。pid は `exec` の前後で変わらない。
        let mut inner = Command::new("perl")
            .args([
                "-e",
                "$SIG{INT} = 'DEFAULT'; $SIG{TERM} = 'DEFAULT'; exec @ARGV",
            ])
            .arg(std::env::current_exe().unwrap())
            .args([
                "--exact",
                &format!("process_tests::real::{test_name}"),
                "--test-threads=1",
            ])
            .env(MARKER, &dir.0)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let waiting = Instant::now();
        let probe_pid = loop {
            if let Ok(text) = std::fs::read_to_string(&pid_file)
                && !text.trim().is_empty()
            {
                break text.trim().to_owned();
            }
            assert!(
                waiting.elapsed() < Duration::from_secs(20),
                "the inner probe did not start"
            );
            std::thread::sleep(Duration::from_millis(50));
        };
        let group = Command::new("ps")
            .args(["-o", "pgid=", "-p", &probe_pid])
            .output()
            .unwrap();
        let group = String::from_utf8_lossy(&group.stdout).trim().to_owned();
        assert!(!group.is_empty(), "the probe is not running");
        assert!(live_in_group(&group) >= 1, "the probe group is empty");
        // 内側（親）を終わらせる。
        match signal {
            Some(name) => {
                let sent = Command::new("/bin/kill")
                    .args(["-s", name, &inner.id().to_string()])
                    .status()
                    .unwrap();
                assert!(sent.success(), "could not signal the inner parent");
            }
            None => inner.kill().unwrap(),
        }
        let waiting_exit = Instant::now();
        let status = loop {
            if let Some(status) = inner.try_wait().unwrap() {
                break status;
            }
            if waiting_exit.elapsed() >= Duration::from_secs(10) {
                let _ = inner.kill();
                let _ = inner.wait();
                panic!("the inner parent did not end after the signal");
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(!status.success(), "the inner parent must not exit cleanly");
        let ended = Instant::now();
        // 見張りの `TERM`・1 秒・`KILL` で、数秒のうちにグループが居なくなる。
        while live_in_group(&group) != 0 {
            assert!(
                ended.elapsed() < Duration::from_secs(8),
                "the probe group {group} is still alive after the parent ended"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// グループ `pgid` の、`Z` でない process の数。
    /// 内側の試験が最後まで流れたことの印の行（名前が変わって 0 件で終わった内側を、成功と取り違えない）。
    fn inner_done(marker: &str, test: &str) -> String {
        format!("{marker}_DONE process_tests::real::{test}")
    }

    /// 内側の試験が成功で終わり、最後まで流れた印の行を標準出力に出したことを確かめる。
    fn assert_inner_ran(output: &std::process::Output, marker: &str, test: &str) {
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "the inner test failed:\n{stdout}");
        let done = inner_done(marker, test);
        assert!(
            stdout.lines().any(|line| line == done),
            "the inner test did not run to the end:\n{stdout}"
        );
    }

    fn live_in_group(pgid: &str) -> usize {
        let listing = Command::new("ps")
            .args(["-A", "-o", "pgid=,stat="])
            .output()
            .expect("cannot run ps");
        // 一覧を取れないときは観測の失敗として試験を落とす（居ないことと取り違えない）。
        assert!(
            listing.status.success(),
            "ps could not list the processes: {:?}",
            listing.status
        );
        String::from_utf8_lossy(&listing.stdout)
            .lines()
            .filter(|line| {
                let mut fields = line.split_whitespace();
                fields.next() == Some(pgid) && !fields.next().is_some_and(|s| s.starts_with('Z'))
            })
            .count()
    }

    #[test]
    fn a_probe_group_does_not_outlive_a_parent_ended_by_sigint() {
        let _serial = super::real_process_guard();
        parent_death_case(
            "a_probe_group_does_not_outlive_a_parent_ended_by_sigint",
            Some("INT"),
        );
    }

    #[test]
    fn a_probe_group_does_not_outlive_a_parent_ended_by_sigterm() {
        let _serial = super::real_process_guard();
        parent_death_case(
            "a_probe_group_does_not_outlive_a_parent_ended_by_sigterm",
            Some("TERM"),
        );
    }

    #[test]
    fn a_probe_group_does_not_outlive_a_parent_ended_by_sigkill() {
        let _serial = super::real_process_guard();
        parent_death_case(
            "a_probe_group_does_not_outlive_a_parent_ended_by_sigkill",
            None,
        );
    }

    /// 直下のコマンドが背景の子孫を残して 0 で終わっても、親がグループへ停止を送る前に書き込み端を閉じれば、
    /// 見張りが EOF でグループを止める（親を kill する競合に頼らず、包みだけを起動して決定的に確かめる）。
    #[test]
    fn a_descendant_left_by_a_finished_command_is_stopped_when_only_the_pipe_is_closed() {
        let _serial = super::real_process_guard();
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", crate::process::WATCHER_WRAPPER, "sh", "/bin/sh", "-c"])
            // 直下のコマンドは、標準出力を持たない背景の子孫を残して 0 で終わる。
            .arg("sleep 60 >/dev/null 2>&1 &")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut wrapper = command.spawn().unwrap();
        let group = wrapper.id().to_string();
        let write_end = wrapper.stdin.take().unwrap();
        // 包みは直下のコマンドの終了コード 0 で終わる。回収した後も、グループには子孫と見張りが居る。
        assert!(wrapper.wait().unwrap().success());
        let waiting = Instant::now();
        while live_in_group(&group) < 2 {
            assert!(
                waiting.elapsed() < Duration::from_secs(5),
                "the descendant and the watcher must still be in the group"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        // グループ停止は送らず、パイプだけを閉じる。見張りの `TERM`・1 秒・`KILL` でグループが消える。
        drop(write_end);
        let closed = Instant::now();
        while live_in_group(&group) != 0 {
            assert!(
                closed.elapsed() < Duration::from_secs(8),
                "the group {group} is still alive after the pipe was closed"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// 回収していないグループのリーダー。試験が途中で落ちても、落とす前に（リーダーを未回収のまま保ってグループの ID を
    /// 再利用させずに）グループへ `KILL` を送ってから回収する。回収は [`UnreapedLeader::reap`] だけが行う。
    struct UnreapedLeader(Option<std::process::Child>);

    impl UnreapedLeader {
        fn id(&self) -> u32 {
            self.0.as_ref().map(std::process::Child::id).unwrap()
        }

        fn stdin(&mut self) -> std::process::ChildStdin {
            self.0.as_mut().and_then(|c| c.stdin.take()).unwrap()
        }

        /// 最後のシグナルを送り終えた後に回収する（回収の後はグループへシグナルを送らない）。
        fn reap(mut self) -> std::process::ExitStatus {
            self.0.take().unwrap().wait().unwrap()
        }
    }

    impl Drop for UnreapedLeader {
        fn drop(&mut self) {
            if let Some(mut leader) = self.0.take() {
                let _ = Command::new("/bin/kill")
                    .args(["-s", "KILL", "--", &format!("-{}", leader.id())])
                    .status();
                let _ = leader.wait();
            }
        }
    }

    /// 親の終了でグループが孤立すると、止まったメンバーの居るグループには OS が `HUP`（と `CONT`）を送る。見張りは
    /// `HUP` を無視するので、`HUP` を受けた後でも書き込み端の EOF でグループを止める（`HUP` を無視する子孫も残らない）。
    ///
    /// 孤立の `HUP` の代わりに、グループへ `HUP` を直に送って決定的に確かめる。
    #[test]
    fn the_watcher_survives_a_hangup_to_the_group_and_still_stops_it() {
        let _serial = super::real_process_guard();
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", crate::process::WATCHER_WRAPPER, "sh", "/bin/sh", "-c"])
            // 直下のコマンドは、`HUP` と `TERM` を無視して回り続ける背景の子孫を残して 0 で終わる。
            .arg("trap '' HUP TERM; i=0; while [ \"$i\" -lt 300 ]; do /bin/sleep 0.1; i=$((i+1)); done >/dev/null 2>&1 &")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        // 試験が途中で落ちても、子孫は残さない（`UnreapedLeader` の後片づけ）。
        let mut wrapper = UnreapedLeader(Some(command.spawn().unwrap()));
        let group = wrapper.id().to_string();
        let write_end = wrapper.stdin();
        // リーダーは最後のシグナルを送り終えるまで回収しない（zombie のまま残し、グループの ID を再利用させない）。
        // 終わったことは回収せずに `ps` の状態（`Z`）で見る。
        let ended = Instant::now();
        while !crate::process_tests::real::ps_stat(&group).is_some_and(|s| s.starts_with('Z')) {
            assert!(
                ended.elapsed() < Duration::from_secs(5),
                "the direct command must end"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let waiting = Instant::now();
        while live_in_group(&group) < 2 {
            assert!(
                waiting.elapsed() < Duration::from_secs(5),
                "the descendant and the watcher must still be in the group"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let hup = Command::new("/bin/kill")
            .args(["-s", "HUP", "--", &format!("-{group}")])
            .status()
            .unwrap();
        assert!(hup.success());
        // `HUP` が届いて処理されるのを待つ（見張りが `HUP` で終わる形なら、ここで居なくなる）。
        std::thread::sleep(Duration::from_millis(300));
        drop(write_end);
        let closed = Instant::now();
        while live_in_group(&group) != 0 {
            assert!(
                closed.elapsed() < Duration::from_secs(8),
                "the group {group} is still alive after a hangup and the closed pipe"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(wrapper.reap().success());
    }

    /// 見張りの `sleep` は固定のパス（`/bin/sleep`）で呼ばれ、`PATH` に偽の `sleep` があっても `TERM` の 1 秒後に `KILL` が届く。
    ///
    /// 偽の `sleep` はすぐ終わる。`PATH` から探していれば `KILL` がすぐ届き、`TERM` を無視する子孫が 0.5 秒後には居なくなる。
    #[test]
    fn the_watcher_sleeps_with_the_fixed_path_even_when_path_has_a_fake_sleep() {
        let _serial = super::real_process_guard();
        let dir = TempDir::new("fake-sleep");
        let bin = dir.0.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let fake = bin.join("sleep");
        std::fs::write(&fake, "#!/bin/sh\nexit 0\n").unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", crate::process::WATCHER_WRAPPER, "sh", "/bin/sh", "-c"])
            // 直下のコマンドは、`TERM` を無視して回り続ける背景の子孫を残して 0 で終わる（待ちは固定のパスの `sleep`）。
            .arg("trap '' TERM; i=0; while [ \"$i\" -lt 300 ]; do /bin/sleep 0.1; i=$((i+1)); done >/dev/null 2>&1 &")
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", bin.display()),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut wrapper = command.spawn().unwrap();
        let group = wrapper.id().to_string();
        let write_end = wrapper.stdin.take().unwrap();
        assert!(wrapper.wait().unwrap().success());
        let waiting = Instant::now();
        while live_in_group(&group) < 2 {
            assert!(
                waiting.elapsed() < Duration::from_secs(5),
                "the descendant and the watcher must still be in the group"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(write_end);
        let closed = Instant::now();
        // `TERM` は無視され、`KILL` は 1 秒後。0.5 秒の時点ではまだ居る。
        // 観測を終えた時刻が 0.9 秒より前のときだけ判定する（試験の側の遅れで 1 秒を過ぎた観測を、早い `KILL` と取り違えない）。
        std::thread::sleep(Duration::from_millis(500));
        let alive = live_in_group(&group);
        if closed.elapsed() < Duration::from_millis(900) {
            assert!(
                alive >= 1,
                "the group must survive TERM until the KILL after one second"
            );
        }
        while live_in_group(&group) != 0 {
            assert!(
                closed.elapsed() < Duration::from_secs(8),
                "the group {group} is still alive after the KILL"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(closed.elapsed() >= Duration::from_millis(900));
    }

    /// 包みと見張りが居ても、本来のコマンドの終了コード・標準出力・グループの停止の確認は変わらない。
    #[test]
    fn the_watcher_wrapper_keeps_the_exit_status_and_output_of_the_command() {
        let _serial = super::real_process_guard();
        assert_eq!(sh("printf ok", Duration::from_secs(10)), Ok(b"ok".to_vec()));
        assert_eq!(
            sh("exit 3", Duration::from_secs(10)),
            Err(RunFailure(FailureStage::ExitStatus, None))
        );
        assert_eq!(
            sh("kill -KILL $$", Duration::from_secs(10)),
            Err(RunFailure(FailureStage::ExitStatus, None))
        );
        // 成功のあとに見張りが残らない（正常終了では包みが見張りを止める）。
        let dir = TempDir::new("wrapper-clean");
        let pid_file = dir.0.join("pgid");
        assert_eq!(
            sh_with(
                "ps -o pgid= -p $$ > \"$1\"\nprintf ok",
                &[&pid_file],
                Duration::from_secs(10)
            ),
            Ok(b"ok".to_vec())
        );
        let group = std::fs::read_to_string(&pid_file).unwrap();
        let group = group.trim();
        assert!(!group.is_empty());
        let waiting = Instant::now();
        while live_in_group(group) != 0 {
            assert!(
                waiting.elapsed() < Duration::from_secs(5),
                "a watcher is left in the group"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn a_child_is_reaped_with_its_status_and_a_stuck_child_is_handed_off_without_blocking() {
        let _serial = super::real_process_guard();
        let child = Command::new("/bin/sh")
            .args(["-c", "exit 3"])
            .spawn()
            .unwrap();
        let reaped = reap_bounded(child, Instant::now() + Duration::from_secs(10));
        assert!(
            matches!(reaped, Reap::Status(s) if s.code() == Some(3)),
            "{reaped:?}"
        );

        let child = Command::new("sleep").arg("30").spawn().unwrap();
        let pid = child.id();
        let started = Instant::now();
        let reaped = reap_bounded(child, Instant::now() + Duration::from_millis(200));
        assert!(matches!(reaped, Reap::TimedOut), "{reaped:?}");
        assert!(started.elapsed() < Duration::from_secs(5));
        // 時間切れでは子を止めてから回収を切り離す。止まって回収されて消える。
        assert!(stopped(&pid.to_string()));
    }

    #[test]
    fn the_reapability_check_needs_a_success_reaped_by_its_own_deadline() {
        let _serial = super::real_process_guard();
        let child = Command::new("/usr/bin/true").spawn().unwrap();
        let reaped = reap_bounded(child, Instant::now() + Duration::from_secs(10));
        let deadline = Instant::now();
        // 確認の期限の中（等しいのも中）で成功を回収したときだけ通る。
        assert!(reaped_in_time(&reaped, deadline, deadline));
        // 回収を見たのが確認の期限の後なら、全体の期限の中でも通らない。
        assert!(!reaped_in_time(
            &reaped,
            deadline + Duration::from_millis(1),
            deadline
        ));
        let child = Command::new("/bin/sh")
            .args(["-c", "exit 1"])
            .spawn()
            .unwrap();
        let failed = reap_bounded(child, Instant::now() + Duration::from_secs(10));
        assert!(!reaped_in_time(&failed, deadline, deadline));
        assert!(!reaped_in_time(&Reap::Unreapable, deadline, deadline));
        assert!(!reaped_in_time(&Reap::TimedOut, deadline, deadline));
    }

    #[test]
    fn a_reap_observed_after_its_deadline_is_a_reap_failure_even_for_a_success() {
        let _serial = super::real_process_guard();
        let child = Command::new("/usr/bin/true").spawn().unwrap();
        let ok = reap_bounded(child, Instant::now() + Duration::from_secs(10));
        let child = Command::new("/bin/sh")
            .args(["-c", "exit 1"])
            .spawn()
            .unwrap();
        let failed = reap_bounded(child, Instant::now() + Duration::from_secs(10));
        let deadline = Instant::now();
        // 期限の中（等しいのも中）なら終了の成否をそのまま返す。
        assert_eq!(status_in_time(&ok, deadline, deadline), Some(true));
        assert_eq!(status_in_time(&failed, deadline, deadline), Some(false));
        // 回収を見たのが期限の後なら、成功の終了でも回収の失敗（`None`）にする。
        let late = deadline + Duration::from_millis(1);
        assert_eq!(status_in_time(&ok, late, deadline), None);
        assert_eq!(status_in_time(&failed, late, deadline), None);
        assert_eq!(status_in_time(&Reap::Unreapable, deadline, deadline), None);
        assert_eq!(status_in_time(&Reap::TimedOut, deadline, deadline), None);
    }

    /// 確認の子が回収できない環境（`SIGCHLD` を無視して子が自動で回収される）では、probe を起動しない。
    ///
    /// 内側の試験は、`bash` の `trap '' CHLD` で `SIGCHLD` を無視してから `exec` で起動し直したときだけ動く。
    /// Linux は継承した無視の設定でも自動回収になる。macOS は実行中に `signal` で無視を設定したときだけ自動回収に
    /// なり、継承した設定では回収待ちの子が残る（`unsafe` なしでは作れない）ので、この試験は Linux だけで流す。
    #[cfg(target_os = "linux")]
    #[test]
    fn with_sigchld_ignored_no_probe_is_started() {
        const MARKER: &str = "FANDHE_PROCESS_DRIVE_SIGCHLD_INNER";
        const SIGCHLD_IGNORED: &str = "with_sigchld_ignored_no_probe_is_started";
        if let Some(dir) = std::env::var_os(MARKER) {
            // 内側は意図して `SIGCHLD` を無視しているので、錠の回収の確認をしない版を取る。
            let _serial = super::real_process_guard_without_reap_check();
            let started_file = Path::new(&dir).join("started");
            let started = Instant::now();
            assert!(
                sh_with(
                    "set -C\necho started > \"$1\"\nprintf ok",
                    &[&started_file],
                    Duration::from_secs(10)
                )
                .is_err()
            );
            assert!(started.elapsed() < Duration::from_secs(5));
            assert!(!started_file.exists(), "the probe must not be started");
            println!("\n{}", inner_done(MARKER, SIGCHLD_IGNORED));
            return;
        }
        let _serial = super::real_process_guard();
        let dir = TempDir::new("sigchld");
        let exe = std::env::current_exe().unwrap();
        let output = Command::new("bash")
            .arg("-c")
            .arg(
                "trap '' CHLD; exec \"$0\" --exact process_tests::real::with_sigchld_ignored_no_probe_is_started --test-threads=1 --nocapture",
            )
            .arg(exe)
            .env(MARKER, &dir.0)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
            .wait_with_output()
            .unwrap();
        assert_inner_ran(&output, MARKER, SIGCHLD_IGNORED);
    }
}

#[test]
fn the_process_guard_is_not_taken_again_on_the_same_thread_and_is_released_after() {
    let outer = real_process_guard();
    // 同じスレッドの内側の呼び出しは取り直さない（取り直すと止まる）。
    let inner = real_process_guard();
    drop(inner);
    drop(outer);
    // 外側を落とした後は、別のスレッドが取れる。
    std::thread::spawn(|| drop(real_process_guard()))
        .join()
        .unwrap();
}
