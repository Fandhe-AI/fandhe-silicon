//! 外部のコマンドを、時間と出力の上限つきで起動して標準出力を集める部品（TASK-2950・Issue #8400 のポインタ）。
//!
//! `gpu` module が probe と機種の確認の起動に使う。`unsafe` も新しい依存も使わない。
//! Unix だけで子を起動し、Unix 以外では何も起動せず [`RunFailure`] を返す（`/bin/kill`・`ps` に届かない）。
//! 子は独立したプロセスグループで起動し、標準出力の読み取りは別スレッドで行って `recv_timeout` で待つ。
//! 子の終了は、回収せずに `/bin/ps -o stat= -p <pid>` が `Z`（終了して未回収）を返すまで待って見る。
//! `Z` を見た後に期限を確かめ、過ぎていれば未回収のまま止める。期限内なら初めて `wait` で回収して終了コードを読む。
//! 子が回収されない間は pid（とグループの ID）が再利用されないので、グループへのシグナルは必ず回収の前に送る。
//! 時間切れ・出力の上限超過・終了コードが 0 でない・`ps` の失敗や読めない結果のときは失敗にし、
//! グループへ `TERM` を送り、猶予のあと `KILL` を送り、直下の子を `wait` する（孫が残らない）。
//! 読み取りスレッドは `join` しない（孫が標準出力を持ち続けても詰まらない）。
//! `ps`・`/bin/kill` の起動も時間の上限つきで、超えたら止めて失敗として扱う。
//! 失敗は値を含まない固定の種類 [`RunFailure`] だけで、出力の中身・パスは外へ出さない。

use std::path::Path;
use std::time::{Duration, Instant};

/// `TERM` を送ってから `KILL` を送るまでの猶予。
pub const TERM_GRACE: Duration = Duration::from_secs(1);

/// 起動・待ち・読み取りの失敗（値を含まない）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunFailure;

/// 終了を受け入れるか。成功の終了で、かつ期限の内（期限ちょうどを含む）のときだけ真。
pub fn accept_exit(success: bool, now: Instant, deadline: Instant) -> bool {
    success && now <= deadline
}

/// 待ちの 1 回の前に、期限を過ぎていて子を止める段へ進むべきか。
///
/// 真なら子の状態を見ずに（回収せずに）止める段へ進む。
pub fn must_terminate_before_poll(now: Instant, deadline: Instant) -> bool {
    now >= deadline
}

/// `ps -o stat=` が返した子の状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildState {
    /// 終了して未回収（`Z` で始まる）。
    Zombie,
    /// まだ動いている（`Z` 以外の状態の文字で始まる）。
    Running,
    /// 空・読めない形（pid が無い・想定外の出力）。
    Unknown,
}

/// `ps -o stat=` の標準出力を [`ChildState`] にする。
///
/// 前後の空白を除いた先頭が英大文字なら、`Z` は `Zombie`、ほかは `Running`。空・先頭が英大文字でない・
/// 非 UTF-8 は `Unknown`。
pub fn parse_ps_stat(output: &[u8]) -> ChildState {
    let Ok(text) = std::str::from_utf8(output) else {
        return ChildState::Unknown;
    };
    match text.trim().chars().next() {
        Some('Z') => ChildState::Zombie,
        Some(c) if c.is_ascii_uppercase() => ChildState::Running,
        _ => ChildState::Unknown,
    }
}

#[cfg(unix)]
mod unix {
    use super::{ChildState, RunFailure, accept_exit, must_terminate_before_poll, parse_ps_stat};
    use std::io::Read;
    use std::path::Path;
    use std::process::{Child, Command, Stdio};
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    /// 子の状態を見る間隔の最長。残り時間がこれより短ければ残り時間だけ待つ。
    const POLL_STEP: Duration = Duration::from_millis(20);

    /// `ps`・`/bin/kill` 1 回の実行に許す時間。
    const HELPER_TIMEOUT: Duration = Duration::from_secs(2);

    /// 短い補助のコマンド（`ps`・`/bin/kill`）を `timeout` の中で流し、成功したときの標準出力を返す。
    ///
    /// 起動できない・終了コードが 0 でない・時間切れのときは `None`（時間切れでは止めて回収する）。
    /// 標準出力は小さい前提で、終了の後に読む。
    fn run_helper(program: &str, args: &[&str], timeout: Duration) -> Option<Vec<u8>> {
        let deadline = Instant::now().checked_add(timeout)?;
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        // 補助の子は 1 つの短い仕事で、グループも孫も持たない。終了を `try_wait` で見る。
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    let mut bytes = Vec::new();
                    if let Some(out) = child.stdout.take() {
                        out.take(4096).read_to_end(&mut bytes).ok()?;
                    }
                    return status.success().then_some(bytes);
                }
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
                Ok(None) | Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
        }
    }

    /// `/bin/kill -s <signal> -- -<pgid>` でグループへシグナルを送る。起動できない・失敗したときは `false`。
    fn signal_group(signal: &str, pgid: u32) -> bool {
        let target = format!("-{pgid}");
        run_helper("/bin/kill", &["-s", signal, "--", &target], HELPER_TIMEOUT).is_some()
    }

    /// 子の状態を、回収せずに `/bin/ps -o stat= -p <pid>` で見る。`ps` の失敗は [`ChildState::Unknown`]。
    fn child_state(pid: u32) -> ChildState {
        let pid = pid.to_string();
        run_helper("/bin/ps", &["-o", "stat=", "-p", &pid], HELPER_TIMEOUT)
            .map_or(ChildState::Unknown, |out| parse_ps_stat(&out))
    }

    /// 子のグループを止め、直下の子を回収する。
    ///
    /// `TERM` を送って `grace` 待ち、`KILL` を送り、直下の子を `wait` する。グループへの送信が失敗したとき
    /// （`/bin/kill` が無い・グループが既に無い）は、直下の子を直に `kill` して回収する。
    /// 子はこの時点でまだ回収していないので、pid とグループの ID は再利用されていない（シグナルは必ず回収の前）。
    /// 呼ぶのは失敗の経路だけで、結果は呼び手が失敗として返す。
    fn terminate(child: &mut Child, grace: Duration) {
        let pgid = child.id();
        if signal_group("TERM", pgid) {
            thread::sleep(grace);
        }
        if !signal_group("KILL", pgid) {
            let _ = child.kill();
        }
        let _ = child.wait();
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
        let Some(stdout) = child.stdout.take() else {
            terminate(&mut child, grace);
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
            terminate(&mut child, grace);
            return Err(RunFailure);
        }
        let bytes = match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Ok(bytes)) if bytes.len() <= max_bytes => bytes,
            _ => {
                terminate(&mut child, grace);
                return Err(RunFailure);
            }
        };
        // 終了は回収せずに見る。`Z` を見るまで子は未回収のままなので、止める段のシグナルは必ず回収の前に送れる。
        loop {
            let now = Instant::now();
            if must_terminate_before_poll(now, deadline) {
                terminate(&mut child, grace);
                return Err(RunFailure);
            }
            match child_state(child.id()) {
                ChildState::Zombie => {
                    // `Z` を見た後に期限を確かめる。過ぎていれば未回収のまま止める。
                    if !accept_exit(true, Instant::now(), deadline) {
                        terminate(&mut child, grace);
                        return Err(RunFailure);
                    }
                    return match child.wait() {
                        Ok(status) if status.success() => Ok(bytes),
                        _ => Err(RunFailure),
                    };
                }
                ChildState::Running => {
                    thread::sleep(POLL_STEP.min(deadline.saturating_duration_since(now)));
                }
                // 未回収の子の pid は再利用されないので、読めない結果でもグループを止めてから失敗にする。
                ChildState::Unknown => {
                    terminate(&mut child, grace);
                    return Err(RunFailure);
                }
            }
        }
    }
}

/// `program args...` を独立したプロセスグループで起動し、標準出力を返す。
///
/// 起動から終了までが `timeout` の中に収まり、標準出力が `max_bytes` 以下で、終了コードが 0 のときだけ `Ok`。
/// 標準入力・標準エラーは捨てる。時間切れ・上限超過・状態を読めないときは、グループを止めてから失敗にする。
/// 終了を見た時点で期限を過ぎていれば、成功でも失敗にする。Unix 以外では何も起動せず失敗にする。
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
