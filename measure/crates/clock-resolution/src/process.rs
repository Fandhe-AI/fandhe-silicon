//! 外部のコマンドを、時間と出力の上限つきで起動して標準出力を集める部品（TASK-2950・Issue #8400 のポインタ）。
//!
//! `gpu` module が probe と機種の確認の起動に使う。`unsafe` も新しい依存も使わない。
//! Unix だけで子を起動し、Unix 以外では何も起動せず [`RunFailure`] を返す（`/bin/kill`・`ps` に届かない）。
//! 子は独立したプロセスグループで起動し、標準出力の読み取りは別スレッドで行って `recv_timeout` で待つ。
//!
//! 子の終了の待ちは、全部の経路（正常終了を含む）が 1 つの順を通る。
//! 「回収せずに観測」→「グループへのシグナル」→「回収」→「終了コードで分類」。
//! この順を状態機械 [`drive`] に閉じ、観測・シグナル・回収・時刻・待ちを [`Ops`] で注入する（実行では
//! `/bin/ps -o stat= -p <pid>`・`/bin/kill`・`Child::wait`・`Instant::now`）。回収の前に pid（とグループの ID）は
//! 再利用されないので、グループへのシグナルは回収の前に限る。
//!
//! - 観測が `Z`（終了して未回収）で期限内: 回収の前にグループへ `KILL` を 1 回送って残った子孫を止め
//!   （失敗は無視する。未回収のリーダーだけが残るグループへの送信は環境によって失敗する）、その後に回収して分類する。
//!   正常終了も非ゼロ終了も同じ経路。期限の判定は `Z` を見た時点に一本化し、期限内に `Z` を見たら、後始末で期限を
//!   少し超えても成功のまま。この `KILL` の上限は残り時間でなく固定の [`HELPER_TIMEOUT`]。
//! - 期限切れ・`Z` を見たときに期限が過ぎていた・`ps` を流せなかった: 未回収のまま `TERM`、猶予、`KILL`、
//!   `Z` の確認（上限つき）、回収、失敗。`Z` が見えなければ回収せずに失敗で返し、`wait` で止まり続けない。
//! - pid が無い（`ps` が動いて結果が空）: `try_wait` で確定する。まだ自分の子なら（`Ok(None)`）未回収の前提で止める段へ進む。
//!   確かめられない・自動回収された（`Err`）と、この時点で回収された（`Ok(Some(_))`）はシグナルを送らず失敗にする
//!   （回収の後にシグナルを送らない）。この経路だけ `try_wait` を使う。
//!
//! `ps`・`/bin/kill` の起動も時間の上限つきで（終了の待ちを含む）、観測は `min(2 秒, 残り時間)`、止める段は 2 秒。
//! 読み取りスレッドは `join` しない（孫が標準出力を持ち続けても詰まらない）。
//! 失敗は値を含まない固定の種類 [`RunFailure`] だけで、出力の中身・パスは外へ出さない。

use std::path::Path;
use std::time::{Duration, Instant};

/// `TERM` を送ってから `KILL` を送るまでの猶予。
pub const TERM_GRACE: Duration = Duration::from_secs(1);

/// 子の状態を見る間隔の最長。
pub const POLL_STEP: Duration = Duration::from_millis(20);

/// `ps`・`/bin/kill` 1 回の実行に許す時間の上限。
pub const HELPER_TIMEOUT: Duration = Duration::from_secs(2);

/// 起動・待ち・読み取りの失敗（値を含まない）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunFailure;

/// 待ちの 1 回の前に、期限に達していて子を止める段へ進むべきか（残り 0 を含む）。
pub fn must_terminate_before_poll(now: Instant, deadline: Instant) -> bool {
    now >= deadline
}

/// `ps -o stat=` が返した子の状態（標準出力の中身だけから決まる）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildState {
    /// 終了して未回収（`Z` で始まる）。
    Zombie,
    /// まだ動いている（`Z` 以外の英大文字で始まる）。
    Running,
    /// 空（pid が無い）。
    Missing,
    /// 空でないが読めない形。
    Unreadable,
}

/// `ps -o stat=` の標準出力を [`ChildState`] にする。
///
/// 前後の空白を除いた先頭が英大文字なら、`Z` は `Zombie`、ほかは `Running`。空は `Missing`。
/// それ以外（英大文字で始まらない・非 UTF-8）は `Unreadable`。
pub fn parse_ps_stat(output: &[u8]) -> ChildState {
    let Ok(text) = std::str::from_utf8(output) else {
        return ChildState::Unreadable;
    };
    match text.trim().chars().next() {
        None => ChildState::Missing,
        Some('Z') => ChildState::Zombie,
        Some(c) if c.is_ascii_uppercase() => ChildState::Running,
        Some(_) => ChildState::Unreadable,
    }
}

/// 回収せずに行った観測の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Observation {
    /// 終了して未回収。
    Zombie,
    /// まだ動いている。
    Running,
    /// `ps` は動いたが pid が無い。
    PidMissing,
    /// `ps` を流せなかった（起動失敗・時間切れ・読めない形）。pid が無いとは分からない。
    Unrunnable,
}

/// グループへ送るシグナル。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// `TERM`。
    Term,
    /// `KILL`。
    Kill,
}

/// 待ちの結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// 期限内に終了し、回収した。`success` は終了コード 0 か。
    Exited {
        /// 終了コードが 0 か（シグナル終了は偽）。
        success: bool,
    },
    /// 失敗（期限切れ・観測できない・回収できない）。
    Failed,
}

/// `try_wait` の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TryWait {
    /// まだ動いていて、自分の子として未回収（`Ok(None)`）。
    Running,
    /// この呼び出しで回収された（`Ok(Some(_))`）。
    Reaped,
    /// 確かめられない・自動回収された（`Err`、`ECHILD` など）。
    Gone,
}

/// [`drive`] が外へ出る操作。実行では実物、試験では差し替える。
pub trait Ops {
    /// 今の時刻。
    fn now(&mut self) -> Instant;
    /// 子を回収せずに観測する。実行に `limit` を超えて時間をかけない。
    fn observe(&mut self, limit: Duration) -> Observation;
    /// グループへシグナルを送る。送れたら `true`。実行に `limit` を超えて時間をかけない。
    fn signal(&mut self, signal: Signal, limit: Duration) -> bool;
    /// グループへ送れなかったときの代わりに、直下の子を直に止める。
    fn kill_leader(&mut self);
    /// 子を回収せずに `try_wait` で確かめる（pid が無いと見えたときの確定にだけ使う）。
    fn try_wait(&mut self) -> TryWait;
    /// 子を回収する。終了コードが 0 なら `Some(true)`、0 でない・シグナル終了は `Some(false)`、回収できなければ `None`。
    fn reap(&mut self) -> Option<bool>;
    /// 待つ。
    fn sleep(&mut self, duration: Duration);
}

/// 止める段。未回収のままグループへ `TERM`、猶予、`KILL`（送れなければ直下の子を直に止める）、`Z` の確認、回収する。
///
/// 全部の失敗の経路がここを通る。シグナルは必ず回収の前。`Z` は [`HELPER_TIMEOUT`] を上限に観測して待ち、
/// 見えたら回収する。見えなければ（自動回収・観測できない・上限）回収せずに失敗で返し、`wait` で止まり続けない。
pub fn stop<O: Ops>(ops: &mut O, grace: Duration) -> Outcome {
    if ops.signal(Signal::Term, HELPER_TIMEOUT) {
        ops.sleep(grace);
    }
    if !ops.signal(Signal::Kill, HELPER_TIMEOUT) {
        ops.kill_leader();
    }
    let wait_end = ops.now() + HELPER_TIMEOUT;
    loop {
        let now = ops.now();
        if now >= wait_end {
            break;
        }
        match ops.observe(HELPER_TIMEOUT.min(wait_end - now)) {
            Observation::Zombie => {
                let _ = ops.reap();
                break;
            }
            Observation::Running => ops.sleep(POLL_STEP.min(wait_end - now)),
            Observation::PidMissing | Observation::Unrunnable => break,
        }
    }
    Outcome::Failed
}

/// 子の終了を、回収せずに観測してから、シグナル、回収、分類の順で待つ。
///
/// 観測の間隔は [`POLL_STEP`]、1 回の観測・送信は `min(`[`HELPER_TIMEOUT`]`, 残り時間)`。残り 0 なら流さず期限切れの
/// 経路（[`stop`]）へ進む。補助の実行の後は時刻を取り直し、次の待ちの長さはその値から計算する。
pub fn drive<O: Ops>(ops: &mut O, deadline: Instant, grace: Duration) -> Outcome {
    loop {
        let now = ops.now();
        if must_terminate_before_poll(now, deadline) {
            return stop(ops, grace);
        }
        let limit = HELPER_TIMEOUT.min(deadline - now);
        match ops.observe(limit) {
            Observation::Running => {
                let now = ops.now();
                if must_terminate_before_poll(now, deadline) {
                    return stop(ops, grace);
                }
                ops.sleep(POLL_STEP.min(deadline - now));
            }
            Observation::Zombie => {
                // `Z` を見た後に期限を確かめる。過ぎていれば未回収のまま止める。
                let now = ops.now();
                if must_terminate_before_poll(now, deadline) {
                    return stop(ops, grace);
                }
                // リーダーは終わっているので `TERM` の猶予は要らない。回収の前に残った子孫を `KILL` で止める。
                // 結果は見ない（未回収のリーダーだけのグループへの送信は環境によって失敗するため）。
                let _ = ops.signal(Signal::Kill, HELPER_TIMEOUT);
                return match ops.reap() {
                    Some(success) => Outcome::Exited { success },
                    None => Outcome::Failed,
                };
            }
            // `ps` が空でも子が生きていることがあるので、`try_wait` で確定する。
            Observation::PidMissing => {
                return match ops.try_wait() {
                    // まだ自分の子で未回収。pid は再利用されていないので、止める段へ進む。
                    TryWait::Running => stop(ops, grace),
                    // 確かめられない・自動回収された、またはこの時点で回収された。回収の後なので何も送らない。
                    TryWait::Gone | TryWait::Reaped => Outcome::Failed,
                };
            }
            Observation::Unrunnable => return stop(ops, grace),
        }
    }
}

#[cfg(unix)]
mod unix {
    use super::{
        ChildState, Observation, Ops, Outcome, RunFailure, Signal, TryWait, drive, parse_ps_stat,
        stop,
    };
    use std::io::Read;
    use std::path::Path;
    use std::process::{Child, Command, Stdio};
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    /// 補助のコマンドの結果。
    struct Helper {
        /// 標準出力（小さい前提で、上限を切る）。
        stdout: Vec<u8>,
        /// 終了コード。回収できなかった（`SIGCHLD` の無視などで自動回収された）ときは `None`、シグナル終了は `Some(-1)`。
        code: Option<i32>,
    }

    /// 短い補助のコマンド（`ps`・`/bin/kill`）を `timeout` の中で流す。
    ///
    /// 標準出力を読み切るまでを別スレッドで待ち、時間切れでは止めて回収し `None`。起動できなければ `None`。
    /// 終了コードは標準出力を読み切った後に回収して読む（回収できなくても標準出力は返す）。
    fn run_helper(program: &str, args: &[&str], timeout: Duration) -> Option<Helper> {
        let deadline = Instant::now().checked_add(timeout)?;
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let Some(out) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        };
        let (tx, rx) = mpsc::channel();
        let spawned = thread::Builder::new().spawn(move || {
            let mut bytes = Vec::new();
            let read = out.take(4096).read_to_end(&mut bytes);
            let _ = tx.send(read.map(|_| bytes));
        });
        if spawned.is_err() {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        match rx.recv_timeout(timeout) {
            Ok(Ok(stdout)) => {
                // 標準出力を閉じても終わらない補助で止まらないよう、終了の待ちも同じ期限の中に収める。
                let code = loop {
                    match child.try_wait() {
                        Ok(Some(status)) => break Some(status.code().unwrap_or(-1)),
                        Ok(None) if Instant::now() < deadline => {
                            thread::sleep(Duration::from_millis(2));
                        }
                        Ok(None) => {
                            let _ = child.kill();
                            let _ = child.wait();
                            return None;
                        }
                        // 自動回収された。終了コードは分からない。
                        Err(_) => break None,
                    }
                };
                Some(Helper { stdout, code })
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                None
            }
        }
    }

    /// 実物の操作。子の `Child` を持つ。
    struct RealOps {
        child: Child,
    }

    impl Ops for RealOps {
        fn now(&mut self) -> Instant {
            Instant::now()
        }

        fn observe(&mut self, limit: Duration) -> Observation {
            let pid = self.child.id().to_string();
            let Some(helper) = run_helper("/bin/ps", &["-o", "stat=", "-p", &pid], limit) else {
                return Observation::Unrunnable;
            };
            match parse_ps_stat(&helper.stdout) {
                ChildState::Zombie => Observation::Zombie,
                ChildState::Running => Observation::Running,
                // 空の結果は、`ps` が「pid が無い」と答えた形（終了コード 1）か、回収できなかった（自動回収）形だけを
                // pid が無いとみなす。それ以外の終了コードは `ps` が動けなかったとみなす。
                ChildState::Missing if matches!(helper.code, Some(1) | None) => {
                    Observation::PidMissing
                }
                ChildState::Missing | ChildState::Unreadable => Observation::Unrunnable,
            }
        }

        fn signal(&mut self, signal: Signal, limit: Duration) -> bool {
            let name = match signal {
                Signal::Term => "TERM",
                Signal::Kill => "KILL",
            };
            let target = format!("-{}", self.child.id());
            run_helper("/bin/kill", &["-s", name, "--", &target], limit)
                .is_some_and(|h| h.code == Some(0))
        }

        fn kill_leader(&mut self) {
            let _ = self.child.kill();
        }

        fn try_wait(&mut self) -> TryWait {
            match self.child.try_wait() {
                Ok(None) => TryWait::Running,
                Ok(Some(_)) => TryWait::Reaped,
                Err(_) => TryWait::Gone,
            }
        }

        fn reap(&mut self) -> Option<bool> {
            self.child.wait().ok().map(|s| s.success())
        }

        fn sleep(&mut self, duration: Duration) {
            thread::sleep(duration);
        }
    }

    pub(super) fn run_bounded(
        program: &Path,
        args: &[&str],
        timeout: Duration,
        grace: Duration,
        max_bytes: usize,
    ) -> Result<Vec<u8>, RunFailure> {
        let deadline = Instant::now().checked_add(timeout).ok_or(RunFailure)?;
        let limit = u64::try_from(max_bytes)
            .ok()
            .and_then(|n| n.checked_add(1))
            .ok_or(RunFailure)?;
        let mut command = Command::new(program);
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command.spawn().map_err(|_| RunFailure)?;
        let stdout = child.stdout.take();
        let mut ops = RealOps { child };
        let Some(stdout) = stdout else {
            stop(&mut ops, grace);
            return Err(RunFailure);
        };
        let (tx, rx) = mpsc::channel();
        let spawned = thread::Builder::new().spawn(move || {
            let mut bytes = Vec::new();
            let read = stdout.take(limit).read_to_end(&mut bytes);
            // 受け手が時間切れで去っていたら送れないが、捨ててよい。
            let _ = tx.send(read.map(|_| bytes));
        });
        if spawned.is_err() {
            stop(&mut ops, grace);
            return Err(RunFailure);
        }
        let bytes = match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Ok(bytes)) if bytes.len() <= max_bytes => bytes,
            _ => {
                stop(&mut ops, grace);
                return Err(RunFailure);
            }
        };
        match drive(&mut ops, deadline, grace) {
            Outcome::Exited { success: true } => Ok(bytes),
            Outcome::Exited { success: false } | Outcome::Failed => Err(RunFailure),
        }
    }
}

/// `program args...` を独立したプロセスグループで起動し、標準出力を返す。
///
/// 起動から終了までが `timeout` の中に収まり、標準出力が `max_bytes` 以下で、終了コードが 0 のときだけ `Ok`。
/// 標準入力・標準エラーは捨てる。待ちの順は [`drive`] に従う。Unix 以外では何も起動せず失敗にする。
#[cfg(unix)]
pub fn run_bounded(
    program: &Path,
    args: &[&str],
    timeout: Duration,
    grace: Duration,
    max_bytes: usize,
) -> Result<Vec<u8>, RunFailure> {
    unix::run_bounded(program, args, timeout, grace, max_bytes)
}

/// Unix 以外では何も起動せず、明示の失敗を返す。
#[cfg(not(unix))]
pub fn run_bounded(
    _program: &Path,
    _args: &[&str],
    _timeout: Duration,
    _grace: Duration,
    _max_bytes: usize,
) -> Result<Vec<u8>, RunFailure> {
    Err(RunFailure)
}
