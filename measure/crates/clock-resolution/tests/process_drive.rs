//! 子の終了の待ち（`process::drive`）の試験（TASK-2950・Issue #8400 のポインタ）。
//!
//! 注入した操作の列で、どの経路でも「回収」が「シグナル」より前に来ないこと、pid が無い経路ではシグナルが 0 回で
//! 回収もしないこと、時間の上限が `min(2 秒, 残り時間)` になることを縛る。実物の `ps`・`/bin/kill` を使う試験
//! （未回収のリーダーだけが残るグループへの送信・`SIGCHLD` を無視した環境）は Unix だけで流れる。

use measure_clock_resolution::process::{
    ChildState, HELPER_TIMEOUT, Observation, Ops, Outcome, POLL_STEP, Signal, TryWait, drive,
    parse_ps_stat,
};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// 記録する操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    Observe(Duration),
    Signal(Signal, Duration),
    KillLeader,
    TryWait(TryWait),
    Reap,
    Sleep(Duration),
}

/// 台本どおりに答える操作。時刻は `base` に、呼び出しごとの経過（足りなければ最後の値）を足した値。
struct Fake {
    base: Instant,
    offsets: Vec<Duration>,
    /// `offsets` が空のとき、呼び出しごとに進める時間。
    step: Duration,
    calls: usize,
    observations: VecDeque<Observation>,
    kill_ok: bool,
    term_ok: bool,
    reap: Option<bool>,
    try_wait: TryWait,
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
            kill_ok: true,
            term_ok: true,
            reap: Some(true),
            try_wait: TryWait::Running,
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
    fn observe(&mut self, limit: Duration) -> Observation {
        self.events.push(Event::Observe(limit));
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
    fn try_wait(&mut self) -> TryWait {
        self.events.push(Event::TryWait(self.try_wait));
        self.try_wait
    }
    fn reap(&mut self) -> Option<bool> {
        self.events.push(Event::Reap);
        self.reap
    }
    fn sleep(&mut self, duration: Duration) {
        self.events.push(Event::Sleep(duration));
    }
}

const GRACE: Duration = Duration::from_millis(1000);

/// 「回収」が「シグナル」より前に来ない（回収の後にシグナルが来ない）。回収は `Reap` と、回収した `try_wait`。
fn signals_precede_reaping(events: &[Event]) -> bool {
    let last_signal = events
        .iter()
        .rposition(|e| matches!(e, Event::Signal(..) | Event::KillLeader));
    let first_reap = events
        .iter()
        .position(|e| matches!(e, Event::Reap | Event::TryWait(TryWait::Reaped)));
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

#[test]
fn a_clean_exit_goes_through_observe_signal_reap_in_that_order() {
    let mut fake = Fake::new(&[Observation::Running, Observation::Zombie], &[0]);
    fake.reap = Some(true);
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Exited { success: true });
    assert_eq!(
        events,
        [
            Event::Observe(HELPER_TIMEOUT),
            Event::Sleep(POLL_STEP),
            Event::Observe(HELPER_TIMEOUT),
            Event::Signal(Signal::Kill, HELPER_TIMEOUT),
            Event::Reap,
        ]
    );
    assert!(signals_precede_reaping(&events));
}

#[test]
fn a_nonzero_or_signalled_exit_takes_the_same_path_and_is_a_failed_exit() {
    for _ in ["nonzero", "signalled"] {
        let mut fake = Fake::new(&[Observation::Zombie], &[0]);
        fake.reap = Some(false);
        let (outcome, events) = run(fake);
        assert_eq!(outcome, Outcome::Exited { success: false });
        assert_eq!(
            events,
            [
                Event::Observe(HELPER_TIMEOUT),
                Event::Signal(Signal::Kill, HELPER_TIMEOUT),
                Event::Reap,
            ]
        );
        assert!(signals_precede_reaping(&events));
    }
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
fn an_unreapable_leader_after_the_zombie_is_a_failure() {
    let mut fake = Fake::new(&[Observation::Zombie], &[0]);
    fake.reap = None;
    let (outcome, _) = run(fake);
    assert_eq!(outcome, Outcome::Failed);
}

#[test]
fn an_expired_deadline_stops_with_term_grace_kill_then_reaps() {
    // 1 回目の時刻は期限内、観測の後は期限の後。
    let fake = Fake::new(&[Observation::Running], &[0, 10_001]);
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Failed);
    assert_eq!(
        events,
        [
            Event::Observe(HELPER_TIMEOUT),
            Event::Signal(Signal::Term, HELPER_TIMEOUT),
            Event::Sleep(GRACE),
            Event::Signal(Signal::Kill, HELPER_TIMEOUT),
            Event::Observe(HELPER_TIMEOUT),
            Event::Reap,
        ]
    );
    assert!(signals_precede_reaping(&events));
}

#[test]
fn a_zombie_seen_after_the_deadline_is_stopped_unreaped_and_fails() {
    // `Z` を見た後の時刻が期限を過ぎている（`Z` と期限の競合）。
    let fake = Fake::new(&[Observation::Zombie], &[0, 10_000]);
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Failed);
    assert_eq!(
        events,
        [
            Event::Observe(HELPER_TIMEOUT),
            Event::Signal(Signal::Term, HELPER_TIMEOUT),
            Event::Sleep(GRACE),
            Event::Signal(Signal::Kill, HELPER_TIMEOUT),
            Event::Observe(HELPER_TIMEOUT),
            Event::Reap,
        ]
    );
    assert!(signals_precede_reaping(&events));
}

#[test]
fn a_missing_pid_that_is_still_our_child_is_stopped_before_reaping() {
    let mut fake = Fake::new(&[Observation::PidMissing, Observation::Zombie], &[0]);
    fake.try_wait = TryWait::Running;
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Failed);
    assert_eq!(
        events,
        [
            Event::Observe(HELPER_TIMEOUT),
            Event::TryWait(TryWait::Running),
            Event::Signal(Signal::Term, HELPER_TIMEOUT),
            Event::Sleep(GRACE),
            Event::Signal(Signal::Kill, HELPER_TIMEOUT),
            Event::Observe(HELPER_TIMEOUT),
            Event::Reap,
        ]
    );
    assert!(signals_precede_reaping(&events));
}

#[test]
fn a_missing_pid_that_try_wait_cannot_confirm_sends_no_signal() {
    let mut fake = Fake::new(&[Observation::PidMissing], &[0]);
    fake.try_wait = TryWait::Gone;
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Failed);
    assert_eq!(
        events,
        [
            Event::Observe(HELPER_TIMEOUT),
            Event::TryWait(TryWait::Gone)
        ]
    );
    assert!(signals_precede_reaping(&events));
}

#[test]
fn a_missing_pid_that_try_wait_reaps_sends_no_signal_afterwards() {
    let mut fake = Fake::new(&[Observation::PidMissing], &[0]);
    fake.try_wait = TryWait::Reaped;
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Failed);
    assert_eq!(
        events,
        [
            Event::Observe(HELPER_TIMEOUT),
            Event::TryWait(TryWait::Reaped)
        ]
    );
    assert!(signals_precede_reaping(&events));
}

#[test]
fn a_zombie_that_never_shows_up_after_the_kill_is_not_waited_for() {
    // 時計は呼び出しごとに 700 ms 進む。`Z` は見えず、上限（2 秒）で回収せずに失敗で返る。
    let mut fake = Fake::new(
        &[
            Observation::Unrunnable,
            Observation::Running,
            Observation::Running,
            Observation::Running,
            Observation::Running,
        ],
        &[],
    );
    fake.step = Duration::from_millis(700);
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Failed);
    assert!(!events.contains(&Event::Reap));
    assert!(events.contains(&Event::Signal(Signal::Kill, HELPER_TIMEOUT)));
    assert!(signals_precede_reaping(&events));
}

#[test]
fn a_zombie_that_is_not_observable_after_the_kill_is_not_waited_for() {
    let fake = Fake::new(&[Observation::Unrunnable, Observation::PidMissing], &[0]);
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Failed);
    assert!(!events.contains(&Event::Reap));
}

#[test]
fn a_ps_that_could_not_run_is_stopped_like_a_timeout() {
    let fake = Fake::new(&[Observation::Unrunnable], &[0]);
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Failed);
    assert_eq!(
        events,
        [
            Event::Observe(HELPER_TIMEOUT),
            Event::Signal(Signal::Term, HELPER_TIMEOUT),
            Event::Sleep(GRACE),
            Event::Signal(Signal::Kill, HELPER_TIMEOUT),
            Event::Observe(HELPER_TIMEOUT),
            Event::Reap,
        ]
    );
    assert!(signals_precede_reaping(&events));
}

#[test]
fn a_failing_group_signal_falls_back_to_killing_the_leader_before_reaping() {
    let mut fake = Fake::new(&[Observation::Unrunnable], &[0]);
    fake.term_ok = false;
    fake.kill_ok = false;
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Failed);
    assert_eq!(
        events,
        [
            Event::Observe(HELPER_TIMEOUT),
            Event::Signal(Signal::Term, HELPER_TIMEOUT),
            Event::Signal(Signal::Kill, HELPER_TIMEOUT),
            Event::KillLeader,
            Event::Observe(HELPER_TIMEOUT),
            Event::Reap,
        ]
    );
    assert!(signals_precede_reaping(&events));
}

#[test]
fn helper_time_limits_are_the_smaller_of_two_seconds_and_the_time_left() {
    // 時刻の列: 1 回目 9500 ms（残り 500 ms）、観測の後に取り直した 9990 ms（残り 10 ms）、以降 9990 ms。
    let mut fake = Fake::new(
        &[Observation::Running, Observation::Zombie],
        &[9_500, 9_990, 9_990, 9_990],
    );
    fake.reap = Some(true);
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Exited { success: true });
    // 観測の上限は残り時間（500 ms）。
    assert_eq!(events[0], Event::Observe(Duration::from_millis(500)));
    // 待ちの長さは、観測の後に取り直した時刻から計算する（残り 10 ms）。
    assert_eq!(events[1], Event::Sleep(Duration::from_millis(10)));
    // 2 回目の観測の上限は、残り時間（10 ms）。
    assert_eq!(events[2], Event::Observe(Duration::from_millis(10)));
    // `Z` の後の `KILL` の上限は残り時間でなく固定（残りが数 ms でも送れる）。
    assert_eq!(events[3], Event::Signal(Signal::Kill, HELPER_TIMEOUT));
    assert_eq!(events[4], Event::Reap);
}

#[test]
fn no_helper_runs_when_no_time_is_left() {
    // 最初の時刻がもう期限。観測も `Z` の後の送信も流さず、期限切れの経路へ進む。
    let fake = Fake::new(&[Observation::Zombie], &[10_000]);
    let (outcome, events) = run(fake);
    assert_eq!(outcome, Outcome::Failed);
    // 期限切れの経路へ直に進む（最初の操作が `TERM`。期限前の観測は無い）。
    assert!(matches!(events[0], Event::Signal(Signal::Term, _)));
    assert!(signals_precede_reaping(&events));
}

#[test]
fn the_state_of_a_child_is_read_from_the_first_letter_of_the_ps_output() {
    assert_eq!(parse_ps_stat(b"Z   \n"), ChildState::Zombie);
    assert_eq!(parse_ps_stat(b"Z+\n"), ChildState::Zombie);
    assert_eq!(parse_ps_stat(b"S   \n"), ChildState::Running);
    assert_eq!(parse_ps_stat(b"R+\n"), ChildState::Running);
    assert_eq!(parse_ps_stat(b""), ChildState::Missing);
    assert_eq!(parse_ps_stat(b"  \n"), ChildState::Missing);
    assert_eq!(parse_ps_stat(b"z\n"), ChildState::Unreadable);
    assert_eq!(parse_ps_stat(b"1\n"), ChildState::Unreadable);
    assert_eq!(parse_ps_stat(&[0xff, 0xfe]), ChildState::Unreadable);
}

#[cfg(unix)]
mod real {
    use super::*;

    /// 未回収のリーダーだけが残るグループへ `/bin/kill` を送った終了コードは環境で違う（失敗しうる）。
    /// どちらでも、`drive` は回収の前に送った結果を無視するので、正常終了は失敗に化けない。
    #[test]
    fn a_clean_exit_stays_a_success_whatever_kill_reports_for_a_zombie_only_group() {
        use measure_clock_resolution::process::run_bounded;
        use std::path::Path;
        let result = run_bounded(
            Path::new("/bin/sh"),
            &["-c", "printf ok"],
            Duration::from_secs(10),
            Duration::from_millis(100),
            1024,
        );
        assert_eq!(result, Ok(b"ok".to_vec()));
    }

    /// `SIGCHLD` を無視した環境（子が自動で回収される）では、pid が無い経路に入って失敗になる。
    ///
    /// 内側の試験は、`bash` の `trap '' CHLD` で `SIGCHLD` を無視してから `exec` で起動し直したときだけ動く。
    /// Linux は継承した無視の設定でも自動回収になる。macOS は実行中に `signal` で無視を設定したときだけ自動回収に
    /// なり、継承した設定では回収待ちの子が残る（`unsafe` なしでは作れない）ので、この試験は Linux だけで流す。
    #[cfg(target_os = "linux")]
    #[test]
    fn with_sigchld_ignored_a_vanished_pid_fails_without_a_signal() {
        use std::process::{Command, Stdio};
        const MARKER: &str = "FANDHE_PROCESS_DRIVE_SIGCHLD_INNER";
        if std::env::var_os(MARKER).is_some() {
            use measure_clock_resolution::process::run_bounded;
            use std::path::Path;
            let started = Instant::now();
            // すぐ終わる子。自動で回収されるので `ps` の結果は空（pid が無い）になる。
            let result = run_bounded(
                Path::new("/bin/sh"),
                &["-c", "printf ok"],
                Duration::from_secs(10),
                Duration::from_millis(100),
                1024,
            );
            assert!(result.is_err(), "a vanished pid must not be a success");
            assert!(started.elapsed() < Duration::from_secs(5));
            return;
        }
        let exe = std::env::current_exe().unwrap();
        let status = Command::new("bash")
            .arg("-c")
            .arg(
                "trap '' CHLD; exec \"$0\" --exact real::with_sigchld_ignored_a_vanished_pid_fails_without_a_signal --test-threads=1",
            )
            .arg(exe)
            .env(MARKER, "1")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "the inner test failed");
    }
}
