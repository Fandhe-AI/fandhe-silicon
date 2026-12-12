//! 子プロセスを起動し、終わり方を区別して返し、標準出力・標準エラーを上限つきで取り込む部品。
//!
//! Unix だけで使える。
//!
//! spec との対応: `docs/spec/05-tasks.md` の TASK-1090（ポインタのみ）。

use std::fmt;
use std::io::Read;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use crate::DetectError;

/// 打ち切りの既定の秒数。
pub const D1_TIMEOUT_SECS: u64 = 300;

/// 標準出力・標準エラーそれぞれの取り込みの上限（バイト）。
pub const MAX_CAPTURE_BYTES: usize = 16 * 1024 * 1024;

const POLL_INTERVAL: Duration = Duration::from_millis(10);
const REAP_GRACE: Duration = Duration::from_secs(5);
const DRAIN_GRACE: Duration = Duration::from_secs(2);

/// 子プロセスの終わり方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// 終了コードを返して終わった。
    Exited(i32),
    /// signal で終わった（signal の番号）。
    Signaled(i32),
    /// 打ち切りの時間を過ぎて止められた。
    TimedOut,
}

/// 終わり方と取り込んだ出力。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Captured {
    /// 終わり方。
    pub ended: Ended,
    /// 標準出力（上限まで）。
    pub stdout: Vec<u8>,
    /// 標準エラー（上限まで）。
    pub stderr: Vec<u8>,
    /// どちらかの出力で上限を超えた分を捨てたとき真。
    pub truncated: bool,
}

/// 実行器の失敗。`Display` は固定の英語で、入力の値・パス・出力を含まない。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum D1Error {
    /// 子プロセスを起動できなかった。
    Spawn,
    /// 子プロセスの終了を待てなかった。
    Wait,
    /// 打ち切りの期限を計算できなかった。
    InvalidTimeout,
    /// 取り込んだ出力が上限を超えた。
    OutputLimit,
    /// 出力の読み取りに失敗した、または読み切れなかった。
    OutputRead,
    /// 原型の run が完走しなかった。
    BaselineNotCompleted,
    /// ビルドが時間切れになった。
    BuildTimedOut,
    /// ビルドが異常終了した。
    BuildAbnormal,
    /// 数える側の失敗。
    Detect(DetectError),
}

impl fmt::Display for D1Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Spawn => f.write_str("failed to start the process"),
            Self::Wait => f.write_str("failed to wait for the process"),
            Self::InvalidTimeout => f.write_str("timeout is too large"),
            Self::OutputLimit => f.write_str("captured output exceeded the limit"),
            Self::OutputRead => f.write_str("failed to read the process output"),
            Self::BaselineNotCompleted => f.write_str("baseline run did not complete"),
            Self::BuildTimedOut => f.write_str("build timed out"),
            Self::BuildAbnormal => f.write_str("build ended abnormally"),
            Self::Detect(e) => write!(f, "detect error: {e}"),
        }
    }
}

impl std::error::Error for D1Error {}

impl From<DetectError> for D1Error {
    fn from(e: DetectError) -> Self {
        Self::Detect(e)
    }
}

type ReadResult = Result<(Vec<u8>, bool), ()>;

/// 読み取りスレッドの本体。上限を超えた分は読み捨てて子を塞がない。
fn read_capped<R: Read>(mut r: R, max: usize) -> ReadResult {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut truncated = false;
    loop {
        match r.read(&mut chunk) {
            Ok(0) => return Ok((buf, truncated)),
            Ok(n) => {
                let room = max.saturating_sub(buf.len());
                let take = n.min(room);
                buf.extend_from_slice(&chunk[..take]);
                if take < n {
                    truncated = true;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return Err(()),
        }
    }
}

fn spawn_reader<R: Read + Send + 'static>(r: R, max: usize) -> Option<Receiver<ReadResult>> {
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .spawn(move || {
            let _ = tx.send(read_capped(r, max));
        })
        .ok()?;
    Some(rx)
}

/// プロセスグループ全体に KILL を送る。成功したとき真。
fn kill_group(pgid: u32) -> bool {
    Command::new("/bin/kill")
        .args(["-s", "KILL", "--"])
        .arg(format!("-{pgid}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// 子を止めて回収する。回収できなければ切り離したスレッドに任せて偽を返す。
fn stop_and_reap(child: &mut Child, pgid: u32) -> bool {
    if !kill_group(pgid) {
        let _ = child.kill();
    }
    let deadline = Instant::now().checked_add(REAP_GRACE);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) => {}
            Err(_) => return false,
        }
        match deadline {
            Some(d) if Instant::now() < d => thread::sleep(POLL_INTERVAL),
            _ => return false,
        }
    }
}

/// 回収を諦めた子を、切り離したスレッドで待たせる。
fn detach_wait(mut child: Child) {
    let _ = thread::Builder::new().spawn(move || {
        let _ = child.wait();
    });
}

/// 受け手 2 つが届くのを待つ。孫がパイプを握り続けるときはグループを止めて再度待つ。
fn collect(
    out: &Receiver<ReadResult>,
    err: &Receiver<ReadResult>,
    pgid: u32,
) -> Result<(Vec<u8>, Vec<u8>, bool), D1Error> {
    let mut o = out.recv_timeout(DRAIN_GRACE);
    let mut e = err.recv_timeout(DRAIN_GRACE);
    if matches!(o, Err(RecvTimeoutError::Timeout)) || matches!(e, Err(RecvTimeoutError::Timeout)) {
        let _ = kill_group(pgid);
        if matches!(o, Err(RecvTimeoutError::Timeout)) {
            o = out.recv_timeout(DRAIN_GRACE);
        }
        if matches!(e, Err(RecvTimeoutError::Timeout)) {
            e = err.recv_timeout(DRAIN_GRACE);
        }
    }
    match (o, e) {
        (Ok(Ok((so, to))), Ok(Ok((se, te)))) => Ok((so, se, to || te)),
        _ => Err(D1Error::OutputRead),
    }
}

/// 子プロセスを新しいプロセスグループで起動し、終わり方と出力を返す。
/// - 標準入力は閉じ、標準出力・標準エラーは別々に最大 `max_capture` バイトまで取り込む。上限を超えた分は捨てて `truncated` を真にする。
/// - `timeout` を過ぎたらプロセスグループ全体（孫を含む）を止めて回収し、`Ended::TimedOut` を返す。
/// - 終了は終了コードがあれば `Exited`、無ければ signal 番号の `Signaled`。
/// - 起動・待ち・出力の読み取りの失敗は `Err`（MAINT-6）。
pub fn supervise(
    mut cmd: Command,
    timeout: Duration,
    max_capture: usize,
) -> Result<Captured, D1Error> {
    let deadline = Instant::now()
        .checked_add(timeout)
        .ok_or(D1Error::InvalidTimeout)?;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let mut child = cmd.spawn().map_err(|_| D1Error::Spawn)?;
    let pgid = child.id();

    let readers = (
        child
            .stdout
            .take()
            .and_then(|s| spawn_reader(s, max_capture)),
        child
            .stderr
            .take()
            .and_then(|s| spawn_reader(s, max_capture)),
    );
    let (out_rx, err_rx) = match readers {
        (Some(o), Some(e)) => (o, e),
        _ => {
            if !stop_and_reap(&mut child, pgid) {
                detach_wait(child);
            }
            return Err(D1Error::Spawn);
        }
    };

    let ended = loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if let Some(c) = status.code() {
                    break Ended::Exited(c);
                }
                if let Some(s) = status.signal() {
                    break Ended::Signaled(s);
                }
                return Err(D1Error::Wait);
            }
            Ok(None) => {}
            Err(_) => {
                if !stop_and_reap(&mut child, pgid) {
                    detach_wait(child);
                }
                return Err(D1Error::Wait);
            }
        }
        let now = Instant::now();
        if now >= deadline {
            if !stop_and_reap(&mut child, pgid) {
                detach_wait(child);
                return Err(D1Error::Wait);
            }
            break Ended::TimedOut;
        }
        thread::sleep(POLL_INTERVAL.min(deadline - now));
    };

    let (stdout, stderr, truncated) = collect(&out_rx, &err_rx, pgid)?;
    Ok(Captured {
        ended,
        stdout,
        stderr,
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: Duration = Duration::from_secs(10);

    fn sh(script: &str) -> Command {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", script]);
        c
    }

    fn run(script: &str, timeout: Duration) -> Captured {
        supervise(sh(script), timeout, 1024 * 1024).expect("supervise")
    }

    #[test]
    fn exit_zero() {
        assert_eq!(run("exit 0", LIMIT).ended, Ended::Exited(0));
    }

    #[test]
    fn exit_three() {
        assert_eq!(run("exit 3", LIMIT).ended, Ended::Exited(3));
    }

    #[test]
    fn signal_abort() {
        assert_eq!(run("kill -ABRT $$", LIMIT).ended, Ended::Signaled(6));
    }

    #[test]
    fn timeout_kills_child() {
        let t = Duration::from_secs(1);
        let start = Instant::now();
        let r = run("sleep 60", t);
        let el = start.elapsed();
        assert_eq!(r.ended, Ended::TimedOut);
        assert!(el >= t && el < t + Duration::from_secs(10));
    }

    #[test]
    fn timeout_kills_grandchild() {
        let t = Duration::from_secs(1);
        let start = Instant::now();
        let r = run("echo $$; sleep 60 & wait", t);
        assert_eq!(r.ended, Ended::TimedOut);
        assert!(start.elapsed() < t + Duration::from_secs(10));
        let text = String::from_utf8_lossy(&r.stdout).into_owned();
        let pgid: u32 = text.lines().next().unwrap().trim().parse().unwrap();
        let alive = || {
            Command::new("/bin/kill")
                .args(["-s", "0", "--"])
                .arg(format!("-{pgid}"))
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        };
        let until = Instant::now() + Duration::from_secs(10);
        while alive() && Instant::now() < until {
            thread::sleep(Duration::from_millis(50));
        }
        assert!(!alive());
    }

    #[test]
    fn grandchild_holding_pipe_does_not_hang() {
        let start = Instant::now();
        let r = run("sleep 60 & exit 0", LIMIT);
        assert_eq!(r.ended, Ended::Exited(0));
        assert!(start.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn output_over_limit_is_truncated() {
        let max = 1024 * 1024;
        let r = supervise(sh("head -c 3000000 /dev/zero"), LIMIT, max).unwrap();
        assert_eq!(r.ended, Ended::Exited(0));
        assert!(r.truncated);
        assert_eq!(r.stdout.len(), max);
    }

    #[test]
    fn stdout_and_stderr_are_separate() {
        let r = run("printf out; printf err >&2", LIMIT);
        assert_eq!(r.stdout, b"out");
        assert_eq!(r.stderr, b"err");
        assert!(!r.truncated);
    }

    #[test]
    fn spawn_failure() {
        let path = "/nonexistent/secret-program-path";
        let e = supervise(Command::new(path), LIMIT, 1024).unwrap_err();
        assert_eq!(e, D1Error::Spawn);
        assert!(!e.to_string().contains("secret-program-path"));
    }

    #[test]
    fn huge_timeout_is_invalid() {
        let r = supervise(sh("exit 0"), Duration::MAX, 1024);
        assert_eq!(r.err(), Some(D1Error::InvalidTimeout));
    }

    #[test]
    fn default_timeout_constant() {
        assert_eq!(D1_TIMEOUT_SECS, 300);
    }

    #[test]
    fn display_is_fixed_english() {
        let cases = [
            (D1Error::Spawn, "failed to start the process"),
            (D1Error::Wait, "failed to wait for the process"),
            (D1Error::InvalidTimeout, "timeout is too large"),
            (D1Error::OutputLimit, "captured output exceeded the limit"),
            (D1Error::OutputRead, "failed to read the process output"),
            (
                D1Error::BaselineNotCompleted,
                "baseline run did not complete",
            ),
            (D1Error::BuildTimedOut, "build timed out"),
            (D1Error::BuildAbnormal, "build ended abnormally"),
            (
                D1Error::from(DetectError::Overflow),
                "detect error: arithmetic overflow",
            ),
        ];
        for (e, s) in cases {
            assert_eq!(e.to_string(), s);
        }
    }
}
