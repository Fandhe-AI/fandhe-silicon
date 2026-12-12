//! 子プロセスを起動し、終わり方を区別して返し、標準出力・標準エラーを上限つきで取り込む部品。
//!
//! Unix だけで使える。
//!
//! spec との対応: `docs/spec/05-tasks.md` の TASK-1090（ポインタのみ）。

use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::DetectError;

/// 打ち切りの既定の秒数。
pub const D1_TIMEOUT_SECS: u64 = 300;

/// 標準出力・標準エラーそれぞれの取り込みの上限（バイト）。
pub const MAX_CAPTURE_BYTES: usize = 16 * 1024 * 1024;

const POLL_INTERVAL: Duration = Duration::from_millis(10);
const REAP_GRACE: Duration = Duration::from_secs(5);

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

/// 取り込み先の無名の一時ファイル。作ってすぐ名前を消すので、孫が握り続けても残骸は残らない。
fn capture_file() -> Result<File, D1Error> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let path = std::env::temp_dir().join(format!(
        "fandhe-detect-{}-{}-{nanos}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|_| D1Error::Spawn)?;
    let _ = std::fs::remove_file(&path);
    Ok(f)
}

/// 取り込み先の先頭から上限までを読む。上限を超えて書かれていたら `truncated` を真にする。
fn read_capped(mut f: File, max: usize) -> Result<(Vec<u8>, bool), D1Error> {
    let len = f.metadata().map_err(|_| D1Error::OutputRead)?.len();
    f.seek(SeekFrom::Start(0))
        .map_err(|_| D1Error::OutputRead)?;
    let mut buf = Vec::new();
    f.take(max as u64)
        .read_to_end(&mut buf)
        .map_err(|_| D1Error::OutputRead)?;
    Ok((buf, len > max as u64))
}

/// 取り込み先が上限の何倍を超えたら止めるか。無制限にディスクを使わせないための歯止め。
const DISK_FACTOR: u64 = 8;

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

/// 子プロセスを新しいプロセスグループで起動し、終わり方と出力を返す。
/// - 標準入力は閉じ、標準出力・標準エラーは名前を消した一時ファイルへ向け（孫が離れて握っても読み取りのスレッドを残さない）、別々に最大 `max_capture` バイトまで取り込む。上限を超えた分は捨てて `truncated` を真にする。
/// - 取り込み先が上限の `DISK_FACTOR` 倍を超えたらグループ全体を止めて回収し、`D1Error::OutputLimit` を返す。
/// - 直接の子が終わったときも、残ったプロセスグループ全体（孫）を止める。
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
    let out_file = capture_file()?;
    let err_file = capture_file()?;
    let out_view = out_file.try_clone().map_err(|_| D1Error::Spawn)?;
    let err_view = err_file.try_clone().map_err(|_| D1Error::Spawn)?;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(err_file))
        .process_group(0);
    let mut child = cmd.spawn().map_err(|_| D1Error::Spawn)?;
    drop(cmd);
    let pgid = child.id();
    let disk_limit = (max_capture as u64).saturating_mul(DISK_FACTOR);
    let ended = loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                // 直接の子が終わっても、残った孫が書き続けないようグループを止める。
                let _ = kill_group(pgid);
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
        let over = |f: &File| f.metadata().is_ok_and(|m| m.len() > disk_limit);
        if over(&out_view) || over(&err_view) {
            if !stop_and_reap(&mut child, pgid) {
                detach_wait(child);
            }
            return Err(D1Error::OutputLimit);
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

    // 孫が離れて書き続けても、ここで読むのは上限までで、読み取りの待ちは無い。
    let (stdout, to) = read_capped(out_view, max_capture)?;
    let (stderr, te) = read_capped(err_view, max_capture)?;
    Ok(Captured {
        ended,
        stdout,
        stderr,
        truncated: to || te,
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
    fn flooding_output_is_output_limit() {
        let r = supervise(sh("yes"), LIMIT, 1024);
        assert_eq!(r.err(), Some(D1Error::OutputLimit));
    }

    #[test]
    fn flooding_grandchild_is_stopped_after_exit() {
        let r = supervise(sh("yes >&2 & exit 0"), LIMIT, 1024);
        assert!(matches!(r, Ok(_) | Err(D1Error::OutputLimit)));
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
